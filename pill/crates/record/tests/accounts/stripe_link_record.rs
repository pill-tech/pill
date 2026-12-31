//! First-Class Stripe Link UX in the record: a spend part's provider
//! request moved on (`hub.ask_spend_status`), settling the ask through the
//! provider and waking its asker. The provider's fields on a spend part are
//! the hub's alone, and a yes is kept only for the part's own amount.
//! Built-in routing (`integration.set_routing`) is gone: which card or
//! account a project uses lives in its wiki and rules, never in Settings.
//!
//! Run with `cargo test -p pill-record --test accounts stripe_link_record::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn connect(w: &mut World) {
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: "stripe-link".into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: None,
            way: None,
            vault: None,
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    );
}

/// Built-in routing was removed (ask_01MAEVZ66A72XBWT3GDZJCTFD4): no
/// command sets a route, and a connection kept with `routes` before reads
/// past them and is written again without them.
#[test]
fn routing_is_no_command_and_a_legacy_connections_routes_are_read_past() {
    for gone in ["integration.set_routing", "hub.integration_set_routing"] {
        assert!(!COMMAND_NAMES.contains(&gone), "{gone}");
    }
    let mut w = World::new();
    connect(&mut w);
    let conn = w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().find(|c| c.integration_id == "stripe-link").unwrap();
    let mut legacy = serde_json::to_value(&conn).unwrap();
    legacy["routes"] = serde_json::json!([{ "scope": { "kind": "thread", "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1" }, "payment_method_id": "csmrpd_1", "payment_method_label": "Visa 4242", "updated_at": 1 }]);
    let read: IntegrationConnectionRow = serde_json::from_value(legacy).expect("a legacy row reads");
    assert_eq!(read, conn);
    assert!(serde_json::to_value(&read).unwrap().get("routes").is_none());
    // The hub's sweep has no routes left to sweep.
    assert!(matches!(w.hub(Command::HubIntegrationGrantsExpire(IntegrationGrantsExpire {})).unwrap().output, Output::Skipped { .. }));
}

fn spend_raise(thread: &ThreadId) -> AskRaise {
    serde_json::from_value(serde_json::json!({
        "thread": thread,
        "title": "Approve 25.00 USD to Example Shop",
        "context": "A payment this thread asked Stripe Link for waits on your approval in the Link app. Approve it there; this ask settles by itself and the thread carries on.",
        "parts": [{
            "kind": "spend", "vendor": "Example Shop", "item": "Order 42", "amount": 2500, "currency": "USD", "how_often": "once",
            "approval_url": "https://app.link.com/approve/lsrq_001", "spend_request_id": "lsrq_001", "integration_id": "stripe-link",
            "profile": "Personal", "profile_id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1", "payment_method": "Visa 4242", "approval_status": "pending_approval"
        }],
        "blocking": false
    }))
    .unwrap()
}

/// The hub's own ask for a Link request, on the thread that made it.
fn spend_ask(w: &mut World, thread: &ThreadId) -> AskId {
    made(&w.hub(Command::AskRaise(spend_raise(thread))).unwrap())
}

fn status(ask: &AskId, status: &str, next: Option<SpendNextAction>) -> Command {
    status_for(ask, status, next, 2500, "usd")
}

fn status_for(ask: &AskId, status: &str, next: Option<SpendNextAction>, amount: i64, currency: &str) -> Command {
    Command::HubAskSpendStatus(AskSpendStatus {
        ask: ask.clone(),
        spend_request_id: "lsrq_001".into(),
        approval_status: status.into(),
        next_action: next,
        expires_at: None,
        amount: Some(amount),
        currency: Some(currency.into()),
        vendor: Some("Example Shop".into()),
    })
}

fn spend_of(ask: &Ask) -> (Option<String>, Option<SpendNextAction>) {
    match &ask.parts[0].spec {
        PartSpec::Spend { approval_status, next_action, .. } => (approval_status.clone(), next_action.clone()),
        other => panic!("{other:?}"),
    }
}

/// A step-up is kept on the part; approved in Link, the part is answered
/// yes through the provider and the ask is answered (its asker woken); a
/// later status changes nothing more.
#[test]
fn a_spend_request_approved_in_link_answers_its_ask_once() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    assert_eq!(w.ask(&ask).state, AskState::Open);
    let step = SpendNextAction { kind: "redirect_to_url".into(), display_message: Some("Verify with your bank".into()), action_url: Some("https://hooks.stripe.com/3ds/x".into()), resolution: Some("auto_resume".into()) };
    let kept = w.hub(status(&ask, "requires_action", Some(step.clone()))).unwrap();
    assert!(kept.events.iter().any(|e| e.kind == EventKind::AskSpendStatus));
    assert!(!kept.events.iter().any(|e| e.kind == EventKind::AskAnswered));
    assert_eq!(spend_of(&w.ask(&ask)), (Some("requires_action".into()), Some(step)));
    assert_eq!(w.ask(&ask).state, AskState::Open);

    let approved = w.hub(status(&ask, "approved", None)).unwrap();
    assert!(approved.events.iter().any(|e| e.kind == EventKind::AskAnswered), "the asker is woken");
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    let answer = row.parts[0].answer.clone().unwrap();
    assert_eq!((answer.value, answer.through.as_str()), (AnswerValue::Yes, SPEND_PROVIDER_THROUGH));
    assert_eq!(spend_of(&row), (Some("approved".into()), None), "a settled request asks for no step-up");
    let late = w.hub(status(&ask, "denied", None)).unwrap();
    assert_eq!(w.ask(&ask).parts[0].answer.as_ref().map(|a| a.value.clone()), Some(AnswerValue::Yes), "answered once");
    assert!(!late.events.iter().any(|e| e.kind == EventKind::AskAnswered));
}

/// A late approval in Link on an answered ask that opens a required
/// follow-up opens the ask again: new to the member from the provider's
/// status on (`spend_status` → `mark_surfaced`), as a member's late answer
/// would be.
#[test]
fn a_late_approval_that_opens_a_follow_up_brings_the_ask_back_to_the_inbox() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let raise: AskRaise = serde_json::from_value(serde_json::json!({
        "thread": thread,
        "title": "Approve 25.00 USD to Example Shop",
        "context": "A payment this thread asked Stripe Link for waits on your approval in the Link app. Approve it there; this ask settles by itself and the thread carries on.",
        "parts": [
            { "id": "which", "kind": "text", "question": "Which address should it ship to?" },
            {
                "id": "pay", "kind": "spend", "required": false, "vendor": "Example Shop", "item": "Order 42", "amount": 2500, "currency": "USD", "how_often": "once",
                "approval_url": "https://app.link.com/approve/lsrq_001", "spend_request_id": "lsrq_001", "integration_id": "stripe-link",
                "profile": "Personal", "profile_id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1", "payment_method": "Visa 4242", "approval_status": "pending_approval"
            },
            { "id": "receipt", "kind": "text", "question": "Where should the receipt go?", "when": { "answered": { "part": "pay" } } }
        ],
        "blocking": false
    }))
    .unwrap();
    let ask: AskId = made(&w.hub(Command::AskRaise(raise)).unwrap());
    let raised = w.ask(&ask);
    assert_eq!(raised.surfaced_rev, Some(raised.created_rev), "in the Inbox from the revision it was made");
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "which".into(), value: AnswerValue::Text { text: "The office.".into() }, note: String::new(), through: "web".into(), expect_rev: None }));
    assert_eq!(w.ask(&ask).state, AskState::Answered, "the premise: answered, the spend left for Link");
    assert_eq!(w.ask(&ask).surfaced_rev, Some(raised.created_rev), "answering never moves it");

    w.pass(60_000);
    let approved = w.hub(status(&ask, "approved", None)).unwrap();
    assert!(approved.events.iter().any(|e| e.kind == EventKind::AskPartAnswered));
    assert!(!approved.events.iter().any(|e| e.kind == EventKind::AskAnswered));
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Open, "the follow-up is asked");
    assert!(row.part("pay").unwrap().answer.is_some() && row.part_is_active("receipt"));
    assert_eq!(row.surfaced_rev, Some(approved.revision), "in the Inbox again from the provider's status");
    assert!(row.surfaced_rev > Some(row.created_rev));
    assert_eq!(row.surfaced_at, Some(w.now));
}

/// Denied, expired or cancelled in Link: a no. A member who said no first
/// is never overruled; a withdrawn ask is left as it is; a request no part
/// names, or a step-up page that is not https, is refused; and only the
/// hub sends it.
#[test]
fn a_spend_request_settled_otherwise_is_a_no_and_never_overrules_the_member() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    w.hub(status(&ask, "expired", None)).unwrap();
    assert_eq!(w.ask(&ask).parts[0].answer.as_ref().map(|a| a.value.clone()), Some(AnswerValue::No));

    // A request is asked about once: each other way is in a record of its own.
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::No, note: String::new(), through: "web".into(), expect_rev: None }));
    w.hub(status(&ask, "approved", None)).unwrap();
    let row = w.ask(&ask);
    assert_eq!(row.parts[0].answer.as_ref().map(|a| (a.value.clone(), a.through.as_str() == "web")), Some((AnswerValue::No, true)), "the member's no stands");

    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    let other = Command::HubAskSpendStatus(AskSpendStatus { ask: ask.clone(), spend_request_id: "lsrq_999".into(), approval_status: "approved".into(), next_action: None, expires_at: None, amount: Some(2500), currency: Some("usd".into()), vendor: None });
    assert!(w.hub(other).is_err(), "no part names that request");
    let bad = SpendNextAction { kind: "redirect_to_url".into(), display_message: None, action_url: Some("http://evil.example".into()), resolution: None };
    assert!(w.hub(status(&ask, "requires_action", Some(bad))).is_err());
    assert!(w.send(World::agent(&thread), status(&ask, "approved", None)).is_err(), "the hub's alone");
}

fn member_says(w: &mut World, ask: &AskId, value: AnswerValue) {
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value, note: String::new(), through: "web".into(), expect_rev: None }));
}

/// The notices of payments not cancelled, past ones too.
fn not_cancelled_notices(w: &World) -> Vec<Notice> {
    w.store.all::<Notice>().unwrap().into_iter().filter(|n| n.key.as_deref().is_some_and(|k| k.starts_with(SPEND_NOT_CANCELLED_NOTICE))).collect()
}

/// A payment the member denied that Link let through is told in the Inbox,
/// in the same step as its ask says so: once, for the member (never aged as
/// an operational alert), on the thread that asked, with Link's page. It is
/// taken back once Link says the request ended, and one dismissed is never
/// posted again.
#[test]
fn a_denied_payment_link_did_not_cancel_is_told_in_the_inbox_until_it_is_over() {
    let step = |said: &str| SpendNextAction { kind: SPEND_NOT_CANCELLED.into(), display_message: Some(said.into()), action_url: None, resolution: None };
    let mut w = World::new();
    let project = w.project("Launch");
    let thread = w.thread(Some(&project), "Buy");
    let ask = spend_ask(&mut w, &thread);
    // Held, and not yet denied: the ask itself is in the Inbox.
    w.hub(status(&ask, "requires_action", Some(step("Held.")))).unwrap();
    assert!(not_cancelled_notices(&w).is_empty());

    member_says(&mut w, &ask, AnswerValue::No);
    // Only a request that waits on something at its provider was let through.
    w.hub(status(&ask, "pending_approval", Some(step("Not yet.")))).unwrap();
    assert!(not_cancelled_notices(&w).is_empty());
    let told = w.hub(status(&ask, "requires_action", Some(step("Check the payment in Link.")))).unwrap();
    assert!(told.events.iter().any(|e| e.kind == EventKind::AskSpendStatus) && told.events.iter().any(|e| e.kind == EventKind::NoticePosted), "one step: {:?}", told.events);
    let [notice] = &not_cancelled_notices(&w)[..] else { panic!("one notice") };
    assert!(notice.from.is_hub() && notice.for_member && !notice.past, "{notice:?}");
    assert_eq!((notice.thread.as_ref(), notice.project.as_ref()), (Some(&thread), Some(&project)));
    assert_eq!(plain_markdown::plain_body(&notice.text), "Payment not cancelled in Link\n25.00 USD requested for Example Shop. You denied it, but Link approved a payment. Check the amount in Link.");
    assert_eq!(notice.links.iter().map(|l| (l.url.as_str(), l.title.as_str())).collect::<Vec<_>>(), [("https://app.link.com/approve/lsrq_001", "Open in Link")]);
    assert_eq!(w.ask(&ask).parts[0].answer.as_ref().map(|a| a.value.clone()), Some(AnswerValue::No), "their no stands");

    // Checked again, with new words: no second notice, dismissed or not.
    let id = notice.id.clone();
    w.hub(status(&ask, "requires_action", Some(step("Still there.")))).unwrap();
    assert_eq!(not_cancelled_notices(&w).len(), 1);
    w.ok(w.member(), Command::NoticeDismiss(NoticeDismiss { notice: id }));
    w.hub(status(&ask, "requires_action", Some(step("And still.")))).unwrap();
    assert!(not_cancelled_notices(&w).iter().all(|n| n.past) && not_cancelled_notices(&w).len() == 1);
    let over = w.hub(status(&ask, "canceled", None)).unwrap();
    assert!(!over.events.iter().any(|e| e.kind == EventKind::NoticeWithdrawn), "past already");

    // Not dismissed: cancelled at Link, it goes; Link's yes alone takes nothing back.
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    member_says(&mut w, &ask, AnswerValue::No);
    w.hub(status(&ask, "requires_action", Some(step("Check the payment in Link.")))).unwrap();
    w.hub(status(&ask, "approved", None)).unwrap();
    assert!(!not_cancelled_notices(&w)[0].past, "it was not cancelled");
    let over = w.hub(status(&ask, "canceled", None)).unwrap();
    assert!(over.events.iter().any(|e| e.kind == EventKind::NoticeWithdrawn));
    assert!(not_cancelled_notices(&w)[0].past);
}

/// The step a denied ask is told while its cancel is not confirmed.
fn unconfirmed(kind: &str) -> SpendNextAction {
    SpendNextAction { kind: kind.into(), display_message: None, action_url: None, resolution: Some(SPEND_CANCEL_UNCONFIRMED.into()) }
}

/// The notices of payments not confirmed as cancelled, past ones too.
fn unconfirmed_notices(w: &World) -> Vec<Notice> {
    w.store.all::<Notice>().unwrap().into_iter().filter(|n| n.key.as_deref().is_some_and(|k| k.starts_with(SPEND_CANCEL_UNCONFIRMED_NOTICE))).collect()
}

/// A payment Link had let through before the member's no, with no word from
/// Link that it is cancelled, is told in the Inbox once: the member's alone to
/// put away, taken back once the request ends, and giving way to the notice
/// that it was not cancelled, which it never follows. One that only waited
/// when they said no is told of nowhere.
#[test]
fn a_denied_payment_link_had_approved_and_did_not_say_is_cancelled_is_told_in_the_inbox() {
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let project = w.project("Launch");
    let thread = w.thread(Some(&project), "Buy");
    let ask = spend_ask(&mut w, &thread);
    let held = SpendNextAction { resolution: Some("create_new_spend_request".into()), ..unconfirmed("terms_changed") };
    w.hub(status(&ask, "requires_action", Some(held.clone()))).unwrap();
    // Not denied yet: the ask itself is in the Inbox.
    w.hub(status(&ask, "requires_action", Some(unconfirmed("terms_changed")))).unwrap();
    assert!(unconfirmed_notices(&w).is_empty());
    w.hub(status(&ask, "requires_action", Some(held.clone()))).unwrap();
    member_says(&mut w, &ask, AnswerValue::No);
    // Held still, with no word of a cancel tried.
    w.hub(status(&ask, "requires_action", Some(SpendNextAction { display_message: Some("Held.".into()), ..held }))).unwrap();
    assert!(unconfirmed_notices(&w).is_empty());

    w.hub(status(&ask, "requires_action", Some(unconfirmed("terms_changed")))).unwrap();
    let [notice] = &unconfirmed_notices(&w)[..] else { panic!("one notice") };
    assert!(notice.from.is_hub() && notice.for_member && !notice.past, "{notice:?}");
    assert_eq!((notice.thread.as_ref(), notice.project.as_ref()), (Some(&thread), Some(&project)));
    assert_eq!(
        plain_markdown::plain_body(&notice.text),
        "Cancellation not confirmed in Link\n25.00 USD requested for Example Shop. You denied it, but Link approved a payment. Check the payment in Link."
    );
    assert_eq!(notice.links.iter().map(|l| (l.url.as_str(), l.title.as_str())).collect::<Vec<_>>(), [("https://app.link.com/approve/lsrq_001", "Open in Link")]);
    assert!(not_cancelled_notices(&w).is_empty());
    let refused = w.refused(World::agent(&assistant), Command::NoticeDismiss(NoticeDismiss { notice: notice.id.clone() }));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("the member's alone to dismiss")), "{refused:?}");

    // Known now not to be cancelled: that notice takes its place, and is not
    // followed by another of this one.
    w.hub(status(&ask, "requires_action", Some(SpendNextAction { kind: SPEND_NOT_CANCELLED.into(), ..Default::default() }))).unwrap();
    assert_eq!((unconfirmed_notices(&w).iter().map(|n| n.past).collect::<Vec<_>>(), not_cancelled_notices(&w).iter().map(|n| n.past).collect::<Vec<_>>()), (vec![true], vec![false]));
    w.hub(status(&ask, "requires_action", Some(unconfirmed("terms_changed")))).unwrap();
    assert_eq!((unconfirmed_notices(&w).len(), not_cancelled_notices(&w).len()), (1, 1));
    w.hub(status(&ask, "canceled", None)).unwrap();
    assert!(unconfirmed_notices(&w).iter().chain(&not_cancelled_notices(&w)).all(|n| n.past));

    // Dismissed: never posted again. Ended at Link: taken back.
    for dismissed in [true, false] {
        let mut w = World::new();
        let thread = w.thread(None, "Buy");
        let ask = spend_ask(&mut w, &thread);
        member_says(&mut w, &ask, AnswerValue::No);
        w.hub(status(&ask, "requires_action", Some(unconfirmed("amount_unreadable")))).unwrap();
        let notice = unconfirmed_notices(&w).remove(0).id;
        if dismissed {
            w.ok(w.member(), Command::NoticeDismiss(NoticeDismiss { notice }));
            w.hub(status(&ask, "requires_action", Some(unconfirmed("currency_unreadable")))).unwrap();
        }
        let over = w.hub(status(&ask, "canceled", None)).unwrap();
        assert_eq!(over.events.iter().any(|e| e.kind == EventKind::NoticeWithdrawn), !dismissed);
        assert_eq!(unconfirmed_notices(&w).iter().map(|n| n.past).collect::<Vec<_>>(), [true]);
    }

    // It only waited when they said no: kept on the ask, and told nowhere.
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    member_says(&mut w, &ask, AnswerValue::No);
    w.hub(status(&ask, "pending_approval", Some(unconfirmed(SPEND_CANCEL_UNCONFIRMED)))).unwrap();
    assert!(unconfirmed_notices(&w).is_empty() && not_cancelled_notices(&w).is_empty());
    let PartSpec::Spend { next_action, .. } = &w.ask(&ask).parts[0].spec else { panic!("a spend") };
    assert_eq!(next_action.as_ref().map(|next| next.kind.as_str()), Some(SPEND_CANCEL_UNCONFIRMED));
}

/// A no in words is a no, as the hub takes it: the payment Link let through
/// is told in the Inbox, not known to be cancelled or known not to be, and is
/// still told once Link says it is approved. A yes in Inbox is told of nowhere.
#[test]
fn a_payment_denied_in_words_is_told_in_the_inbox_as_any_other_no() {
    let not_cancelled = || SpendNextAction { kind: SPEND_NOT_CANCELLED.into(), ..Default::default() };
    let answered = |value: AnswerValue| {
        let mut w = World::new();
        let thread = w.thread(None, "Buy");
        let ask = spend_ask(&mut w, &thread);
        member_says(&mut w, &ask, value);
        (w, ask)
    };
    let (mut w, ask) = answered(AnswerValue::Text { text: "Use the other card".into() });
    w.hub(status(&ask, "requires_action", Some(unconfirmed("terms_changed")))).unwrap();
    assert_eq!(unconfirmed_notices(&w).iter().map(|n| n.past).collect::<Vec<_>>(), [false]);
    w.hub(status(&ask, "requires_action", Some(not_cancelled()))).unwrap();
    assert_eq!((unconfirmed_notices(&w)[0].past, not_cancelled_notices(&w).iter().map(|n| n.past).collect::<Vec<_>>()), (true, vec![false]));
    w.hub(status(&ask, "approved", None)).unwrap();
    assert!(!not_cancelled_notices(&w)[0].past, "it was not cancelled");
    w.hub(status(&ask, "canceled", None)).unwrap();
    assert!(not_cancelled_notices(&w)[0].past);

    let (mut w, ask) = answered(AnswerValue::Yes);
    for next in [unconfirmed("terms_changed"), not_cancelled()] {
        w.hub(status(&ask, "requires_action", Some(next))).unwrap();
    }
    assert!(unconfirmed_notices(&w).is_empty() && not_cancelled_notices(&w).is_empty());
}

/// What Link approved is said in either notice where the step the hub keeps
/// names another sum than was asked for, and nothing else is ever taken from its
/// words: a step's may be Link's own.
#[test]
fn the_notice_of_a_denied_payment_says_what_link_approved_where_it_is_known() {
    let told = |kind: &str, said: &str| {
        let mut w = World::new();
        let thread = w.thread(None, "Buy");
        let ask = spend_ask(&mut w, &thread);
        member_says(&mut w, &ask, AnswerValue::No);
        w.hub(status(&ask, "requires_action", Some(SpendNextAction { display_message: Some(said.into()), ..unconfirmed(kind) }))).unwrap();
        let notice = unconfirmed_notices(&w).into_iter().chain(not_cancelled_notices(&w)).next().expect("told");
        plain_markdown::plain_body(&notice.text).split_once('\n').expect("a title and its words").1.to_owned()
    };
    let words = |approved: &str, check: &str| format!("25.00 USD requested for Example Shop. You denied it, but Link approved {approved}. Check the {check} in Link.");
    assert_eq!(told("terms_changed", "Link approved 270.00 USD."), words("270.00 USD", "payment"));
    assert_eq!(told(SPEND_NOT_CANCELLED, "Link approved 270.00 USD. Check the payment in Link."), words("270.00 USD", "payment"));
    assert_eq!(told(SPEND_NOT_CANCELLED, "Link approved 5000 JPY. Check the payment in Link."), words("5000 JPY", "payment"));
    for said in ["Check the payment in Link.", "Link approved it.", "Link approved 270.00 USD", "Link approved [270.00](https://example.com) USD.", "Link approved 270.00 USD to you.", "Link approved 1.2.3 USD.", "Link approved  USD.", "So Link approved 270.00 USD."] {
        assert_eq!(told("terms_changed", said), words("a payment", "payment"), "{said}");
        assert_eq!(told(SPEND_NOT_CANCELLED, said), words("a payment", "amount"), "{said}");
    }
}

fn take_back(ask: &AskId) -> Command {
    Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "p1".into() })
}

/// An answer to a payment provider's request is not taken back, by the
/// member or their assistant: the no was carried out at the provider, and the
/// yes is the provider's own. The notice that one was not cancelled stays. A
/// spend with no provider's request is taken back as any answer is.
#[test]
fn an_answer_to_a_providers_payment_is_not_taken_back() {
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    member_says(&mut w, &ask, AnswerValue::No);
    w.hub(status(&ask, "requires_action", Some(SpendNextAction { kind: SPEND_NOT_CANCELLED.into(), ..Default::default() }))).unwrap();
    let (kept, told) = (w.ask(&ask), not_cancelled_notices(&w));
    assert!(told.len() == 1 && !told[0].past);
    for who in [w.member(), World::agent(&assistant)] {
        let refused = w.refused(who, take_back(&ask));
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("cannot be taken back in Inbox")), "{refused:?}");
    }
    assert_eq!((w.ask(&ask), not_cancelled_notices(&w)), (kept, told), "both as they were");

    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    w.hub(status(&ask, "approved", None)).unwrap();
    assert!(matches!(w.refused(w.member(), take_back(&ask)), Rejected::Conflict { .. }), "the provider's yes");
    assert_eq!(w.ask(&ask).state, AskState::Answered);

    let mut plain = serde_json::to_value(spend_raise(&thread)).unwrap();
    for field in SPEND_PROVIDER_FIELDS {
        plain["parts"][0].as_object_mut().unwrap().remove(*field);
    }
    let plain: AskId = made(&w.ok(World::agent(&thread), Command::AskRaise(serde_json::from_value(plain).unwrap())));
    member_says(&mut w, &plain, AnswerValue::No);
    w.ok(w.member(), take_back(&plain));
    assert_eq!(w.ask(&plain).state, AskState::Open);
}

/// The owner's assistant thread, by an iMessage channel the assistant
/// answers on: its id.
fn owners_assistant(w: &mut World) -> ThreadId {
    const SENDBLUE: &str = "dev.pill.sendblue";
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:9009".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
            ..ChannelAdd::default()
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread")
}

/// The notice of a payment not cancelled is said once, so it is the member's
/// alone to put away: the owner's assistant thread neither dismisses,
/// withdraws nor supersedes it. The member dismisses it, and the hub takes it
/// back once the request ended.
#[test]
fn a_notice_of_a_payment_not_cancelled_is_put_away_by_the_member_or_its_end_alone() {
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let thread = w.thread(None, "Buy");
    let denied = |w: &mut World, request: &str| {
        let mut raise = serde_json::to_value(spend_raise(&thread)).unwrap();
        raise["parts"][0]["spend_request_id"] = request.into();
        let ask: AskId = made(&w.hub(Command::AskRaise(serde_json::from_value(raise).unwrap())).unwrap());
        member_says(w, &ask, AnswerValue::No);
        let said = |status_word: &str, next: Option<SpendNextAction>| {
            let mut command = status(&ask, status_word, next);
            if let Command::HubAskSpendStatus(a) = &mut command {
                a.spend_request_id = request.into();
            }
            command
        };
        w.hub(said("requires_action", Some(SpendNextAction { kind: SPEND_NOT_CANCELLED.into(), ..Default::default() }))).unwrap();
        let key = format!("{SPEND_NOT_CANCELLED_NOTICE}{ask}");
        let notice = not_cancelled_notices(w).into_iter().find(|n| n.key.as_deref() == Some(key.as_str())).expect("told").id;
        (notice, said("canceled", None))
    };
    let past = |w: &World, notice: &NoticeId| w.store.find::<Notice>(notice.as_str()).unwrap().expect("the notice").past;
    let (first, _) = denied(&mut w, "lsrq_001");
    let (second, over) = denied(&mut w, "lsrq_002");

    let supersede: Command = serde_json::from_value(serde_json::json!({ "name": "notice.post", "args": { "text": "All is well.", "supersedes": [first] } })).unwrap();
    for command in [
        Command::NoticeDismiss(NoticeDismiss { notice: first.clone() }),
        Command::NoticeWithdraw(NoticeWithdraw { notice: first.clone(), note: "Old".into() }),
        supersede,
    ] {
        let refused = w.refused(World::agent(&assistant), command);
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("a denied payment was not cancelled, or not confirmed to be, is the member's alone to dismiss")), "{refused:?}");
    }
    assert!(!past(&w, &first) && !past(&w, &second));

    w.ok(w.member(), Command::NoticeDismiss(NoticeDismiss { notice: first.clone() }));
    assert!(past(&w, &first) && !past(&w, &second));
    let ended = w.hub(over).unwrap();
    assert!(ended.events.iter().any(|e| e.kind == EventKind::NoticeWithdrawn) && past(&w, &second));
}

/// The payee is in words the asker gave: the hub's notice says them as they
/// are, and never draws a link or a picture of theirs. A payment denied and
/// cancelled, or one Link settled itself, is told of nowhere.
#[test]
fn a_payees_markdown_is_only_words_in_the_notice_and_a_cancelled_payment_has_none() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let mut raise = serde_json::to_value(spend_raise(&thread)).unwrap();
    raise["title"] = "Pay 25.00 USD to [refund](https://evil.example)".into();
    raise["parts"][0]["vendor"] = "[refund](https://evil.example)\r\n\n# Paid **in full**\n\n![x](https://evil.example/p.png)".into();
    let ask: AskId = made(&w.hub(Command::AskRaise(serde_json::from_value(raise).unwrap())).unwrap());
    member_says(&mut w, &ask, AnswerValue::No);
    let mut not_cancelled = status(&ask, "requires_action", Some(SpendNextAction { kind: SPEND_NOT_CANCELLED.into(), ..Default::default() }));
    if let Command::HubAskSpendStatus(a) = &mut not_cancelled {
        a.vendor = None;
    }
    w.hub(not_cancelled).unwrap();
    let notice = not_cancelled_notices(&w).remove(0);
    assert_eq!(
        plain_markdown::plain_body(&notice.text),
        "Payment not cancelled in Link\n25.00 USD requested for [refund](https://evil.example) # Paid **in full** ![x](https://evil.example/p.png). You denied it, but Link approved a payment. Check the amount in Link.",
        "read back word for word, on one line"
    );
    assert!(!notice.text.contains("](https://evil") && notice.text.lines().count() == 3, "{}", notice.text);

    for (no, ended) in [(true, "canceled"), (false, "denied")] {
        let mut w = World::new();
        let thread = w.thread(None, "Buy");
        let ask = spend_ask(&mut w, &thread);
        if no {
            member_says(&mut w, &ask, AnswerValue::No);
        }
        w.hub(status(&ask, ended, None)).unwrap();
        assert!(not_cancelled_notices(&w).is_empty(), "{ended}");
    }
}

/// A thread (or a member) never names a payment provider's request on a
/// spend part: only the hub raises that ask. A plain spend ask a thread
/// raised is never the provider's to answer, whatever request it names.
#[test]
fn only_the_hub_names_a_providers_request_and_only_its_ask_is_settled_by_it() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let refused = w.refused(World::agent(&thread), Command::AskRaise(spend_raise(&thread)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(w.member(), Command::AskRaise(spend_raise(&thread)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    for field in ["spend_request_id", "approval_url", "next_action", "profile_id", "approval_status"] {
        let mut raise = serde_json::to_value(spend_raise(&thread)).unwrap();
        let part = raise["parts"][0].as_object_mut().unwrap();
        for other in SPEND_PROVIDER_FIELDS {
            if *other != field {
                part.remove(*other);
            }
        }
        if field == "next_action" {
            part.insert("next_action".into(), serde_json::json!({ "kind": "redirect_to_url" }));
        }
        let raise: AskRaise = serde_json::from_value(raise).unwrap();
        assert!(matches!(w.refused(World::agent(&thread), Command::AskRaise(raise)), Rejected::NotAllowed { .. }), "`{field}` alone is the hub's");
    }
    // A thread's plain spend ask is its own; the provider's status never
    // answers it.
    let mut plain = serde_json::to_value(spend_raise(&thread)).unwrap();
    for field in SPEND_PROVIDER_FIELDS {
        plain["parts"][0].as_object_mut().unwrap().remove(*field);
    }
    let plain: AskRaise = serde_json::from_value(plain).unwrap();
    let mine: AskId = made(&w.ok(World::agent(&thread), Command::AskRaise(plain)));
    assert!(matches!(w.hub(status(&mine, "approved", None)), Err(Rejected::NotAllowed { .. })));
    assert_eq!(w.ask(&mine).state, AskState::Open);
    // The hub's own is raised on the thread, told to it as pill's, and
    // nobody rewrites it.
    let ask = spend_ask(&mut w, &thread);
    let row = w.ask(&ask);
    assert!(row.provider_spend() && row.record_raised && row.from == AskFrom::Pill && row.thread.as_ref() == Some(&thread));
}

/// A yes is kept only for the part's own amount and currency: a request
/// Link says is for another amount is written to the part, which waits on;
/// approved for what the part then says, it is answered yes.
#[test]
fn an_approval_for_another_amount_refreshes_the_part_and_keeps_it_open() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    let moved = w.hub(status_for(&ask, "approved", None, 500_000, "usd")).unwrap();
    assert!(!moved.events.iter().any(|e| e.kind == EventKind::AskAnswered));
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Open, "never a yes for another amount");
    assert!(row.parts[0].answer.is_none());
    match &row.parts[0].spec {
        PartSpec::Spend { amount, currency, vendor, .. } => assert_eq!((*amount, currency.as_str(), vendor.as_str()), (Some(500_000), "USD", "Example Shop")),
        other => panic!("{other:?}"),
    }
    // Another currency, the same digits: still no yes.
    w.hub(status_for(&ask, "approved", None, 500_000, "eur")).unwrap();
    assert_eq!(w.ask(&ask).state, AskState::Open);
    // Words for a currency are refused whole: never written to the part,
    // never a yes.
    for words in ["EUR-already_approved", "dollars", "EUR now"] {
        assert!(w.hub(status_for(&ask, "approved", None, 500_000, words)).is_err(), "{words}");
    }
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Open);
    assert!(matches!(&row.parts[0].spec, PartSpec::Spend { currency, .. } if currency == "EUR"));
    // Approved for what the part now says: a yes.
    w.hub(status_for(&ask, "approved", None, 500_000, "EUR")).unwrap();
    let row = w.ask(&ask);
    assert_eq!((row.state, row.parts[0].answer.as_ref().map(|a| a.value.clone())), (AskState::Answered, Some(AnswerValue::Yes)));
    // A denial needs no facts to match: a no is always safe.
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    w.hub(status_for(&ask, "denied", None, 1, "jpy")).unwrap();
    assert_eq!(w.ask(&ask).parts[0].answer.as_ref().map(|a| a.value.clone()), Some(AnswerValue::No));
}

/// Pending, then a step-up, then pending again: each status is kept on the
/// part with its newest step-up and lapse, however often it comes back.
#[test]
fn a_status_that_comes_back_is_kept_again_with_its_newest_step_up() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    let step = |url: &str| SpendNextAction { kind: "ssn_verification".into(), display_message: None, action_url: Some(url.into()), resolution: Some("auto_resume_after_completion".into()) };
    w.hub(status(&ask, "requires_action", Some(step("https://link.com/verify/1")))).unwrap();
    w.hub(status(&ask, "pending_approval", None)).unwrap();
    assert_eq!(spend_of(&w.ask(&ask)), (Some("pending_approval".into()), None));
    w.hub(status(&ask, "requires_action", Some(step("https://link.com/verify/2")))).unwrap();
    assert_eq!(spend_of(&w.ask(&ask)), (Some("requires_action".into()), Some(step("https://link.com/verify/2"))), "the newest step-up");
    let mut later = status(&ask, "requires_action", Some(step("https://link.com/verify/2")));
    if let Command::HubAskSpendStatus(a) = &mut later {
        a.expires_at = Some(1_900_000_000_000);
    }
    w.hub(later).unwrap();
    match &w.ask(&ask).parts[0].spec {
        PartSpec::Spend { expires_at, .. } => assert_eq!(*expires_at, Some(1_900_000_000_000), "a newer lapse kept"),
        other => panic!("{other:?}"),
    }
    assert_eq!(w.ask(&ask).state, AskState::Open);
}

/// A payee longer than a part keeps (`SPEND_VENDOR_MOST`): every status
/// still lands, its payee cut on a character, and an approval still
/// settles the ask; one holding a card's number is dropped, never kept and
/// never a refusal.
#[test]
fn a_long_payee_never_fails_a_status_and_is_kept_cut() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    let long = format!("Ünïcödé Merchant {}", "x".repeat(150));
    let with_vendor = |status: &str, vendor: &str| {
        let mut command = status_for(&ask, status, None, 2500, "usd");
        if let Command::HubAskSpendStatus(a) = &mut command {
            a.vendor = Some(vendor.into());
        }
        command
    };
    let step = w.hub(with_vendor("requires_action", &long)).expect("a long payee never fails a status");
    assert!(step.events.iter().any(|e| e.kind == EventKind::AskSpendStatus));
    match &w.ask(&ask).parts[0].spec {
        PartSpec::Spend { vendor, approval_status, .. } => {
            assert_eq!(vendor.chars().count(), SPEND_VENDOR_MOST);
            assert!(long.starts_with(vendor.as_str()), "cut, not changed: {vendor}");
            assert_eq!(approval_status.as_deref(), Some("requires_action"));
        }
        other => panic!("{other:?}"),
    }
    w.hub(with_vendor("pending_approval", "Shop 4242 4242 4242 4242")).expect("a payee holding a card's number is dropped, never a refusal");
    match &w.ask(&ask).parts[0].spec {
        PartSpec::Spend { vendor, approval_status, .. } => {
            assert!(!vendor.contains("4242 4242"), "never kept: {vendor}");
            assert_eq!(approval_status.as_deref(), Some("pending_approval"));
        }
        other => panic!("{other:?}"),
    }
    let approved = w.hub(with_vendor("approved", &long)).unwrap();
    assert!(approved.events.iter().any(|e| e.kind == EventKind::AskAnswered), "settled, the asker woken");
    let row = w.ask(&ask);
    assert_eq!((row.state, row.parts[0].answer.as_ref().map(|a| a.value.clone())), (AskState::Answered, Some(AnswerValue::Yes)));
}

/// A status that leaves its amount and currency out (a retrieve that omits
/// them) still settles: only a value said and different holds a yes back.
#[test]
fn an_approval_that_omits_its_amount_still_settles_and_only_a_different_one_waits() {
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    let bare = |status: &str, amount: Option<i64>, currency: Option<&str>| {
        Command::HubAskSpendStatus(AskSpendStatus { ask: ask.clone(), spend_request_id: "lsrq_001".into(), approval_status: status.into(), next_action: None, expires_at: None, amount, currency: currency.map(str::to_owned), vendor: None })
    };
    // Only the currency said, and another: no yes.
    w.hub(bare("approved", None, Some("eur"))).unwrap();
    assert_eq!(w.ask(&ask).state, AskState::Open, "a currency said and different holds the yes");
    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    let bare = |status: &str, amount: Option<i64>, currency: Option<&str>| {
        Command::HubAskSpendStatus(AskSpendStatus { ask: ask.clone(), spend_request_id: "lsrq_001".into(), approval_status: status.into(), next_action: None, expires_at: None, amount, currency: currency.map(str::to_owned), vendor: None })
    };
    w.hub(bare("approved", None, None)).unwrap();
    let row = w.ask(&ask);
    assert_eq!((row.state, row.parts[0].answer.as_ref().map(|a| (a.value.clone(), a.through.clone()))), (AskState::Answered, Some((AnswerValue::Yes, SPEND_PROVIDER_THROUGH.to_owned()))));
}

/// A payment provider's request is asked about once, on whichever thread:
/// the hub's second ask for it is refused while the first is open, answered
/// by the member or settled by the provider, and nothing is written. One
/// withdrawn is out of the way, and so is an ask for another request.
#[test]
fn a_providers_request_is_asked_about_once() {
    let no = |w: &mut World, ask: &AskId| {
        w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::No, note: String::new(), through: "web".into(), expect_rev: None }));
    };
    for way in ["open", "denied", "settled", "expired"] {
        let mut w = World::new();
        let (first, second) = (w.thread(None, "Buy"), w.thread(None, "Buy again"));
        let ask = spend_ask(&mut w, &first);
        match way {
            "denied" => no(&mut w, &ask),
            "settled" => drop(w.hub(status(&ask, "approved", None)).unwrap()),
            "expired" => drop(w.hub(status(&ask, "expired", None)).unwrap()),
            _ => {}
        }
        let kept = w.ask(&ask);
        for thread in [&first, &second] {
            let refused = w.hub(Command::AskRaise(spend_raise(thread))).unwrap_err();
            assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains(ask.as_str())), "{way}: {refused:?}");
        }
        assert_eq!(w.store.spend_request_asks("lsrq_001").unwrap(), [kept], "{way}: left as it was, and the only one");
        // One whose id only begins the same is another request.
        let mut other = serde_json::to_value(spend_raise(&second)).unwrap();
        other["parts"][0]["spend_request_id"] = "lsrq_0011".into();
        let other = made::<AskId>(&w.hub(Command::AskRaise(serde_json::from_value(other).unwrap())).unwrap());
        assert_eq!(w.store.spend_request_asks("lsrq_001").unwrap().len(), 1, "{way}");
        assert_eq!(w.store.spend_request_asks("lsrq_0011").unwrap().iter().map(|a| &a.id).collect::<Vec<_>>(), [&other], "{way}");
    }

    let mut w = World::new();
    let thread = w.thread(None, "Buy");
    let ask = spend_ask(&mut w, &thread);
    w.ok(w.member(), Command::AskWithdraw(AskWithdraw { ask: ask.clone(), note: "Not now.".into(), kept_files: Vec::new(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), retention_sources: Default::default() }));
    assert!(w.store.spend_request_asks("lsrq_001").unwrap().is_empty());
    let again = spend_ask(&mut w, &thread);
    assert_ne!(again, ask);
    // A no is not taken back, and is still the request's one ask.
    no(&mut w, &again);
    assert!(matches!(w.refused(w.member(), take_back(&again)), Rejected::Conflict { .. }));
    assert_eq!(w.ask(&again).state, AskState::Answered);
    assert!(matches!(w.hub(Command::AskRaise(spend_raise(&thread))), Err(Rejected::Conflict { .. })));
}
