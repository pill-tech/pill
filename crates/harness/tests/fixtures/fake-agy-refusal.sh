#!/bin/sh
# fake agy_acp_server for the B96 tests (acp_provider_error.rs).
#
# agy_acp_server 1.3.0 reports a model-API refusal (400 INVALID_ARGUMENT)
# as one ordinary agent_message_chunk, `Request contains an invalid
# argument.` (or `Agent execution error: ...` around it), and settles
# session/prompt with end_turn; its `finally` may close a tool left open
# after the chunk. it streams any other execution error it gives up on
# (`Agent execution error: could not find doneCh for checkpoint`) the same
# way (B96 follow-up 4). each prompt picks a scenario by its words; the process
# stays up between turns, as agy does (but `refusal-exit`), and writes its
# pid to the path after `pidfile:` in a prompt.
#
# B96 follow-up 6: it does the same with Google's passing 404 NOT_FOUND,
# `Requested entity was not found.`, most often right after a tool call
# (the `entity-*` and `tool-then-entity` scenarios).
#
# B96 follow-up 9: it does the same with Google's refusal of a file or image
# part it could not decode, `The provided file is malformed or corrupted and
# could not be decoded.`, alone or after a tool call opened the file (the
# `file-decode*` and `tool-then-file-decode` scenarios), and with Google's
# other wording of it, `Unable to process input: the file or media data is
# empty, corrupted, or malformed.`, most often right after agy's own
# read_file opened an image (the `*media-decode*` scenarios).
#
# B97: it does the same with an MCP server that failed to start, `The MCP
# server '<name>' failed to initialize: ...` or `MCP load failed for <name>:
# ...` (the `mcp-*` scenarios), for any cause.

emit() { printf '%s\n' "$1"; }
rid() { printf '%s' "$1" | sed 's/.*"id":\([0-9]*\).*/\1/'; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
update() { emit "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"agy-1\",\"update\":$1}}"; }
chunk() { update "{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}"; }
tool_open() { update "{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"$1\",\"title\":\"cargo build\",\"kind\":\"execute\",\"status\":\"in_progress\",\"rawInput\":{\"command\":\"cargo build\"}}"; }
tool_close() { update "{\"sessionUpdate\":\"tool_call_update\",\"toolCallId\":\"$1\",\"status\":\"$2\",\"rawOutput\":\"$3\"}"; }

MCP_HEAD='The MCP server '"'"'acme-logs'"'"' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\"'
REQFAIL='⚠ request failed (code 503): {\"error\":{\"message\":\"every target failed; last error: rate_limit_error\",\"type\":\"overloaded_error\"}}'
STREAM_502='iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nDate: Thu, 24 Dec 2026 07:14:47 GMT\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 20'
POLICY='Please provide a response that complies with content policies, or briefly explain to the user why you cannot help with this request.'
MCP_TAIL='. Fix the MCP server, or remove it from your configuration and start a new session, to continue.'

OPTIONS='[{"id":"model","name":"Model","category":"model","type":"select","currentValue":"gemini-3.7-flash-high","options":[{"value":"gemini-3.7-flash-high","name":"Gemini 3.7 Flash (High)"}]},{"id":"mode","name":"Session Mode","category":"mode","type":"select","currentValue":"default","options":[{"value":"default","name":"Default"},{"value":"auto_edit","name":"Auto Edit"},{"value":"yolo","name":"YOLO"}]}]'

while read -r line; do
  has "$line" '"id":' || continue
  id=$(rid "$line")
  if has "$line" '"method":"initialize"'; then
    emit "{\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true},\"authMethods\":[]}}"
  elif has "$line" '"method":"session/new"'; then
    emit "{\"id\":$id,\"result\":{\"sessionId\":\"agy-1\",\"configOptions\":$OPTIONS}}"
  elif has "$line" '"method":"session/set_config_option"'; then
    emit "{\"id\":$id,\"result\":{\"configOptions\":$OPTIONS}}"
  elif has "$line" '"method":"session/prompt"'; then
    if has "$line" 'pidfile:'; then
      pidfile=$(printf '%s' "$line" | sed 's/.*pidfile:\([^ "\\]*\).*/\1/')
      printf '%s' "$$" > "$pidfile"
    fi
    if has "$line" 'scenario:refusal-exit'; then
      # the refusal, the turn's end, and the process gone at once: the
      # response races the end of stdout (the EOF-race arm).
      chunk 'Request contains an invalid argument.'
      emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
      exit 0
    elif has "$line" 'scenario:refusal-await-stop'; then
      # the refusal, then the turn held open until the person's stop
      # (session/cancel) lands; the turn then ends end_turn regardless.
      chunk 'Request contains an invalid argument.'
      while read -r next; do
        has "$next" '"method":"session/cancel"' && break
      done
    elif has "$line" 'scenario:mcp-eof-exit'; then
      chunk "$MCP_HEAD: EOF$MCP_TAIL"
      emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
      exit 0
    elif has "$line" 'scenario:reqfail'; then
      # agy's request failure, the gateway's body in it, as the whole reply.
      chunk '\n'
      chunk "$REQFAIL"
      chunk '\n'
    elif has "$line" 'scenario:prose-reqfail'; then
      # The same on its own line below the agent's prose.
      chunk 'I updated the config and reran the build.'
      chunk "\\n$REQFAIL\\n"
    elif has "$line" 'scenario:prose-then-refusal'; then
      chunk 'I updated the config.\n'
      chunk 'Request contains an invalid argument.'
    elif has "$line" 'scenario:prose-quotes-reqfail'; then
      chunk 'The gateway said:\n\n```\n'
      chunk "$REQFAIL"
      chunk '\n```\nso I waited and it passed.'
    elif has "$line" 'scenario:mcp-canceled'; then
      chunk 'The MCP server '"'"'acme-logs'"'"' failed to initialize: context canceled'"$MCP_TAIL"
    elif has "$line" 'scenario:mcp-eof'; then
      chunk "$MCP_HEAD: EOF$MCP_TAIL"
    elif has "$line" 'scenario:mcp-reset'; then
      chunk "$MCP_HEAD: read tcp 127.0.0.1:52114->127.0.0.1:40999: read: connection reset by peer$MCP_TAIL"
    elif has "$line" 'scenario:mcp-unauthorized'; then
      chunk "$MCP_HEAD: 401 Unauthorized$MCP_TAIL"
    elif has "$line" 'scenario:mcp-missing'; then
      chunk 'The MCP server '"'"'acme-logs'"'"' failed to initialize: exec: \"acme-mcp\": executable file not found in $PATH'"$MCP_TAIL"
    elif has "$line" 'scenario:mcp-load-bare'; then
      # redpill.25, verbatim: the SDK's own words, no wrapper.
      chunk 'MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server'"'"'s session ended before it answered'
    elif has "$line" 'scenario:mcp-refused-split'; then
      # A server agy refuses to start, streamed in pieces.
      chunk 'The MCP server '"'"'me-rowan-dia'"'"' failed to '
      chunk 'initialize: refused: runs other programs or code'
      chunk "$MCP_TAIL"
    elif has "$line" 'scenario:mcp-context-canceled'; then
      # redpill.26, verbatim (#25814).
      chunk 'The MCP server '"'"'better-stack'"'"' failed to initialize: failed to get tools: context canceled'"$MCP_TAIL"
    elif has "$line" 'scenario:mcp-google-link'; then
      # #25324 Step 4 (P2-4): a Google sign-in link, its one-time token in
      # its query, in the failure's cause.
      chunk 'MCP load failed for acme-logs: Get \"https://accounts.google.com/ServiceLogin?plt=SECRET&x=1#frag\": EOF'
    elif has "$line" 'scenario:mcp-unspaced-sign'; then
      # agy's warning sign with no space after it, streamed on its own
      # first: the gate holds it, the turn fails on it unshown.
      chunk '⚠'
      chunk "$MCP_HEAD: EOF$MCP_TAIL"
    elif has "$line" 'scenario:mcp-load-unspaced-sign'; then
      # The same with the sign's emoji variation selector, on the SDK's
      # bare words.
      chunk '⚠️MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server'"'"'s session ended before it answered'
    elif has "$line" 'scenario:mcp-after-thought'; then
      # #25324 Step 4 (M1): a few words, a thought, then agy's bare words:
      # one run of reply text to the provider-error read, no failure.
      chunk 'Checking.'
      update '{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Looking at the servers."}}'
      chunk 'MCP load failed for docs: read: EOF'
    elif has "$line" 'scenario:mcp-line-prose'; then
      chunk 'MCP load failed for docs: EOF'
      chunk '\nso I restarted it and carried on.'
    elif has "$line" 'scenario:mcp-prose'; then
      chunk 'The logs server was down: '
      chunk "$MCP_HEAD: EOF$MCP_TAIL"
      chunk ' I will carry on without it.'
    elif has "$line" 'scenario:tool-then-mcp-eof'; then
      chunk 'Let me read the logs first.'
      tool_open b1
      tool_close b1 completed 'Finished dev profile'
      chunk "$MCP_HEAD: EOF$MCP_TAIL"
    elif has "$line" 'scenario:tool-then-refusal'; then
      chunk 'Let me run the build first.'
      tool_open b1
      tool_close b1 completed 'Finished dev profile'
      tool_open b2
      chunk 'Agent execution error: rpc error: code = InvalidArgument desc = Request contains an invalid argument.'
      tool_close b2 failed 'Tool execution failed'
    elif has "$line" 'scenario:done-ch'; then
      # B96 follow-up 4: an execution error agy gave up on, as the whole
      # reply of a turn that ran no tool.
      update '{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Resuming from the checkpoint."}}'
      chunk 'Agent execution error: could not find doneCh for checkpoint'
    elif has "$line" 'scenario:tool-then-done-ch'; then
      tool_open c1
      tool_close c1 completed 'Finished dev profile'
      chunk 'Agent execution error: could not find doneCh for checkpoint'
    elif has "$line" 'scenario:explains-done-ch'; then
      chunk 'Agent execution error: could not find doneCh for checkpoint\n\nThat line is what agy prints when its checkpoint store loses a channel.'
    elif has "$line" 'scenario:tool-then-media-decode'; then
      # agy's own read_file opened an image its model cannot take, then
      # Google refused it in its other words as the turn's last words.
      chunk 'Let me look at the screenshots.'
      tool_open r1
      tool_close r1 completed 'shot.webp'
      chunk 'Unable to process input: the file or media data is empty, corrupted, or malformed.'
    elif has "$line" 'scenario:prose-then-media-decode'; then
      # On its own last line below the agent's prose, no tool between.
      chunk 'I opened the screenshots to compare them.\n'
      chunk 'Unable to process input: the file or media data is empty, corrupted, or malformed.'
    elif has "$line" 'scenario:media-decode-chunked'; then
      # In pieces, behind agy's warning sign.
      chunk '⚠️ Unable to process input: '
      chunk 'the file or media data is empty, '
      chunk 'corrupted, or malformed'
    elif has "$line" 'scenario:media-decode-prose'; then
      chunk 'Google said '
      chunk '`Unable to process input: the file or media data is empty, corrupted, or malformed`'
      chunk ' for the old screenshot, so I re-exported it as PNG.'
    elif has "$line" 'scenario:media-decode-quoted'; then
      chunk 'The error was:\n\n```\nUnable to process input: the file or media data is empty, corrupted, or malformed.\n```'
    elif has "$line" 'scenario:media-decode-explained'; then
      chunk 'Unable to process input: the file or media data is empty, corrupted, or malformed. I will convert it to PNG first.'
    elif has "$line" 'scenario:media-decode-permanent'; then
      chunk '403 Forbidden: Unable to process input: the file or media data is empty, corrupted, or malformed.'
    elif has "$line" 'scenario:media-decode-limited'; then
      chunk '429 Too Many Requests: Unable to process input: the file or media data is empty, corrupted, or malformed.'
    elif has "$line" 'scenario:media-decode'; then
      chunk 'Unable to process input: the file or media data is empty, corrupted, or malformed.'
    elif has "$line" 'scenario:tool-then-output-blocked'; then
      # agy's own words for a block, no reason given, after a tool call.
      chunk 'Let me check the queue.'
      tool_open s1
      tool_close s1 completed 'queue empty'
      chunk 'Agent execution error: model output error: response blocked by content safety filters.\n'
      chunk "$POLICY"
    elif has "$line" 'scenario:output-blocked-prompt'; then
      chunk 'Agent execution error: model output error: response blocked by content safety filters: The prompt is blocked due to safety.\n'
      chunk "$POLICY"
    elif has "$line" 'scenario:output-blocked-prose'; then
      chunk 'The last turn said: response blocked by content safety filters: The prompt is blocked due to safety.\n'
      chunk "$POLICY"
    elif has "$line" 'scenario:output-blocked'; then
      chunk 'Agent execution error: model output error: response blocked by content safety filters.\n'
      chunk "$POLICY"
    elif has "$line" 'scenario:tool-then-stream-502'; then
      # The gateway answered the reply stream with a 502 after a tool call.
      chunk 'Let me check the queue.'
      tool_open s1
      tool_close s1 completed 'queue empty'
      chunk "Agent execution error: $STREAM_502"
      chunk ": $STREAM_502"
    elif has "$line" 'scenario:prose-then-stream-502'; then
      # The same part-way through the reply, glued onto its prose.
      chunk 'I rebased on the'
      chunk " delta.Agent execution error: $STREAM_502"
      chunk ": $STREAM_502"
    elif has "$line" 'scenario:stream-502-prose'; then
      chunk "Agent execution error: $STREAM_502"
      chunk '\n\nThat was the gateway; I will try again.'
    elif has "$line" 'scenario:stream-502'; then
      chunk "Agent execution error: $STREAM_502: $STREAM_502"
    elif has "$line" 'scenario:content-blocked-prose'; then
      chunk 'The last turn ended with `The response was blocked by content safety filters.`'
      chunk ' so I am picking the merge up again.'
    elif has "$line" 'scenario:tool-then-content-blocked'; then
      chunk 'Let me check the queue.'
      tool_open s1
      tool_close s1 completed 'queue empty'
      chunk 'The response was blocked by content safety filters.'
    elif has "$line" 'scenario:content-blocked'; then
      # Google's safety filters blocked the reply: the whole reply.
      chunk 'The response was blocked by content safety filters.'
    elif has "$line" 'scenario:tool-then-file-decode'; then
      # B96 follow-up 9: agy opened a damaged image itself, then Google
      # refused it as the turn's last words.
      chunk 'Let me look at the screenshot.'
      tool_open f1
      tool_close f1 completed 'shot.png'
      chunk 'The provided file is malformed or corrupted and could not be decoded.'
    elif has "$line" 'scenario:file-decode-prose'; then
      chunk 'Google said '
      chunk '`The provided file is malformed or corrupted and could not be decoded`'
      chunk ' for the old screenshot, so I re-exported it as PNG.'
    elif has "$line" 'scenario:file-decode'; then
      chunk 'The provided file is malformed or corrupted and could not be decoded.'
    elif has "$line" 'scenario:tool-then-entity'; then
      # B96 follow-up 6, the incident's shape: a tool call and its result,
      # then the 404 as the turn's last words.
      chunk 'Let me read the file first.'
      tool_open e1
      tool_close e1 completed 'Finished dev profile'
      chunk 'Requested entity was not found.'
    elif has "$line" 'scenario:entity-prose'; then
      chunk 'Google answered '
      chunk '`Requested entity was not found`'
      chunk ' for the old bucket, so I used the new one.'
    elif has "$line" 'scenario:entity-quoted'; then
      chunk 'The error was:\n\n```\nRequested entity was not found.\n```'
    elif has "$line" 'scenario:entity-permanent'; then
      chunk '404 Not Found: Requested entity was not found.'
    elif has "$line" 'scenario:entity'; then
      chunk 'Requested entity was not found.'
    elif has "$line" 'scenario:refusal'; then
      chunk 'Request contains an invalid argument.'
    elif has "$line" 'scenario:prose'; then
      chunk 'B69 retries a turn that ends with '
      chunk '`Request contains an invalid argument`'
      chunk ' from Google.'
    elif has "$line" 'scenario:quoted'; then
      chunk 'The error was:\n\n```\nRequest contains an invalid argument.\n```'
    elif has "$line" 'scenario:prefixed'; then
      chunk 'It said: '
      chunk 'Request contains an invalid argument.'
    elif has "$line" 'scenario:payload'; then
      chunk 'Agent execution error: Invalid JSON payload received. Unknown name \"mode\": Request contains an invalid argument.'
    else
      chunk 'All done.'
    fi
    emit "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
  else
    emit "{\"id\":$id,\"result\":{}}"
  fi
done
