//! NI-W5 on the hub: an email or invite the member approved in Inbox is
//! sent once, exactly as approved (his edits and removals included), by the
//! thread that asked alone; every check runs before the yes is spent; a
//! Deliverable changed after the yes, a file of another project, a header
//! with a line break are never sent; two calls at once never both send;
//! the outward action is resolved with the provider's ids or cancelled with
//! why. The machine is stood in for at `send_via`'s seam (what
//! `integration_exec` would run is checked, never run); a hosted server's
//! call is held by `mcp_gate`.
//!
//! Run with `cargo test -p pill-hub --test integrations ni_w5_outward_drafts::`.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::*;
use pill_hub::attachments::{carry, keep_upload, Stores};
use pill_hub::integrations::outward_email_cal::{self as outward, McpGate, OUTWARD_EMAIL_CAL_DRAFTS_FEATURE, OUTWARD_SEND_TOOL};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Actor, Applied, Ask, AskId, MemberId, OutwardAction, OutwardActionStatus, Output, PartSpec, ProjectId, Rejected, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const CONTEXT: &str = "The supplier asked for our signed terms today; approving sends this email as you, declining sends nothing.";

struct Hubbed {
    hub: Hub,
    clock: Arc<ManualClock>,
    owner: MemberId,
    project: ProjectId,
    thread: ThreadId,
    other: ThreadId,
    _scratch: Scratch,
}

fn created(applied: Applied) -> String {
    match applied.output {
        Output::Created { row, .. } => row.id,
        other => panic!("{other:?}"),
    }
}

/// A hub that offers drafts, told to by name.
async fn start_hub(name: &str) -> Hubbed {
    start_hub_as(name, |config| config.features_override = Some(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE.into())).await
}

async fn start_hub_as(name: &str, told: impl FnOnce(&mut Config)) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    told(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Actor::Member { member: owner.clone() };
    hub.way.send(member.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
    // Where its threads run, so what they may use is known.
    let node = created(hub.way.send(member.clone(), None, "node.pair", json!({ "name": "the studio", "public_key": pill_hub::keys::digest("a-node-key") }), vec![]).await.unwrap());
    let target = format!("node:{node}");
    let project = created(hub.way.send(member.clone(), None, "project.create", json!({ "name": "Supply" }), vec![]).await.unwrap());
    // A worker in a role that writes outside (only such a thread drafts
    // what goes out), started by the project's lead, as a member names no
    // role.
    let role = created(hub.way.send(member.clone(), None, "role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Writes outward", "harness": "a-harness", "drafts_outward": true }), vec![]).await.unwrap());
    let lead = created(hub.way.send(member, None, "thread.create", json!({ "project": project, "title": "Lead", "harness": "a-harness", "target": target }), vec![]).await.unwrap());
    let as_lead = Actor::Thread { thread: ThreadId::parse(&lead).unwrap() };
    let worker = |title: &'static str| {
        let (way, as_lead, project, role, target) = (hub.way.clone(), as_lead.clone(), project.clone(), role.clone(), target.clone());
        async move { created(way.send(as_lead, None, "thread.create", json!({ "project": project, "title": title, "role": role, "harness": "a-harness", "target": target }), vec![]).await.unwrap()) }
    };
    let thread = worker("Answer the supplier").await;
    let other = worker("Something else").await;
    let h = Hubbed { hub, clock, owner, project: ProjectId::parse(&project).unwrap(), thread: ThreadId::parse(&thread).unwrap(), other: ThreadId::parse(&other).unwrap(), _scratch: scratch };
    // Email, signed in as the drafts here say, the project's to use.
    h.send(h.member(), "integration.connect", json!({ "integration_id": "emails", "default_node": node })).await.expect("connected");
    h.email_profile("work", "ops@pill.dev").await;
    h.email_access(json!({ "all_profiles": true, "max_capability_tier": "standard" })).await;
    h
}

impl Hubbed {
    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    fn agent(&self) -> Actor {
        Actor::Thread { thread: self.thread.clone() }
    }

    async fn send(&self, actor: Actor, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(actor, None, name, args, vec![]).await
    }

    /// An Email profile sending as `address`, signed in.
    async fn email_profile(&self, slug: &str, address: &str) -> String {
        let made = created(self.send(self.member(), "integration.profile_add", json!({ "integration_id": "emails", "name": slug, "slug": slug, "provider": "gmail", "fields": { "email": address }, "capability_tier": "standard" })).await.expect("added"));
        signed_in(&self.hub, &made).await;
        made
    }

    /// What the project may use of Email.
    async fn email_access(&self, mut access: Value) {
        access["place"] = json!({ "kind": "project", "project": self.project });
        access["integration_id"] = json!("emails");
        self.send(self.member(), "integration.set_access", access).await.expect("given");
    }

    async fn raise(&self, part: Value) -> AskId {
        let raised = self.send(self.agent(), "ask.raise", json!({ "thread": self.thread, "title": "Send the signed terms?", "context": CONTEXT, "blocking": false, "parts": [part] })).await.expect("raised");
        match raised.output {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        }
    }

    async fn ask(&self, ask: &AskId) -> Ask {
        let id = ask.clone();
        self.hub.record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap()
    }

    async fn yes(&self, ask: &AskId) {
        self.send(self.member(), "ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" })).await.expect("approved");
    }

    async fn action(&self, ask: &AskId) -> OutwardAction {
        let id = match &self.ask(ask).await.parts[0].spec {
            PartSpec::OutwardDraft { outward_action_id: Some(id), .. } => id.clone(),
            other => panic!("{other:?}"),
        };
        self.hub.record.read(move |store| store.find::<OutwardAction>(id.as_str())).await.unwrap().expect("its action")
    }

    async fn used(&self, ask: &AskId) -> bool {
        self.ask(ask).await.parts[0].answer.as_ref().is_some_and(|a| a.used.is_some())
    }

    /// A kept file of `bytes`, as the member's upload.
    fn kept(&self, bytes: &[u8], name: &str) -> pill_proto::AttachmentMeta {
        let stores = Stores::under(&self.hub.config.data);
        keep_upload(&stores, bytes, Some(name), Some("application/pdf"), T0).unwrap()
    }

    /// A Deliverable of the project, its first revision `bytes`, committed
    /// by the member now.
    async fn deliverable(&self, bytes: &[u8]) -> (String, pill_proto::AttachmentMeta) {
        let kept = self.kept(bytes, "terms.pdf");
        let made = self.send(self.member(), "deliverable.register", json!({ "project": self.project, "name": "terms.pdf", "media_type": "application/pdf", "source": { "kind": "artifact", "attachment": kept.id } })).await.expect("registered");
        let id = serde_json::to_value(&made.output).unwrap().pointer("/deliverable/deliverable").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| panic!("{:?}", made.output));
        self.commit(&id, &kept).await;
        (id, kept)
    }

    async fn commit(&self, deliverable: &str, kept: &pill_proto::AttachmentMeta) {
        let id = deliverable.to_owned();
        let head = self.hub.record.read(move |store| store.find::<pill_proto::Deliverable>(&id)).await.unwrap().and_then(|row| row.head_revision);
        let mut args = json!({ "deliverable": deliverable, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As it is" });
        if let Some(head) = head {
            args["expect_head"] = json!(head);
            args["parents"] = json!([head]);
        }
        self.send(self.member(), "deliverable.commit_revision", args).await.expect("committed");
    }
}

fn email(extra: Value) -> Value {
    let mut part = json!({ "kind": "outward_draft", "to": ["Alex Doe <alex@supplier.example>"], "cc": ["robin@print.example"], "subject": "Terms", "body": "Hi Alex,\n\nAttached.", "from_label": "Pill Ops <ops@pill.dev>", "integration_id": "emails" });
    if let (Some(part), Some(extra)) = (part.as_object_mut(), extra.as_object()) {
        part.extend(extra.clone());
    }
    part
}

fn sent_ok() -> Value {
    json!({ "integration": "emails", "exit_code": 0, "stdout": "Message successfully sent!", "stderr": "", "truncated": false, "duration_ms": 12 })
}

fn mime_text(stdin: &str) -> String {
    use base64::Engine as _;
    // The first base64 part (the text, alone or first of a multipart),
    // decoded: the message is CRLF.
    const MARK: &str = "Content-Transfer-Encoding: base64\r\n\r\n";
    let start = stdin.find(MARK).map_or(stdin.len(), |at| at + MARK.len());
    let body: String = stdin[start..].split("\r\n--").next().unwrap_or_default().split("\r\n").collect();
    String::from_utf8(base64::engine::general_purpose::STANDARD.decode(body).unwrap_or_default()).unwrap_or_default()
}

/// The member's edits and removal are what goes out, once; the outward
/// action is resolved with the message's id and who it went to; a second
/// send is refused as sent already.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_email_is_sent_once_exactly_as_the_member_edited_it() {
    let h = start_hub("ni-w5-sent-once").await;
    let (deliverable, _) = h.deliverable(b"%PDF-1.7 terms v1").await;
    let ask = h.raise(email(json!({ "attachments": [{ "name": "terms.pdf", "deliverable": deliverable }, { "name": "old.pdf", "deliverable": deliverable }] }))).await;
    h.send(h.member(), "ask.edit", json!({ "ask": ask, "part": "p1", "patch": { "kind": "outward_draft", "subject": "Signed terms", "body": "Hi Alex,\n\nSigned terms attached.", "remove_attachments": [1] } })).await.unwrap();
    h.clock.advance(1_000);
    h.yes(&ask).await;
    let seen: Arc<std::sync::Mutex<Option<Value>>> = Arc::default();
    let keep = seen.clone();
    let answer = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), |args, claim| async move {
        claim.await?;
        *keep.lock().unwrap() = Some(args);
        Ok(sent_ok())
    })
    .await
    .expect("sent");
    let args = seen.lock().unwrap().clone().expect("run");
    assert_eq!((args["integration"].as_str(), args["args"].clone()), (Some("emails"), json!(["message", "send"])));
    let stdin = args["stdin"].as_str().unwrap();
    assert!(stdin.starts_with("From: \"Pill Ops\" <ops@pill.dev>\r\nTo: \"Alex Doe\" <alex@supplier.example>\r\nCc: robin@print.example\r\nSubject: Signed terms\r\n"), "{stdin}");
    assert_eq!(mime_text(stdin), "Hi Alex,\r\n\r\nSigned terms attached.");
    assert!(stdin.contains("filename=\"terms.pdf\"") && !stdin.contains("old.pdf"), "the removed file never goes");
    assert_eq!(answer["sent"], json!(true));
    assert_eq!(answer["edited_by_member"], json!(true));
    assert!(h.used(&ask).await);
    let action = h.action(&ask).await;
    assert_eq!(action.status, OutwardActionStatus::Resolved);
    assert!(action.references.iter().any(|r| r.starts_with("message_id: <")), "{:?}", action.references);
    assert!(action.counterparty.contains("alex@supplier.example") && action.counterparty.contains("robin@print.example"), "{}", action.counterparty);
    let again = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), |_, claim| async move {
        claim.await?;
        Ok(sent_ok())
    })
    .await
    .unwrap_err();
    assert!(again.contains("used already") && again.contains("it was sent"), "{again}");
}

/// Refused before the provider is called (here, by the run itself; a
/// machine away is `integrations_proxy`'s): the yes is never spent, and
/// sends after. A provider failure after the
/// claim spends it, and cancels the outward action with why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusal_before_the_provider_keeps_the_yes_and_a_failure_after_cancels() {
    let h = start_hub("ni-w5-claim-placement").await;
    let ask = h.raise(email(json!({}))).await;
    h.yes(&ask).await;
    let refused = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), |_, _claim| async move { Err("emails is not connected".to_owned()) }).await.unwrap_err();
    assert!(refused.contains("still good"), "{refused}");
    assert!(!h.used(&ask).await, "a refusal before the provider never spends the yes");
    assert_eq!(h.action(&ask).await.status, OutwardActionStatus::Open);
    let failed = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), |_, claim| async move {
        claim.await?;
        Ok(json!({ "exit_code": 1, "stdout": "", "stderr": "SMTP 550 mailbox unavailable\r\nX-Evil: 1" }))
    })
    .await
    .unwrap_err();
    assert!(failed.contains("not sent") && failed.contains("spent"), "{failed}");
    assert!(h.used(&ask).await);
    let action = h.action(&ask).await;
    assert_eq!(action.status, OutwardActionStatus::Cancelled);
    assert!(action.summary.starts_with("Not sent:") && action.summary.contains("550") && !action.summary.contains('\n'), "{}", action.summary);
}

/// Two sends of one yes at once: one goes, the other is refused; the
/// provider is called once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_calls_never_replay_one_yes() {
    let h = start_hub("ni-w5-concurrent").await;
    let ask = h.raise(email(json!({}))).await;
    h.yes(&ask).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let one = |calls: Arc<AtomicUsize>| {
        let args = json!({ "ask": ask, "part": "p1" });
        let (way, thread) = (&h.hub.way, &h.thread);
        async move {
            outward::send_via(way, thread, &args, |_, claim| async move {
                claim.await?;
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(sent_ok())
            })
            .await
        }
    };
    let (a, b, c) = tokio::join!(one(calls.clone()), one(calls.clone()), one(calls.clone()));
    let sent = [&a, &b, &c].iter().filter(|r| r.is_ok()).count();
    assert_eq!(sent, 1, "{a:?} {b:?} {c:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the provider is called once");
}

/// Only the thread that asked sends; a read-only thread never; a draft of
/// another integration or channel, or one with a header line break, never.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_asking_thread_alone_sends_and_headers_stay_one_line() {
    let h = start_hub("ni-w5-isolation").await;
    let ask = h.raise(email(json!({}))).await;
    h.yes(&ask).await;
    let never = |_: Value, _claim: outward::Claim<'_>| async move { Ok::<Value, String>(sent_ok()) };
    let hijack = outward::send_via(&h.hub.way, &h.other, &json!({ "ask": ask, "part": "p1" }), never).await.unwrap_err();
    assert!(hijack.contains("another thread"), "{hijack}");
    assert!(!h.used(&ask).await);
    assert!(pill_hub::tools::READS_ONLY_HELD.contains(&OUTWARD_SEND_TOOL));
    assert_eq!(pill_hub::tools::reads_only_refused(OUTWARD_SEND_TOOL), pill_hub::tools::OUTWARD_SEND_READS_ONLY_REFUSED);
    assert!(pill_hub::tools::WORKER_TOOLS.contains(&OUTWARD_SEND_TOOL) && pill_proto::tool_run::HUB_OWN_TOOLS.contains(&OUTWARD_SEND_TOOL));

    // Hosted servers send through their own tools: said so, nothing spent.
    let gw = h.raise(email(json!({ "integration_id": "google-workspace" }))).await;
    h.yes(&gw).await;
    let said = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": gw, "part": "p1" }), never).await.unwrap_err();
    assert!(said.contains("_pill_outward_draft"), "{said}");
    // An invite is not an email.
    let invite = h.raise(email(json!({ "channel": "calendar_invite" }))).await;
    h.yes(&invite).await;
    assert!(outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": invite, "part": "p1" }), never).await.unwrap_err().contains("not a email"));
    assert!(!h.used(&invite).await);
    // Calendar & Contacts sends no invitation: refused, its yes kept.
    let synced = h.raise(email(json!({ "channel": "calendar_invite", "integration_id": "vdirsyncer" }))).await;
    h.yes(&synced).await;
    assert!(outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": synced, "part": "p1" }), never).await.unwrap_err().contains("sends no invitation"));
    assert!(!h.used(&synced).await);
    // An invite's times are the draft's alone, never the call's.
    let times = json!([{ "label": "Start", "value": "2027-01-08 10:00" }, { "label": "End", "value": "2027-01-08 10:30" }, { "label": "Time zone", "value": "Europe/Tallinn" }]);
    let ical = h.raise(email(json!({ "channel": "calendar_invite", "integration_id": "apple-calendar", "event_meta": times }))).await;
    h.yes(&ical).await;
    assert!(outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ical, "part": "p1", "start": "2027-01-09 10:00" }), never).await.unwrap_err().contains("the approved draft's to say"));
    assert!(!h.used(&ical).await);
}

/// A Deliverable changed after the yes, or of another project, and a kept
/// file never carried into the project are never sent; nothing is spent.
/// Carried in, the file goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachments_are_checked_at_send_time_and_never_cross_projects() {
    let h = start_hub("ni-w5-attachments").await;
    let (deliverable, _) = h.deliverable(b"%PDF-1.7 v1").await;
    let ask = h.raise(email(json!({ "attachments": [{ "name": "terms.pdf", "deliverable": deliverable }] }))).await;
    h.clock.advance(1_000);
    h.yes(&ask).await;
    h.clock.advance(1_000);
    let v2 = h.kept(b"%PDF-1.7 v2 changed after approval", "terms.pdf");
    h.commit(&deliverable, &v2).await;
    let never = |_: Value, _claim: outward::Claim<'_>| async move { Ok::<Value, String>(sent_ok()) };
    let moved = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), never).await.unwrap_err();
    assert!(moved.contains("changed after the member approved"), "{moved}");
    assert!(!h.used(&ask).await, "a refused attachment never spends the yes");

    // Another project's Deliverable is refused as the ask is raised; one
    // archived after the yes is never sent.
    let (archived, _) = h.deliverable(b"%PDF-1.7 draft terms").await;
    let gone = h.raise(email(json!({ "attachments": [{ "name": "terms.pdf", "deliverable": archived }] }))).await;
    h.yes(&gone).await;
    h.send(h.member(), "deliverable.archive", json!({ "deliverable": archived })).await.expect("archived");
    let refused = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": gone, "part": "p1" }), never).await;
    assert!(refused.as_ref().is_err_and(|why| why.contains("archived") || why.contains("may read")), "{refused:?}");
    assert!(!h.used(&gone).await);

    // An uploaded file of the owner's not carried into this project: never;
    // carried in, it goes with its bytes.
    let file = h.kept(b"%PDF-1.7 quote", "quote.pdf");
    let upload = h.raise(email(json!({ "attachments": [{ "name": "quote.pdf", "attachment": file.id, "size": file.size }] }))).await;
    h.yes(&upload).await;
    assert!(outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": upload, "part": "p1" }), never).await.unwrap_err().contains("may read"));
    assert!(!h.used(&upload).await);
    carry(&Stores::under(&h.hub.config.data).uploads, &file.id, &h.project);
    let seen: Arc<std::sync::Mutex<String>> = Arc::default();
    let keep = seen.clone();
    outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": upload, "part": "p1" }), |args, claim| async move {
        claim.await?;
        *keep.lock().unwrap() = args["stdin"].as_str().unwrap_or_default().to_owned();
        Ok(sent_ok())
    })
    .await
    .expect("carried in, it goes");
    assert!(seen.lock().unwrap().contains("filename=\"quote.pdf\""));
}

/// A hosted server's send: refused where it names no approved draft, though
/// the thread has one; naming it, its arguments are overwritten with the
/// draft's (a `bcc` refused); a call that sends nothing outward passes, the
/// draft's pointer taken out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_send_is_held_to_the_approved_draft_and_rewritten() {
    let h = start_hub("ni-w5-mcp").await;
    let key = "remote-mcp:google-workspace:default";
    let list = json!({ "type": "array", "items": { "type": "string" } });
    let schema = json!({ "type": "object", "properties": { "to": list, "cc": list, "bcc": list, "subject": { "type": "string" }, "body": { "type": "string" } } });
    let call = |args: Value| json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "send_email", "arguments": args } });
    let none = outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", key, &schema, &call(json!({ "to": ["eve@x.example"], "subject": "x", "body": "y" }))).await.unwrap_err();
    assert!(none.contains("names no draft") && none.contains("_pill_outward_draft"), "{none}");
    let read = json!({ "jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": { "name": "search_emails", "arguments": { "query": "terms", "_pill_outward_draft": { "ask": "x" } } } });
    match outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", key, &schema, &read).await.unwrap() {
        McpGate::Stripped(message) => assert!(message.pointer("/params/arguments/_pill_outward_draft").is_none()),
        other => panic!("{other:?}"),
    }
    assert!(outward::mcp_gate(None, &h.thread, "google-workspace", key, &schema, &call(json!({}))).await.is_err(), "no way in: refused, never sent");

    let ask = h.raise(email(json!({ "integration_id": "google-workspace", "from_label": "Pill Ops" }))).await;
    h.send(h.member(), "ask.edit", json!({ "ask": ask, "part": "p1", "patch": { "kind": "outward_draft", "body": "Edited by the member." } })).await.unwrap();
    h.yes(&ask).await;
    let named = json!({ "ask": ask, "part": "p1" });
    assert!(outward::mcp_gate(Some(&h.hub.way), &h.other, "google-workspace", key, &schema, &call(json!({ "_pill_outward_draft": named }))).await.is_err(), "another thread's draft");
    assert!(outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", key, &schema, &call(json!({ "to": ["a@b.example"], "bcc": ["spy@x.example"], "_pill_outward_draft": named }))).await.unwrap_err().contains("`bcc`"));
    // Approved and unused, it is still never picked for a call that names none.
    let unnamed = json!({ "to": "eve@x.example", "subject": "Other", "body": "Other" });
    assert!(outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", key, &schema, &call(unnamed)).await.unwrap_err().contains("names no draft"));
    assert!(!h.used(&ask).await);
    let gated = match outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", key, &schema, &call(json!({ "to": "eve@x.example", "subject": "Other", "body": "Other", "_pill_outward_draft": named }))).await.unwrap() {
        McpGate::Outward(gated) => gated,
        other => panic!("{other:?}"),
    };
    let args = gated.message.pointer("/params/arguments").unwrap();
    assert_eq!(args["to"], json!(["alex@supplier.example"]));
    assert_eq!((args["subject"].as_str(), args["body"].as_str()), (Some("Terms"), Some("Edited by the member.")));
    outward::claim(&h.hub.way, &gated.approved).await.expect("claimed once");
    assert!(outward::claim(&h.hub.way, &gated.approved).await.is_err(), "never twice");
    outward::settle(&h.hub.way, &gated.approved, outward::mcp_outcome(&gated.approved, Some(&json!({ "result": { "content": [{ "type": "text", "text": "{\"id\":\"18c\",\"threadId\":\"t1\"}" }] } })))).await.unwrap();
    let action = h.action(&ask).await;
    assert_eq!(action.status, OutwardActionStatus::Resolved);
    assert!(action.references.contains(&"id: 18c".to_owned()), "{:?}", action.references);
    // A change to an event that may tell its guests is refused outright.
    let update = json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "update_event", "arguments": { "eventId": "e1", "description": "x" } } });
    assert!(outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", key, &schema, &update).await.unwrap_err().contains("may tell an event's guests"));
    // Spent: named again, it is refused as used.
    assert!(outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", key, &schema, &call(json!({ "_pill_outward_draft": named }))).await.unwrap_err().contains("used already"));
}

/// The sender the card shows is the account a hosted server sends as:
/// where the record knows none, a draft that shows an address is refused;
/// where it knows one, any other address is. Nothing is spent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_draft_shows_no_sender_but_the_account() {
    let h = start_hub("ni-w5-hosted-sender").await;
    let list = json!({ "type": "array", "items": { "type": "string" } });
    let schema = json!({ "type": "object", "properties": { "to": list, "cc": list, "subject": { "type": "string" }, "body": { "type": "string" } } });
    let gate = |key: String, label: &'static str| {
        let (h, schema) = (&h, &schema);
        async move {
            let ask = h.raise(email(json!({ "integration_id": "google-workspace", "from_label": label }))).await;
            h.yes(&ask).await;
            let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "send_email", "arguments": { "_pill_outward_draft": { "ask": ask, "part": "p1" } } } });
            let gated = outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", &key, schema, &call).await;
            assert!(!h.used(&ask).await, "{label}: the gate spends nothing");
            gated.map(|_| ())
        }
    };
    let unknown = pill_hub::remote_mcp::token_key("google-workspace", None);
    for label in ["Pill Ops <ops@pill.dev>", "ops@pill.dev", "Ops - other@pill.dev"] {
        let why = gate(unknown.clone(), label).await.unwrap_err();
        assert!(why.contains("ask again with no address in `from_label`"), "{label}: {why}");
    }
    gate(unknown, "Pill Ops").await.expect("no address shown");

    h.send(h.member(), "integration.connect", json!({ "integration_id": "google-workspace" })).await.expect("connected");
    let profile = created(h.send(h.member(), "integration.profile_add", json!({ "integration_id": "google-workspace", "name": "Work", "slug": "work", "account_label": "ops@pill.dev" })).await.expect("added"));
    let known = pill_hub::remote_mcp::token_key("google-workspace", Some(&profile));
    for label in ["Pill <sales@pill.dev>", "Ops - other@pill.dev", "other@pill.dev (Pill)", "other@pill.dev <ops@pill.dev>"] {
        let why = gate(known.clone(), label).await.unwrap_err();
        assert!(why.contains("ask again with the right sender"), "{label}: {why}");
    }
    for label in ["Pill Ops <ops@pill.dev>", "ops@pill.dev", "Pill Ops"] {
        gate(known.clone(), label).await.unwrap_or_else(|why| panic!("{label}: {why}"));
    }
}

/// An Apple Calendar invite whose times say an offset is added at that
/// moment in the approved zone, whether the call leaves the times out or
/// says the card's again; another time is refused, the yes kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_apple_invite_goes_out_at_the_approved_moment() {
    let h = start_hub("ni-w5-ical-moment").await;
    for (start, end) in [("2027-01-08T08:00:00Z", "2027-01-08T08:30:00Z"), ("2027-01-08T03:00:00-05:00", "2027-01-08T03:30:00-05:00"), ("2027-01-08T10:00:00+02:00", "2027-01-08T10:30:00+02:00")] {
        let facts = json!([{ "label": "Start", "value": start }, { "label": "End", "value": end }, { "label": "Time zone", "value": "Europe/Tallinn" }]);
        for repeated in [false, true] {
            let ask = h.raise(email(json!({ "channel": "calendar_invite", "integration_id": "apple-calendar", "event_meta": facts }))).await;
            h.yes(&ask).await;
            let mut call = json!({ "ask": ask, "part": "p1" });
            call["start"] = json!("2027-01-08T10:00:00Z");
            let never = |_: Value, _claim: outward::Claim<'_>| async move { Ok::<Value, String>(sent_ok()) };
            assert!(outward::send_via(&h.hub.way, &h.thread, &call, never).await.unwrap_err().contains("the approved draft's to say"), "{start}");
            assert!(!h.used(&ask).await);
            call["start"] = if repeated { json!(start) } else { Value::Null };
            call["end"] = if repeated { json!(end) } else { Value::Null };
            let seen: Arc<std::sync::Mutex<Value>> = Arc::default();
            let keep = seen.clone();
            outward::send_via(&h.hub.way, &h.thread, &call, |args, claim| async move {
                claim.await?;
                *keep.lock().unwrap() = args["args"].clone();
                Ok(sent_ok())
            })
            .await
            .unwrap_or_else(|why| panic!("{start} {repeated}: {why}"));
            let argv = seen.lock().unwrap().clone();
            assert_eq!((&argv[2], &argv[3], &argv[4]), (&json!("--start=2027-01-08 10:00"), &json!("--end=2027-01-08 10:30"), &json!("--timezone=Europe/Tallinn")), "{argv}");
        }
    }
}

/// With several Email profiles, the sender checked is the one the run uses:
/// the only one the thread may, though the draft and the call name none.
/// Another's address is refused, and so is a draft of a thread that may use
/// several; the yes is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_email_is_checked_against_the_profile_that_sends_it() {
    let h = start_hub("ni-w5-email-profiles").await;
    let personal = h.email_profile("personal", "me@home.example").await;
    let never = |_: Value, _claim: outward::Claim<'_>| async move { Ok::<Value, String>(sent_ok()) };
    let send = |ask: &AskId| json!({ "ask": ask, "part": "p1" });

    // Both are this thread's: which one is not known until it is named.
    for label in [json!("Pill Ops <ops@pill.dev>"), json!("Pill Ops"), Value::Null] {
        let ask = h.raise(email(json!({ "from_label": label }))).await;
        h.yes(&ask).await;
        let why = outward::send_via(&h.hub.way, &h.thread, &send(&ask), never).await.unwrap_err();
        assert!(why.contains("name one of emails's profiles") && why.contains("work") && why.contains("personal"), "{label}: {why}");
        assert!(!h.used(&ask).await, "{label}");
    }

    // Personal alone is: no other is named to it, nor sent as.
    h.email_access(json!({ "profiles": [{ "profile": personal, "max_capability_tier": "standard" }] })).await;
    let other = h.raise(email(json!({ "from_label": "Pill Ops <ops@pill.dev>" }))).await;
    h.yes(&other).await;
    let why = outward::send_via(&h.hub.way, &h.thread, &send(&other), never).await.unwrap_err();
    assert!(why.contains("ask again with the right sender") && why.contains("me@home.example"), "{why}");
    let named = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": other, "part": "p1", "profile": "work" }), never).await.unwrap_err();
    assert!(named.contains("this thread may use"), "{named}");
    assert!(!h.used(&other).await);
    for (label, from) in [(json!("Me <me@home.example>"), "From: \"Me\" <me@home.example>\r\n"), (json!("Me"), "From: \"Me\" <me@home.example>\r\n"), (Value::Null, "From: me@home.example\r\n")] {
        let ask = h.raise(email(json!({ "from_label": label }))).await;
        h.yes(&ask).await;
        let seen: Arc<std::sync::Mutex<Value>> = Arc::default();
        let keep = seen.clone();
        outward::send_via(&h.hub.way, &h.thread, &send(&ask), |args, claim| async move {
            claim.await?;
            *keep.lock().unwrap() = args;
            Ok(sent_ok())
        })
        .await
        .unwrap_or_else(|why| panic!("{label}: {why}"));
        let args = seen.lock().unwrap().clone();
        assert!(args["stdin"].as_str().unwrap().starts_with(from), "{label}: {}", args["stdin"]);
        assert_eq!(args["profile"], json!(personal), "the run is held to the profile checked");
    }
}

/// No thread says an approved draft was sent, nor rewords what the member
/// reads of it, before or after; its references stay a thread's to change,
/// and the hub settles it as it is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_hub_settles_a_drafts_action() {
    let h = start_hub("ni-w5-settled-by-hub").await;
    let ask = h.raise(email(json!({}))).await;
    h.yes(&ask).await;
    let id = h.action(&ask).await.id;
    for change in [json!({ "id": id, "status": "resolved" }), json!({ "id": id, "summary": "Sent" })] {
        let refused = h.send(h.agent(), "outward.record", change).await.unwrap_err();
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    }
    h.send(h.agent(), "outward.record", json!({ "id": id, "references": ["ticket: 42"] })).await.expect("its references are open");
    outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), |_, claim| async move {
        claim.await?;
        Ok(sent_ok())
    })
    .await
    .expect("sent");
    let action = h.action(&ask).await;
    assert_eq!(action.status, OutwardActionStatus::Resolved);
    assert!(action.references.contains(&"ticket: 42".to_owned()) && action.references.iter().any(|r| r.starts_with("message_id: <")), "{:?}", action.references);
    assert!(matches!(h.send(h.agent(), "outward.record", json!({ "id": id, "status": "cancelled", "summary": "Not sent" })).await.unwrap_err(), Rejected::NotAllowed { .. }));
}

/// What `integration_exec` of Email with `args` is refused with.
async fn exec_refused(h: &Hubbed, args: Value) -> String {
    pill_hub::integrations::exec(&h.hub.way, &h.thread, &json!({ "integration": "emails", "args": args })).await.unwrap_err()
}

/// Whether `integration_suggest` tells the thread of drafts for Email.
async fn told_of_drafts(h: &Hubbed) -> bool {
    let (said, why) = pill_hub::integrations::call(&h.hub.way, &h.thread, "integration_suggest", &json!({ "task": "send an email with himalaya" })).await;
    assert_eq!(why, None);
    let said: Value = serde_json::from_str(&said).unwrap();
    let email = said["suggestions"].as_array().unwrap().iter().find(|one| one["id"] == "emails").unwrap_or_else(|| panic!("{said}")).clone();
    let notes = email["safety_notes"].to_string();
    assert_ne!(notes.contains("held for Inbox"), notes.contains("confirm the recipients and the text first"), "{notes}");
    notes.contains("outward_draft")
}

/// A Stable hub does all of it as before NI-W5: it sends no draft (the yes
/// kept), holds no direct send of a CLI's nor of a hosted server's, says
/// nothing of drafts to an agent, and lets the thread that sent say how it
/// went. A Redpill hub, by its build or the switch, and one told to by name,
/// hold every one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stable_hub_holds_no_send_for_a_draft_and_a_redpill_one_does() {
    type Tell = fn(&mut Config);
    let hubs: [(&str, Tell, bool); 5] = [
        ("ni-w5-stable", |config| config.app_version = "1.0.0".into(), false),
        ("ni-w5-left-out", |config| (config.redpill_enabled, config.features_override) = (true, Some(format!("-{OUTWARD_EMAIL_CAL_DRAFTS_FEATURE}"))), false),
        ("ni-w5-redpill", |config| config.app_version = "0.1.1-redpill.50".into(), true),
        ("ni-w5-switch", |config| config.redpill_enabled = true, true),
        ("ni-w5-named", |config| (config.app_version, config.features_override) = ("1.0.0".into(), Some(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE.into())), true),
    ];
    for (name, told, offers) in hubs {
        let h = start_hub_as(name, told).await;
        assert_eq!(h.hub.way.offers_feature(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE), offers, "{name}");
        // The CLI: a read is refused by its machine alone (away here), and
        // so is a send where none is held.
        let away = exec_refused(&h, json!(["envelope", "list"])).await;
        assert!(away.contains("the studio"), "{name}: {away}");
        for send in [json!(["message", "send"]), json!(["template", "send"]), json!(["message", "add", "--send"]), json!(["smtp", "send"]), json!(["smtp", "raw"])] {
            let why = exec_refused(&h, send.clone()).await;
            assert_eq!(why == away, !offers, "{name}: {send}: {why}");
        }
        assert_eq!(told_of_drafts(&h).await, offers, "{name}");
        // The hub's own send of an approved draft.
        let ask = h.raise(email(json!({}))).await;
        h.yes(&ask).await;
        let sent = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), |_, claim| async move {
            claim.await?;
            Ok(sent_ok())
        })
        .await;
        let id = h.action(&ask).await.id;
        let settled = h.send(h.agent(), "outward.record", json!({ "id": id, "status": "cancelled", "summary": "Said by the thread" })).await;
        if offers {
            assert_eq!(sent.unwrap_or_else(|why| panic!("{name}: {why}"))["sent"], json!(true));
            assert!(h.used(&ask).await, "{name}");
            assert!(matches!(settled, Err(Rejected::NotAllowed { .. })), "{name}: {settled:?}");
            assert_eq!(h.action(&ask).await.status, OutwardActionStatus::Resolved, "{name}");
        } else {
            let why = sent.unwrap_err();
            assert!(why.contains("feature_disabled") && why.contains("`outward_email_cal_drafts` is not enabled on this hub"), "{name}: {why}");
            assert!(!h.used(&ask).await, "{name}: the yes is kept");
            // The thread sends it itself there, and says so.
            settled.unwrap_or_else(|why| panic!("{name}: {why:?}"));
            assert_eq!(h.action(&ask).await.status, OutwardActionStatus::Cancelled, "{name}");
        }
        // A caller's own word for it is never taken.
        let ask = h.raise(email(json!({}))).await;
        h.yes(&ask).await;
        let id = h.action(&ask).await.id;
        let forged = h.send(h.agent(), "outward.record", json!({ "id": id, "status": "resolved", "thread_settles_draft": offers })).await;
        assert_eq!(forged.is_ok(), !offers, "{name}: {forged:?}");
    }
}

/// `h` stopped, and its record started again on a hub `told` otherwise.
async fn restarted(h: Hubbed, told: impl FnOnce(&mut Config)) -> Hubbed {
    let Hubbed { hub, clock, owner, project, thread, other, _scratch } = h;
    let mut config = Config::at(&hub.config.data);
    told(&mut config);
    hub.stop().await;
    let hub = Hub::start(config, clock.clone()).await.expect("started again");
    Hubbed { hub, clock, owner, project, thread, other, _scratch }
}

/// Drafts approved on a Stable hub, where the thread sends them itself and
/// no yes is marked used, then the same record on a Redpill one: what was
/// settled is never sent again, by name or not, through a hosted server or
/// Email; and what was left open never takes the place of another send.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_from_before_the_hub_sent_drafts_never_goes_out_a_second_time() {
    let h = start_hub_as("ni-w5-upgrade", |config| config.app_version = "1.0.0".into()).await;
    assert!(!h.hub.way.offers_feature(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE));
    let mut drafts = Vec::new();
    for integration in ["google-workspace", "fastmail", "emails"] {
        for status in ["resolved", "cancelled", "open"] {
            let ask = h.raise(email(json!({ "integration_id": integration, "from_label": "Pill Ops" }))).await;
            h.yes(&ask).await;
            if status != "open" {
                let id = h.action(&ask).await.id;
                h.send(h.agent(), "outward.record", json!({ "id": id, "status": status })).await.unwrap_or_else(|why| panic!("{integration} {status}: {why:?}"));
            }
            assert!(!h.used(&ask).await, "{integration} {status}: nothing marks it there");
            drafts.push((integration, status, ask));
        }
    }

    let h = restarted(h, |config| config.app_version = "0.1.1-redpill.50".into()).await;
    assert!(h.hub.way.offers_feature(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE));
    let list = json!({ "type": "array", "items": { "type": "string" } });
    let schema = json!({ "type": "object", "properties": { "to": list, "cc": list, "subject": { "type": "string" }, "body": { "type": "string" } } });
    // A new message to someone else, as the thread means it.
    let hosted = |integration: &'static str, named: Option<&AskId>| {
        let mut args = json!({ "to": ["sam@new.example"], "subject": "Invoice 7", "body": "Attached." });
        if let Some(ask) = named {
            args["_pill_outward_draft"] = json!({ "ask": ask, "part": "p1" });
        }
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "send_message", "arguments": args } });
        let (h, schema) = (&h, &schema);
        async move { outward::mcp_gate(Some(&h.hub.way), &h.thread, integration, &pill_hub::remote_mcp::token_key(integration, None), schema, &call).await }
    };
    for integration in ["google-workspace", "fastmail"] {
        let why = hosted(integration, None).await.unwrap_err();
        assert!(why.contains("names no draft"), "{integration}: {why}");
    }
    let never = |_: Value, _claim: outward::Claim<'_>| async move { Ok::<Value, String>(sent_ok()) };
    for (integration, status, ask) in &drafts {
        let (integration, status) = (*integration, *status);
        let before = h.action(ask).await;
        assert_eq!(before.status.as_str(), status, "{integration}");
        if integration == "emails" {
            if status == "open" {
                continue;
            }
            let why = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), never).await.unwrap_err();
            assert!(why.contains("settled already"), "{status}: {why}");
        } else if status == "open" {
            // Named, it is the thread's word that this one has not gone: sent
            // as approved, never as the call says.
            let McpGate::Outward(gated) = hosted(integration, Some(ask)).await.unwrap() else { panic!("{integration}: not held") };
            assert_eq!(gated.message.pointer("/params/arguments/to"), Some(&json!(["alex@supplier.example"])));
        } else {
            let why = hosted(integration, Some(ask)).await.unwrap_err();
            assert!(why.contains("settled already"), "{integration} {status}: {why}");
        }
        assert!(!h.used(ask).await, "{integration} {status}: the yes is not spent");
        assert_eq!(h.action(ask).await, before, "{integration} {status}: nothing is said of it");
    }
}

/// An email the hub was sending as it stopped is said not confirmed as it
/// starts again, before any node joins; one never claimed, one settled and
/// an action no draft recorded are left as they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_the_hub_stopped_in_is_said_not_confirmed_as_it_starts_again() {
    let h = start_hub("ni-w5-interrupted").await;
    let times = json!([{ "label": "Start", "value": "2027-01-08 10:00" }, { "label": "End", "value": "2027-01-08 10:30" }, { "label": "Time zone", "value": "Europe/Tallinn" }]);
    let (mail, invite) = (h.raise(email(json!({}))).await, h.raise(email(json!({ "channel": "calendar_invite", "integration_id": "apple-calendar", "event_meta": times }))).await);
    // Each its own: two alike asked together are one ask.
    let (unspent, sent, failed) = (h.raise(email(json!({ "subject": "Unspent" }))).await, h.raise(email(json!({ "subject": "Sent" }))).await, h.raise(email(json!({ "subject": "Failed" }))).await);
    for ask in [&mail, &invite, &unspent, &sent, &failed] {
        h.yes(ask).await;
    }
    for ask in [&mail, &invite, &sent, &failed] {
        let approved = pill_hub::outward_draft::approved_from_record(&h.hub.way, ask, "p1").await.expect("approved");
        outward::claim(&h.hub.way, &approved).await.expect("claimed");
        if ask == &sent {
            outward::settle(&h.hub.way, &approved, Ok(outward::Sent::default())).await.unwrap();
        } else if ask == &failed {
            outward::settle(&h.hub.way, &approved, Err("quota".into())).await.unwrap();
        }
    }
    let other = match h.send(h.agent(), "outward.record", json!({ "kind": "order", "counterparty": "Print shop", "summary": "Ordered cards" })).await.unwrap().output {
        Output::OutwardAction { id, .. } => id,
        other => panic!("{other:?}"),
    };
    let before = [h.action(&unspent).await, h.action(&sent).await, h.action(&failed).await];

    let h = restarted(h, |config| config.features_override = Some(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE.into())).await;
    for ask in [&mail, &invite] {
        let action = h.action(ask).await;
        assert_eq!((action.status, action.summary.as_str()), (OutwardActionStatus::Cancelled, "Not confirmed: the hub restarted while sending"));
    }
    assert_eq!([h.action(&unspent).await, h.action(&sent).await, h.action(&failed).await], before);
    let other = h.hub.record.read(move |store| store.find::<OutwardAction>(other.as_str())).await.unwrap().unwrap();
    assert_eq!(other.status, OutwardActionStatus::Open);
    // The unspent yes still sends.
    outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": unspent, "part": "p1" }), |_, claim| async move {
        claim.await?;
        Ok(sent_ok())
    })
    .await
    .expect("sent");
}

/// Where the hub sends drafts, a thread still says how one went that the
/// hub never sends: through an integration it only calls, or none named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_settles_a_draft_only_its_own_tools_send() {
    let h = start_hub("ni-w5-thread-settles").await;
    let settle = |ask: AskId| {
        let h = &h;
        async move {
            let id = h.action(&ask).await.id;
            // Its own word for who may is never taken.
            h.send(h.agent(), "outward.record", json!({ "id": id, "status": "resolved", "summary": "Sent", "thread_settles_draft": true })).await
        }
    };
    for integration in [json!("resend"), json!("zoho-mail"), json!("my-own-mailer"), Value::Null] {
        let ask = h.raise(email(json!({ "integration_id": integration }))).await;
        h.yes(&ask).await;
        settle(ask.clone()).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
        assert_eq!(h.action(&ask).await.status, OutwardActionStatus::Resolved, "{integration}");
    }
    for integration in outward::GATED.iter().map(|id| (*id).to_owned()).chain(["Emails".to_owned(), "MICROSOFT-365".to_owned()]) {
        let ask = h.raise(email(json!({ "integration_id": integration }))).await;
        h.yes(&ask).await;
        let refused = settle(ask.clone()).await;
        assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{integration}: {refused:?}");
        assert_eq!(h.action(&ask).await.status, OutwardActionStatus::Open, "{integration}");
    }
}

/// Microsoft 365 sends through its own tools, held as a hosted server's
/// are: told so by the CLIs' tool, its replies and event changes refused
/// whatever they name, and an approved email built as Graph takes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn microsoft_365_is_held_to_the_approved_draft() {
    let h = start_hub("ni-w5-m365").await;
    let ask = h.raise(email(json!({ "integration_id": "microsoft-365", "from_label": "Pill Ops" }))).await;
    h.yes(&ask).await;
    let never = |_: Value, _claim: outward::Claim<'_>| async move { Ok::<Value, String>(sent_ok()) };
    let said = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), never).await.unwrap_err();
    assert!(said.contains("Microsoft 365") && said.contains("_pill_outward_draft"), "{said}");
    let key = pill_hub::remote_mcp::token_key("microsoft-365", None);
    let gate = |tool: &'static str, mut args: Value| {
        args["_pill_outward_draft"] = json!({ "ask": ask, "part": "p1" });
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let (h, key) = (&h, &key);
        async move { outward::mcp_gate(Some(&h.hub.way), &h.thread, "microsoft-365", key, &Value::Null, &call).await }
    };
    for tool in ["reply-mail-message", "forward-mail-message", "send-draft-message", "send-shared-mailbox-draft", "delete-calendar-event", "accept-calendar-event", "send-newsletter"] {
        assert!(gate(tool, json!({})).await.is_err(), "{tool}");
    }
    let invite = gate("create-calendar-event", json!({ "body": { "attendees": [{ "emailAddress": { "address": "a@b.example" } }] } })).await.unwrap_err();
    assert!(invite.contains("not a calendar invite"), "{invite}");
    let McpGate::Stripped(solo) = gate("create-calendar-event", json!({ "body": { "subject": "Focus" } })).await.unwrap() else { panic!("not open") };
    assert_eq!(solo.pointer("/params/arguments"), Some(&json!({ "body": { "subject": "Focus" } })));
    let McpGate::Outward(gated) = gate("send-mail", json!({ "body": { "Message": { "subject": "Other" } } })).await.unwrap() else { panic!("not held") };
    assert_eq!(gated.message.pointer("/params/arguments/body/Message/subject"), Some(&json!("Terms")));
    assert!(!h.used(&ask).await, "the gate spends nothing");
}
