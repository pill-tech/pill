// The release gate's own judgements: its arguments, the model each harness runs, when a turn passed.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { NAMING, ROUTER_HARNESSES, candidateModels, checkModel, crashesIn, failedTries, isolationSaid, judgeTurn, modelsNoted, parseArgs, pooled, saidHi, settleMs, settledModels, usageName, verdict, whyFailed } from "../lib/release-smoke.mjs";

const path = (p) => fileURLToPath(new URL(p, import.meta.url));
const NEEDED = ["--hub", "h", "--node", "n", "--router", "http://127.0.0.1:8317"];

test("the harnesses are the ones the hub serves from pill-router", () => {
  const src = readFileSync(path("../../crates/record/src/reduce/account.rs"), "utf8");
  const list = src.match(/const PILL_ROUTER_SHIPPED: &\[&str\] = &\[([^\]]*)\]/)[1];
  assert.deepEqual([...ROUTER_HARNESSES].sort(), [...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]).sort());
});

test("arguments: defaults, and what is refused", () => {
  const got = parseArgs([...NEEDED.slice(0, 5), "http://127.0.0.1:8317//"], "linux");
  assert.equal(got.router, "http://127.0.0.1:8317");
  assert.deepEqual(got.harnesses, ROUTER_HARNESSES);
  assert.equal(got.guard, "strict");
  assert.equal(parseArgs(NEEDED, "darwin").guard, "attributed");
  assert.equal(got.strictIsolation, false);
  assert.equal(parseArgs([...NEEDED, "--strict-isolation"]).strictIsolation, true);
  assert.deepEqual(parseArgs([...NEEDED, "--harnesses", "pi, codex,pi"]).harnesses, ["pi", "codex"]);
  for (const bad of [["--hub", "h"], [...NEEDED, "--harnesses", "cursor"], [...NEEDED, "--harnesses", ","], [...NEEDED, "--turn-ms", "soon"], [...NEEDED, "--guard", "off"], [...NEEDED, "--out"], [...NEEDED, "--what"], [...NEEDED, "stray"]]) assert.throws(() => parseArgs(bad), Error, bad.join(" "));
});

test("a bad call exits 2 and starts nothing", () => {
  const r = spawnSync(process.execPath, [path("../release-os-harness-smoke.mjs"), "--hub", "/no/such/pill-hub", "--node", "/no/such/pill-node", "--router", "http://127.0.0.1:9"], { encoding: "utf8" });
  assert.equal(r.status, 2);
  assert.match(r.stderr, /no file at \/no\/such\/pill-hub/);
});

const model = (id, harnesses, wires, more = {}) => ({ id, available: true, dry: false, image_generation: false, recommended_harnesses: harnesses, wires, ...more });
const CLAUDE = [["claude-code", "opencode", "pi"], ["anthropic", "openai_chat"]];
const GPT = [["codex", "opencode", "pi"], ["openai_responses", "openai_chat"]];
const LEASED = [["antigravity"], ["antigravity_grant"]];
const OPEN = [["opencode", "pi", "muse"], ["openai_chat"]];

test("models: named for the harness, in a wire it speaks, served now, small and newest first", () => {
  const caps = {
    models: [
      model("claude-opus-5-6", ...CLAUDE),
      model("claude-haiku-4-5-20251001", ...CLAUDE),
      model("claude-haiku-5-5", ...CLAUDE),
      model("gpt-5.6-luna", ...GPT),
      model("gpt-6-luna", ...GPT),
      model("gpt-7-luna", ...GPT, { available: false }),
      model("gpt-8-luna", ...GPT, { dry: true }),
      model("gemini-4-neon", ...LEASED),
      model("gemini-4-hydrogen-high", ...LEASED),
      model("gemini-4-hydrogen", ...LEASED),
      model("gemini-nano-banana-3", ["antigravity"], [], { image_generation: true }),
      model("glm-5.3-flash", ...OPEN),
      model("kimi-k3", ...OPEN),
    ],
  };
  const of = (harness, synced) => candidateModels(harness, caps, synced).models;
  assert.deepEqual(of("claude-code"), ["claude-haiku-5-5", "claude-haiku-4-5-20251001", "claude-opus-5-6"]);
  assert.deepEqual(of("codex"), ["gpt-6-luna", "gpt-5.6-luna"]);
  assert.deepEqual(of("codex-security"), of("codex"));
  assert.deepEqual(of("antigravity"), ["gemini-4-hydrogen", "gemini-4-hydrogen-high", "gemini-4-neon"]);
  assert.equal(of("pi")[0], "glm-5.3-flash");
  assert.deepEqual(of("codex", ["gpt-5.6-luna"]), ["gpt-5.6-luna"], "only what the hub synced");
  assert.match(candidateModels("codex", caps, []).why, /none of the 4 models .* available now and synced/);
  assert.match(candidateModels("codex", { models: [] }).why, /names no model for it/);
});

test("Muse Code speaks the Responses API alone: chat-only models named for it are none it can run", () => {
  const chat = candidateModels("muse", { models: [model("glm-5.3-flash", ...OPEN), model("kimi-k3", ...OPEN), model("gpt-6-luna", ...GPT)] });
  assert.deepEqual(chat.models, []);
  assert.match(chat.why, /names 2 models for it, none served over openai_responses/);
  const both = candidateModels("muse", { models: [model("glm-5.3-flash", OPEN[0], ["openai_responses", "openai_chat"])] });
  assert.deepEqual(both, { models: ["glm-5.3-flash"], why: null });
  const named = [["codex", "opencode", "pi", "muse"], GPT[1]];
  const fixed = { models: [model("gpt-6-sol", ...named), model("gpt-5.6-luna", ...named), model("gpt-6-luna", ...named), model("glm-5.3-flash", ["opencode", "pi"], ["openai_chat"])] };
  assert.deepEqual(candidateModels("muse", fixed).models, ["gpt-6-luna", "gpt-5.6-luna", "gpt-6-sol"], "named for Responses models: the newest small one first");
});

test("pooled runs every one, no more at once than asked, and answers in order", async () => {
  let now = 0;
  let most = 0;
  const out = await pooled([5, 1, 3, 2], 2, async (n) => {
    most = Math.max(most, ++now);
    await new Promise((r) => setTimeout(r, n * 4));
    now--;
    return n * 10;
  });
  assert.deepEqual(out, [50, 10, 30, 20]);
  assert.equal(most, 2);
  assert.deepEqual(await pooled([], 3, () => assert.fail("nothing to run")), []);
});

test("a turn passes only when it completed, said HI and called nothing", () => {
  for (const said of ["HI", " hi.\n", "**HI**", '"Hi!"']) assert.ok(saidHi(said), said);
  for (const said of ["", "HI there", "This", "HI HI", "Error: hi"]) assert.ok(!saidHi(said), said);
  const done = { how: "completed" };
  assert.deepEqual(judgeTurn({ ended: done, reply: "HI" }), { pass: true, why: null });
  assert.match(judgeTurn({ ended: null, reply: "HI" }).why, /did not end/);
  assert.match(judgeTurn({ ended: { how: "failed", reason: "no account" }, reply: "HI" }).why, /failed: no account/);
  assert.match(judgeTurn({ ended: done, reply: " " }).why, /no reply/);
  assert.match(judgeTurn({ ended: done, reply: "Hello" }).why, /not HI/);
  assert.match(judgeTurn({ ended: done, reply: "HI", actions: [4] }).why, /1 tool$/);
});

test("a report that cannot be written exits 2 before anything starts", () => {
  const r = spawnSync(process.execPath, [path("../release-os-harness-smoke.mjs"), "--hub", process.execPath, "--node", process.execPath, "--router", "http://127.0.0.1:9", "--harnesses", "pi", "--out", "/dev/null/report.json"], { encoding: "utf8" });
  assert.equal(r.status, 2, r.stderr);
  assert.match(r.stderr, /--out: /);
});

test("a run that cannot start says so in its report, which is written though the run's folder is gone", () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-rel-test-"));
  try {
    const out = join(dir, "new", "report.json");
    // `false` is no pill-hub: its `--version` fails.
    const bin = ["/usr/bin/false", "/bin/false"].find((p) => spawnSync(p).status === 1);
    const r = spawnSync(process.execPath, [path("../release-os-harness-smoke.mjs"), "--hub", bin, "--node", bin, "--router", "http://127.0.0.1:9", "--harnesses", "pi", "--out", out], { encoding: "utf8", env: { ...process.env, HOME: dir } });
    assert.equal(r.status, 1, r.stderr);
    const report = JSON.parse(readFileSync(out, "utf8"));
    assert.equal(report.pass, false);
    assert.equal(report.complete, false);
    assert.equal(report.error, "a packaged program does not run");
    assert.deepEqual(report.leftovers, []);
    assert.match(r.stdout, /complete: false \(1 harnesses/);
    assert.match(r.stdout, /FAIL 0\/1/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const mark = (turn) => ({ entry: null, turn });

test("the model is verified by its usage alone; the transcript can only tell against it", () => {
  const entries = [{ entry: { kind: "message" }, turn: null }, mark({ mark: "started", model: "gpt-5.6-luna" }), { entry: { kind: "text", text: "HI" } }, mark({ mark: "ended", error: null })];
  assert.deepEqual(modelsNoted(entries), ["gpt-5.6-luna"]);
  assert.deepEqual(modelsNoted([mark({ mark: "started", model: "" })]), []);
  const ok = { verified: true, wrong: null };
  // What was asked, said back, proves nothing.
  assert.deepEqual(checkModel("codex", "gpt-6-luna", { noted: ["gpt-6-luna"] }), { verified: false, wrong: null });
  assert.deepEqual(checkModel("opencode", "glm-5.3-flash", {}), { verified: false, wrong: null });
  assert.deepEqual(checkModel("codex", "gpt-6-luna", { used: ["gpt-6-luna"], noted: ["gpt-6-luna"] }), ok);
  assert.deepEqual(checkModel("opencode", "glm-5.3-flash", { used: ["glm-5.3-flash"] }), ok);
  // Another in the usage is a swap, whatever the transcript says.
  assert.deepEqual(checkModel("codex", "gpt-6-luna", { used: ["gpt-6-sol"], noted: ["gpt-6-luna"] }), { verified: false, wrong: "it ran gpt-6-sol, not gpt-6-luna" });
  assert.match(checkModel("pi", "glm-5.3-flash", { used: ["glm-5.3-flash", "kimi-k3"] }).wrong, /ran kimi-k3/);
  assert.match(checkModel("muse", "glm-5.3-flash", { noted: ["gpt-5.6-luna"] }).wrong, /ran gpt-5\.6-luna/);
  // As usage names them: no full date stamp, no effort.
  assert.deepEqual(checkModel("claude-code", "claude-haiku-4-5-20251001", { used: ["claude-haiku-4-5"] }), ok);
  // A short stamp stays in the name, so it is another model.
  assert.deepEqual(checkModel("antigravity", "gemini-4-neon", { used: ["gemini-4-neon-0925"] }), { verified: false, wrong: "it ran gemini-4-neon-0925, not gemini-4-neon" });
  assert.deepEqual(checkModel("antigravity", "gemini-4-hydrogen", { used: ["gemini-4-hydrogen"], noted: ["gemini-4-hydrogen-high"] }), ok);
  assert.deepEqual(checkModel("antigravity", "gemini-4-hydrogen-high", { used: ["gemini-4-hydrogen"] }), ok);
  for (const other of ["gemini-4-neon-high", "gemini-4-hydrogen-lite", "gemini-4-hydrogen-lite-high"]) {
    assert.ok(checkModel("antigravity", "gemini-4-hydrogen", { noted: [other] }).wrong, other);
    assert.ok(checkModel("antigravity", "gemini-4-hydrogen", { used: [other] }).wrong, other);
  }
  assert.ok(checkModel("codex", "gpt-6-luna", { noted: ["gpt-6-luna-high"] }).wrong, "an effort is noted for Antigravity alone");
});

test("a model is named as the hub names it in its usage: the hub's own lists and cases", () => {
  const price = readFileSync(path("../../crates/hub/src/usage/price.rs"), "utf8");
  const usage = readFileSync(path("../../crates/proto/src/usage.rs"), "utf8");
  const strings = (text) => [...text.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
  const list = (src, from) => strings(src.match(from)?.[1] ?? assert.fail(`${from} is not there now`));
  assert.deepEqual(NAMING.prefixes, list(usage, /pub fn normalise_model[\s\S]*?for prefix in \[([^\]]*)\]/));
  assert.deepEqual(NAMING.regions, list(price, /const REGIONS: &\[&str\] = &\[([^\]]*)\]/));
  assert.deepEqual(NAMING.vendors, list(price, /const VENDORS: &\[&str\] = &\[([^\]]*)\]/));
  assert.deepEqual(NAMING.suffixes, list(price, /const EFFORT: &\[&str\] = &\[([^\]]*)\]/));
  assert.deepEqual(NAMING.tags, list(price, /fn is_snapshot_tag[\s\S]*?\n    \[([^\]]*)\]\.iter\(\)/));
  // The table price.rs holds its own `resolve` to.
  const at = price.indexOf('("gpt-5.1-codex-max-xhigh", "gpt-5.1-codex-max")');
  const table = [...price.slice(price.lastIndexOf("let table", at), price.indexOf("];", at)).matchAll(/^\s*\("([^"]+)", "([^"]+)"\),/gm)];
  assert.ok(at > 0 && table.length > 50, `${table.length} cases`);
  for (const [, raw, want] of table) assert.equal(usageName(raw), want, raw);
  for (const [raw, want] of [
    ["openai/gpt-5.6-luna", "gpt-5.6-luna"],
    ["gpt-5.6-luna-fast", "gpt-5.6-luna"],
    ["gpt-5.6-luna-high-fast", "gpt-5.6-luna"],
    ["gemini-helium(xhigh)", "gemini-helium"],
    ["claude-haiku-5-5[1m]", "claude-haiku-5-5"],
    ["gemini-2.5-flash-preview-09-2025", "gemini-2.5-flash-preview-09-2025"],
    ["gemini-4-neon-0925-fast", "gemini-4-neon-0925"],
    ["acme/mystery-2:free", "mystery-2"],
    ["acme-mystery-high", "acme-mystery"],
    ["acme-mystery-fast", "acme-mystery"],
    ["acme-mystery-max", "acme-mystery-max"],
    ["acme-mystery-max-high-fast", "acme-mystery-max"],
    ["acme-mystery-thinking", "acme-mystery-thinking"],
    ["acme-mystery-ultra", "acme-mystery-ultra"],
    ["gpt-6-luna-max", "gpt-6-luna"],
    ["claude-opus-5-6-thinking-high", "claude-opus-5-6"],
    ["gemini-4-neon-0925-thinking", "gemini-4-neon-0925"],
    ["gemini-4-neon-preview-max", "gemini-4-neon-preview"],
    ["gpt-5.5-pro", "gpt-5.5-pro"],
  ]) assert.equal(usageName(raw), want, raw);
});

test("a fallback pick is verified under the name usage has for it, and a swap is still seen", () => {
  const ok = { verified: true, wrong: null };
  assert.deepEqual(checkModel("muse", "openai/gpt-5.6-luna", { used: ["gpt-5.6-luna"] }), ok);
  assert.deepEqual(checkModel("antigravity", "gemini-4-helium", { used: ["gemini-helium"] }), ok);
  assert.deepEqual(checkModel("claude-code", "claude-opus-5-6-fast", { used: ["claude-opus-5-6"] }), ok);
  for (const [asked, used] of [["openai/gpt-5.6-luna", "gpt-5.6-sol"], ["gpt-5.1-codex-max", "gpt-5.1-codex"], ["gemini-4-helium", "gemini-4-neon"], ["gpt-5-mini", "gpt-5"]]) assert.match(checkModel("pi", asked, { used: [used] }).wrong, /^it ran /, asked);
});

test("a model the hub does not price: an effort is no other model, a -max, -ultra or -thinking may be", () => {
  const ok = { verified: true, wrong: null };
  for (const used of ["acme-x", "acme-x-high", "acme-x-fast"]) assert.deepEqual(checkModel("pi", "acme-x", { used: [used] }), ok, used);
  for (const used of ["acme-x-max", "acme-x-ultra", "acme-x-thinking"]) {
    assert.deepEqual(checkModel("pi", "acme-x", { used: [used] }), { verified: false, wrong: `it ran ${used}, not acme-x` });
    assert.ok(checkModel("pi", used, { used: ["acme-x"] }).wrong, used);
    assert.deepEqual(checkModel("pi", used, { used: [used] }), ok, used);
  }
  assert.deepEqual(checkModel("codex", "gpt-6-luna", { used: ["gpt-6-luna-max"] }), ok, "a priced one: the book tells it is an effort");
});

test("usage is looked at once more when all of it is in: a later request on another model is seen", async () => {
  const src = readFileSync(path("../../crates/gateway/src/server.rs"), "utf8");
  const flush = Number(src.match(/^\s*batch_every_ms: ([\d_]+),/m)[1].replaceAll("_", ""));
  for (const harness of ROUTER_HARNESSES) assert.ok(settleMs(harness) >= 2 * flush, `${harness}: ${settleMs(harness)} ms, the gateway writes every ${flush}`);
  const did = [];
  const look = (...models) => async () => (did.push("read"), models);
  const settle = async () => void did.push("settled");
  const models = await settledModels(["gpt-6-luna"], look("gpt-6-luna", "gpt-6-sol"), settle);
  assert.deepEqual(did, ["settled", "read"]);
  assert.match(checkModel("codex", "gpt-6-luna", { used: models }).wrong, /ran gpt-6-sol/);
  assert.deepEqual(await settledModels(["gpt-6-luna"], look(), settle), ["gpt-6-luna"], "a second look that fails loses nothing");
  did.length = 0;
  assert.deepEqual(await settledModels(null, look("x"), settle), []);
  assert.deepEqual(did, [], "no usage came: nothing to wait for");
});

test("Antigravity's second look comes after the node has read its session file again", () => {
  const src = readFileSync(path("../../crates/node/src/run_usage.rs"), "utf8");
  const every = 1000 * Number(src.match(/^pub const EVERY: Duration = Duration::from_secs\((\d+)\);/m)?.[1] ?? assert.fail("run_usage.rs says it another way now"));
  assert.match(src, /tokio::time::sleep\(EVERY\)/);
  // It sleeps that long between reads, so the next one ends a read later than that.
  assert.ok(settleMs("antigravity") >= every + 4000, `${settleMs("antigravity")} ms, the node reads every ${every} and the time a read takes`);
});

test("every failed try is kept, those before a pass too", () => {
  const ended = (error, outcome) => mark({ mark: "ended", error, outcome });
  assert.deepEqual(failedTries([ended("no account", "failed"), ended("refused", "failed"), { entry: { kind: "message" }, turn: null }, ended(null, "completed")]), ["no account", "refused"]);
  assert.deepEqual(failedTries([ended(null, "failed")]), ["failed"], "with no words of its own");
  assert.deepEqual(failedTries([ended(null, "completed"), mark({ mark: "started", model: "m" })]), []);
});

test("a node or gateway that crashed under the hub is seen in the hub's own words", () => {
  const src = (name) => readFileSync(path(`../../crates/hub/src/${name}.rs`), "utf8");
  assert.ok(src("local").includes(`"pill-hub: this machine's node exited ({said}); it is started again`), "local.rs says it another way now");
  assert.ok(src("local").includes(`"pill-hub: this machine's node stopped ({said})"`), "local.rs says it another way now");
  assert.ok(src("gateway").includes(`"pill-hub: the gateway exited ({exit}); it is started again"`), "gateway.rs says it another way now");
  const node = "pill-hub: this machine's node exited (signal: 11 (SIGSEGV) (core dumped)); it is started again in 1 s";
  const gateway = "pill-hub: the gateway exited (exit status: 101); it is started again";
  assert.deepEqual(crashesIn(`pill-hub: listening\n${node}\n${gateway}\n`), [{ program: "node", said: node }, { program: "gateway", said: gateway }]);
  assert.deepEqual(crashesIn("pill-hub: this machine's node stopped (exit status: 0)\npill-hub: this machine's node stopped (signal: 15 (SIGTERM))\npill-hub: the gateway without a loopback listener (process 7) stopped\n"), []);
  for (const how of ["signal: 9 (SIGKILL)", "signal: 11 (SIGSEGV)", "exit status: 101"]) assert.equal(crashesIn(`pill-hub: this machine's node stopped (${how})`).length, 1, how);
  assert.deepEqual(crashesIn(undefined), []);
});

const good = (more = {}) => ({
  error: null,
  harnesses: ROUTER_HARNESSES.map((harness) => ({ harness, pass: true, why: null })),
  crashes: [],
  supervised: { node: { pid: 5, starts: 1, last_exit: null }, gateway: { pid: 6, starts: 1, last_exit: null } },
  hub_exit: { by_itself: false, code: 0, signal: null },
  gateway_stop: { ok: true, stopped: true },
  leftovers: [],
  isolation: { pass: true, violations: [], truncated: [] },
  ...more,
});
const judged = (more, opts = {}) => verdict(good(more), { harnesses: ROUTER_HARNESSES, ...opts });

test("the verdict passes a clean run of every harness, and fails on anything that went wrong around the turns", () => {
  assert.deepEqual(judged(), { pass: true, complete: true, why: [] });
  const fails = (more, why, opts) => {
    const got = judged(more, opts);
    assert.equal(got.pass, false, String(why));
    assert.equal(got.why.length, 1, got.why.join(" | "));
    assert.match(got.why[0], why);
  };
  fails({ error: "pill-router did not sync" }, /did not sync/);
  fails({ harnesses: good().harnesses.map((h) => (h.harness === "muse" ? { ...h, pass: false, why: "refused" } : h)) }, /^muse: refused/);
  fails({ harnesses: good().harnesses.slice(1) }, /^claude-code: it was not run/);
  fails({ crashes: [{ program: "gateway", said: "it exited" }] }, /the gateway crashed/);
  fails({ supervised: { node: { starts: 3, last_exit: "signal: 11" } } }, /its node 3 times: signal: 11/);
  fails({ hub_exit: { by_itself: true, code: 0, signal: null } }, /stopped by itself/);
  fails({ hub_exit: { by_itself: false, code: 101, signal: null } }, /did not stop cleanly: exit 101/);
  fails({ hub_exit: { by_itself: false, code: null, signal: "SIGKILL" } }, /did not stop cleanly: signal SIGKILL/);
  fails({ hub_exit: null }, /never ran/);
  fails({ gateway_stop: { ok: true, stopped: false } }, /^the gateway ended by itself/);
  const gone = (gateway) => ({ gateway_stop: { ok: true, stopped: false }, supervised: { node: good().supervised.node, gateway } });
  fails(gone({ pid: null, starts: 2, last_exit: "exit status: 1" }), /^the gateway ended by itself/);
  fails(gone({ pid: null, starts: 0, last_exit: null }), /^the gateway never started: the hub had started none by the time it was stopped$/);
  const unstarted = "it could not be started: No such file or directory (os error 2)";
  fails(gone({ pid: null, starts: 0, last_exit: unstarted }), /^the gateway never started: it could not be started: No such file or directory \(os error 2\)$/);
  fails(gone(null), /^no gateway was there to stop .* not known/);
  fails({ ...gone(null), supervised: null }, /^no gateway was there to stop .* not known/);
  fails({ gateway_stop: { ok: false, error: "could not be told to stop" } }, /gateway could not be stopped: could not be told/);
  fails({ gateway_stop: { ok: true, stopped: false }, crashes: [{ program: "gateway", said: "it exited" }] }, /the gateway crashed/);
  fails({ leftovers: [{ pid: 9, command: "pill-node run" }] }, /left 1 process running/);
  fails({ leftovers: null, process_error: "ps: not there" }, /not known: ps: not there/);
  fails({ isolation: { pass: false, violations: [{}], truncated: [] } }, /1 changes to the real/);
  fails({ isolation: null }, /were not checked/);
  assert.equal(judged({ crashes: [{ program: "node", said: "x" }], supervised: { node: { starts: 2, last_exit: "x" } } }).why.length, 1, "one crash is one reason");
});

test("a listing cut short is never a plain pass, and fails where that is asked", () => {
  const isolation = { pass: true, violations: [], truncated: ["/home/a/.claude"] };
  assert.equal(isolationSaid(isolation), "PARTIAL (truncated: /home/a/.claude)");
  assert.equal(isolationSaid({ ...isolation, pass: false }), "FAIL (truncated: /home/a/.claude)");
  assert.equal(isolationSaid({ ...isolation, truncated: [] }), "PASS");
  assert.equal(isolationSaid(null), "NOT CHECKED");
  assert.equal(judged({ isolation }).pass, true);
  assert.match(judged({ isolation }, { strictIsolation: true }).why[0], /not all .* listed: \/home\/a\/\.claude/);
});

test("fewer harnesses than all may pass, and is said to be incomplete", () => {
  assert.deepEqual(judged({ harnesses: [{ harness: "pi", pass: true }] }, { harnesses: ["pi"] }), { pass: true, complete: false, why: [] });
});

test("a harness whose turn never started says so, never null", () => {
  const row = { harness: "pi", install: { ok: true }, turn: null, pass: false, why: null };
  assert.equal(whyFailed(row), "its turn never started: the run stopped before it");
  assert.equal(whyFailed({ ...row, why: "pill-node install-harness failed" }), "pill-node install-harness failed");
  assert.equal(whyFailed(undefined), "it was not run");
  const { why } = verdict(good({ error: "pill-router did not sync", harnesses: [row] }), { harnesses: ["pi"] });
  assert.deepEqual(why, ["pill-router did not sync", "pi: its turn never started: the run stopped before it"]);
  // The summary's own line says it in the same words.
  assert.ok(readFileSync(path("../release-os-harness-smoke.mjs"), "utf8").includes("`FAIL ${whyFailed(row)}`"));
});
