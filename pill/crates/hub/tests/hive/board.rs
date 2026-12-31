//! A project's agent board through the hub, with a stand-in node: a thread
//! is offered the board's commands and its reads as tools, posts and reads
//! its own project's board, holds a claim without carrying its token, is
//! paced past 20 calls at once, and is refused another project's board.
//! The member reads any board on the socket (`pill-hub read`) and a client
//! over the feed, and never posts. A renewed claim's token is still filled
//! in past the first lease's end, and `board.stats` counts only what the
//! caller may read. A held claim is still filled in after the hub restarts
//! (kept sealed in `keys.db`), only for its own thread; a settled, lapsed or
//! cancelled one is not. A thread that names its own token but no epoch
//! is given the epoch; one naming another token is not, and an old token's
//! `claim_lost` leaves the claim it holds now. The board tools as served
//! still say the reducer's bounds on leases, repeats and batch sizes. A
//! channel named by its id is read as that channel, and an id of no
//! channel here is refused alike, whoever's it is.
//!
//! Run with `cargo test -p pill-hub --test hive board::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::client::{FeedFrame, Wanted};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult, ToolsOrder};
use pill_proto::{IdGen, MemberId, NodeId, ProjectId, ThreadId};
use serde_json::{json, Value};


fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

fn call(call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> NodeFrame {
    NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })
}

async fn answer(node: &mut StandIn, frame: NodeFrame) -> ToolResult {
    node.send(&frame).await;
    node.until("the tool's result", result_of).await
}

/// What a tool returned, which must be no refusal.
fn read_back(result: &ToolResult) -> Value {
    assert_eq!(result.error, None, "{result:?}");
    serde_json::from_str(&result.content).expect("a tool answers JSON")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_posts_claims_and_reads_its_own_projects_board_through_its_tools() {
    let scratch = Scratch::new("board");
    let hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;

    let launch = client.created("project.create", json!({ "name": "Spring launch" }));
    let taxes = client.created("project.create", json!({ "name": "Taxes" }));
    client.done("board.create_channel", json!({ "project": taxes, "path": "receipts" }));

    let thread = client.created("thread.create", json!({ "title": "Book the venue", "project": launch, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Book the venue, and leave a note for whoever is next" }));
    let mut tools: Option<ToolsOrder> = None;
    let turn: StartTurn = node
        .until("a turn", |frame| match frame {
            HubFrame::Tools(order) => {
                tools = Some(order.clone());
                None
            }
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    let tools = tools.expect("a new thread is sent its tools");
    for (name, reads) in [("board_post", false), ("board_task_claim", false), ("board_list_channels", true), ("board_read", true), ("board_tasks", true), ("board_leases", true)] {
        let tool = tools.tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name} is not offered"));
        assert_eq!(tool.reads, reads, "{name}");
    }
    // The schemas a thread is given say what the hub takes (B62): a range
    // of `after` and `before`, and `labels` to post as a JSON object.
    let offered = |name: &str| tools.tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name} is not offered")).clone();
    let field = |tool: &pill_proto::wire::ToolSpec, key: &str| tool.input["properties"][key]["description"].as_str().unwrap_or_default().replace('\n', " ");
    let read_tool = offered("board_read");
    for key in ["after", "before"] {
        assert!(field(&read_tool, key).contains("strictly between"), "{key}: {}", field(&read_tool, key));
    }
    assert!(field(&read_tool, "before").contains("Not with `wait`"));
    assert!(field(&read_tool, "before").contains("oldest first, newest last") && !field(&read_tool, "before").contains("newest first"));
    for name in ["board_post", "board_reply"] {
        let tool = offered(name);
        assert_eq!(tool.input["properties"]["labels"]["type"], "object", "{name}");
        assert!(field(&tool, "labels").contains("JSON object") && field(&tool, "labels").contains("Not a list of `key=value`"), "{name}: {}", field(&tool, "labels"));
        assert!(tool.description.contains("a JSON object of key to value") && !tool.description.contains("Labels (`key=value`)"), "{name}: {}", tool.description);
        // B120: and, as offered, the keys the hub keeps for itself.
        for key in pill_proto::board::RESERVED_LABEL_KEYS {
            assert!(field(&tool, "labels").contains(&format!("`{key}`")), "{name}: `{key}` unnamed: {}", field(&tool, "labels"));
        }
    }
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;

    // The channel is made by the first post on it, on its own board.
    let posted = read_back(&answer(&mut node, call("c1", &tid, "board_post", json!({ "channel": "Venue/Handoffs", "body": "The venue is booked." }))).await);
    let root = posted["output"]["board"]["seq"].as_u64().unwrap();
    let replied = read_back(&answer(&mut node, call("c2", &tid, "board_reply", json!({ "thread": root, "body": "Deposit paid." }))).await);
    let reply = replied["output"]["board"]["seq"].as_u64().unwrap();
    let listed = read_back(&answer(&mut node, call("c3", &tid, "board_list_channels", json!({}))).await);
    assert_eq!(listed["project"], launch);
    assert_eq!(listed["channels"][0]["path"], "venue/handoffs");
    let read = read_back(&answer(&mut node, call("c4", &tid, "board_read", json!({ "channel": "venue/handoffs" }))).await);
    assert_eq!(read["shape"], "threads");
    assert_eq!(read["threads"][0]["root"]["body"], "The venue is booked.");
    assert_eq!(read["threads"][0]["replies"], 1);
    let handle = read["threads"][0]["root"]["handle"].as_str().unwrap().to_owned();
    assert!(handle.contains('-') && !handle.contains('\u{b7}'), "{handle}");
    let mine = read_back(&answer(&mut node, call("c5", &tid, "board_read", json!({ "all": true, "by": ["me"] }))).await);
    assert_eq!(mine["posts"].as_array().unwrap().len(), 2);
    assert!(mine["next"][0].as_str().unwrap().starts_with("pill board read --all --after"));
    // Following `next` reads as filtered as the read it follows.
    assert!(mine["next"].as_array().unwrap().iter().all(|n| n.as_str().unwrap().ends_with(" --by me")), "{}", mine["next"]);
    let deposit = read_back(&answer(&mut node, call("c4b", &tid, "board_read", json!({ "thread": root, "text": "deposit paid", "labels": ["kind=a|b"] }))).await);
    assert_eq!(deposit["next"], json!([format!("pill board read {root} --after {} --wait 10m --label 'kind=a|b' --text 'deposit paid'", reply)]), "{deposit}");
    // A bounded read gives the seqs between, an empty interval (no seq
    // between) an empty page, an inverted one a refusal that says why;
    // `wait` is only for what is newer.
    let posts_of = |read: &Value| read["posts"].as_array().map(|posts| posts.iter().map(|p| p["seq"].as_u64().unwrap()).collect::<Vec<_>>()).unwrap_or_default();
    let between = read_back(&answer(&mut node, call("c5a", &tid, "board_read", json!({ "all": true, "after": root - 1, "before": root + 1 }))).await);
    assert_eq!(posts_of(&between), vec![root]);
    let none = read_back(&answer(&mut node, call("c5b", &tid, "board_read", json!({ "all": true, "after": root, "before": root + 1 }))).await);
    assert!(posts_of(&none).is_empty(), "{none}");
    // So are a channel's summaries: a reply at `before` is never the last
    // one shown, with `after` or without.
    for (at, bounds) in [json!({ "after": root - 1, "before": reply }), json!({ "before": reply })].into_iter().enumerate() {
        let mut args = bounds.clone();
        args["channel"] = json!("venue/handoffs");
        let bounded = read_back(&answer(&mut node, call(&format!("c5f{at}"), &tid, "board_read", args)).await);
        assert_eq!(bounded["threads"][0]["root"]["seq"], root, "{bounds}: {bounded}");
        assert!(bounded["threads"][0]["last"].is_null() && !bounded.to_string().contains("Deposit paid."), "{bounds}: {bounded}");
        assert_eq!(bounded["cursor"], root, "{bounds}: {bounded}");
    }
    for (at, (after, before)) in [(root + 1, root), (root, root)].into_iter().enumerate() {
        let inverted = answer(&mut node, call(&format!("c5b{at}"), &tid, "board_read", json!({ "all": true, "after": after, "before": before }))).await;
        assert!(inverted.error.as_deref().is_some_and(|why| why.contains("must be below `before`")), "({after}, {before}): {inverted:?}");
    }
    let no = answer(&mut node, call("c5c", &tid, "board_read", json!({ "all": true, "after": root - 1, "before": root + 1, "wait": 1 }))).await;
    assert!(no.error.as_deref().is_some_and(|why| why.contains("leave out `before`")), "{no:?}");
    let alone = answer(&mut node, call("c5d", &tid, "board_read", json!({ "all": true, "before": root + 1, "wait": 1 }))).await;
    assert!(alone.error.as_deref().is_some_and(|why| why.contains("leave out `before`")), "{alone:?}");
    // `labels` to post is the JSON object its schema says. A list of
    // `key=value` (as `board_read` filters with) is read as that object
    // when every one is a label (`tool_args::labels_listed`, #38276); one
    // that is no label is refused for what it is, and nothing is posted.
    let labelled = read_back(&answer(&mut node, call("c5e", &tid, "board_post", json!({ "channel": "venue/labels", "body": "Labelled.", "labels": { "kind": "bug" } }))).await);
    let labelled = labelled["output"]["board"]["seq"].as_u64().unwrap();
    let as_list = answer(&mut node, call("c5f", &tid, "board_reply", json!({ "thread": labelled, "body": "Listed.", "labels": ["kind"] }))).await;
    assert!(as_list.error.as_deref().is_some_and(|why| why.contains("not a list") && why.contains("has no `=`")), "{as_list:?}");
    let found = read_back(&answer(&mut node, call("c5g", &tid, "board_read", json!({ "thread": labelled }))).await);
    assert_eq!(found["root"]["labels"]["kind"], "bug", "{found}");
    // B104: an untyped harness wrapper sends `labels` as a JSON string. The
    // hub reads it as the object its schema takes, on a post, a reply and
    // a read's list; a `body` that looks like JSON stays words, and a
    // string that is no clean object is still refused for what it is.
    let stringified = read_back(&answer(&mut node, call("c5h", &tid, "board_post", json!({ "channel": "venue/labels", "body": "{\"not\":\"coerced\"}", "labels": "{\"kind\":\"stringified\"}" }))).await);
    let stringified = stringified["output"]["board"]["seq"].as_u64().unwrap();
    read_back(&answer(&mut node, call("c5i", &tid, "board_reply", json!({ "thread": stringified, "body": "Empty.", "labels": "{}" }))).await);
    let found = read_back(&answer(&mut node, call("c5j", &tid, "board_read", json!({ "thread": stringified }))).await);
    assert_eq!(found["root"]["labels"]["kind"], "stringified", "{found}");
    assert_eq!(found["root"]["body"], "{\"not\":\"coerced\"}", "{found}");
    let filtered = read_back(&answer(&mut node, call("c5k", &tid, "board_read", json!({ "all": true, "labels": "[\"kind=stringified\"]" }))).await);
    // The label filter, read from its string, finds that thread alone.
    let filtered = posts_of(&filtered);
    assert!(filtered.contains(&stringified) && !filtered.contains(&labelled), "{filtered:?}");
    let malformed = answer(&mut node, call("c5l", &tid, "board_post", json!({ "channel": "venue/labels", "body": "Bad.", "labels": "{\"kind\":" }))).await;
    assert!(malformed.error.as_deref().is_some_and(|why| why.contains("expected a map")), "{malformed:?}");
    // Hill-Climb Wave 6E: a board `thread` sent as a string of digits is
    // read as its seq, on a reply and a read; a conversation thread's id or
    // a post's id is refused saying which is which; any other string is
    // still refused.
    let quoted = stringified.to_string();
    read_back(&answer(&mut node, call("c5m", &tid, "board_reply", json!({ "thread": quoted, "body": "Quoted seq." }))).await);
    let found = read_back(&answer(&mut node, call("c5n", &tid, "board_read", json!({ "thread": quoted }))).await);
    assert_eq!(found["root"]["seq"], json!(stringified), "{found}");
    assert!(found.to_string().contains("Quoted seq."), "the reply landed in that thread: {found}");
    for (at, tool) in ["board_read", "board_reply"].into_iter().enumerate() {
        let with = |thread: Value| match tool {
            "board_reply" => json!({ "thread": thread, "body": "Wrong seq." }),
            _ => json!({ "thread": thread }),
        };
        let conversation = answer(&mut node, call(&format!("c5o{at}"), &tid, tool, with(json!(tid)))).await;
        let why = conversation.error.clone().unwrap_or_default();
        assert!(why.contains("board post number") && why.contains("not a conversation thread id"), "{tool}: {conversation:?}");
        let post_id = answer(&mut node, call(&format!("c5q{at}"), &tid, tool, with(json!("bpo_01M9SB85D2PMCJ5SQ1XVXPF0TF")))).await;
        let why = post_id.error.clone().unwrap_or_default();
        assert!(why.contains("board post number") && why.contains("not a board post id"), "{tool}: {post_id:?}");
        for (n, bad) in ["-1", "1.0", "999999999999999999999999"].into_iter().enumerate() {
            let refused = answer(&mut node, call(&format!("c5p{at}{n}"), &tid, tool, with(json!(bad)))).await;
            assert!(refused.error.as_deref().is_some_and(|why| why.contains(bad)), "{tool} {bad}: {refused:?}");
        }
    }

    // A task the member seeds, claimed through the tool and completed
    // without the token: the hub holds it for the thread.
    let seeded = client.done("board.task_create", json!({ "project": launch, "channel": "venue/handoffs", "text": "Send the guest list" }));
    let task = seeded["output"]["board"]["seq"].as_u64().unwrap();
    let claimed = read_back(&answer(&mut node, call("c6", &tid, "board_task_claim", json!({ "ready": "venue/" }))).await);
    assert_eq!(claimed["output"]["board"]["claim"]["seq"], task);
    let leases = read_back(&answer(&mut node, call("c7", &tid, "board_leases", json!({ "mine": true }))).await);
    assert_eq!(leases["leases"][0]["seq"], task);
    read_back(&answer(&mut node, call("c8", &tid, "board_task_complete", json!({ "seq": task, "text": "Sent." }))).await);
    let done = read_back(&answer(&mut node, call("c9", &tid, "board_tasks", json!({ "state": "completed" }))).await);
    assert_eq!(done["tasks"][0]["seq"], task);
    // Nothing ready: the claim waits in line, then says so.
    let waited = answer(&mut node, call("c10", &tid, "board_task_claim", json!({ "ready": "venue/", "wait": 1 }))).await;
    assert!(waited.error.as_deref().is_some_and(|why| why.contains("nothing_ready")), "{waited:?}");

    // Another project's board is not its own, to read or to write.
    for (n, (tool, args)) in [
        ("board_read", json!({ "project": taxes, "channel": "receipts" })),
        ("board_list_channels", json!({ "project": taxes })),
        ("board_post", json!({ "project": taxes, "channel": "receipts", "body": "Hello." })),
    ]
    .into_iter()
    .enumerate()
    {
        let no = answer(&mut node, call(&format!("n{n}"), &tid, tool, args)).await;
        assert!(no.error.as_deref().is_some_and(|why| why.contains("own project's board")), "{tool}: {no:?}");
    }

    // Past 20 calls at once, it is paced.
    let mut paced = 0;
    for n in 0..30 {
        let result = answer(&mut node, call(&format!("r{n}"), &tid, "board_post", json!({ "channel": "venue/chatter", "body": format!("m{n}") }))).await;
        if result.error.as_deref().is_some_and(|why| why.contains("rate_limited") && why.contains("retry_after")) {
            paced += 1;
        }
    }
    assert!(paced > 0, "30 posts at once were all let through");

    // The member reads any board on the socket, as `pill-hub read` does,
    // and never posts.
    let read = client.get("read", json!({ "name": "board.read", "args": { "project": launch, "channel": "venue/handoffs", "limit": 1 } }));
    assert_eq!(read["threads"].as_array().unwrap().len(), 1, "{read}");
    let listed = client.get("read", json!({ "name": "board.list_channels", "args": { "project": taxes } }));
    assert_eq!(listed["channels"][0]["path"], "receipts");
    for (name, args) in [
        ("board.post", json!({ "project": launch, "channel": "venue/handoffs", "body": "From the member" })),
        ("board.reply", json!({ "project": launch, "thread": root, "body": "From the member" })),
        ("board.react", json!({ "project": launch, "seq": root, "name": "+1" })),
    ] {
        let no = client.cmd(name, args).expect_err(name);
        assert!(no.to_string().contains("agents only"), "{name}: {no}");
    }
    let reads = client.get("reads", json!({}));
    // The socket answers exactly the reads `pill_proto` lists, in its order;
    // `pill_proto` pins that list name by name, so no hand count here drifts.
    let names: Vec<&str> = reads.as_array().unwrap().iter().map(|read| read["name"].as_str().unwrap()).collect();
    assert_eq!(names, pill_proto::read_names());
    for name in ["board.list_channels", "board.read", "board.tasks", "wiki.read", "hub.reset_plan", "places.list", "accounts.list"].iter().chain(pill_proto::reads::PARITY_READS) {
        assert!(names.contains(name), "{name}");
    }
    // Beside the board's and the wiki's, the reads of accounts, the reset plan, places, where runs start, sandboxes, the move preflight, the registry, the Assistant, Memory's answers, providers and dictation: the hub never runs a thread.
    let plan = client.get("read", json!({ "name": "hub.reset_plan", "args": {} }));
    assert_eq!((plan["banked"].clone(), plan["verdict"]["kind"].clone()), (json!(0), json!("none")), "{plan}");
    let places = client.get("read", json!({ "name": "places.list", "args": {} }));
    assert!(places["places"].is_array(), "{places}");
    let accounts = client.get("read", json!({ "name": "accounts.list", "args": {} }));
    assert!(accounts["routing"].is_object() && accounts["harness_auth"]["claude-code"]["mode"] == "not_set_up", "{accounts}");
    let answer_ = client.ask(json!({ "do": "read", "name": "board.list_channels", "args": {} }));
    assert_eq!(answer_["ok"], false, "the member names the project: {answer_}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_reads_a_board_on_demand_and_holds_none_of_it() {
    let scratch = Scratch::new("board-feed");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let needs = hub.needs();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let project = ProjectId::parse(&client.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    client.done("board.create_channel", json!({ "project": project, "path": "notes" }));
    for n in 0..5 {
        client.done("board.task_create", json!({ "project": project, "channel": "notes", "text": format!("note {n}") }));
    }

    let got = needs.rows.ask(owner.clone(), 3, Wanted::BoardChannels { project: project.clone() }).await.unwrap();
    let FeedFrame::Got(got) = got else { panic!("not rows: {got:?}") };
    assert_eq!(got.req, 3);
    assert_eq!(got.rows.len(), 1);

    let wanted = Wanted::BoardRead { name: "board.read".into(), args: json!({ "project": project, "all": true, "limit": 2 }) };
    let FeedFrame::BoardGot(read) = needs.rows.ask(owner.clone(), 4, wanted).await.unwrap() else { panic!("not a board read") };
    assert_eq!(read.req, 4);
    let bodies: Vec<&str> = read.result["posts"].as_array().unwrap().iter().map(|p| p["body"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["note 3", "note 4"]);
    assert_eq!(read.result["more"], true);
    let first = read.result["posts"][0]["seq"].as_u64().unwrap();
    let older = Wanted::BoardRead { name: "board.read".into(), args: json!({ "project": project, "all": true, "before": first, "limit": 10 }) };
    let FeedFrame::BoardGot(older) = needs.rows.ask(owner.clone(), 5, older).await.unwrap() else { panic!("not a board read") };
    assert_eq!(older.result["posts"].as_array().unwrap().len(), 3);
    assert_eq!(older.result["more"], false);
    let tasks = Wanted::BoardRead { name: "board.tasks".into(), args: json!({ "project": project, "state": "ready" }) };
    let FeedFrame::BoardGot(tasks) = needs.rows.ask(owner.clone(), 6, tasks).await.unwrap() else { panic!("not a board read") };
    assert_eq!(tasks.result["tasks"].as_array().unwrap().len(), 5);
    let not_board = Wanted::BoardRead { name: "accounts.list".into(), args: json!({}) };
    assert!(needs.rows.ask(owner.clone(), 7, not_board).await.is_err(), "only the board's reads");

    // The providers a client offers to add: public fields only.
    let FeedFrame::Providers(listed) = needs.rows.ask(owner.clone(), 8, Wanted::Providers).await.unwrap() else { panic!("not the providers") };
    let ids: Vec<&str> = listed.providers.iter().map(|p| p.id.as_str()).collect();
    for id in ["claude", "codex", "google-antigravity"] {
        assert!(ids.contains(&id), "{id}: {ids:?}");
    }
    assert!(!ids.contains(&"google-gemini-cli"), "Gemini CLI is retired: {ids:?}");
    let text = serde_json::to_string(&listed.providers).unwrap();
    assert!(!text.contains("client_secret") && !text.contains("GOCSPX"), "no client secret is shown");

    // In no collection a client holds.
    let whole = needs.rows.whole(pill_proto::SyncCollection::ALL.to_vec()).await.unwrap();
    assert!(whole.rows.iter().all(|row| !matches!(row.kind(), pill_proto::RowKind::BoardChannel | pill_proto::RowKind::BoardPost)));
    // What changed on the board since a revision: told only to those who watch it.
    let changed = needs.rows.board_changed(project.clone(), pill_proto::Revision::ZERO, 257).await.unwrap();
    assert_eq!(changed.msgs.len(), 5);
    assert!(!changed.more);
    assert!(needs.rows.board_changed(project.clone(), changed.rev, 257).await.unwrap().msgs.is_empty(), "nothing since");
    let resumed = needs.rows.board_after(project, 3, 257).await.unwrap();
    assert_eq!(resumed.msgs.iter().map(|m| m.seq).collect::<Vec<_>>(), [4, 5]);
}

/// The hub keeps a thread's claim token for as long as its lease runs,
/// renewals included: a renewal gives back no token, only the lease's new
/// end, and the token is still filled in past the first lease's end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_renewed_claim_keeps_its_token_past_the_first_leases_end() {
    const MINUTE: i64 = 60_000;
    let scratch = Scratch::new("board-renew");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let start = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(start));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let (project, _) = client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    client.done("board.create_channel", json!({ "project": project, "path": "notes" }));
    let thread = client.created("thread.create", json!({ "title": "Worker", "project": project, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Take the next note" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    let turn: StartTurn = node
        .until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;

    let seeded = client.done("board.task_create", json!({ "project": project, "channel": "notes", "text": "Write the note" }));
    let task = seeded["output"]["board"]["seq"].as_u64().unwrap();
    // A 15 minute lease.
    let claimed = read_back(&answer(&mut node, call("k1", &tid, "board_task_claim", json!({ "ready": "notes", "lease": 900 }))).await);
    assert_eq!(claimed["output"]["board"]["claim"]["seq"], task);
    let first_end = claimed["output"]["board"]["claim"]["until"].as_i64().unwrap();
    assert_eq!(first_end, start + 15 * MINUTE);

    // At 10 minutes, renewed by seq alone: the lease now ends at 25.
    clock.set(start + 10 * MINUTE);
    let renewed = read_back(&answer(&mut node, call("k2", &tid, "board_task_renew", json!({ "seq": task, "lease": 900 }))).await);
    assert_eq!(renewed["output"]["board"]["until"], json!(start + 25 * MINUTE), "{renewed}");
    assert!(renewed["output"]["board"].get("claim").is_none(), "a renewal gives no token again: {renewed}");

    // Past the first lease's end: the hub still fills the token in, for an
    // empty one too, and the renewal holds.
    clock.set(first_end + MINUTE);
    let again = answer(&mut node, call("k3", &tid, "board_task_renew", json!({ "seq": task, "lease": 900, "claim": "" }))).await;
    let again = read_back(&again);
    assert_eq!(again["output"]["board"]["until"], json!(first_end + MINUTE + 15 * MINUTE), "{again}");

    // And it settles by seq alone, well past the first lease.
    clock.set(start + 20 * MINUTE);
    read_back(&answer(&mut node, call("k4", &tid, "board_task_complete", json!({ "seq": task, "text": "Written." }))).await);
    let done = read_back(&answer(&mut node, call("k5", &tid, "board_tasks", json!({ "state": "completed" }))).await);
    assert_eq!(done["tasks"][0]["seq"], task, "{done}");
}

/// `board.stats` with no channel named counts only the channels the
/// caller may read: an outside caller granted `ci/` sees none of the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn board_stats_count_only_the_channels_a_caller_may_read() {
    let scratch = Scratch::new("board-stats");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let project = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    member.done("board.create_channel", json!({ "project": project, "path": "deploy/prod" }));
    for n in 0..5 {
        member.done("board.task_create", json!({ "project": project, "channel": "deploy/prod", "text": format!("secret step {n}") }));
    }
    member.done("board.grant_set", json!({ "project": project, "principal": { "kind": "outside", "name": "ci" }, "pattern": "ci/", "perms": ["read", "post"] }));
    let mut ci = Client::connect(&hub.config.socket, json!({ "kind": "outside", "name": "ci", "key": hub.keys.local_key() }));
    for n in 0..2 {
        ci.done("board.post", json!({ "project": project, "channel": "ci/runs", "body": format!("build {n} green") }));
    }

    let all = member.get("read", json!({ "name": "board.stats", "args": { "project": project } }));
    assert_eq!((all["messages"].clone(), all["open_tasks"].clone()), (json!(7), json!(5)), "{all}");
    let seen = ci.get("read", json!({ "name": "board.stats", "args": { "project": project } }));
    assert_eq!((seen["messages"].clone(), seen["open_tasks"].clone(), seen["live_leases"].clone()), (json!(2), json!(0), json!(0)), "{seen}");
    // Within `ci/`, the same.
    let within = ci.get("read", json!({ "name": "board.stats", "args": { "project": project, "channel": "ci/" } }));
    assert_eq!((within["messages"].clone(), within["open_tasks"].clone()), (json!(2), json!(0)), "{within}");
    // A channel it may not read is refused by name.
    let no = ci.ask(json!({ "do": "read", "name": "board.stats", "args": { "project": project, "channel": "deploy/prod" } }));
    assert_eq!(no["ok"], false, "{no}");
}

/// B125: `board.search` reads `channel` as `in` and `text` as `query`, so
/// a search scoped the way every other board tool names a channel stays
/// in that channel, never silently widened to the whole project.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_board_search_scoped_by_channel_and_text_stays_in_that_channel() {
    let scratch = Scratch::new("board-search-aliases");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let project = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    for (channel, body) in [("waves/active", "the heron landed"), ("dev/hub", "a heron on the roof")] {
        member.done("board.create_channel", json!({ "project": project, "path": channel }));
        member.done("board.task_create", json!({ "project": project, "channel": channel, "text": body }));
    }
    let mut found = |args: Value| -> Vec<(String, String)> {
        let got = member.get("read", json!({ "name": "board.search", "args": args }));
        got["posts"].as_array().unwrap_or_else(|| panic!("no posts: {got}")).iter().map(|p| (p["path"].as_str().unwrap().to_owned(), p["body"].as_str().unwrap().to_owned())).collect()
    };
    let canonical = found(json!({ "project": project, "in": "waves/active", "query": "heron" }));
    assert_eq!(canonical, [("waves/active".to_owned(), "the heron landed".to_owned())]);
    let aliased = found(json!({ "project": project, "channel": "waves/active", "text": "heron" }));
    assert_eq!(aliased, canonical, "`channel` scopes the search as `in` does");
    // Unscoped, both: the scope above was the channel's, not the word's.
    assert_eq!(found(json!({ "project": project, "text": "heron" })).len(), 2);
}

/// A channel named by the id `board.list_channels` gives (B102) is read as
/// that channel, by its path: grants are checked on the path, a channel
/// the caller may not read is refused naming only the id it typed, and an
/// unknown id or another project's is refused alike, never "has no
/// messages yet".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_board_read_by_a_channel_id_reads_that_channel_and_leaks_nothing() {
    let scratch = Scratch::new("board-channel-id");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let project = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let taxes = ProjectId::parse(&member.created("project.create", json!({ "name": "Taxes" }))).unwrap();
    member.done("board.create_channel", json!({ "project": project, "path": "deploy/prod" }));
    member.done("board.task_create", json!({ "project": project, "channel": "deploy/prod", "text": "secret step" }));
    member.done("board.create_channel", json!({ "project": taxes, "path": "receipts" }));
    member.done("board.grant_set", json!({ "project": project, "principal": { "kind": "outside", "name": "ci" }, "pattern": "ci/", "perms": ["read", "post"] }));
    let mut ci = Client::connect(&hub.config.socket, json!({ "kind": "outside", "name": "ci", "key": hub.keys.local_key() }));
    ci.done("board.post", json!({ "project": project, "channel": "ci/runs", "body": "build green" }));

    let id_of = |member: &mut Client, project: &ProjectId, path: &str| -> String {
        let listed = member.get("read", json!({ "name": "board.list_channels", "args": { "project": project } }));
        let channels = listed["channels"].as_array().expect("channels").clone();
        let found = channels.iter().find(|c| c["path"] == path).unwrap_or_else(|| panic!("{path} is not listed: {listed}"));
        found["id"].as_str().expect("a channel's id").to_owned()
    };
    let prod = id_of(&mut member, &project, "deploy/prod");
    let runs = id_of(&mut member, &project, "ci/runs");
    let receipts = id_of(&mut member, &taxes, "receipts");
    assert!(prod.starts_with("bch_") && runs.starts_with("bch_") && receipts.starts_with("bch_"));

    // The member reads a channel by its id, as listed or lowercased.
    for typed in [prod.clone(), prod.to_lowercase()] {
        let read = member.get("read", json!({ "name": "board.read", "args": { "project": project, "channel": typed } }));
        assert_eq!(read["shape"], "threads", "{read}");
        assert_eq!(read["channel"]["path"], "deploy/prod", "{read}");
        assert_eq!(read["threads"][0]["root"]["body"], "secret step", "{read}");
        let next = read["next"].to_string();
        assert!(next.contains("deploy/prod") && !next.contains("bch_"), "{next}");
    }
    let tasks = member.get("read", json!({ "name": "board.tasks", "args": { "project": project, "channel": prod } }));
    assert!(tasks.to_string().contains("secret step"), "{tasks}");

    // An outside caller reads its own channel by id. One it may not read is
    // refused, on reads and writes alike, in the very words an unknown id
    // or another project's gets: it learns neither that it exists nor where.
    let read = ci.get("read", json!({ "name": "board.read", "args": { "project": project, "channel": runs } }));
    assert_eq!(read["threads"][0]["root"]["body"], "build green", "{read}");
    let unknown = "bch_01M9E0V8ENPTD79SJ39H3W040F";
    let modulo = |text: String, id: &str| text.replace(id, "<id>").replace(&id.to_lowercase(), "<id>");
    for name in ["board.read", "board.tasks", "board.stats"] {
        let mut said = Vec::new();
        for id in [prod.as_str(), receipts.as_str(), unknown] {
            let no = ci.try_get("read", json!({ "name": name, "args": { "project": project, "channel": id } })).expect_err("refused").to_string();
            assert!(no.contains("no channel with the id") && !no.contains("not granted"), "{name}: {no}");
            assert!(!no.contains("deploy") && !no.contains("secret") && !no.contains("receipts"), "{name}: {no}");
            said.push(modulo(no, id));
        }
        assert!(said.iter().all(|s| *s == said[0]), "{name}: {said:?}");
    }
    let mut said = Vec::new();
    for id in [prod.as_str(), receipts.as_str(), unknown] {
        let no = ci.cmd("board.post", json!({ "project": project, "channel": id, "body": "build red" })).expect_err("refused").to_string();
        assert!(no.contains("no channel with the id") && !no.contains("deploy") && !no.contains("not granted"), "{no}");
        said.push(modulo(no, id));
    }
    assert!(said.iter().all(|s| *s == said[0]), "{said:?}");

    // Another project's id and an unknown one are refused alike.
    let mut said = Vec::new();
    for id in [receipts.as_str(), unknown] {
        let no = member.try_get("read", json!({ "name": "board.read", "args": { "project": project, "channel": id } })).expect_err("refused").to_string();
        assert!(no.contains("no channel with the id") && no.contains("board_list_channels"), "{no}");
        assert!(!no.contains("has no messages yet") && !no.contains("receipts") && !no.contains("Taxes"), "{no}");
        said.push(no.replace(&id.to_lowercase(), "<id>").replace(id, "<id>"));
        let searched = member.try_get("read", json!({ "name": "board.search", "args": { "project": project, "query": "step", "in": id } })).expect_err("refused").to_string();
        assert!(searched.contains("no channel with the id"), "{searched}");
    }
    assert_eq!(said[0], said[1]);
    // Paths read as ever.
    let read = member.get("read", json!({ "name": "board.read", "args": { "project": project, "channel": "deploy/prod" } }));
    assert_eq!(read["channel"]["path"], "deploy/prod");
    let empty = member.try_get("read", json!({ "name": "board.read", "args": { "project": project, "channel": "dev/nothing" } })).expect_err("refused").to_string();
    assert!(empty.contains("#dev/nothing has no messages yet"), "{empty}");
}

/// A hub on a manual clock with one paired node, a project with a `notes`
/// channel, and the member's client: started again on the same folder by
/// [`Restartable::restart`].
struct Restartable {
    _scratch: Scratch,
    data: std::path::PathBuf,
    clock: Arc<ManualClock>,
    hub: Option<Hub>,
    owner: String,
    node_id: NodeId,
    client: Client,
    project: String,
}

const NODE_KEY: &str = "the-key-this-node-was-given";
const MINUTE: i64 = 60_000;

impl Restartable {
    async fn start(name: &str, start: i64) -> (Restartable, StandIn) {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(start));
        let config = Self::config(&data);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let node_id: NodeId = IdGen::new().id(1);
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
        client.harness("a-harness");
        let (project, _) = client.project_with("Spring launch", json!({ "harness": "a-harness" }));
        client.done("board.create_channel", json!({ "project": project, "path": "notes" }));
        let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
        (Restartable { _scratch: scratch, data, clock, hub: Some(hub), owner, node_id, client, project: project.to_string() }, node)
    }

    fn config(data: &std::path::Path) -> Config {
        let mut config = Config::at(data);
        config.tick_ms = 50;
        config
    }

    fn hub(&self) -> &Hub {
        self.hub.as_ref().expect("the hub runs")
    }

    /// A thread of the project, started on the node and ready to call tools.
    async fn worker(&mut self, node: &mut StandIn, title: &str) -> ThreadId {
        let thread = self.client.created("thread.create", json!({ "title": title, "project": self.project, "harness": "a-harness" }));
        let tid = thread_id(&thread);
        self.client.done("thread.send", json!({ "thread": thread, "text": "Take the next note" }));
        let turn: StartTurn = node
            .until("a turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == tid => Some(turn.clone()),
                _ => None,
            })
            .await;
        node.applied(&turn.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
        node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
        tid
    }

    fn seed(&mut self, text: &str) -> u64 {
        let seeded = self.client.done("board.task_create", json!({ "project": self.project, "channel": "notes", "text": text }));
        seeded["output"]["board"]["seq"].as_u64().unwrap()
    }

    /// Whether `keys.db` keeps any held claim: never among its secrets.
    fn claims_kept(&self) -> bool {
        let keys = &self.hub().keys;
        assert!(keys.secret_names().is_empty(), "held claims are never a secret: {:?}", keys.secret_names());
        keys.board_claims_kept()
    }

    /// Stops the hub, moves the clock on by `gap` while it is down, and
    /// starts a new one on the same folder: its node says hello again.
    async fn restart(&mut self, gap: i64) -> StandIn {
        self.hub.take().expect("the hub runs").stop().await;
        self.clock.set(self.clock.now() + gap);
        let hub = Hub::start(Self::config(&self.data), self.clock.clone()).await.unwrap();
        self.client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": self.owner, "key": hub.keys.local_key() }));
        let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), self.node_id.as_str(), NODE_KEY).await;
        self.hub = Some(hub);
        node
    }
}

fn refused_with(result: &ToolResult, reason: &str) {
    assert!(result.error.as_deref().is_some_and(|why| why.contains(reason)), "expected {reason}: {result:?}");
}

/// A claim made before the hub restarts is renewed and completed by seq
/// alone after it: the token is read back from `keys.db`. Another thread
/// is never given it, before the restart or after, and the claim is let go
/// of `keys.db` once the task is settled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_claim_is_still_filled_in_after_the_hub_restarts_for_its_own_thread_only() {
    let start = 1_900_000_000_000;
    let (mut h, mut node) = Restartable::start("board-restart", start).await;
    let a = h.worker(&mut node, "Worker A").await;
    let b = h.worker(&mut node, "Worker B").await;
    let task = h.seed("Write the note");
    let claimed = read_back(&answer(&mut node, call("r1", &a, "board_task_claim", json!({ "ready": "notes", "lease": 900 }))).await);
    assert_eq!(claimed["output"]["board"]["claim"]["seq"], task);
    let token = claimed["output"]["board"]["claim"]["token"].as_str().unwrap().to_owned();
    assert!(h.claims_kept(), "the claim is kept in keys.db");
    // Before the restart: B is given none of it.
    refused_with(&answer(&mut node, call("r2", &b, "board_task_renew", json!({ "seq": task, "lease": 900 }))).await, "claim_not_held");

    let mut node = h.restart(5 * MINUTE).await;
    // After it, B still is not: by seq alone, nor naming A's token.
    refused_with(&answer(&mut node, call("r3", &b, "board_task_complete", json!({ "seq": task, "text": "Mine." }))).await, "claim_not_held");
    let stolen = answer(&mut node, call("r4", &b, "board_task_complete", json!({ "seq": task, "text": "Mine.", "claim": token, "epoch": claimed["output"]["board"]["claim"]["epoch"] }))).await;
    assert!(stolen.error.is_some(), "another thread's token settles nothing: {stolen:?}");
    // A renews by seq alone: the hub filled the token in.
    let renewed = read_back(&answer(&mut node, call("r5", &a, "board_task_renew", json!({ "seq": task, "lease": 900 }))).await);
    assert_eq!(renewed["output"]["board"]["until"], json!(start + 5 * MINUTE + 15 * MINUTE), "{renewed}");

    // And a second restart, past the first lease's end: the renewal was kept.
    let mut node = h.restart(11 * MINUTE).await;
    read_back(&answer(&mut node, call("r6", &a, "board_task_complete", json!({ "seq": task, "text": "Written." }))).await);
    let done = read_back(&answer(&mut node, call("r7", &a, "board_tasks", json!({ "state": "completed" }))).await);
    assert_eq!(done["tasks"][0]["seq"], task, "{done}");
    assert!(!h.claims_kept(), "settled: nothing is kept in keys.db");
    h.hub.take().unwrap().stop().await;
}

/// MCP Surface Phase 3: `board_task_move` moves a held task on by `seq`,
/// `to` and `note` alone: the hub fills in the holder's claim (after a
/// restart too) and lets it go once moved, whichever way; another thread
/// is never given it; a member's session never sends it; the Hive's
/// `ready` unblocks a held task.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_task_is_moved_on_by_seq_to_and_note_alone() {
    let start = 1_900_000_000_000;
    let (mut h, mut node) = Restartable::start("board-move", start).await;
    let a = h.worker(&mut node, "Worker A").await;
    let b = h.worker(&mut node, "Worker B").await;
    let state_of = |tasks: &Value, seq: u64| tasks["tasks"].as_array().unwrap().iter().any(|t| t["seq"] == seq);

    // Given back: ready for the next claim, and let go of `keys.db`.
    let task = h.seed("Write the note");
    read_back(&answer(&mut node, call("m1", &a, "board_task_claim", json!({ "seq": task, "lease": 900 }))).await);
    refused_with(&answer(&mut node, call("m2", &b, "board_task_move", json!({ "seq": task, "to": "completed", "note": "Mine." }))).await, "claim_not_held");
    read_back(&answer(&mut node, call("m3", &a, "board_task_move", json!({ "seq": task, "to": "ready" }))).await);
    assert!(state_of(&read_back(&answer(&mut node, call("m4", &a, "board_tasks", json!({ "state": "ready" }))).await), task));
    assert!(!h.claims_kept(), "given back: nothing is kept");

    // Held for a member's answer, by B, across a restart: filled in from
    // `keys.db`, and the claim ends at once.
    read_back(&answer(&mut node, call("m5", &b, "board_task_claim", json!({ "seq": task, "lease": 900 }))).await);
    assert!(h.claims_kept());
    let mut node = h.restart(5 * MINUTE).await;
    refused_with(&answer(&mut node, call("m6", &a, "board_task_move", json!({ "seq": task, "to": "needs_input", "note": "Which venue?" }))).await, "claim_not_held");
    read_back(&answer(&mut node, call("m7", &b, "board_task_move", json!({ "seq": task, "to": "needs_input", "note": "Which venue?" }))).await);
    assert!(state_of(&read_back(&answer(&mut node, call("m8", &b, "board_tasks", json!({ "state": "blocked" }))).await), task));
    assert!(!h.claims_kept(), "held for a member: nothing is kept");
    // A member's session never sends it: it settles with its own commands.
    let refused = h.client.cmd("board.task_move", json!({ "project": h.project, "seq": task, "to": "ready" })).expect_err("a member never moves a task");
    assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
    assert_eq!(refused["rejected"]["reason"], "members seed and settle tasks; agents hold the leases", "{refused}");
    // These threads are the project's Hive (a member's thread names no
    // role): moved to `ready`, a held task is unblocked. (A worker is
    // refused: `record/tests/board.rs`.)
    read_back(&answer(&mut node, call("m9", &b, "board_task_move", json!({ "seq": task, "to": "ready" }))).await);
    assert!(state_of(&read_back(&answer(&mut node, call("m10", &b, "board_tasks", json!({ "state": "ready" }))).await), task));

    // Completed with what came of it, by seq alone.
    read_back(&answer(&mut node, call("m11", &a, "board_task_claim", json!({ "seq": task, "lease": 900 }))).await);
    refused_with(&answer(&mut node, call("m12", &a, "board_task_move", json!({ "seq": task, "to": "failed" }))).await, "say why");
    read_back(&answer(&mut node, call("m13", &a, "board_task_move", json!({ "seq": task, "to": "completed", "note": "Written." }))).await);
    let done = read_back(&answer(&mut node, call("m14", &a, "board_tasks", json!({ "state": "completed" }))).await);
    assert!(state_of(&done, task), "{done}");
    assert!(!h.claims_kept(), "completed: nothing is kept");
    h.hub.take().unwrap().stop().await;
}

/// B93: a claim asking to wait, sent again under the same call id after
/// the hub restarts with the `wait` it has left (as a node does), is the
/// same command: the record answers with the claim it made the first time,
/// never `id_reused`, and claims nothing twice. The hub's `wait` never
/// reaches the record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_claim_sent_again_with_less_wait_after_a_restart_is_the_same_claim() {
    let start = 1_900_000_000_000;
    let (mut h, mut node) = Restartable::start("board-restart-wait", start).await;
    let a = h.worker(&mut node, "Worker A").await;
    let task = h.seed("Write the note");
    let first = read_back(&answer(&mut node, call("w1", &a, "board_task_claim", json!({ "ready": "notes", "lease": 900, "wait": 600 }))).await);
    let claim = first["output"]["board"]["claim"].clone();
    assert_eq!(claim["seq"], task, "{first}");

    let mut node = h.restart(10_000).await;
    // Refused as `id_reused` before B93: `read_back` says so.
    let again = read_back(&answer(&mut node, call("w1", &a, "board_task_claim", json!({ "ready": "notes", "lease": 900, "wait": 590 }))).await);
    assert_eq!(again["output"]["board"]["claim"]["seq"], claim["seq"], "{again}");
    assert_eq!(again["output"]["board"]["claim"]["epoch"], claim["epoch"], "the first claim, not a second: {again}");
    // Still held by A, once: renewed by seq alone.
    read_back(&answer(&mut node, call("w2", &a, "board_task_renew", json!({ "seq": task, "lease": 900 }))).await);
    h.hub.take().unwrap().stop().await;
}

/// What no longer holds is not read back: a released claim is let go at
/// once, one whose lease passed while the hub was down is not filled in,
/// and one the member cancelled meanwhile (the record says no thread holds
/// it) is let go on the first call after the start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn released_lapsed_and_cancelled_claims_are_not_filled_in_after_a_restart() {
    let start = 1_900_000_000_000;
    let (mut h, mut node) = Restartable::start("board-restart-stale", start).await;
    let a = h.worker(&mut node, "Worker A").await;
    let (released, lapsing) = (h.seed("Released"), h.seed("Lapses"));
    read_back(&answer(&mut node, call("s1", &a, "board_task_claim", json!({ "seq": released, "lease": 900 }))).await);
    read_back(&answer(&mut node, call("s2", &a, "board_task_claim", json!({ "seq": lapsing, "lease": 60 }))).await);
    read_back(&answer(&mut node, call("s3", &a, "board_task_release", json!({ "seq": released }))).await);

    // Down for two minutes: the one-minute lease passed meanwhile.
    let mut node = h.restart(2 * MINUTE).await;
    refused_with(&answer(&mut node, call("s4", &a, "board_task_renew", json!({ "seq": lapsing, "lease": 900 }))).await, "claim_not_held");
    refused_with(&answer(&mut node, call("s5", &a, "board_task_renew", json!({ "seq": released, "lease": 900 }))).await, "claim_not_held");
    assert!(!h.claims_kept(), "nothing held: nothing kept");

    // Claimed, then cancelled by the member: the record ends the claim but
    // the thread's hub never settled it, so it is still kept until the
    // restart's check against the record lets it go.
    let cancelled = h.seed("Cancelled");
    read_back(&answer(&mut node, call("s6", &a, "board_task_claim", json!({ "seq": cancelled, "lease": 900 }))).await);
    h.client.done("board.task_cancel", json!({ "project": h.project, "seq": cancelled }));
    assert!(h.claims_kept(), "kept until checked");
    let mut node = h.restart(MINUTE).await;
    assert!(h.claims_kept(), "read back only on a thread's first board call");
    read_back(&answer(&mut node, call("s7", &a, "board_post", json!({ "channel": "notes", "body": "Back." }))).await);
    assert!(!h.claims_kept(), "the record no longer shows it held: let go");
    h.hub.take().unwrap().stop().await;
}

/// A thread that names its token (`claim` or `token`) but no epoch renews
/// and settles: the hub fills in the epoch of the claim it holds, before a
/// restart and after. Another token without an epoch is given none, and
/// the held claim is left as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_named_token_without_its_epoch_is_given_the_held_epoch_only() {
    let start = 1_900_000_000_000;
    let (mut h, mut node) = Restartable::start("board-epoch", start).await;
    let a = h.worker(&mut node, "Worker A").await;
    let (first, second) = (h.seed("First"), h.seed("Second"));
    let claimed = read_back(&answer(&mut node, call("e1", &a, "board_task_claim", json!({ "seq": first, "lease": 900 }))).await);
    let token = claimed["output"]["board"]["claim"]["token"].as_str().unwrap().to_owned();
    read_back(&answer(&mut node, call("e2", &a, "board_task_renew", json!({ "seq": first, "lease": 900, "claim": token }))).await);
    read_back(&answer(&mut node, call("e3", &a, "board_task_renew", json!({ "seq": first, "lease": 900, "token": token }))).await);
    // Another token: no epoch is paired with it, and the claim still holds.
    refused_with(&answer(&mut node, call("e4", &a, "board_task_renew", json!({ "seq": first, "lease": 900, "claim": "not-the-token" }))).await, "claim_not_held");
    refused_with(&answer(&mut node, call("e5", &a, "board_task_complete", json!({ "seq": first, "text": "Done.", "token": "not-the-token" }))).await, "claim_not_held");
    read_back(&answer(&mut node, call("e6", &a, "board_task_renew", json!({ "seq": first, "lease": 900 }))).await);
    read_back(&answer(&mut node, call("e7", &a, "board_task_complete", json!({ "seq": first, "text": "Done.", "claim": token }))).await);

    // After a restart, by `token` alone.
    let claimed = read_back(&answer(&mut node, call("e8", &a, "board_task_claim", json!({ "seq": second, "lease": 900 }))).await);
    let token = claimed["output"]["board"]["claim"]["token"].as_str().unwrap().to_owned();
    let mut node = h.restart(MINUTE).await;
    read_back(&answer(&mut node, call("e9", &a, "board_task_renew", json!({ "seq": second, "lease": 900, "token": token }))).await);
    read_back(&answer(&mut node, call("e10", &a, "board_task_complete", json!({ "seq": second, "text": "Done.", "token": token }))).await);
    let done = read_back(&answer(&mut node, call("e11", &a, "board_tasks", json!({ "state": "completed" }))).await);
    assert_eq!(done["tasks"].as_array().unwrap().len(), 2, "{done}");
    assert!(!h.claims_kept());
    h.hub.take().unwrap().stop().await;
}

/// A task released and claimed again is held at a newer epoch: settling
/// with the old token and epoch is refused `claim_lost`, and the newer
/// claim is still held and filled in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_tokens_claim_lost_leaves_the_newer_claim_held() {
    let start = 1_900_000_000_000;
    let (mut h, mut node) = Restartable::start("board-lost", start).await;
    let a = h.worker(&mut node, "Worker A").await;
    let task = h.seed("Again");
    let old = read_back(&answer(&mut node, call("l1", &a, "board_task_claim", json!({ "seq": task, "lease": 900 }))).await);
    read_back(&answer(&mut node, call("l2", &a, "board_task_release", json!({ "seq": task }))).await);
    let new = read_back(&answer(&mut node, call("l3", &a, "board_task_claim", json!({ "seq": task, "lease": 900 }))).await);
    assert!(new["output"]["board"]["claim"]["epoch"].as_u64() > old["output"]["board"]["claim"]["epoch"].as_u64(), "{new}");
    let stale = json!({ "seq": task, "text": "Old.", "claim": old["output"]["board"]["claim"]["token"], "epoch": old["output"]["board"]["claim"]["epoch"] });
    refused_with(&answer(&mut node, call("l4", &a, "board_task_complete", stale)).await, "claim_lost");
    assert!(h.claims_kept(), "the newer claim is still kept");
    let mut node = h.restart(MINUTE).await;
    read_back(&answer(&mut node, call("l5", &a, "board_task_complete", json!({ "seq": task, "text": "New." }))).await);
    assert!(!h.claims_kept());
    h.hub.take().unwrap().stop().await;
}

/// The held token sent with another epoch is refused `claim_lost` by the
/// record though the claim is live: the hub keeps the claim, so seq-only
/// calls still settle it, before and after a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_held_tokens_claim_lost_at_a_stale_epoch_leaves_the_claim_held() {
    let start = 1_900_000_000_000;
    let (mut h, mut node) = Restartable::start("board-stale-epoch", start).await;
    let a = h.worker(&mut node, "Worker A").await;
    let task = h.seed("Fenced");
    let held = read_back(&answer(&mut node, call("e1", &a, "board_task_claim", json!({ "seq": task, "lease": 900 }))).await);
    let (token, epoch) = (held["output"]["board"]["claim"]["token"].clone(), held["output"]["board"]["claim"]["epoch"].as_u64().unwrap());
    for (n, stale) in [epoch + 1, epoch.saturating_sub(1)].into_iter().filter(|e| *e != epoch).enumerate() {
        let wrong = json!({ "seq": task, "lease": 900, "claim": token, "epoch": stale });
        refused_with(&answer(&mut node, call(&format!("e2-{n}"), &a, "board_task_renew", wrong)).await, "claim_lost");
        assert!(h.claims_kept(), "epoch {stale}: the live claim is still kept");
    }
    read_back(&answer(&mut node, call("e3", &a, "board_task_renew", json!({ "seq": task, "lease": 900 }))).await);
    let mut node = h.restart(MINUTE).await;
    read_back(&answer(&mut node, call("e4", &a, "board_task_complete", json!({ "seq": task, "text": "Done." }))).await);
    assert!(!h.claims_kept());
    h.hub.take().unwrap().stop().await;
}

/// B78: the board tools as the hub serves them, compacted, still say the
/// reducer's bounds: a lease of 60 to 3600 seconds (and never required), a
/// schedule repeating at least every 60, a plan of 1 to 100 tasks, a batch
/// of 1 to 100 posts.
#[test]
fn the_served_board_tools_say_the_reducers_bounds() {
    use pill_proto::board::{BOARD_BATCH_MOST, BOARD_EVERY_LEAST, BOARD_LEASE_LEAST, BOARD_LEASE_MOST};
    let tools = pill_hub::tools::offered(None);
    let input = |name: &str| -> Value {
        tools.iter().find(|(tool, _)| tool.name == name).unwrap_or_else(|| panic!("{name} is not offered")).0.input.clone()
    };
    let leases = [
        ("board_task_create", input("board_task_create")),
        ("board_task_claim", input("board_task_claim")),
        ("board_task_renew", input("board_task_renew")),
        ("board_task_plan items", {
            // Inlined when used once; a kept definition is followed.
            let plan = input("board_task_plan");
            let items = plan["properties"]["tasks"]["items"].clone();
            match items["$ref"].as_str().and_then(|r| r.strip_prefix("#/$defs/")) {
                Some(def) => plan["$defs"][def].clone(),
                None => items,
            }
        }),
    ];
    for (name, schema) in leases {
        let lease = &schema["properties"]["lease"];
        assert_eq!((lease["minimum"].as_u64(), lease["maximum"].as_u64()), (Some(BOARD_LEASE_LEAST as u64), Some(BOARD_LEASE_MOST as u64)), "{name}: {schema}");
        assert_eq!((lease["minimum"].as_u64(), lease["maximum"].as_u64()), (Some(60), Some(3600)), "{name}: {schema}");
        assert!(!schema["required"].as_array().is_some_and(|r| r.contains(&json!("lease"))), "{name}: lease is required: {schema}");
    }
    let schedule = input("board_schedule");
    assert_eq!(schedule["properties"]["every"]["minimum"].as_u64(), Some(BOARD_EVERY_LEAST as u64), "{schedule}");
    assert_eq!(schedule["properties"]["every"]["minimum"].as_u64(), Some(60), "{schedule}");
    let plan = input("board_task_plan");
    let tasks = &plan["properties"]["tasks"];
    assert_eq!((tasks["minItems"].as_u64(), tasks["maxItems"].as_u64()), (Some(1), Some(BOARD_BATCH_MOST as u64)), "{plan}");
    assert_eq!(tasks["maxItems"].as_u64(), Some(100), "{plan}");
    let many = input("board_post_many");
    let posts = &many["properties"]["posts"];
    assert_eq!((posts["minItems"].as_u64(), posts["maxItems"].as_u64()), (Some(1), Some(BOARD_BATCH_MOST as u64)), "{many}");
    assert_eq!(posts["maxItems"].as_u64(), Some(100), "{many}");
    assert!(many["required"].as_array().is_some_and(|r| r.contains(&json!("posts"))), "{many}");
}

/// `board.read` gives 15 by default and says there is more, but
/// `board.tasks` and `board.search` say nothing of what they leave out, so
/// a plain call still lists up to 50: none of 20 open tasks goes missing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn board_tasks_and_search_keep_the_longer_default_list() {
    let scratch = Scratch::new("board-list-default");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let project = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    member.done("board.create_channel", json!({ "project": project, "path": "deploy/prod" }));
    for n in 0..20 {
        member.done("board.task_create", json!({ "project": project, "channel": "deploy/prod", "text": format!("rollout step {n}") }));
    }

    let tasks = member.get("read", json!({ "name": "board.tasks", "args": { "project": project, "state": "open" } }));
    assert_eq!(tasks["tasks"].as_array().unwrap().len(), 20, "{tasks}");
    let named = member.get("read", json!({ "name": "board.tasks", "args": { "project": project, "state": "open", "limit": 5 } }));
    assert_eq!(named["tasks"].as_array().unwrap().len(), 5, "{named}");

    let found = member.get("read", json!({ "name": "board.search", "args": { "project": project, "query": "rollout" } }));
    assert_eq!(found["posts"].as_array().unwrap().len(), 20, "{found}");
    let named = member.get("read", json!({ "name": "board.search", "args": { "project": project, "query": "rollout", "limit": 5 } }));
    assert_eq!(named["posts"].as_array().unwrap().len(), 5, "{named}");

    let read = member.get("read", json!({ "name": "board.read", "args": { "project": project, "channel": "deploy/prod" } }));
    assert_eq!((read["threads"].as_array().unwrap().len(), read["more"].clone()), (15, json!(true)), "{read}");
    hub.stop().await;
}

/// A thread on a harness with a ceiling for a tool (Antigravity, held here
/// to 2 s) is answered under it by a quiet long poll and a claim with
/// nothing ready, however long they ask to wait: nothing new, as when the
/// wait runs out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_poll_is_answered_under_its_harness_ceiling() {
    let scratch = Scratch::new("board-harness-ceiling");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESS_HOLD_MOST_MS", "2000")]);
    let mut client = hub.client();
    client.harness("antigravity");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Spring launch" }));
    client.done("board.create_channel", json!({ "project": project, "path": "venue" }));
    let thread = client.created("thread.create", json!({ "title": "Book the venue", "project": project, "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Book the venue" }));
    let turn: StartTurn = node
        .until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;

    let asked = std::time::Instant::now();
    let read = read_back(&answer(&mut node, call("p1", &tid, "board_read", json!({ "channel": "venue", "after": 1_000, "wait": 300 }))).await);
    assert!((1_800..12_000).contains(&asked.elapsed().as_millis()), "{:?}: {read}", asked.elapsed());
    let asked = std::time::Instant::now();
    let claimed = answer(&mut node, call("p2", &tid, "board_task_claim", json!({ "ready": "venue", "wait": 300 }))).await;
    assert!(claimed.error.as_deref().is_some_and(|why| why.contains("nothing_ready")), "{claimed:?}");
    assert!((1_800..12_000).contains(&asked.elapsed().as_millis()), "{:?}", asked.elapsed());
}
