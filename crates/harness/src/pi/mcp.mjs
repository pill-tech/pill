// Per-run Zeron delegation bridge. No global settings or packages are modified.
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { EventEmitter } from "node:events";
import { lstat, mkdir, readdir, realpath, unlink, writeFile } from "node:fs/promises";
import { request as httpRequest } from "node:http";
import { request as httpsRequest } from "node:https";
import { isAbsolute, join, resolve, sep } from "node:path";
import { PassThrough } from "node:stream";
import { StringDecoder } from "node:string_decoder";

// The host had Node.js load Pi's own code from a compile cache, and says so
// by the same folder in its mark. Node.js read the variable as it started:
// taken out here, it reaches no command Pi or its tools start. A person's own
// has no such mark, and stays.
{
  const { NODE_COMPILE_CACHE: cache, PILL_HARNESS_COMPILE_CACHE: mark } = process.env;
  if (mark !== undefined && cache === mark) delete process.env.NODE_COMPILE_CACHE;
  delete process.env.PILL_HARNESS_COMPILE_CACHE;
}

// JSON-RPC over stdio is one message to a line, ended by "\n" alone (an
// "\r" before it is dropped). node:readline also ends a line at a lone "\r"
// and at U+2028 and U+2029, which JSON allows raw inside a string: it cut
// such a message in two, neither half parsed, and its request waited for
// an answer that never came. Bytes are decoded as UTF-8 across chunks, so a
// character split between two chunks arrives whole.
function readLines(stream, onLine, onEnd) {
  const decoder = new StringDecoder("utf8");
  let pending = "";
  let ended = false;
  const emit = (got) => onLine(got.endsWith("\r") ? got.slice(0, -1) : got);
  stream.on("data", (chunk) => {
    const text = typeof chunk === "string" ? chunk : decoder.write(chunk);
    let start = 0;
    let at;
    while ((at = text.indexOf("\n", start)) !== -1) {
      const got = pending + text.slice(start, at);
      pending = "";
      start = at + 1;
      emit(got);
    }
    pending += text.slice(start);
  });
  const end = () => {
    if (ended) return;
    ended = true;
    const rest = pending + decoder.end();
    pending = "";
    if (rest) emit(rest);
    onEnd?.();
  };
  stream.on("end", end);
  stream.on("close", end);
}

// A message as one line. JSON.stringify leaves U+2028 and U+2029 raw in a
// string; escaped, a peer that splits lines as node:readline does reads the
// line whole too.
const line = (message) => JSON.stringify(message).replace(/[\u2028\u2029]/g, (c) => (c === "\u2028" ? "\\u2028" : "\\u2029")) + "\n";

// A server reached over Streamable HTTP (the config's `url`), with the
// surface of a spawned one that the bridge uses: messages written to `stdin`
// a line each, the server's read from `stdout` a line each, `error` and
// `exit`, and `kill`. So a server at an address and one started as a command
// share the handshake, the calls, the cancels and the reconnects; only no
// process is started.
//
// Each message is a POST of its own, sent at once (calls run side by side),
// with `headers` and, once `initialize` is answered, its session. Answers
// come as one JSON body or as an event stream. After the handshake one GET
// holds the stream of what the server says unasked, where it has one,
// opened again when it drops or is refused, however it is: each call has a
// connection of its own, so a lost stream of notices says nothing about the
// calls in flight, and a server that is gone shows on the next POST. A 405
// alone says there is no such stream, and is not asked again. A session the
// server no longer has (404), or a POST cut short, ends this connection as a
// process's exit does: what waits is refused, and the next call shakes hands
// again. The request a 404 answered was not run: its error names it
// (`notRun`). Redirects are not followed: the host gives a `url` only for
// servers of its own, which answer none.
//
// How long after a stream of notices dropped, or was refused, the next is
// asked for: twice the last wait each time, from the first to the second
// number, and the first again once a stream stayed open as long as the
// second. The host ends a session with no such stream for 60 s, so the
// longest wait is well under it.
const LISTEN_AGAIN_MS = 1000;
const LISTEN_AGAIN_MOST_MS = 30_000;
function connectHttp(url, headers) {
  const target = new URL(url);
  const send = target.protocol === "https:" ? httpsRequest : httpRequest;
  const server = new EventEmitter();
  const stdout = new PassThrough();
  const open = new Set();
  // Requests by their JSON-RPC id, so a cancelled one is let go.
  const asked = new Map();
  let session, listening, listenAgain = LISTEN_AGAIN_MS, missed = false, gone = false;
  const end = error => {
    if (gone) return;
    gone = true;
    server.stdin.writable = false;
    clearTimeout(listening);
    for (const request of open) request.destroy();
    open.clear();
    asked.clear();
    stdout.end();
    if (error) server.emit("error", error);
    server.emit("exit", null, null);
  };
  const lost = id => Object.assign(new Error("the MCP server no longer has this session"), {notRun: id});
  const say = text => { if (!gone) stdout.write(text); };
  const start = (method, extra, onResponse) => {
    const request = send(target, {
      method,
      // A connection to a request: a call may hold its own for an hour.
      agent: false,
      headers: {...headers, ...(session ? {"mcp-session-id": session} : {}), ...extra},
    }, onResponse);
    open.add(request);
    request.on("close", () => open.delete(request));
    return request;
  };
  // The data of each event of a stream, whole.
  const events = (response, onData, onEnd) => {
    let data = [];
    readLines(response, text => {
      if (text.startsWith("data:")) data.push(text.slice(text[5] === " " ? 6 : 5));
      else if (text === "" && data.length) {
        onData(data.join(" "));
        data = [];
      }
    }, onEnd);
  };
  const isEvents = response => String(response.headers["content-type"] ?? "").includes("text/event-stream");
  const listen = () => {
    const began = Date.now();
    // Once per GET: a reset is told twice, by the request and its response.
    let settled = false;
    const again = () => {
      if (gone || settled) return;
      settled = true;
      missed = true;
      if (Date.now() - began >= LISTEN_AGAIN_MOST_MS) listenAgain = LISTEN_AGAIN_MS;
      listening = setTimeout(listen, listenAgain);
      listenAgain = Math.min(listenAgain * 2, LISTEN_AGAIN_MOST_MS);
    };
    const request = start("GET", {accept: "text/event-stream"}, response => {
      if (response.statusCode === 404) {
        response.resume();
        return end(lost());
      }
      // No such stream here: notices are not owed.
      if (response.statusCode === 405) {
        settled = true;
        return response.resume();
      }
      // Any other refusal (a 503 of a busy server) may pass.
      if (response.statusCode !== 200 || !isEvents(response)) {
        response.resume();
        return again();
      }
      // The host keeps no notice for a stream that is not open: what changed
      // since the last one dropped is asked for, as if it had been said now.
      if (missed) {
        missed = false;
        say(line({jsonrpc: "2.0", method: "notifications/tools/list_changed"}));
      }
      events(response, text => say(`${text}\n`), again);
    });
    // Never `end`: the calls in flight are not on this connection.
    request.on("error", again);
    request.end();
  };
  const post = (text, done) => {
    const message = JSON.parse(text);
    const id = message.method !== undefined ? message.id : undefined;
    const body = Buffer.from(text, "utf8");
    let answered = id === undefined;
    // Refuses this request alone, as an error of the server's would.
    const refuse = why => {
      if (answered) return;
      answered = true;
      say(line({jsonrpc: "2.0", id, error: {code: -32603, message: why}}));
    };
    const request = start("POST", {
      "content-type": "application/json", accept: "application/json, text/event-stream", "content-length": body.length,
    }, response => {
      const status = response.statusCode;
      if (message.method === "initialize") session = response.headers["mcp-session-id"];
      if (status === 404 && session) {
        response.resume();
        return end(lost(id));
      }
      if (status < 200 || status > 299) {
        response.resume();
        return refuse(`the MCP server answered HTTP ${status}`);
      }
      // One line to a message, whatever line breaks it came with.
      const take = got => {
        let message;
        try { message = JSON.parse(got); } catch { return say(`${got.replace(/[\r\n]+/g, " ")}\n`); }
        if (message?.id === id && message.method === undefined) answered = true;
        say(line(message));
      };
      const over = () => {
        if (!response.complete && !request.cancelled) return end(new Error("the MCP server closed the connection before it answered"));
        refuse("the MCP server sent no answer");
      };
      if (isEvents(response)) events(response, take, over);
      else {
        const chunks = [];
        response.on("data", chunk => chunks.push(chunk));
        response.on("close", () => {
          const whole = Buffer.concat(chunks).toString("utf8").trim();
          if (whole && response.complete) take(whole);
          over();
        });
      }
      if (message.method === "notifications/initialized") listen();
    });
    if (id !== undefined) {
      asked.set(id, request);
      request.on("close", () => asked.delete(id));
    }
    request.on("error", error => { if (!request.cancelled) end(error); });
    request.end(body, done);
    // A cancel is said to the server first, then its call let go of here.
    const call = message.method === "notifications/cancelled" ? asked.get(message.params?.requestId) : undefined;
    if (call) {
      call.cancelled = true;
      request.on("close", () => call.destroy());
    }
  };
  server.stdin = Object.assign(new EventEmitter(), {
    writable: true,
    write: (text, done) => {
      if (gone) done?.(new Error("the MCP connection is closed"));
      else post(text, () => done?.());
      return !gone;
    },
  });
  server.stdout = stdout;
  server.kill = () => {
    if (gone) return;
    // Tells the server the session is over; nothing waits for its answer,
    // and it never holds this process open.
    if (session) {
      const bye = send(target, {method: "DELETE", agent: false, headers: {...headers, "mcp-session-id": session}}, response => response.resume());
      bye.on("error", () => {});
      bye.on("socket", socket => socket.unref());
      bye.end();
    }
    end();
  };
  return server;
}

// B116 follow-up: a tool's input schema as Pi hands it to the model, without
// the upper bounds a provider may enforce by cutting instead of refusing.
// Under schema-constrained decoding (OpenAI/Codex Responses honour
// `maxLength`) a string past `maxLength` came out cut at that length, mid
// token, its tail dropped and nothing said: a job_start command of 12,000
// characters reached the hub as its first 8,000 and the partial script
// ran. Without the bounds the call arrives whole and the server stays the
// only one to enforce them, refusing with its own words. `maxItems` and
// `maxProperties` cut an array or an object the same way, so they go too.
// Only schema keywords are dropped, never a property of that name; the
// catalog keeps the server's schema as it is (search answers and schema
// errors show the limits), and a schema with nothing to drop is returned
// as it is, the same object.
const UPPER_BOUNDS = ["maxLength", "maxItems", "maxProperties"];
const SCHEMA_MAPS = ["properties", "patternProperties", "$defs", "definitions", "dependentSchemas"];
const SCHEMA_LISTS = ["anyOf", "oneOf", "allOf", "prefixItems"];
const SCHEMA_ONES = ["items", "additionalProperties", "additionalItems", "unevaluatedItems", "unevaluatedProperties", "contains", "propertyNames", "not", "if", "then", "else"];
function withoutUpperBounds(schema, depth = 0) {
  if (!schema || typeof schema !== "object" || Array.isArray(schema) || depth > 64) return schema;
  let out = schema;
  const set = (key, value) => {
    if (out === schema) out = {...schema};
    if (value === undefined) delete out[key];
    else out[key] = value;
  };
  for (const key of UPPER_BOUNDS) if (key in schema) set(key, undefined);
  for (const key of SCHEMA_ONES) {
    const node = schema[key];
    // `items` may be a draft-7 tuple (an array of schemas).
    const next = Array.isArray(node) ? listWithoutUpperBounds(node, depth) : withoutUpperBounds(node, depth + 1);
    if (next !== node) set(key, next);
  }
  for (const key of SCHEMA_LISTS) {
    const list = schema[key];
    if (!Array.isArray(list)) continue;
    const next = listWithoutUpperBounds(list, depth);
    if (next !== list) set(key, next);
  }
  for (const key of SCHEMA_MAPS) {
    const map = schema[key];
    if (!map || typeof map !== "object" || Array.isArray(map)) continue;
    let copy = map;
    for (const [name, node] of Object.entries(map)) {
      const next = withoutUpperBounds(node, depth + 1);
      if (next === node) continue;
      if (copy === map) copy = {...map};
      copy[name] = next;
    }
    if (copy !== map) set(key, copy);
  }
  return out;
}
function listWithoutUpperBounds(list, depth) {
  let copy = list;
  list.forEach((node, i) => {
    const next = withoutUpperBounds(node, depth + 1);
    if (next === node) return;
    if (copy === list) copy = [...list];
    copy[i] = next;
  });
  return copy;
}

// What an unparseable line is shown as on stderr: enough to see what it
// was, never a whole multi-megabyte answer.
const SHOWN = 200;

// A tool's answer as Pi keeps it: the model's context, and the session's
// JSONL, which auto-compaction cannot shrink a single toolResult of. One
// 5.5 MB answer (`items_closed`) put a session past the model's window and
// every retry failed the same way, for good. Past Pi's own read/bash limits
// (its truncate.js: 50 KiB, 2,000 lines) an answer is saved whole to a file
// in the thread's folder and the model gets its size, the file's path and
// its first and last bytes; `structuredContent` past DETAILS_MAX_BYTES is
// left out of `details` (the session file), never sent to the model anyway.
const INLINE_MAX_BYTES = 50 * 1024;
const INLINE_MAX_LINES = 2000;
const DETAILS_MAX_BYTES = 16 * 1024;
const PREVIEW_HEAD_BYTES = 4096;
const PREVIEW_TAIL_BYTES = 2048;
// Under the thread's folder (Pi's cwd), ignored by Git (a `.gitignore` of
// `*` inside): `PI_MCP_SPILL_DIR` (or the config's `spillDir`), relative to
// that folder unless absolute, says another. Only this default folder gets
// that `.gitignore`: another may be a folder of the thread's own (or the
// user's), whose files a `*` would hide from Git, so it is never written
// (nor one there touched).
const SPILL_DIR = join(".pill", "tool-results");
// What the folder keeps: each spill a week at most, all of them within
// SPILL_BUDGET_BYTES (oldest first past it), swept each time one is
// written. Never the one just written, nor any under SPILL_KEEP_AT_LEAST_MS
// old: a turn still reading it. The config's `spillKeepMs` / `spillBudget`
// (or `PI_MCP_SPILL_KEEP_MS` / `PI_MCP_SPILL_BUDGET`) set others.
const SPILL_KEEP_MS = 7 * 24 * 60 * 60 * 1000;
const SPILL_BUDGET_BYTES = 100 * 1024 * 1024;
const SPILL_KEEP_AT_LEAST_MS = 60 * 60 * 1000;
// Names tried for a file whose name is taken (`-2` … before a random one).
const SPILL_NAME_TRIES = 8;
// What a spill file's name ends in, and the only files the sweep touches:
// a `spillDir` set to a folder holding the thread's own `.txt` files
// never loses them.
const SPILL_SUFFIX = ".spill.txt";

const utf8Bytes = text => Buffer.byteLength(text, "utf8");
const lineCount = text => {
  if (!text) return 0;
  let count = 1;
  for (let at = text.indexOf("\n"); at !== -1; at = text.indexOf("\n", at + 1)) count++;
  return text.endsWith("\n") ? count - 1 : count;
};
// At most `max` bytes from the start (or the end) of `buffer`, never cut
// inside a UTF-8 character: a cut at a continuation byte (10xxxxxx) moves
// back to where its character starts (or on, past it, for the end).
function headOf(buffer, max) {
  if (buffer.length <= max) return buffer.toString("utf8");
  let end = Math.max(0, max);
  while (end > 0 && (buffer[end] & 0xc0) === 0x80) end--;
  return buffer.subarray(0, end).toString("utf8");
}
function tailOf(buffer, max) {
  if (buffer.length <= max) return buffer.toString("utf8");
  let start = buffer.length - Math.max(0, max);
  while (start < buffer.length && (buffer[start] & 0xc0) === 0x80) start++;
  return buffer.subarray(start).toString("utf8");
}
// A name part safe in a file name: no separators, no leading dot (so never
// `..`), bounded.
const fileSafe = text => String(text ?? "").replace(/[^A-Za-z0-9._-]+/g, "_").replace(/^[._]+/, "").slice(0, 64);
const jsonBytes = value => {
  if (value === undefined) return 0;
  try {
    return utf8Bytes(JSON.stringify(value) ?? "");
  } catch {
    return Infinity;
  }
};
const grouped = n => n.toLocaleString("en-US");

export default function (pi) {
  const config = JSON.parse(process.env.ZERON_PI_MCP);
  // `child` is the server process (or its like for one reached at an
  // address, [connectHttp]), `ready` the one that finished its
  // handshake and has not exited since, `started` whether a session is
  // open (between session_start and session_shutdown).
  let child, ready, started = false, nextId = 0;
  const pending = new Map();
  function fail(error) {
    for (const request of [...pending.values()]) request.reject(error);
  }
  function close() {
    fail(new Error("Pill MCP connection closed"));
    child?.stdout?.destroy();
    child?.kill();
    child = undefined;
    ready = undefined;
  }
  function rpc(method, params, signal) {
    if (!child?.stdin.writable) return Promise.reject(new Error("Pill MCP is not connected"));
    if (signal?.aborted) return Promise.reject(new Error("Pill MCP request cancelled"));
    return new Promise((resolve, reject) => {
      const id = ++nextId;
      const cleanup = () => {
        clearTimeout(timer);
        signal?.removeEventListener("abort", abort);
        pending.delete(id);
      };
      const abort = () => {
        child?.stdin.write(line({jsonrpc: "2.0", method: "notifications/cancelled", params: {requestId: id}}));
        cleanup();
        reject(new Error("Pill MCP request cancelled"));
      };
      // wait_for_turn can wait up to an hour, and a plugin's tool (Pill's
      // recall_ask) for minutes: the same ceiling Codex gets
      // (ZERON_TOOL_TIMEOUT_SECS, 3600 + 120 s).
      const timer = setTimeout(() => {
        cleanup();
        reject(new Error(`Pill MCP ${method} timed out`));
      }, method === "tools/call" ? 3_720_000 : 15_000);
      pending.set(id, {
        resolve: value => { cleanup(); resolve(value); },
        // `notRun` names the one request a lost session refused.
        reject: error => { cleanup(); reject(error.notRun === undefined ? error : Object.assign(new Error(error.message), {again: error.notRun === id})); },
      });
      signal?.addEventListener("abort", abort, {once: true});
      child.stdin.write(line({jsonrpc: "2.0", id, method, params}), error => {
        if (error) pending.get(id)?.reject(error);
      });
    });
  }
  // The tools the server's tools/list answers with (its first page: a
  // nextCursor is not followed), kept for the deferred meta-tools and
  // fetched again on notifications/tools/list_changed (which an HTTP server's
  // stream of notices opened again after a drop counts as: connectHttp).
  // More tools than this and only the two meta-tools are registered (and
  // the eager ones); at most this, every tool directly, but the hub's
  // `tool_find`/`tool_run`, which always stay behind the two (registerCatalog). The
  // config's `deferThreshold`, else `PI_MCP_DEFER_THRESHOLD` in the server's
  // env (what a production McpServer carries), else 16; anything but a
  // whole number from 0 up counts as not given.
  const deferThreshold = Number.isInteger(config.deferThreshold) && config.deferThreshold >= 0 ? config.deferThreshold
    : /^\d+$/.test(String(config.env?.PI_MCP_DEFER_THRESHOLD ?? "")) ? Number(config.env.PI_MCP_DEFER_THRESHOLD)
    : 16;
  // Tools registered as tools of their own beside the meta-tools of a
  // deferred server (and, unprefixed, in place of prefixed ones): the
  // config's `eagerTools`, else `PI_MCP_EAGER_TOOLS` (comma separated) in
  // the server's env. `eagerUnprefixed` (or `PI_MCP_EAGER_UNPREFIXED=1`)
  // registers them by their bare names, unless a name is one of Pi's own
  // tools. `eagerBudget` (or `PI_MCP_EAGER_BUDGET`) caps the bytes of what
  // is registered eagerly (name, description and input schema as JSON),
  // 12288 by default; a tool over EAGER_PER_TOOL_MAX stays deferred.
  // None of these set: everything as before.
  const csv = text => String(text ?? "").split(",").map(name => name.trim()).filter(Boolean);
  const eagerTools = [...new Set(Array.isArray(config.eagerTools) ? config.eagerTools.filter(name => typeof name === "string" && name.trim()).map(name => name.trim()) : csv(config.env?.PI_MCP_EAGER_TOOLS))];
  const eagerUnprefixed = Boolean(config.eagerUnprefixed) || config.env?.PI_MCP_EAGER_UNPREFIXED === "1";
  const positive = value => /^\d+$/.test(String(value ?? "")) && Number(value) > 0 ? Number(value) : undefined;
  const eagerBudget = positive(config.eagerBudget) ?? positive(config.env?.PI_MCP_EAGER_BUDGET) ?? 12288;
  const EAGER_PER_TOOL_MAX = 3072;
  const PI_BUILTIN_TOOL_NAMES = new Set(["bash", "read", "write", "edit", "grep", "find", "ls"]);
  const registeredName = (prefix, toolName, unprefixed) => unprefixed && !PI_BUILTIN_TOOL_NAMES.has(toolName) ? toolName : `${prefix}${toolName}`;
  // Pi's Code Mode (the config's `codeMode`, else `PI_MCP_CODE_MODE=1` in
  // the server's env): a deferred server's listed tools that are not
  // registered directly are also offered to scripts alone
  // (`exposure: "codemode"`), as `${config.name}__<tool>` in the server's
  // namespace, so a script calls `await tools.<server>.<tool>(...)` with
  // nothing added to the system prompt. The eager tools, the two
  // meta-tools, and unlisted tools through `${prefix}call_tool` stay as
  // they are. Off: nothing of it, as before.
  const codeMode = config.codeMode === true || config.env?.PI_MCP_CODE_MODE === "1";
  let catalog = {byName: new Map(), list: []};
  function setCatalog(tools) {
    const list = tools.filter(tool => typeof tool?.name === "string");
    catalog = {byName: new Map(list.map(tool => [tool.name, tool])), list};
  }
  // Every tools/list, the first included, goes through here: one at a time
  // per server process, so an older answer never lands after a newer one.
  // A change announced while one is in flight may not be in its answer, so
  // it queues one follow-up; any more are the same follow-up. A fetch that
  // fails with a follow-up queued is tried once more. A malformed answer
  // fails the fetch and leaves the catalog as it was.
  let fetching;
  function fetchTools(owned) {
    if (fetching?.owned === owned) {
      fetching.again = true;
      return fetching.done;
    }
    const state = {owned, again: false};
    fetching = state;
    state.done = (async () => {
      let retried = false;
      try {
        for (;;) {
          state.again = false;
          let tools;
          try {
            const result = await rpc("tools/list", {});
            if (!Array.isArray(result?.tools)) throw new Error(`the MCP server ${config.name} answered tools/list without a tools array`);
            tools = result.tools;
          } catch (error) {
            if (child === owned && state.again && !retried) {
              retried = true;
              continue;
            }
            throw error;
          }
          if (child !== owned) throw new Error("Pill MCP connection closed");
          setCatalog(tools);
          if (!state.again) return;
        }
      } finally {
        if (fetching === state) fetching = undefined;
      }
    })();
    return state.done;
  }
  // B101: a handshake that failed once (a hub timeout as a session starts
  // or resumes) must not leave the session without this server's tools
  // for good. A call finding no live connection makes one: one handshake
  // at a time, which every waiting call shares, tried up to
  // CONNECT_ATTEMPTS times with CONNECT_BACKOFF_MS between. Only the
  // handshake is retried, never a tools/call (it may have run), but for one
  // a server at an address refused because its session is gone: that one
  // was not run, and is sent once more.
  const CONNECT_ATTEMPTS = 3;
  const CONNECT_BACKOFF_MS = [250, 1000];
  const cancelled = () => new Error("Pill MCP request cancelled");
  function untilAborted(promise, signal) {
    if (!signal) return promise;
    if (signal.aborted) return Promise.reject(cancelled());
    return new Promise((resolve, reject) => {
      const abort = () => reject(cancelled());
      signal.addEventListener("abort", abort, {once: true});
      promise.then(
        value => { signal.removeEventListener("abort", abort); resolve(value); },
        error => { signal.removeEventListener("abort", abort); reject(error); },
      );
    });
  }
  const pause = (ms, signal) => untilAborted(new Promise(resolve => setTimeout(resolve, ms)), signal);
  let connecting;
  function connect() {
    if (connecting) return connecting;
    const attempt = handshake();
    connecting = attempt;
    const settled = () => { if (connecting === attempt) connecting = undefined; };
    attempt.then(settled, settled);
    return attempt;
  }
  async function ensureConnected(signal) {
    let last;
    for (let attempt = 1; ; attempt++) {
      if (child && child === ready) return;
      if (!started) throw new Error("Pill MCP is not connected");
      if (signal?.aborted) throw cancelled();
      try {
        await untilAborted(connect(), signal);
        if (child && child === ready) return;
        last = new Error("Pill MCP connection closed");
      } catch (error) {
        if (signal?.aborted || !started) throw error;
        last = error;
      }
      if (attempt >= CONNECT_ATTEMPTS) {
        throw new Error(`the MCP server ${config.name} could not be reached after ${attempt} attempts (${last?.message ?? "no answer"}); nothing was run, and the next call tries again`);
      }
      await pause(CONNECT_BACKOFF_MS[Math.min(attempt, CONNECT_BACKOFF_MS.length) - 1], signal);
    }
  }
  async function callTool(name, args, signal) {
    await ensureConnected(signal);
    let result;
    try {
      result = await rpc("tools/call", {name, arguments: args}, signal);
    } catch (error) {
      if (!error.again) throw error;
      await ensureConnected(signal);
      result = await rpc("tools/call", {name, arguments: args}, signal);
    }
    if (result.isError) throw new Error(result.content?.filter(c => c.type === "text").map(c => c.text).join("\n") || "Pill tool failed");
    return {content: result.content, details: result.structuredContent ?? {}};
  }

  // What reaches Pi from a tool here (each registered tool's `execute`,
  // its answer or its error) is held to the inline limit. Bounded there,
  // not in callTool: the bridge reads `tool_find`'s whole answer itself.
  // The config's `inlineMax` (or `PI_MCP_INLINE_MAX`) sets another byte
  // limit; DETAILS_MAX_BYTES stays at most it, the line limit as it is.
  const inlineMax = positive(config.inlineMax) ?? positive(config.env?.PI_MCP_INLINE_MAX) ?? INLINE_MAX_BYTES;
  const detailsMax = Math.min(DETAILS_MAX_BYTES, inlineMax);
  const spillSetting = typeof config.spillDir === "string" && config.spillDir.trim() ? config.spillDir.trim()
    : typeof config.env?.PI_MCP_SPILL_DIR === "string" && config.env.PI_MCP_SPILL_DIR.trim() ? config.env.PI_MCP_SPILL_DIR.trim()
    : SPILL_DIR;
  const spillKeepMs = positive(config.spillKeepMs) ?? positive(config.env?.PI_MCP_SPILL_KEEP_MS) ?? SPILL_KEEP_MS;
  const spillBudget = positive(config.spillBudget) ?? positive(config.env?.PI_MCP_SPILL_BUDGET) ?? SPILL_BUDGET_BYTES;
  let spills = 0;
  const isInside = (root, path) => path === root || path.startsWith(root.endsWith(sep) ? root : root + sep);
  // The spill folder, made if missing (0700), as staging.rs's own_dir
  // holds its own: never through a link. Under the thread's folder (a
  // relative setting) each part from there is a real folder, never a link,
  // and its real path stays inside the thread folder's; an absolute one is
  // a real folder itself. Throws why not.
  async function spillFolder(cwd) {
    const real = async path => {
      const found = await lstat(path);
      if (found.isSymbolicLink()) throw new Error(`${path} is a link`);
      if (!found.isDirectory()) throw new Error(`${path} is not a folder`);
    };
    const own = async path => {
      try {
        await mkdir(path, {mode: 0o700});
      } catch (error) {
        if (error?.code !== "EEXIST") throw error;
      }
      await real(path);
    };
    if (isAbsolute(spillSetting)) {
      await mkdir(spillSetting, {recursive: true, mode: 0o700});
      await real(spillSetting);
      return spillSetting;
    }
    const root = resolve(cwd);
    const dir = resolve(root, spillSetting);
    if (dir === root || !isInside(root, dir)) throw new Error("the spill folder leads out of the thread's folder");
    let at = root;
    for (const part of dir.slice(root.length).split(sep).filter(Boolean)) {
      at = join(at, part);
      await own(at);
    }
    const [realRoot, realDir] = await Promise.all([realpath(root), realpath(dir)]);
    if (realDir === realRoot || !isInside(realRoot, realDir)) throw new Error("the spill folder leads out of the thread's folder");
    return dir;
  }
  // The folder's old spills: past spillKeepMs, then oldest first past
  // spillBudget, never `kept` (just written) nor one under
  // SPILL_KEEP_AT_LEAST_MS old, and only plain files ending in
  // SPILL_SUFFIX. `kept` null (a write that failed): none is spared for
  // being just written. Best effort.
  async function prune(dir, kept) {
    try {
      const now = Date.now();
      const files = [];
      for (const entry of await readdir(dir, {withFileTypes: true})) {
        if (!entry.isFile() || !entry.name.endsWith(SPILL_SUFFIX)) continue;
        const path = join(dir, entry.name);
        try {
          const found = await lstat(path);
          if (found.isFile()) files.push({path, size: found.size, age: now - found.mtimeMs});
        } catch {}
      }
      const removable = file => file.path !== kept && file.age >= SPILL_KEEP_AT_LEAST_MS;
      const gone = async file => {
        try {
          await unlink(file.path);
          return true;
        } catch {
          return false;
        }
      };
      const left = [];
      for (const file of files) {
        if (file.age > spillKeepMs && removable(file) && await gone(file)) continue;
        left.push(file);
      }
      let total = left.reduce((sum, file) => sum + file.size, 0);
      for (const file of left.sort((a, b) => b.age - a.age)) {
        if (total <= spillBudget) break;
        if (removable(file) && await gone(file)) total -= file.size;
      }
    } catch {}
  }
  // The whole text to a file named for the call (`<server>-<tool>-<call
  // id>.spill.txt`), 0600 in a 0700 folder (spillFolder), created new: a name
  // taken (a call id seen before) gets `-2`, `-3`, … then a random suffix,
  // so a file a transcript names is never written over. A write that
  // fails otherwise (a full disk) leaves no part file, and the folder is
  // swept still, so a full one can recover. Resolves to its path, or to
  // why it could not be written: never throws.
  async function spill(text, call) {
    try {
      const dir = await spillFolder(call.cwd);
      const id = fileSafe(call.id) || `${Date.now()}-${process.pid}-${++spills}`;
      const stem = `${fileSafe(config.name) || "mcp"}-${fileSafe(call.tool) || "tool"}-${id}`;
      if (resolve(dir) === resolve(call.cwd, SPILL_DIR)) {
        await writeFile(join(dir, ".gitignore"), "*\n", {flag: "wx", mode: 0o600}).catch(error => {
          if (error?.code !== "EEXIST") throw error;
        });
      }
      for (let attempt = 1; ; attempt++) {
        const suffix = attempt === 1 ? "" : attempt <= SPILL_NAME_TRIES ? `-${attempt}` : `-${randomBytes(4).toString("hex")}`;
        const path = resolve(dir, `${stem}${suffix}${SPILL_SUFFIX}`);
        if (!isInside(resolve(dir), path) || path === resolve(dir)) throw new Error("the file name left its folder");
        try {
          await writeFile(path, text, {flag: "wx", mode: 0o600});
        } catch (error) {
          if (error?.code === "EEXIST") {
            if (attempt < SPILL_NAME_TRIES + 4) continue;
            throw error;
          }
          // Created by this write (`wx`), then cut short: never left half.
          await unlink(path).catch(() => {});
          await prune(dir, null);
          throw error;
        }
        await prune(dir, path);
        return {path};
      }
    } catch (error) {
      return {error: firstLine(error?.message ?? error, 200) || "unknown error"};
    }
  }
  // What the model reads instead of an answer past the limit: its size,
  // where it is whole (or why it is not), its first and last bytes. Never
  // past the limit itself.
  function summary(text, bytes, lines, saved, call, failed) {
    const buffer = Buffer.from(text, "utf8");
    const what = `${failed ? "The error from " : ""}${call.tool} ${failed ? "was" : "answered"} ${grouped(bytes)} bytes (${grouped(lines)} ${lines === 1 ? "line" : "lines"}), past the ${grouped(inlineMax)}-byte / ${grouped(INLINE_MAX_LINES)}-line inline limit.`;
    const where = saved.path
      ? ` It is saved whole in ${saved.path}: read it in parts (read with offset/limit, grep, jq) rather than calling ${call.tool} again.`
      : ` It could not be saved to a file (${saved.error}): only its start and end are below. Ask for less (a filter, a limit, a page).`;
    const head = headOf(buffer, Math.min(PREVIEW_HEAD_BYTES, Math.floor(inlineMax / 2)));
    const tail = tailOf(buffer, Math.min(PREVIEW_TAIL_BYTES, Math.floor(inlineMax / 4)));
    const out = `${what}${where}\n--- first ${grouped(utf8Bytes(head))} bytes ---\n${head}\n--- last ${grouped(utf8Bytes(tail))} bytes ---\n${tail}`;
    return utf8Bytes(out) <= inlineMax ? out : headOf(Buffer.from(out, "utf8"), inlineMax);
  }
  const overLimit = (bytes, lines) => bytes > inlineMax || lines > INLINE_MAX_LINES;
  async function boundResult(result, call) {
    if (!result || typeof result !== "object") return result;
    const blocks = Array.isArray(result.content) ? result.content : [];
    // Images go on as they are; text, and any other block as its JSON, is
    // what is measured (and saved).
    const images = [], parts = [];
    for (const block of blocks) {
      if (block?.type === "image") images.push(block);
      else parts.push(block?.type === "text" && typeof block.text === "string" ? block.text : JSON.stringify(block) ?? "");
    }
    const text = parts.join("\n");
    const bytes = utf8Bytes(text), lines = lineCount(text);
    const detailsBytes = jsonBytes(result.details);
    const detailsOver = detailsBytes > detailsMax;
    const over = overLimit(bytes, lines);
    if (!over && !detailsOver) return result;
    const details = detailsOver ? {truncated: true, bytes: detailsBytes} : result.details;
    if (!over) return {...result, details};
    const saved = await spill(text, call);
    const spilled = {bytes, lines, ...(saved.path ? {path: saved.path} : {error: saved.error})};
    return {
      ...result,
      content: [{type: "text", text: summary(text, bytes, lines, saved, call, false)}, ...images],
      details: details && typeof details === "object" && !Array.isArray(details) ? {...details, spilled} : {spilled},
    };
  }
  async function boundError(error, call) {
    const message = String(error?.message ?? error);
    const bytes = utf8Bytes(message), lines = lineCount(message);
    if (!overLimit(bytes, lines)) throw error;
    const saved = await spill(message, call);
    throw Object.assign(new Error(summary(message, bytes, lines, saved, call, true)), error?.code === undefined ? {} : {code: error.code});
  }
  // A Pi tool's `execute` (toolCallId, params, signal, onUpdate, ctx),
  // its answer and its error bounded. `toolOf(args)` names the tool run.
  function bounded(execute, toolOf) {
    return async (id, args, signal, onUpdate, ctx) => {
      // Pi's ctx.cwd is a getter that throws once its runner is stale:
      // the process's folder then.
      let cwd;
      try {
        cwd = ctx?.cwd;
      } catch {}
      const call = {id, tool: toolOf(args), cwd: typeof cwd === "string" && cwd ? cwd : process.cwd()};
      let result;
      try {
        result = await execute(id, args, signal, onUpdate, ctx);
      } catch (error) {
        return boundError(error, call);
      }
      return boundResult(result, call);
    };
  }

  const prefix = `${config.name}_`;
  // The tools a session with `${prefix}search_tools`/`${prefix}call_tool`
  // registered directly beside them ([registerEager] past the threshold,
  // [registerListed] within it for a server with the hub's meta-tools).
  let eagerRegistered = new Map();
  const firstLine = (text, max = 160) => {
    const got = String(text ?? "").trim().split("\n", 1)[0].trim();
    return got.length > max ? `${got.slice(0, max - 1)}…` : got;
  };
  // Domains by how many tools they hold: `board_post` is in `board`. The
  // hub's own meta-tools (HUB_META) are never counted: Pi reaches them only
  // through the two here.
  const piListed = () => catalog.list.filter(tool => !HUB_META.has(tool.name));
  function domains(list = piListed()) {
    const counts = new Map();
    for (const {name} of list) {
      const domain = name.includes("_") ? name.slice(0, name.indexOf("_")) : name;
      const got = counts.get(domain) ?? {domain, count: 0, examples: []};
      got.count++;
      if (got.examples.length < 3) got.examples.push(name);
      counts.set(domain, got);
    }
    return [...counts.values()].sort((a, b) => b.count - a.count || a.domain.localeCompare(b.domain));
  }
  // `nameStrong`: the whole query, or every word of it, is in the tool's
  // name (a word found only in its description never is).
  function search(query, limit) {
    let q = String(query ?? "").trim().toLowerCase();
    if (q.startsWith(prefix.toLowerCase())) q = q.slice(prefix.length);
    const tokens = q.split(/[\s,]+/).flatMap(token => [token, ...token.split(/[_\-.]+/)]).filter(Boolean);
    const unique = [...new Set(tokens)];
    const scored = [];
    for (const tool of piListed()) {
      const name = tool.name.toLowerCase();
      const description = String(tool.description ?? "").toLowerCase();
      let score = name === q ? 1000 : name.includes(q) ? 100 : description.includes(q) ? 20 : 0;
      let hits = 0, nameHits = 0;
      for (const token of unique) {
        if (name.includes(token)) { score += 10; hits++; nameHits++; }
        else if (description.includes(token)) { score += 3; hits++; }
      }
      if (score === 0) continue;
      // Every word found beats most words found.
      if (hits === unique.length) score += 50;
      const exact = name === q;
      scored.push({tool, score, exact, nameStrong: exact || name.includes(q) || nameHits === unique.length});
    }
    scored.sort((a, b) => b.score - a.score || a.tool.name.localeCompare(b.tool.name));
    return {total: scored.length, found: scored.slice(0, limit)};
  }
  function searchTools(args, note) {
    const asked = args?.limit == null || args.limit === "" ? NaN : Number(args.limit);
    const limit = Number.isFinite(asked) ? Math.min(20, Math.max(1, Math.floor(asked))) : 5;
    const query = typeof args?.query === "string" ? args.query.trim() : "";
    let result;
    if (!query) {
      result = {server: config.name, total: piListed().length, domains: domains().slice(0, 30)};
    } else {
      const found = search(query, limit);
      // The exact name and the best three in full; the rest in a line.
      result = {
        server: config.name, query, matches: found.total,
        tools: found.found.map(({tool, exact}, rank) => ({
          name: tool.name,
          ...(eagerRegistered.has(tool.name) ? {registered_as: eagerRegistered.get(tool.name)} : {}),
          description: exact || rank < 3 ? String(tool.description ?? "") : firstLine(tool.description),
          inputSchema: tool.inputSchema ?? {type: "object"},
        })),
      };
      if (!found.total) result.hint = `No tool matched. Search with fewer or other words, or with an empty query to list the domains.`;
    }
    if (note) result.note = note;
    result.call = `${prefix}call_tool {"name": "<tool>", "arguments": {...}}`;
    return {content: [{type: "text", text: JSON.stringify(result)}], details: {matches: result.matches ?? result.total}};
  }
  // Hill-Climb 5A-Pi: a server with the hub's `tool_find` is searched by
  // it (it finds every tool the caller may run, the unlisted ones too),
  // with what it says rewritten for Pi: matches named once each, `tool_run`
  // and `tool_find` hints as `${prefix}call_tool` and `${prefix}search_tools`
  // (Pi has no tool of either name), the server's listed tools kept behind
  // the meta-tools found here as well, at most `limit` matches in all, and
  // the matching tools registered directly said in one line (at most
  // DIRECT_LINE_MAX bytes) instead of as matches. An empty query (and no
  // family) lists the domains of the tools listed here beside the server's
  // unlisted families. A server without `tool_find`, or a `tool_find` that
  // fails, is searched here, as before.
  const DIRECT_LINE_MAX = 300;
  const forPi = text => String(text)
    .replace(/\btool_run\b/g, `${prefix}call_tool`)
    .replace(/\btool_find\b/g, `${prefix}search_tools`);
  const callHint = () => `${prefix}call_tool {"name": "<tool>", "arguments": {...}}`;
  const ALREADY_LISTED = /\s*Already listed \(call directly, never through `?tool_run`?\):[^.]*\./g;
  function directLine(names) {
    const head = "Direct (eager, call directly): ";
    let line = "";
    for (const name of names) {
      const next = line ? `${line}, ${name}` : name;
      if (Buffer.byteLength(head + next) > DIRECT_LINE_MAX) break;
      line = next;
    }
    return line ? head + line : "";
  }
  // The empty query's answer: the domains of the tools listed here (as the
  // local search gives them, the hub's meta-tools left out) and the
  // server's unlisted families, from its `Families: a (2), b (1)`; a note
  // in another form is kept, its "no match" words taken off.
  function domainsView(parsed, text, note) {
    const said = parsed ? (typeof parsed.note === "string" ? parsed.note : "") : text;
    const result = {server: config.name, total: piListed().length, domains: domains().slice(0, 30)};
    const notes = [note];
    const families = /\bFamilies:\s*(.*?)\s*$/s.exec(said);
    if (families) {
      result.unlisted_families = families[1].split(/,\s*/).map(part => part.trim()).filter(Boolean).map(part => {
        const got = /^(.+?)\s*\((\d+)\)$/.exec(part);
        return got ? {family: got[1], count: Number(got[2])} : part;
      });
    } else {
      notes.push(forPi(String(said ?? "").replace(/^\s*No unlisted tool matches[^.]*\.\s*/i, "").replace(ALREADY_LISTED, "").trim()));
    }
    const joined = notes.filter(Boolean).join(" ");
    if (joined) result.note = joined;
    result.call = callHint();
    return {content: [{type: "text", text: JSON.stringify(result)}], details: {matches: result.total}};
  }
  async function runSearch(args, note, signal) {
    if (!catalog.list.length) await ensureConnected(signal);
    if (!catalog.byName.has(HUB_FIND)) return searchTools(args, note);
    const asked = args?.limit == null || args.limit === "" ? NaN : Number(args.limit);
    const limit = Number.isFinite(asked) ? Math.min(20, Math.max(1, Math.floor(asked))) : 5;
    const query = typeof args?.query === "string" ? args.query.trim() : "";
    const accepts = catalog.byName.get(HUB_FIND)?.inputSchema?.properties ?? {};
    const findArgs = {query};
    if (accepts.limit && Number.isFinite(asked)) findArgs.limit = limit;
    if (accepts.family && typeof args?.family === "string" && args.family.trim()) findArgs.family = args.family.trim();
    let answer;
    try {
      answer = await callTool(HUB_FIND, findArgs, signal);
    } catch (error) {
      // Cancelled: never a search here instead.
      if (signal?.aborted) throw error;
      const said = firstLine(error?.message ?? error, 200);
      const local = searchTools(args, [note, `Server search failed (${said}); these are the tools ${config.name} lists.`].filter(Boolean).join(" "));
      return {...local, content: local.content.map(c => c?.type === "text" ? {...c, text: forPi(c.text)} : c)};
    }
    const text = (answer.content ?? []).filter(c => c?.type === "text").map(c => c.text).join("\n");
    let parsed;
    try {
      parsed = JSON.parse(text);
    } catch {}
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) parsed = undefined;
    if (!query && !findArgs.family) return domainsView(parsed, text, note);
    // Tools registered directly the query matches: named in the line.
    const direct = [];
    const addDirect = name => {
      const as = eagerRegistered.get(name);
      if (as && !direct.includes(as)) direct.push(as);
    };
    // The listed tools the query matches here: those whose name holds it
    // (the whole query or every word) first, then the rest.
    const found = query ? search(query, 20).found : [];
    const strong = found.filter(({nameStrong}) => nameStrong);
    const weak = found.filter(({nameStrong}) => !nameStrong);
    const exactly = new Set(found.filter(({exact}) => exact).map(({tool}) => tool.name));
    let body, count;
    if (parsed) {
      const seen = new Set(HUB_META);
      // The server's own matches, once each. One marked `core: true` is a
      // tool the server lists (a blurb, no schema); listed here too, it is
      // taken as listed below, with its own full schema, not as a match.
      const hub = [];
      const coreListed = [];
      for (const match of Array.isArray(parsed.matches) ? parsed.matches : []) {
        const name = typeof match?.name === "string" ? match.name : undefined;
        if (!name || seen.has(name)) continue;
        if (match.core === true && catalog.byName.has(name)) {
          coreListed.push(catalog.byName.get(name));
          continue;
        }
        seen.add(name);
        if (eagerRegistered.has(name)) addDirect(name);
        else hub.push(match);
      }
      // What the server lists it leaves out of its matches (`already_listed`
      // names a few at most; a newer server marks them `core: true` in its
      // matches instead), yet here those are behind `${prefix}call_tool`
      // unless registered directly: they are matches too. Those the server
      // names, and those whose name holds the query, come first, then the
      // server's matches, all within `limit`; the others matched here only
      // fill what is left. One registered directly is named in the line
      // instead. Local entries are compact: a description's first line
      // unless the name is the query.
      const listed = [...coreListed, ...(Array.isArray(parsed.already_listed) ? parsed.already_listed : [])
        .map(name => catalog.byName.get(name)).filter(Boolean)];
      const entry = tool => ({
        name: tool.name,
        description: exactly.has(tool.name) ? String(tool.description ?? "") : firstLine(tool.description),
        input_schema: tool.inputSchema ?? {type: "object"},
      });
      const front = [];
      for (const tool of [...listed, ...strong.map(({tool}) => tool)]) {
        if (seen.has(tool.name)) continue;
        seen.add(tool.name);
        if (eagerRegistered.has(tool.name)) addDirect(tool.name);
        else front.push(entry(tool));
      }
      const wanted = [...front, ...hub];
      const matches = wanted.slice(0, limit);
      // A match cut here is one more the server's `more` did not count.
      const dropped = wanted.length - matches.length;
      for (const {tool} of weak) {
        if (matches.length >= limit) break;
        if (seen.has(tool.name) || eagerRegistered.has(tool.name)) continue;
        seen.add(tool.name);
        matches.push(entry(tool));
      }
      const {already_listed: _listed, note: said, matches: _matches, ...rest} = parsed;
      if (dropped && typeof rest.more === "number") rest.more += dropped;
      const result = {server: config.name, ...(query ? {query} : {}), ...rest, matches};
      // The server's note when nothing matched (it names the families);
      // its own run hint otherwise, as `call` says it here.
      const notes = [note, !matches.length && typeof said === "string" ? said.replace(ALREADY_LISTED, "").trim() : ""].filter(Boolean);
      if (notes.length) result.note = notes.join(" ");
      result.call = callHint();
      body = forPi(JSON.stringify(result));
      count = matches.length;
    } else {
      body = [note, forPi(text)].filter(Boolean).join("\n");
    }
    for (const {tool} of strong) addDirect(tool.name);
    const line = directLine(direct);
    return {
      content: [{type: "text", text: line ? `${body}\n${line}` : body}],
      details: {...(count === undefined ? {} : {matches: count}), ...(direct.length ? {direct} : {})},
    };
  }
  // What an argument or schema problem reads as: rmcp's serde words
  // (`missing field`, `unknown field`, `invalid type`, `expected …`),
  // JSON-Schema validators' (`is required`, `validation failed`), and the
  // like; and a JSON-RPC `-32602` (invalid params) whatever it says. Only
  // the error's first line (at most 300 characters) is read: a tool's own
  // multi-line output that merely mentions such words is not one.
  const ARGUMENT_ERROR = /missing (field|property|parameter|argument)|unknown (field|property|parameter|argument|variant)|invalid (type|value|length|params|parameters|arguments?|input)|expected (a|an|one of|struct|string|number|integer|boolean|object|array|map|sequence|value)\b|is required|required (field|property|parameter|argument)|deseriali[sz]|failed to parse (params|parameters|arguments)|validation (error|failed)/i;
  // Pi runs this before it checks the arguments against the schema:
  // some models send `arguments` as a JSON string, or as null, or put
  // the tool's arguments beside `name` instead of inside `arguments`.
  // Those keys are folded into `arguments`; one given there wins.
  function foldCall(args) {
    if (!args || typeof args !== "object" || Array.isArray(args) || typeof args.name !== "string") return args;
    // `args` (the key the hub's `tool_run` takes) stands for `arguments`
    // when that is not given, unless the tool named takes an `args` of its
    // own; and then only for a wrapper (`tool_run`, `${prefix}call_tool`), or
    // for `args` alone beside `name` that reads as arguments (null, an
    // object, or empty or JSON object text). Else it is one argument of
    // many (a `run_script`'s `args: [...]`), folded in below as any other.
    if (args.arguments === undefined && Object.hasOwn(args, "args") && argsMeansArguments(args)) {
      const {args: given, ...rest} = args;
      return foldCall({...rest, arguments: given});
    }
    let given = args.arguments;
    if (given === null) given = {};
    else if (typeof given === "string") {
      const text = given.trim();
      if (!text) given = {};
      else {
        try {
          given = JSON.parse(text);
        } catch {
          return args;
        }
      }
    }
    const {name: _name, arguments: _arguments, ...beside} = args;
    if (!Object.keys(beside).length) return given === args.arguments ? args : {...args, arguments: given};
    // Only into an object (or none at all): anything else is left for
    // the schema check to refuse.
    if (given !== undefined && (typeof given !== "object" || Array.isArray(given))) return args;
    return {name: args.name, arguments: {...beside, ...given}};
  }
  function argsMeansArguments(call) {
    const named = classify(call.name);
    const tool = named.kind === "tool" ? catalog.byName.get(named.tool) : undefined;
    const properties = tool?.inputSchema?.properties;
    if (properties && typeof properties === "object" && Object.hasOwn(properties, "args")) return false;
    if (named.kind === "envelope") return true;
    if (Object.keys(call).some(key => key !== "name" && key !== "args")) return false;
    const given = call.args;
    if (given === null) return true;
    if (typeof given === "object") return !Array.isArray(given);
    if (typeof given !== "string") return false;
    const text = given.trim();
    if (!text) return true;
    try {
      const parsed = JSON.parse(text);
      return parsed !== null && typeof parsed === "object" && !Array.isArray(parsed);
    } catch {
      return false;
    }
  }
  // The names `<name>_call_tool` goes by: a model also writes it bare, or
  // as Claude Code names MCP tools (`mcp__<name>__call_tool`).
  const wrapped = `mcp__${config.name}__`;
  const dotted = `${config.name}.`;
  // Hill-Climb 5A-Pi: the hub's own meta-tools. A server listing them
  // (Pill's) keeps them in the catalog, run over MCP by
  // `${prefix}search_tools` (tool_find) and `${prefix}call_tool` (tool_run,
  // for a tool the server does not list), but never registers them as Pi
  // tools beside those two.
  const HUB_FIND = "tool_find", HUB_RUN = "tool_run";
  const HUB_META = new Set([HUB_FIND, HUB_RUN]);
  // How many `<name>_call_tool` (or `tool_run`) wrappers inside one are
  // taken off.
  const UNWRAP_MOST = 3;
  // The names a model may mean by `name`, most literal first: as given,
  // then without `mcp__<name>__`, `<name>.` and `<name>_` (each taken off
  // in that order where it leads), and last that with `.` as `_` (the
  // hub's `board.read` is `board_read`).
  function nameCandidates(name) {
    const out = [];
    const add = got => { if (got && !out.includes(got)) out.push(got); };
    let got = String(name ?? "").trim();
    add(got);
    for (const known of [wrapped, dotted, prefix]) {
      if (got.startsWith(known)) add(got = got.slice(known.length));
    }
    add(got.replace(/\./g, "_"));
    return out;
  }
  // What a `name` given to `${prefix}call_tool` is, against the catalog
  // in hand: `tool`, a tool the server lists (`tool` its catalog name);
  // `envelope`, a `${prefix}call_tool` (with no server tool of that name)
  // or `tool_run` wrapping the call meant; `search`, `${prefix}search_tools`
  // (likewise) or `tool_find`; else `unlisted`. `normalized` is the name
  // with every prefix off and `.` as `_`.
  function classify(name) {
    const candidates = nameCandidates(name);
    const normalized = candidates[candidates.length - 1] ?? "";
    const listed = candidates.find(got => catalog.byName.has(got));
    if (listed === HUB_RUN) return {kind: "envelope", normalized};
    if (listed === HUB_FIND) return {kind: "search", normalized};
    if (listed) return {kind: "tool", tool: listed, normalized};
    if (normalized === "call_tool" || normalized === HUB_RUN) return {kind: "envelope", normalized};
    if (normalized === "search_tools" || normalized === HUB_FIND) return {kind: "search", normalized};
    return {kind: "unlisted", normalized};
  }
  // A call naming a wrapper itself (`${prefix}call_tool` where the server
  // has no tool of that name, or `tool_run`): the model wrapped the call it
  // meant in another. The inner call, `{name, arguments}` or `{name, args}`
  // (an object, or that as a JSON string), is the one run, at most
  // UNWRAP_MOST deep; at each level keys beside its `name` fold into its
  // `arguments` as above, so outer ones reach the inner call, the
  // innermost given winning. Anything else stays as it is.
  const isCallName = name => typeof name === "string" && classify(name).kind === "envelope";
  function inner(given) {
    if (typeof given === "string") {
      const text = given.trim();
      if (!text.startsWith("{")) return undefined;
      try {
        given = JSON.parse(text);
      } catch {
        return undefined;
      }
    }
    return given && typeof given === "object" && !Array.isArray(given) && typeof given.name === "string" && given.name.trim() ? given : undefined;
  }
  // A call naming no tool (its `name` missing or null): a call wrapped
  // in its `arguments` (or `args`) (`{arguments: {name, arguments}}`, as
  // an object or JSON text) is the one run, keys beside it folding in, the
  // inner given winning. Else `{name: ""}`, which passes Pi's schema check
  // (it wants a `name`) so `execute` says the shape the call needs. A
  // `name` of any other kind is left for the schema check.
  function nameless(args) {
    if (!args || typeof args !== "object" || Array.isArray(args) || (args.name !== undefined && args.name !== null)) return undefined;
    const {name: _name, arguments: given, ...beside} = args;
    let payload = given;
    if (payload === undefined && Object.hasOwn(beside, "args")) {
      payload = beside.args;
      delete beside.args;
    }
    const next = inner(payload);
    return next ? foldCall({...beside, ...next}) : {name: ""};
  }
  // The whole call given as JSON text of an object is that object; any
  // other text stays as it is, for the schema check.
  function objectFromText(text) {
    try {
      const parsed = JSON.parse(text.trim());
      return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : undefined;
    } catch {
      return undefined;
    }
  }
  // The first JSON value in `text` (after leading space) when it is an
  // object, read up to its balanced closing brace; `null` for a literal
  // null; else undefined.
  function firstJsonObject(text) {
    const start = text.search(/\S/);
    if (start < 0) return undefined;
    if (/^null(?=$|[\s,}\]])/.test(text.slice(start))) return null;
    if (text[start] !== "{") return undefined;
    let depth = 0, quoted = false, escaped = false;
    for (let at = start; at < text.length; at++) {
      const c = text[at];
      if (quoted) {
        if (escaped) escaped = false;
        else if (c === "\\") escaped = true;
        else if (c === '"') quoted = false;
        continue;
      }
      if (c === '"') quoted = true;
      else if (c === "{" || c === "[") depth++;
      else if (c === "}" || c === "]") {
        if (--depth === 0) {
          try {
            const parsed = JSON.parse(text.slice(start, at + 1));
            return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : undefined;
          } catch {
            return undefined;
          }
        }
      }
    }
    return undefined;
  }
  // A `name` the model wrote with the rest of the call run into it, as in
  // `record_rows","args":{"collection":"items"}` (or with `'`): the head
  // before the first quote is the tool's name when it reads as one. With
  // `"args":` or `"arguments":` (either quote) in the tail and no arguments given otherwise, the first
  // JSON object after it is the arguments; when that cannot be read, an
  // `error` says the shape a call takes. Undefined for a name with no `"`
  // (or a head that is no tool name): nothing to recover.
  const TOOL_NAME = /^[A-Za-z_][A-Za-z0-9_.\-]*$/;
  function recoverName(call) {
    if (!call || typeof call !== "object" || Array.isArray(call) || typeof call.name !== "string") return undefined;
    const at = call.name.search(/["']/);
    if (at < 0) return undefined;
    const head = call.name.slice(0, at).trim();
    if (!TOOL_NAME.test(head)) return undefined;
    const tail = call.name.slice(at);
    const given = call.arguments;
    const empty = given === undefined || given === null
      || (typeof given === "string" && !given.trim())
      || (typeof given === "object" && !Array.isArray(given) && !Object.keys(given).length);
    const key = /["'](?:args|arguments)["']\s*:/.exec(tail);
    if (!key || !empty) return {call: {...call, name: head}};
    const value = firstJsonObject(tail.slice(key.index + key[0].length));
    if (value === undefined) {
      const shown = call.name.length > SHOWN ? `${call.name.slice(0, SHOWN)}…` : call.name;
      return {error: new Error(`${prefix}call_tool got a malformed tool name ${JSON.stringify(shown)}: the arguments run into it could not be read. Call it as {"name": ${JSON.stringify(head)}, "arguments": {...}} (or "args"), the name alone and its arguments a JSON object beside it.`)};
    }
    return {call: {...call, name: head, arguments: value ?? {}}};
  }
  function prepareCall(args) {
    if (typeof args === "string") {
      const parsed = objectFromText(args);
      if (!parsed) return args;
      args = parsed;
    }
    let call = nameless(args) ?? foldCall(args);
    call = recoverName(call)?.call ?? call;
    for (let depth = 0; depth < UNWRAP_MOST && isCallName(call?.name); depth++) {
      const next = inner(call.arguments);
      if (!next) break;
      call = foldCall(next);
      call = recoverName(call)?.call ?? call;
    }
    return call;
  }
  // An argument or schema error carries the tool's input schema, so the
  // next call can be right without a search first.
  function callShowingSchema(name, given, signal, fallbackSchema) {
    const schema = () => JSON.stringify(catalog.byName.get(name)?.inputSchema ?? fallbackSchema ?? {type: "object"});
    return callTool(name, given, signal).catch(error => {
      const said = String(error?.message ?? "").split("\n", 1)[0].slice(0, 300);
      if (error?.code === -32602 || ARGUMENT_ERROR.test(said)) {
        throw Object.assign(new Error(`${error.message}\n${name} input schema: ${schema()}`), {code: error.code});
      }
      throw error;
    });
  }

  // A directly registered tool's arguments as a model may get them wrong:
  // the whole object as a JSON string, or a property the schema says is an
  // object (or an array) sent as JSON text of one. Only those are parsed;
  // any other input is returned as given, the same object.
  function prepareDirect(tool) {
    return args => {
      if (typeof args === "string") {
        const text = args.trim();
        if (!text) return {};
        try {
          const parsed = JSON.parse(text);
          if (parsed === null) return {};
          if (typeof parsed === "object" && !Array.isArray(parsed)) args = parsed;
          else return args;
        } catch {
          return args;
        }
      }
      if (!args || typeof args !== "object" || Array.isArray(args)) return args;
      const properties = tool.inputSchema?.properties;
      if (!properties || typeof properties !== "object") return args;
      let out = args;
      for (const [key, value] of Object.entries(args)) {
        if (typeof value !== "string") continue;
        const type = properties[key]?.type;
        const types = Array.isArray(type) ? type : [type];
        if (types.includes("string")) continue;
        const wantsObject = types.includes("object"), wantsArray = types.includes("array");
        if (!wantsObject && !wantsArray) continue;
        let parsed;
        try {
          parsed = JSON.parse(value.trim());
        } catch {
          continue;
        }
        const fits = Array.isArray(parsed) ? wantsArray : parsed !== null && typeof parsed === "object" && wantsObject;
        if (!fits) continue;
        if (out === args) out = {...args};
        out[key] = parsed;
      }
      return out;
    };
  }
  // Also what stands in for the server's tools when the session's
  // handshake failed: the catalog may then be empty (never fetched), and
  // the descriptions leave out the count and the domains.
  // The eager tools of a deferred server, registered as tools of their
  // own: those named that the catalog holds, in the order named, each
  // within EAGER_PER_TOOL_MAX and all within eagerBudget. Says which.
  function registerEager() {
    const registered = [];
    let used = 0;
    for (const name of eagerTools) {
      // The hub's own meta-tools stay behind the two here (Hill-Climb 5A-Pi).
      if (HUB_META.has(name)) continue;
      const tool = catalog.byName.get(name);
      if (!tool) continue;
      const size = Buffer.byteLength(JSON.stringify({name: tool.name, description: tool.description ?? "", inputSchema: tool.inputSchema ?? {type: "object"}}));
      if (size > EAGER_PER_TOOL_MAX) continue;
      if (used + size > eagerBudget) break;
      const as = registerOne(tool, eagerUnprefixed);
      if (!as) continue;
      used += size;
      registered.push({name: tool.name, as});
    }
    return registered;
  }
  // One tool as a Pi tool of its own: by its bare name where asked, and
  // if Pi refuses that (a name another extension holds), by its prefixed
  // one. Never throws: a tool Pi refuses either way is left to
  // `${prefix}call_tool`, so the meta-tools always register after (B101).
  function registerOne(tool, unprefixed) {
    // Says its input schema on an argument error, as `${prefix}call_tool`
    // does, and takes JSON text where its schema wants an object.
    const parameters = withoutUpperBounds(tool.inputSchema ?? {type: "object"});
    const spec = name => ({
      name, label: `Pill: ${tool.name}`,
      description: tool.description ?? "", parameters,
      prepareArguments: prepareDirect(tool),
      execute: bounded((_id, args, signal) => callShowingSchema(tool.name, args ?? {}, signal, tool.inputSchema ?? parameters), () => tool.name),
    });
    const name = registeredName(prefix, tool.name, unprefixed);
    try {
      pi.registerTool(spec(name));
      return name;
    } catch (error) {
      const prefixed = `${prefix}${tool.name}`;
      if (name !== prefixed) {
        try {
          pi.registerTool(spec(prefixed));
          return prefixed;
        } catch {}
      }
      process.stderr.write(`zeron-pi: ${tool.name} of ${config.name} could not be registered as a tool of its own (${error?.message ?? error}); ${prefix}call_tool runs it\n`);
      return undefined;
    }
  }
  // What `${prefix}call_tool` says to a call naming no tool to run: the
  // shape it takes, and the tools registered directly (registerEager or
  // registerListed).
  function shapeError(asked) {
    const registered = [...eagerRegistered.values()];
    const direct = registered.length ? ` These can also be called directly: ${registered.join(", ")}.` : "";
    const why = asked ? `${asked} wraps no tool to run (or is nested more than ${UNWRAP_MOST} deep)` : "no tool name was given";
    return new Error(`${prefix}call_tool needs a tool's name: ${why}. Call it as {"name": "<tool>", "arguments": {...}}.${direct} Find a name with ${prefix}search_tools.`);
  }
  function registerDeferred(eager = []) {
    // Hill-Climb 6A: the hub's meta-tools are never counted (Pi reaches
    // them only through the two here), so `others` is what search adds.
    const count = piListed().length;
    const counted = count ? `${count} ` : "";
    const top = domains().slice(0, 6).map(d => d.domain);
    let searchDescription = `Search the ${counted}tools of ${config.name} (${top.join(", ")}, …) by keyword; returns names, descriptions and input schemas. Run one with ${prefix}call_tool.`;
    if (!count || searchDescription.length > 250) searchDescription = `Search the ${counted}tools of ${config.name} by keyword; returns names, descriptions and input schemas. Run one with ${prefix}call_tool.`.slice(0, 250);
    if (eager.length) {
      const direct = eager.map(({as}) => as);
      const others = Math.max(0, count - eager.length);
      // With the hub's `tool_find`, search also finds the tools the server
      // does not list; without it and nothing left, nothing more is said.
      const finds = catalog.byName.has(HUB_FIND)
        ? (others ? `the ${others} others and those ${config.name} does not list` : `the tools ${config.name} does not list`)
        : others ? `the ${others} others` : "";
      const said = ` Registered directly already: ${direct.join(", ")}${finds ? `; search finds ${finds}` : ""}.`;
      if (searchDescription.length + said.length <= 1024) searchDescription += said;
    }
    pi.registerTool({
      name: `${prefix}search_tools`, label: `Pill: ${config.name} search`,
      description: searchDescription,
      parameters: {
        type: "object",
        properties: {
          query: {type: "string", description: "Words in a tool's name or description. Empty lists the domains."},
          limit: {type: "number", description: "Most tools to return (default 5, at most 20)."},
        },
      },
      // A catalog already fetched answers as it is; with none yet (the
      // session's handshake failed), the server is connected first.
      execute: bounded((_id, args, signal) => runSearch(args, undefined, signal), () => `${prefix}search_tools`),
    });
    pi.registerTool({
      name: `${prefix}call_tool`, label: `Pill: ${config.name} call`,
      // With the hub's `tool_run`, any tool the server does not list runs too.
      description: `Run one of the ${counted}tools of ${config.name}${catalog.byName.has(HUB_RUN) ? ` (or any tool ${config.name} does not list)` : ""} by name with its arguments. Find the name and input schema with ${prefix}search_tools first.`,
      parameters: {
        type: "object",
        properties: {
          name: {type: "string", description: `The tool's name, as ${prefix}search_tools gives it.`},
          arguments: {type: "object", description: "The tool's arguments, matching its input schema.", additionalProperties: true},
        },
        required: ["name"],
      },
      prepareArguments: prepareCall,
      // Named in its file by the tool it runs.
      execute: bounded(async (_id, args, signal) => {
        // Pi has run prepareCall (its prepareArguments) on `args` already:
        // any `<name>_call_tool` / `tool_run` wrappers it could take off
        // are gone. A malformed name it could not recover says why here.
        const recovered = recoverName(args);
        if (recovered?.error) throw recovered.error;
        if (recovered?.call) args = recovered.call;
        const asked = typeof args?.name === "string" ? args.name.trim() : "";
        // No tool named: the shape needs no server, so it is said at once.
        if (!asked) throw shapeError(asked);
        // Names resolve against a live server's catalog: connect first,
        // except for a search through this tool over a catalog in hand.
        if (!(classify(asked).kind === "search" && catalog.list.length)) await ensureConnected(signal);
        const named = classify(asked);
        // Only wrappers around no tool: say the shape.
        if (named.kind === "envelope") throw shapeError(asked);
        // The search meta-tool (or the hub's tool_find) asked for through
        // this one: searched here, never an unknown-tool error that sends
        // the model back to the tool it just named.
        if (named.kind === "search") {
          const {name: _name, arguments: inner, ...beside} = args;
          const given = inner && typeof inner === "object" && !Array.isArray(inner) ? inner : {};
          return runSearch({...beside, ...given}, `${prefix}search_tools can be called directly, without ${prefix}call_tool.`, signal);
        }
        const target = named.kind === "tool" ? named.tool : named.normalized;
        const given = args.arguments ?? {};
        if (given === null || typeof given !== "object" || Array.isArray(given)) {
          const schema = JSON.stringify(catalog.byName.get(target)?.inputSchema ?? {type: "object"});
          throw new Error(`arguments for ${target} must be a JSON object. Its input schema: ${schema}`);
        }
        if (named.kind === "tool") return callShowingSchema(target, given, signal);
        // A tool the server does not list: a server with the hub's
        // `tool_run` runs it there (it knows every tool the caller may run,
        // listed or not), its answer as it is; only a server without one
        // says here that there is no such tool.
        if (catalog.byName.has(HUB_RUN)) return callTool(HUB_RUN, {name: target, args: given}, signal);
        const near = search(asked, 3).found.map(({tool}) => tool.name);
        throw new Error(`${config.name} has no tool named ${JSON.stringify(asked)}.${near.length ? ` Close: ${near.join(", ")}.` : ""} Find it with ${prefix}search_tools.`);
      }, args => typeof args?.name === "string" && args.name.trim() ? args.name.trim() : `${prefix}call_tool`),
    });
  }
  // Spawns the server (or connects to its address) and runs its handshake (initialize, then the first
  // tools/list); resolves once it is `ready`. Any connection before it is
  // closed first.
  async function handshake() {
    close();
    child = config.url ? connectHttp(config.url, config.headers ?? {}) : spawn(config.command, config.args, {
      env: {...process.env, ...config.env}, stdio: ["pipe", "pipe", "inherit"],
    });
    const owned = child;
    const failed = error => {
      if (ready === owned) ready = undefined;
      if (child === owned) fail(error);
    };
    child.on("error", failed);
    child.on("exit", () => failed(new Error("Pill MCP server exited")));
    child.stdin.on("error", failed);
    readLines(child.stdout, text => {
      if (child !== owned || !text.trim()) return;
      let message;
      try {
        message = JSON.parse(text);
      } catch (error) {
        // Never silent: a lost answer would leave its request waiting.
        const shown = text.length > SHOWN ? `${text.slice(0, SHOWN)}… (${text.length} characters)` : text;
        process.stderr.write(`zeron-pi: the MCP server ${config.name} sent a line that is not JSON (${error.message}): ${JSON.stringify(shown)}\n`);
        return;
      }
      if (message?.method === "notifications/tools/list_changed") {
        fetchTools(owned).catch(error => {
          if (child === owned) process.stderr.write(`zeron-pi: refreshing the tools of the MCP server ${config.name} failed: ${error.message}\n`);
        });
        return;
      }
      if (message?.id === undefined || message.id === null) return;
      // A request of the server's own (it has a method, and its id may be
      // one this side is waiting on): never an answer. Ping is answered,
      // anything else is a method this client does not have.
      if (message.method !== undefined) {
        if (owned.stdin.writable) {
          owned.stdin.write(line(message.method === "ping"
            ? {jsonrpc: "2.0", id: message.id, result: {}}
            : {jsonrpc: "2.0", id: message.id, error: {code: -32601, message: `Method not found: ${message.method}`}}));
        }
        return;
      }
      const request = pending.get(message.id);
      if (!request) return;
      if (message.error) request.reject(Object.assign(new Error(message.error.message), {code: message.error.code}));
      else request.resolve(message.result);
    });
    try {
      await rpc("initialize", {protocolVersion: "2024-11-05", capabilities: {}, clientInfo: {name: "zeron-pi", version: "1"}});
      owned.stdin.write(line({jsonrpc: "2.0", method: "notifications/initialized"}));
      await fetchTools(owned);
      if (child !== owned) throw new Error("Pill MCP connection closed");
      ready = owned;
      return owned;
    } catch (error) {
      // A session started since owns the connection now.
      if (child === owned) close();
      throw error;
    }
  }
  pi.on("session_start", async () => {
    started = true;
    // A new session always starts its own server, never joins a
    // handshake already under way.
    connecting = undefined;
    try {
      await connect();
    } catch (error) {
      if (!started) return;
      // B101: never a session without this server's tools. Its catalog's
      // size is unknown, so the two meta-tools stand in, and the first
      // call through them connects (ensureConnected).
      process.stderr.write(`zeron-pi: starting the MCP server ${config.name} failed (${error.message}); ${prefix}search_tools and ${prefix}call_tool stand in for its tools and connect on first use\n`);
      eagerRegistered = new Map();
      registerDeferred();
      return;
    }
    registerCatalog();
  });
  // Hill-Climb 6A: the hub's meta-tools (`tool_find`, `tool_run`) are
  // keyed on by name, never by the catalog's size: a server listing either
  // always gets `${prefix}search_tools` and `${prefix}call_tool` (their
  // argument folding, name recovery and unwrapping), never a raw
  // `tool_find`/`tool_run`. Within the threshold every other tool is still
  // registered directly, as an eager one; a server without them registers
  // every tool directly, as before.
  function registerCatalog() {
    const hubMeta = catalog.byName.has(HUB_FIND) || catalog.byName.has(HUB_RUN);
    if (catalog.list.length <= deferThreshold && !hubMeta) {
      eagerRegistered = new Map();
      for (const tool of catalog.list) registerOne(tool, eagerUnprefixed);
      return;
    }
    const eager = catalog.list.length <= deferThreshold ? registerListed() : registerEager();
    eagerRegistered = new Map(eager.map(({name, as}) => [name, as]));
    registerDeferred(eager);
    registerCodeMode();
  }
  // Code Mode's tools ([codeMode]): every listed tool not registered
  // directly, the hub's meta-tools never. One Pi refuses is left to
  // `${prefix}call_tool`, said on stderr. Says which.
  function registerCodeMode() {
    if (!codeMode) return [];
    const namespace = {name: config.name, aliases: [config.name], description: `${config.name} workspace tools`};
    const registered = [];
    for (const tool of piListed()) {
      if (eagerRegistered.has(tool.name)) continue;
      const parameters = withoutUpperBounds(tool.inputSchema ?? {type: "object"});
      const name = `${config.name}__${tool.name}`;
      try {
        pi.registerTool({
          name, label: `Pill: ${tool.name}`,
          description: tool.description ?? "", parameters,
          exposure: "codemode", namespace,
          prepareArguments: prepareDirect(tool),
          execute: (_id, args, signal) => callShowingSchema(tool.name, args ?? {}, signal, tool.inputSchema ?? parameters),
        });
        registered.push(name);
      } catch (error) {
        process.stderr.write(`zeron-pi: ${tool.name} of ${config.name} could not be offered to Code Mode (${error?.message ?? error}); ${prefix}call_tool runs it\n`);
      }
    }
    return registered;
  }
  // Within the threshold, with the hub's meta-tools: every tool but those
  // directly, whatever their size (as without them). Says which.
  function registerListed() {
    const registered = [];
    for (const tool of piListed()) {
      const as = registerOne(tool, eagerUnprefixed);
      if (as) registered.push({name: tool.name, as});
    }
    return registered;
  }
  pi.on("session_shutdown", () => {
    started = false;
    connecting = undefined;
    close();
  });
  process.once("exit", close);
}
