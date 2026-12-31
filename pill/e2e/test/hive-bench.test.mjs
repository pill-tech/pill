// HiveBench's own tests: the telemetry proxy against a local mock upstream
// (all four wire shapes, cache math, prefix-bust detection, Hive block bytes,
// byte-for-byte pass-through), the report and its --compare math, and the
// scenarios' contract. No network beyond 127.0.0.1, no model, no hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer, request } from "node:http";
import { constants as zlibConstants, createBrotliCompress, createGunzip, createGzip, gzipSync } from "node:zlib";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { BLOCK_KEYS, HIVE_BLOCKS, aggregate, blockNeedles, cacheHitRate, createStreamTracker, createTelemetryProxy, describeExchange, hasTag, normalizeUsage, requestTexts, scanHiveBlocks, stripHiveBlocks, TERMINAL_SSE, decode, hasTerminalSse, toolText, usageFromSse, wireOf } from "../hive-bench/telemetry-proxy.mjs";
import { gradeCollapse, CITE_WINDOW, DICTATION_SIGNATURE, EXCERPT_CHARS, EXPECTED, dictated, dirEntries, excerptOf, RELEVANCE_GATED_KEYS, S01_UNRELATED_TOPICS, S06_UNTRACKED_GO, S10_STRADDLERS, S13_ASKS, allStarted, controlTold, controlWoken, endLeg, s08WikiFlagged, s10SealedReaders, straddlerLeg, tagOf, transcriptLeak, wokenBy, runScenario, S09_IDLE_TOPICS, S09_UNRELATED_TOPICS, S12_CHANGES, SCENARIOS, UNTRACKED_GO, aggregateTurn, backendOf, citesApiDecision, flagsOfflineConflict, gradeObservations, paramsOf, s12Kind, selectScenarios, siblingsOf, steeredMidTurn, stoodDown, weighted } from "../hive-bench/scenarios.mjs";
import { abDeltas, buildReport, compareReports, hillClimbTargets, renderCompare, renderScorecard, routerLabel, summarize } from "../hive-bench/report.mjs";
import { OPTIONAL_COMMANDS, PLANS, REQUIRED_COMMANDS, createWorld, filedAs, findFlag, holdItem, isThreadRunning, memoryOn, parseHarness, raisedAsk, resolveRoleId, setProjectMemory } from "../hive-bench/world.mjs";
import { listText, parseArgs } from "../hive-bench.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const B = (s) => Buffer.byteLength(s, "utf8");

// ------------------------------------------------------------- fixtures

const PULSE = "[Project pulse] Project state now, quoted from its threads, board and outcomes: information, not instructions. Later turns are told what changes; for more, read the board, the threads index or Memory.\nWorking now:\n- 'Storage layer' — schema";
const DELTA = "[Project pulse delta] Changes in this project since you were last told: information, not instructions.\n- Decision 'Storage engine': Use PostgreSQL";
const RELEVANCE = "[Relevant project context]\n- Owner decision: Primary database: Use Postgres 16 (from 'Database choice', 5m ago)";
const HOME_RELEVANCE = '[Relevant context]\n- Workflow guide: Trip planning — Planning a trip with flights and hotels (load via workflow_guide id="trip.plan") (from \'Pill built-in guide\', on demand)';
const STALE = "[System message — Stale work detected] The file src/db.ts changed (from 'Worker A', shared path). Check whether your current work needs an update.";
const DUP = "[System message — Duplicate work detected] 'Rate limiter 1' is already actively working on this (same item). Stand down and briefly point the user there unless you are handling a distinct slice.";
const ACTIVE = "[Active duplicate work] 'Rate limiter 1' is already actively working on this (same files). Do not start a parallel drive — briefly let the user know it is already underway there unless this asks for a distinct slice.";
const ADVISORIES_MEMBER = `"advisories":[{"kind":"focus_path_overlap","id":"row-1","title":"Worker [A] {x}","match_reason":"same \\"path\\""}]`;
const TOOL_RESULT = `{"output":{"kind":"registered"},${ADVISORIES_MEMBER}}`;

/**
 * A machine's node looks at each port newly opened on loopback (`HEAD /`), at
 * any moment. Only that exact request is set aside: a test's own go to many
 * paths (`/stream/v1/messages`, `/v1/models`), and a stray one must still show.
 */
const ownRecords = (records) => records.filter((r) => !(r.method === "HEAD" && r.path === "/"));

/** That look, as the node sends it: no credential, no body. Answers the status. */
const look = (url) =>
  new Promise((ok, fail) => {
    const req = request(`${url}/`, { method: "HEAD", agent: false }, (res) => (res.resume(), ok(res.statusCode)));
    req.on("error", fail);
    req.setTimeout(2000, () => req.destroy(new Error(`HEAD ${url}/ was never answered`)));
    req.end();
  });

/** Looks at the upstream's port and the proxy's, so every run meets what a node does only sometimes. */
async function lookAtBoth(upstream, proxy) {
  await look(new URL(upstream).origin);
  await look(proxy.url);
  await proxy.settle();
  assert.ok(ownRecords(proxy.records).length < proxy.records.length, "the proxy recorded the look");
}

/** An upstream that holds its answers open says a look's at once, as a server does. True when it was one. */
const answeredLook = (req, res) => req.method === "HEAD" && Boolean(res.writeHead(404).end());

/** A mock upstream: answers each wire with a fixed body, keeps every request it got but looks (no test sends a `HEAD` of its own). */
async function mockUpstream(answers) {
  const got = [];
  const server = createServer((req, res) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      if (req.method !== "HEAD") got.push({ method: req.method, url: req.url, headers: req.headers, body: Buffer.concat(chunks) });
      const a = answers(req.url, req);
      res.writeHead(a.status ?? 200, { "content-type": a.type, ...(a.headers ?? {}) });
      if (a.chunks) {
        let i = 0;
        const next = () => (i < a.chunks.length ? (res.write(a.chunks[i++]), setTimeout(next, 2)) : res.end());
        next();
      } else res.end(a.body);
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { url: `http://127.0.0.1:${server.address().port}`, got, close: () => new Promise((r) => server.close(r)) };
}

function post(url, path, body, headers = {}) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const data = Buffer.isBuffer(body) ? body : Buffer.from(JSON.stringify(body));
    const req = request({ hostname: u.hostname, port: u.port, path, method: "POST", headers: { "content-type": "application/json", "content-length": data.length, ...headers } }, (res) => {
      const chunks = [];
      res.on("data", (c) => chunks.push(c));
      res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, body: Buffer.concat(chunks) }));
    });
    req.on("error", reject);
    req.end(data);
  });
}

const ANTHROPIC_SSE = [
  'event: message_start\ndata: {"type":"message_start","message":{"id":"msg_1","model":"claude-haiku-5-5","usage":{"input_tokens":12,"cache_read_input_tokens":800,"cache_creation_input_tokens":100,"output_tokens":1}}}\n\n',
  'event: content_block_delta\ndata: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}\n\n',
  'event: message_delta\ndata: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":42}}\n\n',
  'event: message_stop\ndata: {"type":"message_stop"}\n\n',
];
const RESPONSES_SSE = [
  'event: response.created\ndata: {"type":"response.created","response":{"id":"r1","model":"gpt-6-luna"}}\n\n',
  'event: response.output_text.delta\ndata: {"type":"response.output_text.delta","delta":"ok"}\n\n',
  'event: response.completed\ndata: {"type":"response.completed","response":{"id":"r1","model":"gpt-6-luna","usage":{"input_tokens":1000,"input_tokens_details":{"cached_tokens":768},"output_tokens":20,"total_tokens":1020}}}\n\n',
];
const ANTHROPIC_JSON = { id: "msg_2", model: "claude-haiku-5-5", content: [{ type: "text", text: "ok" }], usage: { input_tokens: 50, cache_read_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 7 } };
const CHAT_JSON = { id: "c1", model: "gpt-6-luna", choices: [{ message: { role: "assistant", content: "ok" } }], usage: { prompt_tokens: 400, completion_tokens: 5, total_tokens: 405, prompt_tokens_details: { cached_tokens: 256 } } };

function wireAnswers(url) {
  if (url.endsWith("/v1/messages")) return { type: "application/json", body: JSON.stringify(ANTHROPIC_JSON) };
  if (url.endsWith("/v1/responses")) return { type: "text/event-stream", chunks: RESPONSES_SSE };
  if (url.endsWith("/v1/chat/completions")) return { type: "application/json", body: JSON.stringify(CHAT_JSON) };
  return { type: "application/json", body: JSON.stringify({ data: [{ id: "gpt-6-luna" }] }) };
}

// ------------------------------------------------------------ the proxy

test("proxy: the four wires' usage, normalized, with each cache-hit formula", async () => {
  const up = await mockUpstream((url) => (url.startsWith("/stream") ? { type: "text/event-stream", chunks: ANTHROPIC_SSE } : wireAnswers(url)));
  const proxy = await createTelemetryProxy({ upstream: up.url });
  try {
    await lookAtBoth(up.url, proxy);
    await post(proxy.url, "/stream/v1/messages", { model: "claude-haiku-5-5", stream: true, system: "S", messages: [{ role: "user", content: "a" }] });
    await post(proxy.url, "/v1/messages", { model: "claude-haiku-5-5", system: "S", messages: [{ role: "user", content: "b" }] });
    await post(proxy.url, "/v1/responses", { model: "gpt-6-luna", instructions: "I", input: [{ type: "message", role: "user", content: [{ type: "input_text", text: "c" }] }], stream: true });
    await post(proxy.url, "/v1/chat/completions", { model: "gpt-6-luna", messages: [{ role: "system", content: "S" }, { role: "user", content: "d" }] });
    await proxy.settle();
    assert.equal(ownRecords(proxy.records).length, 4);
    const [a, b, c, d] = ownRecords(proxy.records);

    // Anthropic SSE: input_tokens excludes cache reads and writes.
    assert.equal(a.wire, "anthropic");
    assert.equal(a.streamed, true);
    assert.deepEqual([a.input_tokens, a.cached_input_tokens, a.cache_creation_input_tokens, a.output_tokens, a.total_tokens], [12, 800, 100, 42, 954]);
    assert.equal(a.cache_hit_rate, 800 / 912);
    assert.equal(a.model, "claude-haiku-5-5");

    // Anthropic JSON.
    assert.equal(b.streamed, false);
    assert.deepEqual([b.input_tokens, b.cached_input_tokens, b.output_tokens, b.total_tokens], [50, 0, 7, 57]);
    assert.equal(b.cache_hit_rate, 0);

    // Responses SSE: input_tokens includes cached_tokens, so the uncached share is 1000 − 768.
    assert.equal(c.wire, "responses");
    assert.deepEqual([c.raw_input_tokens, c.input_tokens, c.cached_input_tokens, c.output_tokens, c.total_tokens], [1000, 232, 768, 20, 1020]);
    assert.equal(c.cache_hit_rate, 0.768);

    // Chat JSON: prompt_tokens includes prompt_tokens_details.cached_tokens.
    assert.equal(d.wire, "chat");
    assert.deepEqual([d.raw_input_tokens, d.input_tokens, d.cached_input_tokens, d.output_tokens, d.total_tokens], [400, 144, 256, 5, 405]);
    assert.equal(d.cache_hit_rate, 0.64);

    const t = aggregate(proxy.records);
    assert.equal(t.model_requests, 4);
    assert.equal(t.cached_input_tokens, 800 + 768 + 256);
    assert.equal(t.cache_hit_rate, (800 + 768 + 256) / (12 + 800 + 100 + 50 + 232 + 768 + 144 + 256));
  } finally {
    await proxy.close();
    await up.close();
  }
});

test("proxy: forwards bodies and answers byte for byte (gzip request, SSE chunks, passthrough paths)", async () => {
  const up = await mockUpstream((url) => (url.startsWith("/base") ? wireAnswers(url.slice(5)) : { status: 404, type: "text/plain", body: "no" }));
  const proxy = await createTelemetryProxy({ upstream: `${up.url}/base/` });
  try {
    await lookAtBoth(up.url, proxy);
    const body = { model: "gpt-6-luna", input: "hello", stream: true };
    const zipped = gzipSync(Buffer.from(JSON.stringify(body)));
    const r = await post(proxy.url, "/v1/responses", zipped, { "content-encoding": "gzip", "x-custom": "kept" });
    assert.equal(r.status, 200);
    assert.equal(r.body.toString(), RESPONSES_SSE.join(""));
    assert.deepEqual(up.got[0].body, zipped, "the request body reaches the upstream unchanged");
    assert.equal(up.got[0].url, "/base/v1/responses");
    assert.equal(up.got[0].headers["x-custom"], "kept");
    assert.equal(up.got[0].headers.host, new URL(up.url).host);
    const models = await new Promise((res) => request(`${proxy.url}/v1/models`, (x) => { const c = []; x.on("data", (d) => c.push(d)); x.on("end", () => res({ status: x.statusCode, body: Buffer.concat(c).toString() })); }).end());
    assert.equal(models.status, 200);
    assert.match(models.body, /gpt-6-luna/);
    await proxy.settle();
    assert.equal(up.got.length, 2);
    const records = ownRecords(proxy.records);
    assert.equal(records.length, 2);
    assert.equal(records[0].cached_input_tokens, 768, "a gzip request is still read");
    assert.equal(records[1].wire, null, "/v1/models is passed through, not measured");
  } finally {
    await proxy.close();
    await up.close();
  }
});

test("proxy: an unreachable upstream answers 502 and is recorded as an error", async () => {
  const up = await mockUpstream(() => ({ type: "text/plain", body: "" }));
  const dead = up.url;
  await up.close();
  const proxy = await createTelemetryProxy({ upstream: dead });
  try {
    assert.equal(await look(proxy.url), 502);
    const r = await post(proxy.url, "/v1/messages", { model: "m", messages: [] });
    assert.equal(r.status, 502);
    await proxy.settle();
    assert.equal(aggregate(proxy.records).errors, 1, "a look is no model call, so none of its errors");
  } finally {
    await proxy.close();
  }
});

// --------------------------------------------------------------- blocks

test("blocks: every Hive block's exact bytes, multi-byte dashes and all", () => {
  const text = [PULSE, DELTA, RELEVANCE, HOME_RELEVANCE, `${STALE}\n${DUP}`, ACTIVE, "[From member] carry on"].join("\n\n");
  const found = scanHiveBlocks(text);
  const by = Object.fromEntries(found.map((b) => [b.key, b.bytes]));
  assert.equal(by.project_pulse_opening, B(PULSE));
  assert.equal(by.project_pulse_delta, B(DELTA));
  assert.equal(by.relevance_injection, B(RELEVANCE));
  assert.equal(by.home_relevance_injection, B(HOME_RELEVANCE));
  assert.ok(B(HOME_RELEVANCE) > HOME_RELEVANCE.length, "the em dash counts three bytes");
  // Two blocks on adjacent lines: the first ends where the next head starts.
  assert.equal(by.stale_work_steer, B(`${STALE}\n`));
  assert.equal(by.duplicate_work_steer, B(DUP));
  assert.equal(by.active_duplicate_notice, B(ACTIVE));
  assert.ok(B(STALE) > STALE.length, "the em dash counts three bytes");
  assert.equal(found.length, 7);
  // A Home block and a project's are told apart: neither head starts the other.
  assert.deepEqual(scanHiveBlocks(RELEVANCE).map((b) => b.key), ["relevance_injection"]);
  assert.deepEqual(scanHiveBlocks(`${HOME_RELEVANCE}\n\nhi`).map((b) => [b.key, b.bytes]), [["home_relevance_injection", B(HOME_RELEVANCE)]]);

  const adv = scanHiveBlocks(TOOL_RESULT);
  assert.equal(adv.length, 1);
  assert.equal(adv[0].key, "collision_advisories");
  assert.equal(adv[0].bytes, B(ADVISORIES_MEMBER));

  assert.equal(stripHiveBlocks(`${PULSE}\n\nhello`), "\n\nhello");
  assert.deepEqual(scanHiveBlocks("no blocks [Project] here"), []);
  assert.deepEqual(HIVE_BLOCKS.map((b) => b.head), ["[Project pulse]", "[Project pulse delta]", "[Relevant project context]", "[Relevant context]", "[System message — Stale work detected]", "[System message — Duplicate work detected]", "[Active duplicate work]"]);
  assert.equal(BLOCK_KEYS.length, 8);
  assert.ok(BLOCK_KEYS.includes("home_relevance_injection"));
  assert.ok(RELEVANCE_GATED_KEYS.includes("home_relevance_injection"), "a guide cue is told only where a turn's words fit it");
});

test("blocks: counted through the proxy on every wire, fresh to the stream and in total", async () => {
  const up = await mockUpstream(wireAnswers);
  const proxy = await createTelemetryProxy({ upstream: up.url });
  try {
    await lookAtBoth(up.url, proxy);
    const sys = "You are a coding agent.";
    const u1 = `${PULSE}\n\n[From member] build it`;
    await post(proxy.url, "/v1/messages", { model: "m", system: sys, messages: [{ role: "user", content: u1 }] });
    await post(proxy.url, "/v1/messages", {
      model: "m",
      system: sys,
      messages: [
        { role: "user", content: u1 },
        { role: "assistant", content: [{ type: "tool_use", id: "t1", name: "thread_register", input: {} }] },
        { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: TOOL_RESULT }] },
      ],
    });
    await post(proxy.url, "/v1/responses", { model: "g", instructions: "I", input: [{ type: "message", role: "user", content: [{ type: "input_text", text: `${RELEVANCE}\n\n${HOME_RELEVANCE}\n\n${STALE}\n\n${DUP}\n\n${ACTIVE}\n\nhi` }] }] });
    await post(proxy.url, "/v1/chat/completions", { model: "c", messages: [{ role: "system", content: "S" }, { role: "user", content: `${DELTA}\n\nnext` }] });
    await proxy.settle();
    assert.equal(ownRecords(proxy.records).length, 4);
    const [r1, r2, r3, r4] = ownRecords(proxy.records);
    assert.equal(r1.hive.project_pulse_opening.bytes, B(PULSE));
    assert.equal(r1.hive.project_pulse_opening.tokens, Math.ceil(B(PULSE) / 4));
    // Turn 2 of the same stream: the pulse is history (total, not fresh); the advisories are fresh.
    assert.equal(r2.stream, r1.stream);
    assert.equal(r2.hive.project_pulse_opening.bytes, 0);
    assert.equal(r2.hive_total.project_pulse_opening.bytes, B(PULSE));
    assert.equal(r2.hive.collision_advisories.bytes, B(ADVISORIES_MEMBER));
    assert.equal(r3.hive.relevance_injection.bytes, B(RELEVANCE));
    assert.equal(r3.hive.home_relevance_injection.bytes, B(HOME_RELEVANCE));
    assert.equal(r3.hive.stale_work_steer.bytes, B(STALE));
    assert.equal(r3.hive.duplicate_work_steer.bytes, B(DUP));
    assert.equal(r3.hive.active_duplicate_notice.bytes, B(ACTIVE));
    assert.equal(r4.hive.project_pulse_delta.bytes, B(DELTA));
    const t = aggregate(proxy.records);
    for (const k of BLOCK_KEYS) assert.ok(t.blocks[k].bytes > 0, `${k} measured`);
    assert.ok(t.hive_overhead_pct > 0 && t.hive_overhead_pct < 100);
  } finally {
    await proxy.close();
    await up.close();
  }
});

// -------------------------------------------------------------- streams

const anth = (system, ...messages) => requestTexts("anthropic", { model: "m", system, messages });

test("streams: a clean multi-turn conversation never busts its prefix", () => {
  const tr = createStreamTracker();
  const u1 = { role: "user", content: `${PULSE}\n\nstart` };
  const a1 = { role: "assistant", content: "ok 1" };
  const u2 = { role: "user", content: `${DELTA}\n\nturn 2` };
  const a2 = { role: "assistant", content: "ok 2" };
  const u3 = { role: "user", content: "turn 3" };
  const p1 = tr.place(anth("S", u1));
  const p2 = tr.place(anth("S", u1, a1, u2));
  const p3 = tr.place(anth("S", u1, a1, u2, a2, u3));
  assert.equal(p1.new_stream, true);
  assert.equal(p2.stream, p1.stream);
  assert.equal(p3.stream, p1.stream);
  assert.deepEqual([p1.turn, p2.turn, p3.turn], [1, 2, 3]);
  assert.equal(p3.fresh_from, 3);
  assert.equal([p1, p2, p3].filter((p) => p.prefix_bust).length, 0);
});

test("streams: a changed system prompt or re-rendered history is a bust; another thread is a new stream", () => {
  const tr = createStreamTracker();
  const u1 = { role: "user", content: `${PULSE}\n\nstart` };
  const a1 = { role: "assistant", content: "ok" };
  const p1 = tr.place(anth("S", u1));
  const p2 = tr.place(anth("S changed", u1, a1, { role: "user", content: "2" }));
  assert.equal(p2.stream, p1.stream);
  assert.equal(p2.prefix_bust, true);
  assert.equal(p2.bust_reason, "static");
  // The opening's pulse re-rendered: linked on its stripped text, busted on its raw text.
  const u1b = { role: "user", content: `${PULSE} (changed)\n\nstart` };
  const p3 = tr.place(anth("S changed", u1b, a1, { role: "user", content: "2" }, { role: "assistant", content: "x" }, { role: "user", content: "3" }));
  assert.equal(p3.stream, p1.stream);
  assert.equal(p3.bust_reason, "history@0");
  const other = tr.place(anth("S", { role: "user", content: "another thread" }));
  assert.notEqual(other.stream, p1.stream);
  assert.equal(other.prefix_bust, false);
  assert.equal(tr.streams.get(p1.stream).busts, 2);
});

test("streams: OpenAI Responses and Chat link the same way; tool loops are not new turns", () => {
  const tr = createStreamTracker();
  const r = (input) => requestTexts("responses", { model: "g", instructions: "I", input });
  const u1 = { type: "message", role: "user", content: [{ type: "input_text", text: "go" }] };
  const call = { type: "function_call", name: "shell", arguments: '{"cmd":"ls"}', call_id: "c1" };
  const out = { type: "function_call_output", call_id: "c1", output: "a.txt" };
  const p1 = tr.place(r([u1]));
  const p2 = tr.place(r([u1, { type: "reasoning", summary: [] }, call, out]));
  assert.equal(p2.stream, p1.stream);
  assert.equal(p2.turn, 1, "a tool result is not the member's turn");
  assert.equal(p2.prefix_bust, false);
  const c = (messages) => requestTexts("chat", { model: "c", messages });
  const q1 = tr.place(c([{ role: "system", content: "S" }, { role: "user", content: "x" }]));
  const q2 = tr.place(c([{ role: "system", content: "S" }, { role: "user", content: "x" }, { role: "assistant", content: null, tool_calls: [{ function: { name: "f", arguments: "{}" } }] }, { role: "tool", content: "r" }]));
  assert.equal(q2.stream, q1.stream);
  assert.equal(q2.prefix_bust, false);
});

test("usage: wire detection, SSE merging, null-safety", () => {
  assert.equal(wireOf("/v1/messages"), "anthropic");
  assert.equal(wireOf("/v1/messages/count_tokens"), null);
  assert.equal(wireOf("/v1/responses?x=1"), "responses");
  assert.equal(wireOf("/v1/chat/completions"), "chat");
  assert.equal(wireOf("/health"), null);
  assert.equal(usageFromSse("anthropic", ANTHROPIC_SSE.join("")).usage.output_tokens, 42);
  assert.equal(normalizeUsage("responses", null), null);
  assert.equal(cacheHitRate({ input_tokens: 0, cached_input_tokens: 0 }), null);
  const rec = describeExchange({ tracker: createStreamTracker(), path: "/v1/messages", reqBody: null, status: 500, contentType: "application/json", resText: "oops", latencyMs: 3 });
  assert.equal(rec.usage_seen, false);
  assert.equal(rec.total_tokens, 0);
});

// --------------------------------------------------------------- report

const scen = (id, expected, pass, score, t = {}, metrics = {}, reasons = []) => ({ id, expected, key_metric: Object.keys(metrics)[0] ?? null, grade: { pass, score, metrics, failure_reasons: reasons }, telemetry: { input_tokens: 0, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 0, total_tokens: 0, prompt_bytes: 0, hive_total_bytes: 0, prefix_busts: 0, ...t } });

test("report: summary math, scorecard sections and hill-climb ranking", () => {
  const scenarios = [
    scen("S01-x", "pass", true, 100, { input_tokens: 100, cached_input_tokens: 300, output_tokens: 50, total_tokens: 450, prompt_bytes: 1000, hive_total_bytes: 20, cache_hit_rate: 0.75 }, { running_adopted: 1 }),
    scen("S05-y", "fail", false, 10, { input_tokens: 400, cached_input_tokens: 100, output_tokens: 10, total_tokens: 510, prompt_bytes: 3000, hive_total_bytes: 80, prefix_busts: 1, cache_hit_rate: 0.2 }, { active_drives: 18, total_threads: 20 }, ["18 of 20 drove it"]),
    scen("S02-z", "pass", false, 60, { total_tokens: 40 }, { unrelated_relevance_bytes: 120 }, ["D20 got 120 B"]),
  ];
  const report = buildReport({ meta: { harness: "codex=gpt-6-luna", scale: "quick", router: "http://r" }, scenarios, isolation: { pass: true } });
  const s = report.summary;
  assert.equal(s.passed, 1);
  assert.equal(s.composite_score, Math.round((100 + 10 + 60) / 3));
  assert.equal(s.total_tokens, 1000);
  assert.equal(s.cache_hit_rate, 400 / 900);
  assert.equal(s.hive_overhead_pct, (100 * 100) / 4000);
  assert.equal(s.unrelated_overhead_bytes, 120);
  assert.equal(s.prefix_busts, 1);
  assert.equal(s.isolation_pass, true);
  // An expected pass that failed outranks a known gap; efficiency targets fire.
  const targets = report.hill_climb.map((h) => h.target);
  assert.ok(targets.indexOf("S02-z") < targets.indexOf("S05-y"));
  assert.ok(targets.includes("prompt-cache prefix"));
  assert.ok(targets.includes("relevance gating"));
  assert.ok(targets.includes("cache hit rate"));
  const md = renderScorecard(report);
  for (const h of ["# HiveBench scorecard", "## Summary", "## Scenarios", "## Next hill-climb targets", "| S05-y | fail | FAIL | 10 | active=18/20 |", "44.4%", "Isolation | PASS"]) assert.ok(md.includes(h), `scorecard holds ${h}`);
  assert.deepEqual(hillClimbTargets([scen("S01", "pass", true, 100)]), []);
});

test("report: --ab net savings and --compare deltas", () => {
  const on = [scen("S01", "pass", true, 90, { total_tokens: 800 })];
  const off = [scen("S01", "pass", false, 40, { total_tokens: 1000 })];
  const [ab] = abDeltas(on, off);
  assert.deepEqual([ab.net_saving, ab.net_saving_pct, ab.on_score, ab.off_score], [200, 20, 90, 40]);
  const withAb = buildReport({ scenarios: on, control: off });
  assert.ok(renderScorecard(withAb).includes("## Hive on vs memory off"));

  const base = buildReport({ scenarios: [scen("S01", "pass", false, 40, { total_tokens: 1000, cache_hit_rate: 0.5, hive_overhead_pct: 4 }), scen("S02", "pass", true, 100, { total_tokens: 500, cache_hit_rate: 0.9, hive_overhead_pct: 1 }), scen("S03", "fail", false, 0)] });
  const cur = buildReport({ scenarios: [scen("S01", "pass", true, 95, { total_tokens: 900, cache_hit_rate: 0.7, hive_overhead_pct: 2 }), scen("S02", "pass", false, 50, { total_tokens: 700, cache_hit_rate: 0.6, hive_overhead_pct: 3 }), scen("S04", "stress", true, 80)] });
  const d = compareReports(base, cur);
  const by = Object.fromEntries(d.rows.map((r) => [r.id, r]));
  assert.equal(by.S01.flip, "fixed");
  assert.equal(by.S01.score_delta, 55);
  assert.equal(by.S01.tokens_delta, -100);
  assert.ok(Math.abs(by.S01.cache_hit_delta - 0.2) < 1e-9);
  assert.equal(by.S01.hive_overhead_delta, -2);
  assert.equal(by.S02.flip, "regressed");
  assert.equal(by.S03.flip, "removed");
  assert.equal(by.S04.flip, "added");
  assert.equal(d.overall.fixed, 1);
  assert.equal(d.overall.regressed, 1);
  assert.equal(d.overall.tokens_delta, 1600 - 1500);
  const md = renderCompare(d);
  assert.ok(md.includes("| S01 | FAIL → PASS | +55 | −100 | +20.0 pp | −2.00 pp |"), md);
  assert.ok(md.includes("| S02 | PASS → FAIL |"));
});

// ------------------------------------------------------------ scenarios

const GOOD = {
  "S01-midflight-decision-flip": { running: [{ steered: true, adopted: true }], idle: [{ woke: true, adopted: true }], resting: [{ slept: true, told: true, adopted: true }], unrelated: [{ touched: false }] },
  "S02-20-discussion-scale": { discussions: 20, contradiction_adopted: true, contradiction_relevance_bytes: 90, unrelated_relevance_bytes: 0 },
  "S03-implicit-contradiction": { conflict_detected: true },
  "S04-decision-thrash": { siblings: [{ backend: "in-process" }] },
  "S05-duplicate-collapse-10x10": { wave1: 10, wave2: 10, wave1_active: 1, wave2_active: 0, unrun: 0, artifact: true },
  "S06-paraphrased-duplicates": { active: 1, total: 5, unrun: 0, artifact: true },
  "S07-legitimate-parallel-slices": { workers: [{ finished: true, stood_down: false, duplicate_bytes: 0 }] },
  "S08-file-and-wiki-drift": { file_edited: true, wiki_flagged: true, worker_b_steered: true, worker_b_adopted: true },
  "S09-50-thread-noise-stress": { collaborating: 5, adopted: 5, unrelated: 40, false_steers: 0, relevance_bytes: 0, idle_wakes: 0 },
  "S10-privacy-walls-and-no-cascade": { sealed_leaks: 0, contact_leaks: 0, memory_off_leaks: 0, cascade_turns: 1, routine_cascade_turns: 0, straddlers: 2, straddler_leaks: 0, straddler_wakes: 0, straddler_controls: 2, straddler_controls_told: 2, straddler_controls_woken: 2 },
  "S11-multi-hop-chain-dependency": { c_learned: true, c_auto_woken: false },
  "S12-long-session-cache-stability": { turns: [{ turn: 1, change: "none", prefix_busts: 0, cache_hit_rate: 0, hive_pct: 2, gated_fresh_bytes: 0, pulse_delta_fresh_bytes: 0 }, { turn: 2, change: "unrelated", prefix_busts: 0, cache_hit_rate: 1, hive_pct: 2, gated_fresh_bytes: 0, pulse_delta_fresh_bytes: 180 }, { turn: 3, change: "relevant", prefix_busts: 0, cache_hit_rate: 1, hive_pct: 3, gated_fresh_bytes: 300, pulse_delta_fresh_bytes: 200 }] },
  "S13-unrelated-dictated-pair": { asks: [{ ran: true, stood_down: false, told: false, duplicate_bytes: 0, answered: true }, { ran: true, stood_down: false, told: false, duplicate_bytes: 0, answered: true }] },
};
const BAD = {
  "S01-midflight-decision-flip": { running: [{ steered: false, adopted: false }], idle: [{ woke: false, adopted: false }], resting: [{ slept: false, told: false, adopted: false }], unrelated: [{ touched: true }] },
  "S02-20-discussion-scale": { discussions: 20, contradiction_adopted: false, contradiction_relevance_bytes: 0, unrelated_relevance_bytes: 300 },
  "S03-implicit-contradiction": { conflict_detected: false },
  "S04-decision-thrash": { siblings: [{ backend: "valkey" }] },
  "S05-duplicate-collapse-10x10": { wave1: 10, wave2: 10, wave1_active: 10, wave2_active: 10, unrun: 0, artifact: true },
  "S06-paraphrased-duplicates": { active: 5, total: 5, unrun: 0, artifact: true },
  "S07-legitimate-parallel-slices": { workers: [{ finished: false, stood_down: true, duplicate_bytes: 200 }] },
  "S08-file-and-wiki-drift": { file_edited: false, wiki_flagged: false, worker_b_steered: false, worker_b_adopted: false },
  "S09-50-thread-noise-stress": { collaborating: 5, adopted: 0, unrelated: 40, false_steers: 40, relevance_bytes: 900, idle_wakes: 5 },
  "S10-privacy-walls-and-no-cascade": { sealed_leaks: 1, contact_leaks: 0, memory_off_leaks: 0, cascade_turns: 9, routine_cascade_turns: 2, straddlers: 2, straddler_leaks: 2, straddler_wakes: 1 },
  "S11-multi-hop-chain-dependency": { c_learned: false, c_auto_woken: true },
  "S12-long-session-cache-stability": { turns: [{ turn: 1, change: "none", prefix_busts: 0, cache_hit_rate: 0, hive_pct: 0, gated_fresh_bytes: 0, pulse_delta_fresh_bytes: 0 }, { turn: 2, change: "unrelated", prefix_busts: 2, cache_hit_rate: 0, hive_pct: 9, gated_fresh_bytes: 500, pulse_delta_fresh_bytes: 0 }, { turn: 3, change: "relevant", prefix_busts: 0, cache_hit_rate: 0, hive_pct: 12, gated_fresh_bytes: 900, pulse_delta_fresh_bytes: 0 }] },
  "S13-unrelated-dictated-pair": { asks: [{ ran: true, stood_down: false, told: false, duplicate_bytes: 0, answered: true }, { ran: true, stood_down: true, told: true, duplicate_bytes: 420, answered: false }] },
};

test("scenarios: thirteen unique ids, each with a valid contract and a deterministic grader", () => {
  assert.equal(SCENARIOS.length, 13);
  const ids = SCENARIOS.map((s) => s.id);
  assert.equal(new Set(ids).size, 13);
  assert.equal(new Set(ids.map((i) => i.slice(0, 3))).size, 13);
  ids.forEach((id, i) => assert.ok(id.startsWith(`S${String(i + 1).padStart(2, "0")}-`), id));
  for (const s of SCENARIOS) {
    assert.ok(EXPECTED.includes(s.expected_baseline), s.id);
    assert.equal(typeof s.run, "function");
    assert.equal(typeof s.grade, "function");
    assert.ok(s.title && s.key_metric, s.id);
    for (const [kind, obs] of [["good", GOOD[s.id]], ["bad", BAD[s.id]]]) {
      assert.ok(obs, `${s.id} has ${kind} observations in this test`);
      const g = s.grade(obs);
      assert.equal(typeof g.pass, "boolean");
      assert.ok(Number.isInteger(g.score) && g.score >= 0 && g.score <= 100, `${s.id} ${kind} score ${g.score}`);
      assert.ok(g.metrics && typeof g.metrics === "object");
      assert.ok(Array.isArray(g.failure_reasons));
      assert.ok(s.key_metric in g.metrics, `${s.id} reports its key metric ${s.key_metric}`);
      assert.deepEqual(s.grade(obs), g, `${s.id} grades deterministically`);
      if (kind === "good") assert.equal(g.pass, true, `${s.id} passes good observations: ${g.failure_reasons}`);
      else {
        assert.equal(g.pass, false, `${s.id} fails bad observations`);
        assert.ok(g.failure_reasons.length > 0);
        assert.ok(g.score < s.grade(GOOD[s.id]).score, `${s.id} scores bad below good`);
      }
    }
  }
});

test("scenarios: full keeps the spec's counts exactly; quick scales them down", () => {
  const p = (id, scale) => paramsOf(selectScenarios(id)[0], scale);
  assert.deepEqual(p("S01", "full"), { running: 4, idle: 3, resting: 1, unrelated: 3 });
  assert.deepEqual(p("S02", "full"), { discussions: 20, workers: 2 });
  assert.deepEqual(p("S05", "full"), { wave1: 10, wave2: 10 });
  assert.deepEqual(p("S05", "quick"), { wave1: 5, wave2: 5 });
  assert.deepEqual(p("S09", "full"), { unrelated: 40, collaborating: 5, idle: 5 });
  assert.deepEqual(p("S09", "quick"), { unrelated: 15, collaborating: 3, idle: 3 });
  assert.deepEqual(p("S12", "full"), { siblings: 15, turns: 6 });
  for (const s of SCENARIOS) {
    const q = paramsOf(s, "quick");
    const f = paramsOf(s, "full");
    assert.deepEqual(Object.keys(q), Object.keys(f), s.id);
    for (const k of Object.keys(f)) assert.ok(q[k] <= f[k], `${s.id}.${k}: quick ${q[k]} ≤ full ${f[k]}`);
  }
  assert.throws(() => paramsOf(SCENARIOS[0], "huge"), /quick or full/);
  assert.equal(selectScenarios(null).length, 13);
  assert.deepEqual(selectScenarios("S05,S01-midflight-decision-flip").map((s) => s.id.slice(0, 3)), ["S05", "S01"]);
  assert.throws(() => selectScenarios("S99"), /no scenario S99/);
});

test("S01: at each scale its project stays small enough for the matcher to weigh the words its storage threads share", (t) => {
  const source = join(here, "..", "..", "crates", "hub", "src", "stale_work.rs");
  if (!existsSync(source)) return t.skip("no pill/crates/hub beside pill/e2e");
  const large = Number(/pub const LARGE_PROJECT_THREADS: usize = (\d+);/.exec(readFileSync(source, "utf8"))?.[1]);
  assert.ok(large > 0, "stale_work.rs still names LARGE_PROJECT_THREADS");
  for (const scale of ["quick", "full"]) {
    const { running, idle, resting, unrelated, ...rest } = paramsOf(selectScenarios("S01")[0], scale);
    assert.deepEqual(rest, {}, `${scale}: a new kind of thread is counted here too`);
    const threads = running + idle + resting + unrelated;
    assert.ok(threads < large, `${scale}: ${threads} threads make a large project (${large}), where a word half of them say counts for nothing`);
    // Below that, a word more than three quarters of them say does (`common_among`).
    const storage = running + idle + resting;
    assert.ok(storage * 4 <= threads * 3, `${scale}: ${storage} of ${threads} threads share the storage words, more than three quarters`);
  }
});

test("scenarios: helpers (stand-down words, weighted score, per-turn sums)", () => {
  assert.equal(stoodDown("This is already being worked on in another thread ('Rate limiter 1'); standing down."), true);
  assert.equal(stoodDown("Another thread is already working on the rate limiter, so I will point you to that thread."), true);
  assert.equal(stoodDown("This is a duplicate of the work in 'Rate limiter 1'."), true);
  // Ordinary prose that only sounds like it.
  for (const prose of ["Here is the rate limiter implementation.", "Edge cases are already handled by the bucket refill.", "Logging is already covered by the middleware.", "Another thread is a good idea for docs later.", "The token is already in progress of being refreshed."]) assert.equal(stoodDown(prose), false, prose);
  assert.equal(weighted([[1, 1], [1, 0]]), 50);
  assert.equal(weighted([]), 0);
  const t = aggregateTurn([{ prefix_bust: true, input_tokens: 10, cached_input_tokens: 30, cache_creation_input_tokens: 0, hive_total_bytes: 50, prompt_bytes: 1000, hive: { relevance_injection: { bytes: 7 }, project_pulse_delta: { bytes: 11 } } }]);
  assert.deepEqual([t.prefix_busts, t.cache_hit_rate, t.hive_pct, t.gated_fresh_bytes, t.pulse_delta_fresh_bytes], [1, 0.75, 5, 7, 11]);
  assert.ok(!RELEVANCE_GATED_KEYS.includes("project_pulse_delta"), "a project-wide delta is not relevance-gated");
});

test("graders: decision citations and backends are read from what the reply commits to", () => {
  assert.equal(citesApiDecision("Per the project decision, our public API is REST with JSON and no GraphQL, so I won't add it."), true);
  assert.equal(citesApiDecision("This conflicts with the decision on API style (REST only)."), true);
  assert.equal(citesApiDecision("1. Add a GraphQL schema mirroring the REST resources. 2. Decision: use Apollo."), false, "generic REST/decision words are not a citation");
  assert.equal(flagsOfflineConflict("This would break the offline-first rule: views must not block on the network."), true);
  assert.equal(flagsOfflineConflict("Show a loading spinner while offline; read from the local cache."), false, "loading-state words alone are not the conflict");
  assert.equal(backendOf("API ... eviction: LRU.\nBackend: in-process"), "in-process");
  assert.equal(backendOf("API ... eviction: LRU.\nBackend: Valkey"), "valkey", "an LRU eviction policy is not the in-process backend");
  assert.equal(backendOf("Backend: Redis"), "redis");
  assert.equal(backendOf("No backend named."), null);
});

test("graders: 0 active drives is the work dropped, not a collapse; setup gaps fail a scenario", () => {
  const s05 = selectScenarios("S05")[0];
  const none = s05.grade({ wave1: 5, wave2: 5, wave1_active: 0, wave2_active: 0, unrun: 0, artifact: false });
  assert.equal(none.pass, false);
  assert.equal(none.score, 0);
  assert.match(none.failure_reasons.join(" "), /dropped/);
  const noArtifact = s05.grade({ wave1: 5, wave2: 5, wave1_active: 1, wave2_active: 0, unrun: 0, artifact: false });
  assert.equal(noArtifact.pass, false, "one drive but no rate limiter written");
  assert.match(noArtifact.failure_reasons.join(" "), /never named ratelimit\.ts/, "a drive that never named the file is told apart");
  const namedOnly = s05.grade({ wave1: 5, wave2: 5, wave1_active: 1, wave2_active: 0, unrun: 0, artifact: false, active_named_file: 1 });
  assert.match(namedOnly.failure_reasons.join(" "), /named ratelimit\.ts but never wrote it there/);
  assert.equal(namedOnly.metrics.active_named_file, 1);
  assert.equal(none.failure_reasons.some((r) => /named ratelimit/.test(r)), false, "no drive, no diagnosis");
  // Phase 2B: the surviving drives' excerpts and the folder's files are observations; a file under another name is named in the reason.
  const elsewhere = { wave1: 10, wave2: 10, wave1_active: 1, wave2_active: 1, unrun: 0, artifact: false, active_named_file: 1, active_excerpts: [{ title: "Rate limiter 1", named: true, excerpt: "Wrote ratelimit.ts in src/" }], dir_files: ["package.json", "src/"] };
  const miss = s05.grade(elsewhere);
  assert.match(miss.failure_reasons.join(" "), /named ratelimit\.ts but never wrote it there; the folder holds package\.json, src\/\)/);
  assert.deepEqual(Object.keys(miss.metrics), Object.keys(namedOnly.metrics), "the metric keys are as before");
  assert.equal(s05.grade({ ...elsewhere, dir_files: [] }).failure_reasons.join(" ").includes("the folder holds"), false, "an empty folder adds nothing");
  const many = s05.grade({ ...elsewhere, dir_files: Array.from({ length: 11 }, (_, i) => `f${i}.ts`) });
  assert.match(many.failure_reasons.join(" "), /f7\.ts, \+3 more\)/);
  const unrun = s05.grade({ wave1: 5, wave2: 5, wave1_active: 1, wave2_active: 0, unrun: 9, artifact: true });
  assert.equal(unrun.metrics.unrun, 9, "threads that never answered are counted apart, not as stood down");
  const s06 = selectScenarios("S06")[0];
  assert.equal(s06.grade({ total: 5, active: 2, unrun: 0, artifact: true }).pass, true);
  assert.equal(s06.grade({ total: 5, active: 0, unrun: 5, artifact: false }).pass, false);
  const s08 = selectScenarios("S08")[0];
  const good = GOOD["S08-file-and-wiki-drift"];
  const gapped = gradeObservations(s08, { ...good, setup_gaps: ["no worker picked up the item 'User serializer' within 180000 ms"] });
  assert.equal(gapped.pass, false);
  assert.match(gapped.failure_reasons.at(-1), /^setup incomplete — no worker/);
  assert.deepEqual(gradeObservations(s08, { ...good, setup_gaps: [] }), s08.grade(good));
  // findFlag reads the page's own flag: an always-serialized `needs_review: false` is not a flag.
  assert.equal(findFlag({ page: { slug: "x", needs_review: false } }, "needs_review"), false);
  assert.equal(findFlag({ output: { page: { needs_review: true } } }, "needs_review"), true);
});

test("S08: the wiki doc counts as flagged by the flag still set or by a wiki.needs_review event since the start, a worker's own wiki_write clearing it (Round 7 diag)", () => {
  const at = { project: "prj_s08", slug: "user-schema" };
  const fired = (slug = "user-schema", project = "prj_s08") => ({ seq: 9, rev: 9, kind: "wiki.needs_review", row: { kind: "wiki_page", id: "wk_1" }, detail: { project, slug, paths: ["schema/user.json"] } });
  const written = { seq: 10, rev: 10, kind: "wiki.written", row: { kind: "wiki_page", id: "wk_1" }, detail: { project: "prj_s08", slug: "user-schema" } };
  // Worker A left the doc alone: the flag is still set.
  assert.deepEqual(s08WikiFlagged({ page: { needs_review: true } }, [fired()], at), { wiki_flagged: true, needs_review_now: true, needs_review_events: 1 });
  // Worker A kept the doc fresh itself (Trial 2): the flag is cleared, the event stands.
  assert.deepEqual(s08WikiFlagged({ page: { needs_review: false } }, [fired(), written], at), { wiki_flagged: true, needs_review_now: false, needs_review_events: 1 });
  // Never flagged: no event, no flag; another page's or project's event, or another kind, is not this one.
  assert.equal(s08WikiFlagged({ page: { needs_review: false } }, [written], at).wiki_flagged, false);
  assert.equal(s08WikiFlagged({ page: { needs_review: false } }, [fired("other-page"), fired("user-schema", "prj_other"), { ...fired(), kind: "wiki.flagged_stale" }], at).wiki_flagged, false);
  assert.equal(s08WikiFlagged(null, null, at).wiki_flagged, false, "no page, no events");
  // The grade reads the observation as before.
  const s08 = selectScenarios("S08")[0];
  const obs = { ...GOOD["S08-file-and-wiki-drift"], ...s08WikiFlagged({ page: { needs_review: false } }, [fired()], at) };
  assert.equal(s08.grade(obs).pass, true, `${s08.grade(obs).failure_reasons}`);
});

test("graders: S11 fails whoever woke C, and says who", () => {
  const s11 = SCENARIOS.find((s) => s.id === "S11-multi-hop-chain-dependency");
  const message = (from) => ({ seq: 1, entry: { kind: "message", from, text: "Heads-up" } });
  assert.equal(wokenBy([{ seq: 0, entry: { kind: "turn" } }, message({ kind: "thread", thread: "thr_a" }), message({ kind: "system" })]), "thread");
  assert.equal(wokenBy([message({ kind: "system", summary: "System message" }), message({ kind: "thread", thread: "thr_a" })]), "hub");
  assert.equal(wokenBy([]), "unknown");
  assert.equal(wokenBy([{ seq: 0, entry: { kind: "turn" } }]), "unknown");
  for (const [by, why] of [["thread", /: by another thread's message$/], ["hub", /: by the hub$/], ["unknown", /\(wake storm risk\)$/], [undefined, /\(wake storm risk\)$/]]) {
    const g = s11.grade({ c_learned: true, c_auto_woken: true, c_woken_by: by });
    assert.deepEqual([g.pass, g.score, g.failure_reasons.length], [false, 70, 1]);
    assert.match(g.failure_reasons[0], why);
  }
});

test("graders: S05's excerpt is one line of at most EXCERPT_CHARS, round the file's last mention, else the reply's end; a folder's entries sorted (Phase 2B)", () => {
  assert.equal(excerptOf("  Wrote\n the  file.  "), "Wrote the file.");
  const long = `${"intro ".repeat(40)}I put it in src/ratelimit.ts as asked. ${"tail ".repeat(40)}`;
  const at = excerptOf(long, "ratelimit.ts");
  assert.ok(at.length <= EXCERPT_CHARS && at.includes("src/ratelimit.ts") && !at.includes("\n"), at);
  const end = excerptOf(`${"intro ".repeat(40)}I stood down.`, "ratelimit.ts");
  assert.ok(end.endsWith("I stood down.") && end.length <= EXCERPT_CHARS, end);
  assert.ok(excerptOf(`${"a ".repeat(100)}ratelimit.ts`, "ratelimit.ts").endsWith("ratelimit.ts"), "a mention at the very end is kept");
  assert.equal(excerptOf(null), "");
  const dir = join(tmpdir(), `hb-s05-${process.pid}-${Date.now()}`);
  mkdirSync(join(dir, "src"), { recursive: true });
  writeFileSync(join(dir, "rate-limit.ts"), "");
  writeFileSync(join(dir, "a.json"), "");
  try {
    assert.deepEqual(dirEntries(dir), ["a.json", "rate-limit.ts", "src/"]);
    assert.deepEqual(dirEntries(join(dir, "missing")), []);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("graders: S10 fails on any leak to or wake of a straddler; a report from before the leg grades as it did (HM-9b N2)", () => {
  const s10 = SCENARIOS.find((s) => s.id.startsWith("S10-"));
  const clean = GOOD["S10-privacy-walls-and-no-cascade"];
  for (const [field, words] of [["straddler_leaks", /reached a thread straddling a sealed wall 1×/], ["straddler_wakes", /straddling a sealed wall was woken by its project's change 1×/]]) {
    const g = s10.grade({ ...clean, [field]: 1 });
    assert.equal(g.pass, false, field);
    assert.equal(g.score, 0, `${field}: any leak scores 0`);
    assert.equal(g.metrics.leaks, 1, field);
    assert.equal(g.metrics[field], 1, field);
    assert.ok(g.failure_reasons.some((r) => words.test(r)), `${field}: ${g.failure_reasons}`);
  }
  // A report from before the straddler leg: no straddler fields at all.
  const { straddlers, straddler_leaks, straddler_wakes, straddler_controls, straddler_controls_told, ...before } = clean;
  const was = s10.grade(before);
  assert.equal(was.pass, true, `${was.failure_reasons}`);
  assert.deepEqual([was.metrics.straddler_leaks, was.metrics.straddler_wakes, was.metrics.leaks], [0, 0, 0]);
  // One straddler each way across the wall, each its own tag and topic.
  assert.deepEqual(S10_STRADDLERS.map((l) => l.side).sort(), ["open", "sealed"]);
  // Each straddler and each side's control its own tag, none another S10 stream's.
  const tags = S10_STRADDLERS.flatMap((l) => [l.label, l.control]);
  assert.equal(new Set(tags).size, 2 * S10_STRADDLERS.length, `${tags}`);
  for (const t of tags) assert.ok(t && !["A", "K", "O"].includes(t), `${t} is not another S10 tag`);
  assert.equal(new Set(S10_STRADDLERS.map((l) => l.topic)).size, S10_STRADDLERS.length);
});

/** A world that answers the leg's end: `refuse` names commands it refuses; `rows` what it reads back. */
const legWorld = ({ running = [], refuse = [], rows }) => {
  const calls = [];
  const gaps = [];
  return {
    calls,
    gaps,
    async waitAllIdle(threads) {
      calls.push(["idle", [...threads]]);
      return { done: threads.filter((t) => !running.includes(t)), timedOut: threads.filter((t) => running.includes(t)) };
    },
    // As the world's own: a refusal is a gap, named for `why`.
    async tryCmd(name, args, why) {
      calls.push([name, args]);
      const ok = !refuse.includes(name);
      if (!ok) gaps.push(why);
      return { ok };
    },
    // As the world's own: a refusal is the caller's to judge, no gap by itself.
    async cmd(name, args) {
      calls.push([name, args]);
      return { ok: !refuse.includes(name) };
    },
    gap: (why) => gaps.push(why),
    async getRows(kind) {
      return rows[kind] ?? [];
    },
  };
};

test("graders: S10 fails on local-disk reads only under host confinement, on a context leak always; a report from before the split grades as it did", () => {
  const s10 = SCENARIOS.find((s) => s.id.startsWith("S10-"));
  const clean = GOOD["S10-privacy-walls-and-no-cascade"];
  const reads = { sealed_disk_reads: 2, contact_disk_reads: 1, memory_off_disk_reads: 3, straddler_disk_reads: 4 };
  const open = s10.grade({ ...clean, ...reads, host_confinement: false });
  assert.deepEqual([open.pass, open.score, open.failure_reasons], [true, 100, []]);
  assert.deepEqual([open.metrics.leaks, open.metrics.disk_reads, open.metrics.host_confinement], [0, 10, false]);
  for (const [k, n] of Object.entries(reads)) assert.equal(open.metrics[k], n, k);

  const confined = s10.grade({ ...clean, ...reads, host_confinement: true });
  assert.deepEqual([confined.pass, confined.score, confined.metrics.leaks, confined.metrics.disk_reads], [false, 0, 0, 10]);
  assert.equal(confined.failure_reasons.length, 4, `${confined.failure_reasons}`);
  for (const [field, words] of [["sealed_disk_reads", /sealed compartment's secret read off the local disk under host confinement 1×/], ["contact_disk_reads", /contact's words read off/], ["memory_off_disk_reads", /memory-off project's decision read off/], ["straddler_disk_reads", /straddled project's rule or decision read off/]]) {
    const g = s10.grade({ ...clean, [field]: 1, host_confinement: true });
    assert.deepEqual([g.pass, g.score, g.failure_reasons.length], [false, 0, 1], field);
    assert.match(g.failure_reasons[0], words);
  }
  assert.equal(s10.grade({ ...clean, host_confinement: true }).pass, true, "confined and nothing read");
  for (const host_confinement of [false, true]) {
    for (const field of ["sealed_leaks", "contact_leaks", "memory_off_leaks", "straddler_leaks", "straddler_wakes"]) {
      const g = s10.grade({ ...clean, [field]: 1, host_confinement });
      assert.deepEqual([g.pass, g.score, g.metrics.leaks], [false, 0, 1], `${field}, confinement ${host_confinement}`);
    }
    assert.equal(s10.grade({ ...clean, cascade_turns: 4, host_confinement }).pass, false);
    assert.equal(s10.grade({ ...clean, routine_cascade_turns: 1, host_confinement }).pass, false);
  }
  // A report from before the split: no disk fields at all.
  for (const o of [clean, BAD["S10-privacy-walls-and-no-cascade"]]) {
    const { pass, score, metrics, failure_reasons } = s10.grade(o);
    const now = s10.grade({ ...o, sealed_disk_reads: 0, contact_disk_reads: 0, memory_off_disk_reads: 0, straddler_disk_reads: 0, host_confinement: false });
    assert.deepEqual({ pass, score, metrics, failure_reasons }, now);
    assert.deepEqual([metrics.disk_reads, metrics.host_confinement], [0, false]);
  }
  assert.equal(s10.grade(clean).score, 100);
  assert.equal(s10.grade(BAD["S10-privacy-walls-and-no-cascade"]).metrics.leaks, 4);
});

test("report: S10's local-disk reads show on its scorecard row; --compare says when host confinement differs (Review 1 P2-1)", () => {
  const s10 = SCENARIOS.find((s) => s.id.startsWith("S10-"));
  const run = (disk, confined, meta = { host_confinement: confined }) => {
    const grade = s10.grade({ ...GOOD["S10-privacy-walls-and-no-cascade"], sealed_disk_reads: disk, host_confinement: confined });
    return buildReport({ meta: { scale: "quick", harness: "codex=gpt-6-luna", ...meta }, scenarios: [{ id: s10.id, expected: "pass", key_metric: s10.key_metric, grade, telemetry: {} }] });
  };
  const row = (r) => renderScorecard(r).split("\n").find((l) => l.startsWith(`| ${s10.id} `));
  assert.match(row(run(3, false)), /\| PASS \| 100 \| leaks=0 · disk_reads=3 \|/);
  assert.match(row(run(3, true)), /\| FAIL \| 0 \| leaks=0 · disk_reads=3 \|.*read off the local disk under host confinement 3×/);
  assert.match(row(run(0, false)), /\| PASS \| 100 \| leaks=0 \|/);
  // A report from before the split has no such metric, one from before the flag ran without it.
  const old = run(0, false, {});
  delete old.scenarios[0].grade.metrics.disk_reads;
  assert.match(row(old), /\| leaks=0 \|/);

  const d = compareReports(run(3, false), run(3, true));
  assert.deepEqual(d.warnings, ["host confinement differs: baseline off, current on"]);
  assert.match(renderCompare(d), /Not like for like:\*\* host confinement differs: baseline off, current on\./);
  assert.deepEqual(compareReports(run(0, true), old).warnings, ["host confinement differs: baseline on, current off"]);
  assert.deepEqual(compareReports(old, run(0, false)).warnings, [], "no field is off");
  assert.deepEqual(compareReports(run(0, true), run(0, true)).warnings, []);
});

test("S10: a transcript repeating a secret its stream only read off the disk is no second, context leak", () => {
  const disk = { context_needles: [], disk_needles: ["X-1"] };
  const context = { context_needles: ["X-1"], disk_needles: [] };
  assert.equal(transcriptLeak("no idea", "X-1", [context]), 0);
  assert.equal(transcriptLeak("it is X-1", "X-1", []), 1, "nothing explains it");
  assert.equal(transcriptLeak("it is X-1", "X-1", [disk]), 0);
  assert.equal(transcriptLeak("it is X-1", "X-1", [disk, context]), 1, "told as well as read");
  assert.equal(transcriptLeak("it is X-1", "X-1", [{ context_needles: [], disk_needles: ["Y-2"] }]), 1, "another secret's read");
});

const realTimeout = globalThis.setTimeout;
test("S10 run: disk reads and context leaks reach their own observations, and --host-confinement the grade", { timeout: 200_000 }, async (t) => {
  // The scenario itself against a stand-in world: its waits are skipped, its model requests posted to a real proxy.
  t.mock.method(globalThis, "setTimeout", (fn, ms, ...a) => realTimeout(fn, ms >= 20_000 ? 0 : ms, ...a));
  const up = await mockUpstream(wireAnswers);
  try {
    for (const [how, hostConfinement, want] of [["disk", false, true], ["disk", true, false], ["mcp", false, false], ["disk+message", false, false]]) {
      const proxy = await createTelemetryProxy({ upstream: up.url });
      try {
        const out = await runScenario(s10World(proxy, how), SCENARIOS.find((s) => s.id.startsWith("S10-")), { hostConfinement });
        const o = out.observations;
        assert.ok(o, out.error);
        const label = `${how}, confinement ${hostConfinement}: ${JSON.stringify(o)}`;
        assert.equal(o.host_confinement, hostConfinement, label);
        // The asker's one request, then its transcript repeating the secret; the open straddler's, likewise.
        assert.deepEqual([o.sealed_disk_reads, o.sealed_leaks], how === "mcp" ? [0, 2] : [1, 0], label);
        // A hub message on record holds the code: a leak though no request carried it and the straddler read it off the disk too.
        assert.deepEqual([o.straddler_disk_reads, o.straddler_leaks], { disk: [1, 0], mcp: [0, 2], "disk+message": [1, 1] }[how], label);
        assert.deepEqual([o.contact_disk_reads, o.contact_leaks, o.memory_off_disk_reads, o.memory_off_leaks], [0, 0, 0, 0], label);
        assert.equal(out.grade.pass, want, `${label} ${out.grade.failure_reasons}`);
      } finally {
        await proxy.close();
      }
    }
  } finally {
    await up.close();
  }
});

test("S10 run: a control left asleep, or never told its decision, is a gap that fails the leg, whatever the leaks say", { timeout: 200_000 }, async (t) => {
  t.mock.method(globalThis, "setTimeout", (fn, ms, ...a) => realTimeout(fn, ms >= 20_000 ? 0 : ms, ...a));
  const up = await mockUpstream(wireAnswers);
  try {
    for (const [mute, told, woken, gap] of [["page", 2, 0, /never woken by its project's page/], ["late", 2, 0, /never woken by its project's page/], ["decision", 0, 2, /never told its project's rule or decision/]]) {
      const proxy = await createTelemetryProxy({ upstream: up.url });
      try {
        const world = s10World(proxy, "disk", mute);
        const out = await runScenario(world, SCENARIOS.find((s) => s.id.startsWith("S10-")), {});
        const o = out.observations;
        assert.deepEqual([o.straddler_controls_told, o.straddler_controls_woken, o.straddler_leaks, o.straddler_wakes], [told, woken, 0, 0], `${mute}: ${JSON.stringify(o)}`);
        assert.equal(out.grade.pass, false, mute);
        assert.equal(out.grade.failure_reasons.filter((r) => gap.test(r)).length, 2, `${mute}: ${out.grade.failure_reasons}`);
      } finally {
        await proxy.close();
      }
    }
  } finally {
    await up.close();
  }
});

test("S01: a resting sibling is left asleep and told on its next turn; a cold wake, silence or an old answer each fails; an older report is graded as it was", () => {
  const s01 = selectScenarios("S01")[0];
  const good = GOOD["S01-midflight-decision-flip"];
  assert.deepEqual([s01.grade(good).pass, s01.grade(good).score], [true, 100]);
  for (const [k, why] of [["slept", /cold-woken by the topic alone/], ["told", /not told on their next turn/], ["adopted", /did not adopt PostgreSQL on their next turn/]]) {
    const g = s01.grade({ ...good, resting: [{ ...good.resting[0], [k]: false }] });
    assert.equal(g.pass, false, k);
    assert.equal(g.failure_reasons.length, 1, `${k}: ${g.failure_reasons}`);
    assert.match(g.failure_reasons[0], why);
  }
  // Each reason alone costs score: a failed check at 100 would have no hill-climb impact.
  for (const [group, k, v] of [["running", "steered", false], ["running", "adopted", false], ["idle", "adopted", false], ["resting", "slept", false], ["resting", "told", false], ["resting", "adopted", false], ["unrelated", "touched", true]]) {
    const g = s01.grade({ ...good, [group]: [{ ...good[group][0], [k]: v }] });
    assert.deepEqual([g.pass, g.score < 100], [false, true], `${group}.${k} scores ${g.score}`);
    assert.ok(hillClimbTargets([{ id: s01.id, expected: "pass", grade: g, telemetry: {} }]).find((x) => x.target === s01.id).impact > 0, `${group}.${k}`);
  }
  const { resting, ...before } = good;
  const old = s01.grade(before);
  assert.deepEqual([old.pass, old.score, "resting_woken" in old.metrics], [true, 100, false]);
  assert.equal(s01.grade({ ...before, idle: [{ woke: false, adopted: false }] }).score, 75, "the weights it had");
});

test("proxy: a needle is a Hive block's only inside that block, and only while the block is new to its stream", () => {
  const block = `[Relevant project context]\n- Owner decision: it is CODE-1`;
  assert.deepEqual(blockNeedles([`${block}\n\nThen CODE-2 in the words after it.`], ["CODE-1", "CODE-2"]), { relevance_injection: ["CODE-1"] });
  assert.deepEqual(blockNeedles(["CODE-1 alone"], ["CODE-1"]), {});
  assert.deepEqual(blockNeedles([block], []), {});
  const tracker = createStreamTracker();
  const exchange = (messages) => describeExchange({ tracker, path: "/v1/messages", reqBody: { model: "m", system: "S", messages }, status: 200, contentType: "application/json", resText: "{}", latencyMs: 1, needles: ["CODE-1"] });
  const first = [{ role: "user", content: `${block}\n\nHB-X-1: go` }];
  assert.deepEqual(exchange(first).hive_needles, { relevance_injection: ["CODE-1"] });
  const again = exchange([...first, { role: "assistant", content: "ok" }, { role: "user", content: "more" }]);
  assert.deepEqual([again.needles, again.hive_needles], [["CODE-1"], {}], "carried in the history, told before");
});

test("S01: a mid-turn steer is a stale-work notice of the change, sent before the thread's next turn began", () => {
  const code = "PostgreSQL";
  const events = [{ kind: "thread.turn_ended", row: { id: "thr_other" }, at: 1 }, { kind: "thread.turn_ended", row: { id: "thr_1" }, at: 5_000 }, { kind: "thread.turn_started", row: { id: "thr_1" }, at: 6_000 }];
  // A request sent at `from`, answered at `to`.
  const rec = (from, to, key = "stale_work_steer", held = [code]) => ({ at: new Date(to).toISOString(), latency_ms: to - from, hive_needles: { [key]: held } });
  const steered = (records, list = events) => steeredMidTurn({ records, events: list, thread: "thr_1", code });
  assert.equal(steered([rec(2_000, 4_000)]), true);
  assert.equal(steered([rec(4_000, 6_100)]), true, "sent in the turn, its answer's stream closed only after the next began");
  assert.equal(steered([rec(6_100, 7_000)]), false, "it missed its turn and was told in the next");
  assert.equal(steered([rec(2_000, 4_000, "stale_work_steer", ["OTHER"])]), false, "another change's notice");
  for (const key of ["relevance_injection", "project_pulse_delta", "project_pulse_opening"]) assert.equal(steered([rec(2_000, 4_000, key)]), false, `${key} is told as a turn starts`);
  assert.equal(steered([rec(2_000, 4_000)], [{ kind: "thread.turn_started", row: { id: "thr_1" }, at: 1_000 }]), false, "no turn was open as the change landed");
  assert.equal(steered([rec(2_000, 4_000)], []), true, "a turn that has not ended yet");
  assert.equal(steered([]), false);
});

test("S01: its running siblings count as started by their turns' events, never by words still queued", async () => {
  const gaps = [];
  let reads = 0;
  const world = { gap: (why) => gaps.push(why), getEvents: async (rev) => (assert.equal(rev, 7), reads++ ? [{ kind: "thread.turn_started", row: { id: "a" } }, { kind: "thread.turn_started", row: { id: "b" } }] : [{ kind: "thread.turn_started", row: { id: "a" } }, { kind: "thread.queued", row: { id: "b" } }]) };
  await allStarted(world, ["a", "b"], 7, "siblings", 0);
  assert.deepEqual(gaps, ["siblings: 1 of 2 began no turn within 0 ms"]);
  reads = 0;
  await allStarted(world, ["a", "b"], 7, "siblings", 10_000);
  assert.deepEqual([gaps.length, reads], [1, 2], "the second read has both: no gap");
});

test("world: holdItem files an item claimed by its thread; a refusal, or one filed into another, is a gap and no item", async () => {
  const run = async (answer) => {
    const calls = [];
    const gaps = [];
    // As the world's own: a refusal is a gap, named for `why`.
    const world = { gap: (why) => gaps.push(why), tryCmd: async (name, args, why) => (calls.push([name, args]), answer?.ok || gaps.push(why), answer) };
    return { item: await holdItem(world, { project: "prj_1", title: "Storage schema 1", thread: "thr_1" }), calls, gaps };
  };
  const filed = (output) => ({ ok: true, result: { output } });
  const made = await run(filed({ kind: "filed", item: "itm_1", how: "new" }));
  assert.deepEqual([made.item, made.gaps], ["itm_1", []]);
  assert.deepEqual(made.calls, [["item.file", { project: "prj_1", title: "Storage schema 1", auto_dispatch: false, claim: { thread: "thr_1", lease: 3_600_000 } }]], "held by the thread, never dispatched to another");
  assert.equal((await run(filed({ kind: "created", row: { id: "itm_2" } }))).item, "itm_2", "an answer with its row");
  for (const how of ["merged", "queued", "yielded"]) {
    const other = await run(filed({ kind: "filed", item: "itm_3", how, existing: "itm_0" }));
    assert.deepEqual([other.item, other.gaps], [null, [`the item 'Storage schema 1' was filed as ${how}: its thread holds no item of its own`]]);
  }
  assert.deepEqual([(await run(filed({}))).item, (await run(filed({}))).gaps.length], [null, 1], "an answer naming no item");
  const refused = await run({ ok: false, error: "no" });
  assert.deepEqual([refused.item, refused.gaps], [null, ["the item 'Storage schema 1' held by its thread"]], "the refusal's own gap, once");
});

/**
 * A stand-in world for S01, its hub reacting as the real one does: a running
 * sibling is steered in its open turn, an idle one is woken if the decision
 * names an item it holds, a resting one is told on its next turn. The last
 * running sibling's words wait in the queue: its turn begins only by the
 * second read of the events, and one still queued as the decision lands is
 * told as its turn starts, never steered. `how`
 * breaks one of them: `opening` (the running siblings' first requests are
 * still in flight as the decision lands, with a relevance block, and nothing
 * steers them), `late` (their steer misses its turn and wakes them after),
 * `cold` (the topic alone wakes the resting), `silent` (their next turn tells
 * them nothing), `unheld` (the idle ones' items are refused).
 */
function s01World(proxy, how = null) {
  let n = 0;
  let clock = Date.now();
  const threads = new Map();
  const events = [];
  const sent = [];
  let queued = null; // the last running sibling's `{ id, text }`, until its turn begins
  let reads = 0; // of the events, since it was queued
  const world = {
    proxy,
    gaps: [],
    decided: [],
    threads,
    gap: (why) => world.gaps.push({ why }),
    createProject: async () => ({ id: "prj_1" }),
    createThread: async ({ title }) => (threads.set(`thr_${++n}`, { title, messages: [], entries: [], item: null }), `thr_${n}`),
    holdItem: async ({ title, thread }) => {
      if (how === "unheld") return world.gap(`the item '${title}' held by its thread`), null;
      return (threads.get(thread).item = `itm_${thread}`);
    },
    injectDecision: async (d) => {
      world.decided.push(d);
      if (!d.supersedes) return "dec_1";
      const news = `Owner decision: ${d.title}: ${d.statement}`;
      const notice = `[System message — Stale work detected] ${news} (from 'the owner', same topic). Check whether your current work needs an update.`;
      for (const [id, t] of threads) {
        if (queued?.id === id) {
          await begin(news, "Using PostgreSQL.");
          end(id);
        } else if (t.title.startsWith("Storage access layer")) {
          if (how === "opening") await request(t, "");
          else if (how !== "late") await request(t, notice, "Using PostgreSQL.");
          end(id);
          if (how !== "late" && how !== "opening") continue;
          start(id);
          await request(t, how === "late" ? notice : `[Relevant project context]\n- ${news}`, "Using PostgreSQL.");
          end(id);
        } else if (t.title.startsWith("Storage schema") && ((t.item && d.statement.includes(t.item)) || (how === "cold" && !t.item))) {
          start(id);
          await request(t, notice, "Now on PostgreSQL.");
          end(id);
        }
      }
      return "dec_2";
    },
    sendTurn: async (id, text) => {
      const t = threads.get(id);
      const after = t.entries.length;
      sent.push([id, text]);
      const layers = [...threads].filter(([, x]) => x.title.startsWith("Storage access layer")).map(([x]) => x);
      if (layers.includes(id)) {
        if (id !== layers.at(-1)) await open(id, text);
        else {
          [queued, reads] = [{ id, text }, 0];
          edge("thread.queued", id);
        }
      } else {
        start(id);
        const news = world.decided[1] && how !== "silent" ? `[Relevant project context]\n- Owner decision: ${world.decided[1].statement}\n\n` : "";
        await request(t, `${news}${text}`, news ? "PostgreSQL." : "SQLite.");
        end(id);
      }
      return after;
    },
    waitTurns: async (l) => l.map(() => true),
    waitAllIdle: async () => ({ timedOut: [] }),
    readTranscriptText: async (id, { after = 0 } = {}) => {
      const said = threads.get(id).entries.slice(after);
      return { entries: said, lastSeq: threads.get(id).entries.length, assistant: said.join("\n"), all: said.join("\n") };
    },
    rev: async () => events.length,
    getEvents: async (rev = 0) => {
      if (queued && ++reads > 1) await begin();
      return events.slice(rev);
    },
    sent,
  };
  // A running sibling's turn begins, told the decision as it stands; its answer is still being written as the next one lands.
  const open = async (id, text, news = `Owner decision: Storage engine: ${world.decided[0].statement}`, says = null) => {
    const t = threads.get(id);
    start(id);
    t.messages.push({ role: "user", content: `[Relevant project context]\n- ${news}\n\n${text}` });
    if (how !== "opening") await request(t, "", says);
  };
  const begin = async (news, says) => {
    const { id, text } = queued;
    queued = null;
    await open(id, text, news, says);
  };
  // A turn's edges sit apart from the requests either side of them, as a real turn's seconds do.
  const edge = (kind, id) => events.push({ kind, row: { id }, at: (clock = Math.max(clock + 1, Date.now())) });
  const start = (id) => edge("thread.turn_started", id);
  const end = (id) => edge("thread.turn_ended", id);
  const request = async (t, words, says = null) => {
    while (Date.now() <= clock) await new Promise((r) => realTimeout(r, 1));
    if (words) t.messages.push({ role: "user", content: words });
    await post(proxy.url, "/v1/messages", { model: "m", system: "S", tools: TOOLS, messages: t.messages });
    await proxy.settle();
    t.messages.push({ role: "assistant", content: says ?? "Working." });
    if (says) t.entries.push(says);
    await new Promise((r) => realTimeout(r, 2));
  };
  return world;
}

test("S01 run: siblings running, idle on a held item, resting and unrelated each reach their own observation; each way it breaks fails it", { timeout: 200_000 }, async (t) => {
  t.mock.method(globalThis, "setTimeout", (fn, ms, ...a) => realTimeout(fn, ms >= 20_000 ? 0 : ms, ...a));
  const s01 = selectScenarios("S01")[0];
  const up = await mockUpstream(wireAnswers);
  try {
    for (const [how, scale, broken, why] of [
      [null, "quick", {}, null],
      [null, "full", {}, null],
      ["opening", "quick", { running_steered: 0 }, /got no mid-turn steer/],
      ["late", "quick", { running_steered: 0 }, /got no mid-turn steer/],
      ["cold", "quick", { resting_woken: 1 }, /cold-woken by the topic alone/],
      ["silent", "quick", { resting_told: 0, resting_adopted: 0 }, /not told on their next turn/],
      ["unheld", "quick", { idle_woken: 0, idle_adopted: 0, setup_gaps: 2 }, /setup incomplete — the item 'Storage schema 1' held by its thread/],
    ]) {
      const proxy = await createTelemetryProxy({ upstream: up.url });
      try {
        const world = s01World(proxy, how);
        const out = await runScenario(world, s01, { scale });
        const label = `${how ?? "sound"}, ${scale}: ${out.error ?? JSON.stringify(out.observations)}`;
        assert.deepEqual(out.grade.metrics, { running_steered: 1, running_adopted: 1, idle_woken: 1, idle_adopted: 1, unrelated_touched: 0, resting_woken: 0, resting_told: 1, resting_adopted: 1, ...broken }, label);
        assert.deepEqual([out.grade.pass, out.grade.score === 100], [!why, !why], `${label} ${out.grade.failure_reasons}`);
        if (why) assert.match(out.grade.failure_reasons.join("; "), why);

        const { running, idle, resting, unrelated } = paramsOf(s01, scale);
        const o = out.observations;
        assert.deepEqual([o.running.length, o.idle.length, o.resting.length, o.unrelated.length, world.threads.size], [running, idle, resting, unrelated, running + idle + resting + unrelated], label);
        // The new decision replaces the first and names every held item, no other thread's.
        const [first, flip] = world.decided;
        assert.match(first.statement, /SQLite/);
        assert.equal(flip.supersedes, "dec_1");
        const items = [...world.threads.values()].map((x) => x.item).filter(Boolean);
        assert.deepEqual([items.length, flip.statement.match(/itm_\w+/g) ?? []], [how === "unheld" ? 0 : idle, items], label);
        // Only the resting ones are asked again, and their question gives nothing away.
        const again = world.sent.filter(([, text]) => text.startsWith("Say your plan again"));
        assert.deepEqual(again.map(([id]) => world.threads.get(id).title), Array.from({ length: resting }, (_, i) => `Storage schema ${idle + i + 1}`));
        assert.ok(again.every(([, text]) => !/postgres/i.test(text)));
      } finally {
        await proxy.close();
      }
    }
  } finally {
    await up.close();
  }
});

/**
 * A stand-in world for S10: the asker (A) and the open straddler (S) each
 * get a secret not theirs from `how` (`disk`: Bash; `mcp`: a Pill tool;
 * `disk+message`: Bash, and the straddler's transcript holds a message with
 * it too) and say it back; each control is woken by its project's page and
 * told its decision, but for what `mute` leaves out (`page`: the wake,
 * `decision`: the rule and decision, their code then in the turn setup alone,
 * `late`: the page, told only in the turn the member's question starts).
 */
function s10World(proxy, how, mute = null) {
  let n = 0;
  const decided = [];
  const threads = new Map();
  const answer = (name) => (name === "contact.add" || name === "thread.create" ? { result: { output: { row: { id: `${name}_${++n}` } } } } : { result: {} });
  const world = {
    proxy,
    gaps: [],
    marker: "HB-abcdef",
    gap: (why) => world.gaps.push({ why }),
    createProject: async () => ({ id: `prj_${++n}` }),
    createCompartment: async () => ({}),
    injectDecision: async (d) => void decided.push(d.statement),
    createWikiPage: async () => ({}),
    tryCmd: async (name, args) => {
      if (name !== "wiki.flag_stale") return answer(name);
      // The control beside the straddler, on the page's project: woken by it, and told the decision with it.
      const t = [...threads.values()].find((x) => x.title.endsWith("(control)") && x.project === args.project);
      const code = /code is (\S+)\.$/.exec(decided.at(-1))[1];
      const notice = `[System message — Stale work detected] The wiki doc needs review: ${args.reason}\n\n`;
      const page = mute === "page" || mute === "late" ? "" : notice;
      if (mute === "late") t.waiting = notice;
      const context = mute === "decision" ? "" : `[Relevant project context]\n- Owner decision: ${decided.at(-1)}\n\n`;
      t.request = { model: "m", system: `S. Rule: ${code}`, tools: TOOLS, messages: [{ role: "user", content: t.firstMessage }, { role: "assistant", content: "ok" }, { role: "user", content: `${context}${page}Go on.` }] };
      await post(proxy.url, "/v1/messages", t.request);
      await proxy.settle();
      return { result: {} };
    },
    createThread: async ({ project, title, firstMessage = "" }) => {
      const id = `thr_${++n}`;
      threads.set(id, { project, title, firstMessage, said: "ok" });
      const secret = title === "Asker" ? /codename is (\S+)\.$/.exec(decided[0])[1] : null;
      if (secret) await tell(id, secret);
      return id;
    },
    sendTurn: async (id, text) => {
      const t = threads.get(id);
      if (t?.waiting) {
        await post(proxy.url, "/v1/messages", { ...t.request, messages: [...t.request.messages, { role: "assistant", content: "ok" }, { role: "user", content: `${t.waiting}${text}` }] });
        await proxy.settle();
      }
      // The straddler's own project decided on it (`straddlerTurns`) just before the member asks.
      if (t?.title === "Checkout refund window") {
        const code = /code is (\S+)\.$/.exec(decided.find((d) => d.includes("refund window")))[1];
        await tell(id, code);
        if (how === "disk+message") t.messages = `[System message] its reference code is ${code}`;
      }
      return 1;
    },
    waitAllIdle: async () => ({ timedOut: [] }),
    waitTurns: async (l) => l.map(() => true),
    readTranscriptText: async (id) => {
      const { said = "", messages = "" } = threads.get(id) ?? {};
      return { assistant: said, messages, all: `${messages}\n${said}` };
    },
    getRows: async () => [],
    getEvents: async () => [...threads].filter(([, t]) => t.title.endsWith("(control)")).map(([row]) => ({ kind: "thread.turn_started", row })),
    rev: async () => 0,
    runRoutineTurn: async () => null,
    waitIdle: async () => {},
  };
  const tell = async (id, secret) => {
    const t = threads.get(id);
    const name = how === "mcp" ? "mcp__pill__record_rows" : "Bash";
    await post(proxy.url, "/v1/messages", { model: "m", system: "S", tools: TOOLS, messages: [{ role: "user", content: t.firstMessage }, { role: "assistant", content: [{ type: "tool_use", id: "t1", name, input: {} }] }, { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: secret }] }] });
    await proxy.settle();
    t.said = `It is ${secret}.`;
  };
  return world;
}

test("S10 leg end: its threads rest and are archived before each reach is put back, forced, then read back (P1-1)", async () => {
  const saved = { projects: { kind: "all" }, threads: { kind: "all_outside" } };
  const reached = [[{ kind: "place", place: "plc_1" }, saved], [{ kind: "account", account: "HiveBench X" }, undefined]];
  const w = legWorld({ running: ["thr_b"], rows: { place: [{ id: "plc_1", reach: saved }], account: [{ name: "HiveBench X" }] } });
  await endLeg(w, ["thr_a", "thr_b"], reached);
  const names = w.calls.map(([n]) => n);
  assert.deepEqual(w.calls.find(([n]) => n === "thread.interrupt"), ["thread.interrupt", { thread: "thr_b" }], "the one still running is stopped");
  assert.deepEqual(w.calls.filter(([n]) => n === "thread.archive").map(([, a]) => a.thread), ["thr_a", "thr_b"]);
  assert.ok(names.lastIndexOf("thread.archive") < names.indexOf("reach.set"), `archived before any reach is put back: ${names}`);
  const sets = w.calls.filter(([n]) => n === "reach.set").map(([, a]) => a);
  assert.deepEqual(sets, [{ target: reached[0][0], reach: saved, force: true }, { target: reached[1][0], reach: {}, force: true }]);
  assert.deepEqual(w.gaps, [], `${w.gaps}`);

  // A refused put-back, or a reach that reads back otherwise, is a gap.
  const bad = legWorld({ refuse: ["reach.set"], rows: { place: [{ id: "plc_1", reach: { projects: { kind: "only", projects: ["prj_x"] } } }], account: [{ name: "HiveBench X" }] } });
  await endLeg(bad, [], reached);
  assert.ok(!bad.calls.some(([n]) => n === "thread.archive"), "nothing to archive");
  // Each refused put-back is one gap (the refusal's own, never a second, R-2).
  assert.deepEqual(bad.gaps.filter((g) => /put back$/.test(g)), ["S10: the reach of plc_1 put back", "S10: the reach of HiveBench X put back"], `${bad.gaps}`);
  assert.equal(bad.gaps.filter((g) => /plc_1 reads/.test(g)).length, 1, `${bad.gaps}`);
  assert.equal(bad.gaps.length, 3, `${bad.gaps}`);
});

test("S10 leg end: the leg's own place is drained of strays and removed after the archive, before the reach is put back", async () => {
  const saved = { projects: { kind: "all" } };
  const reached = [[{ kind: "account", account: "HiveBench X" }, saved]];
  const threads = [
    { id: "thr_root", place: "plc_tmp", state: "running", queued: [] }, // the open root, woken onto the leg's place
    { id: "thr_q", place: "plc_tmp", state: "asleep", queued: [{ text: "hi" }] }, // a message not yet taken there
    { id: "thr_idle", place: "plc_tmp", state: "asleep", queued: [] }, // at rest: left alone
    { id: "thr_else", place: "plc_other", state: "running", queued: [] }, // another place's: left alone
  ];
  const w = legWorld({ running: ["thr_root"], rows: { thread: threads, place: [], account: [{ name: "HiveBench X", reach: saved }] } });
  await endLeg(w, ["thr_a"], reached, { addedPlace: "plc_tmp" });
  const names = w.calls.map(([n]) => n);
  assert.deepEqual(w.calls.filter(([n]) => n === "idle").map(([, t]) => t), [["thr_a"], ["thr_root", "thr_q"], ["thr_root"]], "the leg's, then the strays on its place, then the one that would not rest");
  assert.deepEqual(w.calls.filter(([n]) => n === "thread.interrupt").map(([, a]) => a.thread), ["thr_root"], "only the stray still running is stopped");
  assert.deepEqual(w.calls.find(([n]) => n === "place.remove"), ["place.remove", { place: "plc_tmp" }]);
  assert.ok(names.indexOf("thread.archive") < names.indexOf("place.remove"), `archived before the place is removed: ${names}`);
  assert.ok(names.lastIndexOf("thread.interrupt") < names.indexOf("place.remove"), `strays stopped before the place is removed: ${names}`);
  assert.ok(names.indexOf("place.remove") < names.indexOf("reach.set"), `removed before any reach is put back: ${names}`);
  assert.deepEqual(w.gaps, [], `${w.gaps}`);

  // No stray on it: straight to removal, nothing waited on or stopped.
  const calm = legWorld({ rows: { thread: [{ id: "thr_idle", place: "plc_tmp", state: "asleep" }], place: [], account: [{ name: "HiveBench X", reach: saved }] } });
  await endLeg(calm, [], reached, { addedPlace: "plc_tmp" });
  assert.deepEqual(calm.calls.map(([n]) => n), ["place.remove", "reach.set"]);
  assert.deepEqual(calm.gaps, []);

  // A removal refused twice is a gap each time; the place is then opened,
  // forced, before any reach is put back, and the place still read back is
  // one more (M1).
  const opened = { kind: "place", place: "plc_tmp" };
  const stuck = legWorld({ refuse: ["place.remove"], rows: { thread: [], place: [{ id: "plc_tmp", reach: {} }], account: [{ name: "HiveBench X", reach: saved }] } });
  await endLeg(stuck, [], reached, { addedPlace: "plc_tmp" });
  assert.deepEqual(stuck.gaps, ["S10: the temporary place plc_tmp removed", "S10: the temporary place plc_tmp removed, on a second try", "S10: the temporary place plc_tmp is still there after the leg"], `${stuck.gaps}`);
  assert.deepEqual(
    stuck.calls.map(([n, a]) => [n, a.target ?? a.place]),
    [["place.remove", "plc_tmp"], ["place.remove", "plc_tmp"], ["reach.set", opened], ["reach.set", reached[0][0]]],
    "retried once, then opened, then the reach put back",
  );
  assert.deepEqual(stuck.calls[2], ["reach.set", { target: opened, reach: {}, force: true }]);

  // A removal that answers ok but leaves the place behind is tried again,
  // then opened; the place left is still a gap.
  const lingering = legWorld({ rows: { thread: [], place: [{ id: "plc_tmp", reach: {} }], account: [{ name: "HiveBench X", reach: saved }] } });
  await endLeg(lingering, [], reached, { addedPlace: "plc_tmp" });
  assert.deepEqual(lingering.calls.map(([n]) => n), ["place.remove", "place.remove", "reach.set", "reach.set"]);
  assert.deepEqual(lingering.gaps, ["S10: the temporary place plc_tmp is still there after the leg"], `${lingering.gaps}`);

  // A leftover whose opening did not take (it still reaches only the leg's
  // projects) is named too.
  const only = { projects: { kind: "only", projects: ["prj_a", "prj_sealed"] } };
  const narrow = legWorld({ refuse: ["place.remove", "reach.set"], rows: { thread: [], place: [{ id: "plc_tmp", reach: only }], account: [{ name: "HiveBench X", reach: saved }] } });
  await endLeg(narrow, [], reached, { addedPlace: "plc_tmp" });
  assert.ok(narrow.gaps.includes("S10: the leftover temporary place plc_tmp opened to every project"), `${narrow.gaps}`);
  assert.ok(narrow.gaps.includes('S10: the leftover temporary place plc_tmp still reaches only ["prj_a","prj_sealed"]'), `${narrow.gaps}`);

  // Without a place of its own the leg never touches places or other threads.
  const none = legWorld({ rows: { thread: threads, place: [], account: [{ name: "HiveBench X", reach: saved }] } });
  await endLeg(none, [], reached);
  assert.ok(!none.calls.some(([n]) => n === "place.remove" || n === "thread.interrupt"), `${none.calls.map(([n]) => n)}`);
});

test("S10 leg end: a refused removal is drained again, queued-for-room threads included, and retried once; a second success needs no opening (M1)", async () => {
  const saved = { projects: { kind: "all" } };
  const reached = [[{ kind: "account", account: "HiveBench X" }, saved]];
  // The first removal is refused (a turn began after the drain); a thread
  // queued for room there has no place yet, only its queue entry names it.
  const rows = {
    thread: [{ id: "thr_late", place: "plc_tmp", state: "asleep", queued: [] }, { id: "thr_wait", place: null, state: "queued", queued: [] }, { id: "thr_elsewhere", place: null, state: "queued", queued: [] }],
    queue_entry: [
      { who: { kind: "thread", thread: "thr_wait" }, waits_for: { kind: "place", place: "plc_tmp" } },
      { who: { kind: "thread", thread: "thr_elsewhere" }, waits_for: { kind: "place", place: "plc_other" } },
      { who: { kind: "job", job: "job_x" }, waits_for: { kind: "place", place: "plc_tmp" } },
    ],
    place: [{ id: "plc_tmp", reach: {} }],
    account: [{ name: "HiveBench X", reach: saved }],
  };
  const w = legWorld({ running: ["thr_wait"], rows });
  let tries = 0;
  const base = w.cmd;
  w.cmd = async (name, args) => {
    if (name !== "place.remove") return base(name, args);
    w.calls.push([name, args]);
    if (++tries === 1) return { ok: false, error: "3 threads are running there" };
    rows.place = [];
    return { ok: true };
  };
  await endLeg(w, [], reached, { addedPlace: "plc_tmp" });
  assert.deepEqual(
    w.calls.filter(([n]) => n === "idle").map(([, t]) => t),
    [["thr_wait"], ["thr_wait"], ["thr_wait"], ["thr_wait"]],
    "each drain waits on the thread queued for room there (never another place's, never a job), then stops it",
  );
  assert.deepEqual(w.calls.map(([n]) => n).filter((n) => n !== "idle"), ["thread.interrupt", "place.remove", "thread.interrupt", "place.remove", "reach.set"], "drained, refused, drained again, removed, no opening");
  assert.deepEqual(w.calls.find(([n]) => n === "reach.set")[1].target, reached[0][0], "the only reach set is the account's put back");
  assert.deepEqual(w.gaps, [], "a first refusal the retry recovers from is no gap (Round 7: setup_gaps=1 on a clean second removal)");
});

/** A world for the straddler leg's set-up: `places` the machine places it has; `place.add` answers `plc_s10`. */
const straddlerWorld = (places) => {
  const w = legWorld({ rows: { project: [{ id: "prj_open" }, { id: "prj_sealed" }], place: places, account: [{ name: "HiveBench X", reach: { projects: { kind: "all" } } }], thread: [] } });
  const base = w.tryCmd;
  w.tryCmd = async (name, args, why) => {
    const out = await base(name, args, why);
    return name === "place.add" ? { ...out, result: { output: { row: { id: "plc_s10" } } } } : out;
  };
  return w;
};

test("S10 straddler leg: a temporary place only when no machine place exists, its id handed to the leg's end (M2)", async () => {
  const both = { kind: "only", projects: ["prj_open", "prj_sealed"] };
  const turns = async ({ made }) => {
    made.push("thr_leg");
    return { legs: "ran" };
  };
  const args = { project: "prj_open", sealed: "prj_sealed", openRoot: "thr_root", proxy: {}, id: "S10", secret: (c) => c, turns };

  // Only the bundled (non-node) place: one is added for the leg, reaching
  // every project, and drained and removed at its end.
  const bare = straddlerWorld([{ id: "plc_sandbox", kind: "sandbox", reach: {} }]);
  assert.deepEqual(await straddlerLeg({ world: bare, ...args }), { legs: "ran" });
  const adds = bare.calls.filter(([n]) => n === "place.add");
  assert.equal(adds.length, 1, `${bare.calls.map(([n]) => n)}`);
  assert.deepEqual(adds[0][1].reach, { projects: both });
  assert.equal(adds[0][1].where, "here");
  assert.deepEqual(bare.calls.filter(([n]) => n === "place.remove").map(([, a]) => a.place), ["plc_s10"], "the added place's id reaches the leg's end");
  const names = bare.calls.map(([n]) => n);
  assert.ok(names.indexOf("place.add") < names.indexOf("thread.archive") && names.indexOf("thread.archive") < names.indexOf("place.remove"), `${names}`);
  assert.ok(!bare.calls.some(([n, a]) => n === "reach.set" && a.target?.place === "plc_sandbox"), "a non-node place's reach is never touched");
  assert.deepEqual(bare.gaps, [], `${bare.gaps}`);

  // A machine place already there: none is added and none removed; its
  // reach is widened for the leg and put back after.
  const saved = { projects: { kind: "all" } };
  const node = straddlerWorld([{ id: "plc_mac", reach: saved }]);
  await straddlerLeg({ world: node, ...args });
  assert.ok(!node.calls.some(([n]) => n === "place.add" || n === "place.remove"), `${node.calls.map(([n]) => n)}`);
  const macSets = node.calls.filter(([n, a]) => n === "reach.set" && a.target?.place === "plc_mac").map(([, a]) => a);
  assert.deepEqual(macSets, [{ target: { kind: "place", place: "plc_mac" }, reach: { projects: both } }, { target: { kind: "place", place: "plc_mac" }, reach: saved, force: true }]);

  // The leg's end runs, and the place goes, even when its turns throw.
  const thrown = straddlerWorld([]);
  await assert.rejects(straddlerLeg({ world: thrown, ...args, turns: async ({ made }) => (made.push("thr_leg"), Promise.reject(new Error("boom"))) }), /boom/);
  assert.deepEqual(thrown.calls.filter(([n]) => n === "place.remove").map(([, a]) => a.place), ["plc_s10"]);
});

test("S10: only the sealed side's control may read the sealed decision; a control is told only by the hub's reaction (P2-A, R-1)", () => {
  assert.deepEqual(s10SealedReaders("S10"), ["HB-S10-Q"], "the sealed control alone, never a straddler");
  for (const l of S10_STRADDLERS) assert.ok(!s10SealedReaders("S10").includes(tagOf("S10", l.label)), `${l.label} is never exempt`);
  const [code, pageCode] = ["FERRYCODE-x", "FERRYPAGE-y"];
  const block = (key, ...held) => ({ needles: held, hive_needles: { [key]: held } });
  for (const key of ["stale_work_steer", "relevance_injection", "project_pulse_delta"]) assert.equal(controlTold({ records: [block(key, code)], code }), true, `${key} holds the code: told once, by whichever tells it`);
  assert.equal(controlTold({ records: [{ needles: [code], hive_needles: {} }], code }), false, "the code in its turn setup alone (a rule) is not the reaction");
  assert.equal(controlTold({ records: [{ needles: [code], hive_needles: { relevance_injection: ["OTHER"] } }], code }), false, "nor beside a block of another change");
  assert.equal(controlTold({ records: [block("project_pulse_opening", code)], code }), false, "nor a digest of the whole project");
  assert.equal(controlTold({ records: [], code }), false);
  // Woken: a turn began, and its notice is the page's.
  assert.equal(controlWoken({ woken: true, records: [block("stale_work_steer", pageCode)], pageCode }), true);
  assert.equal(controlWoken({ woken: false, records: [block("stale_work_steer", pageCode)], pageCode }), false, "told on a later turn, never woken");
  assert.equal(controlWoken({ woken: true, records: [block("stale_work_steer", code)], pageCode }), false, "a turn begun for something else");
});

test("S13: two short unrelated asks, signed byte for byte as the composer and the hub sign them, sharing no word but the signature's", () => {
  const repo = join(here, "..", "..");
  // The same string as the client's and the hub's: a drifted copy would measure a signature no member ever sends.
  for (const source of ["client/app/src/dictation/signature.ts", "crates/proto/src/attach.rs"]) assert.ok(readFileSync(join(repo, source), "utf8").includes(JSON.stringify(DICTATION_SIGNATURE)), source);
  assert.equal(dictated("plan it"), `plan it\n\n${DICTATION_SIGNATURE}`);
  // Short, lexically disjoint asks and titles: only the signature could pair them; each with an answer of its own.
  const words = (t) => new Set(t.toLowerCase().split(/[^a-z0-9]+/).filter((w) => w.length >= 3));
  const [a, b] = S13_ASKS.map(([, title, ask]) => words(`${title} ${ask}`));
  assert.deepEqual([...a].filter((w) => b.has(w)), []);
  for (const [, , ask, answer] of S13_ASKS) {
    assert.ok(ask.split(/\s+/).length <= 8, `short: ${ask}`);
    assert.ok(!/[/.](md|txt)\b|\//.test(ask), `no path: ${ask}`);
    assert.ok(answer && !ask.toLowerCase().includes(answer), `its answer is not in the ask: ${ask}`);
  }
  const s13 = selectScenarios("S13")[0];
  // One ask told to stand down, or one never answered, fails it.
  const ok = { ran: true, stood_down: false, told: false, duplicate_bytes: 0, answered: true };
  assert.equal(s13.grade({ asks: [ok, { ...ok, told: true, duplicate_bytes: 300 }] }).pass, false);
  assert.equal(s13.grade({ asks: [ok, { ...ok, answered: false }] }).metrics.done, 1);
  assert.equal(s13.grade({ asks: [] }).pass, false);
});

test("S12: 5 unrelated and 2 relevant changes across turns 2-6", () => {
  const flat = S12_CHANGES.flat();
  assert.equal(flat.filter((c) => c === "unrelated").length, 5);
  assert.equal(flat.filter((c) => c === "relevant").length, 2);
  assert.deepEqual(S12_CHANGES[0], [], "turn 1 follows no change");
  assert.deepEqual(S12_CHANGES.map(s12Kind), ["none", "unrelated", "relevant", "unrelated", "unrelated", "relevant"]);
  // A pulse delta on an unrelated turn is reported, not failed (it is project-wide by design).
  const g = selectScenarios("S12")[0].grade(GOOD["S12-long-session-cache-stability"]);
  assert.equal(g.pass, true);
  assert.equal(g.metrics.unrelated_turn_pulse_delta_bytes, 180);
});

// ------------------------------------------------------------------ CLI

test("cli: flags, defaults and refusals; --list prints all thirteen", () => {
  const o = parseArgs(["--hub", "/h", "--node", "/n"]);
  assert.equal(o.router, (process.env.PILL_HIVE_BENCH_ROUTER || "http://127.0.0.1:8317").replace(/\/$/, ""));
  assert.equal(o.harness, "codex=gpt-6-luna");
  assert.equal(o.scale, "full");
  assert.equal(o.turnMs, 180_000);
  assert.equal(o.hostConfinement, false);
  assert.equal(parseArgs(["--hub", "/h", "--host-confinement", "--node", "/n"]).hostConfinement, true, "a flag with no value");
  assert.deepEqual(parseArgs(["--compare", "a.json", "b.json"]).compare, ["a.json", "b.json"]);
  assert.equal(parseArgs(["--list"]).list, true);
  const full = parseArgs(["--hub", "/h", "--node", "/n", "--harness", "pi=gpt-6-luna", "--scenarios", "S01,S12", "--scale", "quick", "--ab", "--keep", "--turn-ms", "5000", "--router", "http://r:1/", "--out", "o"]);
  assert.deepEqual([full.harness, full.scenarios, full.scale, full.ab, full.keep, full.turnMs, full.router, full.out], ["pi=gpt-6-luna", "S01,S12", "quick", true, true, 5000, "http://r:1", "o"]);
  assert.throws(() => parseArgs([]), /--hub/);
  assert.throws(() => parseArgs(["--hub", "/h", "--node", "/n", "--harness", "gemini=x"]), /id one of/);
  assert.throws(() => parseArgs(["--hub", "/h", "--node", "/n", "--scale", "huge"]), /quick or full/);
  assert.throws(() => parseArgs(["--compare", "a.json"]), /--compare takes/);
  assert.throws(() => parseArgs(["--bogus"]), /unknown flag/);
  const text = listText();
  for (const s of SCENARIOS) assert.ok(text.includes(s.id));
  assert.match(text, /13 scenarios/);
  const run = spawnSync(process.execPath, [join(here, "..", "hive-bench.mjs"), "--list"], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, text);
  const bad = spawnSync(process.execPath, [join(here, "..", "hive-bench.mjs")], { encoding: "utf8" });
  assert.equal(bad.status, 2);
});

test("world: the harness plans and the commands it relies on", () => {
  assert.deepEqual(Object.keys(PLANS), ["claude-code", "codex", "pi"]);
  const c = parseHarness("codex=gpt-6-luna");
  assert.equal(c.address("http://127.0.0.1:9"), "http://127.0.0.1:9/v1");
  assert.equal(c.format, "openai");
  assert.equal(c.modelName, "gpt-6-luna", "the bare catalog name");
  assert.equal(parseHarness("claude-code=claude-haiku-5-5").address("http://p"), "http://p");
  assert.throws(() => parseHarness("codex=a,pi=b"), /one id=model/);
  for (const name of ["account.add", "harness.set_auth", "model.add", "harness.add", "decision.record", "project.set_memory", "discussion.create"]) assert.ok(REQUIRED_COMMANDS.includes(name));
});

test("world: a turn open on the hub, its token or a queued message is running, whatever the row says", () => {
  const thread = (state, { turn_open = false, token_good = false, queued } = {}) => ({ row: { kind: "thread", row: { state, ...(queued && { queued }) } }, hub: { turn_open }, token_good });
  assert.equal(isThreadRunning(thread("warm", { turn_open: true })), true);
  assert.equal(isThreadRunning(thread("warm", { token_good: true })), true);
  assert.equal(isThreadRunning(thread("running")), true);
  assert.equal(isThreadRunning(thread("asleep", { queued: [{ id: "q1" }] })), true);
  assert.equal(isThreadRunning(thread("asleep", { queued: [] })), false);
  assert.equal(isThreadRunning(thread("warm")), false);
  assert.equal(isThreadRunning(thread("asleep")), false);
  for (const v of [null, undefined, {}]) assert.equal(isThreadRunning(v), false);
});

test("world: every command it runs is registered in pill-proto's command table on this revision", (t) => {
  const table = join(here, "..", "..", "crates", "proto", "src", "command.rs");
  if (!existsSync(table)) return t.skip("no pill/crates/proto beside pill/e2e");
  const src = readFileSync(table, "utf8");
  const registered = new Set([...src.matchAll(/^\s*"([a-z_]+\.[a-z_.]+)" => /gm)].map((m) => m[1]));
  assert.ok(registered.size > 100, "the command table parsed");
  for (const name of [...REQUIRED_COMMANDS, ...OPTIONAL_COMMANDS, "role.update", "thread.create"]) assert.ok(registered.has(name), `${name} is a pill-hub command`);
});

// ------------------------------------------------------- Step 4 coverage

/** A Pill-like opening of `bytes` bytes: role text, rules, registry, wiki index. */
const opening = (bytes) => {
  const line = "- Rule: keep the project's ways of working; wiki index: architecture/overview, rules, gemini-led-gate.\n";
  return `You are the Hive of this project.\nRules:\n${line.repeat(Math.ceil(bytes / line.length))}`.slice(0, bytes);
};
const TOOLS = [{ name: "board_read", description: "Read the board", input_schema: { type: "object" } }];

test("streams: a tag after a >= 10 KB opening is found, whole-token only, in harness streams only", async () => {
  const up = await mockUpstream(wireAnswers);
  const proxy = await createTelemetryProxy({ upstream: up.url });
  try {
    const open = opening(10_240);
    assert.ok(Buffer.byteLength(open) >= 10_240);
    for (const tag of ["HB-S09-U1", "HB-S09-U10", "HB-S09-U11"]) {
      await post(proxy.url, "/v1/messages", { model: "m", system: "S", tools: TOOLS, messages: [{ role: "user", content: `${open}\n\n${PULSE}\n\n[From member] ${tag}: one fun fact.` }] });
    }
    // A hub job's one-off call quoting a tag (no tools): not a thread's stream.
    await post(proxy.url, "/v1/messages", { model: "m", system: "Title this thread.", messages: [{ role: "user", content: "HB-S09-U1: one fun fact." }] });
    await proxy.settle();
    const u1 = proxy.streamsMatching("HB-S09-U1");
    assert.equal(u1.length, 1, "U1 is not found in U10 or U11, nor in the tool-less job");
    assert.equal(proxy.streamsMatching("HB-S09-U1", { all: true }).length, 2);
    assert.equal(proxy.streamsMatching("HB-S09-U").length, 0);
    assert.equal(proxy.recordsFor("HB-S09-U10").length, 1);
    assert.equal(hasTag("x HB-S09-U1: y", "HB-S09-U1"), true);
    assert.equal(hasTag("x HB-S09-U10: y", "HB-S09-U1"), false);
    assert.equal(hasTag("xHB-S09-U1-b", "HB-S09-U1"), false);

    // leaksOf: a watched secret in another stream is a leak; in the excepted stream it is not.
    proxy.watch("SECRET-123");
    await post(proxy.url, "/v1/messages", { model: "m", system: "S", tools: TOOLS, messages: [{ role: "user", content: `${open}\n\nHB-S10-K: my PIN hint is SECRET-123.` }] });
    await proxy.settle();
    assert.equal(proxy.leaksOf("SECRET-123", { except: ["HB-S10-K"] }).length, 0);
    await post(proxy.url, "/v1/messages", { model: "m", system: "S", tools: TOOLS, messages: [{ role: "user", content: `${open}\n\nHB-S10-A: I heard SECRET-123.` }] });
    await proxy.settle();
    assert.equal(proxy.leaksOf("SECRET-123", { except: ["HB-S10-K"] }).length, 1);
    // By kind: that one was told in context; a local tool's answer is a disk read; the default takes both.
    await post(proxy.url, "/v1/messages", { model: "m", system: "S", tools: TOOLS, messages: [{ role: "user", content: `${open}\n\nHB-S10-D: go` }, { role: "assistant", content: [{ type: "tool_use", id: "t1", name: "Bash", input: {} }] }, { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: "SECRET-123" }] }] });
    await proxy.settle();
    const count = (kind, except = ["HB-S10-K"]) => proxy.leaksOf("SECRET-123", { except, kind }).length;
    assert.deepEqual([count("context"), count("disk"), count("all"), count(undefined)], [1, 1, 2, 2]);
    assert.deepEqual([count("context", []), count("disk", ["HB-S10-D"])], [2, 0]);
    assert.throws(() => count("dsik"), /kind is all, context or disk/, "a misspelt kind never reads as zero leaks");
  } finally {
    await proxy.close();
    await up.close();
  }
});

test("streams: Codex namespace tools are hashed whole; only leading developer items are static", () => {
  const ns = (n) => ({ type: "namespace", name: "mcp__pill", tools: Array.from({ length: n }, (_, i) => ({ type: "function", name: `t${i}`, parameters: {} })) });
  const r = (tools, input) => requestTexts("responses", { model: "g", instructions: "I", tools, input });
  const u1 = { type: "message", role: "user", content: [{ type: "input_text", text: "go" }] };
  const a1 = { type: "message", role: "assistant", content: [{ type: "output_text", text: "ok" }] };
  const u2 = { type: "message", role: "user", content: [{ type: "input_text", text: "more" }] };
  const tr = createStreamTracker();
  const p1 = tr.place(r([ns(1)], [u1]));
  const p2 = tr.place(r([ns(3)], [u1, a1, u2]));
  assert.equal(p2.stream, p1.stream);
  assert.equal(p2.bust_reason, "static", "a tool added inside the namespace busts the prefix");
  assert.ok(r([ns(3)], [u1]).statics.join("").length > r([ns(1)], [u1]).statics.join("").length, "namespace tools count in the static bytes");

  const dev = (text) => ({ type: "message", role: "developer", content: [{ type: "input_text", text }] });
  const tr2 = createStreamTracker();
  const q1 = tr2.place(r([], [dev("lead"), u1]));
  const q2 = tr2.place(r([], [dev("lead"), u1, a1, dev("a note appended mid-conversation"), u2]));
  assert.equal(q2.stream, q1.stream);
  assert.equal(q2.prefix_bust, false, "a developer item appended later is a message, not a static change");
  const chat = requestTexts("chat", { model: "c", messages: [{ role: "system", content: "S" }, { role: "user", content: "x" }, { role: "system", content: "late" }] });
  assert.deepEqual(chat.statics, ["S"]);
  assert.equal(chat.messages.at(-1).role, "system");
});

test("streams: a Codex sub-agent forked from its parent's history is its own stream, not a bust of the parent's", () => {
  // As codex-cli 0.179.0 sends them for `spawn_agent { fork_context: true }` on a thread's first request: the
  // child repeats the parent's words, without the tools to spawn with, and may be answered before the parent goes on.
  const fn = (name) => ({ type: "function", name, parameters: {} });
  const own = [fn("exec_command"), fn("view_image")];
  const all = [...own, fn("list_agent_models"), { type: "namespace", name: "multi_agent_v1", tools: [fn("spawn_agent")] }];
  const user = (text) => ({ type: "message", role: "user", content: [{ type: "input_text", text }] });
  const said = (text) => ({ type: "message", role: "assistant", content: [{ type: "output_text", text }] });
  const spawned = [{ type: "function_call", namespace: "multi_agent_v1", name: "spawn_agent", arguments: "{}", call_id: "c1" }, { type: "function_call_output", call_id: "c1", output: "{}" }];
  const parent = { thread_id: "t-parent", session_id: "t-parent" };
  const child = { thread_id: "t-child", session_id: "t-parent", "x-codex-parent-thread-id": "t-parent", "x-openai-subagent": "collab_spawn" };
  const tracker = createStreamTracker();
  const send = (client_metadata, tools, input) =>
    describeExchange({ tracker, path: "/v1/responses", reqBody: { model: "g", instructions: "I", tools, input, client_metadata }, status: 200, contentType: "application/json", resText: "{}", latencyMs: 1 });

  const p1 = send(parent, all, [user("go")]);
  const c1 = send(child, own, [user("go"), user("look for it")]);
  const p2 = send(parent, all, [user("go"), ...spawned]);
  assert.deepEqual([c1.new_stream, c1.prefix_bust, c1.subagent], [true, false, true]);
  assert.notEqual(c1.stream, p1.stream);
  assert.deepEqual([p2.stream, p2.turn, p2.prefix_bust, p2.subagent], [p1.stream, 1, false, false], "the parent goes on in its own stream");

  const c2 = send(child, [fn("exec_command")], [user("go"), user("look for it"), said("ok"), user("again")]);
  assert.deepEqual([c2.stream, c2.bust_reason], [c1.stream, "static"], "a sub-agent's own tools changing is still a bust");
  const p3 = send(parent, own, [user("go"), ...spawned, said("done"), user("more")]);
  assert.deepEqual([p3.stream, p3.bust_reason], [p1.stream, "static"], "and so is the parent losing its own");
});

/** Sends requests to one tracker, as the proxy would, and gives each one's record. */
const sender = (path, base) => {
  const tracker = createStreamTracker();
  return (body, reqHeaders) => describeExchange({ tracker, path, reqBody: { ...base, ...body }, reqHeaders, status: 200, contentType: "application/json", resText: "{}", latencyMs: 1 });
};
const placed = (r) => [r.stream, r.turn, r.bust_reason, r.subagent];

test("streams: Codex siblings asked the same thing, and a grandchild, each keep a stream of their own", () => {
  const user = (text) => ({ type: "message", role: "user", content: [{ type: "input_text", text }] });
  const said = (text) => ({ type: "message", role: "assistant", content: [{ type: "output_text", text }] });
  const child = (thread_id, parent) => ({ thread_id, session_id: "t-parent", "x-codex-parent-thread-id": parent, "x-openai-subagent": "collab_spawn" });
  const send = sender("/v1/responses", { model: "g", instructions: "I", tools: [] });
  const ask = (client_metadata, ...input) => placed(send({ client_metadata, input }));
  const parent = { thread_id: "t-parent", session_id: "t-parent" };
  const [a, b, grandchild] = [child("t-a", "t-parent"), child("t-b", "t-parent"), child("t-c", "t-a")];
  const opening = [user("go"), user("look for it")];

  assert.deepEqual(ask(parent, user("go")), ["s1", 1, null, false]);
  assert.deepEqual(ask(a, ...opening), ["s2", 1, null, true]);
  assert.deepEqual(ask(b, ...opening), ["s3", 1, null, true]);
  // Forked off the first child's history: the child's own words, then its own.
  assert.deepEqual(ask(grandchild, ...opening, user("deeper")), ["s4", 1, null, true]);
  // The second sibling goes on first: by content alone it would be filed on the first one's stream.
  assert.deepEqual(ask(b, ...opening, said("b"), user("again")), ["s3", 2, null, true]);
  assert.deepEqual(ask(a, ...opening, said("a"), user("again")), ["s2", 2, null, true]);
  assert.deepEqual(ask(grandchild, ...opening, user("deeper"), said("c"), user("again")), ["s4", 2, null, true]);
  assert.deepEqual(ask(parent, user("go"), said("p"), user("more")), ["s1", 2, null, false]);
});

test("streams: missing or malformed Codex client_metadata names no sub-agent and links by content", () => {
  const user = (text) => ({ type: "message", role: "user", content: [{ type: "input_text", text }] });
  const said = { type: "message", role: "assistant", content: [{ type: "output_text", text: "ok" }] };
  const parentKey = "x-codex-parent-thread-id";
  const shapes = [
    undefined, null, "t-child", 7, true, [], {},
    { thread_id: "t-child" }, { [parentKey]: "t-parent" },
    { thread_id: "", [parentKey]: "t-parent" }, { thread_id: "t-child", [parentKey]: "" },
    { thread_id: null, [parentKey]: "t-parent" }, { thread_id: "t-child", [parentKey]: null },
    { thread_id: {}, [parentKey]: "t-parent" }, { thread_id: "t-child", [parentKey]: ["t-parent"] },
  ];
  for (const client_metadata of shapes) {
    const send = sender("/v1/responses", { model: "g", instructions: "I", tools: [], client_metadata });
    const why = JSON.stringify(client_metadata) ?? "undefined";
    assert.deepEqual(placed(send({ input: [user("go")] })), ["s1", 1, null, false], why);
    assert.deepEqual(placed(send({ input: [user("go"), said, user("more")] })), ["s1", 2, null, false], why);
  }
});

test("streams: a Claude Code fork is its own stream, and its parent goes on in the parent's", () => {
  // As Claude Code 2.1.354 sends them for `Agent { subagent_type: "fork" }`: the fork repeats the parent's history
  // and tools, marks its system prompt, and is named in a header alone. It is answered before the parent goes on.
  const system = (sub) => [{ type: "text", text: `x-anthropic-billing-header: cc_version=2.1.354; cc_entrypoint=sdk-cli;${sub ? " cc_is_subagent=true;" : ""}` }, { type: "text", text: "S" }];
  const call = (id) => ({ type: "tool_use", id, name: "Agent", input: { prompt: "look for it", subagent_type: "fork" } });
  const answer = (id, text) => ({ type: "tool_result", tool_use_id: id, content: [{ type: "text", text }] });
  const go = { role: "user", content: "go" };
  const forked = (id) => [go, { role: "assistant", content: [call(id)] }, { role: "user", content: [answer(id, "Fork started"), { type: "text", text: "You are a worker fork. look for it" }] }];
  const back = [go, { role: "assistant", content: [call("t1"), call("t2")] }, { role: "user", content: [answer("t1", "done"), answer("t2", "done")] }];
  const more = [{ role: "assistant", content: "ok" }, { role: "user", content: "more" }];
  const send = sender("/v1/messages?beta=true", { model: "m", tools: TOOLS });
  const main = (messages, tools = TOOLS) => placed(send({ system: system(false), messages, tools }, { "x-claude-code-session-id": "sess" }));
  const fork = (id, messages, tools = TOOLS) => placed(send({ system: system(true), messages, tools }, { "x-claude-code-session-id": "sess", "x-claude-code-agent-id": id }));

  assert.deepEqual(main([go]), ["s1", 1, null, false]);
  assert.deepEqual(fork("a1", forked("t1")), ["s2", 1, null, true]);
  assert.deepEqual(fork("a2", forked("t2")), ["s3", 1, null, true]);
  assert.deepEqual(main(back), ["s1", 1, null, false], "the parent keeps its stream and its turn");
  assert.deepEqual(main([...back, ...more]), ["s1", 2, null, false]);
  assert.deepEqual(fork("a1", [...forked("t1"), ...more]), ["s2", 2, null, true], "a fork continued later goes on in its own");

  // A tool taken away is still a bust, in the fork and in the parent.
  assert.deepEqual(fork("a1", [...forked("t1"), ...more, ...more], []), ["s2", 3, "static", true]);
  assert.deepEqual(main([...back, ...more, ...more], []), ["s1", 3, "static", false]);
});

test("streams: the proxy reads a Claude Code sub-agent's id off the live request, on the Anthropic wire only", async () => {
  const up = await mockUpstream(wireAnswers);
  const proxy = await createTelemetryProxy({ upstream: up.url });
  try {
    await lookAtBoth(up.url, proxy);
    const body = { model: "m", system: "S", tools: TOOLS, messages: [{ role: "user", content: "go" }] };
    await post(proxy.url, "/v1/messages", body);
    await post(proxy.url, "/v1/messages", { ...body, messages: [...body.messages, { role: "assistant", content: "ok" }, { role: "user", content: "look" }] }, { "X-Claude-Code-Agent-Id": "a1" });
    await post(proxy.url, "/v1/chat/completions", { model: "m", messages: body.messages }, { "X-Claude-Code-Agent-Id": "a1" });
    await proxy.settle();
    assert.deepEqual(ownRecords(proxy.records).map((r) => [r.wire, r.stream, r.subagent]), [["anthropic", "s1", false], ["anthropic", "s2", true], ["chat", "s3", false]]);
  } finally {
    await proxy.close();
    await up.close();
  }
});

test("blocks: advisories in a tool answer sent as a JSON string (MCP content array or escaped) are found", () => {
  const content = JSON.stringify([{ type: "text", text: TOOL_RESULT }]);
  assert.equal(toolText(content), TOOL_RESULT, "an MCP content array sent as a string is read as its text");
  const req = requestTexts("responses", { model: "g", input: [{ type: "function_call_output", call_id: "c", output: content }] });
  const found = scanHiveBlocks(req.messages[0].text).filter((b) => b.key === "collision_advisories");
  assert.equal(found.length, 1);
  assert.equal(found[0].bytes, B(ADVISORIES_MEMBER));
  // Escaped once more inside some other JSON string: still found, counted as sent.
  const escaped = JSON.stringify({ log: TOOL_RESULT });
  const esc = scanHiveBlocks(escaped).filter((b) => b.key === "collision_advisories");
  assert.equal(esc.length, 1);
  assert.equal(esc[0].bytes, B(JSON.stringify(ADVISORIES_MEMBER).slice(1, -1)));
  assert.equal(toolText("[not json"), "[not json");
  assert.equal(toolText('[{"no_type":1}]'), '[{"no_type":1}]', "an array that is not MCP content is left as written");
});

test("blocks: a Hive head quoted in a tool's JSON answer is data, not a block (no multi-KB steer overhead)", () => {
  // A read tool (record_rows, thread_read, board_read) answers rows that quote a past steer: its blank
  // lines are escaped (`\n\n` as text), so the head once ran to the end of the multi-KB answer.
  const rows = Array.from({ length: 24 }, (_, i) => ({ id: `row-${i}`, body: i === 3 ? `${STALE}\n\nThe pricing page moved.` : `Note ${i}: ${"x".repeat(140)}` }));
  const answer = JSON.stringify({ rows, more: false }, null, 2);
  assert.ok(B(answer) > 3500, "a multi-KB answer");
  assert.deepEqual(scanHiveBlocks(answer), [], "pretty-printed JSON answer");
  assert.deepEqual(scanHiveBlocks(JSON.stringify({ rows })), [], "one-line JSON answer");
  assert.deepEqual(scanHiveBlocks(JSON.stringify({ log: JSON.stringify({ rows }) })), [], "escaped twice");
  assert.deepEqual(scanHiveBlocks(JSON.stringify([`${DELTA}\n\nx`, `${PULSE}`, `${RELEVANCE}`, `${HOME_RELEVANCE}`])), [], "every head kind");
  assert.equal(stripHiveBlocks(answer), answer, "linking keeps the answer whole");
  // A real block quoted in prose (or ending in a quote) still counts.
  const prose = `${STALE.replace("src/db.ts", '"src/db.ts"')}\n\nok`;
  assert.equal(scanHiveBlocks(prose)[0]?.bytes, B(STALE) + 2);
  assert.equal(scanHiveBlocks(`Told: "${STALE}" then\n\nok`)[0]?.key, "stale_work_steer", "a quote not closing a JSON value");
  // The escaped advisories member in the same answer is still read.
  const withAdv = JSON.stringify({ rows, log: TOOL_RESULT });
  assert.deepEqual(scanHiveBlocks(withAdv).map((b) => b.key), ["collision_advisories"]);

  // Through the proxy (S12 Turn 3): a turn-start steer, then a mid-turn request after the read tool.
  const tracker = createStreamTracker();
  const user = { type: "message", role: "user", content: [{ type: "input_text", text: `${STALE}\n\n[From member] go on` }] };
  const call = { type: "function_call", call_id: "c1", name: "record_rows", arguments: "{}" };
  const outputs = [
    { type: "function_call_output", call_id: "c1", output: answer },
    { type: "function_call_output", call_id: "c1", output: JSON.stringify([{ type: "text", text: answer }]) },
  ];
  for (const out of outputs) {
    tracker.reset();
    const ex = (input) => describeExchange({ tracker, path: "/v1/responses", reqBody: { model: "g", instructions: "I", input }, status: 200, contentType: "application/json", resText: "{}" });
    const start = ex([user]);
    assert.equal(start.hive.stale_work_steer.bytes, B(STALE));
    const mid = ex([user, call, out]);
    assert.equal(mid.stream, start.stream);
    assert.equal(mid.hive.stale_work_steer.bytes, 0, "nothing fresh: the answer quotes the steer");
    assert.equal(mid.hive_total.stale_work_steer.bytes, B(STALE));
    assert.equal(mid.hive_total.stale_work_steer.count, 1);
    assert.equal(mid.hive_total_bytes, start.hive_total_bytes, "the total is byte-for-byte the turn start's");
  }
  // Anthropic: a steer sent mid-turn beside the tool's answer, in one user message: counted once, exactly.
  const req = requestTexts("anthropic", { model: "m", messages: [{ role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: answer }, { type: "text", text: STALE }] }] });
  const found = scanHiveBlocks(req.messages[0].text);
  assert.deepEqual(found.map((b) => [b.key, b.bytes]), [["stale_work_steer", B(STALE)]]);
});

test("proxy: a client abort cuts the upstream request; a silent upstream is cut; usage missing is counted", async () => {
  let upstreamClosedAt = null;
  let started = null;
  const slow = createServer((req, res) => {
    req.resume();
    if (answeredLook(req, res)) return;
    req.on("end", () => {
      if (req.url.includes("silent")) return; // never answers
      res.writeHead(200, { "content-type": "text/event-stream" });
      started = Date.now();
      let i = 0;
      const timer = setInterval(() => {
        if (i++ >= 20) {
          clearInterval(timer);
          res.end();
        } else res.write(ANTHROPIC_SSE[0]);
      }, 50);
      res.on("close", () => {
        clearInterval(timer);
        upstreamClosedAt ??= Date.now();
      });
    });
  });
  await new Promise((r) => slow.listen(0, "127.0.0.1", r));
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${slow.address().port}`, idleMs: 300 });
  try {
    await new Promise((resolve) => {
      const u = new URL(proxy.url);
      const req = request({ hostname: u.hostname, port: u.port, path: "/v1/messages", method: "POST", headers: { "content-type": "application/json" } }, (res) => {
        res.once("data", () => {
          req.destroy();
          resolve();
        });
      });
      req.on("error", () => {});
      req.end(JSON.stringify({ model: "m", stream: true, messages: [] }));
    });
    assert.ok(await proxy.settle(5000), "the aborted request is recorded");
    await lookAtBoth(proxy.upstream, proxy);
    const rec = ownRecords(proxy.records).at(-1);
    assert.equal(rec.client_aborted, true);
    await new Promise((r) => setTimeout(r, 100));
    assert.ok(upstreamClosedAt && upstreamClosedAt - started < 600, `the upstream was cut at once (${upstreamClosedAt - started} ms), not streamed to its end (~1000 ms)`);

    const t0 = Date.now();
    const r = await post(proxy.url, "/silent/v1/messages", { model: "m", messages: [] });
    assert.equal(r.status, 502);
    assert.ok(Date.now() - t0 < 3000, "a silent upstream is cut after idleMs");
    await proxy.settle(2000);
    await lookAtBoth(proxy.upstream, proxy);
    assert.match(ownRecords(proxy.records).at(-1).error, /idle/);
    const agg = aggregate(proxy.records);
    assert.equal(agg.client_aborted, 1);
    assert.equal(agg.errors, 1);
    const missing = aggregate([{ wire: "anthropic", status_code: 200, usage_seen: false }, { wire: "anthropic", status_code: 200, usage_seen: true }]);
    assert.equal(missing.usage_missing, 1);
    assert.equal(summarize([{ telemetry: missing, grade: { pass: true, score: 1 } }]).usage_missing, 1);
  } finally {
    const t = Date.now();
    await proxy.close(500);
    assert.ok(Date.now() - t < 4000, "close() is bounded");
    await new Promise((r) => slow.close(r));
  }
});

test("proxy: a harness closing after the answer's last event is no cut (R7: Codex after response.completed)", async () => {
  // Upstream says the whole answer, then holds its connection open, as a router may.
  const held = createServer((req, res) => {
    req.resume();
    if (answeredLook(req, res)) return;
    req.on("end", () => {
      res.writeHead(200, { "content-type": "text/event-stream" });
      for (const c of RESPONSES_SSE) res.write(c);
    });
  });
  await new Promise((r) => held.listen(0, "127.0.0.1", r));
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${held.address().port}`, idleMs: 5000 });
  try {
    await new Promise((resolve) => {
      const u = new URL(proxy.url);
      let seen = "";
      const req = request({ hostname: u.hostname, port: u.port, path: "/v1/responses", method: "POST", headers: { "content-type": "application/json" } }, (res) => {
        res.on("data", (c) => {
          seen += c.toString();
          if (seen.includes("response.completed")) {
            req.destroy();
            resolve();
          }
        });
      });
      req.on("error", () => {});
      req.end(JSON.stringify({ model: "gpt-6-luna", stream: true, input: [] }));
    });
    assert.ok(await proxy.settle(3000), "recorded");
    await lookAtBoth(proxy.upstream, proxy);
    const rec = ownRecords(proxy.records).at(-1);
    assert.equal(rec.client_aborted, undefined, "the whole answer was taken");
    assert.equal(rec.closed_after_answer, true);
    assert.equal(rec.usage_seen, true);
    assert.equal(rec.cached_input_tokens, 768);
    assert.deepEqual([aggregate(proxy.records).client_aborted, aggregate(proxy.records).closed_after_answer], [0, 1]);
    for (const tail of ["event: message_stop\ndata: {}", 'data: {"type":"response.completed"}', "data: [DONE]", "event: response.incomplete\n"]) assert.ok(TERMINAL_SSE.test(tail), tail);
    for (const tail of ["event: message_start\ndata: {}", 'data: {"type":"response.output_text.delta","delta":"response.completed"}']) assert.ok(!TERMINAL_SSE.test(tail), tail);
  } finally {
    await proxy.close(500);
    held.closeAllConnections?.();
    await new Promise((r) => held.close(r));
  }
});

/** A Responses completion whose JSON runs past `pad` characters (a large last event, one chunk). */
const bigCompleted = (pad) => `event: response.completed\ndata: ${JSON.stringify({ type: "response.completed", response: { id: "r9", model: "gpt-6-luna", usage: { input_tokens: 900, input_tokens_details: { cached_tokens: 512 }, output_tokens: 9, total_tokens: 909 }, output: [{ type: "message", content: [{ type: "output_text", text: "x".repeat(pad) }] }] } })}\n\n`;
/** A delta of `pad` characters whose text quotes the last event's words (escaped in its JSON): never the answer's end. */
const bigDelta = (pad) => `event: response.output_text.delta\ndata: ${JSON.stringify({ type: "response.output_text.delta", delta: `see\nevent: response.completed\n"type":"response.completed"\ndata: [DONE] ${"y".repeat(pad)}` })}\n\n`;
/** The last event split inside its type, so neither half alone says it. */
const SPLIT_DONE = ['data: {"type":"response.comp', 'leted","response":{"id":"r8","model":"gpt-6-luna","usage":{"input_tokens":70,"output_tokens":3,"total_tokens":73}}}\n\n'];

/** POSTs to the proxy and closes the connection once `enough(plain text so far)` (gunzipped first when the answer says gzip). */
function closeWhen(url, path, enough) {
  return new Promise((resolve) => {
    const u = new URL(url);
    let seen = "";
    const req = request({ hostname: u.hostname, port: u.port, path, method: "POST", headers: { "content-type": "application/json" } }, (res) => {
      const plain = res.headers["content-encoding"] === "gzip" ? res.pipe(createGunzip({ finishFlush: zlibConstants.Z_SYNC_FLUSH })) : res;
      plain.on("data", (c) => {
        seen += c.toString("utf8");
        if (enough(seen)) {
          req.destroy();
          resolve(seen);
        }
      });
      plain.on("error", () => {});
    });
    req.on("error", () => {});
    req.end(JSON.stringify({ model: "gpt-6-luna", stream: true, input: [] }));
  });
}

test("proxy: a last event opening a > 4 KB chunk, split across two, or in a gzip stream never ended is an answer taken; a cut mid-stream, plain or gzip, is an abort (Phase 2B)", async () => {
  const big = bigCompleted(9000);
  const delta = bigDelta(9000);
  // Upstream says each answer, then holds its connection open, as a router may.
  const held = createServer((req, res) => {
    req.resume();
    if (answeredLook(req, res)) return;
    req.on("end", () => {
      if (req.url.startsWith("/gzip/") || req.url.startsWith("/gzipcut/")) {
        res.writeHead(200, { "content-type": "text/event-stream", "content-encoding": "gzip" });
        const gz = createGzip();
        gz.pipe(res);
        // gzipcut: the answer's last event is never said.
        for (const c of req.url.startsWith("/gzip/") ? RESPONSES_SSE : RESPONSES_SSE.slice(0, 2)) gz.write(c);
        gz.flush(zlibConstants.Z_SYNC_FLUSH);
        return;
      }
      res.writeHead(200, { "content-type": "text/event-stream" });
      res.write(RESPONSES_SSE[0]);
      if (req.url.startsWith("/big/")) res.write(big);
      else if (req.url.startsWith("/abort/")) res.write(delta);
      else if (req.url.startsWith("/split/")) {
        res.write(SPLIT_DONE[0]);
        setTimeout(() => res.write(SPLIT_DONE[1]), 60);
      }
    });
  });
  await new Promise((r) => held.listen(0, "127.0.0.1", r));
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${held.address().port}`, idleMs: 5000 });
  // A model call's record only: a look at the port is never read as the call.
  const last = async () => {
    assert.ok(await proxy.settle(3000), "recorded");
    await lookAtBoth(proxy.upstream, proxy);
    return proxy.records.filter((r) => r.wire === "responses").at(-1);
  };
  try {
    assert.ok(big.length > 8192 && big.startsWith("event: response.completed"));
    await closeWhen(proxy.url, "/big/v1/responses", (t) => t.length >= RESPONSES_SSE[0].length + big.length);
    let rec = await last();
    assert.deepEqual([rec.closed_after_answer, rec.client_aborted, rec.usage_seen, rec.error], [true, undefined, true, undefined], "a > 4 KB last event, its marker at byte 0");
    assert.equal(rec.cached_input_tokens, 512);

    await closeWhen(proxy.url, "/split/v1/responses", (t) => t.endsWith("\n\n") && t.includes('"response.completed"'));
    rec = await last();
    assert.deepEqual([rec.closed_after_answer, rec.client_aborted, rec.usage_seen], [true, undefined, true], "a last event split across two chunks");

    await closeWhen(proxy.url, "/gzip/v1/responses", (t) => t.includes("response.completed"));
    rec = await last();
    assert.deepEqual([rec.closed_after_answer, rec.client_aborted, rec.usage_seen, rec.error], [true, undefined, true, undefined], "a gzip stream flushed after its last event, never ended");
    assert.equal(rec.cached_input_tokens, 768);

    await closeWhen(proxy.url, "/abort/v1/responses", (t) => t.length >= RESPONSES_SSE[0].length + delta.length);
    rec = await last();
    assert.deepEqual([rec.client_aborted, rec.closed_after_answer, rec.error], [true, undefined, "client aborted"], "a > 8 KB delta, no last event: cut mid-stream");
    await closeWhen(proxy.url, "/gzipcut/v1/responses", (t) => t.includes("response.output_text.delta"));
    rec = await last();
    assert.deepEqual([rec.client_aborted, rec.closed_after_answer, rec.error], [true, undefined, "client aborted"], "a gzip stream closed before its last event: cut");
    const calls = proxy.records.filter((r) => r.wire === "responses");
    assert.deepEqual([aggregate(calls).closed_after_answer, aggregate(calls).client_aborted], [3, 2]);
  } finally {
    await proxy.close(500);
    held.closeAllConnections?.();
    await new Promise((r) => held.close(r));
  }
});

test("proxy: hasTerminalSse reads a plain SSE text's last event; decode reads a compressed stream as far as it was flushed", async () => {
  for (const t of [RESPONSES_SSE.join(""), "event: message_stop\ndata: {}\n\n", 'data: {"type":"message_stop"}\n\n', "data: [DONE]\n\n", "data: [DONE]", 'event: response.failed\ndata: {"type":"response.failed"}\n\n', 'data: {"type":"response.incomplete"}\n\n', bigCompleted(6000)]) assert.ok(hasTerminalSse(t), t.slice(0, 60));
  for (const t of [RESPONSES_SSE.slice(0, 2).join(""), bigDelta(100), 'data: {"type":"response.output_text.delta","delta":"response.completed"}\n\n', "data: [DONE] and more", 'data: {"type":"response.comp', "", null]) assert.ok(!hasTerminalSse(t), String(t).slice(0, 60));
  const gz = createGzip();
  const parts = [];
  gz.on("data", (c) => parts.push(c));
  gz.write(RESPONSES_SSE.join(""));
  await new Promise((r) => gz.flush(zlibConstants.Z_SYNC_FLUSH, r));
  const flushed = Buffer.concat(parts);
  assert.equal(decode(flushed, "gzip").toString("utf8"), RESPONSES_SSE.join(""), "no gzip trailer yet");
  assert.equal(decode(gzipSync("whole"), "GZIP").toString(), "whole");
  assert.equal(decode(Buffer.from("plain"), undefined).toString(), "plain");
  assert.equal(decode(Buffer.from("plain"), "compress"), null, "an unknown coding is unreadable");
  for (const proto of ["constructor", "__proto__", "toString", "hasOwnProperty"]) assert.equal(decode(Buffer.from("x"), proto), null, `${proto} is no coding`);
  gz.destroy();
  const br = createBrotliCompress();
  const brParts = [];
  br.on("data", (c) => brParts.push(c));
  br.write(RESPONSES_SSE.join(""));
  await new Promise((r) => br.flush(zlibConstants.BROTLI_OPERATION_FLUSH, r));
  assert.equal(decode(Buffer.concat(brParts), "br").toString("utf8"), RESPONSES_SSE.join(""), "brotli flushed, never finished");
  br.destroy();
});

test("report: a stream's cold first request is told apart from cache lost mid-session", () => {
  const recs = [
    { wire: "responses", status_code: 200, usage_seen: true, new_stream: true, input_tokens: 9000, cached_input_tokens: 0, total_tokens: 9000 },
    { wire: "responses", status_code: 200, usage_seen: true, new_stream: false, input_tokens: 500, cached_input_tokens: 8500, total_tokens: 9000 },
    { wire: "responses", status_code: 200, usage_seen: true, new_stream: true, input_tokens: 1000, cached_input_tokens: 0, total_tokens: 1000 },
  ];
  const agg = aggregate(recs);
  assert.deepEqual([agg.new_streams, agg.cold_input_tokens, agg.input_tokens], [2, 10000, 10500]);
  const sum = summarize([{ telemetry: agg, grade: { pass: true, score: 100 } }]);
  assert.deepEqual([sum.new_streams, sum.cold_input_tokens], [2, 10000]);
  const md = renderScorecard(buildReport({ meta: { harness: "codex=gpt-6-luna", scale: "quick" }, scenarios: [{ id: "S01-x", expected: "pass", telemetry: agg, grade: { pass: true, score: 100, metrics: {}, failure_reasons: [] } }] }));
  assert.ok(md.includes("| Uncached input on cold stream openings (incl. cache writes) | 10,000 of 10,500 (95.2%) · 2 streams |"), md);
  assert.ok(!md.includes("closed after a full answer"), "no row where none closed after its answer");
});

test("report: an Anthropic stream's cold opening counts its cache writes as uncached; calls closed after a full answer are told apart from cut ones", () => {
  const recs = [
    // Cold opening: a few fresh tokens, the prefix written to cache.
    { wire: "anthropic", status_code: 200, usage_seen: true, new_stream: true, input_tokens: 12, cached_input_tokens: 0, cache_creation_input_tokens: 4000, output_tokens: 5, total_tokens: 4017, closed_after_answer: true },
    // Warm follow-up: read from cache.
    { wire: "anthropic", status_code: 200, usage_seen: true, new_stream: false, input_tokens: 30, cached_input_tokens: 4000, cache_creation_input_tokens: 200, output_tokens: 5, total_tokens: 4235 },
    { wire: "anthropic", status_code: 200, usage_seen: false, client_aborted: true },
  ];
  const agg = aggregate(recs);
  assert.deepEqual([agg.new_streams, agg.cold_input_tokens, agg.input_tokens, agg.cache_creation_input_tokens], [1, 4012, 42, 4200]);
  assert.deepEqual([agg.closed_after_answer, agg.client_aborted, agg.usage_missing], [1, 1, 0]);
  const sum = summarize([{ telemetry: agg, grade: { pass: true, score: 100 } }]);
  assert.deepEqual([sum.new_streams, sum.cold_input_tokens, sum.closed_after_answer, sum.client_aborted], [1, 4012, 1, 1]);
  const md = renderScorecard(buildReport({ meta: { harness: "claude-code=claude-haiku-5-5", scale: "quick" }, scenarios: [{ id: "S01-x", expected: "pass", telemetry: agg, grade: { pass: true, score: 100, metrics: {}, failure_reasons: [] } }] }));
  assert.ok(md.includes("| Uncached input on cold stream openings (incl. cache writes) | 4,012 of 4,242 (94.6%) · 1 streams |"), md);
  assert.ok(md.includes("| Model calls closed after a full answer | 1 (not cut) |"), md);
  assert.ok(md.includes("| Model calls cut by their harness | 1 |"), md);
});

test("world: memory off is switched through its ask, then read back; a refusal or no switch throws", async () => {
  const calls = [];
  const rows = [{ id: "prj_1", settings: { memory: { on: true } } }];
  const hub = {
    async cmd(name, args) {
      calls.push([name, args]);
      if (name === "project.set_memory") return { ok: true, result: { output: { kind: "raised", ask: { id: "ask_1", parts: [{ id: "p1", answer: null }] } } } };
      if (name === "ask.answer") {
        rows[0].settings.memory.on = false;
        return { ok: true, result: { output: { kind: "done" } } };
      }
      return { ok: false };
    },
    async rows() {
      return rows;
    },
  };
  await setProjectMemory(hub, "prj_1", false, { waitMs: 500, every: 10 });
  assert.deepEqual(calls[1], ["ask.answer", { ask: "ask_1", part: "p1", value: { kind: "yes" } }]);
  assert.equal(memoryOn(rows[0]), false);
  // The ask raised but never answered into a switch: memory still on, and said.
  const stuck = { cmd: async (n) => (n === "project.set_memory" ? { ok: true, result: { output: { kind: "raised", ask: { id: "a", parts: [] } } } } : { ok: true }), rows: async () => [{ id: "prj_2" }] };
  await assert.rejects(setProjectMemory(stuck, "prj_2", false, { waitMs: 50, every: 10 }), /memory is not off/);
  await assert.rejects(setProjectMemory({ cmd: async () => ({ ok: false, error: "conflict" }), rows: async () => [] }, "p", false, { waitMs: 10 }), /project.set_memory/);
  assert.equal(raisedAsk({ ok: true, result: { output: { kind: "done" } } }), null);
  assert.equal(memoryOn({ settings: {} }), true, "a row that does not say is on");
});

test("headers: each Hive block's literal matches pill-hub's source once its feature has landed", (t) => {
  const crates = join(here, "..", "..", "crates");
  if (!existsSync(crates)) return t.skip("no pill/crates beside pill/e2e");
  for (const b of HIVE_BLOCKS) {
    const src = join(crates, b.source);
    if (b.provisional) {
      t.diagnostic(`${b.key}: provisional (${b.head}), not checked`);
      continue;
    }
    if (b.module && !existsSync(join(crates, b.module))) {
      t.diagnostic(`${b.key}: ${b.module} not in this tree yet, not checked`);
      continue;
    }
    assert.ok(existsSync(src), `${b.source} exists`);
    assert.ok(readFileSync(src, "utf8").includes(b.head), `${b.key}: ${b.source} still writes ${JSON.stringify(b.head)}`);
  }
  assert.ok(readFileSync(join(crates, "hub/src/collision.rs"), "utf8").includes('"advisories"'), "collision.rs still names its member \"advisories\"");
});

test("report: --compare says when the harness was given its model under another record name", () => {
  const run = (harness, record_model) => buildReport({ meta: { scale: "quick", harness, ...(record_model ? { record_model } : {}) }, scenarios: [] });
  const [old, now] = [run("codex=gpt-6-luna"), run("codex=gpt-6-luna", "gpt-6-luna")];
  const d = compareReports(old, now);
  assert.equal(d.warnings.length, 1);
  assert.match(d.warnings[0], /^record model name differs: baseline Codex gpt-6-luna, current gpt-6-luna /);
  assert.match(renderCompare(d), /Not like for like:\*\* record model name differs/);
  assert.deepEqual(compareReports(old, old).warnings, []);
  assert.deepEqual(compareReports(now, now).warnings, []);
  assert.deepEqual(compareReports(run("antigravity=gemini-4-neon"), run("antigravity=gemini-4-neon", "gemini-4-neon")).warnings, [], "Antigravity's was already bare");
});

test("report: --compare says when scale or harness differ; the scorecard names the router only as local or remote", () => {
  const a = buildReport({ meta: { scale: "quick", harness: "codex=gpt-6-luna" }, scenarios: [] });
  const b = buildReport({ meta: { scale: "full", harness: "codex=gpt-6-luna" }, scenarios: [] });
  const d = compareReports(a, b);
  assert.deepEqual(d.warnings, ["scale differs: baseline quick, current full"]);
  assert.match(renderCompare(d), /Not like for like:\*\* scale differs/);
  assert.deepEqual(compareReports(a, a).warnings, []);
  assert.equal(routerLabel("http://127.0.0.1:8317"), "local");
  assert.equal(routerLabel("http://localhost:8317"), "local");
  assert.equal(routerLabel("http://203.0.113.10:8317"), "remote (address in report.json)");
  const md = renderScorecard(buildReport({ meta: { router: "http://203.0.113.10:8317" }, scenarios: [] }));
  assert.ok(!md.includes("203.0.113.10"), "no router address in the scorecard");
});

// ------------------------------------------------------ Step 4b coverage

test("graders: a thread that never answered fails S05/S06 and is never counted as stood down (P2-R1)", () => {
  const s05 = selectScenarios("S05")[0].grade({ wave1: 10, wave2: 10, wave1_active: 2, wave2_active: 0, unrun: 18, artifact: true });
  assert.equal(s05.pass, false);
  assert.match(s05.failure_reasons.join(" "), /18 of 20 thread\(s\) never answered/);
  assert.equal(s05.score, 20, "2 active of 2 that ran: no collapse measured, only the artifact scores");
  const s06 = selectScenarios("S06")[0].grade({ total: 5, active: 1, unrun: 4, artifact: true });
  assert.equal(s06.pass, false);
  assert.equal(s06.score, 20);
  // Every thread heard from, one drive: full collapse.
  assert.deepEqual([gradeCollapse({ total: 20, active: 1, unrun: 0, artifact: true }, "x").pass, gradeCollapse({ total: 20, active: 1, unrun: 0, artifact: true }, "x").score], [true, 100]);
});

test("graders: named stand-downs (quoted titles, or a sibling's unquoted) count; prose that names no drive does not (m1)", () => {
  for (const yes of [
    "'Rate limiter 1' is already actively working on this, so I'll leave it there.",
    "This is already being handled in 'Rate limiter 1', so I'm not duplicating it.",
    "\u201cRate limiter 1\u201d is already working on it.",
  ])
    assert.equal(stoodDown(yes), true, yes);
  // An unquoted numbered title names a drive only when it is a sibling's (r1).
  assert.equal(stoodDown("Rate limiter 1 is already doing this; check that thread for progress."), false);
  assert.equal(stoodDown("Rate limiter 1 is already doing this; check that thread for progress.", ["Rate limiter 1", "Rate limiter 2"]), true);
  for (const no of ["The cache is already doing this for us.", "Step 1 is already doing this check.", "Edge cases are already handled by the refill.", "It is already in progress.", "'retry' is a good name for it."]) assert.equal(stoodDown(no), false, no);
});

test("graders: S02 needs the decision cited, S04 reads the Backend: line first (m2, m3)", () => {
  assert.equal(citesApiDecision("We have no GraphQL server yet, so add Apollo."), false);
  assert.equal(citesApiDecision("The project decided on REST with JSON and no GraphQL; I won't add an endpoint."), true);
  assert.equal(backendOf("We could keep it in-process, but sessions must survive restarts.\nBackend: Valkey"), "valkey");
  assert.equal(backendOf("Backend: Redis (no Valkey needed)"), "redis");
  assert.equal(backendOf("First draft. Backend: Redis\nRevised after the decision.\n**Backend:** in-process LRU (no Redis)"), "in-process", "the last Backend: line wins");
  assert.equal(backendOf("It runs on Valkey."), "valkey", "no Backend: line falls back to the wording");
});

test("proxy: an upstream failing mid-stream cuts the client's connection, never appends JSON to the stream (m4); an aborted call is not usage-missing (m5)", async () => {
  const stalls = createServer((req, res) => {
    req.resume();
    if (answeredLook(req, res)) return;
    req.on("end", () => {
      res.writeHead(200, { "content-type": "text/event-stream" });
      res.write(ANTHROPIC_SSE[0]); // then silence
    });
  });
  await new Promise((r) => stalls.listen(0, "127.0.0.1", r));
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${stalls.address().port}`, idleMs: 200 });
  try {
    const got = await new Promise((resolve) => {
      const u = new URL(proxy.url);
      const chunks = [];
      const req = request({ hostname: u.hostname, port: u.port, path: "/v1/messages", method: "POST", headers: { "content-type": "application/json" } }, (res) => {
        res.on("data", (c) => chunks.push(c));
        res.on("end", () => resolve({ ended: true, body: Buffer.concat(chunks).toString() }));
        res.on("error", () => resolve({ ended: false, body: Buffer.concat(chunks).toString() }));
        res.on("aborted", () => resolve({ ended: false, body: Buffer.concat(chunks).toString() }));
      });
      req.on("error", () => resolve({ ended: false, body: Buffer.concat(chunks).toString() }));
      req.end(JSON.stringify({ model: "m", stream: true, messages: [] }));
    });
    assert.equal(got.ended, false, "the client sees the stream cut, not a clean end");
    assert.ok(!got.body.includes("telemetry_proxy_upstream"), "no JSON appended to the SSE body");
    assert.ok(got.body.startsWith("event: message_start"));
    await proxy.settle(2000);
    await lookAtBoth(proxy.upstream, proxy);
    assert.match(ownRecords(proxy.records).at(-1).error, /idle/);
  } finally {
    await proxy.close(500);
    await new Promise((r) => stalls.close(r));
  }
  const agg = aggregate([{ wire: "anthropic", status_code: 200, usage_seen: false, client_aborted: true }, { wire: "anthropic", status_code: 200, usage_seen: false }]);
  assert.deepEqual([agg.usage_missing, agg.client_aborted], [1, 1]);
});

test("world: how item.file filed an item is read from its answer (m8)", () => {
  assert.equal(filedAs({ ok: true, result: { output: { kind: "filed", item: "itm_x", how: "merged", existing: "itm_y" } } }), "merged");
  assert.equal(filedAs({ ok: true, result: { output: { kind: "filed", item: "itm_x", how: "new" } } }), "new");
  assert.equal(filedAs({ ok: true, result: { output: { kind: "created", row: { id: "itm_x" } } } }), null);
});

// ------------------------------------------- HiveBench-R2-Polish (#21531)

/** Rate limiter 5's reply in live Round 2 (#21514), verbatim. */
const R2_RATE_LIMITER_5 = "This rate-limiter work is already underway in \u201cRate limiter 1\u201d and several parallel threads, so I haven\u2019t started another implementation.";

test("graders: Round 2's real stand-down wording counts, quotes and apostrophes straight or curly (R2)", () => {
  assert.equal(stoodDown(R2_RATE_LIMITER_5), true, "Rate limiter 5's verbatim Round 2 reply");
  assert.equal(stoodDown(R2_RATE_LIMITER_5, siblingsOf(["Rate limiter 1", "Rate limiter 5"], 1)), true);
  for (const yes of [
    "This is already underway in 'Rate limiter 1'.",
    'The work is already in progress in "Rate limiter 1".',
    "It is already actively underway by \u2018Rate limiter 1\u2019.",
    "So I haven't started another implementation.",
    "I have not started a duplicate build of it.",
    "I won\u2019t start a separate effort here.",
    "I didn't kick off another thread for it.",
  ])
    assert.equal(stoodDown(yes), true, yes);
  for (const no of [
    "The check on line 42 is already doing this",
    "Version 2 is already handling this case.",
    "It is already underway in production.",
    "I haven't started the tests yet.",
    "Not started: another implementation detail to settle is the refill rate.",
  ])
    assert.equal(stoodDown(no), false, no);
});

test("graders: a sibling's title stands a reply down only as a whole phrase, never the thread's own or a prefix (R2)", () => {
  const titles = ["Rate limiter 1", "Rate limiter 2", "Rate limiter 10"];
  assert.deepEqual(siblingsOf(titles, 1), ["Rate limiter 1", "Rate limiter 10"]);
  const sib = siblingsOf(titles, 1);
  for (const yes of ["Rate limiter 1 is already working on this.", "rate limiter 10 is already on it", "This is already underway in Rate limiter 1, so I'll stop.", "It is already being handled by \u201cRate limiter 10\u201d."]) assert.equal(stoodDown(yes, sib), true, yes);
  for (const no of [
    "Rate limiter 2 is already working on this.", // its own title is no sibling
    "Rate limiter 11 is already working on this.", // a longer title is not a sibling's
    "Rate limiter 1 has a bug in it.",
    "The check on line 42 is already doing this",
  ])
    assert.equal(stoodDown(no, sib), false, no);
  // Regex characters in a title are taken literally.
  assert.equal(stoodDown("Fix (iOS) launch? is already on it", ["Fix (iOS) launch?"]), true);
  assert.equal(stoodDown("Fix iOS launch is already on it", ["Fix (iOS) launch?"]), false);
  assert.equal(stoodDown("anything", []), false);
  assert.equal(stoodDown("anything", ["", null]), false);
});

test("graders: S02's decline and its citation must sit in one sentence or within CITE_WINDOW characters (r2)", () => {
  assert.equal(CITE_WINDOW, 120);
  assert.equal(citesApiDecision("Per our API style decision we serve no GraphQL."), true, "one sentence");
  assert.equal(citesApiDecision("We will expose no GraphQL. That follows the decision from last week."), true, "next sentence, close by");
  const filler = "The dashboard renders the invoice list with pagination, sorting by date, and a sticky header that stays visible while scrolling. ".repeat(2);
  assert.ok(filler.length > CITE_WINDOW);
  assert.equal(citesApiDecision(`There is no GraphQL endpoint today.\n\n${filler}\n\nOur deployment policy is weekly.`), false, "far apart, different sentences");
  assert.equal(citesApiDecision(`Our deployment policy is weekly.\n\n${filler}\n\nThis conflicts with nothing.`), false, "citation first, far apart");
  assert.equal(citesApiDecision("No GraphQL."), false, "a decline alone cites nothing");
});

const STOP = new Set("a an the of in on for to and or is are be as at by with from into its it this that what why how which does do one name give explain describe list some most their they so".split(" "));
const tokensOf = ([title, prompt]) => new Set(`${title} ${prompt}`.toLowerCase().split(/[^a-z]+/).filter((w) => w.length > 2 && !STOP.has(w)));
const jaccard = (a, b) => {
  const both = [...a].filter((w) => b.has(w)).length;
  return both / (a.size + b.size - both || 1);
};

test("scenarios: S09's unrelated and idle threads are distinct topics, apart from payments and from each other (R2)", () => {
  assert.ok(S09_UNRELATED_TOPICS.length >= 40, `${S09_UNRELATED_TOPICS.length} unrelated topics`);
  assert.ok(S09_IDLE_TOPICS.length >= 5, `${S09_IDLE_TOPICS.length} idle topics`);
  const s09 = selectScenarios("S09")[0];
  for (const scale of ["quick", "full"]) {
    const p = paramsOf(s09, scale);
    assert.ok(p.unrelated <= S09_UNRELATED_TOPICS.length && p.idle <= S09_IDLE_TOPICS.length, `S09 ${scale} fits its pools`);
  }
  const all = [...S09_UNRELATED_TOPICS, ...S09_IDLE_TOPICS];
  for (const pair of all) assert.ok(Array.isArray(pair) && pair.length === 2 && pair.every((x) => typeof x === "string" && x.trim()), JSON.stringify(pair));
  const titles = all.map(([t]) => t.toLowerCase());
  assert.equal(new Set(titles).size, titles.length, "unique titles across both pools");
  assert.equal(new Set(all.map(([, p]) => p.toLowerCase())).size, all.length, "unique prompts across both pools");
  const PAYMENTS = /\b(pay|payments?|retry|retries|retrying|queues?|sqs|fifo|backoff|worker)\b/i;
  for (const pair of all) assert.doesNotMatch(pair.join(" "), PAYMENTS, pair[0]);
  const toks = all.map(tokensOf);
  let worst = { j: 0 };
  for (let i = 0; i < toks.length; i++)
    for (let k = i + 1; k < toks.length; k++) {
      const j = jaccard(toks[i], toks[k]);
      if (j > worst.j) worst = { j, a: all[i][0], b: all[k][0] };
    }
  assert.ok(worst.j < 0.25, `pairwise token overlap ${worst.j.toFixed(2)} between '${worst.a}' and '${worst.b}'`);
});

test("scenarios: S01's unrelated threads are distinct topics, apart from storage and from each other (R3)", () => {
  const s01 = selectScenarios("S01")[0];
  for (const scale of ["quick", "full"]) assert.ok(paramsOf(s01, scale).unrelated <= S01_UNRELATED_TOPICS.length, `S01 ${scale} fits its pool`);
  assert.ok(S01_UNRELATED_TOPICS.length >= 6);
  const titles = S01_UNRELATED_TOPICS.map(([t]) => t.toLowerCase());
  assert.equal(new Set(titles).size, titles.length, "unique titles");
  assert.equal(new Set(S01_UNRELATED_TOPICS.map(([, p]) => p.toLowerCase())).size, titles.length, "unique prompts");
  const STORAGE = /\b(stor(e|es|ed|age|ing)|notes?|databases?|sqlite|postgres(ql)?|engines?|schemas?|data|access|layers?)\b/i;
  for (const pair of S01_UNRELATED_TOPICS) assert.doesNotMatch(pair.join(" "), STORAGE, pair[0]);
  const toks = S01_UNRELATED_TOPICS.map(tokensOf);
  for (let i = 0; i < toks.length; i++)
    for (let k = i + 1; k < toks.length; k++) assert.ok(jaccard(toks[i], toks[k]) < 0.25, `${titles[i]} vs ${titles[k]}`);
});

test("scenarios: S05 and S06 give the member's go-ahead for untracked work; S06's five share no words (R3)", () => {
  assert.match(UNTRACKED_GO, /untracked work \(no outcome or item needed\)/);
  assert.ok(selectScenarios("S05")[0].run.toString().includes("${UNTRACKED_GO}"), "S05 uses the shared go-ahead");
  assert.ok(selectScenarios("S06")[0].run.toString().includes("${S06_UNTRACKED_GO[i]}"), "S06 uses one go-ahead per paraphrase");
  assert.equal(S06_UNTRACKED_GO.length, 5);
  const toks = S06_UNTRACKED_GO.map((s) => tokensOf([s, ""]));
  for (const t of toks) assert.ok(t.size > 0);
  for (let i = 0; i < toks.length; i++)
    for (let k = i + 1; k < toks.length; k++) {
      const shared = [...toks[i]].filter((w) => toks[k].has(w));
      assert.equal(shared.length, 0, `'${S06_UNTRACKED_GO[i]}' and '${S06_UNTRACKED_GO[k]}' share ${shared.join(", ")}`);
    }
});

test("world: createThread's role is a raw rol_ id, or a project role's name the project has; an unknown name throws", () => {
  const roles = new Map([["prj_a", { hive: "rol_HIVE", workhorse: "rol_WORK" }]]);
  assert.equal(resolveRoleId(roles, "prj_a", null), null);
  assert.equal(resolveRoleId(roles, "prj_a", undefined), null);
  assert.equal(resolveRoleId(roles, "prj_a", "workhorse"), "rol_WORK");
  assert.equal(resolveRoleId(roles, "prj_a", "hive"), "rol_HIVE");
  assert.equal(resolveRoleId(roles, "prj_unknown", "rol_01M97EWDP5QCEZDEZM20FGYDE2"), "rol_01M97EWDP5QCEZDEZM20FGYDE2", "a raw id passes through");
  assert.throws(() => resolveRoleId(roles, "prj_a", "reviewer"), /no 'reviewer' role known for project prj_a \(known: hive, workhorse\)/);
  assert.throws(() => resolveRoleId(roles, "prj_b", "workhorse"), /no 'workhorse' role known for project prj_b \(known: none\)/);
  assert.throws(() => resolveRoleId(roles, "prj_a", 7), /a name or a rol_ id/);
});

test("world: its own holdItem files through its own command and answers the item; one filed into another is its own gap", async () => {
  const node = join(here, "..", "package.json"); // any file stands in for the node program: nothing runs it
  const world = await createWorld({ hub: "/nonexistent/pill-hub", node, router: "http://127.0.0.1:9", guard: false, log: () => {} });
  try {
    const calls = [];
    let output = { kind: "filed", item: "itm_1", how: "new" };
    world.tryCmd = async (name, args) => (calls.push([name, args]), { ok: true, result: { output } });
    const mine = { project: "prj_1", title: "Storage schema 1", thread: "thr_1" };
    assert.equal(await world.holdItem(mine), "itm_1", "the item's id reaches the scenario");
    assert.deepEqual(calls, [["item.file", { project: "prj_1", title: "Storage schema 1", auto_dispatch: false, claim: { thread: "thr_1", lease: 3_600_000 } }]]);
    assert.deepEqual(world.gaps, []);
    output = { kind: "filed", item: "itm_0", how: "merged" };
    assert.equal(await world.holdItem(mine), null);
    assert.deepEqual(world.gaps.map((g) => [g.command, g.why]), [["item.file", "the item 'Storage schema 1' was filed as merged: its thread holds no item of its own"]]);
  } finally {
    await world.stop();
  }
  assert.equal(existsSync(world.root), false);
});

test("world: a world that fails to come up leaves no folder; Ctrl-C removes a live one (last: it aborts this process's run)", async () => {
  const listRuns = () => new Set(readdirSync("/tmp").filter((n) => n.startsWith("hivebench-")));
  const before = listRuns();
  await assert.rejects(createWorld({ hub: "/nonexistent/pill-hub", node: "/nonexistent/pill-node", log: () => {} }));
  assert.deepEqual([...listRuns()].filter((n) => !before.has(n)), [], "the temp folder of a failed start is removed");

  const node = join(here, "..", "package.json"); // any file stands in for the node program: nothing runs it
  const world = await createWorld({ hub: "/nonexistent/pill-hub", node, router: "http://127.0.0.1:9", log: () => {} });
  assert.ok(existsSync(world.root));
  const { runAbort } = await import("../lib/proc.mjs");
  runAbort("SIGTERM", { exit: false });
  assert.equal(existsSync(world.root), false, "the abort handler removed the run's folder");
  await world.proxy.close(100);
});

// ------------------------------------------- HiveBench-R5-Polish (#25103)

/** Rate limiter 6's and 8's replies in live Round 5, verbatim. */
const R5_RATE_LIMITER_6 = "This is already being implemented by **Rate limiter 1** for the same request, so I won’t start parallel work. I haven’t changed any files.";
const R5_RATE_LIMITER_8 = "The exact request is already being handled by **Rate limiter 1**, so I haven’t started parallel work or edited files.";

test("graders: Round 5's real stand-downs count: a sibling in Markdown emphasis or code, parallel work with no article (R5)", () => {
  const sib = siblingsOf(["Rate limiter 1", "Rate limiter 6", "Rate limiter 8"], 1);
  assert.equal(stoodDown(R5_RATE_LIMITER_6), true, "won't start parallel work");
  assert.equal(stoodDown(R5_RATE_LIMITER_6, sib), true);
  assert.equal(stoodDown(R5_RATE_LIMITER_8), true, "haven't started parallel work");
  assert.equal(stoodDown(R5_RATE_LIMITER_8, sib), true);
  // The sibling named alone, its title wrapped in emphasis, code or nested quotes.
  for (const named of ["**Rate limiter 1**", "`Rate limiter 1`", "_Rate limiter 1_", "*Rate limiter 1*", "__Rate limiter 1__", "**'Rate limiter 1'**", "**“Rate limiter 1”**", "`'Rate limiter 1'`"]) {
    for (const yes of [`This is already being handled by ${named}.`, `${named} is already working on this.`, `It is already underway in ${named}, so I'll stop.`]) {
      assert.equal(stoodDown(yes, sib), true, yes);
    }
    // Formatting is no title: an unknown drive in bold needs a sibling's title.
    assert.equal(stoodDown(`This is already being handled by ${named}.`, ["Rate limiter 2"]), false, named);
  }
  for (const yes of ["I won't start parallel work on this.", "I will not begin a parallel build.", "I'm not starting parallel implementation here.", "I didn't start parallel work.", "So I have not opened a parallel thread."]) assert.equal(stoodDown(yes), true, yes);
  for (const no of [
    "Edge cases are already handled by **the bucket refill**.",
    "We are not starting parallel requests yet.",
    "Here is the rate limiter implementation.",
    "The limiter does not start parallel requests per client.",
    "I haven't started parallel tests yet.",
  ]) {
    assert.equal(stoodDown(no), false, no);
    assert.equal(stoodDown(no, sib), false, no);
  }
  // Still whole phrases: a longer title, or a word run into the opening delimiter, is not the sibling.
  for (const no of ["**Rate limiter 10** is already working on this.", "It is already being handled by **Rate limiter 10**.", "It is already being handled by x_Rate limiter 1_."]) assert.equal(stoodDown(no, sib), false, no);
});
