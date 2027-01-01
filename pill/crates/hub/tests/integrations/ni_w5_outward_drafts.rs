//! NI-W5 on the hub: an email or invite the member approved in Inbox is
//! sent once, exactly as approved (his edits and removals included), by the
//! thread that asked alone; every check runs before the yes is spent; a
//! Deliverable changed after the yes, a file of another project, a header
//! with a line break are never sent; two calls at once never both send;
//! the outward action is resolved with the provider's ids or cancelled with
//! why. The threads are as a workspace starts with them: no role of theirs
//! drafts outward. The machine is stood in for at `send_via`'s seam (what
//! `integration_exec` would run is checked, never run); a hosted server's
//! call is held by `mcp_gate`.
//!
//! Run with `cargo test -p pill-hub --test integrations ni_w5_outward_drafts::`.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::*;
use pill_hub::attachments::{carry, keep_upload, note_made_in, Stores};
use pill_hub::integrations::outward_email_cal::{self as outward, McpGate, OUTWARD_EMAIL_CAL_DRAFTS_FEATURE, OUTWARD_SEND_TOOL};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::{ChannelAdd, PluginInstall};
use pill_proto::{Actor, Applied, Ask, AskId, Audience, ChannelAddress, Command, Envelope, MemberId, OutwardAction, OutwardActionStatus, Output, PartSpec, PluginOffers, PluginPermissions, PluginSource, ProjectId, ProjectRole, Rejected, Role, Scope, Thread, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const CONTEXT: &str = "The supplier asked for our signed terms today; approving sends this email as you, declining sends nothing.";

struct Hubbed {
    hub: Hub,
    clock: Arc<ManualClock>,
    owner: MemberId,
    project: ProjectId,
    /// The project's Hive.
    lead: ThreadId,
    thread: ThreadId,
    other: ThreadId,
    /// The machine its threads run on.
    target: String,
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
    // Workers in the project's own workhorse role, as it starts (it drafts
    // nothing outward on a channel), started by its Hive, as a member names
    // no role.
    let of = project.clone();
    let role = hub
        .record
        .read(move |store| Ok(store.all::<Role>()?.into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && matches!(&r.scope, Scope::Project { project } if project.as_str() == of))))
        .await
        .unwrap()
        .expect("the project's workhorse");
    assert!(!role.drafts_outward && !role.reads_only, "the premise: a role as a project starts with it");
    let role = role.id;
    let lead = created(hub.way.send(member, None, "thread.create", json!({ "project": project, "title": "Lead", "harness": "a-harness", "target": target }), vec![]).await.unwrap());
    let as_lead = Actor::Thread { thread: ThreadId::parse(&lead).unwrap() };
    let worker = |title: &'static str| {
        let (way, as_lead, project, role, target) = (hub.way.clone(), as_lead.clone(), project.clone(), role.clone(), target.clone());
        async move { created(way.send(as_lead, None, "thread.create", json!({ "project": project, "title": title, "role": role, "harness": "a-harness", "target": target }), vec![]).await.unwrap()) }
    };
    let thread = worker("Answer the supplier").await;
    let other = worker("Something else").await;
    let h = Hubbed { hub, clock, owner, project: ProjectId::parse(&project).unwrap(), lead: ThreadId::parse(&lead).unwrap(), thread: ThreadId::parse(&thread).unwrap(), other: ThreadId::parse(&other).unwrap(), target, _scratch: scratch };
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
        self.raise_as(&self.thread, part).await.expect("raised")
    }

    /// An ask `thread` raises for itself, as its agent.
    async fn raise_as(&self, thread: &ThreadId, part: Value) -> Result<AskId, Rejected> {
        let raised = self.send(Actor::Thread { thread: thread.clone() }, "ask.raise", json!({ "thread": thread, "title": "Send the signed terms?", "context": CONTEXT, "blocking": false, "parts": [part] })).await?;
        Ok(match raised.output {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        })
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

/// The project's Hive, its workhorse and a Home thread with no role, none
/// of whose roles drafts outward, each send an email and an invite once the
/// member says yes, and not before. A thread that only reads raises none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_as_a_workspace_starts_with_them_send_what_the_member_approves() {
    let h = start_hub("ni-w5-default-roles").await;
    h.send(h.member(), "integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "emails", "all_profiles": true, "max_capability_tier": "standard" })).await.expect("given");
    let home = ThreadId::parse(&created(h.send(h.member(), "thread.create", json!({ "title": "Errands", "harness": "a-harness", "target": h.target })).await.expect("made"))).unwrap();
    let times = json!([{ "label": "Start", "value": "2027-01-08 10:00" }, { "label": "End", "value": "2027-01-08 10:30" }, { "label": "Time zone", "value": "Europe/Tallinn" }]);
    for (who, thread) in [("the Hive", &h.lead), ("the workhorse", &h.thread), ("a Home thread", &home)] {
        let id = thread.clone();
        let role = h
            .hub
            .record
            .read(move |store| match store.find::<Thread>(id.as_str())?.and_then(|row| row.role) {
                Some(role) => store.find::<Role>(role.as_str()),
                None => Ok(None),
            })
            .await
            .unwrap();
        assert_eq!(role.is_none(), *thread == home, "the premise: {who}");
        assert!(!role.is_some_and(|role| role.drafts_outward), "the premise: {who}");
        for (part, sends) in [(email(json!({})), "emails"), (email(json!({ "channel": "calendar_invite", "integration_id": "apple-calendar", "event_meta": times })), "apple-calendar")] {
            let ask = h.raise_as(thread, part).await.unwrap_or_else(|why| panic!("{who}, {sends}: {why:?}"));
            assert!(h.ask(&ask).await.for_hive.is_none(), "{who}: the member's alone");
            let call = json!({ "ask": ask, "part": "p1" });
            let never = |_: Value, _claim: outward::Claim<'_>| async move { Err::<Value, String>("run without a yes".to_owned()) };
            let early = outward::send_via(&h.hub.way, thread, &call, never).await.unwrap_err();
            assert!(!early.contains("run without a yes"), "{who}, {sends}: {early}");
            h.yes(&ask).await;
            let seen: Arc<std::sync::Mutex<Value>> = Arc::default();
            let keep = seen.clone();
            outward::send_via(&h.hub.way, thread, &call, |args, claim| async move {
                claim.await?;
                *keep.lock().unwrap() = args["integration"].clone();
                Ok(sent_ok())
            })
            .await
            .unwrap_or_else(|why| panic!("{who}, {sends}: {why}"));
            assert_eq!(*seen.lock().unwrap(), json!(sends), "{who}");
            assert!(h.used(&ask).await, "{who}, {sends}");
            assert_eq!(h.action(&ask).await.status, OutwardActionStatus::Resolved, "{who}, {sends}");
        }
    }

    let reader = created(h.send(h.member(), "role.create", json!({ "scope": { "kind": "project", "project": h.project }, "name": "Reader", "reads_only": true, "harness": "a-harness" })).await.expect("made"));
    let reads = created(h.send(Actor::Thread { thread: h.lead.clone() }, "thread.create", json!({ "project": h.project, "title": "Reads", "role": reader, "harness": "a-harness" })).await.expect("made"));
    let refused = h.raise_as(&ThreadId::parse(&reads).unwrap(), email(json!({}))).await.unwrap_err();
    assert!(matches!(&refused, Rejected::RoleMayNot { role: Some(role), .. } if role.as_str() == reader), "{refused:?}");
}

impl Hubbed {
    /// The owner's assistant thread, on a line of theirs and on the machine,
    /// given Email: only a yes is missing for it to send.
    async fn assistant(&self) -> ThreadId {
        const SENDBLUE: &str = "dev.pill.sendblue";
        let plugin = PluginInstall {
            id: SENDBLUE.into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: "sha256:1".into(),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{SENDBLUE}"),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
        };
        self.hub.record.apply(Envelope::new("plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin))).await.expect("installed");
        let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }), ..ChannelAdd::default() };
        self.hub.record.apply(Envelope::new("line", self.member(), Command::ChannelAdd(line))).await.expect("added");
        self.send(self.member(), "integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "emails", "all_profiles": true, "max_capability_tier": "standard" })).await.expect("given");
        let thread = self.hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread))).await.unwrap().expect("the owner's assistant thread");
        self.send(self.member(), "thread.set_target", json!({ "thread": thread, "target": self.target })).await.expect("on the machine");
        thread
    }

    /// A tool called by `thread`, as its node's call is: why it was refused.
    async fn tool_refused(&self, thread: &ThreadId, call: &str, tool: &str, args: Value) -> String {
        let (content, error) = self.hub.tools.call_as_thread(thread, call, tool, args).await;
        error.unwrap_or_else(|| panic!("`{tool}` was let through: {content}"))
    }

    /// What `mcp_gate` makes of `thread`'s `tool` call to a hosted server,
    /// naming `ask` as its draft.
    async fn gated(&self, thread: &ThreadId, integration: &str, tool: &str, ask: &AskId) -> Result<McpGate, String> {
        let list = json!({ "type": "array", "items": { "type": "string" } });
        let schema = json!({ "type": "object", "properties": { "to": list, "cc": list, "subject": { "type": "string" }, "body": { "type": "string" } } });
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": { "_pill_outward_draft": { "ask": ask, "part": "p1" } } } });
        outward::mcp_gate(Some(&self.hub.way), thread, integration, &pill_hub::remote_mcp::token_key(integration, None), &schema, &call).await
    }

    /// What `read` says while the row `id` of `table` does not read: a
    /// number where its `field` is text.
    async fn unreadable<T>(&self, table: &str, field: &str, id: &str, read: impl std::future::Future<Output = T>) -> T {
        let db = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        let body: String = db.query_row(&format!("SELECT body FROM {table} WHERE id = ?1"), [id], |row| row.get(0)).unwrap();
        assert_eq!(db.execute(&format!("UPDATE {table} SET body = json_set(body, '{field}', 7) WHERE id = ?1"), [id]).unwrap(), 1);
        let said = read.await;
        assert_eq!(db.execute(&format!("UPDATE {table} SET body = ?2 WHERE id = ?1"), [id, body.as_str()]).unwrap(), 1);
        said
    }
}

/// A send the record could not be read for: to be tried again, of this call
/// alone, and never by asking the member again.
fn to_be_tried_again(why: &str) -> bool {
    why.contains("could not check") && why.contains("this call sent nothing and used no approval") && why.contains("retry this same call") && !why.contains("Inbox ask") && !why.contains("ask again") && !why.contains("may read now")
}

/// The owner's assistant thread raises an email or an invite, and cannot
/// approve it for the owner nor send it: not by its tools, not by the
/// record's command, not through a hosted server. The provider is never
/// run. The owner's own yes then sends it, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_assistant_never_approves_and_sends_its_own_draft() {
    let h = start_hub("ni-w5-assistant").await;
    let assistant = h.assistant().await;
    let as_assistant = Actor::Thread { thread: assistant.clone() };
    let runs = Arc::new(AtomicUsize::new(0));
    let send = |ask: &AskId| {
        let (runs, args) = (runs.clone(), json!({ "ask": ask, "part": "p1" }));
        let (way, thread) = (&h.hub.way, &assistant);
        async move {
            outward::send_via(way, thread, &args, |_, claim| async move {
                runs.fetch_add(1, Ordering::SeqCst);
                claim.await?;
                Ok(sent_ok())
            })
            .await
        }
    };
    let times = json!([{ "label": "Start", "value": "2027-01-08 10:00" }, { "label": "End", "value": "2027-01-08 10:30" }, { "label": "Time zone", "value": "Europe/Tallinn" }]);
    let hosted = json!({ "integration_id": "google-workspace", "from_label": "Pill Ops" });
    let mut asks = Vec::new();
    for (n, extra) in [json!({}), json!({ "channel": "calendar_invite", "integration_id": "apple-calendar", "event_meta": times }), hosted].into_iter().enumerate() {
        let ask = h.raise_as(&assistant, email(extra)).await.expect("raised");
        let yes = json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" });
        let refused = h.send(as_assistant.clone(), "ask.answer", yes.clone()).await.unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("approved by the member alone, in Inbox")), "{refused:?}");
        let refused = h.tool_refused(&assistant, &format!("yes-{n}"), "ask_answer", yes).await;
        assert!(refused.contains("approved by the member alone, in Inbox"), "{refused}");
        assert!(h.ask(&ask).await.parts[0].answer.is_none(), "it waits for the owner");
        for refused in [send(&ask).await.unwrap_err(), h.tool_refused(&assistant, &format!("send-{n}"), OUTWARD_SEND_TOOL, json!({ "ask": ask, "part": "p1" })).await] {
            assert!(refused.contains("the draft is not answered"), "{refused}");
        }
        asks.push(ask);
    }
    let gated = h.gated(&assistant, "google-workspace", "send_email", &asks[2]).await.unwrap_err();
    assert!(gated.contains("not answered"), "{gated}");
    assert_eq!(runs.load(Ordering::SeqCst), 0, "the provider is never run");

    h.yes(&asks[0]).await;
    send(&asks[0]).await.expect("the owner's own yes sends it");
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(h.used(&asks[0]).await);
}

/// A yes the record kept from the owner's assistant, or a Hive's, approves
/// nothing, though it names the owner: only their own does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_given_for_the_member_is_never_an_approval() {
    let h = start_hub("ni-w5-members-own").await;
    let ask = h.raise(email(json!({}))).await;
    h.yes(&ask).await;
    let row = h.ask(&ask).await;
    pill_hub::outward_draft::approved_outward_draft(&row, "p1").expect("the member's own");
    let with = |set: &dyn Fn(&mut pill_proto::PartAnswer)| {
        let mut row = row.clone();
        set(row.parts[0].answer.as_mut().unwrap());
        assert_eq!(row.parts[0].answer.as_ref().unwrap().by.as_ref(), Some(&h.owner), "the premise: it names the owner");
        pill_hub::outward_draft::approved_outward_draft(&row, "p1")
    };
    for refused in [with(&|given| given.through = pill_proto::ask::ASSISTANT_THROUGH.into()), with(&|given| given.hive = Some(h.lead.clone()))] {
        let why = refused.unwrap_err();
        assert!(why.contains("not approved by the member"), "{why}");
    }
}

/// A thread that only reads sends nothing the member approved, by the
/// hub's own tool or a hosted server's: its role made one that only reads
/// after the yes, or that of the thread it helps. The yes is not spent, and
/// what sends nothing still passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_made_to_only_read_after_the_yes_sends_nothing() {
    let h = start_hub("ni-w5-reader").await;
    let role = |name: &'static str| {
        let h = &h;
        async move { created(h.send(h.member(), "role.create", json!({ "scope": { "kind": "project", "project": h.project }, "name": name, "harness": "a-harness" })).await.expect("made")) }
    };
    let (leads, helps) = (role("Leads").await, role("Helps").await);
    let starts = |by: ThreadId, args: Value| {
        let h = &h;
        async move { ThreadId::parse(&created(h.send(Actor::Thread { thread: by }, "thread.create", args).await.expect("started"))).unwrap() }
    };
    let direct = starts(h.lead.clone(), json!({ "project": h.project, "title": "Leads", "role": leads, "harness": "a-harness" })).await;
    let helper = starts(direct.clone(), json!({ "project": h.project, "title": "Helps", "role": helps, "harness": "a-harness", "parent": { "thread": direct, "as": "helper" } })).await;
    let hosted = [("google-workspace", "send_email"), ("fastmail", "send_email"), ("microsoft-365", "send-mail")];
    let mut approved = Vec::new();
    for thread in [&direct, &helper] {
        let by_tool = h.raise_as(thread, email(json!({}))).await.expect("raised");
        h.yes(&by_tool).await;
        let mut by_server = Vec::new();
        for (integration, tool) in hosted {
            let ask = h.raise_as(thread, email(json!({ "integration_id": integration, "from_label": "Pill Ops" }))).await.expect("raised");
            h.yes(&ask).await;
            let gate = h.gated(thread, integration, tool, &ask).await;
            assert!(matches!(gate, Ok(McpGate::Outward(_))), "the premise, {integration}: {gate:?}");
            by_server.push((integration, tool, ask));
        }
        approved.push((thread, by_tool, by_server));
    }

    h.send(h.member(), "role.update", json!({ "role": leads, "reads_only": true })).await.expect("made to only read");
    for (thread, by_tool, by_server) in &approved {
        let refused = h.tool_refused(thread, &format!("send-{thread}"), OUTWARD_SEND_TOOL, json!({ "ask": by_tool, "part": "p1" })).await;
        assert!(refused.contains("it sends no email or invite, approved or not"), "{refused}");
        assert!(!h.used(by_tool).await);
        for (integration, tool, ask) in by_server {
            let refused = h.gated(thread, integration, tool, ask).await.unwrap_err();
            assert_eq!(refused, pill_hub::tools::OUTWARD_SEND_READS_ONLY_REFUSED, "{integration}");
            assert!(!h.used(ask).await, "{integration}");
        }
        let read = h.gated(thread, "google-workspace", "search_emails", by_tool).await;
        assert!(matches!(read, Ok(McpGate::Stripped(_))), "{read:?}");
    }
}

/// An approved draft whose ask, or outward action, cannot be read is refused
/// to be tried again, by a hosted server's tool and the hub's own: the member
/// is never asked again for it, its yes is kept, and it goes once it can be
/// read. One the hub can read is not approved is still to be asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_draft_that_cannot_be_read_is_tried_again_never_asked_again() {
    let h = start_hub("ni-w5-approval-unread").await;
    let hosted = h.raise(email(json!({ "integration_id": "google-workspace", "from_label": "Pill Ops" }))).await;
    let unasked = h.gated(&h.thread, "google-workspace", "send_email", &hosted).await.unwrap_err();
    assert!(unasked.contains("is not answered") && unasked.contains("Raise an Inbox ask"), "{unasked}");
    let own = h.raise(email(json!({}))).await;
    h.yes(&hosted).await;
    h.yes(&own).await;
    let (hosted_action, own_action) = (h.action(&hosted).await.id, h.action(&own).await.id);

    let db = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    // No ask's title, nor an action's summary, is a number.
    let rows = [("r_ask", "$.title", hosted.as_str(), own.as_str()), ("r_outward_action", "$.summary", hosted_action.as_str(), own_action.as_str())];
    for (table, field, of_hosted, of_own) in rows {
        let mut kept = Vec::new();
        for id in [of_hosted, of_own] {
            let body: String = db.query_row(&format!("SELECT body FROM {table} WHERE id = ?1"), [id], |row| row.get(0)).unwrap();
            assert_eq!(db.execute(&format!("UPDATE {table} SET body = json_set(body, '{field}', 7) WHERE id = ?1"), [id]).unwrap(), 1);
            kept.push((id, body));
        }
        let by_server = h.gated(&h.thread, "google-workspace", "send_email", &hosted).await.unwrap_err();
        let never = |_: Value, _claim: outward::Claim<'_>| async move { Err::<Value, String>("run unread".to_owned()) };
        let by_tool = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": own, "part": "p1" }), never).await.unwrap_err();
        for refused in [by_server, by_tool] {
            assert!(to_be_tried_again(&refused), "{table}: {refused}");
            // It is the draft that was not read, not what the thread may do.
            assert!(!refused.contains("whether this thread may send"), "{table}: {refused}");
        }
        for (id, body) in kept {
            assert_eq!(db.execute(&format!("UPDATE {table} SET body = ?2 WHERE id = ?1"), [id, body.as_str()]).unwrap(), 1);
        }
        assert!(!h.used(&hosted).await && !h.used(&own).await, "{table}: the yes is kept");
    }

    let gate = h.gated(&h.thread, "google-workspace", "send_email", &hosted).await;
    assert!(matches!(gate, Ok(McpGate::Outward(_))), "{gate:?}");
    outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": own, "part": "p1" }), |_, claim| async move {
        claim.await?;
        Ok(sent_ok())
    })
    .await
    .expect("sent once it can be read");
    // Sent already, its action not read: nothing says it never went.
    let used = h.unreadable("r_outward_action", "$.summary", own_action.as_str(), outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": own, "part": "p1" }), |_, _claim| async move { Err::<Value, String>("run unread".to_owned()) })).await.unwrap_err();
    assert!(to_be_tried_again(&used) && used.contains("whether this draft was sent already") && !used.contains("nothing was sent"), "{used}");
}

/// A draft's Deliverable or kept file whose reader, project, origin or own
/// row cannot be read is refused to be tried again, never as one the thread
/// may not read: the yes is kept, and it goes once it can be read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attachment_that_cannot_be_checked_is_tried_again_never_asked_again() {
    let h = start_hub("ni-w5-attachment-unread").await;
    let assistant = h.assistant().await;
    // A thread with no parent straddles no wall, so nothing is read to say so:
    // one that helps another is checked.
    let helps = created(h.send(h.member(), "role.create", json!({ "scope": { "kind": "project", "project": h.project }, "name": "Helps", "harness": "a-harness" })).await.expect("made"));
    let helper = json!({ "project": h.project, "title": "Helps", "role": helps, "harness": "a-harness", "target": h.target, "parent": { "thread": h.thread, "as": "helper" } });
    let helper = ThreadId::parse(&created(h.send(Actor::Thread { thread: h.thread.clone() }, "thread.create", helper).await.expect("started"))).unwrap();
    let uploads = Stores::under(&h.hub.config.data).uploads;
    let (deliverable, _) = h.deliverable(b"%PDF-1.7 terms").await;
    let carried = h.kept(b"%PDF-1.7 quote", "quote.pdf");
    carry(&uploads, &carried.id, &h.project);
    let made = h.kept(b"%PDF-1.7 notes", "notes.pdf");
    note_made_in(&uploads, &made.id, &h.other).unwrap();
    let deliverable_part = json!([{ "name": "terms.pdf", "deliverable": deliverable }]);
    let carried_part = json!([{ "name": "quote.pdf", "attachment": carried.id }]);
    let made_part = json!([{ "name": "notes.pdf", "attachment": made.id }]);
    let project = ("r_project", "$.name", h.project.as_str());
    let cases = [
        ("the Deliverable", &h.thread, &deliverable_part, ("r_deliverable", "$.name", deliverable.as_str())),
        ("who sends", &h.thread, &carried_part, ("r_workspace", "$.name", WORKSPACE_KEY)),
        ("whether the thread straddles a wall", &helper, &carried_part, project),
        ("the project it was carried into", &assistant, &carried_part, project),
        ("the thread it was made in", &assistant, &made_part, ("r_thread", "$.title", h.other.as_str())),
    ];
    for (what, thread, attachments, (table, field, id)) in cases {
        let hosted = h.raise_as(thread, email(json!({ "integration_id": "google-workspace", "from_label": "Pill Ops", "attachments": attachments }))).await.unwrap_or_else(|why| panic!("{what}: {why:?}"));
        let own = h.raise_as(thread, email(json!({ "attachments": attachments }))).await.unwrap_or_else(|why| panic!("{what}: {why:?}"));
        h.yes(&hosted).await;
        h.yes(&own).await;
        let call = json!({ "ask": own, "part": "p1" });
        let never = |_: Value, _claim: outward::Claim<'_>| async move { Err::<Value, String>("run unread".to_owned()) };
        let (by_server, by_tool) = h.unreadable(table, field, id, async { (h.gated(thread, "google-workspace", "send_email", &hosted).await, outward::send_via(&h.hub.way, thread, &call, never).await) }).await;
        for refused in [by_server.unwrap_err(), by_tool.unwrap_err()] {
            assert!(to_be_tried_again(&refused) && refused.contains("whether this thread may read"), "{what}: {refused}");
        }
        assert!(!h.used(&hosted).await && !h.used(&own).await, "{what}: the yes is kept");
        outward::send_via(&h.hub.way, thread, &call, |_, claim| async move {
            claim.await?;
            Ok(sent_ok())
        })
        .await
        .unwrap_or_else(|why| panic!("{what}, read again: {why}"));
    }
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

    // Known never to have begun: said so whatever its words, though the same
    // ones from a machine that refused it may mean it had.
    let why = "an earlier sign-in there could not be removed: its wipe timed out after 50s";
    for (key, said) in [(outward::NOT_SENT_KEY, "Not sent: "), ("refused", "Not confirmed: ")] {
        let ask = h.raise(email(json!({}))).await;
        h.yes(&ask).await;
        let told = outward::send_via(&h.hub.way, &h.thread, &json!({ "ask": ask, "part": "p1" }), |_, claim| async move {
            claim.await?;
            Ok(json!({ key: why }))
        })
        .await
        .unwrap_err();
        assert!(told.starts_with(&said.to_lowercase()) && told.contains(why), "{told}");
        assert!(h.used(&ask).await);
        let action = h.action(&ask).await;
        assert_eq!(action.status, OutwardActionStatus::Cancelled);
        assert!(action.summary.starts_with(said), "{key}: {}", action.summary);
    }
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

    // An uploaded file of the owner's not carried into this project is
    // refused as the ask is raised, in the words of one not kept. Drafted
    // all the same (straight in the record, as before that was refused), it
    // never goes; carried in, it goes with its bytes.
    let file = h.kept(b"%PDF-1.7 quote", "quote.pdf");
    let quote = email(json!({ "attachments": [{ "name": "quote.pdf", "attachment": file.id, "size": file.size }] }));
    let not_kept = format!("no file `{}` is kept on the hub: upload it with `attachment.upload` and name the id it gives", file.id);
    assert_eq!(h.raise_as(&h.thread, quote.clone()).await.unwrap_err(), Rejected::invalid(not_kept));
    let raise: Command = serde_json::from_value(json!({ "name": "ask.raise", "args": { "thread": h.thread, "title": "Send the quote?", "context": CONTEXT, "blocking": false, "parts": [quote] } })).unwrap();
    let upload = match h.hub.record.apply(Envelope::new("raised-before", h.agent(), raise)).await.expect("raised").output {
        Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };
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
    let starting = outward::mcp_gate(None, &h.thread, "google-workspace", key, &schema, &call(json!({}))).await.unwrap_err();
    assert!(to_be_tried_again(&starting), "no way in: refused, never sent: {starting}");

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

/// A new event that names an approved invite and says no guest is that
/// invite, guests and all, on Google Calendar and Microsoft 365: never made
/// without them, its draft dropped. One that names a draft it cannot be is
/// refused, its yes kept; one that names none is the member's alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_event_that_names_an_approved_invite_and_no_guests_is_that_invite() {
    let h = start_hub("ni-w5-named-event").await;
    let text = json!({ "type": "string" });
    let google = json!({ "type": "object", "required": ["summary", "startTime", "endTime"], "properties": {
        "summary": text, "description": text, "startTime": text, "endTime": text, "timeZone": text, "calendarId": text,
        "attendees": { "type": "array", "items": { "type": "object", "properties": { "email": text, "optionalAttendee": { "type": "boolean" } } } },
        "notificationLevel": { "type": "string", "enum": ["NONE", "EXTERNAL_ONLY", "ALL"] } } });
    let gate = |integration: &'static str, tool: &'static str, mut args: Value, named: Option<Value>| {
        if let Some(named) = named {
            args["_pill_outward_draft"] = named;
        }
        let schema = if integration == "google-workspace" { google.clone() } else { Value::Null };
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let h = &h;
        async move { outward::mcp_gate(Some(&h.hub.way), &h.thread, integration, &pill_hub::remote_mcp::token_key(integration, None), &schema, &call).await }
    };
    let times = json!([{ "label": "Start", "value": "2027-01-08 10:00" }, { "label": "End", "value": "2027-01-08 10:30" }, { "label": "Time zone", "value": "Europe/Tallinn" }]);
    let own = json!({ "summary": "Focus", "startTime": "2027-01-08T10:00:00", "endTime": "2027-01-08T10:30:00", "timeZone": "Europe/Tallinn" });
    for (integration, tool, calls, guest) in [
        ("google-workspace", "create_event", [json!({}), own.clone()], "/params/arguments/attendees/0/email"),
        ("microsoft-365", "create-calendar-event", [json!({}), json!({ "body": { "subject": "Focus" } })], "/params/arguments/body/attendees/0/emailAddress/address"),
    ] {
        let invite = h.raise(email(json!({ "channel": "calendar_invite", "integration_id": integration, "from_label": "Pill Ops", "event_meta": times }))).await;
        let named = json!({ "ask": invite, "part": "p1" });
        let early = gate(integration, tool, json!({}), Some(named.clone())).await.unwrap_err();
        assert!(early.contains("is not answered"), "{integration}: {early}");
        h.yes(&invite).await;
        for args in calls {
            let McpGate::Outward(gated) = gate(integration, tool, args.clone(), Some(named.clone())).await.unwrap() else { panic!("{integration} {args}: not held") };
            assert_eq!(gated.message.pointer(guest), Some(&json!("alex@supplier.example")), "{integration} {args}: {}", gated.message);
            assert!(!gated.message.to_string().contains("_pill_outward_draft") && !gated.message.to_string().contains("Focus"), "{integration}: {}", gated.message);
        }
        assert!(!h.used(&invite).await, "{integration}: the gate spends nothing");

        let mail = h.raise(email(json!({ "integration_id": integration, "from_label": "Pill Ops" }))).await;
        h.yes(&mail).await;
        let why = gate(integration, tool, json!({}), Some(json!({ "ask": mail, "part": "p1" }))).await.unwrap_err();
        assert!(why.contains("not a calendar invite"), "{integration}: {why}");
        assert!(!h.used(&mail).await, "{integration}");
        let why = gate(integration, tool, json!({}), Some(json!({}))).await.unwrap_err();
        assert!(why.contains("names no `ask`"), "{integration}: {why}");

        assert!(matches!(gate(integration, tool, json!({ "summary": "Focus" }), None).await, Ok(McpGate::Open)), "{integration}: the member's alone");
        let McpGate::Stripped(blank) = gate(integration, tool, json!({ "summary": "Focus" }), Some(Value::Null)).await.unwrap() else { panic!("{integration}: null names none") };
        assert_eq!(blank.pointer("/params/arguments"), Some(&json!({ "summary": "Focus" })), "{integration}");
    }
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

    // Its row not read, an address is to be checked again, never said to be
    // unknown; a draft that shows none goes all the same.
    for (label, goes) in [("Pill Ops <ops@pill.dev>", false), ("Pill Ops", true)] {
        let ask = h.raise(email(json!({ "integration_id": "google-workspace", "from_label": label }))).await;
        h.yes(&ask).await;
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "send_email", "arguments": { "_pill_outward_draft": { "ask": ask, "part": "p1" } } } });
        let gated = h.unreadable("r_integration_profile", "$.slug", &profile, outward::mcp_gate(Some(&h.hub.way), &h.thread, "google-workspace", &known, &schema, &call)).await;
        assert!(!h.used(&ask).await, "{label}: the gate spends nothing");
        match gated {
            Ok(_) => assert!(goes, "{label}"),
            Err(why) => assert!(!goes && to_be_tried_again(&why) && why.contains("which address"), "{label}: {why}"),
        }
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

/// A hub told to leave drafts out does all of it as before NI-W5: it sends no
/// draft (the yes kept), holds no direct send of a CLI's nor of a hosted
/// server's, says nothing of drafts to an agent, and lets the thread that sent
/// say how it went. Any other, a Stable one told nothing too, holds every one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_told_to_leave_drafts_out_holds_no_send_and_any_other_does() {
    type Tell = fn(&mut Config);
    let hubs: [(&str, Tell, bool); 5] = [
        ("ni-w5-stable-out", |config| (config.app_version, config.features_override) = ("1.0.0".into(), Some(format!("-{OUTWARD_EMAIL_CAL_DRAFTS_FEATURE}"))), false),
        ("ni-w5-left-out", |config| (config.redpill_enabled, config.features_override) = (true, Some(format!("-{OUTWARD_EMAIL_CAL_DRAFTS_FEATURE}"))), false),
        ("ni-w5-redpill", |config| config.app_version = "0.1.1-redpill.50".into(), true),
        ("ni-w5-stable", |config| config.app_version = "1.0.0".into(), true),
        ("ni-w5-named", |config| (config.app_version, config.features_override) = ("1.0.0".into(), Some(format!("none,{OUTWARD_EMAIL_CAL_DRAFTS_FEATURE}"))), true),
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
    let Hubbed { hub, clock, owner, project, lead, thread, other, target, _scratch } = h;
    let mut config = Config::at(&hub.config.data);
    told(&mut config);
    hub.stop().await;
    let hub = Hub::start(config, clock.clone()).await.expect("started again");
    Hubbed { hub, clock, owner, project, lead, thread, other, target, _scratch }
}

/// Drafts approved on a hub that offers none, where the thread sends them
/// itself and no yes is marked used, then the same record on one that does:
/// what was settled is never sent again, by name or not, through a hosted
/// server or Email; and what was left open never takes the place of another
/// send.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_from_before_the_hub_sent_drafts_never_goes_out_a_second_time() {
    let h = start_hub_as("ni-w5-upgrade", |config| config.features_override = Some(format!("-{OUTWARD_EMAIL_CAL_DRAFTS_FEATURE}"))).await;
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

    let h = restarted(h, |config| config.app_version = "1.0.0".into()).await;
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

/// A row that cannot be read keeps no other send the hub stopped in from being
/// settled as it starts again: not an action settled before, one open still, an
/// ask of the same thread, nor the ask of another send, which alone is left as
/// it was, as whether its yes was spent is not known.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_row_that_cannot_be_read_keeps_no_interrupted_send_from_being_settled() {
    for (n, unread) in ["a settled action", "an open action", "an ask", "another send's ask"].into_iter().enumerate() {
        let h = start_hub(&format!("ni-w5-interrupted-unread-{n}")).await;
        let times = json!([{ "label": "Start", "value": "2027-01-08 10:00" }, { "label": "End", "value": "2027-01-08 10:30" }, { "label": "Time zone", "value": "Europe/Tallinn" }]);
        let (settled, asked, lost) = (h.raise(email(json!({ "subject": "Sent" }))).await, h.raise(email(json!({ "subject": "Asked" }))).await, h.raise(email(json!({ "subject": "Lost" }))).await);
        let mail = h.raise(email(json!({}))).await;
        let invite = h.raise_as(&h.other, email(json!({ "channel": "calendar_invite", "integration_id": "apple-calendar", "event_meta": times }))).await.expect("raised");
        // Answered and never claimed: one open still, which the hub reads for
        // what it holds as it starts, would keep it from starting at all.
        h.yes(&asked).await;
        for ask in [&settled, &lost, &mail, &invite] {
            h.yes(ask).await;
            let approved = pill_hub::outward_draft::approved_from_record(&h.hub.way, ask, "p1").await.expect("approved");
            outward::claim(&h.hub.way, &approved).await.expect("claimed");
            if ask == &settled {
                outward::settle(&h.hub.way, &approved, Ok(outward::Sent::default())).await.unwrap();
            }
        }
        let Output::OutwardAction { id: open, .. } = h.send(h.agent(), "outward.record", json!({ "kind": "order", "counterparty": "Print shop", "summary": "Ordered cards" })).await.unwrap().output else { panic!() };
        let lost_action = h.action(&lost).await;
        let (table, id) = match unread {
            "a settled action" => ("r_outward_action", h.action(&settled).await.id.to_string()),
            "an open action" => ("r_outward_action", open.to_string()),
            "an ask" => ("r_ask", asked.to_string()),
            _ => ("r_ask", lost.to_string()),
        };
        let db = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
        db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        // Neither an action's summary nor an ask's title is a number.
        let made = db.execute(&format!("UPDATE {table} SET body = json_set(body, '$.summary', 7, '$.title', 7) WHERE id = ?1"), [&id]).unwrap();
        assert_eq!(made, 1, "{unread}");
        let body = || db.query_row(&format!("SELECT body FROM {table} WHERE id = ?1"), [&id], |row| row.get::<_, String>(0)).unwrap();
        let before = body();

        let h = restarted(h, |config| config.features_override = Some(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE.into())).await;
        for ask in [&mail, &invite] {
            let action = h.action(ask).await;
            assert_eq!((action.status, action.summary.as_str()), (OutwardActionStatus::Cancelled, "Not confirmed: the hub restarted while sending"), "beside {unread}");
        }
        assert_eq!(body(), before, "{unread}: left as it was");
        let of_lost = lost_action.id.clone();
        let after = h.hub.record.read(move |store| store.find::<OutwardAction>(of_lost.as_str())).await.unwrap().unwrap();
        if id == lost.to_string() {
            assert_eq!(after, lost_action, "not known to have been going out");
        } else {
            assert_eq!(after.status, OutwardActionStatus::Cancelled, "beside {unread}");
        }
    }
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

/// An ask of the thread's that cannot be read keeps it from saying how its own
/// tools' draft went only where that ask may be the draft's: it names the draft's
/// action, and none that can be read is stamped with it. One the hub sends is the
/// hub's to settle however its ask writes the action, and beside whatever cannot
/// be read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_settles_a_draft_is_known_beside_asks_that_cannot_be_read() {
    let h = start_hub("ni-w5-thread-settles-unread").await;
    let draft = async |integration: &str, subject: &str| {
        let ask = h.raise(email(json!({ "integration_id": integration, "subject": subject }))).await;
        h.yes(&ask).await;
        ask
    };
    let unread = draft("resend", "Unread").await;
    let (beside, named, renamed) = (draft("resend", "Beside").await, draft("resend", "Named").await, draft("resend", "Named again").await);
    let (escaped, gated) = (draft("emails", "Escaped").await, draft("emails", "Gated").await);
    let actions = [h.action(&unread).await, h.action(&beside).await, h.action(&named).await, h.action(&renamed).await, h.action(&escaped).await, h.action(&gated).await];
    let [own, beside, named, renamed, by_escape, gated] = actions;

    let db = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    // No ask's title is a number.
    assert_eq!(db.execute("UPDATE r_ask SET body = json_set(body, '$.title', 7) WHERE id = ?1", [unread.as_str()]).unwrap(), 1);
    assert_eq!(db.execute("UPDATE r_ask SET body = replace(body, '\"oac_', '\"\\u006fac_') WHERE id = ?1", [escaped.as_str()]).unwrap(), 1);
    let settled = async |action: &OutwardAction| {
        let settled = h.send(h.agent(), "outward.record", json!({ "id": action.id, "status": "resolved", "summary": "Sent" })).await;
        let id = action.id.clone();
        (settled, h.hub.record.read(move |store| store.find::<OutwardAction>(id.as_str())).await.unwrap().unwrap())
    };

    let (told, after) = settled(&beside).await;
    told.expect("its own tools sent it");
    assert_eq!((after.status, after.summary.as_str()), (OutwardActionStatus::Resolved, "Sent"));
    for (action, why) in [(&by_escape, "escaped"), (&gated, "beside an ask that cannot be read")] {
        let (told, after) = settled(action).await;
        assert!(matches!(told, Err(Rejected::NotAllowed { .. })), "{why}: {told:?}");
        assert_eq!(after, *action, "{why}");
    }

    // The one that cannot be read names another draft's action too now, however it
    // writes it: that draft's own ask can be read, and says whose it is to settle.
    let name = "UPDATE r_ask SET body = json_set(body, '$.note', ?2) WHERE id = ?1";
    let escape = "UPDATE r_ask SET body = replace(body, '\"' || ?2, '\"\\u006f' || substr(?2, 2)) WHERE id = ?1";
    for (action, writes) in [(&named, &[name][..]), (&renamed, &[name, escape][..])] {
        for sql in writes {
            assert_eq!(db.execute(sql, [unread.as_str(), action.id.as_str()]).unwrap(), 1);
        }
        let (told, after) = settled(action).await;
        told.expect("its own tools sent it, as its own ask says");
        assert_eq!((after.status, after.summary.as_str()), (OutwardActionStatus::Resolved, "Sent"));
    }

    // The action of its own draft no ask that can be read is stamped with.
    for escaped in [false, true] {
        if escaped {
            assert_eq!(db.execute(escape, [unread.as_str(), own.id.as_str()]).unwrap(), 1);
        }
        let (told, after) = settled(&own).await;
        assert!(told.is_err(), "it may be the hub's to send, escaped {escaped}: {told:?}");
        assert_eq!(after, own);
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
    // With no guest of its own it is still that draft's, never made without it.
    let invite = gate("create-calendar-event", json!({ "body": { "subject": "Focus" } })).await.unwrap_err();
    assert!(invite.contains("not a calendar invite"), "{invite}");
    let McpGate::Outward(gated) = gate("send-mail", json!({ "body": { "Message": { "subject": "Other" } } })).await.unwrap() else { panic!("not held") };
    assert_eq!(gated.message.pointer("/params/arguments/body/Message/subject"), Some(&json!("Terms")));
    assert!(!h.used(&ask).await, "the gate spends nothing");
}
