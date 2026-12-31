#!/bin/sh
# fake antigravity acp server for zeron-harness tests.
#
# mirrors the wire shapes of agy_acp_server 1.1.1: effort baked into model
# ids, a default/auto_edit/yolo mode select, auth_required (-32000) on
# session/new for a cwd containing "needs-login", and an `authenticate` that
# prints its sign-in url to stderr like the real browser flow. the prompt
# reply echoes every config option zeron set. a cwd containing "yolo-current"
# opens the session in yolo, one containing "reject-mode" refuses mode sets,
# and a "permissions" prompt asks to read, edit and run before replying with
# the option zeron picked for each. a "spawn-subagents" prompt streams a
# spawned child's calls on the parent session and never settles.
#
# subagent wakes: "agy-wake-spawn" spawns a child (its first call adopts
# it) and settles at once while it runs on; "agy-wake-plain" just answers;
# "agy-wake-slow" holds its turn open 6 s after its first words
# ("agy-wake-slow-talk" speaks again after); zeron's wake turn (its prompt
# a "[System notice]" of finished subagents) delivers the report. an
# "agy-early-settle" prompt is taken while the cascade runs: the session
# transcript ($FAKE_AGY_TRANSCRIPT) shows it at work, the prompt settles at
# once with nothing said, and the cascade settles 2.5 s later.
# "agy-early-settle-busy" does the same, but carries on on the wire by
# itself for 1 s after the settle (unowned frames), and the cascade
# settles 6 s later: past the wire going quiet.
#
# cancelled subagents: "agy-cancel-hold" spawns a child like
# "agy-wake-spawn", says so, and holds its prompt open until a
# session/cancel, which settles it cancelled (agy_acp_server 1.5.2 kills the
# child with it, saying nothing); "agy-cancel-hold-race" settles end_turn on
# the cancel instead (its own end won the race). "agy-cancel-hold-adopted"
# leaves its start_subagent call open beside the child's own traffic, and
# "agy-cancel-hold-spawning" leaves it open with no traffic yet: the cancel
# fails that call first and settles the prompt after (agy_acp_server 1.5.2's
# order); "agy-cancel-hold-adopted-race" and "agy-cancel-hold-spawning-race"
# fail it so but settle end_turn, "agy-cancel-hold-spawning-exit" exits right
# after settling (its answer has no newline, so it is read only as stdout
# closes), "agy-cancel-hold-spawning-wedge" fails it and never settles, and
# "agy-cancel-hold-spawning-signin" fails it and asks to be signed in.
# "agy-cancel-busy" spawns
# the child, says so and settles end_turn, then carries on on the wire by
# itself from 0.3 s on (unowned frames: a self-continued turn) until a
# session/cancel halts it (15 s at most). an "agy-cancel-echo" prompt
# answers "Echo: told" when it carries zeron's notice of the cancelled child
# (its conversation id and transcript), else "Echo: untold".

emit() { printf '%s\n' "$1"; }
rid() { printf '%s' "$1" | sed 's/.*"id":\([0-9]*\).*/\1/'; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }

OPTIONS='[{"id":"model","name":"Model","category":"model","type":"select","currentValue":"gemini-3.7-flash-high","options":[{"value":"gemini-3.7-flash-high","name":"Gemini 3.7 Flash (High)","description":"Gemini 3.7 Flash model with high thinking level"},{"value":"gemini-3.7-flash-medium","name":"Gemini 3.7 Flash (Medium)"},{"value":"gemini-3.7-flash-low","name":"Gemini 3.7 Flash (Low)"},{"value":"gemini-pro-agent","name":"Gemini 3.1 Pro (High)"},{"value":"gemini-3.1-pro-low","name":"Gemini 3.1 Pro (Low)"}]},{"id":"mode","name":"Session Mode","category":"mode","type":"select","currentValue":"default","options":[{"value":"default","name":"Default"},{"value":"auto_edit","name":"Auto Edit"},{"value":"yolo","name":"YOLO"}]}]'

AUTHED=0
REJECT_MODEL=0
SETS=""
PROMPT_AUTH=0
EMPTY=0
REJECT_MODE=0
CURRENT=$OPTIONS
# ask $1 = kind, $2 = toolCall extras: one permission request, then the
# picked option id (or "cancelled") from zeron's answer. runs in a command
# substitution, so the request goes out on fd 3 (the real stdout).
exec 3>&1
ask() {
  emit >&3 "{\"id\":\"perm-$1\",\"method\":\"session/request_permission\",\"params\":{\"sessionId\":\"agy-1\",\"toolCall\":{\"toolCallId\":\"t-$1\",\"kind\":\"$1\"$2},\"options\":[{\"optionId\":\"once\",\"name\":\"Allow once\",\"kind\":\"allow_once\"},{\"optionId\":\"always\",\"name\":\"Always allow\",\"kind\":\"allow_always\"},{\"optionId\":\"no\",\"name\":\"Reject\",\"kind\":\"reject_once\"}]}}"
  read -r ans || exit 1
  has "$ans" "\"id\":\"perm-$1\"" || exit 13
  case "$ans" in
    *'"optionId":"'*) printf '%s' "$ans" | sed 's/.*"optionId":"\([^"]*\)".*/\1/' ;;
    *) printf 'cancelled' ;;
  esac
}
while read -r line; do
  if has "$line" '"method":"session/cancel"' && [ "${AUTH_AFTER_CANCEL:-0}" -eq 1 ]; then
    printf 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?client_id=fake\n' >&2
    exec sleep 30
  fi
  if has "$line" '"method":"session/cancel"' && [ -n "${CANCEL_HELD:-}" ]; then
    if [ -n "${CANCEL_CUTS:-}" ]; then
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"agy-1:5","status":"failed"}}}'
      CANCEL_CUTS=
    fi
    if [ "$CANCEL_ENDS" = wedge ]; then CANCEL_HELD=; continue; fi
    if [ "$CANCEL_ENDS" = signin ]; then
      # past the failed call, which goes out on stdout, not stderr.
      sleep 0.5
      printf 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?client_id=fake\n' >&2
      exec sleep 30
    fi
    if [ "$CANCEL_ENDS" = exit ]; then
      printf '{"id":%s,"result":{"stopReason":"cancelled"}}' "$CANCEL_HELD"
      exit 0
    fi
    emit "{\"id\":$CANCEL_HELD,\"result\":{\"stopReason\":\"$CANCEL_ENDS\"}}"
    CANCEL_HELD=
    continue
  fi
  if has "$line" '"method":"session/cancel"' && [ -n "${BUSY_PID:-}" ]; then
    # the halt of agy-cancel-busy's self-continued turn: no frame after it.
    # One already ended is neither signaled (its PID may be reused) nor
    # allowed to swallow this cancel: cleared, the cancel reads on.
    if kill -0 "$BUSY_PID" 2>/dev/null; then
      kill "$BUSY_PID" 2>/dev/null
      wait "$BUSY_PID" 2>/dev/null
      BUSY_PID=
      continue
    fi
    wait "$BUSY_PID" 2>/dev/null
    BUSY_PID=
  fi
  if has "$line" '"method":"session/cancel"' && [ -n "${QUOTA_HELD:-}" ]; then
    # the stop or interrupt of a quota-held turn: it settles cancelled.
    emit "{\"id\":$QUOTA_HELD,\"result\":{\"stopReason\":\"cancelled\"}}"
    QUOTA_HELD=
    continue
  fi
  has "$line" '"id":' || continue
  id=$(rid "$line")
  if has "$line" '"method":"initialize"'; then
    emit "{\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true},\"authMethods\":[{\"id\":\"oauth-personal\",\"name\":\"Log in with Google\"}]}}"
  elif has "$line" '"method":"session/new"'; then
    if [ -n "${FAKE_AGY_STALE_LOGIN:-}" ]; then
      case "$BROWSER" in '/usr/bin/true %s'|'/bin/true %s') ;; *) exit 12 ;; esac
      printf 'x' >> "$FAKE_AGY_STALE_LOGIN"
      if [ "${FAKE_AGY_STALE_LOGIN_STREAM:-}" = 'stdout' ]; then
        emit 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?client_id=fake'
      else
        printf 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?client_id=fake\n' >&2
      fi
      exec sleep 30
    fi
    if has "$line" 'prompt-auth'; then PROMPT_AUTH=1; fi
    if has "$line" 'empty-reply'; then EMPTY=1; fi
    if has "$line" 'reject-model'; then
      REJECT_MODEL=1
    fi
    if has "$line" 'reject-mode'; then REJECT_MODE=1; fi
    if has "$line" 'yolo-current'; then
      CURRENT=$(printf '%s' "$OPTIONS" | sed 's/"currentValue":"default"/"currentValue":"yolo"/')
    fi
    if has "$line" 'needs-login' && [ "$AUTHED" -eq 0 ]; then
      emit "{\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"Authentication required\"}}"
    else
      emit "{\"id\":$id,\"result\":{\"sessionId\":\"agy-1\",\"configOptions\":$CURRENT}}"
      emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":{\"sessionUpdate\":\"available_commands_update\",\"availableCommands\":[{\"name\":\"plan\",\"description\":\"Plan carefully\"},{\"name\":\"logout\",\"description\":\"Log out and clear stored credentials.\"}]}}}"
    fi
  elif has "$line" '"method":"session/load"'; then
    emit "{\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"Authentication required\"}}"
  elif has "$line" '"method":"authenticate"'; then
    has "$line" '"methodId":"oauth-personal"' || exit 1
    printf 'Sign in here: https://accounts.google.com/o/oauth2/auth?client_id=fake\n' >&2
    sleep 0.2
    AUTHED=1
    emit "{\"id\":$id,\"result\":{}}"
  elif has "$line" '"method":"logout"'; then
    AUTHED=0
    emit "{\"id\":$id,\"result\":{}}"
  elif has "$line" '"method":"session/set_config_option"'; then
    if [ "$REJECT_MODEL" -eq 1 ] && has "$line" '"configId":"model"'; then
      emit "{\"id\":$id,\"error\":{\"code\":-32602,\"message\":\"model unavailable\"}}"
    elif [ "$REJECT_MODE" -eq 1 ] && has "$line" '"configId":"mode"'; then
      emit "{\"id\":$id,\"error\":{\"code\":-32602,\"message\":\"mode unavailable\"}}"
    else
      set=$(printf '%s' "$line" | sed 's/.*"configId":"\([^"]*\)".*"value":"\([^"]*\)".*/\1=\2/')
      SETS="$SETS$set;"
      emit "{\"id\":$id,\"result\":{\"configOptions\":$OPTIONS}}"
    fi
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-lost-harness'; then
    # agy 1.5.2 with its harness process gone and not rebuilt: its words for
    # that, stderr and all, as the reply, then end_turn.
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Agent connection was lost and could not be re-established: Failed to rebuild agent: Harness process exited with code -15.\nHarness stderr:\nE1226 08:41:54.465 server.go:12] open /tmp/x: permission denied\n"}}}}'
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-cancel-echo'; then
    said=untold
    if has "$line" 'were stopped with it' \
      && has "$line" 'conversation 3b66c827f5cd911bb63dca61984985c7' \
      && has "$line" '3b66c827f5cd911bb63dca61984985c7/.system_generated/logs/transcript_full.jsonl'; then
      said=told
    fi
    emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"Echo: $said\"}}}}"
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-cancel-hold'; then
    CANCEL_CUTS=
    if has "$line" 'agy-cancel-hold-adopted' || has "$line" 'agy-cancel-hold-spawning'; then CANCEL_CUTS=1; fi
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"agy-1:5","title":"Running start_subagent","kind":"other","status":"in_progress","rawInput":{}}}}'
    if [ -z "$CANCEL_CUTS" ]; then
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"agy-1:5","status":"completed","rawOutput":{"isError":false}}}}'
    fi
    if ! has "$line" 'agy-cancel-hold-spawning'; then
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"3b66c827f5cd911bb63dca61984985c7:1","title":"Running run_command","kind":"execute","status":"completed","rawInput":{"CommandLine":"true"}}}}'
    fi
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Spawned a helper."}}}}'
    CANCEL_HELD=$id
    CANCEL_ENDS=cancelled
    if has "$line" 'agy-cancel-hold-race' || has "$line" 'agy-cancel-hold-adopted-race' \
      || has "$line" 'agy-cancel-hold-spawning-race'; then CANCEL_ENDS=end_turn; fi
    if has "$line" 'agy-cancel-hold-spawning-exit'; then CANCEL_ENDS=exit; fi
    if has "$line" 'agy-cancel-hold-spawning-wedge'; then CANCEL_ENDS=wedge; fi
    if has "$line" 'agy-cancel-hold-spawning-signin'; then CANCEL_ENDS=signin; fi
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-cancel-busy'; then
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"agy-1:5","title":"Running start_subagent","kind":"other","status":"in_progress","rawInput":{}}}}'
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"agy-1:5","status":"completed","rawOutput":{"isError":false}}}}'
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"3b66c827f5cd911bb63dca61984985c7:1","title":"Running run_command","kind":"execute","status":"completed","rawInput":{"CommandLine":"true"}}}}'
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Spawned a helper."}}}}'
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
    (
      sleep 0.3
      n=1
      while [ "$n" -le 150 ]; do
        emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"more "}}}}'
        sleep 0.1
        n=$((n + 1))
      done
    ) &
    BUSY_PID=$!
  elif has "$line" '"method":"session/prompt"' && has "$line" 'System notice'; then
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Delivered the helper report."}}}}'
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-wake-spawn'; then
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"agy-1:5","title":"Running start_subagent","kind":"other","status":"in_progress","rawInput":{}}}}'
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"agy-1:5","status":"completed","rawOutput":{"isError":false}}}}'
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"3b66c827f5cd911bb63dca61984985c7:1","title":"Running run_command","kind":"execute","status":"completed","rawInput":{"CommandLine":"true"}}}}'
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Spawned a helper."}}}}'
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-wake-slow'; then
    # a turn still open as the child finishes: it says its piece, works on
    # for 6 s, then (talk) answers again or (silent) settles with no more.
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Working on it."}}}}'
    sleep 6
    if has "$line" 'agy-wake-slow-talk'; then
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":" Got its report."}}}}'
    fi
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-wake-plain'; then
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Noted."}}}}'
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-early-settle-busy'; then
    log=$FAKE_AGY_TRANSCRIPT
    mkdir -p "$(dirname "$log")"
    printf '%s\n' '{"step_index":10,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"agy-early-settle-busy"}' >> "$log"
    printf '%s\n' '{"step_index":11,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"channel_send","args":{}}],"content":""}' >> "$log"
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
    (
      sleep 0.6
      n=1
      while [ "$n" -le 10 ]; do
        emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"more "}}}}'
        sleep 0.1
        n=$((n + 1))
      done
    ) &
    ( sleep 6; printf '%s\n' '{"step_index":13,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Sent."}' >> "$log" ) &
  elif has "$line" '"method":"session/prompt"' && has "$line" 'agy-early-settle'; then
    log=$FAKE_AGY_TRANSCRIPT
    mkdir -p "$(dirname "$log")"
    printf '%s\n' '{"step_index":10,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"agy-early-settle"}' >> "$log"
    printf '%s\n' '{"step_index":11,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"channel_send","args":{}}],"content":""}' >> "$log"
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
    ( sleep 2.5; printf '%s\n' '{"step_index":13,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Sent."}' >> "$log" ) &
  elif has "$line" '"method":"session/prompt"' && has "$line" 'echo-wakeup'; then
    # the model parroting a background-task wakeup, split mid-tag across chunks
    for text in 'Waiting for the build.\n\n<SYSTEM_' 'MESSAGE>\n[Message] timestamp=2026-09-18T10:07:35Z sender=c1/task-156 priority=MESSAGE_PRIORITY_HIGH content=Task id \"c1/task-156\" finished with result:\n\nThe command exited with code 0.\n</SYSTEM_MES' 'SAGE>\n\nThe build finished.'; do
      emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$text\"}}}}"
    done
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
    exit 0
  elif has "$line" '"method":"session/prompt"' && has "$line" 'spawn-subagents'; then
    # an invoke_subagent turn: the opaque wrapper completes at once, then the
    # child's calls stream on this session under the child's conversation id
    # while the parent itself says nothing more (the prompt never settles).
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"agy-1:5","title":"Running start_subagent","kind":"other","status":"in_progress","rawInput":{}}}}'
    emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"agy-1:5","status":"completed","rawOutput":{"isError":false}}}}'
    n=1
    while [ "$n" -le 20 ]; do
      sleep 0.2
      emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"3b66c827f5cd911bb63dca61984985c7:$n\",\"title\":\"Running run_command\",\"kind\":\"execute\",\"status\":\"completed\",\"rawInput\":{\"CommandLine\":\"true\"}}}}"
      n=$((n + 1))
    done
    exec sleep 30
  elif has "$line" '"method":"session/prompt"' && has "$line" 'quota-'; then
    # agy's usage-limit banner: plain assistant text, then end_turn. the
    # process stays up (as agy does) so only zeron can retire it.
    chunk() { emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}}}"; }
    if has "$line" 'quota-single'; then
      chunk 'Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.'
    elif has "$line" 'quota-split'; then
      chunk 'Checking the repo.'
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"t-q","title":"Read lib.rs","kind":"read","status":"pending"}}}'
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t-q","status":"completed"}}}'
      chunk 'Usage Lim'
      chunk 'it Reached\n\n'
      chunk 'You have reached your current quota for this period.'
      chunk ' Your limit will reset in 3 days, 59 minutes.'
    elif has "$line" 'quota-glued-child'; then
      # the limit hit while a background child runs: the parent's text, its
      # start_subagent wrapper, the banner glued on, then a child's call
      # (flushed as failed on the same exhausted grant) before end_turn.
      chunk 'Spawning a helper.'
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"agy-1:5","title":"Running start_subagent","kind":"other","status":"in_progress","rawInput":{}}}}'
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"agy-1:5","status":"completed","rawOutput":{"isError":false}}}}'
      chunk 'Waiting on the helper.'
      chunk 'Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 7 minutes, 1 second.'
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"3b66c827f5cd911bb63dca61984985c7:1","title":"Running run_command","kind":"execute","status":"failed","rawInput":{"CommandLine":"true"}}}}'
    elif has "$line" 'quota-glued-prose'; then
      # prose quoting the banner glued on, then going on past it.
      chunk 'It said:'
      chunk 'Usage Limit Reached\n\nYou have reached your current quota for this period.'
      chunk '\n\nSo I waited for the reset.'
    elif has "$line" 'quota-glued'; then
      # agy 1.3.0 hitting the limit mid-turn: partial text, an open tool
      # call, the banner appended straight onto the text (no newline), then
      # the open call flushed as failed and end_turn.
      chunk 'Checking the repo.'
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call","toolCallId":"t-g","title":"Read lib.rs","kind":"read","status":"pending"}}}'
      chunk 'Now running the tests.'
      chunk 'Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 4 minutes, 2 seconds.'
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t-g","status":"failed"}}}'
    elif has "$line" 'quota-held'; then
      # prose quoting the banner glued on, then the turn left open until
      # zeron stops or interrupts it (settled cancelled above).
      chunk 'Quoting it:'
      chunk 'Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 9 minutes.'
      QUOTA_HELD=$id
    elif has "$line" 'quota-after'; then
      # pill-router's antigravity_quota_banner_after_output: output, then the
      # banner in its own chunk, with no tool call between.
      chunk 'I will start by reading the files.\n'
      chunk 'Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 2 hours, 5 minutes.'
    else
      chunk 'Usage of the quota API: when you see Usage Limit Reached\nYou have reached your current quota, wait.'
    fi
    [ -n "${QUOTA_HELD:-}" ] || emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  elif has "$line" '"method":"session/prompt"'; then
    [ "$BROWSER" = '/usr/bin/true %s' ] || exit 12
    if has "$line" 'auth-prompt-after-cancel'; then
      AUTH_AFTER_CANCEL=1
      emit '{"method":"session/update","params":{"sessionId":"agy-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Ready to cancel"}}}}'
      continue
    fi
    if [ -n "${FAKE_AGY_STALE_TURN:-}" ]; then
      printf 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?client_id=fake\n' >&2
      exec sleep 30
    fi
    if [ "$PROMPT_AUTH" -eq 1 ]; then
      emit "{\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"Authentication required\"}}"
      continue
    fi
    if [ "$EMPTY" -eq 1 ]; then
      emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
      continue
    fi
    if has "$line" 'permissions'; then
      read_pick=$(ask read ',"title":"Read lib.rs","locations":[{"path":"/w/src/lib.rs"}]')
      edit_pick=$(ask edit ',"title":"Edit lib.rs","locations":[{"path":"/w/src/lib.rs"}]')
      run_pick=$(ask execute ',"title":"cargo test","rawInput":{"command":"cargo test"}')
      emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"sets:$SETS perms:read=$read_pick;edit=$edit_pick;execute=$run_pick;\"}}}}"
      emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
      exit 0
    fi
    emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"sets:$SETS\"}}}}"
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
    exit 0
  else
    emit "{\"id\":$id,\"result\":{}}"
  fi
done
