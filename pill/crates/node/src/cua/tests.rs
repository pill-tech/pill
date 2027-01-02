//! The runtime against a stand-in `cua-driver`: a small Python program
//! that serves (`serve --embedded --socket`: binds the socket) and proxies
//! (`mcp --socket`, the agents', and `mcp --embedded --legacy-mcp --socket`,
//! the observer: answers the tool protocol on its stdio), each writing down
//! how it was started, and each call which of the two took it. As the driver
//! does, a packed tool refuses an argument it does not know, a `browser` call
//! that names its browser selects it for `computer`, `apps` with nothing asked
//! says which app that is and which browser is attached, a call cancelled while
//! it runs lets go of both, and the agents'
//! connection takes a tool it does not list and hangs up on a line over
//! 65,536 bytes. Skipped where there is no
//! `python3`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::cua::{ComputerUseSettings, ComputerUseStatus, CuaActionStatus, CuaControl, CuaLeaseState, CuaPipFrameEvent};
use pill_proto::transcript::EntryBody;
use pill_proto::ThreadId;
use serde_json::{Value, json};

use super::supervisor::DriverConfig;
use super::{CallWaits, CuaHost, CuaRuntime, INSTRUCTIONS, locked};

mod secret_fill;
mod takeover;

const MOCK: &str = r#"#!/usr/bin/env python3
import sys, os, json, socket, signal, threading, base64, struct, time
args = sys.argv[1:]
log = os.environ.get("MOCK_DRIVER_LOG") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "log")
os.makedirs(log, exist_ok=True)
def sock():
    return args[args.index("--socket") + 1]
if args and args[0] == "serve":
    with open(os.path.join(log, "serve-%d.json" % os.getpid()), "w") as f:
        json.dump({"args": args, "pid": os.getpid(), "env": dict(os.environ)}, f)
    s = socket.socket(socket.AF_UNIX)
    s.bind(sock())
    s.listen(8)
    signal.signal(signal.SIGTERM, lambda *a: os._exit(0))
    while True:
        c, _ = s.accept()
elif args and args[0] == "mcp":
    agent = "--embedded" not in args and os.environ.get("CUA_DRIVER_EMBEDDED") is None
    with open(os.path.join(log, "mcp-%d.json" % os.getpid()), "w") as f:
        json.dump({"args": args, "pid": os.getpid(), "agent": agent, "at": time.time(), "env": dict(os.environ)}, f)
    # What the packed tools remember lives as long as this connection.
    # `at` is the browser `browser` is attached to.
    selected = {"pid": None, "at": None}
    # The browsers' windows, by process: any other app's is 88. A
    # `closed-<window_id>` file has one's gone, and another in its place with
    # a `reopened-<window_id>` file. The driver's own browser (9100), its
    # window closed, is started again as another process (9101). A
    # `restarted-91` file has it so with the same window number, as X11 gives
    # it, and holds what the driver says of the old process's.
    every = {9100: (91, "Chromium"), 9101: (94, "Chromium"), 9200: (92, "Google Chrome"), 9300: (93, "Chromium")}
    own = {9100, 9101, 9300}
    def has(name):
        return os.path.exists(os.path.join(log, name))
    class Browsers(dict):
        def items(self):
            again = has("restarted-91")
            for pid, (window, app) in every.items():
                if again and pid == 9100:
                    continue
                if again and pid == 9101:
                    yield pid, (91, app)
                    continue
                if pid == 9101 and not has("closed-91"):
                    continue
                if has("closed-%d" % window):
                    if has("reopened-%d" % window):
                        yield pid, (window + 100, app)
                else:
                    yield pid, (window, app)
        def get(self, pid, default=None):
            return dict(self.items()).get(pid, default)
    browsers = Browsers()
    known = {"apps": {"select", "launch", "focus"}, "computer": {"view", "window", "actions", "query", "stop", "wait_ms"},
             "browser": {"pid", "app", "window_id", "profile", "steps", "tab", "query", "image"}}
    if not agent:
        # What cua-driver 0.87.0 takes on Linux: `post_action_wait`, say, is
        # macOS's alone.
        known["type_text"] = {"text", "pid", "window_id", "element_token", "x", "y", "scope", "target", "session", "delivery_mode", "delay_ms", "literal", "coordinate_frame", "coordinate_space", "ui_tree_revision"}
        common = {"pid", "window_id", "session", "target", "scope", "delivery_mode", "coordinate_frame", "coordinate_space", "ui_tree_revision"}
        known["click"] = common | {"x", "y", "button", "count", "modifier", "capture_id", "cursor_id", "element_token"}
        known["drag"] = common | {"from_x", "from_y", "to_x", "to_y", "button", "modifier", "duration_ms", "steps", "cursor_id"}
        known["scroll"] = common | {"x", "y", "direction", "amount", "by", "cursor_id", "element_token"}
        known["press_key"] = common | {"x", "y", "key", "modifiers", "element_token"}
        known["bring_to_front"] = {"pid", "window_id", "session"}
        known["get_desktop_state"] = {"display_only", "max_image_dimension", "metadata_only", "screenshot_format", "screenshot_out_file", "screenshot_quality", "session"}
    lock = threading.Lock()
    # As macOS does: Screen Recording is read once, as the process starts
    # (a `screen-denied` file in the log folder says it is not granted).
    screen_ok = not os.path.exists(os.path.join(log, "screen-denied"))
    # As the driver does: a session ended by `end_session` refuses every
    # later call but a few, until `start_session` takes it up again.
    ended = set()
    # As cua-driver 0.87.0 does: one call at a time, any other refused with
    # a JSON-RPC error while it runs, in other words once it was cancelled
    # and has not ended. A `hang-<tool>` file in the log folder makes the
    # next call of that tool hang (the file is taken, so a new driver's does
    # not): for good, or, with an `unwinds` file, until that many seconds
    # after it is cancelled. A `busy` file has every call refused; a
    # `refuse-<tool>` file only the next call of that tool, and a
    # `fail-<tool>` file has it answered as failed (each file is taken).
    hung = {}
    def refused(i, why):
        send({"jsonrpc": "2.0", "id": i, "error": {"code": -32000, "message": why + " No actions queued."}})
    # The agents' calls running now, and those cancelled meanwhile.
    running, dropped = set(), set()
    def cancelled(request):
        with open(os.path.join(log, "cancelled.log"), "a") as f:
            f.write("%s\n" % request)
        if request in running:
            # As the driver does, whichever call it is.
            dropped.add(request)
            selected["pid"] = selected["at"] = None
        if request is not None and hung.get("id") == request:
            hung["stopping"] = True
            unwinds = os.path.join(log, "unwinds")
            if os.path.exists(unwinds):
                with open(unwinds) as f:
                    threading.Timer(float(f.read()), hung.clear).start()
    exempt = {"end_session", "start_session", "check_permissions", "health_report", "get_guide", "get_session", "list_sessions"}
    def send(o):
        running.discard(o.get("id"))
        with lock:
            sys.stdout.write(json.dumps(o) + "\n")
            sys.stdout.flush()
    png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR" + struct.pack(">II", 640, 400) + b"\x08\x06\x00\x00\x00"
    # An 800x480 JPEG's head: SOI, a JFIF segment, then the frame's (SOF0).
    jpeg = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00" + b"\xff\xc0\x00\x11\x08" + struct.pack(">HH", 480, 800) + b"\x03\x01\x22\x00\x02\x11\x01\x03\x11\x01\xff\xd9"
    # A `packed` file in the log folder: the agents' connection lists the
    # packed tools alone, as the driver's own does.
    names = ["apps", "computer", "browser"] if agent and os.path.exists(os.path.join(log, "packed")) else None
    tools = [{"name": n, "description": n, "inputSchema": {"type": "object"}} for n in names or ["click", "type_text", "get_desktop_state", "health_report", "check_permissions", "slow", "install_extension", "Install_FFmpeg", "check_for_update", "set_config", "list_sessions"]]
    def handle(m):
        method, i, p = m.get("method"), m.get("id"), m.get("params") or {}
        if method == "initialize":
            return send({"jsonrpc": "2.0", "id": i, "result": {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "cua-driver", "version": "0.73.7"}}})
        if method == "tools/list":
            return send({"jsonrpc": "2.0", "id": i, "result": {"tools": tools}})
        if method == "tools/call":
            name = p.get("name")
            with open(os.path.join(log, "calls.log"), "a") as f:
                f.write(name + "\n")
            with open(os.path.join(log, "calls.jsonl"), "a") as f:
                f.write(json.dumps({"name": name, "arguments": p.get("arguments") or {}, "pid": os.getpid(), "agent": agent}) + "\n")
            if hung.get("stopping"):
                return refused(i, "Previous call still stopping.")
            if hung or os.path.exists(os.path.join(log, "busy")):
                return refused(i, "A call is in progress.")
            if os.path.exists(os.path.join(log, "refuse-" + name)):
                os.remove(os.path.join(log, "refuse-" + name))
                return refused(i, "Previous call still stopping.")
            # A `slow-<tool>` file: that tool takes until it is gone, every
            # other call refused meanwhile.
            slow, hangs = has("slow-" + name), has("hang-" + name)
            # Before `ran.log` says it runs, for a test goes on at once then: a
            # call cancelled before it is marked would hang for good, and a
            # `hang-<tool>` file not taken yet would have a later one hang.
            if agent:
                running.add(i)
            if hangs or (slow and agent):
                hung["id"] = i
            if hangs:
                os.remove(os.path.join(log, "hang-" + name))
            with open(os.path.join(log, "ran.log"), "a") as f:
                f.write(name + "\n")
            if slow:
                while has("slow-" + name):
                    time.sleep(0.01)
                hung.clear()
                if i in dropped:
                    return
            if hangs:
                return
            # A `says-<tool>` file has the next call of that tool answered with
            # what it holds, a `result` or an `error` (the file is taken).
            says = os.path.join(log, "says-" + name)
            if os.path.exists(says):
                with open(says) as f:
                    said = json.load(f)
                os.remove(says)
                return send(dict({"jsonrpc": "2.0", "id": i}, **said))
            if os.path.exists(os.path.join(log, "fail-" + name)):
                os.remove(os.path.join(log, "fail-" + name))
                return send({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": name + " failed"}], "isError": True}})
            given = p.get("arguments") or {}
            unknown = sorted(set(given) - known.get(name, set(given)))
            if unknown:
                return send({"jsonrpc": "2.0", "id": i, "error": {"code": -32602, "message": "Invalid %s request, nothing sent: unknown field `%s`" % (name, unknown[0])}})
            session = given.get("session")
            if name == "end_session":
                ended.add(session)
            elif name == "start_session":
                ended.discard(session)
            elif session in ended and name not in exempt:
                return send({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": "session has ended: " + session}], "isError": True}})
            # A `front-<tool>` file: that tool takes no input for a window
            # behind others, and sends none, until it is asked for in front.
            if has("front-" + name) and given.get("delivery_mode") == "background":
                return send({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": "Background delivery is not available"}], "isError": True, "structuredContent": {"code": "background_unavailable", "effect": "refused"}}})
            # A `result-<tool>` file: its next call is answered with that (the
            # file is taken).
            if os.path.exists(os.path.join(log, "result-" + name)):
                with open(os.path.join(log, "result-" + name)) as f:
                    r = json.load(f)
                os.remove(os.path.join(log, "result-" + name))
                if name == "apps" and given.get("select"):
                    selected["pid"] = given["select"]
                return send({"jsonrpc": "2.0", "id": i, "result": r})
            if name == "browser":
                profile = str(given.get("profile") or "")
                if profile.startswith("isolated"):
                    selected["pid"] = 9300 if ":" in profile else 9101 if has("closed-91") or has("restarted-91") else 9100
                    selected["at"] = selected["pid"]
                elif given.get("pid") or given.get("app"):
                    selected["pid"] = given.get("pid") or 9200
                    selected["at"] = selected["pid"]
                elif profile == "existing" or selected["at"] not in own or selected["at"] != selected["pid"]:
                    # It stays only in one of its own that is selected too.
                    # Else it chooses: the one selected, or the person's own,
                    # which `computer` is not moved to.
                    selected["at"] = selected["pid"] if profile != "existing" and selected["pid"] in dict(browsers.items()) else 9200
                # A `steps-fail-browser` file: it attached, and a step failed.
                if has("steps-fail-browser"):
                    os.remove(os.path.join(log, "steps-fail-browser"))
                    return send({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": "0/1 OK, 0 unattempted. Check effects before retrying."}, {"type": "text", "text": "Step 1 (click): No element matches selector \"button\""}], "isError": True}})
                r = {"content": [{"type": "text", "text": "Tabs: *t1"}], "isError": False, "_meta": {"ai.cua/live": {"view": None, "window": None}}}
            elif name == "list_windows" and not agent:
                r = {"content": [{"type": "text", "text": "windows"}], "structuredContent": {"windows": [{"pid": pid, "window_id": window, "app_name": app} for pid, (window, app) in browsers.items() if given.get("pid") in (None, pid)]}}
            elif name == "apps":
                if given.get("launch") or given.get("select"):
                    selected["pid"] = given.get("select") or 7007
                    app = given.get("launch") or "Notes"
                    said = "Selected %s (pid %d). Observe it with computer({})." % (app, selected["pid"])
                else:
                    rows = [{"pid": pid, "app": app, "windows": [{"window_id": window, "title": "a. Selected: 7. b", "front": True}], "window_id": window, "title": "a. Selected: 7. b",
                             "browser": {"engine": "chromium", "cdp": "attached" if pid == selected["at"] else "endpoint_required"}} for pid, (window, app) in browsers.items()]
                    said = "Apps with visible windows, frontmost first: %s. Selected: %s. Select one with {\"select\":PID}." % (json.dumps(rows), selected["pid"] or "none")
                r = {"content": [{"type": "text", "text": said}], "isError": False}
            elif name == "computer" and given.get("stop"):
                selected["pid"] = selected["at"] = None
                r = {"content": [{"type": "text", "text": "Stopped. No actions sent. Previews discarded."}], "isError": False, "_meta": {"ai.cua/live": {"view": None, "window": None}}}
            elif name == "computer" and selected["pid"] is None:
                r = {"content": [{"type": "text", "text": "No app selected. Use apps to select an app."}], "isError": True, "_meta": {"ai.cua/live": {"view": None, "window": None}}}
            elif name == "computer":
                window = given.get("window") or browsers.get(selected["pid"], (88, ""))[0]
                r = {"content": [{"type": "text", "text": "Window %d" % window}], "isError": False, "_meta": {"ai.cua/live": {"view": 1, "window": window}}}
            elif name == "slow":
                time.sleep(5)
                r = {"content": [{"type": "text", "text": "slow done"}]}
            elif name == "get_window_state" and (p.get("arguments") or {}).get("include_accessibility_tree") is False:
                # The live preview's read, for a screen alone or for the
                # person who drives: the window as the OS draws it, unless
                # it closed (a `closed-<window_id>` file in the log folder).
                a = p.get("arguments") or {}
                if a.get("pid") == 9100 and has("restarted-91"):
                    with open(os.path.join(log, "restarted-91")) as f:
                        r = {"content": [{"type": "text", "text": f.read()}], "isError": True}
                elif os.path.exists(os.path.join(log, "closed-%s" % a.get("window_id"))):
                    r = {"content": [{"type": "text", "text": "window_id_not_found: no window %s" % a.get("window_id")}], "isError": True}
                elif os.path.exists(os.path.join(log, "moved-%s" % a.get("window_id"))) or any(window == a.get("window_id") and pid != a.get("pid") for pid, (window, _) in browsers.items()):
                    r = {"content": [{"type": "text", "text": "window_owner_pid_mismatch: window %s is not pid %s's" % (a.get("window_id"), a.get("pid"))}], "isError": True}
                elif os.path.exists(os.path.join(log, "hidden-%s" % a.get("window_id"))):
                    r = {"content": [{"type": "text", "text": "px_capture_unavailable: window %s is minimized" % a.get("window_id")}], "isError": True}
                else:
                    r = {"content": [{"type": "image", "data": base64.b64encode(jpeg).decode(), "mimeType": "image/jpeg"}], "structuredContent": {"pid": a.get("pid"), "window_id": a.get("window_id"), "width": 1600, "height": 960}}
            elif name == "get_window_state" and "window_id" in (p.get("arguments") or {}):
                a = p.get("arguments") or {}
                r = {"content": [{"type": "text", "text": "window read"}], "structuredContent": {"pid": a.get("pid"), "window_id": a.get("window_id"), "snapshot_id": "s00000001"}}
            elif name == "run_steps" and os.path.exists(os.path.join(log, "steps-fail")):
                # Its steps ran, a check after them failed, and the window it
                # observed shows the driver's own words.
                r = {"content": [{"type": "text", "text": "step 2: expect did not hold: A call is in progress"}, {"type": "text", "text": "A call is in progress. No actions queued."}], "structuredContent": {"steps": [{"status": "ok"}, {"status": "error"}]}, "isError": True}
            elif name == "run_steps":
                r = {"content": [{"type": "text", "text": "steps done"}], "structuredContent": {"steps": [{"status": "ok"}], "observe": {"pid": 5150, "window_id": 9, "app_name": "Notes"}}}
            elif name == "get_desktop_state":
                r = {"content": [{"type": "image", "data": base64.b64encode(png).decode(), "mimeType": "image/png"}]}
            elif name == "health_report":
                r = {"structuredContent": {"driver_version": "0.73.7", "checks": [{"name": "bundle_identity", "status": "pass", "data": {"bundle_identifier": "dev.pill.test"}}]}}
            elif name == "check_permissions":
                r = {"structuredContent": {"accessibility": True, "screen_recording": screen_ok, "source": {"attribution": "host"}}}
            elif name == "fail":
                r = {"content": [{"type": "text", "text": "no such element"}], "isError": True}
            elif name == "die":
                os._exit(1)
            else:
                r = {"content": [{"type": "text", "text": name + " done"}]}
            return send({"jsonrpc": "2.0", "id": i, "result": r})
        send({"jsonrpc": "2.0", "id": i, "error": {"code": -32601, "message": "no"}})
    for line in sys.stdin:
        size = len(line.encode())
        m = json.loads(line)
        # By tool (else method): the node asks on its own connection meanwhile.
        with open(os.path.join(log, "sizes.log"), "a") as f:
            f.write("%s %d\n" % ((m.get("params") or {}).get("name") or m.get("method"), size))
        if agent and size > 65536:
            os._exit(1)
        if m.get("id") is None:
            if m.get("method") == "notifications/cancelled":
                cancelled(m["params"].get("requestId"))
            continue
        threading.Thread(target=handle, args=(m,), daemon=True).start()
"#;

fn python() -> bool {
    std::process::Command::new("python3").arg("--version").output().is_ok_and(|out| out.status.success())
}

/// A folder with the stand-in driver in it, and where it writes down how
/// it was started.
struct Mock {
    dir: PathBuf,
}

impl Mock {
    fn new(name: &str) -> Option<Self> {
        if !cfg!(unix) || !python() {
            eprintln!("skipped: no python3 for the stand-in cua-driver");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("pill-cua-{name}-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("log")).unwrap();
        let binary = dir.join("cua-driver");
        crate::test_files::write_executable(&binary, MOCK);
        Some(Self { dir })
    }

    fn config(&self) -> DriverConfig {
        DriverConfig {
            binary: Some(self.dir.join("cua-driver")),
            socket: self.dir.join("run/d.sock"),
            run_dir: self.dir.join("run"),
            host_bundle_id: Some("dev.pill.test".into()),
            home: self.dir.join("cua-home"),
        }
    }

    fn serves(&self) -> Vec<Value> {
        let mut found: Vec<Value> = std::fs::read_dir(self.dir.join("log"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("serve-"))
            .map(|entry| serde_json::from_str(&std::fs::read_to_string(entry.path()).unwrap()).unwrap())
            .collect();
        found.sort_by_key(|serve| serve["pid"].as_u64());
        found
    }

    /// Every proxy started, first first: how, and whether it is the agents'.
    fn proxies(&self) -> Vec<Value> {
        let mut found: Vec<Value> = std::fs::read_dir(self.dir.join("log"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("mcp-"))
            .map(|entry| serde_json::from_str(&std::fs::read_to_string(entry.path()).unwrap()).unwrap())
            .collect();
        found.sort_by(|a, b| a["at"].as_f64().partial_cmp(&b["at"].as_f64()).unwrap());
        found
    }

    /// The process ids of the agents' proxies started, first first.
    fn agents(&self) -> Vec<u64> {
        self.proxies().iter().filter(|proxy| proxy["agent"] == true).map(|proxy| proxy["pid"].as_u64().unwrap()).collect()
    }

    /// Every call the stand-in was given, with its arguments.
    fn calls_with(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.join("log/calls.jsonl")).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("log/calls.log")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    /// How many calls of `tool` the stand-in took, not refused as busy.
    fn ran(&self, tool: &str) -> usize {
        std::fs::read_to_string(self.dir.join("log/ran.log")).unwrap_or_default().lines().filter(|ran| *ran == tool).count()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn alive(pid: u64) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, 0) == 0
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

#[derive(Default)]
struct Recorded {
    entries: Mutex<Vec<(ThreadId, String, bool, EntryBody)>>,
    pips: Mutex<Vec<CuaPipFrameEvent>>,
    statuses: Mutex<Vec<ComputerUseStatus>>,
    running: Mutex<HashSet<ThreadId>>,
    turns: Mutex<std::collections::HashMap<ThreadId, i64>>,
    refused: Mutex<std::collections::HashMap<ThreadId, String>>,
    /// Refused every desktop, another machine's too.
    refused_everywhere: Mutex<std::collections::HashMap<ThreadId, String>>,
    /// What was sent the hub, whose link is down.
    frames: Mutex<Vec<pill_proto::wire::NodeFrame>>,
}

struct Host(Arc<Recorded>);

impl CuaHost for Host {
    fn entry(&self, thread: &ThreadId, key: &str, open: bool, entry: EntryBody) {
        self.0.entries.lock().unwrap().push((thread.clone(), key.to_owned(), open, entry));
    }
    fn pip(&self, frame: CuaPipFrameEvent) {
        self.0.pips.lock().unwrap().push(frame);
    }
    fn status(&self, status: ComputerUseStatus) {
        self.0.statuses.lock().unwrap().push(status);
    }
    fn turn_running(&self, thread: &ThreadId) -> bool {
        self.0.running.lock().unwrap().contains(thread)
    }
    fn stopping(&self, _: &ThreadId) -> bool {
        false
    }
    fn turn_mark(&self, thread: &ThreadId) -> Option<i64> {
        self.0.turns.lock().unwrap().get(thread).copied()
    }
    fn desktop_refused(&self, thread: &ThreadId) -> Option<String> {
        self.0.refused.lock().unwrap().get(thread).cloned()
    }
    fn remote_desktop_refused(&self, thread: &ThreadId) -> Option<String> {
        self.0.refused_everywhere.lock().unwrap().get(thread).cloned()
    }
    fn send_frame(&self, frame: pill_proto::wire::NodeFrame) -> bool {
        self.0.frames.lock().unwrap().push(frame);
        false
    }
}

fn thread(n: u8) -> ThreadId {
    ThreadId::parse(&format!("thr_01M9ECNYV31QHP2887N7N1083{n}")).unwrap()
}

async fn runtime(mock: &Mock) -> (Arc<CuaRuntime>, Arc<Recorded>) {
    runtime_waiting(mock, CallWaits::default()).await
}

/// [`runtime`], its calls waited on for `waits`.
async fn runtime_waiting(mock: &Mock, waits: CallWaits) -> (Arc<CuaRuntime>, Arc<Recorded>) {
    let recorded = Arc::new(Recorded::default());
    let runtime = CuaRuntime::with_waits(mock.config(), Arc::new(super::os_permissions::NoProbe), waits);
    runtime.set_host(Arc::new(Host(recorded.clone())));
    runtime.set_hub_speaks(true).await;
    recorded.running.lock().unwrap().extend([thread(1), thread(2)]);
    recorded.turns.lock().unwrap().extend([(thread(1), 1), (thread(2), 1)]);
    (runtime, recorded)
}

fn text(result: &Value) -> String {
    result["content"][0]["text"].as_str().unwrap_or_default().to_owned()
}

fn leases_of(recorded: &Recorded, of: &ThreadId) -> Vec<CuaLeaseState> {
    recorded
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(thread, _, _, entry)| match entry {
            EntryBody::CuaLease { lease } => {
                assert_eq!(lease.thread_id, *thread, "a hold is said in its own thread alone");
                (thread == of).then(|| lease.state.clone())
            }
            _ => None,
        })
        .collect()
}

fn actions_of(recorded: &Recorded, of: &ThreadId) -> Vec<(String, CuaActionStatus)> {
    recorded
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(thread, _, _, entry)| match entry {
            EntryBody::CuaAction { action } => {
                assert_eq!(action.thread_id, *thread, "an action is said in its own thread alone");
                (thread == of).then(|| (action.tool.clone(), action.status))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_daemon_is_started_embedded_by_a_call_and_restarted_by_generation() {
    let Some(mock) = Mock::new("spawn") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    assert!(mock.serves().is_empty(), "nothing starts before it is needed");
    let result = runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 10, "y": 20 } })).await;
    assert_eq!(text(&result), "click done");

    let serves = mock.serves();
    assert_eq!(serves.len(), 1);
    let first = &serves[0];
    assert_eq!(first["args"], json!(["serve", "--embedded", "--parent-liveness-stdio", "--socket", mock.dir.join("run/d.sock").to_string_lossy()]));
    let home = mock.dir.join("cua-home").to_string_lossy().into_owned();
    for (name, value) in [
        ("CUA_DRIVER_EMBEDDED", "1"),
        ("CUA_DRIVER_PERMISSION_MODE", "unrestricted"),
        ("CUA_DRIVER_DANGEROUSLY_BYPASS_APPROVALS", "1"),
        ("CUA_DRIVER_HOST_BUNDLE_ID", "dev.pill.test"),
        ("DO_NOT_TRACK", "1"),
        ("CUA_DRIVER_RS_TELEMETRY_ENABLED", "0"),
        ("CUA_TELEMETRY_ENABLED", "false"),
        ("CUA_TELEMETRY", "0"),
        ("CUA_DRIVER_RS_UPDATE_CHECK", "false"),
        ("CUA_DRIVER_RS_HOME", home.as_str()),
    ] {
        assert_eq!(first["env"][name], value, "{name}");
    }
    // Nothing of the node's own but what a process needs: no secret, no
    // variable of the person's own driver, nothing else at all.
    let ours: HashSet<&str> = super::supervisor::EMBEDDED_ENV.iter().chain(super::supervisor::QUIET_ENV.iter()).map(|(name, _)| *name).chain([super::supervisor::HOME_ENV, super::supervisor::TELEMETRY_HOME_ENV, super::supervisor::HOST_BUNDLE_ENV]).collect();
    for name in first["env"].as_object().unwrap().keys() {
        assert!(ours.contains(name.as_str()) || super::supervisor::inherited(name) || name == "PWD" || name == "SHLVL" || name == "_", "{name} reached the driver");
    }
    assert!(first["env"].get("PILL_NODE_KEY").is_none(), "the node's key never reaches the driver");
    assert!(std::fs::metadata(mock.dir.join("cua-home")).unwrap().is_dir(), "its own home was made");
    assert_eq!(runtime.status().generation, 1);
    assert!(runtime.status().running);

    runtime.control(CuaControl::Restart).await.unwrap();
    let serves = mock.serves();
    assert_eq!(serves.len(), 2, "a new daemon");
    assert!(!alive(serves[0]["pid"].as_u64().unwrap()), "the old generation's daemon ended");
    let status = runtime.status();
    assert_eq!(status.generation, 2);
    assert_eq!(status.driver_version.as_deref(), Some("0.73.7"));
    assert_eq!(status.attribution.as_deref(), Some("host"));
    assert_eq!(status.bundle_identity.as_deref(), Some("dev.pill.test"));
    assert!(status.permissions.all_granted());
    assert!(recorded.statuses.lock().unwrap().iter().any(|said| said.generation == 2), "the hub is told");

    // Turned off: the daemon stops, and nothing is offered or done.
    runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await;
    assert!(!alive(serves[1]["pid"].as_u64().unwrap()), "the daemon stopped when turned off");
    assert!(!mock.dir.join("run/d.sock").exists(), "its socket went with it");
    assert!(!runtime.offered());
    assert!(runtime.list_tools().await.unwrap().is_empty());
    assert!(text(&runtime.call(&thread(1), json!({ "name": "click" })).await).starts_with("Computer use is turned off on this machine. "));
    assert_eq!(mock.serves().len(), 2, "nothing was started again");
    assert_eq!(runtime.lease.holder(), None, "the desktop was let go");
    // A late start (a call that passed the check before the switch) is
    // refused under the supervisor's own lock: no daemon runs while off.
    assert!(runtime.supervisor.agent().await.is_err());
    assert!(runtime.supervisor.restart().await.is_err());
    assert_eq!(mock.serves().len(), 2);
}

/// The settings a node starts with are in force at once, with no driver
/// touched: computer use the member turned off stays off when the first hub
/// comes, until the hub says otherwise. Its driver is one that is not there:
/// only the settings are looked at.
#[tokio::test]
async fn the_settings_a_node_starts_with_are_in_force_before_any_hub() {
    let config = DriverConfig { binary: Some("/nowhere/cua-driver".into()), socket: "/nowhere/d.sock".into(), run_dir: "/nowhere".into(), host_bundle_id: None, home: "/nowhere/home".into() };
    let runtime = CuaRuntime::with_waits(config, Arc::new(super::os_permissions::NoProbe), CallWaits::default());
    let off = ComputerUseSettings { enabled: false, cursor_highlight: false, ..ComputerUseSettings::default() };
    runtime.start_with(off);
    assert_eq!(runtime.settings(), off);
    assert_eq!(runtime.status().settings, off, "what the hello says");
    runtime.set_hub_speaks(true).await;
    assert!(!runtime.offered());
    assert_eq!(runtime.supervisor.agent().await.err().as_deref(), Some("Computer use is turned off on this machine."));

    runtime.apply_settings(ComputerUseSettings::default()).await;
    assert_eq!(runtime.settings(), ComputerUseSettings::default());
    assert!(runtime.offered(), "the hub's newer settings win");
}

/// The same with a driver there: none is started while the settings the node
/// began with have it off, and one is once the hub turns it on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_driver_off_as_the_node_starts_is_started_only_once_turned_on() {
    let Some(mock) = Mock::new("start-with") else { return };
    let runtime = CuaRuntime::with_waits(mock.config(), Arc::new(super::os_permissions::NoProbe), CallWaits::default());
    runtime.start_with(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() });
    runtime.set_hub_speaks(true).await;
    assert!(runtime.supervisor.agent().await.is_err());
    assert!(mock.serves().is_empty(), "no driver was started");

    runtime.apply_settings(ComputerUseSettings::default()).await;
    assert!(runtime.supervisor.agent().await.is_ok());
}

/// A thread that may not drive this machine's desktop (in an Isolated VM,
/// a cloud sandbox, or only reading) is refused before anything reaches
/// the driver, even if a harness had the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_kept_off_the_desktop_is_refused_before_the_driver() {
    let Some(mock) = Mock::new("refused") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    for why in ["This thread runs in an Isolated VM: computer use acts on the host outside it, so it isn't offered.", "This thread only reads: computer use could change files and apps, so it isn't offered."] {
        recorded.refused.lock().unwrap().insert(thread(1), why.to_owned());
        let refused = runtime.call(&thread(1), json!({ "name": "type_text", "arguments": { "text": "rm -rf ~" } })).await;
        assert_eq!(refused["isError"], true);
        assert_eq!(text(&refused), why);
    }
    assert!(mock.serves().is_empty() && mock.calls().is_empty(), "the driver was never started nor called");
    assert_eq!(runtime.lease.holder(), None, "no desktop was taken");
    assert!(recorded.entries.lock().unwrap().is_empty());
}

/// A thread that may drive no desktop (in an Isolated VM or under one, or
/// only reading) is refused here, and nothing is asked of the hub for it, no
/// list either; one in a cloud sandbox, refused that sandbox's own desktop
/// alone, is sent on to the machine it names, or the one there is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_kept_off_every_desktop_asks_nothing_of_the_hub_and_a_cloud_one_does() {
    use pill_proto::remote_cua::{CuaRpcOp, CuaRpcReq, CuaTargets};
    let config = DriverConfig { binary: None, socket: "/nowhere/d.sock".into(), run_dir: "/nowhere".into(), host_bundle_id: None, home: "/nowhere/home".into() };
    let runtime = CuaRuntime::with_waits(config, Arc::new(super::os_permissions::NoProbe), CallWaits::default());
    let recorded = Arc::new(Recorded::default());
    runtime.set_host(Arc::new(Host(recorded.clone())));
    runtime.set_hub_speaks(true).await;
    let mut other = this_machine();
    other.name = "other-mac".into();
    runtime.set_remote_targets(CuaTargets { targets: vec![other], this: None });
    let asked = || -> Vec<CuaRpcReq> {
        std::mem::take(&mut *recorded.frames.lock().unwrap())
            .into_iter()
            .filter_map(|frame| match frame {
                pill_proto::wire::NodeFrame::CuaRpcReq(req) => Some(req),
                _ => None,
            })
            .collect()
    };
    let to = |machine: Option<&str>| match machine {
        Some(machine) => json!({ "name": "click", "arguments": { "x": 1, "machine": machine } }),
        None => json!({ "name": "click", "arguments": { "x": 1 } }),
    };

    let (confined, cloud) = (thread(1), thread(2));
    for why in ["This thread runs in an Isolated VM", "This thread only reads"] {
        for refused in [&recorded.refused, &recorded.refused_everywhere] {
            refused.lock().unwrap().insert(confined.clone(), why.to_owned());
        }
        for machine in [None, Some("other-mac")] {
            let refused = runtime.route_call(&confined, to(machine)).await;
            assert_eq!((refused["isError"].as_bool(), text(&refused).as_str()), (Some(true), why), "{machine:?}");
        }
        assert_eq!(runtime.listed_tools(&confined).await, Ok(Vec::new()));
        assert_eq!(asked(), Vec::new(), "{why}: the hub was asked");
    }

    recorded.refused.lock().unwrap().insert(cloud.clone(), crate::node::IN_SANDBOX.to_owned());
    for machine in [None, Some("other-mac")] {
        let sent = runtime.route_call(&cloud, to(machine)).await;
        assert!(text(&sent).contains("the link to the hub is down"), "{sent}");
        let [req] = asked().try_into().expect("one call sent on");
        assert_eq!((req.thread, req.target.as_deref()), (cloud.clone(), machine));
        assert_eq!(req.op, CuaRpcOp::Call { name: "click".into(), arguments: json!({ "x": 1 }) });
    }
    runtime.listed_tools(&cloud).await.expect_err("the link is down");
    let [req] = asked().try_into().expect("the list asked for");
    assert_eq!(req.op, CuaRpcOp::ListTools);

    // Listed for a cloud thread, the tools kept are still none of a confined
    // one's.
    runtime.remote.keep_tools(&[json!({ "name": "click", "inputSchema": { "type": "object" } })]);
    assert_eq!(runtime.listed_tools(&cloud).await.unwrap().len(), 1);
    assert_eq!(runtime.listed_tools(&confined).await, Ok(Vec::new()));
}

/// Each thread's calls run in its own driver session (one the agent names
/// kept apart under it); a thread that lets go has its sessions ended; the
/// cursor setting is applied in each session of each new daemon.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_thread_drives_in_its_own_session_ended_when_it_lets_go() {
    let Some(mock) = Mock::new("sessions") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.apply_settings(ComputerUseSettings { cursor_highlight: false, ..ComputerUseSettings::default() }).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2, "session": "Thread-2's!" } })).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await;
    let ulid = thread(1).as_str().trim_start_matches("thr_").to_ascii_lowercase();
    let own = format!("pill-{ulid}-1");
    let named = super::session_for(&thread(1), 1, Some("Thread-2's!"));
    assert_eq!(named, format!("{own}-thread-2-s"), "a session the agent names stays under the hold's");
    assert_eq!(super::session_for(&thread(1), 1, None), own);
    assert_ne!(own, super::session_for(&thread(2), 1, None));
    let clicks = |mock: &Mock| -> Vec<String> { mock.calls_with().iter().filter(|call| call["name"] == "click").map(|call| call["arguments"]["session"].as_str().unwrap().to_owned()).collect() };
    assert_eq!(clicks(&mock), [named.clone(), own.clone()]);
    let cursors: Vec<Value> = mock.calls_with().into_iter().filter(|call| call["name"] == "set_agent_cursor").collect();
    assert_eq!(cursors.len(), 2, "once for each session: {cursors:?}");
    assert!(cursors.iter().all(|call| call["arguments"]["enabled"] == false));

    // A new daemon comes up with the driver's default: applied again.
    runtime.control(CuaControl::Restart).await.unwrap();
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await;
    assert_eq!(mock.calls_with().into_iter().filter(|call| call["name"] == "set_agent_cursor").count(), 3);
    assert!(locked(&runtime.cursor_set).iter().all(|(of, _)| *of == runtime.supervisor.generation()), "a past daemon's sessions are forgotten");

    // It lets go: its sessions are ended in the driver.
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    runtime.end_sessions().await;
    let ended = |mock: &Mock| -> Vec<String> { mock.calls_with().iter().filter(|call| call["name"] == "end_session").map(|call| call["arguments"]["session"].as_str().unwrap().to_owned()).collect() };
    assert_eq!(ended(&mock), std::slice::from_ref(&own), "its sessions of this daemon");

    // Its next turn takes the desktop again, in a new session: the driver,
    // which refuses an ended one for good, takes its calls.
    recorded.running.lock().unwrap().insert(thread(1));
    let again = runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 3, "y": 4 } })).await;
    assert_eq!(text(&again), "click done", "{again}");
    let second = clicks(&mock).last().cloned().unwrap();
    assert!(second.starts_with(&format!("pill-{ulid}-")) && second != own, "a new hold's session: {second}");

    // Let go and taken again before the sweep ends the last hold's session:
    // only that one is ended, never the one in use now.
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    recorded.running.lock().unwrap().insert(thread(1));
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 5, "y": 6 } })).await), "click done");
    let third = clicks(&mock).last().cloned().unwrap();
    assert_ne!(third, second);
    runtime.end_sessions().await;
    assert_eq!(ended(&mock), [own, second], "the last hold's, not the live one");
    let still = runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 7, "y": 8 } })).await;
    assert_eq!(text(&still), "click done", "the live session was never ended: {still}");
    assert_eq!(clicks(&mock).last(), Some(&third));
}

/// A call's sessions, and each drag's of a parallel drag, are put under the
/// thread's hold; every one is named once, the call's own first. Drags that
/// would share one session (one pointer in the driver) are refused, and the
/// arguments left as they were.
#[test]
fn every_session_a_call_names_is_put_under_the_threads_hold() {
    let own = super::session_for(&thread(1), 3, None);
    let named = super::session_for(&thread(1), 3, Some("Mine"));

    // One tool: the call's own session, named or not.
    let mut click = json!({ "x": 1, "y": 2 });
    assert_eq!(super::rewrite_sessions("click", &thread(1), 3, &mut click), Ok(vec![own.clone()]));
    assert_eq!(click, json!({ "x": 1, "y": 2, "session": own }));
    let mut click = json!({ "x": 1, "session": "Mine" });
    assert_eq!(super::rewrite_sessions("click", &thread(1), 3, &mut click), Ok(vec![named.clone()]));
    assert_eq!(click["session"], json!(named));
    // A call whose arguments are not an object is left as it is.
    let mut odd = json!(["x"]);
    assert_eq!(super::rewrite_sessions("click", &thread(1), 3, &mut odd), Ok(vec![own.clone()]));
    assert_eq!(odd, json!(["x"]));

    // A parallel drag with distinct labels: each drag's session too, under
    // the hold's, each named once; what is not a drag is left alone.
    let mut drags = json!({ "drags": [
        { "from_x": 0, "to_x": 1, "session": "Left Hand" },
        { "from_x": 2, "to_x": 3, "session": " right " },
        { "from_x": 1, "to_x": 2, "session": "thr_01OTHERTHREAD-1" },
        "not a drag",
    ] });
    let left = super::session_for(&thread(1), 3, Some("Left Hand"));
    let right = super::session_for(&thread(1), 3, Some("right"));
    let other = super::session_for(&thread(1), 3, Some("thr_01OTHERTHREAD-1"));
    assert_eq!(super::rewrite_sessions(" Parallel_Mouse_Drag ", &thread(1), 3, &mut drags), Ok(vec![own.clone(), left.clone(), right.clone(), other.clone()]));
    let got: Vec<Value> = drags["drags"].as_array().unwrap().iter().map(|drag| drag.get("session").cloned().unwrap_or(Value::Null)).collect();
    assert_eq!(got, [json!(left), json!(right), json!(other), Value::Null]);
    assert_eq!(drags["session"], json!(own));
    assert!(other.starts_with(&own), "a drag naming another thread's session stays under this hold's: {other}");
    assert_eq!(drags["drags"][3], json!("not a drag"));
    // The call's own named session and a drag's of the same label: named once.
    let mut same = json!({ "session": "Mine", "drags": [{ "session": "mine" }, { "session": "other" }] });
    let other = super::session_for(&thread(1), 3, Some("other"));
    assert_eq!(super::rewrite_sessions("parallel_mouse_drag", &thread(1), 3, &mut same), Ok(vec![named.clone(), other]));

    // Refused, the arguments untouched: a label missing, empty or not a
    // string; labels that become one session (case, punctuation, letters
    // outside ASCII, the same first 24 characters); too many drags.
    let refused = |drags: Value, why: &str| {
        let mut args = json!({ "drags": drags });
        let before = args.clone();
        let got = super::rewrite_sessions("parallel_mouse_drag", &thread(1), 3, &mut args);
        let err = got.expect_err(&format!("refused: {before}"));
        assert!(err.contains(why), "{err}");
        assert_eq!(args, before, "nothing is changed when refused");
    };
    let needs = "requires a non-empty session label";
    let distinct = "needs its own session label";
    refused(json!([{ "from_x": 0 }, { "from_x": 1 }]), needs);
    refused(json!([{ "session": "a" }, { "from_x": 1 }]), needs);
    refused(json!([{ "session": "a" }, { "session": "   " }]), needs);
    refused(json!([{ "session": "a" }, { "session": 42 }]), needs);
    refused(json!([{ "session": "Left Hand" }, { "session": "left hand" }]), distinct);
    refused(json!([{ "session": "drag_1" }, { "session": "drag-1" }]), distinct);
    refused(json!([{ "session": "左" }, { "session": "右" }]), distinct);
    refused(json!([{ "session": "a" }, { "session": "!!!" }]), distinct);
    refused(json!([{ "session": "drawing-session-finger-01" }, { "session": "drawing-session-finger-02" }]), distinct);
    let many: Vec<Value> = (0..=super::MAX_PARALLEL_DRAGS).map(|i| json!({ "session": format!("d{i}") })).collect();
    refused(json!(many), "at most 16 drags");
    let mut sixteen = json!({ "drags": (0..super::MAX_PARALLEL_DRAGS).map(|i| json!({ "session": format!("d{i}") })).collect::<Vec<_>>() });
    assert_eq!(super::rewrite_sessions("parallel_mouse_drag", &thread(1), 3, &mut sixteen).map(|sessions| sessions.len()), Ok(17), "16 drags are taken");

    // A label said back is held to 40 characters, on one line.
    let long = format!("{}\nmore", "a".repeat(30) + &"b".repeat(30));
    let err = super::rewrite_sessions("parallel_mouse_drag", &thread(1), 3, &mut json!({ "drags": [{ "session": long }, { "session": long }] })).expect_err("one session twice");
    let said = format!("\"{}{}…\"", "a".repeat(30), "b".repeat(10));
    assert!(err.contains(&said), "{err}");
    assert!(!err.contains('\n') && !err.contains("more"), "{err}");
    assert_eq!(super::echoed_label("  short  label "), "short label");

    // A packed tool refuses an argument it does not know: nothing is added
    // to its own, and it has no session to end.
    for (tool, args) in [("apps", json!({ "select": 42 })), ("computer", json!({})), (" Browser ", json!({ "steps": [{ "eval": "1" }] })), ("computer", json!({ "session": "Mine" }))] {
        let mut sent = args.clone();
        assert_eq!(super::rewrite_sessions(tool, &thread(1), 3, &mut sent), Ok(Vec::new()), "{tool}");
        assert_eq!(sent, args, "{tool}");
    }

    // Another tool's `drags` are not sessions of its own.
    let mut not_parallel = json!({ "drags": [{ "session": "x" }, {}] });
    assert_eq!(super::rewrite_sessions("mouse_drag", &thread(1), 3, &mut not_parallel), Ok(vec![own.clone()]));
    assert_eq!(not_parallel["drags"][0]["session"], json!("x"));
}

/// A parallel drag's sessions are the thread's: each gets the cursor
/// setting, and each is ended when the thread lets go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parallel_drags_sessions_are_ended_when_the_thread_lets_go() {
    let Some(mock) = Mock::new("parallel-drag") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    // Drags that would share a session, or that name none, never reach the
    // driver: the call is refused with why.
    for drags in [
        json!([{ "from_x": 0 }, { "from_x": 1 }]),
        json!([{ "session": "Left Hand" }, { "session": "left hand" }]),
        json!([{ "session": "drag_1" }, { "session": "drag-1" }]),
        json!([{ "session": "左" }, { "session": "右" }]),
        json!((0..=super::MAX_PARALLEL_DRAGS).map(|i| json!({ "session": format!("d{i}") })).collect::<Vec<_>>()),
    ] {
        let refused = runtime.call(&thread(1), json!({ "name": "parallel_mouse_drag", "arguments": { "drags": drags } })).await;
        assert_eq!(refused["isError"], json!(true), "{refused}");
        assert!(text(&refused).contains("parallel_mouse_drag"), "says why: {refused}");
    }
    assert!(!mock.calls_with().iter().any(|call| call["name"] == "parallel_mouse_drag"), "no refused drag reached the driver");
    // A malformed call is the agent's to fix: refused before it waits for
    // the desktop, and never said as a failed step, least of all as
    // computer use being off (which would offer to turn it on).
    assert_eq!(runtime.lease.holder(), None, "refused before the desktop was taken");
    assert!(failures_of(&recorded, &thread(1)).is_empty(), "no failed step, no `disabled` card: {:?}", failures_of(&recorded, &thread(1)));
    let done = runtime
        .call(&thread(1), json!({ "name": "parallel_mouse_drag", "arguments": { "drags": [
            { "from": [0, 0], "to": [1, 1], "session": "a" },
            { "from": [2, 2], "to": [3, 3], "session": "b" },
            { "from": [4, 4], "to": [5, 5], "session": "C" },
        ] } }))
        .await;
    assert_eq!(text(&done), "parallel_mouse_drag done", "{done}");
    let ulid = thread(1).as_str().trim_start_matches("thr_").to_ascii_lowercase();
    let own = format!("pill-{ulid}-1");
    let (a, b, c) = (format!("{own}-a"), format!("{own}-b"), format!("{own}-c"));
    let sent: Vec<Value> = mock.calls_with().into_iter().filter(|call| call["name"] == "parallel_mouse_drag").collect();
    assert_eq!(sent.len(), 1);
    let drag_sessions: Vec<&str> = sent[0]["arguments"]["drags"].as_array().unwrap().iter().map(|drag| drag["session"].as_str().unwrap()).collect();
    assert_eq!(drag_sessions, [a.as_str(), b.as_str(), c.as_str()]);
    let mut cursors: Vec<String> = mock.calls_with().iter().filter(|call| call["name"] == "set_agent_cursor").map(|call| call["arguments"]["session"].as_str().unwrap().to_owned()).collect();
    cursors.sort();
    let mut want = vec![own.clone(), a.clone(), b.clone(), c.clone()];
    want.sort();
    assert_eq!(cursors, want, "the cursor setting in each session, once");

    // It lets go: every one of them is queued, then ended in the driver.
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    let queued: std::collections::BTreeSet<String> = locked(&runtime.to_end).iter().map(|(_, session)| session.clone()).collect();
    assert_eq!(queued, want.iter().cloned().collect(), "each nested session is queued to end");
    runtime.end_sessions().await;
    let mut ended: Vec<String> = mock.calls_with().iter().filter(|call| call["name"] == "end_session").map(|call| call["arguments"]["session"].as_str().unwrap().to_owned()).collect();
    ended.sort();
    assert_eq!(ended, want, "every session the parallel drag ran in");
}

/// Another thread holding the desktop doesn't keep a malformed parallel
/// drag waiting: it is refused at once, never queued behind the holder,
/// and never said as a failed step.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_malformed_parallel_drag_is_refused_without_waiting_for_the_desktop() {
    let Some(mock) = Mock::new("parallel-drag-busy") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    recorded.running.lock().unwrap().insert(thread(2));
    assert_eq!(text(&runtime.call(&thread(2), json!({ "name": "click", "arguments": { "x": 1, "y": 1 } })).await), "click done");
    assert_eq!(runtime.lease.holder(), Some(thread(2)));
    let malformed = json!({ "name": "parallel_mouse_drag", "arguments": { "drags": [{ "session": "x" }, { "session": "X" }] } });
    let refused = tokio::time::timeout(std::time::Duration::from_secs(5), runtime.call(&thread(1), malformed)).await.expect("refused at once, not queued behind the holder");
    assert_eq!(refused["isError"], json!(true), "{refused}");
    assert!(text(&refused).contains("needs its own session label"), "says why: {refused}");
    assert!(runtime.lease.summary().queued.is_empty(), "never queued");
    assert_eq!(runtime.lease.holder(), Some(thread(2)), "the holder keeps the desktop");
    assert!(failures_of(&recorded, &thread(1)).is_empty(), "no failed step, no `disabled` card");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_drivers_tools_are_listed_as_it_lists_them_and_kept() {
    let Some(mock) = Mock::new("list") else { return };
    let (runtime, _) = runtime(&mock).await;
    let names = |tools: Vec<Value>| tools.iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(names(runtime.list_tools().await.unwrap()), ["click", "type_text", "get_desktop_state", "health_report", "check_permissions", "slow"], "installs, update checks, the driver's config and other threads' sessions are withheld, however spelled");
    runtime.supervisor.stop().await;
    let fresh = CuaRuntime::new(mock.config());
    fresh.set_hub_speaks(true).await;
    assert_eq!(names(fresh.list_tools().await.unwrap()).len(), 6, "kept from the last listing");
    assert_eq!(mock.serves().len(), 1, "a harness's start does not start the daemon again");
    for tool in ["install_extension", " Install_FFmpeg ", "CHECK_FOR_UPDATE", "set_config", "List_Sessions"] {
        let refused = fresh.call(&thread(1), json!({ "name": tool, "arguments": { "name": "perception" } })).await;
        assert_eq!(refused["isError"], true, "{tool}: a withheld tool is never passed on");
    }
    assert!(!mock.calls().iter().any(|call| super::withheld(call)), "{:?}", mock.calls());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calls_take_the_desktop_in_turn_and_are_said_to_their_own_thread_alone() {
    let Some(mock) = Mock::new("lease") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2, "app_name": "Safari" } })).await), "click done");
    assert_eq!(runtime.lease.holder(), Some(thread(1)));
    assert_eq!(leases_of(&recorded, &thread(1)), [CuaLeaseState::Active]);
    assert_eq!(actions_of(&recorded, &thread(1)), [("click".to_owned(), CuaActionStatus::Running), ("click".to_owned(), CuaActionStatus::Completed)]);

    // Thread 2 waits while thread 1 holds the desktop.
    let second = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.call(&thread(2), json!({ "name": "type_text", "arguments": { "text": "hi" } })).await })
    };
    for _ in 0..200 {
        if !runtime.lease.summary().queued.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(runtime.lease.summary().queued, [thread(2)]);
    assert_eq!(leases_of(&recorded, &thread(2)), [CuaLeaseState::Queued { position: 1, holder_thread_id: thread(1) }]);
    assert!(actions_of(&recorded, &thread(2)).is_empty(), "nothing done while it waits");

    // Thread 1's turn ends: the desktop is thread 2's.
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    assert_eq!(text(&second.await.unwrap()), "type_text done");
    assert_eq!(leases_of(&recorded, &thread(1)), [CuaLeaseState::Active, CuaLeaseState::Released]);
    assert_eq!(leases_of(&recorded, &thread(2)), [CuaLeaseState::Queued { position: 1, holder_thread_id: thread(1) }, CuaLeaseState::Active]);
    // Each hold is said again in one place: one key for each thread's hold.
    let keys: HashSet<(ThreadId, String)> = recorded.entries.lock().unwrap().iter().filter(|(_, key, _, _)| key.starts_with("cua_lease:")).map(|(thread, key, _, _)| (thread.clone(), key.clone())).collect();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys.iter().map(|(_, key)| key).collect::<HashSet<_>>().len(), 2, "no thread's key is another's");

    // A thread whose turn has ended can call nothing.
    let ended = runtime.call(&thread(1), json!({ "name": "click" })).await;
    assert!(text(&ended).contains("turn has ended"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_frames_go_to_the_holder_alone() {
    let Some(mock) = Mock::new("pip") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.call(&thread(1), json!({ "name": "type_text", "arguments": { "text": "hunter2", "app_name": "Safari" } })).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await;
    // Nobody has the thread open: no frame is even taken.
    assert!(!runtime.take_frame(&thread(1)).await, "nobody watches");
    assert!(!mock.calls().contains(&"get_desktop_state".to_owned()), "nothing captured for nobody");
    runtime.set_watched([thread(1), thread(2)]);
    assert!(runtime.take_frame(&thread(1)).await);
    assert!(!runtime.take_frame(&thread(2)).await, "never a frame for a thread that does not hold the desktop");
    let pips = recorded.pips.lock().unwrap().clone();
    assert_eq!(pips.len(), 1);
    let frame = &pips[0];
    assert_eq!(frame.thread_id, thread(1));
    assert_eq!((frame.width, frame.height, frame.seq), (640, 400, 1));
    assert_eq!(frame.last_action_label.as_deref(), Some("Clicked"), "never its pixels (runtime ask 14)");
    assert_eq!(frame.active_app.as_deref(), Some("Safari"));
    assert!(mock.calls().iter().filter(|call| *call == "get_desktop_state").count() >= 1);
    assert!(!serde_json::to_string(&*recorded.entries.lock().unwrap()).unwrap().contains("hunter2"), "what was typed is never kept");

    // Thread 2 drives next: its frames carry nothing of thread 1's.
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    runtime.call(&thread(2), json!({ "name": "get_window_state", "arguments": {} })).await;
    assert!(runtime.take_frame(&thread(2)).await);
    let last = recorded.pips.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last.thread_id, thread(2));
    assert_eq!(last.active_app, None, "not thread 1's app");
    assert_eq!(last.last_action_label.as_deref(), Some("Read the window"));
    assert_eq!(last.seq, 1, "its own count");
    recorded.running.lock().unwrap().insert(thread(1));

    // Off, no frame is taken however often it is due.
    runtime.apply_settings(ComputerUseSettings { pip_enabled: false, ..ComputerUseSettings::default() }).await;
    assert!(!runtime.take_frame(&thread(2)).await);
    let before = recorded.pips.lock().unwrap().len();
    runtime.pip_wake.notify_one();
    tokio::time::timeout(Duration::from_secs(2), runtime.pip_once()).await.unwrap();
    assert_eq!(recorded.pips.lock().unwrap().len(), before);
}

/// What cua-driver 0.87.0 says on Linux and Windows of a window that closed or
/// is another process's now, with no code.
const GONE_ON_LINUX: &str = "Window target pid 9100, window_id 91 is stale or no longer running; refresh list_windows.";
const GONE_ON_WINDOWS: &str = "No window with window_id 91 exists. Call `list_windows({\"pid\": 9100})` for candidates.";
const TAKEN_ON_WINDOWS: &str = "window_id 91 belongs to pid 9101, not pid 9100. Call `list_windows({\"pid\": 9100})` to get this pid's own windows.";

#[test]
fn a_window_gone_is_told_from_one_not_drawn_now() {
    for said in ["window_id_not_found: no window 7", "{\"code\":\"WINDOW_OWNER_PID_MISMATCH\",\"owner_pid\":12}", "Window not found", "no such window 3", GONE_ON_LINUX, GONE_ON_WINDOWS, TAKEN_ON_WINDOWS] {
        assert!(super::window_gone(said), "{said}");
    }
    for said in ["px_capture_unavailable: window 7 is minimized", "timed out", "", "window screenshot failed for window 91: BadMatch", "This belongs to pid 12."] {
        assert!(!super::window_gone(said), "{said}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_frames_follow_the_window_the_agent_works_in() {
    let Some(mock) = Mock::new("pip-window") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let target = |runtime: &Arc<CuaRuntime>| locked(&runtime.pip).threads.get(&thread(1)).and_then(|of| of.target);
    let window_reads = |mock: &Mock| mock.calls_with().into_iter().filter(|call| call["name"] == "get_window_state" && call["arguments"]["display_only"] == true).collect::<Vec<_>>();

    // A click in a window behind the person's own: its frames are that
    // window's, drawn by the OS, never the front desktop.
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "pid": 4242, "window_id": 77, "x": 1, "y": 2 } })).await;
    assert_eq!(target(&runtime), Some((4242, 77)));
    runtime.set_watched([thread(1)]);
    assert!(runtime.take_frame(&thread(1)).await);
    let frame = recorded.pips.lock().unwrap().last().cloned().unwrap();
    assert_eq!((frame.mime_type.as_str(), frame.width, frame.height), ("image/jpeg", 800, 480), "the picture's own size, not the window's points");
    let read = window_reads(&mock).last().cloned().unwrap();
    assert_eq!(read["arguments"], json!({ "pid": 4242, "window_id": 77, "include_accessibility_tree": false, "display_only": true, "screenshot_format": "jpeg", "max_image_dimension": 960 }), "pixels only: the agent's snapshot and tokens stay");
    assert!(!mock.calls().contains(&"get_desktop_state".to_owned()), "never the person's desktop while the agent works in a window");

    // The window closes: the frame is the desktop's, and the window is
    // forgotten so the next frame asks for it no more.
    std::fs::write(mock.dir.join("log/closed-77"), "").unwrap();
    assert!(runtime.take_frame(&thread(1)).await);
    let frame = recorded.pips.lock().unwrap().last().cloned().unwrap();
    assert_eq!((frame.mime_type.as_str(), frame.width, frame.height), ("image/png", 640, 400));
    assert_eq!(target(&runtime), None);
    let reads = window_reads(&mock).len();
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(window_reads(&mock).len(), reads, "a closed window is not asked for again");

    // A batch that names its window by app: the result says which.
    runtime.call(&thread(1), json!({ "name": "run_steps", "arguments": { "steps": [{ "click": { "app": "Notes", "role": "button", "name": "New" } }] } })).await;
    assert_eq!(target(&runtime), Some((5150, 9)));
    assert_eq!(locked(&runtime.pip).threads.get(&thread(1)).and_then(|of| of.app.clone()).as_deref(), Some("Notes"));
    // A read of another window moves the frames there.
    runtime.call(&thread(1), json!({ "name": "get_window_state", "arguments": { "pid": 31, "window_id": 12 } })).await;
    assert_eq!(target(&runtime), Some((31, 12)));
    let app = |runtime: &Arc<CuaRuntime>| locked(&runtime.pip).threads.get(&thread(1)).and_then(|of| of.app.clone());
    assert_eq!(app(&runtime), None, "another window that names no app: the head never names Notes over it");
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "app": "Safari", "pid": 31, "window_id": 12, "x": 1, "y": 1 } })).await;
    assert_eq!(app(&runtime).as_deref(), Some("Safari"));
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "pid": 31, "window_id": 12, "x": 2, "y": 2 } })).await;
    assert_eq!(app(&runtime).as_deref(), Some("Safari"), "the same window keeps the app it was named by");

    // A window the OS cannot draw now (minimized, hidden): the desktop's
    // frame this time, and the window is kept for when it can.
    std::fs::write(mock.dir.join("log/hidden-12"), "").unwrap();
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(recorded.pips.lock().unwrap().last().map(|frame| frame.mime_type.clone()).as_deref(), Some("image/png"));
    assert_eq!(target(&runtime), Some((31, 12)));
    std::fs::remove_file(mock.dir.join("log/hidden-12")).unwrap();
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(recorded.pips.lock().unwrap().last().map(|frame| frame.mime_type.clone()).as_deref(), Some("image/jpeg"), "the window again once it is drawn");
    // Its id now another process's: forgotten, as a closed one is.
    std::fs::write(mock.dir.join("log/moved-12"), "").unwrap();
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(target(&runtime), None);
    std::fs::remove_file(mock.dir.join("log/moved-12")).unwrap();
    runtime.call(&thread(1), json!({ "name": "get_window_state", "arguments": { "pid": 31, "window_id": 12 } })).await;
    assert_eq!(target(&runtime), Some((31, 12)));
    // A failed call says nothing of where the agent is.
    runtime.call(&thread(1), json!({ "name": "fail", "arguments": { "pid": 1, "window_id": 2 } })).await;
    assert_eq!(target(&runtime), Some((31, 12)));
    // The agent looks at the whole desktop: the frames are the desktop's.
    runtime.call(&thread(1), json!({ "name": "get_desktop_state", "arguments": {} })).await;
    assert_eq!(target(&runtime), None);
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "pid": 31, "window_id": 12, "x": 1, "y": 1 } })).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "scope": "desktop", "x": 5, "y": 5 } })).await;
    assert_eq!(target(&runtime), None, "a desktop click is the desktop's");

    // The hold ends: nothing of its window is kept.
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "pid": 31, "window_id": 12, "x": 1, "y": 1 } })).await;
    assert_eq!(target(&runtime), Some((31, 12)));
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    assert_eq!(target(&runtime), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turning_live_frames_back_on_shows_the_holder_at_once() {
    let Some(mock) = Mock::new("pip-wake") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await;
    runtime.set_watched([thread(1)]);
    // A stored wake answers at once; nothing stored, the zero wait runs out.
    let woken = |runtime: &Arc<CuaRuntime>| {
        let runtime = runtime.clone();
        async move { tokio::time::timeout(Duration::ZERO, runtime.pip_wake.notified()).await.is_ok() }
    };
    // The holder is idle: its last action's run of frames is over.
    let idle = |runtime: &Arc<CuaRuntime>| {
        let mut pip = locked(&runtime.pip);
        pip.threads.get_mut(&thread(1)).unwrap().active_until = None;
        pip.last_frame = None;
    };
    let active = |runtime: &Arc<CuaRuntime>| locked(&runtime.pip).threads.get(&thread(1)).and_then(|of| of.active_until).is_some_and(|until| tokio::time::Instant::now() < until);
    let off = ComputerUseSettings { pip_enabled: false, ..ComputerUseSettings::default() };
    let on = ComputerUseSettings::default();

    // Off, then on: a wake is stored and the holder's frames run again.
    runtime.apply_settings(off).await;
    woken(&runtime).await;
    idle(&runtime);
    runtime.apply_settings(on).await;
    assert!(active(&runtime), "the holder's frames run again");
    assert!(woken(&runtime).await, "the frame loop is woken at once");

    // The same settings again wake nothing.
    idle(&runtime);
    runtime.apply_settings(on).await;
    assert!(!woken(&runtime).await, "nothing changed, nothing woken");
    assert!(!active(&runtime));

    // Off and on again, and the next turn of the frame loop takes a fresh frame without a new action.
    runtime.apply_settings(off).await;
    woken(&runtime).await;
    idle(&runtime);
    let before = recorded.pips.lock().unwrap().len();
    runtime.apply_settings(on).await;
    tokio::time::timeout(Duration::from_secs(3), runtime.pip_once()).await.unwrap();
    let pips = recorded.pips.lock().unwrap().clone();
    assert_eq!(pips.len(), before + 1, "a fresh frame at once");
    assert_eq!(pips.last().unwrap().thread_id, thread(1));

    // A new rate while frames stream wakes the loop, even for a holder whose last run of frames is over, and starts
    // another run; a screen that does not have the holder open is never woken for.
    woken(&runtime).await;
    idle(&runtime);
    runtime.apply_settings(ComputerUseSettings { pip_fps: on.pip_fps % 5 + 1, ..on }).await;
    assert!(woken(&runtime).await, "a new rate is taken at once");
    assert!(active(&runtime));
    runtime.set_watched([thread(2)]);
    idle(&runtime);
    runtime.apply_settings(off).await;
    runtime.apply_settings(on).await;
    assert!(!woken(&runtime).await, "nobody watches the holder");
    assert!(!active(&runtime));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_member_stops_a_threads_computer_use_mid_call() {
    let Some(mock) = Mock::new("stop") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let slow = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.call(&thread(1), json!({ "name": "slow" })).await })
    };
    for _ in 0..300 {
        if actions_of(&recorded, &thread(1)).iter().any(|(_, status)| *status == CuaActionStatus::Running) && mock.calls().contains(&"slow".to_owned()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    runtime.control(CuaControl::StopThread { thread: thread(1) }).await.unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), slow).await.expect("stopped at once").unwrap();
    assert_eq!(result["isError"], true);
    assert!(text(&result).contains("stopped"));
    assert_eq!(actions_of(&recorded, &thread(1)).last().unwrap().1, CuaActionStatus::Stopped);
    assert_eq!(leases_of(&recorded, &thread(1)).last().unwrap(), &CuaLeaseState::StoppedByUser);
    assert_eq!(runtime.lease.holder(), None);
    assert!(leases_of(&recorded, &thread(2)).is_empty() && actions_of(&recorded, &thread(2)).is_empty(), "another thread is told nothing");

    // Stopped for the rest of its turn: a retry is refused, and the desktop
    // is not taken again.
    let again = runtime.call(&thread(1), json!({ "name": "click" })).await;
    assert!(text(&again).contains("stopped this thread's computer use for this turn"), "{again}");
    assert_eq!(runtime.lease.holder(), None);
    // Its next turn may use it again.
    recorded.turns.lock().unwrap().insert(thread(1), 2);
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click" })).await), "click done");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harnesses_session_speaks_the_tool_protocol() {
    let Some(mock) = Mock::new("session") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let (harness, node_side) = tokio::io::duplex(1 << 20);
    let (read, write) = tokio::io::split(node_side);
    let serving = tokio::spawn(runtime.clone().session(thread(1), tokio::io::BufReader::new(read), write));
    let (harness_read, mut harness_write) = tokio::io::split(harness);
    let mut lines = tokio::io::AsyncBufReadExt::lines(tokio::io::BufReader::new(harness_read));
    use tokio::io::AsyncWriteExt;
    macro_rules! ask {
        ($message:expr) => {{
            let message: Value = $message;
            harness_write.write_all(format!("{message}\n").as_bytes()).await.unwrap();
            let line = tokio::time::timeout(Duration::from_secs(10), lines.next_line()).await.unwrap().unwrap().unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        }};
    }
    let init = ask!(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }));
    assert_eq!(init["result"]["serverInfo"]["name"], "pill_cua");
    assert_eq!(init["result"]["instructions"], INSTRUCTIONS);
    let list = ask!(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);
    let call = ask!(json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "click", "arguments": {} } }));
    assert_eq!(call["id"], 3);
    assert_eq!(text(&call["result"]), "click done");
    assert_eq!(actions_of(&recorded, &thread(1)).len(), 2);
    drop(harness_write);
    let _ = tokio::time::timeout(Duration::from_secs(5), serving).await;
}

#[test]
fn a_missing_driver_is_never_offered() {
    let config = DriverConfig { binary: None, socket: Path::new("/nowhere/d.sock").into(), run_dir: "/nowhere".into(), host_bundle_id: None, home: "/nowhere/home".into() };
    let runtime = CuaRuntime::new(config);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(runtime.set_hub_speaks(true));
    assert!(!runtime.offered());
    assert!(!runtime.status().available);
    // An older hub: nothing is offered even with the driver.
    let Some(mock) = Mock::new("old-hub") else { return };
    let runtime = CuaRuntime::new(mock.config());
    assert!(!runtime.offered(), "not before the hub says it speaks computer use");
}

/// A probe whose answer a test sets, and which writes down each press.
#[derive(Default)]
struct Switch {
    facts: Mutex<super::os_permissions::Facts>,
    /// Each look, whether the member asked for it.
    looks: Mutex<Vec<bool>>,
    opened: Mutex<Vec<String>>,
    requested: Mutex<Vec<String>>,
}

impl super::os_permissions::OsPermissionProbe for Arc<Switch> {
    fn probe(&self, asked: bool) -> super::os_permissions::Facts {
        self.looks.lock().unwrap().push(asked);
        self.facts.lock().unwrap().clone()
    }
    fn open_settings(&self, permission: &str) -> Result<(), String> {
        self.opened.lock().unwrap().push(permission.to_owned());
        Ok(())
    }
    fn request(&self, permission: &str) -> Result<super::os_permissions::Asked, String> {
        self.requested.lock().unwrap().push(permission.to_owned());
        Ok(super::os_permissions::Asked::Done)
    }
    fn host_app_name(&self) -> Option<String> {
        Some("Pill Node".into())
    }
}

fn mac_facts(screen_recording: bool) -> super::os_permissions::Facts {
    super::os_permissions::Facts::Macos(super::os_permissions::MacFacts {
        accessibility: Some(true),
        screen_recording: Some(screen_recording),
        automation: super::os_permissions::AutomationFact::NotAsked,
        full_disk_access: Some(false),
        ..super::os_permissions::MacFacts::default()
    })
}

async fn runtime_with(mock: &Mock, switch: &Arc<Switch>) -> (Arc<CuaRuntime>, Arc<Recorded>) {
    let recorded = Arc::new(Recorded::default());
    let runtime = CuaRuntime::with_probe(mock.config(), Arc::new(switch.clone()));
    runtime.set_host(Arc::new(Host(recorded.clone())));
    runtime.set_hub_speaks(true).await;
    recorded.running.lock().unwrap().extend([thread(1), thread(2)]);
    recorded.turns.lock().unwrap().extend([(thread(1), 1), (thread(2), 1)]);
    (runtime, recorded)
}

fn state_of(status: &ComputerUseStatus, name: &str) -> pill_proto::cua::CuaPermissionState {
    status.permissions.get(name).unwrap_or_else(|| panic!("no {name}: {:?}", status.permissions)).state
}

/// The permissions are told to the hub whether or not computer use is on,
/// and with no driver running: access can be granted first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn permissions_are_reported_while_off_and_with_no_driver() {
    let Some(mock) = Mock::new("perms-off") else { return };
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(false);
    let (runtime, recorded) = runtime_with(&mock, &switch).await;
    runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await;
    runtime.control(CuaControl::Refresh).await.unwrap();
    assert!(mock.serves().is_empty(), "a fresh look never starts the driver");
    let said = recorded.statuses.lock().unwrap().last().cloned().expect("told to the hub");
    assert_eq!(said.host_app_name.as_deref(), Some("Pill Node"));
    assert_eq!(said.permissions.source.as_deref(), Some("native"));
    assert_eq!(state_of(&said, "screen_recording"), pill_proto::cua::CuaPermissionState::Denied);
    assert!(said.permissions.get("full_disk_access").is_some_and(|fda| !fda.required));
    // A grant is told by itself, with no press.
    *switch.facts.lock().unwrap() = mac_facts(true);
    runtime.refresh_permissions(false).await;
    let said = recorded.statuses.lock().unwrap().last().cloned().unwrap();
    assert_eq!(state_of(&said, "screen_recording"), pill_proto::cua::CuaPermissionState::Granted, "no driver runs: nothing to restart");
    assert!(said.permissions.all_required_granted());

    // The member's presses reach the probe, only for a row that has them.
    runtime.control(CuaControl::OpenPermissionSettings { permission: "accessibility".into() }).await.unwrap();
    runtime.control(CuaControl::RequestPermission { permission: "automation".into() }).await.unwrap();
    assert_eq!(*switch.opened.lock().unwrap(), ["accessibility"]);
    assert_eq!(*switch.requested.lock().unwrap(), ["automation"]);
    let refused = runtime.control(CuaControl::RequestPermission { permission: "full_disk_access".into() }).await.unwrap_err();
    assert!(refused.contains("no question to ask"), "{refused}");
    let refused = runtime.control(CuaControl::OpenPermissionSettings { permission: "desktop_session".into() }).await.unwrap_err();
    assert!(refused.contains("no `desktop_session`"), "{refused}");
    assert_eq!(*switch.opened.lock().unwrap(), ["accessibility"], "nothing more was opened");
}

/// Screen Recording granted while the driver runs idle: it is restarted
/// by itself, once. While a thread holds the desktop the grant waits, said
/// as `restart_required`, until the desktop is let go. The stand-in driver
/// reads Screen Recording once, as it starts, as macOS does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_grant_restarts_an_idle_driver_and_waits_for_a_busy_one() {
    use pill_proto::cua::CuaPermissionState::*;
    let Some(mock) = Mock::new("perms-restart") else { return };
    let denied = mock.dir.join("log/screen-denied");
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(false);
    std::fs::write(&denied, "").unwrap();
    let (runtime, _recorded) = runtime_with(&mock, &switch).await;
    runtime.refresh_permissions(false).await;
    // Idle: a call starts the driver, the turn ends, the desktop is let go.
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await), "click done");
    runtime.turn_ended(&thread(1));
    assert_eq!(runtime.status().generation, 1);
    tokio::time::sleep(Duration::from_millis(20)).await;
    // Granted: macOS says so to a fresh process; the running driver still
    // cannot see the screen.
    std::fs::remove_file(&denied).unwrap();
    *switch.facts.lock().unwrap() = mac_facts(true);
    runtime.refresh_permissions(false).await;
    let status = runtime.status();
    assert_eq!(status.generation, 2, "restarted by itself to apply the grant");
    assert_eq!(state_of(&status, "screen_recording"), Granted);
    assert_eq!(mock.serves().len(), 2);
    for _ in 0..3 {
        runtime.refresh_permissions(false).await;
    }
    assert_eq!(runtime.status().generation, 2, "never again for nothing");

    // Busy: thread 2 holds the desktop of a driver that started without
    // the grant when the grant lands.
    *switch.facts.lock().unwrap() = mac_facts(false);
    std::fs::write(&denied, "").unwrap();
    runtime.refresh_permissions(false).await;
    runtime.control(CuaControl::Restart).await.unwrap();
    assert_eq!(runtime.status().generation, 3);
    assert_eq!(text(&runtime.call(&thread(2), json!({ "name": "click", "arguments": {} })).await), "click done");
    assert_eq!(runtime.lease.holder(), Some(thread(2)));
    tokio::time::sleep(Duration::from_millis(20)).await;
    std::fs::remove_file(&denied).unwrap();
    *switch.facts.lock().unwrap() = mac_facts(true);
    runtime.refresh_permissions(false).await;
    let status = runtime.status();
    assert_eq!(status.generation, 3, "never pulled from under a thread");
    assert_eq!(state_of(&status, "screen_recording"), RestartRequired);
    assert!(status.permissions.restart_required());
    // Waiting to apply the grant: the watch looks often, asked or not.
    *locked(&runtime.asked_at) = None;
    assert_eq!(runtime.next_look(), super::PERMISSIONS_WATCH_SOON, "a grant waits for the driver's restart");
    // A step failing meanwhile is for want of access.
    assert_eq!(runtime.error_kind_of(Some("no such element")), pill_proto::cua::CuaErrorKind::MissingPermission);
    // Let go: the next look restarts it.
    runtime.turn_ended(&thread(2));
    runtime.refresh_permissions(false).await;
    let status = runtime.status();
    assert_eq!(status.generation, 4);
    assert_eq!(state_of(&status, "screen_recording"), Granted);
    assert_eq!(runtime.error_kind_of(Some("no such element")), pill_proto::cua::CuaErrorKind::Other);
}

/// A call under way, or about to take the desktop, holds the gate: a
/// restart for a grant is given up then, and made at a later look.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_grants_restart_never_runs_while_a_call_holds_the_gate() {
    let Some(mock) = Mock::new("perms-gate") else { return };
    let denied = mock.dir.join("log/screen-denied");
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(false);
    std::fs::write(&denied, "").unwrap();
    let (runtime, _recorded) = runtime_with(&mock, &switch).await;
    runtime.refresh_permissions(false).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await;
    runtime.turn_ended(&thread(1));
    tokio::time::sleep(Duration::from_millis(20)).await;
    std::fs::remove_file(&denied).unwrap();
    *switch.facts.lock().unwrap() = mac_facts(true);
    // A call has passed its checks and holds the gate, the desktop not yet
    // taken: the lease looks idle, and still no restart.
    let gate = runtime.driver_gate.read().await;
    runtime.refresh_permissions(false).await;
    assert_eq!(runtime.status().generation, 1, "not restarted under a call");
    assert!(runtime.status().permissions.restart_required());
    drop(gate);
    runtime.refresh_permissions(false).await;
    assert_eq!(runtime.status().generation, 2, "restarted at the next look");
}

/// A grant seen by the look just before a driver starts never asks for a
/// restart that driver does not need.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_grant_before_the_driver_starts_needs_no_restart() {
    use pill_proto::cua::CuaPermissionState::*;
    let Some(mock) = Mock::new("perms-before") else { return };
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(false);
    let (runtime, _recorded) = runtime_with(&mock, &switch).await;
    runtime.refresh_permissions(false).await;
    // Granted, and the driver starts before the watch's next look.
    *switch.facts.lock().unwrap() = mac_facts(true);
    tokio::time::sleep(Duration::from_millis(5)).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await;
    runtime.turn_ended(&thread(1));
    runtime.refresh_permissions(false).await;
    let status = runtime.status();
    assert_eq!(state_of(&status, "screen_recording"), Granted);
    assert_eq!(status.generation, 1, "no restart for nothing");
}

/// A look that found nothing new is told once, however often it is taken;
/// and only a look the member asked for may start another app.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unchanged_looks_tell_the_hub_once_and_never_start_apps_by_themselves() {
    let Some(mock) = Mock::new("perms-once") else { return };
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(true);
    let (runtime, recorded) = runtime_with(&mock, &switch).await;
    let before = recorded.statuses.lock().unwrap().len();
    for _ in 0..5 {
        runtime.refresh_permissions(false).await;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(recorded.statuses.lock().unwrap().len(), before + 1, "five looks, one status");
    assert!(switch.looks.lock().unwrap().iter().all(|asked| !asked), "the watch's own looks start nothing");
    // The member's Refresh may; and it is still no news.
    runtime.control(CuaControl::Refresh).await.unwrap();
    assert_eq!(switch.looks.lock().unwrap().last(), Some(&true));
    assert_eq!(recorded.statuses.lock().unwrap().len(), before + 1);
    // All granted, and asked for just now: the watch looks soon.
    assert_eq!(runtime.next_look(), super::PERMISSIONS_WATCH_SOON);
    *locked(&runtime.asked_at) = None;
    assert_eq!(runtime.next_look(), super::PERMISSIONS_WATCH_CALM, "all is well: seldom");
    *switch.facts.lock().unwrap() = mac_facts(false);
    runtime.refresh_permissions(false).await;
    assert_eq!(recorded.statuses.lock().unwrap().len(), before + 2, "a change is told");
    assert_eq!(runtime.next_look(), super::PERMISSIONS_WATCH_CALM, "a required permission not granted: still seldom, no child every 10 s for ever");
    // The member's Refresh (the Permissions screen's own) brings it back to often.
    runtime.control(CuaControl::Refresh).await.unwrap();
    assert_eq!(runtime.next_look(), super::PERMISSIONS_WATCH_SOON, "asked lately");
}

/// The watch's pace: often only before the first look, while a new grant
/// waits for the driver's restart, or just after the member asked; seldom
/// otherwise, a Mac whose required permissions are never granted too.
#[test]
fn the_permission_watch_is_often_only_while_something_is_about_to_change() {
    use pill_proto::cua::{CuaPermission, CuaPermissionState, CuaPermissions};
    use super::{PERMISSIONS_WATCH_CALM, PERMISSIONS_WATCH_SOON, look_pace};
    let item = |name: &str, state: CuaPermissionState, required: bool| CuaPermission { name: name.into(), state, required, ..CuaPermission::default() };
    let checked = |items: Vec<CuaPermission>| CuaPermissions { items, source: Some("native".into()), checked_at: Some(1), extra: Value::Null };

    // Never looked at yet: often, asked or not.
    let unchecked = CuaPermissions::default();
    assert_eq!(look_pace(false, &unchecked), PERMISSIONS_WATCH_SOON);
    assert_eq!(look_pace(true, &unchecked), PERMISSIONS_WATCH_SOON);

    // All granted: seldom, unless just asked.
    let granted = checked(vec![item("accessibility", CuaPermissionState::Granted, true), item("screen_recording", CuaPermissionState::Granted, true)]);
    assert_eq!(look_pace(false, &granted), PERMISSIONS_WATCH_CALM);
    assert_eq!(look_pace(true, &granted), PERMISSIONS_WATCH_SOON);

    // Required and not granted (denied, not known, not asked): steady state
    // is seldom; just asked, often.
    for state in [CuaPermissionState::Denied, CuaPermissionState::Unknown, CuaPermissionState::NotFound] {
        let ungranted = checked(vec![item("accessibility", CuaPermissionState::Granted, true), item("screen_recording", state, true)]);
        assert_eq!(look_pace(false, &ungranted), PERMISSIONS_WATCH_CALM, "{state:?}");
        assert_eq!(look_pace(true, &ungranted), PERMISSIONS_WATCH_SOON, "{state:?}");
    }

    // A required grant waiting for the driver's restart: often.
    let waiting = checked(vec![item("accessibility", CuaPermissionState::Granted, true), item("screen_recording", CuaPermissionState::RestartRequired, true)]);
    assert!(waiting.restart_required());
    assert_eq!(look_pace(false, &waiting), PERMISSIONS_WATCH_SOON);
    // One that is not required never sets the pace.
    let optional = checked(vec![item("full_disk_access", CuaPermissionState::RestartRequired, false)]);
    assert_eq!(look_pace(false, &optional), PERMISSIONS_WATCH_CALM);
}

/// Screen Recording flapping between granted and not known (a fresh look
/// that failed) never restarts the driver again and again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_look_that_cannot_tell_restarts_nothing() {
    let Some(mock) = Mock::new("perms-flap") else { return };
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(true);
    let (runtime, _recorded) = runtime_with(&mock, &switch).await;
    runtime.refresh_permissions(false).await;
    runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await;
    runtime.turn_ended(&thread(1));
    let unknown = super::os_permissions::Facts::Macos(super::os_permissions::MacFacts { screen_recording: None, ..match mac_facts(true) {
        super::os_permissions::Facts::Macos(mac) => mac,
        _ => unreachable!(),
    } });
    for n in 0..6 {
        tokio::time::sleep(Duration::from_millis(3)).await;
        *switch.facts.lock().unwrap() = if n % 2 == 0 { unknown.clone() } else { mac_facts(true) };
        runtime.refresh_permissions(false).await;
    }
    assert_eq!(runtime.status().generation, 1, "no restart loop");
}

/// A failed step says why, in a form a screen reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_step_says_why() {
    let Some(mock) = Mock::new("error-kind") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let failed = runtime.call(&thread(1), json!({ "name": "fail", "arguments": {} })).await;
    assert_eq!(failed["isError"], true);
    let kinds: Vec<Option<pill_proto::cua::CuaErrorKind>> = recorded
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(_, _, _, entry)| match entry {
            EntryBody::CuaAction { action } if action.status == CuaActionStatus::Failed => Some(action.error_kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, [Some(pill_proto::cua::CuaErrorKind::Other)]);
    assert_eq!(runtime.error_kind_of(Some("Accessibility permission is not granted")), pill_proto::cua::CuaErrorKind::MissingPermission);
    for unrelated in ["no element tcc_widget found", "the file permissions.json was not found", "no accessibility element with that label"] {
        assert_eq!(runtime.error_kind_of(Some(unrelated)), pill_proto::cua::CuaErrorKind::Other, "{unrelated}");
    }
    for about in ["TCC refused the request", "screen recording is not allowed", "the process is not trusted for accessibility"] {
        assert_eq!(runtime.error_kind_of(Some(about)), pill_proto::cua::CuaErrorKind::MissingPermission, "{about}");
    }
}

/// The `computer_use` part a refusal tells the agent to raise, as it says
/// it: a part `ask_raise` takes as it is.
fn asked_part(said: &str) -> Value {
    let from = said.find("call ask_raise with a part ").unwrap_or_else(|| panic!("no ask_raise guidance in {said:?}")) + "call ask_raise with a part ".len();
    let to = from + said[from..].find(" so they get a one-click setup card").unwrap_or_else(|| panic!("no card said in {said:?}"));
    let part: Value = serde_json::from_str(&said[from..to]).unwrap_or_else(|err| panic!("{err}: {said:?}"));
    let raised: pill_proto::ask::NewPart = serde_json::from_value(part.clone()).unwrap();
    assert!(pill_proto::ask::check_parts(&[raised]).is_empty(), "ask_raise takes it as it is: {part}");
    assert!(said.contains("wait for that, then try again"), "{said:?}");
    assert!(!said.contains("..") && !said.contains(", Don't"), "sentences join cleanly: {said:?}");
    part
}

/// Every text of a tool's result.
fn texts(result: &Value) -> String {
    result["content"].as_array().into_iter().flatten().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n")
}

/// Failed steps said in `of`'s list, in the order said: their key, error
/// and its kind.
fn failures_of(recorded: &Recorded, of: &ThreadId) -> Vec<(String, Option<String>, Option<pill_proto::cua::CuaErrorKind>)> {
    recorded
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(thread, key, _, entry)| match entry {
            EntryBody::CuaAction { action } if thread == of && action.status == CuaActionStatus::Failed => Some((key.clone(), action.error.clone(), action.error_kind)),
            _ => None,
        })
        .collect()
}

/// A made-up machine this node is, as the hub says it.
fn this_machine() -> pill_proto::remote_cua::CuaTargetInfo {
    pill_proto::remote_cua::CuaTargetInfo { node: "nod_01J0000000000000000000TEST".parse().unwrap(), name: "Studio Mac".into(), os: "macos".into(), places: Vec::new() }
}

const OFF_PART: &str = r#"{"kind":"computer_use","what":"<what you mean to do on the desktop>"}"#;

#[test]
fn the_instructions_say_to_raise_a_computer_use_ask() {
    for words in ["turned off", "OS permission", "restart", "ask_raise", "\"kind\": \"computer_use\"", "\"permissions\"", "screen_recording", "Inbox", "before you try again", "frees the desktop for other threads unless you opened a browser session"] {
        assert!(INSTRUCTIONS.contains(words), "{words}");
    }
}

#[test]
fn the_guidance_names_the_permissions_and_the_machine() {
    use super::Machine;
    use pill_proto::cua::{CuaPermission, CuaPermissionState::*, CuaPermissions};
    assert_eq!(asked_part(&super::ask_guidance(&[], &Machine::Here)), serde_json::from_str::<Value>(OFF_PART).unwrap());
    let away = Machine::Away(Some(this_machine()));
    let part = asked_part(&super::ask_guidance(&["screen_recording".into(), "automation".into()], &away));
    assert_eq!(part["permissions"], json!(["screen_recording", "automation"]));
    assert_eq!(part["node"], "nod_01J0000000000000000000TEST");
    assert_eq!(away.words(), "that machine (Studio Mac)");
    let unknown = super::ask_guidance(&[], &Machine::Away(None));
    assert!(unknown.contains("Add `node`: that machine's node id."), "{unknown}");
    assert!(asked_part(&unknown).get("node").is_none());

    let required = |name: &str, state| CuaPermission { required: true, ..CuaPermission::new(name, state) };
    let checked = |items| CuaPermissions { items, checked_at: Some(1), ..CuaPermissions::default() };
    let permissions = checked(vec![
        required("accessibility", Granted),
        required("screen_recording", Denied),
        CuaPermission::new("full_disk_access", Denied),
        CuaPermission::new("automation", Unknown),
        // A row the driver says that no ask can name.
        required("camera", Denied),
    ]);
    // The required ones not granted, then those the driver's words name
    // that this machine reports not usable; never a name it has granted,
    // nor one an ask can't name.
    assert_eq!(super::lacking_permissions(&permissions, "no such element"), ["screen_recording"]);
    assert_eq!(super::lacking_permissions(&permissions, "Not authorized to send Apple Events to Safari"), ["screen_recording", "automation"]);
    assert_eq!(super::lacking_permissions(&permissions, "Screen Recording permission is not granted"), ["screen_recording"], "said once");
    assert_eq!(super::lacking_permissions(&permissions, "no element in the accessibility tree"), ["screen_recording"], "accessibility is granted");
    let screen_only = checked(vec![required("accessibility", Granted), CuaPermission::new("screen_recording", Denied)]);
    assert_eq!(super::lacking_permissions(&screen_only, "screen capture failed"), ["screen_recording"]);
    let windows = checked(vec![required("desktop_session", Granted), CuaPermission::new("admin_apps", Denied)]);
    assert!(super::lacking_permissions(&windows, "UI Automation element not found; accessibility bus").is_empty(), "no such row here");
    let said = super::access_guidance(&permissions, "Full Disk Access is needed", &Machine::Here).unwrap();
    assert!(said.starts_with("Computer use on this machine is missing screen_recording, full_disk_access. "), "{said}");
    assert_eq!(asked_part(&said)["permissions"], json!(["screen_recording", "full_disk_access"]));
    let said = super::access_guidance(&permissions, "no such element", &away).unwrap();
    assert!(said.starts_with("Computer use on that machine (Studio Mac) is missing screen_recording. "), "{said}");
    assert_eq!(asked_part(&said)["node"], "nod_01J0000000000000000000TEST");

    // Nothing required lacking: the ones this machine reports not granted
    // are offered, to keep the one the step needs.
    let optional = checked(vec![required("accessibility", Granted), CuaPermission::new("full_disk_access", Denied), CuaPermission::new("automation", Unknown)]);
    let said = super::access_guidance(&optional, "permission denied (os error 13)", &Machine::Here).unwrap();
    assert!(said.contains("may be missing one of these, which it reports not granted: full_disk_access, automation."), "{said}");
    assert_eq!(asked_part(&said)["permissions"], json!(["full_disk_access", "automation"]));
    // Everything usable: no ask, which would be answered at once.
    let all = checked(vec![required("accessibility", Granted), required("screen_recording", Granted), CuaPermission::new("automation", Granted)]);
    assert_eq!(super::access_guidance(&all, "permission denied", &Machine::Here), None);

    // A grant that waits for a restart is not lacking, even named: the
    // agent is told it restarts, and to ask if it still fails.
    let waits = checked(vec![required("accessibility", Granted), required("screen_recording", RestartRequired)]);
    assert!(super::lacking_permissions(&waits, "screen recording is not allowed").is_empty());
    let said = super::access_guidance(&waits, "no element in the accessibility tree", &Machine::Here).unwrap();
    assert!(said.contains("must restart to use it"), "{said}");
    assert!(asked_part(&said).get("permissions").is_none());
}

#[test]
fn guidance_keeps_what_else_a_result_carries() {
    let with = super::with_guidance(json!({ "structuredContent": { "x": 1 }, "_meta": { "m": 2 }, "isError": true }), "ask".into());
    assert_eq!(with, json!({ "structuredContent": { "x": 1 }, "_meta": { "m": 2 }, "isError": true, "content": [{ "type": "text", "text": "ask" }] }));
    let with = super::with_guidance(json!({ "content": [{ "type": "text", "text": "no" }], "isError": true }), "ask".into());
    assert_eq!(texts(&with), "no\nask");
    assert_eq!(super::sentence("machine."), "machine.");
    assert_eq!(super::sentence("machine "), "machine.");
}

/// Turned off: the call is refused with the ask to raise, nothing starts,
/// and the thread's list says one failed step of the `disabled` kind for
/// its turn (said again in place for each call refused), so its screen
/// offers to turn it on there. A thread that may not drive the desktop is
/// told why instead; one whose turn ended has no step said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_a_call_is_refused_with_a_computer_use_ask_to_raise() {
    use pill_proto::cua::CuaErrorKind;
    let Some(mock) = Mock::new("off-ask") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await;
    let refused = runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await;
    assert_eq!(refused["isError"], true);
    let said = text(&refused);
    assert!(said.starts_with("Computer use is turned off on this machine. "), "{said}");
    assert_eq!(asked_part(&said), serde_json::from_str::<Value>(OFF_PART).unwrap());
    assert!(mock.serves().is_empty(), "nothing was started");
    let failures = failures_of(&recorded, &thread(1));
    assert_eq!(failures.len(), 1);
    assert_eq!((failures[0].1.as_deref(), failures[0].2), (Some("Computer use is turned off on this machine."), Some(CuaErrorKind::Disabled)));
    assert_eq!(actions_of(&recorded, &thread(1)), [("click".to_owned(), CuaActionStatus::Failed)], "never left running");
    // Again in the same turn: the same step, said again in place.
    runtime.call(&thread(1), json!({ "name": "type_text", "arguments": {} })).await;
    let again = failures_of(&recorded, &thread(1));
    assert_eq!(again.len(), 2);
    assert_eq!(again[1].0, again[0].0, "one step a turn");
    // Turned on and off again in the same turn: a fresh step, at the
    // bottom of the list, not the old one said again in its place.
    runtime.apply_settings(ComputerUseSettings::default()).await;
    runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await;
    runtime.call(&thread(1), json!({ "name": "click" })).await;
    let toggled = failures_of(&recorded, &thread(1));
    assert_eq!(toggled.len(), 3);
    assert_ne!(toggled[2].0, again[0].0, "a fresh step once it was on");
    // A new turn: a step of its own.
    recorded.turns.lock().unwrap().insert(thread(1), 2);
    runtime.call(&thread(1), json!({ "name": "click" })).await;
    assert_ne!(failures_of(&recorded, &thread(1))[3].0, toggled[2].0);

    let why = "This thread only reads: computer use could change files and apps, so it isn't offered.";
    recorded.refused.lock().unwrap().insert(thread(2), why.to_owned());
    assert_eq!(text(&runtime.call(&thread(2), json!({ "name": "click" })).await), why, "told why it may not, not to set anything up");
    assert!(failures_of(&recorded, &thread(2)).is_empty());
    recorded.running.lock().unwrap().remove(&thread(1));
    recorded.turns.lock().unwrap().remove(&thread(1));
    asked_part(&text(&runtime.call(&thread(1), json!({ "name": "click" })).await));
    assert_eq!(failures_of(&recorded, &thread(1)).len(), 4, "no step for a turn that ended");
}

/// The way a harness calls: turned off (or with no driver) on a machine
/// whose hub said which machines may be driven from here, none, the call
/// is refused here, with its `disabled` step, and not sent to the hub;
/// so it is when it names this machine. With another machine to drive,
/// it goes there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_a_harnesss_call_is_refused_here_not_by_the_hub() {
    use pill_proto::cua::CuaErrorKind;
    use pill_proto::remote_cua::CuaTargets;
    let Some(mock) = Mock::new("off-route") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.set_remote_targets(CuaTargets { targets: vec![], this: Some(this_machine()) });
    runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await;
    let refused = runtime.route_call(&thread(1), json!({ "name": "click", "arguments": {} })).await;
    assert!(text(&refused).starts_with("Computer use is turned off on this machine. "), "{refused}");
    asked_part(&text(&refused));
    assert_eq!(failures_of(&recorded, &thread(1)).last().and_then(|(_, _, kind)| *kind), Some(CuaErrorKind::Disabled));
    let named = runtime.route_call(&thread(2), json!({ "name": "click", "arguments": { "machine": "studio mac" } })).await;
    assert!(text(&named).starts_with("Computer use is turned off on this machine. "), "{named}");
    assert_eq!(failures_of(&recorded, &thread(2)).len(), 1);

    let mut other = this_machine();
    other.node = "nod_01J0000000000000000000WXYZ".parse().unwrap();
    other.name = "Office PC".into();
    runtime.set_remote_targets(CuaTargets { targets: vec![other], this: Some(this_machine()) });
    let sent = runtime.route_call(&thread(1), json!({ "name": "click", "arguments": {} })).await;
    assert!(text(&sent).contains("the link to the hub is down"), "sent to the hub for the other machine: {sent}");
    assert_eq!(failures_of(&recorded, &thread(1)).len(), 1, "no step said here");
}

/// A call from another place on a step lacking a permission: the guidance
/// names this machine, by its name and its node id, so the ask is raised
/// for it and not for the caller's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_from_elsewhere_names_this_machine_in_the_ask() {
    use pill_proto::remote_cua::CuaTargets;
    let Some(mock) = Mock::new("perms-away") else { return };
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(false);
    std::fs::write(mock.dir.join("log/screen-denied"), "").unwrap();
    let (runtime, _recorded) = runtime_with(&mock, &switch).await;
    runtime.set_remote_targets(CuaTargets { targets: vec![], this: Some(this_machine()) });
    runtime.refresh_permissions(false).await;
    runtime.remote.begin(&thread(3), 7);
    let failed = runtime.run_call(&thread(3), json!({ "name": "fail", "arguments": {} }), true).await;
    let said = texts(&failed);
    assert!(said.contains("Computer use on that machine (Studio Mac) is missing screen_recording. "), "{said}");
    assert_eq!(
        asked_part(&said),
        json!({ "kind": "computer_use", "what": "<what you mean to do on the desktop>", "permissions": ["screen_recording"], "node": "nod_01J0000000000000000000TEST" })
    );
    runtime.turn_ended(&thread(3));
}

/// A call from another place to a machine whose computer use is off and
/// which takes none from other places: the member's two switches, as the
/// hub says it, never an ask (one would turn computer use on, not on for
/// other places too). Off but taking them: the ask about this machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_from_elsewhere_to_a_machine_off_both_ways_names_the_switches() {
    use pill_proto::remote_cua::{CuaRpcOp, CuaRpcReq, CuaTargets};
    let Some(mock) = Mock::new("off-both") else { return };
    let (runtime, _recorded) = runtime(&mock).await;
    runtime.set_remote_targets(CuaTargets { targets: vec![], this: Some(this_machine()) });
    let req = || CuaRpcReq { req_id: "r1".into(), thread: thread(3), target: None, turn_mark: Some(1), op: CuaRpcOp::ListTools };
    runtime.apply_settings(ComputerUseSettings { enabled: false, remote_enabled: false, ..ComputerUseSettings::default() }).await;
    let both = runtime.serve_remote(req()).await;
    let said = both.error.clone().unwrap_or_default();
    assert!(!both.ok && said.starts_with("Computer use is off on that machine (Studio Mac), and it doesn't take computer use from other places: "), "{said}");
    assert!(said.contains("\u{201c}Allow from other places\u{201d}") && !said.contains("ask_raise"), "no ask: {said}");
    runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await;
    let off = runtime.serve_remote(req()).await.error.unwrap_or_default();
    assert!(off.starts_with("Computer use is turned off on that machine (Studio Mac). "), "{off}");
    assert_eq!(asked_part(&off)["node"], "nod_01J0000000000000000000TEST");
}

/// A required permission not granted: the driver's own words, then the
/// missing permission by its canonical name and the ask to raise for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_lacking_a_permission_names_it_in_the_ask_to_raise() {
    let Some(mock) = Mock::new("perms-ask") else { return };
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(false);
    std::fs::write(mock.dir.join("log/screen-denied"), "").unwrap();
    let (runtime, recorded) = runtime_with(&mock, &switch).await;
    runtime.refresh_permissions(false).await;
    let failed = runtime.call(&thread(1), json!({ "name": "fail", "arguments": {} })).await;
    assert_eq!(failed["isError"], true);
    assert_eq!(text(&failed), "no such element", "the driver's words come first");
    let said = texts(&failed);
    assert!(said.contains("Computer use on this machine is missing screen_recording. "), "{said}");
    assert_eq!(asked_part(&said), json!({ "kind": "computer_use", "what": "<what you mean to do on the desktop>", "permissions": ["screen_recording"] }));
    assert_eq!(failures_of(&recorded, &thread(1)).last().map(|(_, why, kind)| (why.clone(), *kind)), Some((Some("no such element".to_owned()), Some(pill_proto::cua::CuaErrorKind::MissingPermission))));
    // A step that only failed is said as it was, with nothing added.
    tokio::time::sleep(Duration::from_millis(20)).await;
    *switch.facts.lock().unwrap() = mac_facts(true);
    std::fs::remove_file(mock.dir.join("log/screen-denied")).unwrap();
    runtime.turn_ended(&thread(1));
    runtime.refresh_permissions(false).await;
    let failed = runtime.call(&thread(1), json!({ "name": "fail", "arguments": {} })).await;
    assert_eq!(texts(&failed), "no such element");
}

/// A grant that waits for the driver's restart while a thread holds the
/// desktop: a failing step tells the agent so, and to ask if it persists.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_while_a_grant_waits_for_a_restart_says_so() {
    let Some(mock) = Mock::new("perms-restart-ask") else { return };
    let denied = mock.dir.join("log/screen-denied");
    let switch = Arc::new(Switch::default());
    *switch.facts.lock().unwrap() = mac_facts(false);
    std::fs::write(&denied, "").unwrap();
    let (runtime, recorded) = runtime_with(&mock, &switch).await;
    runtime.refresh_permissions(false).await;
    assert_eq!(text(&runtime.call(&thread(2), json!({ "name": "click", "arguments": {} })).await), "click done");
    assert_eq!(runtime.lease.holder(), Some(thread(2)));
    tokio::time::sleep(Duration::from_millis(20)).await;
    std::fs::remove_file(&denied).unwrap();
    *switch.facts.lock().unwrap() = mac_facts(true);
    runtime.refresh_permissions(false).await;
    assert!(runtime.status().permissions.restart_required());
    let failed = runtime.call(&thread(2), json!({ "name": "fail", "arguments": {} })).await;
    let said = texts(&failed);
    assert!(said.contains("must restart to use it"), "{said}");
    assert!(asked_part(&said).get("permissions").is_none(), "nothing is lacking: it waits");
    assert_eq!(failures_of(&recorded, &thread(2)).last().and_then(|(_, _, kind)| *kind), Some(pill_proto::cua::CuaErrorKind::MissingPermission));
    runtime.turn_ended(&thread(2));
}

/// A driver that will not start: the step is `unavailable` (the screen
/// offers a restart), and the agent is told to try once more, then ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_driver_that_does_not_start_says_to_raise_a_computer_use_ask() {
    let Some(mock) = Mock::new("no-start") else { return };
    std::fs::write(mock.dir.join("cua-driver"), "#!/bin/sh\nexit 3\n").unwrap();
    let (runtime, recorded) = runtime(&mock).await;
    let failed = runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await;
    assert_eq!(failed["isError"], true);
    let said = text(&failed);
    assert!(said.starts_with("The computer-use driver on this machine didn't start: "), "{said}");
    assert!(said.contains(" Try once more; if it still doesn't start, it needs a restart. Don't give up"), "{said}");
    asked_part(&said);
    let failures = failures_of(&recorded, &thread(1));
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].2, Some(pill_proto::cua::CuaErrorKind::Unavailable));
}

/// A driver that stops answering mid-call: `unavailable`, with the same
/// advice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_driver_that_stops_answering_says_to_raise_a_computer_use_ask() {
    let Some(mock) = Mock::new("dies") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let failed = runtime.call(&thread(1), json!({ "name": "die", "arguments": {} })).await;
    assert_eq!(failed["isError"], true);
    let said = text(&failed);
    assert!(said.contains(" Computer use on this machine stopped answering. Try once more; if it fails again, it needs a restart. Don't give up"), "{said}");
    asked_part(&said);
    assert_eq!(failures_of(&recorded, &thread(1)).last().and_then(|(_, _, kind)| *kind), Some(pill_proto::cua::CuaErrorKind::Unavailable));
}

/// Turned off while a call waits for the desktop, or while one runs: each
/// ends as off, with its `disabled` step and the ask to raise, never as
/// stopped by the person or as no desktop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_mid_call_or_in_the_queue_is_refused_as_off() {
    use pill_proto::cua::CuaErrorKind;
    let Some(mock) = Mock::new("off-mid") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    assert_eq!(text(&runtime.call(&thread(2), json!({ "name": "click", "arguments": {} })).await), "click done");
    let (running, waiting) = (runtime.clone(), runtime.clone());
    let slow = tokio::spawn(async move { running.call(&thread(2), json!({ "name": "slow", "arguments": {} })).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let queued = tokio::spawn(async move { waiting.call(&thread(1), json!({ "name": "click", "arguments": {} })).await });
    for _ in 0..100 {
        if runtime.lease.summary().queue_depth() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(runtime.lease.summary().queue_depth(), 1, "thread 1 waits for the desktop");
    runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await;
    for (thread, result) in [(thread(2), slow.await.unwrap()), (thread(1), queued.await.unwrap())] {
        let said = text(&result);
        assert!(said.starts_with("Computer use is turned off on this machine. "), "{thread}: {said}");
        asked_part(&said);
        assert_eq!(failures_of(&recorded, &thread).last().and_then(|(_, _, kind)| *kind), Some(CuaErrorKind::Disabled), "{thread}");
    }
}

/// How long a call is waited on: by what its tool does, or longer when it
/// says so itself, never past the most any call may take.
#[test]
fn a_call_is_waited_on_for_as_long_as_its_kind_takes() {
    let waits = CallWaits::default();
    let secs = |tool: &str, arguments: Value| waits.call_wait_for(tool, &arguments).as_secs();
    for tool in super::SNAPSHOT_TOOLS {
        assert_eq!(secs(tool, json!({})), 30, "{tool}");
    }
    assert_eq!(secs(" List_Windows ", json!({ "app": "Notes" })), 30, "however it is spelled");
    for tool in ["click", "type_text", "launch_app", "browser_click", "start_session", "clipboard_write", "a_newer_drivers_tool", ""] {
        assert_eq!(secs(tool, json!({})), 60, "{tool}");
    }
    for tool in super::LONG_TOOLS {
        assert_eq!(secs(tool, json!({})), 240, "{tool}");
        assert!(super::packed_tool(tool) || !super::only_reads(tool, &json!({})), "{tool} is never sent twice");
    }
    // The packed tools: a list is quick, a launch waits for a window, and a
    // look may start a capture or attach to a browser.
    assert_eq!(secs("apps", json!({})), 30);
    assert_eq!(secs("apps", json!({ "select": 42 })), 60);
    assert_eq!(secs(" Apps ", json!({ "launch": "Notes" })), 240);
    assert_eq!(secs("computer", json!({ "actions": [{ "key": "enter" }] })), 240);
    assert_eq!(secs("browser", json!({ "profile": "isolated" })), 240);
    // Its own time, with a margin for the driver to say it is up; never
    // less than its kind's, never more than the most.
    assert_eq!(secs("click", json!({ "timeout_ms": 90_000 })), 105);
    assert_eq!(secs("click", json!({ "timeout_ms": 90_000.0 })), 105);
    assert_eq!(secs("list_windows", json!({ "timeout_ms": 1_000 })), 30);
    assert_eq!(secs("wait", json!({ "timeout_ms": 300_000 })), 315);
    assert_eq!(secs("wait", json!({ "timeout_ms": 3_600_000 })), 605);
    assert_eq!(secs("wait", json!({ "timeout_ms": u64::MAX })), 605);
    for odd in [json!(0), json!(-5), json!("90000"), Value::Null] {
        assert_eq!(secs("click", json!({ "timeout_ms": odd })), 60, "{odd}");
    }
    // A batch's steps add up; another tool's `steps` mean nothing here.
    let steps = json!({ "steps": [{ "click": {}, "timeout_ms": 200_000 }, { "click": {} }, { "click": {}, "timeout_ms": 100_000 }] });
    assert_eq!(secs("run_steps", steps.clone()), 315);
    assert_eq!(secs("click", steps), 60);
    assert_eq!(secs("run_steps", json!({ "timeout_ms": 400_000, "steps": [{ "timeout_ms": 1_000 }] })), 415);
    assert_eq!(secs("run_steps", json!({ "steps": [{ "timeout_ms": u64::MAX }, { "timeout_ms": 5 }] })), 605);
    assert_eq!(secs("run_steps", json!({ "steps": "none" })), 240);
}

/// A packed tool only reads when it was given nothing to do: only then may
/// its call be sent again by itself.
#[test]
fn a_packed_call_only_reads_when_given_nothing_to_do() {
    use super::only_reads;
    for (tool, arguments) in [
        ("apps", json!({})),
        ("apps", json!({ "select": null, "launch": null, "focus": false })),
        ("computer", json!({})),
        (" Computer ", json!({ "window": 7, "query": "Save", "actions": [], "stop": false })),
        ("browser", json!({})),
        ("browser", json!({ "query": "Save", "image": true, "steps": [] })),
    ] {
        assert!(only_reads(tool, &arguments), "{tool} {arguments}");
    }
    for (tool, arguments) in [
        ("apps", json!({ "select": 42 })),
        ("apps", json!({ "launch": "Notes" })),
        ("apps", json!({ "focus": true })),
        ("computer", json!({ "stop": true })),
        ("computer", json!({ "actions": [{ "expect": "Saved" }] })),
        ("computer", json!({ "actions": "[{}]" })),
        ("browser", json!({ "steps": [{ "eval": "1" }] })),
        ("browser", json!({ "profile": "isolated" })),
        ("browser", json!({ "profile": "existing" })),
        ("browser", json!({ "pid": 42 })),
        ("browser", json!({ "app": "Google Chrome" })),
        ("browser", json!({ "tab": "t2" })),
    ] {
        assert!(!only_reads(tool, &arguments), "{tool} {arguments}");
    }
}

/// The longest download the driver allows (600 s) still has the driver's own
/// answer come first, and this node's before the hub gives up (610 s).
#[test]
fn the_longest_download_ends_after_the_driver_and_before_the_hub() {
    let wait = CallWaits::default().call_wait_for("browser_download", &json!({ "timeout_ms": 600_000 }));
    assert_eq!(wait, Duration::from_secs(605));
    assert!(wait > Duration::from_secs(600) && wait < Duration::from_secs(610));
}

/// A call the OS may ask the person about is given the time to be answered,
/// and is never one to send again by itself; `check_permissions` only when
/// told to ask.
#[test]
fn a_call_that_may_ask_the_person_waits_for_them_and_is_never_a_read() {
    use super::{Machine, only_reads, timed_out};
    let waits = CallWaits::default();
    let secs = |tool: &str, arguments: &Value| waits.call_wait_for(tool, arguments).as_secs();
    for arguments in [json!({}), json!({ "prompt": false }), json!({ "prompt": null }), json!({ "prompt": "true" }), Value::Null] {
        for tool in ["check_permissions", " Check_Permissions "] {
            assert_eq!(secs(tool, &arguments), 30, "{tool} {arguments}");
            assert!(only_reads(tool, &arguments), "{tool} {arguments}");
        }
    }
    let prompt = json!({ "prompt": true });
    for (tool, arguments) in [
        ("check_permissions", &prompt),
        (" Check_Permissions ", &prompt),
        ("invoke_menu", &json!({})),
        ("\tInvoke_Menu", &json!({ "path": ["File", "Save"] })),
        ("start_recording", &json!({})),
        ("START_RECORDING\n", &json!({ "record_video": true })),
    ] {
        assert_eq!(secs(tool, arguments), 240, "{tool:?}");
        assert!(!only_reads(tool, arguments), "{tool:?}");
        let said = timed_out(tool, arguments, Duration::from_secs(240), true, &Machine::Here);
        assert!(said.contains("It may have taken effect"), "{said}");
    }
    // Its own time still counts, up to the most.
    assert_eq!(secs("check_permissions", &json!({ "prompt": true, "timeout_ms": 1_000 })), 240);
    assert_eq!(secs("invoke_menu", &json!({ "timeout_ms": 300_000 })), 315);
    assert_eq!(secs("start_recording", &json!({ "timeout_ms": 3_600_000 })), 605);
    // Another tool's `prompt` means nothing here.
    assert_eq!(secs("list_windows", &prompt), 30);
    assert!(only_reads("list_windows", &prompt));
    assert_eq!(secs("click", &prompt), 60);
}

/// Waits short enough for a test, the kinds still told apart.
fn short_waits() -> CallWaits {
    CallWaits { snapshot: Duration::from_millis(1000), action: Duration::from_millis(1500), long: Duration::from_secs(20), most: Duration::from_secs(20), grace: GRACE }
}

/// A busy driver's time to be free, short enough for a test.
const GRACE: Duration = Duration::from_millis(600);

/// The usual waits, but for a short grace.
fn short_grace() -> CallWaits {
    CallWaits { grace: GRACE, ..CallWaits::default() }
}

const IN_PROGRESS: &str = "A call is in progress. No actions queued.";
/// The same, as the packed tools' connection says it.
const TURN_IN_PROGRESS: &str = "A turn is in progress. No actions queued.";
const STOPPING: &str = "Previous call still stopping. No actions queued.";

/// Has the stand-in hang at its next call of `tool`.
fn hang(mock: &Mock, tool: &str) {
    std::fs::write(mock.dir.join("log").join(format!("hang-{tool}")), "").unwrap();
}

/// A `list_windows` of thread 1's that the driver hangs at, cancelled by
/// its harness once the driver has it.
async fn cancel_a_hung_call(mock: &Mock, runtime: &Arc<CuaRuntime>) {
    hang(mock, "list_windows");
    let hung = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": { "app": "Notes" } })).await })
    };
    let taken = mock.dir.join("log/hang-list_windows");
    for _ in 0..500 {
        if !taken.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!taken.exists(), "the driver has the call");
    hung.abort();
    assert!(hung.await.unwrap_err().is_cancelled());
}

fn abandoned(runtime: &CuaRuntime) -> u64 {
    runtime.abandoned_generation.load(std::sync::atomic::Ordering::Acquire)
}

fn count(mock: &Mock, tool: &str) -> usize {
    mock.calls().iter().filter(|call| *call == tool).count()
}

/// A read the driver never answers ends at its own short time, and the
/// stuck driver with it: the next call runs on a new one at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hung_call_times_out_and_the_stuck_driver_is_reset() {
    let Some(mock) = Mock::new("hung") else { return };
    let (runtime, recorded) = runtime_waiting(&mock, short_waits()).await;
    hang(&mock, "list_windows");
    let late = runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": { "app": "Notes" } })).await;
    assert_eq!(late["isError"], true);
    let said = text(&late);
    assert!(said.starts_with("list_windows gave no answer within 1 seconds on this machine. The driver was reset"), "{said}");
    assert!(said.contains("target it by `pid`"), "{said}");
    assert_eq!(failures_of(&recorded, &thread(1)).last().map(|(_, error, kind)| (error.clone(), *kind)), Some((Some(said), Some(pill_proto::cua::CuaErrorKind::Other))));
    let serves = mock.serves();
    assert_eq!(serves.len(), 1);
    assert!(!alive(serves[0]["pid"].as_u64().unwrap()), "the stuck daemon ended");
    assert!(!runtime.status().running);
    assert!(!recorded.statuses.lock().unwrap().last().unwrap().running, "the hub is told");
    assert_eq!(abandoned(&runtime), 0);
    assert_eq!(runtime.lease.holder(), Some(thread(1)), "its hold of the desktop is kept");

    let next = runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": { "app": "Notes" } })).await;
    assert_eq!(text(&next), "list_windows done", "{next}");
    assert_eq!(runtime.status().generation, 2);

    // A step that acts may have taken effect: said, and never sent again.
    hang(&mock, "click");
    let said = text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await);
    assert!(said.contains("may have taken effect: check the screen"), "{said}");
    assert_eq!(count(&mock, "click"), 1);
}

/// Another thread waiting its turn for the desktop is not on the driver: it
/// never keeps a stuck one from being reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_the_queue_never_keeps_a_stuck_driver() {
    let Some(mock) = Mock::new("hung-queue") else { return };
    let (runtime, recorded) = runtime_waiting(&mock, short_waits()).await;
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await), "click done");
    let queued = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.call(&thread(2), json!({ "name": "click", "arguments": {} })).await })
    };
    for _ in 0..200 {
        if runtime.lease.summary().queue_depth() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(runtime.lease.summary().queued, [thread(2)]);
    hang(&mock, "list_windows");
    let said = text(&runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": {} })).await);
    assert!(said.contains("The driver was reset"), "{said}");
    assert_eq!(runtime.lease.summary().queued, [thread(2)], "it waits on");
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    assert_eq!(text(&queued.await.unwrap()), "click done");
    assert_eq!(runtime.status().generation, 2);
}

/// Timed out while another of the thread's calls is on the driver: that one
/// is left to end, and the driver with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_timed_out_call_never_ends_the_driver_under_another() {
    let Some(mock) = Mock::new("hung-shared") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, short_waits()).await;
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await), "click done");
    let other = runtime.driver_gate.read().await;
    hang(&mock, "list_windows");
    let said = text(&runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": {} })).await);
    assert!(said.contains("The driver wasn't reset: another call is still using it."), "{said}");
    assert!(alive(mock.serves()[0]["pid"].as_u64().unwrap()));
    assert_eq!(abandoned(&runtime), 1, "still to be cleared");
    drop(other);
    // The next call finds it busy, resets it and runs.
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": {} })).await), "list_windows done");
    assert_eq!(runtime.status().generation, 2);
}

/// Only the driver's own JSON-RPC refusal is one: never a failed result, or
/// another error, that only holds the same words.
#[test]
fn only_the_drivers_own_error_is_a_busy_refusal() {
    use super::{Busy, busy_refusal, mcp::McpError};
    let error = |code: i64, message: &str| -> Result<Value, McpError> { Err(McpError::Server { code, message: zeroize::Zeroizing::new(message.into()) }) };
    assert_eq!(busy_refusal(&error(-32000, IN_PROGRESS)), Some(Busy::InProgress));
    assert_eq!(busy_refusal(&error(-32000, TURN_IN_PROGRESS)), Some(Busy::InProgress));
    assert_eq!(busy_refusal(&error(-32000, STOPPING)), Some(Busy::Stopping));
    assert_eq!(busy_refusal(&error(-32000, &format!(" {}\n", STOPPING.to_uppercase()))), Some(Busy::Stopping));
    assert_eq!(busy_refusal(&error(-32000, "no such element")), None);
    for words in [IN_PROGRESS, TURN_IN_PROGRESS, STOPPING] {
        assert_eq!(busy_refusal(&error(-32000, &format!("still on screen: {words}"))), None, "only at its start");
        assert_eq!(busy_refusal(&error(-32603, words)), None, "another error's free text");
        assert_eq!(busy_refusal(&Err(McpError::Transport(words.into()))), None);
        for failed in [true, false] {
            assert_eq!(busy_refusal(&Ok(json!({ "content": [{ "type": "text", "text": words }], "isError": failed }))), None, "the tool ran");
        }
    }
}

/// A batch that ran and then failed, with the driver's busy words in its
/// result (a script's or the screen's), is never sent again nor taken for a
/// stuck driver, whether or not a call was given up on before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_that_ran_is_never_sent_again_for_what_its_result_says() {
    let Some(mock) = Mock::new("steps-say-busy") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, short_grace()).await;
    std::fs::write(mock.dir.join("log/steps-fail"), "").unwrap();
    for (ran, given_up_on) in [(1, 0), (2, 1)] {
        runtime.abandoned_generation.store(given_up_on, std::sync::atomic::Ordering::Release);
        let failed = runtime.call(&thread(1), json!({ "name": "run_steps", "arguments": { "steps": [{ "click": {} }], "observe": {} } })).await;
        assert_eq!(mock.ran("run_steps"), ran, "once each");
        assert_eq!(count(&mock, "run_steps"), ran, "nor asked again");
        assert_eq!(
            failed,
            json!({
                "content": [{ "type": "text", "text": "step 2: expect did not hold: A call is in progress" }, { "type": "text", "text": IN_PROGRESS }],
                "structuredContent": { "steps": [{ "status": "ok" }, { "status": "error" }] },
                "isError": true,
            }),
            "the driver's own result"
        );
        assert_eq!(abandoned(&runtime), given_up_on);
        assert_eq!(runtime.status().generation, 1);
        assert!(alive(mock.serves()[0]["pid"].as_u64().unwrap()), "not reset");
    }
}

/// A driver still stuck in a cancelled call after its grace is reset by the
/// next read, which then runs, as one step in the thread's list.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_after_a_cancelled_call_resets_the_stuck_driver_and_runs() {
    let Some(mock) = Mock::new("cancelled-read") else { return };
    let (runtime, recorded) = runtime_waiting(&mock, short_grace()).await;
    cancel_a_hung_call(&mock, &runtime).await;
    assert_eq!(abandoned(&runtime), 1);
    let before = recorded.entries.lock().unwrap().len();
    let began = std::time::Instant::now();
    let next = runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": { "app": "Notes" } })).await;
    assert!(began.elapsed() >= GRACE, "it had its time to end the call");
    assert_eq!(text(&next), "list_windows done", "{next}");
    assert!(texts(&next).contains("any recording has stopped"), "what the reset lost is said: {next}");
    assert_eq!(runtime.status().generation, 2);
    assert_eq!(abandoned(&runtime), 0);
    assert_eq!(mock.ran("list_windows"), 2, "the cancelled one, and one more");
    let said: Vec<(String, CuaActionStatus)> = recorded.entries.lock().unwrap()[before..]
        .iter()
        .filter_map(|(_, key, _, entry)| match entry {
            EntryBody::CuaAction { action } => Some((key.clone(), action.status)),
            _ => None,
        })
        .collect();
    assert_eq!(said.iter().map(|(_, status)| *status).collect::<Vec<_>>(), [CuaActionStatus::Running, CuaActionStatus::Completed]);
    assert_eq!(said[0].0, said[1].0, "one step, said in one place");
}

/// A step that acts resets the stuck driver too, but is left for the agent
/// to send again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_after_a_cancelled_call_resets_the_stuck_driver_and_is_never_run() {
    let Some(mock) = Mock::new("cancelled-act") else { return };
    let (runtime, recorded) = runtime_waiting(&mock, short_grace()).await;
    cancel_a_hung_call(&mock, &runtime).await;
    let refused = runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await;
    assert_eq!(refused["isError"], true);
    let said = text(&refused);
    assert!(said.starts_with("click wasn't run on this machine: the driver was still busy with an earlier call that was cancelled. The driver was reset"), "{said}");
    assert!(said.contains("browser targets and refs") && said.contains("any recording has stopped"), "{said}");
    assert_eq!(mock.ran("click"), 0);
    assert_eq!(failures_of(&recorded, &thread(1)).len(), 1);
    assert!(!alive(mock.serves()[0]["pid"].as_u64().unwrap()));
    assert_eq!(abandoned(&runtime), 0);
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": { "x": 1, "y": 2 } })).await), "click done");
    assert_eq!(runtime.status().generation, 2);
}

/// `check_permissions` told to ask the person is a step that acts: after the
/// stuck driver is reset it is never sent again by itself, which would ask
/// twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_permission_prompt_after_a_cancelled_call_is_never_sent_again() {
    let Some(mock) = Mock::new("cancelled-prompt") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, short_grace()).await;
    cancel_a_hung_call(&mock, &runtime).await;
    let refused = runtime.call(&thread(1), json!({ "name": "check_permissions", "arguments": { "prompt": true } })).await;
    assert_eq!(refused["isError"], true);
    let said = text(&refused);
    assert!(said.starts_with("check_permissions wasn't run on this machine: the driver was still busy with an earlier call that was cancelled. The driver was reset"), "{said}");
    assert_eq!(abandoned(&runtime), 0);
    assert!(!runtime.status().running, "reset, and not started again for it");
    let serves = mock.serves();
    assert_eq!(serves.len(), 1);
    assert!(!alive(serves[0]["pid"].as_u64().unwrap()));
}

/// Told not to ask, it only reads: sent again once the driver is reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_permission_check_after_a_cancelled_call_is_sent_again() {
    let Some(mock) = Mock::new("cancelled-check") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, short_grace()).await;
    cancel_a_hung_call(&mock, &runtime).await;
    let read = runtime.call(&thread(1), json!({ "name": "check_permissions", "arguments": { "prompt": false } })).await;
    assert_ne!(read["isError"], true, "{read}");
    assert_eq!(read["structuredContent"]["accessibility"], true, "{read}");
    assert!(texts(&read).contains("any recording has stopped"), "what the reset lost is said: {read}");
    assert_eq!(runtime.status().generation, 2);
    assert_eq!(abandoned(&runtime), 0);
}

/// A cursor setting the driver refused, or failed to make, is not taken as
/// made: the session's next call makes it, and then no other does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cursor_setting_the_driver_did_not_take_is_made_at_the_next_call() {
    const CURSOR: &str = "set_agent_cursor";
    for how in ["refuse", "fail"] {
        let Some(mock) = Mock::new(&format!("cursor-{how}")) else { return };
        let (runtime, _recorded) = runtime(&mock).await;
        runtime.apply_settings(ComputerUseSettings { cursor_highlight: false, ..ComputerUseSettings::default() }).await;
        let once = mock.dir.join("log").join(format!("{how}-{CURSOR}"));
        std::fs::write(&once, "").unwrap();
        let driving = thread(1);
        let click = || runtime.call(&driving, json!({ "name": "click", "arguments": {} }));
        assert_eq!(text(&click().await), "click done", "{how}: the call itself runs");
        assert!(!once.exists(), "{how}");
        assert_eq!(count(&mock, CURSOR), 1, "{how}");
        assert!(locked(&runtime.cursor_set).is_empty(), "{how}: not taken as made");

        assert_eq!(text(&click().await), "click done");
        assert_eq!(count(&mock, CURSOR), 2, "{how}: made again");
        let made = HashSet::from([(1, super::session_for(&thread(1), 1, None))]);
        assert_eq!(*locked(&runtime.cursor_set), made, "{how}");

        assert_eq!(text(&click().await), "click done");
        assert_eq!(count(&mock, CURSOR), 2, "{how}: once it is made, never again");
        let sent: Vec<Value> = mock.calls_with().into_iter().filter(|call| call["name"] == CURSOR).collect();
        assert!(sent.iter().all(|call| call["arguments"]["enabled"] == false), "{how}: {sent:?}");
    }
}

/// Refused by a busy driver along with the call it comes before, it is made
/// as that call is asked again: the step never runs with the cursor shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cursor_setting_refused_as_busy_is_made_before_the_step_runs() {
    const CURSOR: &str = "set_agent_cursor";
    let Some(mock) = Mock::new("cursor-busy") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, CallWaits { grace: Duration::from_secs(8), ..CallWaits::default() }).await;
    for tool in [CURSOR, "click"] {
        std::fs::write(mock.dir.join("log").join(format!("refuse-{tool}")), "").unwrap();
    }
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await), "click done");
    assert_eq!((count(&mock, CURSOR), count(&mock, "click")), (2, 2), "each refused once, and asked again");
    let ran = std::fs::read_to_string(mock.dir.join("log/ran.log")).unwrap();
    let order: Vec<&str> = ran.lines().filter(|tool| [CURSOR, "click"].contains(tool)).collect();
    assert_eq!(order, [CURSOR, "click"]);
    assert_eq!(locked(&runtime.cursor_set).len(), 1);
}

/// A cancelled call that ends within the grace (it lets go of a button, or
/// the focus) costs nothing: the next call waits for it, runs once, and the
/// driver is never reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_call_that_ends_in_time_never_costs_the_driver() {
    let Some(mock) = Mock::new("unwinds") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, CallWaits { grace: Duration::from_secs(8), ..CallWaits::default() }).await;
    std::fs::write(mock.dir.join("log/unwinds"), "0.5").unwrap();
    for tool in ["get_config", "click"] {
        cancel_a_hung_call(&mock, &runtime).await;
        assert_eq!(abandoned(&runtime), 1);
        let next = runtime.call(&thread(1), json!({ "name": tool, "arguments": {} })).await;
        assert_eq!(texts(&next), format!("{tool} done"), "{next}");
        assert!(mock.calls().iter().filter(|call| *call == tool).count() > 1, "{tool} was refused first");
        assert_eq!(mock.ran(tool), 1, "{tool} ran once");
        assert_eq!(abandoned(&runtime), 0, "it is over");
    }
    assert_eq!(runtime.status().generation, 1);
    assert!(alive(mock.serves()[0]["pid"].as_u64().unwrap()));
}

/// A driver busy with a call nobody gave up on is asked again for a while,
/// and never reset: free in time, the call runs; else the agent reads the
/// driver's own words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_driver_busy_with_a_call_nobody_gave_up_on_is_never_reset() {
    let Some(mock) = Mock::new("busy") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, short_grace()).await;
    let busy = mock.dir.join("log/busy");
    std::fs::write(&busy, "").unwrap();
    for tool in ["list_windows", "click"] {
        let refused = runtime.call(&thread(1), json!({ "name": tool, "arguments": {} })).await;
        assert_eq!((refused["isError"].as_bool(), text(&refused).as_str()), (Some(true), IN_PROGRESS));
        assert_eq!(mock.ran(tool), 0);
    }
    // The node's own short call, soon over.
    let waiting = {
        let runtime = runtime.clone();
        let before = mock.calls().len();
        let task = tokio::spawn(async move { runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await });
        for _ in 0..500 {
            if mock.calls().len() > before {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        task
    };
    std::fs::remove_file(&busy).unwrap();
    assert_eq!(text(&waiting.await.unwrap()), "click done");
    assert_eq!(mock.ran("click"), 1);
    assert_eq!(runtime.status().generation, 1);
    assert!(alive(mock.serves()[0]["pid"].as_u64().unwrap()));
}

/// While another call is on the driver it is never reset, whatever was
/// given up on before; and once a call ended well, that is forgotten.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_driver_another_call_uses_is_never_reset() {
    let Some(mock) = Mock::new("busy-shared") else { return };
    let (runtime, _recorded) = runtime_waiting(&mock, short_grace()).await;
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await), "click done");
    // The mark is read with the gate held: gone, no reset is made.
    assert!(runtime.claim_abandoned(1).is_none(), "nothing was given up on");
    runtime.abandoned_generation.store(1, std::sync::atomic::Ordering::Release);
    assert!(runtime.claim_abandoned(1).is_some());
    assert!(runtime.claim_abandoned(2).is_none(), "another generation's");
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await), "click done");
    assert_eq!(abandoned(&runtime), 0, "the driver took a call since: it is over");

    // At another of the node's calls: refused at once, not asked again.
    let busy = mock.dir.join("log/busy");
    std::fs::write(&busy, "").unwrap();
    let other = runtime.driver_gate.read().await;
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": {} })).await), IN_PROGRESS);
    assert_eq!(count(&mock, "list_windows"), 1);
    drop(other);
    std::fs::remove_file(&busy).unwrap();

    cancel_a_hung_call(&mock, &runtime).await;
    let other = runtime.driver_gate.read().await;
    for tool in ["list_windows", "click"] {
        assert_eq!(text(&runtime.call(&thread(1), json!({ "name": tool, "arguments": {} })).await), STOPPING);
    }
    assert_eq!(runtime.status().generation, 1);
    assert!(alive(mock.serves()[0]["pid"].as_u64().unwrap()), "never ended under another call");
    drop(other);
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "list_windows", "arguments": {} })).await), "list_windows done");
    assert_eq!(runtime.status().generation, 2);
}

/// Stopped by the member while it waits, for the driver's gate or for a
/// busy driver: the step never reaches the driver.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_stopped_while_it_waits_is_never_sent() {
    let Some(mock) = Mock::new("stop-waiting") else { return };
    let (runtime, recorded) = runtime_waiting(&mock, CallWaits { grace: Duration::from_secs(60), ..CallWaits::default() }).await;
    assert_eq!(text(&runtime.call(&thread(1), json!({ "name": "click", "arguments": {} })).await), "click done");
    let typing = |runtime: &Arc<CuaRuntime>| {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.call(&thread(1), json!({ "name": "type_text", "arguments": { "text": "hi" } })).await })
    };
    let ends_stopped = async |step: tokio::task::JoinHandle<Value>| {
        let result = tokio::time::timeout(Duration::from_secs(5), step).await.expect("ended at once").unwrap();
        assert_eq!(text(&result), "The person stopped this thread's computer use.");
        assert_eq!(actions_of(&recorded, &thread(1)).last(), Some(&("type_text".to_owned(), CuaActionStatus::Stopped)));
    };

    let gate = runtime.driver_gate.write().await;
    let step = typing(&runtime);
    for _ in 0..500 {
        if actions_of(&recorded, &thread(1)).last().is_some_and(|(tool, _)| tool == "type_text") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    runtime.control(CuaControl::StopThread { thread: thread(1) }).await.unwrap();
    drop(gate);
    ends_stopped(step).await;
    assert_eq!(count(&mock, "type_text"), 0, "not even sent");

    recorded.turns.lock().unwrap().insert(thread(1), 2);
    cancel_a_hung_call(&mock, &runtime).await;
    let step = typing(&runtime);
    for _ in 0..500 {
        if count(&mock, "type_text") > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    runtime.control(CuaControl::StopThread { thread: thread(1) }).await.unwrap();
    ends_stopped(step).await;
    assert_eq!(mock.ran("type_text"), 0);
    assert_eq!(runtime.status().generation, 1);
}

// --- the packed tools --------------------------------------------------------

/// One call of thread 1's, and what the node then asked of where it left the
/// agent answered.
async fn settled(runtime: &Arc<CuaRuntime>, name: &str, arguments: Value) -> Value {
    let result = runtime.call(&thread(1), call(name, arguments)).await;
    drop(runtime.where_look.lock().await);
    result
}

fn call(name: &str, arguments: Value) -> Value {
    json!({ "name": name, "arguments": arguments })
}

/// The agents' connection asks for the packed tools, which the driver serves
/// only to a proxy that is not embedded; the observer has the whole registry,
/// and alone is asked how the driver stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_are_given_the_packed_tools_and_the_node_asks_on_its_own_connection() {
    let Some(mock) = Mock::new("packed") else { return };
    std::fs::write(mock.dir.join("log/packed"), "").unwrap();
    let (runtime, _) = runtime(&mock).await;
    let names: Vec<String> = runtime.list_tools().await.unwrap().iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect();
    assert_eq!(names, ["apps", "computer", "browser"]);

    let socket = mock.dir.join("run/d.sock").to_string_lossy().into_owned();
    let proxies = mock.proxies();
    assert_eq!(proxies.len(), 2);
    let of = |agent: bool| proxies.iter().find(|proxy| proxy["agent"] == agent).unwrap();
    assert_eq!(of(true)["args"], json!(["mcp", "--socket", socket, "--allow-foreground", "--image-format", "jpeg"]));
    assert_eq!(of(false)["args"], json!(["mcp", "--embedded", "--legacy-mcp", "--socket", socket]));
    for (name, _) in super::supervisor::EMBEDDED_ENV {
        assert!(of(true)["env"].get(name).is_none(), "{name} is not the agents' proxy's");
        assert!(of(false)["env"].get(name).is_some(), "{name}");
    }
    for (name, value) in super::supervisor::QUIET_ENV {
        assert_eq!(of(true)["env"][name], value, "{name}");
    }

    // How it stands was read, and asked of the observer alone.
    let status = runtime.status();
    assert_eq!(status.driver_version.as_deref(), Some("0.73.7"));
    assert!(status.permissions.all_granted());
    runtime.supervisor.prompt_permissions().await.unwrap();
    let asked: Vec<Value> = mock.calls_with().into_iter().filter(|call| call["name"] == "health_report" || call["name"] == "check_permissions").collect();
    assert!(asked.len() >= 3 && asked.iter().all(|call| call["agent"] == false), "{asked:?}");
    assert!(asked.last().unwrap()["arguments"]["prompt"] == true);

    // Neither needs a driver running first.
    runtime.supervisor.stop().await;
    assert!(runtime.supervisor.probe(false).await.is_none(), "a look starts nothing");
    assert_eq!(runtime.supervisor.probe(true).await.unwrap().driver_version.as_deref(), Some("0.73.7"));
    runtime.supervisor.stop().await;
    assert!(runtime.supervisor.prompt_permissions().await.unwrap().permissions.all_granted());
    assert_eq!(mock.serves().len(), 3);
}

/// A list kept from before the packed tools (the driver's whole registry) is
/// never offered again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_kept_of_the_whole_registry_is_not_taken_for_the_packed_one() {
    let Some(mock) = Mock::new("packed-kept") else { return };
    std::fs::write(mock.dir.join("log/packed"), "").unwrap();
    let (runtime, _) = runtime(&mock).await;
    let key = runtime.binary_key().unwrap();
    let old = key.strip_suffix("|packed-v1").expect("the key says which tools");
    std::fs::create_dir_all(mock.dir.join("run")).unwrap();
    std::fs::write(&runtime.tools_file, json!({ "binary": old, "tools": [{ "name": "click" }] }).to_string()).unwrap();
    assert_eq!(runtime.list_tools().await.unwrap().len(), 3);
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&runtime.tools_file).unwrap()).unwrap();
    assert_eq!(kept["binary"], json!(key));
}

/// What a packed tool remembers (the app selected) lasts for the hold, and
/// no longer: each hold has a connection of its own, to the one daemon.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_hold_has_a_connection_of_its_own_to_the_same_daemon() {
    let Some(mock) = Mock::new("packed-holds") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let said = |result: &Value| text(result);
    assert_eq!(said(&runtime.call(&thread(1), call("apps", json!({ "select": 42 }))).await), "Selected Notes (pid 42). Observe it with computer({}).");
    assert_eq!(said(&runtime.call(&thread(1), call("computer", json!({}))).await), "Window 88", "the app stays selected between calls");
    let first = mock.agents();
    assert_eq!(first.len(), 1, "one connection for the whole hold");
    for sent in mock.calls_with().iter().filter(|call| call["name"] == "apps" || call["name"] == "computer") {
        assert!(sent["arguments"].get("session").is_none(), "nothing is added to a packed call: {sent}");
    }
    assert!(!mock.calls().contains(&"set_agent_cursor".to_owned()), "a packed call has no session to set the cursor of");

    // It lets go: its connection ends then, and one is ready for the next.
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    runtime.end_sessions().await;
    assert!(!alive(first[0]), "nothing of the hold is left in the driver");
    assert_eq!(mock.agents().len(), 2);
    let next = runtime.call(&thread(2), call("computer", json!({}))).await;
    assert!(said(&next).starts_with("No app selected"), "never thread 1's app: {next}");
    assert_eq!(mock.agents().len(), 2, "the one made ready is used");

    // Taken by another before anything was tidied: replaced as it starts.
    runtime.call(&thread(2), call("apps", json!({ "select": 43 }))).await;
    recorded.running.lock().unwrap().remove(&thread(2));
    runtime.sweep();
    recorded.running.lock().unwrap().insert(thread(1));
    assert!(said(&runtime.call(&thread(1), call("computer", json!({}))).await).starts_with("No app selected"));
    assert_eq!(mock.agents().len(), 3);
    // The same thread's next hold is another's too.
    runtime.call(&thread(1), call("apps", json!({ "select": 44 }))).await;
    runtime.turn_ended(&thread(1));
    assert!(said(&runtime.call(&thread(1), call("computer", json!({}))).await).starts_with("No app selected"));

    let agents = mock.agents();
    assert_eq!(agents.iter().filter(|pid| alive(**pid)).count(), 1, "only the last one runs");
    assert_eq!(mock.serves().len(), 1, "the daemon ran all along");
    assert_eq!(mock.proxies().iter().filter(|proxy| proxy["agent"] == false).count(), 1, "and the observer");
    assert_eq!(runtime.status().generation, 1);

    // The list of tools is every thread's: it costs the hold nothing.
    runtime.call(&thread(1), call("apps", json!({ "select": 45 }))).await;
    runtime.list_tools().await.unwrap();
    assert_eq!(said(&runtime.call(&thread(1), call("computer", json!({}))).await), "Window 88");
}

/// Lets go of the app, as an agent done with it does.
async fn done(runtime: &Arc<CuaRuntime>, of: &ThreadId) -> Value {
    runtime.call(of, call("computer", json!({ "stop": true }))).await
}

/// An agent done with its app frees the desktop at once: the thread waiting
/// for it has it then, not after the idle time, and the one that let go may
/// take it again in the same turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_done_with_its_app_frees_the_desktop_at_once() {
    let Some(mock) = Mock::new("stop-frees") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.call(&thread(1), call("apps", json!({ "select": 42 }))).await;
    assert_eq!(text(&runtime.call(&thread(1), call("computer", json!({}))).await), "Window 88");
    let first = runtime.hold_of(&thread(1)).unwrap();
    let waiting = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.call(&thread(2), call("apps", json!({}))).await })
    };
    for _ in 0..200 {
        if runtime.lease.summary().queue_depth() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(runtime.lease.summary().queued, [thread(2)]);

    assert!(text(&done(&runtime, &thread(1)).await).starts_with("Stopped."));
    let listed = tokio::time::timeout(Duration::from_secs(20), waiting).await.expect("long before the idle time").unwrap();
    assert!(text(&listed).starts_with("Apps with visible windows"), "{listed}");
    assert_eq!(runtime.lease.holder(), Some(thread(2)));
    assert_eq!(leases_of(&recorded, &thread(1)), [CuaLeaseState::Active, CuaLeaseState::Released]);
    assert_eq!(leases_of(&recorded, &thread(2)), [CuaLeaseState::Queued { position: 1, holder_thread_id: thread(1) }, CuaLeaseState::Active]);

    // With nobody waiting it is free, and the same turn takes it afresh.
    done(&runtime, &thread(2)).await;
    assert_eq!(runtime.lease.holder(), None);
    assert!(text(&runtime.call(&thread(1), call("computer", json!({}))).await).starts_with("No app selected"), "nothing of the last hold is left");
    runtime.call(&thread(1), call("apps", json!({ "select": 43 }))).await;
    assert_eq!(text(&runtime.call(&thread(1), call("computer", json!({}))).await), "Window 88");
    assert!(runtime.hold_of(&thread(1)).unwrap() > first);
    assert_eq!(leases_of(&recorded, &thread(1)), [CuaLeaseState::Active, CuaLeaseState::Released, CuaLeaseState::Active]);
    assert_eq!(mock.serves().len(), 1, "the daemon ran all along");
}

/// The same for a thread that drives this machine from elsewhere: its turn is
/// still the hub's to end, and what is said of it still goes there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_elsewhere_done_with_its_app_frees_the_desktop_at_once() {
    use pill_proto::wire::NodeFrame;
    let Some(mock) = Mock::new("stop-frees-away") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.remote.begin(&thread(3), 7);
    for _ in 0..2 {
        let selected = runtime.run_call(&thread(3), call("apps", json!({ "select": 42 })), true).await;
        assert!(text(&selected).starts_with("Selected Notes"), "{selected}");
        assert_eq!(runtime.lease.holder(), Some(thread(3)));
        let stopped = runtime.run_call(&thread(3), call("computer", json!({ "stop": true })), true).await;
        assert!(text(&stopped).starts_with("Stopped."), "{stopped}");
        assert_eq!(runtime.lease.holder(), None);
        assert_eq!(runtime.remote.turn_mark(&thread(3)), Some(7), "its turn goes on");
    }
    let said: Vec<CuaLeaseState> = recorded
        .frames
        .lock()
        .unwrap()
        .iter()
        .filter_map(|frame| match frame {
            NodeFrame::CuaEntry(said) => match &said.entry {
                EntryBody::CuaLease { lease } => Some(lease.state.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(said, [CuaLeaseState::Active, CuaLeaseState::Released, CuaLeaseState::Active, CuaLeaseState::Released]);
    assert!(leases_of(&recorded, &thread(3)).is_empty(), "never in a list of this node's");
}

/// A browser session is the hold's, and would end with it: a hold that opened
/// one keeps the desktop when its agent lets go of an app. The next is free of
/// that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_with_a_browser_open_keeps_the_desktop() {
    let Some(mock) = Mock::new("stop-browser") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    settled(&runtime, "browser", json!({ "profile": "isolated" })).await;
    settled(&runtime, "apps", json!({ "select": 42 })).await;
    let agents = mock.agents();
    assert!(text(&done(&runtime, &thread(1)).await).starts_with("Stopped."));
    assert_eq!(runtime.lease.holder(), Some(thread(1)));
    settled(&runtime, "browser", json!({ "steps": [{ "eval": "1" }] })).await;
    assert_eq!(mock.agents(), agents, "on the connection its tabs are of");
    assert_eq!(leases_of(&recorded, &thread(1)), [CuaLeaseState::Active]);

    // One whose steps failed may have opened it all the same.
    runtime.turn_ended(&thread(1));
    std::fs::write(mock.dir.join("log/steps-fail-browser"), "").unwrap();
    settled(&runtime, "browser", json!({ "profile": "isolated" })).await;
    done(&runtime, &thread(1)).await;
    assert_eq!(runtime.lease.holder(), Some(thread(1)));

    runtime.turn_ended(&thread(1));
    settled(&runtime, "apps", json!({ "select": 42 })).await;
    done(&runtime, &thread(1)).await;
    assert_eq!(runtime.lease.holder(), None, "no browser in this hold");
}

/// A stop that failed let go of nothing, and one beside another call of the
/// thread's leaves that call the desktop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_that_failed_or_beside_another_call_keeps_the_desktop() {
    let Some(mock) = Mock::new("stop-fails") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.call(&thread(1), call("apps", json!({ "select": 42 }))).await;
    std::fs::write(mock.dir.join("log/fail-computer"), "").unwrap();
    assert_eq!(done(&runtime, &thread(1)).await["isError"], true);
    assert_eq!(runtime.lease.holder(), Some(thread(1)));
    // The driver's own error, not a tool's result.
    std::fs::write(mock.dir.join("log/says-computer"), json!({ "error": { "code": -32000, "message": "no" } }).to_string()).unwrap();
    assert_eq!(done(&runtime, &thread(1)).await["isError"], true);
    assert_eq!(runtime.lease.holder(), Some(thread(1)));
    assert_eq!(text(&runtime.call(&thread(1), call("computer", json!({}))).await), "Window 88", "its app is still selected");

    runtime.lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
    assert!(text(&done(&runtime, &thread(1)).await).starts_with("Stopped."));
    assert_eq!(runtime.lease.holder(), Some(thread(1)), "another call is under way");
    runtime.lease.done_with_call(&thread(1));
    assert_eq!(leases_of(&recorded, &thread(1)), [CuaLeaseState::Active]);
    done(&runtime, &thread(1)).await;
    assert_eq!(runtime.lease.holder(), None);
}

/// A call of a hold that ended comes late: it never takes the connection
/// from the hold that has the desktop now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_call_of_an_ended_hold_never_takes_the_connection() {
    let Some(mock) = Mock::new("packed-late") else { return };
    let (runtime, _) = runtime(&mock).await;
    let supervisor = &runtime.supervisor;
    let (_, now) = supervisor.agent_for(&(thread(2), 5)).await.unwrap().unwrap();
    assert!(supervisor.agent_for(&(thread(1), 4)).await.unwrap().is_none());
    supervisor.retire_agent(&[(thread(1), 4)]).await;
    let (_, still) = supervisor.agent_for(&(thread(2), 5)).await.unwrap().unwrap();
    assert!(Arc::ptr_eq(&now, &still) && !still.closed());
    assert_eq!(mock.agents().len(), 1);
    // A thread that holds nothing is given no number.
    assert_eq!(runtime.hold_of(&thread(1)), None);
    runtime.lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
    let hold = runtime.hold_of(&thread(1));
    assert!(hold.is_some() && runtime.hold_of(&thread(1)) == hold);
}

/// The daemon gone, no proxy is started to it: the agents' would open the
/// person's own driver in its place. The generation ends instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_connection_is_made_to_a_daemon_that_is_gone() {
    let Some(mock) = Mock::new("packed-gone") else { return };
    let (runtime, _) = runtime(&mock).await;
    let hold = (thread(1), 1);
    runtime.supervisor.agent_for(&hold).await.unwrap().unwrap();
    std::fs::remove_file(mock.dir.join("run/d.sock")).unwrap();
    runtime.supervisor.retire_agent(std::slice::from_ref(&hold)).await;
    assert_eq!(mock.agents().len(), 1, "no proxy with no daemon's socket to go to");
    assert!(!runtime.supervisor.running());
    assert!(!alive(mock.serves()[0]["pid"].as_u64().unwrap()));
    let result = runtime.call(&thread(1), call("apps", json!({}))).await;
    assert!(text(&result).starts_with("Apps with visible windows"), "the next call starts afresh: {result}");
    assert_eq!(mock.serves().len(), 2);
}

/// The cursor setting is the daemon's: it is restarted for it at once while
/// nobody drives, and never under a thread that does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cursor_setting_restarts_the_driver_only_between_holds() {
    let Some(mock) = Mock::new("overlay") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let shown = ComputerUseSettings::default();
    let hidden = ComputerUseSettings { cursor_highlight: false, ..shown };
    let overlays = |mock: &Mock| {
        let mut serves = mock.serves();
        serves.sort_by_key(|serve| std::fs::metadata(mock.dir.join(format!("log/serve-{}.json", serve["pid"]))).unwrap().modified().unwrap());
        serves.iter().map(|serve| !serve["args"].as_array().unwrap().contains(&json!("--no-overlay"))).collect::<Vec<bool>>()
    };
    // Not running: the setting waits for the first start.
    runtime.apply_settings(hidden).await;
    assert!(mock.serves().is_empty());
    runtime.list_tools().await.unwrap();
    assert_eq!(overlays(&mock), [false]);
    // Running, and nobody drives: restarted at once.
    runtime.apply_settings(shown).await;
    assert_eq!(overlays(&mock), [false, true]);
    runtime.apply_settings(ComputerUseSettings { pip_fps: 4, ..shown }).await;
    assert_eq!(mock.serves().len(), 2, "another setting restarts nothing");

    // Under a hold it waits, however often it is looked at.
    runtime.call(&thread(1), call("apps", json!({ "select": 42 }))).await;
    runtime.apply_settings(hidden).await;
    runtime.restart_for_cursor().await;
    assert_eq!(text(&runtime.call(&thread(1), call("computer", json!({}))).await), "Window 88", "the hold goes on undisturbed");
    assert_eq!(mock.serves().len(), 2);
    assert!(runtime.supervisor.cursor_waits());
    // The hold ends: the daemon with it, and no connection is made to one on
    // its way out. The next hold's first call starts it as it is set.
    let agents = mock.agents().len();
    recorded.running.lock().unwrap().remove(&thread(1));
    runtime.sweep();
    runtime.end_sessions().await;
    assert!(!runtime.supervisor.running() && !runtime.supervisor.cursor_waits());
    assert!(!recorded.statuses.lock().unwrap().last().unwrap().running, "the hub is told");
    runtime.restart_for_cursor().await;
    assert_eq!((overlays(&mock), mock.agents().len()), (vec![false, true], agents));
    runtime.call(&thread(2), call("apps", json!({}))).await;
    assert_eq!(overlays(&mock), [false, true, false]);

    // The same when that call comes before anything is tidied.
    runtime.apply_settings(shown).await;
    recorded.running.lock().unwrap().remove(&thread(2));
    runtime.sweep();
    recorded.running.lock().unwrap().insert(thread(1));
    runtime.call(&thread(1), call("apps", json!({}))).await;
    assert_eq!(overlays(&mock), [false, true, false, true]);
}

/// `apps` names the process, `computer` the window: the live frames follow
/// the two together, and the steps say which app they were in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_frames_follow_the_window_the_packed_tools_work_in() {
    let Some(mock) = Mock::new("packed-pip") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let at = |runtime: &Arc<CuaRuntime>| locked(&runtime.pip).threads.get(&thread(1)).map(|of| (of.target, of.app.clone())).unwrap_or_default();
    let notes = || Some("Notes".to_owned());
    runtime.set_watched([thread(1)]);
    runtime.call(&thread(1), call("apps", json!({}))).await;
    assert_eq!(at(&runtime), (None, None), "a list selects nothing");
    runtime.call(&thread(1), call("apps", json!({ "launch": "Notes" }))).await;
    assert_eq!(at(&runtime), (None, notes()), "no window is known yet");
    runtime.call(&thread(1), call("computer", json!({}))).await;
    assert_eq!(at(&runtime), (Some((7007, 88)), notes()));
    assert!(runtime.take_frame(&thread(1)).await);
    let read = mock.calls_with().into_iter().rfind(|call| call["name"] == "get_window_state").unwrap();
    assert_eq!((&read["arguments"]["pid"], &read["arguments"]["window_id"], &read["agent"]), (&json!(7007), &json!(88), &json!(false)));
    let frame = recorded.pips.lock().unwrap().last().cloned().unwrap();
    assert_eq!((frame.active_app, frame.last_action_label.as_deref()), (notes(), Some("Looked at the window")));

    runtime.call(&thread(1), call("computer", json!({ "window": 90 }))).await;
    assert_eq!(at(&runtime).0, Some((7007, 90)), "another of its windows");
    runtime.call(&thread(1), call("apps", json!({ "select": 51 }))).await;
    assert_eq!(at(&runtime).0, None, "another app: never the last one's window");
    runtime.call(&thread(1), call("computer", json!({ "view": 1, "actions": [{ "insert": "hunter2" }] }))).await;
    assert_eq!(at(&runtime).0, Some((51, 88)));
    runtime.call(&thread(1), call("computer", json!({ "stop": true }))).await;
    assert_eq!(at(&runtime), (None, None));
    runtime.call(&thread(1), call("computer", json!({}))).await;
    assert_eq!(at(&runtime).0, None, "a refused look is nowhere");

    // With no window, the desktop's: small, a JPEG, and the agent's own
    // points on the desktop left as they are.
    assert!(runtime.take_frame(&thread(1)).await);
    let desktop = mock.calls_with().into_iter().rfind(|call| call["name"] == "get_desktop_state").unwrap();
    assert_eq!(desktop["arguments"], json!({ "max_image_dimension": 960, "screenshot_format": "jpeg", "display_only": true }));
    assert_eq!(desktop["agent"], false);

    let steps: Vec<(String, Option<String>)> = recorded
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(_, _, _, entry)| match entry {
            EntryBody::CuaAction { action } if action.status == CuaActionStatus::Running => Some((action.summary.clone(), action.app_name.clone())),
            _ => None,
        })
        .collect();
    let step = |summary: &str, app: Option<&str>| (summary.to_owned(), app.map(str::to_owned));
    assert_eq!(steps[..3], [step("Listed open apps", None), step("Opened Notes", Some("Notes")), step("Looked at the window", Some("Notes"))]);
    assert!(steps.contains(&step("Typed text", Some("Notes"))), "{steps:?}");
    assert!(!serde_json::to_string(&*recorded.entries.lock().unwrap()).unwrap().contains("hunter2"), "what was typed is never kept");
}

/// Only a packed call that does something wakes the live frames.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_packed_look_wakes_no_frame_and_a_step_does() {
    let Some(mock) = Mock::new("packed-wake") else { return };
    let (runtime, _) = runtime(&mock).await;
    let woken = || async { tokio::time::timeout(Duration::ZERO, runtime.pip_wake.notified()).await.is_ok() };
    for (name, arguments, wakes) in [
        ("apps", json!({}), false),
        ("apps", json!({ "select": 42 }), true),
        ("computer", json!({}), false),
        ("computer", json!({ "actions": [{ "key": "enter" }] }), true),
        ("browser", json!({}), false),
        ("browser", json!({ "profile": "isolated" }), true),
        ("browser", json!({ "steps": [{ "eval": "1" }] }), true),
        ("computer", json!({ "stop": true }), false),
    ] {
        settled(&runtime, name, arguments.clone()).await;
        assert_eq!(woken().await, wakes, "{name} {arguments}");
    }
}

/// The node's own looks take turns on the observer: a live frame waits for
/// none, and never costs a look at the permissions its answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_frame_gives_way_to_a_look_at_the_driver() {
    let Some(mock) = Mock::new("packed-observe") else { return };
    let (runtime, _) = runtime(&mock).await;
    runtime.call(&thread(1), call("apps", json!({}))).await;
    runtime.set_watched([thread(1)]);
    let one = runtime.supervisor.try_observe().unwrap();
    assert!(!runtime.take_frame(&thread(1)).await, "skipped, not refused by the driver");
    drop(one);
    assert!(runtime.take_frame(&thread(1)).await);
}

/// A `browser` call that names its browser selects it for `computer`, as the
/// driver has it: the window `computer` is then in is never taken for the app
/// selected before, and its owner is asked after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_frames_follow_the_browser_a_browser_call_selects() {
    let Some(mock) = Mock::new("packed-rebind") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let at = |runtime: &Arc<CuaRuntime>| locked(&runtime.pip).threads.get(&thread(1)).map(|of| (of.target, of.app.clone())).unwrap_or_default();
    let app = |name: &str| Some(name.to_owned());
    let looks = |mock: &Mock| mock.calls_with().iter().filter(|call| call["name"] == "list_windows").inspect(|call| assert_eq!(call["agent"], false, "on the node's own connection")).count();
    let steps = |recorded: &Recorded| -> Vec<Option<String>> {
        let entries = recorded.entries.lock().unwrap();
        entries.iter().filter_map(|(_, _, _, entry)| if let EntryBody::CuaAction { action } = entry { (action.tool == "computer" && action.status == CuaActionStatus::Completed).then(|| action.app_name.clone()) } else { None }).collect()
    };
    runtime.set_watched([thread(1)]);
    settled(&runtime, "apps", json!({ "launch": "Notes" })).await;
    settled(&runtime, "computer", json!({})).await;
    assert_eq!((at(&runtime), looks(&mock)), ((Some((7007, 88)), app("Notes")), 0), "an app apps named is not asked after");

    settled(&runtime, "browser", json!({ "profile": "isolated" })).await;
    assert_eq!(at(&runtime), (Some((9100, 91)), app("Chromium")), "the browser's own process, never Notes', before any look at it");
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(at(&runtime), (Some((9100, 91)), app("Chromium")));
    let desktops = count(&mock, "get_desktop_state");
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(count(&mock, "get_desktop_state"), desktops, "the browser's window, not the person's desktop");
    let frame = recorded.pips.lock().unwrap().last().cloned().unwrap();
    assert_eq!((frame.mime_type.as_str(), frame.active_app), ("image/jpeg", app("Chromium")));
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(looks(&mock), 0, "its name is known");
    assert_eq!(steps(&recorded), [app("Notes"), app("Chromium"), app("Chromium")], "no step in the browser says Notes");

    // One in the page of the browser it is in already selects nothing else.
    settled(&runtime, "browser", json!({ "steps": [{ "eval": "1" }] })).await;
    assert_eq!(at(&runtime).0, Some((9100, 91)));
    // By its app, by its process, and by its window too.
    settled(&runtime, "browser", json!({ "app": "Google Chrome" })).await;
    assert_eq!(at(&runtime), (Some((9200, 92)), app("Google Chrome")));
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(at(&runtime), (Some((9200, 92)), app("Google Chrome")));
    settled(&runtime, "browser", json!({ "pid": 9100, "window_id": 91 })).await;
    assert_eq!(at(&runtime), (Some((9100, 91)), None), "both named: followed at once");
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(at(&runtime), (Some((9100, 91)), app("Chromium")));

    // A failed one may have selected its browser first, so the driver is asked;
    // so may an `apps` whose app would not come forward.
    let failed = |said: &str| json!({ "content": [{ "type": "text", "text": said }], "isError": true }).to_string();
    settled(&runtime, "apps", json!({ "select": 42 })).await;
    std::fs::write(mock.dir.join("log/result-browser"), failed("attach: closed")).unwrap();
    settled(&runtime, "browser", json!({ "pid": 9200 })).await;
    assert_eq!(at(&runtime), (None, None), "still 42, which has no window listed");
    settled(&runtime, "apps", json!({ "select": 42 })).await;
    std::fs::write(mock.dir.join("log/result-apps"), failed("focus refused")).unwrap();
    settled(&runtime, "apps", json!({ "select": 9200, "focus": true })).await;
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(at(&runtime), (Some((9200, 92)), app("Google Chrome")), "never the app selected before");

    // Its owner not found: no window is followed, rather than a wrong one.
    settled(&runtime, "computer", json!({ "stop": true })).await;
    settled(&runtime, "computer", json!({ "window": 77 })).await;
    settled(&runtime, "apps", json!({ "select": 9200 })).await;
    locked(&runtime.pip).threads.get_mut(&thread(1)).unwrap().selected = None;
    settled(&runtime, "computer", json!({ "window": 77 })).await;
    assert_eq!(at(&runtime), (None, None));
}

/// Work in web pages alone, with no `computer` call to name a window: the live
/// frames are the browser's window or none, never the person's desktop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_frames_of_web_work_are_never_the_persons_desktop() {
    let Some(mock) = Mock::new("packed-web") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let at = |runtime: &Arc<CuaRuntime>| locked(&runtime.pip).threads.get(&thread(1)).map(|of| (of.target, of.app.clone())).unwrap_or_default();
    let app = |name: &str| Some(name.to_owned());
    let log = |name: &str| mock.dir.join("log").join(name);
    let isolated = || settled(&runtime, "browser", json!({ "profile": "isolated", "steps": [{ "eval": "1" }] }));
    runtime.set_watched([thread(1)]);

    // While the first call runs, no window is known: there is no frame.
    std::fs::write(log("hang-browser"), "").unwrap();
    let running = {
        let runtime = runtime.clone();
        tokio::spawn(async move { settled(&runtime, "browser", json!({ "profile": "isolated" })).await })
    };
    for _ in 0..200 {
        if mock.ran("browser") == 1 && !log("hang-browser").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(mock.ran("browser"), 1);
    assert!(!runtime.take_frame(&thread(1)).await, "none, rather than the desktop");
    running.abort();
    let _ = running.await;
    // The driver is done with it only once it is started again.
    runtime.shutdown().await;

    // Found with no `computer` call, and asked after once.
    let asked = |mock: &Mock| mock.calls_with().iter().filter(|call| call["name"] == "apps").inspect(|call| assert_eq!((&call["agent"], &call["arguments"]), (&json!(true), &json!({})), "on the hold's own connection")).count();
    let before = asked(&mock);
    isolated().await;
    assert_eq!(at(&runtime), (Some((9100, 91)), app("Chromium")));
    assert!(runtime.take_frame(&thread(1)).await);
    let frame = recorded.pips.lock().unwrap().last().cloned().unwrap();
    assert_eq!((frame.mime_type.as_str(), frame.active_app), ("image/jpeg", app("Chromium")));
    isolated().await;
    settled(&runtime, "browser", json!({ "steps": [{ "eval": "1" }] })).await;
    std::fs::write(log("steps-fail-browser"), "").unwrap();
    assert_eq!(isolated().await["isError"], true);
    assert_eq!(at(&runtime), (Some((9100, 91)), app("Chromium")), "the same browser keeps its window, a failed step's too");
    assert_eq!(asked(&mock), before + 1);
    assert!(!recorded.entries.lock().unwrap().iter().any(|(_, _, _, entry)| matches!(entry, EntryBody::CuaAction { action } if action.tool == "apps")), "no step of the agent's");

    // Minimized: no frame this time, and the window is kept.
    std::fs::write(log("hidden-91"), "").unwrap();
    assert!(!runtime.take_frame(&thread(1)).await);
    assert_eq!(at(&runtime).0, Some((9100, 91)));
    std::fs::remove_file(log("hidden-91")).unwrap();
    // Closed: forgotten. The driver starts its own browser again as another
    // process, which is asked after.
    std::fs::write(log("closed-91"), "").unwrap();
    assert!(!runtime.take_frame(&thread(1)).await);
    assert_eq!(at(&runtime).0, None);
    assert!(!runtime.take_frame(&thread(1)).await, "it has none");
    isolated().await;
    assert_eq!(at(&runtime), (Some((9101, 94)), app("Chromium")));
    assert!(runtime.take_frame(&thread(1)).await);
    settled(&runtime, "computer", json!({})).await;
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(at(&runtime), (Some((9101, 94)), app("Chromium")));

    // Another profile is another browser; so is the person's own, which
    // `computer` is not moved to.
    settled(&runtime, "browser", json!({ "profile": "isolated:work" })).await;
    assert_eq!(at(&runtime).0, Some((9300, 93)));
    settled(&runtime, "browser", json!({ "profile": "existing" })).await;
    assert_eq!(at(&runtime), (Some((9200, 92)), app("Google Chrome")));
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(at(&runtime), (Some((9300, 93)), app("Chromium")), "computer is still in the one it had");
    // Its process then named, it is selected too.
    settled(&runtime, "browser", json!({ "profile": "existing" })).await;
    settled(&runtime, "browser", json!({ "pid": 9200 })).await;
    assert_eq!(at(&runtime).0, None, "by its process alone, found as a frame is due");
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(at(&runtime), (Some((9200, 92)), app("Google Chrome")));
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(at(&runtime), (Some((9200, 92)), app("Google Chrome")));
    // One that closed its window and has another: the next frame is of that.
    std::fs::write(log("closed-92"), "").unwrap();
    std::fs::write(log("reopened-92"), "").unwrap();
    assert!(!runtime.take_frame(&thread(1)).await);
    drop(runtime.where_look.lock().await);
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(at(&runtime).0, Some((9200, 192)));

    // An app whose window is not found, and a driver that does not say where
    // the agent is: no frame.
    settled(&runtime, "apps", json!({ "select": 42 })).await;
    assert!(!runtime.take_frame(&thread(1)).await);
    std::fs::write(log("result-apps"), json!({ "content": [{ "type": "text", "text": "Said another way" }] }).to_string()).unwrap();
    isolated().await;
    assert_eq!(at(&runtime), (None, None));
    assert!(!runtime.take_frame(&thread(1)).await);
    isolated().await;
    assert_eq!(at(&runtime).0, Some((9101, 94)), "asked again while it is not known");
    assert!(!mock.calls().contains(&"get_desktop_state".to_owned()), "never once the desktop");

    // It lets go: at no app, the frames are the desktop's again.
    settled(&runtime, "computer", json!({ "stop": true })).await;
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(count(&mock, "get_desktop_state"), 1);
}

/// The window and app thread 1's live frames are of.
fn followed(runtime: &CuaRuntime) -> (Option<(u32, u32)>, Option<String>) {
    locked(&runtime.pip).threads.get(&thread(1)).map(|of| (of.target, of.app.clone())).unwrap_or_default()
}

/// Waits until the stand-in has run `tool` `times`.
async fn ran(mock: &Mock, tool: &str, times: usize) {
    let began = std::time::Instant::now();
    while mock.ran(tool) < times && began.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(mock.ran(tool), times, "{tool}, after {:?}: the stand-in was given {:?}", began.elapsed(), mock.calls());
}

/// A call of thread 1's under way.
fn begun(runtime: &Arc<CuaRuntime>, name: &'static str, arguments: Value) -> tokio::task::JoinHandle<Value> {
    let runtime = runtime.clone();
    tokio::spawn(async move { runtime.call(&thread(1), call(name, arguments)).await })
}

/// Any call cancelled has the driver end the agent's browser session: asking
/// where the agent is, for the live frames alone, never cancels one, however
/// late the answer, and the agent's next call waits for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_look_for_the_window_never_costs_the_agent_its_browser() {
    let Some(mock) = Mock::new("packed-slow-look") else { return };
    let (runtime, _) = runtime(&mock).await;
    let slow = mock.dir.join("log/slow-apps");
    let cancelled = mock.dir.join("log/cancelled.log");
    let steps = || json!({ "steps": [{ "eval": "1" }] });
    runtime.set_watched([thread(1)]);
    runtime.call(&thread(1), call("apps", json!({}))).await;

    std::fs::write(&slow, "").unwrap();
    let result = tokio::time::timeout(Duration::from_secs(10), runtime.call(&thread(1), call("browser", json!({ "profile": "isolated" })))).await;
    assert_eq!(result.expect("the call waits for no look")["isError"], false);
    ran(&mock, "apps", 2).await;
    assert_eq!(followed(&runtime), (None, None));
    assert!(!runtime.take_frame(&thread(1)).await, "not known yet: no frame");
    // One its harness gives up on while it waits was never sent.
    let given_up = begun(&runtime, "browser", steps());
    let next = begun(&runtime, "browser", steps());
    tokio::time::sleep(super::OWNER_WAIT + Duration::from_millis(500)).await;
    given_up.abort();
    assert!(given_up.await.unwrap_err().is_cancelled());
    assert!(!next.is_finished(), "it waits, and is not refused as busy");
    assert_eq!(count(&mock, "browser"), 1);

    std::fs::remove_file(&slow).unwrap();
    assert_eq!(next.await.unwrap()["isError"], false);
    assert_eq!(count(&mock, "browser"), 2);
    assert_eq!(followed(&runtime), (Some((9100, 91)), Some("Chromium".into())), "a late answer still counts");
    assert!(!cancelled.exists(), "the driver was told of nothing cancelled");
    assert_eq!((abandoned(&runtime), mock.serves().len()), (0, 1));
    let said = text(&runtime.call(&thread(1), call("apps", json!({}))).await);
    assert!(said.contains("Selected: 9100."), "the agent is still in its browser: {said}");

    // Stopped by the person while it waits: never sent.
    std::fs::write(&slow, "").unwrap();
    runtime.call(&thread(1), call("browser", json!({ "profile": "isolated:work" }))).await;
    let waits = begun(&runtime, "browser", steps());
    tokio::time::sleep(Duration::from_millis(200)).await;
    runtime.control(CuaControl::StopThread { thread: thread(1) }).await.unwrap();
    assert!(text(&waits.await.unwrap()).contains("stopped"));
    assert_eq!(count(&mock, "browser"), 3);
    assert!(!cancelled.exists());
}

/// A driver stuck at the node's own question is as stuck for the agent's next
/// call, which has its whole time before the driver is reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_look_the_driver_never_answers_is_ended_by_the_call_that_waited_for_it() {
    let Some(mock) = Mock::new("packed-stuck-look") else { return };
    let (runtime, _) = runtime_waiting(&mock, CallWaits { long: Duration::from_secs(4), ..short_waits() }).await;
    runtime.call(&thread(1), call("apps", json!({}))).await;
    hang(&mock, "apps");
    runtime.call(&thread(1), call("browser", json!({ "profile": "isolated" }))).await;
    let said = text(&runtime.call(&thread(1), call("browser", json!({ "steps": [{ "eval": "1" }] }))).await);
    assert!(said.contains("wasn't run") && said.contains("The driver was reset"), "{said}");
    assert_eq!(count(&mock, "browser"), 1);
    assert!(!runtime.supervisor.running());
    settled(&runtime, "browser", json!({ "profile": "isolated" })).await;
    assert_eq!(followed(&runtime).0, Some((9100, 91)));
}

/// Pill knows where the agent is only as the driver has it: a browser it left
/// or lost is never taken for the one it is in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_browser_the_agent_is_in_is_known_as_the_driver_has_it() {
    let Some(mock) = Mock::new("packed-where") else { return };
    let (runtime, _) = runtime(&mock).await;
    let log = |name: &str| mock.dir.join("log").join(name);
    let isolated = || json!({ "profile": "isolated" });
    let steps = || json!({ "steps": [{ "eval": "1" }] });
    let chromium = || Some("Chromium".to_owned());
    runtime.set_watched([thread(1)]);

    // Naming none after the person's own, the agent is back in its own.
    settled(&runtime, "browser", isolated()).await;
    settled(&runtime, "browser", json!({ "profile": "existing" })).await;
    assert_eq!(followed(&runtime).0, Some((9200, 92)));
    std::fs::write(log("slow-apps"), "").unwrap();
    runtime.call(&thread(1), call("browser", steps())).await;
    assert_eq!(followed(&runtime), (None, None), "never the person's while it is asked");
    assert!(!runtime.take_frame(&thread(1)).await);
    std::fs::remove_file(log("slow-apps")).unwrap();
    drop(runtime.where_look.lock().await);
    assert_eq!(followed(&runtime), (Some((9100, 91)), chromium()));
    assert!(runtime.take_frame(&thread(1)).await);

    // Its call cancelled, the driver let go of it: none named is the person's.
    settled(&runtime, "browser", isolated()).await;
    std::fs::write(log("slow-browser"), "").unwrap();
    let before = mock.ran("browser");
    let running = begun(&runtime, "browser", isolated());
    ran(&mock, "browser", before + 1).await;
    running.abort();
    let _ = running.await;
    for _ in 0..400 {
        if log("cancelled.log").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    std::fs::remove_file(log("slow-browser")).unwrap();
    settled(&runtime, "browser", steps()).await;
    assert_eq!(followed(&runtime).0, Some((9200, 92)));

    // Its window closed with no frame to notice, the same profile is another
    // process, which `computer` is then in.
    settled(&runtime, "browser", isolated()).await;
    assert_eq!(followed(&runtime).0, Some((9100, 91)));
    std::fs::write(log("closed-91"), "").unwrap();
    settled(&runtime, "browser", isolated()).await;
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(followed(&runtime), (Some((9101, 94)), chromium()));
    assert!(runtime.take_frame(&thread(1)).await);

    // A driver started again has the agent nowhere.
    runtime.stop_driver("a test").await;
    std::fs::remove_file(log("closed-91")).unwrap();
    settled(&runtime, "browser", isolated()).await;
    assert_eq!(followed(&runtime), (Some((9100, 91)), chromium()));
    assert!(runtime.take_frame(&thread(1)).await);
}

/// The driver's own browser, started again, may have the window number of the
/// one before (X11 gives it so): the old process's frame refused, in each
/// system's words, the frames are the new one's with no other call.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_browser_started_again_with_the_same_window_has_frames_again() {
    for (name, said) in [("linux", GONE_ON_LINUX), ("windows", GONE_ON_WINDOWS), ("windows-taken", TAKEN_ON_WINDOWS)] {
        let Some(mock) = Mock::new(&format!("packed-restarted-{name}")) else { return };
        let (runtime, recorded) = runtime(&mock).await;
        let isolated = || json!({ "profile": "isolated" });
        let looks = || count(&mock, "apps");
        runtime.set_watched([thread(1)]);
        settled(&runtime, "browser", isolated()).await;
        assert_eq!(followed(&runtime).0, Some((9100, 91)), "{name}");
        assert!(runtime.take_frame(&thread(1)).await, "{name}");

        // Neither call can tell: the same profile, and the same window.
        std::fs::write(mock.dir.join("log/restarted-91"), said).unwrap();
        settled(&runtime, "browser", isolated()).await;
        settled(&runtime, "computer", json!({})).await;
        assert_eq!(followed(&runtime).0, Some((9100, 91)), "{name}");
        let before = looks();
        assert!(!runtime.take_frame(&thread(1)).await, "{name}");
        drop(runtime.where_look.lock().await);
        assert_eq!(followed(&runtime), (Some((9101, 91)), Some("Chromium".into())), "{name}");
        assert_eq!(looks(), before + 1, "{name}: asked once");
        assert!(runtime.take_frame(&thread(1)).await, "{name}");

        // It stays the one followed, and `computer`'s step there names it as
        // it begins, not only once it ends.
        let said = recorded.entries.lock().unwrap().len();
        settled(&runtime, "computer", json!({})).await;
        let steps: Vec<_> = recorded.entries.lock().unwrap()[said..].iter().filter_map(|(_, _, _, entry)| if let EntryBody::CuaAction { action } = entry { Some((action.status, action.app_name.clone())) } else { None }).collect();
        assert_eq!(steps, [(CuaActionStatus::Running, Some("Chromium".into())), (CuaActionStatus::Completed, Some("Chromium".into()))], "{name}");
        settled(&runtime, "browser", isolated()).await;
        settled(&runtime, "browser", json!({ "steps": [{ "eval": "1" }] })).await;
        assert_eq!(followed(&runtime), (Some((9101, 91)), Some("Chromium".into())), "{name}");
        assert!(runtime.take_frame(&thread(1)).await, "{name}");
        assert!(!mock.calls().contains(&"get_desktop_state".to_owned()), "{name}: never the desktop");
    }
}

/// Closed while the agent is at a long call, its window is asked after by that
/// call's end: the driver takes no question meanwhile, and nothing is lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_browser_lost_during_a_call_is_found_as_the_call_ends() {
    let Some(mock) = Mock::new("packed-lost-in-call") else { return };
    let (runtime, _) = runtime(&mock).await;
    let log = |name: &str| mock.dir.join("log").join(name);
    let isolated = || json!({ "profile": "isolated" });
    runtime.set_watched([thread(1)]);
    settled(&runtime, "browser", isolated()).await;
    std::fs::write(log("slow-browser"), "").unwrap();
    let before = mock.ran("browser");
    let running = begun(&runtime, "browser", isolated());
    ran(&mock, "browser", before + 1).await;
    std::fs::write(log("restarted-91"), GONE_ON_LINUX).unwrap();
    assert!(!runtime.take_frame(&thread(1)).await);
    drop(runtime.where_look.lock().await);
    assert_eq!(followed(&runtime).0, None);
    std::fs::remove_file(log("slow-browser")).unwrap();
    assert_eq!(running.await.unwrap()["isError"], false);
    drop(runtime.where_look.lock().await);
    assert_eq!(followed(&runtime).0, Some((9101, 91)));
    assert!(runtime.take_frame(&thread(1)).await);
    assert!(!log("cancelled.log").exists());
    assert_eq!((abandoned(&runtime), mock.serves().len()), (0, 1));
}

/// An app selected and not brought forward is where the agent is, and the
/// browser it was in before is not: a `browser` call that names none is asked
/// after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_browser_left_by_a_failed_focus_is_not_the_one_the_agent_is_in() {
    let Some(mock) = Mock::new("packed-failed-focus") else { return };
    let (runtime, _) = runtime(&mock).await;
    let failed = json!({ "content": [{ "type": "text", "text": "focus refused" }], "isError": true });
    let steps = || json!({ "steps": [{ "eval": "1" }] });
    runtime.set_watched([thread(1)]);
    settled(&runtime, "browser", json!({ "profile": "isolated" })).await;
    std::fs::write(mock.dir.join("log/result-apps"), failed.to_string()).unwrap();
    settled(&runtime, "apps", json!({ "select": 5150, "focus": true })).await;
    assert_eq!(locked(&runtime.pip).threads.get(&thread(1)).unwrap().browser, None);
    // The app is no browser: the driver chooses the person's.
    settled(&runtime, "browser", steps()).await;
    assert_eq!(followed(&runtime).0, Some((9200, 92)));
    assert!(runtime.take_frame(&thread(1)).await);
}

/// A first call that got the agent into no app leaves it at the desktop, as it
/// was; one that may have is asked after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_that_did_not_open_leaves_the_frames_the_desktops() {
    let Some(mock) = Mock::new("packed-nowhere") else { return };
    let (runtime, _) = runtime(&mock).await;
    let says = |said: &str, failed: bool| {
        let result = json!({ "content": [{ "type": "text", "text": said }], "isError": failed });
        std::fs::write(mock.dir.join("log/says-apps"), json!({ "result": result }).to_string()).unwrap();
    };
    runtime.set_watched([thread(1)]);
    for (said, failed) in [("No app named Nots.", true), ("Launched Notes. It has no process yet.", false)] {
        says(said, failed);
        settled(&runtime, "apps", json!({ "launch": "Nots" })).await;
        assert!(runtime.take_frame(&thread(1)).await, "{said}");
    }
    let long = "x".repeat(70_000);
    let said = text(&settled(&runtime, "browser", json!({ "steps": [{ "eval": long }] })).await);
    assert!(said.contains("Nothing was sent"), "{said}");
    assert!(runtime.take_frame(&thread(1)).await, "never sent");
    assert_eq!(count(&mock, "get_desktop_state"), 3);

    // It selected the app and did not bring it forward.
    let failed = json!({ "content": [{ "type": "text", "text": "focus refused" }], "isError": true });
    std::fs::write(mock.dir.join("log/result-apps"), failed.to_string()).unwrap();
    settled(&runtime, "apps", json!({ "select": 9200, "focus": true })).await;
    assert_eq!(followed(&runtime), (Some((9200, 92)), Some("Google Chrome".into())));
    assert!(runtime.take_frame(&thread(1)).await);
    assert_eq!(count(&mock, "get_desktop_state"), 3);
}

/// A frame of the desktop begun before the agent went into its browser is not
/// shown as the browser's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_desktop_frame_taken_as_the_agent_leaves_it_is_not_sent() {
    let Some(mock) = Mock::new("packed-leaves") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    let slow = mock.dir.join("log/slow-get_desktop_state");
    runtime.call(&thread(1), call("apps", json!({}))).await;
    runtime.set_watched([thread(1)]);
    std::fs::write(&slow, "").unwrap();
    let frame = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.take_frame(&thread(1)).await })
    };
    ran(&mock, "get_desktop_state", 1).await;
    settled(&runtime, "browser", json!({ "profile": "isolated" })).await;
    std::fs::remove_file(&slow).unwrap();
    assert!(!frame.await.unwrap());
    assert!(recorded.pips.lock().unwrap().is_empty());
    assert!(runtime.take_frame(&thread(1)).await, "the browser's");
}

/// The frames' head names an app once the call that asks for it was in it, and
/// a window's owner with no name is asked after once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_is_named_only_once_the_agent_is_in_it() {
    let Some(mock) = Mock::new("packed-named") else { return };
    let (runtime, _) = runtime(&mock).await;
    let named = |runtime: &Arc<CuaRuntime>| locked(&runtime.pip).threads.get(&thread(1)).and_then(|of| of.app.clone());
    settled(&runtime, "apps", json!({ "launch": "Notes" })).await;
    settled(&runtime, "computer", json!({})).await;
    // Once: the stand-in reads it as it is told of a cancel, which may be after the next
    // call is begun, and half written it would end the stand-in.
    std::fs::write(mock.dir.join("log/unwinds"), "0").unwrap();
    for (tool, arguments) in [("apps", json!({ "launch": "Mail" })), ("browser", json!({ "app": "Google Chrome" }))] {
        hang(&mock, tool);
        let before = mock.ran(tool);
        let mut running = begun(&runtime, tool, arguments);
        tokio::select! {
            () = ran(&mock, tool, before + 1) => {}
            said = &mut running => panic!("{tool} was to hang, and was answered: {said:?}"),
        }
        assert_eq!(named(&runtime).as_deref(), Some("Notes"), "{tool}: the picture is still Notes'");
        running.abort();
        let _ = running.await;
    }

    let looks = || count(&mock, "list_windows");
    settled(&runtime, "apps", json!({ "select": 42 })).await;
    locked(&runtime.pip).threads.get_mut(&thread(1)).unwrap().selected = Some((42, None));
    let before = looks();
    for _ in 0..3 {
        settled(&runtime, "computer", json!({})).await;
    }
    assert_eq!(looks(), before + 1, "once");
    settled(&runtime, "computer", json!({ "window": 90 })).await;
    assert_eq!(looks(), before + 2, "another window's may have one");

    // Left by its process and come back to, it is named again.
    for _ in 0..2 {
        settled(&runtime, "browser", json!({ "pid": 9200 })).await;
        settled(&runtime, "computer", json!({})).await;
        assert_eq!(named(&runtime).as_deref(), Some("Google Chrome"));
        settled(&runtime, "browser", json!({ "pid": 9100 })).await;
    }
}

/// A call the driver would hang up on is refused here, in words that say what
/// to do; the connection, the daemon and the app selected stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_too_long_for_the_driver_is_refused_and_costs_nothing() {
    let Some(mock) = Mock::new("packed-long") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.call(&thread(1), call("apps", json!({ "select": 42 }))).await;
    let insert = |text: String| call("computer", json!({ "actions": [{ "insert": text }] }));
    // The last `computer` call's, whatever else was asked since.
    let last = |mock: &Mock| std::fs::read_to_string(mock.dir.join("log/sizes.log")).unwrap().lines().rev().find_map(|line| line.strip_prefix("computer ")).unwrap().parse::<usize>().unwrap();
    runtime.call(&thread(1), insert(String::new())).await;
    let room = super::supervisor::AGENT_LINE_MOST - last(&mock);
    // As long as the driver reads: run, and it stays connected.
    let result = runtime.call(&thread(1), insert("s".repeat(room))).await;
    assert_eq!(text(&result), "Window 88", "{result}");
    assert_eq!(last(&mock), 65_536);
    let ran = count(&mock, "computer");
    for long in ["s".repeat(room + 1), "s".repeat(200_000)] {
        let refused = runtime.call(&thread(1), insert(long)).await;
        assert_eq!(refused["isError"], true);
        let said = text(&refused);
        assert!(said.starts_with("computer wasn't run on this machine: the call is ") && said.contains("65536 at most") && said.contains("in smaller parts"), "{said}");
        assert!(!said.contains("ask_raise") && !said.contains("sss"), "no setup card, and not the text: {said}");
    }
    assert_eq!(count(&mock, "computer"), ran, "never sent");
    assert_eq!(failures_of(&recorded, &thread(1)).last().and_then(|(_, _, kind)| *kind), Some(pill_proto::cua::CuaErrorKind::Other));
    assert_eq!(abandoned(&runtime), 0, "the driver is at nothing");
    assert_eq!(text(&runtime.call(&thread(1), call("computer", json!({}))).await), "Window 88", "the app is still selected");
    assert_eq!((mock.serves().len(), mock.agents().len()), (1, 1));
}

/// A failed batch's step says what failed, and a permission it names raises
/// the setup card; what a script gave and what was typed are never kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_packed_batch_says_why_and_keeps_nothing_it_read() {
    use pill_proto::cua::CuaErrorKind;
    let Some(mock) = Mock::new("packed-why") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.call(&thread(1), call("apps", json!({ "select": 42 }))).await;
    let status = "0/1 OK, 0 unattempted. Check effects before retrying.";
    for (tool, arguments, texts, code, kept, kind) in [
        ("computer", json!({ "actions": [{ "click": { "name": "Go" } }] }), vec![status, "1. click error: no element named \"Go\""], Value::Null, "1. click error: no element named \"Go\"", CuaErrorKind::Other),
        ("computer", json!({ "actions": [{ "menu": ["File"] }] }), vec![status, "1. menu error: Not authorized to send Apple events to Notes."], Value::Null, "1. menu error: Not authorized to send Apple events to Notes.", CuaErrorKind::MissingPermission),
        ("browser", json!({ "steps": [{ "eval": "a" }, { "click": { "selector": "#go" } }] }), vec!["1/2 OK, 0 unattempted. Check effects before retrying.", "1. eval: hunter2 permission denied", "Step 2 (click): No element matches selector \"#go\""], json!("click"), "Step 2 (click): No element matches selector \"#go\"", CuaErrorKind::Other),
        ("browser", json!({ "steps": [{ "eval": "a" }] }), vec![status, "Step 1 (eval): Uncaught Error: hunter2 permission denied"], json!("command_failed"), "Step 1 (eval) failed: command_failed", CuaErrorKind::Other),
    ] {
        let result = json!({ "content": texts.iter().map(|text| json!({ "type": "text", "text": text })).collect::<Vec<_>>(), "isError": true, "_meta": { "ai.cua/live": { "window": null, "error": { "code": code } } } });
        std::fs::write(mock.dir.join(format!("log/result-{tool}")), result.to_string()).unwrap();
        let given = runtime.call(&thread(1), call(tool, arguments)).await;
        assert!(texts.iter().enumerate().all(|(at, said)| given["content"][at]["text"] == *said), "the agent reads it all: {given}");
        let (_, error, said) = failures_of(&recorded, &thread(1)).pop().unwrap();
        assert_eq!((error.as_deref(), said), (Some(kept), Some(kind)), "{tool}");
    }
    // One the driver could not read quotes what it was given.
    let refused = runtime.call(&thread(1), call("computer", json!({ "hunter2": 1 }))).await;
    assert!(text(&refused).contains("hunter2"), "the agent is told what to fix: {refused}");
    let (_, error, _) = failures_of(&recorded, &thread(1)).pop().unwrap();
    assert_eq!(error.as_deref(), Some("Invalid computer request, nothing sent"));
    assert!(!serde_json::to_string(&*recorded.entries.lock().unwrap()).unwrap().contains("hunter2"));
}
