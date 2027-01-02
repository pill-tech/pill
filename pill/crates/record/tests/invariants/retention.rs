//! Retention provenance (schema 14) and `hub.retention_purge`: what a
//! thread wrote after calling a retention-bound integration is tagged
//! (the hub stamps it; here, as the hub would), and goes from the wiki, its
//! history, the board, decisions, every search and Memory when that
//! integration is disconnected, or once older than its `derived_max_days`.
//!
//! Run with `cargo test -p pill-record --test invariants retention::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CuratedReach, RecordStore, SqliteStore, CURATED_KINDS};

const GWS: &str = "dev.pill.google-workspace";

fn source(at: Millis) -> RetentionSource {
    RetentionSource { integration_id: GWS.into(), profile_id: None, at }
}

fn source_of(profile: &IntegrationProfileId, at: Millis) -> RetentionSource {
    RetentionSource { integration_id: GWS.into(), profile_id: Some(profile.clone()), at }
}

fn page(project: &ProjectId, slug: &str, body: &str, expected: Option<u32>, sources: Vec<RetentionSource>) -> Command {
    Command::WikiWrite(WikiWrite {
        project: Some(project.clone()),
        slug: slug.into(),
        title: Some(format!("Page {slug}")),
        body: body.into(),
        expected_version: expected,
        change_summary: if expected.is_some() { "Rewritten".into() } else { String::new() },
        retention_sources: sources,
        ..WikiWrite::default()
    })
}

fn post(channel: &str, body: &str, sources: Vec<RetentionSource>) -> Command {
    Command::BoardPost(BoardPostArgs { channel: Some(channel.into()), body: body.into(), retention_sources: sources, ..BoardPostArgs::default() })
}

fn reply(thread: u64, body: &str, sources: Vec<RetentionSource>) -> Command {
    Command::BoardReply(BoardPostArgs { thread: Some(thread), body: body.into(), retention_sources: sources, ..BoardPostArgs::default() })
}

fn decide(title: &str, statement: &str, sources: Vec<RetentionSource>) -> Command {
    Command::DecisionRecord(DecisionRecord { title: title.into(), statement: statement.into(), rationale: Some(format!("because {statement}")), retention_sources: sources, ..DecisionRecord::default() })
}

fn purge(profile: Option<&IntegrationProfileId>, before: Option<Millis>) -> Command {
    Command::HubRetentionPurge(RetentionPurge { integration_id: GWS.into(), profile_id: profile.cloned(), before, threads: Vec::new(), integration_name: None })
}

fn seq_of(applied: &Applied) -> u64 {
    match &applied.output {
        Output::Board { board } => board.seq.expect("a seq"),
        other => panic!("not a board result: {other:?}"),
    }
}

fn decision_of(applied: &Applied) -> DecisionId {
    match &applied.output {
        Output::Decision { id, .. } => id.clone(),
        other => panic!("not a decision: {other:?}"),
    }
}

fn skipped(applied: &Applied) -> bool {
    matches!(applied.output, Output::Skipped { .. })
}

fn everything(store: &SqliteStore) -> CuratedReach {
    let projects = store.all::<Project>().unwrap().into_iter().map(|p| (p.id, 0)).collect::<Vec<_>>();
    let boards = projects.iter().map(|(p, since)| (p.clone(), *since, pill_record::ReadGate::open())).collect();
    CuratedReach { workspace: true, member: true, owner: true, projects, boards, thread_role: None, viewer_thread: None, circle: None, walled_contacts: Vec::new() }
}

fn wiki_found(w: &World, project: &ProjectId, words: &str, archived: bool) -> usize {
    let found = w.store.wiki_search(&w.member(), &WikiSearchArgs { contact: None, all_contacts: false, project: Some(project.clone()), query: words.into(), archived, limit: None, prefix: None }, w.now).unwrap();
    found["pages"].as_array().map_or(0, Vec::len)
}

fn memory_found(w: &World, words: &str) -> usize {
    w.store.curated_search(&everything(&w.store), words, CURATED_KINDS, None, None, 50).unwrap().len()
}

fn page_row(w: &World, project: &ProjectId, slug: &str) -> WikiPage {
    w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.project.as_ref() == Some(project) && p.slug == slug).expect("the page")
}

fn revisions(w: &World, page: &WikiPage) -> Vec<WikiRevision> {
    let mut all: Vec<WikiRevision> = w.store.all::<WikiRevision>().unwrap().into_iter().filter(|r| r.page == page.id).collect();
    all.sort_by_key(|r| r.version);
    all
}

/// A disconnect takes every tagged row's words out of the wiki (back to its
/// last untagged version, its tagged history scrubbed), the board (replies
/// kept, numbers kept), decisions, every search and Memory, and leaves
/// what was never tagged; again, it finds nothing to do.
#[test]
fn a_disconnect_purges_every_tagged_row_and_leaves_the_rest() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let t0 = w.now;
    // A page first written clean, then rewritten from the integration's data.
    w.ok(agent.clone(), page(&p, "plan", "Kestrel launch plan.", None, Vec::new()));
    w.ok(agent.clone(), page(&p, "plan", "Zephyrine quarterly figures from the drive.", Some(1), vec![source(t0)]));
    // A page made from it outright.
    w.ok(agent.clone(), page(&p, "inbox-digest", "Zephyrine mail digest.", None, vec![source(t0)]));
    let root = seq_of(&w.ok(agent.clone(), post("research/docs", "Zephyrine board summary.", vec![source(t0)])));
    let answer = seq_of(&w.ok(agent.clone(), reply(root, "Plover follow-up, written clean.", Vec::new())));
    let tagged_reply = seq_of(&w.ok(agent.clone(), reply(root, "Zephyrine reply detail.", vec![source(t0)])));
    let clean = seq_of(&w.ok(agent.clone(), post("research/docs", "Plover survey moved.", Vec::new())));
    let decided = decision_of(&w.ok(agent.clone(), decide("Zephyrine budget", "Use the zephyrine numbers", vec![source(t0)])));
    let kept = decision_of(&w.ok(agent.clone(), decide("Plover cadence", "Ship weekly", Vec::new())));
    assert!(wiki_found(&w, &p, "zephyrine", false) == 2 && memory_found(&w, "zephyrine") >= 3, "found before");
    assert!(!w.store.board_search(&p, "zephyrine", &BoardScope::All, None, 10).unwrap().is_empty());

    let done = w.hub(purge(None, None)).unwrap();
    assert!(matches!(done.output, Output::Done), "{:?}", done.output);
    let purged = events_of(&done.events, EventKind::RetentionPurged);
    assert_eq!(purged.len(), 1);
    let detail = &purged[0].detail;
    assert_eq!((detail["wiki_pages"].as_u64(), detail["board_posts"].as_u64(), detail["decisions"].as_u64()), (Some(2), Some(2), Some(1)), "{detail}");
    assert!(!detail.to_string().contains("ephyrine"), "counts only: {detail}");

    // The wiki: no search finds its words, archived or not.
    assert_eq!(wiki_found(&w, &p, "zephyrine", false), 0);
    assert_eq!(wiki_found(&w, &p, "zephyrine", true), 0);
    let plan = page_row(&w, &p, "plan");
    assert_eq!((plan.body.as_str(), plan.version, plan.archived), ("Kestrel launch plan.", 3, false), "back to its clean version");
    assert!(plan.retention_sources.is_empty());
    let history = revisions(&w, &plan);
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].body, "Kestrel launch plan.", "its clean history stays");
    assert_eq!((history[1].body.as_str(), history[1].change_summary.as_str()), (REDACTED_RECORD_TEXT, RETENTION_REMOVED_LINE));
    assert!(history.iter().all(|r| !r.body.contains("ephyrine") && r.retention_sources.is_empty()));
    let digest = page_row(&w, &p, "inbox-digest");
    assert!(digest.archived && digest.body == REDACTED_RECORD_TEXT && digest.title == RETENTION_REMOVED_LINE, "no clean version: tombstoned");
    assert!(revisions(&w, &digest).iter().all(|r| !r.body.contains("ephyrine")));
    // The events of its writes keep no title of it.
    assert!(w.store.events_since(Revision::ZERO).unwrap().iter().all(|e| !e.detail.to_string().contains("ephyrine")), "no event says its words");

    // The board: tagged messages tombstoned in place, replies and numbers kept.
    assert!(w.store.board_search(&p, "zephyrine", &BoardScope::All, None, 10).unwrap().is_empty());
    let root_row = w.store.board_post(&p, root).unwrap().unwrap();
    assert!(root_row.deleted && root_row.body == REDACTED_RECORD_TEXT && root_row.retention_sources.is_empty());
    assert_eq!(root_row.replies, 2, "its replies stay");
    assert!(w.store.board_post(&p, tagged_reply).unwrap().unwrap().deleted);
    let answer_row = w.store.board_post(&p, answer).unwrap().unwrap();
    assert!(!answer_row.deleted && answer_row.parent == Some(root_row.id.clone()), "an untagged reply stays where it was");
    assert!(!w.store.board_post(&p, clean).unwrap().unwrap().deleted);

    // Decisions: retracted, scrubbed.
    let gone = w.store.find::<DecisionRow>(decided.as_str()).unwrap().unwrap();
    assert_eq!(gone.status, DecisionStatus::Retracted);
    assert_eq!((gone.title.as_str(), gone.rationale.as_deref()), (RETENTION_REMOVED_LINE, None));
    assert_eq!(w.store.find::<DecisionRow>(kept.as_str()).unwrap().unwrap().status, DecisionStatus::Active);

    // Memory: nothing of it; what was never tagged is still found.
    assert_eq!(memory_found(&w, "zephyrine"), 0);
    assert!(memory_found(&w, "plover") >= 2 && memory_found(&w, "kestrel") >= 1);

    // Again: nothing tagged is left.
    assert!(skipped(&w.hub(purge(None, None)).unwrap()));
}

/// Why a page was said to be stale, or its review mark withdrawn, may quote
/// what it held: neither line keeps it past the page's purge.
#[test]
fn a_purge_scrubs_why_a_page_was_flagged_and_its_mark_withdrawn() {
    let mut w = World::new();
    let p = w.project("Launch");
    let agent = World::agent(&w.thread(Some(&p), "Read the docs"));
    let t0 = w.now;
    let Command::WikiWrite(write) = page(&p, "figures", "Zephyrine figures.", None, vec![source(t0)]) else { unreachable!() };
    w.ok(agent.clone(), Command::WikiWrite(WikiWrite { watch_paths: Some(vec!["src/".into()]), ..write }));
    w.ok(agent.clone(), Command::WikiFlagStale(WikiFlagStale { project: Some(p.clone()), slug: "figures".into(), reason: "Zephyrine moved".into(), ..Default::default() }));
    w.ok(agent.clone(), Command::WikiCheckWatchPaths(WikiCheckWatchPaths { paths: vec!["src/a.rs".into()], ..Default::default() }));
    w.ok(agent, Command::WikiClearReview(WikiClearReview { slug: Some("figures".into()), reason: Some("Zephyrine is elsewhere".into()), ..Default::default() }));
    w.hub(purge(None, None)).unwrap();
    let events = w.store.events_since(Revision::ZERO).unwrap();
    assert!(events.iter().all(|event| !event.detail.to_string().contains("ephyrine")), "no event says its words");
    for kind in [EventKind::WikiFlaggedStale, EventKind::WikiReviewCleared] {
        let said = events.iter().find(|event| event.kind == kind).expect("its line stays");
        assert_eq!(said.detail["reason"], RETENTION_REMOVED_LINE);
    }
}

/// The hourly sweep takes only what was taken in at or before its cut-off,
/// and a rewrite never moves a page's clock: its sources keep the earliest
/// time per integration and profile.
#[test]
fn the_ttl_sweep_takes_only_what_is_due_and_a_rewrite_never_resets_the_clock() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let t0 = w.now;
    w.ok(agent.clone(), page(&p, "figures", "Zephyrine figures.", None, vec![source(t0)]));
    w.pass(10_000);
    // Rewritten later from the same integration: still due from t0.
    w.ok(agent.clone(), page(&p, "figures", "Zephyrine figures, revised.", Some(1), vec![source(t0 + 10_000)]));
    let row = page_row(&w, &p, "figures");
    assert_eq!(row.retention_sources, vec![source(t0)], "the earliest time stays");
    let later = seq_of(&w.ok(agent.clone(), post("research", "Zephyrine later note.", vec![source(t0 + 10_000)])));
    // Before anything is due: nothing to do, and nothing written.
    let rev = w.store.revision();
    assert!(skipped(&w.hub(purge(None, Some(t0 - 1))).unwrap()));
    assert_eq!(w.store.revision(), rev, "an idle sweep writes nothing");
    // Due from t0: the page goes, the later message stays.
    w.hub(purge(None, Some(t0 + 5_000))).unwrap();
    assert!(page_row(&w, &p, "figures").archived);
    assert!(!w.store.board_post(&p, later).unwrap().unwrap().deleted, "not due yet");
    w.hub(purge(None, Some(t0 + 10_000))).unwrap();
    assert!(w.store.board_post(&p, later).unwrap().unwrap().deleted);
}

/// A profile's purge takes what was tagged with it, and what names no
/// profile (it could be any of the integration's); never another profile's.
#[test]
fn a_profiles_purge_takes_its_own_and_the_unnamed_but_no_other_profiles() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let mut ids = IdGen::new();
    let (work, home): (IntegrationProfileId, IntegrationProfileId) = (ids.id(1), ids.id(2));
    let t0 = w.now;
    let of_work = seq_of(&w.ok(agent.clone(), post("research", "Work zephyrine.", vec![source_of(&work, t0)])));
    let of_home = seq_of(&w.ok(agent.clone(), post("research", "Home zephyrine.", vec![source_of(&home, t0)])));
    let unnamed = seq_of(&w.ok(agent.clone(), post("research", "Unnamed zephyrine.", vec![source(t0)])));
    w.hub(purge(Some(&work), None)).unwrap();
    let deleted = |w: &World, seq| w.store.board_post(&p, seq).unwrap().unwrap().deleted;
    assert!(deleted(&w, of_work) && deleted(&w, unnamed));
    assert!(!deleted(&w, of_home), "another profile's stays");
    assert_eq!(w.store.board_post(&p, of_home).unwrap().unwrap().retention_sources, vec![source_of(&home, t0)]);
}

/// Only the hub purges; and a write names at most a bounded number of
/// sources, each naming an integration.
#[test]
fn only_the_hub_purges_and_a_writes_sources_are_checked() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    assert!(matches!(w.refused(w.member(), purge(None, None)), Rejected::HubOnly { .. }));
    assert!(matches!(w.refused(World::agent(&worker), purge(None, None)), Rejected::HubOnly { .. }));
    // Past the bound a write is never refused (the hub's stamp is what it
    // is): an integration's profiles fold into one, and only past the
    // bound in distinct integrations are the newest let go.
    let many: Vec<RetentionSource> = (0..RETENTION_SOURCES_MOST as i64 + 1).map(|n| RetentionSource { integration_id: format!("i{n}"), profile_id: None, at: n }).collect();
    let seq = seq_of(&w.ok(World::agent(&worker), post("research", "Many.", many)));
    assert_eq!(w.store.board_post(&p, seq).unwrap().unwrap().retention_sources.len(), RETENTION_SOURCES_MOST);
    let mut ids = IdGen::new();
    let mut folded: Vec<RetentionSource> = (0..RETENTION_SOURCES_MOST as i64).map(|n| source_of(&ids.id(n + 1), 100 + n)).collect();
    folded.push(RetentionSource { integration_id: "other".into(), profile_id: None, at: 500 });
    let seq = seq_of(&w.ok(World::agent(&worker), post("research", "Folded.", folded)));
    let kept = w.store.board_post(&p, seq).unwrap().unwrap().retention_sources;
    assert_eq!(kept, vec![source(100), RetentionSource { integration_id: "other".into(), profile_id: None, at: 500 }], "no integration dropped");
    let blank = vec![RetentionSource { integration_id: " ".into(), profile_id: None, at: 1 }];
    assert!(matches!(w.refused(World::agent(&worker), post("research", "Blank.", blank)), Rejected::Invalid { .. }));
    let _ = p;
}

/// Merged, one source per integration and profile, the earliest time each.
#[test]
fn sources_merge_to_the_earliest_time_per_integration_and_profile() {
    let mut ids = IdGen::new();
    let work: IntegrationProfileId = ids.id(1);
    let merged = merge_retention_sources(&[source(50), source_of(&work, 70)], &[source(20), source_of(&work, 90), RetentionSource { integration_id: "other".into(), profile_id: None, at: 5 }]);
    assert_eq!(merged, vec![RetentionSource { integration_id: "other".into(), profile_id: None, at: 5 }, source(20), source_of(&work, 70)]);
    let row: BoardPost = serde_json::from_value(serde_json::json!({
        "id": "bpo_01JD0000000000000000000001", "seq": 1, "channel": "bch_01JD0000000000000000000002", "project": "prj_01JD0000000000000000000003",
        "by": { "kind": "hub" }, "body": "b", "at": 1, "rev": 1, "created_rev": 1
    }))
    .unwrap_or_else(|err| panic!("a row from before reads: {err}"));
    assert!(row.retention_sources.is_empty());
    assert!(serde_json::to_value(&row).unwrap().get("retention_sources").is_none(), "left out when empty");
}

/// A task's words are tagged where they are written (its brief, what came
/// of it), and a purge takes them however the task ended: a completed
/// task's result goes with its brief, and nothing of it is found.
#[test]
fn a_finished_tasks_result_is_tagged_and_purged_with_its_brief() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let t0 = w.now;
    let made = w.ok(
        w.member(),
        Command::BoardTaskCreate(BoardTaskCreate { id: None, project: Some(p.clone()), channel: "dev/hub".into(), task: BoardTaskSpec { text: "Summarise the drive".into(), ..BoardTaskSpec::default() }, retention_sources: Vec::new() }),
    );
    let seq = seq_of(&made);
    let grant = match w.ok(agent.clone(), Command::BoardTaskClaim(BoardTaskClaim { project: Some(p.clone()), seq: Some(seq), ..BoardTaskClaim::default() })).output {
        Output::Board { board } => board.claim.expect("a claim"),
        other => panic!("{other:?}"),
    };
    let fence = BoardFence { project: Some(p.clone()), seq, epoch: Some(grant.epoch), token: Some(grant.token.clone()), text: Some("Zephyrine totals: 42".into()), retention_sources: vec![source(t0)], ..BoardFence::default() };
    w.ok(agent.clone(), Command::BoardTaskComplete(fence));
    let done = w.store.board_post(&p, seq).unwrap().unwrap();
    assert_eq!(done.retention_sources, vec![source(t0)], "its result's words tag it");
    assert_eq!(done.task.as_ref().and_then(|t| t.result.as_deref()), Some("Zephyrine totals: 42"));
    // A plan's tasks and a cancel's reason are tagged the same way.
    let plan = w.ok(
        w.member(),
        Command::BoardTaskPlan(BoardTaskPlan { project: Some(p.clone()), channel: "dev/hub".into(), tasks: vec![BoardTaskSpec { text: "Zephyrine follow-up".into(), ..BoardTaskSpec::default() }], retention_sources: vec![source(t0)] }),
    );
    let planned = seq_of(&plan);
    assert_eq!(w.store.board_post(&p, planned).unwrap().unwrap().retention_sources, vec![source(t0)]);

    w.hub(purge(None, None)).unwrap();
    let gone = w.store.board_post(&p, seq).unwrap().unwrap();
    assert!(gone.deleted && gone.body == REDACTED_RECORD_TEXT, "{gone:?}");
    let task = gone.task.expect("still a task");
    assert_eq!(task.state, TaskState::Completed, "how it ended stays");
    assert!(task.result.is_none() && task.reason.is_none() && task.blocked.is_none(), "{task:?}");
    assert!(w.store.board_post(&p, planned).unwrap().unwrap().deleted);
    assert!(w.store.board_search(&p, "zephyrine", &BoardScope::All, None, 10).unwrap().is_empty());
    assert_eq!(memory_found(&w, "zephyrine"), 0);
    assert!(!serde_json::to_string(&w.store.all::<BoardPost>().unwrap()).unwrap().contains("ephyrine"), "no row keeps its words");
}

/// A tagged schedule's sends carry its tag; a purge cancels it with its
/// words scrubbed, and takes what it sent.
#[test]
fn a_tagged_schedule_tags_what_it_sends_and_a_purge_cancels_it() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let t0 = w.now;
    let set = w.ok(
        agent.clone(),
        Command::BoardSchedule(BoardScheduleArgs { channel: Some("dev/hub".into()), body: "Zephyrine daily figure".into(), in_secs: Some(60), every: Some(60), times: Some(5), retention_sources: vec![source(t0)], ..BoardScheduleArgs::default() }),
    );
    let id: BoardScheduleId = match &set.output {
        Output::Board { board } => board.row.clone().expect("its id").parse().unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!(w.store.find::<BoardSchedule>(id.as_str()).unwrap().unwrap().retention_sources, vec![source(t0)]);
    w.pass(60_000);
    w.tick();
    let sent: Vec<BoardPost> = w.store.all::<BoardPost>().unwrap().into_iter().filter(|m| m.schedule.is_some()).collect();
    assert_eq!(sent.len(), 1, "it sent once");
    assert_eq!(sent[0].retention_sources, vec![source(t0)], "its send is tagged");

    let done = w.hub(purge(None, None)).unwrap();
    assert_eq!(events_of(&done.events, EventKind::RetentionPurged)[0].detail["board_schedules"].as_u64(), Some(1));
    let row = w.store.find::<BoardSchedule>(id.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ScheduleState::Canceled);
    assert!(row.body == REDACTED_RECORD_TEXT && row.retention_sources.is_empty() && row.labels.is_empty() && row.data.is_none(), "{row:?}");
    assert!(w.store.board_post(&p, sent[0].seq).unwrap().unwrap().deleted, "what it sent goes");
    w.pass(60_000);
    w.tick();
    assert_eq!(w.store.all::<BoardPost>().unwrap().into_iter().filter(|m| m.schedule.is_some() && !m.deleted).count(), 0, "it sends nothing more");
}

/// Fail closed: a row its provenance names is purged even when its own
/// JSON lost its tags (a write from before, or one outside the reducer).
#[test]
fn a_row_its_provenance_names_is_purged_even_untagged() {
    let dir = std::env::temp_dir().join(format!("pill-retention-fail-closed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let t0 = w.now;
    let seq = seq_of(&w.ok(agent.clone(), post("research", "Zephyrine untagged later.", vec![source(t0)])));
    let decided = decision_of(&w.ok(agent.clone(), decide("Zephyrine plan", "Use zephyrine", vec![source(t0)])));
    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch("UPDATE r_board_post SET body = json_remove(body, '$.retention_sources'); UPDATE r_decision SET body = json_remove(body, '$.retention_sources');").unwrap();
    }
    assert!(w.store.board_post(&p, seq).unwrap().unwrap().retention_sources.is_empty(), "its JSON says nothing now");
    w.hub(purge(None, None)).unwrap();
    assert!(w.store.board_post(&p, seq).unwrap().unwrap().deleted, "its provenance line still takes it");
    let gone = w.store.find::<DecisionRow>(decided.as_str()).unwrap().unwrap();
    assert_eq!((gone.status, gone.title.as_str()), (DecisionStatus::Retracted, RETENTION_REMOVED_LINE));
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page reverted by a purge loses a stale flag's reason too: a tainted
/// thread may have written it.
#[test]
fn a_purged_pages_stale_reason_goes_with_its_words() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let t0 = w.now;
    w.ok(agent.clone(), page(&p, "plan", "Kestrel launch plan.", None, Vec::new()));
    w.ok(agent.clone(), page(&p, "plan", "Zephyrine figures.", Some(1), vec![source(t0)]));
    w.ok(agent.clone(), Command::WikiFlagStale(WikiFlagStale { project: Some(p.clone()), slug: "plan".into(), reason: "Zephyrine moved on".into(), ..WikiFlagStale::default() }));
    assert!(page_row(&w, &p, "plan").stale_reason.is_some());
    w.hub(purge(None, None)).unwrap();
    let plan = page_row(&w, &p, "plan");
    assert_eq!(plan.body, "Kestrel launch plan.");
    assert!(plan.stale_reason.is_none() && plan.stale_at.is_none(), "{plan:?}");
    assert!(w.store.events_since(Revision::ZERO).unwrap().iter().all(|e| !e.detail.to_string().contains("ephyrine")), "no event says its words");
}

fn blob(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

/// A file as the hub keeps it.
fn kept_log() -> AttachmentMeta {
    let id: AttachmentId = format!("att_{}", ulid::Ulid::new()).parse().unwrap();
    AttachmentMeta {
        pages: None,
        encrypted: false,
        id: id.clone(),
        sha256: "cd".repeat(32),
        size: 1_000,
        mime: "image/png".into(),
        declared_mime: None,
        name: "log.png".into(),
        class: AttachmentClass::Image,
        dims: None,
        runs_at: None,
        path: format!("attachments/{id}/log.png"),
        derivatives: Vec::new(),
    }
}

fn text_part(id: &str, question: &str) -> NewPart {
    let mut part: NewPart = serde_json::from_value(PartKind::Text.example()).expect("an example is a part");
    part.id = Some(id.into());
    if let PartSpec::Text { question: asked, .. } = &mut part.spec {
        *asked = question.into();
    }
    part
}

fn raise(thread: &ThreadId, title: &str, context: &str, sources: Vec<RetentionSource>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: sources,
        project: None,
        kept_media: Vec::new(),
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![text_part("p1", &format!("{title}: what should it say?"))],
        together: false,
        brief: Brief { context: context.into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("not raised: {other:?}"),
    }
}

/// An ask a tainted thread raised, answered or still open, and one a
/// tainted thread only withdrew with a note: each loses its words (title,
/// brief, parts, answers, notes) but keeps its ids; the open one is
/// withdrawn; Memory finds none of it; a clean ask stays as it was.
#[test]
fn an_asks_words_go_and_an_open_one_is_withdrawn() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the mail");
    let agent = World::agent(&worker);
    let t0 = w.now;
    let open = raised(&w.ok(agent.clone(), raise(&worker, "Zephyrine invoice", "The zephyrine invoice from the drive needs a reply before Friday.", vec![source(t0)])));
    let answered = raised(&w.ok(agent.clone(), raise(&worker, "Zephyrine summary", "The zephyrine summary of the inbox is ready for review today.", vec![source(t0)])));
    // Its project's Hive answers it, as a thread: its answer's words are
    // tagged with what that thread called too.
    let hive = answered.for_hive.clone().expect("raised to its project's Hive");
    w.ok(
        World::agent(&hive),
        Command::AskAnswer(AskAnswer {
            retention_sources: vec![source(t0)],
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: answered.id.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "Say the zephyrine total".into() },
            through: "web".into(),
            note: "zephyrine note".into(),
            expect_rev: None,
        }),
    );
    // Raised clean, withdrawn by its thread after it called the integration.
    let named = w.thread(Some(&p), "Kestrel notes");
    let dismissed = raised(&w.ok(agent.clone(), raise(&worker, "Plover rollout", "The plover rollout needs a yes before the launch next week.", Vec::new())));
    let log = AttachmentMeta { name: "zephyrine-log.png".into(), ..kept_log() };
    w.ok(
        agent.clone(),
        Command::AskWithdraw(AskWithdraw {
            note_files: vec![log.id.clone()],
            note_stored: vec![StoredFile::from(&log)],
            note_refs: vec![pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::Thread, id: named.to_string() }],
            kept_files: vec![log],
            retention_sources: vec![source(t0)],
            ask: dismissed.id.clone(),
            note: "zephyrine changed it".into(),
        }),
    );
    assert!(w.ask(&dismissed.id).withdrawn.unwrap().note_attached(), "kept with what it carried");
    assert_eq!(w.ask(&dismissed.id).retention_sources, vec![source(t0)], "tagged by the write that withdrew it");
    let clean = raised(&w.ok(agent.clone(), raise(&worker, "Kestrel copy", "The kestrel copy needs a yes before it is posted on the blog.", Vec::new())));
    assert!(memory_found(&w, "zephyrine") >= 1, "found before");

    let done = w.hub(purge(None, None)).unwrap();
    let detail = &events_of(&done.events, EventKind::RetentionPurged)[0].detail;
    assert_eq!(detail["asks"].as_u64(), Some(3), "{detail}");
    assert_eq!(events_of(&done.events, EventKind::AskWithdrawn).len(), 1, "the open one alone is withdrawn");
    for id in [&open.id, &answered.id, &dismissed.id] {
        let ask = w.ask(id);
        assert!(ask.retention_sources.is_empty());
        assert_eq!(ask.title, RETENTION_REMOVED_LINE);
        assert!(!serde_json::to_string(&ask).unwrap().to_lowercase().contains("zephyrine"), "{ask:?}");
        assert_eq!(ask.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p1"], "its ids stay");
    }
    let open = w.ask(&open.id);
    assert_eq!(open.state, AskState::Withdrawn);
    assert_eq!(open.brief.context, REDACTED_RECORD_TEXT);
    let answered = w.ask(&answered.id);
    assert_eq!(answered.state, AskState::Answered);
    let given = answered.parts[0].answer.as_ref().expect("still answered");
    assert_eq!((&given.value, given.note.as_str()), (&AnswerValue::Text { text: REDACTED_RECORD_TEXT.into() }, REDACTED_RECORD_TEXT));
    assert_eq!(w.ask(&dismissed.id).withdrawn.as_ref().map(|w| (w.note.as_str(), w.note_attached(), w.note_stored.len())), Some((RETENTION_REMOVED_LINE, false, 0)));
    assert_eq!(w.ask(&clean.id).title, "Kestrel copy", "a clean ask stays");
    assert_eq!(memory_found(&w, "zephyrine"), 0);
    assert!(skipped(&w.hub(purge(None, None)).unwrap()), "nothing left to do");
}

/// What a purge leaves of an answered ask in Memory is what a check of the
/// whole index would: its words as they read now, found by none of the old
/// ones, its enrichment's phrases among them. A record opened again does
/// not check, so nothing else would put it right.
#[test]
fn a_purged_ask_is_indexed_as_it_reads_now_and_by_nothing_it_was() {
    let dir = std::env::temp_dir().join(format!("pill-retention-index-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let docs = || -> Vec<String> {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT json_array(d.doc_id, d.project_id, d.thread_id, d.audience, d.at, d.title, d.superseded_by, d.answered_by, f.title, f.heading, f.body, hex(f.alias)) \
                 FROM curated_doc d JOIN curated_fts f ON f.rowid = d.fts ORDER BY d.doc_id",
            )
            .unwrap();
        let rows = stmt.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        rows
    };
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the mail");
    let t0 = w.now;
    let ask = raised(&w.ok(World::agent(&worker), raise(&worker, "Zephyrine summary", "The zephyrine summary of the inbox is ready for review today.", vec![source(t0)])));
    let hive = ask.for_hive.clone().expect("raised to its project's Hive");
    w.ok(
        World::agent(&hive),
        Command::AskAnswer(AskAnswer {
            retention_sources: vec![source(t0)],
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.id.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "Say the zephyrine total".into() },
            through: "web".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let doc = format!("ask:{}", ask.id);
    let made_from = w.store.curated_enrich_source(&doc, 0).unwrap().unwrap();
    assert_eq!(w.store.curated_apply_enrichment(&doc, &made_from.stamp, &["halcyon digest".into()], &[]).unwrap().aliases, 1);
    assert!(memory_found(&w, "zephyrine") >= 1 && memory_found(&w, "halcyon") == 1, "the premise: found by its words and its enrichment's");

    w.hub(purge(None, None)).unwrap();
    assert_eq!((memory_found(&w, "zephyrine"), memory_found(&w, "halcyon")), (0, 0));
    let left = docs();
    assert!(left.iter().any(|d| d.contains(&doc) && d.contains(RETENTION_REMOVED_LINE)), "as it reads now: {left:?}");
    drop(w);
    rusqlite::Connection::open(&path).unwrap().execute_batch("DROP TABLE curated_state").unwrap();
    drop(SqliteStore::open(&path).unwrap());
    assert_eq!(docs(), left, "a check of the whole index changes nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The first page of the index over Memory's documents, which SQLite can
/// neither drop nor rename once it is damaged: swapped for `with` in the
/// closed record's file, and given as it was.
fn swap_scope_page(path: &std::path::Path, with: Option<&[u8]>) -> Vec<u8> {
    let conn = rusqlite::Connection::open(path).unwrap();
    let (page, size): (i64, i64) = conn.query_row("SELECT rootpage, (SELECT page_size FROM pragma_page_size) FROM sqlite_master WHERE name = 'curated_doc_scope'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    drop(conn);
    let (page, size) = (page as usize, size as usize);
    let mut bytes = std::fs::read(path).unwrap();
    let at = (page - 1) * size..page * size;
    let was = bytes[at.clone()].to_vec();
    bytes[at].copy_from_slice(with.unwrap_or(&vec![0; size]));
    std::fs::write(path, bytes).unwrap();
    was
}

/// A purge made while Memory's index is out of use (a damaged page keeps it
/// from being made again) does not reach it. Once it is in use again it
/// holds nothing of what was purged all the same: no word, no title an ask
/// or a page went by, no phrase of an enrichment, and no page superseded by
/// what it said.
#[test]
fn a_purge_made_while_the_index_is_out_of_use_is_not_undone_when_it_is_in_use_again() {
    let dir = std::env::temp_dir().join(format!("pill-retention-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the mail");
    let t0 = w.now;
    let written = |slug: &str, title: &str, body: &str, expected: Option<u32>, sources: Vec<RetentionSource>| {
        let Command::WikiWrite(write) = page(&p, slug, body, expected, sources) else { unreachable!() };
        Command::WikiWrite(WikiWrite { title: Some(title.into()), ..write })
    };
    w.ok(World::agent(&worker), written("roster", "Plover roster", "The plover roster.", None, Vec::new()));
    w.pass(60_000);
    w.ok(World::agent(&worker), written("plan", "Kestrel plan", "Kestrel launch plan.", None, Vec::new()));
    w.ok(World::agent(&worker), written("plan", "Zephyrine plan", "Zephyrine figures from the drive.", Some(1), vec![source(t0)]));
    let ask = raised(&w.ok(World::agent(&worker), raise(&worker, "Zephyrine summary", "The zephyrine summary of the inbox is ready for review today.", vec![source(t0)])));
    let hive = ask.for_hive.clone().expect("raised to its project's Hive");
    w.ok(
        World::agent(&hive),
        Command::AskAnswer(AskAnswer {
            retention_sources: vec![source(t0)],
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.id.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "Say the zephyrine total".into() },
            through: "web".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let (roster, plan) = (format!("wiki:{}", page_row(&w, &p, "roster").id), format!("wiki:{}", page_row(&w, &p, "plan").id));
    let made_from = w.store.curated_enrich_source(&plan, 8).unwrap().unwrap();
    let done = w.store.curated_apply_enrichment(&plan, &made_from.stamp, &["halcyon digest".into()], std::slice::from_ref(&roster)).unwrap();
    assert_eq!((done.aliases, done.superseded), (1, 1), "the premise: {done:?}");
    assert!(memory_found(&w, "zephyrine") == 2 && memory_found(&w, "halcyon") == 1, "the premise: found");
    let now = w.now;
    drop(w);

    let sound = swap_scope_page(&path, None);
    rusqlite::Connection::open(&path).unwrap().execute_batch("UPDATE curated_state SET dirty = 1").unwrap();
    let hits = |store: &SqliteStore, words: &str| store.curated_search(&everything(store), words, CURATED_KINDS, None, None, 50).unwrap().len();
    let mut store = SqliteStore::open(&path).unwrap();
    assert_eq!(hits(&store, "zephyrine plover"), 0, "the premise: out of use");
    let purged = store.apply(&Envelope::new("purge", Actor::Hub, purge(None, None)), now).unwrap();
    assert!(matches!(purged.output, Output::Done), "{:?}", purged.output);
    assert!(skipped(&store.apply(&Envelope::new("again", Actor::Hub, purge(None, None)), now).unwrap()), "nothing would do it again");
    drop(store);
    // Still out of use at the next open, which says so anew.
    assert_eq!(hits(&SqliteStore::open(&path).unwrap(), "zephyrine plover"), 0);

    swap_scope_page(&path, Some(&sound));
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!((hits(&store, "zephyrine"), hits(&store, "halcyon")), (0, 0), "nothing of it is found");
    assert_eq!((hits(&store, "plover"), hits(&store, "kestrel")), (1, 1), "in use again, as the rows read now");
    drop(store);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let holding: i64 = conn
        .query_row(
            "SELECT count(*) FROM curated_doc d LEFT JOIN curated_fts f ON f.rowid = d.fts \
             WHERE lower(concat_ws(' ', d.title, d.path, f.title, f.heading, f.body)) GLOB '*zephyrine*' \
                OR hex(f.alias) LIKE '%' || hex('ephyrine') || '%' OR hex(f.alias) LIKE '%' || hex('halcyon') || '%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(holding, 0, "no title, body or alias of it");
    let edge: Option<String> = conn.query_row("SELECT superseded_by FROM curated_doc WHERE doc_id = ?1", [&roster], |row| row.get(0)).unwrap();
    assert_eq!(edge, None, "and what it superseded stands again");
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An item filed from the integration's data, and one dropped with a
/// note of it, lose their words; where they are, their state and what
/// waits on them stay; a clean item waiting on the first is untouched.
#[test]
fn an_items_words_go_and_its_place_in_the_plan_stays() {
    let mut w = World::new();
    let p = w.project("Launch");
    let outcome = w.outcome(&p, "Ship");
    let worker = w.thread(Some(&p), "Read the drive");
    let t0 = w.now;
    let mut tagged = item_under(&outcome, "Zephyrine report");
    tagged.body = "Zephyrine figures from the drive.".into();
    tagged.retention_sources = vec![source(t0)];
    let (first, _) = w.file(World::agent(&worker), tagged);
    let mut waiting = item_under(&outcome, "Kestrel follow-up");
    waiting.waits_on = vec![waits_on_item(&first)];
    let (second, _) = w.file(World::agent(&worker), waiting);
    let (dropped, _) = w.file(World::agent(&worker), item_under(&outcome, "Plover check"));
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: vec![source(t0)], item: dropped.clone(), note: "zephyrine made it moot".into() }));
    let before = w.item(&second);

    let done = w.hub(purge(None, None)).unwrap();
    let detail = &events_of(&done.events, EventKind::RetentionPurged)[0].detail;
    assert_eq!(detail["items"].as_u64(), Some(2), "{detail}");
    let first_row = w.item(&first);
    assert_eq!((first_row.title.as_str(), first_row.body.as_str(), first_row.state), (RETENTION_REMOVED_LINE, REDACTED_RECORD_TEXT, ItemState::Open));
    assert!(first_row.retention_sources.is_empty() && first_row.outcome.as_ref() == Some(&outcome));
    let dropped_row = w.item(&dropped);
    assert_eq!(dropped_row.drop_note.as_deref(), Some(RETENTION_REMOVED_LINE));
    assert_eq!(dropped_row.state, ItemState::Dropped);
    let second_row = w.item(&second);
    assert_eq!((second_row.title.as_str(), &second_row.waits_on), (before.title.as_str(), &before.waits_on), "a clean item and what it waits on stay");
    for id in [&first, &dropped] {
        assert!(!serde_json::to_string(&w.item(id)).unwrap().to_lowercase().contains("zephyrine"));
    }
}

/// A page's versions written from the integration's data say only that
/// they were removed, its clean one stays; its title goes with its first;
/// a tagged note loses its words and a clean note on a purged version its
/// anchor. The hub is told which contents it may let go of, and which
/// another page still names.
#[test]
fn a_pages_tainted_versions_and_notes_go_and_its_clean_ones_stay() {
    let mut w = World::new();
    let p = w.project("Launch");
    let t0 = w.now;
    let page_id: PageId = made(&w.ok(
        w.member(),
        Command::PageCreate(PageCreate { retention_sources: vec![source(t0)], id: None, project: Some(p.clone()), thread: None, title: "Zephyrine digest".into(), kind: "markdown".into(), content: None, blob: blob(1), inline: false }),
    ));
    w.ok(w.member(), Command::PageAddVersion(PageAddVersion { retention_sources: Vec::new(), page: page_id.clone(), content: None, blob: blob(2) }));
    w.ok(w.member(), Command::PageAddVersion(PageAddVersion { retention_sources: vec![source(t0)], page: page_id.clone(), content: None, blob: blob(3) }));
    let other: PageId = made(&w.ok(
        w.member(),
        Command::PageCreate(PageCreate { retention_sources: Vec::new(), id: None, project: Some(p.clone()), thread: None, title: "Kestrel plan".into(), kind: "markdown".into(), content: None, blob: blob(3), inline: false }),
    ));
    let note = |w: &mut World, version: u32, body: &str, sources: Vec<RetentionSource>| -> NoteId {
        made(&w.ok(w.member(), Command::NoteAdd(NoteAdd { retention_sources: sources, id: None, page: page_id.clone(), version: Some(version), anchor: "{\"on\":\"element\",\"quote\":\"zephyrine total\"}".into(), kind: NoteKind::Highlight, body: body.into() })))
    };
    let on_first = note(&mut w, 1, "Check this", Vec::new());
    let on_clean = note(&mut w, 2, "Fine", Vec::new());
    let tagged_note = note(&mut w, 3, "Zephyrine says more", vec![source(t0)]);
    assert_eq!(w.store.retention_page_blobs(&RetentionPurge { integration_id: GWS.into(), profile_id: None, before: None, threads: Vec::new(), integration_name: None }).unwrap(), vec![blob(1), blob(3)]);

    let done = w.hub(purge(None, None)).unwrap();
    let detail = &events_of(&done.events, EventKind::RetentionPurged)[0].detail;
    assert_eq!((detail["pages"].as_u64(), detail["page_notes"].as_u64()), (Some(1), Some(2)), "{detail}");
    let page = w.store.find::<Page>(page_id.as_str()).unwrap().unwrap();
    assert_eq!(page.versions.iter().map(|v| v.blob.as_str()).collect::<Vec<_>>(), [REDACTED_PAGE_BLOB, blob(2).as_str(), REDACTED_PAGE_BLOB]);
    assert_eq!(page.title, RETENTION_REMOVED_LINE, "its first version was tainted");
    assert!(page.retention_sources.is_empty() && page.versions.iter().all(|v| v.retention_sources.is_empty()));
    let note_row = |id: &NoteId| w.store.find::<Note>(id.as_str()).unwrap().unwrap();
    assert_eq!((note_row(&on_first).anchor.as_str(), note_row(&on_first).body.as_str()), ("", "Check this"), "a clean note on a purged version loses its quote");
    assert!(note_row(&on_clean).anchor.contains("zephyrine"), "one on a clean version keeps it");
    assert_eq!((note_row(&tagged_note).body.as_str(), note_row(&tagged_note).anchor.as_str()), (REDACTED_RECORD_TEXT, ""));
    // The other page still names the third version's content: kept.
    let named = w.store.page_blobs_named(&[blob(1), blob(2), blob(3)]).unwrap();
    assert_eq!(named.into_iter().collect::<Vec<_>>(), vec![blob(2), blob(3)]);
    assert_eq!(w.store.find::<Page>(other.as_str()).unwrap().unwrap().title, "Kestrel plan");
    assert!(skipped(&w.hub(purge(None, None)).unwrap()));
}

/// A pinned page and a project's rules taken back to a clean version, and
/// a pinned page with none archived, each tell the owner in their Inbox
/// once, with no word of the data.
#[test]
fn a_pinned_or_rules_pages_revert_tells_the_owner_once() {
    let mut w = World::new();
    let p = w.project("Launch");
    let q = w.project("Ops");
    let t0 = w.now;
    w.ok(w.member(), page(&p, "plan", "Kestrel launch plan.", None, Vec::new()));
    w.ok(w.member(), Command::WikiPin(WikiPin { project: Some(p.clone()), slug: "plan".into(), pinned: true, ..Default::default() }));
    // As the owner's yes to a tainted thread's change applies it.
    w.ok(w.member(), page(&p, "plan", "Zephyrine numbers.", Some(1), vec![source(t0)]));
    w.ok(w.member(), page(&p, "digest", "Zephyrine digest.", None, vec![source(t0)]));
    w.ok(w.member(), Command::WikiPin(WikiPin { project: Some(p.clone()), slug: "digest".into(), pinned: true, ..Default::default() }));
    w.ok(w.member(), page(&q, "rules", "Zephyrine rules.", Some(1), vec![source(t0)]));
    // An unpinned page going back tells nobody.
    w.ok(w.member(), page(&q, "notes", "Plover notes.", None, Vec::new()));
    w.ok(w.member(), page(&q, "notes", "Zephyrine notes.", Some(1), vec![source(t0)]));

    let named = RetentionPurge { integration_id: GWS.into(), integration_name: Some("Google Workspace".into()), ..RetentionPurge::default() };
    let done = w.hub(Command::HubRetentionPurge(named)).unwrap();
    assert_eq!(events_of(&done.events, EventKind::NoticePosted).len(), 3);
    let notices: Vec<Notice> = w.store.all::<Notice>().unwrap().into_iter().filter(|n| n.key.as_deref().is_some_and(|k| k.starts_with("retention-revert:"))).collect();
    assert_eq!(notices.len(), 3);
    for notice in &notices {
        assert!(notice.for_member && notice.from == Actor::Hub, "{notice:?}");
        assert!(!notice.text.to_lowercase().contains("zephyrine") && notice.text.contains("Google Workspace"), "{}", notice.text);
        assert!(notice.key.as_deref().is_some_and(|k| k.ends_with(&format!(":{GWS}"))), "keyed by the integration's id: {:?}", notice.key);
    }
    let plan = page_row(&w, &p, "plan");
    assert_eq!(plan.body, "Kestrel launch plan.");
    let reverted = notices.iter().find(|n| n.key.as_deref() == Some(format!("retention-revert:{}:{}:{GWS}", plan.id, plan.version).as_str())).expect("the plan's notice");
    assert!(reverted.text.contains("version 1") && reverted.project.as_ref() == Some(&p), "{}", reverted.text);
    assert!(reverted.text.starts_with("Pinned wiki doc \"Page plan\" (`plan`)"), "its clean title and slug: {}", reverted.text);
    let digest = page_row(&w, &p, "digest");
    assert!(digest.archived);
    let archived = notices.iter().find(|n| n.key.as_deref().is_some_and(|k| k.contains(digest.id.as_str()))).expect("the digest's notice");
    assert!(archived.text.starts_with("Pinned wiki doc `digest` was archived") && !archived.text.contains("Page digest"), "its slug, never its tainted title: {}", archived.text);
    let rules = page_row(&w, &q, "rules");
    assert!(!rules.body.contains("ephyrine"));
    assert!(notices.iter().any(|n| n.project.as_ref() == Some(&q) && n.text.starts_with("The project's rules page (`rules`)")));
    assert!(skipped(&w.hub(purge(None, None)).unwrap()));
}

fn item_events(w: &World, item: &ItemId, kind: EventKind) -> Vec<Event> {
    w.store.events_of_kinds(&RowRef::new(RowKind::Item, item.to_string()), &[kind]).unwrap()
}

fn tagged_item(w: &World, item: &ItemId) -> bool {
    !w.item(item).retention_sources.is_empty()
}

/// A page's later version, tagged after a sweep's cut-off, keeps the page
/// found by its provenance: the sweep takes the first version alone, and
/// a later one (or a disconnect) takes the rest.
#[test]
fn a_pages_later_version_keeps_its_provenance_past_a_sweep() {
    let mut w = World::new();
    let p = w.project("Launch");
    let t1 = w.now;
    let t2 = t1 + 60_000;
    let page_id: PageId = made(&w.ok(
        w.member(),
        Command::PageCreate(PageCreate { retention_sources: vec![source(t1)], id: None, project: Some(p.clone()), thread: None, title: "Zephyrine digest".into(), kind: "markdown".into(), content: None, blob: blob(1), inline: false }),
    ));
    w.ok(w.member(), Command::PageAddVersion(PageAddVersion { retention_sources: vec![source(t2)], page: page_id.clone(), content: None, blob: blob(2) }));
    let read = |w: &World| w.store.find::<Page>(page_id.as_str()).unwrap().unwrap();

    w.hub(purge(None, Some(t1 + 1))).unwrap();
    let page = read(&w);
    assert_eq!(page.versions.iter().map(|v| v.blob.as_str()).collect::<Vec<_>>(), [REDACTED_PAGE_BLOB, blob(2).as_str()]);
    assert_eq!(page.title, RETENTION_REMOVED_LINE, "its first version held the title");
    assert_eq!(page.retention_sources, vec![source(t2)], "its later version still says where it came from");

    let done = w.hub(purge(None, Some(t2))).unwrap();
    assert!(!skipped(&done), "found again by its provenance");
    let page = read(&w);
    assert!(page.versions.iter().all(|v| v.blob == REDACTED_PAGE_BLOB) && page.retention_sources.is_empty(), "{page:?}");
    assert!(skipped(&w.hub(purge(None, None)).unwrap()));
}

/// An ask a thread raised clean and then updated with the integration's
/// words is tagged by the update, and purged with its update's reason.
#[test]
fn an_asks_update_tags_it_and_its_words_go() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the mail");
    let agent = World::agent(&worker);
    let t0 = w.now;
    let ask = raised(&w.ok(agent.clone(), raise(&worker, "Kestrel copy", "The kestrel copy needs a yes before it is posted on the blog.", Vec::new())));
    assert!(ask.retention_sources.is_empty());
    w.ok(
        agent.clone(),
        Command::AskUpdate(AskUpdate {
            retention_sources: vec![source(t0)],
            kept_media: Vec::new(),
            ask: ask.id.clone(),
            reason: "The zephyrine figures changed it.".into(),
            title: Some("Zephyrine copy".into()),
            brief: None,
            blocks: None,
            add_parts: Vec::new(),
            replace_parts: Vec::new(),
            remove_parts: Vec::new(),
        }),
    );
    assert_eq!(w.ask(&ask.id).retention_sources, vec![source(t0)], "tagged by the update");
    w.hub(purge(None, None)).unwrap();
    let row = w.ask(&ask.id);
    assert!(!serde_json::to_string(&row).unwrap().to_lowercase().contains("zephyrine"), "{row:?}");
    let updated = w.store.events_of_kinds(&RowRef::new(RowKind::Ask, ask.id.to_string()), &[EventKind::AskUpdated]).unwrap();
    assert!(!updated.is_empty() && updated.iter().all(|e| !e.detail.to_string().to_lowercase().contains("zephyrine")), "{updated:?}");
}

/// A batch tags only the items it wrote words onto: a hold or a stale
/// close with a note, on those it did; a dispatch, a reclaim or a hold
/// with no note writes none.
#[test]
fn a_batch_tags_only_the_items_it_wrote_words_onto() {
    let mut w = World::new();
    let p = w.project("Launch");
    let outcome = w.outcome(&p, "Ship");
    let worker = w.thread(Some(&p), "Plan");
    let t0 = w.now;
    let (held, _) = w.file(World::agent(&worker), item_under(&outcome, "Kestrel one"));
    let (closed, _) = w.file(World::agent(&worker), item_under(&outcome, "Kestrel two"));
    let (quiet, _) = w.file(World::agent(&worker), item_under(&outcome, "Kestrel three"));
    w.close(&closed, "Done by hand");
    let batch = |action: BatchAction, items: Vec<ItemId>, note: Option<&str>| {
        Command::ItemBatch(ItemBatch {
            retention_sources: vec![source(t0)],
            project: Some(p.clone()),
            action,
            items,
            role: None,
            lease_ms: None,
            reason: (action == BatchAction::Hold).then(|| "Waiting on the launch".into()),
            recheck_condition: (action == BatchAction::Hold).then(|| "The launch is out".into()),
            auto_dispatch: None,
            note: note.map(str::to_owned),
            prompt: None,
            target: None,
        })
    };
    // No note: nothing written onto the items.
    w.ok(w.member(), batch(BatchAction::Hold, vec![quiet.clone()], None));
    w.ok(w.member(), batch(BatchAction::Reclaim, vec![quiet.clone()], None));
    assert!(!tagged_item(&w, &quiet));
    // A note: the one held is tagged, the closed one (refused) is not.
    let applied = w.ok(w.member(), batch(BatchAction::Hold, vec![held.clone(), closed.clone()], Some("zephyrine says wait")));
    let Output::Batched { results, .. } = &applied.output else { panic!("{:?}", applied.output) };
    assert!(results.iter().any(|r| r.item == held && r.ok) && results.iter().any(|r| r.item == closed && !r.ok), "{results:?}");
    assert!(tagged_item(&w, &held));
    assert!(!tagged_item(&w, &closed));
}

/// A write that puts no words on a row (a yes, a withdrawal with no note,
/// a drop or hold with none, a skipped one) never tags it; one with
/// words does, and a manual close's note leaves its event when purged.
#[test]
fn only_a_write_with_words_tags_its_row_and_a_close_notes_event_is_scrubbed() {
    let mut w = World::new();
    let p = w.project("Launch");
    let outcome = w.outcome(&p, "Ship");
    let worker = w.thread(Some(&p), "Read the mail");
    let agent = World::agent(&worker);
    let t0 = w.now;
    // Asks: a yes from Hive, a withdrawal with no note.
    let mut approve: NewPart = serde_json::from_value(PartKind::Approve.example()).unwrap();
    approve.id = Some("p1".into());
    let Command::AskRaise(mut asking) = raise(&worker, "Kestrel post", "The kestrel post needs a yes before it is posted on the blog.", Vec::new()) else { unreachable!() };
    asking.parts = vec![approve];
    let yes_ask = raised(&w.ok(agent.clone(), Command::AskRaise(asking)));
    let hive = yes_ask.for_hive.clone().expect("raised to its Hive");
    let yes = |note: &str| {
        Command::AskAnswer(AskAnswer {
            retention_sources: vec![source(t0)],
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: yes_ask.id.clone(),
            part: "p1".into(),
            value: AnswerValue::Yes,
            through: "web".into(),
            note: note.into(),
            expect_rev: None,
        })
    };
    w.ok(World::agent(&hive), yes(""));
    assert!(w.ask(&yes_ask.id).retention_sources.is_empty(), "a bare yes writes no words");
    let quiet = raised(&w.ok(agent.clone(), raise(&worker, "Plover post", "The plover post needs a yes before it is posted on the blog.", Vec::new())));
    w.ok(agent.clone(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: vec![source(t0)], ask: quiet.id.clone(), note: "  ".into() }));
    assert!(w.ask(&quiet.id).retention_sources.is_empty(), "a withdrawal with no note writes no words");
    let filed = raised(&w.ok(agent.clone(), raise(&worker, "Grebe post", "The grebe post needs a yes before it is posted on the blog.", Vec::new())));
    let log = kept_log();
    w.ok(agent.clone(), Command::AskWithdraw(AskWithdraw { note_files: vec![log.id.clone()], note_stored: vec![StoredFile::from(&log)], note_refs: Vec::new(), kept_files: vec![log], retention_sources: vec![source(t0)], ask: filed.id.clone(), note: String::new() }));
    assert_eq!(w.ask(&filed.id).retention_sources, vec![source(t0)], "a file alone is kept from the integration too");
    // Items: a hold with no note, a drop, a manual close with a note.
    let (held, _) = w.file(agent.clone(), item_under(&outcome, "Kestrel hold"));
    w.ok(w.member(), Command::ItemHold(ItemHold { retention_sources: vec![source(t0)], item: held.clone(), holder: Holder::Agent { role: None }, note: None, epoch: None, auto_dispatch: Some(false), target: None, clear_target: false, handoff: None, handoff_post: None }));
    assert!(!tagged_item(&w, &held), "a hold with no note writes no words");
    w.ok(w.member(), Command::ItemHold(ItemHold { retention_sources: vec![source(t0)], item: held.clone(), holder: Holder::Agent { role: None }, note: Some("zephyrine says wait".into()), epoch: None, auto_dispatch: Some(false), target: None, clear_target: false, handoff: None, handoff_post: None }));
    assert!(tagged_item(&w, &held), "a hold's note is words");
    let (closed, _) = w.file(agent.clone(), item_under(&outcome, "Kestrel close"));
    w.ok(
        w.member(),
        Command::ItemClose(ItemClose { retention_sources: vec![source(t0)], item: closed.clone(), proof: ProofOf::Manual { note: "zephyrine total 42".into() }, version: None, epoch: None, result: None, tags: Vec::new() }),
    );
    assert!(tagged_item(&w, &closed));
    w.hub(purge(None, None)).unwrap();
    let closes = item_events(&w, &closed, EventKind::ItemClosed);
    assert!(!closes.is_empty());
    for event in closes {
        assert_eq!(event.detail["proof"]["what"]["note"].as_str(), Some(RETENTION_REMOVED_LINE), "{}", event.detail);
    }
    assert_eq!(w.ask(&yes_ask.id).title, "Kestrel post", "an untagged ask stays");
}

/// A tagged secret ask, answered: its purge keeps where the hub keeps the
/// secret (the part's name, variable and fields' keys, and the answer
/// naming the kept key), so the hub still finds the secret by it; what the
/// part said of it goes.
#[test]
fn a_secret_asks_purge_keeps_where_its_secret_is() {
    let mut w = World::new();
    let asker = w.thread(None, "Release job");
    let t0 = w.now;
    let secret: NewPart = serde_json::from_value(serde_json::json!({
        "id": "token", "kind": "secret", "name": "github-token", "what": "A zephyrine token for the release",
        "service": "Zephyrine", "setup_url": "https://zephyrine.example/tokens", "env": "GITHUB_TOKEN",
        "label": "Zephyrine", "secret_kind": "custom", "fields": [{ "key": "token", "label": "Zephyrine token" }]
    }))
    .expect("a secret part");
    let Command::AskRaise(mut asking) = raise(&asker, "A zephyrine token", "The release job needs a token to open pull requests on the website.", vec![source(t0)]) else { unreachable!() };
    asking.parts = vec![secret];
    let ask = raised(&w.ok(World::agent(&asker), Command::AskRaise(asking)));
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Vec::new(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.id.clone(),
            part: "token".into(),
            value: AnswerValue::kept_as("my-secret"),
            through: "web".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let kept = w.store.kept_secret_answers().unwrap();
    assert!(kept.iter().any(|(_, name, _)| name == "my-secret"), "{kept:?}");

    w.hub(purge(None, None)).unwrap();
    assert_eq!(w.store.kept_secret_answers().unwrap(), kept, "the hub still finds the secret");
    let row = w.ask(&ask.id);
    let part = &row.parts[0];
    let PartSpec::Secret { name, what, service, setup_url, env, label, fields, .. } = &part.spec else { panic!("{part:?}") };
    assert_eq!((name.as_str(), env.as_str(), fields[0].key.as_str()), ("github-token", "GITHUB_TOKEN", "token"));
    assert_eq!((what.as_str(), service.as_str(), setup_url.as_str(), fields[0].label.as_str()), (RETENTION_REMOVED_LINE, RETENTION_REMOVED_LINE, RETENTION_REMOVED_LINE, RETENTION_REMOVED_LINE));
    assert_eq!(label.as_deref(), Some(RETENTION_REMOVED_LINE));
    assert!(matches!(&part.answer.as_ref().unwrap().value, AnswerValue::Given { kept: Some(kept), .. } if kept == "my-secret"));
    assert!(!serde_json::to_string(&row).unwrap().to_lowercase().contains("zephyrine"), "{row:?}");
}

/// The last of the words a tainted thread writes onto rows
/// (`itm_01MACXARGXH7THYBHXBFM2J4QQ`): a Hive's note passing an ask on, an
/// item's wait's why, and a hold's reason each tag their row (an empty why
/// tags none) and go with the integration; what the hold parks, the wait
/// and who the ask is for stay.
#[test]
fn an_escalations_note_a_waits_why_and_a_holds_reason_go_with_it() {
    let mut w = World::new();
    let p = w.project("Launch");
    let outcome = w.outcome(&p, "Ship");
    let worker = w.thread(Some(&p), "Read the mail");
    let t0 = w.now;
    let ask = raised(&w.ok(World::agent(&worker), raise(&worker, "Kestrel copy", "The kestrel copy needs a yes before it is posted on the blog.", Vec::new())));
    let hive = ask.for_hive.clone().expect("raised to its project's Hive");
    w.ok(World::agent(&hive), Command::AskEscalate(AskEscalate { retention_sources: vec![source(t0)], ask: ask.id.clone(), to: None, note: "The zephyrine figures need the owner.".into() }));
    assert_eq!(w.ask(&ask.id).retention_sources, vec![source(t0)], "tagged by the note passing it on");

    let (waiting, _) = w.file(w.member(), item_under(&outcome, "Kestrel launch"));
    let (quiet, _) = w.file(w.member(), item_under(&outcome, "Plover launch"));
    let on = WaitOn::Event { pattern: "ci.passed".into() };
    w.ok(World::agent(&worker), Command::WaitAdd(WaitAdd { retention_sources: vec![source(t0)], waiter: Waiter::Item { item: waiting.clone() }, on: on.clone(), why: "Once the zephyrine shipment lands.".into(), stuck_after: None }));
    w.ok(World::agent(&worker), Command::WaitAdd(WaitAdd { retention_sources: vec![source(t0)], waiter: Waiter::Item { item: quiet.clone() }, on: on.clone(), why: String::new(), stuck_after: None }));
    assert!(tagged_item(&w, &waiting), "a why tags its item");
    assert!(!tagged_item(&w, &quiet), "no why, no words: untagged");

    let (parked, _) = w.file(w.member(), item_under(&outcome, "Osprey launch"));
    let hold: HoldId = made(&w.ok(
        w.member(),
        Command::HoldSet(HoldSet { retention_sources: vec![source(t0)], id: None, reason: "Until the zephyrine deal is signed".into(), releases: Releases::Go { member: None }, items: vec![parked.clone()] }),
    ));
    let read_hold = |w: &World| w.store.find::<Hold>(hold.as_str()).unwrap().unwrap();
    assert_eq!(read_hold(&w).retention_sources, vec![source(t0)]);

    let done = w.hub(purge(None, None)).unwrap();
    let detail = &events_of(&done.events, EventKind::RetentionPurged)[0].detail;
    assert_eq!((detail["asks"].as_u64(), detail["items"].as_u64(), detail["holds"].as_u64()), (Some(1), Some(1), Some(1)), "{detail}");
    let row = w.ask(&ask.id);
    assert!(!serde_json::to_string(&row).unwrap().to_lowercase().contains("zephyrine"), "{row:?}");
    let escalated = w.store.events_of_kinds(&RowRef::new(RowKind::Ask, ask.id.to_string()), &[EventKind::AskEscalated]).unwrap();
    assert!(!escalated.is_empty() && escalated.iter().all(|e| !e.detail.to_string().to_lowercase().contains("zephyrine")), "{escalated:?}");
    let item = w.item(&waiting);
    assert!(item.waits_on.iter().any(|wait| wait.on == on && wait.why == RETENTION_REMOVED_LINE), "its wait stays, its why goes: {:?}", item.waits_on);
    assert!(item_events(&w, &waiting, EventKind::WaitAdded).iter().all(|e| !e.detail.to_string().to_lowercase().contains("zephyrine")));
    assert_eq!(w.item(&quiet).title, "Plover launch", "an untagged item stays");
    let row = read_hold(&w);
    assert_eq!((row.reason.as_str(), row.state), (RETENTION_REMOVED_LINE, HoldState::Active), "its reason goes; it still holds");
    assert!(row.retention_sources.is_empty());
    let set = w.store.events_of_kinds(&RowRef::new(RowKind::Hold, hold.to_string()), &[EventKind::HoldSet]).unwrap();
    assert!(!set.is_empty() && set.iter().all(|e| !e.detail.to_string().to_lowercase().contains("zephyrine")), "{set:?}");
    assert!(w.item(&parked).waits_on.iter().any(|wait| wait.on == WaitOn::Hold { hold: hold.clone() }), "what it parks stays parked");
    assert!(skipped(&w.hub(purge(None, None)).unwrap()), "nothing left to do");
}

/// `item.update`: a title or a body written after calling the integration
/// tags its item, and a purge takes both and the title its event keeps. An
/// edit that changes nothing, or that only clears the body, tags nothing.
#[test]
fn an_items_edited_title_and_body_go_with_it() {
    let mut w = World::new();
    let project = w.project("Aurora");
    let outcome = w.outcome(&project, "Ship the launch");
    let t0 = w.now;
    let filed = |w: &mut World, title: &str| {
        let mut file = item_under(&outcome, title);
        file.body = "The first draft.".into();
        w.file(w.member(), file).0
    };
    let update = |item: &ItemId, title: Option<&str>, body: Option<&str>| {
        Command::ItemUpdate(ItemUpdate { retention_sources: vec![source(t0)], item: item.clone(), title: title.map(str::to_owned), body: body.map(str::to_owned), epoch: None })
    };

    let same = filed(&mut w, "Print the flyers");
    assert!(skipped(&w.ok(w.member(), update(&same, Some("Print the flyers"), Some("The first draft.")))));
    assert!(!tagged_item(&w, &same), "nothing was written");
    w.ok(w.member(), update(&same, None, Some("")));
    assert!(!tagged_item(&w, &same), "a cleared body has no words");
    // Words sent as they already were are not this edit's, whatever else it
    // changes: a title beside a cleared body, a body beside no new title.
    let beside = filed(&mut w, "Plover seating plan");
    w.ok(w.member(), update(&beside, Some("Plover seating plan"), Some("")));
    assert!(!tagged_item(&w, &beside), "its title was there before; clearing its body wrote nothing");
    assert_eq!(item_events(&w, &beside, EventKind::ItemUpdated)[0].detail["changed"], serde_json::json!(["body"]));

    let retitled = filed(&mut w, "Order the paper");
    w.ok(w.member(), update(&retitled, Some("Order the zephyrine paper"), None));
    let specced = filed(&mut w, "Book the hall");
    w.ok(w.member(), update(&specced, None, Some("Zephyrine wants the big hall.")));
    for item in [&retitled, &specced] {
        assert!(tagged_item(&w, item), "{item}");
    }
    assert_eq!(item_events(&w, &retitled, EventKind::ItemUpdated)[0].detail["title"], "Order the zephyrine paper");

    let done = w.hub(purge(None, None)).unwrap();
    assert_eq!(events_of(&done.events, EventKind::RetentionPurged)[0].detail["items"].as_u64(), Some(2));
    for item in [&retitled, &specced] {
        let row = w.item(item);
        assert_eq!((row.title.as_str(), row.body.as_str()), (RETENTION_REMOVED_LINE, REDACTED_RECORD_TEXT));
        for event in item_events(&w, item, EventKind::ItemUpdated) {
            assert!(!event.detail.to_string().to_lowercase().contains("zephyrine"), "{}", event.detail);
        }
    }
    assert_eq!(w.item(&same).title, "Print the flyers", "an untagged item stays");
    assert_eq!(w.item(&beside).title, "Plover seating plan", "nor does a purge take a title the edit left as it was");

    // Either changed tags it, the other sent as it was.
    for (title, body) in [("Zephyrine seating plan", "The first draft."), ("Plover seating plan", "Zephyrine sits up front.")] {
        let edited = filed(&mut w, "Plover seating plan");
        w.ok(w.member(), update(&edited, Some(title), Some(body)));
        assert!(tagged_item(&w, &edited), "{title}: {body}");
    }
}

/// A command told again under its id is the same command whatever the hub
/// stamps on it then: its thread called the integration since, called
/// another, or its session was cleared. It is answered as it was, nothing is
/// written again, and the row keeps the tags of when it was written. Other
/// words under that id are still another command.
#[test]
fn a_write_told_again_with_other_tags_is_answered_as_it_was() {
    let mut w = World::new();
    let p = w.project("Launch");
    let worker = w.thread(Some(&p), "Read the docs");
    let agent = World::agent(&worker);
    let t0 = w.now;
    let other = RetentionSource { integration_id: "dev.pill.other".into(), profile_id: None, at: t0 };
    let stamps = [Vec::new(), vec![source(t0)], vec![source(t0), other]];
    let many = |body: &str, sources: Vec<RetentionSource>| {
        let one = |body: String| BoardPostArgs { channel: Some("research/many".into()), body, retention_sources: sources.clone(), ..BoardPostArgs::default() };
        Command::BoardPostMany(BoardPostMany { project: None, posts: vec![one(format!("{body} one")), one(format!("{body} two"))] })
    };
    type Write<'a> = &'a dyn Fn(&str, Vec<RetentionSource>) -> Command;
    let writes: [(&str, Write); 4] = [
        ("post", &|body, sources| post("research/docs", body, sources)),
        ("many", &many),
        ("page", &|body, sources| page(&p, &format!("page-{}", body.len()), body, None, sources)),
        ("decide", &|body, sources| decide(body, body, sources)),
    ];
    for (name, write) in writes {
        for (n, first) in stamps.iter().enumerate() {
            let words = format!("Plover {}", "x".repeat(n));
            let id = format!("told-{name}-{n}");
            let sent = Envelope::new(id.clone(), agent.clone(), write(&words, first.clone()));
            let took = w.store.apply(&sent, w.now).unwrap_or_else(|why| panic!("{id}: {why:?}"));
            assert!(!took.replayed);
            let rows = |w: &World| (w.store.all::<BoardPost>().unwrap(), w.store.all::<WikiPage>().unwrap(), w.store.all::<DecisionRow>().unwrap());
            let before = rows(&w);
            for again in &stamps {
                let told = Envelope::new(id.clone(), agent.clone(), write(&words, again.clone()));
                let answered = w.store.apply(&told, w.now).unwrap_or_else(|why| panic!("{id}, {first:?} then {again:?}: {why:?}"));
                assert!(answered.replayed, "{id}");
                assert_eq!((answered.revision, &answered.output), (took.revision, &took.output), "{id}");
                assert_eq!(rows(&w), before, "{id}: nothing written, its first tags kept");
            }
            let reused = w.store.apply(&Envelope::new(id.clone(), agent.clone(), write("Other words entirely", first.clone())), w.now);
            assert!(matches!(reused, Err(Rejected::IdReused { .. })), "{id}: {reused:?}");
        }
    }
    let tagged = w.store.all::<BoardPost>().unwrap().iter().filter(|post| !post.retention_sources.is_empty()).count();
    assert_eq!(tagged, 6, "the stamped posts alone are tagged, as they were first written");
}
