//! A stdio MCP server's own check of a profile's sign-in ([`McpProbe`]):
//! the server started as any of the profile's runs (its folder, variables
//! and kept secrets, never confined as a call from elsewhere: the owner's
//! own step), `initialize` and `tools/list` answered over its stdin and
//! stdout, and, where the manifest names one (`auth.test_mcp_tool`), its
//! read-only test tool called. A server whose program ignores its
//! arguments and reads its key only on a call (Perplexity's) is proved
//! this way, never by a CLI `test_args` it would ignore. Where the
//! manifest says what the tool's answer must say (`auth.test_json_match`),
//! its text is read as JSON and held to it, failing closed: a server that
//! hands back its own error as an ordinary answer (InBody's
//! `{"status": "error"}` with `isError: false`) fails. A server that only
//! passes calls on to an app on this machine (Burp Suite's), and fails with
//! nothing listening at the app's address, says the app is closed, never its
//! own log ([`closed_app`]). The server is ended
//! after, its whole process group, whatever it answered.

use std::collections::BTreeMap;

use std::process::Stdio;
use std::time::Duration;

use pill_proto::integrations_exec::{expect_json_matches, local_app_closed, McpProbe, McpProbeTool};
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncReadExt, AsyncWrite, BufReader};

use super::{confined_command, Prepared};
use crate::connections::{answer_line, drain, first_line, initialize, initialized, result_of, send_line, tools_list, Ends, MCP_MOST, TOOL_PAGES};

/// How much of what the server writes to stderr is kept for its reason.
const STDERR_MOST: usize = 8 * 1024;
/// How long the rest of its stderr is waited for once it is ended.
const STDERR_GRACE: Duration = Duration::from_millis(300);
/// How long an app's address on this machine is waited on ([`closed_app`]):
/// refused at once, but for Windows, which tries a closed port for about 2s.
const APP_WAIT: Duration = Duration::from_secs(4);
/// How long a server ended is waited for to be gone.
const GONE_WAIT: Duration = Duration::from_secs(2);
/// The id of the test tool's call: after every `tools/list` page's.
const CALL_ID: u64 = 2 + TOOL_PAGES as u64;

/// Runs the check on `prepared` (the server's program and fixed arguments,
/// no caller's words) within `wait`: `Ok(Some(()))` when it passed, else what went
/// wrong, raw (the caller scrubs it). `expect_json`, where not empty, is
/// what the test tool's text answer must say. `Ok(None)`: `stop` was done
/// first. However it ends, its server is gone before this returns: nothing
/// of it writes to the profile after.
pub(super) async fn check(prepared: &Prepared, probe: &McpProbe, expect_json: &BTreeMap<String, Value>, wait: Duration, stop: impl Future<Output = ()>) -> Result<Option<()>, String> {
    let mut command = confined_command(prepared, None)?;
    command.env_clear().envs(&prepared.env).current_dir(&prepared.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("its server could not start: {err}"))?;
    // Whatever way this ends, nothing the server started is left running.
    let group = Ends::new(child.id());
    let mut errors = tokio::spawn(drain(child.stderr.take().ok_or("no stderr")?, STDERR_MOST));
    let mut input = child.stdin.take().ok_or("no stdin")?;
    let mut output = BufReader::new(child.stdout.take().ok_or("no stdout")?).take(MCP_MOST as u64);
    let talked = tokio::select! {
        biased;
        () = stop => None,
        talked = tokio::time::timeout(wait, talk(&mut input, &mut output, probe.tool.as_ref(), expect_json)) => Some(talked),
    };
    drop(input);
    // The whole group goes now, before its stderr is read: a process it
    // started (a shell's `sleep`) would otherwise hold the pipe open.
    drop(group);
    let _ = child.start_kill();
    // Gone, not only told to: at once, but for one stuck in the kernel.
    let _ = tokio::time::timeout(GONE_WAIT, child.wait()).await;
    let Some(talked) = talked else { return Ok(None) };
    let failed = match talked {
        Ok(Ok(())) => return Ok(Some(())),
        // The test tool answered: its own words are the reason, and the
        // server's stderr (FastMCP's `INFO: Processing request of type
        // ListToolsRequest`) is only noise beside them.
        Ok(Err(Failed::Answered(why))) => return Err(why),
        Ok(Err(Failed::Server(why))) => why,
        Err(_) => format!("its server did not answer within {}", said_wait(wait)),
    };
    if let Some(at) = closed_app(&prepared.args).await {
        errors.abort();
        return Err(local_app_closed(&at));
    }
    let stderr = match tokio::time::timeout(STDERR_GRACE, &mut errors).await {
        Ok(Ok(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
        _ => {
            errors.abort();
            String::new()
        }
    };
    Err(match first_line(&stderr, "") {
        Some(line) => format!("{failed} ({line})"),
        None => failed,
    })
}

/// The address, on this machine, of the app a server's own `args` name (Burp
/// Suite's `http://127.0.0.1:9876/mcp`), where it refuses a connection: no
/// app is open there. Asked only once the server failed, and of a loopback
/// address alone. None where they name none, or it answers or is slow to:
/// then the server's own words say why.
async fn closed_app(args: &[String]) -> Option<String> {
    for url in args.iter().filter_map(|arg| reqwest::Url::parse(arg).ok()).filter(|url| matches!(url.scheme(), "http" | "https")) {
        let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { continue };
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        if bare != "localhost" && !bare.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
            continue;
        }
        let asked = tokio::time::timeout(APP_WAIT, tokio::net::TcpStream::connect((bare, port))).await;
        if matches!(asked, Ok(Err(err)) if err.kind() == std::io::ErrorKind::ConnectionRefused) {
            return Some(format!("{host}:{port}"));
        }
    }
    None
}

/// Why a check failed: the server itself (its stderr may say more), or
/// the test tool's own answer (an error, `isError` or JSON held to the
/// check), which says it all.
#[derive(Debug, PartialEq)]
enum Failed {
    Server(String),
    Answered(String),
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Self::Server(why)
    }
}

/// The handshake, then the test tool where there is one, its answer held
/// to `expect_json` where that is not empty. A JSON check with no tool is
/// never passed on the handshake alone.
async fn talk<W: AsyncWrite + Unpin, R: AsyncBufRead + Unpin>(input: &mut W, output: &mut R, tool: Option<&McpProbeTool>, expect_json: &BTreeMap<String, Value>) -> Result<(), Failed> {
    if tool.is_none() && !expect_json.is_empty() {
        return Err(Failed::Server("its test's JSON is checked, and an MCP server's handshake alone prints none to read".into()));
    }
    let server = |why: String| format!("its server {why}");
    send_line(input, &initialize(1)).await.map_err(server)?;
    result_of(&answer_line(output, 1).await.map_err(server)?, "initialize").map_err(server)?;
    send_line(input, &initialized()).await.map_err(server)?;
    let mut listed: Option<Value> = None;
    let mut cursor: Option<String> = None;
    for page in 0..TOOL_PAGES as u64 {
        let id = 2 + page;
        send_line(input, &tools_list(id, cursor.as_deref())).await.map_err(server)?;
        let result = result_of(&answer_line(output, id).await.map_err(server)?, "tools/list").map_err(server)?;
        let tools = result.get("tools").and_then(Value::as_array).ok_or_else(|| server("answered tools/list with no tools".into()))?;
        // The handshake alone: one page answered is enough.
        let Some(tool) = tool else { return Ok(()) };
        // Every listing under its name, should the server list it twice:
        // each must say read-only.
        let found: Vec<Value> = tools.iter().filter(|listed| listed.get("name").and_then(Value::as_str) == Some(tool.name.as_str())).cloned().collect();
        if !found.is_empty() {
            listed = Some(Value::Array(found));
            break;
        }
        match result.get("nextCursor").and_then(Value::as_str).filter(|next| !next.is_empty()) {
            Some(next) => cursor = Some(next.to_owned()),
            None => break,
        }
    }
    let Some(tool) = tool else { return Ok(()) };
    let listed = listed.ok_or_else(|| format!("its server lists no tool {}: its test cannot run", tool.name))?;
    for one in listed.as_array().map(Vec::as_slice).unwrap_or_default() {
        read_only(one).map_err(|why| format!("its test tool {} {why}: a setup check never calls one that may change anything", tool.name))?;
    }
    send_line(input, &call(CALL_ID, tool)).await.map_err(server)?;
    let answer = answer_line(output, CALL_ID).await.map_err(server)?;
    if let Some(error) = answer.get("error") {
        let message = error.get("message").and_then(Value::as_str).map(str::trim).filter(|message| !message.is_empty()).unwrap_or("an error");
        return Err(Failed::Answered(format!("its test tool {} failed: {message}", tool.name)));
    }
    let result = answer.get("result").filter(|result| result.is_object()).ok_or_else(|| format!("its test tool {} answered with no result", tool.name))?;
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let said = said_text(result);
        return Err(Failed::Answered(if said.is_empty() { format!("its test tool {} failed", tool.name) } else { format!("its test tool {} failed: {said}", tool.name) }));
    }
    answer_matches(tool, result, expect_json).map_err(Failed::Answered)
}

/// Whether a test tool's answer (not an error) says what `expect_json`
/// says, read from its text blocks as one JSON value, failing closed:
/// text that is not JSON, or JSON missing a path or saying another value,
/// fails. Its text is said with why (the caller scrubs it), as a tool's
/// error is: InBody's `{"status": "error", "message": "Login failed: …"}`.
fn answer_matches(tool: &McpProbeTool, result: &Value, expect_json: &BTreeMap<String, Value>) -> Result<(), String> {
    if expect_json.is_empty() {
        return Ok(());
    }
    let said = said_text(result);
    expect_json_matches(&said, expect_json).map_err(|why| {
        let why = if why == "its test did not print one JSON value" { "its answer is not one JSON value".to_owned() } else { why.replacen("its test", "its answer", 1) };
        if said.is_empty() { format!("its test tool {} did not pass: {why}", tool.name) } else { format!("its test tool {} did not pass: {why}: {said}", tool.name) }
    })
}

/// Whether the server lists the tool as read-only: `readOnlyHint` true and
/// `destructiveHint` not true. Its own word, the only one a client has.
fn read_only(listed: &Value) -> Result<(), &'static str> {
    let hint = |name: &str| listed.get("annotations").and_then(|annotations| annotations.get(name)).and_then(Value::as_bool);
    match (hint("readOnlyHint"), hint("destructiveHint")) {
        (_, Some(true)) => Err("is listed as destructive"),
        (Some(true), _) => Ok(()),
        _ => Err("is not listed as read-only"),
    }
}

/// A wait as a person reads it: `500ms`, `2s`, `1.5s`.
fn said_wait(wait: Duration) -> String {
    let ms = wait.as_millis();
    match ms {
        0..=999 => format!("{ms}ms"),
        _ if ms.is_multiple_of(1000) => format!("{}s", ms / 1000),
        _ => format!("{:.1}s", wait.as_secs_f64()),
    }
}

fn call(id: u64, tool: &McpProbeTool) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool.name, "arguments": tool.arguments } })
}

/// The text a tool's answer says, its blocks joined.
fn said_text(result: &Value) -> String {
    let blocks = result.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    blocks.iter().filter_map(|block| block.get("text").and_then(Value::as_str)).map(str::trim).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_tool_the_server_lists_as_read_only_is_called() {
        assert_eq!(read_only(&json!({ "name": "search", "annotations": { "readOnlyHint": true } })), Ok(()));
        assert_eq!(read_only(&json!({ "name": "search", "annotations": { "readOnlyHint": true, "destructiveHint": false } })), Ok(()));
        assert!(read_only(&json!({ "name": "search", "annotations": { "readOnlyHint": true, "destructiveHint": true } })).is_err());
        assert!(read_only(&json!({ "name": "search" })).is_err(), "no word is no promise");
        assert!(read_only(&json!({ "name": "search", "annotations": { "readOnlyHint": false } })).is_err());
        assert!(read_only(&json!({ "name": "search", "annotations": { "readOnlyHint": "true" } })).is_err());
    }

    #[test]
    fn a_tools_answer_says_its_text_blocks_and_its_call_carries_the_manifests_arguments() {
        assert_eq!(said_text(&json!({ "content": [{ "type": "text", "text": " 401 " }, { "type": "image" }, { "type": "text", "text": "bad key" }] })), "401 bad key");
        assert_eq!(said_text(&json!({})), "");
        let tool = McpProbeTool { name: "perplexity_search".into(), arguments: json!({ "query": "pill" }).as_object().cloned().unwrap() };
        assert_eq!(call(CALL_ID, &tool), json!({ "jsonrpc": "2.0", "id": CALL_ID, "method": "tools/call", "params": { "name": "perplexity_search", "arguments": { "query": "pill" } } }));
        assert!(CALL_ID >= 2 + TOOL_PAGES as u64, "never a tools/list page's id");
    }

    /// `#20497` P1-1: a tool that returns its own error as an ordinary
    /// answer (`isError: false`) fails a JSON check, as does text that is
    /// not JSON or says nothing of the path; only the expected value passes.
    #[test]
    fn a_test_tools_answer_is_held_to_its_json_check_failing_closed() {
        let tool = McpProbeTool { name: "get_scan_count".into(), ..McpProbeTool::default() };
        let expect: BTreeMap<String, Value> = [("status".to_owned(), json!("success"))].into();
        let answer = |text: &str| json!({ "content": [{ "type": "text", "text": text }], "isError": false });
        assert_eq!(answer_matches(&tool, &answer(r#"{"status": "success", "scan_count": 12}"#), &expect), Ok(()));
        let why = answer_matches(&tool, &answer(r#"{"status": "error", "message": "Login failed: EmptyData"}"#), &expect).unwrap_err();
        assert!(why.starts_with("its test tool get_scan_count did not pass: its answer's JSON does not say `status` is \"success\"") && why.ends_with("Login failed: EmptyData\"}"), "{why}");
        assert!(answer_matches(&tool, &answer("12 scans"), &expect).unwrap_err().contains("its answer is not one JSON value"));
        assert!(answer_matches(&tool, &answer(r#"{"scan_count": 12}"#), &expect).unwrap_err().contains("says nothing of `status`"));
        assert!(answer_matches(&tool, &answer(r#""success""#), &expect).unwrap_err().contains("neither an object nor a list"));
        assert!(answer_matches(&tool, &json!({ "content": [] }), &expect).unwrap_err().contains("its answer is not one JSON value"), "an empty answer fails");
        // With no check, any answer that is not an error passes, as before.
        assert_eq!(answer_matches(&tool, &answer("12 scans"), &BTreeMap::new()), Ok(()));
    }

    /// Only a loopback address that refuses a connection is an app closed:
    /// one that answers, one elsewhere and a word that is no address are not.
    #[tokio::test]
    async fn an_app_is_closed_only_where_its_own_address_here_refuses() {
        let open = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let there = open.local_addr().unwrap();
        let args = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let url = format!("http://{there}/mcp");
        assert_eq!(closed_app(&args(&["--transport=streamablehttp", &url])).await, None, "open");
        drop(open);
        assert_eq!(closed_app(&args(&["--transport=streamablehttp", &url])).await, Some(there.to_string()), "closed");
        assert_eq!(closed_app(&args(&["--stdio", "127.0.0.1", "http://192.0.2.1:9/mcp", "file:///127.0.0.1"])).await, None, "none of this machine's");
    }

    #[test]
    fn a_wait_reads_as_a_person_would_say_it() {
        assert_eq!(said_wait(Duration::from_millis(500)), "500ms");
        assert_eq!(said_wait(Duration::from_secs(2)), "2s");
        assert_eq!(said_wait(Duration::from_millis(1500)), "1.5s");
    }
}
