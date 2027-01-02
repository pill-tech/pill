//! Exercise the production Pi extension against an actual stdio MCP peer.
async fn run_fixture(section: &str, limit_secs: u64) {
    run_script("tests/fixtures/pi-mcp-test.mjs", section, limit_secs).await;
}

async fn run_script(script: &str, section: &str, limit_secs: u64) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(limit_secs),
        tokio::process::Command::new("node")
            .arg(root.join(script))
            .arg(root.join("src/pi/mcp.mjs"))
            .arg(section)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Pi MCP bridge must close all subprocesses")
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A server with at most 16 tools: one Pi tool per MCP tool, as before.
#[tokio::test]
async fn mcp_injection_pi_discovers_calls_cancels_and_reaps() {
    run_fixture("direct", 15).await;
}

/// A server past 16 tools (or its `deferThreshold`, or its env's
/// `PI_MCP_DEFER_THRESHOLD`): only `<name>_search_tools` and
/// `<name>_call_tool` (under 4 KB of schema), searching and calling by raw
/// or prefixed name, unknown names, `isError`, cancellation, the server's own
/// requests, and `tools/list_changed` refreshes (follow-up, retry, malformed
/// answers). It starts some thirty servers, hence the longer limit.
#[tokio::test]
async fn mcp_injection_pi_defers_a_large_catalog_behind_two_meta_tools() {
    run_fixture("deferred", 60).await;
}

/// B80: through `<name>_call_tool`, `<name>_search_tools` (or bare
/// `search_tools`) searches instead of failing as an unknown tool; a tool's
/// arguments put beside `name` fold into `arguments` (an explicit key wins);
/// and an argument or schema error says the tool's input schema, while any
/// other failure is left as the server said it.
#[tokio::test]
async fn mcp_injection_pi_call_tool_forgives_search_misplaced_args_and_shows_schema() {
    run_script("tests/fixtures/pi-mcp-dx-test.mjs", "", 20).await;
}

/// B101: a session whose handshake fails (initialize or the first
/// tools/list errs, or the server exits) still gets `<name>_search_tools`
/// and `<name>_call_tool`; the first call connects, sharing one handshake,
/// tried at most 3 times with a backoff, and fails clearly when it gives
/// up, the next call trying again. Shutdown and cancellation stop it.
#[tokio::test]
async fn mcp_injection_pi_recovers_a_failed_session_start_on_first_call() {
    run_script("tests/fixtures/pi-mcp-recovery-test.mjs", "", 90).await;
}

/// Hill-Climb W3: a deferred server's first tools (`PI_MCP_EAGER_TOOLS`)
/// registered as tools of their own beside the meta-tools, by their bare
/// names (`PI_MCP_EAGER_UNPREFIXED`) unless a name is one of Pi's own,
/// within `PI_MCP_EAGER_BUDGET` and 3 KB a tool; a direct server's tools
/// unprefixed; `<name>_call_tool` running any tool by its bare or prefixed
/// name; and a failed start still falling back to the meta-tools alone.
#[tokio::test]
async fn mcp_injection_pi_registers_eager_tools_unprefixed_within_budget() {
    run_script("tests/fixtures/pi-mcp-eager-test.mjs", "", 40).await;
}

/// Past the threshold, as Pi runs a call (prepareArguments, its schema
/// check, execute): directly registered tools parse JSON-text input their
/// schema wants as an object or array and say their input schema on an
/// argument error; `<name>_call_tool` takes off up to 3 `<name>_call_tool`
/// wrappers (outer keys folding in, the innermost winning), never a
/// server's own `call_tool`; and a call naming no tool passes Pi's check
/// and says the shape with the tools registered directly, at once even
/// with the server down.
#[tokio::test]
async fn mcp_injection_pi_unwraps_nested_call_tool_and_hardens_direct_tools() {
    run_script("tests/fixtures/pi-mcp-unwrap-test.mjs", "", 40).await;
}

/// B116 follow-up: a directly registered tool's schema reaches the model
/// without `maxLength`/`maxItems`/`maxProperties` at any depth (other
/// keywords, and a property named `maxLength`, kept), so a provider's
/// constrained decoding cannot cut an argument at a bound: a 9,000-character
/// `job_start` command reaches the server whole and is refused there, not
/// cut to 8,000 and run; the server's schema in a schema error keeps its
/// limit.
#[tokio::test]
async fn mcp_injection_pi_never_hands_the_model_a_bound_to_cut_at() {
    run_script("tests/fixtures/pi-mcp-bounds-test.mjs", "", 30).await;
}

/// A tool's answer past Pi's inline limit (50 KiB or 2,000 lines, or the
/// config's `inlineMax`) is saved whole to `<cwd>/.pill/tool-results/` and
/// the model gets its size, the file's path and its first and last bytes:
/// through an eager tool and `pill_call_tool` (listed or through
/// `tool_run`) alike, an `isError` answer too, never a character cut in
/// two, oversized `structuredContent` left out of `details`, images kept,
/// and still bounded inline when the file cannot be written. One 5.5 MB
/// `items_closed` answer wedged Pi sessions past the model's window.
#[tokio::test]
async fn mcp_injection_pi_spills_an_oversized_answer_to_a_file() {
    run_script("tests/fixtures/pi-mcp-spill-test.mjs", "", 40).await;
}

/// Code Mode (CM-1): with `codeMode` in the bridge's config (or
/// `PI_MCP_CODE_MODE=1`), a deferred server's listed tools not registered
/// directly are offered to scripts alone (`exposure: "codemode"`,
/// `<server>__<tool>` in the server's namespace), never twice and never the
/// hub's meta-tools; off, the registration is exactly as before.
#[tokio::test]
async fn mcp_injection_pi_offers_listed_tools_to_code_mode_scripts() {
    run_script("tests/fixtures/pi-mcp-codemode-test.mjs", "", 40).await;
}

/// A server with a `url` is reached over Streamable HTTP by the bridge
/// itself, no process started: its headers and session on every request,
/// answers as events or JSON, calls side by side, notices, a stream of
/// notices reset with a call in flight (which goes on) and opened again with
/// the tools listed once more, cancels, a lost session opened again (the
/// refused call, never run, sent once more), one cut short never sent again,
/// and the session ended at shutdown.
#[tokio::test]
async fn mcp_injection_pi_reaches_a_server_over_http_without_a_process() {
    run_script("tests/fixtures/pi-mcp-http-test.mjs", "", 40).await;
}

/// The host's compile cache speeds Pi's own start and reaches no command Pi
/// starts; a person's own `NODE_COMPILE_CACHE` is left as it is.
#[tokio::test]
async fn mcp_injection_pi_keeps_the_hosts_compile_cache_from_its_commands() {
    run_script("tests/fixtures/pi-compile-cache-test.mjs", "", 30).await;
}
