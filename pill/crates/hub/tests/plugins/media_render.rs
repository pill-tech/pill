//! Metered media and 3D renders (NI-W7): estimated before they run, kept
//! waiting for the owner's Approve over the threshold, told by the agent
//! without holding its turn, canceled for good, and their output
//! registered as a Deliverable or as a working asset beside its parent,
//! left off the Deliverables rail until promoted.
//!
//! Run with `cargo test -p pill-hub --test plugins media_render::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::{
    IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunOutput, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_SANDBOX_FEATURE,
};
use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile};
use pill_proto::{Actor, Applied, Deliverable, DeliverableId, DeliverableRole, IdGen, MemberId, Output, Thread, ThreadId};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Actor,
    studio: String,
    writer: ThreadId,
    reader: ThreadId,
    other: ThreadId,
    sent: u64,
    clock: Arc<ManualClock>,
}

impl World {
    async fn send(&mut self, actor: &Actor, name: &str, args: Value) -> Result<Applied, pill_proto::Rejected> {
        self.sent += 1;
        Box::pin(self.hub.way.send(actor.clone(), Some(format!("niw7-{}", self.sent)), name, args, Vec::new())).await
    }

    async fn done(&mut self, actor: &Actor, name: &str, args: Value) -> Applied {
        let who = actor.clone();
        self.send(&who, name, args.clone()).await.unwrap_or_else(|why| panic!("`{name}` {args} was refused: {why:?}"))
    }

    async fn created(&mut self, name: &str, args: Value) -> String {
        let member = self.member.clone();
        match self.done(&member, name, args).await.output {
            Output::Created { row } => row.id,
            other => panic!("`{name}` made no row: {other:?}"),
        }
    }

    async fn call(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, String> {
        self.sent += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("call-{}", self.sent), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => Err(why),
        }
    }

    async fn deliverable(&self, id: &DeliverableId) -> Deliverable {
        let id = id.clone();
        self.hub.record.read(move |store| store.find::<Deliverable>(id.as_str())).await.unwrap().expect("the deliverable")
    }

    /// The deliverable's head streamed to the member's app, whole: the file
    /// the hub kept for it (of a world that hears clients, [`heard`]).
    async fn streamed(&self, id: &DeliverableId) -> Vec<u8> {
        let mut app = Client::connect(&self.hub.config.socket, json!({ "kind": "member", "member": self.member_id(), "key": self.hub.keys.local_key() }));
        let ticket = app.get("read", json!({ "name": "files.stream_ticket", "args": { "target": { "kind": "deliverable_revision", "deliverable": id } } }));
        let mut stream = tokio::net::TcpStream::connect(self.hub.clients.as_ref().unwrap().address()).await.unwrap();
        stream.write_all(format!("GET {} HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n", ticket["url_path"].as_str().unwrap()).as_bytes()).await.unwrap();
        let mut all = Vec::new();
        tokio::time::timeout(Duration::from_secs(60), stream.read_to_end(&mut all)).await.expect("streamed in time").unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a head");
        let head = String::from_utf8_lossy(&all[..end]).into_owned();
        assert_eq!(head.split(' ').nth(1), Some("200"), "{head}");
        all.split_off(end + 4)
    }

    fn member_id(&self) -> MemberId {
        match &self.member {
            Actor::Member { member } => member.clone(),
            other => panic!("{other:?}"),
        }
    }

    async fn listed(&self, actor: &Actor, args: Value) -> Vec<String> {
        let actor = actor.clone();
        let read = self.hub.record.read(move |store| Ok(store.deliverables_read(&actor, "deliverables.list", args).unwrap())).await.unwrap();
        read["deliverables"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap().to_owned()).collect()
    }

    async fn queued(&self, thread: &ThreadId) -> Vec<String> {
        let id = thread.clone();
        let row = self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread");
        row.queued.into_iter().map(|message| message.text).collect()
    }

    async fn told(&self, thread: &ThreadId, marker: &str) -> Vec<String> {
        for _ in 0..200 {
            let found: Vec<String> = self.queued(thread).await.into_iter().filter(|text| text.contains(marker)).collect();
            if !found.is_empty() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no message for {thread} holds {marker:?}: {:?}", self.queued(thread).await);
    }

    async fn film(&mut self) -> DeliverableId {
        let member = self.member.clone();
        let studio = self.studio.clone();
        let stores = pill_hub::attachments::Stores::under(&self.hub.config.data);
        let film = pill_hub::attachments::keep_upload(&stores, b"a film's bytes", Some("Launch film.mp4"), Some("video/mp4"), 1_900_000_000_000).unwrap().id;
        let args = json!({ "project": studio, "name": "Launch film.mp4", "media_type": "video/mp4", "source": { "kind": "artifact", "attachment": film } });
        match self.done(&member, "deliverable.register", args).await.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("{other:?}"),
        }
    }
}

/// A hub told nothing, which offers renders as every one does.
async fn world(name: &str) -> World {
    world_as(name, |_| {}).await
}

/// A hub that hears clients, so what it kept can be streamed back.
async fn heard(name: &str) -> World {
    world_as(name, |config| config.clients = Some("127.0.0.1:0".into())).await
}

/// A hub told what `told` says over the defaults, which are a Stable hub's.
async fn world_as(name: &str, told: impl FnOnce(&mut Config)) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    told(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let mut w = World { _scratch: scratch, hub, member: member.clone(), studio: String::new(), writer: IdGen::new().id(2), reader: IdGen::new().id(3), other: IdGen::new().id(4), sent: 0, clock };
    w.done(&member, "harness.add", json!({ "name": "a-harness", "version": "1" })).await;
    w.studio = w.created("project.create", json!({ "name": "Studio" })).await;
    let elsewhere = w.created("project.create", json!({ "name": "Elsewhere" })).await;
    let studio = w.studio.clone();
    w.writer = ThreadId::parse(&w.created("thread.create", json!({ "project": studio, "title": "Cut the film" })).await).unwrap();
    w.other = ThreadId::parse(&w.created("thread.create", json!({ "project": elsewhere, "title": "Other work" })).await).unwrap();
    let reader_role = w.created("role.create", json!({ "scope": { "kind": "project", "project": studio }, "name": "Reader", "reads_only": true, "harness": "a-harness" })).await;
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Review the film", "project": studio, "role": reader_role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let made = w.hub.record.apply(pill_proto::Envelope::new("niw7-reader", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    w.reader = match made.output {
        Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    w
}

fn render_of(answer: &Value) -> (String, String) {
    (answer["render"]["id"].as_str().unwrap().to_owned(), answer["render"]["state"].as_str().unwrap().to_owned())
}

/// Over the threshold a render waits for the owner's Approve and nothing
/// runs; approved, its thread is woken; told as it goes; succeeded, its
/// stem is registered as a working asset of its parent, off the default
/// list until promoted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_preflight_approve_progress_and_working_asset_promote() {
    let mut w = world("niw7-flow").await;
    let writer = w.writer.clone();
    let film = w.film().await;

    let estimate = w.call(&writer, "media_render_estimate", json!({ "provider": "runway", "operation": "image_to_video", "model": "gen4_turbo", "duration_s": 10, "batch_count": 3 })).await.unwrap();
    assert_eq!(estimate["estimate"]["requires_confirmation"], true, "{estimate}");
    assert_eq!(estimate["estimate"]["credits_est"], 150.0);

    // Pre-flight: kept waiting, nothing to drive yet.
    let started = w
        .call(&writer, "media_render_start", json!({ "provider": "elevenlabs", "operation": "sound_effects", "duration_s": 4, "batch_count": 3, "label": "Whoosh stems", "parent_deliverable": film, "deliverable_name": "Whoosh.wav", "media_type": "audio/wav" }))
        .await
        .unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "awaiting_approval", "{started}");
    assert_eq!(started["render"]["output_role"], "working_asset", "a parent makes it a working asset by default");
    assert!(started["render"].get("progress").is_none());
    let early = w.call(&writer, "media_render_update", json!({ "render": id, "state": "running" })).await.unwrap_err();
    assert!(early.contains("Approve"), "{early}");

    // A thread is never its own approver over the line.
    let as_thread = Actor::Thread { thread: writer.clone() };
    let refused = w.send(&as_thread, "media_render.approve", json!({ "render": id })).await.unwrap_err();
    assert!(matches!(refused, pill_proto::Rejected::NotAllowed { .. }), "{refused:?}");

    let member = w.member.clone();
    let approved = w.done(&member, "media_render.approve", json!({ "render": id })).await;
    let Output::MediaRender { render } = approved.output else { panic!("{:?}", approved.output) };
    assert_eq!(render.state, pill_proto::MediaRenderState::Queued);
    w.told(&writer, "[Render approved]").await;

    // Told as it goes, then succeeded with its output.
    let running = w.call(&writer, "media_render_update", json!({ "render": id, "progress": { "stage": "rendering", "frame_current": 1, "frame_total": 3, "elapsed_ms": 4000, "eta_s": 8 } })).await.unwrap();
    assert_eq!(render_of(&running).1, "running");
    assert_eq!(running["render"]["progress"]["percent"], 33);
    let bytes = base64::engine::general_purpose::STANDARD.encode(b"RIFF....WAVEfmt ");
    let done = w.call(&writer, "media_render_update", json!({ "render": id, "state": "succeeded", "actual_credits": 480, "output_bytes_base64": bytes })).await.unwrap();
    assert_eq!(render_of(&done).1, "succeeded", "{done}");
    let stem: DeliverableId = serde_json::from_value(done["render"]["deliverable_id"].clone()).unwrap_or_else(|_| panic!("registered: {done}"));
    let row = w.deliverable(&stem).await;
    assert_eq!((row.role, row.parent_deliverable.as_ref(), row.render_job_id.as_deref(), row.name.as_str()), (DeliverableRole::WorkingAsset, Some(&film), Some(id.as_str()), "Whoosh.wav"));
    assert!(row.head_revision.is_some(), "its bytes are its first revision");

    // Off the rail by default; there with its parent.
    let as_writer = Actor::Thread { thread: writer.clone() };
    assert_eq!(w.listed(&as_writer, json!({})).await, [film.to_string()]);
    assert_eq!(w.listed(&as_writer, json!({ "parent_deliverable": film })).await, [stem.to_string()]);

    // Terminal: never moves again.
    let late = w.call(&writer, "media_render_update", json!({ "render": id, "state": "failed" })).await.unwrap_err();
    assert!(late.contains("succeeded"), "{late}");

    // Promoted in one call: on the rail now.
    w.call(&writer, "deliverable_promote", json!({ "deliverable": stem })).await.unwrap();
    let listed = w.listed(&as_writer, json!({})).await;
    assert!(listed.contains(&stem.to_string()) && listed.len() == 2, "{listed:?}");
    // And the render reads as having made a Deliverable now: its card stops
    // offering Promote, on the thread's read and the owner's alike.
    let read = w.call(&writer, "media_render_status", json!({ "render": id })).await.unwrap();
    assert_eq!(read["render"]["output_role"], "final_deliverable", "{read}");
    let applied = render_read(&w, &id).await;
    assert_eq!(applied["output_role"], "final_deliverable", "{applied}");
    // The owner approved it.
    assert_eq!(applied["approved_by"], "member", "{applied}");
}

/// The member's app's read of one render (`media_renders.get`).
async fn render_read(w: &World, id: &str) -> Value {
    let read = pill_hub::integrations::media_render::read(&w.hub.way, &w.member, "media_renders.get", json!({ "render": id })).await.unwrap();
    read["render"].clone()
}

type Fake = pill_hub::integrations::media_render::ExecFn;

/// A runner in place of the integration's machine: says the program runs
/// where the thread does (`proxied`), then answers `run`'s answer.
fn fake(proxied: bool, runs: Arc<std::sync::atomic::AtomicUsize>, answer: impl Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>> + Send + Sync + 'static) -> Fake {
    Arc::new(move |_thread, _args, plan_only| {
        if plan_only {
            return Box::pin(async move { Ok(json!({ "proxied": proxied })) });
        }
        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        answer()
    })
}

async fn state_within(w: &mut World, thread: &ThreadId, id: &str, want: &str) -> Value {
    for _ in 0..200 {
        let read = w.call(thread, "media_render_status", json!({ "render": id })).await.unwrap();
        if read["render"]["state"] == want {
            return read["render"].clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{id} never became {want}");
}

/// A CLI render: waits for the owner's Approve, runs in the background on
/// the hub's watch once approved (its thread told both times), and ends
/// succeeded; one that names no output file says so on its card.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_cli_runs_once_approved_and_ends_succeeded() {
    let mut w = world("niw7-cli").await;
    let writer = w.writer.clone();
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    pill_hub::integrations::media_render::set_exec_for_tests(&w.hub.way, fake(false, runs.clone(), || Box::pin(async { Ok(json!({ "exit_code": 0, "stdout": "", "stderr": "", "duration_ms": 40 })) })));
    let started = w.call(&writer, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 24, "label": "Pier lookdev stills", "command": ["--session", "s1", "render.frame"] })).await.unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "awaiting_approval");
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing runs before the Approve");
    let member = w.member.clone();
    w.done(&member, "media_render.approve", json!({ "render": id })).await;
    w.told(&writer, "[Render approved]").await;
    let done = state_within(&mut w, &writer, &id, "succeeded").await;
    assert_eq!(done["error"], "Output not registered · no output file named", "{done}");
    assert_eq!(done["progress"]["percent"], 100);
    assert_eq!(done["approved_by"], "member");
    w.told(&writer, "[Render succeeded]").await;
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1, "run once");
}

/// Ended by its node's timeout: `timed_out`, never run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_cli_timeout_is_timed_out_and_never_retried() {
    let mut w = world("niw7-timeout").await;
    let writer = w.writer.clone();
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    // As the node says it: the run ended once its time ran out, refused in
    // its own words.
    pill_hub::integrations::media_render::set_exec_for_tests(
        &w.hub.way,
        fake(false, runs.clone(), || {
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(1_050)).await;
                Err("ba timed out after 1s".to_owned())
            })
        }),
    );
    let started = w.call(&writer, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 1, "label": "Hero still", "command": ["render.frame"], "timeout_s": 1 })).await.unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "running");
    let done = state_within(&mut w, &writer, &id, "timed_out").await;
    assert_eq!(done["error"], "Timed out · not retried");
    w.told(&writer, "[Render timed_out]").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1, "never retried");
    // A program that fails says its last line, never a path or an id.
    let fails = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    pill_hub::integrations::media_render::set_exec_for_tests(&w.hub.way, fake(false, fails, || Box::pin(async { Ok(json!({ "exit_code": 2, "stdout": "", "stderr": "warming up\nscene not found\n", "duration_ms": 50 })) })));
    let started = w.call(&writer, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 1, "label": "Broken still", "command": ["render.frame"] })).await.unwrap();
    let failed = state_within(&mut w, &writer, &render_of(&started).0, "failed").await;
    assert_eq!(failed["error"], "Exit 2 · scene not found");
}

/// Refused as its vault locked once it had started: its card and its thread
/// are told where a vault is unlocked only on a hub that unlocks it there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_cli_refused_by_a_locked_vault_names_no_unlock_there_is_not() {
    for (name, features, unlocks) in [("niw7-locked", None, true), ("niw7-locked-no-lease", Some("all,-vault_lease"), false)] {
        let mut w = world_as(name, |config| config.features_override = features.map(str::to_owned)).await;
        let writer = w.writer.clone();
        pill_hub::integrations::media_render::set_exec_for_tests(
            &w.hub.way,
            fake(false, Arc::default(), || Box::pin(async { Err("blender: its vault is locked; the owner unlocks it in Inbox".to_owned()) })),
        );
        let started = w.call(&writer, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 1, "label": "Locked still", "command": ["render.frame"] })).await.unwrap();
        let failed = state_within(&mut w, &writer, &render_of(&started).0, "failed").await;
        let told = w.told(&writer, "[Render failed]").await.remove(0);
        for said in [failed["error"].as_str().unwrap(), told.as_str()] {
            assert!(said.contains("its vault is locked"), "{name}: {said}");
            assert_eq!(said.contains("unlocks it in Inbox"), unlocks, "{name}: {said}");
        }
    }
}

/// Canceled while its program runs: `canceled` for good (a late end is
/// never kept), and its card says the program was not stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_cli_cancel_mid_run_is_final_and_honest() {
    let mut w = world("niw7-cancel-run").await;
    let writer = w.writer.clone();
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    pill_hub::integrations::media_render::set_exec_for_tests(
        &w.hub.way,
        fake(false, runs.clone(), || {
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(1_500)).await;
                Ok(json!({ "exit_code": 0, "stdout": "", "stderr": "", "duration_ms": 1_500 }))
            })
        }),
    );
    let started = w.call(&writer, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 1, "label": "Slow still", "command": ["render.frame"] })).await.unwrap();
    let (id, _) = render_of(&started);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let canceled = w.call(&writer, "media_render_cancel", json!({ "render": id })).await.unwrap();
    assert_eq!(canceled["render"]["state"], "canceled");
    assert_eq!(canceled["render"]["error"], "Tracking stopped · provider run may finish");
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    let after = w.call(&writer, "media_render_status", json!({ "render": id })).await.unwrap();
    assert_eq!(after["render"]["state"], "canceled", "a late end is never kept: {after}");
    assert!(after["render"].get("deliverable_id").is_none());
}

/// A CLI render whose output file would be read where the thread runs, but
/// whose program runs on another machine, is refused before it runs: no
/// spend.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_cli_output_on_another_machine_is_refused_before_it_runs() {
    let mut w = world("niw7-elsewhere").await;
    let writer = w.writer.clone();
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    pill_hub::integrations::media_render::set_exec_for_tests(&w.hub.way, fake(true, runs.clone(), || Box::pin(async { Ok(json!({ "exit_code": 0, "duration_ms": 1 })) })));
    let refused = w.call(&writer, "media_render_start", json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Poster", "command": ["run", "black-forest-labs/flux-schnell"], "output_file_path": "/w/out/poster.png" })).await.unwrap_err();
    assert!(refused.contains("another machine") && refused.contains("nothing ran"), "{refused}");
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0);
    let all = w.call(&writer, "media_render_status", json!({})).await.unwrap();
    assert_eq!(all["count"], 0, "nothing kept: {all}");
    // A typo'd field is refused, never dropped.
    let typo = w.call(&writer, "media_render_start", json!({ "provider": "runway", "operation": "image_to_video", "label": "Teaser", "aproved": true })).await.unwrap_err();
    assert!(typo.contains("aproved"), "{typo}");
    // Over the threshold and approved by the thread itself: said so.
    let agent = w.call(&writer, "media_render_start", json!({ "provider": "runway", "operation": "image_to_video", "model": "gen4_turbo", "duration_s": 10, "batch_count": 3, "label": "Teaser", "approved": true })).await.unwrap();
    assert_eq!((agent["render"]["state"].as_str(), agent["render"]["approved_by"].as_str()), (Some("queued"), Some("agent")), "{agent}");
}

/// `approved: true` passes on the owner's yes only in a thread the owner
/// started: in one the hub, another thread or an import did, a render over
/// the threshold waits for the Approve on its card, nothing run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_approved_counts_only_in_a_thread_the_owner_started() {
    let mut w = world("niw7-origins").await;
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    pill_hub::integrations::media_render::set_exec_for_tests(&w.hub.way, fake(false, runs.clone(), || Box::pin(async { Ok(json!({ "exit_code": 0, "duration_ms": 1 })) })));
    let member = w.member.clone();
    let over = json!({ "provider": "runway", "operation": "image_to_video", "model": "gen4_turbo", "duration_s": 10, "batch_count": 3, "label": "Teaser", "approved": true });
    let command = json!({ "provider": "replicate", "operation": "predict", "batch_count": 3, "label": "Stills", "command": ["run", "a/b"], "approved": true });
    let origins = [pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None }, pill_proto::ThreadOrigin::Thread { thread: w.writer.clone() }, pill_proto::ThreadOrigin::Import { from: "elsewhere".into() }];
    for (n, origin) in origins.into_iter().enumerate() {
        let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Cut clips", "project": w.studio, "harness": "a-harness" })).unwrap();
        create.origin = Some(origin.clone());
        let made = w.hub.record.apply(pill_proto::Envelope::new(format!("niw7-origin-{n}"), Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
        let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let thread = ThreadId::parse(&row.id).unwrap();
        for start in [&over, &command] {
            let started = w.call(&thread, "media_render_start", start.clone()).await.unwrap();
            let (id, state) = render_of(&started);
            assert_eq!((state.as_str(), &started["render"]["approved_by"]), ("awaiting_approval", &Value::Null), "{origin:?}: {started}");
            assert!(started["next"].as_str().unwrap().contains("only in a thread the owner started"), "{started}");
            if start == &over {
                w.done(&member, "media_render.approve", json!({ "render": id })).await;
                let read = render_read(&w, &id).await;
                assert_eq!((read["state"].as_str(), read["approved_by"].as_str()), (Some("queued"), Some("member")), "{origin:?}");
            }
        }
        // Under the threshold there is no yes to pass on.
        let under = w.call(&thread, "media_render_start", json!({ "provider": "runway", "operation": "image_to_video", "duration_s": 5, "label": "Pier", "approved": true })).await.unwrap();
        assert_eq!((render_of(&under).1.as_str(), &under["render"]["approved_by"]), ("queued", &Value::Null), "{origin:?}");
    }
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0, "no command ran");
}

/// What no price is known for waits for the owner's Approve; its provider's
/// own quote alone prices it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_with_no_known_price_waits_and_a_quote_alone_prices_it() {
    let mut w = world("niw7-unlisted").await;
    let writer = w.writer.clone();
    for (provider, operation) in [("elevenlabs", "creative_execute_sandbox"), ("elevenlabs", "creative_run_app"), ("runway", "create_ad"), ("runway", "analyze_image")] {
        // A character is no price for any of them.
        let bare = w.call(&writer, "media_render_estimate", json!({ "provider": provider, "operation": operation, "character_count": 1 })).await.unwrap();
        assert_eq!((&bare["estimate"]["confirmation_reasons"], &bare["estimate"]["credits_est"]), (&json!(["unlisted_rate"]), &Value::Null), "{operation}: {bare}");
        let started = w.call(&writer, "media_render_start", json!({ "provider": provider, "operation": operation, "label": "Unpriced" })).await.unwrap();
        assert_eq!(render_of(&started).1, "awaiting_approval", "{operation}: {started}");
        let quoted = w.call(&writer, "media_render_start", json!({ "provider": provider, "operation": operation, "label": "Quoted", "live_quote": { "credits": 20 } })).await.unwrap();
        assert_eq!((render_of(&quoted).1.as_str(), quoted["render"]["cost_estimate"]["quote_source"].as_str()), ("queued", Some("provider_live")), "{operation}: {quoted}");
    }
    let none = w.call(&writer, "media_render_estimate", json!({ "provider": "elevenlabs", "operation": "run_app" })).await.unwrap_err();
    assert!(none.contains("live_quote"), "{none}");
}

/// Runway and ElevenLabs are hosted: a `command` is refused with the way to
/// their MCP tools, nothing run or kept; without one the thread drives the
/// task itself and reports it to its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_hosted_providers_take_no_command_and_are_driven_by_their_thread() {
    let mut w = world("niw7-hosted").await;
    let writer = w.writer.clone();
    let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    pill_hub::integrations::media_render::set_exec_for_tests(&w.hub.way, fake(false, runs.clone(), || Box::pin(async { Ok(json!({ "exit_code": 0, "duration_ms": 1 })) })));
    for (name, start) in [
        ("ElevenLabs", json!({ "provider": "elevenlabs", "operation": "sound_effects", "duration_s": 1, "label": "Whoosh", "deliverable_name": "Whoosh.wav", "media_type": "audio/wav" })),
        ("Runway", json!({ "provider": "runway", "operation": "image_to_video", "model": "gen4_turbo", "duration_s": 5, "label": "Teaser", "deliverable_name": "Teaser.mp4", "media_type": "video/mp4" })),
    ] {
        let before = w.call(&writer, "media_render_status", json!({})).await.unwrap()["count"].clone();
        let mut with_command = start.clone();
        with_command["command"] = json!(["say", "hello"]);
        let refused = w.call(&writer, "media_render_start", with_command).await.unwrap_err();
        assert!(refused.contains(&format!("{name} renders run through its MCP tools")) && refused.contains("media_render_update"), "{name}: {refused}");
        assert_eq!(w.call(&writer, "media_render_status", json!({})).await.unwrap()["count"], before, "{name}: nothing kept");

        let started = w.call(&writer, "media_render_start", start).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        let (id, state) = render_of(&started);
        assert_eq!(state, "queued", "{name}: {started}");
        let running = w.call(&writer, "media_render_update", json!({ "render": id, "state": "running", "progress": { "stage": "rendering", "percent": 50 } })).await.unwrap();
        assert_eq!(render_of(&running).1, "running", "{name}");
        let bytes = base64::engine::general_purpose::STANDARD.encode(b"RIFF....WAVEfmt ");
        let done = w.call(&writer, "media_render_update", json!({ "render": id, "state": "succeeded", "actual_credits": 40, "output_bytes_base64": bytes })).await.unwrap();
        assert_eq!((render_of(&done).1.as_str(), done["render"]["actual_credits"].as_f64()), ("succeeded", Some(40.0)), "{name}: {done}");
        assert!(done["render"]["deliverable_id"].is_string(), "{name}: its output is registered: {done}");
    }
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0, "no program is ever run for them");
}

/// Render sight holds the record's walls: a thread that straddles a sealed
/// compartment sees no render of an open thread's, nor is its own seen;
/// another thread of the project sees a render but never cancels it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_sight_holds_sealed_walls_and_only_its_starter_cancels() {
    let mut w = world("niw7-walls").await;
    let (writer, studio) = (w.writer.clone(), w.studio.clone());
    let member = w.member.clone();
    let vault = w.created("project.create", json!({ "name": "Vault" })).await;
    let sealed = w.created("compartment.create", json!({ "name": "V", "sealed": true })).await;
    w.done(&member, "project.set_compartment", json!({ "project": vault, "compartment": sealed })).await;
    // A straddler: a helper left in the studio under a root moved into the vault.
    let root = ThreadId::parse(&w.created("thread.create", json!({ "project": studio, "title": "Planned" })).await).unwrap();
    let as_root = Actor::Thread { thread: root.clone() };
    let helper = match w.done(&as_root, "thread.create", json!({ "project": studio, "title": "Helper", "parent": { "thread": root, "as": "helper" } })).await.output {
        Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    w.done(&member, "thread.move", json!({ "thread": root, "project": vault })).await;
    let second = ThreadId::parse(&w.created("thread.create", json!({ "project": studio, "title": "Second" })).await).unwrap();

    let started = w.call(&writer, "media_render_start", json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Poster" })).await.unwrap();
    let (id, _) = render_of(&started);
    // The straddler: as if it were not there, read or cancel.
    for tool in ["media_render_status", "media_render_cancel"] {
        let unseen = w.call(&helper, tool, json!({ "render": id })).await.unwrap_err();
        assert!(unseen.contains("no render"), "{tool}: {unseen}");
    }
    let listed = w.call(&helper, "media_render_status", json!({})).await.unwrap();
    assert_eq!(listed["count"], 0, "{listed}");
    // Its own render is its own; the open writer never sees it.
    let own = w.call(&helper, "media_render_start", json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Vault poster" })).await.unwrap();
    let (own_id, _) = render_of(&own);
    assert!(w.call(&helper, "media_render_status", json!({ "render": own_id })).await.is_ok());
    let hidden = w.call(&writer, "media_render_status", json!({ "render": own_id })).await.unwrap_err();
    assert!(hidden.contains("no render"), "{hidden}");
    // Another open thread of the project sees the writer's render, but only
    // its starter (or the owner) cancels it.
    assert!(w.call(&second, "media_render_status", json!({ "render": id })).await.is_ok());
    let refused = w.call(&second, "media_render_cancel", json!({ "render": id })).await.unwrap_err();
    assert!(refused.contains("thread that started it"), "{refused}");
    let still = w.call(&writer, "media_render_status", json!({ "render": id })).await.unwrap();
    assert_eq!(still["render"]["state"], "queued");
}

/// A canceled render never registers its output late, a thread that only
/// reads starts none, and another project's thread never sees one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_cancel_is_final_and_sight_is_held() {
    let mut w = world("niw7-cancel").await;
    let (writer, reader, other) = (w.writer.clone(), w.reader.clone(), w.other.clone());

    let started = w.call(&writer, "media_render_start", json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Poster frame" })).await.unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "queued", "under the threshold it is answered at once: {started}");
    assert_eq!(started["render"]["output_role"], "final_deliverable");

    // Another project's thread: as if it were not there.
    let unseen = w.call(&other, "media_render_status", json!({ "render": id })).await.unwrap_err();
    assert!(unseen.contains("no render"), "{unseen}");
    let not_cancelled = w.call(&other, "media_render_cancel", json!({ "render": id })).await.unwrap_err();
    assert!(not_cancelled.contains("no render"), "{not_cancelled}");
    // A thread that only reads: reads, never starts.
    let refused = w.call(&reader, "media_render_start", json!({ "provider": "blender", "operation": "render", "label": "x" })).await.unwrap_err();
    assert!(refused.contains("read_only"), "{refused}");
    let seen = w.call(&reader, "media_render_status", json!({ "render": id })).await.unwrap();
    assert_eq!(render_of(&seen).0, id, "its project's renders are read");

    // Canceled by the owner from its card: the thread is told, and a late
    // success registers nothing.
    let member = w.member.clone();
    w.done(&member, "media_render.cancel", json!({ "render": id })).await;
    w.told(&writer, "[Render canceled]").await;
    let bytes = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG....");
    let late = w.call(&writer, "media_render_update", json!({ "render": id, "state": "succeeded", "output_bytes_base64": bytes, "output_name": "Poster.png", "media_type": "image/png" })).await.unwrap_err();
    assert!(late.contains("canceled"), "{late}");
    let status = w.call(&writer, "media_render_status", json!({ "render": id })).await.unwrap();
    assert!(status["render"].get("deliverable_id").is_none(), "{status}");
    let as_writer = Actor::Thread { thread: writer.clone() };
    assert!(w.listed(&as_writer, json!({ "include_working_assets": true })).await.is_empty());

    // The thread's list, and the active ones alone.
    let again = w.call(&writer, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 48, "label": "Turntable" })).await.unwrap();
    assert_eq!(render_of(&again).1, "awaiting_approval", "48 frames wait for a yes");
    let active = w.call(&writer, "media_render_status", json!({ "active_only": true })).await.unwrap();
    assert_eq!(active["count"], 1, "{active}");
    let all = w.call(&writer, "media_render_status", json!({})).await.unwrap();
    assert_eq!(all["count"], 2, "{all}");
}

/// The member's own upsert seeds a render whole (a demo, a test); a thread
/// never may.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_upsert_is_the_members_alone() {
    let mut w = world("niw7-upsert").await;
    let (writer, studio) = (w.writer.clone(), w.studio.clone());
    let job = json!({
        "id": "rnd_01JD0000000000000000000001", "project": studio, "thread": writer, "provider": "blender", "operation": "render", "label": "Hero turntable",
        "state": "running", "output_role": "working_asset", "created_at": 1, "updated_at": 2,
        "progress": { "stage": "rendering", "frame_current": 16, "frame_total": 24, "elapsed_ms": 72000, "eta_s": 40 }
    });
    let as_thread = Actor::Thread { thread: writer.clone() };
    assert!(w.send(&as_thread, "media_render.upsert", json!({ "job": job.clone() })).await.is_err());
    let member = w.member.clone();
    w.done(&member, "media_render.upsert", json!({ "job": job })).await;
    let seen = w.call(&writer, "media_render_status", json!({ "render": "rnd_01JD0000000000000000000001" })).await.unwrap();
    assert_eq!(seen["render"]["progress"]["percent"], 66, "{seen}");
    let bad = w.send(&member, "media_render.upsert", json!({ "job": { "id": "del_nope" } })).await;
    assert!(bad.is_err());
}

/// Every render tool with arguments it takes, and a working asset committed
/// or registered: all refused on a hub that does not offer renders, each
/// saying what to use instead and never a switch of the hub's.
async fn refused_whole(w: &mut World, what: &str) {
    let writer = w.writer.clone();
    for (tool, args) in [
        ("media_render_estimate", json!({ "provider": "runway", "operation": "image_to_video", "duration_s": 5 })),
        ("media_render_start", json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Poster" })),
        ("media_render_update", json!({ "render": "rnd_01JD0000000000000000000001", "state": "running" })),
        ("media_render_status", json!({})),
        ("media_render_cancel", json!({ "render": "rnd_01JD0000000000000000000001" })),
    ] {
        assert!(pill_hub::integrations::media_render::TOOLS.contains(&tool));
        let refused = w.call(&writer, tool, args).await.unwrap_err();
        assert_eq!(refused, pill_hub::integrations::media_render::NOT_OFFERED, "{what}: {tool}");
        assert!(refused.contains("integration_exec") && refused.contains("MCP tools") && !refused.contains("PILL_HUB_FEATURES"), "{what}: {tool}: {refused}");
    }
    // A thread that only reads is told the same, never sent to the render
    // tools that read, which are not offered either.
    let reader = w.reader.clone();
    for tool in pill_hub::integrations::media_render::TOOLS {
        let refused = w.call(&reader, tool, json!({ "render": "rnd_01JD0000000000000000000001" })).await.unwrap_err();
        assert_eq!(refused, pill_hub::integrations::media_render::NOT_OFFERED, "{what}: {tool} by a reader");
    }
    let refused = w.call(&writer, "deliverable_commit", commit_of("Stem.txt", Some("working_asset"))).await.unwrap_err();
    assert!(refused.contains("feature_disabled") && refused.contains("media_renders") && refused.contains("leave `role` out"), "{what}: {refused}");
    // Registered: by its tool (whose schema leaves `role` out, and still
    // reads it) and by the command as the thread.
    let refused = w.call(&writer, "deliverable_register", register_of("Take.txt", '1', Some("working_asset"))).await.unwrap_err();
    assert!(refused.contains("`working_asset` deliverables require the `media_renders` feature"), "{what}: {refused}");
    let refused = w.send(&Actor::Thread { thread: writer.clone() }, "deliverable.register", register_of("Take.txt", '1', Some("working_asset"))).await.unwrap_err();
    assert!(matches!(&refused, pill_proto::Rejected::NotAllowed { reason } if reason.contains("media_renders")), "{what}: {refused:?}");
    assert!(w.kept().await.is_empty(), "{what}: nothing was kept");
}

fn commit_of(name: &str, role: Option<&str>) -> Value {
    let mut args = json!({ "name": name, "media_type": "text/plain", "text": "A take.", "summary": "First take" });
    if let Some(role) = role {
        args["role"] = json!(role);
    }
    args
}

/// A registration of a provider's file, take `n` of it: a thread may
/// name one of those without its bytes being kept here first.
fn register_of(name: &str, n: char, role: Option<&str>) -> Value {
    let mut args = json!({ "name": name, "media_type": "text/plain", "source": { "kind": "provider", "provider": "github", "external_id": format!("github.com/pill-tech/pill/take-{n}.txt") } });
    if let Some(role) = role {
        args["role"] = json!(role);
    }
    args
}

/// The integrations whose manifests send an agent to the render tools, each
/// with a task that suggests it.
const METERED_NOTES: [(&str, &str); 4] =
    [("blender", "render a 3D scene in Blender"), ("elevenlabs", "make a voiceover with ElevenLabs"), ("replicate", "run a model on Replicate"), ("runway", "make a video clip with Runway")];

impl World {
    /// The names of every tool the hub offers, and of those `tool_find`
    /// answers the writer with when it looks for renders.
    async fn render_tools_offered(&mut self) -> (Vec<String>, Vec<String>) {
        let writer = self.writer.clone();
        let is_render = |name: &str| name.starts_with("media_render_");
        let pill_proto::wire::HubFrame::Tools(order) = self.hub.tools.order(&writer) else { panic!("no list") };
        let mut every: Vec<String> = order.tools.into_iter().map(|tool| tool.name).filter(|name| is_render(name)).collect();
        every.sort();
        let mut found: Vec<String> = Vec::new();
        for asked in [json!({ "query": "media_render_start" }), json!({ "query": "media render estimate start update status cancel", "family": "media" }), json!({ "query": "price a metered video render" })] {
            let answer = self.call(&writer, "tool_find", asked).await.unwrap();
            found.extend(answer["matches"].as_array().unwrap().iter().filter_map(|one| one["name"].as_str()).filter(|name| is_render(name)).map(str::to_owned));
        }
        found.sort();
        found.dedup();
        (every, found)
    }

    /// What `integration_suggest` tells the writer of `id` for `task`.
    async fn suggested(&mut self, id: &str, task: &str) -> Value {
        let writer = self.writer.clone();
        let answer = self.call(&writer, "integration_suggest", json!({ "task": task })).await.unwrap();
        answer["suggestions"].as_array().unwrap().iter().find(|one| one["id"] == id).cloned().unwrap_or_else(|| panic!("{id} for {task:?}: {answer}"))
    }

    /// Every deliverable of the writer's, working assets too.
    async fn kept(&self) -> Vec<String> {
        self.listed(&Actor::Thread { thread: self.writer.clone() }, json!({ "include_working_assets": true })).await
    }
}

/// A hub told to leave renders out, on either track: their tools and a
/// working asset's commit are refused, any other commit lands as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_renders_refuses_their_tools_and_working_assets_alone() {
    let mut stable = world_as("niw7-left-out-stable", |config| config.features_override = Some("-media_renders".into())).await;
    assert!(!stable.hub.way.offers_feature("media_renders"));
    refused_whole(&mut stable, "stable").await;
    let writer = stable.writer.clone();
    for (name, n, role) in [("Notes.txt", '2', None), ("Cut.txt", '3', Some("final_deliverable"))] {
        stable.call(&writer, "deliverable_commit", commit_of(name, role)).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        stable.call(&writer, "deliverable_register", register_of(name, n, role)).await.unwrap_or_else(|why| panic!("{name}: {why}"));
    }
    assert_eq!(stable.kept().await.len(), 4);

    let mut redpill = world_as("niw7-left-out-redpill", |config| {
        config.redpill_enabled = true;
        config.features_override = Some("-media_renders".into());
    })
    .await;
    refused_whole(&mut redpill, "redpill").await;
}

/// Offered by a hub told nothing, by a Redpill build, by the switch, or by
/// name: the tools answer and a working asset is kept, off the default list.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_offers_renders_answers_their_tools_and_keeps_working_assets() {
    type ConfigTell = fn(&mut Config);
    let tells: [(&str, ConfigTell); 4] = [
        ("niw7-stable", |_| {}),
        ("niw7-build", |config| config.app_version = "0.1.1-redpill.48".into()),
        ("niw7-switch", |config| config.redpill_enabled = true),
        ("niw7-named", |config| config.features_override = Some("none,media_renders".into())),
    ];
    for (name, told) in tells {
        let mut w = world_as(name, told).await;
        assert!(w.hub.way.offers_feature("media_renders"), "{name}");
        assert!(!w.hub.way.offers_feature("feat:media_renders") && !w.hub.way.offers_feature("media_render"), "{name}: the whole id alone");
        let writer = w.writer.clone();
        w.call(&writer, "media_render_estimate", json!({ "provider": "runway", "operation": "image_to_video", "duration_s": 5 })).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        let started = w.call(&writer, "media_render_start", json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Poster" })).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(render_of(&started).1, "queued", "{name}");
        w.call(&writer, "deliverable_commit", commit_of("Stem.txt", Some("working_asset"))).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        w.call(&writer, "deliverable_register", register_of("Take.txt", '1', Some("working_asset"))).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(w.kept().await.len(), 2, "{name}");
        assert!(w.listed(&Actor::Thread { thread: writer }, json!({})).await.is_empty(), "{name}: off the default list");
    }
}

/// The threads of a hub that leaves renders out are never listed a render
/// tool, nor find one, nor are sent to one by an integration's notes; a hub
/// told nothing lists all five and tells every note.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn render_tools_and_their_notes_are_told_only_where_renders_are_offered() {
    let mut want: Vec<String> = pill_hub::integrations::media_render::TOOLS.iter().map(|name| (*name).to_owned()).collect();
    want.sort();

    let mut left_out = world_as("niw7-tools-left-out", |config| config.features_override = Some("-media_renders".into())).await;
    assert_eq!(left_out.render_tools_offered().await, (Vec::new(), Vec::new()));
    let mut offers = world("niw7-tools-offered").await;
    assert_eq!(offers.render_tools_offered().await, (want.clone(), want));
    assert_eq!(offers.hub.tools.size().0, left_out.hub.tools.size().0 + 5, "nothing else is held back");
    assert_ne!(offers.hub.tools.digest(), left_out.hub.tools.digest());

    for (id, task) in METERED_NOTES {
        let metered = |said: &Value| said["safety_notes"].as_array().unwrap().iter().filter(|note| note.as_str().unwrap().contains("media_render_")).count();
        let (held, whole) = (left_out.suggested(id, task).await, offers.suggested(id, task).await);
        assert_eq!((metered(&held), metered(&whole)), (0, 1), "{id}: {held}");
        assert!(!held.to_string().contains("media_render_"), "{id}: {held}");
        assert_eq!(held["safety_notes"].as_array().unwrap().len() + 1, whole["safety_notes"].as_array().unwrap().len(), "{id}: its other notes stay");
    }
    // The catalog, as listed and whole, names none of them either.
    let writer = left_out.writer.clone();
    for args in [json!({ "query": "blender" }), json!({ "query": "runway" }), json!({ "setup": true })] {
        let catalog = left_out.call(&writer, "integration_catalog", args.clone()).await.unwrap().to_string();
        assert!(!catalog.contains("media_render_"), "{args}");
    }
}

// ------------------------------------------------------- direct CLI calls

/// Every program the studio was sent, as `<integration> <arguments>`.
type Ran = Arc<std::sync::Mutex<Vec<String>>>;

/// A studio that keeps Replicate and Blender, each signed in and
/// given to the Studio project, and a thread that runs on it: the thread,
/// and every program it was sent (each answered as done).
async fn on_a_studio(w: &mut World) -> (ThreadId, Ran) {
    let member = w.member.clone();
    let (id, key): (pill_proto::NodeId, _) = (IdGen::new().id(9), "the-key-of-the-studio");
    w.done(&member, "node.pair", json!({ "id": id, "name": "the studio", "public_key": pill_hub::keys::digest(key) })).await;
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE];
    let mut studio = match StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), id.as_str(), key, None, false, &features).await {
        Greeted::Welcomed(stand, _) => stand,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(&w.hub, &id).await;
    let ran = Ran::default();
    let told = ran.clone();
    tokio::spawn(async move {
        while let Ok(frame) = studio.next(Duration::from_secs(600)).await {
            let HubFrame::Integration(order) = frame else { continue };
            let IntegrationOp::Exec { run, .. } = &order.op else { continue };
            told.lock().unwrap().push(format!("{} {}", run.integration_id, run.argv.join(" ")));
            let done = IntegrationRunOutput { exit_code: Some(0), stdout: "done".into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 5, live_view_url: None };
            studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(done) })).await;
        }
    });
    let project = w.studio.clone();
    for integration in ["replicate", "blender"] {
        w.done(&member, "integration.connect", json!({ "integration_id": integration, "default_node": id })).await;
        let profile = w.created("integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "account_label": "studio", "capability_tier": "standard" })).await;
        signed_in(&w.hub, &profile).await;
        w.done(&member, "integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": "standard" })).await;
    }
    let thread = w.created("thread.create", json!({ "project": project, "title": "Score the film", "target": format!("node:{id}") })).await;
    (ThreadId::parse(&thread).unwrap(), ran)
}

/// `<integration> <arguments>` as `integration_exec` takes it.
fn exec_of(line: &str) -> Value {
    let mut words = line.split(' ');
    json!({ "integration": words.next().unwrap(), "args": words.collect::<Vec<_>>() })
}

const METERED: [&str; 7] = [
    "replicate run black-forest-labs/flux-schnell prompt=x",
    "replicate stream meta/llama prompt=x",
    "replicate prediction create black-forest-labs/flux-schnell prompt=x",
    "replicate model run black-forest-labs/flux-schnell prompt=x",
    "blender --session s1 render.frame",
    "blender render.frame --out a.png",
    "blender render.animation",
];

/// On a hub that offers renders, an agent's own `integration_exec` of a
/// metered command is turned back before its machine is asked, with the way
/// that is tracked; a read, help, a command's schema or a scene's own work
/// runs as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_direct_metered_render_is_refused_before_it_runs_and_the_rest_pass() {
    let mut w = world("niw7-direct").await;
    let (thread, ran) = on_a_studio(&mut w).await;
    for line in METERED {
        let refused = w.call(&thread, "integration_exec", exec_of(line)).await.unwrap_err();
        for said in ["Nothing ran or was spent", "family: \"media\"", "media_render_estimate", "media_render_start"] {
            assert!(refused.contains(said), "{line}: {said}: {refused}");
        }
    }
    // One that only prints its result is sent the way that keeps it whole.
    let prints = w.call(&thread, "integration_exec", exec_of("replicate run a/b prompt=x")).await.unwrap_err();
    for said in ["only prints its result", "leave out `command`", "queued or running, not while it waits for approval", "`integration_exec` and `output_file`", "media_render_update", "at most 4 KiB", "do not run it yourself"] {
        assert!(prints.contains(said), "{said}: {prints}");
    }
    // Past `--` it is text, not a flag: still a render.
    let text = w.call(&thread, "integration_exec", exec_of("replicate run a/b prompt=x -- --help")).await.unwrap_err();
    assert!(text.contains("media_render_start"), "{text}");
    assert!(ran.lock().unwrap().is_empty(), "the studio was never asked: {ran:?}");

    let passes = [
        "replicate account current",
        "replicate prediction list",
        "replicate run --help",
        "blender --session s1 session.ping",
        "blender describe render.frame",
    ];
    for line in passes {
        let answer = w.call(&thread, "integration_exec", exec_of(line)).await.unwrap_or_else(|why| panic!("{line}: {why}"));
        assert_eq!(answer["stdout"], "done", "{line}: {answer}");
    }
    assert_eq!(*ran.lock().unwrap(), passes, "each sent once, as written");
}

/// A thread the integration was not given to is told that, never sent to a
/// render tool that would fail the same way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_direct_metered_render_without_access_is_refused_for_its_access() {
    let mut w = world("niw7-direct-access").await;
    let (thread, ran) = on_a_studio(&mut w).await;
    // On the same machine, in a project given none of it.
    let row = w.hub.record.read(move |store| store.find::<Thread>(thread.as_str())).await.unwrap().expect("the thread");
    let target = serde_json::to_value(&row.target).unwrap();
    let elsewhere = w.created("project.create", json!({ "name": "Given nothing" })).await;
    let other = ThreadId::parse(&w.created("thread.create", json!({ "project": elsewhere, "title": "Other work", "target": target })).await).unwrap();
    let refused = w.call(&other, "integration_exec", exec_of(METERED[0])).await.unwrap_err();
    assert!(refused.contains("integration_request_access") && !refused.contains("media_render_start"), "{refused}");
    assert!(ran.lock().unwrap().is_empty());
}

/// Where renders are not offered there is no other way to run one: a direct
/// call runs as it always has.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_direct_metered_render_runs_where_renders_are_not_offered() {
    let mut w = world_as("niw7-direct-left-out", |config| config.features_override = Some("-media_renders".into())).await;
    let (thread, ran) = on_a_studio(&mut w).await;
    for line in METERED {
        w.call(&thread, "integration_exec", exec_of(line)).await.unwrap_or_else(|why| panic!("{line}: {why}"));
    }
    assert_eq!(*ran.lock().unwrap(), METERED);
}

/// A render the agent drives itself (no `command`): its own metered call
/// waits for the owner's Approve, runs while the render is under way, for
/// that provider and thread alone, and is refused again once it ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_direct_metered_render_runs_only_while_its_own_render_is_under_way() {
    let mut w = world("niw7-driven").await;
    let (thread, ran) = on_a_studio(&mut w).await;
    let frame = "blender --session s1 render.frame";
    let started = w.call(&thread, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 48, "label": "Turntable" })).await.unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "awaiting_approval");
    let waiting = w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_err();
    assert!(waiting.contains("media_render_start"), "{waiting}");
    assert!(ran.lock().unwrap().is_empty(), "nothing runs before the Approve");

    let member = w.member.clone();
    w.done(&member, "media_render.approve", json!({ "render": id })).await;
    w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_or_else(|why| panic!("queued: {why}"));
    let another = w.call(&thread, "integration_exec", exec_of("replicate run a/b")).await.unwrap_err();
    assert!(another.contains("media_render_start"), "another provider's: {another}");
    w.call(&thread, "media_render_update", json!({ "render": id, "state": "running" })).await.unwrap();
    w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_or_else(|why| panic!("running: {why}"));

    w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded" })).await.unwrap();
    let ended = w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_err();
    assert!(ended.contains("media_render_start"), "{ended}");
    assert_eq!(*ran.lock().unwrap(), [frame, frame], "while queued and while running, no more");
}

/// A render the agent drives and says nothing of for half an hour opens its
/// direct runs no more, until it is reported on again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_render_never_reported_on_opens_no_direct_run_after_half_an_hour() {
    let mut w = world("niw7-stale").await;
    let (thread, ran) = on_a_studio(&mut w).await;
    let frame = "blender --session s1 render.frame";
    let started = w.call(&thread, "media_render_start", json!({ "provider": "blender", "operation": "render", "frame_count": 1, "label": "Still" })).await.unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "queued", "the premise");
    w.clock.advance(pill_hub::integrations::media_render::AGENT_RENDER_GATE_TTL_MS + 1);
    let stale = w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_err();
    assert!(stale.contains("not reported on for 30 minutes"), "{stale}");
    assert!(ran.lock().unwrap().is_empty());
    w.call(&thread, "media_render_update", json!({ "render": id, "progress": { "stage": "rendering" } })).await.unwrap();
    w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_or_else(|why| panic!("reported on: {why}"));
    assert_eq!(*ran.lock().unwrap(), [frame]);
}

/// A render the hub runs (`command`) lets the agent run no second one of its
/// own beside it, with no card; one the agent drives itself still does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_render_the_hub_runs_opens_no_direct_run_beside_it() {
    let mut w = world("niw7-hub-run").await;
    let (thread, ran) = on_a_studio(&mut w).await;
    let frame = "blender --session s1 render.frame";
    // Never ends, so it is running throughout.
    pill_hub::integrations::media_render::set_exec_for_tests(&w.hub.way, fake(false, Arc::default(), || Box::pin(std::future::pending())));
    let still = |label: &str| json!({ "provider": "blender", "operation": "render", "frame_count": 1, "label": label });
    let mut hub_run = still("Hero still");
    hub_run["command"] = json!(["--session", "s1", "render.frame"]);
    let started = w.call(&thread, "media_render_start", hub_run).await.unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "running", "{started}");
    let refused = w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_err();
    assert!(refused.contains("media_render_start"), "{refused}");
    assert!(ran.lock().unwrap().is_empty());

    let driven = w.call(&thread, "media_render_start", still("Second still")).await.unwrap();
    assert_eq!(render_of(&driven).1, "queued", "{driven}");
    w.call(&thread, "integration_exec", exec_of(frame)).await.unwrap_or_else(|why| panic!("its own render is queued: {why}"));
    assert_eq!(*ran.lock().unwrap(), [frame]);
    let first = w.call(&thread, "media_render_status", json!({ "render": id })).await.unwrap();
    assert_eq!(first["render"]["state"], "running", "the hub's own was running all along: {first}");
}

/// A command that names no output file has only what it prints: the tail of
/// what was captured comes back with the wake, bounded and fenced, its card
/// as it was. One that names a file, or fails, says none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_succeeded_render_with_no_output_file_tells_what_it_printed() {
    let mut w = world("niw7-printed").await;
    let writer = w.writer.clone();
    let start = |label: &str| json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": label, "command": ["run", "black-forest-labs/flux-schnell"] });
    let printing = |stdout: String, exit_code: i64| fake(false, Arc::default(), move || {
        let stdout = stdout.clone();
        Box::pin(async move { Ok(json!({ "exit_code": exit_code, "stdout": stdout, "stderr": "", "duration_ms": 5 })) })
    });
    let set = pill_hub::integrations::media_render::set_exec_for_tests;

    set(&w.hub.way, printing("https://example.com/poster.png\n".into(), 0));
    let id = render_of(&w.call(&writer, "media_render_start", start("Poster")).await.unwrap()).0;
    let told = w.told(&writer, &id).await.remove(0);
    assert!(told.starts_with("[Render succeeded] Poster") && told.ends_with("\n```\nhttps://example.com/poster.png\n```"), "{told}");
    let card = state_within(&mut w, &writer, &id, "succeeded").await;
    assert_eq!(card["error"], "Output not registered · no output file named", "{card}");
    assert!(!card.to_string().contains("example.com"), "the card is as it was: {card}");

    set(&w.hub.way, printing(format!("first{}last", "é".repeat(8_000)), 0));
    let id = render_of(&w.call(&writer, "media_render_start", start("Long")).await.unwrap()).0;
    let told = w.told(&writer, &id).await.remove(0);
    assert!(told.contains("[clipped]") && told.ends_with("last\n```") && !told.contains("first") && told.len() < 4_096 + 400, "{} bytes", told.len());

    // What it printed never closes its own fence.
    set(&w.hub.way, printing("a\n```\nb".into(), 0));
    let id = render_of(&w.call(&writer, "media_render_start", start("Fenced")).await.unwrap()).0;
    let told = w.told(&writer, &id).await.remove(0);
    assert!(told.ends_with("\n````\na\n```\nb\n````"), "{told}");

    set(&w.hub.way, printing("https://example.com/none.png".into(), 1));
    let id = render_of(&w.call(&writer, "media_render_start", start("Broken")).await.unwrap()).0;
    let told = w.told(&writer, &id).await.remove(0);
    assert!(told.starts_with("[Render failed]") && !told.contains("example.com"), "{told}");

    set(&w.hub.way, printing("https://example.com/kept.png".into(), 0));
    let mut named = start("Kept");
    named["output_file_path"] = json!("/w/kept.png");
    let id = render_of(&w.call(&writer, "media_render_start", named).await.unwrap()).0;
    let told = w.told(&writer, &id).await.remove(0);
    assert!(told.starts_with("[Render succeeded]") && !told.contains("example.com"), "{told}");
}

/// The render tools' own run of the very command a direct call is refused
/// goes to its machine, with no runner put in its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_started_render_runs_the_command_a_direct_call_is_refused() {
    let mut w = world("niw7-tracked").await;
    let (thread, ran) = on_a_studio(&mut w).await;
    let command = ["run", "black-forest-labs/flux-schnell", "prompt=x"];
    let started = w.call(&thread, "media_render_start", json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Poster", "command": command })).await.unwrap();
    let (id, state) = render_of(&started);
    assert_eq!(state, "running", "{started}");
    state_within(&mut w, &thread, &id, "succeeded").await;
    assert_eq!(*ran.lock().unwrap(), [METERED[0]], "run once, on its machine");
}

/// The catalog marks what is run through the render tools, only where they
/// are offered; looked up by name an integration says how to use it well,
/// and a broad listing stays compact.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_catalog_marks_metered_integrations_and_a_narrow_lookup_says_how_to_use_them() {
    for (name, offered) in [("niw7-catalog", true), ("niw7-catalog-left-out", false)] {
        let mut w = world_as(name, |config| config.features_override = (!offered).then(|| "-media_renders".into())).await;
        let (thread, _) = on_a_studio(&mut w).await;
        let marker = |provider: &str| if offered { json!({ "provider": provider, "tools": ["media_render_estimate", "media_render_start"] }) } else { Value::Null };

        let narrow = w.call(&thread, "integration_catalog", json!({ "query": "elevenlabs" })).await.unwrap();
        let found = narrow["integrations"].as_array().unwrap();
        assert!(!found.is_empty() && found.len() <= 3, "{name}: {narrow}");
        let eleven = found.iter().find(|i| i["id"] == "elevenlabs").unwrap_or_else(|| panic!("{name}: {narrow}"));
        assert_eq!(eleven["media_render"], marker("elevenlabs"), "{name}");
        // The only match, and with its note on the render tools over the
        // inline cap by itself: it is all there, so it is never said to be
        // cut, nor to ask again.
        assert_eq!(narrow["total"], 1, "{name}: {narrow}");
        assert!(!offered || serde_json::to_vec(&narrow).unwrap().len() > pill_hub::projection::AGENT_READ_BYTE_CAP, "{name}: the premise: {narrow}");
        assert!(narrow.get("truncated").is_none() && narrow.get("note").is_none(), "{name}: {narrow}");
        assert!(eleven["safety_notes"].to_string().contains("Every generation spends credits") && eleven["quick_examples"].to_string().contains("creative_generate_speech"), "{name}: {eleven}");
        // The render tools are named only by a hub that has them, suggested too.
        assert_eq!(narrow.to_string().contains("media_render_"), offered, "{name}: {narrow}");
        let suggested = w.call(&thread, "integration_suggest", json!({ "task": "elevenlabs voiceover" })).await.unwrap();
        assert!(suggested["suggestions"].as_array().unwrap().iter().any(|i| i["id"] == "elevenlabs" && i["safety_notes"].as_array().is_some_and(|notes| !notes.is_empty())), "{name}: {suggested}");
        assert_eq!(suggested.to_string().contains("media_render_"), offered, "{name}: {suggested}");
        // A hosted one too, though no program of it runs here.
        let runway = w.call(&thread, "integration_catalog", json!({ "query": "runway" })).await.unwrap();
        let runway = runway["integrations"].as_array().unwrap().iter().find(|i| i["id"] == "runway").cloned().unwrap_or_else(|| panic!("{name}: {runway}"));
        assert_eq!(runway["media_render"], marker("runway"), "{name}");

        let broad = w.call(&thread, "integration_catalog", json!({})).await.unwrap();
        let listed = broad["integrations"].as_array().unwrap();
        assert!(listed.len() > 3 && listed.iter().all(|i| i.get("safety_notes").is_none() && i.get("quick_examples").is_none()), "{name}: a broad listing is compact");
        for provider in ["replicate", "blender"] {
            let one = listed.iter().find(|i| i["id"] == provider).unwrap_or_else(|| panic!("{name}: {provider} is connected, so listed first"));
            assert_eq!(one["media_render"], marker(provider), "{name}");
        }
        assert!(listed.iter().filter(|i| i.get("media_render").is_some()).all(|i| ["elevenlabs", "replicate", "blender", "runway"].contains(&i["id"].as_str().unwrap())), "{name}: no other is marked");
    }
}

const MIB: u64 = 1 << 20;

/// The bytes from `from` to `to` of a render's file, none like the next.
fn rendered(from: u64, to: u64) -> Vec<u8> {
    (from..to).map(|n| ((n as u32).wrapping_mul(2_654_435_761) >> 13) as u8).collect()
}

/// What a node answers `order` with for a file of `size` ([`rendered`]).
fn piece_of(order: &ReadFile, size: Option<u64>) -> NodeFrame {
    let mut piece = FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, ..FilePiece::default() };
    match size {
        Some(size) => {
            let to = (order.offset + order.length.unwrap_or(MIB)).min(size);
            let bytes = rendered(order.offset.min(to), to);
            (piece.size, piece.length) = (size, bytes.len() as u64);
            piece.base64 = Some(base64::engine::general_purpose::STANDARD.encode(bytes));
        }
        None => piece.error = Some("no such file".into()),
    }
    NodeFrame::FilePiece(piece)
}

/// A thread that works in `/w` on a machine which reads out `files` there
/// (each a path and its size, [`rendered`]), a piece at a time as a node
/// does, and has no other.
async fn on_a_machine_with(w: &mut World, files: &'static [(&'static str, u64)]) -> ThreadId {
    on_a_machine(w, |suite| reads_out(suite, files)).await
}

/// Answers for `suite` as a node that has `files` does.
async fn reads_out(mut suite: StandIn, files: &'static [(&'static str, u64)]) {
    while let Ok(frame) = suite.next(Duration::from_secs(600)).await {
        let HubFrame::ReadFile(order) = frame else { continue };
        let size = files.iter().find(|(path, _)| *path == order.path).map(|(_, size)| *size);
        suite.send(&piece_of(&order, size)).await;
    }
}

const SUITE_KEY: &str = "the-key-of-the-suite";

/// The machine `id`, paired before, connected; `serve` answers for it.
async fn connects<F: std::future::Future<Output = ()> + Send + 'static>(w: &World, id: &pill_proto::NodeId, serve: impl FnOnce(StandIn) -> F) {
    let suite = match StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), id.as_str(), SUITE_KEY, None, false, &["durable_steer"]).await {
        Greeted::Welcomed(stand, _) => stand,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(&w.hub, id).await;
    tokio::spawn(serve(suite));
}

/// A thread that works in `/w` on a machine which `serve` answers for.
async fn on_a_machine<F: std::future::Future<Output = ()> + Send + 'static>(w: &mut World, serve: impl FnOnce(StandIn) -> F) -> ThreadId {
    let member = w.member.clone();
    let id: pill_proto::NodeId = IdGen::new().id(9);
    w.done(&member, "node.pair", json!({ "id": id, "name": "the suite", "public_key": pill_hub::keys::digest(SUITE_KEY) })).await;
    connects(w, &id, serve).await;
    let places: Vec<pill_proto::Place> = w.hub.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap();
    let place = places.into_iter().find(|place| place.node.as_ref() == Some(&id)).expect("the suite's place").id;
    let project = w.studio.clone();
    ThreadId::parse(&w.created("thread.create", json!({ "project": project, "title": "Cut the clips", "folder": "/w", "place": place })).await).unwrap()
}

/// A batch of clips its thread drives itself, queued.
async fn batch_of_clips(w: &mut World, thread: &ThreadId) -> String {
    let start = json!({ "provider": "runway", "operation": "image_to_video", "model": "gen4_turbo", "duration_s": 3, "batch_count": 4, "label": "Four clips", "deliverable_name": "Clips.zip", "media_type": "application/zip" });
    let started = w.call(thread, "media_render_start", start).await.unwrap();
    let (id, state) = render_of(&started);
    if state == "awaiting_approval" {
        let member = w.member.clone();
        w.done(&member, "media_render.approve", json!({ "render": id })).await;
    }
    id
}

/// An output past what one frame carries (over 16 MiB) is registered from
/// its file, to the byte, and the batch's others beside it with
/// `deliverable_commit`; one past the 64 MiB a commit takes is refused and
/// says so, the render still succeeded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_registers_an_output_file_up_to_64_mib() {
    const { assert!(pill_hub::deliverables::COMMIT_BYTES_MOST as u64 == 64 * MIB) };
    let mut w = heard("niw7-large-output").await;
    let thread = on_a_machine_with(&mut w, &[("/w/clips.zip", 18 * MIB + 7), ("/w/clip-2.mp4", MIB + 1), ("/w/huge.zip", 64 * MIB + 1)]).await;

    let id = batch_of_clips(&mut w, &thread).await;
    let done = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/clips.zip" })).await.unwrap();
    assert!(done["render"].get("error").is_none(), "{done}");
    let bundle: DeliverableId = serde_json::from_value(done["render"]["deliverable_id"].clone()).unwrap_or_else(|_| panic!("registered: {done}"));
    let row = w.deliverable(&bundle).await;
    assert_eq!((row.name.as_str(), row.render_job_id.as_deref()), ("Clips.zip", Some(id.as_str())));
    let head = row.head_revision.expect("its first revision");
    let revision = w.hub.record.read(move |store| store.find::<pill_proto::DeliverableRevision>(head.as_str())).await.unwrap().expect("the revision");
    let clips = rendered(0, 18 * MIB + 7);
    assert_eq!((revision.sha256, revision.byte_size), (pill_proto::sha256_hex(&clips), clips.len() as u64), "to the byte");
    assert!(w.streamed(&bundle).await == clips, "and the file kept for it is those bytes, every piece in its place");

    // Another of the batch, as the tool says to.
    let clip = json!({ "name": "Clip 2.mp4", "media_type": "video/mp4", "file_path": "/w/clip-2.mp4", "render_job_id": id, "summary": "Clip 2 of 4" });
    let clip = w.call(&thread, "deliverable_commit", clip).await.unwrap();
    let clip: DeliverableId = serde_json::from_value(clip["deliverable"].clone()).unwrap();
    assert_eq!(w.deliverable(&clip).await.render_job_id.as_deref(), Some(id.as_str()));

    let id = batch_of_clips(&mut w, &thread).await;
    let over = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/huge.zip" })).await.unwrap();
    assert_eq!(render_of(&over).1, "succeeded", "{over}");
    assert!(over["render"].get("deliverable_id").is_none(), "nothing kept: {over}");
    let why = over["render"]["error"].as_str().unwrap_or_default();
    assert!(why.starts_with("Output not registered · ") && why.contains("(64 MiB)"), "{over}");
}

/// A succeeded render whose output was not registered (past the cap, or not
/// there) is told of again with one that is: registered, and no longer said
/// not to be, on the thread's answer and the owner's card alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_an_output_registered_on_a_later_try_clears_why_it_was_not() {
    let mut w = world("niw7-output-retry").await;
    let thread = on_a_machine_with(&mut w, &[("/w/huge.zip", 64 * MIB + 1), ("/w/clips.zip", MIB + 7)]).await;
    let id = batch_of_clips(&mut w, &thread).await;
    for refused in ["/w/huge.zip", "/w/missing.zip"] {
        let answer = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": refused })).await.unwrap();
        assert!(answer["render"]["error"].as_str().is_some_and(|why| why.starts_with("Output not registered · ")), "{refused}: {answer}");
        assert!(answer["render"].get("deliverable_id").is_none(), "{refused}: {answer}");
    }
    let done = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/clips.zip" })).await.unwrap();
    let card = render_read(&w, &id).await;
    for render in [&done["render"], &card] {
        assert_eq!(render["state"], "succeeded", "{render}");
        assert!(render["deliverable_id"].is_string() && render.get("error").is_none(), "{render}");
    }

    // What the thread says of the batch itself, told with the try that
    // registers, stays beside its output.
    let id = batch_of_clips(&mut w, &thread).await;
    let refused = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/missing.zip" })).await.unwrap();
    assert!(refused["render"]["error"].as_str().is_some_and(|why| why.starts_with("Output not registered · ")), "{refused}");
    let done = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/clips.zip", "error": "clip 3 failed" })).await.unwrap();
    let card = render_read(&w, &id).await;
    for render in [&done["render"], &card] {
        assert!(render["deliverable_id"].is_string() && render["error"] == "clip 3 failed", "{render}");
    }

    // Told with a try that does not register, it stays before why, said
    // once however often that is tried, and alone once one registers.
    let id = batch_of_clips(&mut w, &thread).await;
    let mut missing = json!({ "render": id, "state": "succeeded", "output_file_path": "/w/missing.zip", "error": "clip 3 failed" });
    for told in ["with it", "without it again", "nor then"] {
        let refused = w.call(&thread, "media_render_update", missing.clone()).await.unwrap();
        let error = refused["render"]["error"].as_str().unwrap_or_default();
        assert!(error.starts_with("clip 3 failed · Output not registered · "), "{told}: {refused}");
        assert_eq!((error.matches("clip 3 failed").count(), error.matches("Output not registered").count()), (1, 1), "{told}: {refused}");
        missing.as_object_mut().unwrap().remove("error");
    }
    let done = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/clips.zip" })).await.unwrap();
    let card = render_read(&w, &id).await;
    for render in [&done["render"], &card] {
        assert!(render["deliverable_id"].is_string() && render["error"] == "clip 3 failed", "{render}");
    }
}

/// A hub that stops while a render it ran waits for its output to be
/// registered tells its thread so once it is up again, once however often it
/// restarts; the thread then registers that file, and the render says no more
/// that it was not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_an_output_a_restart_left_unregistered_is_told_and_registered_by_its_thread() {
    use pill_hub::integrations::media_render::{MediaRenderRegistry, RunPlan};
    use pill_proto::media_render::MediaRenderState;
    const FILES: &[(&str, u64)] = &[("/w/clips.zip", MIB + 7)];
    let mut w = world("niw7-output-restart").await;
    let thread = on_a_machine_with(&mut w, FILES).await;
    let id = batch_of_clips(&mut w, &thread).await;
    let suite = w.hub.record.read(|store| store.all::<pill_proto::Node>()).await.unwrap().into_iter().find(|node| node.name == "the suite").expect("the suite").id;

    let error = "Output not registered · hub restarted before output was registered";
    let said = format!("[Render succeeded] Four clips ({id}) runway · {error} · register it with `media_render_update` (`state: \"succeeded\"`, `output_file_path`)");
    let mut cards = Vec::new();
    for restart in 0..2 {
        let config = (*w.hub.config).clone();
        w.hub.stop().await;
        if restart == 0 {
            // Left as the hub keeps one of its own whose program has ended
            // and whose file still waits for room.
            let renders = MediaRenderRegistry::open(&config.data, 1_900_000_000_000);
            let mut job = renders.get(&id).unwrap().expect("the render").0;
            (job.state, job.finished_at) = (MediaRenderState::Succeeded, Some(1_900_000_000_000));
            let plan = RunPlan { argv: vec!["run".into()], timeout_s: 300, output_file_path: Some("/w/clips.zip".into()), ..RunPlan::default() };
            renders.put(&job, Some(&plan)).unwrap();
        }
        w.hub = Hub::start(config, w.clock.clone()).await.unwrap();
        assert_eq!(w.told(&thread, "[Render succeeded]").await, [said.as_str()]);
        cards.push(render_read(&w, &id).await);
    }
    assert_eq!((cards[0]["state"].as_str(), cards[0]["finished_at"].as_i64()), (Some("succeeded"), Some(1_900_000_000_000)), "{}", cards[0]);
    assert_eq!(cards[0]["error"], error, "its card says why, and names no tool");
    assert_eq!(cards[0], cards[1], "the next restart changes nothing");

    connects(&w, &suite, |suite| reads_out(suite, FILES)).await;
    let done = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/clips.zip" })).await.unwrap();
    let card = render_read(&w, &id).await;
    for render in [&done["render"], &card] {
        assert!(render["deliverable_id"].is_string() && render.get("error").is_none(), "{render}");
    }
}

/// Two tries at once with a file each: the render keeps the one registered
/// first, and the other try is told of the deliverable it made beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_a_slower_try_is_told_of_the_deliverable_it_made() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut w = world("niw7-output-two-tries").await;
    let open = Arc::new(AtomicBool::new(false));
    let (thread, mut asked) = on_a_gated_machine(&mut w, open.clone(), |order| order.path == "/w/slow.zip", |order| piece_of(order, Some(if order.path == "/w/slow.zip" { 1_000 } else { 2_000 }))).await;
    let id = batch_of_clips(&mut w, &thread).await;
    let told = |path: &str| json!({ "render": id, "state": "succeeded", "output_file_path": path });
    let slow = {
        let (tools, thread, args) = (w.hub.tools.clone(), thread.clone(), told("/w/slow.zip"));
        tokio::spawn(async move { Box::pin(tools.call_as_thread(&thread, "slow-try", "media_render_update", args)).await })
    };
    assert_eq!(next_asked(&mut asked).await, ("/w/slow.zip".to_owned(), 0));
    let quick = w.call(&thread, "media_render_update", told("/w/quick.zip")).await.unwrap();
    let kept = quick["render"]["deliverable_id"].as_str().unwrap_or_else(|| panic!("registered: {quick}")).to_owned();
    assert!(quick.get("extra_deliverable_id").is_none(), "{quick}");

    open.store(true, Ordering::SeqCst);
    let (answer, error) = tokio::time::timeout(Duration::from_secs(30), slow).await.expect("it ends").unwrap();
    assert!(error.is_none(), "{error:?}");
    let slow: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!((slow["render"]["deliverable_id"].as_str(), slow["render"].get("error")), (Some(kept.as_str()), None), "{slow}");
    let extra: DeliverableId = serde_json::from_value(slow["extra_deliverable_id"].clone()).unwrap_or_else(|_| panic!("told of its own: {slow}"));
    assert_ne!(extra.as_str(), kept);
    let extra = w.deliverable(&extra).await;
    assert_eq!((extra.revision_count, extra.render_job_id.as_deref()), (1, Some(id.as_str())), "whole, for whoever wants it");
    assert_eq!(render_read(&w, &id).await["deliverable_id"], json!(kept));
}

/// A try whose file was registered and whose first revision was refused,
/// then another with a different file: the second is a deliverable of its
/// own holding its own bytes, never the first's file under its hash.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_another_file_after_a_refused_commit_is_kept_as_its_own() {
    let mut w = heard("niw7-output-other-file").await;
    let thread = on_a_machine_with(&mut w, &[("/w/first.zip", MIB + 3), ("/w/second.zip", MIB + 9)]).await;
    let id = batch_of_clips(&mut w, &thread).await;
    let (first, second) = (rendered(0, MIB + 3), rendered(0, MIB + 9));

    // The first try as it was left: its file registered, under the id that
    // try has (and the render's own, all it once had), then archived, so its
    // revision is refused.
    let member = w.member.clone();
    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    let kept = pill_hub::attachments::keep_upload(&stores, &first, Some("Clips.zip"), Some("application/zip"), 1_900_000_000_000).unwrap().id;
    let args = json!({ "project": w.studio, "name": "Clips.zip", "media_type": "application/zip", "source": { "kind": "artifact", "attachment": kept }, "render_job_id": id });
    let mut left: Option<DeliverableId> = None;
    for call in [format!("render-{id}"), format!("render-{id}-{}", pill_proto::sha256_hex(&first))] {
        let made = Box::pin(w.hub.way.send(member.clone(), Some(format!("deliverable-register:{thread}:{call}")), "deliverable.register", args.clone(), Vec::new())).await.unwrap();
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } = made.output else { panic!("{made:?}") };
        assert!(left.as_ref().is_none_or(|left| *left == deliverable), "one deliverable, whichever id finds it");
        left = Some(deliverable);
    }
    let left = left.unwrap();
    w.done(&member, "deliverable.archive", json!({ "deliverable": left })).await;

    // The same file again is that same try: its registration found, its
    // revision refused.
    let refused = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/first.zip" })).await.unwrap();
    assert!(refused["render"]["error"].as_str().is_some_and(|why| why.starts_with("Output not registered · ") && why.contains("archived") && why.ends_with(&format!(" · a deliverable ({left}) was left with no revision"))), "and names what it left: {refused}");
    assert!(refused["render"].get("deliverable_id").is_none(), "{refused}");

    let done = w.call(&thread, "media_render_update", json!({ "render": id, "state": "succeeded", "output_file_path": "/w/second.zip" })).await.unwrap();
    assert!(done["render"].get("error").is_none(), "{done}");
    let made: DeliverableId = serde_json::from_value(done["render"]["deliverable_id"].clone()).unwrap_or_else(|_| panic!("registered: {done}"));
    assert_ne!(made, left, "a deliverable of its own");
    assert!(w.streamed(&made).await == second, "the second file's bytes, not the first's");
    let (left, made) = (w.deliverable(&left).await, w.deliverable(&made).await);
    assert_ne!(made.source, left.source, "a kept file of its own");
    assert_eq!((left.revision_count, made.revision_count, made.render_job_id.as_deref()), (0, 1, Some(id.as_str())));
}

/// A thread on a machine ([`on_a_machine`]) that says each piece it is
/// asked for (its path, and where it begins), and answers it with `answer`:
/// at once, or, one that `waits`, once `open`.
async fn on_a_gated_machine(
    w: &mut World,
    open: Arc<std::sync::atomic::AtomicBool>,
    waits: impl Fn(&ReadFile) -> bool + Send + Sync + 'static,
    answer: impl Fn(&ReadFile) -> NodeFrame + Send + Sync + 'static,
) -> (ThreadId, tokio::sync::mpsc::UnboundedReceiver<(String, u64)>) {
    let (told, asked) = tokio::sync::mpsc::unbounded_channel();
    let thread = on_a_machine(w, |mut suite| async move {
        let mut held = Vec::new();
        while !told.is_closed() {
            let open = open.load(std::sync::atomic::Ordering::SeqCst);
            if open {
                for order in held.drain(..) {
                    suite.send(&answer(&order)).await;
                }
            }
            if let Ok(HubFrame::ReadFile(order)) = suite.next(Duration::from_millis(50)).await {
                let _ = told.send((order.path.clone(), order.offset));
                if !open && waits(&order) {
                    held.push(order);
                } else {
                    suite.send(&answer(&order)).await;
                }
            }
        }
    })
    .await;
    (thread, asked)
}

async fn next_asked(asked: &mut tokio::sync::mpsc::UnboundedReceiver<(String, u64)>) -> (String, u64) {
    tokio::time::timeout(Duration::from_secs(10), asked.recv()).await.expect("a file is read").unwrap()
}

/// Commits of large files take all the room there is for them: one more
/// reads no further than its size, holding nothing, until one of them is
/// done, then lands. Meanwhile a small one lands at once, one over a
/// machine's own file (read whole beside it) waits as a large one does, and
/// a path refused is refused at once, whatever room is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_render_commits_of_files_share_room_by_size() {
    use pill_hub::deliverables::{COMMIT_HELD_MOST, COMMIT_HELD_SMALL};
    use std::sync::atomic::{AtomicBool, Ordering};
    const LARGE: [u64; 4] = [64, 64, 64, 48];
    const { assert!((LARGE[0] + LARGE[1] + LARGE[2] + LARGE[3]) * MIB == COMMIT_HELD_MOST - COMMIT_HELD_SMALL) };
    let mut w = world("niw7-commit-room").await;
    let open = Arc::new(AtomicBool::new(false));
    // A large file's first piece at once, and no more of it: gone once open.
    // `stuck` ones answer nothing until then.
    let (thread, mut asked) = on_a_gated_machine(
        &mut w,
        open.clone(),
        |order| order.path.starts_with("/w/stuck") || (order.path.starts_with("/w/large") && order.offset > 0),
        |order| {
            let large = order.path.strip_prefix("/w/large-").and_then(|n| n.parse::<usize>().ok());
            match (large, order.path.as_str()) {
                (Some(_), _) if order.offset > 0 => piece_of(order, None),
                (Some(n), _) => piece_of(order, Some(LARGE[n] * MIB)),
                (None, "/w/next.mp4") => piece_of(order, Some(2 * MIB)),
                _ => piece_of(order, Some(1_000)),
            }
        },
    )
    .await;
    let args = |path: &str| json!({ "name": "Clip.mp4", "media_type": "video/mp4", "file_path": path, "summary": "A clip" });
    let (tools, as_thread) = (w.hub.tools.clone(), thread.clone());
    let begin = |call: String, args: Value| {
        let (tools, thread) = (tools.clone(), as_thread.clone());
        tokio::spawn(async move { Box::pin(tools.call_as_thread(&thread, &call, "deliverable_commit", args)).await })
    };
    let ended = |commit: tokio::task::JoinHandle<(String, Option<String>)>| async move { tokio::time::timeout(Duration::from_secs(30), commit).await.expect("the commit ends").unwrap() };

    // The machine's own file, registered with no revision yet.
    let (member, id) = (w.member.clone(), thread.clone());
    let place = w.hub.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.and_then(|row| row.place))).await.unwrap().expect("its place");
    let node = w.hub.record.read(move |store| Ok(store.find::<pill_proto::Place>(place.as_str())?.and_then(|place| place.node))).await.unwrap().expect("its machine");
    let source = json!({ "kind": "node", "node": node, "path": "/w/book.md" });
    let studio = w.studio.clone();
    let made = Box::pin(w.hub.way.send(member, Some("niw7-book".into()), "deliverable.register", json!({ "project": studio, "name": "Book.md", "media_type": "text/markdown", "source": source }), Vec::new())).await.unwrap();
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: book, .. } } = made.output else { panic!("{made:?}") };

    let large: Vec<_> = (0..LARGE.len()).map(|n| begin(format!("large-{n}"), args(&format!("/w/large-{n}")))).collect();
    let mut reading = std::collections::BTreeSet::new();
    while reading.len() < LARGE.len() {
        let (path, offset) = next_asked(&mut asked).await;
        if path.starts_with("/w/large") && offset > 0 {
            reading.insert(path);
        }
    }
    let next = begin("next".into(), args("/w/next.mp4"));
    assert_eq!(next_asked(&mut asked).await, ("/w/next.mp4".to_owned(), 0), "its size is known");
    let over = begin("over".into(), json!({ "deliverable": book, "text": "# Another book\n", "state": "committed", "summary": "Another" }));
    let more = tokio::time::timeout(Duration::from_millis(750), asked.recv()).await;
    assert!(more.is_err(), "read with no room for it: {more:?}");

    for n in 0..3 {
        let (answer, error) = ended(begin(format!("small-{n}"), args(&format!("/w/small-{n}.mp4")))).await;
        assert!(error.is_none() && answer.contains("\"committed\""), "small {n}: {error:?} {answer}");
        assert_eq!(next_asked(&mut asked).await, (format!("/w/small-{n}.mp4"), 0));
    }

    // No room left for a small one either: a path refused still is, at once.
    let stuck: Vec<_> = (0..COMMIT_HELD_SMALL / MIB).map(|n| begin(format!("stuck-{n}"), args(&format!("/w/stuck-{n}")))).collect();
    for _ in &stuck {
        assert!(next_asked(&mut asked).await.0.starts_with("/w/stuck"));
    }
    let small = begin("small-waits".into(), args("/w/small.mp4"));
    // The writer runs on no machine.
    let nowhere = w.writer.clone();
    for (who, path, says) in [(&thread, "/etc/passwd", "outside the folders"), (&thread, "/w/../etc/passwd", "climb out"), (&nowhere, "/w/small.mp4", "none of the owner's machines")] {
        let refused = tokio::time::timeout(Duration::from_secs(5), w.call(who, "deliverable_commit", args(path))).await.unwrap_or_else(|_| panic!("{path} waited for room")).unwrap_err();
        assert!(refused.contains("read_refused") && refused.contains(says), "{path}: {refused}");
    }
    let more = tokio::time::timeout(Duration::from_millis(300), asked.recv()).await;
    assert!(more.is_err() && !small.is_finished(), "read with no room for it, or for a path refused: {more:?}");

    open.store(true, Ordering::SeqCst);
    for commit in large {
        let (answer, error) = ended(commit).await;
        assert!(error.as_deref().is_some_and(|why| why.contains("bytes_not_found")), "gone: {error:?} {answer}");
    }
    for commit in stuck.into_iter().chain([next, small, over]) {
        let (answer, error) = ended(commit).await;
        assert!(error.is_none() && answer.contains("\"revision\""), "{error:?} {answer}");
    }
    let mut after = Vec::new();
    while let Ok(piece) = asked.try_recv() {
        after.push(piece);
    }
    for piece in [("/w/next.mp4", 0), ("/w/next.mp4", MIB), ("/w/book.md", 0)] {
        assert!(after.contains(&(piece.0.to_owned(), piece.1)), "{piece:?} read once there was room: {after:?}");
    }
}
