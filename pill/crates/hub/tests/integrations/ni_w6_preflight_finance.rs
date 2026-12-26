//! NI-W6 on the hub: live signatures and financial changes (through a program
//! or a provider's own hosted server) held behind a
//! member's pre-flight yes, used once (never replayed, even by a call made
//! at the same moment), journals balanced or refused, and the outward
//! action the yes recorded brought up to date with the provider's ids; a
//! DocuSign envelope sent under one followed by outbound polling to its end
//! (ledger, outward action, one notice) and read by the member's app
//! (`deliverables.signature_status`).
//!
//! Run with `cargo nextest run -p pill-hub --test integrations ni_w6_preflight_finance::`.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use pill_hub::integrations::docusign_envelopes::{self, Envelope, EnvelopeReader, EnvelopeStatus};
use pill_hub::integrations::preflight::{self, Gate};
use pill_proto::{Actor, Applied, Ask, AskId, MemberId, Notice, OutwardAction, OutwardActionStatus, Output, PartSpec, Rejected, ThreadId};
use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, IntegrationRunOutput, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{IdGen, NodeId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
/// DocuSign's floor between two reads of one envelope, and Pill's margin.
const GAP: i64 = docusign_envelopes::MIN_POLL_GAP_MS;
const CONTEXT: &str = "The agent wants to make a change outside Pill that cannot be taken back; approving lets it make exactly this change once, declining stops it.";

struct World {
    hub: pill_hub::Hub,
    owner: MemberId,
    thread: ThreadId,
    member: Client,
    data: std::path::PathBuf,
    _scratch: Scratch,
}

async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.clients = Some("127.0.0.1:0".into());
    // A hub that takes secret leases (NI-W4), so one given with a held call is
    // refused for being held, not for leases being off.
    config.features_override = Some("vault_lease".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let as_member = Actor::Member { member: owner.clone() };
    hub.way.send(as_member.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
    let made = hub.way.send(as_member, None, "thread.create", json!({ "title": "Close the books", "harness": "a-harness" }), vec![]).await.unwrap();
    let thread = match made.output {
        Output::Created { row, .. } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    World { hub, owner, thread, member, data, _scratch: scratch }
}

impl World {
    fn as_member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    fn agent(&self) -> Actor {
        Actor::Thread { thread: self.thread.clone() }
    }

    async fn send(&self, actor: Actor, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(actor, None, name, args, vec![]).await
    }

    /// A pre-flight raised by `actor` on the thread and answered yes by the member.
    async fn approved(&self, actor: Actor, part: Value) -> AskId {
        let raised = self.send(actor, "ask.raise", json!({ "thread": self.thread, "title": "Go ahead?", "context": CONTEXT, "blocking": false, "parts": [part] })).await.expect("raised");
        let ask = match raised.output {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        };
        self.send(self.as_member(), "ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" })).await.expect("answered");
        ask
    }

    async fn ask(&self, ask: &AskId) -> Ask {
        let id = ask.clone();
        self.hub.record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap()
    }

    async fn outward(&self, id: &pill_proto::OutwardActionId) -> OutwardAction {
        let id = id.clone();
        self.hub.record.read(move |store| store.find::<OutwardAction>(id.as_str())).await.unwrap().expect("the outward action")
    }

    async fn notices(&self) -> Vec<Notice> {
        self.hub.record.read(|store| store.all::<Notice>()).await.unwrap()
    }

    fn app(&mut self, args: Value) -> Result<Value, String> {
        self.member.try_get("read", json!({ "name": "deliverables.signature_status", "args": args })).map_err(|refused| refused.to_string())
    }
}

fn argv(words: &str) -> Vec<String> {
    words.split_whitespace().map(str::to_owned).collect()
}

fn held(gate: Gate) -> preflight::Need {
    match gate {
        Gate::Held(need) => need,
        Gate::Pass => panic!("passed"),
    }
}

fn stamped(ask: &Ask) -> Option<pill_proto::OutwardActionId> {
    match &ask.parts[0].spec {
        PartSpec::PreflightApproval { outward_action_id, .. } => outward_action_id.clone(),
        other => panic!("{other:?}"),
    }
}

fn charge_part() -> Value {
    json!({ "kind": "preflight_approval", "action": "Charge order 1042", "target": "Acme Corp", "undo": "Refund it", "category": "finance", "integration_id": "stripe",
            "line_items": [{ "description": "Order 1042", "amount": 4900 }], "totals": { "currency": "usd", "total": 4900 }, "outward_kind": "payment" })
}

fn journal_part(credit: i64) -> Value {
    json!({ "kind": "preflight_approval", "action": "Post the December accrual journal", "target": "Bigcapital books", "undo": "Reverse it with a journal", "category": "finance", "integration_id": "bigcapital",
            "line_items": [{ "description": "Accrued revenue", "account": "1200", "debit": 25000 }, { "description": "Revenue", "account": "4000", "credit": credit }],
            "totals": { "currency": "USD", "debit_total": 25000, "credit_total": credit } })
}

/// Reads and drafts pass unheld; a live charge is refused until the member
/// says yes, then goes once: its yes is used, its outward action updated. A
/// refund, whose currency is its charge's and nowhere in the call, never goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stripe_charge_waits_on_a_yes_used_once_and_logs_its_outward_action() {
    let w = world("ni-w6-stripe").await;
    assert_eq!(preflight::classify_cli("stripe", &argv("refunds list --limit 5")), Gate::Pass);
    assert_eq!(preflight::classify_cli("stripe", &argv("get /v1/balance")), Gate::Pass);
    let charge = argv("charges create --customer cus_1 --amount 4900 --currency usd");
    let call = preflight::Call::Cli(&charge);
    let need = held(preflight::classify_cli("stripe", &charge));

    // No approval: refused, saying how to ask.
    let refused = preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call).await.unwrap_err();
    assert!(refused.contains("preflight_approval") && refused.contains("stripe"), "{refused}");

    let ask = w.approved(w.agent(), charge_part()).await;
    let oac = stamped(&w.ask(&ask).await).expect("the yes recorded an outward action");
    assert_eq!(w.outward(&oac).await.status, OutwardActionStatus::Open);

    // Another amount than the approved one never spends it.
    let more = argv("charges create --customer cus_1 --amount 9900 --currency usd");
    assert!(preflight::claim(&w.hub.record, &w.thread, need.clone(), None, preflight::Call::Cli(&more)).await.unwrap_err().contains("not the approved"));
    // Nor does one that names no currency.
    let unsaid = argv("charges create --customer cus_1 --amount 4900");
    assert!(preflight::claim(&w.hub.record, &w.thread, need.clone(), None, preflight::Call::Cli(&unsaid)).await.unwrap_err().contains("proves which currency"));
    assert!(w.ask(&ask).await.parts[0].answer.as_ref().unwrap().used.is_none());
    let claimed = preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call).await.expect("claimed");
    assert_eq!((claimed.ask.clone(), claimed.outward_action_id.clone()), (ask.clone(), Some(oac.clone())));
    assert!(w.ask(&ask).await.parts[0].answer.as_ref().unwrap().used.is_some(), "told to the record as used first");

    // Single use: the same yes never rides a second call.
    let again = preflight::claim(&w.hub.record, &w.thread, need, None, call).await.unwrap_err();
    assert!(again.contains("already used"), "{again}");

    let out = "{\n  \"id\": \"ch_3PabcdEFGH12345678\",\n  \"object\": \"charge\",\n  \"status\": \"succeeded\"\n}";
    let updated = preflight::enrich(&w.hub.record, &claimed, &preflight::extract(out), preflight::Ended::Done).await;
    assert_eq!(updated, Some(oac.clone()));
    let row = w.outward(&oac).await;
    assert_eq!(row.status, OutwardActionStatus::Resolved);
    assert!(row.references.iter().any(|r| r == "ch_3PabcdEFGH12345678") && row.references.iter().any(|r| r == "USD 49.00"), "{:?}", row.references);
    assert_eq!(row.counterparty, "Acme Corp");

    // A refund never goes, on a yes of its own, whatever currency it names.
    let mut back = charge_part();
    back["action"] = json!("Refund order 1042");
    let given = w.approved(w.agent(), back).await;
    for words in ["refunds create --charge ch_1 --amount 4900", "refunds create --charge ch_1 --amount 4900 --currency usd"] {
        let refund = argv(words);
        let need = held(preflight::classify_cli("stripe", &refund));
        assert!(preflight::claim(&w.hub.record, &w.thread, need, None, preflight::Call::Cli(&refund)).await.unwrap_err().contains("hosted server"), "{words}");
    }
    assert!(w.ask(&given).await.parts[0].answer.as_ref().unwrap().used.is_none(), "a refused call never spends the yes");
}

/// Two calls at the same moment on one yes: exactly one goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_calls_never_replay_one_yes() {
    let w = world("ni-w6-concurrent").await;
    w.approved(w.agent(), charge_part()).await;
    let charge = argv("charges create --customer cus_1 --amount 4900 --currency usd");
    let need = held(preflight::classify_cli("stripe", &charge));
    let call = preflight::Call::Cli(&charge);
    let (a, b) = tokio::join!(preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call), preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call));
    assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1, "{a:?} / {b:?}");
}

/// A journal out of balance is refused whatever the yes; a balanced one
/// goes, and an approval that named no `outward_kind` gets one recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unbalanced_journal_is_refused_and_a_balanced_one_is_logged() {
    let w = world("ni-w6-journal").await;
    let journal = argv("journals create --date 2026-12-01 --entry 12:250.00: --entry 45::250.00 --publish");
    let call = preflight::Call::Cli(&journal);
    let need = held(preflight::classify_cli("bigcapital", &journal));
    assert!(need.journal);
    assert_eq!(preflight::classify_cli("bigcapital", &argv("journals create --date 2026-12-01 --entry 12:250.00: --publish --dry-run")), Gate::Pass);
    assert_eq!(preflight::classify_cli("bigcapital", &argv("journals create --date 2026-12-01 --entry 12:250.00:")), Gate::Pass);

    let off = w.approved(w.agent(), journal_part(24_000)).await;
    let refused = preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call).await.unwrap_err();
    assert!(refused.contains("out of balance"), "{refused}");
    assert!(w.ask(&off).await.parts[0].answer.as_ref().unwrap().used.is_none(), "a refused call never spends the yes");

    let even = w.approved(w.agent(), journal_part(25_000)).await;
    // Entries other than the approved lines: refused, nothing spent.
    let other = argv("journals create --entry 12:900.00: --entry 45::900.00 --publish");
    assert!(preflight::claim(&w.hub.record, &w.thread, need.clone(), None, preflight::Call::Cli(&other)).await.unwrap_err().contains("entries"));
    let claimed = preflight::claim(&w.hub.record, &w.thread, need, None, call).await.expect("balanced");
    assert_eq!(claimed.ask, even);
    assert!(claimed.outward_action_id.is_none());
    let made = preflight::enrich(&w.hub.record, &claimed, &preflight::extract("Created.\n{\"id\": 812, \"journal_number\": \"MJ-12\"}"), preflight::Ended::Done).await.expect("recorded");
    let row = w.outward(&made).await;
    assert_eq!((row.kind.as_str(), row.status), ("payment", OutwardActionStatus::Resolved));
    assert!(row.references.iter().any(|r| r == "812") && row.references.iter().any(|r| r == "MJ-12") && row.references.iter().any(|r| r == "USD 250.00"), "{:?}", row.references);
}

/// Xero: drafts pass; a void is held and, once made, cancels its outward
/// action; a failed call is said as not completed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn xero_drafts_pass_and_a_void_cancels_its_outward_action() {
    let w = world("ni-w6-xero").await;
    assert_eq!(preflight::classify_remote("xero", "create_invoice", &json!({ "Invoices": [{ "Status": "DRAFT" }] })), Gate::Pass);
    assert_eq!(preflight::classify_remote("xero", "list_invoices", &json!({})), Gate::Pass);
    let void_args = json!({ "InvoiceNumber": "INV-0042" });
    let need = held(preflight::classify_remote("xero", "void_invoice", &void_args));
    let part = json!({ "kind": "preflight_approval", "action": "Void invoice INV-0042", "target": "INV-0042 for Acme Corp", "undo": "Raise a new invoice", "category": "finance", "integration_id": "xero",
                       "totals": { "currency": "GBP", "total": 120000 }, "outward_kind": "invoice" });
    let ask = w.approved(w.agent(), part).await;
    let oac = stamped(&w.ask(&ask).await).unwrap();
    let claimed = preflight::claim(&w.hub.record, &w.thread, need, None, preflight::Call::Remote(&void_args)).await.expect("claimed");
    let answer = json!({ "result": { "content": [{ "type": "text", "text": "{\"Invoices\":[{\"InvoiceID\":\"aaa\",\"InvoiceNumber\":\"INV-0042\",\"Status\":\"VOIDED\"}]}" }] } });
    let (text, failed) = preflight::mcp_answer_text(&answer);
    assert!(!failed);
    preflight::enrich(&w.hub.record, &claimed, &preflight::extract(&text), preflight::Ended::Done).await;
    let row = w.outward(&oac).await;
    assert_eq!(row.status, OutwardActionStatus::Cancelled);
    assert!(row.references.iter().any(|r| r == "INV-0042"), "{:?}", row.references);
    let (_, failed) = preflight::mcp_answer_text(&json!({ "result": { "isError": true, "content": [] } }));
    assert!(failed);
}

/// Stripe's, PandaDoc's, PayPal's, Mercury's, Ramp's and Brex's own hosted
/// servers: a read, and a draft where the server keeps one, pass; a tool Pill
/// does not know is held; a change is held until a yes that fits it, two at
/// the same moment ride one yes once, and its outward action is brought up to
/// date with the provider's id, the amount and who it was for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_hosted_finance_and_signature_server_waits_on_a_yes_used_once() {
    let w = world("ni-w6-hosted").await;
    let finance = |integration: &str, action: &str, facts: Value, total: Option<i64>| json!({ "kind": "preflight_approval", "action": action, "target": "Acme Corp", "undo": "Ask the provider to reverse it", "category": "finance", "integration_id": integration,
        "facts": facts, "totals": { "currency": "USD", "total": total }, "outward_kind": "payment" });
    // The document's text, kept by the hub and committed as the thread's own.
    const NDA: &str = "# NDA\n\nBetween Acme and Dana.";
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let kept = pill_hub::attachments::keep_bytes(&stores, NDA.as_bytes(), Some("nda.txt"), &pill_hub::attachments::Sender::Owner, T0, 1 << 20).expect("kept");
    let registered = w.send(w.agent(), "deliverable.register", json!({ "name": "NDA.txt", "media_type": "text/plain", "source": { "kind": "provider", "provider": "pandadoc", "external_id": "doc-1" } })).await.expect("registered");
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: nda, .. } } = registered.output else { panic!("{:?}", registered.output) };
    let committed = w.send(w.agent(), "deliverable.commit_revision", json!({ "deliverable": nda, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As sent" })).await.expect("committed");
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } = committed.output else { panic!("{:?}", committed.output) };
    let signature = json!({ "kind": "preflight_approval", "action": "Send the NDA for signature", "target": "Acme Corp", "undo": "Void the document", "category": "signature", "integration_id": "dev.pill.pandadoc",
        "facts": [{ "label": "Document ID", "value": "doc-1" }, { "label": "Content date modified", "value": "2026-12-25T10:00:00Z" }], "deliverables": [{ "deliverable": nda, "revision": revision, "title": "NDA.txt" }], "signers": [{ "name": "Dana", "email": "dana@example.com", "order": 1 }], "outward_kind": "signature" });
    // (server, a read, what passes as a draft, the change, its arguments, its
    // approval, the provider's answer, its id, the outward action after)
    let rows = [
        ("stripe", "stripe_api_search", Some(("stripe_api_write", json!({ "stripe_api_operation_id": "PostInvoices", "parameters": { "auto_advance": false } }))), "stripe_api_write", json!({ "stripe_api_operation_id": "PostPayouts", "parameters": { "amount": 250_000, "currency": "usd" } }), finance("stripe", "Pay out December revenue", json!([]), Some(250_000)), json!({ "id": "po_1PabcdEFGH12345678", "object": "payout", "status": "pending" }), "po_1PabcdEFGH12345678", OutwardActionStatus::Open),
        ("paypal", "get_order", Some(("create_invoice", json!({ "currency_code": "USD" }))), "cancel_sent_invoice", json!({ "invoice_id": "INV2-AAAA-BBBB" }), finance("paypal", "Cancel invoice 12", json!([{ "label": "Invoice ID", "value": "INV2-AAAA-BBBB" }]), None), json!({}), "INV2-AAAA-BBBB", OutwardActionStatus::Cancelled),
        ("mercury", "getAccounts", Some(("createBudget", json!({ "name": "Lunches" }))), "requestTransferMoney", json!({ "sourceAccountId": "acc-1", "destinationAccountId": "acc-2", "amount": 1000 }), finance("mercury", "Transfer to savings", json!([{ "label": "Source account ID", "value": "Checking (acc-1)" }, { "label": "Destination account ID", "value": "Savings (acc-2)" }]), Some(100_000)), json!({ "requestId": "req-5", "status": "pendingApproval" }), "req-5", OutwardActionStatus::Open),
        ("ramp", "ramp_search_bills", Some(("ramp_create_draft_bill", json!({ "draft_bill": {} }))), "ramp_issue_from_spend_program", json!({ "spend_intent_uuid": "Offsite", "spend_amount": "5000.00", "spend_currency": "USD", "user_ids": ["u-1"] }), finance("ramp", "Issue the offsite fund", json!([{ "label": "Spend intent UUID", "value": "Offsite" }, { "label": "User IDs", "value": "u-1" }]), Some(500_000)), json!({ "id": "fund-7" }), "fund-7", OutwardActionStatus::Resolved),
        ("brex", "list_expenses", Some(("create_reimbursement_draft", json!({ "amount": 12.5 }))), "reject_reimbursement", json!({ "expense_id": "exp-1" }), finance("brex", "Reject Dana's reimbursement", json!([{ "label": "Expense ID", "value": "exp-1" }]), None), json!({ "expense_id": "exp-1" }), "exp-1", OutwardActionStatus::Resolved),
        ("pandadoc", "documents_status_get", Some(("documents_create", json!({ "request": { "source": "template" } }))), "documents_send", json!({ "document_id": "doc-1" }), signature, json!({ "id": "doc-1", "status": "document.sent" }), "doc-1", OutwardActionStatus::Open),
    ];
    for (integration, read, draft, tool, args, part, answer, id, stands) in rows {
        assert!(preflight::GATED.contains(&integration));
        assert_eq!(preflight::classify_remote(integration, read, &json!({})), Gate::Pass, "{integration}");
        if let Some((tool, args)) = &draft {
            assert_eq!(preflight::classify_remote(integration, tool, args), Gate::Pass, "{integration}: a draft");
        }
        held(preflight::classify_remote(integration, "a_tool_from_next_year", &json!({})));
        let mut need = held(preflight::classify_remote(integration, tool, &args));
        // Who a document reaches, and what it says, are read before its yes is spent.
        for read in preflight::hosted::first_reads(&need, &args, &[]).unwrap() {
            assert_eq!(integration, "pandadoc");
            if read.tool == "documents_content_get" {
                preflight::hosted::learn(&mut need, &read, &json!({ "content": [{ "type": "text", "text": json!({ "format": "markdown", "content": NDA }).to_string() }] })).unwrap();
                continue;
            }
            assert_eq!(read.tool, "documents_details_get");
            preflight::hosted::learn(&mut need, &read, &json!({ "id": "doc-1", "content_date_modified": "2026-12-25T10:00:00Z", "recipients": [{ "email": "dana@example.com", "recipient_type": "signer", "signing_order": 1 }] })).unwrap();
        }
        let call = preflight::Call::Remote(&args);
        let refused = preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call).await.unwrap_err();
        assert!(refused.contains("preflight_approval") && refused.contains(&format!("`integration_id: \"{integration}\"`")), "{refused}");

        let ask = w.approved(w.agent(), part).await;
        if integration == "pandadoc" {
            assert!(preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call).await.unwrap_err().contains("was not read"), "nothing goes on a Deliverable the hub did not read");
            preflight::resolve_pinned_deliverables(&w.hub.way, &w.thread, &mut need).await.unwrap();
        }
        let oac = stamped(&w.ask(&ask).await).expect("the yes recorded an outward action");
        let (a, b) = tokio::join!(preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call), preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call));
        assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1, "{integration}: {a:?} / {b:?}");
        let claimed = a.or(b).unwrap();
        assert!(w.ask(&ask).await.parts[0].answer.as_ref().unwrap().used.is_some(), "{integration}");
        assert!(preflight::claim(&w.hub.record, &w.thread, need, None, call).await.unwrap_err().contains("already used"), "{integration}");

        let (text, failed) = preflight::mcp_answer_text(&json!({ "result": { "content": [{ "type": "text", "text": answer.to_string() }] } }));
        let ended = preflight::answered(&claimed.need, &text, failed);
        assert_eq!(preflight::enrich(&w.hub.record, &claimed, &preflight::extract_for(&claimed.need, &text), ended).await, Some(oac.clone()));
        let row = w.outward(&oac).await;
        assert_eq!(row.status, stands, "{integration}: {row:?}");
        assert!(row.references.iter().any(|r| r == id), "{integration}: {:?}", row.references);
        assert_eq!(row.counterparty, if integration == "pandadoc" { "Dana" } else { "Acme Corp" });
    }
}

/// A document goes on the Deliverable the member was asked about, as it was
/// then: renamed, or given another revision, before the yes or after it, it is
/// one they may have been shown otherwise. Left alone, it goes; and so it does
/// on a new ask for what is there now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_document_never_goes_on_a_deliverable_changed_since_it_was_asked() {
    const NDA: &str = "# NDA\n\nBetween Acme and Dana.";
    let w = world("ni-w6-renamed").await;
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let own = w.agent();
    let args = json!({ "document_id": "doc-1" });
    let mut need = held(preflight::classify_remote("pandadoc", "documents_send", &args));
    for read in preflight::hosted::first_reads(&need, &args, &[]).unwrap() {
        let said = if read.tool == "documents_content_get" {
            json!({ "format": "markdown", "content": NDA })
        } else {
            json!({ "id": "doc-1", "content_date_modified": "2026-12-25T10:00:00Z", "recipients": [{ "email": "dana@example.com", "recipient_type": "signer", "signing_order": 1 }] })
        };
        preflight::hosted::learn(&mut need, &read, &said).unwrap();
    }
    for (change, before) in [("rename", true), ("rename", false), ("commit", true), ("commit", false), ("none", false)] {
        let kept = pill_hub::attachments::keep_bytes(&stores, NDA.as_bytes(), Some("nda.txt"), &pill_hub::attachments::Sender::Owner, T0, 1 << 20).expect("kept");
        // Drawn as Markdown while it is named so; any name it is given after is plain.
        let registered = w.send(own.clone(), "deliverable.register", json!({ "name": if change == "rename" { "NDA.md" } else { "NDA.txt" }, "media_type": "text/plain", "source": { "kind": "artifact", "attachment": kept.id } })).await;
        let deliverable = match registered.expect("registered").output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("{other:?}"),
        };
        let content = json!({ "deliverable": deliverable, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As sent" });
        let committed = w.send(own.clone(), "deliverable.commit_revision", content.clone()).await.expect("committed");
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } = committed.output else { panic!("{:?}", committed.output) };
        let part = json!({ "kind": "preflight_approval", "action": "Send the NDA for signature", "target": "Acme Corp", "undo": "Void the document", "category": "signature", "integration_id": "pandadoc",
            "facts": [{ "label": "Document ID", "value": "doc-1" }, { "label": "Content date modified", "value": "2026-12-25T10:00:00Z" }], "deliverables": [{ "deliverable": deliverable, "revision": revision }], "signers": [{ "name": "Dana", "email": "dana@example.com", "order": 1 }], "outward_kind": "signature" });
        let raise = async |part: Value| {
            let raised = w.send(own.clone(), "ask.raise", json!({ "thread": w.thread, "title": "Go ahead?", "context": CONTEXT, "blocking": false, "parts": [part] })).await.expect("raised");
            match raised.output {
                Output::Raised { ask } => ask.id,
                other => panic!("{other:?}"),
            }
        };
        let answer = async |ask: &AskId| {
            w.send(w.as_member(), "ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" })).await.expect("answered");
        };
        let alter = async || {
            match change {
                "rename" => {
                    w.send(own.clone(), "deliverable.promote", json!({ "deliverable": deliverable, "name": "NDA.txt" })).await.expect("renamed");
                }
                "commit" => {
                    let mut again = content.clone();
                    again["expect_head"] = json!(revision);
                    w.send(own.clone(), "deliverable.commit_revision", again).await.expect("committed");
                }
                _ => {}
            }
        };
        let id = raise(part.clone()).await;
        if before {
            alter().await;
        }
        answer(&id).await;
        if !before {
            alter().await;
        }
        let mut need = need.clone();
        preflight::resolve_pinned_deliverables(&w.hub.way, &w.thread, &mut need).await.unwrap();
        let call = preflight::Call::Remote(&args);
        if change != "none" {
            let refused = preflight::claim(&w.hub.record, &w.thread, need.clone(), None, call).await.unwrap_err();
            assert!(refused.contains("after the member was asked"), "{change} {before}: {refused}");
            assert!(w.ask(&id).await.parts[0].answer.as_ref().unwrap().used.is_none(), "a refused call never spends the yes");
            // Asked again, of what is there now.
            let id = raise(part).await;
            answer(&id).await;
            preflight::resolve_pinned_deliverables(&w.hub.way, &w.thread, &mut need).await.unwrap();
            assert_eq!(preflight::claim(&w.hub.record, &w.thread, need, None, call).await.expect("claimed").ask, id, "{change} {before}");
        } else {
            assert_eq!(preflight::claim(&w.hub.record, &w.thread, need, None, call).await.expect("claimed").ask, id);
        }
    }
}

/// A fake DocuSign: each read answers the next status (the last repeated).
struct Fake {
    said: Mutex<Vec<&'static str>>,
    reads: AtomicUsize,
}

impl EnvelopeReader for Fake {
    fn read<'a>(&'a self, envelope: &'a Envelope) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async move {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let status = {
                let mut said = self.said.lock().unwrap();
                if said.len() > 1 { said.remove(0) } else { said[0] }
            };
            let signer = |name: &str, order: u32, signed: bool| json!({ "name": name, "email": format!("{}@example.com", name.to_lowercase()), "routingOrder": order.to_string(), "status": if signed { "completed" } else { "sent" } });
            let signers = match status {
                "completed" => vec![signer("Dana", 1, true), signer("Sam", 2, true)],
                "delivered" => vec![signer("Dana", 1, true), signer("Sam", 2, false)],
                _ => vec![signer("Dana", 1, false), signer("Sam", 2, false)],
            };
            let text = json!({ "envelopeId": envelope.envelope_id, "status": status, "recipients": { "signers": signers } }).to_string();
            Ok(json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [{ "type": "text", "text": text }] } }))
        })
    }
}

/// A DocuSign envelope: held until a yes that pins the Deliverable and its
/// signers, then followed by polling (no webhook) to `signed`: the ledger
/// kept on disk, the outward action resolved, one notice, polling stopped;
/// the app reads where it stands, held to the Deliverables it sees.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_docusign_envelope_is_followed_to_signed_and_read_by_the_app() {
    let mut w = world("ni-w6-docusign").await;
    assert_eq!(preflight::classify_remote("docusign", "createEnvelope", &json!({ "status": "created" })), Gate::Pass);
    assert_eq!(preflight::classify_remote("docusign", "getEnvelope", &json!({ "envelopeId": "x" })), Gate::Pass);
    let send_args = json!({ "status": "sent" });
    let send = preflight::Call::Remote(&send_args);
    let need = held(preflight::classify_remote("docusign", "createEnvelope", &send_args));

    let registered = w.send(w.as_member(), "deliverable.register", json!({ "name": "NDA.pdf", "media_type": "application/pdf", "source": { "kind": "provider", "provider": "docusign", "external_id": "nda-1" } })).await.expect("registered");
    let deliverable = match registered.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.to_string(),
        other => panic!("{other:?}"),
    };
    // A yes that pins no signer does not fit a send.
    let unsigned = json!({ "kind": "preflight_approval", "action": "Send the NDA", "target": "Acme Corp", "undo": "Void the envelope", "category": "signature", "integration_id": "docusign",
                           "deliverables": [{ "deliverable": deliverable, "title": "NDA.pdf", "media_type": "application/pdf" }], "outward_kind": "signature" });
    w.approved(w.as_member(), unsigned).await;
    assert!(preflight::claim(&w.hub.record, &w.thread, need.clone(), None, send).await.unwrap_err().contains("signer"));

    let part = json!({ "kind": "preflight_approval", "action": "Send the NDA", "target": "Acme Corp", "undo": "Void the envelope", "category": "signature", "integration_id": "docusign",
                       "deliverables": [{ "deliverable": deliverable, "title": "NDA.pdf", "media_type": "application/pdf" }],
                       "signers": [{ "name": "Dana", "email": "dana@example.com", "order": 1 }, { "name": "Sam", "email": "sam@example.com", "role": "Counter-signer", "order": 2 }],
                       "outward_kind": "signature" });
    let ask = w.approved(w.as_member(), part).await;
    let oac = stamped(&w.ask(&ask).await).unwrap();
    let claimed = preflight::claim(&w.hub.record, &w.thread, need, None, send).await.expect("claimed");
    let answer = json!({ "result": { "content": [{ "type": "text", "text": "{\"envelopeId\":\"env-0001\",\"status\":\"sent\"}" }] } });
    let (text, _) = preflight::mcp_answer_text(&answer);
    let extracted = preflight::extract(&text);
    let outward = preflight::enrich(&w.hub.record, &claimed, &extracted, preflight::Ended::Done).await;
    assert_eq!(w.outward(&oac).await.status, OutwardActionStatus::Open, "sent: still out");

    let envelopes = w.hub.way.envelopes().expect("followed").clone();
    let fake = Arc::new(Fake { said: Mutex::new(vec!["delivered", "completed"]), reads: AtomicUsize::new(0) });
    envelopes.set_reader(fake.clone());
    envelopes.track(&claimed, extracted.envelope_id.as_deref().unwrap(), extracted.status.as_deref(), outward, T0);
    let kept = envelopes.envelopes();
    assert_eq!((kept.len(), kept[0].status, kept[0].next_poll_at), (1, EnvelopeStatus::Sent, Some(T0 + GAP)));

    // Not due yet: nothing read.
    assert!(envelopes.tick(T0 + 1_000).await.is_empty());
    assert_eq!(fake.reads.load(Ordering::SeqCst), 0);

    // Never read within DocuSign's floor: the first read is past it.
    assert!(envelopes.tick(T0 + GAP - 1).await.is_empty());
    let first = envelopes.tick(T0 + GAP + 1_000).await;
    assert_eq!(first.len(), 1);
    assert_eq!((first[0].from, first[0].envelope.status), (EnvelopeStatus::Sent, EnvelopeStatus::Delivered));
    assert_eq!(w.outward(&oac).await.status, OutwardActionStatus::Open);
    assert!(w.app(json!({ "deliverable": deliverable })).unwrap()["statuses"][0]["status"] == "delivered");

    // A refresh asked for within the floor of that read runs no read.
    let soon = envelopes.read(&w.hub.record, &w.as_member(), json!({ "deliverable": deliverable, "refresh": true }), T0 + GAP + 60_000).await.unwrap();
    assert_eq!(soon["statuses"][0]["refreshed"], false);
    assert_eq!(soon["statuses"][0]["refresh_after"], json!(T0 + GAP + 1_000 + GAP));
    assert_eq!(fake.reads.load(Ordering::SeqCst), 1);
    assert!(envelopes.tick(T0 + 2 * GAP).await.is_empty(), "the next read waits out the floor");
    let second = envelopes.tick(T0 + 2 * GAP + 1_001).await;
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].envelope.status, EnvelopeStatus::Signed);
    assert_eq!(w.outward(&oac).await.status, OutwardActionStatus::Resolved);
    let keyed: Vec<Notice> = w.notices().await.into_iter().filter(|n| n.key.as_deref() == Some("docusign-envelope:env-0001:signed")).collect();
    assert_eq!(keyed.len(), 1, "one notice once signed");
    assert!(keyed[0].text.contains("Dana") && !keyed[0].text.contains("env-0001"), "{}", keyed[0].text);
    // Settled: never polled again.
    let reads = fake.reads.load(Ordering::SeqCst);
    assert!(envelopes.tick(T0 + 10_000_000).await.is_empty());
    assert_eq!(fake.reads.load(Ordering::SeqCst), reads);

    // Kept on disk, written whole.
    envelopes.flush().await;
    let ledger: Value = serde_json::from_slice(&std::fs::read(w.data.join(docusign_envelopes::LEDGER_FILE)).unwrap()).unwrap();
    assert_eq!(ledger["envelopes"][0]["status"], "signed");
    assert!(ledger["envelopes"][0]["next_poll_at"].is_null());

    // The app's read: one, a batch, a refresh of a settled one, and refusals.
    let one = w.app(json!({ "deliverable": deliverable })).unwrap();
    let said = &one["statuses"][0];
    assert_eq!((said["status"].as_str(), said["signed_count"].as_u64(), said["signer_count"].as_u64(), said["terminal"].as_bool()), (Some("signed"), Some(2), Some(2), Some(true)));
    assert_eq!(said["ask_id"], json!(ask));
    assert_eq!(said["signers"][1]["name"], "Sam");
    let unseen = "del_01ARZ3NDEKTSV4RRFFQ69G5FA9";
    let batch = w.app(json!({ "deliverables": [deliverable, unseen, deliverable] })).unwrap();
    assert_eq!(batch["statuses"].as_array().unwrap().len(), 1, "unknown and repeated left out: {batch}");
    let refreshed = w.app(json!({ "deliverable": deliverable, "refresh": true })).unwrap();
    assert_eq!(refreshed["statuses"][0]["refreshed"], false, "a settled envelope is never polled again");
    let many: Vec<String> = (0..51).map(|n| format!("del_01ARZ3NDEKTSV4RRFFQ69G5{n:03}")).collect();
    assert!(w.app(json!({ "deliverables": many })).unwrap_err().contains("at most 50"));
    assert!(w.app(json!({ "deliverables": [deliverable], "refresh": true })).unwrap_err().contains("refresh"));
    assert!(w.app(json!({})).is_err());

    // A thread never reads it: the member's app's alone.
    let mut agent = connect_thread(&w.hub, &w.thread, T0);
    assert!(agent.try_get("read", json!({ "name": "deliverables.signature_status", "args": { "deliverable": deliverable } })).is_err());
}

/// The ledger is loaded again as a hub starts, and pruned past its most.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_envelope_ledger_survives_a_restart() {
    let w = world("ni-w6-ledger").await;
    let path = w.data.join("restart");
    std::fs::create_dir_all(&path).unwrap();
    let seeded = json!({ "version": 1, "envelopes": [{ "envelope_id": "env-seed", "integration": "docusign", "profile_id": null, "thread": null, "ask": null, "outward_action_id": null,
        "deliverables": ["del_01ARZ3NDEKTSV4RRFFQ69G5FA9"], "status": "sent", "signers": [{ "name": "Dana", "order": 1, "status": "completed" }, { "name": "Sam", "order": 2, "status": "sent" }],
        "created_at": T0, "updated_at": T0, "next_poll_at": T0 + 30_000, "attempts": 0, "terminal_at": null, "last_refresh_at": null }] });
    std::fs::write(path.join(docusign_envelopes::LEDGER_FILE), seeded.to_string()).unwrap();
    let loaded = docusign_envelopes::DocusignEnvelopes::open(Some(&path), w.hub.record.clone());
    let kept = loaded.envelopes();
    assert_eq!((kept.len(), kept[0].status, kept[0].signers.len()), (1, EnvelopeStatus::Sent, 2));
    // A poll that fails backs off and keeps the status.
    loaded.set_reader(Arc::new(Failing));
    assert!(loaded.tick(T0 + 30_000).await.is_empty());
    let after = loaded.envelopes();
    assert_eq!((after[0].status, after[0].attempts, after[0].next_poll_at, after[0].last_polled_at), (EnvelopeStatus::Sent, 1, Some(T0 + 30_000 + 20 * 60 * 1000), Some(T0 + 30_000)));
    loaded.flush().await;
    let kept: Value = serde_json::from_slice(&std::fs::read(path.join(docusign_envelopes::LEDGER_FILE)).unwrap()).unwrap();
    assert_eq!(kept["envelopes"][0]["last_polled_at"], json!(T0 + 30_000), "the read's time survives a restart");

    // A ledger that cannot be read is moved aside, never written over.
    std::fs::write(path.join(docusign_envelopes::LEDGER_FILE), b"{ not json").unwrap();
    let fresh = docusign_envelopes::DocusignEnvelopes::open(Some(&path), w.hub.record.clone());
    assert!(fresh.envelopes().is_empty());
    let aside = std::fs::read_dir(&path).unwrap().filter_map(Result::ok).any(|e| e.file_name().to_string_lossy().contains(".corrupt-"));
    assert!(aside, "kept aside");
}

struct Failing;

impl EnvelopeReader for Failing {
    fn read<'a>(&'a self, _: &'a Envelope) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async { Err("offline".to_owned()) })
    }
}

/// Whether the machine is sent no order for a moment.
async fn no_order(laptop: &mut StandIn) -> bool {
    tokio::time::timeout(std::time::Duration::from_millis(300), laptop.until("an order", order_of)).await.is_err()
}

fn order_of(frame: &HubFrame) -> Option<IntegrationOrder> {
    match frame {
        HubFrame::Integration(order) => Some(order.clone()),
        _ => None,
    }
}

/// NI-W6 end to end through `integration_exec`, a Bigcapital run on the
/// thread's own machine: held with no yes and never sent to the machine; a
/// call the hub refuses anyway (a command its level does not offer, a
/// secret lease given with it, its machine away or running a pill.dev from
/// before integrations) spends nothing; once the machine is back the
/// fitting call runs once on the same yes, its outward action resolved with
/// the journal's id; the same call again is refused and never runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bigcapital_run_through_integration_exec_goes_once_on_its_fitting_yes() {
    let mut w = world("ni-w6-exec").await;
    const KEY: &str = "the-key-of-the-laptop";
    let node: NodeId = IdGen::new().id(T0);
    w.member.done("node.pair", json!({ "id": node, "name": "the laptop", "public_key": pill_hub::keys::digest(KEY) }));
    let address = format!("ws://{}", w.hub.node_address());
    let dial = async |features: &[&str]| match StandIn::hello_full(&address, node.as_str(), KEY, None, false, features).await {
        Greeted::Welcomed(stand_in, _) => stand_in,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    const RUNS: [&str; 4] = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut laptop = dial(&RUNS).await;
    common::said_connected(&w.hub, &node).await;
    let made = w.member.created("thread.create", json!({ "title": "Books", "harness": "a-harness", "target": format!("node:{node}") }));
    let runner = ThreadId::parse(&made).unwrap();
    common::connected_before(&w.hub, "bigcapital", node.as_str()).await;
    let books = w.member.created("integration.profile_add", json!({ "integration_id": "bigcapital", "name": "Books", "slug": "books", "capability_tier": "standard", "fields": { "server": "https://books.example.com" } }));
    signed_in(&w.hub, &books).await;
    w.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "bigcapital", "all_profiles": true, "max_capability_tier": "standard" }));
    let mut n = 0;
    let mut exec = |args: Vec<&str>| {
        n += 1;
        let (hub, thread, id) = (&w.hub, runner.clone(), format!("ni-w6-exec-{n}"));
        let args = json!({ "integration": "bigcapital", "args": args, "timeout_s": 20 });
        async move { Box::pin(hub.tools.call_as_thread(&thread, &id, pill_hub::integrations::EXEC_TOOL, args)).await }
    };
    let journal = vec!["journals", "create", "--date", "2026-12-01", "--entry", "12:250.00:", "--entry", "45::250.00", "--publish"];

    // No yes: refused, and the laptop is never sent it.
    let (_, refused) = exec(journal.clone()).await;
    let refused = refused.expect("refused");
    assert!(refused.contains("preflight_approval"), "{refused}");
    assert!(no_order(&mut laptop).await, "never sent to the machine");

    // A yes, raised on the runner's thread.
    let raised = w
        .hub
        .way
        .send(Actor::Thread { thread: runner.clone() }, None, "ask.raise", json!({ "thread": runner, "title": "Post the accrual?", "context": CONTEXT, "blocking": false, "parts": [journal_part(25_000)] }), vec![])
        .await
        .expect("raised");
    let Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
    w.send(w.as_member(), "ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" }, "through": "web" })).await.expect("answered");
    let used = |w: &World| {
        let id = ask.id.clone();
        let record = w.hub.record.clone();
        async move { record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap().parts[0].answer.as_ref().unwrap().used.is_some() }
    };

    // A command its level does not offer, the held one's words after it:
    // refused before the gate, the yes unspent.
    let mut unoffered = vec!["journals", "reopen"];
    unoffered.extend(journal.clone());
    let (_, refused) = exec(unoffered).await;
    let refused = refused.expect("a command its level does not offer is refused");
    assert!(!refused.contains("preflight_approval"), "refused before the gate: {refused}");
    assert!(no_order(&mut laptop).await);
    assert!(!used(&w).await, "a call refused anyway never spends its yes");

    // The fitting call with a secret lease (a made-up one): refused before
    // the lease is looked at, never sent, the yes unspent.
    let lease = json!({ "ask": IdGen::new().id::<AskId>(T0), "lease_id": "a-made-up-lease", "target_host": "books.example.com" });
    let leased = json!({ "integration": "bigcapital", "args": journal, "timeout_s": 20, "secret_lease": lease });
    let (_, refused) = Box::pin(w.hub.tools.call_as_thread(&runner, "ni-w6-exec-leased", pill_hub::integrations::EXEC_TOOL, leased)).await;
    let refused = refused.expect("a held call takes no lease");
    assert!(refused.contains("takes no secret lease"), "{refused}");
    assert!(no_order(&mut laptop).await);
    assert!(!used(&w).await, "a call given a lease never spends its yes");

    // The laptop away: said so, the yes kept.
    laptop.close().await;
    common::said_gone(&w.hub, &node).await;
    let (_, refused) = exec(journal.clone()).await;
    let refused = refused.expect("its machine is away");
    assert_eq!(refused, "the laptop is away: nothing was run and no approval was used. Retry once it is back.");
    assert!(!used(&w).await, "a call to a machine that is away never spends its yes");

    // Back, on a pill.dev from before integrations: refused, the yes kept.
    let mut before = dial(&[]).await;
    common::said_connected(&w.hub, &node).await;
    let (_, refused) = exec(journal.clone()).await;
    let refused = refused.expect("its machine cannot run it");
    assert!(refused.contains("update this machine's pill.dev"), "{refused}");
    assert!(no_order(&mut before).await);
    assert!(!used(&w).await, "a call its machine cannot run never spends its yes");
    before.close().await;
    common::said_gone(&w.hub, &node).await;

    // Back as it was, the fitting call on that same yes: run once on the
    // laptop, logged with the journal's id.
    let mut laptop = dial(&RUNS).await;
    common::said_connected(&w.hub, &node).await;
    let calling = exec(journal.clone());
    let answering = async {
        let order = tokio::time::timeout(std::time::Duration::from_secs(20), laptop.until("the journal's order", order_of)).await.expect("ordered");
        let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
        assert_eq!(run.argv, journal.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        let ran = IntegrationRunOutput { exit_code: Some(0), stdout: "{\"id\": 812, \"journal_number\": \"MJ-12\"}".into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 9, live_view_url: None };
        laptop.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
    };
    let ((content, error), ()) = tokio::join!(calling, answering);
    assert_eq!(error, None, "{content}");
    let answer: Value = serde_json::from_str(&content).unwrap();
    let oac: pill_proto::OutwardActionId = serde_json::from_value(answer["outward_action_id"].clone()).expect("its outward action");
    assert!(used(&w).await);
    let row = w.outward(&oac).await;
    assert_eq!(row.status, OutwardActionStatus::Resolved);
    assert!(row.references.iter().any(|r| r == "812"), "{:?}", row.references);

    // The same call again: refused, never run.
    let (_, again) = exec(journal.clone()).await;
    assert!(again.expect("refused").contains("already used"));
    assert!(no_order(&mut laptop).await);
}

/// `itm_01MAR51101N9H278CDNZ8XX8B2` (Review 1 P2-2): a held run its machine
/// refuses is said not sent only where its program never started. One
/// stopped at its time, or whose output could not be given back, may have
/// gone through: its outcome is unknown, never "Not sent". One that ran to
/// its end but whose output its machine could not keep for `output_file` is
/// followed as any run is, and the caller told how it ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_run_is_said_not_sent_only_where_it_never_started() {
    use pill_proto::integrations_exec::{INTEGRATION_EXEC_OUTPUT_FILE_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE, RAN_NOT_TEXT, RAN_UNSCRUBBED};
    use pill_proto::node_files::{FileStatReply, FileVersion};
    use pill_proto::wire::{FileStatResult, FILE_WRITE_FEATURE};
    const KEY: &str = "the-key-of-the-laptop";
    let within = std::time::Duration::from_secs(20);
    let mut w = world("ni-w6-refused").await;
    let node: NodeId = IdGen::new().id(T0);
    w.member.done("node.pair", json!({ "id": node, "name": "the laptop", "public_key": pill_hub::keys::digest(KEY) }));
    let features = [
        INTEGRATION_EXEC_FEATURE,
        INTEGRATION_SANDBOX_FEATURE,
        INTEGRATION_EGRESS_CONFINEMENT_FEATURE,
        INTEGRATION_PROFILES_V2_FEATURE,
        INTEGRATION_EXEC_OUTPUT_FILE_FEATURE,
        INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE,
        FILE_WRITE_FEATURE,
    ];
    let mut laptop = match StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), node.as_str(), KEY, None, false, &features).await {
        Greeted::Welcomed(stand_in, _) => stand_in,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    common::said_connected(&w.hub, &node).await;
    let made = w.member.created("thread.create", json!({ "title": "Books", "harness": "a-harness", "target": format!("node:{node}") }));
    let runner = ThreadId::parse(&made).unwrap();
    common::connected_before(&w.hub, "bigcapital", node.as_str()).await;
    let books = w.member.created("integration.profile_add", json!({ "integration_id": "bigcapital", "name": "Books", "slug": "books", "capability_tier": "standard", "fields": { "server": "https://books.example.com" } }));
    signed_in(&w.hub, &books).await;
    w.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "bigcapital", "all_profiles": true, "max_capability_tier": "standard" }));
    let journal = ["journals", "create", "--date", "2026-12-01", "--entry", "12:250.00:", "--entry", "45::250.00", "--publish"];

    let refused = |reason: String| IntegrationResult::Refused { reason };
    let lost = IntegrationRunOutput { exit_code: Some(0), stdout_spool_error: Some("the disk is full".into()), ..IntegrationRunOutput::default() };
    // (what the machine answers, whether to a file, how its action ends)
    let ends = [
        (refused("bigcapital could not start: no such file".into()), false, OutwardActionStatus::Cancelled, "Not sent: "),
        (refused("bigcapital timed out after 20s".into()), false, OutwardActionStatus::Open, "Outcome unknown, "),
        (refused(RAN_NOT_TEXT.into()), true, OutwardActionStatus::Open, "Outcome unknown, "),
        (refused(format!("{RAN_UNSCRUBBED}: none of it is given back")), true, OutwardActionStatus::Open, "Outcome unknown, "),
        (IntegrationResult::Ran(lost), true, OutwardActionStatus::Resolved, "Post the December accrual journal"),
    ];
    for (n, (answer, to_file, status, summary)) in ends.into_iter().enumerate() {
        // Its outward action recorded with the yes, so how it ends is read
        // on that one.
        let mut part = journal_part(25_000);
        part["outward_kind"] = json!("payment");
        let raised = w
            .send(Actor::Thread { thread: runner.clone() }, "ask.raise", json!({ "thread": runner, "title": format!("Post accrual {n}?"), "context": CONTEXT, "blocking": false, "parts": [part] }))
            .await
            .expect("raised");
        let Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
        w.send(w.as_member(), "ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" }, "through": "web" })).await.expect("answered");
        let oac = stamped(&w.ask(&ask.id).await).expect("its outward action");

        let mut args = json!({ "integration": "bigcapital", "args": journal, "timeout_s": 20 });
        if to_file {
            args["output_file"] = json!("out/journal.json");
        }
        let id = format!("ni-w6-refused-{n}");
        let calling = Box::pin(w.hub.tools.call_as_thread(&runner, &id, pill_hub::integrations::EXEC_TOOL, args));
        let answering = async {
            if to_file {
                let stat = tokio::time::timeout(within, laptop.until("the file's version", |f| if let HubFrame::FileStat(order) = f { Some(order.clone()) } else { None })).await.expect("asked");
                let reply = FileStatReply { path: "/work/books/out/journal.json".into(), version: FileVersion::absent(), writable: true, media_type: None, lease_epoch: None };
                laptop.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id.clone(), reply: Some(reply), error: None })).await;
            }
            let order = tokio::time::timeout(within, laptop.until("the journal's order", order_of)).await.expect("ordered");
            laptop.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: answer.clone() })).await;
        };
        let ((_, error), ()) = tokio::join!(calling, answering);
        let error = error.expect("said to the caller");
        match &answer {
            IntegrationResult::Refused { reason } => assert!(error.contains(reason.as_str()), "{error}"),
            _ => assert!(error.contains("ran (exit 0) but `output_file` was not written: ") && error.contains("the disk is full"), "{error}"),
        }
        // Brought up to date once the call is over.
        let deadline = tokio::time::Instant::now() + within;
        let row = loop {
            let row = w.outward(&oac).await;
            if row.summary.starts_with(summary) && row.status == status {
                break row;
            }
            assert!(tokio::time::Instant::now() < deadline, "{n} ({error}): {:?} {}", row.status, row.summary);
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        assert!(row.status == OutwardActionStatus::Cancelled || !row.summary.contains("Not sent"), "{}", row.summary);
        assert!(w.ask(&ask.id).await.parts[0].answer.as_ref().unwrap().used.is_some());
    }
}

/// A fake DocuSign whose every read takes ten minutes of the clock.
struct Slow {
    clock: Arc<std::sync::atomic::AtomicI64>,
}

impl EnvelopeReader for Slow {
    fn read<'a>(&'a self, _: &'a Envelope) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async move {
            self.clock.fetch_add(10 * 60 * 1000, Ordering::SeqCst);
            Ok(json!({ "result": { "content": [{ "type": "text", "text": "{\"status\":\"sent\"}" }] } }))
        })
    }
}

/// Polls are stamped as each read starts and scheduled from when it ends,
/// never from when the pass began: five envelopes due at once, read four at
/// a time, each read ten minutes long, and none is due again inside
/// DocuSign's floor of its own last read (Review 2, P2-C).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_pass_never_brings_a_read_inside_the_floor() {
    let w = world("ni-w6-slow").await;
    let path = w.data.join("slow");
    std::fs::create_dir_all(&path).unwrap();
    let envelope = |n: u32| json!({ "envelope_id": format!("env-{n}"), "integration": "docusign", "deliverables": [], "status": "sent", "signers": [], "created_at": T0, "updated_at": T0, "next_poll_at": T0, "attempts": 0 });
    std::fs::write(path.join(docusign_envelopes::LEDGER_FILE), json!({ "version": 1, "envelopes": (1..=5).map(envelope).collect::<Vec<_>>() }).to_string()).unwrap();
    let envelopes = docusign_envelopes::DocusignEnvelopes::open(Some(&path), w.hub.record.clone());
    let now = Arc::new(std::sync::atomic::AtomicI64::new(T0));
    envelopes.set_reader(Arc::new(Slow { clock: now.clone() }));
    let clock = {
        let now = now.clone();
        move || now.load(Ordering::SeqCst)
    };
    envelopes.tick_with(T0, &clock).await;
    let kept = envelopes.envelopes();
    let fifth = kept.iter().find(|e| e.envelope_id == "env-5").unwrap();
    assert_eq!(fifth.last_polled_at, Some(T0 + 4 * 10 * 60 * 1000), "the second batch is stamped when its read starts, not when the pass did");
    for e in &kept {
        let polled = e.last_polled_at.expect("read");
        assert!(e.next_poll_at.unwrap() >= polled + GAP, "{}: never due inside the floor", e.envelope_id);
        assert!(!e.may_poll(polled + GAP - 1), "{}", e.envelope_id);
    }
}
