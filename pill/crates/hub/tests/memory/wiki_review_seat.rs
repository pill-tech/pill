//! A Hive Review of a project's wiki maintains the wiki itself: on every
//! surface it is never listed a tool that would hand its work on (an
//! outcome proposed or made, an item filed or batched, a thread started);
//! called anyway, directly or through `tool_run`, each is refused with
//! where its work goes instead, before anything of it is kept. It splits an
//! oversized page in one call (`wiki_split`). The project's own Hive
//! discussion keeps every tool, as before.
//!
//! Run with `cargo test -p pill-hub --test memory wiki_review_seat::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::file_write::AGENT_WRITE_TOOLS;
use pill_hub::tools::{SANDBOX_FILES_READ, TOOL_FIND, TOOL_RUN, WIKI_REVIEW_CORE, WIKI_REVIEW_DELEGATION_REFUSED, WIKI_REVIEW_FILES_REFUSED, WIKI_REVIEW_HELD, WIKI_REVIEW_UNSPOKEN, WIKI_REVIEW_UNSPOKEN_REFUSED};
use pill_hub::{Config, Hub, ManualClock, ToolSurface, ToolSurfaces};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;

struct World {
    _scratch: Scratch,
    hub: Hub,
    owner: MemberId,
}

async fn start(name: &str, surfaces: ToolSurfaces) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.tool_surface = surfaces;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    World { _scratch: scratch, hub, owner }
}

fn me(w: &World) -> Actor {
    Actor::Member { member: w.owner.clone() }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

async fn names(hub: &Hub, thread: &ThreadId) -> Vec<String> {
    hub.tools.list_for(thread).await.1.into_iter().map(|tool| tool.name).collect()
}

async fn call(hub: &Hub, thread: &ThreadId, call: &str, tool: &str, args: Value) -> Result<Value, String> {
    let (content, error) = Box::pin(hub.tools.call_as_thread(thread, call, tool, args)).await;
    match error {
        Some(why) => Err(why),
        None => Ok(serde_json::from_str(&content).unwrap_or_else(|_| json!(content))),
    }
}

/// What a refused hand-on would have kept: items, threads and outcomes
/// by the names they would take.
async fn kept(hub: &Hub) -> (usize, usize, usize) {
    hub.record
        .read(|store| {
            let items = store.all::<Item>()?.into_iter().filter(|item| item.title == "Split the guide").count();
            let threads = store.all::<Thread>()?.into_iter().filter(|t| t.title == "Split the guide").count();
            let outcomes = store.all::<Outcome>()?.into_iter().filter(|o| o.title == "Tidy the wiki").count();
            Ok((items, threads, outcomes))
        })
        .await
        .unwrap()
}

/// Each tool a review is held from, with arguments it would take.
fn handing_on(project: &ProjectId) -> Vec<(&'static str, Value)> {
    vec![
        ("outcome_propose", json!({ "title": "Tidy the wiki", "goal": "A small, current wiki" })),
        ("outcome_create", json!({ "title": "Tidy the wiki", "goal": "A small, current wiki" })),
        ("item_file", json!({ "title": "Split the guide", "project": project })),
        ("item_batch", json!({ "ops": [] })),
        ("thread_create", json!({ "title": "Split the guide", "project": project })),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wiki_review_is_held_to_maintaining_the_wiki_itself_on_every_surface() {
    for (n, (surface, surfaces)) in [("full", ToolSurfaces::all(ToolSurface::Full)), ("tiered", ToolSurfaces::all(ToolSurface::Tiered))].into_iter().enumerate() {
        let w = start(&format!("wiki-review-seat-{n}"), surfaces).await;
        let project: ProjectId = made(&apply(&w.hub, "project", me(&w), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Engineering" })).unwrap())).await);
        let guide = "# Guide\n\nHow it works.\n\n## Payments\n\nCards only.\n\n## Shipping\n\nTwo days.";
        let write = WikiWrite { project: Some(project.clone()), slug: "guide".into(), title: Some("Guide".into()), summary: Some("How checkout works".into()), body: guide.into(), ..Default::default() };
        apply(&w.hub, "guide", me(&w), Command::WikiWrite(write)).await;
        apply(&w.hub, "review", me(&w), Command::WikiReviewStart(WikiReviewStart { project: Some(project.clone()), note: None })).await;
        let review = w
            .hub
            .record
            .read(|store| Ok(store.all::<Thread>()?.into_iter().find(|t| matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == WIKI_REVIEW_WHY)).expect("the review").id))
            .await
            .unwrap();
        let create = DiscussionCreate { project: project.clone(), title: "Launch".into(), first_message: "Let's plan the launch".into(), mentions: vec![], from_thread: None };
        let talk: ThreadId = made(&apply(&w.hub, "talk", me(&w), Command::DiscussionCreate(create)).await);

        // Listed: nothing that hands its work on; the split it needs.
        let listed = names(&w.hub, &review).await;
        for held in WIKI_REVIEW_HELD {
            assert!(!listed.iter().any(|name| name == held), "{surface}: the review is listed {held}: {listed:?}");
        }
        for write in AGENT_WRITE_TOOLS {
            assert!(!listed.iter().any(|name| name == write), "{surface}: the review is listed {write}: {listed:?}");
        }
        assert!(listed.iter().any(|name| name == "wiki_split") && listed.iter().any(|name| name == "wiki_write"), "{surface}: {listed:?}");
        let theirs = names(&w.hub, &talk).await;
        for wanted in ["item_file", "outcome_propose", "thread_create"] {
            assert!(theirs.iter().any(|name| name == wanted), "{surface}: the Hive's own discussion is not listed {wanted}: {theirs:?}");
        }

        // WB-4A: tiered, it is listed its own core alone, and finds and runs
        // any other tool of the Hive's, `job_start` too, which it could call
        // no other way, but none that speaks on a channel; the Hive's own discussion, listed its flat-only
        // tools, is told to call one by its name, as before.
        if surface == "tiered" {
            let mut wanted: Vec<&str> = vec![TOOL_FIND, TOOL_RUN];
            wanted.extend(WIKI_REVIEW_CORE);
            wanted[2..].sort_unstable();
            assert_eq!(listed, wanted);
            for tool in ["job_start", "board_post", "wiki_check_watch_paths"] {
                let found = call(&w.hub, &review, &format!("find-{tool}"), TOOL_FIND, json!({ "query": tool })).await.unwrap();
                assert_eq!(found["matches"][0]["name"], tool, "{found}");
            }
            let flat = "is never run through `tool_run`";
            let run = json!({ "name": "job_start", "args": {} });
            let reached = call(&w.hub, &review, "run-job", TOOL_RUN, run.clone()).await.unwrap_err();
            assert!(!reached.contains(flat) && reached.contains("command"), "read as the tool itself reads it: {reached}");
            let refused = call(&w.hub, &talk, "hive-run-job", TOOL_RUN, run).await.unwrap_err();
            assert!(refused.contains(flat), "{refused}");
            for (k, tool) in WIKI_REVIEW_UNSPOKEN.iter().enumerate() {
                let args = json!({ "channel": "imessage", "to": { "kind": "phone", "address": "+15550111" }, "text": "The wiki is tidy." });
                let run = json!({ "name": tool, "args": args });
                assert_eq!(call(&w.hub, &review, &format!("speak-{k}"), TOOL_RUN, run.clone()).await.unwrap_err(), WIKI_REVIEW_UNSPOKEN_REFUSED, "{tool}");
                let nested = json!({ "name": TOOL_RUN, "args": run });
                assert_eq!(call(&w.hub, &review, &format!("speak-nested-{k}"), TOOL_RUN, nested).await.unwrap_err(), WIKI_REVIEW_UNSPOKEN_REFUSED, "{tool}, wrapped twice");
                let found = call(&w.hub, &review, &format!("find-speak-{k}"), TOOL_FIND, json!({ "query": tool })).await.unwrap();
                assert!(!found["matches"].as_array().unwrap().iter().any(|hit| hit["name"] == *tool), "never offered what it is refused: {found}");
            }
        }

        // It reads the owner's files and changes none: each write is
        // refused in a review's own words, called by its name or through
        // `tool_run`, and never found; the reads stay its own. The Hive's
        // own discussion is refused no write so.
        let on_node = json!({ "node": "nod_01M97EWDP5QCEZDEZM20FGYDE9", "path": "/tmp/guide.md" });
        for (k, tool) in AGENT_WRITE_TOOLS.iter().enumerate() {
            assert_eq!(call(&w.hub, &review, &format!("write-{k}"), tool, on_node.clone()).await.unwrap_err(), WIKI_REVIEW_FILES_REFUSED, "{surface}: {tool}");
            let theirs = call(&w.hub, &talk, &format!("hive-write-{k}"), tool, on_node.clone()).await.unwrap_err();
            assert!(!theirs.contains(WIKI_REVIEW_FILES_REFUSED), "{surface}: the Hive's {tool}: {theirs}");
            // A name near a write's is never answered with one, as the
            // Hive's own discussion is.
            let near = tool.trim_end_matches("_on_node").trim_end_matches("_to_node");
            let said = call(&w.hub, &review, &format!("near-write-{k}"), near, on_node.clone()).await.unwrap_err();
            assert!(said.contains("is not one of") && !AGENT_WRITE_TOOLS.iter().any(|write| said.contains(write)), "{surface}: {near}: {said}");
            let theirs = call(&w.hub, &talk, &format!("hive-near-write-{k}"), near, on_node.clone()).await.unwrap_err();
            assert!(theirs.contains(tool), "{surface}: the Hive's {near}: {theirs}");
            if surface == "tiered" {
                let run = json!({ "name": tool, "args": on_node });
                assert_eq!(call(&w.hub, &review, &format!("run-write-{k}"), TOOL_RUN, run.clone()).await.unwrap_err(), WIKI_REVIEW_FILES_REFUSED, "{tool}");
                let nested = json!({ "name": TOOL_RUN, "args": run });
                assert_eq!(call(&w.hub, &review, &format!("nested-write-{k}"), TOOL_RUN, nested).await.unwrap_err(), WIKI_REVIEW_FILES_REFUSED, "{tool}, wrapped twice");
                let found = call(&w.hub, &review, &format!("find-write-{k}"), TOOL_FIND, json!({ "query": tool })).await.unwrap();
                assert!(!found["matches"].as_array().unwrap().iter().any(|hit| AGENT_WRITE_TOOLS.iter().any(|write| hit["name"] == *write)), "never offered a write: {found}");
            }
        }
        for (k, tool) in SANDBOX_FILES_READ.iter().enumerate() {
            let mut reads = vec![call(&w.hub, &review, &format!("read-{k}"), tool, on_node.clone()).await];
            if surface == "tiered" {
                reads.push(call(&w.hub, &review, &format!("run-read-{k}"), TOOL_RUN, json!({ "name": tool, "args": on_node })).await);
                if !WIKI_REVIEW_CORE.contains(tool) {
                    let found = call(&w.hub, &review, &format!("find-read-{k}"), TOOL_FIND, json!({ "query": tool })).await.unwrap();
                    assert_eq!(found["matches"][0]["name"], *tool, "{found}");
                }
            }
            for read in reads {
                // No such machine here: it answers for itself, never as held.
                let Err(why) = read else { continue };
                assert!(!why.contains(WIKI_REVIEW_FILES_REFUSED) && !why.contains("is not one of"), "{surface}: {tool}: {why}");
            }
        }

        // Called anyway: refused, directly and through `tool_run`, before
        // anything of it is kept.
        for (k, (tool, args)) in handing_on(&project).into_iter().enumerate() {
            let direct = call(&w.hub, &review, &format!("direct-{k}"), tool, args.clone()).await.unwrap_err();
            assert!(direct.contains(WIKI_REVIEW_DELEGATION_REFUSED), "{surface}: {tool}: {direct}");
            if surface == "tiered" {
                let through = call(&w.hub, &review, &format!("run-{k}"), TOOL_RUN, json!({ "name": tool, "args": args })).await.unwrap_err();
                assert!(through.contains(WIKI_REVIEW_DELEGATION_REFUSED), "{surface}: {tool} through tool_run: {through}");
            }
        }
        assert_eq!(kept(&w.hub).await, (0, 0, 0), "{surface}: nothing of it kept");
        // The Hive's own discussion is never refused so.
        for (k, (tool, args)) in handing_on(&project).into_iter().enumerate() {
            if let Err(why) = call(&w.hub, &talk, &format!("hive-{k}"), tool, args).await {
                assert!(!why.contains(WIKI_REVIEW_DELEGATION_REFUSED), "{surface}: the Hive's {tool}: {why}");
            }
        }

        // It splits the oversized page itself, in one call.
        let version = w.hub.record.read(|store| Ok(store.all::<WikiPage>()?.into_iter().find(|p| p.slug == "guide").expect("the guide").version)).await.unwrap();
        let args = json!({ "slug": "guide", "expected_version": version, "parts": [{ "section": "Payments", "slug": "guide/payments" }, { "section": "Shipping", "slug": "guide/shipping" }], "overview_slug": "guide/index" });
        let split = call(&w.hub, &review, "split", "wiki_split", args).await.unwrap_or_else(|why| panic!("{surface}: {why}"));
        assert_eq!(split["output"]["kind"], "wiki_split", "{surface}: {split}");
        assert_eq!(split["output"]["overview"]["slug"], "guide/index", "{surface}: {split}");
        let slugs: Vec<String> = w.hub.record.read(|store| Ok(store.all::<WikiPage>()?.into_iter().filter(|p| !p.archived).map(|p| p.slug).collect())).await.unwrap();
        for slug in ["guide/index", "guide/payments", "guide/shipping"] {
            assert!(slugs.iter().any(|s| s == slug), "{surface}: {slug} in {slugs:?}");
        }
        assert!(!slugs.iter().any(|s| s == "guide"), "{surface}: {slugs:?}");
    }
}
