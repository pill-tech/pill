//! What a tool's answer comes to, what is kept of it, and how a poller is
//! paced. What is kept and told apart for a program's poll is tested where
//! one is run (`pill-node`'s `integration_triggers`), over this same engine.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use pill_proto::integrations_exec::{IntegrationRunSpec, McpPollRun, TriggerOrder, TriggerParamKind, TriggerParamSpec};
use pill_proto::wire::IntegrationTriggerRun;
use pill_proto::{NormalizedTriggerEvent, TriggerRunKind};
use serde_json::{json, Value};

use super::*;

const SECRET: &str = "tok_live_engine_abcdef123456";

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("pill-engine-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn call() -> McpPollRun {
    McpPollRun {
        tool_name: "list_chats".into(),
        empty_text_match: vec!["No chats found".into()],
        error_text_match: vec!["An error occurred".into()],
        error_field: Some("error".into()),
        ..McpPollRun::default()
    }
}

fn run_of(call: McpPollRun) -> IntegrationTriggerRun {
    IntegrationTriggerRun {
        run: IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: "example-mcp".into(), ..IntegrationRunSpec::default() },
        integration_id: "example".into(),
        profile_id: "work".into(),
        trigger_id: "items.changed".into(),
        kind: TriggerRunKind::McpPoll,
        poll_interval_secs: 5,
        cursor_field: None,
        dedupe_key: Some("id".into()),
        cursor_epoch: String::new(),
        items_path: Some("results".into()),
        order: TriggerOrder::OldestFirst,
        empty_exit: None,
        params: BTreeMap::new(),
        param_specs: BTreeMap::new(),
        diff_fields: Vec::new(),
        match_filter: None,
        shared: false,
        require_jid_resolve: false,
        keep_fields: Vec::new(),
        adopt: Vec::new(),
        mcp: Some(call),
    }
}

fn text(said: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": said }] })
}

fn as_is(_: &mut Value) {}

fn read(result: &Value) -> Result<ToolSaid, PollMiss> {
    read_tool_result(result, &call(), &as_is)
}

fn why(result: &Value) -> String {
    match read(result) {
        Err(PollMiss::Failed(why)) => why,
        other => panic!("{result} is no failure: {other:?}"),
    }
}

fn ids(lines: &[String]) -> Vec<String> {
    lines.iter().map(|line| serde_json::from_str::<NormalizedTriggerEvent>(line).unwrap().item_id.unwrap_or_default()).collect()
}

#[test]
fn json_is_read_wherever_a_server_puts_it() {
    let page = json!({ "results": [{ "id": 1 }] });
    for (what, result) in [
        ("structured", json!({ "structuredContent": page, "content": [{ "type": "text", "text": "One result." }] })),
        ("a text", text(&page.to_string())),
        ("a text after words", json!({ "content": [{ "type": "text", "text": "Here they are:" }, { "type": "text", "text": page.to_string() }] })),
        ("a text beside a picture", json!({ "content": [{ "type": "image", "data": "", "mimeType": "image/png" }, { "type": "text", "text": page.to_string() }] })),
        ("under a head and a blank line", text(&format!("GET /api/v6/monitors/1 \u{2192} HTTP 200\n\n{page}"))),
        ("a text wrapped as a result", json!({ "structuredContent": { "result": page.to_string() }, "content": [{ "type": "text", "text": page.to_string() }] })),
        ("null structured, then a text", json!({ "structuredContent": null, "content": [{ "type": "text", "text": page.to_string() }] })),
    ] {
        assert_eq!(read(&result), Ok(ToolSaid::Json(page.clone())), "{what}");
    }
    // A result of its own under that name is no wrapped text.
    let own = json!({ "result": { "id": 1 } });
    assert_eq!(read(&json!({ "structuredContent": own })), Ok(ToolSaid::Json(own)));
}

#[test]
fn a_failure_is_never_read_as_a_page() {
    // `isError`, whatever it says: never an empty page, JSON or not.
    for said in ["No chats found matching the criteria.", "{\"results\": []}", ""] {
        let result = json!({ "isError": true, "content": [{ "type": "text", "text": said }] });
        assert!(why(&result).starts_with("`list_chats` failed"), "{said:?}");
    }
    assert!(why(&json!({ "isError": true, "structuredContent": { "results": [] } })).contains("did not say why"));
    // Its words for a failure, before those for nothing found.
    assert!(why(&text("AN ERROR OCCURRED (code: GEN-ERR-831).")).contains("GEN-ERR-831"));
    assert!(why(&text("An error occurred. No chats found.")).contains("An error occurred"));
    assert!(why(&json!({ "structuredContent": { "result": "An error occurred (code: 1)." } })).contains("code: 1"));
    // Its JSON's own word for one; nothing there is none.
    assert!(why(&text("{\"error\": \"session ended\", \"results\": []}")).contains("session ended"));
    assert!(why(&text("{\"error\": {\"code\": 7}}")).contains("\"code\":7"));
    for quiet in [json!(null), json!(false), json!(""), json!([]), json!({})] {
        assert!(read(&text(&json!({ "error": quiet, "results": [] }).to_string())).is_ok(), "{quiet}");
    }
    // Words no list names, an answer of nothing, and what is no result.
    assert!(why(&text("Listing chats is not supported for bot accounts.")).contains("not JSON"));
    assert!(why(&text("12")).contains("not JSON"), "a bare number is no page");
    for nothing in [json!({}), json!({ "content": [] }), text(" \n")] {
        assert!(why(&nothing).contains("answered nothing"), "{nothing}");
    }
    assert!(why(&json!("done")).contains("no result"));
    // Told to wait is no failure of its own.
    for said in ["Rate limit exceeded: wait 30 seconds", "An error occurred: 429", "Retry after 9 seconds."] {
        assert!(matches!(read(&text(said)), Err(PollMiss::RateLimited(_))), "{said}");
        assert!(matches!(read(&json!({ "isError": true, "content": [{ "type": "text", "text": said }] })), Err(PollMiss::RateLimited(_))), "{said}");
    }
}

/// Anyone may write a message that says what a failure says: the texts to
/// match are looked for in an answer with no JSON alone.
#[test]
fn what_someone_wrote_never_passes_for_the_tools_own_words() {
    let page = json!({ "results": [{ "id": 1, "text": "An error occurred. No chats found." }] });
    assert_eq!(read(&text(&page.to_string())), Ok(ToolSaid::Json(page.clone())));
    let headed = text(&format!("An error occurred upstream\n\n{page}"));
    assert!(why(&headed).contains("upstream"), "the head is the server's own");
}

#[test]
fn an_empty_answer_is_an_empty_page_and_a_state_of_nothing() {
    assert_eq!(read(&text("no CHATS found matching the criteria.")), Ok(ToolSaid::Empty));
    let mut run = run_of(call());
    assert_eq!(tool_items(ToolSaid::Empty, &run), Ok(Vec::new()));
    assert_eq!(tool_state(ToolSaid::Empty, &run), Ok(StateRead::Many(Vec::new())));
    run.dedupe_key = None;
    assert_eq!(tool_state(ToolSaid::Empty, &run), Ok(StateRead::One(Value::Null)));
}

#[test]
fn a_page_is_an_array_of_objects_where_its_manifest_says() {
    let mut run = run_of(call());
    let items = |run: &IntegrationTriggerRun, page: Value| tool_items(ToolSaid::Json(page), run);
    let two = json!([{ "id": 2 }, { "id": 1 }]);
    run.order = TriggerOrder::NewestFirst;
    assert_eq!(items(&run, json!({ "results": two })), Ok(vec![json!({ "id": 1 }), json!({ "id": 2 })]), "turned oldest first");
    for bad in [json!({}), json!({ "results": null }), json!({ "results": "x" }), json!({ "results": [1] }), json!([])] {
        assert!(matches!(items(&run, bad.clone()), Err(PollMiss::Failed(_))), "{bad}");
    }
    run.items_path = None;
    run.order = TriggerOrder::OldestFirst;
    assert_eq!(items(&run, two).unwrap().len(), 2);
    assert_eq!(items(&run, json!({ "id": 1 })), Ok(vec![json!({ "id": 1 })]), "one object is one event");
    assert!(items(&run, json!([1])).is_err() && items(&run, Value::Null).is_err());
}

/// A secret a server writes with JSON's escapes in a text shows only once the
/// text is read: it is scrubbed again then, and never kept or passed on.
#[test]
fn a_secret_is_scrubbed_once_read_out_of_a_text() {
    let data = scratch("scrub");
    let store = TriggerStore::open(&data).unwrap();
    let mut run = run_of(call());
    run.diff_fields = vec!["note".into()];
    let key = TriggerKey::of("rtn_a", &run);
    let escaped: String = SECRET.chars().map(|c| format!("\\u{:04x}", c as u32)).collect();
    let page = |note: &str| text(&format!("{{\"results\": [{{\"id\": 1, \"note\": \"{note}\"}}]}}"));
    let scrub = |value: &mut Value| *value = serde_json::from_str(&value.to_string().replace(SECRET, "[REDACTED]")).unwrap();
    for (n, note) in ["first", escaped.as_str()].iter().enumerate() {
        let began = begin(&store, &key, &run, 0, n as i64).unwrap();
        let (lines, _) = take_tool_result(&store, &key, &run, &began, &page(note), &scrub, n as i64).unwrap();
        assert_eq!(lines.len(), n, "{lines:?}");
        assert!(lines.iter().all(|line| line.contains("[REDACTED]") && !line.contains(SECRET)), "{lines:?}");
    }
    assert!(!format!("{:?}", store.snapshots(&key).unwrap()).contains(SECRET));
    drop(store);
    let _ = std::fs::remove_dir_all(data);
}

/// A newest page read whole each time: the first only takes note, each new
/// item passes on once, oldest first, and no failure moves anything.
#[test]
fn a_newest_page_passes_on_each_new_item_once() {
    let data = scratch("items");
    let store = TriggerStore::open(&data).unwrap();
    let mut run = run_of(call());
    run.order = TriggerOrder::NewestFirst;
    let key = TriggerKey::of("rtn_a", &run);
    let page = |ids: &[i64]| text(&json!({ "results": ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() }).to_string());
    let poll = |result: &Value| {
        let began = begin(&store, &key, &run, 0, 1)?;
        take_tool_result(&store, &key, &run, &began, result, &as_is, 1)
    };
    // An empty first page is a baseline: the chat had no messages.
    assert_eq!(poll(&text("No chats found.")), Ok((Vec::new(), false)));
    assert_eq!(ids(&poll(&page(&[2, 1])).unwrap().0), ["1", "2"]);
    for failed in [text("An error occurred."), json!({ "isError": true, "content": [] }), json!({}), text("{\"results\": 3}")] {
        assert!(poll(&failed).is_err(), "{failed}");
    }
    assert_eq!(ids(&poll(&page(&[4, 3, 2])).unwrap().0), ["3", "4"]);
    assert!(poll(&page(&[4, 3, 2])).unwrap().0.is_empty());
    let _ = std::fs::remove_dir_all(data);
}

/// A failed first poll is no baseline: what was there before is not
/// announced as new by the next.
#[test]
fn a_failed_first_poll_takes_note_of_nothing() {
    let data = scratch("first");
    let store = TriggerStore::open(&data).unwrap();
    for diff in [false, true] {
        let mut run = run_of(call());
        run.trigger_id = format!("t.{diff}");
        if diff {
            run.diff_fields = vec!["unread".into()];
        }
        let key = TriggerKey::of(&format!("rtn_{diff}"), &run);
        let poll = |result: &Value| {
            let began = begin(&store, &key, &run, 0, 1)?;
            take_tool_result(&store, &key, &run, &began, result, &as_is, 1)
        };
        assert!(poll(&text("An error occurred.")).is_err());
        let page = text("{\"results\": [{\"id\": 1, \"unread\": 3}]}");
        assert_eq!(poll(&page), Ok((Vec::new(), false)), "still the first");
        // A later failure removes nothing, and what comes back is no news.
        assert!(poll(&json!({ "isError": true, "content": [] })).is_err());
        assert!(poll(&page).unwrap().0.is_empty(), "diff {diff}");
    }
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn a_list_of_states_goes_empty_and_comes_back() {
    let data = scratch("states");
    let store = TriggerStore::open(&data).unwrap();
    let mut run = run_of(call());
    run.diff_fields = vec!["last.id".into(), "unread".into()];
    let key = TriggerKey::of("rtn_a", &run);
    let poll = |result: &Value| {
        let began = begin(&store, &key, &run, 0, 1).unwrap();
        let (lines, _) = take_tool_result(&store, &key, &run, &began, result, &as_is, 1).unwrap();
        lines.iter().map(|line| serde_json::from_str::<Value>(line).unwrap()["payload"].clone()).collect::<Vec<_>>()
    };
    let page = |last: i64| text(&json!({ "results": [{ "id": -100, "last": { "id": last }, "unread": 0, "title": "x" }] }).to_string());
    assert!(poll(&page(1)).is_empty());
    let changed = poll(&page(2));
    assert_eq!((changed[0]["change"].as_str(), &changed[0]["changed_fields"], &changed[0]["snapshot"]["title"]), (Some("changed"), &json!(["last.id"]), &json!("x")));
    assert_eq!(poll(&text("No chats found."))[0]["change"], "removed");
    assert_eq!(poll(&page(2))[0]["change"], "added");
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn a_tools_arguments_are_filled_from_its_cursor_and_parameters() {
    let mut run = run_of(call());
    run.cursor_field = Some("at".into());
    run.dedupe_key = None;
    let call = run.mcp.as_mut().unwrap();
    call.tool_args = json!({ "chat": "{param:chat}", "limit": "{param:limit}", "after": "{cursor}", "deep": { "q": ["from:{param:chat}"] } }).as_object().unwrap().clone();
    let spec = |kind, required| TriggerParamSpec { kind, description: String::new(), required, pattern: None, max_len: None, flag: None };
    run.param_specs = BTreeMap::from([("chat".to_owned(), spec(TriggerParamKind::String, true)), ("limit".to_owned(), spec(TriggerParamKind::Integer, false))]);
    assert!(check_run(&run).unwrap_err().contains("needs the parameter `chat`"));
    run.params = BTreeMap::from([("chat".to_owned(), "-1001234567890".to_owned()), ("limit".to_owned(), "20".to_owned())]);
    check_run(&run).unwrap();
    assert!(pages_by_cursor(&run));
    let filled = |cursor: &str| Value::Object(tool_args_of(&run, cursor).unwrap());
    assert_eq!(filled(""), json!({ "chat": "-1001234567890", "limit": 20, "deep": { "q": ["from:-1001234567890"] } }), "no cursor yet: its argument goes");
    assert_eq!(filled("2026-12-25")["after"], "2026-12-25");
    // Refused here too, whatever the hub let through.
    let mut bad = run.clone();
    bad.params.insert("limit".into(), "20, \"admin\": true".into());
    assert!(tool_args_of(&bad, "").is_err() && check_run(&bad).is_err());
    bad = run.clone();
    bad.run.argv = vec!["--host".into()];
    assert!(check_run(&bad).unwrap_err().contains("runs no words"));
    bad = run.clone();
    bad.mcp = None;
    assert!(check_run(&bad).is_err());
    bad = run.clone();
    bad.kind = TriggerRunKind::Poll;
    assert!(check_run(&bad).unwrap_err().contains("only a tool's poll"));
}

/// What one tool, server or chat was read to is never taken for another's.
#[test]
fn another_tool_server_or_parameter_starts_afresh() {
    let base = run_of(call());
    let mark = state_epoch(&base);
    let mut tool = base.clone();
    tool.mcp.as_mut().unwrap().tool_name = "list_messages".into();
    let mut server = base.clone();
    server.mcp.as_mut().unwrap().server_id = Some("mail".into());
    let mut chat = base.clone();
    chat.params.insert("chat".into(), "7".into());
    let mut reset = base.clone();
    reset.cursor_epoch = "reset@9".into();
    for (what, other) in [("tool", &tool), ("server", &server), ("chat", &chat), ("reset", &reset)] {
        assert_ne!(state_epoch(other), mark, "{what}");
    }
    let mut level = base.clone();
    level.mcp.as_mut().unwrap().tier = pill_proto::CapabilityTier::ReadOnly;
    assert_eq!(state_epoch(&level), mark, "the level it is called at changes nothing it reads");
}

#[cfg(unix)]
#[test]
fn the_store_is_its_owners_alone_and_never_through_a_link() {
    use std::os::unix::fs::PermissionsExt;
    let data = scratch("private");
    let store = TriggerStore::open(&data).unwrap();
    let key = TriggerKey::of("rtn_a", &run_of(call()));
    store.start(&key, "", 1).unwrap();
    for suffix in ["", "-wal", "-shm"] {
        let file = data.join(format!("{DB_FILE}{suffix}"));
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600, "{suffix:?}");
    }
    drop(store);
    let elsewhere = scratch("elsewhere");
    for suffix in ["", "-wal", "-shm"] {
        let linked = scratch("linked");
        let target = elsewhere.join(format!("target{suffix}"));
        std::fs::write(&target, b"").unwrap();
        if !suffix.is_empty() {
            drop(TriggerStore::open(&linked).unwrap());
            let _ = std::fs::remove_file(linked.join(format!("{DB_FILE}{suffix}")));
        }
        std::os::unix::fs::symlink(&target, linked.join(format!("{DB_FILE}{suffix}"))).unwrap();
        assert!(TriggerStore::open(&linked).is_err(), "{suffix:?} is a link");
        let _ = std::fs::remove_dir_all(linked);
    }
    let _ = (std::fs::remove_dir_all(data), std::fs::remove_dir_all(elsewhere));
}

// ------------------------------------------------------------- the loop

type Answer = Result<(Vec<String>, bool), PollMiss>;

/// Answers from a list, noting when each poll was made and what was said.
struct Script {
    answers: std::vec::IntoIter<Answer>,
    began: tokio::time::Instant,
    at: Vec<u64>,
    primed: Vec<u32>,
    said: Vec<PollerState>,
    lines: Vec<String>,
}

impl Script {
    fn of(answers: Vec<Answer>) -> Script {
        Script { answers: answers.into_iter(), began: tokio::time::Instant::now(), at: Vec::new(), primed: Vec::new(), said: Vec::new(), lines: Vec::new() }
    }
}

impl Poller for Script {
    async fn poll(&mut self, primed_polls: u32) -> Answer {
        self.at.push(self.began.elapsed().as_secs());
        self.primed.push(primed_polls);
        self.answers.next().unwrap_or(Ok((Vec::new(), false)))
    }

    fn stands(&mut self, state: PollerState) {
        self.said.push(state);
    }

    fn passes_on(&mut self, lines: Vec<String>, _: u32) {
        self.lines.extend(lines);
    }
}

async fn played(answers: Vec<Answer>, secs: u64) -> Script {
    let mut script = Script::of(answers);
    let pace = Pace { interval: Duration::from_secs(10), every: Duration::from_secs(10), backoff: &|_| Duration::from_secs(2) };
    let stop = Box::pin(tokio::time::sleep(Duration::from_secs(secs)));
    poll_until(&mut script, pace, Batch::whole(Duration::from_millis(1)), stop).await;
    script
}

fn quiet() -> Answer {
    Ok((Vec::new(), false))
}

fn broke() -> Answer {
    Err(PollMiss::Failed("no".into()))
}

#[tokio::test(start_paused = true)]
async fn a_poller_backs_off_and_goes_on_once_a_poll_works() {
    let script = played(vec![quiet(), broke(), broke(), Ok((vec!["a".into()], false)), quiet()], 65).await;
    assert_eq!(script.at, [0, 10, 20, 40, 50, 60], "10 s after the first miss, 20 after the second");
    assert_eq!(script.lines, ["a"]);
    let failed = PollerState::Failed { error: "no".into(), parked: false };
    assert_eq!(script.said, [PollerState::Starting, PollerState::Running, failed.clone(), failed, PollerState::Running]);
}

#[tokio::test(start_paused = true)]
async fn a_poller_is_parked_after_five_misses_and_never_asks_again() {
    let script = played((0..9).map(|_| broke()).collect(), 100_000).await;
    assert_eq!(script.at.len(), POLL_CRASH_CONSECUTIVE as usize);
    assert!(matches!(script.said.last(), Some(PollerState::Failed { error, parked: true }) if error.starts_with(PARKED_NOTICE) && error.ends_with("no")), "{:?}", script.said);
}

#[tokio::test(start_paused = true)]
async fn a_poller_told_to_wait_does_and_is_never_parked_for_it() {
    let busy = |said: &str| Err(PollMiss::RateLimited(said.into()));
    let mut answers = vec![busy("429, Retry-After: 90"), busy("429, Retry-After: 1")];
    answers.extend((0..8).map(|_| busy("429")));
    let script = played(answers, 3_000).await;
    assert_eq!(script.at[..3], [0, 90, 100], "as it was told, never sooner than its interval");
    assert!(script.at.len() > 10 && script.said.iter().all(|state| !matches!(state, PollerState::Failed { .. })), "{:?}", script.said);
}

#[tokio::test(start_paused = true)]
async fn polls_made_while_catching_up_are_counted_and_at_its_own_pace() {
    let script = played(vec![Ok((Vec::new(), true)), Ok((Vec::new(), true)), quiet(), quiet()], 35).await;
    assert_eq!((script.at, script.primed), (vec![0, 10, 20, 30], vec![0, 1, 2, 0]));
}

/// A bare `null` where a tool gave a list says nothing of what became of it:
/// a failed poll, with nothing removed and the list as it was. `null` at its
/// `items_path`, in an answer that is there, is an empty list still.
#[test]
fn a_bare_null_removes_nothing_from_a_list() {
    let data = scratch("null");
    let store = TriggerStore::open(&data).unwrap();
    let mut run = run_of(call());
    run.diff_fields = vec!["unread".into()];
    run.items_path = None;
    let key = TriggerKey::of("rtn_a", &run);
    let poll = |run: &IntegrationTriggerRun, result: &Value| {
        let began = begin(&store, &key, run, 0, 1).unwrap();
        take_tool_result(&store, &key, run, &began, result, &as_is, 1).map(|(lines, _)| lines)
    };
    let list = text(&json!([{ "id": 1, "unread": 0 }, { "id": 2, "unread": 0 }]).to_string());
    assert!(poll(&run, &list).unwrap().is_empty());
    assert!(matches!(poll(&run, &text("null")), Err(PollMiss::Failed(why)) if why.contains("nothing is taken as gone")));
    assert!(poll(&run, &list).unwrap().is_empty(), "as it was");
    assert_eq!(poll(&run, &text("[]")).unwrap().len(), 2, "an empty list is one");

    run.items_path = Some("results".into());
    let page = text(&json!({ "results": [{ "id": 1, "unread": 0 }] }).to_string());
    let key = TriggerKey::of("rtn_b", &run);
    let poll = |result: &Value| {
        let began = begin(&store, &key, &run, 0, 1).unwrap();
        take_tool_result(&store, &key, &run, &began, result, &as_is, 1).map(|(lines, _)| lines.len())
    };
    assert_eq!((poll(&page), poll(&text(r#"{"results":null}"#))), (Ok(0), Ok(1)));
    let _ = std::fs::remove_dir_all(data);
}

/// Everything the store keeps is its owner's alone, and no link planted where
/// one of its files goes is followed: refused before SQLite opens it, what it
/// points at left as it was.
#[cfg(unix)]
#[test]
fn its_files_are_private_and_never_reached_through_a_link() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let beside = |data: &std::path::Path, suffix: &str| data.join(format!("integration_triggers.db{suffix}"));
    let data = scratch("modes");
    // Left open to others by whoever made it, it is not kept so.
    std::fs::write(beside(&data, ""), "").unwrap();
    std::fs::set_permissions(beside(&data, ""), std::fs::Permissions::from_mode(0o644)).unwrap();
    let store = TriggerStore::open(&data).unwrap();
    let run = run_of(call());
    begin(&store, &TriggerKey::of("rtn_a", &run), &run, 0, 1).unwrap();
    for suffix in ["", "-wal", "-shm"] {
        assert_eq!(mode(&beside(&data, suffix)), 0o600, "{suffix:?}");
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&data);

    for suffix in ["", "-journal", "-wal", "-shm"] {
        for there in [true, false] {
            let data = scratch("planted");
            let target = data.join("elsewhere");
            if there {
                std::fs::write(&target, "another's").unwrap();
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
            std::os::unix::fs::symlink(&target, beside(&data, suffix)).unwrap();
            let why = TriggerStore::open(&data).unwrap_err();
            assert!(why.contains("not a plain file"), "{suffix:?}: {why}");
            if there {
                assert_eq!((std::fs::read_to_string(&target).unwrap().as_str(), mode(&target)), ("another's", 0o644), "{suffix:?}");
            } else {
                assert!(!target.exists(), "{suffix:?}: nothing made through it");
            }
            // A planted journal is refused before the store is written to.
            assert!(suffix.is_empty() || std::fs::metadata(beside(&data, "")).unwrap().len() == 0, "{suffix:?}: SQLite never opened it");
            let _ = std::fs::remove_dir_all(data);
        }
    }
}
