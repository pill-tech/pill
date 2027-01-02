//! Retention enforcement end to end (`architecture/integrations/
//! retention-enforcement`): a thread calls a retention-bound integration
//! (Google Workspace's), so the hub stamps what it then writes to the wiki,
//! the board and the decision ledger with it, whatever the thread sends;
//! the integration's disconnect purges all of it from the record, every
//! search and Memory, lets go of the provider's sign-in (DL-4, through
//! `MemoryCredentials`), and leaves the thread's session owed a purge
//! (its node away). A thread that never called it writes untagged, and
//! keeps what it wrote; a member's write is never tagged by what it sends.
//! The purge is kept on disk, and runs once more a while after (calls in
//! flight). A secondary profile's removal takes only what was written
//! after calling it, never its sibling's. A fork of a thread that called
//! it carries its taint: the disconnect and the TTL sweep redact the copy
//! and purge what the fork wrote, as they do its source's. An owner's own
//! plugin of a long id is purged and swept by every name its profiles'
//! servers had, those since removed or renamed too; and a setup step a
//! thread runs on the member's direct word purges as his own does.
//!
//! Run with `cargo test -p pill-hub --test retention_e2e`.

mod common;

use std::sync::Arc;

use common::{Client, Scratch};
use pill_hub::custom_plugins::{sha256_of, CustomPluginState, StoredCustomPlugin};
use pill_hub::deliverable_providers::google_workspace::{GoogleWorkspaceProvider, ID};
use pill_hub::deliverable_providers::{MemoryCredentials, ProviderToken};
use pill_hub::mcp_proxy::integration_server_name;
use pill_hub::remote_mcp::{HttpRequest, HttpResponse, Transport};
use pill_hub::retention::{purge, replay, scope_of, Matcher, ProfileRef, Scope, Sweep, RECONCILE_AFTER_MS};
use pill_hub::transcripts::{RetentionJob, RetentionSpan, REDACTED_ACTION_LABEL};
use pill_proto::transcript::{ActionState, EntryBody};
use pill_proto::wire::{ActionDetail, EntryFrame};
use pill_proto::{BoardPost, BoardSchedule, DecisionRow, DecisionStatus, IntegrationProfileId, RetentionSource, ScheduleState, ThreadId, WikiPage, REDACTED_RECORD_TEXT};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
/// Google Workspace's catalog id, as its connection, its profiles and its
/// disconnect name it.
const GWS: &str = "google-workspace";

/// A Google that is never reached: the purge only lets go of its sign-in.
#[derive(Clone)]
struct Nowhere;

impl Transport for Nowhere {
    async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, String> {
        Err("never called".into())
    }
}

/// A thread's tool call, as the thread: its answer, or its refusal.
async fn call(hub: &pill_hub::Hub, thread: &ThreadId, n: u32, tool: &str, args: Value) -> Result<Value, String> {
    let (content, error) = Box::pin(hub.tools.call_as_thread(thread, &format!("retention-{n}"), tool, args)).await;
    match error {
        None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
        Some(why) => Err(why),
    }
}

/// Google Workspace's catalog entry as it will ship: bounded by its terms.
/// The hub's catalog for these tests: Google Workspace's, as it will ship
/// (a hosted MCP server, its retention policy), alone. Made once, before
/// any hub reads its catalog.
fn bound_catalog() {
    static MADE: std::sync::Once = std::sync::Once::new();
    MADE.call_once(|| {
        let root = std::env::temp_dir().join(format!("pill-retention-e2e-{}", std::process::id()));
        let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/courtlistener");
        let to = root.join("integrations").join(GWS);
        std::fs::create_dir_all(&to).unwrap();
        for file in std::fs::read_dir(&from).unwrap().flatten() {
            if file.path().is_file() {
                std::fs::copy(file.path(), to.join(file.file_name())).unwrap();
            }
        }
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(to.join("pill-plugin.json")).unwrap()).unwrap();
        manifest["id"] = json!(format!("dev.pill.{GWS}"));
        manifest["name"] = json!("Google Workspace");
        manifest["retention"] = json!({ "purge_on_disconnect": true, "derived_max_days": 30 });
        std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
        std::env::set_var("PILL_HUB_PLUGINS", &root);
        assert!(pill_hub::integrations::catalog().get(GWS).is_some_and(|entry| entry.manifest.retention.is_some()), "the bound catalog is the hub's");
    });
}

fn workspace_entry() -> pill_hub::integrations::Entry {
    bound_catalog();
    let mut entry = pill_hub::integrations::catalog().iter().next().expect("a built-in").clone();
    entry.id = GWS.to_owned();
    entry.manifest.retention = Some(pill_plugin::integration::RetentionPolicy { purge_on_disconnect: true, derived_max_days: Some(30), terms_url: None });
    entry
}

struct World {
    _scratch: Scratch,
    clock: Arc<pill_hub::ManualClock>,
    hub: pill_hub::Hub,
    member: Client,
    project: String,
}

async fn world(name: &str) -> World {
    bound_catalog();
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let project = member.created("project.create", json!({ "name": "Docs" }));
    World { _scratch: scratch, clock, hub, member, project }
}

impl World {
    fn thread(&mut self, title: &str) -> ThreadId {
        ThreadId::parse(&self.member.created("thread.create", json!({ "project": self.project, "title": title }))).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_purges_what_a_thread_wrote_after_calling_a_bound_integration() {
    let mut w = world("retention-e2e").await;
    let (hub, clock, project) = (&w.hub, w.clock.clone(), w.project.clone());
    let reader = ThreadId::parse(&w.member.created("thread.create", json!({ "project": project, "title": "Read the drive" }))).unwrap();
    let other = ThreadId::parse(&w.member.created("thread.create", json!({ "project": project, "title": "Plan the launch" }))).unwrap();
    let credentials = MemoryCredentials::new();
    credentials.set(ID, None, ProviderToken::new("ya29.test", false));
    hub.way.deliverable_providers().registry().register(Arc::new(GoogleWorkspaceProvider::new(Nowhere, credentials.clone())));

    // The reader called Google Workspace in its session (the proxy, or an
    // `integration_exec` run, says so); the other thread did not.
    hub.transcripts.taint(&reader, GWS, None, Some("drive_search"), T0);

    call(hub, &reader, 1, "wiki_write", json!({ "slug": "q4-figures", "title": "Q4 figures", "body": "Zephyrine revenue from the drive." })).await.unwrap();
    // A tag a thread sends of its own is never kept (refused as a field its
    // tool does not take, or replaced by the hub's word).
    let forged = json!([{ "integration_id": "dev.pill.nothing", "at": 1 }]);
    let _ = call(hub, &other, 6, "board_post", json!({ "channel": "research", "body": "Forged.", "retention_sources": forged })).await;
    call(hub, &reader, 2, "board_post", json!({ "channel": "research", "body": "Zephyrine summary of the inbox." })).await.unwrap();
    call(hub, &reader, 3, "decision_record", json!({ "title": "Zephyrine budget", "statement": "Use the zephyrine numbers" })).await.unwrap();
    call(hub, &other, 4, "wiki_write", json!({ "slug": "launch", "title": "Launch", "body": "Plover launch checklist." })).await.unwrap();
    call(hub, &other, 5, "board_post", json!({ "channel": "research", "body": "Plover survey moved." })).await.unwrap();
    // A member's own write is never tagged, whatever it sends.
    w.member.done("wiki.write", json!({ "project": project, "slug": "member-notes", "title": "Member notes", "body": "Member plover note.", "retention_sources": [{ "integration_id": GWS, "at": 1 }] }));
    // A task a member seeded, completed by the reader with what it found:
    // its result is the reader's words.
    let seeded = w.member.done("board.task_create", json!({ "project": project, "channel": "work", "text": "Total the figures" }));
    let task = seeded["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("{seeded}"));
    let claimed = call(hub, &reader, 7, "board_task_claim", json!({ "seq": task })).await;
    let moved = call(hub, &reader, 8, "board_task_move", json!({ "seq": task, "to": "completed", "note": "Zephyrine total 42" })).await;
    let scheduled = call(hub, &reader, 9, "board_schedule", json!({ "channel": "research", "body": "Zephyrine weekly digest", "in": 3600 })).await;

    let pages: Vec<WikiPage> = hub.record.read(|store| store.all::<WikiPage>()).await.unwrap();
    let figures = pages.iter().find(|p| p.slug == "q4-figures").unwrap();
    assert_eq!(figures.retention_sources, vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: T0 }], "stamped by the hub, never the thread's own");
    assert!(pages.iter().find(|p| p.slug == "launch").unwrap().retention_sources.is_empty(), "a thread that never called it writes untagged");
    let posts: Vec<BoardPost> = hub.record.read(|store| store.all::<BoardPost>()).await.unwrap();
    assert!(posts.iter().all(|p| p.retention_sources.iter().all(|s| s.integration_id == GWS)), "a thread's own tag is never kept");
    assert!(pages.iter().find(|p| p.slug == "member-notes").unwrap().retention_sources.is_empty(), "a member's own tag is never kept");
    let done_task = posts.iter().find(|p| p.seq == task).unwrap();
    if claimed.is_ok() && moved.is_ok() {
        assert_eq!(done_task.task.as_ref().and_then(|t| t.result.as_deref()), Some("Zephyrine total 42"), "{done_task:?}");
        assert!(!done_task.retention_sources.is_empty(), "a task's result stamps its post: {done_task:?}");
    } else {
        panic!("the reader could not complete the task: {claimed:?} {moved:?}");
    }
    assert!(scheduled.is_ok(), "{scheduled:?}");
    let schedules: Vec<BoardSchedule> = hub.record.read(|store| store.all::<BoardSchedule>()).await.unwrap();
    assert!(schedules.iter().any(|s| s.body.contains("ephyrine") && !s.retention_sources.is_empty()), "{schedules:?}");

    // Disconnected: everything of it goes.
    let catalog = pill_hub::integrations::Catalog::of([workspace_entry()]);
    let scope = Scope::whole(GWS);
    let matcher = Matcher::for_scope(&workspace_entry(), &scope, &catalog);
    let done = purge(&hub.way, &scope, matcher, RetentionSpan::default(), true).await.unwrap();
    assert!(done.record, "{done}");
    assert_eq!(done.threads, 1, "{done}");
    assert_eq!(done.sessions_owed, 1, "its node is away: its next turn starts fresh ({done})");
    assert!(hub.transcripts.session_purge_owed(&reader));
    assert!(!credentials.holds(ID), "the provider's sign-in is let go, by the catalog id");
    for id in ["google-workspace", "dev.pill.google-workspace"] {
        assert_eq!(pill_hub::deliverable_providers::provider_of_integration(id), Some(ID), "{id}");
    }
    assert_eq!(pill_hub::deliverable_providers::provider_of_integration("github"), None);

    let pages: Vec<WikiPage> = hub.record.read(|store| store.all::<WikiPage>()).await.unwrap();
    let figures = pages.iter().find(|p| p.slug == "q4-figures").unwrap();
    assert!(figures.archived && figures.body == REDACTED_RECORD_TEXT, "{figures:?}");
    assert_eq!(pages.iter().find(|p| p.slug == "launch").unwrap().body, "Plover launch checklist.");
    let posts: Vec<BoardPost> = hub.record.read(|store| store.all::<BoardPost>()).await.unwrap();
    assert!(posts.iter().all(|p| !p.body.contains("ephyrine")));
    assert!(posts.iter().any(|p| p.body == "Plover survey moved." && !p.deleted));
    assert_eq!(pages.iter().find(|p| p.slug == "member-notes").unwrap().body, "Member plover note.", "a member's own stays");
    let done_task = posts.iter().find(|p| p.seq == task).unwrap();
    let held = done_task.task.as_ref().unwrap();
    assert!(held.result.is_none() && held.reason.as_deref().is_none_or(|r| !r.contains("ephyrine")) && held.blocked.is_none(), "a finished task's result is scrubbed: {held:?}");
    let schedules: Vec<BoardSchedule> = hub.record.read(|store| store.all::<BoardSchedule>()).await.unwrap();
    assert!(schedules.iter().all(|s| !s.body.contains("ephyrine") && s.state != ScheduleState::Live), "{schedules:?}");
    let decisions: Vec<DecisionRow> = hub.record.read(|store| store.all::<DecisionRow>()).await.unwrap();
    assert!(decisions.iter().all(|d| d.status == DecisionStatus::Retracted && !d.statement.contains("ephyrine")));
    let words = read(&mut w.member, "wiki.search", json!({ "project": project, "query": "zephyrine", "archived": true }));
    assert!(words["pages"].as_array().is_none_or(Vec::is_empty), "{words}");

    // Kept on disk for its second pass (a call in flight as it ran): run
    // again once due, then let go, with nothing left to write.
    let jobs: Vec<_> = hub.transcripts.retention_jobs().into_iter().filter(|job| !job.sweep).collect();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert!(jobs[0].reconciled && jobs[0].due_at > T0 && jobs[0].span.before == Some(T0), "held to when it was disconnected: {jobs:?}");
    assert!(jobs[0].done.documents, "its documents are never let go of twice");
    replay(&hub.way).await;
    assert_eq!(hub.transcripts.retention_jobs().iter().filter(|job| !job.sweep).count(), 1, "not due yet");
    clock.advance(RECONCILE_AFTER_MS + 1);
    replay(&hub.way).await;
    assert!(hub.transcripts.retention_jobs().iter().all(|job| job.sweep), "all done: let go");

    // Again: nothing left to do, and nothing written.
    let again = purge(&hub.way, &scope, Matcher::for_scope(&workspace_entry(), &scope, &catalog), RetentionSpan::default(), true).await.unwrap();
    assert!(!again.record, "{again}");
}

/// A call asked before the disconnect that tainted its thread only once
/// answered, after it (a resource list): the first pass finds nothing of it,
/// and the second takes what the thread wrote since. A thread that first
/// called it after the disconnect (connected again) keeps what it wrote.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnects_second_pass_takes_what_was_asked_before_it_and_answered_after() {
    let mut w = world("retention-across").await;
    let (across, since) = (w.thread("List the drive"), w.thread("Read it again"));
    let (hub, clock) = (&w.hub, w.clock.clone());
    let scope = Scope::whole(GWS);
    let matcher = Matcher::for_scope(&workspace_entry(), &scope, &pill_hub::integrations::Catalog::of([workspace_entry()]));
    let first = purge(&hub.way, &scope, matcher, RetentionSpan::default(), false).await.unwrap();
    assert_eq!((first.threads, first.record), (0, false), "{first}");

    clock.advance(1_000);
    hub.transcripts.taint_between(&across, GWS, None, None, Some("google-workspace_drive"), T0 - 1_000, T0 + 1_000);
    hub.transcripts.taint(&since, GWS, None, Some("drive_search"), T0 + 1_000);
    for (n, thread, slug) in [(1, &across, "listed"), (2, &since, "read-again")] {
        call(hub, thread, n, "wiki_write", json!({ "slug": slug, "title": slug, "body": "Zephyrine files." })).await.unwrap();
    }

    clock.advance(RECONCILE_AFTER_MS + 1);
    replay(&hub.way).await;
    let pages: Vec<WikiPage> = hub.record.read(|store| store.all::<WikiPage>()).await.unwrap();
    let page = |slug: &str| pages.iter().find(|page| page.slug == slug).unwrap();
    assert!(page("listed").archived && page("listed").body == REDACTED_RECORD_TEXT, "{:?}", page("listed"));
    assert!(hub.transcripts.session_purge_owed(&across));
    assert_eq!(page("read-again").body, "Zephyrine files.", "called after the disconnect");
    assert!(!hub.transcripts.session_purge_owed(&since));
}

/// What a tainted thread files, asks and puts out as a page is stamped too,
/// and goes with the integration: its item's and ask's words (the open ask
/// withdrawn), its page's content, which the hub no longer keeps once no
/// page names it, and what a purged version reads as is kept in its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_purges_a_tainted_threads_items_asks_and_pages() {
    let mut w = world("retention-e2e-secondary").await;
    let reader = w.thread("Read the drive");
    let (hub, project) = (&w.hub, w.project.clone());
    hub.transcripts.taint(&reader, GWS, None, Some("drive_search"), T0);
    // A file the thread kept to show with its ask, and one the member keeps.
    let stores = pill_hub::attachments::Stores::under(&hub.config.data);
    let in_project = Some(pill_proto::ProjectId::parse(&project).unwrap());
    let chart = pill_hub::attachments::keep_ask_bytes(&stores, b"zephyrine chart", Some("chart.txt"), Some("text/plain"), &pill_hub::attachments::Sender::Work(in_project), Some(&reader), T0, 1 << 20).unwrap();
    let own = pill_hub::attachments::keep_ask_bytes(&stores, b"plover notes", Some("notes.txt"), Some("text/plain"), &pill_hub::attachments::Sender::Owner, None, T0, 1 << 20).unwrap();
    let filed = call(hub, &reader, 1, "item_file", json!({ "project": project, "title": "Zephyrine follow-up", "body": "Zephyrine invoice from the drive." })).await.unwrap_or_else(|e| panic!("{e}"));
    let item = filed["item"].as_str().or_else(|| filed["output"]["item"].as_str()).unwrap_or_else(|| panic!("{filed}")).to_owned();
    let asked = call(
        hub,
        &reader,
        2,
        "ask_raise",
        json!({ "title": "Zephyrine reply", "context": "The zephyrine invoice from the drive needs a reply before Friday, so the owner decides what it says.", "parts": [{ "kind": "text", "question": format!("What should the zephyrine reply say? See {} and {}.", chart.id, own.id) }] }),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    let ask = asked["ask"].as_str().or_else(|| asked["ask"]["id"].as_str()).or_else(|| asked["output"]["ask"]["id"].as_str()).unwrap_or_else(|| panic!("{asked}")).to_owned();
    let made = call(hub, &reader, 3, "page_create", json!({ "project": project, "title": "Zephyrine digest", "kind": "markdown", "content": "# Zephyrine digest\n\nFigures from the drive." })).await.unwrap_or_else(|e| panic!("{e}"));
    let pages: Vec<pill_proto::Page> = hub.record.read(|store| store.all::<pill_proto::Page>()).await.unwrap();
    let page = pages.iter().find(|p| p.title == "Zephyrine digest").unwrap_or_else(|| panic!("{made}"));
    assert!(!page.retention_sources.is_empty() && !page.versions[0].retention_sources.is_empty(), "{page:?}");
    let blob = page.versions[0].blob.clone();
    let kept = hub.config.data.join("pages").join(&blob["sha256:".len()..]);
    assert!(kept.exists(), "the hub keeps its content");
    let items: Vec<pill_proto::Item> = hub.record.read(|store| store.all::<pill_proto::Item>()).await.unwrap();
    assert!(items.iter().any(|i| i.id.as_str() == item && !i.retention_sources.is_empty()), "{items:?}");

    let catalog = pill_hub::integrations::Catalog::of([workspace_entry()]);
    let scope = Scope::whole(GWS);
    let done = purge(&hub.way, &scope, Matcher::for_scope(&workspace_entry(), &scope, &catalog), RetentionSpan::default(), false).await.unwrap();
    assert!(done.record, "{done}");
    let items: Vec<pill_proto::Item> = hub.record.read(|store| store.all::<pill_proto::Item>()).await.unwrap();
    let row = items.iter().find(|i| i.id.as_str() == item).unwrap();
    assert!(!row.title.contains("ephyrine") && row.body == REDACTED_RECORD_TEXT, "{row:?}");
    let asks: Vec<pill_proto::Ask> = hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap();
    let row = asks.iter().find(|a| a.id.as_str() == ask).unwrap();
    assert_eq!(row.state, pill_proto::AskState::Withdrawn);
    assert!(!serde_json::to_string(row).unwrap().contains("ephyrine"), "{row:?}");
    let pages: Vec<pill_proto::Page> = hub.record.read(|store| store.all::<pill_proto::Page>()).await.unwrap();
    let row = pages.iter().find(|p| p.id == page.id).unwrap();
    assert_eq!(row.versions[0].blob, pill_proto::REDACTED_PAGE_BLOB);
    assert!(!kept.exists(), "no page names its content: the hub lets it go");
    let redacted = hub.config.data.join("pages").join(&pill_proto::REDACTED_PAGE_BLOB["sha256:".len()..]);
    assert_eq!(std::fs::read_to_string(redacted).unwrap(), REDACTED_RECORD_TEXT, "what a purged version reads as is kept");
    assert!(!std::path::Path::new(&chart.path).exists() && pill_hub::attachments::made_in(&stores.uploads, &chart.id).is_none(), "the file the thread kept for its ask goes with it");
    assert!(std::path::Path::new(&own.path).exists(), "one the thread did not keep stays");
    assert!(hub.transcripts.retention_jobs().iter().all(|job| job.page_blobs.is_empty() && job.kept_files.is_empty()), "nothing left owed");
}

/// A thread's `item_update` carries the hub's tags, and its item only what
/// it wrote: the title sent as it was beside a cleared body tags nothing
/// and is not purged; new words do, and go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tainted_threads_item_update_tags_its_item_only_by_new_words() {
    async fn item(hub: &pill_hub::Hub, id: &str) -> pill_proto::Item {
        let items: Vec<pill_proto::Item> = hub.record.read(|store| store.all::<pill_proto::Item>()).await.unwrap();
        items.into_iter().find(|i| i.id.as_str() == id).unwrap_or_else(|| panic!("no {id}"))
    }
    let mut w = world("retention-e2e-item-update").await;
    let reader = w.thread("Read the drive");
    let mut filed = |title: &str| {
        let filed = w.member.done("item.file", json!({ "thread": reader.as_str(), "title": title, "body": "The first draft.", "auto_dispatch": false }));
        filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned()
    };
    let (cleared, written) = (filed("Plover seating plan"), filed("Plover menu"));
    w.hub.transcripts.taint(&reader, GWS, None, Some("drive_search"), T0);

    call(&w.hub, &reader, 1, "item_update", json!({ "item": cleared, "title": "Plover seating plan", "body": "" })).await.unwrap_or_else(|e| panic!("{e}"));
    call(&w.hub, &reader, 2, "item_update", json!({ "item": written, "title": "Plover menu", "body": "Zephyrine menu from the drive." })).await.unwrap_or_else(|e| panic!("{e}"));
    let row = item(&w.hub, &cleared).await;
    assert!(row.body.is_empty() && row.retention_sources.is_empty(), "no new words: {row:?}");
    let row = item(&w.hub, &written).await;
    assert_eq!(row.retention_sources, vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: T0 }], "the hub's tag: {row:?}");

    let scope = Scope::whole(GWS);
    let catalog = pill_hub::integrations::Catalog::of([workspace_entry()]);
    let done = purge(&w.hub.way, &scope, Matcher::for_scope(&workspace_entry(), &scope, &catalog), RetentionSpan::default(), false).await.unwrap();
    assert!(done.record, "{done}");
    assert_eq!(item(&w.hub, &cleared).await.title, "Plover seating plan", "a title it left as it was stays");
    assert_eq!(item(&w.hub, &written).await.body, REDACTED_RECORD_TEXT);
}

/// A hub stopped after the record let go of a purge's page versions and
/// asks, before it let go of what it keeps of them: the job kept what it
/// owed, so it lets go of them when it runs again, though the record has
/// nothing due any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_stopped_before_letting_go_of_its_files_lets_go_of_them_when_it_runs_again() {
    let mut w = world("retention-e2e-stopped").await;
    let reader = w.thread("Read the drive");
    let (hub, project) = (&w.hub, w.project.clone());
    hub.transcripts.taint(&reader, GWS, None, Some("drive_search"), T0);
    let stores = pill_hub::attachments::Stores::under(&hub.config.data);
    let chart = pill_hub::attachments::keep_ask_bytes(&stores, b"zephyrine chart", Some("chart.txt"), Some("text/plain"), &pill_hub::attachments::Sender::Work(None), Some(&reader), T0, 1 << 20).unwrap();
    call(hub, &reader, 1, "page_create", json!({ "project": project, "title": "Zephyrine digest", "kind": "markdown", "content": "# Zephyrine digest\n\nFigures from the drive." })).await.unwrap_or_else(|e| panic!("{e}"));
    let pages: Vec<pill_proto::Page> = hub.record.read(|store| store.all::<pill_proto::Page>()).await.unwrap();
    let blob = pages.iter().find(|p| p.title == "Zephyrine digest").unwrap().versions[0].blob.clone();
    let kept = hub.config.data.join("pages").join(&blob["sha256:".len()..]);

    // The record stage got as far as the purge, its job keeping what it owes.
    let entry = workspace_entry();
    let catalog = pill_hub::integrations::Catalog::of([entry.clone()]);
    let scope = Scope::whole(GWS);
    let mut job = pill_hub::retention::new_job(&hub.way, &scope, &Matcher::for_scope(&entry, &scope, &catalog), RetentionSpan::default(), false);
    job.done = pill_hub::transcripts::RetentionStages { transcripts: true, record: false, documents: true, sessions: true, triggers: true };
    job.page_blobs = vec![blob.clone()];
    job.kept_files = vec![chart.id.to_string()];
    hub.transcripts.keep_retention_job(&job).await.unwrap();
    let order = pill_proto::RetentionPurge { integration_id: GWS.into(), profile_id: None, before: job.span.before, threads: Vec::new(), integration_name: None };
    hub.record.hub("retention:stopped", pill_proto::Command::HubRetentionPurge(order)).await.unwrap();
    assert!(kept.exists() && std::path::Path::new(&chart.path).exists(), "the record let go; the hub had not");

    assert!(replay(&hub.way).await >= 1);
    assert!(!kept.exists(), "its page's content goes when it runs again");
    assert!(!std::path::Path::new(&chart.path).exists(), "and its ask's file");
    let left = hub.transcripts.retention_jobs();
    let again = left.iter().find(|kept| kept.id == job.id).expect("kept for its second pass");
    assert!(again.page_blobs.is_empty() && again.kept_files.is_empty() && again.reconciled, "{again:?}");
}

/// `G9`: what the integration's triggers keep between polls goes with its
/// disconnect too, in the hub at once, and is owed by the machine that ran
/// them while that is away; nothing of an integration nothing bounds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_forgets_what_the_integrations_triggers_keep() {
    use pill_trigger_engine::{TriggerKey, TriggerStore};
    let mut w = world("retention-triggers").await;
    let studio = "nod_01JD0000000000000000000001";
    w.member.done("node.pair", json!({ "id": studio, "name": "studio", "public_key": pill_hub::keys::digest("the-key-of-the-studio") }));
    let hub = &w.hub;
    let store = TriggerStore::open(&hub.config.data).unwrap();
    let kept = |integration: &str, profile: &str| TriggerKey { routine: format!("rtn_{integration}_{profile}"), integration: integration.into(), profile: profile.into(), trigger: "files.changed".into() };
    let bound = pill_proto::integrations_exec::TriggerHow { purge_on_disconnect: true, keep_days: Some(30), ..Default::default() };
    for (key, how) in [(kept(GWS, "work"), &bound), (kept(GWS, "home"), &bound), (kept("github", "work"), &Default::default())] {
        store.start(&key, "", T0).unwrap();
        store.hold(&key, how, T0).unwrap();
        store.record(&key, Some("c1"), &["id:1".into()], true, T0).unwrap();
    }
    let has = |integration: &str, profile: &str| store.is_seen(&kept(integration, profile), "id:1").unwrap();
    let entry = workspace_entry();
    let catalog = pill_hub::integrations::Catalog::of([entry.clone()]);
    let work = ProfileRef { id: "ipf_01J00000000000000000000001".parse().unwrap(), slug: "work".into(), name: "Work".into() };
    let mut scope = Scope { profile: Some(work), include_bare: false, ..Scope::whole(GWS) };
    scope.held.nodes = vec![studio.parse().unwrap(), "nod_01JD0000000000000000000009".parse().unwrap()];
    let why = purge(&hub.way, &scope, Matcher::for_scope(&entry, &scope, &catalog), RetentionSpan::default(), true).await.unwrap_err();
    assert!(why.contains("1 machine(s) away"), "one no longer paired owes nothing: {why}");
    assert!(!has(GWS, "work") && has(GWS, "home") && has("github", "work"));
    let owed = hub.transcripts.retention_jobs().into_iter().find(|job| job.triggers.is_some()).expect("kept until that machine is back");
    let triggers = owed.triggers.as_ref().unwrap();
    assert_eq!((owed.done.triggers, triggers.nodes.len(), &triggers.profiles[1]), (false, 1, &"work".to_owned()), "not reached yet");
    // The whole integration, and every profile's.
    let whole = Scope::whole(GWS);
    purge(&hub.way, &whole, Matcher::for_scope(&entry, &whole, &catalog), RetentionSpan::default(), true).await.unwrap();
    assert!(!has(GWS, "home") && has("github", "work"));
    // One never disconnected keeps nothing past its days: swept as the rest is.
    store.start(&kept(GWS, "home"), "", T0).unwrap();
    store.hold(&kept(GWS, "home"), &bound, T0).unwrap();
    store.record(&kept(GWS, "home"), Some("c1"), &["id:1".into()], true, T0).unwrap();
    assert!(has(GWS, "home"));
    w.clock.advance(31 * 86_400_000);
    Sweep::default().tick(&hub.way).await;
    assert!(!has(GWS, "home") && has("github", "work"));
}

/// `78640` M3 and M5: a machine away holds back only what it is itself to
/// forget. The second pass over all the rest runs in its time; and connected
/// again before that machine is back, the old sign-in's state goes there as it
/// comes, while the new one's in the hub stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_away_forgets_its_triggers_as_it_is_back_and_holds_up_nothing_else() {
    use common::{Greeted, StandIn};
    use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, INTEGRATION_EXEC_FEATURE};
    use pill_proto::wire::{HubFrame, NodeFrame, INTEGRATION_TRIGGER_V3_FEATURE};
    use pill_trigger_engine::{TriggerKey, TriggerStore};
    let mut w = world("retention-triggers-away").await;
    let (studio, studio_key) = ("nod_01JD0000000000000000000001", "the-key-of-the-studio");
    w.member.done("node.pair", json!({ "id": studio, "name": "studio", "public_key": pill_hub::keys::digest(studio_key) }));
    let entry = workspace_entry();
    let catalog = pill_hub::integrations::Catalog::of([entry.clone()]);
    let mut scope = Scope::whole(GWS);
    scope.held.nodes = vec![studio.parse().unwrap()];
    let why = purge(&w.hub.way, &scope, Matcher::for_scope(&entry, &scope, &catalog), RetentionSpan::default(), true).await.unwrap_err();
    assert!(why.contains("1 machine(s) away"), "{why}");
    let job = |hub: &pill_hub::Hub| hub.transcripts.retention_jobs().into_iter().find(|job| job.triggers.is_some());
    let first = job(&w.hub).expect("kept");
    assert!(first.reconciled && !first.done.transcripts && first.due_at == T0 + RECONCILE_AFTER_MS, "its second pass is on its way: {first:?}");

    // Connected again, with a trigger of the new sign-in's in the hub.
    w.clock.advance(RECONCILE_AFTER_MS);
    w.member.done("integration.connect", json!({ "integration_id": GWS }));
    let store = TriggerStore::open(&w.hub.config.data).unwrap();
    let key = TriggerKey { routine: "rtn_new".into(), integration: GWS.into(), profile: "work".into(), trigger: "files.changed".into() };
    store.start(&key, "", T0).unwrap();
    store.record(&key, Some("c1"), &["id:1".into()], true, T0).unwrap();
    replay(&w.hub.way).await;
    let second = job(&w.hub).expect("still owed by the studio");
    let done = &second.done;
    assert!(done.transcripts && done.record && done.documents && done.sessions && !done.triggers, "{second:?}");
    assert_eq!(second.triggers.as_ref().unwrap().owed.len(), 1);

    let address = format!("ws://{}", w.hub.node_address());
    let features = ["durable_steer", INTEGRATION_EXEC_FEATURE, INTEGRATION_TRIGGER_V3_FEATURE];
    let mut node = match StandIn::hello_full(&address, studio, studio_key, None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let asked = node
        .until("its triggers' purge", |frame| match frame {
            HubFrame::Integration(order) if matches!(order.op, IntegrationOp::TriggerStatePurge { .. }) => Some(order.clone()),
            _ => None,
        })
        .await;
    assert_eq!(asked.op, IntegrationOp::TriggerStatePurge { integration_id: GWS.into(), profiles: Vec::new() });
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: asked.id, result: IntegrationResult::TriggerStateCleared { removed: 1 } })).await;
    let started = std::time::Instant::now();
    while job(&w.hub).is_some_and(|job| !job.triggers.unwrap().owed.is_empty()) {
        assert!(started.elapsed() < PATIENCE, "{:?}", job(&w.hub));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // A run that read the job before that machine answered goes by it as it is
    // kept now: nothing more is asked of the studio, where the new sign-in's
    // triggers may have begun, and the job is over. Twice: over, it is no more.
    for _ in 0..2 {
        while let Err(why) = pill_hub::retention::run_job(&w.hub.way, second.clone()).await {
            // The run that asked the studio has yet to let go of it.
            assert!(why.contains("running already") && started.elapsed() < PATIENCE, "{why}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(job(&w.hub).is_none(), "all of it done: {:?}", job(&w.hub));
    }
    while let Ok(frame) = node.next(std::time::Duration::from_millis(300)).await {
        assert!(!matches!(&frame, HubFrame::Integration(order) if matches!(order.op, IntegrationOp::TriggerStatePurge { .. })), "asked again: {frame:?}");
    }
    assert!(store.is_seen(&key, "id:1").unwrap(), "the new sign-in's own was never touched");
}

/// `79365` P2: connected again before the purge's first pass came to its
/// triggers, the new sign-in's may have begun on any machine. That pass then
/// asks none to forget them, as it leaves the hub's own be; nor is one asked as
/// it is back meanwhile. Only one an earlier try found away is asked, by the
/// second pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_pass_after_a_reconnect_makes_no_trigger_start_afresh() {
    use common::{Greeted, StandIn};
    use pill_hub::retention::{new_job, run_job};
    use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, INTEGRATION_EXEC_FEATURE};
    use pill_proto::wire::{HubFrame, NodeFrame, INTEGRATION_TRIGGER_V3_FEATURE};
    use pill_trigger_engine::{TriggerKey, TriggerStore};
    fn purges(frame: &HubFrame) -> Option<IntegrationOrder> {
        match frame {
            HubFrame::Integration(order) if matches!(order.op, IntegrationOp::TriggerStatePurge { .. }) => Some(order.clone()),
            _ => None,
        }
    }
    async fn asked_nothing(node: &mut StandIn, when: &str) {
        while let Ok(frame) = node.next(std::time::Duration::from_millis(300)).await {
            assert!(purges(&frame).is_none(), "{when}: {frame:?}");
        }
    }
    let (studio, studio_key) = ("nod_01JD0000000000000000000001", "the-key-of-the-studio");
    for found_away in [false, true] {
        let mut w = world(&format!("retention-triggers-first-{found_away}")).await;
        w.member.done("node.pair", json!({ "id": studio, "name": "studio", "public_key": pill_hub::keys::digest(studio_key) }));
        let entry = workspace_entry();
        let catalog = pill_hub::integrations::Catalog::of([entry.clone()]);
        let mut scope = Scope::whole(GWS);
        scope.held.nodes = vec![studio.parse().unwrap()];
        let mut first = new_job(&w.hub.way, &scope, &Matcher::for_scope(&entry, &scope, &catalog), RetentionSpan::default(), true);
        // Tried before, another of its stages not done: what is still owed was away.
        first.attempts = u32::from(found_away);
        w.hub.transcripts.keep_retention_job(&first).await.unwrap();
        let job = |hub: &pill_hub::Hub| hub.transcripts.retention_jobs().into_iter().find(|job| job.id == first.id);

        w.clock.advance(1_000);
        w.member.done("integration.connect", json!({ "integration_id": GWS }));
        let store = TriggerStore::open(&w.hub.config.data).unwrap();
        let key = TriggerKey { routine: "rtn_new".into(), integration: GWS.into(), profile: "work".into(), trigger: "files.changed".into() };
        store.start(&key, "", T0).unwrap();
        store.record(&key, Some("c1"), &["id:1".into()], true, T0).unwrap();
        let address = format!("ws://{}", w.hub.node_address());
        let features = ["durable_steer", INTEGRATION_EXEC_FEATURE, INTEGRATION_TRIGGER_V3_FEATURE];
        let mut node = match StandIn::hello_full(&address, studio, studio_key, None, false, &features).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        asked_nothing(&mut node, "as it is back").await;

        let started = std::time::Instant::now();
        while let Err(why) = run_job(&w.hub.way, first.clone()).await {
            assert!(why.contains("running already") && started.elapsed() < PATIENCE, "{why}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        asked_nothing(&mut node, "by the first pass").await;
        let second = job(&w.hub).expect("kept for its second pass");
        assert!(second.reconciled && second.triggers.as_ref().unwrap().nodes.len() == usize::from(found_away), "{second:?}");

        w.clock.advance(RECONCILE_AFTER_MS);
        if found_away {
            let (_, ()) = tokio::join!(replay(&w.hub.way), async {
                let asked = node.until("the purge it was away for", purges).await;
                node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: asked.id, result: IntegrationResult::TriggerStateCleared { removed: 1 } })).await;
            });
        } else {
            replay(&w.hub.way).await;
        }
        asked_nothing(&mut node, "after").await;
        assert!(job(&w.hub).is_none(), "all of it done: {:?}", job(&w.hub));
        assert!(store.is_seen(&key, "id:1").unwrap(), "the hub's own of the new sign-in stays");
    }
}

/// A secondary profile's removal, another profile kept: only what a thread
/// wrote after calling it as that profile goes; what its sibling's thread
/// wrote, and a thread whose calls named no profile, stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_secondary_profiles_removal_keeps_its_siblings_data() {
    let mut w = world("retention-e2e-profile").await;
    let (work_thread, home_thread) = (w.thread("Work mail"), w.thread("Home mail"));
    let hub = &w.hub;
    let mut ids = pill_proto::IdGen::new();
    let work: IntegrationProfileId = ids.id(T0);
    let home: IntegrationProfileId = ids.id(T0);
    hub.transcripts.taint(&work_thread, GWS, Some(&work), Some("gws_work_search"), T0);
    hub.transcripts.taint(&home_thread, GWS, Some(&home), Some("gws_home_search"), T0);
    call(hub, &work_thread, 1, "board_post", json!({ "channel": "mail", "body": "Zephyrine work inbox." })).await.unwrap();
    call(hub, &home_thread, 2, "board_post", json!({ "channel": "mail", "body": "Plover home inbox." })).await.unwrap();
    call(hub, &home_thread, 3, "wiki_write", json!({ "slug": "home", "title": "Home", "body": "Plover home notes." })).await.unwrap();

    let entry = workspace_entry();
    let catalog = pill_hub::integrations::Catalog::of([entry.clone()]);
    let scope = Scope { integration_id: GWS.into(), profile: Some(ProfileRef { id: work.clone(), slug: "work".into(), name: "Work".into() }), include_bare: false, held: Default::default() };
    let done = purge(&hub.way, &scope, Matcher::for_scope(&entry, &scope, &catalog), RetentionSpan::default(), false).await.unwrap();
    assert!(done.record && done.threads == 1, "{done}");
    assert!(hub.transcripts.session_purge_owed(&work_thread) && !hub.transcripts.session_purge_owed(&home_thread), "only its own thread's session");
    let posts: Vec<BoardPost> = hub.record.read(|store| store.all::<BoardPost>()).await.unwrap();
    assert!(posts.iter().all(|p| !p.body.contains("ephyrine")));
    assert!(posts.iter().any(|p| p.body == "Plover home inbox." && !p.deleted), "its sibling's stays: {posts:?}");
    let pages: Vec<WikiPage> = hub.record.read(|store| store.all::<WikiPage>()).await.unwrap();
    assert_eq!(pages.iter().find(|p| p.slug == "home").unwrap().body, "Plover home notes.");
    assert!(!hub.transcripts.retention_sources(&home_thread).is_empty(), "the sibling's thread is still tagged");
}

async fn posts(hub: &pill_hub::Hub) -> Vec<BoardPost> {
    hub.record.read(|store| store.all::<BoardPost>()).await.unwrap()
}

async fn page(hub: &pill_hub::Hub, slug: &str) -> WikiPage {
    let slug = slug.to_owned();
    hub.record.read(move |store| Ok(store.all::<WikiPage>()?.into_iter().find(|p| p.slug == slug))).await.unwrap().expect("the page")
}

/// The most a poll below waits: far past what a purge takes, for a machine
/// busy with the whole suite. One that comes true ends at once.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);

/// Waits (at most [`PATIENCE`]) for the record's board to say `done`.
async fn until_posts(hub: &pill_hub::Hub, what: &str, done: impl Fn(&[BoardPost]) -> bool) {
    let started = std::time::Instant::now();
    while !done(&posts(hub).await) {
        assert!(started.elapsed() < PATIENCE, "{what}: {:?}; purges kept: {:?}", posts(hub).await.iter().map(|p| (&p.body, p.deleted)).collect::<Vec<_>>(), hub.transcripts.retention_jobs());
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Waits (at most [`PATIENCE`]) for the first pass of `profile`'s own purge
/// (none: the whole integration's) to be done, all its stages: a post goes
/// in the second, the provider's sign-in only in the third.
async fn until_first_pass(hub: &pill_hub::Hub, what: &str, profile: Option<&IntegrationProfileId>) -> RetentionJob {
    let started = std::time::Instant::now();
    loop {
        let jobs = hub.transcripts.retention_jobs();
        if let Some(job) = jobs.iter().find(|job| !job.sweep && job.reconciled && job.scope.profile_id.as_deref() == profile.map(|p| p.as_str())) {
            return job.clone();
        }
        assert!(started.elapsed() < PATIENCE, "{what}: {jobs:?}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Sweeps until `cutoff` is Google Workspace's watermark (at most
/// [`PATIENCE`]): a sweep passes an integration over while another of it is
/// under way, and the hub's own, as it started, may still be on a stalled
/// machine.
async fn sweep_through(hub: &pill_hub::Hub, cutoff: i64) {
    let started = std::time::Instant::now();
    loop {
        Sweep::default().run(&hub.way).await;
        let swept = hub.transcripts.swept_to(GWS);
        if swept == Some(cutoff) {
            return;
        }
        assert!(started.elapsed() < PATIENCE, "swept to {swept:?}, not {cutoff}; purges kept: {:?}", hub.transcripts.retention_jobs());
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn live(posts: &[BoardPost], body: &str) -> bool {
    posts.iter().any(|p| p.body == body && !p.deleted)
}

/// P1: a tainted thread's write to a pinned page is held for the owner's
/// yes; approved, it lands with the hub's tags (applied as the owner, whose
/// own writes carry none), and the integration's disconnect takes it back
/// to the owner's clean version.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_held_write_keeps_its_tags_and_goes_with_its_integration() {
    let mut w = world("retention-e2e-held").await;
    let project = w.project.clone();
    w.member.done("wiki.write", json!({ "project": project, "slug": "plan", "title": "Plan", "summary": "The plan", "body": "Plover plan." }));
    w.member.done("wiki.pin", json!({ "project": project, "slug": "plan", "pinned": true }));
    let reader = w.thread("Read the drive");
    w.hub.transcripts.taint(&reader, GWS, None, Some("drive_search"), T0);
    let held = call(&w.hub, &reader, 1, "wiki_write", json!({ "slug": "plan", "title": "Plan", "summary": "The plan", "body": "Zephyrine plan from the drive.", "expected_version": 1, "change_summary": "Figures from the drive" })).await;
    assert!(held.is_ok(), "{held:?}");
    assert_eq!(page(&w.hub, "plan").await.body, "Plover plan.", "held for the yes");
    let asks = w.member.asks_of(reader.as_str());
    let ask = asks.iter().find(|ask| ask["parts"][0]["id"].is_string()).unwrap_or_else(|| panic!("{asks:?}"));
    let (id, part) = (ask["id"].as_str().unwrap().to_owned(), ask["parts"][0]["id"].as_str().unwrap().to_owned());
    // Its session cleared before the yes: the tags must come from the
    // stamp kept on the held write itself, not from a live taint.
    w.hub.transcripts.session_cleared(&reader, T0, false);
    assert!(w.hub.transcripts.retention_sources(&reader).is_empty());
    w.member.done("ask.answer", json!({ "ask": id, "part": part, "value": { "kind": "yes" } }));
    let mut landed = page(&w.hub, "plan").await;
    for _ in 0..200 {
        if landed.body.contains("ephyrine") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        landed = page(&w.hub, "plan").await;
    }
    assert_eq!(landed.retention_sources, vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: T0 }], "approved, it keeps the hub's tags: {landed:?}");

    let scope = Scope::whole(GWS);
    let catalog = pill_hub::integrations::Catalog::of([workspace_entry()]);
    let done = purge(&w.hub.way, &scope, Matcher::for_scope(&workspace_entry(), &scope, &catalog), RetentionSpan::default(), false).await.unwrap();
    assert!(done.record, "{done}");
    let back = page(&w.hub, "plan").await;
    assert_eq!(back.body, "Plover plan.", "back to the owner's clean version: {back:?}");
    assert!(back.retention_sources.is_empty() && back.pinned);
}

/// A call told again under its id (its answer lost) after its thread called
/// the integration, or after its session was cleared: the same call, answered
/// as it was and never refused as another under its id. The post is written
/// once, tagged as it was when written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_told_again_once_its_threads_calls_changed_is_answered_as_it_was() {
    let mut w = world("retention-e2e-again").await;
    let thread = w.thread("Read the drive");
    let before = json!({ "channel": "research", "body": "Plover survey moved." });
    let after = json!({ "channel": "research", "body": "Zephyrine summary of the inbox." });

    let seq = |posted: &Value| posted["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("{posted}"));
    let first = call(&w.hub, &thread, 1, "board_post", before.clone()).await.unwrap();
    w.hub.transcripts.taint(&thread, GWS, None, Some("drive_search"), T0);
    assert_eq!(seq(&call(&w.hub, &thread, 1, "board_post", before).await.unwrap()), seq(&first), "told again once it called the integration");

    let second = call(&w.hub, &thread, 2, "board_post", after.clone()).await.unwrap();
    w.hub.transcripts.session_cleared(&thread, T0, false);
    assert!(w.hub.transcripts.retention_sources(&thread).is_empty());
    assert_eq!(seq(&call(&w.hub, &thread, 2, "board_post", after).await.unwrap()), seq(&second), "told again once its session was cleared");
    assert_ne!(seq(&first), seq(&second));

    let posts = posts(&w.hub).await;
    let tags = |body: &str| posts.iter().filter(|post| post.body == body).map(|post| post.retention_sources.clone()).collect::<Vec<_>>();
    assert_eq!(tags("Plover survey moved."), vec![Vec::new()], "once, untagged: written before the call");
    assert_eq!(tags("Zephyrine summary of the inbox."), vec![vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: T0 }]], "once, its tag kept");
}

/// P2-6 + P2-2: the way in's own triggers purge. A secondary profile's
/// removal takes what its thread wrote and leaves its sibling's; the
/// integration's disconnect takes the rest and lets go of the provider's
/// sign-in. Connected again at once, what comes after (a new call, a
/// tagged write, a new sign-in) outlives the disconnect's second pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_way_ins_triggers_purge_and_a_reconnect_keeps_what_came_after() {
    let mut w = world("retention-e2e-triggers").await;
    let (work_thread, home_thread) = (w.thread("Work mail"), w.thread("Home mail"));
    let connection = w.member.created("integration.connect", json!({ "integration_id": GWS }));
    let work = IntegrationProfileId::parse(&w.member.created("integration.profile_add", json!({ "integration_id": GWS, "name": "Work", "slug": "work", "account_label": "me@work" }))).unwrap();
    let home = IntegrationProfileId::parse(&w.member.created("integration.profile_add", json!({ "integration_id": GWS, "name": "Home", "slug": "home", "account_label": "me@home" }))).unwrap();
    let credentials = MemoryCredentials::new();
    credentials.set(ID, None, ProviderToken::new("ya29.before", false));
    w.hub.way.deliverable_providers().registry().register(Arc::new(GoogleWorkspaceProvider::new(Nowhere, credentials.clone())));
    w.hub.transcripts.taint(&work_thread, GWS, Some(&work), Some("search"), T0);
    w.hub.transcripts.taint(&home_thread, GWS, Some(&home), Some("search"), T0);
    call(&w.hub, &work_thread, 1, "board_post", json!({ "channel": "mail", "body": "Zephyrine work inbox." })).await.unwrap();
    call(&w.hub, &home_thread, 2, "board_post", json!({ "channel": "mail", "body": "Plover home inbox." })).await.unwrap();

    // The secondary profile's removal, through the way in.
    w.member.done("integration.profile_remove", json!({ "profile": work }));
    until_posts(&w.hub, "the work profile's post goes", |posts| !live(posts, "Zephyrine work inbox.")).await;
    assert!(live(&posts(&w.hub).await, "Plover home inbox."), "its sibling's stays");

    // The integration's disconnect, through the way in.
    w.member.done("integration.disconnect", json!({ "connection": connection }));
    until_posts(&w.hub, "the home profile's post goes", |posts| !live(posts, "Plover home inbox.")).await;
    // Each its own: the removed profile's says nothing of the disconnect's.
    // Both done before the reconnect, so neither runs into the new sign-in.
    until_first_pass(&w.hub, "the removed profile's first pass", Some(&work)).await;
    let job = until_first_pass(&w.hub, "the disconnect's first pass", None).await;
    assert_eq!(job.span.before, Some(T0), "held to the disconnect: {job:?}");
    assert!(!credentials.holds(ID), "the provider's sign-in was let go");

    // Connected again at once: a new sign-in, a new call and its write.
    w.clock.advance(1_000);
    w.member.created("integration.connect", json!({ "integration_id": GWS }));
    credentials.set(ID, None, ProviderToken::new("ya29.after", false));
    let fresh = w.thread("After the reconnect");
    w.hub.transcripts.taint(&fresh, GWS, None, Some("search"), T0 + 1_000);
    call(&w.hub, &fresh, 3, "board_post", json!({ "channel": "mail", "body": "Osprey after the reconnect." })).await.unwrap();

    // The disconnect's second pass: what came after stays.
    // (A pass still finishing on the task that ran it is run by a later
    // replay: tried again until each is let go.)
    w.clock.advance(RECONCILE_AFTER_MS + 1);
    let started = std::time::Instant::now();
    loop {
        replay(&w.hub.way).await;
        let jobs = w.hub.transcripts.retention_jobs();
        if jobs.iter().all(|job| job.sweep) {
            break;
        }
        assert!(started.elapsed() < PATIENCE, "its second pass done, let go: {jobs:?}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let after = posts(&w.hub).await;
    let osprey = after.iter().find(|p| p.body == "Osprey after the reconnect.").expect("kept");
    assert!(!osprey.deleted && !osprey.retention_sources.is_empty(), "{osprey:?}");
    assert!(credentials.holds(ID), "the new sign-in is never let go by the old disconnect");
    assert!(!w.hub.transcripts.session_purge_owed(&fresh), "nor is the new thread's session");
}

/// P2-6: the hourly sweep takes what is older than `derived_max_days` and
/// keeps its watermark on disk; what is younger stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_takes_what_is_past_its_days_and_keeps_its_watermark() {
    let mut w = world("retention-e2e-sweep").await;
    // The hub's own sweep as it started is done first: a sweep of an
    // integration still owed holds the next one back.
    for _ in 0..200 {
        if !w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep), "the hub's first sweep is done");
    let (old, young) = (w.thread("Old reads"), w.thread("New reads"));
    w.hub.transcripts.taint(&old, GWS, None, Some("search"), T0);
    call(&w.hub, &old, 1, "board_post", json!({ "channel": "mail", "body": "Zephyrine old summary." })).await.unwrap();
    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    w.hub.transcripts.taint(&young, GWS, None, Some("search"), now);
    call(&w.hub, &young, 2, "board_post", json!({ "channel": "mail", "body": "Plover fresh summary." })).await.unwrap();

    Sweep::default().run(&w.hub.way).await;
    let after = posts(&w.hub).await;
    assert!(!live(&after, "Zephyrine old summary."), "past its 30 days: gone");
    assert!(live(&after, "Plover fresh summary."), "younger: kept");
    let cutoff = now - 30 * 86_400_000;
    assert_eq!(w.hub.transcripts.swept_to(GWS), Some(cutoff), "its watermark is kept");
    w.clock.set(now + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(w.hub.transcripts.swept_to(GWS), Some(cutoff + 3_600_000), "and moves on with the next pass");
    assert!(live(&posts(&w.hub).await, "Plover fresh summary."));
}

/// `thread`'s conversation as a node wrote it, at `at`: a call of
/// Google Workspace's tool by the bare name a harness gives it, what it
/// found, and what the thread said of it. The node it wrote from, to write
/// more of it ([`drive_call`]).
async fn read_the_drive(hub: &pill_hub::Hub, thread: &ThreadId, at: i64) -> pill_proto::NodeId {
    read_by(hub, thread, at, "drive_search").await
}

/// [`read_the_drive`], the call named `tool`.
async fn read_by(hub: &pill_hub::Hub, thread: &ThreadId, at: i64, tool: &str) -> pill_proto::NodeId {
    let node: pill_proto::NodeId = pill_proto::IdGen::new().id(at);
    call_by(hub, &node, thread, 1, at, tool).await;
    let said = EntryFrame { thread: thread.clone(), seq: 2, at, block: 2, open: false, entry: Some(EntryBody::Text { text: "Plover is the codename.".into() }), detail: None, turn: None, ask: None, retract: false };
    assert_eq!(hub.transcripts.take(&node, &said), pill_hub::transcripts::Taken::Next);
    hub.transcripts.write(&node, said).await;
    hub.transcripts.flush().await;
    node
}

/// A call of Google Workspace's tool by its bare name, as `node` wrote it
/// for `thread`: piece (and block) `seq`, at `at`.
async fn drive_call(hub: &pill_hub::Hub, node: &pill_proto::NodeId, thread: &ThreadId, seq: u64, at: i64) {
    call_by(hub, node, thread, seq, at, "drive_search").await;
}

/// [`drive_call`], the call named `tool`.
async fn call_by(hub: &pill_hub::Hub, node: &pill_proto::NodeId, thread: &ThreadId, seq: u64, at: i64, tool: &str) {
    let action = EntryFrame {
        thread: thread.clone(),
        seq,
        at,
        block: seq,
        open: false,
        entry: Some(EntryBody::Action { label: "Searched the drive for zephyrine".into(), state: ActionState::Done, output: Some("zephyrine revenue sheet".into()), job: None, subagent: None, category: None, tool_id: Some(tool.into()), visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        detail: Some(ActionDetail { tool: tool.into(), input: Some(json!({ "q": "zephyrine" })), output: Some("zephyrine revenue sheet".into()), ..ActionDetail::default() }),
        turn: None,
        ask: None,
        retract: false,
    };
    assert_eq!(hub.transcripts.take(node, &action), pill_hub::transcripts::Taken::Next);
    hub.transcripts.write(node, action).await;
    hub.transcripts.flush().await;
}

/// The label of `thread`'s piece `seq`, when it is an action.
fn label_of(hub: &pill_hub::Hub, thread: &ThreadId, seq: u64) -> Option<String> {
    hub.transcripts.read(thread, 0, 50, false).unwrap().into_iter().find(|p| p.seq == seq).and_then(|p| match p.entry {
        Some(EntryBody::Action { label, .. }) => Some(label),
        _ => None,
    })
}

/// A member forks a thread that called Google Workspace by a bare name:
/// the fork is tainted as its source is, so what it writes is stamped with
/// it, and the disconnect redacts the copy's call (by the name its source
/// was seen calling it by), purges what the fork wrote, and owes the
/// fork's session a purge too. A fork cut short before the call carries
/// nothing, and keeps what it writes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_purges_a_forks_copy_and_what_the_fork_wrote() {
    let mut w = world("retention-e2e-fork").await;
    let reader = w.thread("Read the drive");
    let hub = &w.hub;
    hub.transcripts.taint(&reader, GWS, None, Some("drive_search"), T0);
    read_the_drive(hub, &reader, T0).await;

    let fork = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": reader }))).unwrap();
    assert_eq!(hub.transcripts.retention_sources(&fork), vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: T0 }], "tainted as its source is");
    assert_eq!(label_of(hub, &fork, 1).as_deref(), Some("Searched the drive for zephyrine"), "the copy holds the call");
    call(hub, &fork, 1, "wiki_write", json!({ "slug": "fork-figures", "title": "Fork figures", "body": "Zephyrine figures, from the fork." })).await.unwrap();
    let pages: Vec<WikiPage> = hub.record.read(|store| store.all::<WikiPage>()).await.unwrap();
    assert_eq!(pages.iter().find(|p| p.slug == "fork-figures").unwrap().retention_sources, vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: T0 }], "what the fork writes is stamped");

    let catalog = pill_hub::integrations::Catalog::of([workspace_entry()]);
    let scope = Scope::whole(GWS);
    let done = purge(&hub.way, &scope, Matcher::for_scope(&workspace_entry(), &scope, &catalog), RetentionSpan::default(), true).await.unwrap();
    assert!(done.record, "{done}");
    assert_eq!(label_of(hub, &fork, 1).as_deref(), Some(REDACTED_ACTION_LABEL), "the copy's bare-named call is redacted");
    assert_eq!(label_of(hub, &reader, 1).as_deref(), Some(REDACTED_ACTION_LABEL));
    assert!(hub.transcripts.action_detail(&fork, 1).unwrap().is_none(), "what it was given and returned is gone");
    assert!(hub.transcripts.session_purge_owed(&fork) && hub.transcripts.session_purge_owed(&reader), "both sessions owe a purge");
    let pages: Vec<WikiPage> = hub.record.read(|store| store.all::<WikiPage>()).await.unwrap();
    let figures = pages.iter().find(|p| p.slug == "fork-figures").unwrap();
    assert!(figures.archived && figures.body == REDACTED_RECORD_TEXT, "{figures:?}");
}

/// A fork cut short before its source called Google Workspace carries no
/// taint: what it writes stays untagged through a disconnect.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fork_cut_before_the_call_carries_nothing() {
    let mut w = world("retention-e2e-fork-early").await;
    let source = w.thread("Plan, then read");
    let hub = &w.hub;
    let node: pill_proto::NodeId = pill_proto::IdGen::new().id(T0);
    let plan = EntryFrame { thread: source.clone(), seq: 1, at: T0, block: 1, open: false, entry: Some(EntryBody::Text { text: "Plover plan first.".into() }), detail: None, turn: None, ask: None, retract: false };
    assert_eq!(hub.transcripts.take(&node, &plan), pill_hub::transcripts::Taken::Next);
    hub.transcripts.write(&node, plan.clone()).await;
    let later = T0 + 3_600_000;
    let call_piece = EntryFrame {
        seq: 2,
        block: 2,
        at: later,
        entry: Some(EntryBody::Action { label: "Searched the drive".into(), state: ActionState::Done, output: Some("zephyrine".into()), job: None, subagent: None, category: None, tool_id: Some("drive_search".into()), visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        ..plan.clone()
    };
    assert_eq!(hub.transcripts.take(&node, &call_piece), pill_hub::transcripts::Taken::Next);
    hub.transcripts.write(&node, call_piece).await;
    hub.transcripts.taint(&source, GWS, None, Some("drive_search"), later);
    hub.transcripts.flush().await;

    let early = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": source, "upto": 1 }))).unwrap();
    assert!(!hub.transcripts.tainted(&early), "cut short before the call");
    call(hub, &early, 1, "board_post", json!({ "channel": "plans", "body": "Plover plan, forked." })).await.unwrap();
    let catalog = pill_hub::integrations::Catalog::of([workspace_entry()]);
    let scope = Scope::whole(GWS);
    purge(&hub.way, &scope, Matcher::for_scope(&workspace_entry(), &scope, &catalog), RetentionSpan::default(), true).await.unwrap();
    assert!(live(&posts(hub).await, "Plover plan, forked."), "untagged: kept");
    assert!(!hub.transcripts.session_purge_owed(&early));
}

/// A hub that holds no action a day old, and no thread that called a bound
/// integration, sweeps nothing and keeps no watermark for it; a month-old
/// call no thread was seen making (its session's taint never kept) is still
/// found by its name and goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_runs_for_an_old_call_alone_and_not_for_nothing() {
    let mut w = world("retention-e2e-idle-sweep").await;
    let old = w.thread("Old reads");
    read_by(&w.hub, &old, T0, "mcp__google-workspace__drive_search").await;
    w.clock.set(T0 + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(w.hub.transcripts.swept_to(GWS), None, "an hour old: nothing to sweep");
    assert_ne!(label_of(&w.hub, &old, 1).as_deref(), Some(REDACTED_ACTION_LABEL));

    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(label_of(&w.hub, &old, 1).as_deref(), Some(REDACTED_ACTION_LABEL), "past its 30 days: redacted");
    assert_eq!(w.hub.transcripts.swept_to(GWS), Some(now - 30 * 86_400_000));
}

/// What a thread wrote after calling a bound integration goes past its days
/// though the thread is forgotten since (a hidden check-in removed): its
/// taint, history and pieces are gone with it, and the tag its post keeps in
/// the record is all that says a sweep is due.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_takes_what_a_thread_forgotten_since_wrote() {
    let mut w = world("retention-e2e-forgotten").await;
    let gone = w.thread("Check-in");
    w.hub.transcripts.taint(&gone, GWS, None, Some("search"), T0);
    call(&w.hub, &gone, 1, "board_post", json!({ "channel": "mail", "body": "Zephyrine check-in summary." })).await.unwrap();
    w.hub.transcripts.forget(&gone);
    w.hub.transcripts.flush().await;

    // Younger than its days: due to be looked at, and kept.
    w.clock.set(T0 + 2 * 86_400_000);
    Sweep::default().run(&w.hub.way).await;
    assert!(live(&posts(&w.hub).await, "Zephyrine check-in summary."), "two days old: kept");

    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    assert_eq!(w.hub.transcripts.retention_could_take(now), Ok(false), "the premise: nothing is left of it in the transcripts");
    sweep_through(&w.hub, now - 30 * 86_400_000).await;
    assert!(!live(&posts(&w.hub).await, "Zephyrine check-in summary."), "past its 30 days: gone");
    assert!(!w.hub.record.read(|store| store.retention_tagged()).await.unwrap(), "its tag with it: the next sweep has nothing to look for");
}

/// A fork of a thread past its integration's `derived_max_days`: the TTL
/// sweep redacts the fork's copy and purges what the fork wrote then, as
/// it does its source's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_takes_a_forks_copy_past_its_days() {
    let mut w = world("retention-e2e-fork-sweep").await;
    for _ in 0..200 {
        if !w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep), "the hub's first sweep is done");
    let old = w.thread("Old reads");
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), T0);
    read_the_drive(&w.hub, &old, T0).await;
    let fork = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": old }))).unwrap();
    call(&w.hub, &fork, 1, "board_post", json!({ "channel": "mail", "body": "Zephyrine forked summary." })).await.unwrap();
    assert!(live(&posts(&w.hub).await, "Zephyrine forked summary."));

    w.clock.set(T0 + 31 * 86_400_000);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(label_of(&w.hub, &fork, 1).as_deref(), Some(REDACTED_ACTION_LABEL), "past its 30 days: the copy's call is redacted");
    assert!(!live(&posts(&w.hub).await, "Zephyrine forked summary."), "and what the fork wrote then is gone");
}

/// A fork of a thread whose taint a sweep already took (its session
/// purged since: history alone) keeps that window as history, never as
/// held: what the fork writes after it is untagged, and the next sweep
/// leaves it, owing the fork's session nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fork_of_a_swept_thread_keeps_what_it_writes_through_the_next_sweep() {
    let mut w = world("retention-e2e-fork-swept").await;
    for _ in 0..200 {
        if !w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep), "the hub's first sweep is done");
    let old = w.thread("Old reads");
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), T0);
    read_the_drive(&w.hub, &old, T0).await;

    // Past its 30 days: the sweep takes the call and owes the session a
    // purge; the purge is paid, so the taint is history alone.
    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(label_of(&w.hub, &old, 1).as_deref(), Some(REDACTED_ACTION_LABEL));
    assert!(w.hub.transcripts.session_purge_owed(&old));
    w.hub.transcripts.session_cleared(&old, now, false);
    assert!(!w.hub.transcripts.tainted(&old) && !w.hub.transcripts.session_purge_owed(&old), "history alone");

    let fork = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": old }))).unwrap();
    assert!(!w.hub.transcripts.tainted(&fork) && w.hub.transcripts.retention_sources(&fork).is_empty(), "never held by the fork");
    call(&w.hub, &fork, 1, "board_post", json!({ "channel": "mail", "body": "Plover plan, after the fork." })).await.unwrap();
    let written = posts(&w.hub).await;
    assert!(written.iter().any(|p| p.body == "Plover plan, after the fork." && p.retention_sources.is_empty()), "written untagged");

    w.clock.set(now + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert!(live(&posts(&w.hub).await, "Plover plan, after the fork."), "the next sweep leaves it");
    assert!(!w.hub.transcripts.session_purge_owed(&fork), "and owes the fork's session nothing");
}

/// A fork of a thread a sweep took whose session is yet to be purged (a
/// sandbox or offline node purges it on its next turn) keeps the swept
/// window as history, never as held: the source still owes its purge, the
/// fork nothing; what the fork writes after it is untagged, and the next
/// sweep leaves it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fork_of_a_swept_thread_yet_to_be_purged_keeps_what_it_writes_through_the_next_sweep() {
    let mut w = world("retention-e2e-fork-swept-unpaid").await;
    for _ in 0..200 {
        if !w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep), "the hub's first sweep is done");
    let old = w.thread("Old reads");
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), T0);
    read_the_drive(&w.hub, &old, T0).await;

    // Past its 30 days: the sweep takes the call and owes the session a
    // purge, not yet paid: the source still holds its taint.
    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(label_of(&w.hub, &old, 1).as_deref(), Some(REDACTED_ACTION_LABEL));
    assert!(w.hub.transcripts.tainted(&old) && w.hub.transcripts.session_purge_owed(&old), "held, its purge owed");

    let fork = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": old }))).unwrap();
    assert_eq!(label_of(&w.hub, &fork, 1).as_deref(), Some(REDACTED_ACTION_LABEL), "the copy is of what the sweep left");
    assert!(!w.hub.transcripts.tainted(&fork) && w.hub.transcripts.retention_sources(&fork).is_empty(), "never held by the fork");
    assert!(!w.hub.transcripts.session_purge_owed(&fork), "the source's purge is never the fork's");
    call(&w.hub, &fork, 1, "board_post", json!({ "channel": "mail", "body": "Plover plan, after an unpaid fork." })).await.unwrap();
    let written = posts(&w.hub).await;
    assert!(written.iter().any(|p| p.body == "Plover plan, after an unpaid fork." && p.retention_sources.is_empty()), "written untagged");

    w.clock.set(now + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert!(live(&posts(&w.hub).await, "Plover plan, after an unpaid fork."), "the next sweep leaves it");
    assert!(!w.hub.transcripts.session_purge_owed(&fork), "and owes the fork's session nothing");
    assert!(w.hub.transcripts.session_purge_owed(&old), "the source still owes its own");
}

/// A fork of a thread a sweep took whose session is yet to be purged, and
/// that called the integration again after the sweep's mark in no piece its
/// copy holds (none to time it by), holds its taint whole from the source's
/// first call (fail-closed): what the fork writes is stamped from then, so
/// the next sweep takes it and owes the fork's session a purge, as it does
/// its source's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fork_of_a_thread_whose_calls_straddle_the_sweep_holds_it_whole_from_the_first() {
    let mut w = world("retention-e2e-fork-swept-straddle").await;
    for _ in 0..200 {
        if !w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!w.hub.transcripts.retention_jobs().iter().any(|job| job.sweep), "the hub's first sweep is done");
    let old = w.thread("Old reads");
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), T0);
    read_the_drive(&w.hub, &old, T0).await;
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), T0 + 20 * 86_400_000);

    // Past the first call's 30 days, not the second's: the sweep's mark
    // falls between them, and the session's purge is not yet paid.
    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(w.hub.transcripts.swept_to(GWS), Some(T0 + 86_400_000), "the mark falls between the calls");
    assert!(w.hub.transcripts.tainted(&old) && w.hub.transcripts.session_purge_owed(&old), "held, its purge owed");

    let fork = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": old }))).unwrap();
    let held = vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: T0 }];
    assert!(w.hub.transcripts.tainted(&fork), "held by the fork");
    assert_eq!(w.hub.transcripts.retention_sources(&fork), held, "whole, from the source's first call");
    assert!(!w.hub.transcripts.session_purge_owed(&fork), "the source's purge is never the fork's");
    call(&w.hub, &fork, 1, "board_post", json!({ "channel": "mail", "body": "Plover plan, after a straddling fork." })).await.unwrap();
    let written = posts(&w.hub).await;
    assert!(written.iter().any(|p| p.body == "Plover plan, after a straddling fork." && p.retention_sources == held), "stamped from the first call: {written:?}");

    w.clock.set(now + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert!(!live(&posts(&w.hub).await, "Plover plan, after a straddling fork."), "the next sweep takes it");
    assert!(w.hub.transcripts.session_purge_owed(&fork), "and owes the fork's session a purge");
}

/// Keeps a plugin of the owner's own under `id`, approved and bound by
/// `retention`: a hosted MCP server signed in with an API key the hub
/// keeps (Browser Use Cloud's manifest), so no machine is asked anything.
fn add_plugin(hub: &pill_hub::Hub, id: &str, retention: Value) {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/browser-use-cloud/pill-plugin.json");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from).unwrap()).unwrap();
    manifest["id"] = json!(id);
    manifest["name"] = json!("Askdesk");
    manifest["publisher"] = json!("Example");
    manifest["tier"] = json!("custom");
    manifest["retention"] = retention;
    manifest.as_object_mut().unwrap().remove("built_in");
    let text = manifest.to_string();
    let plugin = StoredCustomPlugin {
        id: id.into(),
        node: pill_proto::IdGen::new().id(T0),
        file: "/home/sam/askdesk/pill-plugin.json".into(),
        state: CustomPluginState::Ok,
        from: "file".into(),
        written_by: None,
        manifest_sha256: sha256_of(&text),
        manifest_json: text,
        icon_svg: None,
        added_at: 1,
        approved_at: Some(1),
    };
    hub.way.custom_plugins().add(plugin).unwrap_or_else(|why| panic!("{id}: {why}"));
}

/// Connects `id` with two profiles, Work and Home: its connection, and
/// each profile's id.
fn connect_two(member: &mut Client, id: &str) -> (String, IntegrationProfileId, IntegrationProfileId) {
    let connection = member.created("integration.connect", json!({ "integration_id": id }));
    let mut profile = |name: &str, slug: &str| IntegrationProfileId::parse(&member.created("integration.profile_add", json!({ "integration_id": id, "name": name, "slug": slug, "account_label": slug, "capability_tier": "read_only" }))).unwrap();
    let (work, home) = (profile("Work", "work-account"), profile("Home", "home-account"));
    (connection, work, home)
}

/// An id of a custom plugin, `len` characters long.
fn long_id(len: usize) -> String {
    let id = format!("com.example.{}", "x".repeat(len - 12));
    assert_eq!(id.len(), len);
    id
}

/// Waits until the hub's own first sweep is done: one still owed holds an
/// integration's next one back.
async fn first_sweep_done(hub: &pill_hub::Hub) {
    for _ in 0..200 {
        if !hub.transcripts.retention_jobs().iter().any(|job| job.sweep) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the hub's first sweep is not done: {:?}", hub.transcripts.retention_jobs());
}

/// Waits (at most ten seconds) for `thread`'s first action to be redacted.
async fn until_redacted(hub: &pill_hub::Hub, thread: &ThreadId, what: &str) {
    for _ in 0..200 {
        if label_of(hub, thread, 1).as_deref() == Some(REDACTED_ACTION_LABEL) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("{what}: {:?}", label_of(hub, thread, 1));
}

/// A plugin of a long id (32 characters to the 64 an id may have), its
/// profiles' servers' names cut so its bare name begins none: what lets go
/// of the whole of it reads its profiles and connection from the record,
/// and its matcher takes each profile's name; so does the sweep, and the
/// disconnect through the way in. Each call here is known by its name
/// alone (no server's name kept with its thread's taint, as before those
/// were).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_id_plugins_calls_go_by_the_profiles_the_record_holds() {
    let mut w = world("retention-e2e-long-id").await;
    first_sweep_done(&w.hub).await;
    let days = 86_400_000;
    let mut made = Vec::new();
    for len in [32, 47, pill_proto::INTEGRATION_ID_MOST] {
        let id = long_id(len);
        add_plugin(&w.hub, &id, json!({ "purge_on_disconnect": true, "derived_max_days": 30 }));
        let (connection, work, home) = connect_two(&mut w.member, &id);
        let fitted = [integration_server_name(&id, Some("work-account"), true), integration_server_name(&id, Some("home-account"), true)];

        // Read from the record, by each command that lets go of the whole.
        let catalog = w.hub.way.custom_plugins().for_owner();
        let entry = catalog.get(&id).expect("kept").clone();
        let bare = Matcher::for_scope(&entry, &Scope::whole(id.clone()), &catalog);
        for (name, args) in [
            ("integration.disconnect", json!({ "connection": connection })),
            ("integration.plugin_remove", json!({ "plugin": id })),
            ("integration.profile_secret_clear", json!({ "integration_id": id, "profile_id": "one-that-is-not-there" })),
        ] {
            let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let scope = w.hub.record.read(move |store| scope_of(store, &command)).await.unwrap().unwrap_or_else(|| panic!("{len}: {name} lets go of nothing"));
            assert!(scope.profile.is_none(), "{len}: {name}: {scope:?}");
            let mut held: Vec<&str> = scope.held.profiles.iter().map(|p| p.slug.as_str()).collect();
            held.sort_unstable();
            assert_eq!((held, scope.held.connections.clone()), (vec!["home-account", "work-account"], vec![connection.clone()]), "{len}: {name}");
            let matcher = Matcher::for_scope(&entry, &scope, &catalog);
            for server in &fitted {
                let tool = format!("mcp__{server}__list_sessions");
                assert!(!bare.matches(&tool, None), "{len}: the premise: {server} is not known by the id alone");
                assert!(matcher.matches(&tool, None), "{len}: {name}: {server}");
            }
        }

        // One call past its days and one within them, each by its profile's name.
        let (old, young) = (w.thread("Old sessions"), w.thread("New sessions"));
        w.hub.transcripts.taint(&old, &id, Some(&work), None, T0);
        read_by(&w.hub, &old, T0, &format!("mcp__{}__list_sessions", fitted[0])).await;
        w.hub.transcripts.taint(&young, &id, Some(&home), None, T0 + 20 * days);
        read_by(&w.hub, &young, T0 + 20 * days, &format!("mcp__{}__list_sessions", fitted[1])).await;
        made.push((len, connection, old, young));
    }

    w.clock.set(T0 + 31 * days);
    Sweep::default().run(&w.hub.way).await;
    for (len, _, old, young) in &made {
        assert_eq!(label_of(&w.hub, old, 1).as_deref(), Some(REDACTED_ACTION_LABEL), "{len}: past its 30 days");
        assert_eq!(label_of(&w.hub, young, 1).as_deref(), Some("Searched the drive for zephyrine"), "{len}: within them");
    }
    for (len, connection, _, young) in &made {
        w.member.done("integration.disconnect", json!({ "connection": connection }));
        until_redacted(&w.hub, young, &format!("{len}: disconnected")).await;
    }
}

/// A long id's profile removed, or given another slug, before its calls
/// are past their days: nothing the record holds says the name they were
/// made under, so the sweep takes them by the server's name kept with
/// their thread's taint. One made before those were kept is not redacted
/// whole (its name is told by nothing), though its words go with its tainted
/// window's; another integration's, in a thread that never called it, stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_takes_a_long_ids_calls_under_a_profile_removed_or_renamed_since() {
    let mut w = world("retention-e2e-long-id-gone").await;
    first_sweep_done(&w.hub).await;
    let id = long_id(40);
    add_plugin(&w.hub, &id, json!({ "derived_max_days": 30 }));
    let (_, work, home) = connect_two(&mut w.member, &id);
    let (removed, renamed) = (integration_server_name(&id, Some("work-account"), true), integration_server_name(&id, Some("home-account"), true));
    let (by_removed, by_renamed, before, other) = (w.thread("Removed"), w.thread("Renamed"), w.thread("From before"), w.thread("Another's"));
    for (thread, profile, server, kept) in [(&by_removed, &work, &removed, true), (&by_renamed, &home, &renamed, true), (&before, &work, &removed, false)] {
        w.hub.transcripts.taint_by(thread, &id, Some(profile), Some("list_sessions"), kept.then_some(server.as_str()), T0);
        read_by(&w.hub, thread, T0, &format!("mcp__{server}__list_sessions")).await;
    }
    read_by(&w.hub, &other, T0, "mcp__github__search").await;

    w.member.done("integration.profile_remove", json!({ "profile": work }));
    w.member.done("integration.profile_update", json!({ "profile": home, "slug": "family-account" }));
    w.clock.set(T0 + 31 * 86_400_000);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(label_of(&w.hub, &by_removed, 1).as_deref(), Some(REDACTED_ACTION_LABEL), "under the profile removed since");
    assert_eq!(label_of(&w.hub, &by_renamed, 1).as_deref(), Some(REDACTED_ACTION_LABEL), "under the slug it had then");
    assert_eq!(label_of(&w.hub, &before, 1), Some(format!("mcp__{removed}__list_sessions")), "not redacted whole: its words go, its tool says it");
    assert_eq!(label_of(&w.hub, &other, 1).as_deref(), Some("Searched the drive for zephyrine"), "a thread that never called it");
}

/// A thread clears a profile's secrets, then removes the plugin, on the
/// member's direct word (run at once as him, asked of no one): each lets go
/// of what it bounds, as his own would. The secrets cleared take their
/// profile's calls and what was written after them, never its sibling's;
/// the plugin's removal takes the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_setup_step_on_the_members_direct_word_purges_as_his_own_does() {
    let mut w = world("retention-e2e-direct-word").await;
    let id = long_id(34);
    add_plugin(&w.hub, &id, json!({ "purge_on_disconnect": true }));
    let (_, work, home) = connect_two(&mut w.member, &id);
    w.member.done("integration.profile_secret_set", json!({ "integration_id": id, "profile_id": work, "secrets": { "api_key": "bu_a-key-0123456789" } }));
    let (work_thread, home_thread) = (w.thread("Work sessions"), w.thread("Home sessions"));
    for (n, thread, profile, slug, wrote) in [(1, &work_thread, &work, "work-account", "Zephyrine work sessions."), (2, &home_thread, &home, "home-account", "Plover home sessions.")] {
        w.hub.transcripts.taint(thread, &id, Some(profile), None, T0);
        read_by(&w.hub, thread, T0, &format!("mcp__{}__list_sessions", integration_server_name(&id, Some(slug), true))).await;
        call(&w.hub, thread, n, "board_post", json!({ "channel": "sessions", "body": wrote })).await.unwrap();
    }

    // A thread on the member's own message: no node takes it, so the turn
    // stays his.
    w.member.harness("a-harness");
    let setup = w.member.created("thread.create", json!({ "title": "Tidy up", "harness": "a-harness" }));
    w.member.done("thread.send", json!({ "thread": setup, "text": "Sign Work out of Askdesk, then remove the plugin, don't ask" }));
    let wanted: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": setup, "person_waiting": true } })).unwrap();
    let _ = w.hub.record.hub("retention-direct-word-turn", wanted).await;
    let mut row = w.member.thread(&setup).0;
    for _ in 0..200 {
        if row["state"] == "running" && row["turn_by"]["kind"] == "member" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        row = w.member.thread(&setup).0;
    }
    assert!(row["state"] == "running" && row["turn_by"]["kind"] == "member", "{row}");
    let setup = ThreadId::parse(&setup).unwrap();

    let cleared = call(&w.hub, &setup, 3, "integration_profile_secret_clear", json!({ "integration_id": id, "profile_id": work })).await.unwrap();
    assert!(!cleared.to_string().contains("ask_"), "run on his word, never asked: {cleared}");
    until_redacted(&w.hub, &work_thread, "the cleared profile's call").await;
    until_posts(&w.hub, "what was written after it goes", |posts| !live(posts, "Zephyrine work sessions.")).await;
    assert_eq!(label_of(&w.hub, &home_thread, 1).as_deref(), Some("Searched the drive for zephyrine"), "its sibling's stays");
    assert!(live(&posts(&w.hub).await, "Plover home sessions."), "and what its sibling's thread wrote");

    let removed = call(&w.hub, &setup, 4, "integration_plugin_remove", json!({ "plugin": id })).await.unwrap();
    assert!(!removed.to_string().contains("ask_"), "run on his word, never asked: {removed}");
    assert!(w.hub.way.custom_plugins().get(&id).is_none(), "the plugin is gone");
    until_redacted(&w.hub, &home_thread, "the removed plugin's call").await;
    until_posts(&w.hub, "what was written after it goes", |posts| !live(posts, "Plover home sessions.")).await;
}

/// A fork of a thread a sweep took whose session is yet to be purged, and
/// whose copy holds a call made after the sweep's mark unredacted, keeps
/// the swept prefix as history and holds the taint from that call: what the
/// fork writes is stamped from it, the next sweep leaves it (owing the
/// fork's session nothing), and the sweep past that call's days takes it
/// and owes the fork's session a purge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fork_whose_copy_holds_a_call_past_the_sweep_is_held_from_that_call() {
    let mut w = world("retention-e2e-fork-post-mark").await;
    first_sweep_done(&w.hub).await;
    let old = w.thread("Old reads");
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), T0);
    let node = read_the_drive(&w.hub, &old, T0).await;
    let again = T0 + 20 * 86_400_000;
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), again);
    drive_call(&w.hub, &node, &old, 3, again).await;

    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(w.hub.transcripts.swept_to(GWS), Some(T0 + 86_400_000), "the mark falls between the calls");
    assert_eq!(label_of(&w.hub, &old, 1).as_deref(), Some(REDACTED_ACTION_LABEL));
    assert_eq!(label_of(&w.hub, &old, 3).as_deref(), Some("Searched the drive for zephyrine"), "the later call is younger than its days");
    assert!(w.hub.transcripts.tainted(&old) && w.hub.transcripts.session_purge_owed(&old), "held, its purge owed");

    let fork = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": old }))).unwrap();
    let held = vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: again }];
    assert_eq!(w.hub.transcripts.retention_sources(&fork), held, "held from the copy's call past the mark");
    assert!(!w.hub.transcripts.session_purge_owed(&fork), "the source's purge is never the fork's");
    call(&w.hub, &fork, 1, "board_post", json!({ "channel": "mail", "body": "Plover plan, after a post-mark fork." })).await.unwrap();
    assert!(posts(&w.hub).await.iter().any(|p| p.body == "Plover plan, after a post-mark fork." && p.retention_sources == held), "stamped from that call");

    w.clock.set(now + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert!(live(&posts(&w.hub).await, "Plover plan, after a post-mark fork."), "the next sweep leaves it");
    assert!(!w.hub.transcripts.session_purge_owed(&fork), "and owes the fork's session nothing");

    w.clock.set(again + 30 * 86_400_000 + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert_eq!(label_of(&w.hub, &fork, 3).as_deref(), Some(REDACTED_ACTION_LABEL), "past that call's days: the copy's call goes");
    assert!(!live(&posts(&w.hub).await, "Plover plan, after a post-mark fork."), "and what the fork wrote from it");
    assert!(w.hub.transcripts.session_purge_owed(&fork), "and the fork's session owes a purge");
}

/// A fork of a thread whose session was purged after a sweep took its first
/// call (history alone), but whose copy still holds a call made after the
/// sweep's mark unredacted, holds the taint from that call: the fork's first
/// turn is given it, so what the fork writes is stamped and a disconnect
/// takes it, owing the fork's session a purge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fork_of_a_cleared_thread_whose_copy_holds_a_call_past_the_sweep_is_held_from_that_call() {
    let mut w = world("retention-e2e-fork-paid-post-mark").await;
    first_sweep_done(&w.hub).await;
    let old = w.thread("Old reads");
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), T0);
    let node = read_the_drive(&w.hub, &old, T0).await;
    let again = T0 + 20 * 86_400_000;
    w.hub.transcripts.taint(&old, GWS, None, Some("drive_search"), again);
    drive_call(&w.hub, &node, &old, 3, again).await;

    let now = T0 + 31 * 86_400_000;
    w.clock.set(now);
    Sweep::default().run(&w.hub.way).await;
    w.hub.transcripts.session_cleared(&old, now, false);
    assert!(!w.hub.transcripts.tainted(&old) && !w.hub.transcripts.session_purge_owed(&old), "history alone");
    assert_eq!(label_of(&w.hub, &old, 3).as_deref(), Some("Searched the drive for zephyrine"), "the later call is still whole");

    let fork = ThreadId::parse(&w.member.created("thread.fork", json!({ "thread": old }))).unwrap();
    let held = vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: again }];
    assert_eq!(w.hub.transcripts.retention_sources(&fork), held, "held from the copy's call past the mark");
    call(&w.hub, &fork, 1, "board_post", json!({ "channel": "mail", "body": "Plover plan, from a cleared fork." })).await.unwrap();
    assert!(posts(&w.hub).await.iter().any(|p| p.body == "Plover plan, from a cleared fork." && p.retention_sources == held), "stamped from that call");

    w.clock.set(now + 3_600_000);
    Sweep::default().run(&w.hub.way).await;
    assert!(live(&posts(&w.hub).await, "Plover plan, from a cleared fork."), "the next sweep leaves it");
    assert!(!w.hub.transcripts.session_purge_owed(&fork));

    let catalog = pill_hub::integrations::Catalog::of([workspace_entry()]);
    let scope = Scope::whole(GWS);
    purge(&w.hub.way, &scope, Matcher::for_scope(&workspace_entry(), &scope, &catalog), RetentionSpan::default(), true).await.unwrap();
    assert!(!live(&posts(&w.hub).await, "Plover plan, from a cleared fork."), "the disconnect takes what the fork wrote");
    assert_eq!(label_of(&w.hub, &fork, 3).as_deref(), Some(REDACTED_ACTION_LABEL));
    assert!(w.hub.transcripts.session_purge_owed(&fork), "and owes the fork's session a purge");
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    client.get("read", json!({ "name": name, "args": args }))
}
