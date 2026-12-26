//! NI-W1 on the hub: a web deploy kept as a release deliverable is put to
//! the owner for Production by the hub's own pre-flight ask (raised once per
//! deploy, pinning the release), the owner's alone; a yes to it settles the
//! outward action it recorded (cancelled here: no Vercel is connected, so
//! nothing runs); a thread's own ask of the same shape never runs it; and a
//! rollback is the owner's, refused off Production and recorded when it
//! cannot run. All of it only on a hub that offers `web_deploy_release`: on
//! any other nothing is kept, asked or run.
//!
//! Run with `cargo test -p pill-hub --test integrations web_deploy::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::attachments::{keep_upload, Stores};
use pill_hub::integrations::web_deploy;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::IntegrationRunOutput;
use pill_proto::{Actor, Applied, Ask, AskId, Command, DeliverableId, DeliverableRevisionId, Member, MemberId, MemberRole, OutwardAction, OutwardActionStatus, Output, PartSpec, PreflightKind, Rejected, Revision, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const MEDIA: &str = "application/vnd.pill.release+json";

struct Hubbed {
    hub: Hub,
    _clock: Arc<ManualClock>,
    owner: MemberId,
    thread: ThreadId,
    _scratch: Scratch,
}

async fn start_hub(name: &str) -> Hubbed {
    start_hub_with(name, None).await
}

/// [`start_hub`], with `other` a member of it who is not its owner.
async fn start_hub_with(name: &str, other: Option<&MemberId>) -> Hubbed {
    start_hub_told(name, other, Some("web_deploy_release")).await
}

/// [`start_hub_with`], told to offer `features` over its release track's
/// (none told: a hub as it ships, where web deploys are hidden).
async fn start_hub_told(name: &str, other: Option<&MemberId>, features: Option<&str>) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let config = Config { features_override: features.map(str::to_owned), ..Config::at(&data) };
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    if let Some(other) = other {
        let row = Member { id: other.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![other.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    }
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Actor::Member { member: owner.clone() };
    hub.way.send(member.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
    let made = hub.way.send(member, None, "thread.create", json!({ "title": "Ship the site", "harness": "a-harness" }), vec![]).await.unwrap();
    let thread = match made.output {
        Output::Created { row, .. } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    Hubbed { hub, _clock: clock, owner, thread, _scratch: scratch }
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

    /// The thread's Vercel release deliverable.
    async fn register(&self) -> DeliverableId {
        let made = self
            .send(
                self.member(),
                "deliverable.register",
                json!({ "thread": self.thread, "name": "pill-site", "media_type": MEDIA, "source": { "kind": "provider", "provider": "vercel", "external_id": "pill-site", "url": "https://pill-site.vercel.app" } }),
            )
            .await
            .expect("registered");
        match made.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("{other:?}"),
        }
    }

    /// `snapshot` committed as the deliverable's next revision.
    async fn commit(&self, deliverable: &DeliverableId, head: Option<&DeliverableRevisionId>, snapshot: &Value) -> DeliverableRevisionId {
        let bytes = serde_json::to_vec_pretty(snapshot).unwrap();
        let stores = Stores::under(&self.hub.config.data);
        let kept = keep_upload(&stores, &bytes, Some("vercel-deploy.json"), Some(MEDIA), T0).unwrap();
        let mut args = json!({ "deliverable": deliverable, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "Deploy" });
        if let Some(head) = head {
            args["expect_head"] = json!(head);
            args["parents"] = json!([head]);
        }
        match self.send(self.member(), "deliverable.commit_revision", args).await.expect("committed").output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision,
            other => panic!("{other:?}"),
        }
    }

    async fn ask(&self, ask: &AskId) -> Ask {
        let id = ask.clone();
        self.hub.record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap()
    }

    /// An outward action once the hub settled it.
    async fn settled(&self, id: &pill_proto::OutwardActionId) -> OutwardAction {
        for _ in 0..50 {
            let kept = self.outward(id).await;
            if kept.status != OutwardActionStatus::Open {
                return kept;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("never settled")
    }

    async fn outward(&self, id: &pill_proto::OutwardActionId) -> OutwardAction {
        let id = id.clone();
        self.hub.record.read(move |store| store.find::<OutwardAction>(id.as_str())).await.unwrap().unwrap()
    }
}

fn snapshot(env: &str, deploy: &str, revision: u64) -> Value {
    json!({
        "schema": 1, "kind": "web_deploy", "provider": "vercel", "provider_name": "Vercel",
        "deploy_id": deploy, "url": format!("https://pill-site-{deploy}.vercel.app"), "target_domain": null, "name": "pill-site",
        "environment": env, "status": "ready", "branch": "main", "commit": "abcdef1", "revision": revision, "build_duration_ms": 41000,
        "profile": "default", "previous_healthy_deploy_id": "dpl0", "previous_healthy_url": "https://pill-site-dpl0.vercel.app", "previous_healthy_commit": "1234567",
        "can_promote": env != "production", "can_rollback": env == "production", "promoted_from_deploy_id": null, "rolled_back_to_deploy_id": null,
        "warnings": [], "published_at": T0,
    })
}

fn raised(applied: Applied) -> Box<Ask> {
    match applied.output {
        Output::Raised { ask } => ask,
        other => panic!("{other:?}"),
    }
}

/// The owner's Promote to Prod raises the hub's own pre-flight ask, once
/// per deploy, pinning the release; a yes settles the outward action it
/// recorded (cancelled: nothing is connected to run it).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_preview_goes_to_production_only_through_the_hubs_own_ask() {
    let h = start_hub("web-deploy-promote").await;
    let deliverable = h.register().await;
    let preview = h.commit(&deliverable, None, &snapshot("preview", "dpl1", 1)).await;

    // The owner's alone.
    let refused = h.send(h.agent(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable })).await.unwrap_err();
    assert!(matches!(refused, Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. } | Rejected::Invalid { .. }), "{refused:?}");

    let ask = raised(h.send(h.member(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable, "revision": preview })).await.expect("asked"));
    assert!(matches!(ask.raised.by, Actor::Hub), "the hub's own ask");
    assert_eq!(ask.title, web_deploy::PROMOTE_TITLE);
    let part = ask.part(web_deploy::PROMOTE_PART).expect("its part");
    let PartSpec::PreflightApproval { category, outward_kind, deliverables, approve_label, decline_label, facts, .. } = &part.spec else { panic!("{:?}", part.spec) };
    assert_eq!((*category, outward_kind.as_deref()), (PreflightKind::Deploy, Some("deploy")));
    assert_eq!((deliverables[0].deliverable.clone(), deliverables[0].revision.clone(), deliverables[0].media_type.as_deref()), (deliverable.clone(), Some(preview.clone()), Some(MEDIA)));
    assert_eq!((approve_label.as_deref(), decline_label.as_deref()), (Some("Promote to Prod"), Some("Keep on Preview")));
    assert!(facts.iter().any(|f| f.label == "Deploy" && f.value == "dpl1"), "{facts:?}");

    // Asked again: the one still open, never a second.
    let again = raised(h.send(h.member(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable })).await.expect("asked again"));
    assert_eq!(again.id, ask.id);

    h.send(h.member(), "ask.answer", json!({ "ask": ask.id, "part": web_deploy::PROMOTE_PART, "value": { "kind": "yes" }, "through": "web" })).await.expect("approved");
    web_deploy::answered(&h.hub.way, &ask.id).await;
    let answered = h.ask(&ask.id).await;
    let approved = web_deploy::approved(&answered).expect("the hub's yes approves it");
    let mut status = OutwardActionStatus::Open;
    for _ in 0..50 {
        status = h.outward(&approved.outward).await.status;
        if status != OutwardActionStatus::Open {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, OutwardActionStatus::Cancelled, "nothing connected ran it: its action is settled, never left open");

    // P2-5: a hub that stopped between the yes and the run leaves its action
    // open; the sweep at the next start settles it cancelled, never runs it.
    h.send(h.member(), "outward.record", json!({ "id": approved.outward, "status": "open" })).await.expect("reopened, as a stopped hub would leave it");
    web_deploy::sweep(&h.hub.way, T0 + 86_400_000).await;
    let swept = h.outward(&approved.outward).await;
    assert_eq!(swept.status, OutwardActionStatus::Cancelled);
    assert!(swept.summary.contains("pending or in flight; check the provider"), "{}", swept.summary);
    // A yes given after the start is never swept: it is the listener's.
    h.send(h.member(), "outward.record", json!({ "id": approved.outward, "status": "open" })).await.unwrap();
    web_deploy::sweep(&h.hub.way, T0 - 1).await;
    assert_eq!(h.outward(&approved.outward).await.status, OutwardActionStatus::Open);
}

/// P2-3: the ask names the Production that stands as it is raised, not the
/// one the preview was made over; a yes given once Production moved on runs
/// nothing and says why. (Production moves here by a revision committed
/// straight to the record, so the ask is not withdrawn first.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_after_production_moved_on_is_superseded_and_never_run() {
    let h = start_hub("web-deploy-superseded").await;
    let deliverable = h.register().await;
    let preview = h.commit(&deliverable, None, &snapshot("preview", "dpl1", 1)).await;
    let prod = h.commit(&deliverable, Some(&preview), &snapshot("production", "dpl2", 2)).await;
    let ask = raised(h.send(h.member(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable, "revision": preview })).await.expect("asked"));
    let PartSpec::PreflightApproval { facts, .. } = &ask.part(web_deploy::PROMOTE_PART).unwrap().spec else { panic!("{ask:?}") };
    assert!(facts.iter().any(|f| f.label == web_deploy::CURRENT_PROD && f.value == "dpl2"), "the head's, never the preview's dpl0: {facts:?}");

    h.commit(&deliverable, Some(&prod), &snapshot("production", "dpl3", 3)).await;
    h.send(h.member(), "ask.answer", json!({ "ask": ask.id, "part": web_deploy::PROMOTE_PART, "value": { "kind": "yes" }, "through": "web" })).await.expect("approved");
    let approved = web_deploy::approved(&h.ask(&ask.id).await).expect("approved");
    let mut kept = h.outward(&approved.outward).await;
    for _ in 0..50 {
        if kept.status != OutwardActionStatus::Open {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        kept = h.outward(&approved.outward).await;
    }
    assert_eq!(kept.status, OutwardActionStatus::Cancelled);
    assert!(kept.summary.contains("superseded"), "refused before anything is looked for to run it: {}", kept.summary);
}

/// Promotion and rollback are refused where they make no sense: a
/// Production deploy is never promoted, a preview never rolled back, and a
/// rollback that cannot run is still recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn production_rolls_back_only_from_production_and_the_owners_tap() {
    let h = start_hub("web-deploy-rollback").await;
    let deliverable = h.register().await;
    let preview = h.commit(&deliverable, None, &snapshot("preview", "dpl1", 1)).await;
    let refused = h.send(h.member(), "integration.web_deploy_rollback", json!({ "deliverable": deliverable, "revision": preview })).await.unwrap_err();
    assert!(refused.to_string().contains("Production"), "{refused}");

    let prod = h.commit(&deliverable, Some(&preview), &snapshot("production", "dpl1", 2)).await;
    let refused = h.send(h.member(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable, "revision": prod })).await.unwrap_err();
    assert!(refused.to_string().contains("Production already"), "{refused}");
    assert!(h.send(h.agent(), "integration.web_deploy_rollback", json!({ "deliverable": deliverable })).await.is_err(), "the owner's alone");

    let failed = h.send(h.member(), "integration.web_deploy_rollback", json!({ "deliverable": deliverable })).await.unwrap_err();
    assert!(matches!(failed, Rejected::Failed { .. }), "{failed:?}");
    let kept = h.hub.record.read(|store| Ok(store.all::<OutwardAction>()?.into_iter().filter(|a| a.kind == "deploy").collect::<Vec<_>>())).await.unwrap();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].status, OutwardActionStatus::Cancelled);
    assert!(kept[0].references.iter().any(|r| r == "dpl0"), "{:?}", kept[0].references);

    // P2-3: only the newest deploy rolls back.
    let newer = h.commit(&deliverable, Some(&prod), &snapshot("production", "dpl2", 3)).await;
    let stale = h.send(h.member(), "integration.web_deploy_rollback", json!({ "deliverable": deliverable, "revision": prod })).await.unwrap_err();
    assert!(stale.to_string().contains("no longer the newest"), "{stale}");

    // A member who is not the owner: refused.
    let other = Actor::Member { member: MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() };
    assert!(h.send(other, "integration.web_deploy_rollback", json!({ "deliverable": deliverable })).await.is_err(), "the owner's alone");

    // P2-4: a deploy that ran as a profile now gone fails closed, never on another account.
    let mut named = snapshot("production", "dpl3", 4);
    named["profile"] = json!("work");
    h.commit(&deliverable, Some(&newer), &named).await;
    let gone = h.send(h.member(), "integration.web_deploy_rollback", json!({ "deliverable": deliverable })).await.unwrap_err();
    assert!(gone.to_string().contains("profile `work`"), "{gone}");

    // A failed deploy never replaced the last: the command refuses it, whatever its card offered.
    let head = h.hub.record.read({ let id = deliverable.clone(); move |store| Ok(store.find::<pill_proto::Deliverable>(id.as_str())?.and_then(|d| d.head_revision)) }).await.unwrap().unwrap();
    let mut failed = snapshot("production", "dpl4", 5);
    failed["status"] = json!("failed");
    h.commit(&deliverable, Some(&head), &failed).await;
    let refused = h.send(h.member(), "integration.web_deploy_rollback", json!({ "deliverable": deliverable })).await.unwrap_err();
    assert!(refused.to_string().contains("only a ready Production deploy"), "{refused}");

    // Not a deliverable of a web deploy: refused by name.
    assert!(h.send(h.member(), "integration.web_deploy_rollback", json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).await.is_err());
}

/// P2-1: in a workspace of several members Production is the owner's alone.
/// The hub's ask is to him, so another member's yes is refused; and one the
/// hub raised to nobody in particular, answered yes by her, runs nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_owners_yes_puts_a_preview_on_production() {
    let bea = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    let h = start_hub_with("web-deploy-members", Some(&bea)).await;
    let deliverable = h.register().await;
    let preview = h.commit(&deliverable, None, &snapshot("preview", "dpl1", 1)).await;
    let her = Actor::Member { member: bea.clone() };
    assert!(h.send(her.clone(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable })).await.is_err(), "asked by the owner alone");

    let ask = raised(h.send(h.member(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable, "revision": preview })).await.expect("asked"));
    assert_eq!(ask.to.as_ref(), Some(&h.owner));
    let yes = |ask: &AskId| json!({ "ask": ask, "part": web_deploy::PROMOTE_PART, "value": { "kind": "yes" }, "through": "web" });
    let refused = h.send(her.clone(), "ask.answer", yes(&ask.id)).await.unwrap_err();
    assert!(refused.to_string().contains("another member"), "{refused}");
    assert_eq!(h.ask(&ask.id).await.state, pill_proto::AskState::Open);

    // The same ask to nobody in particular, as an older hub raised it.
    let mut part = serde_json::to_value(&ask.part(web_deploy::PROMOTE_PART).unwrap().spec).unwrap();
    part["id"] = json!(web_deploy::PROMOTE_PART);
    let raise = serde_json::from_value(json!({ "thread": h.thread, "title": web_deploy::PROMOTE_TITLE, "parts": [part], "blocking": false })).unwrap();
    let open = raised(h.hub.record.hub("an-older-ask", Command::AskRaise(raise)).await.expect("raised"));
    assert_eq!(open.to, None);
    h.send(her, "ask.answer", yes(&open.id)).await.expect("the record takes her yes");
    let approved = web_deploy::approved(&h.ask(&open.id).await).expect("a yes, whoever gave it");
    assert_eq!(approved.by, bea);
    let kept = h.settled(&approved.outward).await;
    assert_eq!(kept.status, OutwardActionStatus::Cancelled);
    assert!(kept.summary.contains("Only the workspace owner"), "refused for who said it, before anything is looked for to run it: {}", kept.summary);
}

/// A rollback a stopped hub left open is settled at the next start, never
/// run; a thread's own open record of a deploy is that thread's to settle.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rollback_a_restart_cut_short_is_settled_and_a_threads_own_record_is_left() {
    let h = start_hub("web-deploy-orphans").await;
    let deliverable = h.register().await;
    let record = |who: Actor, first: String| {
        let h = &h;
        async move {
            let made = h.send(who, "outward.record", json!({ "kind": "deploy", "counterparty": "Vercel", "summary": "Vercel Production rolling back to dpl0", "references": [first, "dpl1", "dpl0"], "status": "open" })).await.expect("recorded");
            let Output::OutwardAction { id, .. } = made.output else { panic!("{:?}", made.output) };
            id
        }
    };
    let cut = record(h.member(), deliverable.to_string()).await;
    let theirs = record(h.agent(), deliverable.to_string()).await;
    let other = record(h.member(), "INV-1".into()).await;
    web_deploy::sweep(&h.hub.way, T0).await;
    assert_eq!(h.outward(&cut).await.status, OutwardActionStatus::Open, "one of this start is running");
    web_deploy::sweep(&h.hub.way, T0 + 1).await;
    let swept = h.outward(&cut).await;
    assert_eq!((swept.status, swept.summary.as_str()), (OutwardActionStatus::Cancelled, "Hub restarted while rollback was in flight; check the provider"));
    assert_eq!(h.outward(&theirs).await.status, OutwardActionStatus::Open);
    assert_eq!(h.outward(&other).await.status, OutwardActionStatus::Open);
}

/// What a Vercel preview deploy prints, as `integration_exec` hands it on.
async fn ran_a_preview(h: &Hubbed) -> serde_json::Map<String, Value> {
    let argv = ["deploy".to_owned()];
    let out = IntegrationRunOutput { exit_code: Some(0), stdout: "https://pill-site-d1.vercel.app\n".into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: "Inspect: https://vercel.com/pill-tech/pill-site/D1 [2s]\nPreview: https://pill-site-d1.vercel.app [40s]\n".into(), truncated: false, duration_ms: 12, live_view_url: None };
    web_deploy::after_exec(&h.hub.way, &h.thread, None, "vercel", &argv, &out).await
}

async fn releases(h: &Hubbed) -> usize {
    h.hub.record.read(|store| Ok(store.all::<pill_proto::Deliverable>()?.len())).await.unwrap()
}

/// #55660 P2: a hub as it ships (`web_deploy_release` hidden) keeps no
/// deploy a thread runs and says nothing of one in the run's answer; the
/// same run on a hub told to offer it is kept, so the gate is what differs.
/// `-web_deploy_release` after `all` is dark too: the list the welcome says
/// is the one asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dark_hub_keeps_no_deploy() {
    for (name, told) in [("web-deploy-dark-run", None), ("web-deploy-dark-named", Some("all,-web_deploy_release"))] {
        let dark = start_hub_told(name, None, told).await;
        let extra = ran_a_preview(&dark).await;
        assert!(extra.is_empty(), "no deliverable_id, revision_id, can_promote or warning: {extra:?}");
        assert_eq!(releases(&dark).await, 0);
    }
    let lit = start_hub("web-deploy-lit-run").await;
    let extra = ran_a_preview(&lit).await;
    assert!(extra.contains_key("deliverable_id") && extra.contains_key("revision_id"), "{extra:?}");
    assert_eq!(extra["web_deploy"]["can_promote"], true, "{extra:?}");
    assert_eq!(releases(&lit).await, 1);
}

/// #55660 P2: on a dark hub both commands are refused before anything is
/// read or raised, even for a release kept while the hub offered them; and
/// the owner's yes to a promotion ask raised back then runs nothing, its
/// outward action settled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dark_hub_refuses_promotion_and_rollback() {
    let h = start_hub_told("web-deploy-dark-commands", None, None).await;
    let deliverable = h.register().await;
    let preview = h.commit(&deliverable, None, &snapshot("preview", "dpl1", 1)).await;
    let refused = h.send(h.member(), "integration.web_deploy_promote_ask", json!({ "deliverable": deliverable })).await.unwrap_err();
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains(web_deploy::NOT_OFFERED), "{refused:?}");
    let prod = h.commit(&deliverable, Some(&preview), &snapshot("production", "dpl2", 2)).await;
    let refused = h.send(h.member(), "integration.web_deploy_rollback", json!({ "deliverable": deliverable, "revision": prod })).await.unwrap_err();
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains(web_deploy::NOT_OFFERED), "{refused:?}");
    let (asks, actions) = h.hub.record.read(|store| Ok((store.all::<Ask>()?.len(), store.all::<OutwardAction>()?.len()))).await.unwrap();
    assert_eq!((asks, actions), (0, 0), "nothing raised, nothing recorded");

    // The hub's own ask, left open from when it offered web deploys.
    let part = json!({
        "id": web_deploy::PROMOTE_PART, "kind": "preflight_approval", "category": "deploy", "action": "Promote pill-site to Production", "target": "Vercel pill-site", "undo": "Roll back to the previous Prod deploy", "outward_kind": "deploy",
        "deliverables": [{ "deliverable": deliverable, "revision": preview, "media_type": MEDIA }],
    });
    let raise = serde_json::from_value(json!({ "thread": h.thread, "title": web_deploy::PROMOTE_TITLE, "parts": [part], "blocking": false, "to": h.owner })).unwrap();
    let ask = raised(h.hub.record.hub("an-ask-from-before", Command::AskRaise(raise)).await.expect("raised"));
    h.send(h.member(), "ask.answer", json!({ "ask": ask.id, "part": web_deploy::PROMOTE_PART, "value": { "kind": "yes" }, "through": "web" })).await.expect("the record takes the yes");
    let approved = web_deploy::approved(&h.ask(&ask.id).await).expect("a yes to the hub's own ask");
    let kept = h.settled(&approved.outward).await;
    assert_eq!(kept.status, OutwardActionStatus::Cancelled);
    assert!(kept.summary.contains(web_deploy::NOT_OFFERED), "refused for the gate, before anything is looked for to run it: {}", kept.summary);
}
