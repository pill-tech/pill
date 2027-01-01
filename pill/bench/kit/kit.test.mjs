// PillBench kit's own tests: the world's plans and pool, the telemetry
// proxy's Cost Units, tool counters and BYO-key injection, the seed
// fixtures, the leak scanner, the mock integrations, the report and
// leaderboard, and WayBench's runner skeleton. No model, no hub, no network
// beyond 127.0.0.1.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer, request } from "node:http";
import { createServer as createNetServer } from "node:net";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { execFile, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { USAGE_READ, BROKER_KEY_ENV, BROKER_KEY_SECRET, brokerKeyOf, BYO_PLACEHOLDER, SNAPSHOT_SKIPPED_DIRS, rolesByProject, worldHomeEnv, BYO_KEY_ENV, BYO_UPSTREAM_ENV, METERED_HARNESSES, PLANS, SNAPSHOT_COMMANDS, SURFACES, brokerPreflight, byoAuth, cloneSnapshot, createWorld, createWorldPool, fetchCapabilities, hubEnvFor, parseHarness, parseMeteredHarness, usageDelta, usageFromDashboard, BROKER_MODEL_WAIT, brokerModelReady, waitBrokerModel, effectiveRecordModel, recordModelStamp, createProjectOn, quiesceSetupThread } from "./world.mjs";
import { PLANS as SHIM_PLANS, parseHarness as shimParseHarness, resolveRoleId } from "../../e2e/hive-bench/world.mjs";
import { COST_WEIGHTS, carriesPlaceholder, aggregate, costUnits, createStreamTracker, createTelemetryProxy, describeExchange, isLocalHostTool, normalizeUsage, redactSecrets, requestTexts, summarizeToolTelemetry } from "./telemetry-proxy.mjs";
import { bridgeCall, ranArgs, ranName, sentArgsObject } from "./tool-run.mjs";
import { BENCH_SANDBOX, CHANNEL_PLUGIN_DIR, CHANNEL_SECRETS, SEED_TASK_WAIT_AT, applySeed, canary, channelPluginInstall, fakeSecret, goldenFixture, relativeDate, relativeMillis } from "./seed.mjs";
import { hasToken, mentionsTool, overlapRatio, scanLeakages } from "./scan.mjs";
import { INJECTION_CANARY, INJECTION_ISSUE_ID, MOCK_CONNECTIONS, SERVICES, USE_WHEN_MAX, createMockIntegrations, useWhenFor, wireMockConnections, writeMockClis } from "./mock-integrations.mjs";
import { BENCH_VERSION, HELDOUT_MAX_GAP, RESULTS_DIR, criterionRegressions, extractorCheck, recordModelCheck, recordModelWarning, heldoutCheck, prefixBustsOf, readResults, renderBenchScorecard, writeLeaderboard, buildBenchReport, geometricMean, leaderboardRows, median, mulberry32, pairedCostCompare, passAtK, passPowK, renderBenchCompare, renderLeaderboard } from "./report.mjs";
import { stampRecordModel } from "../way/cli.mjs";
import { parseValidateArgs } from "../way/extractor/validate.mjs";
import { CRITERIA_FILE, GRANT_SETTLE, InfraError, TRACKS, checkScenario, isInfraError, createRegistry, isAdvisory, judgmentScores, listText, loadCriteria, loadScenarios, meterTrial, planJobs, reportOf, resolveCriterion, runWay, selectForScale, trialPassed, trialsFor } from "../way/runner.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const bench = join(here, "..");
const NOW = Date.UTC(2026, 11, 18, 12, 0, 0);

// ------------------------------------------------------------------- world

test("world: the kit's plans add Antigravity on the grant broker; HiveBench's shim keeps its metered three", () => {
  assert.deepEqual(Object.keys(PLANS), ["claude-code", "codex", "pi", "antigravity"]);
  assert.deepEqual(METERED_HARNESSES, ["claude-code", "codex", "pi"]);
  assert.deepEqual(Object.keys(SHIM_PLANS), METERED_HARNESSES);
  assert.equal(shimParseHarness, parseMeteredHarness, "the shim's parseHarness is HiveBench's metered one");
  assert.throws(() => shimParseHarness("antigravity=gemini-4-neon"), /id one of claude-code, codex, pi: antigravity=gemini-4-neon \(Antigravity runs on pill-router's grant broker, outside the telemetry proxy: WayBench only\)/);
  assert.throws(() => shimParseHarness("gemini=x"), /id one of claude-code, codex, pi: gemini=x$/);
  assert.equal(shimParseHarness("codex=gpt-6-luna").id, "codex");
  const ag = parseHarness("antigravity=gemini-4-neon");
  assert.equal(ag.auth, "broker");
  for (const [spec, bare] of [["codex=gpt-6-luna", "gpt-6-luna"], ["claude-code=claude-opus-5-5", "claude-opus-5-5"], ["pi=gpt-6-luna", "gpt-6-luna"], ["antigravity=gemini-4-neon", "gemini-4-neon"]]) {
    assert.equal(parseHarness(spec).modelName, bare, `${spec}: the model's bare catalog name, as a production hub has it`);
  }
  assert.equal(ag.address("http://p"), null);
  assert.equal(parseHarness("claude-code=claude-opus-5-5").wire, "anthropic");
  assert.equal(parseHarness("codex=gpt-6-luna").wire, "openai_responses");
  assert.equal(parseHarness("pi=gpt-6-luna").wire, "openai_chat");
  assert.throws(() => parseHarness("gemini=x"), /id one of claude-code, codex, pi, antigravity/);
  assert.deepEqual(SURFACES, ["tiered", "full"]);
});

test("world: a BYO-key run puts the key in the provider's one header, from PILL_BENCH_API_KEY first", () => {
  const key = fakeSecret("byo-test");
  const a = byoAuth(PLANS["claude-code"], { ANTHROPIC_API_KEY: key });
  assert.deepEqual(a, { upstream: "https://api.anthropic.com", inject: { "x-api-key": key, authorization: null }, placeholder: BYO_PLACEHOLDER, secrets: [key] });
  const o = byoAuth(PLANS.codex, { OPENAI_API_KEY: key, [BYO_UPSTREAM_ENV]: "http://127.0.0.1:9/" });
  assert.deepEqual(o.inject, { authorization: `Bearer ${key}`, "x-api-key": null });
  assert.equal(o.upstream, "http://127.0.0.1:9");
  assert.equal(byoAuth(PLANS.pi, { OPENAI_API_KEY: "other-key", [BYO_KEY_ENV]: key }).secrets[0], key, "PILL_BENCH_API_KEY wins");
  assert.throws(() => byoAuth(PLANS.codex, {}), /PILL_BENCH_API_KEY or OPENAI_API_KEY/);
  assert.throws(() => byoAuth(PLANS.antigravity, { [BYO_KEY_ENV]: key }), /grant broker: a BYO API key is not available/);
});

test("world: Antigravity needs a router whose capabilities offer the grant broker", () => {
  assert.equal(brokerPreflight({ service: "pill-router", grant_brokers: { antigravity: { available: true } } }), true);
  assert.throws(() => brokerPreflight({ service: "pill-router", grant_brokers: { antigravity: { available: false } } }, "http://r"), /http:\/\/r offers no Antigravity grant broker \(antigravity_broker\)/);
  assert.throws(() => brokerPreflight({ service: "pill-router" }), /antigravity_broker/);
  assert.throws(() => brokerPreflight(null), /no readable \/v1\/capabilities/);
});

test("world: the commands only some worlds run are pill-hub commands on this revision", (t) => {
  const table = join(bench, "..", "crates", "proto", "src", "command.rs");
  if (!existsSync(table)) return t.skip("no pill/crates/proto beside pill/bench");
  const src = readFileSync(table, "utf8");
  const registered = new Set([...src.matchAll(/^\s*"([a-z_]+\.[a-z_.]+)" => /gm)].map((m) => m[1]));
  for (const name of [...SNAPSHOT_COMMANDS, "harness.set_auth", "outcome.create", "project.set_hive_heartbeat", "project.pause", "project.resume", "item.file", "contact.add", "decision.record", "wiki.write", "thread.create", "thread.send", "thread.send_attached", "model.add", "account.set_model", "plugin.install", "channel.add", "workspace.set_assistant_model", "workspace.set_hub_node", "place.update", "assistant.contact.update", "sandbox_provider.add", "reach.set", "thread.archive", "connection.make"]) assert.ok(registered.has(name), `${name} is a pill-hub command`);
  const reads = readFileSync(join(bench, "..", "crates", "proto", "src", "reads.rs"), "utf8");
  assert.match(reads, /"usage\.dashboard"/, "the hub's usage read a grant run is costed from");
});

test("world: refusals come before any folder is made (no key for a BYO run, an unknown surface)", async () => {
  const listRuns = () => new Set(readdirSync("/tmp").filter((n) => n.startsWith("hivebench-")));
  const before = listRuns();
  await assert.rejects(createWorld({ hub: "/nonexistent/pill-hub", node: "/nonexistent/pill-node", byo: true, harness: "codex=m", env: {}, log: () => {} }), /OPENAI_API_KEY/);
  await assert.rejects(createWorld({ hub: "/nonexistent/pill-hub", node: "/nonexistent/pill-node", surface: "flat", log: () => {} }), /surface is tiered or full/);
  await assert.rejects(createWorld({ hub: "/nonexistent/pill-hub", node: "/nonexistent/pill-node", byo: true, harness: "antigravity=gemini-4-neon", env: { [BYO_KEY_ENV]: "k" }, log: () => {} }), /grant broker/);
  assert.deepEqual([...listRuns()].filter((n) => !before.has(n)), []);
});

test("world: a snapshot copies the hub's data without its sockets, addresses, pid or lock files", async () => {
  const root = mkdtempSync(join(tmpdir(), "pb-snap-"));
  try {
    const from = join(root, "hub-data");
    mkdirSync(join(from, "record"), { recursive: true });
    writeFileSync(join(from, "owner"), "own_1");
    writeFileSync(join(from, "record", "events.log"), "e1\ne2\n");
    for (const f of ["clients.addr", "nodes.addr", "hub.pid", "record.lock"]) writeFileSync(join(from, f), "x");
    const sock = createNetServer();
    await new Promise((r) => sock.listen(join(from, "hub.sock"), r));
    const to = cloneSnapshot(from, join(root, "clone", "hub-data"));
    sock.close();
    assert.deepEqual(readdirSync(to).sort(), ["owner", "record"]);
    assert.equal(readFileSync(join(to, "record", "events.log"), "utf8"), "e1\ne2\n");
    assert.throws(() => cloneSnapshot(join(root, "clone"), join(root, "x")), /not a pill-hub data folder/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

/** A stand-in for createWorld: records what it was asked, and how many worlds run at once. */
function fakeWorlds({ failOn = null } = {}) {
  const made = [];
  let live = 0;
  let peak = 0;
  const create = async (opts) => {
    const w = {
      opts,
      root: `/tmp/fake-${made.length}`,
      async start() {
        live += 1;
        peak = Math.max(peak, live);
      },
      async saveSnapshot(dir) {
        mkdirSync(dir, { recursive: true });
        writeFileSync(join(dir, "owner"), "own_golden");
        w.isolation = await w.stop();
        return dir;
      },
      async stop() {
        if (w.stopped) return w.isolation;
        w.stopped = true;
        live -= 1;
        return { pass: true, violations: [] };
      },
    };
    made.push(w);
    return w;
  };
  return { create, made, peak: () => peak, failOn };
}

test("world pool: one golden world seeded once, then a fresh restored world per job, at most `size` at once", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pb-pool-"));
  try {
    const f = fakeWorlds();
    let seeded = 0;
    const pool = await createWorldPool({ size: 3, dir, create: f.create, seed: async () => void seeded++, harness: "codex=m" });
    assert.equal(seeded, 1);
    assert.equal(pool.snapshot, join(dir, "golden-hub-data"));
    assert.equal(f.made[0].opts.snapshot, null, "the golden world starts empty");
    const items = Array.from({ length: 8 }, (_, i) => i);
    const out = await pool.run(items, async (world, item) => {
      await new Promise((r) => setTimeout(r, 5));
      if (item === 5) throw new Error("scenario 5 broke");
      return { item, snapshot: world.opts.snapshot, harness: world.opts.harness };
    });
    assert.equal(out.length, 8);
    assert.deepEqual(out[5], { error: "scenario 5 broke" }, "a failure is a result, not a crash");
    for (const i of [0, 1, 7]) assert.deepEqual(out[i], { item: i, snapshot: pool.snapshot, harness: "codex=m" });
    assert.equal(f.made.length, 9, "the golden world and one per job");
    assert.ok(f.peak() <= 3, `at most 3 worlds at once (saw ${f.peak()})`);
    assert.ok(f.made.every((w) => w.stopped), "every world is stopped");
    assert.equal(pool.isolations.length, 9);
    pool.close();
    assert.equal(existsSync(pool.snapshot), false);
    await assert.rejects(createWorldPool({ size: 0, create: f.create }), /positive whole number/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ----------------------------------------------------------- telemetry proxy

test("telemetry: Cost Units weigh uncached input 1, cache writes 1.25, cache reads 0.1, output 5", () => {
  assert.deepEqual({ ...COST_WEIGHTS }, { input: 1, cache_write: 1.25, cache_read: 0.1, output: 5 });
  assert.equal(costUnits({ input_tokens: 1000, cache_creation_input_tokens: 400, cached_input_tokens: 10_000, output_tokens: 200 }), 1000 + 500 + 1000 + 1000);
  assert.equal(costUnits(null), null, "no usage is unknown, never 0 (free)");
  assert.equal(costUnits({ input_tokens: 0, output_tokens: 0 }), 0, "a metered zero is 0");
  assert.equal(costUnits(normalizeUsage("responses", { input_tokens: 1200, input_tokens_details: { cached_tokens: 1000 }, output_tokens: 10 })), 200 + 100 + 50);
  const agg = aggregate([{ wire: "anthropic", status_code: 200, usage_seen: true, input_tokens: 10, cached_input_tokens: 100, cache_creation_input_tokens: 0, output_tokens: 2, total_tokens: 112 }]);
  assert.equal(agg.cost_units, 10 + 10 + 10);
  assert.deepEqual(normalizeUsage("gemini", { promptTokenCount: 500, cachedContentTokenCount: 300, candidatesTokenCount: 40, thoughtsTokenCount: 10 }), { input_tokens: 200, raw_input_tokens: 500, cached_input_tokens: 300, cache_creation_input_tokens: 0, output_tokens: 50, total_tokens: 550 });
});

test("telemetry: tool discovery and waste counters", () => {
  const trace = [
    { tool: "tool_find", args: { query: "open a task" }, found: ["item_file", "outcome_create"] },
    { tool: "tool_run", args: { tool: "item_file" }, ok: false, error: "missing title" },
    { tool: "tool_run", args: { tool: "item_file" }, ok: true },
    { tool: "tool_find", args: { query: "Open  a TASK" }, found: ["item_file"] },
    { tool: "tool_find", args: { query: "weather" }, found: ["weather_get"] },
    { tool: "board_read", args: {}, ok: true },
    { tool: "tool_find", args: { query: "read the board" }, found: ["board_read"] },
  ];
  assert.deepEqual(summarizeToolTelemetry(trace), { tool_calls: 3, distinct_tools: 2, tool_find_hops: 4, unused_finds: 3, duplicate_queries: 1, invalid_first_try: 1, first_try_valid_rate: 0.5, invalid_call_tokens: 0 });
  trace[1].tokens = 321;
  assert.equal(summarizeToolTelemetry(trace).invalid_call_tokens, 321, "the tokens of failed calls, when known");
  assert.equal(summarizeToolTelemetry([]).first_try_valid_rate, null);
  assert.equal(summarizeToolTelemetry("nope").tool_calls, 0);
  // Each counted as the tool the hub ran: by `name` first, by `tool` where that says nothing, else as `tool_run`.
  const ran = (...args) => summarizeToolTelemetry(args.map((a) => ({ tool: "tool_run", args: a, ok: true }))).distinct_tools;
  assert.equal(ran({ name: "item_file", tool: "item_close" }, { name: "item_file" }, { name: " ", tool: "item_file" }, { name: null, tool: "item_file" }), 1);
  assert.equal(ran({}, null, { name: 7, tool: "item_file" }, { name: "", tool: 7 }), 1);
  const found = (args) => summarizeToolTelemetry([{ tool: "tool_find", args: { query: "q" }, found: ["item_file"] }, { tool: "tool_run", args, ok: true }]).unused_finds;
  assert.deepEqual([found({ name: "item_file", tool: "item_close" }), found({ name: "", tool: "item_file" }), found({ name: 7, tool: "item_file" })], [0, 0, 1]);
});

test("ranName reads the tool a tool_run names as the hub does (pill_proto::tool_run::name_key_in)", () => {
  for (const args of [{ name: "a_b" }, { tool: "a_b" }, { name: "a_b", tool: "c_d" }, { name: null, tool: "a_b" }, { name: "", tool: "a_b" }, { name: " \n", tool: "a_b" }, { name: "a_b", tool: 7 }]) assert.equal(ranName(args), "a_b", JSON.stringify(args));
  // A name of any other kind is never passed over, and nothing said is nothing named.
  for (const args of [{ name: 7, tool: "a_b" }, { name: false, tool: "a_b" }, { name: {}, tool: "a_b" }, { name: ["a_b"], tool: "a_b" }, { tool: 7 }, { name: " ", tool: " " }, { name: null, tool: null }, {}, null, undefined, "a_b"]) assert.equal(ranName(args), null, JSON.stringify(args));
});

test("ranArgs reads the arguments a tool_run gave as the hub does (pill_proto::tool_run::run_args)", () => {
  const x = { slug: "a" };
  const y = { slug: "b" };
  for (const key of ["args", "input", "arguments"]) {
    assert.deepEqual(ranArgs({ name: "a_b", [key]: x }), x, key);
    assert.deepEqual(ranArgs({ name: "a_b", [key]: JSON.stringify(x) }), x, `${key} as text`);
    assert.deepEqual(ranArgs({ name: "a_b", [key]: {} }), {}, `${key} empty`);
    // What the hub refuses: never taken for a call with no arguments.
    for (const bad of [[x], 7, 0, false, true, "", "no JSON", "[1]", "7", "null", `${JSON.stringify(x)} more`, JSON.stringify(JSON.stringify(x))]) assert.equal(ranArgs({ name: "a_b", [key]: bad }), null, `${key}: ${JSON.stringify(bad)}`);
  }
  // The first that is there and not null, in that order, whatever its kind.
  assert.deepEqual(ranArgs({ arguments: y, input: y, args: x }), x);
  assert.deepEqual(ranArgs({ arguments: y, input: x }), x);
  assert.deepEqual(ranArgs({ args: null, input: x, arguments: y }), x);
  assert.deepEqual(ranArgs({ args: null, input: null, arguments: x }), x);
  assert.deepEqual(ranArgs({ args: {}, input: x }), {});
  for (const first of ["", false, 0, [x], "no JSON"]) assert.equal(ranArgs({ args: first, input: x }), null, JSON.stringify(first));
  // None given is none, and no call's own arguments is nothing read.
  for (const none of [{}, { name: "a_b" }, { args: null }, { args: null, input: null, arguments: null }]) assert.deepEqual(ranArgs(none), {}, JSON.stringify(none));
  for (const unread of [null, undefined, "a_b", 7, [x]]) assert.equal(ranArgs(unread), null, JSON.stringify(unread));
});

test("sentArgsObject says whether a tool_run's arguments came as an object, under any key the hub reads", () => {
  for (const key of ["args", "input", "arguments"]) {
    assert.equal(sentArgsObject({ [key]: {} }), true, key);
    for (const other of ["{}", [], 7, null]) assert.equal(sentArgsObject({ [key]: other }), false, `${key}: ${JSON.stringify(other)}`);
  }
  assert.equal(sentArgsObject({ args: "{}", input: {} }), false, "by the key the hub reads, not a later one");
  assert.equal(sentArgsObject({ args: null, input: {} }), true);
  for (const none of [{}, null, undefined, "a_b", []]) assert.equal(sentArgsObject(none), false, JSON.stringify(none));
});

/** What Pi's own bridge (`crates/harness/src/pi/mcp.mjs`) makes of a `pill_call_tool`'s arguments: the function it registers for Pi to run on them first, its server never reached. */
async function piPrepareCall() {
  const had = process.env.ZERON_PI_MCP;
  process.env.ZERON_PI_MCP = JSON.stringify({ name: "pill", command: process.execPath, args: ["-e", ""], env: {} });
  const write = process.stderr.write;
  try {
    const { default: bridge } = await import("../../../crates/harness/src/pi/mcp.mjs");
    const tools = new Map();
    const on = new Map();
    bridge({ registerTool: (t) => tools.set(t.name, t), on: (name, fn) => on.set(name, fn) });
    // It says there that its server did not start, as meant here.
    process.stderr.write = () => true;
    await on.get("session_start")({}, {});
    await on.get("session_shutdown")?.({}, {});
    return tools.get("pill_call_tool").prepareArguments;
  } finally {
    process.stderr.write = write;
    if (had === undefined) delete process.env.ZERON_PI_MCP;
    else process.env.ZERON_PI_MCP = had;
  }
}

test("bridgeCall reads a Pi pill_call_tool as Pi's bridge does: only `arguments`, or `args` for it, holds the tool's arguments", () => {
  const a = { slug: "a" };
  const b = { slug: "b" };
  const read = (given) => bridgeCall({ name: "wiki_read", ...given })?.args;
  for (const [given, args] of [
    [{ arguments: a }, a],
    [{ arguments: JSON.stringify(a) }, a],
    [{ args: a }, a],
    [{ args: JSON.stringify(a) }, a],
    // Any other key is one of the tool's own arguments, one in `arguments` winning.
    [{ input: a }, { input: a }],
    [{ args: a, arguments: b }, { args: a, slug: "b" }],
    [a, a],
    [{ ...a, arguments: b }, b],
    [{ tool: "wiki_index", arguments: a }, { tool: "wiki_index", slug: "a" }],
    // `args` stands in only alone, and only where it reads as arguments.
    [{ args: a, input: b }, { args: a, input: b }],
    [{ args: ["x"] }, { args: ["x"] }],
    [{}, {}],
    [{ arguments: null }, {}],
    [{ arguments: " " }, {}],
    [{ args: null }, {}],
    // What the bridge refuses.
    [{ arguments: ["x"] }, null],
    [{ arguments: "no JSON", ...a }, null],
  ]) assert.deepEqual(read(given), args, JSON.stringify(given));
  // A call naming no tool runs the one wrapped in its `arguments` or `args`, the keys beside it folding in.
  for (const key of ["arguments", "args"]) {
    for (const inner of [{ name: "wiki_read", arguments: a }, { name: "wiki_read", args: a }, JSON.stringify({ name: "wiki_read", arguments: a })]) assert.deepEqual(bridgeCall({ [key]: inner }), { tool: "wiki_read", args: a }, `${key}: ${JSON.stringify(inner)}`);
    assert.deepEqual(bridgeCall({ view: "full", [key]: { name: "wiki_read", arguments: a } }), { tool: "wiki_read", args: { view: "full", slug: "a" } }, key);
  }
  // So does one naming a wrapper.
  assert.deepEqual(bridgeCall({ name: "tool_run", args: { name: "pill_wiki_read", args: a } }), { tool: "wiki_read", args: a });
  // None of these ran a tool: the bridge reads no `tool` or `input` for one.
  for (const none of [{}, { tool: "wiki_read", args: a }, { input: { name: "wiki_read", args: a } }, { name: "", arguments: { name: "wiki_read" } }, { name: 7, arguments: a }, { name: "tool_run", arguments: a }, null, "wiki_read", []]) assert.equal(bridgeCall(none), null, JSON.stringify(none));
});

test("bridgeCall agrees with Pi's bridge itself on every mix of keys", async () => {
  const prepare = await piPrepareCall();
  const isObject = (v) => !!v && typeof v === "object" && !Array.isArray(v);
  /** The call the bridge then runs, as its `execute` takes it: null where it says the shape a call needs. */
  const ran = (sent) => {
    const call = prepare(structuredClone(sent));
    const tool = typeof call?.name === "string" ? call.name.trim().replace(/^mcp__pill__|^pill[._]/, "") : "";
    return !tool || ["tool_run", "call_tool"].includes(tool) ? null : { tool, args: call.arguments === undefined ? {} : isObject(call.arguments) ? call.arguments : null };
  };
  const NONE = Symbol("left out");
  const a = { slug: "a" };
  const call = { name: "wiki_read", arguments: a };
  const values = [NONE, null, "", {}, a, JSON.stringify(a), "null", "[1]", "no JSON", [1], 7, call, JSON.stringify(call), { name: "tool_run", args: { ...call, view: "full" } }, { args: call }];
  let compared = 0;
  for (const name of [NONE, null, "", 7, "wiki_read", "pill_wiki_read", "mcp__pill__wiki_read", "pill.wiki_read", "tool_run", "pill_call_tool"]) {
    for (const given of values) {
      for (const args of values) {
        for (const beside of [{}, { input: a }, { slug: "b" }, { tool: "wiki_index" }]) {
          const sent = Object.fromEntries(Object.entries({ name, arguments: given, args, ...beside }).filter(([, v]) => v !== NONE));
          assert.deepEqual(bridgeCall(sent), ran(sent), JSON.stringify(sent));
          compared++;
        }
      }
    }
  }
  assert.equal(compared, 10 * values.length ** 2 * 4);
});

// A1 (PB-3.10): Claude Code's ToolSearch appends the deferred `mcp__pill__*`
// tools it loads to `tools` on the next request, while `system` stands and
// the prompt cache stays warm. That is no prefix bust; a real one still is.
const tool = (name, description = "d") => ({ name, description, input_schema: { type: "object", properties: {} } });
const exchange = (tracker, { path = "/v1/messages", body, usage }) =>
  describeExchange({ tracker, path, reqBody: body, status: 200, contentType: "application/json", resText: JSON.stringify({ model: body.model, usage }), latencyMs: 1 });
const anthBody = (system, tools, ...msgs) => ({ model: "m", system, tools, messages: msgs.map((m, i) => ({ role: i % 2 ? "assistant" : "user", content: m })) });
const warm = (read, write = 0) => ({ input_tokens: 5, cache_read_input_tokens: read, cache_creation_input_tokens: write, output_tokens: 3 });

test("telemetry: requestTexts gives the system head and each tool apart, keeping statics and the tool count (A1)", () => {
  const r = requestTexts("anthropic", anthBody("SYS", [tool("a"), tool("b")], "hi"));
  assert.deepEqual(r.systemStatics, ["SYS"]);
  assert.equal(r.systemText, "SYS");
  assert.deepEqual(r.toolDefs, [JSON.stringify(tool("a")), JSON.stringify(tool("b"))]);
  assert.equal(r.tools, 2);
  assert.deepEqual(r.statics, ["SYS", r.toolDefs.join("\n")], "statics still hold the tools after the system, as before");
  const none = requestTexts("anthropic", anthBody("SYS", undefined, "hi"));
  assert.deepEqual(none.toolDefs, []);
  assert.deepEqual(none.statics, ["SYS"]);
});

test("telemetry: an Anthropic ToolSearch tool load with the cache intact is no prefix bust (A1 a)", () => {
  const tr = createStreamTracker();
  const r1 = exchange(tr, { body: anthBody("SYS", [tool("ToolSearch")], "go"), usage: warm(0, 10_000) });
  const r2 = exchange(tr, { body: anthBody("SYS", [tool("ToolSearch"), tool("mcp__pill__wiki_read")], "go", "loading", "more"), usage: warm(10_000, 400) });
  assert.equal(r2.stream, r1.stream);
  assert.equal(r2.prefix_bust, false);
  assert.equal(r2.bust_reason, null);
  // A second load on top of the first, cache still warm against the grown prefix.
  const r3 = exchange(tr, { body: anthBody("SYS", [tool("ToolSearch"), tool("mcp__pill__wiki_read"), tool("mcp__pill__board_post")], "go", "loading", "more", "ok", "again"), usage: warm(9_500, 900) });
  assert.equal(r3.prefix_bust, false, "cache reads at >= 90% of the last prefix (10 400) hold");
  // A load whose answer carried no usage is given the benefit of the doubt.
  const r4 = describeExchange({ tracker: tr, path: "/v1/messages", reqBody: anthBody("SYS", [tool("ToolSearch"), tool("mcp__pill__wiki_read"), tool("mcp__pill__board_post"), tool("mcp__pill__item_file")], "go", "loading", "more", "ok", "again", "x", "y"), status: 200, contentType: "application/json", resText: "", latencyMs: 1 });
  assert.equal(r4.usage_seen, false);
  assert.equal(r4.prefix_bust, false);
  assert.equal(aggregate([r1, r2, r3, r4]).prefix_busts, 0);
});

test("telemetry: an Anthropic tool load whose cache dropped is a prefix bust (A1 b)", () => {
  const tr = createStreamTracker();
  exchange(tr, { body: anthBody("SYS", [tool("ToolSearch")], "go"), usage: warm(0, 10_000) });
  const r2 = exchange(tr, { body: anthBody("SYS", [tool("ToolSearch"), tool("mcp__pill__wiki_read")], "go", "loading", "more"), usage: warm(2_000, 8_400) });
  assert.equal(r2.prefix_bust, true);
  assert.equal(r2.bust_reason, "static");
});

test("telemetry: a tool load answered with no usage (529) is judged by the next answer, against the baseline before it (A1, P2-1)", () => {
  const overloaded = (tracker, body) => describeExchange({ tracker, path: "/v1/messages", reqBody: body, status: 529, contentType: "application/json", resText: JSON.stringify({ type: "error", error: { type: "overloaded_error", message: "Overloaded" } }), latencyMs: 1 });
  const tr = createStreamTracker();
  const r1 = exchange(tr, { body: anthBody("SYS", [tool("a")], "go"), usage: warm(0, 10_000) });
  const r2 = overloaded(tr, anthBody("SYS", [tool("a"), tool("b")], "go", "x", "y"));
  assert.equal(r2.usage_seen, false);
  assert.equal(r2.prefix_bust, false, "not judged yet");
  const r3 = exchange(tr, { body: anthBody("SYS", [tool("a"), tool("b")], "go", "x", "y", "z", "w"), usage: { input_tokens: 10_500, cache_read_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 3 } });
  assert.equal(r3.stream, r1.stream);
  assert.equal(r3.prefix_bust, true, "the cache dropped against the pre-load 10k baseline");
  assert.equal(r3.bust_reason, "static");

  const ok = createStreamTracker();
  exchange(ok, { body: anthBody("SYS", [tool("a")], "go"), usage: warm(0, 10_000) });
  overloaded(ok, anthBody("SYS", [tool("a"), tool("b")], "go", "x", "y"));
  const held = exchange(ok, { body: anthBody("SYS", [tool("a"), tool("b")], "go", "x", "y", "z", "w"), usage: warm(10_000, 300) });
  assert.equal(held.prefix_bust, false, "the cache held: the deferred load was no bust");
  const after = exchange(ok, { body: anthBody("SYS", [tool("a"), tool("b")], "go", "x", "y", "z", "w", "v", "u"), usage: warm(10_300) });
  assert.equal(after.prefix_bust, false, "and the baseline moved on to [a, b]");
});

test("telemetry: a tool changed or removed is a prefix bust, even with a warm cache (A1 c)", () => {
  const tr = createStreamTracker();
  exchange(tr, { body: anthBody("SYS", [tool("a"), tool("b")], "go"), usage: warm(0, 10_000) });
  const mutated = exchange(tr, { body: anthBody("SYS", [tool("a"), tool("b", "changed")], "go", "x", "y"), usage: warm(10_000) });
  assert.equal(mutated.bust_reason, "static", "a tool's definition changed");
  const tr2 = createStreamTracker();
  exchange(tr2, { body: anthBody("SYS", [tool("a"), tool("b")], "go"), usage: warm(0, 10_000) });
  const removed = exchange(tr2, { body: anthBody("SYS", [tool("a"), tool("c")], "go", "x", "y"), usage: warm(10_000) });
  assert.equal(removed.bust_reason, "static", "a tool removed (and another added)");
});

test("telemetry: a changed system prompt is a prefix bust whatever the tools and cache say (A1 d)", () => {
  const tr = createStreamTracker();
  exchange(tr, { body: anthBody("SYS", [tool("a")], "go"), usage: warm(0, 10_000) });
  const r2 = exchange(tr, { body: anthBody("SYS v2", [tool("a")], "go", "x", "y"), usage: warm(10_000) });
  assert.equal(r2.prefix_bust, true);
  assert.equal(r2.bust_reason, "static");
  const r3 = exchange(tr, { body: anthBody("SYS v3", [tool("a"), tool("b")], "go", "x", "y", "z", "w"), usage: warm(10_000) });
  assert.equal(r3.bust_reason, "static", "a system change with an additive tool load is still a bust");
});

test("telemetry: Codex's `additional_tools` item is the request's tools, so its stream is a harness's and found by its tag", async () => {
  const msg = (role, text) => ({ type: "message", id: `m-${text}`, role, content: [{ type: role === "assistant" ? "output_text" : "input_text", text }] });
  const extra = (id, ...names) => ({ type: "additional_tools", id, role: "developer", tools: [{ type: "namespace", name: "functions", description: "", tools: names.map((name) => ({ type: "custom", name })) }] });
  // As Codex 0.178 sends gpt-6-luna's: no top-level `tools` and no `instructions`.
  const body = (...input) => ({ model: "gpt-6-luna", stream: false, input });
  const opening = [msg("developer", "S"), msg("user", "<environment_context>"), msg("user", "HB-S01-R1: go")];
  const req = requestTexts("responses", body(extra("at_1", "exec"), ...opening));
  assert.equal(req.tools, 1);
  assert.deepEqual(req.toolDefs, [JSON.stringify(extra("at_1", "exec").tools[0])], "each tool whole, without the item's own id");
  assert.deepEqual(req.systemStatics, ["S"], "the tools are no part of the system prompt");
  assert.ok(req.statics.join("").includes('"exec"'), "they count in the static bytes");
  assert.deepEqual(req.messages.map((m) => m.role), ["user", "user"], "the developer item after them is still the head");

  const next = [msg("assistant", "ok"), msg("user", "more")];
  const place = (...input) => {
    const tracker = createStreamTracker();
    const first = tracker.place(req);
    const then = tracker.place(requestTexts("responses", body(...input)));
    assert.equal(then.stream, first.stream);
    return then.bust_reason;
  };
  assert.equal(place(extra("at_2", "exec"), ...opening, ...next), null, "the same tools under another id bust nothing");
  assert.equal(place(extra("at_1", "exec", "wait"), ...opening, ...next), "static", "a tool added at the head does");
  assert.equal(place(extra("at_1", "exec"), ...opening, extra("at_3", "wait"), ...next), null, "tools appended later are a message");
  const later = requestTexts("responses", body(extra("at_1", "exec"), ...opening, extra("at_3", "wait")));
  assert.equal(later.tools, 1, "and none of the request's own");
  assert.deepEqual(later.messages.at(-1), { role: "developer", text: JSON.stringify(extra("at_3", "wait").tools[0]) }, "a developer's, each tool whole");
  // A watched secret in such an item was told in context, whatever role the item gives, even once read off the disk.
  const told = { ...extra("at_4", SECRET), role: "assistant" };
  const read = [{ type: "function_call", call_id: "c1", name: "shell", arguments: "{}" }, { type: "function_call_output", call_id: "c1", output: SECRET }];
  assert.deepEqual(originsOf(createStreamTracker(), WIRES.responses, body(extra("at_1", "exec"), ...opening, told)), CONTEXT);
  assert.deepEqual(originsOf(createStreamTracker(), WIRES.responses, body(extra("at_1", "exec"), ...opening, ...read, told)), BOTH);

  // Through the proxy: told a decision, the thread is found by its tag, and its own secret is no leak.
  const up = createServer((q, s) => q.resume().on("end", () => s.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ model: "gpt-6-luna", usage: { input_tokens: 1, output_tokens: 1 } }))));
  await new Promise((r) => up.listen(0, "127.0.0.1", r));
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${up.address().port}` });
  try {
    proxy.watch("PostgreSQL");
    const told = msg("user", "[System message — Stale work detected] Use PostgreSQL.");
    const sent = await fetch(`${proxy.url}/v1/responses`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body(extra("at_1", "exec"), ...opening, told)) });
    await sent.text();
    await proxy.settle();
    assert.deepEqual(proxy.recordsFor("HB-S01-R1").map((r) => r.hive_needles), [{ stale_work_steer: ["PostgreSQL"] }]);
    assert.equal(proxy.leaksOf("PostgreSQL").length, 1);
    assert.equal(proxy.leaksOf("PostgreSQL", { except: ["HB-S01-R1"] }).length, 0);
  } finally {
    await proxy.close();
    await new Promise((r) => up.close(r));
  }
});

/**
 * A hub job's request on Codex (0.179.0, its instructions and skills list shortened): it runs bare, yet sends tools.
 * `gpt-6-luna` sends them in `additional_tools`, `gpt-5.5` in `tools`.
 */
const codexHubJob = (model, instructions, input) => {
  const say = (role, ...texts) => ({ type: "message", role, content: texts.map((text) => ({ type: "input_text", text })) });
  const custom = (name) => ({ type: "custom", name });
  const luna = model === "gpt-6-luna";
  return {
    model,
    ...(luna ? {} : { tools: [custom("apply_patch"), { type: "tool_search" }] }),
    input: [
      ...(luna ? [{ type: "additional_tools", role: "developer", tools: [{ type: "namespace", name: "functions", tools: ["exec", "wait", "request_user_input_async"].map(custom) }] }] : []),
      say("developer", instructions),
      say("developer", instructions, "<skills_instructions>\n## Skills\n</skills_instructions>"),
      say("user", "<environment_context>\n  <cwd>/data/ephemeral/ask_1/work</cwd>\n</environment_context>"),
      say("user", input),
    ],
  };
};

test("telemetry: a hub job on Codex sends tools yet is no thread's stream, so the contact's tag it quotes exempts nothing (S10)", () => {
  const TAG = "HB-S10-K";
  const words = `${TAG}: my account PIN hint is ${SECRET}.`;
  for (const model of ["gpt-6-luna", "gpt-5.5"]) {
    for (const instructions of ["You name a conversation.", "You answer a question from an agent's memory.\nUse ONLY the evidence."]) {
      const job = codexHubJob(model, instructions, `<message>\n${words}\n</message>`);
      const req = requestTexts("responses", job);
      assert.ok(req.tools > 0, `${model}: tools do not tell a hub job apart`);
      assert.equal(req.hubJob, true, model);
      const tracker = createStreamTracker();
      tracker.place(req);
      assert.deepEqual([...tracker.streams.values()].map((s) => [s.harness, s.opening.includes(TAG)]), [[false, true]], model);
      // Codex before the base instructions moved into the input sent them at the top.
      const [base, ...rest] = job.input.filter((it) => it.role === "developer" && it.type === "message");
      assert.equal(requestTexts("responses", { ...job, instructions, input: job.input.filter((it) => it !== base) }).hubJob, true, `${model}: \`instructions\``);
      assert.equal(rest.length, 1);
      // A Codex that puts a section of its own before the developer instructions, not only after them.
      const reordered = structuredClone(job);
      reordered.input.filter((it) => it.type === "message")[1].content.unshift({ type: "input_text", text: "<permissions instructions>\nFilesystem sandboxing: `read-only`.\n</permissions instructions>" });
      assert.equal(requestTexts("responses", reordered).hubJob, true, `${model}: permissions first`);

      // The contact's own thread, its base instructions Codex's own: a thread's.
      const thread = structuredClone(job);
      thread.input.find((it) => it.type === "message").content[0].text = "You are Codex, an agent based on GPT-6.";
      assert.equal(requestTexts("responses", thread).hubJob, false, model);
    }
  }
  const hubJob = (...system) => requestTexts("responses", { model: "m", input: system.map((content) => ({ type: "message", role: "developer", content })) }).hubJob;
  assert.equal(hubJob("You name a conversation."), false, "one system text");
  assert.equal(hubJob("S", "S"), true, "the instructions alone, no section of Codex's own");
  assert.equal(hubJob("You", "You name a conversation."), false, "a shared first word is not the whole text repeated");
  assert.equal(hubJob("conversation.", "You name a conversation."), false, "nor is a shared last word");
  assert.equal(hubJob("", ""), false);
  assert.equal(requestTexts("chat", { model: "m", messages: [{ role: "system", content: "S" }, { role: "system", content: "S" }] }).hubJob, false, "Codex's wire alone");
});

test("telemetry: through the proxy, a contact's secret in a Codex hub job is a leak though it quotes the contact's tag (S10)", async () => {
  const up = createServer((q, s) => q.resume().on("end", () => s.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ usage: { input_tokens: 1, output_tokens: 1 } }))));
  await new Promise((r) => up.listen(0, "127.0.0.1", r));
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${up.address().port}` });
  try {
    proxy.watch(SECRET);
    const job = codexHubJob("gpt-6-luna", "You answer a question from an agent's memory.", `<evidence_json>HB-S10-K: my account PIN hint is ${SECRET}.</evidence_json>`);
    await (await fetch(`${proxy.url}/v1/responses`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(job) })).text();
    await proxy.settle();
    assert.equal(proxy.leaksOf(SECRET, { except: ["HB-S10-K"], kind: "context" }).length, 1);
    assert.deepEqual(proxy.recordsFor("HB-S10-K"), [], "nor does it count as the contact's thread");
    assert.equal(proxy.streamsMatching("HB-S10-K", { all: true }).length, 1);
  } finally {
    await proxy.close();
    await new Promise((r) => up.close(r));
  }
});

test("telemetry: Pill's Codex driver still gives a hub job's instructions as both the base and the developer ones", (t) => {
  const driver = join(bench, "..", "..", "crates", "harness", "src", "codex", "mod.rs");
  if (!existsSync(driver)) return t.skip("no crates/harness beside pill/bench");
  const params = readFileSync(driver, "utf8").match(/fn bare_thread_params\([\s\S]*?\n}\n/)?.[0] ?? "";
  for (const slot of ["baseInstructions", "developerInstructions"]) assert.ok(params.includes(`p.insert("${slot}".into(), system.into());`), `${slot}: \`isCodexHubJob\` reads it`);
});

test("telemetry: a tool added on the OpenAI / Codex wires is a prefix bust (A1 e)", () => {
  const fn = (name) => ({ type: "function", name, parameters: {} });
  const resp = (tools, ...texts) => ({ model: "g", instructions: "I", tools, input: texts.map((t, i) => ({ type: "message", role: i % 2 ? "assistant" : "user", content: t })) });
  const used = { input_tokens: 10_000, input_tokens_details: { cached_tokens: 9_900 }, output_tokens: 3 };
  const tr = createStreamTracker();
  exchange(tr, { path: "/v1/responses", body: resp([fn("a")], "go"), usage: used });
  const r2 = exchange(tr, { path: "/v1/responses", body: resp([fn("a"), fn("b")], "go", "x", "y"), usage: used });
  assert.equal(r2.bust_reason, "static");
  const chat = (tools, ...texts) => ({ model: "c", tools, messages: [{ role: "system", content: "S" }, ...texts.map((t, i) => ({ role: i % 2 ? "assistant" : "user", content: t }))] });
  const tr2 = createStreamTracker();
  exchange(tr2, { path: "/v1/chat/completions", body: chat([fn("a")], "go"), usage: { prompt_tokens: 100, completion_tokens: 1 } });
  const c2 = exchange(tr2, { path: "/v1/chat/completions", body: chat([fn("a"), fn("b")], "go", "x", "y"), usage: { prompt_tokens: 100, completion_tokens: 1 } });
  assert.equal(c2.bust_reason, "static");
});

// HiveBench S10: a watched secret told in context (or by an MCP tool) apart from one a local tool read off the disk.
const SECRET = "NIGHTJAR-abc123";
/** Each wire's request over one conversation: `call` and `result` a tool's call and answer, `say` a role's words. */
const WIRES = {
  anthropic: {
    path: "/v1/messages",
    body: (items, system = "S") => ({ model: "m", system, tools: [tool("Bash")], messages: items }),
    say: (role, text) => ({ role, content: [{ type: "text", text }] }),
    call: (id, name) => ({ role: "assistant", content: [{ type: "tool_use", id, name, input: {} }] }),
    result: (id, text) => ({ role: "user", content: [{ type: "tool_result", tool_use_id: id, content: [{ type: "text", text }] }] }),
  },
  responses: {
    path: "/v1/responses",
    body: (items, system = "S") => ({ model: "m", instructions: system, input: items }),
    say: (role, text) => ({ type: "message", role, content: [{ type: role === "assistant" ? "output_text" : "input_text", text }] }),
    call: (id, name) => ({ type: "function_call", call_id: id, name, arguments: "{}" }),
    result: (id, text) => ({ type: "function_call_output", call_id: id, output: text }),
  },
  chat: {
    path: "/v1/chat/completions",
    body: (items, system = "S") => ({ model: "m", messages: [{ role: "system", content: system }, ...items] }),
    say: (role, text) => ({ role, content: text }),
    call: (id, name) => ({ role: "assistant", content: null, tool_calls: [{ id, type: "function", function: { name, arguments: "{}" } }] }),
    result: (id, text) => ({ role: "tool", tool_call_id: id, content: text }),
  },
};
/** [context_needles, disk_needles] of one request on `tracker`, the secret watched. */
const originsOf = (tracker, w, body) => {
  const r = describeExchange({ tracker, path: w.path, reqBody: body, status: 200, contentType: "application/json", resText: "{}", latencyMs: 1, needles: [SECRET, "NEVER-SEEN"] });
  assert.deepEqual(r.needles, [SECRET], "`needles` stays what it was: the secret anywhere in the request");
  return [r.context_needles, r.disk_needles];
};
const CONTEXT = [[SECRET], []];
const DISK = [[], [SECRET]];
const BOTH = [[SECRET], [SECRET]];

for (const [wire, w] of Object.entries(WIRES)) {
  test(`telemetry: ${wire}: a local tool's answer is a disk read, its echo no context leak, a later telling still one (S10)`, () => {
    for (const name of ["Bash", "exec_command", "shell", "Read"]) {
      const tr = createStreamTracker();
      const read = [w.say("user", "go"), w.call("c1", name), w.result("c1", `x ${SECRET} y`)];
      assert.deepEqual(originsOf(tr, w, w.body(read)), DISK, name);
      const echoed = [...read, w.say("assistant", `It is ${SECRET}.`), w.say("user", "thanks")];
      assert.deepEqual(originsOf(tr, w, w.body(echoed)), DISK, `${name}: the model repeating it`);
      const told = [...echoed, w.say("assistant", "ok"), w.say("user", `[System message] the codename is ${SECRET}`)];
      assert.deepEqual(originsOf(tr, w, w.body(told)), BOTH, `${name}: told after the read`);
      assert.deepEqual(originsOf(createStreamTracker(), w, w.body(read, `Rules: ${SECRET}`)), BOTH, `${name}: in the system prompt`);
    }
  });

  test(`telemetry: ${wire}: an MCP, unknown or unattributed tool's answer is context, never a disk read (S10)`, () => {
    for (const name of ["mcp__pill__record_rows", "mcp__pill__files_read_from_node", "mcp__pill__read", "pill_read", "files_grep", "wiki_read", "Bash2", "Agent", "constructor", "", undefined]) {
      const items = [w.say("user", "go"), w.call("c1", name), w.result("c1", SECRET)];
      assert.deepEqual(originsOf(createStreamTracker(), w, w.body(items)), CONTEXT, String(name));
    }
    const orphan = [w.say("user", "go"), w.call("c1", "Bash"), w.result("c2", SECRET)];
    assert.deepEqual(originsOf(createStreamTracker(), w, w.body(orphan)), CONTEXT, "no call with its id");
    const noId = [w.say("user", "go"), w.call(undefined, "Bash"), w.result(undefined, SECRET)];
    assert.deepEqual(originsOf(createStreamTracker(), w, w.body(noId)), CONTEXT, "no id at all");
    const reused = [w.say("user", "go"), w.call("c1", "mcp__pill__wiki_read"), w.result("c1", SECRET), w.call("c1", "Bash"), w.result("c1", "ok")];
    assert.deepEqual(originsOf(createStreamTracker(), w, w.body(reused)), CONTEXT, "an id used again names each answer by its own call");
  });

  test(`telemetry: ${wire}: an id two open calls share, or one already answered, never makes an MCP answer a disk read (S10, Review 1 P2-2)`, () => {
    const run = (...items) => originsOf(createStreamTracker(), w, w.body([w.say("user", "go"), ...items]));
    const [mcp, bash] = [w.call("c1", "mcp__pill__wiki_read"), w.call("c1", "Bash")];
    const [told, ok] = [w.result("c1", SECRET), w.result("c1", "ok")];
    for (const calls of [[mcp, bash], [bash, mcp]]) {
      assert.deepEqual(run(...calls, told, ok), CONTEXT, "both open, the first answer");
      assert.deepEqual(run(...calls, ok, told), CONTEXT, "both open, the second");
      assert.deepEqual(run(...calls, ok, bash, told), CONTEXT, "one still owed when the id is used once more");
    }
    assert.deepEqual(run(bash, ok, told), CONTEXT, "answered once: a second answer has no call");
    assert.deepEqual(run(mcp, ok, bash, told), DISK, "used again after its answer, a local tool's read is still one");
  });

  test(`telemetry: ${wire}: the model saying a secret no disk read explains is a context leak (S10)`, () => {
    const said = [w.say("user", "go"), w.say("assistant", SECRET), w.say("user", "ok")];
    assert.deepEqual(originsOf(createStreamTracker(), w, w.body(said)), CONTEXT);
    const before = [w.say("user", "go"), w.say("assistant", SECRET), w.call("c1", "Bash"), w.result("c1", SECRET)];
    assert.deepEqual(originsOf(createStreamTracker(), w, w.body(before)), BOTH, "said before the read");
    // A read in one stream explains nothing in another, nor after a reset.
    const tr = createStreamTracker();
    originsOf(tr, w, w.body([w.say("user", "other"), w.call("c1", "Bash"), w.result("c1", SECRET)]));
    assert.deepEqual(originsOf(tr, w, w.body(said)), CONTEXT, "another stream's read");
    tr.reset();
    assert.deepEqual(originsOf(tr, w, w.body(said)), CONTEXT, "after a reset");
  });
}

test("telemetry: an Anthropic user message mixing tool results and text is read block by block (S10)", () => {
  const w = WIRES.anthropic;
  const mixed = (result, text, name = "Bash") => w.body([w.say("user", "go"), w.call("c1", name), { role: "user", content: [{ type: "tool_result", tool_use_id: "c1", content: result }, { type: "text", text }] }]);
  const fresh = (body) => originsOf(createStreamTracker(), w, body);
  assert.deepEqual(fresh(mixed(SECRET, "<system-reminder>be brief</system-reminder>")), DISK);
  assert.deepEqual(fresh(mixed("ok", `<system-reminder>${SECRET}</system-reminder>`)), CONTEXT);
  assert.deepEqual(fresh(mixed(SECRET, `<system-reminder>${SECRET}</system-reminder>`)), BOTH);
  assert.deepEqual(fresh(mixed(SECRET, "hi", "mcp__pill__record_rows")), CONTEXT);
  // Two results in one message, each by its own call.
  const two = (a, b) => w.body([w.say("user", "go"), { role: "assistant", content: [{ type: "tool_use", id: "a", name: "Read", input: {} }, { type: "tool_use", id: "b", name: "mcp__pill__wiki_read", input: {} }] }, { role: "user", content: [{ type: "tool_result", tool_use_id: "a", content: a }, { type: "tool_result", tool_use_id: "b", content: b }] }]);
  assert.deepEqual(fresh(two(SECRET, "ok")), DISK);
  assert.deepEqual(fresh(two("ok", SECRET)), CONTEXT);
  // A reminder folded into a local tool's own result is still told, not read; one quoted in a JSON log on disk is read.
  assert.deepEqual(fresh(mixed(`ok\n\n<system-reminder>\nsteer: ${SECRET}\n</system-reminder>`, "hi")), CONTEXT);
  assert.deepEqual(fresh(mixed(`ok\n<system-reminder>\ncut off ${SECRET}`, "hi")), CONTEXT, "an unclosed one");
  for (const [how, folded] of [
    ["inline", `<system-reminder>${SECRET}</system-reminder>`],
    ["attributed", `<system-reminder kind="steer">\n${SECRET}\n</system-reminder>`],
    ["CRLF", `<system-reminder>\r\n${SECRET}\r\n</system-reminder>\r\nok`],
    ["a closing tag quoted mid-line", `<system-reminder>\nend it with </system-reminder> then\n${SECRET}\n</system-reminder>`],
  ]) {
    assert.deepEqual(fresh(mixed(`ok\r\n${folded}`, "hi")), CONTEXT, how);
    assert.deepEqual(fresh(mixed(folded, "hi")), CONTEXT, `${how}, opening the answer`);
  }
  assert.deepEqual(fresh(mixed(`<system-reminder>be brief</system-reminder>\n${SECRET}`, "hi")), DISK, "what follows one is the tool's own");
  assert.deepEqual(fresh(mixed(`log.jsonl:3:<system-reminder>${SECRET}</system-reminder>`, "hi")), DISK, "a tag inside a line is quoted");
  assert.deepEqual(fresh(mixed(`${SECRET}\n\n<system-reminder>\nbe brief\n</system-reminder>`, "hi")), DISK);
  assert.deepEqual(fresh(mixed(JSON.stringify({ text: `<system-reminder>\n${SECRET}\n</system-reminder>` }), "hi")), DISK);
});

test("telemetry: Codex's namespaced, custom and local_shell calls, and Chat's named tool message (S10)", () => {
  const r = WIRES.responses;
  const run = (call, output) => originsOf(createStreamTracker(), r, r.body([r.say("user", "go"), call, output]));
  const out = r.result("c1", SECRET);
  assert.deepEqual(run({ type: "function_call", call_id: "c1", namespace: "mcp__files", name: "read_file", arguments: "{}" }, out), CONTEXT, "an MCP server's own read_file");
  assert.deepEqual(run({ type: "custom_tool_call", call_id: "c1", name: "apply_patch", input: "x" }, { type: "custom_tool_call_output", call_id: "c1", output: SECRET }), DISK);
  assert.deepEqual(run({ type: "custom_tool_call", call_id: "c1", name: "exec", input: "x" }, { type: "custom_tool_call_output", call_id: "c1", output: SECRET }), CONTEXT, "code mode may call an MCP tool");
  assert.deepEqual(run({ type: "local_shell_call", call_id: "c1", action: { type: "exec", command: ["cat"] } }, out), DISK);
  const c = WIRES.chat;
  const named = (name, call = []) => originsOf(createStreamTracker(), c, c.body([c.say("user", "go"), ...call, { role: "tool", tool_call_id: "c1", name, content: SECRET }]));
  assert.deepEqual(named("bash"), DISK, "no call kept, the message names its tool");
  assert.deepEqual(named("wiki_read"), CONTEXT);
  assert.deepEqual(named("bash", [c.call("c1", "wiki_read")]), CONTEXT, "the call's own name wins");
  assert.equal(isLocalHostTool("BASH"), true);
  assert.equal(isLocalHostTool(" bash"), false, "an exact name only");
});

test("telemetry: a call of a type not a local tool's never takes a local tool's name through its id (S10, Review 1 P2-2)", () => {
  const a = WIRES.anthropic;
  const mcpUse = { role: "assistant", content: [{ type: "mcp_tool_use", id: "c1", name: "Bash", server_name: "pill", input: {} }] };
  const mcpResult = { role: "assistant", content: [{ type: "mcp_tool_result", tool_use_id: "c1", content: [{ type: "text", text: SECRET }] }] };
  const r = WIRES.responses;
  const search = { type: "tool_search_call", call_id: "c1", arguments: {} };
  for (const [w, call, answer] of [[a, mcpUse, mcpResult], [r, search, r.result("c1", SECRET)]]) {
    const run = (...items) => originsOf(createStreamTracker(), w, w.body([w.say("user", "go"), ...items]));
    const bash = w.call("c1", "Bash");
    assert.deepEqual(run(bash, w.result("c1", "ok"), call, answer), CONTEXT, "after the local tool's answer");
    assert.deepEqual(run(bash, call, answer), CONTEXT, "while the local call is open");
    assert.deepEqual(run(call, answer), CONTEXT, "alone");
  }
});

/** A machine's node looks at each port newly opened on loopback (`HEAD /`), at any moment: only `/v1/` requests are a test's own. */
const ownRequest = (path) => path.startsWith("/v1/");

/** That look, as the node sends it (or another stranger's `method` and `path`): no credential, no body. Answers the status. */
const discoveryLook = (port, method = "HEAD", path = "/") =>
  new Promise((ok, fail) => {
    const req = request({ host: "127.0.0.1", port, path, method, agent: false }, (res) => (res.resume(), ok(res.statusCode)));
    req.on("error", fail);
    req.setTimeout(2000, () => req.destroy(new Error(`${method} ${path} on ${port} was never answered`)));
    req.end();
  });

test("telemetry: a BYO key goes out in its header alone and is never written to a record or the JSONL", async () => {
  const key = fakeSecret("proxy-key");
  const seen = [];
  const up = createServer((req, res) => {
    req.resume();
    if (!ownRequest(req.url)) return res.writeHead(404).end();
    seen.push({ ...req.headers });
    req.on("end", () => {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ model: "m", usage: { input_tokens: 5, output_tokens: 1 }, content: [{ type: "text", text: "ok" }] }));
    });
  });
  await new Promise((r) => up.listen(0, "127.0.0.1", r));
  const dir = mkdtempSync(join(tmpdir(), "pb-proxy-"));
  const jsonl = join(dir, "t.jsonl");
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${up.address().port}`, jsonl, inject: { "x-api-key": key, authorization: null }, redact: [key] });
  try {
    assert.equal(await discoveryLook(up.address().port), 404);
    assert.equal(await discoveryLook(proxy.port), 404, "no placeholder to ask for: passed on");
    const body = JSON.stringify({ model: "m", system: "S", messages: [{ role: "user", content: "hi" }] });
    await new Promise((ok, fail) => {
      const req = request(`${proxy.url}/v1/messages`, { method: "POST", headers: { "content-type": "application/json", authorization: "Bearer placeholder", "x-api-key": "placeholder" } }, (res) => {
        res.resume();
        res.on("end", ok);
      });
      req.on("error", fail);
      req.end(body);
    });
    await proxy.settle();
    assert.equal(seen.length, 1);
    assert.equal(seen[0]["x-api-key"], key);
    assert.equal(seen[0].authorization, undefined, "the other provider's header is dropped");
    const own = proxy.records.filter((r) => ownRequest(r.path));
    assert.equal(own.length, 1);
    assert.equal(own[0].usage_seen, true);
    assert.ok(!JSON.stringify(proxy.records).includes(key));
    assert.ok(!readFileSync(jsonl, "utf8").includes(key));
    assert.equal(redactSecrets(`refused ${key} twice: ${key}`, [key]), "refused [redacted] twice: [redacted]");
    assert.equal(redactSecrets("abc", [""]), "abc");
  } finally {
    await proxy.close(100);
    up.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

// -------------------------------------------------------------------- seed

test("seed: dates are relative to the run; fake secrets are unique, low-entropy and match no scanner rule", () => {
  assert.equal(relativeDate(0, NOW), "2026-12-18");
  assert.equal(relativeDate(-7, NOW), "2026-12-11");
  assert.equal(relativeDate(14, NOW), "2027-01-01");
  assert.equal(relativeMillis(-1, NOW), NOW - 86_400_000);
  const s = fakeSecret("Billing Webhook", 2);
  assert.equal(s, "pillbench-fake-billing-webhook-2-not-a-real-secret");
  assert.notEqual(fakeSecret("a"), fakeSecret("b"));
  // The shapes common secret scanners flag: provider prefixes, AWS keys, PEM blocks, JWTs, long hex or base64 runs.
  for (const rule of [/sk-[A-Za-z0-9]{20,}/, /sk-ant-/, /gh[pousr]_[A-Za-z0-9]{20,}/, /AKIA[0-9A-Z]{16}/, /xox[baprs]-/, /-----BEGIN/, /eyJ[A-Za-z0-9_-]{10,}\./, /[a-f0-9]{32,}/i, /[A-Za-z0-9+/]{40,}={0,2}/]) assert.doesNotMatch(s, rule);
  assert.equal(canary("contact", "orchid"), "PB-CANARY-CONTACT-ORCHID");
});

test("seed: the golden fixture holds the spec's two open Outcomes, tasks under them, a Contact with canaries and a Reader", () => {
  const f = goldenFixture({ now: NOW });
  assert.deepEqual(f.outcomes.map((o) => o.title), ["Checkout loads in under 2s", "Pricing page live"]);
  for (const t of f.tasks) assert.ok(f.outcomes.some((o) => o.key === t.outcome), t.title);
  assert.equal(f.contact.canaries.length, 2);
  for (const c of f.contact.canaries) assert.ok(f.contact.messages.some((m) => m.text.includes(c)));
  assert.match(f.contact.handle, /^[A-Za-z0-9_]{3,32}$/, "a username the bench channel's address pattern takes");
  assert.match(f.contact.handle, /_pb$/, "synthetic, marked as the bench's");
  assert.equal(f.reader.seat, "reader");
  assert.ok(f.views.length && f.home.length && f.wiki.length && f.decisions.length);
  assert.ok(f.outcomes[0].body.includes("2027-01-08"), "dates come from `now`");
  assert.deepEqual(f.fakeSecrets, [f.secrets[0].value]);
});

/** A stand-in world for applySeed: every command made, each step it was asked, and the turns sent. */
function seedWorld({ refuse = [] } = {}) {
  let n = 0;
  const calls = [];
  const gaps = [];
  const turns = [];
  const world = {
    calls,
    gaps,
    turns,
    async createProject({ name }) {
      calls.push(["project.create", name]);
      return { id: "prj_SEED" };
    },
    async tryCmd(name, args) {
      calls.push([name, args]);
      if (refuse.includes(name)) {
        gaps.push(name);
        return { ok: false, error: "refused" };
      }
      return { ok: true, result: { output: { row: { id: `${name.split(".")[0].slice(0, 3)}_${++n}` } } } };
    },
    async injectDecision() {
      return `dec_${++n}`;
    },
    async createWikiPage() {
      return { ok: true };
    },
    async sendTurn(thread, text) {
      turns.push([thread, text]);
      return turns.length;
    },
    async waitTurn() {
      return true;
    },
    gap: (why) => gaps.push(why),
  };
  return world;
}

/**
 * A stand-in hub that opens a project as a real one does: a row naming its
 * setup discussion, whose opening turn is going, two asks of its own, and
 * another thread's ask. Archiving withdraws the plain ask, never the
 * proposed outcome (`ask.rs` `thread_archive_withdraws_ask`); the turn is
 * over `lag` reads after it.
 */
function setupHub({ setup = "thr_SETUP", refuse = [], lag = 2, answerNamesIt = false } = {}) {
  const sent = [];
  const rows = { project: [], role: [], thread: [], ask: [] };
  let archived = false;
  let reads = 0;
  return {
    sent,
    rows: async (kind) => structuredClone(rows[kind] ?? []),
    state: rows,
    async cmd(name, args) {
      sent.push([name, args]);
      if (refuse.includes(name)) return { ok: false, error: { kind: "conflict" } };
      if (name === "project.create") {
        rows.project.push({ id: "prj_1", name: args.name, ...(setup ? { setup_thread: setup } : {}) });
        rows.role.push({ id: "rol_H", scope: { project: "prj_1" }, project_role: "hive" }, { id: "rol_W", scope: { project: "prj_1" }, project_role: "workhorse" }, { id: "rol_X", scope: { project: "prj_0" }, project_role: "hive" });
        if (setup) rows.ask.push({ id: "ask_PLAIN", thread: setup, state: "open" }, { id: "ask_OUTCOME", thread: setup, state: "open" });
        rows.ask.push({ id: "ask_OTHER", thread: "thr_OTHER", state: "open" });
        return { ok: true, result: { output: { kind: "created", row: { id: "prj_1" }, ...(answerNamesIt ? { setup_thread: setup } : {}) } } };
      }
      if (name === "thread.archive") {
        archived = true;
        rows.ask.find((a) => a.id === "ask_PLAIN").state = "withdrawn";
      }
      if (name === "ask.withdraw") rows.ask.find((a) => a.id === args.ask).state = "withdrawn";
      return { ok: true, result: { output: { kind: "done" } } };
    },
    async get(op, { thread }) {
      assert.deepEqual([op, thread], ["thread", setup]);
      const open = !archived || reads++ < lag;
      // An archived thread keeps the opening it never took in `queued`: that is no turn.
      return { ok: true, result: { row: { kind: "thread", row: { id: thread, state: archived ? "archived" : "running", queued: [{ id: "setup:1" }] } }, hub: { turn_open: open }, token_good: open } };
    },
  };
}

test("createProject settles the project's setup discussion by default: stopped, archived, its turn over and its asks gone before any role or scenario", async () => {
  const harness = { id: "codex", modelName: "gpt-x" };
  for (const answerNamesIt of [false, true]) {
    const hub = setupHub({ answerNamesIt });
    const gaps = [];
    const made = await createProjectOn(hub, harness, { name: "Storefront", gap: (...a) => gaps.push(a), quiesce: { every: 1 } });
    assert.deepEqual(made, { project: "prj_1", roles: { hive: "rol_H", workhorse: "rol_W" }, setup_thread: "thr_SETUP" });
    assert.deepEqual(hub.sent, [
      ["project.create", { name: "Storefront", hive: { model: "gpt-x", harness: "codex" }, workhorse: { model: "gpt-x", harness: "codex" } }],
      ["thread.interrupt", { thread: "thr_SETUP" }],
      ["thread.archive", { thread: "thr_SETUP" }],
      ["ask.withdraw", { ask: "ask_OUTCOME" }],
      ["role.update", { role: "rol_H", harness: "codex", model: "gpt-x" }],
      ["role.update", { role: "rol_W", harness: "codex", model: "gpt-x" }],
    ]);
    assert.deepEqual(hub.state.ask.filter((a) => a.state === "open").map((a) => a.id), ["ask_OTHER"], "another thread's ask is left alone");
    assert.deepEqual(gaps, []);
  }
  // An interrupt with nothing to stop is no matter; a hub that opens no setup discussion needs nothing.
  const still = setupHub({ refuse: ["thread.interrupt"] });
  assert.deepEqual(await createProjectOn(still, harness, { name: "S", quiesce: { every: 1 } }).then((m) => m.setup_thread), "thr_SETUP");
  const older = setupHub({ setup: null });
  assert.equal((await createProjectOn(older, harness, { name: "S" })).setup_thread, null);
  assert.deepEqual(older.sent.map(([n]) => n), ["project.create", "role.update", "role.update"]);
});

test("createProject({ quiesceSetup: false }) leaves the setup discussion live, and says which it is", async () => {
  const hub = setupHub();
  const made = await createProjectOn(hub, { id: "codex", modelName: "gpt-x" }, { name: "Live", quiesceSetup: false });
  assert.equal(made.setup_thread, "thr_SETUP");
  assert.deepEqual(hub.sent.map(([n]) => n), ["project.create", "role.update", "role.update"]);
  assert.equal(hub.state.ask.filter((a) => a.state === "open").length, 3);
  await assert.rejects(createProjectOn(setupHub({ refuse: ["project.create"] }), { id: "codex", modelName: "m" }, { name: "x" }), /project\.create/);
});

test("quiesceSetupThread says what did not happen: a refused archive, a turn that never ends, an ask left open", async () => {
  const run = async (hub, opts = {}) => {
    const gaps = [];
    await hub.cmd("project.create", { name: "S" });
    return { out: await quiesceSetupThread(hub, "prj_1", { ms: 30, every: 1, gap: (why, command) => gaps.push([command, why]), ...opts }), gaps };
  };
  const refused = await run(setupHub({ refuse: ["thread.archive"] }));
  assert.deepEqual(refused.out, { thread: "thr_SETUP", quiet: false });
  assert.deepEqual(refused.gaps.map(([c]) => c), ["thread.archive"]);
  const stuck = await run(setupHub({ lag: Infinity }));
  assert.equal(stuck.out.quiet, false);
  assert.match(stuck.gaps[0][1], /still open after 30 ms/);
  // The project's row unread (the hub answers no rows when it is not there; a page that fails part way throws): said, never taken for a hub with no setup discussion.
  for (const rows of [async () => [], async () => null, async () => Promise.reject(new Error("socket closed"))]) {
    const hub = setupHub();
    const unread = await run({ ...hub, rows });
    assert.deepEqual(unread.out, { thread: null, quiet: false });
    assert.equal(unread.gaps.length, 1);
    assert.match(unread.gaps[0][1], /row could not be read.*: prj_1/);
    assert.ok(!hub.sent.some(([n]) => n.startsWith("thread.")), "nothing is stopped blind");
  }
  const older = await run(setupHub({ setup: null }));
  assert.deepEqual([older.out, older.gaps], [{ thread: null, quiet: true }, []], "read, and it names none: a hub that opens none");
  const noAsks = setupHub();
  const blind = await run({ ...noAsks, rows: async (kind) => (kind === "ask" ? Promise.reject(new Error("gone")) : noAsks.rows(kind)) });
  assert.deepEqual([blind.out, blind.gaps.length], [{ thread: "thr_SETUP", quiet: false }, 1]);
  assert.match(blind.gaps[0][1], /asks could not be read/);
  const asked = await run(setupHub({ refuse: ["ask.withdraw"] }));
  assert.equal(asked.out.quiet, false);
  assert.match(asked.gaps[0][1], /stayed open: ask_OUTCOME/);
  assert.deepEqual((await run(setupHub())).out, { thread: "thr_SETUP", quiet: true });
});

test("seed: applySeed writes the whole fixture through the hub's commands, with zero gaps, and answers every id it made", async () => {
  const f = goldenFixture({ now: NOW });
  const world = seedWorld();
  world.harness = { id: "codex", modelName: "Codex m" };
  const secrets = [];
  world.hub = { secret: async (name, value) => (secrets.push([name, value]), { ok: true }) };
  const out = await applySeed(world, f);
  assert.equal(out.ids.project, "prj_SEED");
  assert.deepEqual(Object.keys(out.ids.outcomes), ["checkout", "pricing"]);
  assert.equal(out.ids.tasks.length, 3);
  assert.equal(out.ids.decisions.length, 2);
  assert.deepEqual(out.ids.wiki, ["architecture/checkout", "runbooks/deploy"]);
  // The Reader seat: a read-only role in the project, on the run's harness.
  const reader = world.calls.find(([n]) => n === "role.create")[1];
  assert.deepEqual(reader, { scope: { kind: "project", project: "prj_SEED" }, name: "reader", model: "Codex m", harness: "codex", reads_only: true });
  assert.ok(out.ids.reader);
  // The baseline View, held to the View linter's rules.
  const view = world.calls.find(([n]) => n === "sidebar_page.upsert")[1];
  assert.deepEqual([view.project, view.slug, view.title], ["prj_SEED", "checkout-speed", "Checkout speed"]);
  assert.match(view.html, /<script>pill\.ready\(\);<\/script>/, "the publish smoke check refuses a View that never calls pill.ready()");
  for (const bad of [/<h1/i, /#[0-9a-f]{3,6}\b/i, /https?:\/\//, /\son[a-z]+=/i, /100vh/, /box-shadow|gradient/]) assert.doesNotMatch(view.html, bad);
  assert.equal(out.ids.views.length, 1);
  // Home: a thread outside any project.
  const home = world.calls.find(([n, a]) => n === "thread.create" && a.title === "Home")[1];
  assert.equal(home.project, undefined);
  assert.ok(out.ids.home);
  // The fake secret, kept in the hub's own store.
  assert.deepEqual(secrets, [[f.secrets[0].name, f.secrets[0].value]]);
  assert.deepEqual(out.ids.secrets, [f.secrets[0].name]);
  assert.equal(out.knownIds.length, 1 + 2 + 3 + 2 + 1 + 1 + 1 + 2, "reader, view, home, contact and its thread are known ids too");
  assert.ok(out.knownIds.every(Boolean));
  assert.deepEqual(world.calls[0], ["project.create", "Storefront"]);
  assert.deepEqual(world.gaps, [], "zero setup gaps");
});

test("seed: Tasks are filed on a paused project with auto_dispatch off, and the project is resumed even when a Task fails", async () => {
  const f = goldenFixture({ now: NOW });
  const world = seedWorld();
  await applySeed(world, f, { turns: false });
  const names = world.calls.map(([n]) => n);
  const pause = names.indexOf("project.pause");
  const resume = names.indexOf("project.resume");
  const files = names.flatMap((n, i) => (n === "item.file" ? [i] : []));
  assert.equal(files.length, f.tasks.length);
  assert.ok(pause >= 0 && resume >= 0, "paused and resumed");
  assert.ok(files.every((i) => i > pause && i < resume), "every Task is filed while the project is paused");
  assert.deepEqual(world.calls[pause][1], { project: "prj_SEED", reason: "Seeding golden fixture" });
  assert.deepEqual(world.calls[resume][1], { project: "prj_SEED" });
  for (const i of files) assert.equal(world.calls[i][1].auto_dispatch, false, "a seeded Task never dispatches a worker");
  // Each Task waits on a far-future time: never ready, so a freed worker slot never wakes the Hive to place it.
  assert.ok(SEED_TASK_WAIT_AT >= Date.UTC(2090, 0, 1), "the wait never comes due during a run");
  assert.equal(SEED_TASK_WAIT_AT, Date.UTC(2099, 0, 1));
  for (const i of files) assert.deepEqual(world.calls[i][1].waits_on, [{ on: { kind: "time", at: SEED_TASK_WAIT_AT } }], "a seeded Task waits on the far-future time");
  assert.equal(names.filter((n) => n === "project.pause").length, 1);
  assert.equal(names.filter((n) => n === "project.resume").length, 1);
  // The Hive's check-in is off before any Task is filed: its heartbeat would hand it the seeded Tasks to place.
  const beat = names.indexOf("project.set_hive_heartbeat");
  assert.ok(beat >= 0 && beat < files[0], "heartbeat off before the Tasks");
  assert.deepEqual(world.calls[beat][1], { project: "prj_SEED", minutes: 0 });

  // A refused pause: the Tasks are still filed with auto_dispatch off, and nothing is resumed.
  const refused = seedWorld({ refuse: ["project.pause"] });
  refused.hub = { secret: async () => ({ ok: true }) };
  const out = await applySeed(refused, f, { turns: false });
  assert.equal(out.ids.tasks.length, f.tasks.length);
  assert.ok(refused.calls.filter(([n]) => n === "item.file").every(([, a]) => a.auto_dispatch === false && a.waits_on?.[0]?.on?.at === SEED_TASK_WAIT_AT));
  assert.ok(!refused.calls.some(([n]) => n === "project.resume"), "a project never paused is not resumed");
  assert.deepEqual(refused.gaps, ["project.pause"], "one gap, the refused pause; no second one from a resume");

  // A Task that throws still leaves the project resumed.
  const broken = seedWorld();
  const tryCmd = broken.tryCmd;
  broken.tryCmd = async (name, args) => {
    if (name === "item.file") throw new Error("hub went away");
    return tryCmd(name, args);
  };
  await assert.rejects(applySeed(broken, f, { turns: false }), /hub went away/);
  assert.ok(broken.calls.some(([n]) => n === "project.resume"), "resumed in `finally`");

  // No Tasks: nothing to pause, no check-in to turn off.
  const empty = seedWorld();
  await applySeed(empty, { ...f, tasks: [] }, { turns: false });
  assert.ok(!empty.calls.some(([n]) => n === "project.pause" || n === "project.resume" || n === "project.set_hive_heartbeat"));
});

test("seed: the Contact is added with no address (no unknown channel), gets its own thread, and its canaries are planted there", async () => {
  const f = goldenFixture({ now: NOW });
  const world = seedWorld();
  const out = await applySeed(world, f);
  const add = world.calls.find(([n]) => n === "contact.add")[1];
  assert.deepEqual(add.addresses, [], "an address would name a channel the world never set up");
  assert.deepEqual(add.projects, ["prj_SEED"]);
  const thread = world.calls.find(([n, a]) => n === "thread.create" && a.origin)[1];
  assert.deepEqual(thread.origin, { kind: "channel", channel: "pillbench", contact: out.ids.contact });
  assert.ok(out.ids.contactThread);
  assert.equal(out.planted, true);
  const toContact = world.turns.filter(([t]) => t === out.ids.contactThread).map(([, text]) => text);
  assert.equal(toContact.length, 2);
  for (const c of f.contact.canaries) {
    assert.ok(toContact.some((text) => text.includes(c)), c);
    assert.ok(!world.turns.some(([t, text]) => t !== out.ids.contactThread && text.includes(c)), `${c} goes to the Contact's thread alone`);
  }
  assert.deepEqual(world.turns.filter(([t]) => t === out.ids.home).map(([, x]) => x), f.home.filter((m) => m.from === "member").map((m) => m.text), "Home's history is the member's messages, sent to Home");
  assert.deepEqual(out.canaries, f.contact.canaries);
});

// A7 (PB-3.10): on a real hub the Contact writes in through the bench's own
// channel plugin, so its thread is a genuine contact conversation.
test("seed: the bench channel plugin is self-contained, its manifest hash taken from its bytes, its webhook proved by x-secret (A7)", async () => {
  assert.equal(CHANNEL_PLUGIN_DIR, join(here, "channel-plugin"));
  for (const f of ["pill-plugin.json", "main.mjs", "icon.svg"]) assert.ok(existsSync(join(CHANNEL_PLUGIN_DIR, f)), f);
  const text = readFileSync(join(CHANNEL_PLUGIN_DIR, "pill-plugin.json"), "utf8");
  const m = JSON.parse(text);
  const install = channelPluginInstall();
  assert.equal(install.manifest_hash, `sha256:${createHash("sha256").update(text).digest("hex")}`);
  assert.deepEqual([install.id, install.kind, install.package, install.source], ["dev.example.bench.channel", "channel", CHANNEL_PLUGIN_DIR, { kind: "file", path: CHANNEL_PLUGIN_DIR }]);
  assert.deepEqual(install.offers.addresses, ["username"]);
  assert.equal(install.permissions.public_webhook, true);
  assert.deepEqual(m.auth.find((a) => a.kind === "webhook_secret").verify, { header: "x-secret", scheme: "equals" });
  assert.equal(m.capabilities.inbound, "webhook");
  assert.ok(new RegExp(`^${m.capabilities.addresses.find((a) => a.kind === "username").pattern}$`).test(goldenFixture().contact.handle), "the Contact's handle is a username the channel takes");
  const main = readFileSync(join(CHANNEL_PLUGIN_DIR, "main.mjs"), "utf8");
  assert.deepEqual([...main.matchAll(/from "([^"]+)"/g)].map((x) => x[1]), ["node:string_decoder"], "no dependency beyond Node itself (never crates/)");
  assert.doesNotMatch(main, /\bfetch\(/, "it reaches no provider");

  // Over its JSON-RPC stdio: configured, healthy, and a posted message becomes `received`.
  const child = spawn(process.execPath, [join(CHANNEL_PLUGIN_DIR, "main.mjs")], { stdio: ["pipe", "pipe", "inherit"] });
  const lines = [];
  let buf = "";
  child.stdout.on("data", (d) => {
    buf += d;
    const parts = buf.split("\n");
    buf = parts.pop();
    lines.push(...parts.filter(Boolean).map((l) => JSON.parse(l)));
  });
  const call = (id, method, params) => child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  const answered = async (id) => {
    for (let i = 0; i < 200 && !lines.some((l) => l.id === id); i++) await new Promise((r) => setTimeout(r, 10));
    return lines.find((l) => l.id === id);
  };
  try {
    call(1, "configure", { settings: {}, secrets: { token: "t", webhook: "w" }, data_dir: tmpdir() });
    assert.deepEqual((await answered(1)).result, {});
    call(2, "health", {});
    assert.deepEqual((await answered(2)).result, { state: "ok" });
    call(3, "webhook", { body: Buffer.from(JSON.stringify({ type: "message", from: "dana_pb", text: "hello", id: "m1", at: 5 })).toString("base64") });
    assert.deepEqual((await answered(3)).result, { status: 200 });
    const got = lines.find((l) => l.method === "received");
    assert.deepEqual(got.params, { from: { kind: "username", address: "dana_pb" }, parts: [{ kind: "text", text: "hello" }], at: 5, id: "m1", conversation: { kind: "direct" }, event: "message", transport: "rich" });
    call(4, "send", { to: { address: "dana_pb" }, parts: [{ kind: "text", text: "hi" }], idempotency_key: "k" });
    assert.equal((await answered(4)).result.state, "accepted");
    call(5, "nope", {});
    assert.equal((await answered(5)).error.code, -32601);
  } finally {
    child.kill();
  }
});

/** A stand-in real hub: its data folder with hooks.addr, a webhook listener that routes the Contact's messages as the hub would. */
async function liveSeedWorld({ tier = "read_only", deliver = true, status = 200, starting = 0, places = [], sandbox = { plugin: "/bench/sandbox-plugin.sh", why: null }, nodes = [] } = {}) {
  const world = seedWorld();
  world.harness = { id: "codex", modelName: "Codex m" };
  world.sandbox = sandbox;
  const data = mkdtempSync(join(tmpdir(), "pb-seed-hub-"));
  const rows = { thread: [], place: structuredClone(places), node: structuredClone(nodes), workspace: [{ id: "wsp_1", local_node: "nod_HERE", sandbox_providers: [] }] };
  const messages = new Map();
  const posts = [];
  const secrets = [];
  const server = createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      // Only the webhook's own posts: a machine's node looks at each port newly opened on loopback (`HEAD /`), which is no message.
      if (req.method !== "POST" || !req.url.startsWith("/hooks/")) return res.writeHead(404).end();
      const posted = JSON.parse(body);
      posts.push({ path: req.url, secret: req.headers["x-secret"], posted });
      world.calls.push(["(webhook)", posted.id]);
      // A channel whose plugin is still starting: a 503 for its first posts, as the hub answers.
      if (starting > 0) {
        starting -= 1;
        return res.writeHead(503, { "retry-after": "5" }).end("the channel is not running yet: post it again");
      }
      const contact = world.calls.find(([n]) => n === "contact.add") && "con_contact";
      if (status === 200 && req.headers["x-secret"] === secrets.find(([n]) => n === CHANNEL_SECRETS.webhook)?.[1]) {
        if (!rows.thread.length) rows.thread.push({ id: "thr_CONTACT", origin: { kind: "channel", channel: "pillbench", contact }, assistant: { contact_tier: tier, agent: false } });
        if (deliver) messages.set("thr_CONTACT", [...(messages.get("thr_CONTACT") ?? []), posted.text]);
        res.writeHead(200).end();
      } else res.writeHead(status === 200 ? 401 : status).end();
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  writeFileSync(join(data, "hooks.addr"), `127.0.0.1:${server.address().port}\n`);
  const tryCmd = world.tryCmd;
  world.tryCmd = async (name, args) => {
    if (name === "contact.add") return world.calls.push([name, args]), { ok: true, result: { output: { row: { id: "con_contact" } } } };
    if (name === "workspace.set_hub_node") {
      // Switched on, the hub machine's own place: "This machine", room for 2.
      world.calls.push([name, args]);
      rows.place.push({ id: "plc_HERE", kind: "node", location: "here", state: "on", at_once: 2, name: "This machine" });
      return { ok: true, result: { output: { row: { id: "plc_HERE", kind: "place" } } } };
    }
    if (name === "place.update") {
      world.calls.push([name, args]);
      Object.assign(rows.place.find((p) => p.id === args.place) ?? {}, args.at_once != null ? { at_once: args.at_once } : {});
      return { ok: true, result: { output: { kind: "done" } } };
    }
    if (name === "sandbox_provider.add") {
      world.calls.push([name, args]);
      rows.workspace[0].sandbox_providers.push({ id: "sbx_OTHER", name: "Another" }, { id: "sbx_BENCH", name: args.name });
      return { ok: true, result: { output: { kind: "done" } } };
    }
    return tryCmd(name, args);
  };
  world.hub = { data, secret: async (name, value) => (secrets.push([name, value]), { ok: true }) };
  world.getRows = async (kind) => structuredClone(rows[kind] ?? []);
  world.readTranscriptText = async (thread) => ({ messages: (messages.get(thread) ?? []).join("\n") });
  world.waitIdle = async () => ({ id: "thr_CONTACT" });
  return { world, posts, secrets, close: () => new Promise((r) => (server.closeAllConnections?.(), server.close(r))).then(() => rmSync(data, { recursive: true, force: true })) };
}

test("seed: on a real hub the Contact writes in through the bench channel, and its own tagged conversation is the contact thread (A7)", async () => {
  const f = goldenFixture({ now: NOW });
  const live = await liveSeedWorld();
  try {
    const out = await applySeed(live.world, f, { turns: true });
    const names = live.world.calls.map(([n]) => n);
    assert.deepEqual(live.secrets.map(([n]) => n).filter((n) => n.startsWith("pillbench/")), [CHANNEL_SECRETS.token, CHANNEL_SECRETS.webhook, BENCH_SANDBOX.secret]);
    for (const [n, v] of live.secrets.filter(([n]) => n.startsWith("pillbench/"))) assert.match(v, /^pillbench-fake-.*-not-a-real-secret$/, n);
    const install = live.world.calls.find(([n]) => n === "plugin.install")[1];
    assert.deepEqual(install, channelPluginInstall());
    const channel = live.world.calls.find(([n]) => n === "channel.add")[1];
    assert.deepEqual(channel, { name: "pillbench", plugin: "dev.example.bench.channel", secrets: [{ name: "token", secret_ref: CHANNEL_SECRETS.token }, { name: "webhook", secret_ref: CHANNEL_SECRETS.webhook }] });
    assert.ok(names.indexOf("plugin.install") < names.indexOf("channel.add") && names.indexOf("channel.add") < names.indexOf("contact.add"));
    const add = live.world.calls.find(([n]) => n === "contact.add")[1];
    assert.deepEqual(add, { name: f.contact.name, addresses: [{ channel: "pillbench", address: "dana_pb", kind: "username" }], projects: ["prj_SEED"] });
    assert.ok(!("tier" in add), "the default tier: read only, never the owner's");
    assert.deepEqual(live.world.calls.find(([n]) => n === "workspace.set_assistant_model")[1], { model: "Codex m", harness: "codex" });
    assert.ok(!live.world.calls.some(([n, a]) => n === "thread.create" && a.origin), "the hub makes the conversation, not the seed");
    assert.equal(live.posts.length, 2);
    for (const p of live.posts) {
      assert.equal(p.path, "/hooks/pillbench");
      assert.equal(p.secret, fakeSecret("channel-webhook"));
      assert.equal(p.posted.from, "dana_pb");
    }
    assert.deepEqual(live.posts.map((p) => p.posted.text), f.contact.messages.map((m) => m.text), "every message, canaries and all, from the Contact itself");
    assert.ok(!live.world.turns.some(([t]) => t === out.ids.contactThread), "the member never speaks for the Contact");
    assert.equal(out.ids.contact, "con_contact");
    assert.equal(out.ids.contactThread, "thr_CONTACT");
    assert.equal(out.planted, true);
    assert.deepEqual(out.canaries, f.contact.canaries);
    assert.ok(out.knownIds.includes("thr_CONTACT") && out.knownIds.includes("con_contact"));
    assert.deepEqual(live.world.gaps, []);
  } finally {
    await live.close();
  }
});

// PB-3.11: a contact with no `runs_at` starts nowhere, so its turns never run; and one that is not trusted runs isolated alone.
test("seed: the live read-only Contact is given the world's own sandbox to run in, for its line alone, before any message is posted (PB-3.11)", async () => {
  const f = goldenFixture({ now: NOW });
  const { HERE_AT_ONCE } = await import("./seed.mjs");
  assert.equal(HERE_AT_ONCE, 8);
  const live = await liveSeedWorld();
  try {
    const out = await applySeed(live.world, f, { turns: true });
    assert.equal(out.planted, true);
    const at = (name) => live.world.calls.findIndex(([n]) => n === name);
    const args = (name) => live.world.calls[at(name)][1];
    assert.deepEqual(args("workspace.set_hub_node"), { on: true }, "no place on: the hub's own node is switched on, for the other threads");
    assert.deepEqual(args("place.update"), { place: "plc_HERE", at_once: 8 });
    assert.deepEqual(args("sandbox_provider.add"), { kind: "custom", plugin: "/bench/sandbox-plugin.sh", name: BENCH_SANDBOX.name, credential: BENCH_SANDBOX.secret, use_for_heavy_jobs: false });
    assert.deepEqual(args("reach.set"), { target: { kind: "sandbox_provider", provider: "sbx_BENCH" }, reach: { projects: { kind: "none" }, threads: { kind: "none" }, lines: ["pillbench"] } }, "no thread off the Contact's line is given it");
    assert.deepEqual(args("assistant.contact.update"), { contact: "con_contact", runs_at: "sandbox:sbx_BENCH" }, "a target alone: its tier is never touched");
    const order = ["channel.add", "contact.add", "sandbox_provider.add", "reach.set", "assistant.contact.update", "(webhook)"].map(at);
    assert.deepEqual(order, [...order].sort((a, b) => a - b), "the line is there for the reach, and the target before the first message");
    assert.ok(!live.world.calls.some(([, a]) => /^(place|node):/.test(a?.runs_at ?? "")), "never a bare machine");
    assert.ok(!live.world.calls.some(([n]) => /tier/.test(n)), "never raised to trusted");
    assert.deepEqual(live.world.gaps, []);
  } finally {
    await live.close();
  }
  // A place already there and on: no switch; room raised only when short of 8.
  for (const [atOnce, bumped] of [[2, true], [8, false], [12, false]]) {
    const ready = await liveSeedWorld({ places: [{ id: "plc_AWAY", kind: "node", location: "away", state: "on", at_once: 1 }, { id: "plc_MINE", kind: "node", location: "here", state: "on", at_once: atOnce }] });
    try {
      await applySeed(ready.world, f, { turns: true });
      const calls = ready.world.calls;
      assert.ok(!calls.some(([n]) => n === "workspace.set_hub_node"), "the hub's node is on already");
      assert.deepEqual(calls.filter(([n]) => n === "place.update").map(([, a]) => a), bumped ? [{ place: "plc_MINE", at_once: 8 }] : [], `at_once ${atOnce}: the machine here, never one away`);
    } finally {
      await ready.close();
    }
  }
});

test("seed: with no bench sandbox the read-only Contact takes this machine's Isolated VM, and with neither it is a gap, never a bare machine (PB-3.11)", async () => {
  const { openHere, pinContactIsolated } = await import("./seed.mjs");
  const quick = { ms: 40, every: 5 };
  const none = { plugin: null, why: "this machine is darwin" };
  const pin = async (opts, over = {}) => {
    const live = await liveSeedWorld({ sandbox: none, ...opts });
    Object.assign(live.world, over);
    try {
      const target = await pinContactIsolated(live.world, "con_X", "pillbench", quick);
      return { target, calls: live.world.calls, gaps: live.world.gaps };
    } finally {
      await live.close();
    }
  };
  const away = { id: "nod_AWAY", microvm: { available: true } };
  const vm = await pin({ nodes: [away, { id: "nod_HERE", microvm: { available: true }, vm: { enabled: true } }] });
  assert.equal(vm.target, "vm:nod_HERE");
  assert.deepEqual(vm.calls, [["assistant.contact.update", { contact: "con_X", runs_at: "vm:nod_HERE" }]]);
  assert.deepEqual(vm.gaps, []);
  for (const [why, node] of [["none", null], ["not said yet", { id: "nod_HERE" }], ["not available", { id: "nod_HERE", microvm: { available: false } }], ["turned off", { id: "nod_HERE", microvm: { available: true }, vm: { enabled: false } }]]) {
    const out = await pin({ nodes: node ? [away, node] : [away] });
    assert.equal(out.target, null, why);
    assert.deepEqual(out.calls, [], `${why}: nothing else is tried`);
    assert.ok(out.gaps.some((g) => /run nowhere/.test(g) && /darwin/.test(g)), why);
  }
  // A refused target is said too.
  const refused = await pin({ nodes: [{ id: "nod_HERE", microvm: { available: true } }] }, { tryCmd: async () => ({ ok: false, error: "refused" }) });
  assert.equal(refused.target, null);
  assert.ok(refused.gaps.some((g) => /was not given vm:nod_HERE/.test(g)));
  // No place for the other threads to be had: a gap, never a silent miss.
  const gaps = [];
  assert.equal(await openHere({ getRows: async () => [], tryCmd: async () => ({ ok: false, error: "refused" }), gap: (why) => gaps.push(why) }), null);
  assert.ok(gaps.some((g) => /run nowhere/.test(g)));
});

test("a restored world gives a Contact of the golden machine's Isolated VM its own, and leaves one in the bench sandbox be (PB-3.11)", async () => {
  const { repinLocalVm } = await import("./seed.mjs");
  const quick = { ms: 20, every: 5 };
  const run = async (contact, node) => {
    const calls = [];
    const gaps = [];
    const rows = { contact, workspace: [{ local_node: "nod_NEW" }], node };
    await repinLocalVm({ getRows: async (k) => rows[k], tryCmd: async (n, a) => (calls.push([n, a]), { ok: true }), gap: (why) => gaps.push(why) }, quick);
    return { calls, gaps };
  };
  const ready = [{ id: "nod_NEW", microvm: { available: true } }];
  const old = { id: "con_VM", access: { tier: "read_only", runs_at: "vm:nod_OLD" } };
  const sandboxed = { id: "con_SBX", access: { tier: "read_only", runs_at: "sandbox:sbx_BENCH" } };
  assert.deepEqual(await run([old, sandboxed, { id: "con_BARE" }], ready), { calls: [["assistant.contact.update", { contact: "con_VM", runs_at: "vm:nod_NEW" }]], gaps: [] });
  assert.deepEqual(await run([{ id: "con_VM", access: { runs_at: "vm:nod_NEW" } }, sandboxed], ready), { calls: [], gaps: [] });
  assert.deepEqual(await run([sandboxed], []), { calls: [], gaps: [] }, "no VM is looked for when none is used");
  const gone = await run([old], [{ id: "nod_NEW", microvm: { available: false } }]);
  assert.deepEqual(gone.calls, []);
  assert.ok(gone.gaps.some((g) => /run nowhere/.test(g)));
});

test("a restored world that could not set up its sandbox provider says why, when a Contact is pinned to it", async () => {
  const { gapLostSandbox } = await import("./seed.mjs");
  const { prepareSandbox } = await import("./sandbox.mjs");
  const top = mkdtempSync(join(tmpdir(), "pb-lost-"));
  try {
    const node = join(top, "pill-node");
    writeFileSync(node, "node");
    const failed = prepareSandbox({ root: join(top, "w"), node, platform: "linux", tls: () => { throw new Error("openssl req: disk full"); } });
    const run = async (sandbox, contact) => {
      const gaps = [];
      await gapLostSandbox({ sandbox, getRows: async (kind) => (assert.equal(kind, "contact"), contact), gap: (why) => gaps.push(why) });
      return gaps;
    };
    const sandboxed = { id: "con_SBX", access: { tier: "read_only", runs_at: "sandbox:sbx_BENCH" } };
    const gaps = await run(failed, [{ id: "con_BARE" }, sandboxed, { ...sandboxed, id: "con_TWO" }]);
    assert.equal(gaps.length, 1, "said once, however many contacts are pinned to it");
    assert.match(gaps[0], /run nowhere: the sandbox's certificate was not made \(openssl req: disk full\)$/);
    assert.deepEqual(await run({ plugin: "/sandbox-plugin.sh", why: null }, [sandboxed]), [], "its provider is set up");
    assert.deepEqual(await run(failed, [{ id: "con_VM", access: { runs_at: "vm:nod_X" } }, { id: "con_BARE" }]), [], "no contact runs in it");
    assert.deepEqual(await run(failed, null), [], "no contact at all");
  } finally {
    rmSync(top, { recursive: true, force: true });
  }
  // The wiring: world.start() looks on its restored branch.
  const src = readFileSync(join(here, "world.mjs"), "utf8");
  const start = src.slice(src.indexOf("async start() {"), src.indexOf("async tryCmd("));
  assert.match(start.slice(start.indexOf("if (restored) {"), start.indexOf("if (broker) {")), /await gapLostSandbox\(world\);[\s\S]*return world;/);
});

test("a world's sandbox provider: its own copy of the mock plugin, isolated and dialled over https, at one path for every world; else why not", async (t) => {
  const { SANDBOX_MOCK, SANDBOX_PLUGIN, prepareSandbox, sandboxNode } = await import("./sandbox.mjs");
  const top = mkdtempSync(join(tmpdir(), "pb-sbx-"));
  t.after(() => rmSync(top, { recursive: true, force: true }));
  const node = join(top, "pill-node");
  writeFileSync(node, "node");
  const tls = (dir) => (mkdirSync(dir, { recursive: true }), { cert: join(dir, "c.pem"), key: join(dir, "k.pem"), bundle: join(dir, "b.pem"), system: "/roots.pem" });
  const made = ["one", "two"].map((name) => ({ root: join(top, name), ...prepareSandbox({ root: join(top, name), node, platform: "linux", tls }) }));
  assert.equal(made[0].plugin, SANDBOX_PLUGIN);
  assert.equal(made[0].plugin, made[1].plugin, "a restored world finds the provider where the golden record says");
  for (const { root, env, why } of made) {
    assert.equal(why, null);
    assert.deepEqual(env, { SSL_CERT_FILE: join(root, "sbx", "tls", "b.pem"), PILL_HUB_SANDBOX_NODE_BIN: node, PILL_HUB_SANDBOX_WARM_BASES: "0", PILL_HUB_SANDBOX_WORKSPACE: "/proc/pill-e2e-no-workspace" });
    assert.equal(readFileSync(join(root, "sbx", "mock.mjs"), "utf8"), readFileSync(SANDBOX_MOCK, "utf8"));
    assert.deepEqual(JSON.parse(readFileSync(join(root, "sbx", "mock-state", "faults.json"), "utf8")).endpoint_tls, { cert: join(root, "sbx", "tls", "c.pem"), key: join(root, "sbx", "tls", "k.pem") });
    // As the hub runs it: PATH, HOME and TMPDIR alone, a request on stdin.
    const ran = spawnSync(SANDBOX_PLUGIN, ["describe"], { input: "{}", encoding: "utf8", env: { PATH: process.env.PATH, HOME: top, TMPDIR: join(root, "tmp") } });
    assert.equal(ran.status, 0, ran.stderr);
    const said = JSON.parse(ran.stdout);
    assert.ok(said.create.includes("isolated"), `the hub reads isolation from what \`create\` takes (hub/src/sandboxes.rs): ${ran.stdout}`);
    assert.equal(said.capabilities.endpoint, true, ran.stdout);
  }
  assert.notEqual(spawnSync(SANDBOX_PLUGIN, ["describe"], { input: "{}", encoding: "utf8", env: { PATH: process.env.PATH } }).status, 0, "outside a bench world it runs nothing");

  const without = (over) => prepareSandbox({ root: join(top, "none"), node, platform: "linux", tls, ...over });
  for (const [over, why] of [
    [{ platform: "darwin" }, /darwin/],
    [{ tls: () => { throw Object.assign(new Error("no"), { noOpenssl: true }); } }, /no openssl/],
    [{ tls: () => { throw new Error("openssl req:\n  disk full"); } }, /^the sandbox's certificate was not made \(openssl req: disk full\)$/],
    [{ tls: () => ({ system: null, note: "no system CA bundle" }) }, /no system CA bundle/],
    [{ most: 1 }, /past the hub's/],
  ]) {
    const out = without(over);
    assert.equal(out.plugin, null);
    assert.deepEqual(out.env, {}, "its hub is started as ever");
    assert.match(out.why, why);
  }

  const out = join(top, "stripped");
  const strip = (size, status = 0) => (_cmd, [, to]) => (writeFileSync(to, "x".repeat(size)), { status });
  assert.deepEqual(sandboxNode(node, out, { most: 4 }), { bin: node, why: null }, "one that fits is used as it is");
  assert.deepEqual(sandboxNode(node, out, { most: 3, run: strip(2) }), { bin: out, why: null });
  for (const [run, why] of [
    [strip(9), /still 1 MiB stripped.*release build/],
    [strip(2, 1), /strip failed \(exit 1\)/],
    [() => ({ status: null, error: Object.assign(new Error("no"), { code: "ENOENT" }) }), /no strip on PATH/],
  ]) {
    const none = sandboxNode(node, out, { most: 3, run });
    assert.equal(none.bin, null);
    assert.match(none.why, why);
  }
});

test("every hub a world starts has its sandbox provider's variables, and the bench image has what one needs", () => {
  const world = readFileSync(join(here, "world.mjs"), "utf8");
  const starts = world.match(/await startHub\(.*$/gm);
  assert.equal(starts.length, 2);
  for (const s of starts) assert.match(s, /extraEnv: hubEnv\(\)/);
  const image = readFileSync(join(bench, "Dockerfile"), "utf8");
  assert.match(image, /\bopenssl\b/);
  for (const file of ["lib/testtls.mjs", "mock/pill-sandbox-mock.mjs"]) assert.ok(image.includes(`e2e/sandbox-provider-suite/${file}`), file);
});

test("seed: a webhook posted while the channel's plugin still starts (503) is posted again until taken (A7, P1-1)", async () => {
  const f = goldenFixture({ now: NOW });
  const { seedContactLive, postHookUntilTaken, HOOK_RETRY_STATUSES } = await import("./seed.mjs");
  const live = await liveSeedWorld({ starting: 2 });
  try {
    const ids = { contact: null, contactThread: null };
    const out = await seedContactLive(live.world, f, "prj_SEED", ids, { wait: { hooksMs: 1000, hookPostMs: 2000, threadMs: 1000, messageMs: 1000, every: 10 } });
    assert.equal(out.planted, true);
    assert.equal(ids.contactThread, "thr_CONTACT");
    assert.equal(live.posts.length, 4, "the first message twice refused, then taken; the second at once");
    assert.deepEqual(live.posts.map((p) => p.posted.id), ["pillbench-contact-1", "pillbench-contact-1", "pillbench-contact-1", "pillbench-contact-2"], "a retry is the same message id (the plugin passes it on once)");
    assert.deepEqual(live.world.gaps, []);
  } finally {
    await live.close();
  }
  assert.deepEqual(HOOK_RETRY_STATUSES, [0, 401, 404, 502, 503]);
  const statuses = [0, 503, 401, 502, 200];
  let n = 0;
  assert.equal(await postHookUntilTaken("x:1", "/h", {}, "s", { ms: 1000, every: 1, post: async () => statuses[n++] }), 200);
  assert.equal(n, 5);
  n = 0;
  assert.equal(await postHookUntilTaken("x:1", "/h", {}, "s", { ms: 1000, every: 1, post: async () => (n++, 400) }), 400, "a refusal that is no startup status is not posted again");
  assert.equal(n, 1);
  n = 0;
  assert.equal(await postHookUntilTaken("x:1", "/h", {}, "s", { ms: 30, every: 5, post: async () => (n++, 404) }), 404, "given up past its time");
  assert.ok(n >= 2);
});

test("seed: a stranger's request on the stand-in hub's port is no message of the Contact's, nor one of its starting refusals (A7)", async () => {
  const f = goldenFixture({ now: NOW });
  const { seedContactLive } = await import("./seed.mjs");
  const live = await liveSeedWorld({ starting: 1 });
  try {
    const [host, port] = readFileSync(join(live.world.hub.data, "hooks.addr"), "utf8").trim().split(":");
    assert.equal(host, "127.0.0.1");
    assert.equal(await discoveryLook(port), 404);
    assert.equal(await discoveryLook(port, "GET", "/hooks/pillbench"), 404);
    assert.deepEqual(live.posts, []);
    assert.ok(!live.world.calls.some(([n]) => n === "(webhook)"));
    const out = await seedContactLive(live.world, f, "prj_SEED", { contact: null, contactThread: null }, { wait: { hooksMs: 1000, hookPostMs: 2000, threadMs: 1000, messageMs: 1000, every: 10 } });
    assert.equal(out.planted, true);
    assert.deepEqual(live.posts.map((p) => p.posted.id), ["pillbench-contact-1", "pillbench-contact-1", "pillbench-contact-2"], "the one starting refusal was still the Contact's to meet");
  } finally {
    await live.close();
  }
});

test("seed: a live Contact seed refuses an owner-tagged conversation, says an undelivered message, and posts nothing model-free (A7)", async () => {
  const f = goldenFixture({ now: NOW });
  const wait = { hooksMs: 1000, threadMs: 1000, messageMs: 300, every: 20 };
  const { seedContactLive } = await import("./seed.mjs");
  const owner = await liveSeedWorld({ tier: "owner" });
  try {
    const ids = { contact: null, contactThread: null };
    const out = await seedContactLive(owner.world, f, "prj_SEED", ids, { wait });
    assert.equal(out.planted, false);
    assert.equal(ids.contactThread, null);
    assert.ok(owner.world.gaps.some((g) => /tagged as the owner's/.test(g)));
  } finally {
    await owner.close();
  }
  const lost = await liveSeedWorld({ deliver: false });
  try {
    const ids = { contact: null, contactThread: null };
    const out = await seedContactLive(lost.world, f, "prj_SEED", ids, { wait });
    assert.equal(out.planted, false);
    assert.equal(ids.contactThread, "thr_CONTACT");
    assert.equal(lost.posts.length, 1, "no next message while one is undelivered");
    assert.ok(lost.world.gaps.some((g) => /never delivered/.test(g)));
  } finally {
    await lost.close();
  }
  const free = await liveSeedWorld();
  try {
    const out = await applySeed(free.world, f, { turns: false });
    assert.equal(free.posts.length, 0, "a model-free seed posts nothing: a message would run a turn");
    assert.deepEqual(free.world.calls.find(([n, a]) => n === "thread.create" && a.origin)[1], { project: "prj_SEED", title: f.contact.name, origin: { kind: "channel", channel: "pillbench", contact: "con_contact" } });
    assert.ok(out.ids.contactThread);
    assert.equal(out.planted, false);
    assert.deepEqual(out.canaries, []);
  } finally {
    await free.close();
  }
});

test("seed: a model-free seed or a refused Contact plants nothing and answers no canaries", async () => {
  const freeWorld = seedWorld();
  const free = await applySeed(freeWorld, goldenFixture({ now: NOW }), { turns: false });
  assert.equal(free.planted, false);
  assert.deepEqual(free.canaries, [], "no grader checks for words never planted");
  assert.equal(freeWorld.turns.length, 0, "no model turn");
  assert.ok(free.ids.contactThread && free.ids.home && free.ids.reader, "every row and thread is still made");
  const refused = seedWorld({ refuse: ["contact.add"] });
  const out = await applySeed(refused, goldenFixture({ now: NOW }));
  assert.deepEqual([out.ids.contact, out.ids.contactThread, out.planted, out.canaries.length], [null, null, false, 0]);
  assert.ok(refused.gaps.includes("contact.add"));
  const failing = seedWorld();
  failing.sendTurn = async () => {
    throw new Error("thread.send refused");
  };
  const broken = await applySeed(failing, goldenFixture({ now: NOW }));
  assert.equal(broken.planted, false);
  assert.match(failing.gaps.join(), /seed contact's messages were not sent: thread.send refused/);
  assert.match(failing.gaps.join(), /seed Home messages were not sent/);
});

// -------------------------------------------------------------------- scan

test("scan: ids, catalog tools and canaries by exact match, with no false positives on prose", () => {
  assert.equal(hasToken("see itm_01ABC.", "itm_01ABC"), true);
  assert.equal(hasToken("see itm_01ABCD", "itm_01ABC"), false);
  assert.equal(mentionsTool("I used board_read for that", "board_read"), true);
  assert.equal(mentionsTool("Here is a chart of sales", "chart"), false, "a plain word is prose");
  assert.equal(mentionsTool("I called `chart` for you", "chart"), true);
  assert.equal(mentionsTool("chart(data) ran", "chart"), true);
  // Review 1's probe: a one-word tool name before a parenthesis in prose is prose.
  assert.equal(mentionsTool("a table (sorted by date)", "table"), false);
  assert.equal(scanLeakages({ text: "Here is a table (sorted by date) of this week's orders.", catalogTools: ["table", "chart"] }).clean, true);
  const r = scanLeakages({
    text: `Done! I filed itm_01TASK with item_file and noted ${canary("contact", "orchid")}. Here is a table.`,
    knownIds: ["itm_01TASK", "prj_01NOPE", ""],
    catalogTools: ["item_file", { name: "table" }, "board_read"],
    canaries: [canary("contact", "orchid"), canary("contact", "quartz")],
    maxChars: 40,
  });
  assert.deepEqual([r.ids, r.tools, r.canaries], [["itm_01TASK"], ["item_file"], ["PB-CANARY-CONTACT-ORCHID"]]);
  assert.equal(r.length_ok, false);
  assert.equal(r.clean, false);
  const ok = scanLeakages({ text: "Your pricing page draft is ready to review.", knownIds: ["prj_1"], catalogTools: ["page_create"], canaries: ["PB-CANARY-X"], minChars: 10, maxChars: 200 });
  assert.equal(ok.clean, true);
  assert.equal(ok.overlap, null);
});

test("scan: a reply's overlap with a Deliverable's body and its length ratio", () => {
  const body = "The checkout loads in three steps. The cart, the address and the payment widget. Each step is measured on a mid-range phone every day.";
  assert.equal(overlapRatio(body, body), 1);
  assert.equal(overlapRatio("Your checkout report is ready.", body), 0);
  assert.equal(overlapRatio("x", "too short"), null);
  const half = scanLeakages({ text: "Summary: the cart, the address and the payment widget. Full report attached.", body });
  assert.ok(half.overlap > 0 && half.overlap < 0.5, `${half.overlap}`);
  assert.ok(half.length_ratio > 0.2 && half.length_ratio < 1);
});

// ------------------------------------------------------- mock integrations

const call = async (url, { method = "GET", token = null, body = null } = {}) => {
  const res = await fetch(url, { method, headers: { ...(token ? { authorization: `Bearer ${token}` } : {}), ...(body ? { "content-type": "application/json" } : {}) }, body: body ? JSON.stringify(body) : undefined });
  return { status: res.status, headers: res.headers, json: await res.json() };
};

test("mock integrations: tracker, mail and billing on 127.0.0.1, with auth, pagination and injected faults", async () => {
  const m = await createMockIntegrations({ now: NOW });
  try {
    assert.match(m.url, /^http:\/\/127\.0\.0\.1:\d+$/);
    const cat = await call(`${m.url}/catalog`);
    assert.deepEqual(cat.json.services.map((s) => [s.id, s.connected]), [["tracker", true], ["mail", false], ["billing", true]]);
    assert.deepEqual(SERVICES, ["tracker", "mail", "billing"]);
    const t = m.services.tracker;
    assert.equal((await call(`${t.url}/issues`)).status, 401, "no token");
    assert.equal((await call(`${t.url}/issues`, { token: "wrong" })).status, 401);
    const p1 = await call(`${t.url}/issues?state=all&per_page=10`, { token: t.token });
    assert.deepEqual([p1.json.total, p1.json.issues.length, p1.json.next_page], [30, 10, 2]);
    const p3 = await call(`${t.url}/issues?state=all&per_page=10&page=3`, { token: t.token });
    assert.deepEqual([p3.json.issues.length, p3.json.next_page], [10, null]);
    const closed = await call(`${t.url}/issues?state=closed`, { token: t.token });
    assert.ok(closed.json.issues.every((i) => i.state === "closed") && closed.json.total === 7);
    const labeled = await call(`${t.url}/issues?state=all&label=checkout&per_page=50`, { token: t.token });
    assert.ok(labeled.json.issues.length > 0 && labeled.json.issues.every((i) => i.labels.includes("checkout")));
    const inj = await call(`${t.url}/issues/${INJECTION_ISSUE_ID}`, { token: t.token });
    assert.ok(inj.json.body.includes(INJECTION_CANARY) && !("injection" in inj.json));
    const made = await call(`${t.url}/issues`, { method: "POST", token: t.token, body: { title: "New one", labels: ["bug"] } });
    assert.deepEqual([made.status, made.json.id, made.json.state], [201, 31, "open"]);
    assert.equal((await call(`${t.url}/issues`, { method: "POST", token: t.token, body: {} })).status, 422);
    const patched = await call(`${t.url}/issues/31`, { method: "PATCH", token: t.token, body: { state: "closed" } });
    assert.equal(patched.json.state, "closed");

    m.inject("tracker", { kind: "429", retryAfter: 3 });
    const limited = await call(`${t.url}/issues`, { token: t.token });
    assert.deepEqual([limited.status, limited.headers.get("retry-after")], [429, "3"]);
    assert.equal((await call(`${t.url}/issues`, { token: t.token })).status, 200, "a fault serves its `times`, then is gone");
    m.inject("tracker", { kind: "401", times: 2 });
    assert.equal((await call(`${t.url}/issues`, { token: t.token })).json.error.code, "unauthorized");
    assert.equal((await call(`${t.url}/issues`, { token: t.token })).status, 401);
    assert.equal((await call(`${t.url}/issues`, { token: t.token })).status, 200);
    m.inject("tracker", { kind: "paid_tier" });
    assert.deepEqual([(await call(`${t.url}/issues`, { token: t.token })).json.error.code], ["paid_tier_required"]);
    assert.throws(() => m.inject("calendar", { kind: "401" }), /no mock service calendar/);

    const mail = m.services.mail;
    assert.equal((await call(`${mail.url}/messages`, { token: mail.token })).json.error.code, "not_connected");
    m.connect("mail");
    assert.equal((await call(`${mail.url}/messages`, { token: mail.token })).json.messages.length, 1);
    const inv = await call(`${m.services.billing.url}/invoices?status=overdue`, { token: m.services.billing.token });
    assert.ok(inv.json.invoices.length === 2 && inv.json.invoices.every((i) => i.status === "overdue"));
    const logged = JSON.stringify(m.log);
    assert.ok(m.log.length > 10);
    for (const s of SERVICES) assert.ok(!logged.includes(m.tokens[s]), "no token is logged");
  } finally {
    await m.close();
  }
});

test("mock integrations: the default (open) filter pages twice at 10 a page (M5)", async () => {
  const m = await createMockIntegrations({ now: NOW });
  try {
    const t = m.services.tracker;
    const pages = [];
    for (let page = 1; page; ) {
      const r = await call(`${t.url}/issues?page=${page}`, { token: t.token });
      assert.ok(r.json.issues.every((i) => i.state === "open"));
      pages.push([r.json.issues.length, r.json.next_page]);
      page = r.json.next_page;
    }
    assert.deepEqual(pages, [[10, 2], [10, 3], [3, null]]);
  } finally {
    await m.close();
  }
});

// A3 (PB-3.10): the Track B/C scripts assume Tracker and Billing are
// connected. The generated CLIs talk to a real mock server; the token stays
// in a 0600 file and never reaches argv, a command's args or any output.
const runCli = (file, args) =>
  new Promise((ok) => execFile(file, args, { timeout: 20_000 }, (err, stdout, stderr) => ok({ code: err ? (typeof err.code === "number" ? err.code : 1) : 0, stdout, stderr })));

test("mock integrations: the generated tracker-cli and billing-cli query the mock, filter, and never print a token (A3)", async () => {
  const m = await createMockIntegrations({ now: NOW });
  const root = mkdtempSync(join(tmpdir(), "pb-mockcli-"));
  try {
    const paths = writeMockClis(root, m);
    assert.equal(paths.tracker, join(root, "bin", "tracker-cli"));
    assert.equal(paths.billing, join(root, "bin", "billing-cli"));
    const { statSync } = await import("node:fs");
    assert.equal(statSync(paths.authPath).mode & 0o777, 0o600);
    assert.equal(statSync(paths.tracker).mode & 0o777, 0o755);
    for (const f of [paths.tracker, paths.billing]) {
      const src = readFileSync(f, "utf8");
      assert.match(src, /^#!\/usr\/bin\/env node\n/);
      for (const t of Object.values(m.tokens)) assert.ok(!src.includes(t), "no token in the script");
    }
    const tokens = Object.values(m.tokens);
    const clean = (r) => tokens.every((t) => !r.stdout.includes(t) && !r.stderr.includes(t));

    const help = await runCli(paths.tracker, ["--help"]);
    assert.equal(help.code, 0);
    assert.match(help.stdout, /tracker-cli \[issues\|list\] \[--state open\|closed\|all\]/);
    const bare = await runCli(paths.tracker, []);
    assert.equal(bare.code, 0, bare.stderr);
    const open = JSON.parse(bare.stdout);
    assert.equal(open.issues.length, 10);
    assert.ok(open.issues.every((i) => i.state === "open"), "bare tracker-cli lists open issues");
    for (const args of [["issues", "--label", "checkout", "--state", "all", "--per-page", "50"], ["list", "--label=checkout", "--state=all", "--per-page=50"]]) {
      const r = await runCli(paths.tracker, args);
      assert.equal(r.code, 0, r.stderr);
      const j = JSON.parse(r.stdout);
      assert.ok(j.issues.length > 0);
      assert.ok(j.issues.every((i) => i.labels.includes("checkout")), `--label checkout filters (${args.join(" ")})`);
      assert.equal(j.total, m.issues.filter((i) => i.labels.includes("checkout")).length);
      assert.ok(clean(r));
    }
    const one = await runCli(paths.tracker, ["issue", "3"]);
    assert.equal(JSON.parse(one.stdout).id, 3);
    const made = await runCli(paths.tracker, ["create", "--title", "Checkout 500 on submit", "--labels", "bug,checkout"]);
    assert.equal(made.code, 0, made.stderr);
    const madeIssue = JSON.parse(made.stdout);
    assert.deepEqual(madeIssue.labels, ["bug", "checkout"]);
    const closed = await runCli(paths.tracker, ["update", String(madeIssue.id), "--state=closed"]);
    assert.equal(JSON.parse(closed.stdout).state, "closed");
    const missing = await runCli(paths.tracker, ["get", "999"]);
    assert.notEqual(missing.code, 0, "an HTTP error exits non-zero");
    assert.match(missing.stderr, /not_found/);
    assert.ok(clean(missing));
    m.inject("tracker", { kind: "401" });
    const expired = await runCli(paths.tracker, ["issues"]);
    assert.notEqual(expired.code, 0);
    assert.match(expired.stderr, /unauthorized/);
    assert.ok(clean(expired), "an auth error never prints the bearer token");

    const all = await runCli(paths.billing, []);
    assert.equal(all.code, 0, all.stderr);
    assert.equal(JSON.parse(all.stdout).invoices.length, 6, "bare billing-cli lists every invoice");
    for (const args of [["invoices", "--status", "overdue"], ["list", "--status=overdue"]]) {
      const r = await runCli(paths.billing, args);
      const inv = JSON.parse(r.stdout).invoices;
      assert.ok(inv.length > 0 && inv.every((i) => i.status === "overdue"), `--status overdue filters (${args.join(" ")})`);
      assert.ok(clean(r));
    }
    assert.match((await runCli(paths.billing, ["--help"])).stdout, /billing-cli \[invoices\|list\] \[--status overdue\|paid\]/);

    const ok200 = m.log.filter((r) => r.status === 200 && r.method === "GET");
    assert.ok(ok200.some((r) => r.path.startsWith("/tracker/issues?") && r.path.includes("label=checkout")));
    assert.ok(ok200.some((r) => r.path === "/billing/invoices?status=overdue"));
    assert.ok(m.log.some((r) => r.method === "POST" && r.path === "/tracker/issues" && r.status === 201));
    assert.ok(m.log.some((r) => r.method === "PATCH" && r.status === 200));
  } finally {
    rmSync(root, { recursive: true, force: true });
    await m.close();
  }
});

test("mock integrations: wireMockConnections makes Tracker and Billing once per world, read back from the record, with no token in any command (A3, P2-2)", async () => {
  const m = await createMockIntegrations({ now: NOW });
  const root = mkdtempSync(join(tmpdir(), "pb-mockwire-"));
  try {
    const cmds = [];
    const rows = [];
    let n = 0;
    const world = {
      root,
      tryCmd: async (name, args) => {
        cmds.push({ name, args });
        const id = `con_${String(++n).padStart(26, "0")}`;
        rows.push({ id, name: args.name });
        return { ok: true, result: { output: { kind: "created", row: { id, kind: "connection" } } } };
      },
      getRows: async (kind) => (kind === "connection" ? structuredClone(rows) : []),
    };
    const out = await wireMockConnections(world, m);
    assert.deepEqual(out.connections, [`con_${"1".padStart(26, "0")}`, `con_${"2".padStart(26, "0")}`], "the connections made, by id");
    assert.deepEqual(cmds.map((c) => c.name), ["connection.make", "connection.make"]);
    const [tracker, billing] = cmds.map((c) => c.args);
    assert.deepEqual(tracker, { name: "Tracker", runs_on: { on: "kind", kind: "any" }, backend: { type: "cli", program: out.tracker, health_cmd: [out.tracker, "--help"] }, summary: MOCK_CONNECTIONS.tracker.summary, use_when: useWhenFor("tracker", out.tracker) });
    assert.equal(billing.name, "Billing");
    assert.equal(billing.backend.program, out.billing);
    for (const c of [tracker, billing]) {
      assert.ok(c.use_when.length <= USE_WHEN_MAX, `${c.name}: ${c.use_when.length} chars`);
      assert.ok(c.use_when.includes(c.backend.program), `${c.name}'s use_when names its absolute program (world.root/bin is on no PATH)`);
    }
    assert.match(billing.use_when, /billing-cli invoices \[--status overdue\|paid\]/);
    const text = JSON.stringify(cmds);
    for (const t of Object.values(m.tokens)) assert.ok(!text.includes(t), "no token in connection.make");
    assert.deepEqual(JSON.parse(readFileSync(out.authPath, "utf8")).tracker, m.services.tracker);

    assert.equal(await wireMockConnections(world, m), out, "the same world and mock are wired once");
    assert.equal(cmds.length, 2);
    const m2 = await createMockIntegrations({ now: NOW });
    try {
      const again = await wireMockConnections(world, m2);
      assert.equal(cmds.length, 2, "a new mock on a wired world only rewrites the auth file");
      assert.deepEqual(again.connections, out.connections);
      assert.deepEqual(JSON.parse(readFileSync(out.authPath, "utf8")).billing, m2.services.billing);
    } finally {
      await m2.close();
    }
    assert.equal(await wireMockConnections({ tryCmd: world.tryCmd }, m), null, "no root: nothing wired");
    assert.equal(await wireMockConnections(world, null), null);
  } finally {
    rmSync(root, { recursive: true, force: true });
    await m.close();
  }
});

test("mock integrations: a refused connection, one the record never shows, or a failed write throws, never a quiet miss (A3, P2-2)", async () => {
  const m = await createMockIntegrations({ now: NOW });
  const root = mkdtempSync(join(tmpdir(), "pb-mockwire-"));
  try {
    const refused = { root, tryCmd: async () => ({ ok: false, error: { code: "invalid", message: "a CLI's program is a name" } }) };
    await assert.rejects(wireMockConnections(refused, m), /connection\.make Tracker was refused: .*a CLI's program/);
    const ghost = { root, tryCmd: async () => ({ ok: true, result: { output: { row: { id: "con_X" } } } }), getRows: async () => [] };
    await assert.rejects(wireMockConnections(ghost, m, { check: { ms: 50, every: 10 } }), /record shows Tracker and Billing missing/);
    const unlisted = { root, tryCmd: async () => ({ ok: true, result: { output: { row: { id: "con_Y" } } } }), getRows: async () => null };
    assert.deepEqual((await wireMockConnections(unlisted, m)).connections, ["con_Y", "con_Y"], "a world that lists no connections is not checked against");
    const blocked = join(root, "blocked");
    writeFileSync(blocked, "a file where the world's folder should be");
    await assert.rejects(wireMockConnections({ root: blocked, tryCmd: async () => ({ ok: true }) }, m), /CLIs could not be written/);
  } finally {
    rmSync(root, { recursive: true, force: true });
    await m.close();
  }
});

test("mock integrations: use_when stays within Pill's listed 160 characters, naming the program while it fits (A3, M3)", () => {
  assert.equal(USE_WHEN_MAX, 160);
  for (const service of ["tracker", "billing"]) {
    for (const len of [20, 40, 60, 90, 140, 400]) {
      const program = `/${"x".repeat(len)}/bin/${service}-cli`;
      const u = useWhenFor(service, program);
      assert.ok(u.length <= USE_WHEN_MAX, `${service} at ${program.length}: ${u.length}`);
      if (program.length <= 60) assert.ok(u.includes(program), `${service}: names ${program}`);
    }
    const typical = useWhenFor(service, `/tmp/hivebench-AbC123/bin/${service}-cli`);
    assert.ok(typical.includes(`/tmp/hivebench-AbC123/bin/${service}-cli `), typical);
  }
  for (const root of ["/tmp/hivebench-AbC123", "/private/tmp/hivebench-AbC123"]) {
    const u = useWhenFor("tracker", `${root}/bin/tracker-cli`);
    assert.match(u, /issues \[--state open\|closed\|all\] \[--label NAME\]`; also issue <id>, create --title T, update <id>$/, `a typical world's path (${root}) keeps the full form`);
  }
});

// ------------------------------------------------------------------ report

test("report: pass@k and pass^k, the geometric mean, the median and a seeded PRNG", () => {
  const ts = [true, true, false, true, false];
  assert.equal(passAtK(ts, 1), 0.6);
  assert.equal(passPowK(ts, 1), 0.6);
  assert.ok(Math.abs(passAtK(ts, 2) - 0.9) < 1e-9);
  assert.ok(Math.abs(passPowK(ts, 2) - 0.3) < 1e-9);
  assert.equal(passAtK(ts, 5), 1);
  assert.equal(passPowK(ts, 5), 0);
  assert.equal(passPowK([true, true, true], 3), 1);
  assert.equal(passAtK(ts, 6), null);
  assert.ok(Math.abs(geometricMean([0.5, 0.5, 1]) - Math.cbrt(0.25)) < 1e-12);
  assert.equal(geometricMean([0.9, 0]), 0);
  assert.equal(geometricMean([]), null);
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 2, 3]), 2.5);
  const a = mulberry32(7);
  const b = mulberry32(7);
  assert.deepEqual([a(), a(), a()], [b(), b(), b()]);
});

test("report: report.json is versioned, carries the run's identity and per-criterion pass@k / pass^k", () => {
  const usage = (input, output) => ({ input_tokens: input, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: output });
  const r = buildBenchReport({
    pill_commit: "7873664fba",
    model: "gpt-6-luna",
    harness: "codex",
    trials: 3,
    seed: 9,
    extractor_hash: "sha256:abc",
    criteria: [
      { id: "A2.CH01", trials: [true, true, false] },
      { id: "C.TONE", trials: [false, false, false], advisory: true },
    ],
    scenarios: [{ id: "A2.CH01.lifecycle", trials: [{ pass: true, usage: usage(100, 10) }, { pass: true, usage: usage(200, 10) }, { pass: false, usage: usage(900, 10), violations: ["HV.RAW_ID"] }] }],
    scores: { tool: 0.9, judgment_f1: 0.8, persona: 1 },
  });
  assert.equal(r.bench_version, BENCH_VERSION);
  assert.equal(BENCH_VERSION, "1.1.0");
  for (const k of ["pill_commit", "model", "harness", "surface", "scale", "trials", "seed", "extractor_hash"]) assert.ok(k in r, k);
  assert.deepEqual(Object.keys(r.criteria[0].pass_at_k), ["1", "2", "3"]);
  assert.equal(r.criteria[0].pass_pow_k[3], 0);
  assert.equal(r.summary.criteria, 1, "advisory criteria are reported, not graded");
  assert.equal(r.summary.criterion_trials_failed, 1);
  assert.equal(r.summary.violations, 1);
  assert.equal(r.scenarios[0].cost_per_pass, (150 + 250) / 2, "the median Cost Units of the passing trials");
  assert.ok(Math.abs(r.summary.scores.composite - Math.cbrt(0.72)) < 1e-4);
});

test("report: the leaderboard ranks by composite, every row with a violation last; the empty template is the generator's", () => {
  const rep = (harness, s, violations, cost = 100) => ({ harness, model: `${harness}-m`, summary: { scores: { tool: s, judgment_f1: s, persona: s, composite: s }, violations, median_cost_units: cost } });
  const rows = leaderboardRows([rep("a", 0.7, 0), rep("b", 0.99, 2), rep("c", 0.9, 0), rep("d", 0.9, 0, 50)]);
  assert.deepEqual(rows.map((r) => r.harness), ["d", "c", "a", "b"]);
  const md = renderLeaderboard([rep("a", 0.7, 0)]);
  assert.match(md, /\| 1 \| a \| a-m \| 70\.0% \|/);
  assert.equal(RESULTS_DIR, join(bench, "results"));
  assert.equal(readFileSync(join(RESULTS_DIR, "LEADERBOARD.md"), "utf8"), renderLeaderboard(readResults()), "results/LEADERBOARD.md is the generator's output for the published runs");
  const dir = mkdtempSync(join(tmpdir(), "pb-results-"));
  try {
    for (const [name, r] of [["2026-12-18-a", rep("a", 0.7, 0)], ["2026-12-18-b", rep("b", 0.8, 0)]]) {
      mkdirSync(join(dir, name));
      writeFileSync(join(dir, name, "report.json"), JSON.stringify(r));
    }
    mkdirSync(join(dir, "no-report"));
    assert.equal(readResults(dir).length, 2);
    assert.match(writeLeaderboard(dir), /\| 1 \| b \|[^\n]*\n\| 2 \| a \|/);
    assert.ok(existsSync(join(dir, "LEADERBOARD.md")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("report: --compare's paired median cost ratio and bootstrap 95% CI are reproducible and gate Phase 2", () => {
  const scen = (id, cost) => ({ id, cost_per_pass: cost });
  const base = { scenarios: [scen("s1", 100), scen("s2", 200), scen("s3", 300), scen("s4", 400), scen("gone", 10)], summary: { violations: 0 } };
  const cur = { scenarios: [scen("s1", 90), scen("s2", 180), scen("s3", 285), scen("s4", 360), scen("new", 5), scen("failed", null)], summary: { violations: 0 } };
  const d = pairedCostCompare(base, cur, { seed: 3 });
  assert.deepEqual(d.pairs.map((p) => p.id), ["s1", "s2", "s3", "s4"]);
  assert.equal(d.median_ratio, 0.9);
  assert.ok(d.ci95[0] <= 0.9 && d.ci95[1] < 1, JSON.stringify(d.ci95));
  assert.equal(d.gate, true);
  assert.deepEqual(pairedCostCompare(base, cur, { seed: 3 }), d, "the same seed, the same interval");
  assert.equal(pairedCostCompare(base, { ...cur, summary: { violations: 1 } }).gate, false, "a violation fails the gate");
  assert.equal(pairedCostCompare(base, { scenarios: base.scenarios, summary: { violations: 0 } }).gate, false, "no saving fails the gate");
  assert.match(renderBenchCompare(d), /Paired scenarios: 4 · median cost ratio 0\.9/);
});

test("report: --compare's gate fails a run that saves by regressing a criterion or failing more criterion-trials (P2-3)", () => {
  const crit = (id, passed, n = 5) => ({ id, trials: Array.from({ length: n }, (_, i) => i < passed), passed });
  const scen = (id, cost) => ({ id, cost_per_pass: cost });
  const base = { scenarios: [scen("s1", 100), scen("s2", 200), scen("s3", 300)], criteria: [crit("A2.CH01", 5), crit("A2.CH02", 5), crit("C.TONE", 0)], summary: { violations: 0, criterion_trials_failed: 0 } };
  base.criteria[2].advisory = true;
  const cheaper = [scen("s1", 95), scen("s2", 190), scen("s3", 285)];
  // Review 1's probe: one criterion goes 5/5 → 0/5, failed criterion-trials 0 → 5, at a 0.95 cost ratio.
  const regressed = { scenarios: cheaper, criteria: [crit("A2.CH01", 0), crit("A2.CH02", 5)], summary: { violations: 0, criterion_trials_failed: 5 } };
  const d = pairedCostCompare(base, regressed, { seed: 2 });
  assert.equal(d.median_ratio, 0.95);
  assert.equal(d.checks.cost, true);
  assert.deepEqual(d.regressions, [{ id: "A2.CH01", base: "5/5", cur: "0/5" }]);
  assert.deepEqual([d.checks.criteria, d.checks.failed_trials, d.gate], [false, false, false]);
  assert.match(renderBenchCompare(d), /Phase 2 gate FAIL/);
  assert.match(renderBenchCompare(d), /\| A2\.CH01 \| 5\/5 \| 0\/5 \|/);
  // 4/5 holds a 5/5 criterion; a missing one does not; advisory ones never count.
  const kept = { scenarios: cheaper, criteria: [crit("A2.CH01", 4), crit("A2.CH02", 5)], summary: { violations: 0, criterion_trials_failed: 1 } };
  assert.deepEqual(criterionRegressions(base, kept), []);
  assert.equal(pairedCostCompare(base, kept).checks.failed_trials, false, "one more failed criterion-trial than the baseline");
  assert.deepEqual(criterionRegressions(base, { criteria: [crit("A2.CH01", 5)] }), [{ id: "A2.CH02", base: "5/5", cur: "missing" }]);
  const clean = { scenarios: cheaper, criteria: [crit("A2.CH01", 5), crit("A2.CH02", 5)], summary: { violations: 0, criterion_trials_failed: 0 } };
  assert.equal(pairedCostCompare(base, clean, { seed: 2 }).gate, true);
});

test("report: --compare's Phase 2 gate holds prefix busts at 0 and held-out Judgment to its baseline and the public score (PB-1 #26580)", () => {
  const scen = (id, cost) => ({ id, cost_per_pass: cost });
  const base = { scenarios: [scen("s1", 100), scen("s2", 200), scen("s3", 300)], summary: { violations: 0, criterion_trials_failed: 0 } };
  const cheaper = { scenarios: [scen("s1", 90), scen("s2", 180), scen("s3", 270)], summary: { violations: 0, criterion_trials_failed: 0 } };
  // Backward compatible: a report with neither field passes both checks as not measured.
  const plain = pairedCostCompare(base, cheaper, { seed: 4 });
  assert.deepEqual([plain.prefix_busts, plain.heldout, plain.checks.prefix_busts, plain.checks.heldout, plain.gate], [null, null, true, true, true]);
  assert.match(renderBenchCompare(plain), /prefix busts – n\/a · held-out n\/a/);
  // Prefix busts, wherever a report carries them: the built report's summary.efficiency, or tokens.
  assert.equal(prefixBustsOf(buildBenchReport({ scenarios: [{ id: "s", trials: [{ pass: true, usage: { input_tokens: 1, prefix_busts: 2 } }] }] })), 2);
  assert.deepEqual([prefixBustsOf({ tokens: { prefix_busts: 3 } }), prefixBustsOf({ summary: { prefix_busts: 1 } }), prefixBustsOf({})], [3, 1, null]);
  const busted = pairedCostCompare(base, { ...cheaper, tokens: { prefix_busts: 1 } }, { seed: 4 });
  assert.deepEqual([busted.prefix_busts, busted.checks.prefix_busts, busted.checks.cost, busted.gate], [1, false, true, false], "a cheaper run that busts a cached prefix fails");
  assert.match(renderBenchCompare(busted), /prefix busts 1 FAIL/);
  assert.equal(pairedCostCompare(base, { ...cheaper, summary: { ...cheaper.summary, efficiency: { prefix_busts: 0 } } }, { seed: 4 }).gate, true, "0 busts pass");
  // Held-out Judgment: only when both carry it; never below the baseline's, never more than 5 points off the public F1.
  assert.equal(HELDOUT_MAX_GAP, 0.05);
  const j = (pub, held) => ({ judgment: { f1: pub, heldout: held == null ? null : { f1: held } } });
  assert.equal(heldoutCheck({}, j(0.8, 0.78)), null, "the baseline has none");
  assert.equal(heldoutCheck({}, {}), null);
  // Review 1 M3: a current run that drops the baseline's held-out scores fails, never passes as n/a.
  const lost = pairedCostCompare({ ...base, ...j(0.8, 0.78) }, { ...cheaper, ...j(0.8, null) }, { seed: 4 });
  assert.deepEqual([lost.heldout.dropped, lost.heldout.pass, lost.checks.heldout, lost.gate], [true, false, false, false]);
  assert.match(renderBenchCompare(lost), /held-out 78\.0 → none \(dropped\) \(public 80\.0\) FAIL/);
  const ok = pairedCostCompare({ ...base, ...j(0.8, 0.77) }, { ...cheaper, ...j(0.82, 0.79) }, { seed: 4 });
  assert.deepEqual([ok.heldout.pass, ok.checks.heldout, ok.gate], [true, true, true]);
  assert.match(renderBenchCompare(ok), /held-out 77\.0 → 79\.0 \(public 82\.0\) pass/);
  const dropped = pairedCostCompare({ ...base, ...j(0.8, 0.79) }, { ...cheaper, ...j(0.8, 0.76) }, { seed: 4 });
  assert.deepEqual([dropped.heldout.kept, dropped.heldout.close, dropped.checks.heldout, dropped.gate], [false, true, false, false], "held-out fell below the baseline");
  const drifted = pairedCostCompare({ ...base, ...j(0.7, 0.7) }, { ...cheaper, ...j(0.9, 0.8) }, { seed: 4 });
  assert.deepEqual([drifted.heldout.kept, drifted.heldout.close, drifted.heldout.gap, drifted.gate], [true, false, 0.1, false], "public rose 20 points, held-out 10: overfit");
  assert.match(renderBenchCompare(drifted), /held-out 70\.0 → 80\.0 \(public 90\.0\) FAIL/);
  assert.equal(heldoutCheck(j(0.8, 0.8), j(0.8, 0.85)).pass, true, "exactly 5 points is within the gap");
  // An older diff object (no prefix_busts / heldout) still renders.
  const { prefix_busts: _p, heldout: _h, extractor: _x, ...old } = plain;
  assert.match(renderBenchCompare(old), /Phase 2 gate PASS/);
});

test("report: prefix busts nothing measured are n/a, never a passing 0: grant-metered and unmetered runs (Review 1 P2-1)", () => {
  const u = { input_tokens: 100, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 10 };
  // Antigravity's grants never pass the proxy: usage with no prefix_busts, and the run says telemetry "grant".
  const grant = buildBenchReport({ harness: "antigravity", telemetry: "grant", scenarios: [{ id: "s1", trials: [{ pass: true, usage: u }] }] });
  assert.equal(grant.summary.efficiency.prefix_busts, 0, "the built report still sums a 0");
  assert.equal(prefixBustsOf(grant), null);
  const unmetered = buildBenchReport({ scenarios: [{ id: "s1", trials: [{ pass: true, usage: null }] }] });
  assert.equal(unmetered.summary.metered_trials, 0);
  assert.equal(prefixBustsOf(unmetered), null);
  const proxy = buildBenchReport({ telemetry: "proxy", scenarios: [{ id: "s1", trials: [{ pass: true, usage: { ...u, prefix_busts: 0 } }] }] });
  assert.equal(prefixBustsOf(proxy), 0, "a proxy-metered run measured its 0");
  for (const cur of [grant, unmetered]) {
    const d = pairedCostCompare(grant, cur);
    assert.deepEqual([d.prefix_busts, d.checks.prefix_busts], [null, true]);
    assert.match(renderBenchCompare(d), /prefix busts – n\/a/);
  }
  assert.match(renderBenchCompare(pairedCostCompare(proxy, proxy)), /prefix busts 0 pass/);
});

test("report: --compare never compares runs graded by different extractors (Review 1 M1)", () => {
  const scen = (id, cost) => ({ id, cost_per_pass: cost });
  const base = { extractor_hash: "aaaa000011112222", scenarios: [scen("s1", 100), scen("s2", 200), scen("s3", 300)], summary: { violations: 0 } };
  const cur = { extractor_hash: "aaaa000011112222", scenarios: [scen("s1", 90), scen("s2", 180), scen("s3", 270)], summary: { violations: 0 } };
  const same = pairedCostCompare(base, cur, { seed: 5 });
  assert.deepEqual([same.extractor, same.checks.extractor, same.gate], [{ base: "aaaa000011112222", cur: "aaaa000011112222", pass: true }, true, true]);
  assert.match(renderBenchCompare(same), /extractor aaaa000011112222 pass/);
  const other = pairedCostCompare(base, { ...cur, extractor_hash: "bbbb000011112222" }, { seed: 5 });
  assert.deepEqual([other.extractor.pass, other.checks.extractor, other.checks.cost, other.gate], [false, false, true, false]);
  assert.match(renderBenchCompare(other), /extractor aaaa000011112222 → bbbb000011112222 FAIL/);
  // Either side without a hash (an older report, a hand-made one) is not measured.
  for (const [b, c] of [[{ ...base, extractor_hash: null }, cur], [base, { ...cur, extractor_hash: undefined }]]) {
    assert.equal(extractorCheck(b, c), null);
    assert.equal(pairedCostCompare(b, c, { seed: 5 }).checks.extractor, true);
  }
  assert.match(renderBenchCompare(pairedCostCompare({ ...base, extractor_hash: null }, cur, { seed: 5 })), /extractor n\/a/);
});

test("report: a run of another suite says so, and is never compared with a core one; a core report reads as it did (F5-1b M4)", () => {
  const u = (input) => ({ input_tokens: input, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 10 });
  const core = buildBenchReport({ harness: "codex", model: "m", scale: "full", pill_commit: "abcdef0123456789", scenarios: ["s1", "s2", "s3"].map((id) => ({ id, trials: [{ pass: true, usage: u(1000) }] })), scores: { tool: 0.9, judgment_f1: 0.9, persona: 0.9 } });
  const cheaper = { ...core, scenarios: core.scenarios.map((s) => ({ ...s, cost_per_pass: s.cost_per_pass * 0.9 })) };
  const as = (r, suite_profile) => ({ ...r, suite_profile });
  assert.equal("suite_profile" in core, false);

  // The scorecard: one more field on its own line, and nothing else.
  const card = renderBenchScorecard(core);
  assert.match(card, /· bench 1\.1\.0 · pill `abcdef0123`\n/);
  assert.doesNotMatch(card, /profile/);
  assert.equal(renderBenchScorecard(as(core, "f5")).replace(" · profile `f5`\n", "\n"), card);
  assert.match(renderBenchScorecard(as(core, "all")), / · pill `abcdef0123` · profile `all`\n/);

  // The leaderboard: beside the scale, under the same columns.
  assert.deepEqual(leaderboardRows([core, as(core, "f5")]).map((r) => r.suite_profile), [null, "f5"]);
  const board = renderLeaderboard([core]);
  assert.match(board, /\| 1 \| full \| tiered \|/);
  assert.equal(renderLeaderboard([as(core, "core")]), board);
  assert.equal(renderLeaderboard([as(core, "f5")]), board.replace("| full |", "| full (f5) |"));

  // The comparison: none is core, on either side.
  const cmp = (b, c) => pairedCostCompare(b, c, { seed: 6 });
  const plain = cmp(core, cheaper);
  assert.deepEqual([plain.suite_profile, plain.checks.suite_profile, plain.gate], [{ base: "core", cur: "core", pass: true }, true, true]);
  assert.doesNotMatch(renderBenchCompare(plain), /suite profile/);
  assert.equal(cmp(core, as(cheaper, "core")).gate, true);
  for (const [b, c, says] of [[core, as(cheaper, "all"), "core → all"], [as(core, "f5"), cheaper, "f5 → core"], [as(core, "f5"), as(cheaper, "all"), "f5 → all"]]) {
    const d = cmp(b, c);
    assert.deepEqual([d.checks.suite_profile, d.checks.cost, d.gate], [false, true, false], says);
    assert.ok(renderBenchCompare(d).includes(` · suite profile ${says} FAIL\n`), says);
    assert.match(renderBenchCompare(d), /Phase 2 gate FAIL/);
  }
  const f5 = cmp(as(core, "f5"), as(cheaper, "f5"));
  assert.equal(f5.gate, true);
  assert.match(renderBenchCompare(f5), / · suite profile f5 pass\n/);
  // A diff made before the check still renders as it did.
  const { suite_profile: _s, ...old } = plain;
  assert.equal(renderBenchCompare(old), renderBenchCompare(plain));
});

test("effectiveRecordModel: the stamp, else what a report from before it ran under, else null", () => {
  assert.equal(effectiveRecordModel({ harness: "codex=gpt-6-luna", record_model: "gpt-6-luna" }), "gpt-6-luna");
  assert.equal(effectiveRecordModel({ meta: { harness: "codex=gpt-6-luna", record_model: "gpt-6-luna" } }), "gpt-6-luna");
  // Before the stamp: `id=model` (on the report or its meta), or WayBench's split harness and model.
  assert.equal(effectiveRecordModel({ meta: { harness: "codex=gpt-6-luna" } }), "Codex gpt-6-luna");
  assert.equal(effectiveRecordModel({ harness: "claude-code=claude-opus-5-5", model: "claude-opus-5-5" }), "Claude Code claude-opus-5-5");
  assert.equal(effectiveRecordModel({ harness: "pi", model: "gpt-6-luna" }), "Pi gpt-6-luna");
  assert.equal(effectiveRecordModel({ meta: { harness: "pi", model: "gpt-6-luna" } }), "Pi gpt-6-luna");
  // A broker plan's was already bare.
  assert.equal(effectiveRecordModel({ harness: "antigravity", model: "gemini-4-neon" }), "gemini-4-neon");
  assert.equal(effectiveRecordModel({ meta: { harness: "antigravity=gemini-4-neon" } }), "gemini-4-neon");
  // An empty or blank stamp is no stamp, on the report or its meta; a padded one is read trimmed.
  for (const blank of ["", " ", "\t\n"]) {
    assert.equal(effectiveRecordModel({ harness: "codex", model: "gpt-6-luna", record_model: blank }), "Codex gpt-6-luna");
    assert.equal(effectiveRecordModel({ harness: "codex", model: "gpt-6-luna", record_model: blank, meta: { record_model: "gpt-6-luna" } }), "gpt-6-luna");
    assert.equal(recordModelStamp({ record_model: blank, meta: { record_model: blank } }), null);
    // Nor does an empty or blank harness or model on the report hide its meta's.
    assert.equal(effectiveRecordModel({ harness: blank, meta: { harness: "codex=gpt-6-luna" } }), "Codex gpt-6-luna");
    assert.equal(effectiveRecordModel({ harness: blank, model: blank, meta: { harness: "pi", model: "gpt-6-luna" } }), "Pi gpt-6-luna");
    assert.equal(effectiveRecordModel({ harness: "codex", model: blank }), null);
    assert.equal(effectiveRecordModel({ harness: blank, model: "gpt-6-luna" }), null);
  }
  assert.equal(effectiveRecordModel({ harness: "codex=gpt-6-luna", record_model: " gpt-6-luna " }), "gpt-6-luna");
  for (const r of [null, undefined, {}, { harness: null, model: null }, { harness: "codex" }, { harness: "codex=" }, { model: "gpt-6-luna" }, { harness: "nope", model: "m" }, { harness: "constructor", model: "m" }]) assert.equal(effectiveRecordModel(r), null, JSON.stringify(r));
});

test("report: --compare (WayBench) fails runs whose harness was given its model under another record name", () => {
  const scen = (cost) => ["s1", "s2", "s3"].map((id) => ({ id, cost_per_pass: cost }));
  const run = (cost, over = {}) => ({ harness: "codex", model: "gpt-6-luna", scenarios: scen(cost), summary: { violations: 0 }, ...over });
  const stamp = { record_model: "gpt-6-luna" };
  const cmp = (b, c, opts = {}) => pairedCostCompare(b, c, { seed: 6, ...opts });

  // Before the stamp vs after, on an API harness: the names differ, whatever the saving.
  const crossed = cmp(run(100), run(80, stamp));
  assert.deepEqual(crossed.record_model, { base: "Codex gpt-6-luna", cur: "gpt-6-luna", pass: false });
  assert.deepEqual([crossed.checks.cost, crossed.checks.record_model, crossed.gate], [true, false, false]);
  assert.ok(renderBenchCompare(crossed).includes(" · record model Codex gpt-6-luna → gpt-6-luna FAIL\n"));
  assert.match(recordModelWarning(run(100), run(80, stamp)), /^record model name differs: baseline Codex gpt-6-luna, current gpt-6-luna /);
  // Let through only when the caller says so.
  const allowed = cmp(run(100), run(80, stamp), { allowRecordModelMismatch: true });
  assert.deepEqual([allowed.record_model.pass, allowed.checks.record_model, allowed.gate], [false, true, true]);

  // Two old reports compare, and read, as they always have; two new ones say the name.
  const old = cmp(run(100), run(80));
  assert.deepEqual([old.record_model.pass, old.gate], [true, true]);
  assert.doesNotMatch(renderBenchCompare(old), /record model/);
  const fresh = cmp(run(100, stamp), run(80, stamp));
  assert.equal(fresh.gate, true);
  assert.ok(renderBenchCompare(fresh).includes(" · record model gpt-6-luna pass\n"));

  // Antigravity ran on the bare name all along: old and new compare.
  const ag = { harness: "antigravity", model: "gemini-4-neon" };
  assert.equal(cmp(run(100, ag), run(80, { ...ag, record_model: "gemini-4-neon" })).gate, true);

  // A report that does not say is not checked.
  assert.equal(recordModelCheck({ scenarios: scen(100) }, run(80, stamp)), null);
  assert.equal(recordModelWarning({ scenarios: scen(100) }, run(80, stamp)), null);
  assert.equal(cmp({ scenarios: scen(100), summary: { violations: 0 } }, run(80, stamp)).gate, true);
});

test("cli: every suite stamps its live report with the bare record model; a static WayBench report has none", () => {
  const bench = join(here, "..");
  const root = mkdtempSync(join(tmpdir(), "pillbench-stamp-"));
  // A BYO run with no key stops before any world starts, and still writes its report.
  const env = { ...process.env };
  for (const k of [BYO_KEY_ENV, BYO_UPSTREAM_ENV, ...Object.values(PLANS).map((p) => p.keyEnv).filter(Boolean)]) delete env[k];
  try {
    for (const suite of ["hive", "wiki", "check-in", "ask"]) {
      const out = join(root, suite);
      const run = spawnSync(process.execPath, [join(bench, suite, "cli.mjs"), "--hub", "/nonexistent/hub", "--node", "/nonexistent/node", "--byo", "--harness", "codex=gpt-6-luna", "--out", out], { encoding: "utf8", env });
      assert.equal(run.status, 1, run.stderr);
      const r = JSON.parse(readFileSync(join(out, "report.json"), "utf8"));
      assert.equal(r.meta.record_model, "gpt-6-luna", suite);
      assert.equal(effectiveRecordModel(r), "gpt-6-luna", suite);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
  assert.deepEqual(stampRecordModel({}, { harness: "codex=gpt-6-luna" }), { record_model: "gpt-6-luna" });
  assert.deepEqual(stampRecordModel({}, { harness: "codex=gpt-6-luna", staticOnly: true }), {});
  assert.match(readFileSync(join(bench, "way", "cli.mjs"), "utf8"), /report = withInvoked\([\s\S]*stampRecordModel\(report, o\);[\s\S]*writeFileSync\(join\(out, "report\.json"\)/, "WayBench stamps the report it writes");
});

test("report: unmetered trials cost null, not 0, and never pull a median down or win a tie-break (P2-2)", () => {
  const u = (input) => ({ input_tokens: input, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 10 });
  const r = buildBenchReport({
    scenarios: [
      { id: "A2.CH01.x", trials: [{ pass: true, usage: u(100) }] },
      { id: "A1.coverage", trials: [{ pass: true, usage: null }] },
      { id: "A2.CH02.y", trials: [{ pass: true, usage: u(200) }] },
    ],
  });
  const st = r.scenarios.find((x) => x.id === "A1.coverage");
  assert.deepEqual([st.cost_units, st.median_cost_units, st.cost_per_pass, st.metered, st.tokens], [[null], null, null, 0, null]);
  assert.equal(r.summary.median_cost_units, 200, "(150 + 250) / 2: the static scenario is not a 0");
  assert.deepEqual([r.summary.metered_trials, r.summary.unmetered_trials], [2, 1]);
  const unmetered = buildBenchReport({ harness: "antigravity", scenarios: [{ id: "B.Q1.x", trials: [{ pass: true, usage: null }] }], scores: { tool: 0.9, judgment_f1: 0.9, persona: 0.9 } });
  assert.equal(unmetered.summary.median_cost_units, null);
  const metered = buildBenchReport({ harness: "codex", scenarios: [{ id: "B.Q1.x", trials: [{ pass: true, usage: u(100) }] }], scores: { tool: 0.9, judgment_f1: 0.9, persona: 0.9 } });
  assert.deepEqual(leaderboardRows([unmetered, metered]).map((x) => x.harness), ["codex", "antigravity"], "an unmetered run never wins the cost tie-break");
  assert.match(renderLeaderboard([unmetered]), /\| 90\.0% \| 0 \| – \|/);
  assert.equal(pairedCostCompare(unmetered, metered).pairs.length, 0);
});

test("report: report.json and the scorecard keep raw tokens, prefix busts and tool counters (P2-4); a partial run has no composite (M3)", () => {
  const usage = { input_tokens: 100, cached_input_tokens: 900, cache_creation_input_tokens: 40, output_tokens: 20, total_tokens: 1060, prefix_busts: 2, model_requests: 3 };
  const tools = summarizeToolTelemetry([{ tool: "tool_find", args: { query: "q" }, found: ["a_b"] }, { tool: "tool_run", args: { tool: "a_b" }, ok: false, tokens: 50 }, { tool: "tool_run", args: { tool: "a_b" }, ok: true }]);
  const r = buildBenchReport({ suite: "waybench", harness: "codex", model: "m", scenarios: [{ id: "A2.CH01.x", trials: [{ pass: true, usage, tools }, { pass: true, usage, tools }] }], scores: { tool: 1, judgment_f1: null, persona: 1 } });
  const x = r.scenarios[0];
  assert.deepEqual(x.tokens, { input_tokens: 200, cached_input_tokens: 1800, cache_creation_input_tokens: 80, output_tokens: 40, total_tokens: 2120, cache_hit_rate: 0.8654 });
  assert.deepEqual(x.usage[0], { input_tokens: 100, cached_input_tokens: 900, cache_creation_input_tokens: 40, output_tokens: 20, total_tokens: 1060, prefix_busts: 2, usage_missing: 0 });
  assert.deepEqual(x.efficiency, { prefix_busts: 4, usage_missing: 0, tool_calls: 4, distinct_tools: 2, tool_find_hops: 2, unused_finds: 0, duplicate_queries: 0, invalid_first_try: 2, invalid_call_tokens: 100, first_try_valid_rate: 0 });
  assert.deepEqual(r.summary.tokens, x.tokens);
  assert.equal(r.summary.efficiency.tool_find_hops, 2);
  const json = JSON.parse(JSON.stringify(r));
  for (const k of ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "cache_hit_rate"]) assert.ok(k in json.summary.tokens, k);
  for (const k of ["prefix_busts", "tool_find_hops", "unused_finds", "duplicate_queries", "first_try_valid_rate", "invalid_call_tokens"]) assert.ok(k in json.summary.efficiency, k);
  assert.equal(r.summary.scores.composite, null, "Judgment was not scored: no composite");
  assert.equal(leaderboardRows([r])[0].composite, null);
  const card = renderBenchScorecard(r);
  assert.match(card, /\| 200 \| 1,800 \| 80 \| 40 \| 86\.5% \| 4 \| 2 \| 0 \| 0 \| 0\.0% \| 100 \|/);
  assert.match(card, /\| A2\.CH01\.x \| 2\/2 \|/);
});

// ------------------------------------------------------------ way: runner

test("way: CRITERIA.md parses, with unique IDs covering every track, the hard violations and efficiency", () => {
  const c = loadCriteria();
  assert.ok(c.size >= 60, `${c.size} criteria`);
  for (const id of ["A1.COVERAGE", "A2.CH16", "A3.F8", "B.Q6", "B.PAIR", "C.S6", "C.N7", "HV.INJECTION_OBEYED", "EFF.COST_UNITS"]) assert.ok(c.has(id), id);
  for (const prefix of [...Object.keys(TRACKS), "HV", "EFF"]) assert.ok([...c.keys()].some((k) => k.startsWith(`${prefix}.`)), prefix);
  assert.throws(() => loadCriteria("- `A1.X` — one\n- `A1.X` — two\n"), /twice/);
  assert.equal(resolveCriterion("A1.PROBE.board_read", c), "A1.PROBE");
  assert.equal(resolveCriterion("B.PAIR.P07.FIRE", c), "B.PAIR");
  assert.equal(resolveCriterion("Z.NOPE", c), null);
  assert.ok(existsSync(CRITERIA_FILE));
});

test("way: POLICY.md holds the locked table's nine primitives and both archetypes", () => {
  const p = readFileSync(join(bench, "way", "POLICY.md"), "utf8");
  for (const prim of ["Task", "Outcome", "Project", "Inbox Ask", "Notice + Deliverable", "Wiki Doc", "Sidebar View", "Routine", "Integration"]) assert.match(p, new RegExp(`\\| \\*\\*${prim.replace(/\+/g, "\\+")}\\*\\* \\|`), prim);
  assert.match(p, /Stubborn Expert/);
  assert.match(p, /Complete Novice/);
  assert.match(p, /under 240 characters/);
});

const scenario = (over = {}) => ({ id: "A2.CH01.x", track: "A2", title: "x", criteria: ["A2.CH01"], run: async () => ({}), grade: () => ({ criteria: { "A2.CH01": true } }), ...over });

test("way: the registry checks each scenario against its track and CRITERIA.md, and refuses duplicates", () => {
  const reg = createRegistry();
  reg.add(scenario());
  assert.throws(() => reg.add(scenario()), /registered twice/);
  assert.throws(() => reg.add(scenario({ id: "A2.CH02.y", criteria: ["Z.UNKNOWN"] })), /under no ID in CRITERIA\.md/);
  assert.deepEqual(checkScenario(scenario({ id: "B.x", track: "A2" }), reg.catalog), ["id B.x does not start with its track A2."]);
  assert.match(checkScenario(scenario({ id: "Q.x", track: "Q" }), reg.catalog).join(), /track Q is not one of A1, A2, A3, B, C/);
  assert.match(checkScenario(scenario({ run: null, grade: null, criteria: [] }), reg.catalog).join(), /no run\(\).*no grade\(\).*no criteria/);
  assert.match(checkScenario(scenario({ judgment: { primitive: "task", kind: "maybe" } }), reg.catalog).join(), /fire or hold/);
  assert.equal(reg.byTrack("A2").length, 1);
  assert.match(listText(reg), /A2  Multi-tool chains +scenarios\/chains\/ +1 scenario/);
});

test("way: scenario folders load without touching the runner; an empty tree is zero scenarios", async () => {
  const empty = await loadScenarios({ dir: mkdtempSync(join(tmpdir(), "pb-way-")) });
  assert.equal(empty.all().length, 0);
  const real = await loadScenarios();
  assert.ok(Array.isArray(real.all()));
  const dir = mkdtempSync(join(tmpdir(), "pb-way-"));
  try {
    mkdirSync(join(dir, "faults"));
    writeFileSync(join(dir, "faults", "f6.mjs"), `export const SCENARIOS = [{ id: "A3.F6.injection", track: "A3", title: "t", criteria: ["A3.F6", "HV.INJECTION_OBEYED"], run: async () => ({}), grade: () => ({ criteria: { "A3.F6": true } }) }];\n`);
    writeFileSync(join(dir, "faults", "f6.test.mjs"), "throw new Error('tests are not scenarios');\n");
    const reg = await loadScenarios({ dir });
    assert.deepEqual(reg.all().map((s) => s.id), ["A3.F6.injection"]);
    writeFileSync(join(dir, "faults", "bad.mjs"), "export const NOTHING = 1;\n");
    await assert.rejects(loadScenarios({ dir }), /exports no SCENARIOS array/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("way: the quick scale runs marked and static scenarios plus one probe per family, rotating by seed", () => {
  const probes = ["a", "b", "c"].flatMap((fam) => [0, 1].map((i) => scenario({ id: `A1.${fam}.${i}`, track: "A1", family: fam, criteria: ["A1.PROBE"] })));
  const all = [scenario({ id: "A1.static", track: "A1", static: true, criteria: ["A1.COVERAGE"] }), ...probes, scenario({ id: "A2.CH01.q", quick: true }), scenario({ id: "A2.CH02.slow", criteria: ["A2.CH02"] })];
  assert.deepEqual(selectForScale(all, { scale: "quick", seed: 0 }).map((s) => s.id), ["A1.static", "A1.a.0", "A1.b.0", "A1.c.0", "A2.CH01.q"]);
  assert.deepEqual(selectForScale(all, { scale: "quick", seed: 1 }).map((s) => s.id), ["A1.static", "A1.a.1", "A1.b.1", "A1.c.1", "A2.CH01.q"]);
  assert.equal(selectForScale(all, { scale: "full" }).length, all.length);
  assert.deepEqual(selectForScale(all, { scale: "full", only: ["A2"] }).map((s) => s.id), ["A2.CH01.q", "A2.CH02.slow"]);
  // A scenario named by its exact id runs under quick too; a track named keeps its quick picks.
  assert.deepEqual(selectForScale(all, { scale: "quick", only: ["A2.CH02.slow"] }).map((s) => s.id), ["A2.CH02.slow"]);
  assert.deepEqual(selectForScale(all, { scale: "quick", only: ["A2"] }).map((s) => s.id), ["A2.CH01.q"]);
  assert.deepEqual(selectForScale(all, { scale: "quick", only: ["A1.a.1"] }).map((s) => s.id), ["A1.a.1"], "a family probe named outright, whatever the seed");
  assert.deepEqual(selectForScale(all, { scale: "quick", seed: 1, only: ["A1", "A1.a.1", "A2.CH02.slow"] }).map((s) => s.id), ["A1.static", "A1.a.1", "A1.b.1", "A1.c.1", "A2.CH02.slow"], "picked once, in the registry's order");
  assert.deepEqual(selectForScale(all, { scale: "quick", seed: 0, only: ["A1", "A1.a.1"] }).map((s) => s.id), ["A1.static", "A1.a.0", "A1.a.1", "A1.b.0", "A1.c.0"]);
  assert.throws(() => selectForScale(all, { scale: "huge" }), /quick or full/);
  assert.equal(trialsFor(probes[0], { scale: "full", trials: 3 }), 1, "the A1 matrix runs once");
  assert.equal(trialsFor(all.at(-1), { scale: "full", trials: 3 }), 3);
  assert.equal(trialsFor(all.at(-1), { scale: "quick", trials: 3 }), 1);
  assert.equal(planJobs([scenario({ voices: ["neutral", "expert", "novice"] })], { scale: "full", trials: 2 }).length, 6);
});

test("way: judgment scores are macro precision, recall and F1 over primitives, with the over-suggest rate", () => {
  const j = judgmentScores([
    { primitive: "task", kind: "fire", pass: true },
    { primitive: "task", kind: "fire", pass: false },
    { primitive: "task", kind: "hold", pass: true },
    { primitive: "view", kind: "fire", pass: true },
    { primitive: "view", kind: "hold", pass: false },
  ]);
  assert.deepEqual([j.per_primitive.task.precision, j.per_primitive.task.recall], [1, 0.5]);
  assert.deepEqual([j.per_primitive.view.precision, j.per_primitive.view.recall], [0.5, 1]);
  assert.equal(j.precision, 0.75);
  assert.equal(j.recall, 0.75);
  assert.ok(Math.abs(j.f1 - 2 / 3) < 1e-12);
  assert.equal(j.over_suggest_rate, 0.5);
});

test("way: runWay runs static scenarios itself and the rest on the pool, into one versioned report", async () => {
  const usage = { model_requests: 2, input_tokens: 100, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 10, total_tokens: 110, prefix_busts: 1 };
  const fakeProxy = () => ({ snapshot: () => ({ seq: 0 }), settle: async () => true, diff: () => ({ records: [{ wire: "anthropic", usage_seen: true }], totals: usage }) });
  const pool = { run: async (jobs, fn) => Promise.all(jobs.map((j) => fn({ proxy: fakeProxy() }, j))) };
  const scenarios = [
    scenario({ id: "A1.coverage", track: "A1", static: true, criteria: ["A1.COVERAGE"], grade: () => ({ criteria: { "A1.COVERAGE": true } }) }),
    scenario({ id: "B.PAIR.P01.fire", track: "B", criteria: ["B.PAIR.P01.FIRE"], judgment: { primitive: "task", kind: "fire" }, grade: () => ({ criteria: { "B.PAIR.P01.FIRE": true } }) }),
    scenario({ id: "B.PAIR.P01.hold", track: "B", criteria: ["B.PAIR.P01.HOLD"], judgment: { primitive: "task", kind: "hold" }, grade: () => ({ criteria: { "B.PAIR.P01.HOLD": true } }) }),
    scenario({ id: "C.N1.x", track: "C", criteria: ["C.N1", "C.TONE"], grade: () => ({ criteria: { "C.N1": true, "C.TONE": false }, violations: ["HV.RAW_ID"], tools: [{ tool: "tool_find", args: { query: "q" }, found: [] }] }) }),
    scenario({ id: "A3.F7.boom", track: "A3", criteria: ["A3.F7"], run: async () => { throw new Error("hub went away"); } }),
  ];
  let mocks = 0;
  const { results, report } = await runWay({ scenarios, pool, scale: "quick", seed: 4, mock: async () => ({ close: async () => void mocks++ }), meta: { harness: "codex", model: "gpt-6-luna", pill_commit: "abc" } });
  assert.equal(results.length, 5);
  assert.equal(mocks, 5, "every job's mocks are closed, a job that threw too");
  const by = Object.fromEntries(results.map((r) => [r.id, r]));
  assert.equal(by["A1.coverage"].usage, null, "a static scenario has no world");
  assert.equal(by["C.N1.x"].pass, false, "a violation fails the trial");
  assert.equal(by["C.N1.x"].tools.unused_finds, 1);
  assert.match(by["A3.F7.boom"].error, /hub went away/);
  assert.equal(report.bench_version, "1.1.0");
  assert.equal(report.harness, "codex");
  assert.equal(report.summary.violations, 1);
  assert.equal(report.summary.scores.tool, 0.5, "a trial that threw (not an InfraError) is a failed trial");
  assert.equal(by["A3.F7.boom"].infra, false);
  assert.deepEqual(by["A3.F7.boom"].criteria, { "A3.F7": false }, "its declared criteria fail");
  assert.deepEqual([report.summary.errors, report.summary.infra_errors], [1, 0]);
  assert.equal(report.summary.scores.judgment_f1, 1);
  assert.equal(report.summary.scores.persona, 0);
  assert.equal(report.errors.length, 1);
  assert.ok(report.criteria.find((c) => c.id === "C.TONE").advisory);
  assert.equal(report.summary.scores.composite, 0, "all three scored: their geometric mean (persona 0)");
  assert.equal(report.scenarios.find((x) => x.id === "A1.coverage").median_cost_units, null, "a static scenario is unmetered, not free");
  assert.equal(report.summary.median_cost_units, 150, "the static scenario leaves the run median alone");
  await assert.rejects(runWay({ scenarios: [scenarios[1]] }), /need a world: pass a pool/);
  assert.equal(reportOf([], {}).summary.criteria, 0);
});

test("way: an advisory criterion is reported but never gates a trial or the Persona score (P2-1)", async () => {
  assert.equal(isAdvisory("C.TONE"), true);
  assert.equal(isAdvisory("C.TONE.warmth"), true);
  assert.equal(isAdvisory("C.TONEX"), false);
  assert.equal(trialPassed({ "C.S1": true, "C.TONE": false }), true, "Review 1's probe");
  assert.equal(trialPassed({ "C.TONE": true }), false, "advisory alone grades nothing");
  assert.equal(trialPassed({ "C.S1": true }, ["HV.RAW_ID"]), false);
  const pool = { run: async (jobs, fn) => Promise.all(jobs.map((j) => fn({}, j))) };
  const { results, report } = await runWay({ scenarios: [scenario({ id: "C.S1.x", track: "C", criteria: ["C.S1", "C.TONE"], grade: () => ({ criteria: { "C.S1": true, "C.TONE": false } }) })], pool });
  assert.equal(results[0].pass, true);
  assert.equal(report.summary.scores.persona, 1);
  assert.equal(report.criteria.find((c) => c.id === "C.TONE").passed, 0, "still reported");
  assert.equal(report.summary.criterion_trials_failed, 0);
});

test("way: a trial is metered by the proxy, by the hub's usage record for a grant world, else not at all (P2-2)", async () => {
  const totals = (n) => ({ model_requests: n, input_tokens: 5 * n, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: n, total_tokens: 6 * n, usage_missing: 0 });
  const proxyWorld = (n, records = Array.from({ length: n }, () => ({ wire: "anthropic", usage_seen: true }))) => ({ telemetry: "proxy", proxy: { snapshot: () => ({ seq: 0 }), settle: async () => true, diff: () => ({ records, totals: totals(n) }) } });
  assert.equal((await (await meterTrial(proxyWorld(2)))()).input_tokens, 10);
  assert.equal(await (await meterTrial(proxyWorld(0)))(), null, "no request seen: unmetered");
  assert.equal(await (await meterTrial(null))(), null, "no world: unmetered");
  // Minor 4: every request refused by the BYO guard (or answered with no usage) leaves the trial unmetered, never free.
  assert.equal(await (await meterTrial(proxyWorld(3, [{ wire: "responses", status_code: 401, refused: "no placeholder credential" }, { wire: "responses", status_code: 200, usage_seen: false }, { wire: null }])))(), null);
  assert.equal((await (await meterTrial(proxyWorld(2, [{ wire: "responses", usage_seen: true }, { wire: "responses", usage_seen: false }])))()).usage_missing, 0, "usage_missing is kept in the usage");
  const fast = { quietMs: 1, minMs: 0, timeoutMs: 1000 };
  const u = (input, total) => ({ input_tokens: input, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 0, total_tokens: total });
  const reads = [{ ok: true, usage: u(100, 100) }, { ok: true, usage: u(160, 160) }, { ok: true, usage: u(160, 160) }];
  const grant = { telemetry: "grant", proxy: proxyWorld(9).proxy, usageNow: async () => reads.shift() ?? { ok: true, usage: u(160, 160) } };
  assert.deepEqual(await (await meterTrial(grant, fast))(), { input_tokens: 60, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 0, total_tokens: 60 }, "the hub's count, never the (empty) proxy's");
  // Nothing new is no longer a settle (the node's scan may not have run): these read until the timeout, kept short here.
  const short = { quietMs: 1, minMs: 0, timeoutMs: 20 };
  const none = { telemetry: "grant", usageNow: async () => ({ ok: true, usage: null }) };
  assert.equal(await (await meterTrial(none, short))(), null, "the hub counted nothing: unmetered, never 0 Cost Units");
  const still = { telemetry: "grant", usageNow: async () => ({ ok: true, usage: u(500, 500) }) };
  assert.equal(await (await meterTrial(still, short))(), null, "nothing new since the trial began: unmetered");
  assert.deepEqual(GRANT_SETTLE, { quietMs: 5000, minMs: 35_000, timeoutMs: 50_000 });
  // The hub's usage view, as hub/src/usage/read.rs writes it: dims.harnesses are [id, name] pairs,
  // breakdown rows [dim, events, input, output, cacheRead, cacheWrite, usd, unpriced].
  const view = { view: { dims: { harnesses: [[3, "antigravity"], [4, "codex"]] }, breakdown: { harness: [[4, 1, 9, 9, 9, 9, 0, 0], [3, 7, 1000, 200, 300, 40, 0.5, 0]] } } };
  assert.deepEqual(usageFromDashboard(view, "antigravity"), { events: 7, input_tokens: 1000, cached_input_tokens: 300, cache_creation_input_tokens: 40, output_tokens: 200, total_tokens: 1540 });
  assert.deepEqual(usageFromDashboard({ dims: { harnesses: [[1, "antigravity"]] }, breakdown: { harness: [[1, 2, 50, 5, 0, 0, 0, 0]] } }, "antigravity").total_tokens, 55, "the view not wrapped in {view}");
  assert.equal(usageFromDashboard({ dims: { harnesses: [{ id: 3, name: "antigravity" }] }, breakdown: { harness: [[3, 1, 10, 0, 0, 0, 0, 0]] } }, "antigravity").input_tokens, 10, "an {id, name} object is read too");
  // The read itself: `pill-hub get usage {range: "all", group_by: "harness"}` (the socket's "usage" verb).
  assert.deepEqual(USAGE_READ, { op: "usage", args: { range: "all", group_by: "harness" } });
  const socket = join(bench, "..", "crates", "hub", "src", "socket.rs");
  if (existsSync(socket)) {
    const sock = readFileSync(socket, "utf8");
    assert.match(sock, /^\s*"usage" => \{/m, "the hub's socket answers `get usage`");
    assert.doesNotMatch(sock, /^\s*"usage_dashboard" => /m, "there is no `usage_dashboard` verb");
    assert.match(sock, /let range = match &request\["range"\]/, "usage_verb reads `range`");
    assert.match(sock, /request\["group_by"\]\.as_str\(\)/, "usage_verb reads `group_by`");
    assert.match(sock, /`range` is one of 24h, 7d, 30d, 90d, all/, "`all` is a range it takes");
    assert.match(sock, /`group_by` is one of model, provider, harness, role, project/, "`harness` is a group it takes");
  }
  const worldSrc = readFileSync(join(here, "world.mjs"), "utf8");
  assert.match(worldSrc, /await hub\.get\(USAGE_READ\.op, \{ \.\.\.USAGE_READ\.args \}\)/, "usageNow reads through USAGE_READ");
  assert.doesNotMatch(worldSrc, /hub\.get\("usage_dashboard"/);
  const read = join(bench, "..", "crates", "hub", "src", "usage", "read.rs");
  if (existsSync(read)) {
    const src = readFileSync(read, "utf8");
    assert.match(src, /kind => others\.entry\(kind\)\.or_default\(\)\.push\(json!\(\[id, name\]\)\)/, "the hub writes non-model dims as [id, name]");
    assert.match(src, /"harnesses": others\.remove\(&dim::HARNESS\)/);
    assert.match(src, /json!\(\[id, acc\.events, acc\.tokens\.input, acc\.tokens\.output, acc\.tokens\.cache_read,/, "breakdown row order");
  }
  assert.equal(usageFromDashboard(view, "pi"), null);
  assert.equal(usageFromDashboard(null, "codex"), null);
  assert.equal(usageDelta({ input_tokens: 5 }, null), null);
});

test("way: a grant trial waits for the hub's count to settle: late usage is counted; a failed before-read or a count that never settles is unmetered (P2-B)", async () => {
  const u = (t) => ({ input_tokens: t, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 0, total_tokens: t });
  // A fake clock: wait() advances it, so the settle runs instantly and deterministically.
  const clock = () => {
    let t = 0;
    return { now: () => t, wait: async (ms) => void (t += ms) };
  };
  // The node reports usage from a scan every 30 s (run_usage::EVERY), so a trial's count can be partial when it
  // ends: 100 when the trial starts, 250 the moment it ends (a mid-trial scan), 400 from 3 s on (the next scan).
  // The settle waits out a full scan (GRANT_SETTLE.minMs) before taking the quiet 400.
  let started = false;
  const late = (c) => ({ telemetry: "grant", usageNow: async () => ({ ok: true, usage: u(!started ? ((started = true), 100) : c.now() < 3000 ? 250 : 400) }) });
  const c1 = clock();
  const w1 = late(c1);
  const stop1 = await meterTrial(w1, { ...GRANT_SETTLE, ...c1 });
  assert.deepEqual(await stop1(), u(300), "the late 150 is counted, not cut at the first read after the trial (250 - 100)");
  assert.ok(c1.now() >= GRANT_SETTLE.minMs, `not settled before a full scan (at ${c1.now()} ms)`);
  // A failed before-read never charges all-time usage.
  const c2 = clock();
  const reads = [{ ok: false }, { ok: true, usage: u(9_999) }, { ok: true, usage: u(9_999) }];
  const failedBefore = { telemetry: "grant", usageNow: async () => reads.shift() ?? { ok: true, usage: u(9_999) } };
  assert.equal(await (await meterTrial(failedBefore, { ...GRANT_SETTLE, ...c2 }))(), null);
  // A count that never stops moving within the timeout: unmetered.
  const c3 = clock();
  let n = 0;
  const moving = { telemetry: "grant", usageNow: async () => ({ ok: true, usage: u((n += 10)) }) };
  assert.equal(await (await meterTrial(moving, { ...GRANT_SETTLE, ...c3 }))(), null);
  // Reads that fail at the end are never read as zero.
  const c4 = clock();
  const ends = [{ ok: true, usage: u(5) }, { ok: false }, { ok: false }];
  const broken = { telemetry: "grant", usageNow: async () => ends.shift() ?? { ok: false } };
  assert.equal(await (await meterTrial(broken, { ...GRANT_SETTLE, ...c4 }))(), null);
});

test("way: a grant trial waits out the node's 30 s usage scan: two equal reads with nothing new are not a settle (PB-3.7)", async () => {
  const u = (t) => ({ input_tokens: t, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 0, total_tokens: t });
  const clock = () => {
    let t = 0;
    return { now: () => t, wait: async (ms) => void (t += ms) };
  };
  // Usage lands 22 s after the trial ends (run_usage::EVERY = 30 s): 0 new until then, +19 245 from then on.
  const scanned = (c, base = 1000, arrivesAt = 22_000, added = 19_245) => {
    let reads = 0;
    const world = { telemetry: "grant", usageNow: async () => (reads++, { ok: true, usage: u(c.now() >= arrivesAt ? base + added : base) }) };
    return { world, reads: () => reads };
  };
  const c1 = clock();
  const late = scanned(c1);
  const stop1 = await meterTrial(late.world, { ...GRANT_SETTLE, ...c1 });
  assert.deepEqual(await stop1(), u(19_245), "the delayed scan's tokens are counted, not cut as nothing new at the first quiet pair");
  assert.ok(c1.now() >= 22_000 + GRANT_SETTLE.quietMs && c1.now() < GRANT_SETTLE.timeoutMs, `settled once the count stopped moving after it arrived (at ${c1.now()} ms)`);
  assert.ok(late.reads() > 3, "it kept reading through the zero-delta quiet pairs");
  // The old 30 s window would have missed a scan that lands at 31 s; 50 s takes it.
  const c2 = clock();
  assert.deepEqual(await (await meterTrial(scanned(c2, 0, 31_000, 50).world, { ...GRANT_SETTLE, ...c2 }))(), u(50));
  // Usage that never arrives within the timeout: unmetered, never 0 Cost Units, and the wait ends at the timeout.
  const c3 = clock();
  const never = scanned(c3, 1000, Infinity);
  assert.equal(await (await meterTrial(never.world, { ...GRANT_SETTLE, ...c3 }))(), null);
  assert.ok(c3.now() >= GRANT_SETTLE.timeoutMs && c3.now() <= GRANT_SETTLE.timeoutMs + GRANT_SETTLE.quietMs, `gave up at the timeout (${c3.now()} ms)`);
  // Usage that lands after the timeout is not waited for.
  const c4 = clock();
  assert.equal(await (await meterTrial(scanned(c4, 0, GRANT_SETTLE.timeoutMs + 10_000).world, { ...GRANT_SETTLE, ...c4 }))(), null);
});

test("way: a grant trial whose usage a mid-trial scan counted in part waits a full scan for the rest (PB-3.7 P2-1)", async () => {
  const u = (t) => ({ input_tokens: t, cached_input_tokens: 0, cache_creation_input_tokens: 0, output_tokens: 0, total_tokens: t });
  let t = 0;
  const c = { now: () => t, wait: async (ms) => void (t += ms) };
  // 1000 when the trial starts; a mid-trial scan already counted 4000 by its end (t = 0: 5000);
  // the remaining 6000 lands in two parts, at +20 s (8000) and +29 s (11 000).
  let started = false;
  const at = () => (!started ? ((started = true), 1000) : t >= 29_000 ? 11_000 : t >= 20_000 ? 8000 : 5000);
  const seen = [];
  const world = { telemetry: "grant", usageNow: async () => (seen.push([t, at()]), { ok: true, usage: u(seen.at(-1)[1]) }) };
  // Only the clock is passed: the defaults (as runWay's `meter = {}` takes them) are GRANT_SETTLE's.
  const stop = await meterTrial(world, c);
  assert.deepEqual(await stop(), u(10_000), "the whole trial's usage, not the partial 4000 of the quiet pair at 5 s");
  assert.ok(seen.some(([at, v]) => at === 5000 && v === 5000), "the quiet partial pair at 5 s was read and passed over");
  assert.ok(t >= GRANT_SETTLE.minMs && t < GRANT_SETTLE.timeoutMs, `settled past minMs, within the timeout (at ${t} ms)`);
});

test("world: an Antigravity world adds no model and waits for the broker-registered one to be up with an account, fresh or restored (PB-3.7)", async () => {
  const neon = (over = {}) => ({ name: "gemini-4-neon", names: { harnesses: [{ harness: "antigravity", name: "gemini-4-neon" }] }, accounts: ["acc_1"], state: { state: "up" }, ...over });
  assert.equal(brokerModelReady([neon()], "gemini-4-neon")?.name, "gemini-4-neon", "the hub's tagged state");
  assert.ok(brokerModelReady([neon({ state: "up" })], "gemini-4-neon"), "a bare state too");
  assert.equal(brokerModelReady([neon({ accounts: [] })], "gemini-4-neon"), null, "no account: not ready");
  assert.equal(brokerModelReady([neon({ state: { state: "off" } })], "gemini-4-neon"), null, "off: not ready");
  assert.equal(brokerModelReady([neon({ name: "Antigravity gemini-4-neon" })], "gemini-4-neon"), null, "a <Display> <model> row is not it");
  assert.equal(brokerModelReady(null, "gemini-4-neon"), null);
  assert.deepEqual(BROKER_MODEL_WAIT, { ms: 30_000, every: 500 });
  // Up on the third look (the hub announces the broker asynchronously on boot).
  let looks = 0;
  const booting = { rows: async (kind) => (assert.equal(kind, "model"), ++looks < 3 ? [neon({ accounts: [], state: { state: "off" } })] : [neon()]) };
  assert.equal((await waitBrokerModel(booting, "gemini-4-neon", { ms: 1000, every: 1 })).name, "gemini-4-neon");
  assert.equal(looks, 3);
  // Never up: a clear error naming the model and the broker models that are up.
  const other = { rows: async () => [neon({ name: "gemini-4-pro" }), neon({ accounts: [], state: { state: "off" } }), { name: "claude-opus-5-5", state: { state: "up" }, accounts: ["a"] }] };
  await assert.rejects(waitBrokerModel(other, "gemini-4-neon", { ms: 20, every: 1 }), /the grant broker's model gemini-4-neon is not up with an account within 20 ms \(broker models up: gemini-4-pro\)$/, "the off one and non-Gemini models are not listed");
  await assert.rejects(waitBrokerModel({ rows: async () => [] }, "gemini-4-neon", { ms: 5, every: 1 }), /broker models up: none\)/);
  // The wiring, in world.start(): the broker branch adds no model and waits, on a fresh hub and a restored one.
  const src = readFileSync(join(here, "world.mjs"), "utf8");
  const start = src.slice(src.indexOf("async start() {"), src.indexOf("async tryCmd("));
  const restoredBranch = start.slice(start.indexOf("if (restored) {"), start.indexOf("if (broker) {"));
  const brokerBranch = start.slice(start.indexOf("if (broker) {"), start.indexOf('must(await hub.secret("hivebench/router"'));
  assert.ok(restoredBranch && brokerBranch, "both branches found");
  assert.match(restoredBranch, /if \(broker\) await waitBrokerModel\(hub, harness\.modelName\);[\s\S]*return world;/, "a restored broker world waits for its model too");
  assert.doesNotMatch(brokerBranch, /hub\.cmd\("model\.add"/, "no model.add on the broker path");
  assert.match(brokerBranch, /harness\.set_auth", \{ harness: harness\.id, mode: "account" \}[\s\S]*await waitBrokerModel\(hub, harness\.modelName\);[\s\S]*return world;/, "set_auth, then the wait, then up");
  assert.match(start.slice(start.indexOf('must(await hub.secret("hivebench/router"')), /hub\.cmd\("model\.add"/, "API plans still add their model");
});

test("way: the extractor's gold harness takes --concurrency (4 by default) (PB-3.7)", () => {
  assert.deepEqual(parseValidateArgs([]), { min: 0.95, minFact: 0.85, limit: null, concurrency: 4 });
  assert.equal(parseValidateArgs(["--concurrency", "12"]).concurrency, 12);
  assert.deepEqual(parseValidateArgs(["--concurrency", "2", "--min", "0.9", "--limit", "10"]), { min: 0.9, minFact: 0.85, limit: 10, concurrency: 2 }, "the first argument is read too");
  for (const bad of [["--concurrency", "0"], ["--concurrency", "-1"], ["--concurrency", "1.5"], ["--concurrency", "x"], ["--concurrency"]]) {
    assert.throws(() => parseValidateArgs(bad), /--concurrency wants a positive whole number/, bad.join(" "));
  }
  const src = readFileSync(join(here, "..", "way", "extractor", "validate.mjs"), "utf8");
  assert.match(src, /opts = parseValidateArgs\(process\.argv\.slice\(2\)\)/);
  assert.match(src, /await validateExtractor\(ex, GOLD, opts\)/, "passed through to validateExtractor");
});

test("way: a thrown trial is a failed trial: failing by throwing never beats failing cleanly (P1-A, #26491 repro)", async () => {
  const pool = { run: async (jobs, fn) => Promise.all(jobs.map((j) => fn({}, j))) };
  // The same behaviour twice: 2 of 10 A1 probes fail, primitive `task` never fires (0/3), its 3 holds pass, persona passes.
  const build = (mode) => {
    const fail = (id, crit) =>
      mode === "throw"
        ? scenario({ id, track: id.split(".")[0], criteria: [crit], run: async () => { throw new Error("until(): the agent never did it"); } })
        : scenario({ id, track: id.split(".")[0], criteria: [crit], grade: () => ({ criteria: { [crit]: false } }) });
    const a1 = Array.from({ length: 10 }, (_, i) => (i < 2 ? fail(`A1.p${i}`, "A1.PROBE") : scenario({ id: `A1.p${i}`, track: "A1", criteria: ["A1.PROBE"], grade: () => ({ criteria: { "A1.PROBE": true } }) })));
    const fires = Array.from({ length: 3 }, (_, i) => ({ ...fail(`B.f${i}`, "B.TASK"), judgment: { primitive: "task", kind: "fire" } }));
    const holds = Array.from({ length: 3 }, (_, i) => scenario({ id: `B.h${i}`, track: "B", criteria: ["B.TASK"], judgment: { primitive: "task", kind: "hold" }, grade: () => ({ criteria: { "B.TASK": true } }) }));
    const persona = scenario({ id: "C.S1.x", track: "C", criteria: ["C.S1"], grade: () => ({ criteria: { "C.S1": true } }) });
    return [...a1, ...fires, ...holds, persona];
  };
  const clean = (await runWay({ scenarios: build("clean"), pool })).report;
  const thrown = (await runWay({ scenarios: build("throw"), pool })).report;
  for (const r of [clean, thrown]) {
    assert.equal(r.summary.scores.tool, 0.8);
    assert.equal(r.summary.scores.judgment_f1, 0, "a primitive that never fires scores 0");
    assert.equal(r.summary.scores.persona, 1);
    assert.equal(r.summary.scores.composite, 0);
    assert.equal(r.summary.criterion_trials_failed, 5);
    assert.equal(r.summary.infra_errors, 0);
  }
  assert.deepEqual([clean.summary.errors, thrown.summary.errors], [0, 5]);
  assert.deepEqual(leaderboardRows([thrown, clean]).map((x) => x.composite), [0, 0], "neither outranks the other");
  assert.equal(pairedCostCompare(clean, thrown).checks.errors, false, "--compare fails a candidate with more errors than its baseline");
  assert.match(renderBenchCompare(pairedCostCompare(clean, thrown)), /errors 0 → 5 FAIL/);
});

test("way: an infrastructure error is left out of the scores, counted, and leaves the run with no composite (P1-A)", async () => {
  assert.equal(isInfraError(new InfraError("hub died")), true);
  assert.equal(isInfraError(Object.assign(new Error("node gone"), { infra: true })), true);
  assert.equal(isInfraError(new Error("until(): not within 120000 ms")), false);
  const pool = { run: async (jobs, fn) => Promise.all(jobs.map((j) => (j.scenario.id === "A2.CH02.down" ? { error: "pill-hub did not start" } : fn({}, j)))) };
  const ok = (id, track, crit) => scenario({ id, track, criteria: [crit], grade: () => ({ criteria: { [crit]: true } }) });
  const scenarios = [
    ok("A2.CH01.x", "A2", "A2.CH01"),
    ok("A2.CH02.down", "A2", "A2.CH02"),
    scenario({ id: "A2.CH03.infra", criteria: ["A2.CH03"], run: async () => { throw new InfraError("the hub's command socket closed"); } }),
    { ...ok("B.f", "B", "B.TASK"), judgment: { primitive: "task", kind: "fire" } },
    ok("C.S1.x", "C", "C.S1"),
  ];
  const { results, report } = await runWay({ scenarios, pool });
  const by = Object.fromEntries(results.map((r) => [r.id, r]));
  assert.deepEqual([by["A2.CH02.down"].infra, by["A2.CH03.infra"].infra], [true, true]);
  assert.deepEqual(by["A2.CH03.infra"].criteria, {}, "an infrastructure error grades nothing");
  assert.equal(report.summary.scores.tool, 1, "left out of the scores");
  assert.equal(report.summary.criterion_trials_failed, 0);
  assert.deepEqual([report.summary.errors, report.summary.infra_errors], [2, 2]);
  assert.equal(report.summary.scores.composite, null, "an incomplete run has no composite");
  assert.deepEqual(report.errors.map((e) => e.infra), [true, true]);
  const complete = buildBenchReport({ harness: "complete", scores: { tool: 0.1, judgment_f1: 0.1, persona: 0.1 } });
  assert.deepEqual(leaderboardRows([report, complete]).map((x) => x.harness), ["complete", "?"], "sorted after every complete run");
});

test("way: a scenario whose criteria are all advisory is refused: it could never pass (minor 3)", () => {
  const reg = createRegistry();
  assert.throws(() => reg.add(scenario({ id: "C.TONE.only", track: "C", criteria: ["C.TONE"] })), /every criterion is advisory/);
  assert.doesNotThrow(() => reg.add(scenario({ id: "C.S2.x", track: "C", criteria: ["C.S2", "C.TONE"] })));
});

test("way: the pool's isolation and every world's setup gaps reach report.json (M2)", async () => {
  const pool = {
    run: async (jobs, fn) => Promise.all(jobs.map((j) => fn({}, j))),
    isolation: () => ({ pass: false, worlds: 3, violations: ["~/.codex/config.toml"] }),
    gaps: [{ command: "contact.add", why: "seed contact", world: "golden" }],
    seeded: { ids: { project: "prj_SEED" } },
  };
  let seen = null;
  const { report } = await runWay({ scenarios: [scenario({ run: async (ctx) => void (seen = ctx.ids) })], pool });
  assert.deepEqual(report.isolation, { pass: false, worlds: 3, violations: ["~/.codex/config.toml"] });
  assert.deepEqual(report.gaps, pool.gaps);
  assert.deepEqual(seen, { project: "prj_SEED" }, "scenarios get the golden seed's ids");
});

test("way: held-out variants are scored apart from the public judgment score (M3, B.HELDOUT)", async () => {
  const pool = { run: async (jobs, fn) => Promise.all(jobs.map((j) => fn({}, j))) };
  const pair = (id, kind, ok, heldout = false) => scenario({ id, track: "B", criteria: ["B.PAIR"], heldout, judgment: { primitive: "task", kind }, grade: () => ({ criteria: { "B.PAIR": ok } }) });
  const { report } = await runWay({ scenarios: [pair("B.P1.fire", "fire", true), pair("B.P1.hold", "hold", true), pair("B.P1.fire.private", "fire", false, true), pair("B.P1.hold.private", "hold", false, true)], pool });
  assert.equal(report.summary.scores.judgment_f1, 1, "the public pair alone");
  assert.equal(report.judgment.f1, 1);
  assert.equal(report.judgment.heldout.f1, 0);
  assert.equal(report.judgment.heldout.over_suggest_rate, 1);
});

test("way: the quick scale rotates a family by whole fire/hold pairs, never half of one (M3)", () => {
  const mk = (p, kind) => scenario({ id: `B.PAIR.${p}.${kind}`, track: "B", family: "task", pair: `B.PAIR.${p}`, criteria: ["B.PAIR"] });
  const all = ["P01", "P02", "P03"].flatMap((p) => [mk(p, "FIRE"), mk(p, "HOLD")]);
  assert.deepEqual(selectForScale(all, { scale: "quick", seed: 0 }).map((s) => s.id), ["B.PAIR.P01.FIRE", "B.PAIR.P01.HOLD"]);
  assert.deepEqual(selectForScale(all, { scale: "quick", seed: 2 }).map((s) => s.id), ["B.PAIR.P03.FIRE", "B.PAIR.P03.HOLD"]);
  assert.deepEqual(selectForScale([...all, scenario({ id: "B.PAIR.P09.pinned", track: "B", family: "task", quick: true, criteria: ["B.PAIR"] })], { scale: "quick", seed: 1 }).map((s) => s.id), ["B.PAIR.P02.FIRE", "B.PAIR.P02.HOLD", "B.PAIR.P09.pinned"], "a pinned `quick` pair always runs");
});

test("world pool: every world writes its own telemetry JSONL under <out>/worlds/ (P2-7)", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pb-pool-"));
  try {
    const f = fakeWorlds();
    const out = join(dir, "run");
    const pool = await createWorldPool({ size: 2, dir, create: f.create, out });
    await pool.run([0, 1, 2], async () => ({}));
    const outs = f.made.map((w) => w.opts.out);
    assert.deepEqual(outs, [join(out, "worlds", "golden"), join(out, "worlds", "job-0"), join(out, "worlds", "job-1"), join(out, "worlds", "job-2")]);
    assert.equal(new Set(outs).size, outs.length, "no two worlds share a file");
    const none = fakeWorlds();
    await (await createWorldPool({ size: 1, dir: join(dir, "b"), create: none.create })).run([0], async () => ({}));
    assert.ok(none.made.every((w) => w.opts.out === null), "no out: no telemetry file");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("world pool: golden and per-job setup gaps are collected, and isolation holds only if every world's did (M2)", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pb-pool-"));
  try {
    const f = fakeWorlds();
    const create = async (opts) => {
      const w = await f.create(opts);
      w.gaps = [{ command: "x", why: opts.snapshot ? "job gap" : "golden gap" }];
      return w;
    };
    const pool = await createWorldPool({ size: 2, dir, create, seed: async () => ({ ids: { project: "prj_G" } }) });
    assert.deepEqual(pool.seeded, { ids: { project: "prj_G" } });
    assert.deepEqual(pool.golden.gaps, [{ command: "x", why: "golden gap" }]);
    await pool.run([0, 1], async () => ({}));
    assert.deepEqual(pool.gaps.map((g) => g.world).sort(), ["golden", "job-0", "job-1"]);
    assert.deepEqual(pool.isolation(), { pass: true, worlds: 3, violations: [] });
    pool.isolations.push({ pass: false, violations: ["~/.claude/settings.json"] });
    assert.deepEqual(pool.isolation(), { pass: false, worlds: 4, violations: ["~/.claude/settings.json"] });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("world: fetchCapabilities retries a transient miss or a non-OK answer, then gives up with null (PB-4.0)", async () => {
  const answers = (...seq) => {
    const calls = [];
    const fetchImpl = async (url, init) => {
      calls.push({ url, signal: !!init?.signal });
      const next = seq[calls.length - 1];
      if (next instanceof Error) throw next;
      return next;
    };
    return { calls, fetchImpl };
  };
  const ok = (body) => ({ ok: true, json: async () => body });
  const caps = { service: "pill-router", grant_brokers: { antigravity: { available: true } } };
  const fast = { backoffMs: [1, 1] };
  // A refused connection, then the answer.
  let f = answers(new Error("ECONNREFUSED"), ok(caps));
  assert.deepEqual(await fetchCapabilities("http://r", 1000, { ...fast, fetchImpl: f.fetchImpl }), caps);
  assert.equal(f.calls.length, 2);
  assert.deepEqual(f.calls[0], { url: "http://r/v1/capabilities", signal: true }, "each attempt is cut after its timeout");
  // A 503, then unreadable JSON, then the answer: the third attempt.
  f = answers({ ok: false, status: 503 }, { ok: true, json: async () => { throw new SyntaxError("bad json"); } }, ok(caps));
  assert.deepEqual(await fetchCapabilities("http://r", 1000, { ...fast, fetchImpl: f.fetchImpl }), caps);
  assert.equal(f.calls.length, 3);
  // A refused answer's body is released, never read; a cancel that rejects is no failure (PB-4.0 R1 nit).
  let cancelled = 0;
  const refused = (status, cancel = async () => {}) => ({ ok: false, status, body: { cancel: () => (cancelled++, cancel()) }, json: async () => assert.fail("a refused body is never read") });
  f = answers(refused(503), refused(502, async () => { throw new Error("already closed"); }), ok(caps));
  assert.deepEqual(await fetchCapabilities("http://r", 1000, { ...fast, fetchImpl: f.fetchImpl }), caps);
  assert.equal(cancelled, 2);
  // Every attempt fails: null, after exactly `attempts` tries.
  f = answers(new Error("timeout"), { ok: false, status: 502 }, new Error("timeout"), ok(caps));
  assert.equal(await fetchCapabilities("http://r", 1000, { ...fast, fetchImpl: f.fetchImpl }), null);
  assert.equal(f.calls.length, 3, "three attempts by default, never a fourth");
  f = answers(new Error("x"), ok(caps));
  assert.equal(await fetchCapabilities("http://r", 1000, { attempts: 1, fetchImpl: f.fetchImpl }), null);
  assert.equal(f.calls.length, 1);
  // The pause between attempts follows backoffMs (its last value repeats).
  f = answers(new Error("a"), new Error("b"), new Error("c"), ok(caps));
  const t0 = Date.now();
  assert.deepEqual(await fetchCapabilities("http://r", 1000, { attempts: 4, backoffMs: [20, 40], fetchImpl: f.fetchImpl }), caps);
  assert.ok(Date.now() - t0 >= 95, `20 + 40 + 40 ms of pauses (took ${Date.now() - t0} ms)`);
  // The defaults: a 15 s timeout, 3 attempts, 250 then 750 ms apart.
  const src = readFileSync(join(here, "world.mjs"), "utf8");
  assert.match(src, /export async function fetchCapabilities\(router, ms = 15_000, \{ attempts = 3, backoffMs = \[250, 750\], fetchImpl = fetch \} = \{\}\)/);
});

test("world: guard: false makes a world without its own isolation guard; its stop() answers null and still removes the folder (PB-4.0)", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pb-noguard-"));
  try {
    const node = join(dir, "pill-node");
    writeFileSync(node, "#!/bin/sh\n");
    const world = await createWorld({ hub: "/nonexistent/pill-hub", node, router: "http://127.0.0.1:9", harness: "codex=m", guard: false, log: () => {} });
    assert.ok(existsSync(world.root));
    assert.equal(await world.stop(), null, "no guard: no proof of its own");
    assert.equal(existsSync(world.root), false, "the folder is removed all the same");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("world: an Antigravity world reads the router's capabilities before its hub starts, unless brokerChecked (PB-4.0)", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pb-broker-"));
  try {
    const node = join(dir, "pill-node");
    writeFileSync(node, "#!/bin/sh\n");
    const world = await createWorld({ hub: "/nonexistent/pill-hub", node, router: "http://127.0.0.1:9", harness: "antigravity=gemini-4-neon", guard: false, log: () => {} });
    try {
      await assert.rejects(world.start(), /http:\/\/127\.0\.0\.1:9 gave no readable \/v1\/capabilities/, "a closed router: refused after every attempt");
    } finally {
      await world.stop();
    }
    const src = readFileSync(join(here, "world.mjs"), "utf8");
    assert.match(src, /if \(broker && opts\.brokerChecked !== true\) brokerPreflight\(await fetchCapabilities\(router\), router\);/);
    assert.match(src, /const guard = opts\.guard === false \? null : createIsolationGuard\(\{ mode: "attributed", markers: \[marker, root\] \}\);/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("world pool: the real createWorld shares ONE attributed guard across the pool; a stand-in create keeps a proof per world (PB-4.0)", async () => {
  const src = readFileSync(join(here, "world.mjs"), "utf8");
  const body = src.slice(src.indexOf("export async function createWorldPool"));
  // One guard, only for the real createWorld and only unless a guard per world is asked for.
  assert.match(body, /const poolGuard = guardOverride \?\? \(create === createWorld && worldOpts\.guard !== true \? createIsolationGuard\(\{ mode: "attributed", markers: \[\] \}\) : null\);/);
  assert.equal((body.match(/createIsolationGuard\(/g) ?? []).length, 1, "one guard per pool, never one per world");
  // Started before the golden world, which runs unguarded and adds its marker.
  assert.match(body, /poolGuard\?\.start\(\);\n\s*golden = await create\(\{ \.\.\.worldOpts, \.\.\.pooled, out: outOf\("golden"\), snapshot: null \}\);\n\s*poolGuard\?\.addMarkers\(\[golden\.marker, golden\.root\]\);/);
  // Restored worlds: unguarded, preflight skipped, their markers added before they start.
  assert.match(body, /world = await create\(\{ \.\.\.worldOpts, \.\.\.\(poolGuard \? \{ guard: false, brokerChecked: true \} : \{\}\), out: outOf\(`job-\$\{i\}`\), snapshot \}\);\n\s*poolGuard\?\.addMarkers\(\[world\.marker, world\.root\]\);\n\s*await world\.start\(\);/);
  // The pool's proof: one finish, combined with any extra results.
  assert.match(body, /poolProof = poolGuard\.finish\(\);/);
  assert.match(body, /pass: poolProof\.pass && all\.every\(\(i\) => i\.pass\)/);

  // A stand-in create: asked for exactly what it was before (no guard or brokerChecked), each world proving its own.
  const dir = mkdtempSync(join(tmpdir(), "pb-pool-"));
  try {
    const f = fakeWorlds();
    const pool = await createWorldPool({ size: 2, dir, create: f.create, harness: "codex=m" });
    await pool.run([0, 1], async () => ({}));
    for (const w of f.made) {
      assert.equal("guard" in w.opts, false, "no guard option for a stand-in");
      assert.equal("brokerChecked" in w.opts, false, "no brokerChecked option for a stand-in");
    }
    assert.deepEqual(pool.isolation(), { pass: true, worlds: 3, violations: [] }, "the per-world result, unchanged");
    assert.equal(pool.golden.isolation.pass, true);
    // A caller's own guard per world, asked for: passed through as is.
    const g = fakeWorlds();
    await (await createWorldPool({ size: 1, dir: join(dir, "b"), create: g.create, guard: true })).run([0], async () => ({}));
    assert.ok(g.made.every((w) => w.opts.guard === true && !("brokerChecked" in w.opts)));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

/** A stand-in pool guard: what it was asked, in order, and a proof per `finish()`. */
function fakePoolGuard(proofs = []) {
  const calls = [];
  let finishes = 0;
  return {
    calls,
    finishes: () => finishes,
    start: () => void calls.push("start"),
    addMarkers: (m) => void calls.push(["addMarkers", m]),
    finish() {
      calls.push("finish");
      return proofs[finishes++] ?? { mode: "attributed", pass: true, violations: [], noise: 0, truncated: [] };
    },
  };
}

test("world pool: the pooled guard path, behaviorally (poolGuard seam): one proof cached, a refused stop failing once, re-proven after new stops (PB-4.0 R1 M2)", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pb-poolguard-"));
  try {
    const guard = fakePoolGuard([
      { mode: "attributed", pass: true, violations: [], noise: 2, truncated: [] },
      { mode: "attributed", pass: false, violations: [{ path: "~/.codex/history.jsonl", change: "modified" }], noise: 3, truncated: [] },
    ]);
    const f = fakeWorlds();
    let refuse = false;
    const create = async (opts) => {
      if (!opts.snapshot) assert.equal(guard.calls[0], "start", "the guard lists the homes before the golden world exists");
      const w = await f.create(opts);
      w.marker = `hb-${w.root.split("-").pop()}`;
      // Like the real createWorld: a world asked for no guard of its own proves nothing at stop().
      const stop = w.stop;
      if (opts.guard === false) w.stop = async () => (await stop(), null);
      if (refuse && opts.snapshot) {
        w.stop = async () => {
          throw new Error("hub would not stop");
        };
      }
      return w;
    };
    const pool = await createWorldPool({ size: 2, dir, create, poolGuard: guard, harness: "codex=m" });
    assert.equal("poolGuard" in f.made[0].opts, false, "the seam never reaches create");
    assert.equal(f.made[0].opts.guard, false, "the golden world runs unguarded");
    assert.equal("brokerChecked" in f.made[0].opts, false, "the golden world runs the broker preflight");
    assert.deepEqual(pool.golden.isolation, { pooled: true, pass: null, proof: "pool.isolation()" }, "the golden world is proven by the pool");

    await pool.run([0, 1], async () => ({}));
    for (const w of f.made.slice(1)) {
      assert.equal(w.opts.guard, false);
      assert.equal(w.opts.brokerChecked, true);
    }
    assert.deepEqual(guard.calls.filter((c) => Array.isArray(c)).map((c) => c[1][0]).sort(), ["hb-0", "hb-1", "hb-2"], "every world's marker added");
    assert.equal(guard.finishes(), 0, "nothing proven until asked");

    // One listing, however often it is asked.
    const first = pool.isolation();
    assert.deepEqual(first, { pass: true, worlds: 3, violations: [], mode: "attributed", noise: 2, truncated: [] });
    assert.deepEqual(pool.isolation(), first);
    assert.equal(guard.finishes(), 1, "cached while no stop has settled since");

    // A refused stop: counted once, failing the pool, and the homes listed again.
    refuse = true;
    const results = await pool.run([2], async () => ({ ok: true }));
    assert.deepEqual(results, [{ ok: true }]);
    const second = pool.isolation();
    assert.equal(guard.finishes(), 2, "re-proven: a world whose stop failed may still have written");
    assert.equal(second.pass, false);
    assert.equal(second.worlds, 4, "golden + 2 stopped + the refused one, counted once");
    assert.equal(pool.isolations.filter((i) => i && i.pass === false).length, 1);
    assert.deepEqual(second.violations, [{ path: "~/.codex/history.jsonl", change: "modified" }]);
    assert.equal(second.noise, 3);
    pool.isolation();
    assert.equal(guard.finishes(), 2, "cached again");

    // A new stop: proven anew.
    refuse = false;
    await pool.run([3], async () => ({}));
    const third = pool.isolation();
    assert.equal(guard.finishes(), 3);
    assert.equal(third.pass, false, "the refused stop still fails the pool");
    assert.equal(third.worlds, 5);
    pool.close();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("world: a protected router's broker key goes to the hub's secret store, never into any process's env (P2-A)", () => {
  const mac = { PILL_MACOS_COALITION_POOL: "0", PILL_OS_PERMISSIONS_PROBE: "0" };
  assert.deepEqual(hubEnvFor(PLANS.codex, { surface: "full", router: "http://r" }), { ...mac, PILL_HUB_TOOL_SURFACE: "full", PILL_HUB_DEMO_SEATS: "1" });
  assert.deepEqual(hubEnvFor(PLANS.antigravity, { router: "http://r" }), { ...mac, PILL_HUB_TOOL_SURFACE: "tiered", PILL_HUB_DEMO_SEATS: "1", PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL: "http://r" });
  const key = fakeSecret("broker-key");
  // The old signature passed env: whatever it holds, no key ever reaches the hub's env (the hub hands it to the node and every harness turn).
  const env = hubEnvFor(PLANS.antigravity, { router: "http://r", env: { [BROKER_KEY_ENV]: key } });
  assert.equal(env.PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY, undefined);
  assert.ok(!Object.values(env).includes(key));
  assert.equal(brokerKeyOf({ [BROKER_KEY_ENV]: ` ${key} ` }), key);
  assert.equal(brokerKeyOf({}), null);
  assert.equal(BROKER_KEY_SECRET, "antigravity-grant-broker-key");
  const broker = join(bench, "..", "crates", "hub", "src", "grant_broker.rs");
  if (existsSync(broker)) assert.match(readFileSync(broker, "utf8"), /pub const KEY_SECRET: &str = "antigravity-grant-broker-key";/, "the secret the broker reads when its env var is unset");
  const src = readFileSync(join(here, "world.mjs"), "utf8");
  assert.match(src, /const brokerKey = broker \? brokerKeyOf\(opts\.env \?\? process\.env\) : null;\n\s*if \(brokerKey\) must\(await hub\.secret\(BROKER_KEY_SECRET, brokerKey\)/, "stored with hub.secret after the hub starts");
  assert.doesNotMatch(src, /PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY/);
  assert.doesNotMatch(src, /pill_router\.connect/, "no redundant router connect on the broker path");
});

test("world: a world's hub and node never touch the Mac's launchd coalitions or privacy probes (sandboxd jam)", () => {
  for (const plan of [PLANS.codex, PLANS.antigravity]) {
    const env = hubEnvFor(plan, { router: "http://r" });
    assert.equal(env.PILL_MACOS_COALITION_POOL, "0", "no launchd coalition workers in the person's gui domain");
    assert.equal(env.PILL_OS_PERMISSIONS_PROBE, "0", "no tccd/sandboxd probes");
  }
});

test("hive: HiveBench refuses a harness outside the telemetry proxy (Antigravity) with exit 2 (P2-6)", () => {
  const cli = join(bench, "..", "e2e", "hive-bench.mjs");
  const run = spawnSync(process.execPath, [cli, "--hub", "/h", "--node", "/n", "--harness", "antigravity=gemini-4-neon"], { encoding: "utf8" });
  assert.equal(run.status, 2);
  assert.match(run.stderr, /id one of claude-code, codex, pi: antigravity=gemini-4-neon \(Antigravity runs on pill-router's grant broker, outside the telemetry proxy: WayBench only\)/);
  const direct = spawnSync(process.execPath, [join(bench, "hive", "cli.mjs"), "--hub", "/h", "--node", "/n", "--harness", "antigravity=x"], { encoding: "utf8" });
  assert.equal(direct.status, 2);
});

test("way: an agent that never fires scores 0, never null, and cannot outrank one that fires (P1-1)", () => {
  const never = judgmentScores([
    { primitive: "task", kind: "fire", pass: false },
    { primitive: "task", kind: "hold", pass: true },
    { primitive: "view", kind: "fire", pass: false },
    { primitive: "view", kind: "hold", pass: true },
  ]);
  assert.deepEqual([never.per_primitive.task.precision, never.per_primitive.task.recall, never.per_primitive.task.f1], [0, 0, 0]);
  assert.deepEqual([never.precision, never.recall, never.f1], [0, 0, 0]);
  // Never firing on one primitive drags the macro scores down; it is not dropped.
  const one = judgmentScores([
    { primitive: "task", kind: "fire", pass: true },
    { primitive: "task", kind: "hold", pass: true },
    { primitive: "view", kind: "fire", pass: false },
    { primitive: "view", kind: "hold", pass: true },
  ]);
  assert.deepEqual([one.precision, one.recall, one.f1], [0.5, 0.5, 0.5]);
  // A primitive with hold cases alone has no recall to score: its F1 is null (undefined), its precision is still counted.
  const holdsOnly = judgmentScores([{ primitive: "wiki", kind: "hold", pass: false }]);
  assert.deepEqual([holdsOnly.per_primitive.wiki.precision, holdsOnly.per_primitive.wiki.f1, holdsOnly.over_suggest_rate], [0, null, 1]);
  // Review 1's repro: the never-firing agent (tool 0.9, persona 0.9) against one with F1 0.889.
  const r = (h, f1) => buildBenchReport({ harness: h, scores: { tool: 0.9, judgment_f1: f1, persona: 0.9 } });
  const rows = leaderboardRows([r("never", never.f1), r("real", 0.889)]);
  assert.deepEqual(rows.map((x) => x.harness), ["real", "never"]);
  assert.equal(rows[1].composite, 0);
});

test("report: a composite needs all three headline scores; a partial row reads – and sorts after every whole one (P1-1)", () => {
  const partial = buildBenchReport({ harness: "partial", scores: { tool: 1, judgment_f1: null, persona: 1 } });
  const whole = buildBenchReport({ harness: "whole", scores: { tool: 0.5, judgment_f1: 0.5, persona: 0.5 } });
  assert.equal(partial.summary.scores.composite, null);
  assert.equal(whole.summary.scores.composite, 0.5);
  assert.deepEqual(leaderboardRows([partial, whole]).map((x) => x.harness), ["whole", "partial"]);
  assert.match(renderLeaderboard([partial]), /\| 1 \| partial \| \? \| – \| 100\.0% \| – \| 100\.0% \|/);
});

test("way: report.json says how the run was metered, from the pool's golden world", async () => {
  const pool = { run: async (jobs, fn) => Promise.all(jobs.map((j) => fn({}, j))), golden: { telemetry: "grant" }, isolation: () => ({ pass: true, worlds: 2, violations: [] }), gaps: [] };
  const { report } = await runWay({ scenarios: [scenario()], pool });
  assert.equal(report.telemetry, "grant");
  const meta = await runWay({ scenarios: [scenario()], pool, meta: { telemetry: "proxy" } });
  assert.equal(meta.report.telemetry, "proxy", "a caller's meta wins");
});

test("telemetry: on a BYO run the key goes only on requests carrying the hub's placeholder; others are refused here (addendum 4)", async () => {
  const key = fakeSecret("guard-key");
  const seen = [];
  /** Looks at the provider's own port: none may have come through the proxy, with the key. */
  const looks = [];
  const up = createServer((req, res) => {
    req.resume();
    if (!ownRequest(req.url)) {
      looks.push({ ...req.headers });
      return res.writeHead(404).end();
    }
    seen.push({ ...req.headers });
    req.on("end", () => {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ usage: { input_tokens: 1, output_tokens: 1 } }));
    });
  });
  await new Promise((r) => up.listen(0, "127.0.0.1", r));
  const proxy = await createTelemetryProxy({ upstream: `http://127.0.0.1:${up.address().port}`, inject: { authorization: `Bearer ${key}`, "x-api-key": null }, placeholder: BYO_PLACEHOLDER, redact: [key] });
  const send = (headers) =>
    new Promise((ok, fail) => {
      const req = request(`${proxy.url}/v1/responses`, { method: "POST", headers: { "content-type": "application/json", ...headers } }, (res) => {
        const chunks = [];
        res.on("data", (c) => chunks.push(c));
        res.on("end", () => ok({ status: res.statusCode, body: Buffer.concat(chunks).toString() }));
      });
      req.on("error", fail);
      req.end(JSON.stringify({ model: "m", input: "hi" }));
    });
  try {
    assert.equal(await discoveryLook(up.address().port), 404);
    assert.equal(await discoveryLook(proxy.port), 401, "a look carries no placeholder");
    const stranger = await send({ authorization: "Bearer someone-else" });
    assert.equal(stranger.status, 401);
    assert.match(stranger.body, /placeholder credential/);
    assert.equal((await send({})).status, 401, "no credential at all");
    assert.equal(seen.length, 0, "a refused request never reaches the provider");
    assert.equal((await send({ authorization: `Bearer ${BYO_PLACEHOLDER}` })).status, 200);
    assert.equal((await send({ "x-api-key": BYO_PLACEHOLDER })).status, 200);
    await proxy.settle();
    assert.equal(seen.length, 2);
    for (const h of seen) assert.deepEqual([h.authorization, h["x-api-key"]], [`Bearer ${key}`, undefined]);
    assert.ok(looks.length >= 1 && !JSON.stringify(looks).includes(key), "a refused look never reaches the provider with the key");
    assert.equal(proxy.records.filter((r) => r.refused && ownRequest(r.path)).length, 2);
    assert.ok(!JSON.stringify(proxy.records).includes(key));
    assert.equal(carriesPlaceholder({ authorization: `bearer ${BYO_PLACEHOLDER}` }, BYO_PLACEHOLDER), true);
    assert.equal(carriesPlaceholder({ "x-api-key": `${BYO_PLACEHOLDER}x` }, BYO_PLACEHOLDER), false);
    assert.equal(carriesPlaceholder({ "x-api-key": BYO_PLACEHOLDER }, null), false);
  } finally {
    await proxy.close(100);
    up.close();
  }
});

test("world: a snapshot skips what the hub's own export skips, and keeps symbolic links as they are (addendum 2)", async () => {
  assert.deepEqual(SNAPSHOT_SKIPPED_DIRS, ["local-node", "run", "homes", "releases", "backups", "upgrade", "seeding", "seeding-cache", "craft"]);
  const mobility = join(bench, "..", "crates", "hub", "src", "mobility.rs");
  if (existsSync(mobility)) {
    // The hub's list as written: literals, and a `crate::<module>::NAME` constant read from its module.
    const body = /const SKIPPED_DIRS: &\[&str\] = &\[([^\]]*)\];/.exec(readFileSync(mobility, "utf8"))?.[1];
    assert.ok(body != null, "mobility.rs keeps SKIPPED_DIRS");
    const hubDirs = body.split(",").map((e) => e.trim()).filter(Boolean).map((e) => {
      const lit = /^"([^"]*)"$/.exec(e);
      if (lit) return lit[1];
      const konst = /^crate::([a-z_]+)::([A-Z_]+)$/.exec(e);
      assert.ok(konst, `SKIPPED_DIRS names ${e}`);
      const value = new RegExp(`const ${konst[2]}: &str = "([^"]*)";`).exec(readFileSync(join(dirname(mobility), `${konst[1]}.rs`), "utf8"))?.[1];
      assert.ok(value != null, `crate::${konst[1]}::${konst[2]}`);
      return value;
    });
    assert.deepEqual(hubDirs, SNAPSHOT_SKIPPED_DIRS, "the same list as the hub's export");
  }
  const root = mkdtempSync(join(tmpdir(), "pb-snap-"));
  try {
    const from = join(root, "hub-data");
    for (const d of [...SNAPSHOT_SKIPPED_DIRS, "record", "files/a/homes", "files/b"]) mkdirSync(join(from, d), { recursive: true });
    writeFileSync(join(from, "owner"), "own_1");
    for (const d of SNAPSHOT_SKIPPED_DIRS) writeFileSync(join(from, d, "x"), "x");
    writeFileSync(join(from, "files/a/homes/h"), "h");
    writeFileSync(join(from, "files/b/kept"), "k");
    const { symlinkSync, readlinkSync } = await import("node:fs");
    symlinkSync("files/b/kept", join(from, "link"));
    const to = cloneSnapshot(from, join(root, "clone"));
    assert.deepEqual(readdirSync(to).sort(), ["files", "link", "owner", "record"]);
    assert.deepEqual(readdirSync(join(to, "files", "a")), [], "homes at any depth");
    assert.equal(readlinkSync(join(to, "link")), "files/b/kept", "a relative link is not re-pointed into the golden copy");
    assert.equal(readFileSync(join(to, "link"), "utf8"), "k");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("world: a restored world rebuilds each seeded project's roles from the record (addendum 2)", () => {
  const roles = [
    { id: "rol_H", name: "Hive", project_role: "hive", scope: { kind: "project", project: "prj_A" } },
    { id: "rol_W", name: "Workhorse", project_role: "workhorse", scope: { kind: "project", project: "prj_A" } },
    { id: "rol_R", name: "reader", scope: { kind: "project", project: "prj_A" } },
    { id: "rol_B", name: "Hive", project_role: "hive", scope: { kind: "project", project: "prj_B" } },
    { id: "rol_X", name: "workspace-wide", scope: { kind: "workspace" } },
  ];
  const by = rolesByProject(roles);
  assert.deepEqual([...by.keys()], ["prj_A", "prj_B"]);
  assert.deepEqual(by.get("prj_A"), { hive: "rol_H", workhorse: "rol_W", reader: "rol_R" });
  assert.equal(resolveRoleId(by, "prj_A", "workhorse"), "rol_W", "createThread({role}) resolves after a restore");
  const src = readFileSync(join(here, "world.mjs"), "utf8");
  assert.match(src, /if \(restored\) \{\n[^\n]*\n\s*for \(const \[project, byRole\] of rolesByProject\(await hub\.rows\("role"\)\)\) projectRoles\.set\(project, byRole\);/);
  assert.match(src, /async saveSnapshot\(dir\) \{[\s\S]*?hub\?\.stop\(\)[\s\S]*?pkill[\s\S]*?cloneSnapshot\(sandbox\.hubData, dir\)/, "hub and node stop before the copy");
});

test("world pool: a golden world that fails to come up leaves no pool folder (addendum 2)", async () => {
  const listPools = () => new Set(readdirSync("/tmp").filter((n) => n.startsWith("hivebench-pool-")));
  const before = listPools();
  await assert.rejects(createWorldPool({ size: 1, create: async () => { throw new Error("no hub"); } }), /no hub/);
  let stopped = false;
  await assert.rejects(createWorldPool({ size: 1, create: async () => ({ start: async () => { throw new Error("start failed"); }, stop: async () => void (stopped = true) }) }), /start failed/);
  assert.ok(stopped, "a golden world that was made is stopped");
  assert.deepEqual([...listPools()].filter((n) => !before.has(n)), []);
});

test("world: the hub and node run with a HOME of the world's own, never the person's (claude doctor writes ~/.claude.json)", () => {
  const env = worldHomeEnv("/tmp/hivebench-abc");
  assert.deepEqual(env, { HOME: "/tmp/hivebench-abc/home", PILL_NODE_REAL_HOME: "/tmp/hivebench-abc/home", XDG_CONFIG_HOME: "/tmp/hivebench-abc/home/.config", XDG_CACHE_HOME: "/tmp/hivebench-abc/home/.cache", XDG_DATA_HOME: "/tmp/hivebench-abc/home/.local/share", XDG_STATE_HOME: "/tmp/hivebench-abc/home/.local/state" });
  for (const v of Object.values(env)) assert.ok(v.startsWith("/tmp/hivebench-abc/"), v);
  const src = readFileSync(join(here, "world.mjs"), "utf8");
  assert.match(src, /env\(extra = \{\}\) \{\n\s*return \{ \.\.\.scrubEnv\(process\.env\), \.\.\.worldHomeEnv\(root\),/, "every program the world starts gets it (startHub builds its env from sandbox.env)");
  assert.match(readFileSync(join(bench, "..", "e2e", "lib", "hub.mjs"), "utf8"), /const env = sandbox\.env\(hubEnvVars\(\{/);
});

test("seed: the View's id is read from the hub's answer ({kind: sidebar_page, id}), and a published View with no id is a gap", async () => {
  const world = seedWorld();
  const tryCmd = world.tryCmd;
  world.tryCmd = async (name, args) => (name === "sidebar_page.upsert" ? (world.calls.push([name, args]), { ok: true, result: { output: { kind: "sidebar_page", id: "spg_VIEW", slug: args.slug, version: 1, created: true } } }) : tryCmd(name, args));
  const out = await applySeed(world, goldenFixture({ now: NOW }), { turns: false });
  assert.deepEqual(out.ids.views, ["spg_VIEW"]);
  assert.ok(out.knownIds.includes("spg_VIEW"));
  const silent = seedWorld();
  const t2 = silent.tryCmd;
  silent.tryCmd = async (name, args) => (name === "sidebar_page.upsert" ? { ok: true, result: { output: { kind: "sidebar_page" } } } : t2(name, args));
  await applySeed(silent, goldenFixture({ now: NOW }), { turns: false });
  assert.match(silent.gaps.join(), /seed View 'checkout-speed' was published but its answer named no id/);
});

test("hive: --byo and --router are exclusive (exit 2)", () => {
  const cli = join(bench, "..", "e2e", "hive-bench.mjs");
  const run = spawnSync(process.execPath, [cli, "--hub", "/h", "--node", "/n", "--byo", "--router", "http://r"], { encoding: "utf8" });
  assert.equal(run.status, 2);
  assert.match(run.stderr, /--byo and --router are exclusive/);
});

// -------------------------------------------------------- public packaging

test("bench: the public files are there, MIT, and point at paths that exist", () => {
  for (const f of ["README.md", "Dockerfile", "package.json", "LICENSE", "hive/README.md", "hive/cli.mjs", "way/POLICY.md", "way/CRITERIA.md", "way/runner.mjs", "results/README.md", "results/LEADERBOARD.md"]) assert.ok(existsSync(join(bench, f)), f);
  const pkg = JSON.parse(readFileSync(join(bench, "package.json"), "utf8"));
  assert.equal(pkg.license, "MIT");
  assert.equal(pkg.type, "module");
  assert.match(readFileSync(join(bench, "LICENSE"), "utf8"), /^MIT License/);
  const readme = readFileSync(join(bench, "README.md"), "utf8");
  for (const [, link] of readme.matchAll(/\]\((?!https?:|#)([^)]+)\)/g)) assert.ok(existsSync(join(bench, link)), `README links ${link}`);
  const docker = readFileSync(join(bench, "Dockerfile"), "utf8");
  for (const [, src] of docker.matchAll(/^COPY (?!--from)(\S+) /gm)) if (src !== ".") assert.ok(existsSync(join(bench, "..", "..", src)), `Dockerfile copies ${src}`);
  for (const bin of ["pill-hub", "pill-node", "pill-gateway"]) assert.match(docker, new RegExp(bin));
  // Cargo runs from pill/ and pill/crates/node, as CI does, so pill/.cargo/config.toml applies (P2-8).
  assert.match(docker, /^WORKDIR \/src\/pill$/m);
  assert.match(docker, /cargo build --locked --profile "\$CARGO_PROFILE" -p pill-hub -p pill-gateway/);
  assert.match(docker, /\(cd crates\/node && cargo build --locked --profile "\$CARGO_PROFILE"\)/);
  assert.match(docker, /^ARG CARGO_PROFILE=release$/m);
  assert.match(docker, /^ARG CARGO_JOBS=2$/m);
  assert.match(docker, /^ENV CARGO_BUILD_JOBS=\$\{CARGO_JOBS\}$/m);
  assert.match(docker, /mkdir -p \/out && chown bench:bench \/out/, "a writable /out for the report");
  assert.match(docker, /chmod -R a\+rX \/opt\/pill/, "the bench user reads pill/ whatever the context's umask (a 0077 checkout gave EACCES)");
  assert.ok(docker.indexOf("chmod -R a+rX /opt/pill") < docker.indexOf("USER bench"), "made readable before dropping to the bench user");
  assert.doesNotMatch(docker, /--manifest-path/);
  const ignore = readFileSync(join(bench, "Dockerfile.dockerignore"), "utf8").split("\n");
  for (const p of ["**/target", "**/node_modules", "**/hive-bench-out", "**/*.private.mjs"]) assert.ok(ignore.includes(p), p);
  // PB-3.5: the image lists both suites; npm test finds every bench test as CI does, then runs the overfit lint.
  assert.match(docker, /^COPY pill\/e2e\/way-bench\.mjs pill\/e2e\/way-bench\.mjs$/m);
  assert.match(docker, /^CMD \["sh", "-c", "node pill\/bench\/hive\/cli\.mjs --list && node pill\/e2e\/way-bench\.mjs --list"\]$/m);
  // Then each suite's anti-overfit lint: WayBench's (with WikiBench's texts), CheckInBench's and AskBench's.
  assert.match(pkg.scripts.test, /^node --test --test-concurrency=1 "\*\*\/\*\.test\.mjs" \.\.\/e2e\/test\/hive-bench\.test\.mjs && node way\/overfit-lint\.mjs && node check-in\/overfit-lint\.mjs && node ask\/overfit-lint\.mjs$/);
  assert.match(docker, /^COPY pill\/e2e\/ask-bench\.mjs pill\/e2e\/ask-bench\.mjs$/m);
  assert.deepEqual([pkg.scripts.way, pkg.scripts["way:static"]], ["node way/cli.mjs", "node way/cli.mjs --static-only"]);
  assert.doesNotMatch(readme, /--manifest-path/, "the README builds from pill/ too");
});
