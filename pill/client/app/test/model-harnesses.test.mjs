// Which harnesses a model picker, Dictation and @-mentions offer a model in, as
// the hub decides it (`could_run`): a harness on one API provider runs that
// provider's models alone, whatever names it has; a model that is off, one
// served only by accounts that are off, and a harness not added or with no
// sign-in or provider that is on, are offered nowhere. And how each row says
// it, the harness's name always and the provider only for OpenCode and Pi.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const M = await load("thread/modelHarnesses");
const H = await load("settings/harnessAuth");
// The @ list's words helpers draw nothing: they stand in for `../ui`, which does.
const T = await load("thread/mentions", {
  "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v)); const cap = (n) => (n ? n.charAt(0).toUpperCase() + n.slice(1) : n);',
});

const api = (name, wire, harnesses, models, label = name) => ({
  name,
  kind: "key",
  api: { preset: "custom", label, wire, harnesses, tested: null },
  models: Object.fromEntries(models.map((m) => [m, ""])),
});
const signIn = (name, provider, models) => ({ name, kind: "sign_in", provider, state: "ok", models: Object.fromEntries(models.map((m) => [m, ""])) });
const model = (name, harnesses = [], accounts = [], state) => ({ name, names: { harnesses: harnesses.map((h) => ({ harness: h, name })), providers: [] }, accounts, ...(state ? { state } : {}) });
const off = (a) => ({ ...a, state: "off" });

const lyber = api("lyber", "anthropic", [], ["lyber-large", "shared"], "Lyber");
const openrouter = api("openrouter", "openai_compatible", ["opencode"], ["openai/gpt-5.6-luna", "shared"], "OpenRouter");
const zen = api("zen", "anthropic", ["claude-code"], ["zen-small"], "OpenCode Zen");
const agRouter = api("acme-gemini", "gemini", [], ["ag/gemini-4-neon-high"], "Acme Router (Gemini)");
const codexIn = signIn("codex", "codex", ["gpt-6-sol"]);
const agIn = signIn("google-antigravity", "google-antigravity", ["gemini-signed-in"]);
const accounts = [lyber, openrouter, zen, agRouter, codexIn, agIn];
const added = ["antigravity", "claude-code", "codex", "opencode", "pi"];

const MODELS = [
  model("lyber-large"),
  model("shared"),
  model("openai/gpt-5.6-luna"),
  model("zen-small"),
  model("ag/gemini-4-neon-high"),
  model("gpt-6-sol"),
  model("gemini-signed-in"),
  model("opencode-own", ["opencode"]),
  model("antigravity-own", ["antigravity"]),
  model("pi-own", ["pi"]),
  model("bare"),
];
const named = (name) => MODELS.find((m) => m.name === name);

const authsFor = (routing, rows = accounts) => (h) => H.effectiveAuth(h, rows, { harnesses: routing });
const runsIn = (routing, name, rows = accounts, harnesses = added) => M.couldRun(typeof name === "string" ? named(name) : name, harnesses, rows, authsFor(routing, rows)).sort();
const offered = (routing, harness, rows = accounts, models = MODELS) =>
  M.pickerRows(models, added, rows, authsFor(routing, rows))
    .filter((r) => r.harness === harness)
    .map((r) => r.model.name)
    .sort();
/** What the @ list offers: `harness/model` for each. */
const tags = (routing, rows = accounts, models = MODELS, harnesses = added) =>
  T.modelCandidates(models, harnesses.map((name) => ({ name, state: "added" })), rows, authsFor(routing, rows)).map((c) => `${c.harness}/${c.label}`).sort();
/** What Dictation's cleanup offers. */
const cleanup = (routing, rows = accounts, models = MODELS, harnesses = added) => M.cleanupModels(models, harnesses, rows, authsFor(routing, rows)).map((m) => m.name).sort();

const ROUTED = {
  opencode: { mode: "api", provider: "lyber" },
  antigravity: { mode: "api", provider: "acme-gemini" },
  pi: { mode: "api", provider: "zen" },
};

test("a harness on one API provider is offered that provider's models and no others", () => {
  assert.deepEqual(offered(ROUTED, "opencode"), ["lyber-large", "shared"]);
  assert.deepEqual(offered(ROUTED, "antigravity"), ["ag/gemini-4-neon-high"]);
  assert.deepEqual(offered(ROUTED, "pi"), ["zen-small"]);
  // Not one it has a name for, not one no account serves, not its own sign-in's.
  assert.deepEqual(runsIn(ROUTED, "opencode-own"), []);
  assert.deepEqual(runsIn(ROUTED, "antigravity-own"), []);
  assert.deepEqual(runsIn(ROUTED, "pi-own"), []);
  assert.deepEqual(runsIn(ROUTED, "gemini-signed-in"), []);
  assert.ok(!runsIn(ROUTED, "bare").includes("opencode"));
  // Another provider's model stays with the harnesses that run on that provider.
  assert.deepEqual(runsIn(ROUTED, "zen-small"), ["claude-code", "pi"]);
});

test("with no provider chosen, the names, the sign-ins and the linked providers decide; a harness with no way in runs nothing", () => {
  // OpenCode runs on OpenRouter, the provider linked to it: that provider's models, as when chosen.
  assert.deepEqual(offered({}, "opencode"), ["openai/gpt-5.6-luna", "shared"]);
  // Antigravity on its sign-in: the sign-in's model, its named one and the bare one, never the router's.
  assert.deepEqual(offered({}, "antigravity"), ["antigravity-own", "bare", "gemini-signed-in"]);
  // Pi with no way in yet (`none`): nothing, not even the model named for it.
  assert.deepEqual(H.effectiveAuth("pi", accounts, {}), { mode: "none" });
  assert.deepEqual(runsIn({}, "pi-own"), []);
  assert.deepEqual(offered({}, "pi"), []);
  // A model no account serves runs in any added harness with a way in, not held to a provider.
  assert.deepEqual(runsIn({}, "bare"), ["antigravity", "codex"]);
  // OpenCode with nothing set up either: nothing.
  const bareOpen = accounts.filter((a) => a !== openrouter);
  assert.deepEqual(H.effectiveAuth("opencode", bareOpen, {}), { mode: "none" });
  assert.deepEqual(runsIn({}, "opencode-own", bareOpen), []);
  assert.deepEqual(runsIn({}, "bare", bareOpen).includes("opencode"), false);
});

test("an API harness whose provider is gone runs nothing: not its named models, not a model no account serves", () => {
  const gone = { opencode: { mode: "api", provider: "removed" } };
  assert.deepEqual(H.effectiveAuth("opencode", accounts, { harnesses: gone }).provider, null);
  assert.deepEqual(runsIn(gone, "opencode-own"), []);
  assert.ok(!runsIn(gone, "bare").includes("opencode"));
  assert.deepEqual(offered(gone, "opencode"), []);
  assert.deepEqual(
    tags(gone).filter((t) => t.startsWith("opencode/")),
    [],
  );
});

test("a model that is off is offered nowhere, found or not", () => {
  const dead = model("lyber-large", [], [], { state: "off" });
  assert.deepEqual(runsIn(ROUTED, dead), []);
  // As a bare word on an older row too.
  assert.deepEqual(runsIn(ROUTED, { ...dead, state: "off" }), []);
  const models = MODELS.map((m) => (m.name === "lyber-large" ? dead : m));
  assert.deepEqual(offered(ROUTED, "opencode", accounts, models), ["shared"]);
  // A search that names it finds nothing to show.
  const found = models.filter((m) => m.name.includes("lyber"));
  assert.deepEqual(M.pickerRows(found, added, accounts, authsFor(ROUTED)), []);
  // Nor the @ list, nor Dictation.
  assert.ok(!tags(ROUTED, accounts, models).some((t) => t.endsWith("/lyber-large")));
  assert.ok(!cleanup(ROUTED, accounts, models).includes("lyber-large"));
  // Named for a harness that runs it, it is still off.
  assert.deepEqual(runsIn({}, model("antigravity-own", ["antigravity"], [], { state: "off" })), []);
});

test("an off model runs only in a harness it names that keeps its own sign-in (one a member added); Muse Code is an account harness", () => {
  const withOwn = [...added, "muse", "hermes"];
  const run = (m, rows = accounts, routing = {}) => M.couldRun(m, withOwn, rows, authsFor(routing, rows)).sort();
  // A custom harness's models never have accounts, so the hub keeps them off: they still run there.
  assert.deepEqual(run(model("hermes-own", ["hermes"], [], { state: "off" })), ["hermes"]);
  // Named for Claude Code and hermes: hermes alone, never the account harness.
  assert.deepEqual(run(model("both", ["claude-code", "hermes"], [], { state: "off" })), ["hermes"]);
  // Not added, or put on an API provider: nowhere.
  assert.deepEqual(M.couldRun(model("hermes-own", ["hermes"], [], { state: "off" }), added, accounts, authsFor({})), []);
  const toLyber = { hermes: { mode: "api", provider: "lyber" } };
  assert.deepEqual(run(model("hermes-own", ["hermes"], [], { state: "off" }), accounts, toLyber), []);
  // OpenCode and Pi never keep their own sign-in, nor does an account harness: Muse Code among them now.
  assert.equal(M.keepsOwnSignIn("opencode", { mode: "none" }), false);
  assert.equal(M.keepsOwnSignIn("pi", { mode: "none" }), false);
  assert.equal(M.keepsOwnSignIn("codex", { mode: "none" }), false);
  assert.equal(M.keepsOwnSignIn("muse", { mode: "none" }), false);
  assert.equal(M.keepsOwnSignIn("hermes", { mode: "none" }), true);
  // Switched off at its accounts though its row still says up: the same.
  const rows = accounts.map((a) => (a === zen ? off(a) : a));
  assert.deepEqual(run(model("zen-small", ["claude-code", "hermes"]), rows), ["hermes"]);
  // The @ list offers the same; the picker's rows too.
  assert.deepEqual(tags({}, accounts, [model("hermes-own", ["hermes"], [], { state: "off" })], withOwn), ["hermes/hermes-own"]);
  assert.deepEqual(M.pickerRows([model("hermes-own", ["hermes"], [], { state: "off" })], withOwn, accounts, authsFor({})).map((r) => r.harness), ["hermes"]);
  // A Muse model that is up runs in Muse Code once the hub holds its account; with none there, nowhere (one sign-in,
  // at the hub, never each node's own).
  const museUp = model("muse-up", ["muse"]);
  assert.deepEqual(run(museUp), []);
  const hubMuse = { name: "muse", kind: "sign_in", provider: "muse", state: "ok" };
  assert.deepEqual(run(museUp, [...accounts, hubMuse]), ["muse"]);
  // Its hub account switched off: nowhere.
  assert.deepEqual(run(museUp, [...accounts, off(hubMuse)]), []);
});

test("a model served only by accounts that are off is offered nowhere; one also served by an account on stays", () => {
  const rows = accounts.map((a) => (a === openrouter ? off(a) : a));
  // OpenRouter alone serves Luna: gone everywhere, and OpenCode (on OpenRouter) has no way in.
  assert.deepEqual(runsIn({}, "openai/gpt-5.6-luna", rows), []);
  assert.deepEqual(offered({}, "opencode", rows), []);
  assert.ok(!tags({}, rows).some((t) => t.endsWith("/openai/gpt-5.6-luna")));
  assert.ok(!cleanup({}, rows).includes("openai/gpt-5.6-luna"));
  // `shared` is Lyber's too: OpenCode routed to Lyber runs it.
  assert.deepEqual(offered(ROUTED, "opencode", rows), ["lyber-large", "shared"]);
  // A model whose every account is off, as the model lists them (no account lists it back).
  const listedOff = model("listed", [], ["zen"]);
  assert.deepEqual(runsIn({}, listedOff, accounts.map((a) => (a === zen ? off(a) : a))), []);
});

test("a harness whose sign-in or provider is off runs nothing", () => {
  // Codex on its sign-in, switched off: not its sign-in's model, nor a model no account serves.
  const codexOff = accounts.map((a) => (a === codexIn ? off(a) : a));
  assert.deepEqual(runsIn({}, "gpt-6-sol", codexOff), []);
  assert.ok(!runsIn({}, "bare", codexOff).includes("codex"));
  // Codex on an API provider that is off (the demo's OpenRouter): no row at all.
  const router = off(api("openrouter", "openai_compatible", ["codex"], ["gpt-6-sol", "gpt-6-terra"], "OpenRouter"));
  const onRouter = [router];
  const codexModels = [model("gpt-6-sol", ["codex"]), model("gpt-6-terra", ["codex"])];
  assert.deepEqual(H.effectiveAuth("codex", onRouter, null).provider, router);
  assert.deepEqual(M.pickerRows(codexModels, ["codex"], onRouter, (h) => H.effectiveAuth(h, onRouter, null)), []);
  assert.deepEqual(tags({}, onRouter, codexModels, ["codex"]), []);
  // #28877: its Models list holds only models it could run, or has its own word on. On a turned-off provider it can
  // run none, whatever the provider lists (Codex's two models above, or no catalog at all here), so the list is empty.
  const seeded = off(api("openrouter", "openai_compatible", ["codex"], [], "OpenRouter"));
  const onSeeded = [seeded];
  assert.equal(H.effectiveAuth("codex", onSeeded, null).provider, seeded);
  assert.deepEqual([...codexModels, ...MODELS].filter((m) => M.couldRun(m, ["codex"], onSeeded, (h) => H.effectiveAuth(h, onSeeded, null)).includes("codex")), []);
  // OpenCode routed to a provider that is off: nothing, though Lyber lists the model.
  const lyberOff = accounts.map((a) => (a === lyber ? off(a) : a));
  assert.deepEqual(offered(ROUTED, "opencode", lyberOff), []);
});

test("a named harness that is not added is offered nowhere; the rows hold added harnesses alone", () => {
  assert.deepEqual(runsIn(ROUTED, "zen-small", accounts, ["claude-code"]), ["claude-code"]);
  const four = added.filter((h) => h !== "opencode");
  assert.deepEqual(M.couldRun(named("opencode-own"), four, accounts, authsFor({})), []);
  const rows = M.pickerRows(MODELS, four, accounts, authsFor({}));
  assert.ok(rows.every((r) => four.includes(r.harness)), JSON.stringify(rows.map((r) => r.harness)));
  // A model named for a harness the workspace never added: no row, no tag.
  const hermes = model("hermes-own", ["hermes"]);
  assert.deepEqual(M.pickerRows([hermes], added, accounts, authsFor({})), []);
  assert.deepEqual(tags({}, accounts, [hermes]), []);
});

test("Muse Code signs in once at the hub: with no hub account it runs nothing, with one it runs its named models", () => {
  const muse = model("muse-own", ["muse"]);
  assert.deepEqual(H.effectiveAuth("muse", accounts, {}), { mode: "none" });
  assert.deepEqual(M.couldRun(muse, [...added, "muse"], accounts, authsFor({})), []);
  assert.deepEqual(M.couldRun(model("muse-code-own", ["muse-code"]), ["muse-code"], accounts, authsFor({})), []);
  assert.deepEqual(tags({}, accounts, [muse], [...added, "muse"]), []);
  // Signed in at the hub: its named models.
  const hubMuse = { name: "muse", kind: "sign_in", provider: "muse", state: "ok" };
  const rows = [...accounts, hubMuse];
  assert.deepEqual(M.couldRun(muse, [...added, "muse"], rows, authsFor({}, rows)), ["muse"]);
  assert.deepEqual(tags({}, rows, [muse], [...added, "muse"]), ["muse/muse-own"]);
  // Not added: nothing.
  assert.deepEqual(M.couldRun(muse, added, rows, authsFor({}, rows)), []);
});

test("with nothing named, only Pi needs a provider: a harness a member added runs on its node's sign-in; an account harness with no sign-in does not", () => {
  // A custom harness, added, with no hub account: its named model, and a model no account serves.
  assert.deepEqual(H.effectiveAuth("hermes", accounts, {}), { mode: "none" });
  assert.deepEqual(M.couldRun(model("hermes-own", ["hermes"]), [...added, "hermes"], accounts, authsFor({})), ["hermes"]);
  assert.ok(M.couldRun(model("bare"), [...added, "hermes"], accounts, authsFor({})).includes("hermes"));
  // OpenCode and Pi with none: not set up.
  assert.equal(M.setUp("opencode", { mode: "none" }), false);
  assert.equal(M.setUp("pi", { mode: "none" }), false);
  // Claude Code with no sign-in and no provider (none in these rows lists it): hidden.
  const noClaude = accounts.filter((a) => a !== zen);
  assert.deepEqual(H.effectiveAuth("claude-code", noClaude, {}), { mode: "none" });
  assert.deepEqual(M.couldRun(model("claude-own", ["claude-code"]), added, noClaude, authsFor({}, noClaude)), []);
  // Nor any account harness with no sign-in at the hub, found or set to its account: hidden, though the hub's
  // `auth_ready` would run it on its node's own (isolated, usually empty) home.
  for (const h of ["claude-code", "codex", "antigravity"]) {
    assert.equal(M.setUp(h, { mode: "none" }), false, h);
    assert.equal(M.setUp(h, { mode: "account", account: null, explicit: true }), false, h);
  }
  // Its sign-in there and on: set up; switched off: not.
  assert.equal(M.setUp("codex", { mode: "account", account: codexIn, explicit: false }), true);
  assert.equal(M.setUp("codex", { mode: "account", account: off(codexIn), explicit: true }), false);
  // Named but gone, or named and off: not set up, whatever the harness.
  assert.equal(M.setUp("hermes", { mode: "api", provider: null, name: "gone", explicit: true }), false);
  // Muse Code and OpenCode with no account at the hub: not set up, as any account harness (one sign-in, at the hub).
  for (const h of ["muse", "opencode"]) assert.equal(M.setUp(h, { mode: "account", account: null, explicit: true }), false, h);
  assert.equal(M.setUp("muse", { mode: "account", account: off({ name: "muse", kind: "sign_in", provider: "muse", state: "ok" }), explicit: false }), false);
  assert.equal(M.setUp("hermes", { mode: "api", provider: off(lyber), name: "lyber", explicit: true }), false);
});

test("a model that is limited, down, or needs signing in again is still offered", () => {
  for (const state of [{ state: "limited" }, { state: "down", since: 1 }, { state: "sign_in" }, "limited"]) {
    const m = model("lyber-large", [], [], state);
    assert.deepEqual(runsIn(ROUTED, m), ["opencode"], JSON.stringify(state));
    assert.equal(M.isOffModel(m), false);
  }
});

test("Dictation's cleanup offers every model a harness set up runs, a sign-in's own model too", () => {
  // Antigravity on its sign-in runs its own models (`antigravity-own`, `bare`), which no API account serves: cleanup
  // runs through the harness, so they may be chosen. Not `lyber-large` or the router's Gemini, which no harness set
  // up runs (none is routed to them), nor Pi's own (Pi has no way in).
  assert.deepEqual(cleanup({}), ["antigravity-own", "bare", "gemini-signed-in", "gpt-6-sol", "openai/gpt-5.6-luna", "shared", "zen-small"]);
  assert.deepEqual(cleanup({}), M.cleanupModels(MODELS, added, accounts, authsFor({})).map((m) => m.name).sort());
  assert.ok(!cleanup({}).includes("pi-own"));
  assert.ok(!cleanup({}).includes("lyber-large"));
  // Antigravity on a router instead: its sign-in's models go with it.
  assert.ok(!cleanup(ROUTED).includes("antigravity-own"));
});

test("a row names its harness always, and the provider only for OpenCode and Pi, never one switched off", () => {
  const auth = authsFor(ROUTED);
  const of = (name, h) => M.rowFace(named(name), h, accounts, auth(h));
  assert.deepEqual(of("lyber-large", "opencode"), { harness: "opencode", name: "OpenCode", provider: "Lyber" });
  assert.deepEqual(of("zen-small", "pi"), { harness: "pi", name: "Pi", provider: "OpenCode Zen" });
  assert.deepEqual(of("zen-small", "claude-code"), { harness: "claude-code", name: "Claude", provider: null });
  assert.deepEqual(of("ag/gemini-4-neon-high", "antigravity"), { harness: "antigravity", name: "Antigravity", provider: null });
  assert.deepEqual(of("gpt-6-sol", "codex"), { harness: "codex", name: "ChatGPT", provider: null });
  // A model nothing serves: OpenCode's row has no provider to name.
  assert.deepEqual(M.rowFace(model("bare"), "opencode", accounts, authsFor({})("opencode")), { harness: "opencode", name: "OpenCode", provider: null });
  // A custom provider added with no label of its own: its name, not the preset's.
  const acme = api("Acme Router", "openai_compatible", ["pi"], ["gpt-6-sol"], "Custom provider");
  assert.equal(M.rowFace(model("gpt-6-sol"), "pi", [acme], H.effectiveAuth("pi", [acme], {})).provider, "Acme Router");
  // OpenCode not held to a provider: the account that serves the model.
  assert.equal(M.rowFace(named("openai/gpt-5.6-luna"), "opencode", accounts, authsFor({})("opencode")).provider, "OpenRouter");
  // `shared`, served by OpenRouter (off) and Lyber: OpenCode's row names Lyber, never OpenRouter.
  const rows = accounts.map((a) => (a === openrouter ? off(a) : a));
  const opencode = H.effectiveAuth("opencode", rows, { harnesses: {} });
  assert.equal(M.rowFace(named("shared"), "opencode", rows, opencode).provider, "Lyber");
  // And where only a switched-off provider serves it, none.
  assert.equal(M.rowFace(named("openai/gpt-5.6-luna"), "opencode", rows, opencode).provider, null);
});

test("rows come harness by harness in the order given, each model once per harness", () => {
  const rows = M.pickerRows(MODELS, added, accounts, authsFor(ROUTED));
  const harnesses = rows.map((r) => r.harness);
  assert.deepEqual([...new Set(harnesses)], added.filter((h) => harnesses.includes(h)));
  const keys = rows.map((r) => `${r.harness}/${r.model.name}`);
  assert.equal(new Set(keys).size, keys.length);
  assert.ok(rows.every((r) => r.harness), "no row without a harness");
  assert.equal(M.harnessLabel("Claude"), "Claude");
  assert.equal(M.harnessLabel("muse"), "Muse");
  assert.equal(M.harnessLabel("hermes"), "hermes");
});

test("the @ list offers what the picker offers, harness by harness", () => {
  for (const routing of [{}, ROUTED]) {
    const picker = M.pickerRows(MODELS, added, accounts, authsFor(routing)).map((r) => `${r.harness}/${r.model.name}`).sort();
    assert.deepEqual(tags(routing), picker, JSON.stringify(routing));
  }
  // A harness the workspace has as available (not added) is never tagged.
  const listed = T.modelCandidates(MODELS, [...added.map((name) => ({ name, state: "added" })), { name: "muse", state: "available" }], accounts, authsFor({}));
  assert.ok(!listed.some((c) => c.harness === "muse"));
});

// Antigravity's account leased from pill-router's grant broker (the hub's
// `hub.antigravity_broker`): a sign-in row marked `leased`, with no
// credential, that serves Antigravity's models. As the hub has it, those
// models are up and offered under Antigravity; an API provider chosen for
// Antigravity still wins; and the leased row comes first over a sign-in the
// hub held before.
test("a leased Antigravity account offers its models under Antigravity, and an API provider chosen still wins", () => {
  const leased = { name: "pill-router-antigravity", kind: "sign_in", provider: "google-antigravity", state: "ok", leased: true, credential: "", models: { "gemini-4-neon-high": "gemini-4-neon-high(high)", "gemini-4-neon-xhigh": "gemini-4-neon-xhigh(xhigh)" } };
  const neon = model("gemini-4-neon-high", [], ["pill-router-antigravity"], "up");
  const xhigh = model("gemini-4-neon-xhigh", [], ["pill-router-antigravity"], "up");
  const rows = [lyber, openrouter, zen, agRouter, codexIn, leased];
  const models = [neon, xhigh, model("gpt-6-sol"), model("ag/gemini-4-neon-high")];
  const picked = (routing, rs = rows) =>
    M.pickerRows(models, added, rs, authsFor(routing, rs))
      .filter((r) => r.harness === "antigravity")
      .map((r) => r.model.name)
      .sort();
  // Not set up, or set to its account: the lease.
  for (const routing of [{}, { antigravity: { mode: "account" } }]) {
    const auth = H.effectiveAuth("antigravity", rows, { harnesses: routing });
    assert.equal(auth.mode, "account");
    assert.equal(auth.account.name, "pill-router-antigravity");
    assert.equal(M.setUp("antigravity", auth), true);
    assert.deepEqual(picked(routing), ["gemini-4-neon-high", "gemini-4-neon-xhigh"]);
    assert.deepEqual(runsIn(routing, neon, rows), ["antigravity"]);
  }
  // As the hub's own answer names it too.
  const hub = { antigravity: { mode: "account", account: "pill-router-antigravity" } };
  const fromHub = H.authOf("antigravity", rows, null, hub);
  assert.equal(fromHub.account.name, "pill-router-antigravity");
  assert.equal(M.setUp("antigravity", fromHub), true);
  // A sign-in the hub held before, needing a sign-in: the lease comes first.
  const stale = { ...agIn, state: "sign_in", models: { "gemini-4-neon-high": "" } };
  const both = [...rows, stale];
  assert.equal(H.effectiveAuth("antigravity", both, {}).account.name, "pill-router-antigravity");
  assert.deepEqual(picked({}, both), ["gemini-4-neon-high", "gemini-4-neon-xhigh"]);
  // On a Gemini API provider: that provider's models alone.
  assert.deepEqual(picked({ antigravity: { mode: "api", provider: "acme-gemini" } }), ["ag/gemini-4-neon-high"]);
  // Switched off by the member: Antigravity is not set up, and nothing is under it.
  const offRows = [lyber, openrouter, zen, agRouter, codexIn, off(leased)];
  assert.equal(M.setUp("antigravity", H.effectiveAuth("antigravity", offRows, {})), false);
  assert.deepEqual(picked({}, offRows), []);
  assert.deepEqual(runsIn({}, neon, offRows), []);
  // Back on: offered again.
  assert.deepEqual(picked({}, rows), ["gemini-4-neon-high", "gemini-4-neon-xhigh"]);
  // Before the broker (no lease, the models left off with no account): nothing.
  const before = [model("gemini-4-neon-high", [], [], "off"), model("gemini-4-neon-xhigh", [], [], "off")];
  assert.deepEqual(
    M.pickerRows(before, added, [lyber, codexIn], authsFor({}, [lyber, codexIn])).filter((r) => r.harness === "antigravity"),
    [],
  );
});

test("Codex on its ChatGPT sign-in is never offered a model that sign-in is known not to serve, named for Codex or not", () => {
  const terra = model("gpt-6.1-terra", ["codex"]);
  const router = api("pill-router-codex", "openai_compatible", ["opencode"], ["gpt-6.1-terra"], "pill-router");
  const plan = (catalog) => ({ ...signIn("codex", "codex", ["gpt-6-sol"]), catalog });
  const listed = { models: {}, discovery: { at: 1, ok: true, found: 1 } };
  const codexRuns = (rows) => M.couldRun(terra, added, rows, authsFor({}, rows)).includes("codex");
  // Its model list not read yet: the member's name for Codex stands.
  assert.equal(codexRuns([plan({ models: {} }), router]), true);
  // Listed without it while the router serves it: not offered in Codex.
  assert.equal(codexRuns([plan(listed), router]), false);
  assert.deepEqual(offered({}, "codex", [plan(listed), router], [terra]), []);
  // The plan hides it from its pickers: it serves it.
  assert.equal(codexRuns([plan({ ...listed, discovery: { ...listed.discovery, hidden: ["gpt-6.1-terra"] } }), router]), true);
  // No other account serves it: nothing says the plan does not, and the member's name for Codex stands.
  assert.equal(codexRuns([plan(listed)]), true);
  // The router's copy switched off: the model is off everywhere, as ever (not this rule).
  assert.equal(codexRuns([plan(listed), off(router)]), false);
  // Refused to the sign-in by its provider: never, listed or not.
  assert.equal(codexRuns([plan({ models: { "gpt-6.1-terra": { id: "gpt-6.1-terra", enabled: false, refused: "x" } } }), router]), false);
  // A sign-in of another provider is not held to it.
  const claudeOwn = model("claude-own", ["claude-code"]);
  const claude = { ...signIn("claude", "claude", ["claude-zeta"]), catalog: listed };
  const elsewhere = api("anthropic-key", "anthropic", ["claude-code"], ["claude-own"]);
  assert.ok(M.couldRun(claudeOwn, added, [claude, elsewhere], authsFor({}, [claude, elsewhere])).includes("claude-code"));
  assert.equal(M.signInScopesModels(signIn("c", "OpenAI", [])), true);
  assert.equal(M.signInScopesModels({ ...signIn("c", "codex", []), kind: "key" }), false);
});

test("an effort picked on a choice saved with no harness goes with the harness of the row it lights", () => {
  // Two harnesses run zen-small: the hub refuses it named with no harness, so the effort step names the lit row's.
  const rows = [
    { key: M.rowKey("opencode", "zen-small"), harness: "opencode", name: "zen-small" },
    { key: M.rowKey("pi", "zen-small"), harness: "pi", name: "zen-small" },
  ];
  const lit = M.pickedRow(rows, "zen-small", null);
  assert.equal(M.effortHarness(null, lit), "opencode");
  // A choice that names its harness keeps it, whatever row is lit.
  assert.equal(M.effortHarness("pi", lit), "pi");
  assert.equal(M.effortHarness("pi", M.pickedRow(rows, "zen-small", "pi")), "pi");
  // A model the picker does not list, or the Clear row, lights none: still none.
  assert.equal(M.effortHarness(null, M.pickedRow(rows, "gone", null)), null);
  assert.equal(M.effortHarness(null, "\u0002"), null);
});

// ------------------------------------------------------------ pill-router

/** A pill-router as the workspace row keeps it, its models by canonical id. */
const router = (models, more = {}) => ({ url: "http://127.0.0.1:8317", enabled: true, has_key: false, status: { ok: true }, models: Object.fromEntries(models.map((m) => [m.id, { enabled: true, ...m }])), ...more });
const R = router([
  { id: "claude-opus-5-5", wires: ["anthropic", "openai_chat"] },
  { id: "gpt-6-sol", wires: ["openai_responses", "openai_chat"] },
  { id: "glm-5", wires: ["openai_chat"], harnesses: ["opencode", "Pi"] },
  { id: "gemini-4-neon", wires: ["antigravity_grant"] },
  { id: "off-model", wires: ["anthropic"], enabled: false },
  { id: "resting", wires: ["openai_responses"], available: false },
]);
/** pill-router's models as the hub makes their rows: served by no account, named by no harness. */
const PR_ROUTED = ["claude-opus-5-5", "gpt-6-sol", "glm-5", "gemini-4-neon", "off-model", "resting"].map((n) => model(n));
const allOn = Object.fromEntries(added.map((h) => [h, { mode: "pill_router" }]));
const onRouter = (pr, routing = allOn, rows = accounts) => (name) =>
  M.couldRun(PR_ROUTED.find((m) => m.name === name), added, rows, authsFor(routing, rows), pr).sort();

test("pill-router serves a model to the harnesses it runs in and that speak its wire, as the hub has it", () => {
  assert.ok(M.pillRouterServes(R, "claude-opus-5-5", "claude-code") && M.pillRouterServes(R, "claude-opus-5-5", "Claude Code"));
  assert.ok(M.pillRouterServes(R, "claude-opus-5-5", "opencode") && !M.pillRouterServes(R, "claude-opus-5-5", "codex"));
  assert.ok(M.pillRouterServes(R, "gpt-6-sol", "codex") && !M.pillRouterServes(R, "gpt-6-sol", "claude-code"));
  assert.ok(!M.pillRouterServes(R, "glm-5", "codex") && M.pillRouterServes(R, "glm-5", "pi"), "only the harnesses it names");
  assert.ok(M.pillRouterServes(R, "gemini-4-neon", "antigravity") && !M.pillRouterServes(R, "gemini-4-neon", "opencode"), "leased: Antigravity's, over no HTTP wire");
  assert.ok(!M.pillRouterServes(R, "claude-opus-5-5", "muse"));
  assert.ok(!M.pillRouterServes(R, "off-model", "claude-code"), "turned off by the member");
  assert.ok(M.pillRouterServes(R, "resting", "codex"), "out of quota for now: still served");
  assert.ok(!M.pillRouterServes(R, "not-routed", "opencode"));
  assert.ok(!M.pillRouterServes({ ...R, enabled: false }, "gpt-6-sol", "codex") && !M.pillRouterServes(null, "gpt-6-sol", "codex"));
});

test("a harness on pill-router is offered only what pill-router serves it; one off it is as with no pill-router", () => {
  const runs = onRouter(R);
  assert.deepEqual(runs("claude-opus-5-5"), ["claude-code", "opencode", "pi"]);
  assert.deepEqual(runs("gpt-6-sol"), ["codex", "opencode", "pi"]);
  assert.deepEqual(runs("glm-5"), ["opencode", "pi"]);
  assert.deepEqual(runs("gemini-4-neon"), ["antigravity"]);
  assert.deepEqual(runs("off-model"), []);
  // No maker's model, named for no harness, served over HTTP alone: never Antigravity's, which runs only what is leased.
  assert.deepEqual(runs("resting"), ["codex", "opencode", "pi"]);
  // Off, or not connected: a harness on it runs nothing, and never falls back.
  assert.deepEqual(onRouter({ ...R, enabled: false })("gpt-6-sol"), []);
  assert.deepEqual(onRouter(null)("gpt-6-sol"), []);
  // Only Codex on it: the others are as they were. pill-router's models (no account serves them) go by family to
  // the harnesses on their own way in, as a model no account serves always has.
  const codexOnly = { codex: { mode: "pill_router" } };
  const before = M.couldRun(model("gpt-6-sol"), added, accounts, authsFor({}), null).filter((h) => h !== "codex");
  const after = onRouter(R, codexOnly)("gpt-6-sol").filter((h) => h !== "codex");
  assert.deepEqual(after.sort(), before.sort(), "non pill-router harnesses unaffected");
  assert.ok(onRouter(R, codexOnly)("gpt-6-sol").includes("codex"));
  assert.ok(!onRouter(R, codexOnly)("claude-opus-5-5").includes("codex"));
  // A model served by an API provider: never to a harness on pill-router that doesn't route it.
  assert.ok(!M.couldRun(model("lyber-large"), added, accounts, authsFor(codexOnly), R).includes("codex"));
  // The rest of the picker: the same as before for a harness off pill-router.
  for (const m of MODELS) assert.deepEqual(M.couldRun(m, added, accounts, authsFor({}), R), M.couldRun(m, added, accounts, authsFor({})), m.name);
});

test("Antigravity on a pill-router that has synced no models yet runs as on its own leased account", () => {
  const empty = router([]);
  const agOn = { antigravity: { mode: "pill_router" } };
  assert.ok(M.couldRun(model("gemini-anything"), added, accounts, authsFor(agOn), empty).includes("antigravity"));
  assert.ok(!M.couldRun(model("gemini-anything"), added, accounts, authsFor(agOn), R).includes("antigravity"), "synced: only what it leases");
});

test("on pill-router a harness is set up while it is connected and on, and never keeps its own sign-in", () => {
  const on = { mode: "pill_router", explicit: true };
  assert.ok(M.setUp("codex", on, R) && M.setUp("opencode", on, R));
  assert.ok(!M.setUp("codex", on, null) && !M.setUp("codex", on, { ...R, enabled: false }));
  // Muse Code reaches it too (OpenAI's Responses API), as the hub's `auth_ready_with` has it.
  assert.ok(M.setUp("muse", on, R) && !M.setUp("muse", on, null) && !M.setUp("muse", on, { ...R, enabled: false }));
  assert.ok(!M.keepsOwnSignIn("muse", on));
});

test("OpenCode and Pi rows on pill-router name it as their provider; the picker, Dictation and the @ list agree", () => {
  const on = { mode: "pill_router", explicit: true };
  const glm = model("glm-5");
  assert.deepEqual(M.rowFace(glm, "opencode", accounts, on, R), { harness: "opencode", name: "OpenCode", provider: "pill-router" });
  assert.equal(M.rowFace(model("gpt-6-sol"), "codex", accounts, on, R).provider, null, "Codex shows no provider");
  assert.equal(M.rowFace(model("not-routed"), "pi", accounts, on, R).provider, null);
  const rows = M.pickerRows(PR_ROUTED, added, accounts, authsFor(allOn), R);
  assert.deepEqual(rows.filter((r) => r.harness === "codex").map((r) => r.model.name), ["gpt-6-sol", "resting"]);
  assert.deepEqual(M.cleanupModels(PR_ROUTED, added, accounts, authsFor(allOn), R).map((m) => m.name), ["claude-opus-5-5", "gpt-6-sol", "glm-5", "gemini-4-neon", "resting"]);
  const harnessRows = added.map((h) => ({ name: h, state: "added" }));
  const tagged = T.modelCandidates(PR_ROUTED, harnessRows, accounts, authsFor(allOn), R).map((c) => `${c.harness}/${c.label}`);
  assert.deepEqual(tagged.sort(), rows.map((r) => `${r.harness}/${r.model.name}`).sort());
  const faces = M.faceRows(rows, accounts, authsFor(allOn), () => "", new Map(), R);
  assert.ok(faces.filter((f) => f.harness === "pi").every((f) => f.face.provider === "pill-router"));
});

test("a harness's pill-router panel lists what the picker offers it: a leased Claude is served and offered to Antigravity", () => {
  // Broker-leased Claude, as the hub's own fixture has it: Antigravity on pill-router runs it whatever maker's
  // (`pill_router_grants`), so the picker and the panel both offer it there (deviation 3, option A).
  const leased = router([{ id: "claude-opus-5-5", wires: ["anthropic", "antigravity_grant"] }, { id: "gemini-4-neon", wires: ["antigravity_grant"] }]);
  assert.ok(M.pillRouterServes(leased, "claude-opus-5-5", "antigravity"));
  assert.ok(M.pillRouterOffers(leased, "claude-opus-5-5", "antigravity"));
  assert.ok(M.couldRun(model("claude-opus-5-5"), added, accounts, authsFor(allOn), leased).includes("antigravity"));
  assert.ok(M.pillRouterOffers(leased, "gemini-4-neon", "antigravity"));
  // A model named for another maker's harness: served by name, refused by family, by both alike.
  const named = router([{ id: "gpt-6-sol", wires: ["anthropic"], harnesses: ["claude-code"] }]);
  assert.ok(M.pillRouterServes(named, "gpt-6-sol", "claude-code") && !M.pillRouterOffers(named, "gpt-6-sol", "claude-code"));
  assert.ok(!M.couldRun(model("gpt-6-sol"), added, accounts, authsFor(allOn), named).includes("claude-code"));
  // The panel and the picker agree on every routed model and harness.
  for (const pr of [R, leased, named]) {
    for (const id of Object.keys(pr.models)) {
      const row = model(id);
      const picker = M.couldRun(row, added, accounts, authsFor(allOn), pr);
      for (const h of added) assert.equal(M.pillRouterOffers(pr, id, h), picker.includes(h), `${id} in ${h}`);
    }
  }
});

test("P2-4b: the pill-router panel's count reads the harness's own switches, as its Models section and the picker do", () => {
  // Claude Code turns Opus off for itself on pill-router, and turns on a model pill-router has off for the rest (one it
  // can run: served in `anthropic`, of no maker's family).
  const routing = { harness_models: { "claude-code": { pill_router: { "claude-opus-5-5": false, "off-model": true } } } };
  assert.ok(M.pillRouterOffers(R, "claude-opus-5-5", "claude-code"), "with no routing, pill-router's own switch");
  assert.ok(!M.pillRouterOffers(R, "claude-opus-5-5", "claude-code", routing), "off for Claude Code alone");
  assert.ok(!M.pillRouterOffers(R, "off-model", "claude-code"), "pill-router has it off");
  assert.ok(M.pillRouterOffers(R, "off-model", "claude-code", routing), "on for Claude Code alone");
  assert.ok(!M.pillRouterOffers(R, "off-model", "opencode", routing), "still off for the rest");
  assert.ok(M.pillRouterOffers(R, "claude-opus-5-5", "opencode", routing), "another harness's word moves nothing");
  // The panel and the picker agree with the routing too, on every routed model and harness.
  for (const id of Object.keys(R.models)) {
    const picker = M.couldRun(model(id), added, accounts, authsFor(allOn), R, routing);
    for (const h of added) assert.equal(M.pillRouterOffers(R, id, h, routing), picker.includes(h), `${id} in ${h}`);
  }
});

test("R1 M2: pill-router's own switches key Naming's and Memory's Auto re-read, its other churn does not", () => {
  assert.equal(H.pillRouterSwitches(null), "");
  assert.equal(H.pillRouterSwitches({}), "");
  const ws = { pill_router: { models: { b: { enabled: true, status: "x" }, a: {}, off: { enabled: false } } } };
  assert.equal(H.pillRouterSwitches(ws), "a:1,b:1,off:0");
  const churned = { pill_router: { models: { a: { available: false }, b: { enabled: true, status: "y" }, off: { enabled: false } } } };
  assert.equal(H.pillRouterSwitches(churned), H.pillRouterSwitches(ws), "status churn moves nothing");
  assert.notEqual(H.pillRouterSwitches({ pill_router: { models: { a: {}, b: { enabled: false } } } }), H.pillRouterSwitches(ws), "a switch moves it");

  // #29238 m2: a sync that drops a model left off moves it too, so Auto never keeps a pick read against it.
  const dropped = { pill_router: { models: { a: {}, b: { enabled: true } } } };
  assert.notEqual(H.pillRouterSwitches(dropped), H.pillRouterSwitches(ws), "an off model dropped by a sync moves it");
  assert.notEqual(H.pillRouterSwitches({ pill_router: { models: { a: {}, b: {}, off: { enabled: false }, new: { enabled: false } } } }), H.pillRouterSwitches(ws), "an off model added by a sync moves it");
});

test("#29238 m1: pill-router could offer a harness a model with every switch on, its own and the harness's", () => {
  // Every model turned off on pill-router's own page, no harness's own word: the panel says "0 on", not "None yet".
  const allOff = router(Object.values(R.models).map((m) => ({ ...m, enabled: false })));
  assert.ok(!Object.keys(allOff.models).some((id) => M.pillRouterOffers(allOff, id, "claude-code")), "nothing served");
  assert.ok(M.pillRouterCouldOffer(allOff, "claude-opus-5-5", "claude-code"), "routed, in a wire Claude Code speaks");
  assert.ok(M.pillRouterCouldOffer(allOff, "off-model", "claude-code"));
  // Turned off by the harness alone: the same.
  const own = { harness_models: { "claude-code": { pill_router: { "claude-opus-5-5": false } } } };
  assert.ok(!M.pillRouterOffers(R, "claude-opus-5-5", "claude-code", own));
  assert.ok(M.pillRouterCouldOffer(R, "claude-opus-5-5", "claude-code"));
  // Never a model the harness could not run whatever its switches: another maker's, a wire it can't speak, one not routed.
  assert.ok(!M.pillRouterCouldOffer(allOff, "gpt-6-sol", "claude-code"), "another maker's");
  // Another maker's served over a wire Claude Code speaks: refused for its family alone, never for the wire.
  const gptOverAnthropic = router([...Object.values(allOff.models), { id: "gpt-6-x", wires: ["anthropic"], enabled: false }]);
  assert.ok(!M.pillRouterCouldOffer(gptOverAnthropic, "gpt-6-x", "claude-code"), "another maker's, over Anthropic");
  assert.ok(M.pillRouterCouldOffer(gptOverAnthropic, "gpt-6-x", "opencode"), "the same model, to a harness held to no maker");
  assert.ok(!M.pillRouterCouldOffer(allOff, "claude-opus-5-5", "codex"), "no Responses wire");
  assert.ok(!M.pillRouterCouldOffer(allOff, "glm-5", "claude-code"), "named for OpenCode and Pi alone");
  assert.ok(!M.pillRouterCouldOffer(allOff, "not-routed", "claude-code"));
  assert.ok(!M.pillRouterCouldOffer(null, "claude-opus-5-5", "claude-code"));
  assert.ok(!M.pillRouterCouldOffer({ ...allOff, enabled: false }, "claude-opus-5-5", "claude-code"), "pill-router itself off");
  // Its answer agrees with pillRouterOffers wherever a switch is on, on every routed model and harness.
  for (const id of Object.keys(R.models)) for (const h of added) if (M.pillRouterOffers(R, id, h)) assert.ok(M.pillRouterCouldOffer(R, id, h), `${id} in ${h}`);
});

// Deviations 3 (option A) and 4: Antigravity reaches pill-router through the grant broker alone.
const GRANTS = router([
  { id: "glm-5", wires: ["openai_chat"] },
  { id: "deepseek-v3", wires: ["openai_chat"] },
  { id: "named-agy", wires: ["openai_chat"], harnesses: ["antigravity"] },
  { id: "gemini-4-neon", wires: ["antigravity_grant"] },
  { id: "gpt-oss-120b-medium", wires: ["antigravity_grant"] },
  { id: "claude-sonnet-4-6", wires: ["antigravity_grant"], harnesses: ["claude-code"] },
  { id: "claude-opus-5-5", wires: ["anthropic", "antigravity_grant"] },
]);

test("Antigravity on pill-router is served only what the grant broker leases it, whatever maker's, as the hub has it", () => {
  for (const id of ["glm-5", "deepseek-v3", "named-agy"]) {
    assert.ok(!M.pillRouterRunsIn("antigravity", GRANTS.models[id]), id);
    assert.ok(!M.pillRouterServes(GRANTS, id, "antigravity") && !M.pillRouterServes(GRANTS, id, "agy"), id);
  }
  for (const id of ["gemini-4-neon", "gpt-oss-120b-medium", "claude-sonnet-4-6", "claude-opus-5-5"]) {
    assert.ok(M.pillRouterRunsIn("Antigravity", GRANTS.models[id]), id);
    assert.ok(M.pillRouterServes(GRANTS, id, "antigravity"), id);
  }
  // Other harnesses are as they were: the leased wire is no HTTP one.
  assert.ok(!M.pillRouterServes(GRANTS, "claude-sonnet-4-6", "claude-code") && !M.pillRouterServes(GRANTS, "named-agy", "opencode"));
  assert.ok(M.pillRouterServes(GRANTS, "glm-5", "opencode"));
});

test("Antigravity on pill-router runs a leased model of another maker; on its own account it is held to its family", () => {
  const leasedRow = (id) => model(id);
  const runsOn = (routing, id) => M.couldRun(leasedRow(id), added, accounts, authsFor(routing), GRANTS);
  // On pill-router: leased, of any maker, runnable; HTTP alone, never.
  for (const id of ["claude-sonnet-4-6", "claude-opus-5-5", "gpt-oss-120b-medium", "gemini-4-neon"]) assert.ok(runsOn(allOn, id).includes("antigravity"), id);
  for (const id of ["glm-5", "deepseek-v3", "named-agy"]) assert.ok(!runsOn(allOn, id).includes("antigravity"), id);
  // Codex and Claude Code on pill-router: the family gate as before.
  assert.ok(runsOn(allOn, "claude-opus-5-5").includes("claude-code") && !runsOn(allOn, "claude-opus-5-5").includes("codex"));
  // Antigravity on its own (leased) account: another maker's model never, a Gemini one or one of no maker's yes.
  const agOwn = { ...allOn, antigravity: { mode: "account" } };
  assert.ok(!runsOn(agOwn, "claude-sonnet-4-6").includes("antigravity"));
  assert.ok(!runsOn(agOwn, "claude-opus-5-5").includes("antigravity"));
  // Only pill-router carries these and its sign-in serves neither: never on that sign-in (the hub's `off_own_sign_in`).
  assert.ok(!runsOn(agOwn, "gemini-4-neon").includes("antigravity"), "pill-router's alone");
  assert.ok(!runsOn(agOwn, "gpt-oss-120b-medium").includes("antigravity"), "pill-router's alone");
  // Once its sign-in serves them: its own maker's, and one of no maker's, run there.
  const serving = accounts.map((a) => (a === agIn ? { ...a, models: { ...a.models, "gemini-4-neon": "", "gpt-oss-120b-medium": "" } } : a));
  const runsOnServing = (id) => M.couldRun(leasedRow(id), added, serving, authsFor(agOwn, serving), GRANTS);
  assert.ok(runsOnServing("gemini-4-neon").includes("antigravity"), "its own maker's");
  assert.ok(runsOnServing("gpt-oss-120b-medium").includes("antigravity"), "open weights: of no maker's family");
  // pill-router switched off: nothing leased, nothing granted.
  assert.ok(!M.couldRun(leasedRow("claude-sonnet-4-6"), added, accounts, authsFor(allOn), { ...GRANTS, enabled: false }).includes("antigravity"));
  // The panel and the picker agree on every routed model and harness.
  for (const id of Object.keys(GRANTS.models)) {
    const picker = runsOn(allOn, id);
    for (const h of added) assert.equal(M.pillRouterOffers(GRANTS, id, h), picker.includes(h), `${id} in ${h}`);
  }
});

test("Antigravity on a pill-router that has synced nothing yet is held to its family: a Gemini model offered, a Claude never", () => {
  const empty = router([]);
  const runs = (id) => M.couldRun(model(id), added, accounts, authsFor(allOn), empty);
  assert.ok(runs("gemini-4-neon").includes("antigravity"), "runs as on its own leased account");
  assert.ok(!runs("claude-opus-5-5").includes("antigravity"), "nothing leased: no grant lifts the family gate");
  assert.ok(!M.pillRouterOffers(empty, "claude-opus-5-5", "antigravity"));
});

test("a model refused to Codex on its sign-in is kept from Codex alone: OpenCode on pill-router still runs it, as the hub has it", () => {
  const PR = router([{ id: "gpt-6.1-terra", wires: ["openai_responses", "openai_chat"] }]);
  const terra = model("gpt-6.1-terra");
  const routing = { opencode: { mode: "pill_router" } };
  const two = ["codex", "opencode"];
  const runs = (rows) => M.couldRun(terra, two, rows, authsFor(routing, rows), PR).sort();
  const discovery = { at: 1, ok: true, found: 1 };
  const refused = { id: "gpt-6.1-terra", source: "custom", enabled: false, refused: "x" };
  // A model the plan hides: served to Codex on it, and pill-router routes it to OpenCode.
  const hiding = (models) => ({ ...signIn("codex", "codex", ["gpt-6-sol"]), catalog: { models, discovery: { ...discovery, hidden: ["gpt-6.1-terra"] } } });
  assert.deepEqual(runs([hiding({})]), ["codex", "opencode"]);
  // Refused to the sign-in and learned there: never switched off for the workspace, only off for Codex there.
  assert.deepEqual(runs([hiding({ "gpt-6.1-terra": { ...refused, learned_hidden: true } })]), ["opencode"]);
  // A model the plan listed, refused: the same, by the catalog. (Its row's own state is the hub's: one it keeps off,
  // `isOffModel`, is off whatever the catalog says.)
  const listing = (entry) => ({ ...signIn("codex", "codex", ["gpt-6-sol"]), catalog: { models: { "gpt-6.1-terra": entry }, discovery } });
  assert.deepEqual(runs([listing({ ...refused, source: "discovered" })]), ["opencode"]);
  // Switched off by a member, not refused: off where the accounts know it, as ever.
  assert.deepEqual(runs([listing({ id: "gpt-6.1-terra", source: "discovered", enabled: false })]), []);
});

// Per-harness model toggles (`routing.harness_models`): harnesses sharing one provider each keep their own subset.
test("harnesses sharing one API provider each run only the models they turned on there", () => {
  const shared = api("openrouter", "openai_compatible", [], ["a", "b", "c"], "OpenRouter");
  const rows = [shared];
  const two = ["opencode", "pi"];
  const harnesses = { opencode: { mode: "api", provider: "openrouter" }, pi: { mode: "api", provider: "openrouter" } };
  const ms = [model("a"), model("b"), model("c")];
  const authOf = (h) => H.effectiveAuth(h, rows, { harnesses });
  const rowsFor = (harness_models) => M.pickerRows(ms, two, rows, authOf, null, { harnesses, harness_models }).map((r) => `${r.harness}/${r.model.name}`).sort();
  // No harness's choice kept: as ever, both run all three (and with no routing given at all).
  assert.deepEqual(rowsFor({}), ["opencode/a", "opencode/b", "opencode/c", "pi/a", "pi/b", "pi/c"]);
  assert.deepEqual(M.pickerRows(ms, two, rows, authOf).length, 6);
  // OpenCode turns `b` off for itself: Pi keeps it.
  const choice = { opencode: { "api:openrouter": { b: false } }, pi: { "api:openrouter": { a: false, c: false } } };
  assert.deepEqual(rowsFor(choice), ["opencode/a", "opencode/c", "pi/b"]);
  // Dictation and @-mentions read the same answer.
  const routing = { harnesses, harness_models: choice };
  assert.deepEqual(M.cleanupModels(ms, ["pi"], rows, authOf, null, routing).map((m) => m.name), ["b"]);
  assert.deepEqual(T.modelCandidates(ms, two.map((name) => ({ name, state: "added" })), rows, authOf, null, routing).map((c) => `${c.harness}/${c.label}`).sort(), ["opencode/a", "opencode/c", "pi/b"]);
  // A choice on another source says nothing of this one.
  assert.deepEqual(rowsFor({ opencode: { pill_router: { a: false } } }), ["opencode/a", "opencode/b", "opencode/c", "pi/a", "pi/b", "pi/c"]);
});

test("a harness on pill-router may turn on a model the member left off there, for itself alone", () => {
  const PR = router([
    { id: "glm-5", wires: ["openai_chat"] },
    { id: "kimi-k3", wires: ["openai_chat"], enabled: false },
  ]);
  const harnesses = { opencode: { mode: "pill_router" }, pi: { mode: "pill_router" } };
  const authOf = (h) => H.effectiveAuth(h, [], { harnesses });
  const ms = [model("glm-5"), model("kimi-k3")];
  const rowsFor = (harness_models) => M.pickerRows(ms, ["opencode", "pi"], [], authOf, PR, { harnesses, harness_models }).map((r) => `${r.harness}/${r.model.name}`).sort();
  assert.deepEqual(rowsFor({}), ["opencode/glm-5", "pi/glm-5"]);
  assert.deepEqual(rowsFor({ pi: { pill_router: { "kimi-k3": true, "glm-5": false } } }), ["opencode/glm-5", "pi/kimi-k3"]);
  assert.equal(M.pillRouterServesFor(PR, "kimi-k3", "pi", { harness_models: { pi: { pill_router: { "kimi-k3": true } } } }), true);
  assert.equal(M.pillRouterServesFor(PR, "kimi-k3", "opencode", { harness_models: { pi: { pill_router: { "kimi-k3": true } } } }), false);
  // The row says pill-router only where it serves that harness.
  const face = (h, hm) => M.rowFace(model("kimi-k3"), h, [], authOf(h), PR, { harnesses, harness_models: hm }).provider;
  assert.equal(face("pi", { pi: { pill_router: { "kimi-k3": true } } }), "pill-router");
  assert.equal(face("opencode", { pi: { pill_router: { "kimi-k3": true } } }), null);
});

test("the source key follows the harness's auth, as the hub's source_key_for_auth", () => {
  assert.equal(M.sourceKey("claude-code", { mode: "account", account: null, explicit: false }), "account");
  assert.equal(M.sourceKey("opencode", { mode: "api", provider: { name: "OR" }, name: "OR", explicit: true }), "api:OR");
  assert.equal(M.sourceKey("opencode", { mode: "api", provider: null, name: "gone", explicit: true }), null);
  assert.equal(M.sourceKey("codex", { mode: "pill_router", explicit: true }), "pill_router");
  assert.equal(M.sourceKey("pi", { mode: "none" }), null);
  assert.equal(M.sourceKey("muse", { mode: "none" }), "account");
  assert.equal(M.sourceKey("opencode", { mode: "none" }), "account");
  assert.equal(M.sourceKey("opencode", { mode: "api", provider: { name: "Zen" }, name: "Zen", explicit: true }), "api:Zen");
  // By the harness however it is written.
  assert.equal(M.harnessModelOverride({ harness_models: { "Claude Code": { account: { x: false } } } }, "claude-code", "account", "x"), false);
  assert.equal(M.harnessModelOverride(null, "claude-code", "account", "x"), null);
});

test("a provider's own switch: its catalog where it lists a model, else whether it serves it (linked by hand), as the hub's account_model_default", () => {
  const shared = { ...api("shared", "openai_compatible", [], ["a", "b", "c"], "Shared"), catalog: { models: { a: { id: "a", enabled: true }, b: { id: "b", enabled: false } } } };
  const auth = { mode: "api", provider: shared, name: "shared", explicit: true };
  const routing = { harness_models: { pi: { "api:shared": { x: true } } } };
  assert.equal(M.harnessModelOn("opencode", auth, "a", routing), true);
  assert.equal(M.harnessModelOn("opencode", auth, "b", routing), false, "off in its catalog");
  assert.equal(M.harnessModelOn("opencode", auth, "c", routing), true, "linked by hand, not in its catalog");
  assert.equal(M.harnessModelOn("opencode", auth, "c", null), true, "with no routing at all too");
  const empty = { ...api("empty", "openai_compatible", [], [], "Empty"), models: {} };
  assert.equal(M.harnessModelOn("opencode", { mode: "api", provider: empty, name: "empty", explicit: true }, "anything", routing), true, "a provider that lists none serves what it is asked");
});

test("the hub's own row after Codex's sign-in refused a listed model: OpenCode on pill-router runs it, available or not", () => {
  // As the hub serializes them: the row up with no account (not pill-router's own), the refusal on the sign-in's
  // catalog, and pill-router routing it, able to serve it this minute or not (`pill_router_carries`).
  const row = (state) => ({ name: "gpt-6.1-terra", names: { harnesses: [], providers: [] }, efforts: [], accounts: [], from_pill_router: false, state, rev: 9, created_rev: 3 });
  const codex = {
    ...signIn("Codex", "codex", ["gpt-6-sol"]),
    plan: "Plus",
    catalog: {
      models: {
        "gpt-6-sol": { id: "gpt-6-sol", source: "discovered", enabled: true },
        "gpt-6.1-terra": { id: "gpt-6.1-terra", source: "discovered", enabled: false, refused: "The 'gpt-6.1-terra' model is not supported when using Codex with a ChatGPT account." },
      },
      discovery: { at: 1, ok: true, found: 2 },
    },
  };
  const rows = [codex];
  const routing = { codex: { mode: "account" }, opencode: { mode: "pill_router" } };
  const two = ["codex", "opencode"];
  const terra = { id: "gpt-6.1-terra", wires: ["openai_responses", "openai_chat"] };
  const routers = {
    available: router([{ ...terra, available: true }]),
    unavailable: router([{ ...terra, available: false }], { status: { checked_at: 1, ok: false } }),
  };
  for (const [how, PR] of Object.entries(routers)) {
    for (const state of [{ state: "up" }, "up"]) {
      const up = row(state);
      assert.deepEqual(M.couldRun(up, two, rows, authsFor(routing, rows), PR), ["opencode"], how);
      const picked = M.pickerRows([up], two, rows, authsFor(routing, rows), PR);
      assert.deepEqual(picked.map((r) => [r.harness, r.model.name]), [["opencode", "gpt-6.1-terra"]], how);
      assert.ok(!picked.some((r) => r.harness === "codex"), how);
      const face = M.rowFace(up, "opencode", rows, authsFor(routing, rows)("opencode"), PR);
      assert.equal(face.provider, M.PILL_ROUTER_PROVIDER, how);
      assert.equal(face.provider, "pill-router", how);
    }
    // Contrast: a row the hub keeps off is offered nowhere, whatever pill-router says.
    for (const state of [{ state: "off" }, "off"]) {
      const down = row(state);
      assert.deepEqual(M.couldRun(down, two, rows, authsFor(routing, rows), PR), [], how);
      assert.deepEqual(M.pickerRows([down], two, rows, authsFor(routing, rows), PR), [], how);
    }
  }
});

// Muse Code's own switch of each model, on every source it may run on: its sign-in at the hub (with none there it
// runs nothing), an OpenAI-compatible API provider (Meta's), and pill-router (OpenAI's Responses API).
test("Muse Code turns models on or off for itself on its own sign-in, an API provider, and pill-router", () => {
  const spark = model("muse-spark-1.3", ["muse"]);
  const wonder = model("muse-wonder-1.0", ["muse"]);
  const runs = (m, rows, harnesses, harness_models, PR = null) => M.couldRun(m, ["muse"], rows, (h) => H.effectiveAuth(h, rows, { harnesses }), PR, { harnesses, harness_models });
  // No hub account: its source is still `account`, but it runs nothing there, whatever it turned on.
  assert.equal(M.sourceKey("muse", H.effectiveAuth("muse", [], {})), "account");
  assert.deepEqual(runs(spark, [], {}, {}), []);
  assert.deepEqual(runs(spark, [], {}, { muse: { account: { "muse-spark-1.3": true } } }), []);
  // Signed in at the hub: `account`, and its own switch of each model there.
  const hubMuse = { name: "Muse", kind: "sign_in", provider: "muse", state: "ok", models: {} };
  const chosen = { muse: { mode: "account" } };
  assert.equal(M.sourceKey("muse", H.effectiveAuth("muse", [hubMuse], { harnesses: chosen })), "account");
  assert.deepEqual(runs(spark, [hubMuse], chosen, {}), ["muse"]);
  assert.deepEqual(runs(spark, [hubMuse], chosen, { muse: { account: { "muse-spark-1.3": false } } }), []);
  assert.deepEqual(runs(wonder, [hubMuse], chosen, { muse: { account: { "muse-spark-1.3": false } } }), ["muse"]);
  assert.deepEqual(runs(spark, [hubMuse], chosen, { "Muse Code": { account: { "muse-spark-1.3": false } } }), [], "by the harness however it is written");
  // On Meta's API: `api:Meta`, and a choice kept on its sign-in says nothing there.
  const meta = api("Meta", "openai_compatible", ["muse"], ["muse-spark-1.3", "muse-wonder-1.0"], "Meta API");
  const onMeta = { muse: { mode: "api", provider: "Meta" } };
  const bare = (name) => model(name);
  assert.equal(M.sourceKey("muse", H.effectiveAuth("muse", [meta], { harnesses: onMeta })), "api:Meta");
  assert.deepEqual(runs(bare("muse-spark-1.3"), [meta], onMeta, { muse: { account: { "muse-spark-1.3": false } } }), ["muse"]);
  assert.deepEqual(runs(bare("muse-spark-1.3"), [meta], onMeta, { muse: { "api:Meta": { "muse-spark-1.3": false } } }), []);
  assert.deepEqual(runs(bare("muse-wonder-1.0"), [meta], onMeta, { muse: { "api:Meta": { "muse-spark-1.3": false } } }), ["muse"]);
  // On pill-router: its own word over the member's switch there, either way.
  const PR = router([
    { id: "muse-spark-1.3", wires: ["openai_responses"] },
    { id: "muse-wonder-1.0", wires: ["openai_responses"], enabled: false },
  ]);
  const onPR = { muse: { mode: "pill_router" } };
  assert.equal(M.sourceKey("muse", H.effectiveAuth("muse", [], { harnesses: onPR })), "pill_router");
  assert.deepEqual(runs(bare("muse-spark-1.3"), [], onPR, {}, PR), ["muse"]);
  assert.deepEqual(runs(bare("muse-wonder-1.0"), [], onPR, {}, PR), []);
  const flipped = { muse: { pill_router: { "muse-spark-1.3": false, "muse-wonder-1.0": true } } };
  assert.deepEqual(runs(bare("muse-spark-1.3"), [], onPR, flipped, PR), []);
  assert.deepEqual(runs(bare("muse-wonder-1.0"), [], onPR, flipped, PR), ["muse"]);
  // Settings lists what Muse Code turned off (no routing given), so it can be turned on again.
  assert.deepEqual(M.couldRun(spark, ["muse"], [hubMuse], (h) => H.effectiveAuth(h, [hubMuse], { harnesses: chosen })), ["muse"]);
});

// A harness on its own sign-in at the hub (`account` mode) runs what that sign-in serves: never a model only pill-router
// routes (the hub's `off_own_sign_in`), as Muse Code once offered every pill-router model beside its own ten.
const ROUTER_ONLY = ["deepseek-v4.1-flash", "ergo-abliterated", "fable", "glm-5.3", "kimi-k3", "surplus-muse-spark-1.3-contributor"];
const routedRow = (name, more = {}) => ({ name, names: { harnesses: [], providers: [] }, efforts: [], accounts: [], from_pill_router: true, state: { state: "up" }, ...more });
const allWires = ["openai_chat", "openai_responses", "anthropic"];
const PR_ALL = (extra = []) => router([...ROUTER_ONLY, ...extra].map((id) => ({ id, wires: allWires })));
const discoveredSignIn = (name, provider, models) => ({
  ...signIn(name, provider, models),
  catalog: { models: Object.fromEntries(models.map((m) => [m, { id: m, source: "discovered", enabled: true }])), discovery: { at: 1, ok: true, found: models.length } },
});
const ownRows = (account, models) => models.map((m) => ({ name: m, names: { harnesses: [], providers: [] }, efforts: [], accounts: [account], state: { state: "up" } }));

test("Muse Code on its own sign-in with pill-router connected is offered only the models its account serves", () => {
  const museModels = Array.from({ length: 10 }, (_, i) => `muse-model-${i + 1}`);
  const muse = discoveredSignIn("Muse", "muse", museModels);
  const rows = [muse];
  const harnesses = { muse: { mode: "account" }, opencode: { mode: "pill_router" }, pi: { mode: "pill_router" } };
  const authOf = (h) => H.effectiveAuth(h, rows, { harnesses });
  const PR = PR_ALL(["glm-carried"]);
  const models = [...ownRows("Muse", museModels), ...ROUTER_ONLY.map((n) => routedRow(n)), routedRow("glm-carried", { from_pill_router: false })];
  const three = ["muse", "opencode", "pi"];
  const picked = M.pickerRows(models, three, rows, authOf, PR, { harnesses });
  const by = (h) => picked.filter((r) => r.harness === h).map((r) => r.model.name).sort();
  assert.deepEqual(by("muse"), [...museModels].sort(), "only its own ten; no pill-router model leaks");
  // OpenCode and Pi on pill-router still run every pill-router model (Fable is Claude: never Muse's, still theirs).
  assert.deepEqual(by("opencode"), [...ROUTER_ONLY, "glm-carried"].sort());
  assert.deepEqual(by("pi"), [...ROUTER_ONLY, "glm-carried"].sort());
  for (const name of [...ROUTER_ONLY, "glm-carried"]) {
    const row = models.find((m) => m.name === name);
    assert.equal(M.offOwnSignIn("muse", authOf("muse"), row, rows, PR), true, name);
    assert.ok(!M.couldRun(row, three, rows, authOf, PR, { harnesses }).includes("muse"), name);
  }
  // Its own models: never barred; one switched off in Settings leaves the picker, on again comes back.
  assert.equal(M.offOwnSignIn("muse", authOf("muse"), models[0], rows, PR), false);
  const offOne = { ...muse, models: Object.fromEntries(museModels.slice(1).map((m) => [m, ""])), catalog: { ...muse.catalog, models: { ...muse.catalog.models, [museModels[0]]: { id: museModels[0], source: "discovered", enabled: false } } } };
  const offRows = [offOne];
  const offAuth = (h) => H.effectiveAuth(h, offRows, { harnesses });
  const offModels = [{ ...models[0], accounts: [] }, ...models.slice(1)];
  assert.ok(!M.pickerRows(offModels, three, offRows, offAuth, PR, { harnesses }).some((r) => r.harness === "muse" && r.model.name === museModels[0]));
  // A model a member added to the sign-in by hand ("Add a model"): served, so offered.
  const added = { ...muse, models: { ...muse.models, "glm-5.3": "" } };
  assert.ok(M.couldRun(routedRow("glm-5.3", { from_pill_router: false }), three, [added], (h) => H.effectiveAuth(h, [added], { harnesses }), PR, { harnesses }).includes("muse"));
  // pill-router switched off: its carried row (not pill-router's own) bars Muse Code no more on that count, but the
  // sign-in listed its models and no harness names it, so still not Muse Code's.
  const prOff = { ...PR, enabled: false };
  const carried = routedRow("glm-carried", { from_pill_router: false });
  assert.equal(M.offOwnSignIn("muse", authOf("muse"), carried, rows, prOff), true);
});

test("each harness on its own sign-in with pill-router connected runs only what its account serves", () => {
  const cases = [
    ["claude-code", "claude", "claude", ["claude-opus-5-5"]],
    ["codex", "codex", "codex", ["gpt-6-sol"]],
    ["antigravity", "google-antigravity", "google-antigravity", ["gemini-4-neon"]],
    ["opencode", "opencode", "opencode", ["opencode-zen-1"]],
  ];
  for (const [harness, name, provider, own] of cases) {
    const account = discoveredSignIn(name, provider, own);
    const rows = [account];
    const harnesses = { [harness]: { mode: "account" }, pi: { mode: "pill_router" } };
    const authOf = (h) => H.effectiveAuth(h, rows, { harnesses });
    const PR = PR_ALL(["glm-carried"]);
    const models = [...ownRows(name, own), ...ROUTER_ONLY.map((n) => routedRow(n)), routedRow("glm-carried", { from_pill_router: false })];
    const picked = M.pickerRows(models, [harness, "pi"], rows, authOf, PR, { harnesses });
    assert.deepEqual(picked.filter((r) => r.harness === harness).map((r) => r.model.name), own, harness);
    assert.deepEqual(picked.filter((r) => r.harness === "pi").map((r) => r.model.name).sort(), [...ROUTER_ONLY, "glm-carried"].sort(), harness);
  }
});

test("before its sign-in lists its models, a model named for the harness by a member still runs there", () => {
  const muse = signIn("Muse", "muse", []);
  const harnesses = { muse: { mode: "account" } };
  const authOf = (h) => H.effectiveAuth(h, [muse], { harnesses });
  const named = { ...model("muse-hand", ["muse"]) };
  assert.deepEqual(M.couldRun(named, ["muse"], [muse], authOf, null, { harnesses }), ["muse"]);
  // Listed since, the member's name for Muse Code still stands where nothing else carries it.
  const listed = { ...muse, catalog: { models: {}, discovery: { at: 1, ok: true, found: 0 } } };
  assert.deepEqual(M.couldRun(named, ["muse"], [listed], (h) => H.effectiveAuth(h, [listed], { harnesses }), null, { harnesses }), ["muse"]);
});

test("Fable is Claude's: never offered to Muse Code, Codex, Antigravity or Codex Security, on pill-router or not", () => {
  const PR = PR_ALL();
  const harnesses = { muse: { mode: "pill_router" }, codex: { mode: "pill_router" }, antigravity: { mode: "pill_router" }, "codex-security": { mode: "pill_router" }, opencode: { mode: "pill_router" }, "claude-code": { mode: "pill_router" } };
  const authOf = (h) => H.effectiveAuth(h, [], { harnesses });
  const all = ["muse", "codex", "antigravity", "codex-security", "opencode", "claude-code"];
  const runs = M.couldRun(routedRow("fable"), all, [], authOf, PR, { harnesses });
  for (const h of ["muse", "codex", "antigravity", "codex-security"]) assert.ok(!runs.includes(h), h);
  assert.ok(runs.includes("opencode"));
});

// Muse Code off its own account (the hub's `source_grants`, `pill_router_model_default_for`): what pill-router names it
// for over the Responses API, on a subscription at once, by API key once it is turned on; on an API provider, all it serves.
test("Muse Code on pill-router runs what it is named for, whatever maker's: subscriptions on, API keys off until turned on", () => {
  const wires = ["openai_responses", "openai_chat"];
  const mine = ["muse", "codex", "opencode"];
  const list = [
    { id: "gpt-sub", wires, harnesses: mine, tier_kinds: ["subscription"] },
    { id: "gpt-both", wires, harnesses: mine, tier_kinds: ["api", "subscription"] },
    { id: "gpt-api", wires, harnesses: mine, tier_kinds: ["api"] },
    { id: "gpt-off", wires, harnesses: mine, tier_kinds: ["api"], enabled: false },
    { id: "gpt-chat", wires: ["openai_chat"], harnesses: mine, tier_kinds: ["subscription"] },
    { id: "glm-5.3", wires, harnesses: ["opencode"], tier_kinds: ["subscription"] },
  ];
  const PR = router(list);
  const harnesses = { muse: { mode: "pill_router" }, codex: { mode: "pill_router" }, opencode: { mode: "pill_router" } };
  const authOf = (h) => H.effectiveAuth(h, [], { harnesses });
  const rows = list.map((m) => routedRow(m.id));
  const picked = (h, pr = PR, harness_models = {}) => M.pickerRows(rows, ["muse", "codex", "opencode"], [], authOf, pr, { harnesses, harness_models }).filter((r) => r.harness === h).map((r) => r.model.name);
  const panel = (h, pr = PR, harness_models = {}) => list.map((m) => m.id).filter((id) => M.pillRouterOffers(pr, id, h, { harness_models }));
  assert.deepEqual(picked("muse"), ["gpt-sub", "gpt-both"]);
  assert.deepEqual(picked("codex"), ["gpt-sub", "gpt-both", "gpt-api"], "the default is Muse Code's alone");
  const words = { muse: { pill_router: { "gpt-api": true, "gpt-sub": false } } };
  assert.deepEqual(picked("muse", PR, words), ["gpt-both", "gpt-api"]);
  // No model's tiers said: the member's switch decides.
  const old = router(list.map(({ tier_kinds, ...m }) => m));
  assert.deepEqual(picked("muse", old), ["gpt-sub", "gpt-both", "gpt-api"]);
  // Its page's panel counts what the picker offers.
  for (const [pr, hm] of [[PR, {}], [PR, words], [old, {}]]) for (const h of ["muse", "codex"]) assert.deepEqual(panel(h, pr, hm), picked(h, pr, hm), h);
  // Its Models section lists, off, the one an API key alone serves; never one the member has off, or it is not named for.
  const waits = (h, pr = PR) => rows.filter((r) => M.offByDefault(r, h, [], authOf(h), pr)).map((r) => r.name);
  assert.deepEqual(waits("muse"), ["gpt-api"]);
  assert.deepEqual([waits("codex"), waits("opencode"), waits("muse", old), waits("muse", { ...PR, enabled: false })], [[], [], [], []]);
  // Meta's own on an API key alone is on; another maker's, or one of no maker's family, waits.
  const mixed = [{ id: "muse-spark-1.3", wires, harnesses: mine, tier_kinds: ["api"] }, { id: "gpt-6-mini", wires, harnesses: mine, tier_kinds: ["api"] }, { id: "glm-5.3", wires, harnesses: mine, tier_kinds: ["api"] }, list[0]];
  assert.deepEqual(mixed.filter((m) => M.pillRouterModelDefaultFor(router(mixed), "muse", m)).map((m) => m.id), ["muse-spark-1.3", "gpt-sub"]);
  assert.deepEqual(mixed.filter((m) => M.offByDefault(routedRow(m.id), "muse", [], authOf("muse"), router(mixed))).map((m) => m.id), ["gpt-6-mini", "glm-5.3"]);
  // A row named with space around it is still the one pill-router routes.
  assert.ok(M.offByDefault(routedRow(" gpt-api "), "muse", [], authOf("muse"), PR));
  // On its own account, none of them, pill-router connected or not.
  const own = discoveredSignIn("Muse", "muse", ["muse-spark-1.3"]);
  const onOwn = { muse: { mode: "account" } };
  const all = [...rows, ...ownRows("Muse", ["muse-spark-1.3"])];
  assert.deepEqual(M.pickerRows(all, ["muse"], [own], (h) => H.effectiveAuth(h, [own], { harnesses: onOwn }), PR, { harnesses: onOwn }).map((r) => r.model.name), ["muse-spark-1.3"]);
  assert.ok(!all.some((r) => M.offByDefault(r, "muse", [own], { mode: "account", account: own, explicit: true }, PR)));
});

test("Muse Code on an API provider runs whatever maker's model it serves, unless names leave it out", () => {
  const lab = api("Lab", "openai_compatible", ["muse", "codex"], ["gpt-6-sol", "claude-opus-5-5", "glm-5.3", "for-pi"]);
  const harnesses = { muse: { mode: "api", provider: "Lab" }, codex: { mode: "api", provider: "Lab" } };
  const own = signIn("Muse", "muse", ["muse-spark-1.3"]);
  const rows = [lab, own];
  const authOf = (h) => H.effectiveAuth(h, rows, { harnesses });
  const models = [model("gpt-6-sol"), model("claude-opus-5-5"), model("glm-5.3"), model("for-pi", ["pi"]), model("gpt-6-luna"), { ...model("muse-spark-1.3"), from_harness: "muse" }];
  const picked = (h, harness_models = {}) => M.pickerRows(models, ["muse", "codex"], rows, authOf, null, { harnesses, harness_models }).filter((r) => r.harness === h).map((r) => r.model.name);
  assert.deepEqual(picked("muse"), ["gpt-6-sol", "claude-opus-5-5", "glm-5.3"]);
  assert.deepEqual(picked("codex"), ["gpt-6-sol", "glm-5.3"]);
  assert.deepEqual(picked("muse", { muse: { "api:Lab": { "claude-opus-5-5": false } } }), ["gpt-6-sol", "glm-5.3"]);
});

const namedHarnessesOf = (m) => m.names?.harnesses ?? [];

test("a sign-in's hidden models count only on Codex's, and only while not switched off; Muse Code's hidden image models never", () => {
  const terra = model("gpt-6.1-terra", ["codex"]);
  const keyed = api("router", "openai_compatible", ["opencode"], ["gpt-6.1-terra"], "Router");
  const hiding = (models) => ({ ...signIn("codex", "codex", ["gpt-6-sol"]), catalog: { models, discovery: { at: 1, ok: true, found: 1, hidden: ["gpt-6.1-terra"] } } });
  const off = (rows) => M.offOwnSignIn("codex", H.effectiveAuth("codex", rows, {}), terra, rows, null);
  assert.equal(off([hiding({}), keyed]), false, "hidden: its plan serves it");
  assert.equal(off([hiding({ "gpt-6.1-terra": { id: "gpt-6.1-terra", source: "discovered", enabled: false } }), keyed]), true, "hidden but switched off");
  assert.equal(off([hiding({ "gpt-6.1-terra": { id: "gpt-6.1-terra", source: "discovered", enabled: true } }), keyed]), false, "hidden and on");
  // Muse Code: an image model its sign-in hides, which pill-router carries too.
  const muse = { ...signIn("Muse", "muse", ["muse-spark-1.3"]), catalog: { models: {}, discovery: { at: 1, ok: true, found: 1, hidden: ["muse-image-1.0", "assetgen-2"] } } };
  const rows = [muse];
  const harnesses = { muse: { mode: "account" }, pi: { mode: "pill_router" } };
  const authOf = (h) => H.effectiveAuth(h, rows, { harnesses });
  const PR = router([{ id: "muse-image-1.0", wires: allWires }, { id: "assetgen-2", wires: allWires }]);
  for (const [name, own] of [["muse-image-1.0", true], ["muse-image-1.0", false], ["assetgen-2", true]]) {
    for (const m of [routedRow(name, { from_pill_router: own }), { ...routedRow(name, { from_pill_router: own }), names: { harnesses: [{ harness: "muse", name }], providers: [] } }]) {
      assert.equal(M.offOwnSignIn("muse", authOf("muse"), m, rows, PR), true, `${name} (${own})`);
      const runs = M.couldRun(m, ["muse", "pi"], rows, authOf, PR, { harnesses });
      assert.ok(!runs.includes("muse"), `${name}: ${runs}`);
      // Named for Muse Code alone, Pi is left out by the name; otherwise Pi on pill-router runs it.
      if (!namedHarnessesOf(m).length) assert.ok(runs.includes("pi"), `${name}: ${runs}`);
    }
  }
  assert.equal(M.offOwnSignIn("muse", authOf("muse"), routedRow("muse-spark-1.3", { from_pill_router: false, accounts: ["Muse"] }), rows, PR), false, "its own chat model");
});
