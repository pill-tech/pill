#!/usr/bin/env python3
"""A fake ACP agent for steer preemption: how an agent WITHOUT a working
`_session/steering` extension answers the `session/cancel` a mid-turn steer
sends, chosen by the first prompt of the process:

  stream             streams "working" until cancelled, then settles `cancelled`
                     (or, uncancelled, $FAKE_PREEMPT_STREAM_STEPS chunks
                     later, `end_turn`: the turn's natural end)
  tool               runs a tool for a moment, then streams until cancelled
  silent             says nothing at all until cancelled, then settles
                     `cancelled` (a steer before the prompt's first output)
  slow-cancel        streams until cancelled, then settles `cancelled`
                     $FAKE_PREEMPT_SETTLE_MS later
  tool-after-cancel  streams; the cancel lands between steps, so the agent
                     still starts a tool that runs $FAKE_PREEMPT_TOOL_MS,
                     then settles `cancelled`
  ignore-cancel      streams once, then ignores every cancel (and never settles
                     the prompt): agy_acp_server 1.1.1's cancel-after-tool wedge
  tool-then-ignore   a tool, then a reply that ignores every cancel
  error-on-cancel    answers the cancelled prompt with an error
  media-refusal-on-cancel
                     answers the cancelled prompt with agy's media-limit
                     refusal (-32602, `media exceeds 20MB limit`)
  fake-ext           advertises `_session/steering`, answers it method-not-found,
                     and streams until cancelled
  agy-read           agy_acp_server 1.3.0's `view_file`: two `call_*` reads
                     (`kind: read`) that are never said completed, then
                     streams until cancelled (B132)
  agy-background     a command (`kind: execute`) that is never said
                     completed (agy backgrounded it), then 0.3s later
                     narrates "working" until cancelled (B132)
  agy-parallel       one response's calls as agy starts them (journal
                     81aac840): commands A and B start, B completes, C
                     starts and completes, A completes 1s later, then
                     streams until cancelled. A cancel's log says whether A
                     was still running (B132 Review 1 P1-1)
  agy-dangling       a command that completes, then a shape-only refresh of
                     it with no status, then nothing until cancelled (B132)
  cancelled-tool     opens a background command, reports it `cancelled`
                     (never `completed`) a moment later, then says nothing
                     until cancelled: only the cancelled status can close it
  self-continue      answers "working" and ends its turn, then (no prompt in
                     flight) keeps streaming "more " from 0.7s on until a
                     cancel stops it: an unowned, self-continued turn, which a
                     steer meets with a busy-session cancel and flush. With no
                     prompt to answer, it echoes no cancel. It streams
                     $FAKE_PREEMPT_SELF_STEPS frames (default 100, 0.1s
                     apart) at most, then stops of itself ("self-continue-ended")
  phantom-call       answers "working" and ends its turn, then (no prompt in
                     flight) opens a command call 0.7s later that it never
                     says closed, and says nothing more ("phantom-call"): an
                     open call on a silent wire
  idle-cancel        streams "working" until a cancel comes, then settles
                     `end_turn`: the turn's own end beat the cancel, which
                     reached the session idle (Hermes, 2026-12-09). The agent
                     keeps that stray cancel and spends it on the NEXT prompt
                     as $FAKE_PREEMPT_STRAY says:
                       swallow    (default) answers "Stopped waiting for
                                  another Hermes process on this session."
                                  and ends the turn (Hermes, verified live)
                       error      fails it with an internal error (Hermes 0.20)
                       cancelled  settles it `cancelled` at once
                       keep       never spends it: the prompt is answered
                       say        streams $FAKE_PREEMPT_STRAY_SAY as its reply
                                  (e.g. agy's words for an MCP server whose
                                  start the stray cancel aborted, `context
                                  canceled`) and settles it as
                                  $FAKE_PREEMPT_STRAY_SETTLE says (`end_turn`,
                                  default, or `cancelled`). With
                                  $FAKE_PREEMPT_STRAY_CLOSES (call ids, comma
                                  separated) the first turn opens those calls
                                  and never reports on them; they are failed
                                  between that reply and its settle, as agy
                                  1.5.2 does the calls it was allowed but
                                  never ran. $FAKE_PREEMPT_STRAY_CLOSES_HOW
                                  says how: `bare` (default) with the result
                                  alone, `reshaped` with a fresh title and
                                  input too, `spawn` as subagent spawn calls
                     $FAKE_PREEMPT_STRAY_TIMES (default 1) prompts in a row
                     spend it so: 2 has the re-sent prompt spend it again.
                     With $FAKE_PREEMPT_RESENT_SILENT=1 the prompt after a
                     spent one is answered with no text at all (`end_turn`)
  busy-cancel        answers "working" and ends its turn, then 0.7s later
                     sends one late frame (a usage update): past the turn's
                     own tail, so a steer then reads the session as busy and
                     sends its busy-session cancel, which reaches the session
                     idle. The agent keeps that stray cancel for the next
                     prompt, as $FAKE_PREEMPT_STRAY says (as for idle-cancel)

  refuse-after-cancel  reports a usage update (no text), waits for a cancel,
                     then streams agy's model-API refusal as its reply ("Request
                     contains an invalid argument.", or $FAKE_PREEMPT_REFUSAL:
                     e.g. agy's words for an MCP server whose start the cancel
                     aborted, `context canceled`) and settles the prompt as
                     $FAKE_PREEMPT_REFUSE_SETTLE says (`cancelled`, default,
                     `end_turn`, or `error`: a JSON-RPC error answering the
                     cancel, #43180 N1; `media`: agy's media-limit refusal
                     as that error, as for media-refusal-on-cancel; `auth`:
                     ACP's auth_required, -32000, as that error). With $FAKE_PREEMPT_REFUSE_STRAY=1 it
                     also spends a cancel on the NEXT prompt, as
                     $FAKE_PREEMPT_STRAY says (as for idle-cancel): a prompt
                     a harness wrongly re-sends as spent on a stray cancel
                     shows as a third prompt (#31717 Step 4, M3)
  banner-wedge       reports a usage update (no text), waits for a cancel,
                     then streams agy's usage-limit banner and never settles
                     the prompt
  refuse-wedge       reports a usage update (no text), waits for a cancel,
                     then streams $FAKE_PREEMPT_REFUSAL as its reply (as for
                     refuse-after-cancel) and never settles the prompt
  cancel-then-exit   reports a usage update (no text), waits for a cancel,
                     settles the prompt as $FAKE_PREEMPT_EXIT_SETTLE says
                     (`cancelled`, default, or `end_turn`) in an unterminated
                     line and exits at once: the answer and the EOF arrive
                     together, and the process is gone before any steer can
                     follow. $FAKE_PREEMPT_EXIT_SAY, when set, is streamed
                     as its reply just before that settle (after any echo).
                     With $FAKE_PREEMPT_EXIT_SETTLE=none it exits without
                     ever answering the prompt (a crash): its last words are
                     then the unterminated line, so they and the EOF that
                     fails the prompt arrive together. It exits with
                     $FAKE_PREEMPT_EXIT_CODE (default 0), having written
                     $FAKE_PREEMPT_EXIT_STDERR, when set, to stderr.
                     With $FAKE_PREEMPT_EXIT_SETTLE=extension Grok's
                     `prompt_complete` notice is that line instead: the turn
                     ended (of itself: no cancel is waited for), though
                     its prompt is never answered
                     With $FAKE_PREEMPT_EXIT_AT_ONCE=1 it waits for no cancel
  stdin-lost         closes its stdin with the prompt in flight, then streams
                     "working" (20s at most) and never settles the prompt: the
                     next frame written to it fails, yet its stdout stays open
                     and no EOF comes
  tool-then-exit     opens a tool, waits for a cancel, and exits on it with
                     the tool still open and the prompt never answered
  starved-banner     reports a usage update (no text), streams agy's
                     usage-limit banner and never settles the prompt; a
                     `_session/steering` request is answered `promptRequired`
                     with `noRunningTurn`: the turn is over, its response lost
                     (with $FAKE_PREEMPT_EXT=1, which advertises steering).
                     $FAKE_PREEMPT_STARVED=1 answers it so in every mode

The modes that wait for a cancel (refuse-after-cancel to cancel-then-exit)
answer it $FAKE_PREEMPT_SETTLE_MS later (default 0).

Any later prompt (in any mode, and every prompt of a process that loaded a
session) answers "reply:<text>" and ends its turn; but with
$FAKE_PREEMPT_SECOND set (to `refuse-wedge`, `refuse-after-cancel` or
`cancel-then-exit`), the
second prompt of a process that loaded no session runs that mode instead, as
a first prompt would. Every prompt, cancel and load is appended to
$FAKE_PREEMPT_LOG as a JSON line with the process id, so a test can count
exactly what each process received.

$FAKE_PREEMPT_SETUP_MS holds the answer to `session/new` and `session/load`
that long: a steer sent meanwhile reaches the run during its setup.

$FAKE_PREEMPT_NO_RESTORE=1 advertises no way to restore a session (no
`loadSession`, no `sessionCapabilities.resume`).

$FAKE_PREEMPT_ECHO, when set, is streamed as assistant text the moment a
cancel ends a prompt, right before it settles (agy_acp_server's "The request
was cancelled by the client."), in chunks of $FAKE_PREEMPT_ECHO_SPLIT
characters (0: one chunk).
"""
import json
import os
import sys
import threading
import time

LOG = os.environ.get("FAKE_PREEMPT_LOG")
SETTLE_MS = int(os.environ.get("FAKE_PREEMPT_SETTLE_MS", "0"))
STREAM_STEPS = int(os.environ.get("FAKE_PREEMPT_STREAM_STEPS", "400"))
TOOL_MS = int(os.environ.get("FAKE_PREEMPT_TOOL_MS", "600"))
ECHO = os.environ.get("FAKE_PREEMPT_ECHO", "")
ECHO_SPLIT = int(os.environ.get("FAKE_PREEMPT_ECHO_SPLIT", "0"))
lock = threading.Lock()
STRAY = os.environ.get("FAKE_PREEMPT_STRAY", "swallow")
HERMES_STRAY = "Stopped waiting for another Hermes process on this session."
REFUSE_SETTLE = os.environ.get("FAKE_PREEMPT_REFUSE_SETTLE", "cancelled")
REFUSE_STRAY = os.environ.get("FAKE_PREEMPT_REFUSE_STRAY") == "1"
EXIT_SETTLE = os.environ.get("FAKE_PREEMPT_EXIT_SETTLE", "cancelled")
REFUSED = "Request contains an invalid argument."
REFUSAL = os.environ.get("FAKE_PREEMPT_REFUSAL", REFUSED)
EXIT_SAY = os.environ.get("FAKE_PREEMPT_EXIT_SAY", "")
EXIT_AT_ONCE = os.environ.get("FAKE_PREEMPT_EXIT_AT_ONCE") == "1"
EXIT_CODE = int(os.environ.get("FAKE_PREEMPT_EXIT_CODE", "0"))
EXIT_STDERR = os.environ.get("FAKE_PREEMPT_EXIT_STDERR", "")
SETUP_MS = int(os.environ.get("FAKE_PREEMPT_SETUP_MS", "0"))
SELF_STEPS = int(os.environ.get("FAKE_PREEMPT_SELF_STEPS", "100"))
STRAY_SAY = os.environ.get("FAKE_PREEMPT_STRAY_SAY", "")
STRAY_SETTLE = os.environ.get("FAKE_PREEMPT_STRAY_SETTLE", "end_turn")
STRAY_CLOSES = [i for i in os.environ.get("FAKE_PREEMPT_STRAY_CLOSES", "").split(",") if i]
STRAY_CLOSES_HOW = os.environ.get("FAKE_PREEMPT_STRAY_CLOSES_HOW", "bare")
STRAY_TIMES = int(os.environ.get("FAKE_PREEMPT_STRAY_TIMES", "1"))
RESENT_SILENT = os.environ.get("FAKE_PREEMPT_RESENT_SILENT") == "1"
SECOND = os.environ.get("FAKE_PREEMPT_SECOND", "")
STARVED = os.environ.get("FAKE_PREEMPT_STARVED") == "1"
# agy's refusal of a prompt whose inline image is over its 20 MB limit.
MEDIA_REFUSAL = {
    "code": -32602,
    "message": "Invalid params",
    "data": "prompt[1]: image: media exceeds 20MB limit",
}
BANNER = ("Usage Limit Reached\n\nYou have reached your current quota for this period. "
          "Your limit will reset in 51 minutes, 9 seconds.")
state = {"mode": None, "pending": None, "cancelled": False, "tool_open": False, "loaded": False,
         "stray": False, "stray_spent": 0, "after_stray": False, "prompts": 0}


def log(event, **fields):
    if not LOG:
        return
    with open(LOG, "a") as handle:
        handle.write(json.dumps({"pid": os.getpid(), "event": event, **fields}) + "\n")


def emit(frame):
    with lock:
        sys.stdout.write(json.dumps(frame) + "\n")
        sys.stdout.flush()


def update(session, body):
    emit({"method": "session/update", "params": {"sessionId": session, "update": body}})


def chunk_body(text):
    return {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}


def chunk(session, text):
    update(session, chunk_body(text))


def write_unterminated(frame):
    with lock:
        sys.stdout.write(json.dumps(frame))
        sys.stdout.flush()


def settle(ident, reason):
    emit({"id": ident, "result": {"stopReason": reason}})


def echo_cancel(session):
    step = ECHO_SPLIT or len(ECHO) or 1
    for at in range(0, len(ECHO), step):
        chunk(session, ECHO[at:at + step])


def run_tool(session, ident, ms):
    update(session, {"sessionUpdate": "tool_call", "toolCallId": ident, "title": "sleep",
                     "kind": "execute", "status": "in_progress", "rawInput": {"command": "sleep"}})
    state["tool_open"] = True
    log("tool-start", id=ident)
    time.sleep(ms / 1000)
    state["tool_open"] = False
    log("tool-end", id=ident)
    update(session, {"sessionUpdate": "tool_call_update", "toolCallId": ident, "status": "completed"})


def stream_until_cancelled(session, ident, mode):
    # Polls the cancel flag the reader thread sets; a wedged agent never
    # settles the prompt at all.
    ignore = mode in ("ignore-cancel", "tool-then-ignore")
    for _ in range(STREAM_STEPS):
        if state["cancelled"]:
            if ignore:
                # Wedged: nothing more on the wire, and no answer ever.
                return
            if mode == "slow-cancel":
                time.sleep(SETTLE_MS / 1000)
            if mode == "tool-after-cancel":
                run_tool(session, "t2", TOOL_MS)
            echo_cancel(session)
            settle(ident, "cancelled")
            return
        if mode != "silent":
            chunk(session, "working ")
        time.sleep(0.05)
    if not ignore:
        settle(ident, "end_turn")


def self_continue(session):
    time.sleep(0.7)
    for _ in range(SELF_STEPS):
        if state["cancelled"]:
            log("self-continue-stopped")
            return
        chunk(session, "more ")
        time.sleep(0.1)
    log("self-continue-ended")


def agy_call(session, ident, kind, title, status=None, which="tool_call"):
    body = {"sessionUpdate": which, "toolCallId": ident, "title": title, "kind": kind,
            "rawInput": {"title": title}}
    if status:
        body["status"] = status
    update(session, body)


def done_call(session, ident):
    update(session, {"sessionUpdate": "tool_call_update", "toolCallId": ident, "status": "completed"})


def wait_cancelled(session, ident):
    # Nothing on the wire: only a preempt released by what came before ends
    # this prompt before the test's timeout.
    for _ in range(400):
        if state["cancelled"]:
            settle(ident, "cancelled")
            return
        time.sleep(0.05)
    settle(ident, "end_turn")


def run_agy(session, ident, mode):
    if mode == "agy-read":
        agy_call(session, "call_101", "read", "view_file", "pending")
        time.sleep(0.2)
        # A subagent's read, leaked flat onto the parent with no prefix.
        agy_call(session, "call_102", "read", "view_file", "pending")
        stream_until_cancelled(session, ident, mode)
    elif mode == "agy-background":
        agy_call(session, session + ":5", "execute", "run_command", "in_progress")
        time.sleep(0.3)
        stream_until_cancelled(session, ident, mode)
    elif mode == "agy-parallel":
        state["tool_open"] = True
        agy_call(session, session + ":5", "execute", "run_command", "in_progress")
        agy_call(session, session + ":6", "execute", "run_command", "in_progress")
        time.sleep(0.1)
        done_call(session, session + ":6")
        time.sleep(0.1)
        agy_call(session, session + ":7", "execute", "run_command", "in_progress")
        time.sleep(0.1)
        done_call(session, session + ":7")
        time.sleep(1.0)
        log("tool-end", id=session + ":5")
        state["tool_open"] = False
        done_call(session, session + ":5")
        stream_until_cancelled(session, ident, mode)
    elif mode == "agy-dangling":
        agy_call(session, session + ":5", "execute", "run_command", "in_progress")
        time.sleep(0.1)
        done_call(session, session + ":5")
        time.sleep(0.1)
        agy_call(session, session + ":5", "execute", "run_command", which="tool_call_update")
        wait_cancelled(session, ident)


def phantom_call(session):
    time.sleep(0.7)
    log("phantom-call")
    update(session, {"sessionUpdate": "tool_call", "toolCallId": "phantom", "title": "run",
                     "kind": "execute", "status": "in_progress", "rawInput": {"command": "sleep"}})


def open_unreported(session):
    for call in STRAY_CLOSES:
        if STRAY_CLOSES_HOW == "spawn":
            agy_call(session, call, "other", "start_subagent", "pending")
        else:
            agy_call(session, call, "execute", "run_command", "pending")


def close_unreported(session):
    for call in STRAY_CLOSES:
        body = {"sessionUpdate": "tool_call_update", "toolCallId": call, "status": "failed",
                "rawOutput": "Tool call was approved but never executed."}
        if STRAY_CLOSES_HOW == "reshaped":
            body.update(title="ls -la", kind="execute", rawInput={"command": "ls -la"})
        update(session, body)


def idle_cancel(session, ident):
    # The cancel arrives as the turn ends of itself: it settles `end_turn`,
    # and the cancel is left over for the next prompt.
    open_unreported(session)
    for _ in range(400):
        if state["cancelled"]:
            break
        chunk(session, "working ")
        time.sleep(0.05)
    state["stray"] = STRAY != "keep"
    settle(ident, "end_turn")


def late_frame(session):
    time.sleep(0.7)
    log("late-frame")
    update(session, {"sessionUpdate": "usage_update", "used": 1000, "size": 200000})


def after_cancel(session, ident, mode):
    # A frame with no text, for the test to steer on; whatever the agent
    # says next comes after the preempting cancel.
    update(session, {"sessionUpdate": "usage_update", "used": 1000, "size": 200000})
    for _ in range(200):
        if state["cancelled"] or EXIT_SETTLE == "extension" or EXIT_AT_ONCE:
            break
        time.sleep(0.02)
    time.sleep(SETTLE_MS / 1000)
    if mode == "refuse-after-cancel":
        chunk(session, REFUSAL)
        if REFUSE_STRAY:
            state["stray"] = True
        if REFUSE_SETTLE == "error":
            emit({"id": ident, "error": {"code": -32603, "message": "Internal error"}})
        elif REFUSE_SETTLE == "media":
            emit({"id": ident, "error": MEDIA_REFUSAL})
        elif REFUSE_SETTLE == "auth":
            emit({"id": ident, "error": {"code": -32000, "message": "Authentication required"}})
        else:
            settle(ident, REFUSE_SETTLE)
    elif mode == "refuse-wedge":
        # The reply, then a wedge: the prompt is never settled.
        chunk(session, REFUSAL)
    elif mode == "cancel-then-exit":
        # The answer goes out unterminated: the client's line reader can only
        # end it at EOF, so the answer and the exit land together and either
        # may be read first (as they race over two channels). Antigravity
        # streams its cancel echo first ($FAKE_PREEMPT_ECHO), as it does
        # before any settle on our cancel.
        if state["cancelled"]:
            echo_cancel(session)
        if EXIT_SAY and EXIT_SETTLE != "none":
            chunk(session, EXIT_SAY)
        if EXIT_STDERR:
            sys.stderr.write(EXIT_STDERR + "\n")
            sys.stderr.flush()
        log("exit", settle=EXIT_SETTLE)
        if EXIT_SETTLE == "extension":
            write_unterminated({"method": "_x.ai/session/prompt_complete",
                                "params": {"sessionId": session, "stopReason": "end_turn"}})
        elif EXIT_SETTLE != "none":
            write_unterminated({"id": ident, "result": {"stopReason": EXIT_SETTLE}})
        elif EXIT_SAY:
            write_unterminated({"method": "session/update",
                                "params": {"sessionId": session, "update": chunk_body(EXIT_SAY)}})
        os._exit(EXIT_CODE)
    else:
        # The banner, then a wedge: the prompt is never settled.
        chunk(session, BANNER)


def run_first(session, ident, mode):
    if mode in ("refuse-after-cancel", "banner-wedge", "cancel-then-exit", "refuse-wedge"):
        after_cancel(session, ident, mode)
        return
    if mode == "idle-cancel":
        idle_cancel(session, ident)
        return
    if mode == "tool-then-exit":
        update(session, {"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "sleep",
                         "kind": "execute", "status": "in_progress", "rawInput": {"command": "sleep"}})
        state["tool_open"] = True
        log("tool-start", id="t1")
        while not state["cancelled"]:
            time.sleep(0.02)
        log("exit", settle="none")
        os._exit(EXIT_CODE)
    if mode.startswith("agy-"):
        run_agy(session, ident, mode)
        return
    if mode == "cancelled-tool":
        update(session, {"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "run_command",
                         "kind": "execute", "status": "in_progress", "rawInput": {"command": "sleep 600"}})
        state["tool_open"] = True
        log("tool-start", id="t1")
        time.sleep(0.3)
        state["tool_open"] = False
        log("tool-cancelled", id="t1")
        update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "cancelled"})
        wait_cancelled(session, ident)
        return
    if mode in ("tool", "tool-then-ignore"):
        run_tool(session, "t1", 600)
    stream_until_cancelled(session, ident, mode)


FIRST_MODES = ("stream", "tool", "silent", "slow-cancel", "tool-after-cancel", "ignore-cancel",
               "tool-then-ignore", "fake-ext", "agy-read", "agy-background", "agy-parallel",
               "agy-dangling", "cancelled-tool", "idle-cancel", "refuse-after-cancel",
               "banner-wedge", "cancel-then-exit", "refuse-wedge", "tool-then-exit")

for line in sys.stdin:
    frame = json.loads(line)
    method = frame.get("method")
    ident = frame.get("id")
    params = frame.get("params") or {}
    if method == "initialize":
        meta = {}
        if os.environ.get("FAKE_PREEMPT_EXT") == "1":
            meta = {"steering": {"supported": True}}
        # As agy_acp_server 1.3.0 answers (verified live): load and resume.
        capabilities = {"loadSession": True, "sessionCapabilities": {"list": {}, "resume": {}}}
        if os.environ.get("FAKE_PREEMPT_NO_RESTORE") == "1":
            capabilities = {}
        emit({"id": ident, "result": {"protocolVersion": 1, "agentCapabilities": capabilities,
                                       "_meta": meta}})
    elif method == "session/new":
        time.sleep(SETUP_MS / 1000)
        log("new")
        emit({"id": ident, "result": {"sessionId": "preempt-session"}})
    elif method in ("session/load", "session/resume"):
        time.sleep(SETUP_MS / 1000)
        state["loaded"] = True
        log("load", method=method, sessionId=params.get("sessionId"))
        emit({"id": ident, "result": {}})
    elif method == "session/cancel":
        log("cancel", toolOpen=state["tool_open"], mode=state["mode"])
        state["cancelled"] = True
        if state["mode"] == "busy-cancel":
            # No prompt in flight: the cancel is left over for the next one.
            state["stray"] = STRAY != "keep"
        if state["mode"] == "error-on-cancel" and state["pending"] is not None:
            emit({"id": state["pending"], "error": {"code": -32603, "message": "Internal error"}})
            state["pending"] = None
        if state["mode"] == "media-refusal-on-cancel" and state["pending"] is not None:
            emit({"id": state["pending"], "error": MEDIA_REFUSAL})
            state["pending"] = None
    elif method == "_session/steering":
        log("steering")
        if state["mode"] == "starved-banner" or STARVED:
            emit({"id": ident, "result": {"outcome": "promptRequired", "reason": "noRunningTurn"}})
            continue
        emit({"id": ident, "error": {"code": -32601, "message": "Method not found"}})
    elif method in ("session/set_config_option", "session/set_mode", "session/set_model"):
        # fx writes its mode before every prompt; nothing to keep here.
        emit({"id": ident, "result": {}})
    elif method == "session/prompt":
        session = params.get("sessionId")
        text = "".join(block.get("text", "") for block in params.get("prompt", []))
        log("prompt", text=text)
        state["prompts"] += 1
        if state["mode"] is None and not state["loaded"]:
            state["mode"] = text
            if text in ("error-on-cancel", "media-refusal-on-cancel"):
                state["pending"] = ident
                chunk(session, "working ")
                continue
            if text == "starved-banner":
                update(session, {"sessionUpdate": "usage_update", "used": 1000, "size": 200000})
                chunk(session, BANNER)
                continue
            if text == "busy-cancel":
                open_unreported(session)
                chunk(session, "working")
                settle(ident, "end_turn")
                threading.Thread(target=late_frame, args=(session,), daemon=True).start()
                continue
            if text == "stdin-lost":
                # Closed here, on the thread that reads it: closed under a
                # read still blocked on it, the pipe would stay open.
                os.close(0)
                log("stdin-lost")
                for _ in range(400):
                    chunk(session, "working ")
                    time.sleep(0.05)
                log("exit", settle="none")
                os._exit(EXIT_CODE)
            if text == "phantom-call":
                chunk(session, "working")
                settle(ident, "end_turn")
                threading.Thread(target=phantom_call, args=(session,), daemon=True).start()
                continue
            if text == "self-continue":
                chunk(session, "working")
                settle(ident, "end_turn")
                threading.Thread(target=self_continue, args=(session,), daemon=True).start()
                continue
            if text in FIRST_MODES:
                threading.Thread(target=run_first, args=(session, ident, text), daemon=True).start()
                continue
        if SECOND and state["prompts"] == 2 and not state["loaded"]:
            state["cancelled"] = False
            threading.Thread(target=after_cancel, args=(session, ident, SECOND), daemon=True).start()
            continue
        if state["stray"]:
            # The stray cancel is spent on this prompt, which does nothing.
            state["stray_spent"] += 1
            state["stray"] = state["stray_spent"] < STRAY_TIMES
            state["after_stray"] = True
            log("stray-spent", how=STRAY)
            if STRAY == "error":
                emit({"id": ident, "error": {"code": -32603, "message": "Internal error"}})
            elif STRAY == "cancelled":
                settle(ident, "cancelled")
            elif STRAY == "say":
                chunk(session, STRAY_SAY)
                close_unreported(session)
                settle(ident, STRAY_SETTLE)
            else:
                chunk(session, HERMES_STRAY)
                settle(ident, "end_turn")
            continue
        if RESENT_SILENT and state["after_stray"]:
            state["after_stray"] = False
            log("silent", text=text)
            settle(ident, "end_turn")
            continue
        chunk(session, "reply:" + text)
        settle(ident, "end_turn")
    elif ident is not None and method is not None:
        emit({"id": ident, "error": {"code": -32601, "message": "Method not found"}})
