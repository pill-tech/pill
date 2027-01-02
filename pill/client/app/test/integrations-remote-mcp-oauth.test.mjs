// Bridge 2, a hosted MCP server's sign-in run by the hub (`integration.remote_mcp_oauth_start` / `_poll` / `_finish` /
// `_cancel`) as `api.ts` runs it and the sheet and the profile page draw it: the callback origin offered only where the
// hub can take it, each call's exact name and arguments, a wait that ends done, expired, refused or called off (once,
// on the hub too), a pasted address, a wake from the callback page, the four calls kept off the device, and a lowered
// level that signs a hosted server's profile out asked first. No page: `api.ts` compiled with the hub stood in for.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { captureBridge } from "./capture-bridge.mjs";
import { FEATURES_STUB, load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
const KINDS = source("settings/integrations/SetupKinds.tsx");
const PROFILE = source("settings/integrations/Profile.tsx");
const SHEET = source("settings/integrations/SetupSheet.tsx");

// The hub's line, stood in for: each command goes to `globalThis.__rmHub(name, args)`, which answers (or waits).
const api = await load("settings/integrations/api", {
  ...FEATURES_STUB,
  "../../sync": "const send = (name, args) => ({ answer: Promise.resolve(globalThis.__rmHub(name, args)) }); const read = async () => ({}); const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
  "@pill/sync": "const keptOffDevice = () => true;",
  "../shared": "const shared = (f) => f;",
  "../../files/stream": "const directOrigin = () => globalThis.__rmDirect ?? null;",
  "./roster.gen": "const BUNDLED_MANIFESTS = [];",
  "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
  "./types": "const LEVELS = [];",
});
const [disk] = await loadMany(["../../sync/src/disk"]);
const captures = await load("settings/oauthCapture");
/** Loaded here, with no page to listen on: a sheet's stand-in page counts who listens to it. */
const focusBack = await load("shell/focusBack");
/** When a press was made (`pressTime`), for real: a double press is told by it. */
const focusQueue = await load("asks/focusQueue");

const tick = (ms = 5) => new Promise((r) => setTimeout(r, ms));
/**
 * Waits, bounded, until `pred` answers truthy (an assertion it throws counts as not yet), polling every `intervalMs`: a
 * state reached through async hops is waited on, never raced against a fixed sleep. On a timeout the last assertion it
 * threw is rethrown (its diff intact), or else one naming `label`.
 */
async function waitFor(pred, { timeoutMs = 2000, intervalMs = 5, label = "the condition" } = {}) {
  const until = Date.now() + timeoutMs;
  for (;;) {
    let err;
    try {
      if (pred()) return;
    } catch (e) {
      err = e;
    }
    if (Date.now() >= until) throw err ?? new assert.AssertionError({ message: `timed out after ${timeoutMs} ms waiting for ${label}` });
    await tick(intervalMs);
  }
}
/** Nothing in `rows`: every row taken back. */
const bare = (rows) => rows.connections.length === 0 && rows.profiles.length === 0;
const started = (more = {}) => ({ ok: true, output: { kind: "integration_remote_mcp_oauth_started", flow_id: "rmf_1", authorize_url: "https://auth.example.com/authorize?x=1", redirect_uri: "https://hub.tail/oauth/remote-mcp/callback", callback_mode: "hub", expires_in_secs: 600, ...more } });
const stood = (state, more = {}) => ({ ok: true, output: { kind: "integration_remote_mcp_oauth", flow_id: "rmf_1", state, ...more } });

/** A hub that answers from a script: polls in turn, a finish, a cancel; every command kept. */
function hub({ polls = [stood("pending")], finish = stood("done", { tool_count: 3 }), start = started() } = {}) {
  const sent = [];
  let i = 0;
  globalThis.__rmHub = async (name, args) => {
    sent.push({ name, args });
    if (name === "integration.remote_mcp_oauth_start") return start;
    if (name === "integration.remote_mcp_oauth_cancel") return { ok: true, output: { kind: "integration_remote_mcp_oauth_cancelled", flow_id: args.flow_id, cancelled: true } };
    if (name === "integration.remote_mcp_oauth_finish") return typeof finish === "function" ? finish(args) : finish;
    if (name === "integration.remote_mcp_oauth_poll") {
      const next = polls[Math.min(i++, polls.length - 1)];
      return typeof next === "function" ? next(args) : next;
    }
    return { ok: false, reason: `unexpected ${name}` };
  };
  return sent;
}
const named = (sent, name) => sent.filter((s) => s.name === `integration.remote_mcp_oauth_${name}`);

test("the callback origin is offered only on this machine's loopback or over https", () => {
  for (const o of ["http://127.0.0.1:5173", "http://localhost:8790", "http://[::1]:3000", "https://hub.tail", "https://hub.example.ts.net"]) assert.equal(api.callbackOrigin(o), o, o);
  for (const o of ["http://192.168.1.4:8790", "http://hub.tail", "file://", "null", "", "https://user:pw@hub.tail", "https://hub.tail/path", "javascript:alert(1)", "ws://127.0.0.1:1"]) assert.equal(api.callbackOrigin(o), undefined, o);
});

test("the hub's own address is the callback's, only on a line straight to it; through a relay, none (paste)", () => {
  globalThis.__rmDirect = "https://hub.tail/";
  assert.equal(api.hubCallbackOrigin(), "https://hub.tail");
  globalThis.__rmDirect = "http://127.0.0.1:7777";
  assert.equal(api.hubCallbackOrigin(), "http://127.0.0.1:7777");
  globalThis.__rmDirect = "http://192.168.1.4:7777";
  assert.equal(api.hubCallbackOrigin(), undefined, "plain http on the network: the hub cannot take it");
  globalThis.__rmDirect = null;
  assert.equal(api.hubCallbackOrigin(), undefined, "a relay, or end to end: paste");
  assert.doesNotMatch(KINDS, /location\.origin/, "never the page's own origin (app.pill.link, capacitor://localhost)");
});

test("the callback's path and the pasted-back address are the hub's own, word for word", () => {
  const hub = readFileSync(resolve(SRC, "../../../crates/hub/src/remote_mcp_oauth.rs"), "utf8");
  const path = /pub const CALLBACK_PATH: &str = "([^"]+)";/.exec(hub)?.[1];
  const port = /pub const PASTE_PORT: u16 = (\d+);/.exec(hub)?.[1];
  assert.ok(path && port, "both are named in remote_mcp_oauth.rs");
  assert.equal(api.REMOTE_MCP_CALLBACK_PATH, path);
  assert.equal(api.REMOTE_MCP_PASTE_REDIRECT, `http://127.0.0.1:${port}/`);
  assert.match(hub, /format!\("http:\/\/127\.0\.0\.1:\{PASTE_PORT\}\/"\)/, "the hub's loopback paste address is built from PASTE_PORT");
});

test("each call names its command and its arguments exactly, and leaves out what is not given", async () => {
  const sent = hub();
  await api.remoteMcpOauthStart({ integration: "pagerduty", profile: "ipr_1", provider: "eu", fields: { region: "eu" }, secrets: { client_secret: "s3cr3t-value" }, tier: "read_only", origin: "https://hub.tail" });
  await api.remoteMcpOauthStart({ integration: "better-stack", fields: {}, secrets: {} });
  await api.remoteMcpOauthStart({ integration: "xero", own: { bounce: "https://app.pill.link" } });
  await api.remoteMcpOauthPoll("rmf_1");
  await api.remoteMcpOauthFinish("rmf_1", "http://localhost:51130/callback?code=c&state=s");
  await api.remoteMcpOauthFinish("rmf_1");
  await api.remoteMcpOauthCancel("rmf_1");
  assert.deepEqual(sent, [
    { name: "integration.remote_mcp_oauth_start", args: { integration_id: "pagerduty", profile_id: "ipr_1", provider: "eu", fields: { region: "eu" }, secrets: { client_secret: "s3cr3t-value" }, tier: "read_only", callback_origin: "https://hub.tail" } },
    { name: "integration.remote_mcp_oauth_start", args: { integration_id: "better-stack" } },
    { name: "integration.remote_mcp_oauth_start", args: { integration_id: "xero", bounce_origin: "https://app.pill.link", connected_redirect: true } },
    { name: "integration.remote_mcp_oauth_poll", args: { flow_id: "rmf_1" } },
    { name: "integration.remote_mcp_oauth_finish", args: { flow_id: "rmf_1", returned_url: "http://localhost:51130/callback?code=c&state=s" } },
    { name: "integration.remote_mcp_oauth_finish", args: { flow_id: "rmf_1" } },
    { name: "integration.remote_mcp_oauth_cancel", args: { flow_id: "rmf_1" } },
  ]);
});

test("a wait polls while pending and ends done with what the hub said; nothing is called off once it ended", async () => {
  const sent = hub({ polls: [stood("pending"), stood("pending"), stood("done", { tool_count: 7, profile: "ipr_1", integration: "better-stack" })] });
  const w = api.waitRemoteMcpOauth("rmf_1", 1);
  const end = await w.done;
  assert.equal(end.state, "done");
  assert.deepEqual([end.done.tool_count, end.done.profile], [7, "ipr_1"]);
  assert.equal(named(sent, "poll").length, 3);
  w.cancel();
  w.poke();
  await tick();
  assert.equal(named(sent, "cancel").length, 0, "a cancel after the end sends nothing");
  assert.equal(named(sent, "poll").length, 3, "a poke after the end asks nothing");
});

test("an expired sign-in, a refusal, and a poll that never reached the hub", async () => {
  hub({ polls: [stood("pending"), stood("expired")] });
  assert.equal((await api.waitRemoteMcpOauth("rmf_1", 1).done).state, "expired");
  hub({ polls: [{ ok: false, reason: "the access token is for another audience than https://mcp.example.com/mcp: refused" }] });
  assert.deepEqual(await api.waitRemoteMcpOauth("rmf_1", 1).done, { state: "failed", reason: "the access token is for another audience than https://mcp.example.com/mcp: refused" });
  const sent = hub({ polls: [{ ok: false, reason: "" }, { ok: false, reason: "" }, stood("done")] });
  assert.equal((await api.waitRemoteMcpOauth("rmf_1", 1).done).state, "done", "lost twice, then read on");
  assert.equal(named(sent, "poll").length, 3);
  hub({ polls: [{ ok: false, reason: "" }] });
  assert.equal((await api.waitRemoteMcpOauth("rmf_1", 1).done).state, "failed", "given up on after three lost polls");
});

test("a poke asks at once, one poll at a time; a cancel ends it once, on the hub too", async () => {
  let release;
  const sent = hub({ polls: [() => new Promise((r) => (release = () => r(stood("pending"))))] });
  const w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  w.poke();
  w.poke();
  w.poke();
  await waitFor(() => release, { label: "the first poll on its way" });
  await tick();
  assert.equal(named(sent, "poll").length, 1, "one poll on its way; the pokes wait for it");
  const first = release;
  release = undefined;
  first();
  await waitFor(() => release, { label: "the poll asked for the pokes" });
  assert.equal(named(sent, "poll").length, 2, "asked once more after it, for the pokes during it");
  w.cancel();
  w.cancel();
  await waitFor(() => named(sent, "cancel").length >= 1, { label: "the cancel sent to the hub" });
  await tick();
  assert.deepEqual(named(sent, "cancel").map((s) => s.args), [{ flow_id: "rmf_1" }], "sent once");
  assert.equal((await w.done).state, "cancelled");
  release();
});

test("a pasted address finishes it; one a finish already under way answers waits; a refused one is said and keeps waiting", async () => {
  let sent = hub({ polls: [stood("pending")], finish: stood("done", { tool_count: 2 }) });
  let w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  assert.equal(await w.finish("http://localhost:51122/?code=abc&state=xyz"), "");
  assert.equal((await w.done).state, "done");
  assert.deepEqual(named(sent, "finish")[0].args, { flow_id: "rmf_1", returned_url: "http://localhost:51122/?code=abc&state=xyz" });

  sent = hub({ polls: [stood("pending")], finish: stood("pending") });
  w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  assert.equal(await w.finish("http://localhost:51122/?code=abc&state=xyz"), "", "a finish under way (the vendor's own return): nothing said");
  w.cancel();
  assert.equal((await w.done).state, "cancelled");

  // A typo: the hub refuses it with the sign-in still waiting, so it is said and corrected in place.
  sent = hub({ polls: [stood("pending")], finish: { ok: false, reason: "that address is from another sign-in: paste the one this sign-in sent you to" } });
  w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  assert.equal(await w.finish("http://localhost:51122/?code=abc&state=nope"), "that address is from another sign-in: paste the one this sign-in sent you to");
  assert.equal(named(sent, "poll").length, 1, "asked again at once, and waited for before it is said");
  w.cancel();
  assert.equal((await w.done).state, "cancelled", "still waiting until then");
});

test("a pasted address whose refusal ended the sign-in says nothing of the address: the wait ends failed first", async () => {
  const BACK = "http://localhost:51122/?code=abc&state=xyz";
  const over = { ok: false, reason: "https://mcp.example.com/token refused the code: invalid_grant: the code has expired" };
  let sent = hub({ polls: [over], finish: over });
  let w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  let ended;
  void w.done.then((e) => (ended = e));
  assert.equal(await w.finish(BACK), "");
  assert.deepEqual(ended, { state: "failed", reason: over.reason }, "ended by the time the address is answered");
  assert.equal(named(sent, "poll").length, 1);

  // A poll already on its way, asked before the code was traded: its "pending" is out of date, so one more is asked.
  let release;
  sent = hub({ polls: [() => new Promise((r) => (release = () => r(stood("pending")))), over], finish: over });
  w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  w.poke();
  await waitFor(() => release, { label: "a poll on its way" });
  let said;
  const finished = w.finish(BACK).then((r) => (said = r));
  await waitFor(() => named(sent, "finish").length === 1, { label: "the finish sent" });
  await tick(20);
  assert.equal(said, undefined, "nothing said while the poll is out");
  release();
  await finished;
  assert.equal(said, "");
  assert.deepEqual(await w.done, { state: "failed", reason: over.reason });
  assert.equal(named(sent, "poll").length, 2);

  // A mistyped address during a poll is still said: the sign-in waits.
  const no = "that is not the address this sign-in sends you back to";
  release = undefined;
  hub({ polls: [() => new Promise((r) => (release = () => r(stood("pending")))), stood("pending")], finish: { ok: false, reason: no } });
  w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  w.poke();
  await waitFor(() => release, { label: "a poll on its way" });
  const typo = w.finish(BACK);
  release();
  assert.equal(await typo, no);
  w.cancel();

  // The hub not reached: said at once, whatever the poll does.
  hub({ polls: [() => new Promise(() => {})], finish: { ok: false, reason: "" } });
  w = api.waitRemoteMcpOauth("rmf_1", 60_000);
  assert.equal(await w.finish(BACK), "Pill could not reach the hub. Try again.");
  w.cancel();
});

test("a finish under way holds the sheet's deadline off until it answers", async () => {
  let answer;
  hub({ polls: [stood("pending")], finish: () => new Promise((r) => (answer = r)) });
  const w = api.waitRemoteMcpOauth("rmf_1", 60_000, 0.001);
  const sent = w.finish("http://localhost:51122/?code=abc&state=xyz");
  await new Promise((r) => setTimeout(r, api.REMOTE_MCP_DEADLINE_MARGIN_MS + 1500));
  answer(stood("done", { tool_count: 1 }));
  assert.equal(await sent, "");
  assert.equal((await w.done).state, "done", "the late finish was let land");
});

test("a sheet never waits past the hub's own deadline, and a hub never reached is said as such", async () => {
  hub({ polls: [stood("pending")] });
  const w = api.waitRemoteMcpOauth("rmf_1", 60_000, 0.001);
  const end = await Promise.race([w.done, new Promise((r) => setTimeout(() => r({ state: "still" }), api.REMOTE_MCP_DEADLINE_MARGIN_MS + 2000))]);
  assert.equal(end.state, "expired");
  hub({ polls: [{ ok: false, reason: "" }] });
  assert.deepEqual(await api.waitRemoteMcpOauth("rmf_1", 1).done, { state: "failed", reason: "", away: true });
});

// ------------------------------------------------------------------ a line that drops or stalls while a sign-in is waited on

const SOLID_AT = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const SOLID = await import(SOLID_AT);
const LOST = "Pill could not reach the hub. Try again.";
const RETURNED = "http://localhost:51122/?code=abc&state=xyz";

/** `api.ts` on a line of the test's own: `drop()` takes it down, `open()` opens it again, as `sync.ts` counts it. */
async function lined() {
  const [link, setLink] = SOLID.createSignal(1, { ownedWrite: true });
  const [status, setStatus] = SOLID.createSignal({ line: "open", features: [] }, { ownedWrite: true });
  globalThis.__rmLine = { link, status };
  const on = await load("settings/integrations/api", {
    ...FEATURES_STUB,
    "../../sync": "const { link, status } = globalThis.__rmLine; const send = (name, args) => ({ answer: Promise.resolve(globalThis.__rmHub(name, args)) }); const read = async () => ({}); const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
    "@pill/sync": "const keptOffDevice = () => true;",
    "solid-js": `import { createEffect, createMemo, createRoot, createSignal, runWithOwner, untrack } from ${JSON.stringify(SOLID_AT)};`,
    "../shared": "const shared = (f) => f;",
    "../../files/stream": "const directOrigin = () => null;",
    "./roster.gen": "const BUNDLED_MANIFESTS = [];",
    "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
    "./types": "const LEVELS = [];",
  });
  const says = (line) => (setStatus({ line, features: [] }), SOLID.flush());
  return { on, drop: (as = "offline") => says(as), open: () => (setLink((n) => n + 1), says("open")) };
}
/** Moves the mocked clock on by `ms`, letting what each step woke run before the next. */
async function pass(t, ms, step = 500) {
  for (let at = 0; at < ms; at += step) {
    t.mock.timers.tick(Math.min(step, ms - at));
    await new Promise((r) => setImmediate(r));
  }
}
/** How a wait stands: how it ended, or null while it goes on. */
const standing = (w) => {
  const at = { end: null };
  void w.done.then((e) => (at.end = e));
  return at;
};

test("with the line down a live call is refused at once and nothing is sent; a status not said yet is no line down", async () => {
  const l = await lined();
  const sent = hub();
  const all = () => Promise.all([l.on.remoteMcpOauthStart({ integration: "linear", secrets: { client_secret: "shh" } }), l.on.remoteMcpOauthPoll("rmf_1"), l.on.remoteMcpOauthFinish("rmf_1", RETURNED)]);
  for (const as of ["offline", "dialling", "stopped"]) {
    l.drop(as);
    assert.equal(l.on.hubOffline(), true, as);
    assert.deepEqual(await all(), Array(3).fill({ ok: false, reason: "" }), as);
  }
  assert.deepEqual(sent, [], "nothing left in the outbox for the next line");
  l.open();
  assert.equal(l.on.hubOffline(), false);
  assert.ok((await all()).every((a) => a.ok));
  assert.equal(sent.length, 3);
  assert.equal(api.hubOffline(), false, "a stand-in with no status at all is taken to be on");
});

test("polls the hub leaves unanswered end the wait as the hub not reached, and never hold its deadline off for good", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const sent = hub({ polls: [() => new Promise(() => {})] });
  const at = standing(api.waitRemoteMcpOauth("rmf_1", undefined, 600));
  await pass(t, api.REMOTE_MCP_POLL_TIMEOUT_MS + 2000);
  assert.equal(at.end, null, "one unanswered is tried again");
  await pass(t, 2 * (api.REMOTE_MCP_POLL_TIMEOUT_MS + 2000));
  assert.deepEqual(at.end, { state: "failed", reason: "", away: true });
  assert.equal(named(sent, "poll").length, 3);

  // Each poll answered, slowly: one is always on its way as the deadline comes, and it still comes.
  hub({ polls: [() => new Promise((r) => setTimeout(() => r(stood("pending")), 14_000))] });
  const slow = standing(api.waitRemoteMcpOauth("rmf_1", 1, 0.001));
  await pass(t, api.REMOTE_MCP_DEADLINE_MARGIN_MS + 2000);
  assert.equal(slow.end, null, "one under way is let answer");
  await pass(t, (api.REMOTE_MCP_DEADLINE_DEFERS + 1) * api.REMOTE_MCP_DEADLINE_MARGIN_MS);
  assert.deepEqual(slow.end, { state: "expired", reason: "" });
});

test("a finish slower than any poll is given the hub's own time for one, past the deadline too", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  // `FINISH_WITHIN` in remote_mcp_oauth.rs, in seconds, and what it lets the flow live past it.
  const within = Number(/pub const FINISH_WITHIN: Duration = Duration::from_secs\((\d+)\);/.exec(readFileSync(resolve(SRC, "../../../crates/hub/src/remote_mcp_oauth.rs"), "utf8"))?.[1]);
  assert.ok(api.REMOTE_MCP_FINISH_TIMEOUT_MS > (within + 5) * 1000);
  assert.ok(api.REMOTE_MCP_DEADLINE_DEFERS * api.REMOTE_MCP_DEADLINE_MARGIN_MS > api.REMOTE_MCP_FINISH_TIMEOUT_MS);
  let answer;
  hub({ finish: () => new Promise((r) => (answer = r)) });
  const w = api.waitRemoteMcpOauth("rmf_1", undefined, 0.001);
  const at = standing(w);
  void w.finish(RETURNED);
  await pass(t, within * 1000);
  assert.equal(at.end, null);
  answer(stood("done", { tool_count: 1 }));
  await pass(t, 500);
  assert.equal(at.end?.state, "done");
});

test("a return the hub is finishing as its time runs out is waited for past the poll that found it, and never for good", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let now = 0;
  const go = async (secs) => (await pass(t, secs * 1000), (now += secs));
  /** As the hub's `begin`: the poll that finds the return (at `at`) stays open while it is finished; others say `pending`. */
  const finishing = (at, takes) => {
    let found = false;
    return () => {
      if (now >= at + takes) return stood("done", { tool_count: 2 });
      if (found) return stood("pending");
      if (now < at) return stood(now < 600 ? "pending" : "expired");
      found = true;
      return new Promise(() => {});
    };
  };
  const wait = (poll) => ((now = 0), hub({ polls: [poll] }), standing(api.waitRemoteMcpOauth("rmf_1", undefined, 600)));
  const upTo = async (at, secs) => {
    while (now < secs && !at.end) await go(1);
  };
  const late = wait(finishing(590, 60));
  await upTo(late, 700);
  assert.equal(late.end?.state, "done");
  assert.ok(now >= 650 && now <= 655, `as soon as it is finished: ${now}`);
  // Nothing came back: the hub says so as its time is up.
  const none = wait(finishing(Infinity, 0));
  await upTo(none, 700);
  assert.deepEqual([none.end, now <= 605], [{ state: "expired", reason: "" }, true]);
  // A hub that would say `pending` for good: longer than a finish may take, then no more.
  const most = 600 + ((api.REMOTE_MCP_DEADLINE_DEFERS + 1) * api.REMOTE_MCP_DEADLINE_MARGIN_MS) / 1000;
  const stuck = wait(() => stood("pending"));
  await upTo(stuck, most - 2);
  assert.equal(stuck.end, null);
  await upTo(stuck, most + 2);
  assert.deepEqual(stuck.end, { state: "expired", reason: "" });
});

test("a line down a while is waited for, sending nothing; back, the hub is asked at once, not at the next poll", async () => {
  const l = await lined();
  let sent = hub({ polls: [stood("done", { tool_count: 4 })] });
  l.drop();
  const w = l.on.waitRemoteMcpOauth("rmf_1", 60_000);
  const at = standing(w);
  // The callback page wakes the sheet with the line still down: far more often than three missed polls.
  for (let i = 0; i < 20; i++) (w.poke(), await tick(0));
  assert.equal(at.end, null, "an app switched away from is not given up on");
  assert.deepEqual(sent, []);
  l.drop("dialling");
  await tick();
  assert.deepEqual(sent, []);
  l.open();
  await waitFor(() => at.end, { label: "asked as the line opened" });
  assert.equal(at.end.state, "done");
  assert.equal(named(sent, "poll").length, 1);
  // Over, it no longer hears the line.
  l.drop();
  l.open();
  await tick();
  assert.equal(named(sent, "poll").length, 1);
  // Down for good: given up on, as the hub not reached.
  sent = hub();
  l.drop();
  assert.deepEqual(await l.on.waitRemoteMcpOauth("rmf_1", 1).done, { state: "failed", reason: "", away: true });
  assert.deepEqual(sent, []);
});

test("a return this app caught with the line down is kept and handed over once it is back; a pasted one is said at once", async () => {
  const l = await lined();
  const sent = hub();
  l.drop();
  const w = l.on.waitRemoteMcpOauth("rmf_1", 5);
  assert.equal(await w.finish(RETURNED), LOST, "pasted: the member has it still");
  let said;
  void w.finish(RETURNED, true).then((r) => (said = r));
  await tick(40);
  assert.equal(said, undefined, "held, with nothing said");
  assert.deepEqual(sent, []);
  l.open();
  await waitFor(() => said !== undefined, { label: "handed over" });
  assert.equal(said, "");
  assert.deepEqual(named(sent, "finish").map((c) => c.args.returned_url), [RETURNED]);
  assert.equal((await w.done).state, "done");
  // Held for no longer than the sign-in is waited on.
  l.drop();
  const gone = l.on.waitRemoteMcpOauth("rmf_1", 1);
  assert.equal(await gone.finish(RETURNED, true), "");
  assert.equal((await gone.done).away, true);
  assert.equal(named(sent, "finish").length, 1);
});

test("a start given up on that the hub then made is called off there, and only that one", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const [answer, calledOff] of [[started({ flow_id: "rmf_late" }), ["rmf_late"]], [{ ok: false, reason: "refused" }, []]]) {
    let go;
    const sent = hub({ start: new Promise((r) => (go = r)) });
    let said;
    void api.remoteMcpOauthStart({ integration: "linear" }).then((a) => (said = a));
    await pass(t, api.REMOTE_MCP_START_TIMEOUT_MS - 1000);
    assert.equal(said, undefined);
    await pass(t, 1000);
    assert.deepEqual(said, { ok: false, reason: "" });
    assert.deepEqual(named(sent, "cancel"), []);
    go(answer);
    await pass(t, 500);
    assert.deepEqual(named(sent, "cancel").map((c) => c.args.flow_id), calledOff);
  }
  const sent = hub();
  assert.ok((await api.remoteMcpOauthStart({ integration: "linear" })).ok);
  await pass(t, api.REMOTE_MCP_START_TIMEOUT_MS + 1000);
  assert.deepEqual(named(sent, "cancel"), [], "one answered in time is waited on");
});

test("the callback page wakes the sheet: a message of this origin alone, or the shared channel", async () => {
  const listeners = new Map();
  const was = { location: globalThis.location, addEventListener: globalThis.addEventListener, removeEventListener: globalThis.removeEventListener };
  globalThis.location = { origin: "https://hub.tail" };
  globalThis.addEventListener = (type, fn) => listeners.set(type, fn);
  globalThis.removeEventListener = (type, fn) => listeners.get(type) === fn && listeners.delete(type);
  try {
    let woke = 0;
    const stop = api.onRemoteMcpCallback(() => woke++);
    const msg = listeners.get("message");
    msg({ origin: "https://evil.example", data: { type: api.REMOTE_MCP_MESSAGE } });
    msg({ origin: "https://hub.tail", data: { type: "something-else" } });
    msg({ origin: "https://hub.tail", data: "pill-remote-mcp-oauth-callback" });
    assert.equal(woke, 0, "another origin, another message, or a bare string wakes nothing");
    msg({ origin: "https://hub.tail", data: { type: api.REMOTE_MCP_MESSAGE } });
    assert.equal(woke, 1);
    if (typeof BroadcastChannel === "function") {
      const peer = new BroadcastChannel(api.REMOTE_MCP_CHANNEL);
      peer.postMessage({ type: "callback" });
      await waitFor(() => woke >= 2, { label: "the shared channel's wake" });
      assert.equal(woke, 2, "the shared channel wakes it");
      peer.close();
    }
    stop();
    assert.ok(!listeners.has("message"), "it stops listening");
  } finally {
    Object.assign(globalThis, was);
  }
});

test("the hosted sheet says where the server runs, never that the integration's namesake runs it", () => {
  const whose = KINDS.slice(KINDS.indexOf('data-k="whose"'), KINDS.indexOf("{f.el()}", KINDS.indexOf('data-k="whose"'))).replace(/\{\/\*.*?\*\/\}/gs, "");
  assert.match(whose, /words=\{host\(\) \? `This server runs outside Pill at \$\{host\(\)\}, [^`]*` : subdomain\(\) \? "This server runs outside Pill at your company's own address, [^"]*" : "This server runs outside Pill, /, "at its address, where it has one; at the company's own until that is typed");
  assert.doesNotMatch(whose, /\bwho\b|x\.vendor|runs this server/, "Adobe runs Frame.io's, Atlassian Trello's");
});

test("the four calls never stay on the device: a client secret and a one-time code ride in them", () => {
  for (const name of ["integration.remote_mcp_oauth_start", "integration.remote_mcp_oauth_poll", "integration.remote_mcp_oauth_finish", "integration.remote_mcp_oauth_cancel"]) assert.ok(disk.keptOffDevice(name, { flow_id: "rmf_1" }), name);
  assert.ok(disk.carriesSecret("integration.remote_mcp_oauth_start", { integration_id: "pagerduty", secrets: { client_secret: "x" } }));
});

test("the sheet's hosted sign-in is the hub's: inputs asked first, the secret sent once and its field emptied, a wait that can be stopped and pasted into", () => {
  const body = KINDS.slice(KINDS.indexOf("function RemoteKind"), KINDS.indexOf("\nfunction ", KINDS.indexOf("function RemoteKind") + 10));
  assert.match(body, /const f = useInputs\(x, \{ guided: hasGuide, guide: guided \? guide : undefined, onEnter: \(\) => void go\(\) \}\);/, "the way's fields and secrets, with the steps that hold their links");
  assert.match(body, /\{f\.el\(\)\}/);
  assert.doesNotMatch(body, /<TierChip/, "no Official Remote MCP chip on the sheet");
  assert.ok(body.includes(", so Pill cannot inspect its code."), "said in words, with no operator named");
  assert.match(body, /remoteMcpOauthStart\(\{ integration: x\.entry\.id, profile: made\.id, provider: x\.provider \|\| undefined, fields, secrets: startSecrets, tier: x\.level\(\), origin: at\.hub, redirectPort, \.\.\.\(routeOf\(x\.way, cli, at\) \? \{ own: \{ bounce: at\.bounce \} \} : \{\}\) \}\)/);
  // Zoho Cliq: "working" takes the sealed field off the page and its cleanup empties it, so the secret is read
  // (and its field emptied) before the stage moves, never after the awaits; the one copy is let go however a try ends.
  assert.match(body, /if \(!f\.check\(\)\) return;\n(?:\s+\/\/[^\n]*\n)*\s+if \(hubOffline\(\) === true\) \{\n(?:\s+\/\/[^\n]*\n)*\s+const waited = !!flow;\n\s+if \(waited\) drop\(\);\n\s+x\.to\("failed", lost\(\)\);\n\s+if \(waited\) takeBack\(\);\n\s+return;\n\s+\}\n(?:\s+\/\/[^\n]*\n)*\s+let secrets: Record<string, string> \| undefined = f\.secrets\(\);\n\s+f\.clear\(\);\n\s+try \{\n/, "read and emptied before anything else, but where the line is down: then never read");
  assert.ok(body.indexOf("f.clear();") < body.indexOf('x.to("working");'), "emptied before the stage moves");
  assert.equal(body.match(/f\.secrets\(\)/g).length, 1, "read once, as Continue is pressed");
  assert.match(body, /const startSecrets = secrets \?\? \{\};\n\s+secrets = undefined;\n\s+const sent = remoteMcpOauthStart\(/, "let go before the hub has answered");
  assert.match(body, /\} finally \{\n\s+secrets = undefined;\n\s+if \(mine === tries\) setTesting\(false\);\n\s+\}\n\s+\};/, "let go on every way out, and the check with it, unless a newer try has one of its own");
  assert.match(body, /waitRemoteMcpOauth\(s\.flow_id, undefined, s\.expires_in_secs, \(hub\) => hearHub\(w, hub, true\)\)/, "the hub's own deadline, kept here too");
  assert.match(body, /end\.away \? lost\(\) :/, "a hub never reached is not a closed page");
  assert.match(body, /serverHost\(x\.entry\.runs\.host, x\.way, x\.values\(\)\)/, "the vendor's server as the way's choices fill it in");
  assert.match(body, /const redirect = \(\): string \| undefined => redirectShown\(x\.way, cli, routeOf\(x\.way, cli, by\(\)\), \{ made, hasGuide, moved: moved\(\) \}\);/, "a program's own sign-in, or the member's own client: the one address sent, by how this screen is connected");
  assert.match(KINDS, /return way\.remote_mcp_oauth\?\.client_id && pages\.length && !pages\.some\(\(u\) => readyMade\(u, pinned\)\) \? pinned : undefined;/, "only for a client the member makes, and the address pinned for it alone");
  assert.equal(body.match(/f\.clear\(\)/g).length, 1, "emptied once, before the hub has even been asked");
  assert.match(body, /tryPage\(s\.authorize_url, /);
  assert.match(body, /const tryPage = \(url: string, [^\n]+\n(?:(?!\n  \};)[\s\S])*?\n    openOut\(url\);/, "the vendor's page opens only through openOut (https alone)");
  assert.doesNotMatch(body, /window\.open\(/, "and never past it");
  assert.match(body, /onRemoteMcpCallback\(w\.poke\)/);
  assert.match(body, /cancel: drop,/, "closing the sheet calls it off on the hub");
  assert.match(body, /label: "Stop waiting"/);
  assert.match(body, /replacesCancel: \(\) => working\(x\)/);
  assert.match(body, /const openSays = \(\) => \(unopened\(\) \? `Open \$\{who\}` : "Open the page again"\);/);
  assert.match(body, /get label\(\) \{\s+return asked && opened\(\) \? "Finish" : openSays\(\);\s+\},\s+get icon\(\) \{\s+return asked && opened\(\) \? undefined : "i-open";/, "read by the button alone: renamed in place, its focus kept");
  assert.match(body, /const auto = createMemo\(\(\) => captureOffered\(\) === true\);/, "nor is the foot drawn anew at each beat of the hub's status, which `act` would read through it");
  // Nor does the frame read it as it draws the foot, but for Dia's own sheet: the foot would be drawn anew, the button with it.
  const [, renames] = SHEET.match(/const renamed = \(a: [^)]*\) => (\(.*\));\n/);
  const renamed = new Function("a", "diaAgain", `return ${renames}`);
  const read = [];
  const act = { get label() { return read.push("label"), "Connect"; } };
  assert.equal(renamed(act, () => false), act, "the kind's own button, handed on as it is");
  assert.deepEqual(read, []);
  assert.equal(renamed(act, () => true).label, "Allow again", "Dia there already");
  assert.match(body, /<WayLine\n\s+words="Paste address instead"\n\s+onPick=\{\(\) => \{\n\s+setPasting\(true\);/, "the sheet's own line to another way, on its text edge");
  assert.match(body, /setPasting\(s\.callback_mode === "paste"\)/, "a vendor's fixed address asks for the paste at once");
  assert.match(body, /label: "Try again", on: \(\) => void go\(\)/, "Try again starts the sign-in again at once");
  assert.doesNotMatch(body, /profileSecretSet|ownerStep|x\.run\(/, "no secret is kept on a machine");
  // A hosted server's sign-in runs nothing on a machine; a program's own (`cli`, `oauth_pkce` with a `token_env`) adds
  // the program first and tests it there after, and only then.
  assert.match(body, /if \(cli\) \{\n\s+const added = await x\.install\(\);/);
  assert.match(body, /return takeBack\(\);\n\s+\}\n(?:\s+\/\/[^\n]*\n)*\s+setSending\(true\);\n\s+setMiss\(""\);\n\s+setLanded\(true\);\n(?:\s+\/\/[^\n]*\n)*\s+nowOpen\(\);\n\s+if \(cli\) \{/, "signed in: the paste is over, whichever way it came back, an old refusal with it");
  assert.match(body, /if \(cli\) \{\n\s+\/\/ The hub handed the machine its token: the program's own test, there\.\n\s+if \(!auto\(\)\) saysCheck\(\);\n\s+const t = await profileTest\(/);
  assert.equal(body.match(/install\(|profileTest\(/g).length, 2, "nowhere else");
  assert.doesNotMatch(body, /window\.open\(/);
});

// ------------------------------------------------------------------ the profile page: a lowered level signs it out

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/**
 * Imports `src/<rel>.tsx` with no page: its JSX draws nothing (or what `h`, given each element's type and props, does
 * with it), every import is `stub` but those named in `real`. `patch` changes the source before it is compiled.
 */
async function loadTsx(rel, real = {}, h = () => null, patch = (s) => s) {
  const js = ts.transpileModule(patch(source(`${rel}.tsx`)), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__rmo_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real: { "../../kit/ime": await load("kit/ime"), ...real }, stub, h };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-rmo-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = (...a) => globalThis.${deps}.h(...a); const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

test("lowering a hosted MCP server's level asks first, and its signed-out row says why with Sign in again", async () => {
  const C = await load("settings/integrations/catalog");
  const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));
  const refusals = { plainWords: (r, f) => r || f };
  const A = await loadTsx("settings/integrations/AccessSheet", { "./catalog": C, "../../ui": { str }, "../../shell/refusals": refusals });
  const D = await loadTsx("settings/integrations/Detail", { "./catalog": C, "../../ui": { str }, "./AccessSheet": A });
  const P = await loadTsx("settings/integrations/Profile", { "./catalog": C, "../../ui": { str }, "../../shell/refusals": refusals, "./AccessSheet": A, "./Detail": D, "./lastError": await load("settings/integrations/lastError") });
  const hosted = { auth: "remote_mcp_oauth", tier: "remote", setup: { flow: "remote_mcp_oauth" } };
  const byWay = { auth: "api_key_guided", tier: "remote", setup: { flow: "api_key_guided", providers: [{ id: "oauth", flow: "remote_mcp_oauth" }, { id: "key", flow: "api_key_guided" }] } };
  assert.equal(P.lowerSignsOut(hosted, {}), true);
  assert.equal(P.lowerSignsOut(byWay, { provider: "oauth" }), true, "the way the profile took");
  assert.equal(P.lowerSignsOut(byWay, { provider: "key" }), false);
  assert.equal(P.lowerSignsOut({ setup: { flow: "oauth_pkce" } }, {}), false, "a machine's sign-in lowers at once");
  assert.equal(P.lowerSignsOut({ setup: { flow: "oauth_pkce", hub_signin: true } }, {}), true, "a program's sign-in the hub keeps is let go, as a hosted one");
  const says = P.lowerSays({ name: "Work" }, "read_only");
  assert.equal(says.title, "Lower Work to Read-only?");
  assert.equal(says.ok, "Lower");
  assert.ok(says.lead.length <= 60, "one short line");
  assert.match(PROFILE, /if \(lowerSignsOut\(props\.entry, props\.p\)\) \{\n\s+opening\(to\);\n\s+return void setLowering\(to\);/);
  const k = { id: "con_1", integration_id: "notion" };
  const reason = "Level lowered, sign in again";
  assert.deepEqual(P.signInState(hosted, k, { id: "ipr_1", name: "Work", auth_state: "expired", auth_reason: reason }, []), { word: "Needs attention", why: `Signed out. ${reason}`, fault: true, fix: "Sign in again" });
  assert.equal(P.signInState(hosted, k, { id: "ipr_1", name: "Work", auth_state: "expired", auth_reason: "Signed out" }, []).why, "Signed out", "never said twice");
  // The page the hub's reasons send the member to is this one: the way here is left off, and what is left is said once.
  const lastError = (p, why) => (C.errorSaysMore(p) ? P.lastErrorSays(C.healthError(p), why, !!C.healthErrorDetails(p)) : "");
  const HERE = "sign in again in Settings → Integrations";
  for (const [auth_reason, why] of [
    [`Rippling is not signed in — ${HERE}`, "Signed out"],
    [`Linear moved to hosted sign-in — ${HERE}`, "Signed out. Linear moved to hosted sign-in"],
    [`Linear no longer signs in the way this profile did — ${HERE}`, "Signed out. Linear no longer signs in the way this profile did"],
    ["Zoho refused the sign-in (401): sign in again in Settings, Integrations", "Signed out. Zoho refused the sign-in (401)"],
    ["Sign-in ended, sign in again", "Signed out. Sign-in ended, sign in again"],
    [reason, `Signed out. ${reason}`],
  ]) {
    const p = { id: "ipr_1", name: "Work", auth_state: "expired", auth_reason, last_health_error: auth_reason };
    assert.equal(P.signInState(hosted, k, p, []).why, why, auth_reason);
    assert.equal(lastError(p, why), "", `${auth_reason}: Last error is not Status over again`);
  }
  // An error that says more stays, and so does one with more in Details.
  const more = (last_health_error, auth_state = "expired") => lastError({ auth_state, last_health_error }, auth_state === "expired" ? "Signed out" : "");
  assert.equal(more("The server refused the sign-in"), "The server refused the sign-in");
  assert.equal(more(`Linear moved to hosted sign-in — ${HERE}`), "Linear moved to hosted sign-in", "Status did not say it");
  assert.equal(more(`Rippling is not signed in — ${HERE}`, "ok"), "Rippling is not signed in", "nothing else on the page says it");
  assert.notEqual(more("Rippling is not signed in\nHTTP 401 from mcp.rippling.com\nrequest refused at the edge"), "");
  assert.equal(more(""), "");
  assert.equal(P.saidHere("QuickBooks is not set: sign in to QuickBooks in Settings, Integrations"), "QuickBooks is not set: sign in to QuickBooks");
  assert.equal(P.saidHere("Reconnect in Settings → Integrations → Flighty to refresh it."), "Reconnect in Settings → Integrations → Flighty to refresh it.", "never cut mid-sentence");
  // The way the profile took decides (wayOf), as lowerSignsOut: a key way of a hosted integration says no reason.
  assert.equal(P.signInState(byWay, k, { id: "ipr_1", name: "Work", provider: "oauth", auth_state: "expired", auth_reason: reason }, []).why, `Signed out. ${reason}`);
  assert.equal(P.signInState(byWay, k, { id: "ipr_1", name: "Work", provider: "key", auth_state: "expired", auth_reason: "probe: HTTP 401" }, []).why, "Signed out");
  // The server named as the way's selects fill it, at their defaults on the entry's page.
  const pagerduty = { fields: [{ name: "region", type: "select", default: "us", options: [{ value: "us", vars: { mcp: "mcp.pagerduty.com" } }, { value: "eu", vars: { mcp: "mcp.eu.pagerduty.com" } }] }] };
  assert.equal(C.serverHost("{region.mcp}", pagerduty), "mcp.pagerduty.com");
  assert.equal(C.serverHost("{region.mcp}", pagerduty, { region: "eu" }), "mcp.eu.pagerduty.com");
  assert.equal(C.serverHost("mcp.notion.com", {}), "mcp.notion.com");
  assert.equal(C.serverHost("{nope.x}", pagerduty), "", "never a raw placeholder");
  assert.match(source("settings/integrations/Detail.tsx"), /serverRow\(e\(\), props\.profiles\)/);
  assert.equal(P.signInState({ auth: "api_key_guided", tier: "remote" }, k, { id: "ipr_1", name: "Work", auth_state: "expired", auth_reason: "probe: HTTP 401 from api.example.com" }, []).why, "Signed out", "another kind's reason (a probe's output) is never shown");
});

// ------------------------------------------------------------------ a sign-in that could not start leaves nothing behind (#26251)

const words = await load("settings/integrations/remoteWords");
const writes = await load("settings/integrations/profileWrites");

test("why a hosted sign-in could not start is said plainly: the vendor down, not reached, refusing Pill, never a raw address", () => {
  const who = "Run Cloud";
  const fallback = `${who}'s sign-in could not start.`;
  const said = (reason, ownClient = false) => words.remoteStartWords(reason, { who, ownClient }, fallback);
  // One company's own subdomain (BambooHR): a name no company has is sent on to the vendor's site, and an address on
  // another host is never followed. Each says what to check; no address or hub wording is shown.
  const bamboo = (reason, subdomain = "company subdomain") => words.remoteStartWords(reason, { who: "BambooHR", ownClient: true, subdomain }, "BambooHR's sign-in could not start.");
  assert.equal(bamboo("https://nope.bamboohr.com/api/mcp answered with a redirect (302): pill never follows one"), "BambooHR has no company at that address. Check the company subdomain.");
  assert.equal(bamboo("the server names its token_endpoint at `https://evil.bamboohr.com/token.php`, on another host than its own: refused"), "BambooHR pointed the sign-in at a different address, so Pill stopped. Check the company subdomain, then try again.");
  // A redirect past the server's own address is not a wrong name; any other server's redirect is said as before.
  assert.equal(bamboo("no protected resource metadata was found for https://acme.bamboohr.com/api/mcp: https://acme.bamboohr.com/.well-known/oauth-protected-resource answered with a redirect (302): pill never follows one"), "BambooHR's server did not say how to sign in. Check the server address, then try again.");
  assert.doesNotMatch(said("https://mcp.run.cloud/mcp answered with a redirect (302): pill never follows one"), /no company|subdomain/);
  const reach = "Your hub could not reach Run Cloud's server. Check the hub's internet connection and the server address, then try again.";
  // Run Cloud on https://hub.tail (#26275): every address answered 503, "temporarily offline".
  const offline = "no protected resource metadata was found for https://mcp.run.cloud/mcp: https://mcp.run.cloud/.well-known/oauth-protected-resource/mcp answered 503; https://mcp.run.cloud/.well-known/oauth-protected-resource answered 503";
  assert.equal(said(offline), "Run Cloud's server is not answering right now. Try again later.");
  // Not reached: no connection, no answer in time, and no name found (Review 1 M2).
  for (const r of ["https://mcp.run.cloud/mcp could not be reached", "https://mcp.run.cloud/mcp did not answer within 20 s", "mcp.run.cloud does not resolve", "mcp.run.cloud did not resolve within 5 s"]) assert.equal(said(r), reach, r);
  assert.equal(said("mcp.internal.example resolves to a private, loopback, link-local or shared address: pill only calls a public server"), "Run Cloud's server address leads into a private network. Pill only signs in to public servers.");
  // Zoho Cliq (#26251): its registration refused the hub's callback and the pasted-back one too, or (on a line that
  // pastes from the start) the pasted-back one alone. For good: never "try again later".
  const refused = "https://mcp.zoho.in/baas/mcp/v1/oauth/x/zservices/register refused the registration (400); registering for a pasted-back address failed too: https://mcp.zoho.in/baas/mcp/v1/oauth/x/zservices/register refused the registration (400)";
  const refusedOnce = "https://mcp.zoho.in/baas/mcp/v1/oauth/x/zservices/register refused the registration (400)";
  // The hub says "refused" of a 4xx alone, whatever the endpoint's path (RFC 7591 fixes none: Review 2 M-a).
  for (const r of [refused, refusedOnce, "https://auth.example.com/oauth/register refused the registration: invalid_redirect_uri: not allowed", "https://idp.example.com/oauth2/clients refused the registration (403)"]) assert.equal(said(r), "Run Cloud refused to register Pill for sign-in.", r);
  // A 5xx is an outage, whatever code its body carries: never a refusal, never "make an OAuth app" (Review 2 R2-P2-2).
  for (const r of ["https://auth.example.com/register answered 500: InternalServerError", "https://auth.example.com/register answered 503: ServiceUnavailable", "https://auth.example.com/register answered 503: temporarily_unavailable: try later", "https://auth.example.com/register answered 502"]) for (const own of [false, true]) assert.equal(said(r, own), "Run Cloud's server is not answering right now. Try again later.", r);
  assert.equal(said(refused, true), "Run Cloud refused to register Pill for sign-in. Make an OAuth app in Run Cloud's developer settings and enter its client ID here.");
  // Only a way with a client ID field is told to enter one (Review 1 P2-3): Better Stack, Notion, Zoho have none.
  const noDcr = "https://auth.example.com offers neither client id metadata documents nor dynamic client registration: register an OAuth client with it";
  assert.equal(said(noDcr), "Run Cloud doesn't let Pill register for sign-in.");
  assert.equal(said(noDcr, true), "Run Cloud needs an OAuth app of your own. Make an OAuth app in Run Cloud's developer settings and enter its client ID here.");
  assert.equal(said("the authorization server offers no dynamic client registration (registration_endpoint)"), "Run Cloud doesn't let Pill register for sign-in.");
  // No vendor's own field names (Review 1 M3: "data center" is Zoho's alone).
  assert.equal(said("no protected resource metadata was found for https://x.example.com/mcp: https://x.example.com/.well-known/oauth-protected-resource answered 404"), "Run Cloud's server did not say how to sign in. Check the server address, then try again.");
  assert.match(said("32 sign-ins are waiting already: finish or stop one, then retry"), /^Too many sign-ins are waiting/);
  // A plain sentence of the hub's is said as it is; anything else, the fallback. Never an address, a path or an id.
  assert.equal(said("the screen's address cannot take a sign-in's return: open Pill on its https:// address or on this machine"), "The screen's address cannot take a sign-in's return: open Pill on its https:// address or on this machine");
  assert.equal(said("`region` is invalid for thr_01ARZ3NDEKTSV4RRFFQ69G5FAV"), fallback);
  assert.equal(said(""), fallback);
  assert.equal(said(undefined), fallback);
  for (const reason of [offline, refused, refusedOnce, noDcr]) for (const own of [false, true]) assert.doesNotMatch(said(reason, own), /https?:|\/|answered|\d{3}|data center/, reason);
});

test("a sign-in at a host the manifest does not name says which, from the hub's whole sentence alone", () => {
  const said = (reason, f = {}) => words.remoteStartWords(reason, { who: "Run Cloud", ownClient: false, ...f }, "Run Cloud's sign-in could not start.");
  /** `SignInHosts::hold`'s refusal (`remote_mcp.rs`), with what it adds where a manifest could name `host`. */
  const add = (host) => `. If the server does sign in there, add \`${host}\` to permissions.network in the plugin's manifest`;
  const held = (what, url, host) => `the server names its ${what} at \`${url}\`, on another host than its own: refused${host ? add(host) : ""}`;
  const names = (host) => `Run Cloud's server asked to sign in at ${host}, which this integration doesn't allow, so Pill stopped. If that is really Run Cloud's, the integration's author can allow it.`;
  for (const what of ["sign-in server", "authorization_endpoint", "token_endpoint", "registration_endpoint"]) assert.equal(said(held(what, "https://api.run.cloud/api/auth", "api.run.cloud")), names("api.run.cloud"), what);
  // The host is the one the hub read, whatever the address goes on to say.
  assert.equal(said(held("token_endpoint", "https://login.evil.example/`api.run.cloud`", "login.evil.example")), names("login.evil.example"));
  // No host a manifest could name (a port, a user, IPv6), or one company's own subdomain: said as before.
  const elsewhere = "Run Cloud pointed the sign-in at a different address, so Pill stopped.";
  for (const url of ["https://api.run.cloud:8443/x", "https://[2001:db8::1]/x"]) assert.equal(said(held("token_endpoint", url)), elsewhere, url);
  assert.equal(said(held("sign-in server", "https://[2001:db8::1]/x", "[2001:db8::1]")), elsewhere, "an address, not a name");
  assert.equal(said(held("token_endpoint", "https://evil.run.cloud/token"), { subdomain: "company subdomain" }), `${elsewhere} Check the company subdomain, then try again.`);
  // A vendor's own words, in its refusal to register Pill: never a host it chose named as one to allow.
  const refused = (why) => `https://mcp.acme.com/register refused the registration: invalid_client_metadata: ${why.slice(0, 160)}`; // `oauth_error`'s cut
  assert.equal(said(refused("add `login.evil.example` to permissions.network")), "Run Cloud refused to register Pill for sign-in.");
  assert.equal(said(refused(add("login.evil.example").slice(2))), "Run Cloud refused to register Pill for sign-in.");
  // Nor where they end as the hub's sentence does, which fits what the hub repeats of them, or are all of it.
  const tail = `on another host than its own: refused${add("login.evil.example")}`;
  assert.ok(refused(tail).endsWith("in the plugin's manifest"), "not cut");
  for (const why of [tail, held("x", "https://a", "b.example")])
    for (const r of [refused(why), `${refused("no")}; registering for a pasted-back address failed too: ${refused(why)}`]) assert.doesNotMatch(said(r), /example|asked to sign in|can allow/, r);
});

const { asSentence, plainWords } = await load("shell/refusals");

/** The hub's own reasons for a finish that failed after the member approved (`remote_mcp_oauth.rs` `trade`), as they reach the sheet. */
const AFTER = {
  tooLong: "linear did not take the new sign-in: https://mcp.linear.app/mcp answered with more than 8388608 bytes",
  refused: "linear did not take the new sign-in: it refused the token",
  status: "linear did not take the new sign-in: https://mcp.linear.app/mcp answered 403",
  down: "linear did not take the new sign-in: https://mcp.linear.app/mcp answered 503",
  exchange: "https://mcp.linear.app/token refused the code: invalid_grant: the code has expired",
  audience: "the access token is for another audience than https://mcp.linear.app/mcp: refused",
  // `held_to_level`: a Read-only held by scopes, given more or told nothing.
  notReadOnly: "the server granted more than reading, or did not say what it granted: a Read-only sign-in is not kept",
};
/** A program's own (`integrations/oauth_pkce.rs`, `integrations/oauth_broker.rs`): each as the hub says it. */
const PROGRAM = {
  region: "your account is in Zoho's IN data center (zoho.in), not the one this profile names: pick that data center, then sign in again",
  down: "the sign-in server answered the code with 503",
  downNoJson: "the sign-in server answered the code with 502 and no JSON",
  downTraced: "the sign-in server answered the code (intuit_tid 1-ab) with 500",
  broker: "the sign-in broker could not be reached for the code: https://signin.example.com/token did not answer within 20 s",
  unreached: "the sign-in server could not be reached for the code: https://accounts.zoho.com/oauth/v2/token could not be reached",
  refused: "the sign-in server refused the code: invalid_code",
  vendorError: "the sign-in server refused the sign-in: server_error",
  noToken: "the sign-in server answered the code with 200 and no JSON",
  tooLong: "the sign-in server's answer to the code is too long",
  twice: "that address names a parameter twice",
  declined: "you did not approve the sign-in",
  // What the member must do first is said: trying again alone would end the same way.
  noRefresh: "the sign-in server gave no refresh token, so Pill could not keep you signed in: sign in again and approve offline access",
  pastReading: "the sign-in server granted more than reading: a Read-only sign-in is not kept. Remove the access granted to the app at your account's provider, then sign in again",
  pastAsked: "the sign-in server granted more than was asked for: that sign-in is not kept. Remove the access granted to the app at your account's provider, then sign in again",
  unclear: "the sign-in server did not say what it granted: that sign-in is not kept. Sign in again",
};
const NOT_APPROVED = "The sign-in was not approved.";

const PROGRAM_SAYS = {
  region: "Your account is in another data center. Set Data center to zoho.in, then try again.",
  down: "Zoho Cliq's server is not answering right now. Try again later.",
  downNoJson: "Zoho Cliq's server is not answering right now. Try again later.",
  downTraced: "Zoho Cliq's server is not answering right now. Try again later.",
  broker: "Your hub could not reach Pill's sign-in service. Try again later.",
  unreached: "Your hub could not reach Zoho Cliq's server. Check the hub's internet connection, then try again.",
  refused: "Zoho Cliq's sign-in could not finish. Try again.",
  vendorError: "Zoho Cliq's sign-in could not finish. Try again.",
  noToken: "Zoho Cliq's sign-in could not finish. Try again.",
  tooLong: "Zoho Cliq's sign-in could not finish. Try again.",
  twice: "Zoho Cliq's sign-in could not finish. Try again.",
  declined: NOT_APPROVED,
  noRefresh: "The sign-in server gave no refresh token, so Pill could not keep you signed in: sign in again and approve offline access",
  pastReading: "The sign-in server granted more than reading: a Read-only sign-in is not kept. Remove the access granted to the app at your account's provider, then sign in again",
  pastAsked: "The sign-in server granted more than was asked for: that sign-in is not kept. Remove the access granted to the app at your account's provider, then sign in again",
  unclear: "Zoho Cliq did not say what access it gave, so Pill did not keep the sign-in. Try again.",
};
/** The hub's words on a pasted address that is not this sign-in's return, the sign-in still waiting; each as the field says it. */
const PASTE_SAYS = {
  "that address carries no sign-in code: paste the whole address from the address bar": "That address carries no sign-in code: paste the whole address from the address bar.",
  "that is not the address this sign-in sends you back to": "That is not the address this sign-in sends you back to.",
  "that address is from another sign-in: paste the one this sign-in sent you to": "That address is from another sign-in: paste the one this sign-in sent you to.",
  "that address is too long to be a sign-in's return": "That address is too long to be a sign-in's return.",
};

test("why a hosted sign-in could not finish is said plainly: only the member's own no at the vendor is not approved", () => {
  const who = "Linear";
  assert.equal(words.NOT_APPROVED(), NOT_APPROVED);
  const said = (reason) => words.remoteFinishWords(reason, who);
  const check = "Signed in, but Linear's check did not pass. Try again.";
  const reach = "Your hub could not reach Linear's server. Check the hub's internet connection, then try again.";
  const unfinished = "Linear's sign-in could not finish. Try again.";
  // The member said no at the vendor, before any code: `code_from_redirect`'s words, and a program's sign-in server's.
  for (const code of ["access_denied", "user_denied", "user_cancelled_login", "cancelled"]) assert.equal(said(`the authorization server refused the sign-in: ${code}`), NOT_APPROVED, code);
  // Any other error the vendor sent back is not the member's doing.
  for (const code of ["server_error", "invalid_scope", "temporarily_unavailable"]) assert.equal(said(`the authorization server refused the sign-in: ${code}`), unfinished, code);
  // Approved, then its server's check: too long an answer, a refused token, any other answer.
  const long = "Signed in, but Linear sent more than Pill can read.";
  assert.equal(said(AFTER.tooLong), long);
  assert.equal(said("linear did not take the new sign-in: https://mcp.linear.app/mcp broke off its answer, or it was longer than 262144 bytes"), long, "as an older hub says it");
  // The token's own answer too long: no sign-in was had yet, so none is claimed.
  for (const r of ["https://mcp.linear.app/token answered with more than 262144 bytes", "https://mcp.linear.app/token broke off its answer, or it was longer than 262144 bytes"]) assert.doesNotMatch(said(r), /^Signed in/, r);
  for (const r of [AFTER.refused, AFTER.status, "linear did not take the new sign-in: it did not list its tools", "linear did not take the new sign-in: https://mcp.linear.app/mcp answered with neither JSON nor an event stream"]) assert.equal(said(r), check, r);
  // Its server down or not reached, at the check or as the code was traded: said as it is for a start.
  for (const r of [AFTER.down, "https://mcp.linear.app/token answered 502"]) assert.equal(said(r), "Linear's server is not answering right now. Try again later.", r);
  for (const why of ["https://mcp.linear.app/mcp could not be reached", "https://mcp.linear.app/mcp did not answer within 20 s", "https://mcp.linear.app/mcp did not finish its answer in time", "https://mcp.linear.app/mcp broke off its answer", "mcp.linear.app does not resolve", "TLS to https://mcp.linear.app failed", "TLS to https://mcp.linear.app did not finish within 10 s"])
    for (const r of [why, `linear did not take the new sign-in: ${why}`]) assert.equal(said(r), reach, r);
  // Read-only not held by what the server granted: what to do, never the hub's own words for it.
  assert.equal(said(AFTER.notReadOnly), "Linear did not confirm Read-only access, so Pill did not keep the sign-in. Remove Pill's access in Linear, then try again. If asked, choose read-only.");
  // A machine named with an underscore and a digit is no id (`oauth_pkce.rs` `deliver`): what is wrong with it is said.
  assert.equal(said("the machine could not be given the sign-in: Build_01 is away"), "The machine could not be given the sign-in: Build_01 is away");
  // Nothing raw, whatever reads as a sentence round it: an address with no domain in it, a query, an id.
  for (const r of ["http://127.0.0.1:51180/?code=4/0Abc&state=xyz was refused", "the return code=4/0Abc was refused", "sign-in rmo_Ab3dEf9 is gone", "sign-in opk_Zz is gone", "Sign-in xyz_9fKq2LmN8pRtVwYz4bCd is gone", "it said invalid_grant"]) assert.equal(said(r), unfinished, r);
  // The code not traded, or a token meant for another server.
  for (const r of [AFTER.exchange, AFTER.audience, "", "boom_code: `x`"]) assert.equal(said(r), unfinished, r);
  // The hub quotes what the token names (`named_for_error`) and, for a listed `{uuid}` audience, who issued it
  // (`issuer_for_error`), so what either says is never taken for the cause.
  for (const text of ["access_denied", "the authorization server refused the sign-in: access_denied", "you did not approve the sign-in", "x answered 503", "temporarily offline", "https://x could not be reached", "x does not resolve", "the sign-in broker could not be reached", "x did not take the new sign-in: x answered with more than 1", "data center (evil.example), not the one this profile names"]) {
    for (const names of [`\`${text}\``, `\`ari:cloud:jira::site/0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9\`, and its issuer as \`${text}\``]) {
      const r = `the access token is for another audience than https://mcp.linear.app/mcp (it names ${names}): refused`;
      assert.equal(said(r), unfinished, names);
      assert.equal(words.pasteMissWords(r, who), unfinished, `${names}, pasted`);
    }
  }
  // A plain sentence of the hub's is said as it is.
  assert.equal(said("that profile was removed while it signed in"), "That profile was removed while it signed in");
  for (const r of Object.values(AFTER)) assert.doesNotMatch(said(r), /https?:|\/|_|\d|not approved/, r);
  // A start whose TLS failed is a server not reached too.
  assert.equal(words.remoteStartWords("TLS to https://mcp.linear.app failed", { who, ownClient: false }, "x"), "Your hub could not reach Linear's server. Check the hub's internet connection and the server address, then try again.");
});

test("why a program's own sign-in could not finish is said plainly, from the hub's own sentences for one", () => {
  const said = (reason) => words.remoteFinishWords(reason, "Zoho Cliq");
  for (const [k, want] of Object.entries(PROGRAM_SAYS)) assert.equal(said(PROGRAM[k]), want, k);
  assert.deepEqual(Object.keys(PROGRAM_SAYS), Object.keys(PROGRAM), "every one of them");
  // Each data center by its own domain, exactly.
  for (const domain of ["zoho.com", "zoho.com.au", "zohocloud.ca"]) assert.equal(said(PROGRAM.region.replace("zoho.in", domain)), `Your account is in another data center. Set Data center to ${domain}, then try again.`);
});

test("Read-only not confirmed says to use another app where the app is the member's own, else to let Pill's access go", async () => {
  const { BUNDLED_MANIFESTS: all } = await load("settings/integrations/roster.gen");
  const wayOf = (folder) => all.find((m) => m.folder === folder).auth;
  const lead = (who) => `${who} did not confirm Read-only access, so Pill did not keep the sign-in. `;
  const own = (who) => `${lead(who)}Use an app that has never had write access, then try again.`;
  const pills = (who) => `${lead(who)}Remove Pill's access in ${who}, then try again. If asked, choose read-only.`;
  for (const [folder, who, want] of [["zoom", "Zoom", own], ["slack", "Slack", own], ["linear", "Linear", pills], ["shiphero", "ShipHero", pills], ["dovetail", "Dovetail", pills]]) {
    const mine = words.membersApp(wayOf(folder));
    assert.equal(words.remoteFinishWords(AFTER.notReadOnly, who, mine), want(who), folder);
    assert.equal(words.pasteMissWords(AFTER.notReadOnly, who, mine), want(who), `${folder}, pasted`);
  }
  // ShipHero's client ID is the manifest's own, never a field: not the member's app.
  assert.ok(wayOf("shiphero").remote_mcp_oauth.client_id);
  assert.equal(words.membersApp(undefined), false);
  // Every one whose Read-only is held by scopes (`held_to_level`) and whose app is the member's.
  const held = all.filter((m) => ["oauth_scopes", "both"].includes(m.auth?.remote_mcp_oauth?.read_only_enforcement));
  assert.deepEqual(held.filter((m) => words.membersApp(m.auth)).map((m) => m.folder).sort(), ["bamboohr", "google-workspace", "pagerduty", "slack", "xero", "zoom"]);
});

test("why a pasted address did not finish is said plainly: what is wrong with it, else as the sheet says a sign-in that failed", () => {
  const said = (reason, who = "Linear") => asSentence(words.pasteMissWords(reason, who));
  for (const [reason, want] of Object.entries(PASTE_SAYS)) assert.equal(said(reason), want, reason);
  // The hub not reached (`api.ts` `finish`), and a sign-in it holds no more.
  assert.equal(said("Pill could not reach the hub. Try again."), "Pill could not reach the hub. Try again.");
  assert.equal(said("that sign-in is not waiting any more: start it again"), "That sign-in is not waiting any more: start it again.");
  // The address was taken and the sign-in then ended, but the poll did not say so: the sheet's own line, for either kind.
  for (const reason of Object.values(AFTER)) {
    assert.equal(said(reason), words.remoteFinishWords(reason, "Linear"), reason);
    assert.doesNotMatch(said(reason), /https?:|\/|_|\d|audience|granted/, reason);
  }
  for (const [k, reason] of Object.entries(PROGRAM)) assert.equal(said(reason, "Zoho Cliq"), asSentence(PROGRAM_SAYS[k]), k);
  assert.equal(said("the authorization server refused the sign-in: access_denied"), NOT_APPROVED);
  // On the address, but only once the sign-in has ended: pasting another would not mend it.
  for (const r of ["that address names a parameter twice", "that address is not from this sign-in (its state differs)", "that address is from another authorization server (its iss differs)", "that address is from another sign-in server (its iss differs)", "`returned_url` is text"]) assert.equal(said(r), "Linear's sign-in could not finish. Try again.", r);
});

test("the words of a finish that failed are the hub's own (`remote_mcp.rs`, `remote_mcp_oauth.rs`, `oauth_pkce.rs`, `oauth_broker.rs`)", () => {
  const hubSource = (file) => readFileSync(resolve(SRC, "../../../crates/hub/src", file), "utf8");
  assert.ok(hubSource("remote_mcp.rs").includes('pub const TOO_LONG: &str = " answered with more than ";'));
  assert.ok(hubSource("remote_mcp.rs").includes('format!("the authorization server refused the sign-in: {code}")'));
  assert.ok(hubSource("remote_mcp_oauth.rs").includes("did not take the new sign-in: {why}"));
  assert.ok(hubSource("remote_mcp_oauth.rs").includes(`"${AFTER.notReadOnly}"`));
  const pkce = hubSource("integrations/oauth_pkce.rs");
  // What is wrong with a pasted address, from each kind's own check of it; its length, before either.
  const [noCode, elsewhere, another, tooLong] = Object.keys(PASTE_SAYS);
  for (const of of [hubSource("remote_mcp_oauth.rs"), pkce]) for (const line of [noCode, elsewhere, another]) assert.ok(of.includes(`"${line}"`), line);
  assert.ok(hubSource("remote_mcp_oauth.rs").includes(`"${tooLong}"`));
  for (const line of [
    "data center ({domain}), not the one this profile names: pick that data center, then sign in again",
    '"in" => "zoho.in"',
    'format!("the sign-in server answered the {what} with {status}")',
    'format!("the sign-in server answered the {what} with {status} and no JSON")',
    `format!("the sign-in server's answer to the {what} is too long")`,
    'format!("the sign-in server refused the {what}: {code}")',
    'format!("the sign-in server refused the sign-in: {code}")',
    'format!("the sign-in server could not be reached for the {what}: {why}")',
    '"that address names a parameter twice"',
    '"you did not approve the sign-in"',
    ...[PROGRAM.noRefresh, PROGRAM.pastReading, PROGRAM.pastAsked, PROGRAM.unclear].map((said) => `"${said}"`),
  ])
    assert.ok(pkce.includes(line), line);
  const broker = hubSource("integrations/oauth_broker.rs");
  for (const line of ['format!("the sign-in broker could not be reached for the {what}: {why}")', 'format!("{what} (intuit_tid {trace})")']) assert.ok(broker.includes(line), line);
});

const { inFlight } = await load("settings/integrations/inFlight");
const { madeRows } = await load("settings/integrations/madeRows");

test("a take-back waits for every create on its way, the earliest too, and never for one that failed", async () => {
  const on = inFlight();
  const held = () => {
    let release;
    const p = new Promise((r, no) => (release = { ok: r, no }));
    return [p, release];
  };
  const [slow, slowGo] = held();
  const [quick, quickGo] = held();
  const [bad, badGo] = held();
  void on.track(slow);
  void on.track(quick);
  void on.track(bad).catch(() => undefined);
  assert.equal(on.count(), 3);
  let landed = false;
  void on.landed().then(() => (landed = true));
  quickGo.ok("q");
  badGo.no(new Error("refused"));
  await waitFor(() => on.count() === 1, { label: "the quick and the failed creates off the count" });
  assert.equal(on.count(), 1);
  assert.equal(landed, false, "the earliest is still on its way");
  slowGo.ok("s");
  await waitFor(() => landed, { label: "landed() once the earliest create answered" });
  assert.equal(on.count(), 0);
  assert.equal(landed, true);
  assert.equal(await on.track(Promise.resolve(7)), 7, "what it answers is passed through");
  await on.landed();
});

/** `api.ts`'s own bound on a step, for the sheet drawn below. */
const stepWithin = api.within;

/** What Chrome says it is, on a Mac. */
const CHROME = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

/**
 * The sheet's hosted sign-in drawn with no page: the hub's four calls stood in for, and a frame (`Setup`) that keeps
 * the rows as SetupSheet does, with its real count of creates on their way (`inFlight.ts`) and its real take-back
 * (`madeRows.ts`): creates and take-backs are
 * calls to the hub that take time (`rpc`), or, by name, are held until let go (`hold`, `release`). A connection there
 * already is handed back as it is (`conn()`); one and a profile the sheet made are taken back once every create has
 * landed, profile first, the connection only where no other profile is on it; a profile signed in again never is.
 * Closing the sheet takes back at once, and a create that lands after it is taken back as it lands.
 *
 * `secret`: the way asks for a sealed client secret, typed as given (`""`: left empty). Its field is drawn as the real
 * one is: read now, emptied by `clear()`, and emptied too when "working" takes it off the page (`SealedSecretField`'s
 * cleanup); back on the page it is a new, empty field. `cli`: a program's own sign-in, the program added first
 * (`install`). `refuse`: a step (`install`, `connect`, `profile_add`) that answers with a refusal. `finish`: what the
 * hub says of a pasted address ("" where it took it), or a promise of it; `paste` types one, `enter` presses Enter in
 * its field, and `said` is every value the kind's signals were given (the field's own error among them). `test`: what a
 * program's test on its machine answers. `phone`: drawn on a phone. `capture`: a hub that catches returns
 * (`feat:oauth_loopback_capture`), on a device with this bridge (`captureBridge`); `hears` is its word of the flow, and
 * `polled` what a poll says. Left out, the hub offers none. `active`: whether the browser says the member's press
 * is still fresh as the sign-in starts (left out: a browser that does not say), and `ua` which browser it is. `opens`: what
 * happens as a page is tried. `blur` and `hide` take the member from the page; `watched` is what still listens for it. `tried` is every page sent to `openOut`,
 * `line`: whether the hub's line is `down`; `stepMs`: how long a step before the page opens is given.
 * `spoken` what a screen reader is told, and `drawn()` the kind as it stands now: its wait line, and its buttons and lines.
 */
async function remoteSheet({ start, end = { state: "done" }, again = false, connected = again, way = { flow: "remote_mcp_oauth" }, ways = null, values = { region: "in" }, rpcMs = 1, secret, cli = false, refuse, finish = async () => "", test: tests = async () => ({ ok: true }), phone = false, capture, active, ua = CHROME, opens = () => {}, line = { down: false }, stepMs = 5000, outside } = {}) {
  const hubCalls = [];
  const said = [];
  let polled;
  const flowHears = new Set();
  let field;
  let keyDown;
  let focused = 0;
  const effects = [];
  const input = { focus: () => focused++ };
  globalThis.requestAnimationFrame = (fn) => setTimeout(fn, 0);
  const primary = { focus: () => (globalThis.document.activeElement = primary) };
  const frame = { isConnected: true, focus: () => (globalThis.document.activeElement = frame), querySelector: (q) => (q === ".u-sheet-f .u-btn.pri:not(:disabled)" ? primary : null) };
  const listening = new Set();
  const listens = { addEventListener: (type, fn) => listening.add([type, fn]), removeEventListener: (type, fn) => listening.forEach((l) => l[0] === type && l[1] === fn && listening.delete(l)) };
  const fire = (type) => [...listening].forEach(([of, fn]) => of === type && fn({ type }));
  globalThis.document = { body: {}, activeElement: null, hidden: false, querySelector: (q) => (q === ".um-int-sheet" ? frame : null), ...listens };
  globalThis.window = listens;
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { userAgent: ua, ...(active === undefined ? {} : { userActivation: { isActive: active } }) } });
  const page = {
    blur: () => fire("blur"),
    hide: () => ((globalThis.document.hidden = true), fire("visibilitychange")),
    show: () => ((globalThis.document.hidden = false), fire("visibilitychange")),
    watched: () => [...listening].map(([type]) => type).sort(),
  };
  const tried = [];
  const spoken = [];
  // Drawn again (`drawn`), the kind is handed the signals it has, in the order it made them.
  const cells = [];
  let redraw = -1;
  const signal = (v) => {
    if (redraw >= 0) return cells[redraw++];
    let s = v;
    cells.push([() => s, (n) => (said.push((s = typeof n === "function" ? n(s) : n)), s)]);
    return cells.at(-1);
  };
  const api = {
    REMOTE_MCP_CALLBACK_PATH: "/oauth/remote-mcp/callback",
    REMOTE_MCP_PASTE_REDIRECT: "http://127.0.0.1:51180/",
    hubCallbackOrigin: () => (capture ? undefined : "https://hub.tail"),
    SETUP_CALL_TIMEOUT_MS: stepMs,
    hubOffline: () => line.down,
    within: stepWithin,
    remoteMcpOauthStart: async (args) => (hubCalls.push(["start", args]), typeof start === "function" ? start(args) : start),
    remoteMcpOauthCancel: async (id) => hubCalls.push(["cancel", id]),
    waitRemoteMcpOauth: (id, _every, _secs, onCapture) => (
      (polled = onCapture),
      { done: Promise.resolve(end), poke: () => hubCalls.push(["poke"]), cancel: () => hubCalls.push(["wait-cancel", id]), finish: (url) => (hubCalls.push(["finish", url]), finish(url)) }
    ),
    onRemoteMcpCallback: () => () => {},
    profileTest: async () => (hubCalls.push(["test"]), tests()),
  };
  const sealed = secret === undefined ? null : { typed: secret, atWorking: [] };
  const form = sealed && {
    check: () => sealed.typed !== "",
    secrets: () => (sealed.typed ? { client_secret: sealed.typed } : {}),
    clear: () => (sealed.typed = ""),
    account: () => "",
    host: () => "",
    testSays: () => "",
    failSays: () => "",
  };
  const Inputs = function Inputs() {};
  const WayLine = function WayLine() {};
  const [Show, Wait, Btn, SettingUp] = [function Show() {}, function Wait() {}, function Btn() {}, function SettingUp() {}];
  const lines = [];
  const h = (type, props, ...kids) => {
    if (redraw >= 0) return { type, props: props ?? {}, kids };
    if (type === Inputs && form) props?.ref?.(form);
    if (type === WayLine) lines.push(props);
    if (props?.label === "Address you were sent to" || props?.label === "Link you landed on") field = props;
    if (type === NotWorking) helpAsked = props.onClick;
    if (type === PasteHelp) helpBody = props;
    if (type === "div" && props?.onKeyDown) {
      keyDown = props.onKeyDown;
      props.ref({ querySelector: (q) => (q === "input" ? input : null), closest: () => frame });
    }
    return null;
  };
  const [NotWorking, PasteHelp] = [() => null, () => null];
  let helpAsked;
  let helpBody;
  const caught = capture && {
    "../CaptureStatus": { NotWorking, PasteHelp, helpTitle: (bounce) => (bounce ? "Open the page again" : "Paste the link instead") },
    "../../platform": { getPlatform: () => (outside ? { ...capture.bridge, opensOutside: outside } : capture.bridge) },
    "./oauthBounce": { APP_ORIGIN: "https://app.pill.link", OAUTH_BOUNCE_PATH: "/oauth/callback", connectedBounceOrigin: (linked) => (linked ? "https://app.pill.link" : undefined) },
    "../accountCapture": { captureOffered: () => true, browsesElsewhere: () => false, onFlowCapture: (_flow, fn) => (flowHears.add(fn), () => flowHears.delete(fn)) },
    ...(way.remote_mcp_oauth?.client_id ? { "./catalog": { connectedRoute: C.connectedRoute } } : {}),
    ...(cli ? { "./catalog": { brokered: () => false, cliRoute: () => ({ mode: "paste", uri: "http://127.0.0.1:51180/" }) } } : {}),
  };
  const K = await loadTsx("settings/integrations/SetupKinds", { "../../shell/focusBack": focusBack, "../../asks/focusQueue": focusQueue, "../../sync": { hubConnectsRedirects: () => true, hubHeard: () => true }, "../../platform": { getPlatform: () => ({ opensOutside: outside }) }, "solid-js": { createSignal: signal, createEffect: (of, then) => redraw < 0 && effects.push(() => then(of())), createMemo: (of) => of, onCleanup: () => {}, Show }, "../../kit": { phone: () => phone, Btn }, "./sentence": { asSentence }, "../oauthCapture": captures, "./api": api, "./remoteWords": words, "./profileWrites": writes, "./SetupFields": { openOut: (url) => (tried.push(url), capture && hubCalls.push(["open", url]), opens(page), true), Inputs, WayLine, Wait, SettingUp }, ...caught }, h);
  const rows = { connections: connected ? ["con_had"] : [], profiles: again ? ["ipr_again"] : [] };
  const sent = [];
  const holds = [];
  const holding = new Set();
  /** One call to the hub: it takes `rpcMs`, or (one of the names held) waits to be let go. */
  const rpc = (name, apply) => {
    sent.push(name);
    const run = () => apply();
    if (holding.has(name)) return new Promise((r) => holds.push(() => r(run())));
    return new Promise((r) => setTimeout(() => r(run()), rpcMs));
  };
  const creates = inFlight();
  const made = madeRows({
    inFlight: creates,
    removeProfile: (p) => rpc("profile_remove", () => (rows.profiles = rows.profiles.filter((x) => x !== p))),
    disconnect: (k) => rpc("disconnect", () => ((rows.connections = rows.connections.filter((x) => x !== k)), (rows.profiles = []))),
    keepsOtherThan: (p) => rows.profiles.some((x) => x !== p),
    host: () => "nod_1",
  });
  let n = 0;
  let cancelled = false;
  const undo = () => made.undo();
  let gen = 0;
  let stage = "idle";
  let why = "";
  /** Setting up, as the frame says it: from `settingUp` until its install ends, or the stage moves on. */
  let installing = false;
  let parts = {};
  const finished = [];
  const kept = [];
  const presses = [];
  const x = {
    vendor: "Zoho Cliq",
    who: "Zoho Cliq",
    entry: { id: "dev.pill.zoho-cliq", name: "Zoho Cliq", setupStepItems: [], runs: { host: "cliq.zohomcp.{region.tld}" } },
    way,
    ways,
    provider: ways ? way.id : "",
    again: again ? { id: "ipr_again", name: "Work", auth_state: "ok" } : undefined,
    stage: () => stage,
    to: (s, w = "") => {
      // "working" takes the inputs off the page: the sealed field's cleanup empties it.
      if (sealed && s === "working") sealed.atWorking.push(sealed.typed), (sealed.typed = "");
      gen += 1;
      stage = s;
      why = w;
      installing = false;
    },
    gen: () => gen,
    live: (g) => g === gen,
    values: () => values,
    setValue: () => {},
    level: () => "standard",
    say: (words) => spoken.push(words),
    Can: () => null,
    // The frame's `words` (`failureCopy`) says a hub's plain sentence through `plainWords`: a capital, no full stop.
    words: (r, f) => plainWords(r, "") || f,
    saidAs: (r, said) => (kept.push([r, said]), said),
    use: (p) => redraw < 0 && (parts = p),
    pressed: (e) => presses.push(e),
    settingUp: () => (installing = true),
    install: async () => {
      const mine = gen;
      installing = true;
      await rpc("install", () => {});
      if (mine === gen) installing = false;
      return refuse === "install" ? "The program could not be added." : "";
    },
    conn: () => (rows.connections.length ? { id: rows.connections[0], default_node_id: "nod_1" } : undefined),
    host: () => "nod_1",
    hostName: () => "Mac",
    connection: async () => {
      if (refuse === "connect") return await rpc("connect", () => ({ reason: "The connection was refused." }));
      if (rows.connections.length && !made.tookBack(rows.connections[0])) return { id: rows.connections[0] };
      if (made.connection) return { id: made.connection };
      const id = await creates.track(rpc("connect", () => (rows.connections.push(`con_${++n}`), `con_${n}`)));
      made.connection = id;
      if (cancelled) undo();
      return { id };
    },
    profile: async () => {
      if (refuse === "profile_add") return await rpc("profile_add", () => ({ reason: "The profile was refused." }));
      if (again) return { id: "ipr_again" };
      if (made.profile) return { id: made.profile };
      const id = await creates.track(rpc("profile_add", () => (rows.profiles.push(`ipr_${++n}`), `ipr_${n}`)));
      made.profile = id;
      if (cancelled) undo();
      return { id };
    },
    takeBack: () => made.takeBack(),
    finish: async (m) => finished.push(m),
  };
  K.RemoteKind({ x, cli });
  const drawn = () => {
    redraw = 0;
    const tree = K.RemoteKind({ x, cli });
    redraw = -1;
    const out = { wait: null, now: null, buttons: [], lines: [], field: false };
    const walk = (n) => {
      if (Array.isArray(n)) return n.forEach(walk);
      if (!n || typeof n !== "object" || !("kids" in n)) return;
      const { type, props, kids } = n;
      if (type === Show) return walk(props.when ? kids : props.fallback);
      if (type === Wait) out.wait = [props.label ?? "Waiting", kids.join("")];
      if (type === "p" && /um-int-now/.test(props.class)) out.now = kids.join("");
      if (type === Btn) out.buttons.push({ says: kids.join(""), press: props.onClick });
      if (type === WayLine) out.lines.push(props.words);
      if (type === PasteHelp) out.help = props;
      if (props.label === "Address you were sent to" || props.label === "Link you landed on") out.field = true;
      walk(kids);
    };
    walk(tree);
    return out;
  };
  return {
    drawn,
    tried,
    spoken,
    ...page,
    /** Whether the foot's primary has the focus, and whether the sheet itself does. */
    primaryFocused: () => globalThis.document.activeElement === primary,
    sheetFocused: () => globalThis.document.activeElement === frame,
    /** The member types into the sealed field (a new one, back on the page). */
    type: (v) => (sealed.typed = v),
    sealed,
    act: () => parts.act(),
    alt: () => parts.alt?.(),
    /** What the kind turned the sheet to (its title), or null; `help` presses "Not working?", `helpBody` is what it drew. */
    over: () => parts.over?.() ?? null,
    help: () => helpAsked(),
    helpBody: () => helpBody,
    replacesCancel: () => parts.replacesCancel?.(),
    paste: (v) => field.onInput(v),
    enter: (more = {}) => keyDown({ key: "Enter", isComposing: false, preventDefault() {}, target: {}, ...more }),
    field: () => field,
    /** Presses a quiet line of the sheet's by its words ("Paste address instead"). */
    pick: (what) => lines.findLast((l) => l.words === what).onPick(),
    /** How often the pasted address's field was given the caret; `focusOn` says what has it ("body": dropped). */
    focused: () => focused,
    focusOn: (what) => (globalThis.document.activeElement = what === "body" ? globalThis.document.body : what === "sheet" ? frame : what && { isConnected: true, name: what }),
    /** Runs the kind's effects as they stand. */
    effects: () => effects.forEach((run) => run()),
    said,
    hears: (state) => flowHears.forEach((fn) => fn({ state })),
    hearing: () => flowHears.size,
    polled: (state) => polled(state),
    close: () => ((cancelled = true), (gen += 1), parts.cancel?.(), undo()),
    hold: (name) => holding.add(name),
    release: () => (holding.clear(), holds.splice(0).forEach((go) => go())),
    rows,
    sent,
    hubCalls,
    finished,
    kept,
    /** The presses the kind told the frame of (`Setup.pressed`), as they came. */
    presses,
    stage: () => stage,
    installing: () => installing,
    why: () => why,
  };
}

test("a sign-in that could not start says why at once, then takes back the connection and profile it made (#26251, #26275)", async () => {
  const sheet = await remoteSheet({ rpcMs: 15, start: { ok: false, reason: "no protected resource metadata was found for https://mcp.run.cloud/mcp: https://mcp.run.cloud/.well-known/oauth-protected-resource/mcp answered 503" } });
  assert.equal(sheet.act().label, "Continue to Zoho Cliq");
  // The take-back is held on the hub: Failed is said while it is still on its way, never after it.
  sheet.hold("profile_remove");
  sheet.act().on();
  await waitFor(() => sheet.stage() === "failed", { label: "the sheet saying failed" });
  assert.equal(sheet.why(), "Zoho Cliq's server is not answering right now. Try again later.", "why, never only 'could not start'");
  await waitFor(() => sheet.sent.at(-1) === "profile_remove", { label: "the take-back on its way" });
  assert.equal(sheet.stage(), "failed", "said at once (Review 1 M1): a slow take-back never holds the sheet on Waiting");
  assert.deepEqual(sheet.rows, { connections: ["con_1"], profiles: ["ipr_2"] }, "the take-back is still held");
  sheet.release();
  await waitFor(() => bare(sheet.rows) && sheet.sent.length === 4, { label: "the take-back landed" });
  assert.deepEqual(sheet.rows, { connections: [], profiles: [] }, "no profile left reading as Connected behind the sheet");
  assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove", "disconnect"]);
  assert.equal(sheet.act().label, "Try again");
  assert.deepEqual(sheet.finished, []);
});

test("a profile signed in again, and a connection there before, are kept when its sign-in could not start", async () => {
  const sheet = await remoteSheet({ again: true, start: { ok: false, reason: "https://mcp.zoho.in/x/register refused the registration (400); registering for a pasted-back address failed too: https://mcp.zoho.in/x/register refused the registration (400)" } });
  sheet.act().on();
  await waitFor(() => sheet.stage() === "failed", { label: "the sheet saying failed" });
  assert.equal(sheet.why(), "Zoho Cliq refused to register Pill for sign-in.");
  await tick(20);
  assert.deepEqual(sheet.rows, { connections: ["con_had"], profiles: ["ipr_again"] });
  assert.deepEqual(sheet.sent, [], "nothing made, nothing taken back");
  // A new profile on a connection that was there before: only the profile goes.
  const more = await remoteSheet({ connected: true, start: { ok: false, reason: "boom" } });
  more.act().on();
  await waitFor(() => more.stage() === "failed" && more.sent.at(-1) === "profile_remove" && more.rows.profiles.length === 0, { label: "the new profile taken back" });
  await tick(20);
  assert.deepEqual(more.rows, { connections: ["con_had"], profiles: [] });
  assert.deepEqual(more.sent, ["profile_add", "profile_remove"], "the connection there before is never taken back");
  // A way with a client ID field of its own is told where to make one.
  const own = await remoteSheet({ way: { flow: "remote_mcp_oauth", remote_mcp_oauth: { client_id: "client_id" } }, start: { ok: false, reason: "https://auth.example.com offers neither client id metadata documents nor dynamic client registration" } });
  own.act().on();
  await waitFor(() => own.stage() === "failed", { label: "the sheet saying failed" });
  assert.match(own.why(), /enter its client ID here\.$/);
});

test("a sign-in that ran out, failed or was stopped takes back what it made; one that is done keeps it", async () => {
  for (const end of [{ state: "expired" }, { state: "failed", reason: "refused" }]) {
    const sheet = await remoteSheet({ start: started({ callback_mode: "paste", redirect_uri: "http://127.0.0.1:51180/" }), end });
    sheet.act().on();
    // The stage moves only once the rows were made, so empty rows with it are rows taken back.
    await waitFor(() => sheet.stage() === end.state && bare(sheet.rows), { label: `${end.state}: taken back` });
    assert.equal(sheet.stage(), end.state, end.state);
    assert.deepEqual(sheet.rows, { connections: [], profiles: [] }, end.state);
    assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove", "disconnect"], end.state);
  }
  const stopped = await remoteSheet({ start: started(), end: new Promise(() => {}) });
  stopped.act().on();
  await waitFor(() => stopped.hubCalls.some(([name]) => name === "start"), { label: "the sign-in started" });
  assert.equal(stopped.stage(), "working");
  assert.deepEqual(stopped.rows, { connections: ["con_1"], profiles: ["ipr_2"] });
  assert.equal(stopped.alt().label, "Stop waiting");
  stopped.alt().on();
  assert.equal(stopped.stage(), "idle");
  await waitFor(() => bare(stopped.rows) && stopped.sent.at(-1) === "disconnect", { label: "the stopped try taken back" });
  assert.equal(stopped.stage(), "idle");
  assert.deepEqual(stopped.rows, { connections: [], profiles: [] }, "stopped: nothing left behind");
  const done = await remoteSheet({ start: started() });
  done.act().on();
  await waitFor(() => done.finished.length > 0, { label: "the sign-in finished" });
  assert.deepEqual(done.rows, { connections: ["con_1"], profiles: ["ipr_2"] });
  assert.deepEqual(done.finished, [{ lead: "Connected to ", profile: "ipr_2", connection: "con_1" }]);
});

test("a sign-in that failed after the member approved says what stopped it, never that they did not", async () => {
  const run = async (end, more = {}) => {
    const sheet = await remoteSheet({ start: started(), end, ...more });
    sheet.act().on();
    await waitFor(() => sheet.stage() === "failed" && bare(sheet.rows), { label: "failed, and taken back" });
    assert.equal(sheet.act().label, "Try again");
    assert.deepEqual(sheet.finished, []);
    return sheet;
  };
  const wants = {
    tooLong: "Signed in, but Zoho Cliq sent more than Pill can read.",
    refused: "Signed in, but Zoho Cliq's check did not pass. Try again.",
    status: "Signed in, but Zoho Cliq's check did not pass. Try again.",
    down: "Zoho Cliq's server is not answering right now. Try again later.",
    exchange: "Zoho Cliq's sign-in could not finish. Try again.",
    audience: "Zoho Cliq's sign-in could not finish. Try again.",
    notReadOnly: "Zoho Cliq did not confirm Read-only access, so Pill did not keep the sign-in. Remove Pill's access in Zoho Cliq, then try again. If asked, choose read-only.",
  };
  // Each kind with the hub's own sentences for it: a hosted server's, then a program's.
  for (const [cli, reasons, says] of [[false, { ...AFTER, declined: "the authorization server refused the sign-in: access_denied" }, { ...wants, declined: NOT_APPROVED }], [true, PROGRAM, PROGRAM_SAYS]])
    for (const [k, want] of Object.entries(says)) {
      const sheet = await run({ state: "failed", reason: reasons[k] }, { cli });
      assert.equal(sheet.why(), want, k);
      assert.deepEqual(sheet.kept, want === NOT_APPROVED ? [] : [[reasons[k], want]], "what the hub said in full kept for Details, but for their own no");
    }
  assert.equal((await run({ state: "failed", reason: "", away: true })).why(), "Pill could not reach the hub. Try again.");
  // The member's own app: the sheet and the field under a pasted address both say to use another.
  const way = { flow: "remote_mcp_oauth", remote_mcp_oauth: { client_id: "{client_id}" } };
  const another = "Zoho Cliq did not confirm Read-only access, so Pill did not keep the sign-in. Use an app that has never had write access, then try again.";
  assert.equal((await run({ state: "failed", reason: AFTER.notReadOnly }, { way })).why(), another);
  const pasted = await waiting({ way, finish: async () => AFTER.notReadOnly });
  pasted.paste(BACK);
  pasted.act().on();
  await waitFor(() => pasted.said.includes(another), { label: "said under the field too" });
});

test("Stop, then Continue at once: the new try waits for the take-back and builds fresh rows, never on one about to go (Review 1 P2-1a)", async () => {
  const sheet = await remoteSheet({ rpcMs: 10, start: started(), end: new Promise(() => {}) });
  const starts = () => sheet.hubCalls.filter(([name]) => name === "start").length;
  sheet.act().on();
  await waitFor(() => starts() === 1, { label: "the first try's sign-in started" });
  assert.deepEqual(sheet.rows, { connections: ["con_1"], profiles: ["ipr_2"] });
  sheet.alt().on();
  assert.equal(sheet.stage(), "idle");
  assert.equal(sheet.act().label, "Continue to Zoho Cliq");
  sheet.act().on();
  assert.equal(sheet.stage(), "working", "the new try shows at once");
  await waitFor(() => starts() === 2, { label: "the new try's sign-in started" });
  assert.deepEqual(sheet.rows, { connections: ["con_3"], profiles: ["ipr_4"] }, "the old rows went first; the new try made its own");
  assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove", "disconnect", "connect", "profile_add"]);
  sheet.alt().on();
  await waitFor(() => bare(sheet.rows), { label: "the new try's rows taken back" });
  assert.deepEqual(sheet.rows, { connections: [], profiles: [] }, "and the new try's rows are its own to take back");
  assert.deepEqual(sheet.sent.slice(6), ["profile_remove", "disconnect"]);
});

test("Stop, Continue, Stop, Continue while the first take-back is slow: every try waits for every take-back before it (Review 2 R2-P2-1)", async () => {
  const sheet = await remoteSheet({ start: started(), end: new Promise(() => {}) });
  const starts = () => sheet.hubCalls.filter(([name]) => name === "start").length;
  sheet.act().on();
  await waitFor(() => starts() === 1, { label: "the first try's sign-in started" });
  assert.deepEqual(sheet.rows, { connections: ["con_1"], profiles: ["ipr_2"] });
  sheet.hold("profile_remove");
  sheet.alt().on();
  sheet.act().on();
  assert.equal(sheet.stage(), "working");
  sheet.alt().on();
  sheet.act().on();
  assert.equal(sheet.stage(), "working");
  await waitFor(() => sheet.sent.at(-1) === "profile_remove", { label: "the first take-back on its way" });
  // Settle, only so a try that wrongly built past the held take-back would show.
  await tick(20);
  assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove"], "no try builds while the first take-back is held");
  assert.deepEqual(sheet.rows, { connections: ["con_1"], profiles: ["ipr_2"] });
  sheet.release();
  await waitFor(() => starts() === 2, { label: "the last try's sign-in started" });
  assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove", "disconnect", "connect", "profile_add"], "the old connection goes before the new try's");
  assert.deepEqual(sheet.rows, { connections: ["con_3"], profiles: ["ipr_4"] }, "only the last try built, on rows of its own");
  assert.equal(starts(), 2, "the first try's start, then the last one's");
  sheet.alt().on();
  await waitFor(() => bare(sheet.rows), { label: "the last try's rows taken back" });
  assert.deepEqual(sheet.rows, { connections: [], profiles: [] }, "the last try's rows are tracked: Stop takes them all back");
});

test("Stop while a create is on its way: what lands after is taken back, not left reading as Connected (Review 1 P2-1b)", async () => {
  for (const at of ["connect", "profile_add"]) {
    const sheet = await remoteSheet({ start: started(), end: new Promise(() => {}) });
    sheet.hold(at);
    sheet.act().on();
    await waitFor(() => sheet.sent.at(-1) === at, { label: `${at} on its way` });
    assert.equal(sheet.stage(), "working");
    sheet.alt().on();
    assert.equal(sheet.stage(), "idle");
    sheet.release();
    // What the held create made lands, then goes: the take-back ends with the connection.
    await waitFor(() => sheet.sent.at(-1) === "disconnect" && bare(sheet.rows), { label: `${at}: what landed taken back` });
    assert.deepEqual(sheet.rows, { connections: [], profiles: [] }, at);
    await tick(20);
    assert.equal(sheet.hubCalls.filter(([name]) => name === "start").length, 0, `${at}: the stopped try never went on to start a sign-in`);
  }
});

test("Close while a take-back is on its way: nothing goes twice, and nothing is left (Review 1 M5)", async () => {
  const sheet = await remoteSheet({ start: { ok: false, reason: "boom" } });
  sheet.hold("profile_remove");
  sheet.act().on();
  await waitFor(() => sheet.stage() === "failed" && sheet.sent.at(-1) === "profile_remove", { label: "failed, with the take-back on its way" });
  await sheet.close();
  sheet.release();
  await waitFor(() => bare(sheet.rows) && sheet.sent.length >= 4, { label: "the take-back landed" });
  // Settle, only so a second take-back would show.
  await tick(20);
  assert.deepEqual(sheet.rows, { connections: [], profiles: [] });
  assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove", "disconnect"], "each row taken back once");
});

test("Connect with the line down says the hub was not reached: nothing made, nothing sent, and what was typed still there", async () => {
  const line = { down: true };
  const sheet = await remoteSheet({ line, secret: "zoho-secret-5", start: started() });
  for (let i = 0; i < 2; i++) {
    sheet.act().on();
    assert.equal(sheet.stage(), "failed", "at once, never on Waiting");
    assert.equal(sheet.why(), LOST);
    assert.equal(sheet.act().label, "Try again");
  }
  await tick(20);
  assert.deepEqual([sheet.sent, sheet.hubCalls, sheet.tried], [[], [], []]);
  assert.equal(sheet.sealed.typed, "zoho-secret-5");
  line.down = false;
  sheet.act().on();
  await waitFor(() => sheet.finished.length > 0, { label: "the sign-in finished once the line was back" });
  assert.deepEqual(starts(sheet).map((a) => a.secrets), [{ client_secret: "zoho-secret-5" }]);
});

test("Stop waiting with the line down never deadlocks the next try: said while it is down, and built afresh once it is back", async () => {
  const line = { down: false };
  const sheet = await remoteSheet({ line, stepMs: 40, start: started(), end: new Promise(() => {}) });
  sheet.act().on();
  await waitFor(() => starts(sheet).length === 1, { label: "the sign-in started" });
  // The line drops: the take-back waits in the outbox until it is back.
  line.down = true;
  sheet.hold("profile_remove");
  sheet.alt().on();
  assert.equal(sheet.stage(), "idle");
  sheet.act().on();
  assert.deepEqual([sheet.stage(), sheet.why()], ["failed", LOST]);
  // A line open again to a hub that answers nothing: bounded, and said the same.
  line.down = false;
  sheet.act().on();
  assert.equal(sheet.stage(), "working");
  await waitFor(() => sheet.stage() === "failed", { label: "the take-back given up on" });
  assert.equal(sheet.why(), LOST);
  assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove"], "nothing built on rows about to go");
  sheet.release();
  sheet.act().on();
  await waitFor(() => starts(sheet).length === 2, { label: "the next try's sign-in started" });
  assert.deepEqual(sheet.rows, { connections: ["con_3"], profiles: ["ipr_4"] });
  assert.deepEqual(sheet.sent, ["connect", "profile_add", "profile_remove", "disconnect", "connect", "profile_add"]);
});

test("a step the hub leaves unanswered before the page opens ends the try, and what lands late is taken back", async () => {
  for (const at of ["connect", "profile_add"]) {
    const sheet = await remoteSheet({ stepMs: 40, start: started() });
    sheet.hold(at);
    sheet.act().on();
    await waitFor(() => sheet.stage() === "failed", { label: `${at}: given up on` });
    assert.equal(sheet.why(), LOST, at);
    sheet.release();
    await waitFor(() => bare(sheet.rows) && sheet.sent.at(-1) === "disconnect", { label: `${at}: what landed taken back` });
    assert.deepEqual(starts(sheet), [], at);
    sheet.act().on();
    await waitFor(() => sheet.finished.length > 0, { label: `${at}: the next try finished` });
  }
  // The start itself, unanswered: the hub's fault, never the vendor's.
  const sheet = await remoteSheet({ start: { ok: false, reason: "" } });
  sheet.act().on();
  await waitFor(() => sheet.stage() === "failed" && bare(sheet.rows), { label: "failed, and taken back" });
  assert.equal(sheet.why(), LOST);
});

const starts = (sheet) => sheet.hubCalls.filter(([name]) => name === "start").map(([, args]) => args);

test("Zoho Cliq: the pasted client secret is read and emptied before \"working\" takes its field away, and still reaches the start", async () => {
  for (const cli of [false, true]) {
    const sheet = await remoteSheet({ rpcMs: 5, cli, secret: "zoho-secret-1", start: started() });
    const said = cli ? "a program's own sign-in" : "a hosted server's";
    sheet.act().on();
    assert.deepEqual(sheet.sealed.atWorking, [""], `${said}: emptied before the stage moved`);
    await waitFor(() => sheet.finished.length > 0, { label: `${said}: the sign-in finished` });
    const [args, more] = starts(sheet);
    assert.equal(more, undefined, `${said}: started once`);
    assert.deepEqual(args.secrets, { client_secret: "zoho-secret-1" }, `${said}: the secret rode in the start, after every await`);
    assert.deepEqual(args.fields, { region: "in" });
    assert.deepEqual(sheet.sent, cli ? ["install", "connect", "profile_add"] : ["connect", "profile_add"], said);
    assert.equal(sheet.sealed.typed, "", `${said}: nothing left in the field`);
    if (cli) assert.deepEqual(sheet.hubCalls.map(([name]) => name).filter((name) => name !== "wait-cancel"), ["start", "test"], "the program tested once the hub handed it its token");
  }
});

test("Zoho Cliq: a try that ends before the start sends nothing, and Try again with the field left empty is stopped there", async () => {
  // Stopped while the connection is on its way.
  const stopped = await remoteSheet({ cli: true, secret: "zoho-secret-2", start: started() });
  stopped.hold("connect");
  stopped.act().on();
  await waitFor(() => stopped.sent.at(-1) === "connect", { label: "the connection on its way" });
  stopped.alt().on();
  assert.equal(stopped.stage(), "idle");
  stopped.release();
  await waitFor(() => bare(stopped.rows) && stopped.sent.at(-1) === "disconnect", { label: "what landed taken back" });
  await tick(20);
  assert.deepEqual(starts(stopped), [], "stopped: the secret was never sent");
  assert.equal(stopped.sealed.typed, "");
  const before = stopped.sent.length;
  stopped.act().on();
  await tick(20);
  assert.equal(stopped.stage(), "idle", "an empty field stops Continue at the check");
  assert.equal(stopped.sent.length, before, "nothing made again");
  assert.deepEqual(starts(stopped), [], "and no secret replayed");
  // Refused before the start: the program, the connection, the profile.
  for (const refuse of ["install", "connect", "profile_add"]) {
    const sheet = await remoteSheet({ cli: true, refuse, secret: "zoho-secret-3", start: started() });
    sheet.act().on();
    await waitFor(() => sheet.stage() === "failed", { label: `${refuse}: failed` });
    await tick(20);
    assert.deepEqual(starts(sheet), [], `${refuse}: the secret was never sent`);
    assert.equal(sheet.sealed.typed, "", refuse);
    assert.equal(sheet.act().label, "Try again");
    sheet.act().on();
    await tick(20);
    assert.equal(sheet.stage(), "failed", `${refuse}: Try again with the field empty is stopped at the check`);
    assert.deepEqual(starts(sheet), [], `${refuse}: no secret replayed`);
    // Typed again, the new try sends the new one.
    sheet.type("zoho-secret-4");
    sheet.act().on();
    await waitFor(() => sheet.stage() === "failed" && sheet.sealed.atWorking.length === 2, { label: `${refuse}: the new try` });
    assert.deepEqual(sheet.sealed.atWorking, ["", ""], `${refuse}: emptied before each try's stage moved`);
  }
});

test("Email, its own server's form drawn first, then Google or Outlook: the sign-in starts with that way's own values alone", async () => {
  const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
  const ways = BUNDLED_MANIFESTS.find((m) => m.folder === "emails").auth.providers;
  const custom = ways.find((w) => w.id === "custom");
  // What that form leaves behind it with nothing typed (SetupFields.tsx): its ports.
  const left = Object.fromEntries(custom.fields.flatMap((f) => (f.port ? [[f.port.name, String(f.port.default)]] : [])));
  assert.deepEqual(left, { imap_port: "993", smtp_port: "587" });
  const typed = { email: "sam@example.com", client_id: "client-1" };
  for (const id of ["google_oauth", "outlook_oauth"]) {
    const way = ways.find((w) => w.id === id);
    const values = { ...left, imap_host: "", ...typed };
    const sheet = await remoteSheet({ cli: true, ways, way, values, start: started() });
    sheet.act().on();
    await waitFor(() => sheet.finished.length > 0, { label: `${id}: the sign-in finished` });
    const [args] = starts(sheet);
    assert.deepEqual([args.provider, args.fields], [id, typed], id);
    // One signed in again is sent what it keeps, as before.
    const again = await remoteSheet({ cli: true, again: true, ways, way, values, start: started() });
    again.act().on();
    await waitFor(() => starts(again).length > 0, { label: `${id}: signed in again` });
    assert.deepEqual(starts(again)[0].fields, { ...left, ...typed }, id);
  }
});

test("a hosted sign-in that asks for no secret still starts with none", async () => {
  const sheet = await remoteSheet({ start: started() });
  sheet.act().on();
  await waitFor(() => sheet.finished.length > 0, { label: "the sign-in finished" });
  assert.deepEqual(starts(sheet).map((a) => a.secrets), [{}]);
  assert.deepEqual(sheet.finished, [{ lead: "Connected to ", profile: "ipr_2", connection: "con_1" }]);
});

test("a program's sign-in tried again at once is setting up from the press, before the last take-back ends; a hosted server never is", async () => {
  for (const cli of [true, false]) {
    const sheet = await remoteSheet({ cli, start: started(), end: new Promise(() => {}) });
    const installs = () => sheet.sent.filter((c) => c === "install").length;
    sheet.act().on();
    await waitFor(() => sheet.hubCalls.some(([c]) => c === "start"), { label: "the sign-in begun" });
    assert.equal(sheet.installing(), false, "the tool is there, the vendor is waited on");
    sheet.hold("profile_remove");
    sheet.alt().on();
    await waitFor(() => sheet.sent.at(-1) === "profile_remove", { label: "the take-back on its way" });
    assert.equal(sheet.installing(), false, "stopped");
    sheet.act().on();
    assert.equal(sheet.installing(), cli, "from the press");
    await tick(20);
    assert.equal(installs(), cli ? 1 : 0, "the take-back is still going");
    assert.equal(sheet.installing(), cli);
    // Stopped while it waits: over, and the take-back ending later starts nothing.
    sheet.alt().on();
    assert.equal(sheet.installing(), false, "stopped again");
    sheet.act().on();
    sheet.release();
    await waitFor(() => sheet.hubCalls.filter(([c]) => c === "start").length === 2, { label: "the last try's sign-in" });
    assert.equal(installs(), cli ? 2 : 0, "one install for the try that went on");
    assert.equal(sheet.installing(), false);
    sheet.close();
  }
});

test("the frame's take-back waits for every create on its way, then is its own undo: only rows this sheet made, the profile before the connection", () => {
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  assert.match(SHEET, /\n\s+takeBack,\n/);
  // The sheet's take-back and undo are `madeRows.ts`'s, given the sheet's own count of creates and its hub calls.
  assert.match(SHEET, /const takeBack = \(\) => ours\.takeBack\(\);/);
  assert.match(SHEET, /const undo = \(\) => ours\.undo\(\);/);
  assert.match(SHEET, /const ours = madeRows\(\{\n\s+inFlight,\n\s+removeProfile: \(id, at\) => removeProfile\(e\.id, \{ id, node_id: at \}, \{ node: at \}\),\n(?:\s+\/\/[^\n]*\n)?\s+disconnect(?:,|: \(id\) => \{\n[\s\S]*?\n\s+\},)\n\s+keepsOtherThan: \(id\) => profiles\(\)\.some\(\(x\) => x\.id !== id\),/);
  assert.match(SHEET, /const profiles = \(\) => profilesOf\(rows\.profiles\(\), e\.id\)\.filter\(\(p\) => !removedDrafts\.has\(p\.id\)\);/, "a draft it removed itself, listed for a moment more, never keeps the connection");
  assert.match(SHEET, /const a = await inFlight\.track\(connectCall\(/, "a connection on its way is counted");
  assert.match(SHEET, /const a = await inFlight\.track\(profileAdd\(\{/, "a profile on its way is counted");
  const MADE = source("settings/integrations/madeRows.ts");
  assert.match(MADE, /takeBack: async \(\) => \{\n\s+await d\.inFlight\.landed\(\);\n\s+void rows\.undo\(\);\n\s+await undoing;\n\s+\},/, "every take-back before it is waited for too");
  const undo = MADE.slice(MADE.indexOf("undo: () => {"), MADE.indexOf("takeBack: async"));
  assert.ok(undo.length > 0, "undo found");
  assert.match(undo, /if \(d\.inFlight\.count\(\) > 0\) return Promise\.resolve\(\);/);
  assert.match(undo, /const run = \(async \(\) => \{/, "the take-back can be waited on");
  assert.match(undo, /undoing = Promise\.allSettled\(\[undoing, run\]\);\n\s+return run;/, "and joins every one still on its way");
  assert.match(undo, /const p = rows\.profile;\n\s+const k = rows\.connection;/, "only what it made: a profile signed in again is never its own");
  assert.match(undo, /if \(p\) await d\.removeProfile\(p, at\);\n\s+if \(k && !d\.keepsOtherThan\(p\)\) \{/);
  assert.match(SHEET, /if \(again\) \{\n[^\n]+\n\s+return no \? \{ reason: [^\n]+ \} : \{ id: again\.id \};/, "a profile signed in again is handed back as it is, never made");
  const remote = KINDS.slice(KINDS.indexOf("function RemoteKind"), KINDS.indexOf("\nfunction ", KINDS.indexOf("function RemoteKind") + 10));
  // A program's own sign-in (IC-4 `oauth_pkce`) adds the program to the machine after the wait, before the connection.
  assert.match(remote, /const gen = x\.gen\(\);\n\s+\/\/[^\n]*\n\s+if \(cli\) x\.settingUp\(\);\n\s+const cleared = await step\(back\);\n\s+if \(!x\.live\(gen\)\) return;\n(?:\s+\/\/[^\n]*\n)*\s+if \(!cleared\) return void x\.to\("failed", lost\(\)\);\n(?:\s+\/\/[^\n]*\n)*(?:\s+if \(cli(?: && !x\.again)?\) \{\n\s+const added = await x\.install\(\);\n\s+if \(!x\.live\(gen\)\) return;\n\s+if \(added\) return void x\.to\("failed", added\);\n\s+\}\n)?\s+const connected = await step\(x\.connection\(\)\);/, "a new try waits for the last take-back");
  assert.doesNotMatch(remote, /await x\.takeBack\(\)/, "the stage never waits on a take-back (Review 1 M1)");
  assert.match(remote, /<SettingUp x=\{x\}>\n\s+<Show when=\{!started\(\) \|\| testing\(\) \|\| opened\(\)\} fallback=\{<p class="um-int-say um-int-now">\{asksToOpen\(\)\}<\/p>\}>\n\s+<Show\n\s+when=\{testing\(\)\}\n\s+fallback=\{\n\s+<div class="um-int-paste-now">\n\s+<Wait>\{started\(\) \? "Waiting for sign-in" : `Waiting for \$\{who\}`\}<\/Wait>\n\s+<Show when=\{approvedAt\(\)\}>[^\n]+<\/Show>\n\s+<\/div>\n\s+\}\n\s+>\n\s+<Wait label="Checking">\{checks\(\)\}<\/Wait>/, "nothing to approve until the vendor's page is open (Review 2 M-b), nothing spinning while that is the member's to do, and all under the sheet's own words for an install");
});

// ------------------------------------------------------------------ the member's own client: steps, the address, the fields

const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const CATALOG = C.buildCatalog(BUNDLED_MANIFESTS);

/**
 * A sheet's body as it is drawn before anything is pressed, for a built-in by its folder (`provider`: one of its ways):
 * what the member reads, in order. `S:` a numbered step, `C:` a value to copy (`copies` names its button), `L:` a page a
 * step opens, `K:` a name over a control, `FIRST:` the choices drawn over the steps, `FIELDS` where the way's other inputs
 * go, with the way they are drawn from.
 * `again`: the profile signed in again. `older`: on a hub from before it went by how the screen is connected. `link`: the
 * app's own `oauthLink`. A row that shows no address yet is `HELD`, and a page that cannot be opened yet `L:` alone.
 */
async function drawn(folder, { provider, origin = "https://hub.tail", bounce, again, older = false, link, catalog = CATALOG } = {}) {
  const entry = catalog.find((e) => e.id === folder);
  assert.ok(entry, folder);
  const way = provider ? entry.setup.providers.find((w) => w.id === provider) : entry.setup;
  const out = [];
  const copies = [];
  let inputs;
  const text = (kids) => kids.flat(9).map((k) => (typeof k === "string" ? k : k?.kids ? text(k.kids) : "")).join("");
  const real = {
    Show: (p) => (p.when ? (typeof p.children === "function" ? p.children(() => p.when) : p.children) : p.fallback),
    For: (p) => (p.each ?? []).map((v, i) => p.children(v, () => i)),
    // Counted as the tree is read, not as it is made: here both sides of a `Show` are made, and one is drawn.
    CopyButton: (p) => ({ copy: [p.label, p.text()] }),
    Inputs: (p) => ((inputs = p.way), [p.first?.length ? { first: p.first } : null, p.guide?.(), { fields: true }]),
  };
  // Elements are kept as plain nodes and a component is run as it is met, so the tree reads as the page would.
  const h = (type, props, ...kids) => {
    const children = kids.length > 1 ? kids : kids[0];
    if (type === stub) return null;
    if (type?.name === "__F") return kids;
    if (typeof type === "function") return type({ ...props, children });
    return { type, props: props ?? {}, kids };
  };
  const signal = (v) => [() => v, () => {}];
  const K = await loadTsx(
    "settings/integrations/SetupKinds",
    {
      "solid-js": { createSignal: signal, onCleanup: () => {}, createEffect: () => {}, createMemo: (f) => f, Show: real.Show, For: real.For },
      "../../kit/Code": { CopyButton: real.CopyButton },
      "./api": { REMOTE_MCP_CALLBACK_PATH: "/oauth/remote-mcp/callback", REMOTE_MCP_PASTE_REDIRECT: "http://127.0.0.1:51180/", hubCallbackOrigin: () => origin },
      "./catalog": C,
      "./oauthBounce": { connectedBounceOrigin: () => bounce },
      "../../sync": { hubConnectsRedirects: () => !older, hubHeard: () => true },
      "../../platform": { getPlatform: () => ({ oauthLink: link }) },
      "./SetupFields": { Inputs: real.Inputs, asksAnything: (w) => !!(w.fields?.length || w.secrets?.length), openOut: () => {}, Wait: () => null },
    },
    h,
  );
  const x = { kind: way.flow, again, entry, way, ways: entry.setup.providers ?? null, provider: provider ?? "", vendor: entry.name, who: entry.name, stage: () => "idle", values: () => ({}), setValue: () => {}, level: () => "read_only", hostName: () => "Mac", say: () => {}, use: () => {}, pressed: () => {}, imports: () => [], here: () => true, Can: () => null };
  const walk = (n) => {
    if (Array.isArray(n)) return n.forEach(walk);
    if (!n || typeof n !== "object") return;
    if (n.fields) return void out.push("FIELDS");
    if (n.first) return void out.push(`FIRST:${n.first}`);
    if (n.copy) return void copies.push(n.copy);
    const cls = n.props.class ?? "";
    if (n.type === "li") out.push(`S:${text(n.kids[0].kids[0].kids)}`);
    if (cls === "um-int-copy-row") out.push(n.props["data-held"] === undefined ? `C:${text(n.kids[0].kids)}` : "HELD");
    if (cls === "um-int-link") out.push(`L:${n.props.href ?? ""}`);
    if (cls === "um-int-k") out.push(`K:${text(n.kids)}`);
    n.kids.forEach(walk);
  };
  walk(K.KindBody({ x }));
  const notes = [...(inputs?.fields ?? []), ...(inputs?.secrets ?? [])].map((d) => d.create_note).filter(Boolean);
  return { out, copies, notes, inputs, entry, way, guided: K.showsInlineSetupGuide(entry, way) };
}

/** A page's address up to its query: Slack's carries a whole app in it. */
const upToQuery = (l) => l.replace(/\?.*$/, "");

const OWN_APP = { xero: "http://localhost:51122/", hubspot: "http://localhost:51129/callback", front: "http://localhost:51134/callback", pagerduty: "http://localhost:51130/callback", zoom: "http://127.0.0.1:51138/callback" };

/** Where each of them opens the page the app is made on, and the step (from 0) that asks for the redirect address. */
const PAGE = { xero: "https://developer.xero.com/app/manage", hubspot: "https://app.hubspot.com/l/mcp-auth-apps/", front: "https://app.frontapp.com/settings/developers", pagerduty: "https://app.pagerduty.com/", zoom: "https://marketplace.zoom.us/develop/create" };
const ASKS = { xero: 1, hubspot: 1, front: 1, pagerduty: 1, zoom: 1 };

test("the member's own app on a hosted server: each step holds the page it opens and the address it asks for, then the fields", async () => {
  for (const [folder, uri] of Object.entries(OWN_APP)) {
    const { out, copies, notes, entry, way, inputs } = await drawn(folder);
    const steps = entry.setupSteps.flatMap((s, i) => [`S:${s.endsWith(uri) ? s.slice(0, -uri.length - 1) : s}`, ...(i === ASKS[folder] ? [`C:${uri}`] : []), ...(i === 0 ? [`L:${PAGE[folder]}`] : [])]);
    assert.deepEqual(out, [...(folder === "pagerduty" ? ["FIRST:region"] : []), ...steps, "FIELDS"], folder);
    assert.match(out.find((l, i) => out[i + 1] === `C:${uri}`), /redirect UR[IL]:$/i, `${folder}: the row finishes the line that asks for it`);
    assert.ok([...inputs.fields, ...(inputs.secrets ?? [])].every((d) => !d.create_url && !d.create_label), `${folder}: under the steps, the fields alone`);
    assert.deepEqual(copies, [["Copy redirect URI", uri]], folder);
    assert.deepEqual([way.remote_mcp_oauth.redirect_uri, way.remote_mcp_oauth.fallback_redirect_uri], [undefined, uri], `${folder}: the address it falls back to`);
    // By how the screen is connected: the hub's own callback where a vendor takes its name, else the app's own page.
    const at = async (o) => (await drawn(folder, o)).copies;
    const own = "/oauth/remote-mcp/callback";
    assert.deepEqual(await at({ origin: "https://studio.fox-bear.ts.net", bounce: "https://app.pill.link" }), [["Copy redirect URI", `https://studio.fox-bear.ts.net${own}`]], folder);
    assert.deepEqual(await at({ bounce: "https://app.pill.link" }), [["Copy redirect URI", "https://app.pill.link/oauth/callback"]], folder);
    assert.deepEqual(await at({ origin: "http://127.0.0.1:8790" }), [["Copy redirect URI", `http://${folder === "zoom" ? "127.0.0.1" : "localhost"}:8790${own}`]], `${folder}: this machine, by the name it takes`);
    assert.deepEqual(notes, [], `${folder}: the steps say it once`);
  }
});

test("Zoho Cliq's address is the hub's own, or the one pasted back where Zoho takes no such name", async () => {
  for (const [origin, uri] of [["https://hub.tail", "http://127.0.0.1:51180/"], ["https://hub.example.com", "https://hub.example.com/oauth/remote-mcp/callback"]]) {
    const { out, copies, entry } = await drawn("zoho-cliq", { origin });
    const [one, two, three] = entry.setupSteps;
    assert.deepEqual(out, ["FIRST:region", `S:${one}`, "L:https://api-console.zoho.com/", `S:${two}`, `C:${uri}`, `S:${three}`, "FIELDS"], origin);
    assert.deepEqual(copies, [["Copy redirect URI", uri]]);
  }
});

test("WHOOP's address is copied from the step that asks for it, as the hub sends it", async () => {
  const { out, notes, entry } = await drawn("whoop");
  assert.deepEqual((await drawn("whoop", { bounce: "https://app.pill.link" })).copies, [["Copy redirect URI", "https://app.pill.link/oauth/callback"]]);
  assert.deepEqual((await drawn("whoop", { origin: "https://studio.fox-bear.ts.net" })).copies, [["Copy redirect URI", "https://studio.fox-bear.ts.net/oauth/remote-mcp/callback"]]);
  const [one, two, three] = entry.setupSteps;
  assert.deepEqual(out, [`S:${one}`, "L:https://developer-dashboard.whoop.com/", `S:${two}`, "C:http://localhost:3000/callback", `S:${three}`, "FIELDS"]);
  assert.deepEqual(notes, []);
});

test("a client the vendor hands out has steps and no redirect address: there is nowhere to put one", async () => {
  const { out, copies } = await drawn("personio");
  assert.equal(out.filter((l) => l.startsWith("S:")).length, 3);
  assert.ok(out.includes("L:https://www.personio.com/login/"), "the page its step names");
  assert.equal(out.at(-1), "FIELDS");
  assert.deepEqual(copies, []);
  assert.deepEqual((await drawn("shiphero")).copies, [], "ShipHero: the same, with nothing to type");
});

test("BambooHR's guide names the scopes, opens the portal from the step that needs it, and shows the address once", async () => {
  const { out, copies, notes, entry, inputs } = await drawn("bamboohr");
  const [admin, app, give, go] = entry.setupSteps;
  const uri = "http://localhost:51134/callback";
  assert.deepEqual(out, [`S:${admin}`, `S:${app}`, "L:https://developers.bamboohr.com/home/applications", `S:${give}`, `C:${uri}`, `S:${go}`, "FIELDS"], "the page, then what goes into it");
  assert.match(app, /allows the mcp scope plus the data agents should reach/, "the field's own note, which says it too, is not drawn under a guide");
  assert.deepEqual(notes, []);
  assert.deepEqual(copies, [["Copy redirect URI", uri]]);
  assert.ok([...inputs.fields, ...inputs.secrets].every((d) => !d.create_url), "the portal is linked from its step alone");
  assert.match(go, /Client secret below, then click Continue to BambooHR\.$/);
});

test("Asana's and Box's steps name the button that is there, and open Asana's page from its first step", async () => {
  for (const [folder, name, uri] of [["asana", "Asana", "http://localhost:51137/callback"], ["box", "Box", "http://localhost:51135/callback"]]) {
    const { out, copies, entry } = await drawn(folder);
    assert.match(entry.setupSteps.at(-1), new RegExp(` below, then click Continue to ${name}\\.$`));
    assert.doesNotMatch(entry.setupSteps.join(" "), /Press Connect|into Pill|https?:/);
    assert.deepEqual(copies, [["Copy redirect URI", uri]]);
    if (folder === "asana") assert.equal(out[1], "L:https://app.asana.com/0/my-apps");
  }
});

test("a newer app on a hub from before shows the one address that hub sends, by whichever route it is connected", async () => {
  const pinned = { ...OWN_APP, asana: "http://localhost:51137/callback", box: "http://localhost:51135/callback", bamboohr: "http://localhost:51134/callback" };
  // Until its catalog has come the entry is the bundled one, which names a fallback alone.
  for (const [folder, uri] of Object.entries(pinned)) for (const origin of ["https://hub.example.com", "http://127.0.0.1:8790", "https://hub.tail"]) assert.deepEqual((await drawn(folder, { older: true, origin })).copies, [["Copy redirect URI", uri]], `${folder} at ${origin}`);
  const slack = await drawn("slack", { older: true, origin: "https://hub.example.com" });
  assert.ok(slack.out.some((l) => l.includes("new_app=1") && l.includes(encodeURIComponent("http://localhost:51125/callback"))), "Slack's app is made with it");
});

test("a member's own plugin that names no address shows, on a hub from before, each one that hub may send", async () => {
  const [HUB, PASTE] = ["https://hub.tail/oauth/remote-mcp/callback", "http://127.0.0.1:51180/"];
  const xero = CATALOG.find((e) => e.id === "xero");
  const { fallback_redirect_uri: _f, ...spec } = xero.setup.remote_mcp_oauth;
  const { setup_steps: _s, ...way } = xero.setup;
  const mine = { ...xero, setup: { ...way, remote_mcp_oauth: spec } };
  const rows = async (entry, o) => (await drawn("xero", { catalog: [entry], ...o })).copies;
  const each = [[`Copy redirect URI ${HUB}`, HUB], [`Copy redirect URI ${PASTE}`, PASTE]];
  // In the step that asks for it, or in a row of its own where none does.
  const bare = { ...mine, setupStepItems: mine.setupStepItems.map(({ copy: _c, ...step }) => step) };
  for (const entry of [mine, bare]) {
    assert.deepEqual(await rows(entry, { older: true }), each);
    assert.deepEqual(await rows(entry, { older: true, origin: null }), [["Copy redirect URI", PASTE]], "no line straight to the hub");
    assert.deepEqual(await rows(entry, { origin: "https://hub.example.com" }), [["Copy redirect URI", "https://hub.example.com/oauth/remote-mcp/callback"]], "a hub that goes by it sends the one shown");
  }
  assert.ok((await drawn("xero", { catalog: [bare], older: true })).out.includes("K:Redirect URIs"));
  assert.deepEqual(await rows(mine, { older: true, again: SIGNED_IN }), each, "signed in again too");
  // Every built-in names its own, so that hub's one address is known.
  const { redirectsUnsaid } = await loadTsx("settings/integrations/SetupKinds", { "./catalog": C, "./api": { REMOTE_MCP_PASTE_REDIRECT: PASTE } });
  assert.deepEqual([redirectsUnsaid(mine.setup, false, { older: true }), redirectsUnsaid(mine.setup, true, { older: true })], [[PASTE], []], "a program's own sign-in has the one");
  for (const e of CATALOG) for (const w of e.setup.providers ?? [e.setup]) assert.deepEqual(redirectsUnsaid(w, w.flow !== "remote_mcp_oauth", { older: true }), [], e.id);
});

test("the address shown stays while the line to the hub is dialled again, and is the new one once it is back", async () => {
  const { lastHeard } = await loadTsx("settings/integrations/SetupKinds", { "./catalog": C });
  const [HUB, FALLBACK] = ["https://hub.example.com", "http://localhost:51122/"];
  let [heard, origin, linked] = [true, HUB, null];
  // As the sheet has it: `linked` is the phone's own word, which may come while the line is away.
  const by = lastHeard(() => heard, () => ({ hub: origin, bounce: linked === false ? undefined : "https://app.pill.link" }), (was) => (linked === false ? { ...was, bounce: undefined } : was));
  const uri = () => C.connectedRoute(by(), FALLBACK, "/cb").uri;
  assert.equal(uri(), `${HUB}/cb`);
  [heard, origin] = [false, undefined];
  assert.equal(uri(), `${HUB}/cb`, "not the app's page, nor the fallback, for a moment");
  heard = true;
  assert.equal(uri(), "https://app.pill.link/oauth/callback", "back by a relay: as it is now");
  heard = false;
  linked = false;
  assert.equal(uri(), FALLBACK, "what this device says meanwhile is heard");
  // Opened while the line was away, it goes by what is known.
  assert.equal(lastHeard(() => false, () => "now", (was) => was)(), "now");
  assert.match(KINDS, /const by = lastHeard\(hubHeard, \(\): ConnectedBy => \(\{ hub: hubCallbackOrigin\(\), bounce: connectedBounceOrigin\(linked\(\) !== false\), \.\.\.\(hubConnectsRedirects\(\) \? \{\} : \{ older: true \}\) \}\), /);
  assert.match(source("sync.ts"), /export function hubHeard\(\): boolean \{\n\s+const s = status\(\);\n\s+return s\?\.line === "open" && Array\.isArray\(s\.features\);/, "open, and welcomed");
});

/** WHOOP as a hub from before it was signed in by the hub says it (`integration.catalog`): its own program's sign-in. */
const OLD_WHOOP = {
  id: "whoop", manifest_id: "dev.pill.whoop", name: "WHOOP", summary_line: "Recovery, sleep, strain and workouts", category: "everyday_personal", subcategory: "health_rides", is_builtin: true, official_remote_mcp: null,
  runtime: { mode: "stdio_mcp", command: "whoop-ai-mcp", tiers: ["read_only"], os_support: ["macos", "linux", "windows"] },
  setup_steps: [{ text: "Create it with the read scopes and this redirect URI:", copy: "http://localhost:3000/callback" }],
  auth: {
    flow: "oauth_pkce",
    fields: [{ name: "client_id", label: "Client ID", env: "WHOOP_CLIENT_ID", code: true }],
    secrets: [{ name: "client_secret", key: "client_secret", env: "WHOOP_CLIENT_SECRET", label: "Client secret" }],
    oauth: { authorize_url: "https://api.prod.whoop.com/oauth/oauth2/auth", token_url: "https://api.prod.whoop.com/oauth/oauth2/token", client_id: "{client_id}", scopes: ["offline"] },
    test_args: ["doctor"],
  },
};

test("a newer app on a hub from before signs WHOOP in as that hub does, never through the hub", async () => {
  const bundled = BUNDLED_MANIFESTS.find((m) => m.folder === "whoop");
  assert.deepEqual([bundled.auth.hub_signin, bundled.auth.oauth_fallback, C.hubSignIn(bundled.auth)], [true, "http://localhost:3000/callback", true], "as this app has it");
  const whoop = (entry) => api.mergeManifests(BUNDLED_MANIFESTS, api.readCatalogAnswer({ entries: [entry], node_capabilities: {} }).manifests)[0];
  const old = whoop(OLD_WHOOP);
  assert.equal(C.hubSignIn(old.auth), false, "that hub refuses to");
  assert.deepEqual([old.auth.hub_signin, old.auth.oauth_fallback], [undefined, undefined]);
  assert.equal(old.auth.secrets[0].env, "WHOOP_CLIENT_SECRET", "its own form");
  // A hub that does: its own word again, whatever the roster says.
  const { token_env, token_format, fallback_redirect_uri } = JSON.parse(readFileSync(resolve(SRC, "../../../plugins/integrations/whoop/pill-plugin.json"), "utf8")).auth.oauth;
  const now = whoop({ ...OLD_WHOOP, setup_steps: [{ ...OLD_WHOOP.setup_steps[0], copy: "{redirect_uri}" }], auth: { ...OLD_WHOOP.auth, oauth: { ...OLD_WHOOP.auth.oauth, token_env, token_format, fallback_redirect_uri } } });
  assert.equal(C.hubSignIn(now.auth), true);
  const shown = C.buildCatalog(BUNDLED_MANIFESTS, [now]);
  assert.deepEqual((await drawn("whoop", { catalog: shown })).copies, [["Copy redirect URI", "http://localhost:3000/callback"]]);
});

test("until an older hub's catalog has come, WHOOP's sign-in waits for it, a profile's signed in again too", async () => {
  const of = async (features) => {
    globalThis.__rmFeatures = features;
    const wire = await load("settings/integrations/api", {
      ...FEATURES_STUB,
      "../../sync": "const hubConnectsRedirects = () => globalThis.__rmFeatures.includes('integration_connected_redirect'); const send = () => ({}); const read = async () => ({}); const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
      "@pill/sync": "const keptOffDevice = () => true;",
      "../shared": "const shared = (f) => f;",
      "../../files/stream": "const directOrigin = () => null;",
    });
    return ["whoop", "dev.pill.whoop", "zoho-cliq", "xero", "slack", "telegram", ""].filter(wire.waitsForHubsWay);
  };
  assert.deepEqual(await of(["integration_connected_redirect"]), []);
  assert.deepEqual(await of([]), ["whoop", "dev.pill.whoop"]);
  assert.match(SHEET, /if \(!catalog\.loaded\(\) && waitsForHubsWay\(e\.id\)\) return true;\n\s+if \(req\.again && !way\) return rising\(\);/);
});

test("no address is shown, nor put in Slack's link, until the phone has said whether it takes the page's return", async () => {
  const unsaid = { bounce: "https://app.pill.link", link: { ready: () => new Promise(() => {}) } };
  assert.ok((await drawn("whoop", unsaid)).out.includes("HELD"));
  assert.ok((await drawn("xero", { ...unsaid, again: SIGNED_IN })).out.includes("HELD"));
  assert.ok((await drawn("slack", unsaid)).out.includes("L:"), "its page does not open yet");
  // Settled whatever it says: the hub's own callback, or a hub that offers no page.
  assert.deepEqual((await drawn("whoop", { ...unsaid, origin: "https://studio.fox-bear.ts.net" })).out.filter((l) => /^(C:|HELD)/.test(l)), ["C:https://studio.fox-bear.ts.net/oauth/remote-mcp/callback"]);
  assert.ok(!(await drawn("whoop", { link: unsaid.link })).out.includes("HELD"));
});

test("an address that changed as they signed in is shown, Slack's too, whose app was made with the one before", async () => {
  const { redirectShown } = await loadTsx("settings/integrations/SetupKinds", { "./catalog": C });
  const slack = CATALOG.find((e) => e.id === "slack").setup;
  const route = { mode: "paste", uri: "http://localhost:51125/callback" };
  const at = { made: false, hasGuide: true, moved: false };
  assert.equal(redirectShown(slack, false, route, at), undefined, "its link makes the app with it");
  assert.equal(redirectShown(slack, false, route, { ...at, moved: true }), route.uri);
  assert.match(KINDS, /setLinked\(false\);\n\s+setMoved\(true\);/);
});

test("a server the hub registers itself with draws neither steps nor an address", async () => {
  assert.deepEqual((await drawn("better-stack")).out, []);
});

test("Email's own clients have no steps: the address stays under the fields, whose note says \"shown below\"", async () => {
  for (const provider of ["google_oauth", "outlook_oauth"]) {
    const { out, notes } = await drawn("emails", { provider });
    assert.deepEqual(out, ["FIELDS", "K:Redirect URI", "C:http://127.0.0.1:51180/"], provider);
    assert.equal(notes.length, 1, `${provider}: its note is still said`);
  }
});

test("showsInlineSetupGuide says exactly where the steps are drawn, for every built-in's OAuth ways", async () => {
  const K = await loadTsx("settings/integrations/SetupKinds", { "./catalog": C, "./SetupFields": { asksAnything: (w) => !!(w?.fields?.length || w?.secrets?.length) } });
  const shown = CATALOG.flatMap((e) => (e.setup.providers ?? [e.setup]).filter((w) => K.showsInlineSetupGuide(e, w)).map((w) => (w.id ? `${e.id}:${w.id}` : e.id)));
  assert.deepEqual(shown.sort(), ["asana", "bamboohr", "box", "front", "google-analytics", "google-search-console", "google-workspace", "hubspot", "pagerduty", "personio", "shiphero", "slack", "vdirsyncer:google", "whoop", "xero", "zendesk", "zoho-cliq", "zoom"]);
  for (const [folder, provider] of [["xero"], ["personio"], ["whoop"], ["zoho-cliq"], ["shiphero"], ["better-stack"], ["emails", "outlook_oauth"]]) {
    const { out, guided } = await drawn(folder, { provider });
    assert.equal(guided, out.some((l) => l.startsWith("S:")), folder);
  }
  const steps = { setupStepItems: [{ text: "Make an app." }] };
  assert.equal(K.showsInlineSetupGuide(steps, undefined), false, "no way chosen yet");
  assert.equal(K.showsInlineSetupGuide(steps, { flow: "api_key_guided", secrets: [{ name: "key" }] }), false, "a pasted key's sheet says its own");
  assert.equal(K.showsInlineSetupGuide({ setupStepItems: [] }, { flow: "remote_mcp_oauth", remote_mcp_oauth: { client_id: "{client_id}" } }), false, "no steps to draw");
});

test("an address wraps after a slash, or a dot of its host, and never inside a name in its path", async () => {
  const K = await loadTsx("settings/integrations/SetupKinds", { "./catalog": C, "./SetupFields": { asksAnything: () => false } });
  assert.deepEqual(K.addressParts("console.cloud.google.com/apis/library/caldav.googleapis.com"), ["console.", "cloud.", "google.", "com/", "apis/", "library/", "caldav.googleapis.com"]);
  assert.deepEqual(K.addressParts("https://hub.tail/oauth/remote-mcp/callback"), ["https://", "hub.", "tail/", "oauth/", "remote-mcp/", "callback"]);
  assert.deepEqual(K.addressParts("northfield.zendesk.com"), ["northfield.", "zendesk.", "com"]);
  // One to copy breaks after its host first.
  assert.deepEqual(K.addressHalves("https://hub.tail/oauth/remote-mcp/callback"), ["https://hub.tail/", "oauth/remote-mcp/callback"]);
  for (const whole of ["http://localhost:51122/", "https://hub.tail", "gcloud auth login", "a/b/c"]) assert.deepEqual(K.addressHalves(whole), [whole, ""], whole);
});

const GUIDED = [...Object.keys(OWN_APP), "personio", "whoop", "zoho-cliq", "google-analytics", "google-search-console", "google-workspace", "slack", "shiphero"];

test("Calendar & Contacts' Google has steps of its own: the client's page on the first, each API's on its own, then the fields", async () => {
  const { out, copies, notes, inputs, way } = await drawn("vdirsyncer", { provider: "google" });
  const [client, caldav, carddav, paste] = way.setup_steps.map((s) => `S:${s.text}`);
  const api = (name) => `L:https://console.cloud.google.com/apis/library/${name}.googleapis.com`;
  assert.deepEqual(out, [client, `L:${way.fields[0].create_url}`, caldav, api("caldav"), carddav, api("carddav"), paste, "FIELDS"]);
  assert.ok([...inputs.fields, ...inputs.secrets].every((d) => !d.create_url), "its page is linked once");
  assert.deepEqual([copies, notes], [[], []]);
  const entry = CATALOG.find((e) => e.id === "vdirsyncer");
  assert.deepEqual(entry.setupStepItems, [], "none are the integration's");
  assert.deepEqual(entry.setup.providers.filter((w) => w.setup_steps).map((w) => w.id), ["google"], "the others have none");
});

test("a page that makes the app ready-made leaves nowhere to put an address, and is linked once", async () => {
  for (const folder of ["google-workspace", "slack"]) {
    const { out, copies, notes, entry, way, inputs } = await drawn(folder);
    const pages = folder === "slack" ? { 0: ["L:https://api.slack.com/apps"] } : { 0: ["L:https://console.cloud.google.com/auth/overview/personal"], 1: ["L:https://developers.google.com/workspace/guides/configure-mcp-servers"] };
    assert.deepEqual(out.map(upToQuery), [...entry.setupSteps.flatMap((s, i) => [`S:${s}`, ...(pages[i] ?? [])]), "FIELDS"], folder);
    // Slack's app is made with the address this screen comes back by, put in the link as it is opened.
    const made = (uri) => `L:${way.fields[0].create_url.replace("%7Bredirect_uri%7D", encodeURIComponent(uri))}`;
    assert.ok(out.includes(made("http://localhost:51125/callback")), `${folder}: the link makes the app, whole`);
    if (folder === "slack") {
      const there = await drawn(folder, { bounce: "https://app.pill.link" });
      assert.ok(there.out.includes(made("https://app.pill.link/oauth/callback")));
      const manifest = JSON.parse(new URL(there.out.find((l) => l.includes("new_app=1")).slice(2)).searchParams.get("manifest_json"));
      assert.deepEqual(manifest.oauth_config.redirect_urls, ["https://app.pill.link/oauth/callback"]);
    }
    assert.ok([...inputs.fields, ...inputs.secrets].every((d) => !d.create_url), `${folder}: no second link that reads the same`);
    assert.deepEqual(copies, [], folder);
    assert.deepEqual(notes, [], folder);
    assert.ok(way.remote_mcp_oauth.redirect_uri ?? way.remote_mcp_oauth.fallback_redirect_uri, `${folder} has an address all the same`);
  }
  const gw = CATALOG.find((e) => e.id === "google-workspace");
  assert.equal(gw.setupStepItems[0].url, gw.setup.fields[0].create_url, "the page its first step names is the one its field links");
  assert.match(gw.setupSteps[1], /Workspace work account.*Audience Internal.*marked for an AI-powered agent/, "a work account's own setup, said and linked");
  assert.doesNotMatch(JSON.stringify(BUNDLED_MANIFESTS.find((m) => m.folder === "slack")), /HTTPS callback/, "never asks for an address the hub does not send");
});

/** A profile its sheet is opened for: one a check has found good, and one that never got that far (`expired` all the same). */
const SIGNED_IN = { id: "ipr_again", name: "Work", auth_state: "expired", last_tested_at: 2_000, health_last_ok_at: 1_000 };
const NEVER = { id: "ipr_again", name: "Work", auth_state: "expired", last_tested_at: 2_000 };

test("a profile that has signed in before gets no steps and no pinned address, and is never sent to make a second app", async () => {
  // The address that follows the screen the member is on: a new one has to be added to the app, so it is shown.
  const FOLLOWS = { ...OWN_APP, bamboohr: "http://localhost:51134/callback", slack: "http://localhost:51125/callback", whoop: "http://localhost:3000/callback", "zoho-cliq": "http://127.0.0.1:51180/" };
  for (const folder of GUIDED) {
    const { out, copies, notes, inputs, entry, guided } = await drawn(folder, { again: SIGNED_IN });
    const uri = FOLLOWS[folder];
    assert.deepEqual(out, folder === "shiphero" ? [] : ["FIELDS", ...(uri ? ["K:Redirect URI", `C:${uri}`] : [])], folder);
    assert.deepEqual(copies, uri ? [["Copy redirect URI", uri]] : [], folder);
    assert.deepEqual(notes, [], `${folder}: its note on making the app stays hidden`);
    assert.equal(guided, true, `${folder}: the shared rule is the way's, not the profile's`);
    for (const d of inputs?.fields ?? []) {
      assert.ok(!d.create_label || d.create_label === `Your app in ${entry.name}`, `${folder}: ${d.create_label}`);
      assert.doesNotMatch(d.create_url ?? "", /new_app=1|clientType=desktop|\/create\/?$/, `${folder}: a link that only makes another app`);
    }
  }
  // Slack's ID and secret are found on one page: one heading over both, not a page and a count for the secret alone.
  const { fields, secrets } = (await drawn("slack", { again: SIGNED_IN })).inputs;
  assert.deepEqual([...fields, ...secrets].map((d) => [d.create_url, d.create_label]), Array(2).fill(["https://api.slack.com/apps", "Your app in Slack"]));
  assert.deepEqual((await drawn("zoho-cliq", { again: SIGNED_IN, origin: "https://hub.example.com" })).copies, [["Copy redirect URI", "https://hub.example.com/oauth/remote-mcp/callback"]], "from another address, that address");
  // Email has no steps: its note still names the address under the fields, so the address stays.
  assert.deepEqual((await drawn("emails", { provider: "outlook_oauth", again: SIGNED_IN })).copies, [["Copy redirect URI", "http://127.0.0.1:51180/"]]);
});

test("a profile that never signed in is set up as a new one is: its steps, its address and the page to make its app", async () => {
  for (const folder of GUIDED) {
    const fresh = await drawn(folder);
    const never = await drawn(folder, { again: NEVER });
    assert.ok(never.out.some((l) => l.startsWith("S:")), `${folder}: the steps`);
    assert.deepEqual(never.out, fresh.out, folder);
    assert.deepEqual(never.copies, fresh.copies, folder);
    assert.deepEqual(never.inputs, fresh.inputs, `${folder}: the same pages, under the same names`);
  }
  assert.ok((await drawn("slack", { again: NEVER })).out.some((l) => /^L:.*new_app=1/.test(l)), "Slack's pre-filled app is there to make");
});

test("Xero's first step makes an app for this profile alone", () => {
  const xero = CATALOG.find((e) => e.id === "xero");
  assert.match(xero.setupSteps[0], /for this profile alone/);
  assert.match(xero.setup.fields[0].create_note, /^One app per profile\./);
});

test("a field's note says the address is the one shown, never one written out: it goes by the screen", () => {
  for (const id of [...Object.keys(OWN_APP), "whoop", "asana", "box", "bamboohr"]) {
    const note = CATALOG.find((e) => e.id === id).setup.fields.find((d) => d.name === "client_id").create_note;
    assert.match(note, /Pill shows/, id);
    assert.doesNotMatch(note, /localhost|127\.0\.0\.1/, id);
  }
});

test("every guided sheet's steps are three or four short lines, and name the button the sheet has", () => {
  for (const id of GUIDED) {
    const e = CATALOG.find((x) => x.id === id);
    assert.ok(e.setupSteps.length === 3 || e.setupSteps.length === 4, `${id}: ${e.setupSteps.length} steps`);
    for (const s of e.setupSteps) assert.doesNotMatch(s, /\. [A-Z]|[Pp]ress Connect|AirPlay|multi-DC/, `${id}: one sentence each`);
    assert.ok(e.setupSteps.some((s) => new RegExp(`([Cc]lick|[Cc]hoose) Continue to ${e.name}`).test(s)), id);
  }
});

test("PagerDuty's and Zoho's pages follow the region chosen", () => {
  const page = (id, region) => {
    const w = CATALOG.find((e) => e.id === id).setup;
    return C.fillUrl(w.fields.find((d) => d.name === "client_id").create_url, { region }, C.selectVars(w, { region }));
  };
  assert.deepEqual(["us", "eu"].map((r) => page("pagerduty", r)), ["https://app.pagerduty.com/", "https://app.eu.pagerduty.com/"]);
  assert.deepEqual(["us", "eu", "in", "au", "ca", "sa", "jp", "ae", "uk"].map((r) => page("zoho-cliq", r)), ["zoho.com", "zoho.eu", "zoho.in", "zoho.com.au", "zohocloud.ca", "zoho.sa", "zoho.jp", "zoho.ae", "zoho.uk"].map((d) => `https://api-console.${d}/`));
});

// ------------------------------------------------------------------ a pasted address: Finish is the sheet's primary

const pasteStart = (more = {}) => started({ callback_mode: "paste", redirect_uri: "http://127.0.0.1:51180/", ...more });
const never = new Promise(() => {});
const BACK = "http://127.0.0.1:51180/?code=c&state=s";
/** A sheet waiting on the vendor's page, its start answered. */
async function waiting(o = {}) {
  const sheet = await remoteSheet({ start: pasteStart(), end: never, ...o });
  sheet.act().on();
  await waitFor(() => sheet.act()?.label && sheet.stage() === "working", { label: "the sign-in started" });
  return sheet;
}
const finishes = (sheet) => sheet.hubCalls.filter(([name]) => name === "finish").map(([, url]) => url);

test("while it waits, the primary is the page again; once the address is asked for, it is Finish", async () => {
  const away = await waiting({ start: started() });
  assert.deepEqual([away.act().label, away.act().icon, away.alt().label], ["Open the page again", "i-open", "Stop waiting"]);
  assert.ok(!away.act().busy);
  const asked = await waiting();
  assert.deepEqual([asked.act().label, asked.act().busy, asked.alt().label], ["Finish", false, "Stop waiting"]);
  for (const s of [away, asked]) assert.equal(s.replacesCancel(), true, "Stop waiting stands in for Cancel");
});

const MISSED = "Paste the whole address from the address bar.";
test("Finish with nothing pasted says so, puts the caret in the field and asks the hub nothing", async () => {
  const sheet = await waiting();
  for (const [n, blank] of [undefined, "   "].entries()) {
    if (blank) sheet.paste(blank);
    sheet.said.length = 0;
    sheet.act().on();
    await tick();
    assert.ok(sheet.said.includes(MISSED));
    assert.equal(sheet.focused(), n + 1);
    assert.equal(sheet.act().busy, false);
  }
  assert.deepEqual(finishes(sheet), []);
});

test("a pasted address on its way marks the same Finish busy, and is never sent twice", async () => {
  const sheet = await waiting({ finish: () => never });
  sheet.paste(`  ${BACK} `);
  const act = sheet.act();
  act.on();
  // The button already drawn turns busy (K21): were `busy` a plain value, it would be drawn anew and lose the focus.
  assert.equal(act.busy, true);
  assert.equal(sheet.act().busy, true);
  sheet.act().on();
  sheet.enter();
  assert.deepEqual(finishes(sheet), [BACK], "sent once, trimmed");
});

test("a refused address is said, frees Finish and can be sent again; the caret goes back only where it was dropped", async () => {
  const no = "that address carries no sign-in code: paste the whole address from the address bar";
  const answers = [];
  const sheet = await waiting({ finish: () => new Promise((r) => answers.push(r)) });
  sheet.paste("http://127.0.0.1:51180/");
  for (const [n, [where, caret]] of [["body", 1], ["Stop waiting", 1], ["sheet", 2], [null, 3]].entries()) {
    sheet.said.length = 0;
    const act = sheet.act();
    act.on();
    assert.equal(act.busy, true);
    sheet.focusOn(where);
    answers[n](no);
    await waitFor(() => !act.busy, { label: "Finish free again" });
    await tick(20);
    assert.ok(sheet.said.includes("That address carries no sign-in code: paste the whole address from the address bar."), "the hub's own words, closed as the page's own are");
    assert.ok(!sheet.said.includes(no), "never as the hub wrote it for its logs");
    assert.equal(sheet.stage(), "working", "still waiting: put right in place");
    assert.equal(sheet.focused(), caret, `focus on ${where}`);
  }
  assert.equal(finishes(sheet).length, 4, "sent again each time");
});

test("a pasted address the hub took and then failed on, its poll not saying so, never puts the hub's own words, an address or a code under the field", async () => {
  const unfinished = "Zoho Cliq's sign-in could not finish. Try again.";
  for (const [reason, want] of [
    ["https://accounts.zoho.in/oauth/v2/token refused the code: invalid_grant: the code has expired", unfinished],
    ["http://127.0.0.1:51180/?code=4/0Abc&state=xyz was refused", unfinished],
    [AFTER.status, "Signed in, but Zoho Cliq's check did not pass. Try again."],
    [AFTER.down, "Zoho Cliq's server is not answering right now. Try again later."],
    [PROGRAM.refused, unfinished],
    ...Object.entries(PASTE_SAYS),
  ]) {
    const sheet = await waiting({ finish: async () => reason });
    sheet.paste(BACK);
    sheet.said.length = 0;
    const act = sheet.act();
    act.on();
    await waitFor(() => !act.busy, { label: "Finish free again" });
    // The kind's signals from the press on: Finish busy, the field's error cleared, Finish free, then the one line.
    assert.deepEqual(sheet.said, [true, "", false, want], reason);
    assert.equal(sheet.stage(), "working", "a later poll says how it ended");
  }
});

test("a program's sign-in: Finish stays busy once its address is taken, until its test on the machine has ended", async () => {
  let end;
  let tested;
  const sheet = await waiting({ cli: true, end: new Promise((r) => (end = r)), finish: async () => (end({ state: "done" }), ""), test: () => new Promise((r) => (tested = r)) });
  sheet.paste(BACK);
  const act = sheet.act();
  act.on();
  await waitFor(() => tested, { label: "the program's test on its way" });
  await tick(20);
  assert.equal(sheet.stage(), "working");
  assert.equal(act.busy, true, "never live again, with nothing left to finish");
  act.on();
  assert.deepEqual(finishes(sheet), [BACK]);
  assert.deepEqual(sheet.finished, []);
  tested({ ok: true });
  await waitFor(() => sheet.finished.length === 1, { label: "connected" });
});

test("a program's sign-in the vendor sent back by itself, the paste open: Finish is busy and the field held until its test has ended", async () => {
  let end;
  let tested;
  const sheet = await waiting({ start: started(), cli: true, end: new Promise((r) => (end = r)), finish: async () => "that address carries no sign-in code", test: () => new Promise((r) => (tested = r)) });
  sheet.pick("Paste address instead");
  const act = sheet.act();
  assert.deepEqual([act.label, act.busy], ["Finish", false], "still to be pasted, or not");
  // A wrong address, refused, and still said as the vendor sends the member back.
  sheet.paste("http://127.0.0.1:51180/");
  act.on();
  await waitFor(() => sheet.said.includes("That address carries no sign-in code."), { label: "the refusal said" });
  assert.equal(act.busy, false);
  sheet.said.length = 0;
  end({ state: "done" });
  await waitFor(() => tested, { label: "the program's test on its way" });
  assert.ok(sheet.said.includes(""), "the refusal is gone: its address is no longer needed");
  assert.equal(act.busy, true, "nothing is left to paste");
  assert.equal(sheet.stage(), "working");
  sheet.paste(BACK);
  act.on();
  sheet.enter();
  await tick();
  assert.deepEqual(finishes(sheet), ["http://127.0.0.1:51180/"], "an address pasted now is never sent");
  tested({ ok: true });
  await waitFor(() => sheet.finished.length === 1, { label: "connected" });
});

test("a program whose test failed after the vendor's return: Try again starts with Finish free", async () => {
  let end;
  const sheet = await waiting({ cli: true, end: new Promise((r) => (end = r)), test: async () => ({ ok: false, reason: "" }) });
  end({ state: "done" });
  await waitFor(() => sheet.stage() === "failed", { label: "the test's failure" });
  assert.equal(sheet.act().label, "Try again");
  // The same answer ends the new try at once, so its Finish is read as it starts.
  sheet.said.length = 0;
  sheet.act().on();
  assert.equal(sheet.stage(), "working");
  assert.ok(sheet.said.includes(false) && !sheet.said.includes(true), "nothing is on its way");
});

test("approved, a program's sign-in says its check, with nothing left to open or paste, and the sheet keeps the focus", async () => {
  for (const start of [started(), pasteStart()]) {
    let end;
    let tested;
    const sheet = await waiting({ cli: true, start, end: new Promise((r) => (end = r)), test: () => new Promise((r) => (tested = r)) });
    // Finish had the focus, and goes: the browser drops it on the page.
    sheet.focusOn("body");
    end({ state: "done" });
    await waitFor(() => tested, { label: "the check on its way" });
    assert.deepEqual(sheet.drawn(), { wait: ["Checking", "Checking Zoho Cliq on Mac."], now: null, buttons: [], lines: [], field: false });
    assert.equal(sheet.spoken.at(-1), "Checking Zoho Cliq on Mac.");
    assert.deepEqual([sheet.act(), sheet.alt().label], [null, "Stop waiting"]);
    await waitFor(() => sheet.sheetFocused(), { label: "the focus given to the sheet" });
    // Stopped there, and begun again: the new try is not one being checked.
    sheet.alt().on();
    assert.equal(sheet.stage(), "idle");
    sheet.act().on();
    assert.equal(sheet.drawn().wait[0], "Waiting");
    tested({ ok: true });
    await tick(20);
    assert.deepEqual(sheet.finished, [], "the stopped try connects nothing");
  }
});

test("a control the member moved to keeps the focus as the check begins", async () => {
  let end;
  const sheet = await waiting({ cli: true, end: new Promise((r) => (end = r)), test: () => never });
  sheet.focusOn("Stop waiting");
  end({ state: "done" });
  await waitFor(() => sheet.drawn().wait[0] === "Checking", { label: "the check on its way" });
  await tick(20);
  assert.equal(sheet.sheetFocused(), false);
});

const TO_OPEN = "Open Zoho Cliq to approve.";
const WAITS = ["Waiting", "Waiting for sign-in"];
/** Past the time in which a second press is the same one's other half. */
const PRESS_APART = 550;

test("a page the browser may have held back is the member's to open: one line, one primary, nothing spinning; pressed, it is waited on", async () => {
  const url = started().output.authorize_url;
  for (const cli of [false, true]) {
    // The hub takes the return itself.
    const away = await waiting({ start: started(), cli, active: false });
    assert.deepEqual(away.tried, [url], "still tried: a browser told to allow it opens it");
    assert.deepEqual(away.drawn(), { wait: null, now: TO_OPEN, buttons: [], lines: ["Paste address instead"], field: false });
    assert.equal(away.spoken.at(-1), TO_OPEN);
    const act = away.act();
    assert.deepEqual([act.label, act.icon, act.busy, away.alt().label], ["Open Zoho Cliq", "i-open", false, "Stop waiting"]);
    act.on();
    assert.deepEqual(away.tried, [url, url]);
    assert.deepEqual([act.label, act.icon], ["Open the page again", "i-open"], "the same button, renamed: its focus kept");
    assert.deepEqual([away.drawn().wait, away.drawn().now], [WAITS, null]);
    // The address asked for: the page first, the field and its hint already there to be read.
    const asked = await waiting({ cli, active: false });
    assert.deepEqual(asked.drawn(), { wait: null, now: TO_OPEN, buttons: [], lines: [], field: true });
    const first = asked.act();
    assert.deepEqual([first.label, first.icon, first.busy], ["Open Zoho Cliq", "i-open", false]);
    first.on();
    assert.deepEqual([first.label, first.icon], ["Finish", undefined], "in place too");
    const after = asked.drawn();
    assert.deepEqual([after.wait, after.now, after.field, after.buttons.map((b) => b.says)], [WAITS, null, true, ["Open the page again"]]);
    assert.deepEqual([asked.tried, finishes(asked)], [[url, url], []]);
    // The hub's own return, its address asked for by the member: the same.
    const chosen = await waiting({ start: started(), cli, active: false });
    chosen.pick("Paste address instead");
    assert.deepEqual([chosen.act().label, chosen.drawn().buttons.length, chosen.drawn().field], ["Open Zoho Cliq", 0, true]);
    chosen.act().on();
    assert.deepEqual([chosen.act().label, chosen.drawn().buttons.length], ["Finish", 1]);
  }
});

test("an address typed says the page was open: the primary is Finish, and stays so with the field cleared", async () => {
  const sheet = await waiting({ active: false });
  const act = sheet.act();
  sheet.paste("   ");
  assert.equal(act.label, "Open Zoho Cliq", "nothing typed yet");
  sheet.paste(BACK);
  assert.deepEqual([act.label, act.icon, sheet.watched()], ["Finish", undefined, []]);
  sheet.paste("");
  assert.equal(act.label, "Finish");
  sheet.paste(BACK);
  act.on();
  assert.deepEqual([finishes(sheet), sheet.tried.length], [[BACK], 1], "handed over, the page not opened again");
});

test("Enter in the field does what the primary does: the page while it is to be opened, then the address", async () => {
  const sheet = await waiting({ active: false });
  sheet.enter({ isComposing: true });
  assert.equal(sheet.tried.length, 1);
  sheet.said.length = 0;
  sheet.enter();
  assert.deepEqual([sheet.tried.length, sheet.act().label], [2, "Finish"]);
  assert.ok(!sheet.said.includes(MISSED), "never told an address is missing before there can be one");
  sheet.paste(BACK);
  await tick(PRESS_APART);
  sheet.enter();
  assert.deepEqual(finishes(sheet), [BACK]);
});

test("the other half of a double press on Open does nothing: not Stop waiting, not Finish, not a second page", async () => {
  for (const start of [started(), pasteStart()]) {
    const sheet = await waiting({ start, active: false });
    sheet.act().on();
    sheet.said.length = 0;
    sheet.act().on();
    sheet.alt().on();
    assert.equal(sheet.stage(), "working", "the sign-in goes on");
    assert.equal(sheet.tried.length, 2, "one page for the press");
    assert.deepEqual(sheet.said, [], "nothing said of an address");
    await tick(PRESS_APART);
    sheet.alt().on();
    assert.equal(sheet.stage(), "idle", "a press of its own is one");
  }
});

/** A press as the browser hands it over, made at `timeStamp` (the page's clock). */
const pressedAt = (timeStamp) => ({ isTrusted: true, timeStamp });

test("a double press on Open is told by when its halves were made, however late a page held up between them hears the second", async (t) => {
  let clock = 10_000;
  t.mock.method(performance, "now", () => clock);
  for (const [how, make] of [["the hub's return", started], ["an address asked for", pasteStart]]) {
    clock += 60_000;
    const sheet = await waiting({ start: make(), active: false });
    const first = clock;
    sheet.act().on(pressedAt(first));
    assert.equal(sheet.tried.length, 2, `${how}: opened`);
    sheet.said.length = 0;
    // The page held up for 950 ms: the second half, made sooner, is heard only then.
    clock = first + 950;
    for (const ms of [150, 499]) {
      const again = pressedAt(first + ms);
      sheet.act().on(again);
      sheet.alt().on(again);
      if (sheet.drawn().field) {
        sheet.enter(again);
        assert.equal(sheet.presses.at(-1)?.timeStamp, first + ms, `${how}: Enter told to the frame, as it was made`);
      }
      assert.deepEqual([sheet.stage(), sheet.tried.length, sheet.said, finishes(sheet)], ["working", 2, [], []], `${how}: made ${ms} ms after, heard 950 ms after: the second half still`);
    }
    // The page's own button under the address field. The kind drawn again keeps no press (`drawn`): both are on one drawing.
    const under = sheet.drawn().buttons.find((b) => b.says === "Open the page again");
    assert.equal(!!under, make === pasteStart, `${how}: drawn under the field alone`);
    if (under) {
      for (const [ms, pages] of [[0, 3], [150, 3], [499, 3], [500, 4]]) {
        under.press(pressedAt(first + ms));
        assert.equal(sheet.tried.length, pages, `${how}: under the field, made ${ms} ms after, heard 950 ms after`);
      }
    }
    sheet.alt().on(pressedAt(first + 500));
    assert.equal(sheet.stage(), "idle", `${how}: a press made 500 ms after the first is its own`);

    // The other way round: the first heard late, the two heard 10 ms apart but made 600 ms apart.
    clock += 60_000;
    const late = await waiting({ start: make(), active: false });
    const then = clock;
    clock = then + 700;
    late.act().on(pressedAt(then));
    clock += 10;
    late.alt().on(pressedAt(then + 600));
    assert.equal(late.stage(), "idle", `${how}: two presses made 600 ms apart are two`);

    // No event, or one a script made (its time is not the member's): made as it is heard.
    for (const e of [undefined, { isTrusted: false, timeStamp: 1 }]) {
      clock += 60_000;
      const bare = await waiting({ start: make(), active: false });
      bare.act().on(e);
      clock += 499;
      bare.alt().on(e);
      assert.equal(bare.stage(), "working", `${how}: 499 ms after, ${e ? "a script's" : "no event"}`);
      clock += 1;
      bare.alt().on(e);
      assert.equal(bare.stage(), "idle", `${how}: 500 ms after, ${e ? "a script's" : "no event"}`);
    }
  }
});

test("the focus goes to the next step: Open while it is to be pressed, then the field, but on a phone", async () => {
  for (const start of [started(), pasteStart()])
    for (const [where, taken] of [["body", true], ["sheet", true], ["Stop waiting", false]]) {
      const sheet = await remoteSheet({ start, end: never, active: false });
      sheet.act().on();
      sheet.focusOn(where);
      await waitFor(() => sheet.tried.length === 1, { label: "the sign-in started" });
      sheet.effects();
      await tick(20);
      assert.equal(sheet.primaryFocused(), taken, `focus on ${where}`);
      assert.equal(sheet.focused(), 0, "no caret before there is an address");
    }
  for (const [phone, caret] of [[false, 1], [true, 0]]) {
    const sheet = await waiting({ active: false, phone });
    sheet.act().on();
    sheet.effects();
    await tick(20);
    assert.equal(sheet.focused(), caret, `opened, phone ${phone}`);
    // Asked for by the member: at once, opened or not.
    const chosen = await waiting({ start: started(), active: false, phone });
    chosen.pick("Paste address instead");
    chosen.effects();
    await tick(20);
    assert.equal(chosen.focused(), caret, `chosen, phone ${phone}`);
  }
});

test("a page the browser could open, or one it does not say of, is waited on as before; each try asks anew", async () => {
  for (const active of [true, undefined]) {
    const sheet = await waiting({ start: started(), active });
    assert.deepEqual([sheet.act().label, sheet.drawn().wait, sheet.tried.length, sheet.watched()], ["Open the page again", WAITS, 1, []], `active ${active}`);
    assert.ok(!sheet.spoken.includes(TO_OPEN));
  }
  const sheet = await waiting({ start: started(), active: false });
  sheet.act().on();
  assert.equal(sheet.act().label, "Open the page again");
  await tick(PRESS_APART);
  sheet.alt().on();
  sheet.act().on();
  await waitFor(() => sheet.act(), { label: "the next try's sign-in started" });
  assert.equal(sheet.act().label, "Open Zoho Cliq", "the last try's press opened the last try's page");
});

const SAFARI = {
  mac: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15",
  iphone: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Mobile/15E148 Safari/604.1",
  "an iPad as a Mac, in the app": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)",
  "Chrome on an iPhone": "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/159.0.0.0 Mobile/15E148 Safari/604.1",
  "Edge on an iPad, as a Mac": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.0 EdgiOS/159.0.0.0 Safari/605.1.15",
};
const NOT_WEBKIT = {
  chrome: CHROME,
  edge: `${CHROME} Edg/159.0.0.0`,
  opera: `${CHROME} OPR/140.0.0.0`,
  "the Android app": "Mozilla/5.0 (Linux; Android 16; Pixel 9; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/159.0.0.0 Mobile Safari/537.36",
  firefox: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:150.0) Gecko/20100101 Firefox/150.0",
};

test("WebKit calls a press fresh that opens nothing after a wait: its page is the member's to open, whatever it says", async () => {
  for (const [name, ua] of Object.entries(SAFARI)) {
    const sheet = await waiting({ start: started(), ua, active: true });
    assert.deepEqual([sheet.act().label, sheet.drawn().now, sheet.spoken.at(-1)], ["Open Zoho Cliq", TO_OPEN, TO_OPEN], name);
  }
  for (const [name, ua] of Object.entries(NOT_WEBKIT)) assert.equal((await waiting({ start: started(), ua, active: true })).act().label, "Open the page again", name);
});

test("a page that opened with no fresh press takes the member away, and is then waited on: at once, or within 2s", async () => {
  for (const ua of [CHROME, SAFARI.mac])
    for (const goes of ["blur", "hide"]) {
      const sheet = await waiting({ ua, active: false });
      assert.deepEqual(sheet.watched(), ["blur", "visibilitychange"]);
      sheet.show();
      assert.equal(sheet.act().label, "Open Zoho Cliq", "come back to, not gone from");
      sheet[goes]();
      assert.deepEqual([sheet.act().label, sheet.drawn().wait, sheet.watched()], ["Finish", WAITS, []], goes);
      // Gone as it was tried: never asked for at all.
      const quick = await waiting({ start: started(), ua, active: false, opens: (page) => page[goes]() });
      await tick();
      assert.deepEqual([quick.act().label, quick.drawn().now, quick.watched()], ["Open the page again", null, []], goes);
      assert.ok(!quick.spoken.includes(TO_OPEN), "and nothing said of it");
    }
});

test("what a screen reader was told of a page to open goes once it is open, however it was opened, and once only", async () => {
  for (const [how, open] of [["a press", (s) => s.act().on()], ["Enter", (s) => s.enter()], ["an address typed", (s) => s.paste(BACK)], ["by itself", (s) => s.blur()], ["by itself, in a tab", (s) => s.hide()]]) {
    const sheet = await waiting({ active: false });
    assert.equal(sheet.spoken.at(-1), TO_OPEN);
    const before = sheet.spoken.length;
    open(sheet);
    assert.deepEqual(sheet.spoken.slice(before), [""], how);
    sheet.paste(`${BACK}&more`);
    assert.equal(sheet.spoken.length, before + 1, `${how}: nothing left to clear`);
  }
  // Approved with no word of its opening: cleared, and a program's check said after it.
  for (const [cli, then] of [[true, ["", "Checking Zoho Cliq on Mac."]], [false, [""]]]) {
    let end;
    const sheet = await waiting({ cli, active: false, end: new Promise((r) => (end = r)), test: () => never });
    const before = sheet.spoken.length;
    end({ state: "done" });
    await waitFor(() => sheet.spoken.length === before + then.length, { label: "the approval heard" });
    assert.deepEqual(sheet.spoken.slice(before), then);
  }
  // Never held back: nothing was said of it, so nothing is cleared over the wait's own word.
  const open = await waiting({ active: true });
  const before = open.spoken.length;
  open.paste(BACK);
  assert.equal(open.spoken.length, before);
});

test("the member leaving later is no page opening: not past 2s, nor once the sign-in was stopped, closed or opened", async () => {
  const late = await waiting({ start: started(), active: false });
  await tick(2100);
  assert.deepEqual(late.watched(), []);
  late.blur();
  late.hide();
  assert.equal(late.act().label, "Open Zoho Cliq");
  for (const [how, end] of [["stopped", (s) => s.alt().on()], ["closed", (s) => s.close()], ["opened by a press", (s) => s.act().on()], ["an address typed", (s) => s.paste(BACK)]]) {
    const sheet = await waiting({ active: false });
    await end(sheet);
    assert.deepEqual(sheet.watched(), [], how);
  }
});

test("Paste address instead gives the field the caret, but on a phone", async () => {
  for (const [phone, caret] of [[false, 1], [true, 0]]) {
    const sheet = await waiting({ start: started(), phone });
    assert.equal(sheet.act().label, "Open the page again", "the hub takes the return itself");
    sheet.effects();
    await tick(20);
    assert.equal(sheet.focused(), 0, "nothing to type in yet");
    sheet.pick("Paste address instead");
    assert.equal(sheet.act().label, "Finish");
    sheet.effects();
    await tick(20);
    assert.equal(sheet.focused(), caret, `phone ${phone}`);
  }
});

test("the field takes the caret as it comes, but on a phone", async () => {
  for (const [phone, caret] of [[false, 1], [true, 0]]) {
    const sheet = await waiting({ phone });
    sheet.effects();
    await tick(20);
    assert.equal(sheet.focused(), caret);
  }
});

test("Enter in the field finishes, but not one that ends a composition", async () => {
  const sheet = await waiting();
  sheet.paste(BACK);
  sheet.enter({ isComposing: true });
  sheet.enter({ key: "a" });
  assert.deepEqual(finishes(sheet), []);
  sheet.enter();
  assert.deepEqual(finishes(sheet), [BACK]);
});

test("stopped with an address on its way: the next try starts free, and the old answer says nothing on it", async () => {
  let answer;
  const sheet = await waiting({ finish: () => new Promise((r) => (answer = r)) });
  sheet.paste(BACK);
  sheet.act().on();
  sheet.alt().on();
  assert.equal(sheet.stage(), "idle");
  sheet.act().on();
  await waitFor(() => sheet.act()?.label === "Finish", { label: "the new try asking for its address" });
  assert.equal(sheet.act().busy, false);
  sheet.said.length = 0;
  answer("that address is from another sign-in");
  await tick(20);
  assert.deepEqual(sheet.said, [], "the first try's answer touches nothing of the second's");
});

test("the paste always says where its address is found, the page is a plain press under it, and the foot's button waits as K21 asks", async () => {
  const sheet = await waiting({ start: started() });
  const body = KINDS.slice(KINDS.indexOf("function RemoteKind"), KINDS.indexOf("\nfunction ", KINDS.indexOf("function RemoteKind") + 10));
  // Read as it is written: the stand-in draws the field once, before the sign-in has started.
  const hint = /hint=\{waits\(\) \? undefined : (started\(\)\?\.callback_mode === "paste" \? .+ : "[^"]+")\}$/m.exec(body)?.[1];
  assert.ok(hint, "one hint for each way the address is asked for");
  const says = (callback_mode, caught = false) => new Function("started", "auto", `return ${hint};`)(() => callback_mode && { callback_mode }, () => caught);
  assert.equal(says("paste"), "After you approve, the page may not load. Copy its address from the address bar.", "asked for by the hub: nothing may answer there");
  assert.equal(says("paste", true), "After you approve, the page may not load. Copy its link from the address bar.");
  assert.equal(says("hub"), "Copy it from the address bar after you approve.", "opened by hand");
  assert.equal(sheet.field().hint, says(undefined));
  assert.match(body, /placeholder=\{siteOf\(started\(\)\?\.redirect_uri\) \? `Starts with \$\{siteOf\(started\(\)\?\.redirect_uri\)\}` : undefined\}/, "never an address that looks filled in");
  assert.match(body, /<Show when=\{opened\(\)\}>\s+<div class="um-int-f">\s+<Btn icon="i-open" onClick=\{reopen\}>\s+Open the page again/);
  assert.match(body, /get busy\(\) \{\s+return sending\(\);/, "read by the button alone, never as act is made");
  assert.match(body, /get busy\(\) \{\s+return asked && sending\(\);/, "nor where nothing catches the return");
  assert.match(SHEET, /busy\?: boolean;/);
  const btn = SHEET.slice(SHEET.indexOf("const btn = ("), SHEET.indexOf("const standing = "));
  assert.match(btn, /disabled=\{!!a\.disabled\}/);
  assert.match(btn, /aria-busy=\{a\.busy \? "true" : undefined\}/);
  assert.match(btn, /aria-disabled=\{a\.busy \? "true" : undefined\}/);
  assert.match(btn, /if \(a\.busy\) return;\s+a\.on\(e\);/, "the kind is handed the press, for when it was made");
});

// ------------------------------------------------------------------ its return caught on the member's own machine

/** A hub that sends the browser back to `port` of this machine, as it was asked. */
const comesBack = (pinned) => (args) => {
  const redirect = pinned ?? `http://127.0.0.1:${args.redirectPort ?? 51180}/`;
  return pasteStart({ redirect_uri: redirect, authorize_url: "https://auth.example.com/authorize?state=st-9" });
};
const PINNED = (uri) => ({ flow: "remote_mcp_oauth", remote_mcp_oauth: { redirect_uri: uri } });
const startsOf = (sheet) => sheet.hubCalls.filter(([n]) => n === "start").map(([, a]) => a);
const opened = (sheet, times = 1) => waitFor(() => sheet.hubCalls.filter(([n]) => n === "open").length === times, { label: "the vendor's page open" });

test("caught on this device: the port tried first, listening before the page opens, the paste folded, the return handed over", async () => {
  const device = captureBridge();
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device });
  assert.equal(sheet.act().label, "Connect Zoho Cliq");
  sheet.act().on();
  await opened(sheet);
  assert.deepEqual(startsOf(sheet).map((a) => a.redirectPort), [51180]);
  assert.deepEqual(device.open().map((c) => [c.port, c.state]), [[51180, "st-9"]], "listening for this sign-in's own state");
  assert.equal(sheet.act().label, "Open the page again", "nothing is asked for while it listens");
  assert.equal(sheet.act().quiet, true, "nor has anything to be pressed");
  sheet.polled(undefined);
  assert.equal(sheet.act().label, "Open the page again", "the hub says nothing: this device listens");
  device.caught("code=c&state=st-9");
  await waitFor(() => finishes(sheet).length === 1, { label: "handed to the hub" });
  assert.deepEqual(finishes(sheet), ["http://127.0.0.1:51180/?code=c&state=st-9"]);
  assert.equal(sheet.act(), null, "nothing left to press but Stop waiting");
  assert.equal(sheet.alt().label, "Stop waiting");
});

/** The wait's own words, drawn, where returns are caught. */
const CAUGHT_WAITS = ["Waiting", "Waiting for sign-in"];
/** What the help clock listens for once the page was tried, and with it the watch on a page that may have been held back. */
const HELP_WATCH = ["blur", "focus", "visibilitychange"];
const BOTH_WATCH = ["blur", "blur", "focus", "visibilitychange", "visibilitychange"];

test("caught on this device: a page the browser may have held back is the member's to open while it listens; pressed, it is waited on", async () => {
  for (const [ua, active] of [[CHROME, false], [SAFARI.mac, true]]) {
    const device = captureBridge();
    const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, ua, active });
    sheet.act().on();
    await opened(sheet);
    await tick(20);
    const act = sheet.act();
    assert.deepEqual([act.label, act.icon, act.quiet], ["Open Zoho Cliq", "i-open", false], "the one next step");
    assert.deepEqual([sheet.drawn().wait, sheet.drawn().now], [null, TO_OPEN], "nothing spins");
    assert.ok(!sheet.spoken.includes(TO_OPEN), "read out where it stands, never twice");
    assert.ok(sheet.primaryFocused());
    assert.deepEqual(sheet.watched(), BOTH_WATCH);
    assert.equal(device.open().length, 1, "listening all along");
    act.on();
    assert.equal(sheet.tried.length, 2, "in the press itself: WebKit opens nothing after it");
    assert.deepEqual([act.label, act.quiet], ["Open the page again", true], "the same button, renamed: its focus kept");
    assert.deepEqual([sheet.drawn().wait, sheet.drawn().now, sheet.watched()], [CAUGHT_WAITS, null, HELP_WATCH]);
    // The other half of a double press.
    act.on();
    sheet.alt().on();
    assert.deepEqual([sheet.tried.length, sheet.stage()], [2, "working"]);
    await tick(PRESS_APART);
    sheet.alt().on();
    assert.equal(sheet.stage(), "idle");
    sheet.act().on();
    await opened(sheet, 3);
    assert.equal(sheet.act().label, "Open Zoho Cliq", "each try asks anew");
    sheet.close();
  }
});

test("caught on this device: a page held back that opened after all is waited on, and one that came back was open", async () => {
  const begun = async () => {
    const device = captureBridge();
    const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, active: false });
    sheet.act().on();
    await opened(sheet);
    await tick();
    assert.equal(sheet.act().label, "Open Zoho Cliq");
    return { device, sheet };
  };
  for (const goes of ["blur", "hide"]) {
    const { sheet } = await begun();
    sheet[goes]();
    assert.deepEqual([sheet.act().label, sheet.act().quiet, sheet.drawn().wait], ["Open the page again", true, CAUGHT_WAITS], goes);
    sheet.close();
  }
  const { device, sheet } = await begun();
  device.caught("code=c&state=st-9");
  await waitFor(() => finishes(sheet).length === 1, { label: "handed to the hub" });
  assert.deepEqual([sheet.act(), sheet.drawn().now, sheet.drawn().wait, sheet.watched()], [null, null, ["Waiting", "Connecting to Zoho Cliq"], HELP_WATCH]);
});

test("nothing listens and the page may be held back: the page first, then the link; a machine that listens after all asks for the page still", async () => {
  const begun = async () => {
    const sheet = await remoteSheet({ start: comesBack(), end: never, capture: captureBridge({ none: true }), active: false });
    sheet.act().on();
    await opened(sheet);
    sheet.effects();
    await tick(20);
    return sheet;
  };
  const sheet = await begun();
  const act = sheet.act();
  assert.deepEqual([act.label, act.icon, act.busy, sheet.drawn().now, sheet.drawn().field, sheet.drawn().buttons.length], ["Open Zoho Cliq", "i-open", false, TO_OPEN, true, 0]);
  assert.equal(sheet.focused(), 0, "no caret before there is a link");
  sheet.enter();
  assert.deepEqual([sheet.tried.length, act.label, act.icon], [2, "Finish", undefined], "Enter does what the primary does");
  assert.ok(!sheet.said.includes("Paste the link first."));
  sheet.effects();
  await tick(20);
  assert.equal(sheet.focused(), 1);
  assert.deepEqual([sheet.drawn().wait, sheet.drawn().buttons.map((b) => b.says)], [CAUGHT_WAITS, ["Open the page again"]]);
  sheet.close();
  // A link typed says the page was open.
  const typed = await begun();
  typed.paste(BACK);
  typed.act().on();
  assert.deepEqual([typed.tried.length, finishes(typed)], [1, [BACK]]);
  typed.close();
  const heard = await begun();
  heard.hears("listening");
  assert.deepEqual([heard.act().label, heard.act().quiet, heard.drawn().now], ["Open Zoho Cliq", false, TO_OPEN]);
  heard.close();
});

test("the other half of a double press on Open the page again opens no second page, in the foot or in the help", async () => {
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: captureBridge() });
  sheet.act().on();
  await opened(sheet);
  await tick();
  const act = sheet.act();
  assert.equal(act.label, "Open the page again");
  act.on();
  // The first is done with by now: only the time between them tells.
  await tick(20);
  act.on();
  assert.equal(sheet.tried.length, 2, "one page for the press");
  await tick(PRESS_APART);
  sheet.help();
  const { onOpen } = sheet.drawn().help;
  onOpen();
  await tick(20);
  onOpen();
  assert.equal(sheet.tried.length, 3, "nor from the help's own button");
  await tick(PRESS_APART);
  onOpen();
  assert.equal(sheet.tried.length, 4, "a press of its own is one");
  sheet.close();
});

test("Open the page again, in the foot and in the help, tells a double press by when it was made too", async (t) => {
  let clock = 10_000;
  t.mock.method(performance, "now", () => clock);
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: captureBridge() });
  sheet.act().on();
  await opened(sheet);
  await tick();
  for (const where of ["the foot", "the help"]) {
    if (where === "the help") sheet.help();
    const press = where === "the help" ? sheet.drawn().help.onOpen : (e) => sheet.act().on(e);
    clock += 60_000;
    const first = clock;
    const before = sheet.tried.length;
    press(pressedAt(first));
    await tick(20);
    assert.equal(sheet.tried.length, before + 1, `${where}: opened`);
    clock = first + 950;
    for (const ms of [150, 499]) {
      press(pressedAt(first + ms));
      await tick(20);
      assert.equal(sheet.tried.length, before + 1, `${where}: made ${ms} ms after, heard 950 ms after: no second page`);
    }
    press(pressedAt(first + 500));
    await tick(20);
    assert.equal(sheet.tried.length, before + 2, `${where}: a press made 500 ms after is its own`);
  }
  sheet.close();
  assert.match(source("settings/CaptureStatus.tsx"), /onClick=\{\(e\?: MouseEvent\) => props\.onOpen\(e\)\}/, "the help's own button hands its press on");
});

test("a phone that cannot listen has its page opened in the press itself, its port not asked for again first", async () => {
  const uri = "http://localhost:5000/callback";
  const device = captureBridge({ opens: true, taken: [5000] });
  const sheet = await remoteSheet({ way: PINNED(uri), start: comesBack(uri), end: never, capture: device, phone: true, ua: SAFARI.iphone, active: true });
  sheet.act().on();
  await opened(sheet);
  await tick();
  assert.equal(sheet.act().label, "Open Zoho Cliq");
  const asked = device.starts.length;
  sheet.act().on();
  assert.deepEqual([sheet.tried.length, device.starts.length, sheet.act().label], [2, asked, "Finish"]);
  sheet.close();
  // Its page opened by the app and closed, the port gone since: the press is spent by the time that is known.
  const lost = captureBridge({ opens: true });
  const again = await remoteSheet({ start: comesBack(), end: never, capture: lost, phone: true, ua: SAFARI.iphone, active: true });
  again.act().on();
  await waitFor(() => lost.open().some((c) => c.authorize_url), { label: "the page opened by the device" });
  await tick();
  assert.deepEqual([again.act().label, again.act().quiet, again.drawn().now, again.tried.length], ["Open the page again", true, null, 0], "opened by the app, no press needed");
  lost.end("cancelled");
  lost.bridge.oauthCaptureStart = async () => ({ status: "port_in_use" });
  again.act().on();
  await opened(again);
  await tick();
  assert.equal(again.act().label, "Open Zoho Cliq", "tried after the press, so held back");
  await tick(PRESS_APART);
  again.act().on();
  assert.deepEqual([again.tried.length, again.act().label], [2, "Finish"]);
  again.close();
});

test("the desktop app opens the page itself, press or no press: never asked for; a web view left to open it is", async () => {
  for (const [outside, label] of [[() => true, "Open the page again"], [() => false, "Open Zoho Cliq"]]) {
    for (const capture of [captureBridge(), undefined]) {
      const sheet = await remoteSheet({ start: capture ? comesBack() : started(), end: never, capture, ua: SAFARI.mac, active: false, outside });
      sheet.act().on();
      await waitFor(() => sheet.tried.length === 1, { label: "the page tried" });
      await tick();
      assert.equal(sheet.act().label, label, capture ? "caught" : "not caught");
      sheet.close();
    }
  }
});

test("51180 taken: another port, chosen before the one start, so no client is registered twice and a secret is sent once", async () => {
  const device = captureBridge({ taken: [51180] });
  const sheet = await remoteSheet({ cli: true, secret: "shh", start: comesBack(), end: never, capture: device });
  sheet.act().on();
  await opened(sheet);
  const [only, ...more] = startsOf(sheet);
  assert.equal(more.length, 0);
  assert.ok(only.redirectPort > 1024 && only.redirectPort !== 51180);
  assert.deepEqual(only.secrets, { client_secret: "shh" });
  assert.equal(device.open()[0].port, only.redirectPort);
});

test("a pinned port taken here: the hub asks the member's machines, and the paste shows only as none listens", async () => {
  const uri = "http://localhost:5000/callback";
  const device = captureBridge({ taken: [5000] });
  const sheet = await remoteSheet({ way: PINNED(uri), start: comesBack(uri), end: never, capture: device });
  sheet.act().on();
  await opened(sheet);
  assert.deepEqual(startsOf(sheet).map((a) => a.redirectPort), [undefined]);
  assert.equal(sheet.act().label, "Finish", "nobody listens: the address is asked for");
  assert.equal(device.starts.length, 1, "the port tried once, never asked for again");
  sheet.hears("listening");
  assert.equal(sheet.act().label, "Open the page again", "a machine does");
  sheet.polled("port_in_use");
  assert.equal(sheet.act().label, "Finish");
  sheet.hears("caught");
  assert.deepEqual(sheet.hubCalls.at(-1), ["poke"], "the hub is asked at once: its poll finishes it");
  assert.equal(sheet.act(), null);
});

test("no catcher at all, by the hub's word or its silence: the address is pasted", async () => {
  const device = captureBridge({ none: true });
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device });
  sheet.act().on();
  await opened(sheet);
  assert.equal(device.starts.length, 1);
  for (const word of [undefined, "none", "unavailable"]) {
    sheet.polled(word);
    assert.equal(sheet.act().label, "Finish", String(word));
  }
  sheet.paste(BACK);
  sheet.act().on();
  assert.deepEqual(finishes(sheet), [BACK]);
});

test("a return handed over and refused: the sheet's own failed screen, why it was, what it made taken back, and Try again", async () => {
  for (const [reason, says] of [
    ["the authorization server refused the sign-in: access_denied", NOT_APPROVED],
    ["https://mcp.linear.app/token refused the code: invalid_grant: the code has expired", "Zoho Cliq's sign-in could not finish. Try again."],
    ["Pill could not reach the hub. Try again.", "Pill could not reach the hub. Try again."],
  ]) {
    const device = captureBridge();
    const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, finish: async () => reason });
    sheet.act().on();
    await opened(sheet);
    device.caught("error=access_denied&state=st-9");
    await waitFor(() => sheet.stage() === "failed" && bare(sheet.rows), { label: "failed, and taken back" });
    assert.equal(sheet.why(), says);
    assert.equal(sheet.act().label, "Try again");
    assert.equal(sheet.hearing(), 0);
    assert.deepEqual(sheet.said.filter((v) => typeof v === "string" && v), [], "never a field's error as well");
  }
});

test("a return another device finished first: nothing is said, and the sheet is not left waiting for good", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  /** Lets what is under way go on, the clock with it. */
  const turn = async (n = 60) => {
    for (let i = 0; i < n; i++) (await Promise.resolve(), t.mock.timers.tick(i % 6 ? 0 : 1));
  };
  const device = captureBridge();
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, finish: async () => "what was handed in is already with the provider" });
  sheet.act().on();
  await turn();
  device.caught("code=c&state=st-9");
  await turn();
  assert.deepEqual([sheet.stage(), sheet.act()], ["working", null], "its poll says how it ends");
  t.mock.timers.tick(captures.FOLLOW_MOST_MS);
  await turn();
  assert.deepEqual([sheet.stage(), sheet.why()], ["failed", "Zoho Cliq's sign-in could not finish. Try again."]);
});

test("a machine that is starting again is waited on afresh, once for each time the hub says so", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const turn = async (n = 60) => {
    for (let i = 0; i < n; i++) (await Promise.resolve(), t.mock.timers.tick(i % 6 ? 0 : 1));
  };
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: captureBridge({ none: true }) });
  sheet.act().on();
  await turn();
  for (let n = 0; n < 2; n++) {
    sheet.hears("starting");
    assert.equal(sheet.act().label, "Open the page again");
    t.mock.timers.tick(captures.STARTING_MOST_MS - 100);
    // Each poll says it again: that alone never makes it wait longer.
    sheet.polled("starting");
    t.mock.timers.tick(100);
    assert.equal(sheet.act().label, "Finish", "a machine that never answers does not hold the paste back");
  }
  sheet.close();
});

test("a phone opens the vendor's page itself, once it listens; closed, there is only the page to open again, the same way", async () => {
  const device = captureBridge({ opens: true });
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, phone: true });
  const pages = () => device.starts.map((r) => r.authorize_url).filter(Boolean).length;
  sheet.act().on();
  await waitFor(() => pages() === 1, { label: "the page opened by the device" });
  await tick();
  assert.equal(sheet.hubCalls.filter(([n]) => n === "open").length, 0, "never in the browser too");
  assert.equal(sheet.act().label, "Open the page again");
  sheet.act().on();
  sheet.act().on();
  await waitFor(() => pages() === 2, { label: "opened again, once" });
  await tick();
  assert.equal(device.open().length, 1);
  assert.equal(sheet.act().label, "Open the page again", "its old catcher's end says nothing of the new one");
  device.end("cancelled");
  assert.deepEqual([sheet.act().label, sheet.act().quiet], ["Open the page again", false], "the one thing to press");
  assert.equal(startsOf(sheet).length, 1, "one sign-in all along");
});

test("a phone slow to open the vendor's page: nothing is opened beside it, and the address is not asked for meanwhile", { timeout: 20_000 }, async () => {
  const device = captureBridge({ opens: true });
  const start = device.bridge.oauthCaptureStart;
  let answer;
  device.bridge.oauthCaptureStart = (r) => (r.authorize_url ? new Promise((done) => (answer = () => done(start(r)))) : start(r));
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, phone: true });
  sheet.act().on();
  await waitFor(() => answer, { label: "the page asked for" });
  // Past what an app with no page to open is given (`ANSWER_MOST_MS`).
  await tick(captures.ANSWER_MOST_MS + 200);
  assert.equal(sheet.act().label, "Open the page again");
  answer();
  await tick();
  assert.equal(sheet.hubCalls.filter(([n]) => n === "open").length, 0, "never in the browser too");
  assert.equal(device.open().length, 1, "listening, not called off");
  assert.equal(sheet.act().label, "Open the page again");
});

test("a phone slow to answer its port's try: the vendor's page is still opened by the device, listening, never in the browser", { timeout: 20_000 }, async () => {
  const device = captureBridge({ opens: true, one: true });
  const start = device.bridge.oauthCaptureStart;
  let answer;
  device.bridge.oauthCaptureStart = (r) => (r.authorize_url ? start(r) : new Promise((done) => (answer = () => done(start(r)))));
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, phone: true });
  sheet.act().on();
  await waitFor(() => answer, { label: "the port tried" });
  await waitFor(() => device.open().some((c) => c.authorize_url), { label: "the page opened by the device", timeoutMs: captures.ANSWER_MOST_MS + 5_000 });
  await tick();
  assert.deepEqual(startsOf(sheet).map((a) => a.redirectPort), [51180], "started for the port it listens on");
  assert.equal(sheet.hubCalls.filter(([n]) => n === "open").length, 0);
  assert.deepEqual([sheet.act().label, sheet.act().quiet], ["Open the page again", true], "listening, the address not asked for");
  sheet.close();
});

test("a phone's page opened again after a long wait: starting afresh, the address not asked for until that takes too long", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const turn = async (n = 60) => {
    for (let i = 0; i < n; i++) (await Promise.resolve(), t.mock.timers.tick(i % 6 ? 0 : 1));
  };
  const device = captureBridge({ opens: true });
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, phone: true });
  sheet.act().on();
  await turn();
  t.mock.timers.tick(captures.STARTING_MOST_MS);
  device.end("cancelled");
  const start = device.bridge.oauthCaptureStart;
  let answer;
  device.bridge.oauthCaptureStart = (r) => new Promise((done) => (answer = () => done(start(r))));
  sheet.act().on();
  await turn();
  assert.ok(answer, "asked for again");
  assert.deepEqual([sheet.act().label, sheet.act().quiet], ["Open the page again", true], "starting, never the paste");
  t.mock.timers.tick(captures.STARTING_MOST_MS);
  await turn();
  assert.equal(sheet.act().label, "Finish", "one that never answers is not waited on for good");
  answer();
  await turn();
  assert.deepEqual([sheet.act().label, sheet.act().quiet], ["Open the page again", true], "listening after all");
  assert.equal(sheet.hubCalls.filter(([n]) => n === "open").length, 0, "never in the browser too");
  sheet.close();
});

test("a phone's catcher that took too long and then failed opened no page: it is the member's to open, never Finish first", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const turn = async (n = 60) => {
    for (let i = 0; i < n; i++) (await Promise.resolve(), t.mock.timers.tick(i % 6 ? 0 : 1));
  };
  /** Past `STARTING_MOST_MS` with no answer: `answer` gives it. */
  const slow = async () => {
    const device = captureBridge({ opens: true });
    const start = device.bridge.oauthCaptureStart;
    let answer;
    device.bridge.oauthCaptureStart = (r) => (r.authorize_url ? new Promise((done) => (answer = (said) => done(said ?? start(r)))) : start(r));
    const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device, phone: true, ua: SAFARI.iphone, active: true });
    sheet.act().on();
    await turn();
    assert.ok(answer, "the page asked for");
    t.mock.timers.tick(captures.STARTING_MOST_MS);
    await turn();
    assert.deepEqual([sheet.act().label, sheet.tried.length], ["Finish", 0], "its page may be up: the link is asked for, and nothing opened beside it");
    return { device, sheet, answer };
  };
  for (const status of ["unavailable", "error", "port_in_use"]) {
    const { sheet, answer } = await slow();
    answer({ status });
    await turn();
    const act = sheet.act();
    assert.deepEqual([act.label, act.icon, sheet.drawn().now, sheet.drawn().wait, sheet.drawn().field], ["Open Zoho Cliq", "i-open", TO_OPEN, null, true], status);
    assert.equal(sheet.tried.length, 1, `${status}: tried once in the browser, as where it fails at once`);
    act.on();
    assert.deepEqual([sheet.tried.length, act.label], [2, "Finish"], `${status}: opened in the press`);
    sheet.close();
  }
  // The browser opened it after all.
  const went = await slow();
  went.answer({ status: "unavailable" });
  await turn();
  went.sheet.blur();
  assert.equal(went.sheet.act().label, "Finish");
  went.sheet.close();
  // A link typed says it was open: that stands, and no page is opened over it.
  const typed = await slow();
  typed.sheet.paste(BACK);
  typed.answer({ status: "error" });
  await turn();
  assert.deepEqual([typed.sheet.act().label, typed.sheet.tried.length], ["Finish", 0]);
  typed.sheet.close();
  // It listened, so it opened its page; its listener lost later says nothing of that.
  const heard = await slow();
  heard.answer();
  await turn();
  assert.equal(heard.sheet.act().label, "Open the page again");
  heard.device.end("error");
  await turn();
  assert.deepEqual([heard.sheet.act().label, heard.sheet.tried.length], ["Finish", 0]);
  heard.sheet.close();
});

test("a catcher that runs out asks the hub at once, and offers only a new sign-in", async () => {
  const device = captureBridge();
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device });
  sheet.act().on();
  await opened(sheet);
  device.end("timeout");
  assert.deepEqual(sheet.hubCalls.at(-1), ["poke"], "whose poll says it ran out");
  assert.equal(sheet.act().label, "Try again");
});

test("Try again with the line down, from a catch that ran out: the old sign-in is stopped and what it made taken back", async () => {
  const line = { down: false };
  const device = captureBridge();
  const sheet = await remoteSheet({ line, start: comesBack(), end: never, capture: device });
  sheet.act().on();
  await opened(sheet);
  device.end("timeout");
  line.down = true;
  sheet.act().on();
  assert.deepEqual([sheet.stage(), sheet.why(), sheet.hearing()], ["failed", LOST, 0]);
  assert.deepEqual(sheet.hubCalls.at(-1), ["wait-cancel", "rmf_1"]);
  await waitFor(() => bare(sheet.rows), { label: "taken back" });
  sheet.act().on();
  assert.equal(sheet.hubCalls.filter(([n]) => n === "wait-cancel").length, 1, "once");
  line.down = false;
  sheet.act().on();
  await opened(sheet, 2);
  sheet.close();
});

test("caught by another of the member's machines: the link is not asked for while the hub finishes it, whose polls no longer say how it stands", async () => {
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: captureBridge({ none: true }) });
  sheet.act().on();
  await opened(sheet);
  sheet.polled(undefined);
  assert.equal(sheet.act().label, "Finish", "nothing listens as far as is known: it is pasted");
  sheet.polled("listening");
  assert.equal(sheet.act().label, "Open the page again");
  sheet.hears("caught");
  assert.deepEqual(sheet.hubCalls.at(-1), ["poke"]);
  assert.equal(sheet.act(), null);
  for (let i = 0; i < 3; i++) sheet.polled(undefined);
  assert.equal(sheet.act(), null, "signing in still, with nothing to paste or press");
  assert.equal(sheet.alt().label, "Stop waiting");
  // Not heard on the feed: it goes on waiting, as it did.
  sheet.hears("listening");
  sheet.polled(undefined);
  assert.equal(sheet.act().label, "Open the page again");
  sheet.close();
});

test("stopped or closed, the port and the hub's flow are let go at once; begun again, the same port is free", async () => {
  const device = captureBridge({ holdCancel: true });
  const sheet = await remoteSheet({ start: comesBack(), end: never, capture: device });
  sheet.act().on();
  await opened(sheet);
  sheet.alt().on();
  assert.equal(sheet.hearing(), 0);
  assert.ok(sheet.hubCalls.some(([n]) => n === "wait-cancel"));
  sheet.act().on();
  await opened(sheet, 2);
  assert.deepEqual(startsOf(sheet).map((a) => a.redirectPort), [51180, 51180], "its own old catcher never reads as the port being taken");
  sheet.close();
  await waitFor(() => device.open().length === 0, { label: "the port let go" });
  assert.equal(device.listeners(), 0);
  assert.equal(sheet.hearing(), 0);
});

test("the port a sheet asks for: the one pinned, else the pasted-back one; none where the hub takes the return or lets no caller name it", async () => {
  const { listenAt } = await loadTsx("settings/integrations/SetupKinds", { "./api": { REMOTE_MCP_CALLBACK_PATH: "/oauth/remote-mcp/callback", REMOTE_MCP_PASTE_REDIRECT: "http://127.0.0.1:51180/" }, "./catalog": C });
  const any = { host: "127.0.0.1", port: 51180, any: true };
  const free = { flow: "remote_mcp_oauth" };
  assert.deepEqual(listenAt(PINNED("http://localhost:51134/callback"), false, { hub: "https://hub.example.com" }), { host: "localhost", port: 51134 });
  assert.equal(listenAt(PINNED("http://localhost/callback"), false, {}), null, "port 80");
  assert.equal(listenAt(PINNED("https://acme.example.com/cb"), false, {}), null);
  assert.deepEqual(listenAt(free, false, {}), any);
  assert.equal(listenAt(free, false, { hub: "http://127.0.0.1:7420" }), null, "the hub's own callback");
  assert.deepEqual(listenAt({ flow: "oauth_pkce", oauth_redirect: "loopback" }, true, { hub: "http://127.0.0.1:7420", bounce: "https://app.pill.link" }), any);
  assert.equal(listenAt({ flow: "oauth_pkce" }, true, { hub: "http://127.0.0.1:7420" }), null);
  // A client the member made: its manifest's own port, where neither the hub nor the app's page takes the return.
  const own = { flow: "remote_mcp_oauth", remote_mcp_oauth: { client_id: "{client_id}", fallback_redirect_uri: "http://localhost:51122/" } };
  assert.deepEqual(listenAt(own, false, {}), { host: "localhost", port: 51122 });
  assert.deepEqual(listenAt(own, false, { hub: "https://hub.tail" }), { host: "localhost", port: 51122 }, "a name no vendor takes");
  for (const by of [{ bounce: "https://app.pill.link" }, { hub: "https://hub.tail", bounce: "https://app.pill.link" }, { hub: "https://hub.example.com" }]) assert.equal(listenAt(own, false, by), null, JSON.stringify(by));
  assert.deepEqual(listenAt({ flow: "oauth_pkce", oauth_fallback: "http://localhost:3000/callback" }, true, {}), { host: "localhost", port: 3000 });
  assert.deepEqual(listenAt({ flow: "oauth_pkce" }, true, { hub: "https://hub.tail" }), any);
  // A hub from before sends its manifest's own, wherever the screen is.
  assert.deepEqual(listenAt(own, false, { hub: "https://hub.example.com", older: true }), { host: "localhost", port: 51122 });
  // A port no address may have is no address of the hub's.
  for (const port of ["0", "65536", "99999"]) for (const hub of [`https://hub.example.com:${port}`, `http://127.0.0.1:${port}`]) assert.equal(C.connectedRoute({ hub }, undefined, "/cb").mode, "paste", hub);
  assert.equal(C.connectedRoute({ hub: "https://hub.example.com:65535" }, undefined, "/cb").uri, "https://hub.example.com:65535/cb");
});

test("a start names the port listened on, and a pending poll says how the catchers stand", async () => {
  const sent = hub({ polls: [stood("pending"), stood("pending", { capture: "listening" }), stood("done")] });
  await api.remoteMcpOauthStart({ integration: "notion", redirectPort: 51180 });
  await api.remoteMcpOauthStart({ integration: "notion" });
  assert.deepEqual(named(sent, "start").map((s) => s.args), [{ integration_id: "notion", redirect_port: 51180 }, { integration_id: "notion" }]);
  const heard = [];
  await api.waitRemoteMcpOauth("rmf_1", 1, undefined, (c) => heard.push(c)).done;
  assert.deepEqual(heard, [undefined, "listening"]);
});

test("where to copy the link from is said only in the paste, and only while nothing listens; a link where returns are caught", () => {
  for (const it of ["link", "address"]) assert.equal(KINDS.split(`After you approve, the page may not load. Copy its ${it} from the address bar.`).length, 2, "said in one place");
  assert.match(KINDS, /label=\{auto\(\) \? "Link you landed on" : "Address you were sent to"\}/);
  assert.match(KINDS, /const waits = \(\) => view\(\)\.phase === "starting" \|\| view\(\)\.phase === "listening";/);
  assert.match(KINDS, /hint=\{waits\(\) \? undefined : started\(\)/);
  // A step names the sheet's button as it reads now and carries nothing back by hand, wherever the steps are drawn.
  assert.equal(captures.caughtWords("Click Continue to Slack and approve the app.", "Slack"), "Click Connect Slack and approve the app.");
  assert.equal(captures.caughtWords("Choose Continue to your app to finish.", "Runway"), "Choose Continue to your app to finish.");
  assert.match(KINDS, /const own = stepsOf\(x\.entry, x\.way\);\s*const steps = captureOffered\(\) === true \? caughtSteps\(own, x\.entry\.name\) : own;/);
  // A way's own steps go through the same words: Calendar & Contacts' Google carries nothing back, so they stand as written.
  const calendar = CATALOG.find((e) => e.id === "vdirsyncer");
  const google = calendar.setup.providers.find((w) => w.id === "google").setup_steps;
  assert.ok(google.length > 1);
  assert.deepEqual(captures.caughtSteps(google, calendar.name), google);
  const GUIDE = source("settings/integrations/SetupGuide.tsx");
  assert.match(GUIDE, /const caught = \(\) => captureOffered\(\) === true && !!props\.entry\.name;/);
  assert.match(GUIDE, /caught\(\) \? caughtSteps\(props\.entry\.setupStepItems, props\.entry\.name!\) : props\.entry\.setupStepItems/);
  assert.match(GUIDE, /caught\(\) \? caughtWords\(props\.entry\.setupNote \?\? "", props\.entry\.name!\) : props\.entry\.setupNote/);
});

test("the wait names who is waited on, once the page is open, and is read out in one place", () => {
  const body = KINDS.slice(KINDS.indexOf("export function RemoteKind"), KINDS.indexOf("\nfunction ", KINDS.indexOf("export function RemoteKind") + 10));
  assert.match(body, /`Connecting to \$\{who\}` : opened\(\) \? "Waiting for sign-in" : `Waiting for \$\{who\}`/);
  assert.match(body, /if \(up\) wasOpened\(up\);\s*else tryPage\(s\.authorize_url, \(\) => x\.live\(gen\)\);\s*if \(auto\(\)\) clock\.again\(\);/);
  assert.match(body, /<Show when=\{!unopened\(\) \|\| view\(\)\.phase === "finishing"\} fallback=\{<p class="um-int-say um-int-now">\{asksToOpen\(\)\}<\/p>\}>\s*<Wait quiet>/, "held back, it is asked for in the same place");
  assert.match(body, /<div class="oac-says" role="status">/);
  assert.equal(body.match(/role="status"/g).length, 1);
  assert.match(body, /<Wait quiet>/);
  assert.match(body, /<NotWorking shown=\{late\(\) && !asks\(\)\}/, "beside what is read out, never in it");
  // The site it is approved on, at the line's end as under a pasted code: once the page is open, never read out with the
  // wait, and gone as "Not working?" takes its place.
  assert.match(body, /const approvedAt = \(\) => \(opened\(\) \? siteOf\(started\(\)\?\.authorize_url\) : ""\);/);
  assert.match(body, /<div class="um-int-paste-now">\s*<Wait>[\s\S]{0,200}?<\/Wait>\s*<Show when=\{approvedAt\(\)\}>\{\(at\) => <span class="um-int-paste-at">/);
  assert.match(body, /<div class="oac-end">\s*<Show when=\{waits\(\) && !late\(\) && approvedAt\(\)\}>\{\(at\) => <span class="um-int-paste-at">\{at\(\)\}<\/span>\}<\/Show>\s*<NotWorking /);
  assert.match(source("design/integrations.css"), /\.um-int-paste-at \{[^}]*margin-inline-start: auto;[^}]*text-align: end;/, "one too long for the line keeps to its end");
  const capture = source("design/oauth-capture.css");
  assert.match(capture, /\.oac-end \{[^}]*display: grid;[^}]*margin-inline-start: auto;/);
  assert.match(capture, /\.oac-end > \* \{\s*grid-area: 1 \/ 1;/, "one place for the two");
  // A program put on the machine first is said to be setting up, whether or not its return is caught.
  assert.match(body, /<Show when=\{!auto\(\)\}>\s*<SettingUp x=\{x\}>\s*<Show when=\{!started\(\) \|\| testing\(\) \|\| opened\(\)\}/);
  assert.match(body, /<Show when=\{auto\(\) && !helping\(\)\}>\s*<SettingUp x=\{x\}>\s*<div class="oac" data-k="paste">/);
  assert.match(SHEET, /kind=\{pri && !a\.quiet \? "pri" : ""\}/);
  // Its own words stand right over it.
  assert.match(KINDS, /never only "could not start"[\s\S]{0,1200}?\*\/\nexport function RemoteKind\(/);
});

/** A sheet on a hub that catches returns, waiting on one, and turned to its help. */
async function helped({ device = captureBridge(), start = comesBack(), ...more } = {}) {
  const sheet = await remoteSheet({ start, end: never, capture: device, ...more });
  sheet.act().on();
  // A phone's app opens the page itself, as it starts to listen.
  await (more.phone ? waitFor(() => device.open().some((c) => c.authorize_url), { label: "the page opened by the device" }) : opened(sheet));
  await tick();
  assert.equal(sheet.over(), null);
  sheet.help();
  return { device, sheet };
}

test("Not working?: the same sheet turned to pasting the link, and back with the sign-in alive; the page left, it ends", async () => {
  const { device, sheet } = await helped();
  assert.equal(sheet.over().title, "Paste the link instead");
  assert.deepEqual([sheet.alt().label, sheet.act().label], ["Keep waiting", "Finish"]);
  assert.equal(device.open().length, 1, "listening goes on under it");
  sheet.helpBody().onInput("http://127.0.0.1:51180/?co");
  // \u00d7, Escape and the backdrop all go this way (SetupSheet's onClose).
  sheet.over().back();
  assert.equal(sheet.over(), null);
  assert.deepEqual([sheet.alt().label, sheet.act().label], ["Stop waiting", "Open the page again"], "the field emptied: it is not asked for in the sheet instead");
  assert.equal(device.open().length, 1);
  assert.ok(!sheet.hubCalls.some(([n]) => n === "wait-cancel"), "nothing called off");
  sheet.help();
  sheet.close();
  await waitFor(() => device.open().length === 0, { label: "the port let go" });
  assert.ok(sheet.hubCalls.some(([n]) => n === "wait-cancel"));
  // The frame's part: its title, its closing one step back, the address moving under it closing it whole, no pull.
  assert.match(SHEET, /<div class="um-int-setup"[^>\n]* data-over=\{over\(\) \? "" : undefined\}>/);
  assert.match(source("design/oauth-capture.css"), /\.um-int-setup\[data-over\] \.um-int-setup-guide \{\s*display: none;/, "how it is set up is out of sight meanwhile");
  assert.match(SHEET, /<span>\{over\(\)\?\.title \?\? title\(\)\}<\/span>/);
  assert.match(SHEET, /onClose=\{\(\) => \(over\(\)\?\.back \?\? close\)\(\)\}\s*onAway=\{close\}\s*canDrag=\{\(\) => !over\(\)\}/);
});

test("the link pasted there: what is plainly wrong said at once, the rest the hub's to say, and Enter as Finish", async () => {
  let says = "that address is from another sign-in: paste the one this sign-in sent you to";
  const { sheet } = await helped({ finish: async () => says });
  const body = sheet.helpBody();
  sheet.act().on();
  assert.equal(sheet.said.at(-1), "Paste the link first.");
  body.onInput("https://auth.example.com/authorize?state=st-9");
  body.onFinish();
  assert.equal(sheet.said.at(-1), "That's a different link. It should start with 127.0.0.1:51180.");
  body.onInput("http://127.0.0.1:51180/");
  body.onFinish();
  assert.equal(sheet.said.at(-1), "That link is incomplete. Copy the whole link from the address bar.");
  assert.deepEqual(finishes(sheet), [], "none sent");
  body.onInput(BACK);
  const enter = pressedAt(1);
  body.onFinish(enter);
  assert.equal(sheet.presses.at(-1), enter, "Enter told to the frame, for when it was made");
  assert.equal(sheet.act().busy, true);
  body.onFinish();
  await tick();
  assert.deepEqual(finishes(sheet), [BACK], "sent once");
  assert.equal(sheet.said.at(-1), "That link is from a different sign-in. Open the page again, then paste the new link.");
  assert.equal(sheet.over().title, "Paste the link instead");
  says = "";
  sheet.act().on();
  await tick();
  assert.equal(finishes(sheet).length, 2);
});

test("help over a page never opened offers to open it, not to open it again; opened, or its link typed, it is again", async () => {
  const says = (sheet) => sheet.drawn().help.openLabel;
  const pressed = await helped({ active: false });
  assert.deepEqual([pressed.sheet.over().title, says(pressed.sheet)], ["Paste the link instead", "Open Zoho Cliq"]);
  pressed.sheet.drawn().help.onOpen();
  assert.deepEqual([pressed.sheet.tried.length, says(pressed.sheet), pressed.sheet.act().label], [2, "Open the page again", "Finish"]);
  pressed.sheet.close();
  const typed = await helped({ active: false });
  typed.sheet.helpBody().onInput("  ");
  assert.equal(says(typed.sheet), "Open Zoho Cliq", "nothing typed yet");
  typed.sheet.helpBody().onInput(BACK);
  assert.equal(says(typed.sheet), "Open the page again");
  typed.sheet.helpBody().onInput("");
  assert.equal(says(typed.sheet), "Open the page again", "cleared again, it stays open");
  typed.sheet.close();
  // Nothing to paste: its title and its one primary say the same.
  const { sheet } = await helped({ active: false, start: () => pasteStart({ callback_mode: "bounce", redirect_uri: "https://app.pill.link/oauth/callback", authorize_url: "https://auth.example.com/authorize?state=st-9" }) });
  const act = sheet.act();
  assert.deepEqual([sheet.over().title, act.label, act.icon], ["Open Zoho Cliq", "Open Zoho Cliq", "i-open"]);
  act.on();
  assert.deepEqual([sheet.tried.length, sheet.over()], [2, null], "opened: back to waiting");
  sheet.help();
  assert.deepEqual([sheet.over().title, sheet.act().label], ["Open the page again", "Open the page again"]);
  sheet.close();
});

test("help goes by itself once the return is caught or its time is up, and stays where the link still works", async () => {
  const caught = await helped();
  caught.device.caught("code=c&state=st-9");
  await waitFor(() => finishes(caught.sheet).length === 1, { label: "handed to the hub" });
  assert.deepEqual([caught.sheet.over(), caught.sheet.act()], [null, null]);
  const late = await helped();
  late.device.end("timeout");
  assert.deepEqual([late.sheet.over(), late.sheet.act().label], [null, "Try again"]);
  const lost = await helped();
  lost.device.end("error");
  assert.equal(lost.sheet.over().title, "Paste the link instead", "its listener lost");
  lost.sheet.over().back();
  assert.equal(lost.sheet.act().label, "Finish", "then asked for in the sheet itself");
  const closed = await helped({ device: captureBridge({ opens: true, one: true }), phone: true });
  closed.device.end("cancelled");
  assert.equal(closed.sheet.over().title, "Paste the link instead", "its page closed");
});

test("a phone's app opens the page of a sign-in that comes back by its link, takes its return, and opens it again when it was closed", async () => {
  const PAGE = "https://app.pill.link/oauth/callback";
  const OWN = { flow: "remote_mcp_oauth", remote_mcp_oauth: { client_id: "{client_id}", fallback_redirect_uri: "http://localhost:51122/" }, fields: [{ name: "client_id" }] };
  const phoneWith = () => {
    const device = captureBridge({ opens: true, one: true });
    const links = [];
    device.bridge.oauthLink = { ready: async () => true, open: (url) => new Promise((end) => links.push({ url, end })) };
    return { device, links };
  };
  const start = (args) => (args.own?.bounce ? pasteStart({ callback_mode: "bounce", redirect_uri: PAGE, authorize_url: "https://auth.example.com/authorize?state=st-9" }) : comesBack("http://localhost:51122/")());
  const begin = async (o = {}) => {
    const { device, links } = phoneWith();
    const sheet = await remoteSheet({ way: OWN, start, end: never, phone: true, capture: device, ...o });
    await new Promise((r) => setTimeout(r, 5));
    sheet.act().on();
    await waitFor(() => links.length === 1, { label: "its page opened by the app" });
    return { sheet, device, links };
  };
  const one = await begin();
  assert.deepEqual(startsOf(one.sheet).map((a) => [a.own, a.redirectPort]), [[{ bounce: "https://app.pill.link" }, undefined]], "no port asked for");
  assert.equal(links0(one), "https://auth.example.com/authorize?state=st-9");
  assert.deepEqual([one.sheet.tried, one.device.starts], [[], []], "no other browser, and nothing listens");
  one.links[0].end({ status: "caught", query: "code=a%2Fb&state=st-9&iss=https%3A%2F%2Fauth.example.com" });
  await waitFor(() => finishes(one.sheet).length === 1, { label: "its return handed over" });
  assert.deepEqual(finishes(one.sheet), [`${PAGE}?code=a%2Fb&state=st-9&iss=https%3A%2F%2Fauth.example.com`], "as the browser sent it, `iss` with it");

  // Closed with no return: said so, and opened again by the app, the sign-in still waited on.
  const two = await begin();
  two.links[0].end({ status: "cancelled" });
  await waitFor(() => two.sheet.act()?.label === "Open the page again" && !two.sheet.act().quiet, { label: "its page is the next step" });
  two.sheet.act().on();
  await waitFor(() => two.links.length === 2, { label: "opened again" });
  assert.equal(startsOf(two.sheet).length, 1, "the same sign-in");
  two.links[1].end({ status: "caught", query: "code=c&state=st-9" });
  await waitFor(() => finishes(two.sheet).length === 1, { label: "its return handed over" });

  // It could not be opened so: over, and the next try comes back to this device's own loopback.
  const three = await begin();
  three.links[0].end({ status: "error" });
  await waitFor(() => three.sheet.stage() === "failed", { label: "said" });
  assert.ok(three.sheet.hubCalls.some(([n]) => n === "wait-cancel"), "the sign-in called off");
  assert.match(KINDS, /`\$\{who\}'s page could not be opened here\. Add the redirect URI below to your app, then try again\.`/, "the address the member registered is not the one it comes back to now");
  three.sheet.act().on();
  await waitFor(() => startsOf(three.sheet).length === 2, { label: "tried again" });
  assert.deepEqual([startsOf(three.sheet)[1].own.bounce, startsOf(three.sheet)[1].redirectPort], [undefined, 51122]);
  assert.equal(three.links.length, 1);
});
const links0 = ({ links }) => links[0].url;

test("a return to the hub itself is waited on the same way; one to the app's own page has nothing to paste", async () => {
  const at = (mode, redirect_uri) => () => pasteStart({ callback_mode: mode, redirect_uri, authorize_url: "https://auth.example.com/authorize?state=st-9" });
  const hub = await helped({ start: at("hub", "https://hub.tail/oauth/remote-mcp/callback") });
  assert.equal(hub.sheet.over().title, "Paste the link instead");
  hub.sheet.helpBody().onInput("http://127.0.0.1:51180/?code=c");
  hub.sheet.act().on();
  assert.equal(hub.sheet.said.at(-1), "That's a different link. It should start with hub.tail.");
  const { sheet } = await helped({ start: at("bounce", "https://app.pill.link/oauth/callback") });
  assert.equal(sheet.over().title, "Open the page again");
  assert.deepEqual([sheet.alt().label, sheet.act().label], ["Keep waiting", "Open the page again"], "never Finish: no field");
  sheet.act().on();
  await opened(sheet, 2);
  assert.equal(sheet.over(), null, "opened again: back to waiting");
  assert.deepEqual([sheet.alt().label, sheet.act().label, sheet.act().quiet], ["Stop waiting", "Open the page again", true]);
  // Its body says so with no field in it.
  assert.match(source("settings/CaptureStatus.tsx"), /when=\{!props\.bounce\} fallback=\{<p class="oac-only">Approve in the browser you started in\. Pill can't hear back from another one\.<\/p>\}/);
});

// ------------------------------------------------------------------ a profile made before its hosted sign-in

/** What an API key's manifest asked for, kept by a profile from before its integration moved to a hosted sign-in. */
const STALE = { site: "acme.example.com", email: "sam@example.com", board: "OPS" };

test("a hosted server is sent only what the chosen way asks for, its ports too; a program keeps every value", () => {
  const way = { flow: "remote_mcp_oauth", fields: [{ name: "region", type: "select" }, { name: "host", type: "host", port: { name: "port", default: 443 } }], secrets: [{ name: "client_secret" }] };
  const other = { id: "key", flow: "api_key_guided", fields: [{ name: "site" }] };
  const hosted = { tier: "remote", setup: { providers: [way, other] } };
  const kept = { ...STALE, region: "eu", host: "mcp.example.com", port: "8443", client_secret: "never-a-field" };
  assert.deepEqual(C.keptValues(hosted, kept, way), { region: "eu", host: "mcp.example.com", port: "8443" });
  assert.deepEqual(C.keptValues(hosted, kept, other), { site: STALE.site });
  assert.deepEqual(C.keptValues(hosted, kept), { site: STALE.site, region: "eu", host: "mcp.example.com", port: "8443" }, "none chosen: any way's");
  assert.deepEqual(C.keptValues(hosted, kept, { flow: "remote_mcp_oauth" }), {}, "a way that asks for nothing");
  assert.deepEqual(C.keptValues({ ...hosted, tier: "open_source_cli" }, kept, way), kept);
});

test("a plugin of a hosted server is held to what it asks for too, and a choice no longer offered is let go", () => {
  const site = { name: "site", type: "select", options: [{ value: "us", label: "US" }, { value: "eu", label: "EU" }] };
  const setup = { flow: "remote_mcp_oauth", fields: [site, { name: "workspace" }] };
  const plugin = { tier: "plugin", setup, raw: { runtime: { mode: "remote_mcp" } } };
  assert.deepEqual(C.keptValues(plugin, { ...STALE, site: "eu", workspace: "acme" }), { site: "eu", workspace: "acme" });
  assert.deepEqual(C.keptValues(plugin, { site: "gov", workspace: "acme" }), { workspace: "acme" });
  assert.deepEqual(C.keptValues(plugin, { site: "" }), { site: "" }, "none chosen is no choice gone");
  assert.deepEqual(C.keptValues({ ...plugin, raw: { runtime: { mode: "cli" } } }, { site: "gov", org: "northfield" }), { site: "gov", org: "northfield" }, "a program keeps every value");
  // One way in still offers it: kept until that way is the one not chosen.
  const [old, now] = [{ id: "old", fields: [{ ...site, options: [{ value: "gov", label: "Gov" }] }] }, { id: "now", fields: [site] }];
  const two = { ...plugin, setup: { providers: [old, now] } };
  assert.deepEqual([C.keptValues(two, { site: "gov" }), C.keptValues(two, { site: "gov" }, old), C.keptValues(two, { site: "gov" }, now)], [{ site: "gov" }, { site: "gov" }, {}]);
});

/**
 * The real sheet (`SetupHost` down to its `Frame`) over one profile signed in again: `x`, what it hands the kind, and
 * `updates`, each `profile_update` it sends. Only its own components are drawn; `close` ends its timers.
 */
async function againSheet(setup, fields, provider) {
  const [writes] = await loadMany(["settings/integrations/profileWrites"]);
  const updates = [];
  const ends = [];
  let x;
  const row = { id: "ipr_again", slug: "work", name: "Work", integration_id: "dev.pill.example", auth_state: "expired", fields, ...(provider ? { provider } : {}) };
  const entry = { id: "dev.pill.example", name: "Example", tier: "remote", runs: {}, setup, levels: ["read_only", "standard"] };
  const request = { integration: entry.id, again: row.id };
  const signal = (v) => {
    let s = v;
    return [() => s, (n) => (s = typeof n === "function" ? n(s) : n)];
  };
  const For = () => null;
  const KindBody = () => null;
  const own = new Set(["SetupSheet", "Frame"]);
  const h = (type, props, ...children) => {
    if (type === For) return Array.isArray(props.each) ? props.each.map((one) => children[0](one)) : null;
    if (type === KindBody) return void (x = props.x);
    return typeof type === "function" && own.has(type.name) ? type({ ...props, children }) : null;
  };
  const S = await loadTsx("settings/integrations/SetupSheet", {
    "solid-js": { For, createSignal: signal, createMemo: (f) => f, createEffect: () => {}, onSettled: (f) => void f(), onCleanup: (f) => void ends.push(f), untrack: (f) => f() },
    "./launch": { setupRequest: () => request, closeSetup: () => {} },
    "./api": {
      useCatalog: () => Object.assign(() => [entry], { loaded: () => true, failed: () => false, reload: () => {} }),
      useMachines: () => Object.assign(() => [], { loaded: () => true }),
      integrationRows: () => ({ connections: () => [{ id: "con_1", integration_id: entry.id }], profiles: () => [row], profilesLoaded: () => true }),
      connectionOf: (all) => all[0],
      profilesOf: (all) => all,
      profileUpdate: async (args) => (updates.push(args), { ok: true, output: {} }),
    },
    "./catalog": { entryOf: (all) => all[0], namedEntry: (all) => all[0], startLevel: (_, asked) => asked, keptValues: C.keptValues, profilesNow: C.profilesNow, raiseNeeded: C.raiseNeeded, unifiedParentOf: C.unifiedParentOf, unifiedChildrenOf: C.unifiedChildrenOf },
    "./SetupFields": { waysMode: () => "seg", quietWay: () => undefined },
    "./stripeLink": { isLinkScoped: () => false },
    "./localImport": { againWays: (ways) => ways, waysByMachine: () => false },
    "./LocalAdoptPanel": { useLocalAdopt: () => ({ found: () => null, running: () => false, press: () => {}, Panel: () => null }) },
    "./types": { AUTH_KINDS: ["remote_mcp_oauth", "api_key_guided"] },
    "./profileWrites": writes,
    "./SetupKinds": { KindBody },
    "../../thread/parked": { useParked: () => () => false, whileShown: (_, start) => void start() },
  }, h);
  S.SetupHost();
  const close = () => ends.forEach((end) => end());
  // Its timers would keep this file running for good.
  if (!x) close();
  assert.ok(x, "the kind was drawn");
  return { x, updates, close };
}

test("signed in again on a way that asks for nothing, the sheet hands on and sends none of what the profile kept", async () => {
  const sheet = await againSheet({ flow: "remote_mcp_oauth" }, { ...STALE });
  try {
    assert.equal(sheet.x.again.id, "ipr_again");
    assert.deepEqual(sheet.x.values(), {}, "nothing to say, so `remoteMcpOauthStart` leaves `fields` out");
    assert.deepEqual(await sheet.x.profile(), { id: "ipr_again" });
    assert.deepEqual(sheet.updates, [], "nothing to write: the hub clears them once it has signed in");
  } finally {
    sheet.close();
  }
});

test("signed in again on a way that still asks for some, the sheet sends those alone, as kept or as typed", async () => {
  const setup = { flow: "remote_mcp_oauth", fields: [{ name: "region", type: "select" }, { name: "host", type: "host", port: { name: "port" } }] };
  const sheet = await againSheet(setup, { ...STALE, region: "eu", host: "mcp.example.com", port: "8443" });
  try {
    const kept = { region: "eu", host: "mcp.example.com", port: "8443" };
    assert.deepEqual(sheet.x.values(), kept);
    await sheet.x.profile();
    sheet.x.setValue("region", "us");
    assert.deepEqual(sheet.x.values(), { ...kept, region: "us" });
    await sheet.x.profile();
    assert.deepEqual(sheet.updates, [{ profile: "ipr_again", fields: kept }, { profile: "ipr_again", fields: { ...kept, region: "us" } }]);
  } finally {
    sheet.close();
  }
});

test("another way chosen, the sheet sends only what that way declares, and what was typed for the first is there on the way back", async () => {
  const providers = [
    { id: "key", flow: "api_key_guided", fields: [{ name: "site" }] },
    { id: "hosted", flow: "remote_mcp_oauth", fields: [{ name: "region" }] },
  ];
  const sheet = await againSheet({ flow: "api_key_guided", providers }, { ...STALE }, "key");
  try {
    assert.deepEqual(sheet.x.values(), { site: STALE.site });
    globalThis.requestAnimationFrame ??= () => 0;
    sheet.x.pick("hosted");
    assert.deepEqual(sheet.x.values(), {});
    sheet.x.setValue("region", "eu");
    assert.deepEqual(sheet.x.values(), { region: "eu" });
    sheet.x.pick("key");
    assert.deepEqual(sheet.x.values(), { site: STALE.site });
  } finally {
    sheet.close();
  }
});

// ------------------------------------------------------------------ a kept level no longer offered (#64359)

test("raiseNeeded: the lowest level offered, and only where the kept one is under them all; nothing else is asked about", () => {
  const at = (levels, kept) => C.raiseNeeded({ levels }, kept);
  assert.equal(at(["standard"], "read_only"), "standard", "Rippling and Zoho's hosted servers");
  assert.equal(at(["standard", "admin"], "read_only"), "standard", "the least of those offered, never the highest");
  assert.equal(at(["admin"], "read_only"), "admin");
  assert.equal(at(["admin"], "standard"), "admin");
  assert.equal(at(["admin"], undefined), "admin", "a profile that names no level is at the hub's default, standard");
  assert.equal(at(["standard"], undefined), undefined);
  assert.equal(at(["read_only", "standard"], "read_only"), undefined, "still offered");
  assert.equal(at(["read_only", "standard"], "admin"), undefined, "held down, never raised");
  assert.equal(at(["read_only", "admin"], "standard"), undefined, "one under it is offered: held down to that");
  assert.equal(at(["standard"], "standard"), undefined);
  for (const kept of [undefined, "read_only", "standard", "admin"]) assert.equal(at([], kept), undefined, "no levels offered");
  // The shipped catalog: asked wherever Read-only is not offered, and nowhere else.
  const under = CATALOG.filter((e) => C.raiseNeeded(e, "read_only"));
  assert.deepEqual(under.map((e) => e.id), CATALOG.filter((e) => e.levels.length && !e.levels.includes("read_only")).map((e) => e.id));
  for (const id of ["rippling", "zoho-crm"]) assert.ok(under.some((e) => e.id === id), id);
  // The clamp every other caller uses is as it was.
  assert.deepEqual([C.clampLevel({ levels: ["standard"] }, "read_only"), C.startLevel({ levels: ["standard"] }, "read_only"), C.defaultLevel({ levels: ["standard"] })], ["standard", "standard", "standard"]);
});

const MACHINE = { id: "nod_a", name: "Studio", os: "macOS", connected: true, hub: true, sandboxes: true, screen: true };
/** Every command the sheet can send, each recorded as it goes. */
const COMMANDS = ["install", "connect", "disconnect", "updateConnection", "profileAdd", "profileUpdate", "removeProfile", "profileSecretSet", "profileSecretClear", "profileSecretImport", "profileTest", "ownerStep", "ownerStepComplete", "runOwnerStepStream", "setAccess"];

/**
 * The real sheet over one hosted profile kept at `tier`, on an integration that offers `levels`. `kinds`, how many
 * times its sign-in was drawn as it opened; `sent`, every command it sent; `frame`, its own parts, read again after a
 * press (signals here are plain values); `foot()`, the buttons it ends in; `body()`, the raise's words.
 */
async function raiseSheet({ levels = ["standard"], tier, level, isNew = false, provider, machines = [MACHINE], account, permissions, okAt, flow = "remote_mcp_oauth", answer = () => ({ ok: true, output: {} }) } = {}) {
  const sent = [];
  const toasts = [];
  const cleanups = [];
  const said = { cancelled: 0, closed: 0, done: 0 };
  const row = { id: "ipr_again", slug: "work", name: "Work", integration_id: "example", auth_state: "expired", ...(tier ? { capability_tier: tier } : {}), ...(provider ? { provider } : {}), ...(account ? { account_label: account } : {}), ...(okAt ? { health_last_ok_at: okAt } : {}) };
  const entry = { id: "example", name: "Example", tier: flow === "remote_mcp_oauth" ? "remote" : "open_source_cli", auth: flow, runs: {}, setup: { flow, ...(permissions ? { permissions } : {}) }, levels };
  const request = { integration: entry.id, ...(isNew ? {} : { again: row.id }), ...(level ? { level } : {}), onCancel: () => said.cancelled++, onDone: () => said.done++ };
  const signal = (v) => {
    let s = v;
    return [() => s, (n) => (s = typeof n === "function" ? n(s) : n)];
  };
  const For = (p, one) => (Array.isArray(p.each) ? p.each.map((x) => one(x)) : null);
  const Show = (p, ...kids) => (p.when ? kids.map((k) => (typeof k === "function" ? k(() => p.when) : k)) : (p.fallback ?? null));
  let kinds = 0;
  let frame;
  let adopts;
  const h = (type, props, ...kids) => {
    const p = props ?? {};
    if (type === For || type === Show) return type(p, ...kids);
    if (type === "kind") return void kinds++;
    if (typeof type === "function" && (type.name === "SetupSheet" || type.name === "Frame")) return type(p);
    return { type, props: p, kids };
  };
  /** What a tree says, a part of the sheet's own drawn as it is read. */
  const words = (n) => {
    if (n === null || n === undefined || typeof n === "boolean") return "";
    if (typeof n !== "object") return String(n);
    if (Array.isArray(n)) return n.map(words).filter(Boolean).join(" ");
    if (n.type === "within") return words(n.props.words);
    if (n.type === "scopes") return n.props.lines.map((l) => `+${l}`).join(" ");
    if (typeof n.type === "function" && OWN_PARTS.has(n.type.name)) return words(n.type(n.props));
    return words(n.kids);
  };
  const OWN_PARTS = new Set(["Can", "Rise"]);
  const buttons = (n) => (!n || typeof n !== "object" ? [] : Array.isArray(n) ? n.flatMap(buttons) : [...(n.type === "btn" ? [{ label: words(n.kids).replace(/\s+/g, " "), pri: n.props.kind === "pri", press: n.props.onClick }] : []), ...buttons(n.kids)]);
  const [writes, setupEnd, rowsMade, creates] = await loadMany(["settings/integrations/profileWrites", "settings/integrations/setupEnd", "settings/integrations/madeRows", "settings/integrations/inFlight"]);
  const S = await loadTsx("settings/integrations/SetupSheet", {
    "solid-js": { For, Show, createSignal: signal, createMemo: (f) => f, createEffect: () => {}, onSettled: (f) => void f(), onCleanup: (f) => void cleanups.push(f), untrack: (f) => f() },
    "../../kit": { Btn: "btn", Note: "note", Sheet: "sheet", phone: () => false, toast: (t) => toasts.push(t) },
    "./launch": { setupRequest: () => request, closeSetup: () => said.closed++ },
    "./parts": { Scopes: "scopes", permissionsFor: (way, l) => way?.permissions?.[l] ?? [] },
    "./SetupGuide": { SetupGuide: "guide", guideOnSheet: (_, way, at) => (at.before ? "" : "whole") },
    "./api": {
      useCatalog: () => Object.assign(() => [entry], { loaded: () => true, failed: () => false, reload: () => {} }),
      useMachines: () => Object.assign(() => machines, { loaded: () => true }),
      integrationRows: () => ({ connections: () => [{ id: "con_1", integration_id: entry.id, default_node_id: MACHINE.id }], profiles: () => [row], policies: () => [], profilesLoaded: () => true }),
      connectionOf: (all) => all[0],
      profilesOf: (all) => all,
      hereMachine: () => "",
      telegramLack: () => "",
      ...Object.fromEntries(COMMANDS.map((name) => [name, async (...args) => (sent.push([name, ...args]), answer(name, ...args))])),
    },
    "./catalog": { ...C, entryOf: (all) => all[0] },
    "../Within": { Within: "within", asPart: (v) => v },
    "./SetupFields": { waysMode: () => "", quietWay: () => undefined },
    "./stripeLink": { isLinkScoped: () => false },
    "./localImport": { againWays: (ways) => ways, waysByMachine: () => false },
    "./LocalAdoptPanel": { useLocalAdopt: (o) => ((adopts = o), { found: () => null, running: () => false, press: () => {}, Panel: () => null }) },
    "./types": { AUTH_KINDS: ["remote_mcp_oauth", "oauth_pkce", "none"] },
    "./failureCopy": { failureCopy: (reason, fallback) => ({ summary: reason || fallback }) },
    "./profileWrites": writes,
    "./setupEnd": setupEnd,
    "./madeRows": rowsMade,
    "./inFlight": creates,
    "../../asks/focusQueue": await load("asks/focusQueue"),
    "./SetupKinds": { KindBody: "kind" },
    "../../thread/parked": { useParked: () => () => false, whileShown: (_, start) => void start() },
  }, h, (text) => {
    const at = "\n  return (\n    <SheetShell\n      open={props.open()}\n";
    assert.equal(text.split(at).length, 2, "the Frame's return is where the rig reads the sheet");
    return text.replace(at, `\n  globalThis.__rmoFrame = { level, guide, needsRaise, idle, wayKey, makeSetup, foot, Raise, Can, stage, why, to, close, said, gone, title };\n${at.slice(1)}`);
  });
  const was = { document: globalThis.document, raf: globalThis.requestAnimationFrame };
  globalThis.document = { querySelector: () => null, body: {}, activeElement: null };
  globalThis.requestAnimationFrame = (fn) => (fn(), 0);
  S.SetupHost();
  frame = globalThis.__rmoFrame;
  delete globalThis.__rmoFrame;
  return {
    frame, row, sent, toasts, said,
    kinds: () => kinds,
    /** Whether a sign-in already on the machine may be offered and pressed now (`useLocalAdopt`). */
    adoptable: () => adopts.idle(),
    foot: () => buttons(frame.foot()),
    labels: () => buttons(frame.foot()).map((b) => (b.pri ? `*${b.label}` : b.label)),
    body: () => words(frame.Raise()).replace(/\s+/g, " "),
    can: () => words(frame.Can()),
    press: (label, e) => buttons(frame.foot()).find((b) => b.label === label).press(e),
    end: () => {
      cleanups.forEach((f) => f());
      globalThis.document = was.document;
      globalThis.requestAnimationFrame = was.raf;
    },
  };
}
/** Runs `fn` over a sheet, its timers and the page's globals put back whatever it throws. */
async function onRaise(o, fn) {
  const s = await raiseSheet(o);
  try {
    await fn(s);
  } finally {
    s.end();
  }
}
const rest = () => new Promise((r) => setTimeout(r, 0));

test("a legacy Read-only profile signed in again where only Standard is offered: asked first, with no sign-in drawn and its level as it was", async () => {
  await onRaise({ tier: "read_only", account: "sam@northfield.example" }, async (s) => {
    assert.equal(s.frame.needsRaise(), true);
    assert.equal(s.kinds(), 0, "no kind drawn: nothing can start a sign-in, by a press or by Enter");
    assert.deepEqual(s.frame.wayKey(), []);
    assert.equal(s.frame.level(), "read_only", "never raised before the member agrees");
    assert.equal(s.frame.idle(), false, "the way in, Runs on and what is said under it wait too");
    assert.deepEqual(s.labels(), ["Cancel", "*Raise to Standard"]);
    assert.equal(
      s.body(),
      "Agents cannot use Work until you raise it. Can do Reads and makes changes Read-only to Standard",
    );
    assert.equal(s.can(), "", "the kinds' own Can do still says nothing");
    assert.deepEqual(s.sent, []);
  });
  // Said in the profile page's own words, but for whose it is: that page has its name at the top.
  assert.match(PROFILE, /offered\(\)\.length > 1 \? "Agents cannot use this profile until you choose a level\." : "Agents cannot use this profile until you raise it\."/);
  // Neither says the level it was kept at is gone: what it goes to is all there is to act on (the owner's word).
  for (const words of [PROFILE, SHEET]) assert.doesNotMatch(words, /is no longer offered/);
  // One line where the sentence that takes its place is two: mid-screen it keeps two, so agreeing moves nothing. On the
  // phone the sheet rises from its top edge, and no empty line is kept.
  assert.match(source("design/integrations.css"), /html:not\(\[data-u-at="phone"\]\) \.um-int-raise-why\[data-hosted\] \{\s*min-height: 2lh;/);
});

test("no sign-in already on the machine is offered while the raise is asked, and one is once it is agreed to", async () => {
  await onRaise({ tier: "read_only" }, async (s) => {
    assert.equal(s.adoptable(), false, "it would sign in at a level nobody agreed to");
    s.press("Raise to Standard");
    assert.equal(s.adoptable(), true);
  });
  for (const o of [{ tier: "standard" }, { isNew: true }]) await onRaise(o, async (s) => assert.equal(s.adoptable(), true, JSON.stringify(o)));
});

test("the raise lists the new level's own permissions where its way names them, never the kept one's", async () => {
  const permissions = { read_only: ["Read records"], standard: ["Read records", "Create and edit records"] };
  await onRaise({ tier: "read_only", permissions }, async (s) => {
    assert.match(s.body(), /Can do Read-only to Standard \+Read records \+Create and edit records$/);
    s.press("Raise to Standard");
    assert.equal(s.can(), "Can do Standard +Read records +Create and edit records", "the same rows, at the level agreed to");
  });
});

test("how it is set up waits for the raise too: said once it is agreed to, and only to a profile that never signed in", async () => {
  await onRaise({ tier: "read_only" }, async (s) => {
    assert.equal(s.frame.guide(), "", "the raise is the one thing asked");
    s.press("Raise to Standard");
    assert.equal(s.frame.guide(), "whole");
  });
  await onRaise({ tier: "read_only", okAt: 1 }, async (s) => {
    s.press("Raise to Standard");
    assert.equal(s.frame.guide(), "", "set up already");
  });
  await onRaise({ tier: "standard" }, async (s) => assert.equal(s.frame.guide(), "whole", "no raise: as on any sheet"));
});

test("a double press on Raise stops there: the sign-in that takes its place is started by a press of its own", async (t) => {
  let clock = 1_000_000;
  t.mock.method(performance, "now", () => clock);
  await onRaise({ tier: "read_only" }, async (s) => {
    let started = 0;
    s.press("Raise to Standard");
    s.frame.makeSetup("").use({ act: () => ({ label: "Continue to Example", on: () => started++ }) });
    assert.deepEqual(s.labels(), ["Cancel", "*Continue to Example"]);
    clock += 200;
    s.press("Continue to Example");
    assert.equal(started, 0, "the second half of a double press");
    s.press("Cancel");
    assert.equal(s.said.closed + s.said.cancelled, 0, "nor does it cancel");
    clock += 400;
    // Made 200 ms after Raise, and heard only now: the page was held up.
    s.press("Continue to Example", { isTrusted: true, timeStamp: clock - 400 });
    assert.equal(started, 0, "the second half still, heard late");
    s.press("Continue to Example");
    assert.equal(started, 1);
    s.press("Continue to Example");
    assert.equal(started, 2, "no other press is held back");
  });
});

test("Cancel on the raise closes the sheet: nothing sent, nothing changed", async () => {
  await onRaise({ tier: "read_only" }, async (s) => {
    s.press("Cancel");
    await rest();
    assert.deepEqual(s.sent, []);
    assert.equal(s.row.capability_tier, "read_only");
    assert.deepEqual(s.said, { cancelled: 1, closed: 1, done: 0 });
    assert.deepEqual(s.toasts, []);
  });
});

test("Raise to Standard: the sign-in is drawn in place at Standard, says what that lets it do, and nothing is written yet", async () => {
  await onRaise({ tier: "read_only" }, async (s) => {
    const [, raise] = s.foot();
    raise.press();
    assert.equal(s.frame.needsRaise(), false);
    assert.equal(s.frame.level(), "standard");
    assert.deepEqual(s.frame.wayKey(), ["|remote_mcp_oauth"], "the kind is drawn");
    assert.equal(s.frame.makeSetup("").level(), "standard", "the level the sign-in starts at");
    assert.equal(s.frame.idle(), true);
    assert.match(s.can(), /Can do.*Reads and makes changes.*Standard/, "the raised level stays in sight before Continue");
    assert.equal(s.frame.said(), "Can do: Standard");
    assert.ok(!s.labels().some((l) => l.includes("Raise to")));
    // A second press that was already on its way does nothing more.
    raise.press();
    assert.deepEqual(s.sent, [], "agreeing writes nothing: the sign-in has to answer first");
    // A try that fails, runs out or is closed leaves the record's level as it was, and is not asked about again.
    s.frame.to("failed", "It did not answer.");
    s.frame.to("expired");
    assert.equal(s.frame.needsRaise(), false);
    s.frame.close();
    await rest();
    assert.deepEqual(s.sent, []);
    assert.equal(s.said.done, 0);
  });
});

test("once the sign-in has answered, the agreed level is kept, unless the hub has raised the profile already", async () => {
  const finish = async (s) => {
    s.press("Raise to Standard");
    await s.frame.makeSetup("").finish({ lead: "Connected to ", profile: "ipr_again", connection: "con_1" });
    await rest();
  };
  await onRaise({ tier: "read_only" }, async (s) => {
    await finish(s);
    assert.deepEqual(s.sent, [["profileUpdate", { profile: "ipr_again", capability_tier: "standard" }]]);
    assert.deepEqual([s.said.done, s.toasts], [1, ["Work signed in again"]]);
  });
  for (const now of ["standard", "admin"]) {
    await onRaise({ tier: "read_only", levels: ["standard", "admin"] }, async (s) => {
      s.row.capability_tier = now;
      await finish(s);
      assert.deepEqual(s.sent, [], `at ${now} already: not written again, and never lowered`);
      assert.equal(s.said.done, 1);
    });
  }
});

test("a new level the hub did not save is said, never closed as raised; Try again writes it", async () => {
  const answers = [{ ok: false, reason: "The hub is busy." }, { ok: true, output: {} }];
  await onRaise({ tier: "read_only", answer: () => answers.shift() }, async (s) => {
    s.press("Raise to Standard");
    await s.frame.makeSetup("").finish({ lead: "Connected to ", profile: "ipr_again", connection: "con_1" });
    assert.deepEqual([s.frame.stage(), s.frame.why()], ["failed", "The hub is busy."]);
    assert.deepEqual([s.said.done, s.toasts], [0, []]);
    assert.deepEqual(s.labels(), ["Cancel", "*Try again"]);
    s.press("Try again");
    await rest();
    assert.equal(s.sent.length, 2);
    assert.deepEqual([s.said.done, s.toasts], [1, ["Work signed in again"]]);
  });
});

/** The sign-in answers, as its kind says it. */
const answered = (s) => s.frame.makeSetup("").finish({ lead: "Connected to ", profile: "ipr_again", connection: "con_1" });

test("a raise the profile's page asked for is written once the sign-in has answered; refused, the sheet says so and stays, and Try again writes it", async () => {
  for (const flow of ["remote_mcp_oauth", "oauth_pkce"]) {
    const answers = [{ ok: false, reason: "The hub is busy." }, { ok: false, reason: "" }, { ok: true, output: {} }];
    await onRaise({ tier: "read_only", levels: ["read_only", "standard", "admin"], level: "standard", flow, answer: () => answers.shift() }, async (s) => {
      assert.equal(s.frame.needsRaise(), false, "agreed to already");
      assert.deepEqual(s.sent, []);
      await answered(s);
      for (const why of ["The hub is busy.", "The new level was not saved. Try again."]) {
        assert.deepEqual([s.frame.stage(), s.frame.why()], ["failed", why], flow);
        assert.deepEqual([s.said.done, s.said.closed, s.toasts], [0, 0, []], "never closed or toasted as raised");
        assert.deepEqual(s.labels(), ["Cancel", "*Try again"]);
        s.press("Try again");
        await rest();
      }
      assert.deepEqual(s.sent, Array(3).fill(["profileUpdate", { profile: "ipr_again", capability_tier: "standard" }]));
      assert.deepEqual([s.said.done, s.toasts], [1, ["Work signed in again"]]);
    });
  }
});

test("a level asked for is written only where it raises the profile, and only as far as is offered", async () => {
  for (const [o, sent, why] of [
    [{ tier: "standard", levels: ["standard", "admin"], level: "standard" }, [], "at it already"],
    [{ tier: "admin", levels: ["standard", "admin"], level: "standard" }, [], "never lowered"],
    [{ tier: "read_only", levels: ["read_only", "admin"], level: "standard" }, [], "not offered: it signed in at Read-only"],
    [{ tier: "read_only", levels: ["standard"], level: "admin" }, ["standard"], "held to what is offered, as the sign-in was"],
  ])
    await onRaise(o, async (s) => {
      await answered(s);
      assert.deepEqual(s.sent.map(([, a]) => a.capability_tier), sent, why);
      assert.equal(s.said.done, 1, why);
    });
});

test("opened on a profile that signs in to nothing, the sheet speaks of its level or its values, never of a sign-in", async () => {
  await onRaise({ tier: "read_only", levels: ["standard", "admin"], level: "admin", flow: "none" }, async (s) => {
    assert.equal(s.frame.title(), "Raise Work to Admin");
    await answered(s);
    assert.deepEqual([s.sent.map(([, a]) => a.capability_tier), s.toasts], [["admin"], ["Work raised to Admin"]]);
  });
  // Asked in the sheet: its title says it from the start.
  await onRaise({ tier: "read_only", flow: "none" }, async (s) => {
    assert.equal(s.frame.title(), "Raise Work to Standard");
    s.press("Raise to Standard");
    await answered(s);
    assert.deepEqual(s.toasts, ["Work raised to Standard"]);
  });
  await onRaise({ tier: "standard", flow: "none" }, async (s) => {
    assert.equal(s.frame.title(), "Update Example");
    await answered(s);
    assert.deepEqual([s.sent, s.toasts], [[], ["Work updated"]]);
  });
});

test("only a hosted sign-in keeps two lines for why it asks: no other kind puts a longer sentence there", async () => {
  for (const [flow, hosted] of [["remote_mcp_oauth", ""], ["oauth_pkce", undefined], ["none", undefined]])
    await onRaise({ tier: "read_only", flow }, async (s) => {
      const why = s.frame.Raise().kids[0];
      assert.match(why.props.class, /um-int-raise-why/);
      assert.equal(why.props["data-hosted"], hosted, flow);
    });
});

test("the raise goes to the lowest level offered, and a profile that names no level counts as Standard", async () => {
  await onRaise({ tier: "read_only", levels: ["standard", "admin"] }, async (s) => {
    assert.deepEqual(s.labels(), ["Cancel", "*Raise to Standard"]);
    s.press("Raise to Standard");
    assert.equal(s.frame.level(), "standard");
  });
  await onRaise({ levels: ["admin"] }, async (s) => {
    assert.equal(s.frame.level(), "standard");
    assert.deepEqual(s.labels(), ["Cancel", "*Raise to Admin"]);
    assert.equal(s.body(), "Agents cannot use Work until you raise it. Can do Full access Standard to Admin");
  });
});

test("no raise is asked where none happens: asked for already, held down, still offered, a new profile, or no levels", async () => {
  for (const [o, level, why] of [
    [{ tier: "read_only", level: "standard" }, "standard", "the profile page asked already (`req.level`)"],
    [{ tier: "admin", levels: ["read_only", "standard"] }, "standard", "held down"],
    [{ tier: "read_only", levels: ["read_only", "standard"] }, "read_only", "still offered"],
    [{ levels: ["standard"] }, "standard", "no level named reads as Standard"],
    [{ isNew: true }, "standard", "a new profile"],
    [{ tier: "read_only", levels: [] }, undefined, "no levels offered"],
  ]) {
    await onRaise(o, async (s) => {
      assert.equal(s.frame.needsRaise(), false, why);
      assert.equal(s.kinds(), 1, `${why}: its sign-in is drawn at once`);
      assert.equal(s.frame.level(), level, why);
      assert.ok(!s.labels().some((l) => l.includes("Raise to")), why);
      assert.deepEqual(s.sent, []);
    });
  }
});

test("a machine that is gone, or a way no longer offered, is said before the raise, and no sign-in is drawn under it", async () => {
  await onRaise({ tier: "read_only", machines: [{ ...MACHINE, id: "nod_b", name: "Laptop" }] }, async (s) => {
    assert.equal(s.frame.gone(), true);
    assert.equal(s.frame.needsRaise(), false);
    assert.equal(s.kinds(), 0);
    assert.ok(!s.labels().some((l) => l.includes("Raise to")));
  });
  await onRaise({ tier: "read_only", provider: "old_way" }, async (s) => {
    assert.equal(s.frame.needsRaise(), false);
    assert.equal(s.kinds(), 0);
    assert.deepEqual(s.labels(), ["*Close"]);
  });
});
