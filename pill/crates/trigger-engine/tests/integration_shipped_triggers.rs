//! Shipped triggers through the real engine: each manifest as it is in
//! `plugins/integrations`, on what its program prints
//! (`fixtures/shipped-triggers`), from the first poll to the event it passes
//! on. Nothing a manifest leaves out of its `field_allowlist` may be in an
//! event, or in why a poll failed.
//!
//! The plugin crate's `mcp_triggers_w3v3.rs` holds the manifests themselves.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pill_proto::integrations_exec::{IntegrationRunOutput, IntegrationRunSpec, McpPollRun, TriggerOrder};
use pill_proto::wire::IntegrationTriggerRun;
use pill_proto::{json_path, NormalizedTriggerEvent, TriggerRunKind};
use pill_trigger_engine::{args_of, begin, check_run, read_poll, read_state, take_items, take_state, take_tool_result, tool_args_of, PollMiss, TriggerKey, TriggerStore};
use serde_json::{json, Value};

const SECRET: &str = "SECRET";

/// What a manifest says of how a trigger's answer is read, by the names the
/// engine has for them too.
const HOW: [&str; 6] = ["accepted_exit_codes", "empty_stdout", "items_key_field", "field_allowlist", "json_args", "cursor_start"];
/// The rest [`shipped`] puts into a run.
const PUT_IN: [&str; 15] = ["id", "kind", "command_args", "tool_name", "tool_args", "server_id", "poll_interval_secs", "cursor_field", "dedupe_key", "items_path", "order", "params", "diff_fields", "emit_removed", "text_format"];
/// What the engine is never told: for people, and for the hub's own checks.
const NOT_ITS_OWN: [&str; 5] = ["name", "description", "event_schema", "filter_fields", "filter_script_supported"];

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "argocd" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/argocd/pill-plugin.json"),
        "aws" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/aws/pill-plugin.json"),
        "browser-use-cloud" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/browser-use-cloud/pill-plugin.json"),
        "digitalocean" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/digitalocean/pill-plugin.json"),
        "google-workspace" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace/pill-plugin.json"),
        "huggingface" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/huggingface/pill-plugin.json"),
        "linear" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/linear/pill-plugin.json"),
        "netlify" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/netlify/pill-plugin.json"),
        "openbao" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/openbao/pill-plugin.json"),
        "sanity" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/sanity/pill-plugin.json"),
        "tailscale" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/tailscale/pill-plugin.json"),
        "vultr" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/vultr/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

/// A shipped trigger, as the hub sends it to whoever runs it. One that says
/// something this does not know stops here, rather than run without it.
fn shipped(folder: &str, id: &str, with: &[(&str, &str)]) -> IntegrationTriggerRun {
    let path = manifest_of(folder);
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let trigger = raw["triggers"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("{folder} has {id}")).clone();
    for key in trigger.as_object().unwrap().keys() {
        assert!(HOW.iter().chain(&PUT_IN).chain(&NOT_ITS_OWN).any(|known| known == key), "{folder} {id}: these tests don't pass `{key}` on to the engine: teach `shipped` to");
    }
    let get = |key: &str| trigger.get(key).cloned().unwrap_or(Value::Null);
    let text = |key: &str| get(key).as_str().map(str::to_owned);
    let list = |key: &str| -> Vec<String> { get(key).as_array().map(|all| all.iter().map(|one| one.as_str().unwrap().to_owned()).collect()).unwrap_or_default() };
    let object = |key: &str| if get(key).is_null() { json!({}) } else { get(key) };
    let mut how = json!({ "quiet_removed": trigger["emit_removed"] == json!(false) });
    for key in HOW {
        if !get(key).is_null() {
            how[key] = get(key);
        }
    }
    // How long what is kept stays, where its integration bounds that.
    if let Some(retention) = raw.get("retention") {
        how["keep_days"] = retention["derived_max_days"].clone();
        how["purge_on_disconnect"] = retention["purge_on_disconnect"].clone();
    }
    let tool = text("tool_name");
    let run = IntegrationTriggerRun {
        run: IntegrationRunSpec { integration_id: folder.into(), profile: "work".into(), program: folder.into(), argv: list("command_args"), ..IntegrationRunSpec::default() },
        integration_id: folder.into(),
        profile_id: "work".into(),
        trigger_id: id.into(),
        kind: if tool.is_some() { TriggerRunKind::McpPoll } else { TriggerRunKind::Poll },
        poll_interval_secs: get("poll_interval_secs").as_u64().unwrap(),
        cursor_field: text("cursor_field"),
        dedupe_key: text("dedupe_key"),
        cursor_epoch: String::new(),
        items_path: text("items_path"),
        order: if get("order").is_null() { TriggerOrder::OldestFirst } else { serde_json::from_value(get("order")).unwrap() },
        empty_exit: None,
        params: with.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
        param_specs: serde_json::from_value(object("params")).unwrap(),
        diff_fields: list("diff_fields"),
        match_filter: None,
        shared: false,
        require_jid_resolve: false,
        keep_fields: Vec::new(),
        adopt: Vec::new(),
        mcp: tool.map(|tool_name| McpPollRun { tool_name, server_id: text("server_id"), tool_args: serde_json::from_value(object("tool_args")).unwrap(), text_format: if get("text_format").is_null() { Default::default() } else { serde_json::from_value(get("text_format")).unwrap() }, ..Default::default() }),
        how: serde_json::from_value(how).unwrap(),
    };
    check_run(&run).unwrap_or_else(|why| panic!("{folder} {id}: {why}"));
    run
}

fn printed(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shipped-triggers").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn ended(code: i32, stdout: &str) -> IntegrationRunOutput {
    IntegrationRunOutput { exit_code: Some(code), stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 1, live_view_url: None }
}

/// One trigger and what is kept for it, in a folder of its own: `cargo test`
/// runs these side by side in one process, and two may watch the same trigger.
struct Watch {
    run: IntegrationTriggerRun,
    key: TriggerKey,
    store: TriggerStore,
    dir: std::path::PathBuf,
    now: i64,
}

impl Watch {
    fn new(folder: &str, id: &str, with: &[(&str, &str)]) -> Watch {
        static N: AtomicU64 = AtomicU64::new(0);
        let run = shipped(folder, id, with);
        let dir = std::env::temp_dir().join(format!("pill-shipped-triggers-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        Watch { key: TriggerKey::of("rtn_test", &run), store: TriggerStore::open(&dir).unwrap(), run, dir, now: 0 }
    }

    fn events(lines: Vec<String>) -> Vec<Value> {
        lines
            .iter()
            .map(|line| {
                assert!(!line.contains(SECRET), "passed on: {line}");
                serde_json::from_str::<NormalizedTriggerEvent>(line).unwrap().payload
            })
            .collect()
    }

    /// The next poll of its program, which ended with `code`.
    fn poll_ended(&mut self, code: i32, stdout: &str) -> Vec<Value> {
        self.now += 1;
        let began = begin(&self.store, &self.key, &self.run, 0, self.now).unwrap();
        args_of(&self.run, began.cursor()).unwrap();
        let out = ended(code, stdout);
        Self::events(if self.run.diff_fields.is_empty() {
            take_items(&self.store, &self.key, &self.run, read_poll(&out, &self.run).unwrap(), began.taking, self.now).unwrap().0
        } else {
            take_state(&self.store, &self.key, &self.run, read_state(&out, &self.run).unwrap(), began.state.primed, self.now).unwrap()
        })
    }

    fn poll(&mut self, stdout: &str) -> Vec<Value> {
        self.poll_ended(0, stdout)
    }

    /// The next poll of its tool.
    fn call(&mut self, result: &Value) -> Result<Vec<Value>, PollMiss> {
        self.now += 1;
        let began = begin(&self.store, &self.key, &self.run, 0, self.now).unwrap();
        tool_args_of(&self.run, began.cursor()).unwrap();
        take_tool_result(&self.store, &self.key, &self.run, &began, result, &|_| {}, self.now).map(|(lines, _)| Self::events(lines))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A whole list: empty, then one item, the same again, changed, and gone.
#[test]
fn a_list_is_noted_then_each_change_is_told_once() {
    for (folder, id, with, file, was, is, name) in [
        ("aws", "alarms.state_changed", &[("region", "us-east-1")][..], "aws.alarms", "\"ALARM\"", "\"OK\"", None),
        ("aws", "stacks.status_changed", &[], "aws.stacks", "CREATE_COMPLETE", "UPDATE_IN_PROGRESS", None),
        ("argocd", "apps.status_changed", &[], "argocd", "Synced", "OutOfSync", Some(("metadata.name", "web"))),
        ("vultr", "instances.status_changed", &[], "vultr", "\"running\"", "\"stopped\"", Some(("label", "web-1"))),
        ("digitalocean", "apps.deploy_changed", &[], "digitalocean", "dep-1", "dep-2", Some(("spec.name", "web"))),
    ] {
        let mut watch = Watch::new(folder, id, with);
        let (full, empty) = (printed(&format!("{file}.json")), printed(&format!("{file}.empty.json")));
        assert!(file == "aws.alarms" || full.contains(SECRET), "{id}: the program prints one");
        assert!(full.contains(was), "{id}: {was}");
        assert_eq!(watch.poll(&empty), Vec::<Value>::new(), "{id}: an empty list is a baseline");
        let added = watch.poll(&full);
        assert_eq!((added.len(), &added[0]["change"], added[0]["snapshot"].is_object()), (1, &json!("added"), true), "{id}");
        assert_eq!(watch.poll(&full), Vec::<Value>::new(), "{id}: once");
        let changed = watch.poll(&full.replace(was, is));
        assert_eq!((changed.len(), &changed[0]["change"]), (1, &json!("changed")), "{id}");
        let gone = watch.poll(&empty);
        assert_eq!((gone.len(), &gone[0]["change"]), (1, &json!("removed")), "{id}");
        if let Some((field, name)) = name {
            assert_eq!(gone[0]["previous"][field], json!(name), "{id}: a removal says what went");
        }
    }
}

/// A list of the newest alone: what goes off it is no event, nor is coming back.
#[test]
fn what_goes_off_a_list_of_the_newest_is_no_event() {
    for (folder, id, with, file, field, was, is) in [
        ("netlify", "deploys.status_changed", ("site", "my-site.netlify.app"), "netlify.json", "state", "\"ready\"", "\"error\""),
        ("huggingface", "jobs.status_changed", ("namespace", "me"), "huggingface.json", "status", "\"RUNNING\"", "\"ERROR\""),
    ] {
        let mut watch = Watch::new(folder, id, &[with]);
        let full = printed(file);
        assert!(full.contains(SECRET) && full.contains(was), "{id}");
        assert!(watch.poll("[]").is_empty(), "{id}");
        assert_eq!(watch.poll(&full)[0]["change"], json!("added"), "{id}");
        let ended = full.replace(was, is);
        assert_eq!(json!(watch.poll(&ended)[0]["current"][field].as_str().unwrap()).to_string(), is, "{id}");
        assert!(watch.poll("[]").is_empty(), "{id}: off the list");
        assert!(watch.poll(&ended).is_empty(), "{id}: and back");
    }
}

/// `doctl` leaves out a deployment there is none of.
#[test]
fn an_app_with_no_deployment_is_followed() {
    let mut watch = Watch::new("digitalocean", "apps.deploy_changed", &[]);
    let bare = json!([{ "id": "a", "spec": { "name": "web", "envs": [{ "value": SECRET }] } }]).to_string();
    let started = json!([{ "id": "a", "spec": { "name": "web" }, "in_progress_deployment": { "id": "d1", "spec": { "envs": [SECRET] } } }]).to_string();
    assert!(watch.poll(&bare).is_empty());
    assert_eq!(watch.poll(&started)[0]["changed_fields"], json!(["in_progress_deployment.id"]));
    assert_eq!(watch.poll(&bare)[0]["changed_fields"], json!(["in_progress_deployment.id"]));
}

/// `bao status` ends with 2 for a sealed vault and prints it all the same. No
/// other ending is an answer, and none says in its failure what was printed.
#[test]
fn a_sealed_vault_is_an_answer_and_an_error_is_not() {
    let mut watch = Watch::new("openbao", "vault.seal_changed", &[]);
    assert!(watch.poll(&printed("openbao.json")).is_empty());
    let sealed = watch.poll_ended(2, &printed("openbao.sealed.json"));
    assert_eq!((&sealed[0]["changed_fields"], &sealed[0]["current"]["sealed"]), (&json!(["sealed"]), &json!(true)));
    for (code, said) in [(1, printed("openbao.json")), (2, format!("Error checking seal status: https://bao.example.com {SECRET}"))] {
        let Err(PollMiss::Failed(why)) = read_state(&ended(code, &said), &watch.run) else { panic!("{code} is no answer") };
        assert!(!why.contains(SECRET) && !why.contains("leader"), "{code}: {why}");
    }
}

/// Signing out here clears the list of machines: none of them is gone.
#[test]
fn a_tailnet_signed_out_of_loses_no_machine() {
    let mut watch = Watch::new("tailscale", "peers.online_changed", &[]);
    let nas = |online: bool| json!({ "ID": "n1", "HostName": "nas", "DNSName": "nas.example.ts.net.", "OS": "linux", "Online": online, "PublicKey": SECRET, "TailscaleIPs": [SECRET] });
    let page = |peers: Value| json!({ "BackendState": "Running", "Peer": peers }).to_string();
    let signed_out = printed("tailscale.signed-out.json");
    assert!(watch.poll(&page(json!({ "nodekey:SECRET1": nas(true) }))).is_empty());
    assert_eq!(watch.poll(&page(json!({ "nodekey:SECRET1": nas(false) })))[0]["current"], json!({ "Online": false }));
    assert!(watch.poll(&signed_out).is_empty(), "signed out");
    assert!(watch.poll(&page(json!({ "nodekey:SECRET1": nas(false) }))).is_empty(), "and in again");
    let new = watch.poll(&page(json!({ "nodekey:SECRET1": nas(false), "nodekey:SECRET2": { "ID": "n2", "Online": true } })));
    assert_eq!((new.len(), &new[0]["change"]), (1, &json!("added")));

    let mut late = Watch::new("tailscale", "peers.online_changed", &[]);
    assert!(late.poll(&signed_out).is_empty());
    assert_eq!(late.poll(&page(json!({ "nodekey:SECRET1": nas(true) })))[0]["change"], json!("added"), "signed out first: each comes as added");
}

const POSTS: &[(&str, &str)] = &[("type", "post"), ("project", "abc12345"), ("dataset", "production")];

fn post(id: &str, rev: &str, at: &str) -> Value {
    json!({ "_id": id, "_type": "post", "_createdAt": "2026-01-01T00:00:00Z", "_updatedAt": at, "_rev": rev, "body": SECRET })
}

/// Documents come newest first, from the newest seen on: what was there is
/// noted, and what is published once it has caught up is told, once.
#[test]
fn a_document_published_is_told_once_and_what_was_there_never() {
    let mut watch = Watch::new("sanity", "documents.published", POSTS);
    let there: Value = serde_json::from_str(&printed("sanity.json")).unwrap();
    let there = there[0].clone();
    assert!(watch.poll(&json!([there]).to_string()).is_empty(), "the first poll passes nothing on");
    let began = begin(&watch.store, &watch.key, &watch.run, 1, watch.now).unwrap();
    assert!(args_of(&watch.run, began.cursor()).unwrap()[2].contains("_updatedAt >= \"2026-12-01T00:00:00Z\""), "it asks from the newest it saw");
    assert!(watch.poll(&json!([there]).to_string()).is_empty(), "caught up");
    let told = watch.poll(&json!([post("b", "r1", "2026-12-02T00:00:00Z"), there]).to_string());
    assert_eq!((told.len(), &told[0]["_id"]), (1, &json!("b")));
    let again = watch.poll(&json!([post("a", "r2", "2026-12-03T00:00:00Z"), post("b", "r1", "2026-12-02T00:00:00Z")]).to_string());
    assert_eq!((again.len(), &again[0]["_id"], &again[0]["_rev"]), (1, &json!("a"), &json!("r2")), "published again");
}

/// One page of the newest is all there is to catch up on.
#[test]
fn a_document_published_right_after_the_first_poll_is_told() {
    let mut watch = Watch::new("sanity", "documents.published", POSTS);
    let old = post("a", "r1", "2026-12-01T00:00:00Z");
    assert!(watch.poll(&json!([old]).to_string()).is_empty(), "the first poll passes nothing on");
    let told = watch.poll(&json!([post("b", "r1", "2026-12-02T00:00:00Z"), old]).to_string());
    assert_eq!(told.iter().map(|event| &event["_id"]).collect::<Vec<_>>(), [&json!("b")], "the second passes on what is new");
}

/// A tool's answer: noted, the same again, then changed. Its answers here are
/// made up in the shape each `AUDIT.md` records.
#[test]
fn a_tool_tells_a_change_and_nothing_it_was_not_asked_for() {
    let google = "google-workspace";
    for (folder, id, with, was, is) in [
        (
            "browser-use-cloud",
            "session.status_changed",
            ("session", "0b9c1f52-6a43-4b7e-9d1f-2f1f0c6a7b11"),
            json!({ "session_id": "s", "status": "running", "live_url": SECRET, "output": SECRET }),
            json!({ "session_id": "s", "status": "stopped", "live_url": null, "output": SECRET }),
        ),
        (google, "thread.new_message", ("thread", "18c"), json!({ "id": "t", "messageCount": 1, "messages": [{ "sender": SECRET }] }), json!({ "id": "t", "messageCount": 2, "messages": [{ "sender": SECRET }] })),
        (google, "file.changed", ("file", "f"), json!({ "id": "f", "modifiedTime": "a", "contentSnippet": SECRET }), json!({ "id": "f", "modifiedTime": "a", "trashed": true, "contentSnippet": SECRET })),
        (
            google,
            "event.changed",
            ("event", "e"),
            json!({ "id": "e", "status": "confirmed", "start": { "dateTime": "a" }, "description": SECRET }),
            json!({ "id": "e", "status": "cancelled", "start": { "dateTime": "a" }, "attendees": [{ "email": SECRET }] }),
        ),
        (google, "task.changed", ("task", "t"), json!({ "id": "t", "taskListId": "l", "description": SECRET }), json!({ "id": "t", "taskListId": "l", "completed": true, "description": SECRET })),
    ] {
        let mut watch = Watch::new(folder, id, &[with]);
        let said = |answer: &Value| json!({ "content": [{ "type": "text", "text": answer.to_string() }] });
        assert!(watch.call(&said(&was)).unwrap().is_empty(), "{id}: noted");
        assert!(watch.call(&said(&was)).unwrap().is_empty(), "{id}: the same");
        assert_eq!(watch.call(&said(&is)).unwrap().len(), 1, "{id}");
        let failed = json!({ "isError": true, "content": [{ "type": "text", "text": SECRET }] });
        let Err(PollMiss::Failed(why)) = watch.call(&failed) else { panic!("{id}: a failure is no answer") };
        assert!(!why.contains(SECRET), "{id}: {why}");
        assert!(watch.call(&said(&is)).unwrap().is_empty(), "{id}: a failure changes nothing");
    }
}

fn text(said: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": said }] })
}

/// Linear answers in text laid out by indentation, unquoted: its new issues,
/// newest first, are told by a UUID and once, whatever their titles say.
#[test]
fn linear_issues_are_told_from_its_indented_text() {
    for id in ["issues.created", "issues.updated"] {
        let mut watch = Watch::new("linear", id, &[("assignee", "current"), ("team", "0CAC8E62-5422-47a1-ac4d-cf3705e72136")]);
        assert!(watch.call(&text(&printed("linear.issues.empty.txt"))).unwrap().is_empty(), "{id}: none yet");
        let first = watch.call(&text(&printed("linear.issues.txt"))).unwrap();
        assert_eq!((first.len(), &first[0]["title"], &first[0]["assignee"]), (1, &json!("Fix: \"login\" - says No chats found, 429"), &Value::Null), "{id}");
        let next = printed("linear.issues.next.txt");
        let told = watch.call(&text(&next)).unwrap();
        assert_eq!((told.len(), &told[0]["id"], &told[0]["identifier"], &told[0]["title"], &told[0]["dueDate"]), (1, &json!("00000000-0000-4000-8000-000000000002"), &json!("ENG-2"), &json!("- id: forged"), &json!("2026-12-31")), "{id}");
        for path in ["team.id", "team.key", "statusType", "status", "priority", "assignee.id", "creator.id", "project.id"] {
            assert!(json_path(&told[0], path).is_some_and(Value::is_string), "{id}: {path} is there to filter on");
        }
        assert!(watch.call(&text(&next)).unwrap().is_empty(), "{id}: once");
        // Changed: told again by the one that asks for changes alone.
        let changed = watch.call(&text(&next.replace("updatedAt: 2026-12-26T10:01", "updatedAt: 2026-12-26T11:01"))).unwrap();
        assert_eq!(changed.len(), usize::from(id == "issues.updated"), "{id}");
    }
}

/// One issue followed: each watched field by the name it now has, and none
/// for an issue Linear can't find.
#[test]
fn a_linear_issues_changes_are_told_from_its_indented_text() {
    let mut watch = Watch::new("linear", "issue.changed", &[("issue", "ENG-1")]);
    let was = printed("linear.issue.txt");
    assert!(watch.call(&text(&was)).unwrap().is_empty() && watch.call(&text(&was)).unwrap().is_empty(), "noted, and the same");
    assert!(watch.call(&text(&was.replace("title: Fix", "title: Mend"))).unwrap().is_empty(), "its title is not watched");
    let is = was
        .replace("status: Todo", "status: Done")
        .replace("assignee: null", "assignee:\n   id: 00000000-0000-4000-8000-0000000000a1\n   name: Another Person")
        .replace("priority: No priority", "priority: Urgent")
        .replace("0000000000c1", "0000000000c2")
        .replace("dueDate: null", "dueDate: 2026-12-31");
    let told = watch.call(&text(&is)).unwrap();
    assert_eq!(told.len(), 1);
    let fields: std::collections::BTreeSet<&str> = told[0]["changed_fields"].as_array().unwrap().iter().map(|field| field.as_str().unwrap()).collect();
    assert_eq!(fields, ["status", "assignee.id", "priority", "project.id", "dueDate"].into());
    assert_eq!((&told[0]["previous"]["status"], &told[0]["current"]["status"], &told[0]["snapshot"]["assignee"]["name"]), (&json!("Todo"), &json!("Done"), &json!("Another Person")));
    assert!(matches!(watch.call(&text("entities: []\n")), Err(PollMiss::Failed(_))), "not found is no change");
    assert!(watch.call(&text(&is)).unwrap().is_empty(), "nor does it forget");
}

/// Comments are known by when they were written; what one says, code and
/// words that look like an answer among it, is its text and nothing else.
#[test]
fn linear_comments_are_told_from_its_indented_text() {
    let mut watch = Watch::new("linear", "issue.comment_added", &[("issue", "ENG-1")]);
    let (one, two) = (printed("linear.comments.txt"), printed("linear.comments.next.txt"));
    assert!(watch.call(&text(&one)).unwrap().is_empty(), "what was there is noted");
    // A layout that does not read says nothing of what is in it.
    let Err(PollMiss::Failed(why)) = watch.call(&text(&one.replace("\n -\n", "\n-\n"))) else { panic!("a comment is no word of Linear's") };
    assert!(!why.contains("retry"), "{why}");
    assert_eq!(watch.call(&text("Error: Rate limit exceeded\nRetry-After: 60")), Err(PollMiss::RateLimited("Error: Rate limit exceeded\nRetry-After: 60".into())));
    assert!(matches!(watch.call(&text("Error: Unauthorized")), Err(PollMiss::Failed(why)) if why.contains("Unauthorized")));
    let told = watch.call(&text(&two)).unwrap();
    assert_eq!((told.len(), &told[0]["at"]), (1, &json!("2026-12-26T10:05:00.456Z")));
    assert_eq!(told[0]["description"], json!("  let at = 1;\n\ntimeline: []\n-\n at: forged\u{2026}"));
    assert!(watch.call(&text(&two)).unwrap().is_empty(), "once");
}
