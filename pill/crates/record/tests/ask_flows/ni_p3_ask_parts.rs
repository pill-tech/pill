//! NI-P3 typed Inbox parts in the record: an outward draft (edited in
//! Inbox, its yes recording an outward action atomically), a pre-flight
//! approval (recording one when it names an `outward_kind`) and a secret's
//! lease (lent only from a vault unlocked, its lease stamped on the yes).
//! All three are the member's alone; their hub-only fields are never a
//! thread's to name; a lease's vault and status are the hub's to move.
//!
//! Run with `cargo test -p pill-record --test ask_flows ni_p3_ask_parts::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const CONTEXT: &str = "The supplier asked us to confirm the revised terms by Friday; approving sends exactly this reply and logs it, declining sends nothing.";

fn raise_of(thread: &ThreadId, parts: Value) -> AskRaise {
    serde_json::from_value(json!({ "thread": thread, "title": "Approve before it goes out", "context": CONTEXT, "parts": parts, "blocking": false })).unwrap()
}

fn outward(attachments: Value) -> Value {
    json!([{
        "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "Revised terms accepted",
        "body": "Hi Alex,\n\nWe accept the revised terms.\n\nThanks", "integration_id": "gmail", "profile": "Work", "attachments": attachments
    }])
}

fn attachments() -> Value {
    json!([
        { "name": "terms.pdf", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "media_type": "application/pdf" },
        { "name": "quote.xlsx", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FA2" },
        { "name": "notes.txt", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FA3", "media_type": "text/plain" }
    ])
}

fn preflight(outward_kind: Option<&str>) -> Value {
    let mut part = json!({
        "kind": "preflight_approval", "category": "finance", "action": "Post the journal entry", "target": "Xero: Pill Technologies",
        "undo": "Void the entry in Xero.", "integration_id": "xero",
        "line_items": [{ "description": "Hosting", "account": "6100", "debit": 12000 }, { "description": "Bank", "account": "1000", "credit": 12000 }],
        "totals": { "currency": "EUR", "debit_total": 12000, "credit_total": 12000 },
        "chips": [{ "label": "Balanced", "tone": "ok" }]
    });
    if let Some(kind) = outward_kind {
        part["outward_kind"] = json!(kind);
    }
    json!([part])
}

fn lease_parts() -> Value {
    json!([{
        "kind": "secret_lease", "vault_integration": "bitwarden", "item_name": "Cloudflare API token", "target_host": "api.cloudflare.com",
        "ttl_secs": 900, "why": "Purge the cache after the deploy", "env": "CLOUDFLARE_API_TOKEN"
    }])
}

fn raised(w: &mut World, thread: &ThreadId, parts: Value) -> AskId {
    made(&w.ok(World::agent(thread), Command::AskRaise(raise_of(thread, parts))))
}

fn answer(ask: &AskId, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Vec::new(), ask: ask.clone(), part: "p1".into(), value, note: String::new(), through: "web".into(), expect_rev: None })
}

fn edit(ask: &AskId, patch: Value) -> Command {
    Command::AskEdit(AskEdit { ask: ask.clone(), part: "p1".into(), messages: Vec::new(), patch: Some(serde_json::from_value(patch).unwrap()), expect_rev: None, retention_sources: Vec::new() })
}

fn lease_status(ask: &AskId, vault_state: Option<VaultLockState>, until: Option<Millis>, lease_status: Option<SecretLeaseStatus>, lease_id: Option<String>) -> Command {
    Command::HubAskSecretLeaseStatus(AskSecretLeaseStatus { ask: ask.clone(), part: "p1".into(), vault_state, vault_unlocked_until: until, lease_id, lease_expires_at: None, lease_status, verified_via: None })
}

fn outward_actions(w: &World) -> Vec<OutwardAction> {
    w.store.all::<OutwardAction>().unwrap()
}

/// Each kind raises with its example, is the member's alone (never Hive's),
/// acts, is never taken by "Take all", and a lease takes no `recommended`.
#[test]
fn the_three_parts_are_the_members_alone_and_never_swept() {
    let mut w = World::new();
    let project = w.project("Ops");
    let hive = w.role("ops-drafter", |r| {
        r.scope = Scope::Project { project: project.clone() };
        r.drafts_outward = true;
    });
    let thread = w.thread_in(&project, &hive, "Send and deploy");
    // With the project's Hive there, all the same the member's.
    w.hive(&project);
    for parts in [outward(json!([])), preflight(None), lease_parts()] {
        let ask = raised(&mut w, &thread, parts);
        let row = w.ask(&ask);
        assert!(row.for_hive.is_none(), "the member's, never Hive's: {:?}", row.parts[0].spec.kind());
        assert!(row.outside_or_deleting(), "never taken by Take all");
        assert!(row.parts[0].spec.acts());
    }
    let mut part = lease_parts();
    part[0]["recommended"] = json!("yes");
    let refused = w.refused(World::agent(&thread), Command::AskRaise(raise_of(&thread, part)));
    assert!(matches!(refused, Rejected::AskRefused { .. }), "{refused:?}");
    for kind in [PartKind::OutwardDraft, PartKind::PreflightApproval, PartKind::SecretLease] {
        assert!(PartKind::ALL.contains(&kind));
        let example: NewPart = serde_json::from_value(kind.example()).unwrap();
        assert!(check_parts(&[example]).is_empty(), "{}", kind.as_str());
    }
}

/// What the record stamps (an outward action's id) and what the hub keeps
/// of a lease are never named by a thread or a member, raising or updating.
#[test]
fn hub_only_fields_are_refused_from_threads_and_members() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Send");
    let mut stamped = outward(json!([]));
    stamped[0]["outward_action_id"] = json!("oac_01ARZ3NDEKTSV4RRFFQ69G5FAV");
    let mut forged = preflight(Some("payment"));
    forged[0]["outward_action_id"] = json!("oac_01ARZ3NDEKTSV4RRFFQ69G5FAV");
    let mut parts = vec![stamped, forged];
    for (field, value) in [("vault_state", json!("unlocked")), ("vault_unlocked_until", json!(9_999_999_999_999_i64)), ("lease_id", json!("slse_01ARZ3NDEKTSV4RRFFQ69G5FAV")), ("lease_expires_at", json!(1)), ("lease_status", json!("active"))] {
        let mut part = lease_parts();
        part[0][field] = value;
        parts.push(part);
    }
    for part in parts {
        let refused = w.refused(World::agent(&thread), Command::AskRaise(raise_of(&thread, part.clone())));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
        let refused = w.refused(w.member(), Command::AskRaise(raise_of(&thread, part)));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    }
    // A lease raised plainly starts locked, nothing lent.
    let ask = raised(&mut w, &thread, lease_parts());
    let PartSpec::SecretLease { vault_state, lease_status, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!((*vault_state, *lease_status), (Some(VaultLockState::Locked), Some(SecretLeaseStatus::Pending)));
    // Nor is one written or rewritten by `ask.update`.
    let other = raised(&mut w, &thread, json!([{ "kind": "text", "question": "Anything else?" }]));
    let update: AskUpdate = serde_json::from_value(json!({ "ask": other, "add_parts": outward(json!([])), "reason": "one more" })).unwrap();
    assert!(w.send(World::agent(&thread), Command::AskUpdate(update)).is_err());
}

/// An outward draft is edited in Inbox by the member: each field held to
/// its checks, attachments taken out by place (in bounds, deduplicated,
/// never added), `expect_rev` respected, `edited_by_member` set.
#[test]
fn an_outward_draft_is_edited_in_inbox_within_bounds() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Send");
    let ask = raised(&mut w, &thread, outward(attachments()));
    // Never the asking thread's.
    assert!(w.send(World::agent(&thread), edit(&ask, json!({ "kind": "outward_draft", "subject": "Mine" }))).is_err());
    // Out of bounds, empty, too many, a line break in a subject.
    for bad in [
        json!({ "kind": "outward_draft", "remove_attachments": [3] }),
        json!({ "kind": "outward_draft", "to": [] }),
        json!({ "kind": "outward_draft", "to": vec!["a@b.example"; 33] }),
        json!({ "kind": "outward_draft", "subject": "two\nlines" }),
        json!({ "kind": "outward_draft", "body": "" }),
        json!({ "kind": "outward_draft" }),
    ] {
        let refused = w.refused(w.member(), edit(&ask, bad.clone()));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad}: {refused:?}");
    }
    assert!(!w.ask(&ask).parts[0].edited_by_member);
    let done = w.ok(w.member(), edit(&ask, json!({ "kind": "outward_draft", "to": [" sam@supplier.example "], "cc": ["ops@pill.example"], "subject": "Terms accepted", "body": "Hi Sam,\n\nAccepted.", "remove_attachments": [2, 0, 2] })));
    assert!(done.events.iter().any(|e| e.kind == EventKind::AskEdited && e.detail["patch"] == "outward_draft" && e.detail["attachments_removed"] == 2));
    let row = w.ask(&ask);
    assert!(row.parts[0].edited_by_member);
    let PartSpec::OutwardDraft { to, cc, subject, body, attachments, .. } = &row.parts[0].spec else { panic!() };
    assert_eq!((to.as_slice(), cc.as_slice(), subject.as_str(), body.as_str()), (&["sam@supplier.example".to_owned()][..], &["ops@pill.example".to_owned()][..], "Terms accepted", "Hi Sam,\n\nAccepted."));
    assert_eq!(attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["quote.xlsx"]);
    // The same again changes nothing.
    assert!(matches!(w.ok(w.member(), edit(&ask, json!({ "kind": "outward_draft", "subject": "Terms accepted" }))).output, Output::Skipped { .. }));
    // A patch of another kind never edits it, nor this one another kind.
    assert!(w.send(w.member(), edit(&ask, json!({ "kind": "change", "after": "x" }))).is_err());
    let text = raised(&mut w, &thread, json!([{ "kind": "text", "question": "Anything else?" }]));
    assert!(w.send(w.member(), edit(&text, json!({ "kind": "outward_draft", "subject": "x" }))).is_err());
}

/// The member's yes records the outward action in the same step (stamped
/// on the part, of the ask's thread), and the asker is told the final
/// edited payload with its id. Words or a no record nothing; the yes is
/// never taken back.
#[test]
fn a_yes_to_an_outward_draft_records_its_action_atomically() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Send");
    let declined = raised(&mut w, &thread, outward(json!([])));
    w.ok(w.member(), answer(&declined, AnswerValue::No));
    let worded = raised(&mut w, &thread, outward(json!([])));
    w.ok(w.member(), answer(&worded, AnswerValue::Text { text: "Say Monday instead".into() }));
    assert!(outward_actions(&w).is_empty(), "nothing recorded on a no or words");

    let ask = raised(&mut w, &thread, outward(attachments()));
    w.ok(w.member(), edit(&ask, json!({ "kind": "outward_draft", "subject": "Terms accepted", "remove_attachments": [1] })));
    let applied = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(applied.events.iter().any(|e| e.kind == EventKind::OutwardActionRecorded));
    assert!(applied.events.iter().any(|e| e.kind == EventKind::AskAnswered));
    let actions = outward_actions(&w);
    assert_eq!(actions.len(), 1);
    let action = &actions[0];
    assert_eq!((action.kind.as_str(), action.counterparty.as_str(), action.summary.as_str(), action.status), ("email", "alex@supplier.example", "Terms accepted", OutwardActionStatus::Open));
    assert_eq!(action.thread.as_ref(), Some(&thread));
    assert!(action.references.contains(&ask.to_string()) && action.references.contains(&"gmail".to_owned()));
    let row = w.ask(&ask);
    let PartSpec::OutwardDraft { outward_action_id, .. } = &row.parts[0].spec else { panic!() };
    assert_eq!(outward_action_id.as_ref(), Some(&action.id));
    // Told the final payload, as edited, with the action's id.
    let told = told_text(&w, &thread);
    assert!(told.contains("as the member edited it") && told.contains("Terms accepted") && told.contains(action.id.as_str()) && told.contains("We accept the revised terms"), "{told}");
    assert!(told.contains("terms.pdf") && !told.contains("quote.xlsx"), "{told}");
    let refused = w.refused(w.member(), Command::AskTakeBack(serde_json::from_value(json!({ "ask": ask, "part": "p1" })).unwrap()));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
}

fn outward_record(change: Value) -> Command {
    Command::OutwardRecord(serde_json::from_value(change).unwrap())
}

/// Whether an approved draft went is the hub's to say, and the member's:
/// no thread settles its action nor rewords it, while its references and
/// item stay a thread's to change. A pre-flight's action, a channel
/// message's (Pill never sends one), and one a thread recorded itself, are
/// that thread's to settle.
#[test]
fn a_drafts_action_is_never_settled_by_a_thread() {
    let mut w = World::new();
    let project = w.project("Supply");
    let role = w.role("supply-drafter", |r| {
        r.scope = Scope::Project { project: project.clone() };
        r.drafts_outward = true;
    });
    let (thread, beside) = (w.thread_in(&project, &role, "Send"), w.thread_in(&project, &role, "Beside"));
    let ask = raised(&mut w, &thread, outward(json!([])));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let id = outward_actions(&w)[0].id.clone();
    let of = |w: &World| w.store.find::<OutwardAction>(id.as_str()).unwrap().unwrap();
    // Its references first: they are a thread's to change, so they never
    // decide whose it is.
    w.ok(World::agent(&thread), outward_record(json!({ "id": id, "references": ["ticket: 42"] })));
    let before = of(&w);
    for by in [&thread, &beside] {
        for change in [json!({ "status": "resolved" }), json!({ "status": "cancelled" }), json!({ "summary": "Sent" }), json!({ "status": "resolved", "references": ["id: 1"] })] {
            let mut change = change;
            change["id"] = json!(id);
            let refused = w.refused(World::agent(by), outward_record(change.clone()));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{change}: {refused:?}");
        }
    }
    assert_eq!(of(&w), before, "a refused change writes nothing of it");
    // What it says already, said again, changes nothing.
    w.ok(World::agent(&thread), outward_record(json!({ "id": id, "status": "open", "summary": before.summary, "references": ["ticket: 43"] })));
    assert_eq!((of(&w).references, of(&w).status), (vec!["ticket: 43".to_owned()], OutwardActionStatus::Open));
    // The hub settles it; a thread never opens it again; the member may.
    w.hub(outward_record(json!({ "id": id, "status": "cancelled", "summary": "Not sent: quota" }))).unwrap();
    assert_eq!((of(&w).status, of(&w).summary.as_str()), (OutwardActionStatus::Cancelled, "Not sent: quota"));
    assert!(matches!(w.refused(World::agent(&thread), outward_record(json!({ "id": id, "status": "open" }))), Rejected::NotAllowed { .. }));
    w.ok(w.member(), outward_record(json!({ "id": id, "status": "resolved", "summary": "Sent by hand" })));
    assert_eq!(of(&w).status, OutwardActionStatus::Resolved);

    // The hub's word that it sends none itself: then the thread that did says.
    w.ok(World::agent(&thread), outward_record(json!({ "id": id, "status": "cancelled", "summary": "Not sent: quota", "thread_settles_draft": true })));
    assert_eq!((of(&w).status, of(&w).summary.as_str()), (OutwardActionStatus::Cancelled, "Not sent: quota"));

    // An invite's is held as an email's is, whatever kind it is said to be.
    let mut part = outward(json!([]));
    part[0]["channel"] = json!("calendar_invite");
    let invite = raised(&mut w, &thread, part);
    w.ok(w.member(), answer(&invite, AnswerValue::Yes));
    let PartSpec::OutwardDraft { outward_action_id: Some(held), .. } = w.ask(&invite).parts[0].spec.clone() else { panic!() };
    w.ok(World::agent(&thread), outward_record(json!({ "id": held, "kind": "message" })));
    assert!(matches!(w.refused(World::agent(&thread), outward_record(json!({ "id": held, "status": "resolved" }))), Rejected::NotAllowed { .. }));

    // A channel message's, a pre-flight's, and its own.
    let mut part = outward(json!([]));
    part[0]["channel"] = json!("message");
    let message = raised(&mut w, &thread, part);
    w.ok(w.member(), answer(&message, AnswerValue::Yes));
    let gone_ahead = raised(&mut w, &thread, preflight(Some("ledger_entry")));
    w.ok(w.member(), answer(&gone_ahead, AnswerValue::Yes));
    w.ok(World::agent(&thread), outward_record(json!({ "kind": "ticket", "counterparty": "Supplier", "summary": "Asked for a quote" })));
    let others: Vec<_> = outward_actions(&w).into_iter().filter(|a| a.id != id && a.id != held).map(|a| a.id).collect();
    assert_eq!(others.len(), 3);
    for other in others {
        w.ok(World::agent(&thread), outward_record(json!({ "id": other, "status": "resolved", "summary": "Done" })));
    }
}

/// A pre-flight records an outward action on its yes only when it names
/// an `outward_kind`; its facts are bounded and its totals name a currency.
#[test]
fn a_preflight_records_an_action_only_when_it_names_its_kind() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Books");
    let plain = raised(&mut w, &thread, preflight(None));
    w.ok(w.member(), answer(&plain, AnswerValue::Yes));
    assert!(outward_actions(&w).is_empty());
    let logged = raised(&mut w, &thread, preflight(Some("ledger_entry")));
    w.ok(w.member(), answer(&logged, AnswerValue::Yes));
    let actions = outward_actions(&w);
    assert_eq!(actions.len(), 1);
    assert_eq!((actions[0].kind.as_str(), actions[0].counterparty.as_str(), actions[0].summary.as_str()), ("ledger_entry", "Xero: Pill Technologies", "Post the journal entry"));
    let PartSpec::PreflightApproval { outward_action_id, .. } = &w.ask(&logged).parts[0].spec else { panic!() };
    assert_eq!(outward_action_id.as_ref(), Some(&actions[0].id));
    for (field, value) in [
        ("totals", json!({ "currency": "" })),
        ("facts", json!(vec![json!({ "label": "a", "value": "b" }); 17])),
        ("line_items", json!([{ "description": "x", "quantity": -1.0 }])),
        ("approve_label", json!("x".repeat(41))),
        ("outward_kind", json!("Two Words")),
        ("target", json!("")),
    ] {
        let mut part = preflight(None);
        part[0][field] = value;
        let refused = w.refused(World::agent(&thread), Command::AskRaise(raise_of(&thread, part)));
        assert!(matches!(refused, Rejected::AskRefused { .. }), "{field}: {refused:?}");
    }
}

/// A lease's yes is refused while its vault is locked, unlocking, in
/// error, or its unlock ran out; unlocked, the yes stamps a `slse_` lease
/// with its expiry, active; a no denies it. Only the hub moves the vault
/// and lease; a lease once ended never comes back. No value anywhere.
#[test]
fn a_lease_is_lent_only_from_an_unlocked_vault() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Deploy");
    let ask = raised(&mut w, &thread, lease_parts());
    let refused = w.refused(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(matches!(refused, Rejected::Conflict { .. }), "locked: {refused:?}");
    for state in [VaultLockState::Unlocking, VaultLockState::Error] {
        w.hub(lease_status(&ask, Some(state), None, None, None)).unwrap();
        assert!(matches!(w.refused(w.member(), answer(&ask, AnswerValue::Yes)), Rejected::Conflict { .. }), "{state:?}");
    }
    // Only the hub, and an unlock says until when, later than now.
    assert!(w.send(World::agent(&thread), lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).is_err());
    assert!(w.send(w.member(), lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).is_err());
    assert!(w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now), None, None)).is_err());
    assert!(w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), None, Some(SecretLeaseStatus::Active), None)).is_err());
    let unlocked = w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
    assert!(unlocked.events.iter().any(|e| e.kind == EventKind::AskSecretLeaseStatus));
    // The unlock ran out.
    w.pass(60_000);
    assert!(matches!(w.refused(w.member(), answer(&ask, AnswerValue::Yes)), Rejected::Conflict { .. }), "expired unlock");
    w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = w.ask(&ask);
    let PartSpec::SecretLease { lease_id, lease_expires_at, lease_status: status, .. } = &row.parts[0].spec else { panic!() };
    let lease = lease_id.clone().expect("a lease");
    assert!(lease_id_ok(&lease), "{lease}");
    assert_eq!((*lease_expires_at, *status), (Some(w.now + 900_000), Some(SecretLeaseStatus::Active)));
    let told = told_text(&w, &thread);
    assert!(told.contains(&lease) && told.contains("api.cloudflare.com") && told.contains("CLOUDFLARE_API_TOKEN"), "{told}");
    // Another lease's id is refused; used, then nothing brings it back.
    assert!(w.hub(lease_status(&ask, None, None, Some(SecretLeaseStatus::Used), Some("slse_01ARZ3NDEKTSV4RRFFQ69G5FA9".into()))).is_err());
    w.hub(lease_status(&ask, None, None, Some(SecretLeaseStatus::Used), Some(lease.clone()))).unwrap();
    assert!(w.hub(lease_status(&ask, None, None, Some(SecretLeaseStatus::Active), Some(lease.clone()))).is_err());
    assert!(matches!(w.hub(lease_status(&ask, None, None, Some(SecretLeaseStatus::Used), Some(lease))).unwrap().output, Output::Skipped { .. }));

    let denied = raised(&mut w, &thread, lease_parts());
    w.ok(w.member(), answer(&denied, AnswerValue::No));
    let PartSpec::SecretLease { lease_id, lease_status: status, .. } = &w.ask(&denied).parts[0].spec else { panic!() };
    assert_eq!((lease_id.as_deref(), *status), (None, Some(SecretLeaseStatus::Denied)));
}

/// What the asking thread was last told by the hub, whole.
fn told_text(w: &World, thread: &ThreadId) -> String {
    w.store
        .find::<Thread>(thread.as_str())
        .unwrap()
        .unwrap()
        .queued
        .iter()
        .rev()
        .find(|m| matches!(m.by, Actor::Hub))
        .map(|m| m.text.clone())
        .unwrap_or_default()
}

/// A thread whose role drafts outward, as a thread raising an outward
/// draft must be.
fn drafter(w: &mut World, title: &str) -> ThreadId {
    let project = w.project(&format!("{title} project"));
    let role = w.role(&format!("{title} drafter").to_lowercase().replace(' ', "-"), |r| {
        r.scope = Scope::Project { project: project.clone() };
        r.drafts_outward = true;
    });
    w.thread_in(&project, &role, title)
}

fn take_back(ask: &AskId, part: &str) -> Command {
    Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: part.into() })
}

/// An acted yes (an outward action recorded, a lease lent) is never
/// cleared by a branch it hangs on being taken back.
#[test]
fn an_acted_yes_is_never_cleared_by_its_branch() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Branches");
    for (kind, follow) in [("draft", outward(json!([]))), ("lease", lease_parts())] {
        let mut part = follow[0].clone();
        part["id"] = json!("p2");
        part["when"] = json!({ "equals": { "part": "p1", "value": "yes" } });
        let parts = json!([{ "id": "p1", "kind": "approve", "action": "Go ahead", "does": "Starts it", "where": "Here", "undo": "Stop it" }, part]);
        let ask = raised(&mut w, &thread, parts);
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        if kind == "lease" {
            w.hub(Command::HubAskSecretLeaseStatus(AskSecretLeaseStatus { ask: ask.clone(), part: "p2".into(), vault_state: Some(VaultLockState::Unlocked), vault_unlocked_until: Some(w.now + 60_000), lease_id: None, lease_expires_at: None, lease_status: None, verified_via: Some("face_id".into()) })).unwrap();
        }
        let yes = Command::AskAnswer(AskAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Vec::new(), ask: ask.clone(), part: "p2".into(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: None });
        w.ok(w.member(), yes);
        assert!(w.ask(&ask).parts[1].acted_yes(), "{kind}");
        let refused = w.refused(w.member(), take_back(&ask, "p1"));
        assert!(matches!(refused, Rejected::Conflict { .. }), "{kind}: {refused:?}");
        assert!(w.ask(&ask).parts[1].answer.is_some(), "{kind}: kept");
    }
}

/// An approval (`p1`), then an optional part (`p2`) asked on its yes: with
/// `p1` answered either way the ask is answered, `p2` still unanswered.
fn then_optional(follow: &Value) -> Value {
    let mut part = follow[0].clone();
    part["id"] = json!("p2");
    part["required"] = json!(false);
    part["when"] = json!({ "equals": { "part": "p1", "value": "yes" } });
    json!([{ "id": "p1", "kind": "approve", "action": "Go ahead", "does": "Starts it", "where": "Here", "undo": "Stop it" }, part])
}

fn on_p2(command: Command) -> Command {
    match command {
        Command::AskAnswer(a) => Command::AskAnswer(AskAnswer { part: "p2".into(), ..a }),
        Command::AskEdit(e) => Command::AskEdit(AskEdit { part: "p2".into(), ..e }),
        other => other,
    }
}

/// An answered ask's draft is edited while it is asked and unanswered, and
/// its late yes records and tells it as edited; once answered it is not.
#[test]
fn an_answered_asks_waiting_draft_is_edited_and_sent_as_edited() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Late edit");
    let ask = raised(&mut w, &thread, then_optional(&outward(attachments())));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = w.ask(&ask);
    assert!(row.state == AskState::Answered && row.part_is_active("p2") && row.parts[1].answer.is_none());
    let seen = row.own_revision();

    // The member's alone, and held to the same checks, as on an open ask.
    assert!(w.send(World::agent(&thread), on_p2(edit(&ask, json!({ "kind": "outward_draft", "subject": "Mine" })))).is_err());
    assert!(matches!(w.refused(w.member(), on_p2(edit(&ask, json!({ "kind": "outward_draft", "to": [] })))), Rejected::Invalid { .. }));
    let done = w.ok(w.member(), on_p2(edit(&ask, json!({ "kind": "outward_draft", "subject": "Terms accepted", "remove_attachments": [1] }))));
    assert!(done.events.iter().any(|e| e.kind == EventKind::AskEdited && e.detail["part"] == "p2"));
    let row = w.ask(&ask);
    assert!(row.state == AskState::Answered && row.parts[1].edited_by_member, "edited, its ask answered still");
    assert!(outward_actions(&w).is_empty(), "an edit sends nothing");

    // A yes or an edit against the draft before the edit is refused.
    let mut stale = on_p2(answer(&ask, AnswerValue::Yes));
    if let Command::AskAnswer(a) = &mut stale {
        a.expect_rev = Some(seen);
    }
    assert!(matches!(w.refused(w.member(), stale), Rejected::Conflict { .. }));
    let mut again = on_p2(edit(&ask, json!({ "kind": "outward_draft", "subject": "Again" })));
    if let Command::AskEdit(e) = &mut again {
        e.expect_rev = Some(seen);
    }
    assert!(matches!(w.refused(w.member(), again), Rejected::Conflict { .. }));

    w.ok(w.member(), on_p2(answer(&ask, AnswerValue::Yes)));
    let actions = outward_actions(&w);
    assert_eq!(actions.iter().map(|a| a.summary.as_str()).collect::<Vec<_>>(), ["Terms accepted"]);
    let told = told_text(&w, &thread);
    assert!(told.contains("as the member edited it") && told.contains("Terms accepted") && !told.contains("quote.xlsx"), "{told}");

    let refused = w.refused(w.member(), on_p2(edit(&ask, json!({ "kind": "outward_draft", "subject": "Too late" }))));
    assert!(matches!(refused, Rejected::Conflict { .. }), "answered: {refused:?}");
}

/// A draft its answered ask does not ask, or one of a withdrawn ask, is
/// never edited.
#[test]
fn a_draft_not_asked_or_withdrawn_is_never_edited() {
    let mut w = World::new();
    let thread = drafter(&mut w, "No late edit");
    let change = json!({ "kind": "outward_draft", "subject": "Changed" });
    let unasked = raised(&mut w, &thread, then_optional(&outward(json!([]))));
    w.ok(w.member(), answer(&unasked, AnswerValue::No));
    assert!(w.ask(&unasked).state == AskState::Answered && !w.ask(&unasked).part_is_active("p2"));
    let withdrawn = raised(&mut w, &thread, outward(json!([])));
    w.ok(World::agent(&thread), Command::AskWithdraw(serde_json::from_value(json!({ "ask": withdrawn, "note": "no longer needed" })).unwrap()));
    for (ask, command) in [(&unasked, on_p2(edit(&unasked, change.clone()))), (&withdrawn, edit(&withdrawn, change.clone()))] {
        let refused = w.refused(w.member(), command);
        assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
        assert!(w.ask(ask).parts.iter().all(|p| !p.edited_by_member));
    }
}

/// Only an outward draft is edited on an answered ask: a plain draft or a
/// proposal still waiting there is refused, as answered, and stays as it is.
#[test]
fn an_answered_asks_waiting_message_or_proposal_is_never_edited() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Late words");
    for (follow, patch) in [
        (json!([{ "kind": "draft", "recipient": "Dana Reyes", "text": "See you at ten." }]), json!({ "kind": "draft", "messages": ["See you at noon."] })),
        (json!([{ "kind": "change", "of": { "kind": "rule" }, "after": "Book venues a month ahead." }]), json!({ "kind": "change", "after": "Book venues a week ahead." })),
    ] {
        // The member's to answer, not Hive's.
        let mut raise = raise_of(&thread, then_optional(&follow));
        raise.to = Some(w.owner.clone());
        let ask = made(&w.ok(World::agent(&thread), Command::AskRaise(raise)));
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        let before = w.ask(&ask);
        assert!(before.state == AskState::Answered && before.part_is_active("p2") && before.parts[1].answer.is_none());
        let refused = w.refused(w.member(), on_p2(edit(&ask, patch.clone())));
        let Rejected::Conflict { reason } = &refused else { panic!("{patch}: {refused:?}") };
        assert!(reason.contains("answered or withdrawn"), "{patch}: {reason}");
        assert_eq!(w.ask(&ask), before, "{patch}");
    }
}

/// On an answered ask, an outward draft's patch fits an outward draft
/// alone, no other kind's patch fits one, and an ask addressed to one
/// member is never another's to edit.
#[test]
fn an_answered_asks_draft_takes_only_its_own_patch_from_its_own_member() {
    let (db, mut w) = on_disk("late-patch");
    let thread = drafter(&mut w, "Late patch");
    let outwards = json!({ "kind": "outward_draft", "subject": "Changed" });
    let other = raised(&mut w, &thread, then_optional(&preflight(None)));
    let mut raise = raise_of(&thread, then_optional(&outward(json!([]))));
    raise.to = Some(w.owner.clone());
    let draft = made(&w.ok(World::agent(&thread), Command::AskRaise(raise)));
    for ask in [&other, &draft] {
        w.ok(w.member(), answer(ask, AnswerValue::Yes));
        assert!(w.ask(ask).state == AskState::Answered && w.ask(ask).part_is_active("p2"));
    }
    let before = (w.ask(&other), w.ask(&draft));

    let refused = w.refused(w.member(), on_p2(edit(&other, outwards.clone())));
    let Rejected::Invalid { reason } = &refused else { panic!("{refused:?}") };
    assert!(reason.contains("only an outward draft"), "{reason}");
    for patch in [json!({ "kind": "draft", "messages": ["Changed"] }), json!({ "kind": "change", "after": "Changed" })] {
        let refused = w.refused(w.member(), on_p2(edit(&draft, patch.clone())));
        assert!(matches!(refused, Rejected::Conflict { .. }), "{patch}: {refused:?}");
    }
    let sam = another_member(&w, &db, "Sam");
    let refused = w.refused(Actor::Member { member: sam }, on_p2(edit(&draft, outwards.clone())));
    let Rejected::NotAllowed { reason } = &refused else { panic!("{refused:?}") };
    assert!(reason.contains("another member"), "{reason}");
    assert_eq!((w.ask(&other), w.ask(&draft)), before, "nothing changed");

    w.ok(w.member(), on_p2(edit(&draft, outwards)));
    assert!(w.ask(&draft).parts[1].edited_by_member, "its own member's");
}

/// The member's own edit moves the draft on: an answer or edit made
/// against the draft before it is refused, as against an asker's rewrite.
#[test]
fn an_answer_against_the_draft_before_an_edit_is_refused() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Edits");
    let ask = raised(&mut w, &thread, outward(json!([])));
    let seen = w.ask(&ask).own_revision();
    w.ok(w.member(), edit(&ask, json!({ "kind": "outward_draft", "subject": "Changed" })));
    let row = w.ask(&ask);
    assert!(row.parts[0].edited_rev.is_some() && row.parts[0].updated_rev == Revision::ZERO, "the asker's rewrite stays its own");
    let stale = Command::AskAnswer(AskAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: Some(seen) });
    assert!(matches!(w.refused(w.member(), stale), Rejected::Conflict { .. }));
    let mut again = edit(&ask, json!({ "kind": "outward_draft", "subject": "Again" }));
    if let Command::AskEdit(e) = &mut again {
        e.expect_rev = Some(seen);
    }
    assert!(matches!(w.refused(w.member(), again), Rejected::Conflict { .. }));
    let fresh = w.ask(&ask).own_revision();
    let current = Command::AskAnswer(AskAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: Some(fresh) });
    w.ok(w.member(), current);
}

/// A lease's host is a host (canonical, lowercase), its vault's id
/// lowercase; text that could read otherwise than it is (bidi overrides,
/// zero-width marks) is refused; a lease is a thread's; a Deliverable a
/// thread names is one it sees, and a profile named is there.
#[test]
fn hosts_spoofing_references_and_canonical_ids() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Checks");
    for host in ["*.example.com", "api.example.com/path", "user@api.example.com", "api example.com", "ápi.example.com", "api.example.com:0", "api.example.com:70000", "-api.example.com"] {
        let mut part = lease_parts();
        part[0]["target_host"] = json!(host);
        assert!(matches!(w.refused(World::agent(&thread), Command::AskRaise(raise_of(&thread, part))), Rejected::AskRefused { .. }), "{host}");
    }
    for spoof in ["Pay \u{202E}evil", "pay\u{200B}pal", "\u{FEFF}Invoice"] {
        let text: String = serde_json::from_str(&format!("\"{spoof}\"")).unwrap();
        let mut part = outward(json!([]));
        part[0]["subject"] = json!(text);
        assert!(matches!(w.refused(World::agent(&thread), Command::AskRaise(raise_of(&thread, part))), Rejected::AskRefused { .. }), "{spoof}");
    }
    let mut part = lease_parts();
    part[0]["target_host"] = json!("API.Cloudflare.com:443");
    part[0]["vault_integration"] = json!("BitWarden");
    let ask = raised(&mut w, &thread, part);
    let PartSpec::SecretLease { target_host, vault_integration, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!((target_host.as_str(), vault_integration.as_str()), ("api.cloudflare.com:443", "bitwarden"));
    for host in ["10.0.0.1:8200", "[::1]:8200", "vault.internal"] {
        let mut part = lease_parts();
        part[0]["target_host"] = json!(host);
        raised(&mut w, &thread, part);
    }
    // A lease is a thread's.
    let refused = w.refused(w.member(), Command::AskRaise(serde_json::from_value(json!({ "title": "Lend it?", "context": CONTEXT, "parts": lease_parts(), "blocking": false })).unwrap()));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    // A Deliverable the thread does not see, a profile not there.
    let unseen = outward(json!([{ "name": "x.pdf", "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FA9" }]));
    assert!(w.send(World::agent(&thread), Command::AskRaise(raise_of(&thread, unseen))).is_err());
    let mut missing = preflight(None);
    missing[0]["profile_id"] = json!("ipf_01ARZ3NDEKTSV4RRFFQ69G5FA9");
    assert!(w.send(World::agent(&thread), Command::AskRaise(raise_of(&thread, missing))).is_err());
    // Words are kept trimmed: an edit to the same words is no edit.
    let mut padded = outward(json!([]));
    padded[0]["subject"] = json!("  Revised terms accepted  ");
    let ask = raised(&mut w, &thread, padded);
    assert!(matches!(w.ok(w.member(), edit(&ask, json!({ "kind": "outward_draft", "subject": "Revised terms accepted" }))).output, Output::Skipped { .. }));
    assert!(!w.ask(&ask).parts[0].edited_by_member);
}

/// A lease lent ends with its ask withdrawn; a withdrawn ask's lease may
/// still be marked ended, never unlocked again. A lease's no taken back
/// waits again.
#[test]
fn a_withdrawn_ask_ends_its_lease() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Withdraw");
    // Open still (a second part waits), so it may be withdrawn lent.
    let mut parts = lease_parts();
    parts.as_array_mut().unwrap().push(json!({ "id": "p2", "kind": "text", "question": "Anything else?" }));
    let ask = raised(&mut w, &thread, parts);
    w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let PartSpec::SecretLease { lease_id, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    let lease = lease_id.clone().unwrap();
    w.ok(World::agent(&thread), Command::AskWithdraw(serde_json::from_value(json!({ "ask": ask, "note": "no longer needed" })).unwrap()));
    let PartSpec::SecretLease { lease_status: status, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!(*status, Some(SecretLeaseStatus::Revoked));
    assert!(matches!(w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap().output, Output::Skipped { .. }));
    assert!(matches!(w.hub(lease_status(&ask, None, None, Some(SecretLeaseStatus::Revoked), Some(lease))).unwrap().output, Output::Skipped { .. }));

    let denied = raised(&mut w, &thread, lease_parts());
    w.ok(w.member(), answer(&denied, AnswerValue::No));
    w.ok(w.member(), take_back(&denied, "p1"));
    let PartSpec::SecretLease { lease_status: status, .. } = &w.ask(&denied).parts[0].spec else { panic!() };
    assert_eq!(*status, Some(SecretLeaseStatus::Pending));
}

// ---- Review 2 residuals (NI-P3-C follow-up) ----

/// A pre-flight that pins a Deliverable's revision pins one of its own: a
/// revision of another Deliverable, or one not there, is refused naming
/// both; its own, or none (the head), is kept.
#[test]
fn a_preflight_pins_only_its_deliverables_own_revision() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Pinned");
    let ours = deliverable(&mut w, "terms.pdf");
    let theirs = deliverable(&mut w, "other.pdf");
    let our_rev = revision(&mut w, &ours, 1);
    let their_rev = revision(&mut w, &theirs, 2);
    let pinned = |deliverable: &DeliverableId, revision: Option<&DeliverableRevisionId>| {
        let mut part = preflight(None);
        part[0]["deliverables"] = json!([{ "deliverable": deliverable, "title": "Terms", "revision": revision }]);
        part
    };
    for (rev, why) in [(their_rev.clone(), "another's"), (DeliverableRevisionId::from_ulid(ulid::Ulid::new()), "not there")] {
        let refused = w.refused(w.member(), Command::AskRaise(raise_of(&thread, pinned(&ours, Some(&rev)))));
        let Rejected::Invalid { reason } = &refused else { panic!("{why}: {refused:?}") };
        assert!(reason.contains(rev.as_str()) && reason.contains(ours.as_str()), "{why}: {reason}");
    }
    for (deliverable, rev) in [(&ours, Some(&our_rev)), (&theirs, Some(&their_rev)), (&ours, None)] {
        let ask = made(&w.ok(w.member(), Command::AskRaise(raise_of(&thread, pinned(deliverable, rev)))));
        let PartSpec::PreflightApproval { deliverables, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
        assert_eq!(deliverables[0].revision.as_ref(), rev);
    }
}

/// The same for a thread, which sees only some Deliverables: one it sees,
/// pinned with a revision of one it does not (behind a sealed wall), is
/// refused in the words a revision that is not there is, so nothing of the
/// hidden one is told; and the hidden one itself reads as not there.
#[test]
fn a_threads_preflight_never_pins_a_hidden_deliverables_revision() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Pins");
    let sealed = w.project("Vault project");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(vault) }));
    let project = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project;
    let seen = deliverable_in(&mut w, project, "terms.pdf");
    let hidden = deliverable_in(&mut w, Some(sealed), "secret.pdf");
    let seen_rev = revision(&mut w, &seen, 1);
    let hidden_rev = revision(&mut w, &hidden, 2);
    let pinned = |deliverable: &DeliverableId, revision: &DeliverableRevisionId| {
        let mut part = preflight(None);
        part[0]["deliverables"] = json!([{ "deliverable": deliverable, "title": "Terms", "revision": revision }]);
        raise_of(&thread, part)
    };
    let mut reasons = Vec::new();
    for rev in [hidden_rev.clone(), DeliverableRevisionId::from_ulid(ulid::Ulid::new())] {
        let refused = w.refused(World::agent(&thread), Command::AskRaise(pinned(&seen, &rev)));
        let Rejected::Invalid { reason } = &refused else { panic!("{refused:?}") };
        assert!(reason.contains(seen.as_str()) && !reason.contains(hidden.as_str()), "{reason}");
        reasons.push(reason.replace(rev.as_str(), "<revision>"));
    }
    assert_eq!(reasons[0], reasons[1], "a hidden one's reads as one not there");
    let refused = w.refused(World::agent(&thread), Command::AskRaise(pinned(&hidden, &hidden_rev)));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
    let ask = made(&w.ok(World::agent(&thread), Command::AskRaise(pinned(&seen, &seen_rev))));
    let PartSpec::PreflightApproval { deliverables, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!(deliverables[0].revision.as_ref(), Some(&seen_rev));
}

/// A lease's no cleared by its branch being taken back waits again
/// (`pending`), as one taken back itself does: nothing was lent on it.
#[test]
fn a_lease_no_cleared_by_its_branch_waits_again() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Branch no");
    let mut lease = lease_parts()[0].clone();
    lease["id"] = json!("p2");
    lease["when"] = json!({ "equals": { "part": "p1", "value": "yes" } });
    let parts = json!([{ "id": "p1", "kind": "approve", "action": "Go ahead", "does": "Starts it", "where": "Here", "undo": "Stop it" }, lease]);
    let ask = raised(&mut w, &thread, parts);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let no = Command::AskAnswer(AskAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Vec::new(), ask: ask.clone(), part: "p2".into(), value: AnswerValue::No, note: String::new(), through: "web".into(), expect_rev: None });
    w.ok(w.member(), no);
    let status = |w: &World| match &w.ask(&ask).parts[1].spec {
        PartSpec::SecretLease { lease_status, lease_id, .. } => (*lease_status, lease_id.clone()),
        _ => panic!(),
    };
    assert_eq!(status(&w), (Some(SecretLeaseStatus::Denied), None));
    w.ok(w.member(), take_back(&ask, "p1"));
    let row = w.ask(&ask);
    assert!(row.parts[1].answer.is_none(), "cleared with its branch");
    assert_eq!(status(&w), (Some(SecretLeaseStatus::Pending), None), "waits again");
    // Asked again, it may be lent: unlocked, the yes lends it.
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    w.hub(Command::HubAskSecretLeaseStatus(AskSecretLeaseStatus { ask: ask.clone(), part: "p2".into(), vault_state: Some(VaultLockState::Unlocked), vault_unlocked_until: Some(w.now + 60_000), lease_id: None, lease_expires_at: None, lease_status: None, verified_via: Some("passkey".into()) })).unwrap();
    let yes = Command::AskAnswer(AskAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Vec::new(), ask: ask.clone(), part: "p2".into(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: None });
    w.ok(w.member(), yes);
    let (lease_status, lease_id) = status(&w);
    assert_eq!(lease_status, Some(SecretLeaseStatus::Active));
    assert!(lease_id.is_some_and(|id| lease_id_ok(&id)));
}

/// A yes acted on at once (an outward action recorded, a lease lent) is
/// never asked again by `answer_used`, even when what it was given on
/// moved: it stays answered, and nothing is marked asked again.
#[test]
fn answer_used_never_asks_an_acted_yes_again() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Used");
    let draft = raised(&mut w, &thread, outward(json!([])));
    w.ok(w.member(), answer(&draft, AnswerValue::Yes));
    let logged = raised(&mut w, &thread, preflight(Some("ledger_entry")));
    w.ok(w.member(), answer(&logged, AnswerValue::Yes));
    let lent = raised(&mut w, &thread, lease_parts());
    w.hub(lease_status(&lent, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
    w.ok(w.member(), answer(&lent, AnswerValue::Yes));
    for ask in [&draft, &logged, &lent] {
        let before = w.ask(ask);
        assert!(before.parts[0].acted_yes(), "{ask}");
        let used = w.hub(Command::HubAnswerUsed(AnswerUse { ask: ask.clone(), part: "p1".into(), draft: None, spend: None, last_message: Some("They wrote again".into()), unapplied: None })).unwrap();
        let Output::AnswerNotUsed { reason, asked_again } = &used.output else { panic!("{ask}: {:?}", used.output) };
        assert!(!asked_again && reason.contains("never asked again"), "{ask}: {reason}");
        let after = w.ask(ask);
        assert_eq!(after.parts[0].answer, before.parts[0].answer, "{ask}: the yes stands");
        assert!(after.parts[0].asked_again.is_none() && after.parts[0].acted_yes(), "{ask}");
        assert_eq!(after.state, before.state, "{ask}");
    }
}

/// An ask that lends a secret is addressed to the owner or to no one:
/// another member (who could neither unlock nor revoke it) is refused,
/// naming why; other asks may still be addressed to that member.
#[test]
fn a_lease_is_never_addressed_to_a_member_not_the_owner() {
    let (db, mut w) = on_disk("lease-to");
    let thread = drafter(&mut w, "Addressed");
    let sam = another_member(&w, &db, "Sam");
    let to = |parts: Value, member: &MemberId| -> AskRaise {
        let mut raise = raise_of(&thread, parts);
        raise.to = Some(member.clone());
        raise
    };
    let refused = w.refused(World::agent(&thread), Command::AskRaise(to(lease_parts(), &sam)));
    let Rejected::Invalid { reason } = &refused else { panic!("{refused:?}") };
    assert!(reason.contains("owner") && reason.contains("Sam"), "{reason}");
    // Mixed with other parts, all the same.
    let mut mixed = lease_parts();
    mixed.as_array_mut().unwrap().push(json!({ "id": "p2", "kind": "text", "question": "Anything else?" }));
    assert!(matches!(w.refused(World::agent(&thread), Command::AskRaise(to(mixed, &sam))), Rejected::Invalid { .. }));
    // To the owner, or to no one, it is raised; to Sam, any other ask.
    let owner = w.owner.clone();
    let ask = made(&w.ok(World::agent(&thread), Command::AskRaise(to(lease_parts(), &owner))));
    assert_eq!(w.ask(&ask).to.as_ref(), Some(&owner));
    raised(&mut w, &thread, lease_parts());
    let text = made(&w.ok(World::agent(&thread), Command::AskRaise(to(json!([{ "kind": "text", "question": "Which day?" }]), &sam))));
    assert_eq!(w.ask(&text).to.as_ref(), Some(&sam));
}

/// A lease ask with no `to` is in every member's Inbox, and only the owner
/// lends on it: another member's yes is refused, its vault unlocked or
/// not, in Inbox or on the thread, and changes nothing. The owner's yes
/// lends it, and any member may still say no.
#[test]
fn only_the_owner_lends_a_lease_addressed_to_no_one() {
    let (db, mut w) = on_disk("lease-yes");
    let thread = drafter(&mut w, "Lent");
    let sam = another_member(&w, &db, "Sam");
    let as_sam = Actor::Member { member: sam.clone() };
    let ask = raised(&mut w, &thread, lease_parts());
    assert!(w.ask(&ask).to.is_none(), "the premise: addressed to no one");
    let owners_alone = |refused: Rejected, when: &str| {
        let Rejected::NotAllowed { reason } = &refused else { panic!("{when}: {refused:?}") };
        assert!(reason.contains("owner"), "{when}: {reason}");
    };
    // Locked, the owner's role is what refuses it: the lock is not told.
    owners_alone(w.refused(as_sam.clone(), answer(&ask, AnswerValue::Yes)), "locked");
    w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
    owners_alone(w.refused(as_sam.clone(), answer(&ask, AnswerValue::Yes)), "unlocked");
    // Nor through the thread it was raised on, answered there.
    let on_thread: Command = serde_json::from_value(json!({ "name": "thread.respond", "args": { "thread": thread, "request": ask, "response": { "kind": "yes" } } })).unwrap();
    owners_alone(w.refused(as_sam.clone(), on_thread), "on its thread");
    let row = w.ask(&ask);
    assert!(row.parts[0].answer.is_none() && row.state == AskState::Open, "nothing given");
    let PartSpec::SecretLease { lease_id, lease_status: status, .. } = &row.parts[0].spec else { panic!() };
    assert_eq!((lease_id.as_deref(), *status), (None, Some(SecretLeaseStatus::Pending)), "nothing lent");
    // What is not a lease is still any member's to approve.
    let other = raised(&mut w, &thread, preflight(None));
    w.ok(as_sam.clone(), answer(&other, AnswerValue::Yes));
    // The owner lends it; another member may decline one.
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let PartSpec::SecretLease { lease_id, lease_status: status, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert!(lease_id.is_some() && *status == Some(SecretLeaseStatus::Active));
    let declined = raised(&mut w, &thread, lease_parts());
    w.ok(as_sam, answer(&declined, AnswerValue::No));
    let PartSpec::SecretLease { lease_id, lease_status: status, .. } = &w.ask(&declined).parts[0].spec else { panic!() };
    assert_eq!((lease_id.as_deref(), *status), (None, Some(SecretLeaseStatus::Denied)));
}

/// Answering several asks at once ("Take all") never lends a lease, to
/// anyone: its ask is left as it was, whoever answers, and what was sent
/// beside it is taken. The owner lends it by its own yes.
#[test]
fn a_lease_is_never_lent_among_several_answers() {
    let (db, mut w) = on_disk("lease-many");
    let thread = drafter(&mut w, "Many");
    let sam = another_member(&w, &db, "Sam");
    let lease = raised(&mut w, &thread, lease_parts());
    w.hub(lease_status(&lease, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
    let lent = |w: &World| match &w.ask(&lease).parts[0].spec {
        PartSpec::SecretLease { lease_id, lease_status, .. } => (lease_id.is_some(), *lease_status),
        _ => panic!(),
    };
    for (n, member) in [sam, w.owner.clone()].into_iter().enumerate() {
        let beside_thread = drafter(&mut w, &format!("Beside {n}"));
        // Theirs to answer, not Hive's.
        let mut raise = raise_of(&beside_thread, json!([{ "kind": "approve", "action": "Go ahead", "does": "Starts it", "where": "Here", "undo": "Stop it" }]));
        raise.to = Some(member.clone());
        let beside = made(&w.ok(World::agent(&beside_thread), Command::AskRaise(raise)));
        let many: Command = serde_json::from_value(json!({ "name": "ask.answer_many", "args": { "through": "web", "answers": [
            { "ask": lease, "part": "p1", "value": { "kind": "yes" } },
            { "ask": beside, "part": "p1", "value": { "kind": "yes" } }
        ] } }))
        .unwrap();
        let done = w.ok(Actor::Member { member }, many);
        let Output::Batch { answered, left, left_asks } = &done.output else { panic!("{:?}", done.output) };
        assert_eq!((*answered, *left, left_asks.as_slice()), (1, 1, std::slice::from_ref(&lease)));
        assert_eq!(w.ask(&beside).state, AskState::Answered);
        let row = w.ask(&lease);
        assert!(row.parts[0].answer.is_none() && row.state == AskState::Open, "nothing given");
        assert_eq!(lent(&w), (false, Some(SecretLeaseStatus::Pending)), "nothing lent");
    }
    w.ok(w.member(), answer(&lease, AnswerValue::Yes));
    assert_eq!(lent(&w), (true, Some(SecretLeaseStatus::Active)));
}

/// An owner whose access was revoked lends nothing. The store turns them
/// away before any ask is read; and the lease's own check holds without
/// it, put here to a row it alone refuses (the store reads the column, the
/// check the row's body).
#[test]
fn a_revoked_owner_lends_no_lease() {
    let (db, mut w) = on_disk("lease-revoked");
    let thread = drafter(&mut w, "Revoked");
    let ask = raised(&mut w, &thread, lease_parts());
    w.hub(lease_status(&ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
    let revoke = |w: &World, column: bool| {
        let raw = rusqlite::Connection::open(db.0.join("record.db")).unwrap();
        let rows = raw.execute("UPDATE r_member SET body = json_set(body, '$.revoked', json('true')), revoked = ?2 WHERE id = ?1", rusqlite::params![w.owner.as_str(), column]).unwrap();
        assert_eq!(rows, 1);
    };
    for (column, says) in [(false, "owner"), (true, "no longer has access")] {
        revoke(&w, column);
        let owner = w.store.find::<Member>(w.owner.as_str()).unwrap().unwrap();
        assert!(owner.revoked && owner.role == MemberRole::Owner, "the premise");
        let refused = w.refused(w.member(), answer(&ask, AnswerValue::Yes));
        let Rejected::NotAllowed { reason } = &refused else { panic!("{refused:?}") };
        assert!(reason.contains(says), "{reason}");
        let row = w.ask(&ask);
        assert!(row.parts[0].answer.is_none() && row.state == AskState::Open, "nothing given");
        let PartSpec::SecretLease { lease_id, lease_status: status, .. } = &row.parts[0].spec else { panic!() };
        assert_eq!((lease_id.as_deref(), *status), (None, Some(SecretLeaseStatus::Pending)), "nothing lent");
    }
}

/// An outward draft's subject takes an emoji sequence joined by a
/// zero-width joiner, raised and edited; a joiner anywhere else is
/// refused as spoofing.
#[test]
fn an_outward_subject_takes_emoji_joined_sequences() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Emoji");
    let coder = "Shipped \u{1F469}\u{200D}\u{1F4BB}";
    let mut part = outward(json!([]));
    part[0]["subject"] = json!(coder);
    let ask = raised(&mut w, &thread, part);
    let PartSpec::OutwardDraft { subject, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!(subject, coder);
    let family = "Family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    w.ok(w.member(), edit(&ask, json!({ "kind": "outward_draft", "subject": family })));
    let PartSpec::OutwardDraft { subject, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!(subject, family);
    for bad in ["two\u{2028}lines", "two\u{2029}paragraphs", "pay\u{200D}pal", "\u{200D}\u{1F4BB}", "\u{1F469}\u{200D}", "Pay \u{202E}evil \u{1F469}\u{200D}\u{1F4BB}", "two\nlines \u{1F469}\u{200D}\u{1F4BB}"] {
        let mut part = outward(json!([]));
        part[0]["subject"] = json!(bad);
        assert!(matches!(w.refused(World::agent(&thread), Command::AskRaise(raise_of(&thread, part))), Rejected::AskRefused { .. }), "{bad:?}");
        assert!(matches!(w.refused(w.member(), edit(&ask, json!({ "kind": "outward_draft", "subject": bad }))), Rejected::Invalid { .. }), "{bad:?}");
    }
}

/// A lease's host a resolver reads as IPv4 in a form not canonical is
/// refused at raise; a canonical address is kept.
#[test]
fn a_lease_host_in_a_numeric_form_not_canonical_is_refused() {
    let mut w = World::new();
    let thread = drafter(&mut w, "Numeric");
    for host in ["2130706433", "127.1", "0177.0.0.1", "0x7f.1", "0x7f000001"] {
        let mut part = lease_parts();
        part[0]["target_host"] = json!(host);
        assert!(matches!(w.refused(World::agent(&thread), Command::AskRaise(raise_of(&thread, part))), Rejected::AskRefused { .. }), "{host}");
    }
    let mut part = lease_parts();
    part[0]["target_host"] = json!("127.0.0.1:8200");
    raised(&mut w, &thread, part);
    // An IPv6 address, and its port, are kept in one canonical form.
    let mut part = lease_parts();
    part[0]["target_host"] = json!("[0:0:0:0:0:FFFF:7F00:1]:08200");
    let ask = raised(&mut w, &thread, part);
    let PartSpec::SecretLease { target_host, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!(target_host, "[::ffff:127.0.0.1]:8200");
}

/// The hub's lease reads (`secret_lease_asks`): by vault (any case), and
/// for the expiry sweep only live asks with a lease active; never an ask
/// without a lease, nor a withdrawn one. Each prefilter is put to a row
/// the rest of the query would take, or leave, by itself.
#[test]
fn lease_reads_find_only_asks_with_a_lease() {
    let (db, mut w) = on_disk("lease-reads");
    let thread = drafter(&mut w, "Reads");
    raised(&mut w, &thread, json!([{ "kind": "text", "question": "Mentions secret_lease in words only?" }]));
    // A part of another kind whose id is the very word: its body holds
    // `"secret_lease"` (the `instr` prefilter takes it), and no lease (the
    // `EXISTS` leaves it).
    let named_so = raised(&mut w, &thread, json!([{ "id": "secret_lease", "kind": "text", "question": "Which one?" }]));
    let pending_thread = drafter(&mut w, "Reads pending");
    let pending = raised(&mut w, &pending_thread, lease_parts());
    let mut parts = lease_parts();
    parts.as_array_mut().unwrap().push(json!({ "id": "p2", "kind": "text", "question": "Anything else?" }));
    let open_thread = drafter(&mut w, "Reads open");
    let open_lent = raised(&mut w, &open_thread, parts.clone());
    let answered_thread = drafter(&mut w, "Reads answered");
    let answered_lent = raised(&mut w, &answered_thread, lease_parts());
    let withdrawn_thread = drafter(&mut w, "Reads withdrawn");
    let withdrawn = raised(&mut w, &withdrawn_thread, parts);
    for ask in [&open_lent, &answered_lent, &withdrawn] {
        w.hub(lease_status(ask, Some(VaultLockState::Unlocked), Some(w.now + 60_000), None, None)).unwrap();
        w.ok(w.member(), answer(ask, AnswerValue::Yes));
    }
    w.ok(World::agent(&withdrawn_thread), Command::AskWithdraw(serde_json::from_value(json!({ "ask": withdrawn, "note": "not needed" })).unwrap()));
    let ids = |asks: Vec<Ask>| -> Vec<AskId> {
        let mut ids: Vec<AskId> = asks.into_iter().map(|a| a.id).collect();
        ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        ids
    };
    let sorted = |mut ids: Vec<AskId>| -> Vec<AskId> {
        ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        ids
    };
    let raw = rusqlite::Connection::open(db.0.join("record.db")).unwrap();
    let held = |ask: &AskId| -> bool { raw.query_row("SELECT instr(body, '\"secret_lease\"') > 0 FROM r_ask WHERE id = ?1", [ask.as_str()], |r| r.get(0)).unwrap() };
    assert!(held(&named_so), "the premise: the word is in its body");
    // Withdrawing revoked its lease. Kept `active` all the same, its ask's
    // state alone leaves it out of the sweep.
    let kept = raw.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec.lease_status', 'active') WHERE id = ?1 AND state = 'withdrawn'", [withdrawn.as_str()]).unwrap();
    assert_eq!(kept, 1, "the premise: withdrawn, its lease said active");
    let PartSpec::SecretLease { lease_status: status, .. } = &w.ask(&withdrawn).parts[0].spec else { panic!() };
    assert_eq!(*status, Some(SecretLeaseStatus::Active), "the premise");
    assert_eq!(ids(w.store.secret_lease_asks(None, true).unwrap()), sorted(vec![open_lent.clone(), answered_lent.clone()]));
    let every = sorted(vec![pending, open_lent, answered_lent, withdrawn]);
    assert_eq!(ids(w.store.secret_lease_asks(None, false).unwrap()), every);
    assert_eq!(ids(w.store.secret_lease_asks(Some("BitWarden"), false).unwrap()), every);
    assert!(w.store.secret_lease_asks(Some("1password"), false).unwrap().is_empty());
}

fn deliverable(w: &mut World, name: &str) -> DeliverableId {
    deliverable_in(w, None, name)
}

fn deliverable_in(w: &mut World, project: Option<ProjectId>, name: &str) -> DeliverableId {
    let registered = w.ok(
        w.member(),
        Command::DeliverableRegister(DeliverableRegister {
            project,
            name: Some(name.into()),
            media_type: Some("application/pdf".into()),
            source: Some(DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) }),
            ..Default::default()
        }),
    );
    match registered.output {
        Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } => deliverable,
        other => panic!("not a registration: {other:?}"),
    }
}

fn revision(w: &mut World, deliverable: &DeliverableId, n: u8) -> DeliverableRevisionId {
    let head = w.store.find::<Deliverable>(deliverable.as_str()).unwrap().unwrap().head_revision;
    let commit = DeliverableCommitRevision {
        deliverable: deliverable.clone(),
        state: None,
        parents: None,
        content_ref: RevisionContentRef::Attachment { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) },
        sha256: format!("{n:02x}").repeat(32),
        byte_size: 1000 + u64::from(n),
        summary: format!("revision {n}"),
        change_set_summary: None,
        expect_head: head,
        external_version: None,
        hold_wake: false,
    };
    match w.ok(w.member(), Command::DeliverableCommitRevision(commit)).output {
        Output::Deliverable { deliverable: DeliverableOut::Revision { revision, .. } } => revision,
        other => panic!("not a revision: {other:?}"),
    }
}

/// A store on disk, so a second member can be added to it: bound as
/// `let (db, w)`, the world is dropped before the folder.
struct TempDb(std::path::PathBuf);

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn on_disk(what: &str) -> (TempDb, World) {
    let dir = std::env::temp_dir().join(format!("pill-ni-p3-{what}-{}-{}", std::process::id(), ulid::Ulid::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let w = World::with(pill_record::SqliteStore::open(dir.join("record.db")).expect("the store opens"));
    (TempDb(dir), w)
}

/// A member of the workspace who is not its owner.
fn another_member(w: &World, db: &TempDb, name: &str) -> MemberId {
    let id = MemberId::from_ulid(ulid::Ulid::new());
    let raw = rusqlite::Connection::open(db.0.join("record.db")).unwrap();
    raw.execute(
        "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) \
         SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', ?3), revoked FROM r_member WHERE id = ?2",
        rusqlite::params![id.as_str(), w.owner.as_str(), name],
    )
    .unwrap();
    assert_eq!(w.store.find::<Member>(id.as_str()).unwrap().map(|m| m.role), Some(MemberRole::Member), "the premise: {name} is a member");
    id
}

/// VP-1: a vault item's unlock is the owner's to give, as a lease is,
/// whether its password is on or was turned off since it was asked:
/// another member's yes is refused in Inbox and on its thread, and any
/// member may say no. With the password on, no plain yes is taken at all.
#[test]
fn only_the_owner_says_yes_to_a_vault_items_unlock() {
    let (db, mut w) = on_disk("unlock-yes");
    let thread = drafter(&mut w, "Unlocks");
    let sam = another_member(&w, &db, "Sam");
    let as_sam = Actor::Member { member: sam };
    let part = json!([{ "kind": "vault_unlock", "secret": "SUPPLIER_LOGIN", "action": "login_fill", "reason": "Sign in to download the invoices" }]);
    let ask = raised(&mut w, &thread, part.clone());
    let owners_alone = |refused: Rejected, when: &str| {
        let Rejected::NotAllowed { reason } = &refused else { panic!("{when}: {refused:?}") };
        assert!(reason.contains("only the workspace's owner"), "{when}: {reason}");
    };
    owners_alone(w.refused(as_sam.clone(), answer(&ask, AnswerValue::Yes)), "in Inbox");
    let on_thread: Command = serde_json::from_value(json!({ "name": "thread.respond", "args": { "thread": thread, "request": ask, "response": { "kind": "yes" } } })).unwrap();
    owners_alone(w.refused(as_sam.clone(), on_thread), "on its thread");
    assert!(w.ask(&ask).parts[0].answer.is_none());

    w.hub(Command::HubVaultLock(vault::VaultLockSettings { enabled: true, channels_may_unlock: true })).unwrap();
    let Rejected::NotAllowed { reason } = w.refused(w.member(), answer(&ask, AnswerValue::Yes)) else { panic!("not refused as locked") };
    assert!(reason.contains("locked with a password"), "{reason}");
    w.hub(Command::HubVaultLock(vault::VaultLockSettings::default())).unwrap();
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let declined = raised(&mut w, &thread, part);
    w.ok(as_sam, answer(&declined, AnswerValue::No));
}
