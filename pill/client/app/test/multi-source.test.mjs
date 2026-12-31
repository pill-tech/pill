// OpenCode and Pi on several sources at once, and the AI labs' harnesses on one, with no page and no hub: which sources
// a harness has and what switching one sends (`harness.set_sources`); the picker's rows, one a source, and what a pick
// sends (`source` on a thread's and a role's commands); the models an AI lab's harness is held to; and what Add models
// lists, finds and applies.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";

const [H, M, P, E, T, A] = await loadMany(["settings/harnessAuth", "thread/modelHarnesses", "kit/modelPick", "thread/effortChoice", "thread/handoffHints", "settings/addModels"]);

const api = (name, models, { wire = "openai_compatible", preset = "custom", state = "ok", catalog, discovery } = {}) => ({
  name,
  kind: "key",
  state,
  api: { preset, label: name, wire, harnesses: [], tested: null },
  models: Object.fromEntries(models.map((m) => [m, m])),
  catalog: { models: catalog ?? Object.fromEntries(models.map((m) => [m, { id: m, source: "discovered", enabled: true }])), discovery: discovery ?? { ok: true, found: models.length, at: 1 } },
});
const signIn = (provider, models) => ({ name: provider, kind: "sign_in", provider, state: "ok", credential: "kept", models: Object.fromEntries(models.map((m) => [m, m])), catalog: { models: Object.fromEntries(models.map((m) => [m, { id: m, source: "discovered", enabled: true }])), discovery: { ok: true, found: models.length, at: 1 } } });
const model = (name, more = {}) => ({ name, names: { harnesses: [], providers: [] }, accounts: [], ...more });
const routed = (id, more = {}) => ({ id, wires: ["openai_chat", "openai_responses", "anthropic"], harnesses: [], available: true, enabled: true, ...more });

const own = signIn("opencode", ["zen-one", "claude-sonnet-4-6"]);
const openrouter = api("OpenRouter", ["claude-sonnet-4-6", "kimi-k2"], { preset: "openrouter" });
const lab = api("Lab", ["kimi-k2"]);
const accounts = [own, openrouter, lab];
const pr = { url: "http://127.0.0.1:1", enabled: true, status: { ok: true }, models: { "claude-sonnet-4-6": routed("claude-sonnet-4-6"), "gpt-6-sol": routed("gpt-6-sol") } };
const MODELS = ["zen-one", "claude-sonnet-4-6", "kimi-k2", "gpt-6-sol"].map((n) => model(n));
const routing = (harness_sources, harness_models = {}) => ({ harnesses: { opencode: { mode: "account" }, pi: { mode: "api", provider: "OpenRouter" } }, harness_models, harness_sources });
const all = routing({ opencode: { account: true, pill_router: true, providers: ["OpenRouter", "Lab"] } });
const authOf = (r) => (h) => H.effectiveAuth(h, accounts, r);

test("a harness's sources: those chosen and still there, in the order a turn tries them, else its one auth", () => {
  const modes = (r, h = "opencode") => H.sourceAuths(h, accounts, r, H.effectiveAuth(h, accounts, r)).map((a) => (a.mode === "api" ? a.name : a.mode));
  assert.deepEqual(modes(all), ["account", "pill_router", "OpenRouter", "Lab"]);
  assert.deepEqual(modes(routing({ opencode: { providers: ["gone", "Lab", "Lab"] } })), ["Lab"], "one removed is passed over, one named twice is once");
  assert.deepEqual(modes(routing({ opencode: { providers: ["gone"] } })), ["account"], "none left: its one auth, as the hub reads it");
  assert.deepEqual(modes({ harnesses: { opencode: { mode: "account" } } }), ["account"], "a workspace from before");
  assert.deepEqual(modes(routing({ pi: { account: true, pill_router: true } }), "pi"), ["pill_router"], "Pi has no account, whatever is written");
  assert.equal(H.severalAuths("codex", accounts, routing({ codex: { account: true, pill_router: true } })), null, "an AI lab's harness is on one source, whatever is written");
});

test("one not set up yet is on its account, so its page offers Sign in; Pi is on nothing", () => {
  assert.deepEqual(H.sourcesNow("opencode", [], {}, { mode: "none" }), { account: true, pill_router: false, providers: [] });
  assert.deepEqual(H.sourcesNow("pi", [], {}, { mode: "none" }), { account: false, pill_router: false, providers: [] });
  assert.deepEqual(H.sourcesNow("opencode", accounts, routing({ opencode: { providers: ["Lab"] } }), { mode: "none" }).account, false);
});

test("switching a source sends the whole set, and nothing the hub would refuse", () => {
  const now = H.sourcesNow("opencode", accounts, all, { mode: "none" });
  assert.deepEqual(H.setSourcesArgs("OpenCode", H.withSource(now, "pill_router", false)), { harness: "opencode", account: true, pill_router: false, providers: ["OpenRouter", "Lab"] });
  assert.deepEqual(H.withSource(now, { provider: "OpenRouter" }, true).providers, ["OpenRouter", "Lab"], "on already: its place in the order is kept");
  assert.equal(H.setSourcesArgs("opencode", { account: false, pill_router: false, providers: [] }), null, "never no source at all");
  assert.equal(H.setSourcesArgs("pi", { account: true, pill_router: false, providers: [] }), null, "Pi's account is no source");
  assert.equal(H.setSourcesArgs("pi", { account: true, pill_router: true, providers: [] }).account, false);
  for (const h of H.AI_LAB_HARNESSES) assert.equal(H.setSourcesArgs(h, now), null, `${h} takes one source`);
});

test("pill-router's switch keeps the other sources, and leaves none stranded", () => {
  const s = { account: true, pill_router: true, providers: ["Lab"] };
  assert.deepEqual(H.routerSourceArgs("opencode", s, false, accounts), { harness: "opencode", account: true, pill_router: false, providers: ["Lab"] });
  assert.deepEqual(H.routerSourceArgs("opencode", { account: false, pill_router: true, providers: [] }, false, accounts).account, true, "its only source: back on its account");
  assert.deepEqual(H.routerSourceArgs("pi", { account: false, pill_router: true, providers: [] }, false, accounts).providers, ["Lab"], "Pi goes to a provider");
  assert.equal(H.routerSourceArgs("pi", { account: false, pill_router: true, providers: [] }, false, []), null, "and stays where there is none");
});

test("an API provider picked or added joins the sources there are, and never takes the first one's place", () => {
  const picked = (h, s, p) => H.wayInCommand(h, "api", s, p);
  const only = (...providers) => ({ account: false, pill_router: false, providers });
  for (const h of ["opencode", "pi"]) {
    assert.deepEqual(picked(h, only("X"), "Y"), { name: "harness.set_sources", args: { harness: h, ...only("X", "Y") } }, `${h}: Y beside X`);
    assert.deepEqual(picked(h, only(), "Y").args.providers, ["Y"], `${h}: its first`);
    assert.deepEqual(picked(h, only("X", "Z"), "Z").args.providers, ["X", "Z"], `${h}: on already, its place kept`);
    assert.deepEqual(picked(h, { account: false, pill_router: true, providers: ["X"] }, "Y").args, { harness: h, account: false, pill_router: true, providers: ["X", "Y"] });
  }
});

test("a one-tap way in joins a harness's several sources, and never drops them", () => {
  const s = { account: true, pill_router: false, providers: ["Lab"] };
  assert.deepEqual(H.wayInCommand("opencode", "pill_router", s), { name: "harness.set_sources", args: { harness: "opencode", account: true, pill_router: true, providers: ["Lab"] } });
  assert.deepEqual(H.wayInCommand("opencode", "api", s, "OpenRouter").args, { harness: "opencode", account: true, pill_router: false, providers: ["Lab", "OpenRouter"] });
  assert.deepEqual(H.wayInCommand("codex", "pill_router", undefined), { name: "harness.set_auth", args: { harness: "codex", mode: "pill_router" } });
  assert.equal(H.wayInCommand("pi", "account", undefined), null);
  // It can run while any of its sources can.
  const lapsed = [{ ...own, state: "sign_in" }, lab];
  assert.equal(H.runsNow("opencode", lapsed, routing({ opencode: { account: true, providers: ["Lab"] } }), { mode: "account", account: lapsed[0], explicit: true }, null), true);
  assert.equal(H.runsNow("opencode", lapsed, routing({ opencode: { account: true } }), { mode: "account", account: lapsed[0], explicit: true }, null), false);
});

test("several sources are offered only by a hub that says it takes them, and move the key its answer is kept by", () => {
  assert.equal(H.harnessSourcesTaken([{ commands: [{ name: "harness.set_auth" }] }]), false);
  assert.equal(H.harnessSourcesTaken([{ commands: [{ name: "harness.set_sources" }] }]), true);
  assert.equal(H.harnessSourcesTaken(null), false);
  assert.notEqual(H.authKey(accounts, all), H.authKey(accounts, routing({ opencode: { account: true } })));
  assert.equal(H.authKey(accounts, { harnesses: {} }), JSON.stringify([JSON.parse(H.authKey(accounts, { harnesses: {} }))[0], {}]), "a workspace on none keeps the key it had");
});

test("where the hub does not offer the part, what the workspace holds of several sources is not read, and nothing of it is drawn or sent", async () => {
  const [S] = await loadMany(["settings/sourcesOn"], { "./sync": "const status = () => globalThis.__sourcesStatus;" });
  globalThis.__sourcesStatus = { features: ["app_version"] };
  assert.equal(S.sourcesOn(), false);
  assert.deepEqual(S.routingRead({ harnesses: { opencode: 1 }, harness_sources: { opencode: 2 } }), { harnesses: { opencode: 1 } });
  const plain = { harnesses: {} };
  assert.equal(S.routingRead(plain), plain, "the same object where there is nothing to leave out");
  assert.equal(S.routingRead(undefined), null);
  globalThis.__sourcesStatus = { features: ["feat:multi_source_harnesses"] };
  assert.equal(S.sourcesOn(), true);
  assert.equal(S.routingRead(all), all);
  // With nothing of `harness_sources` read, each harness is one row a model, on its one auth.
  assert.ok(M.pickerRows(MODELS, ["opencode"], accounts, authOf(all), pr, S.routingRead(all, false)).every((r) => !r.source));
  const source = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");
  assert.match(source("settings/Harnesses.tsx"), /const sourcesOffered = createMemo\(\(\) => sourcesOn\(\) && harnessSourcesTaken\(settings\(\)\)\);/);
  assert.match(source("settings/PillRouter.tsx"), /const byApi = createMemo\(\(\) => \(props\.several \? routerApiEntries\(/, "pill-router's Add models");
  // Every screen that reads them reads them through the gate.
  for (const path of ["settings/Harnesses.tsx", "onboarding/live.ts", "home/GettingStartedCard.tsx", "thread/pickerData.ts", "settings/accountsRead.ts", "settings/Dictation.tsx", "thread/Composer.tsx"]) {
    assert.match(source(path), /routingRead\(/, path);
  }
  // Whatever weighs a model by its routing is handed the one read through it.
  for (const path of ["settings/Dictation.tsx", "thread/Composer.tsx"]) assert.equal((source(path).match(/\?\.routing\b/g) ?? []).length, 1, `${path} reads it past the gate`);
});

test("the picker has a row for each source that runs a model, and the row says which", () => {
  const rows = M.pickerRows(MODELS, ["opencode"], accounts, authOf(all), pr, all);
  assert.deepEqual(
    rows.map((r) => [r.model.name, r.way.source, !!r.doubled]),
    [
      ["zen-one", "account", false],
      ["claude-sonnet-4-6", "account", true],
      ["claude-sonnet-4-6", "pill_router", true],
      ["claude-sonnet-4-6", "api:OpenRouter", true],
      ["kimi-k2", "api:OpenRouter", true],
      ["kimi-k2", "api:Lab", true],
      ["gpt-6-sol", "pill_router", false],
    ],
  );
  const faced = M.faceRows(rows, accounts, authOf(all), () => "", new Map(), pr, all);
  assert.deepEqual(faced.slice(1, 4).map((r) => r.face.provider), ["Account", "pill-router", "OpenRouter"]);
  assert.equal(new Set(faced.map((r) => r.key)).size, faced.length, "no two rows share a key");
  assert.deepEqual(M.splitKey(faced[1].key), ["opencode", "claude-sonnet-4-6"]);
  assert.equal(M.faceRows(rows, accounts, authOf(all), () => "", new Map(faced.map((r) => [r.key, r])), pr, all)[1], faced[1], "a row unchanged is the same object");
  // The harness's own word is held on each source alone.
  const off = routing(all.harness_sources, { opencode: { pill_router: { "claude-sonnet-4-6": false } } });
  assert.deepEqual(M.pickerRows([MODELS[1]], ["opencode"], accounts, authOf(off), pr, off).map((r) => r.way.source), ["account", "api:OpenRouter"]);
  // A source switched off runs nothing, and the rest go on.
  const dark = [own, { ...openrouter, state: "off" }, lab];
  assert.deepEqual(M.pickerRows([MODELS[1]], ["opencode"], dark, authOf(all), pr, all).map((r) => r.way.source), ["account", "pill_router"]);
});

test("two keys of one label are told apart, in the picker and in Add models", () => {
  const two = ["Work", "Home"].map((n) => ({ ...api(n, ["m"], { preset: "openrouter" }), api: { preset: "openrouter", label: "OpenRouter", wire: "openai_compatible", harnesses: [], tested: null } }));
  const r = routing({ opencode: { providers: ["Work", "Home"] } });
  const rows = M.faceRows(M.pickerRows([model("m")], ["opencode"], two, authOf(r), null, r), two, authOf(r), () => "", new Map(), null, r);
  assert.deepEqual(rows.map((x) => x.face.provider), ["OpenRouter (Work)", "OpenRouter (Home)"]);
  assert.deepEqual(A.harnessEntries({ harness: "opencode", auths: H.sourceAuths("opencode", two, r, { mode: "none" }), models: [], accounts: two, pillRouter: null, routing: r }).map((e) => e.from), ["OpenRouter (Work)", "OpenRouter (Home)"]);
});

test("a workspace on one source draws the rows, keys and values it always did", () => {
  const one = { harnesses: { opencode: { mode: "api", provider: "OpenRouter" } } };
  const rows = M.pickerRows(MODELS, ["opencode"], accounts, authOf(one), pr, one);
  assert.deepEqual(rows, [{ harness: "opencode", model: MODELS[1] }, { harness: "opencode", model: MODELS[2] }]);
  assert.equal(M.faceRows(rows, accounts, authOf(one), () => "", new Map(), pr, one)[0].key, "opencode\u0001claude-sonnet-4-6");
  assert.deepEqual(P.readValue({ model: "m", harness: "h" }), { model: "m", harness: "h", effort: null });
  assert.deepEqual(M.couldRun(MODELS[1], ["opencode"], accounts, authOf(all), pr, all), ["opencode"], "a harness is named once, however many of its sources run it");
});

const ROWS = [
  { harness: "opencode", model: "s", provider: "Account", source: "account", doubled: true, efforts: ["low"] },
  { harness: "opencode", model: "s", provider: "OpenRouter", source: "api:OpenRouter", doubled: true, efforts: ["low"] },
  { harness: "pi", model: "s", provider: "Lab", source: "api:Lab" },
  { harness: "codex", model: "t" },
];

test("a value stands on its source's row; with none, or one gone, on the first, as its turn runs", () => {
  const index = P.indexRows(ROWS);
  for (const at of [(v) => P.rowOf(ROWS, v), (v) => P.rowIn(index, v)]) {
    assert.equal(at({ model: "s", harness: "opencode", effort: null, source: "api:OpenRouter" }), ROWS[1]);
    assert.equal(at({ model: "s", harness: "opencode", effort: null }), ROWS[0]);
    assert.equal(at({ model: "s", harness: "opencode", effort: null, source: "api:gone" }), ROWS[0]);
    assert.equal(at({ model: "s", harness: null, effort: null }), ROWS[0]);
  }
  assert.equal(P.sameValue({ model: "s", harness: "h", effort: null, source: "account" }, { model: "s", harness: "h", effort: null }), false);
  assert.equal(P.sameValue({ model: "s", harness: "h", effort: null, source: null }, { model: "s", harness: "h", effort: null }), true);
  assert.equal(P.pickRow(ROWS[1], null).source, "api:OpenRouter");
  assert.equal("source" in P.pickRow(ROWS[3], null), false);
});

test("two sources of one harness are no second harness; a star is the model's; a screen with no source has one row", () => {
  assert.deepEqual(P.twinsOf(ROWS, "s", ROWS[1]), [ROWS[1], ROWS[2]]);
  assert.equal(P.showsDock([ROWS[0], ROWS[1]].map((r) => ({ ...r, efforts: [] })), { ...ROWS[0], efforts: [] }), false);
  assert.notEqual(P.pickKey(ROWS[0]), P.pickKey(ROWS[1]));
  assert.equal(P.pickKey(ROWS[3]), P.favKey("codex", "t"));
  assert.deepEqual(P.oneSource(ROWS), [ROWS[0], ROWS[2], ROWS[3]]);
  assert.equal(P.chipFaceOf(ROWS[1], { model: "s", harness: "opencode", effort: null }).source, "OpenRouter");
  assert.equal(P.chipFaceOf(ROWS[1], { model: "s", harness: "opencode", effort: null }).label, "Model: s, OpenRouter");
  assert.equal(P.chipFaceOf(ROWS[2], { model: "s", harness: "pi", effort: null }).source, "", "one source runs it: the chip needs no word");
  assert.equal(P.chipFaceOf(ROWS[1], { model: "s", harness: "opencode", effort: null }, undefined, undefined, true, false).source, "");
});

test("a source goes with the model it was picked for: new threads, handoffs and roles", () => {
  const at = (model, harness, source, place = null) => ({ model, harness, effort: null, place, ...(source ? { source } : {}) });
  assert.deepEqual(E.createdOn(at("s", "opencode", "pill_router"), true, false), { model: "s", harness: "opencode", source: "pill_router" });
  assert.deepEqual(E.createdOn(at("s", "opencode", "pill_router"), false, false), {});
  const was = at("s", "opencode", "account");
  assert.deepEqual(E.handoffOf("t", at("s", "opencode", "pill_router"), was, false), { thread: "t", source: "pill_router" }, "the source alone");
  assert.equal(E.handoffOf("t", at("s", "opencode"), was, false), null, "a value that says no source clears none");
  assert.deepEqual(E.handoffOf("t", at("k", "opencode", "api:Lab"), was, false), { thread: "t", model: "k", harness: "opencode", source: "api:Lab" });
  assert.deepEqual(E.handoffOf("t", at("t", "codex"), was, false), { thread: "t", model: "t", harness: "codex" }, "the hub drops the old one itself");
  assert.equal(E.handoffOf("t", at("s", "opencode", "pill_router"), was, true), null, "in a project they are Hive's");
});

test("only a source the member picked is said: an effort, a speed or a place changed says nothing of it", () => {
  const at = (over = {}) => ({ model: "s", harness: "opencode", effort: null, place: null, source: "api:OpenRouter", ...over });
  const was = at();
  for (const [what, now, says] of [
    ["effort", { effort: "high" }, { effort: "high" }],
    ["speed", { speed: "fast" }, { speed: "fast" }],
    ["place", { place: "plc_1" }, { place: "plc_1" }],
  ]) {
    assert.deepEqual(E.handoffOf("t", at(now), was, false), { thread: "t", ...says }, `${what}, offered`);
    // Not offered, neither the value nor the thread's target names one.
    assert.deepEqual(E.handoffOf("t", { ...at(now), source: undefined }, { ...was, source: undefined }, false), { thread: "t", ...says }, `${what}, not offered`);
    assert.deepEqual(E.handoffOf("t", { ...at(now), source: undefined }, was, false), { thread: "t", ...says }, `${what}, never a clearing`);
  }
  assert.equal(E.handoffOf("t", at(), was, false), null, "pressed again");
  // A role's: the same rule, by the role's own row.
  const role = { model: "s", harness: "OpenCode", source: "api:Gone" };
  const said = (over) => E.sourceSaid({ model: "s", harness: "opencode", source: "api:Gone", ...over }, role);
  assert.equal(said({}), undefined, "one since switched off is never sent again");
  assert.equal(said({ source: null }), undefined);
  assert.equal(said({ source: "account" }), "account");
  assert.equal(said({ model: "k" }), "api:Gone", "with another model the hub drops it, so it is said");
  assert.equal(said({ model: "k", harness: "codex", source: null }), undefined);
});

test("a chosen row keeps the value's own source; the chip and its row are that source's", () => {
  const rows = ["account", "pill_router", "api:OpenRouter"].map((source, i) => ({ harness: "opencode", harnessName: "OpenCode", model: "s", name: "S", provider: ["Account", "pill-router", "OpenRouter"][i], source, doubled: true }));
  const index = P.indexRows(rows);
  const on = (source) => ({ model: "s", harness: "opencode", effort: null, source });
  assert.equal(P.rowIn(index, on("api:OpenRouter")), rows[2]);
  assert.equal(P.chipFaceOf(P.rowIn(index, on("api:OpenRouter")), on("api:OpenRouter")).source, "OpenRouter");
  assert.equal(P.rowIn(index, on("api:Gone")), rows[0], "one switched off: the first that runs it stands in");
  const kit = readFileSync(new URL("../src/kit/ModelPicker.tsx", import.meta.url), "utf8");
  assert.match(kit, /const sourceOf = \(r: PickRow\): string \| null => \(r === cur\(\) \? \(v\(\)\.source \?\? null\) : \(r\.source \?\? null\)\);/);
});

test("the source reaches every picker that may change one, and only where several are offered", () => {
  const source = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");
  for (const [path, n] of [["thread/Composer.tsx", 1], ["roles/Roles.tsx", 2], ["roles/controls.tsx", 1], ["roles/AddRole.tsx", 1], ["project/NewProject.tsx", 1]]) {
    const all = [...source(path).matchAll(/\ballowSource\b(=\{[^}]*\})?/g)].map((m) => m[1]);
    assert.deepEqual(all, Array(n).fill("={sourcesOn()}"), path);
  }
  const composer = source("thread/Composer.tsx");
  assert.match(composer, /const source = !sourcesOn\(\) \? "" :/, "the thread's own is not read either");
  assert.match(composer, /\.\.\.on\(s \? s\.source : own\.source\),/, "what is staged, else what it runs on");
  // A new project's roles take it with their model, before Hive's first turn.
  const made = source("project/NewProject.tsx");
  assert.match(made, /\.\.\.\(c\.source && sourcesOn\(\) \? \{ source: c\.source \} : \{\}\)/);
  assert.doesNotMatch(made, /pendingSources/);
});

test("a turn gets in by the source picked where that runs the model, else by the first that does", () => {
  const on = (m, source) => { const a = M.authOn(MODELS.find((x) => x.name === m), "opencode", source, accounts, authOf(all)("opencode"), pr, all); return a.mode === "api" ? a.name : a.mode; };
  assert.equal(on("claude-sonnet-4-6", "api:OpenRouter"), "OpenRouter");
  assert.equal(on("claude-sonnet-4-6", null), "account");
  assert.equal(on("gpt-6-sol", "api:OpenRouter"), "pill_router", "a pin that does not serve it is passed over");
  const one = { harnesses: { opencode: { mode: "pill_router" } } };
  const auth = authOf(one)("opencode");
  assert.equal(M.authOn(MODELS[1], "opencode", "account", accounts, auth, pr, one), auth, "on one source, its one auth");
});

test("a source picked under a running turn waits: a queued message cannot carry it", () => {
  const running = { harness: "opencode", model: "s", effort: null, source: "account" };
  const pick = { ...running, source: "pill_router" };
  assert.equal(T.sameTarget(running, pick), false);
  assert.equal(T.steersInto(pick, running), false);
  assert.equal("source" in (T.stampOf(pick, running, running) ?? {}), false);
  assert.equal(T.sourceWaits(pick, running), true);
  assert.equal(T.sourceWaits(running, running), false);
  assert.equal(T.sourceWaits({ harness: "codex", model: "t", effort: null }, running), false);
  assert.equal(T.applied(running, { effort: "high" }).source, "account");
  assert.equal(T.applied(running, { model: "k" }).source, undefined);
});

test("an AI lab's harness off its own account is held to the models it lists itself", () => {
  const sees = (h, auth, as, ms = MODELS, r = pr) => ms.filter(M.nativeBound(h, auth, ms, as, r)).map((m) => m.name);
  const claude = signIn("claude", ["claude-sonnet-4-6"]);
  const router = { mode: "pill_router", explicit: true };
  const many = [model("claude-sonnet-4-6"), model("claude-odd"), model("claude-listed", { listed_by: ["claude-code"] })];
  assert.deepEqual(sees("claude-code", router, [claude], many), ["claude-sonnet-4-6", "claude-listed"]);
  assert.deepEqual(sees("claude-code", { mode: "account", account: claude, explicit: true }, [claude], many).length, 3, "its account says what it runs");
  assert.deepEqual(sees("claude-code", router, [], [model("claude-odd")]), ["claude-odd"], "no list yet: nothing is bound");
  assert.deepEqual(sees("opencode", router, [claude], many).length, 3);
  assert.deepEqual(sees("antigravity", router, [signIn("google-antigravity", ["x"])], many).length, 3, "leased: its broker says");
  const codex = signIn("codex", ["gpt-6-sol"]);
  assert.deepEqual(sees("codex-security", router, [codex], [model("gpt-6-sol"), model("gpt-odd")]), ["gpt-6-sol"], "Codex's list is Codex Security's");
  const alias = { ...pr, models: { "gpt-odd": routed("gpt-odd", { aliases: ["gpt-6-sol"] }) } };
  assert.deepEqual(sees("codex", router, [codex], [model("gpt-odd")], alias), ["gpt-odd"], "by an alias pill-router routes it by");
  const served = api("P", ["gpt-named"]);
  served.models["gpt-named"] = "gpt-6-sol";
  assert.deepEqual(sees("codex", { mode: "api", provider: served, name: "P", explicit: true }, [codex, served], [model("gpt-named")]), ["gpt-named"], "by the id it is served as");
  const muse = signIn("muse", ["muse-spark-1.3"]);
  for (const auth of [router, { mode: "api", provider: served, name: "P", explicit: true }]) assert.deepEqual(sees("muse", auth, [muse, served], [model("gpt-6-sol"), model("muse-spark-1.3")]), ["gpt-6-sol", "muse-spark-1.3"], "Muse Code's bounds nothing off its account");
});

test("where pill-router serves a model from: its word alone, and one left off is none", () => {
  assert.deepEqual(H.tierKinds({ tier_kinds: ["subscription", "api", "api", "odd"] }), ["subscription", "api"]);
  const old = { input: { tiers: [{ kind: "api" }, { kind: "subscription" }] } };
  assert.deepEqual(H.tierKinds({ ...old, tier_kinds: [] }), []);
  assert.deepEqual(H.tierKinds(old), [], "the hub leaves an empty word off the row");
  // Every model's is empty: its input's tiers, which name ones no longer set up, put none in Add models.
  const bare = { models: { a: routed("a", old), b: routed("b", old) } };
  assert.deepEqual(A.routerApiEntries(bare, []), []);
});

const entriesOf = (r = all, as = accounts) => A.harnessEntries({ harness: "opencode", auths: H.sourceAuths("opencode", as, r, { mode: "none" }), models: MODELS, accounts: as, pillRouter: pr, routing: r });

test("Add models lists every source's models, each on as the harness has it there", () => {
  const got = entriesOf(routing(all.harness_sources, { opencode: { pill_router: { "gpt-6-sol": false } } }));
  assert.deepEqual(got.map((e) => `${e.from}/${e.model}/${e.on}`), ["Account/claude-sonnet-4-6/true", "Account/zen-one/true", "pill-router/claude-sonnet-4-6/true", "pill-router/gpt-6-sol/false", "OpenRouter/claude-sonnet-4-6/true", "OpenRouter/kimi-k2/true", "Lab/kimi-k2/true"]);
  // One the hub would refuse for OpenCode would fail the whole batch: never listed.
  const named = MODELS.map((m) => (m.name === "kimi-k2" ? model("kimi-k2", { names: { harnesses: [{ harness: "codex", name: "kimi-k2" }] } }) : m));
  assert.equal(A.harnessEntries({ harness: "opencode", auths: H.sourceAuths("opencode", accounts, all, { mode: "none" }), models: named, accounts, pillRouter: pr, routing: all }).some((e) => e.model === "kimi-k2"), false);
  const caps = { caps: { supports_tools: true, supports_vision: true, supports_reasoning: true, context_window: 200000 } };
  const rich = api("Rich", [], { catalog: { m: { id: "m", source: "discovered", enabled: false, ...caps } } });
  const [m] = entriesOf(routing({ opencode: { providers: ["Rich"] } }), [rich]);
  assert.deepEqual([m.origins, m.caps, m.context, m.on], [["API"], ["Reasoning", "Tools", "Vision"], "200K", false]);
});

test("a model switched off keeps its place among a harness's models, while Add models lists those on first", () => {
  const names = (rows) => rows.map((e) => e.model);
  const on = (r) => entriesOf(r).filter((e) => e.source === "pill_router");
  const [before, after] = [on(all), on(routing(all.harness_sources, { opencode: { pill_router: { "claude-sonnet-4-6": false } } }))];
  assert.deepEqual(names(before), ["claude-sonnet-4-6", "gpt-6-sol"]);
  assert.deepEqual(names(after), ["gpt-6-sol", "claude-sonnet-4-6"], "Add models: on first");
  assert.deepEqual(names([...after].sort(A.byName)), names(before), "the harness's page: where it was");
  // What the page sorts by: each source's rows, by name alone.
  assert.match(readFileSync(new URL("../src/settings/MultiSource.tsx", import.meta.url), "utf8"), /for \(const g of by\.values\(\)\) g\.rows\.sort\(byName\);/);
});

test("pill-router's Add models holds what it serves by API key alone", () => {
  const router = { models: { a: routed("a", { tier_kinds: ["api"], efforts: ["low"], http_tools_supported: true }), b: routed("b", { tier_kinds: ["subscription", "api"], available: false }), c: routed("c", { tier_kinds: ["subscription"] }), d: routed("d", { input: { modalities: ["image"], tiers: [{ kind: "api" }] } }) } };
  const got = A.routerApiEntries(router, []);
  assert.deepEqual(got.map((e) => [e.model, e.origins.join("+"), e.available]), [["a", "API", true], ["b", "Subscription+API", false]]);
  assert.deepEqual(A.filtersOf(got, "ability").map((f) => `${f.name} ${f.n}`), ["All API 2", "Available 1", "Reasoning 1", "Tools 1"]);
  assert.deepEqual(A.applyCommands(got, new Map([[got[0].key, false], [got[1].key, true]]), null), [{ name: "pill_router.set_model", args: { model: "a", enabled: false } }], "a tick put back is no change");
});

test("Muse Code has models to add on pill-router only where it routes one Muse Code may run", () => {
  const wires = ["openai_responses"];
  const has = (...models) => ({ ...pr, models: Object.fromEntries(models.map((m) => [m.id, m])) });
  const ids = (p) => A.routedTo("muse", p).map((m) => m.id);
  const older = has(routed("gpt-6-sol"), routed("claude-sonnet-4-6"));
  const chat = has(routed("gpt-6-sol", { harnesses: ["muse"], wires: ["openai_chat"] }), routed("glm-5.3", { harnesses: ["opencode"], wires }));
  for (const none of [older, chat, has(), null]) {
    assert.deepEqual(ids(none), [], "nothing to add, so no button");
    assert.deepEqual(A.harnessEntries({ harness: "muse", auths: [{ mode: "pill_router" }], models: MODELS, accounts: [], pillRouter: none, routing: {} }), [], "as the sheet lists");
  }
  const some = has(routed("gpt-6-sol", { harnesses: ["muse"], wires, enabled: false }), routed("muse-spark-1.3", { wires }));
  assert.deepEqual(ids(some), ["gpt-6-sol", "muse-spark-1.3"], "one switched off there may still be turned on");
});

test("how a routed model is paid for is its tiers', in words of its own", () => {
  assert.deepEqual([["subscription", "api"], ["API", "api"], ["other"], undefined].map((tier_kinds) => A.originsOf(routed("m", { tier_kinds }))), [["Subscription", "API"], ["API"], [], []]);
});

test("Add models finds by every word, whole before near, across name, source and ability", () => {
  const got = entriesOf();
  assert.deepEqual(A.filtersOf(got, "source").map((f) => `${f.name} ${f.n}`), ["All 7", "Account 2", "pill-router 2", "OpenRouter 2", "Lab 1"]);
  const find = (q, f = "all") => A.shownEntries(got, f, q).map((e) => `${e.from}/${e.model}`);
  assert.deepEqual(find("sonnet router"), ["pill-router/claude-sonnet-4-6", "OpenRouter/claude-sonnet-4-6"]);
  assert.deepEqual(find("subscription"), ["Account/claude-sonnet-4-6", "Account/zen-one"]);
  assert.deepEqual(find("snt46", "source:account"), ["Account/claude-sonnet-4-6"]);
  assert.deepEqual(find("KIMI", "source:api:Lab"), ["Lab/kimi-k2"]);
  assert.deepEqual(find("qqq"), []);
});

test("Apply sends each source its own batch, only what changed, at most what the hub takes at once", () => {
  const got = entriesOf();
  let draft = A.withTicks(got, new Map(), got.filter((e) => e.model === "kimi-k2").map((e) => [e.key, false]));
  assert.deepEqual(A.applyCommands(got, draft, "OpenCode"), [
    { name: "harness.set_models", args: { harness: "opencode", source: "api:OpenRouter", models: { "kimi-k2": false } } },
    { name: "harness.set_models", args: { harness: "opencode", source: "api:Lab", models: { "kimi-k2": false } } },
  ]);
  draft = A.withTicks(got, draft, got.map((e) => [e.key, true]));
  assert.equal(draft.size, 0, "ticked back: nothing to send");
  const many = Array.from({ length: 1100 }, (_, i) => ({ ...got[0], key: A.entryKey("account", `m${i}`), model: `m${i}`, on: false }));
  const sent = A.applyCommands(many, A.withTicks(many, new Map(), many.map((e) => [e.key, true])), "opencode");
  assert.deepEqual(sent.map((c) => Object.keys(c.args.models).length), [500, 500, 100]);
});

test("a model named by hand that its provider has already is left as it is there", () => {
  const p = { catalog: { models: { a: { enabled: true }, b: { enabled: false } } }, models: { c: "c" } };
  assert.deepEqual(["a", "b", "c", "d", "toString"].map((m) => A.hasModel(p, m)), [true, true, true, false, false]);
  assert.equal(A.hasModel({}, "a"), false);
  const sheet = readFileSync(new URL("../src/settings/AddModelsModal.tsx", import.meta.url), "utf8");
  assert.match(sheet, /if \(!had && !\(await act\("account\.set_model"/);
  assert.match(sheet, /const places = createMemo\(\(\) => \(isOpen\(\), new Map/, "a new order each time it opens, before its rows are read");
  assert.match(sheet, /if \(!sending\) props\.onClose\(\);/, "never closed over a batch on its way");
  assert.match(sheet, /canDrag=\{\(\) => !sending\}/, "nor dragged away");
});

test("Add models draws its tick, never a box's ring, and every length it names is set", () => {
  const css = readFileSync(new URL("../src/design/add-models.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(css, /box-shadow|\bborder: 1px|\binset 0/, "no ring, box line or shadow of its own");
  assert.match(css, /\.am-ck \{[^}]*color: var\(--u-text-2\)/, "an unticked row is an open circle in the second colour");
  assert.match(css, /\.am-ck::before \{\s*background: radial-gradient\(closest-side, transparent [^;]*currentColor/, "open: the row shows through it");
  assert.match(css, /@media \(forced-colors: active\) \{\s*\.am-ck \{\s*forced-color-adjust: none;\s*color: CanvasText;\s*\}\s*\.am-row\[aria-selected="true"\] > \.am-ck \{\s*color: Highlight;\s*\}\s*\.am-ck > \.u-ic \{\s*color: HighlightText;/);
  assert.match(readFileSync(new URL("../src/settings/AddModelsModal.tsx", import.meta.url), "utf8"), /<span class="am-ck" aria-hidden="true">\s*<Ic i="i-check" class="u-ic" \/>/, "its check is the sprite's");
  assert.match(css, /html\[data-u-at="phone"\] \.u-set-col :is\(\.ms-models, \.pr-models\) > \.u-set-head-act ~ \.u-set-bar \{\s*margin-top: 0;/, "the count between the button and the search leaves one gap, not two");
  for (const [, own] of css.matchAll(/var\((--am-[\w-]+)/g)) assert.match(css, new RegExp(`${own}:`), `${own} is set in the sheet that reads it`);
});

test("Custom ID is for a custom provider whose models were not found, and nothing else", () => {
  const blind = api("Blind", [], { discovery: { ok: false, found: 0, at: 1 } });
  const names = (as) => A.customIdProviders(as.map((p) => (p.kind === "key" ? { mode: "api", provider: p, name: p.name, explicit: true } : { mode: "account", account: p, explicit: true }))).map((p) => p.name);
  assert.deepEqual(names([own, openrouter, lab, blind]), ["Blind"]);
  assert.deepEqual(names([{ ...openrouter, catalog: { models: {}, discovery: null } }]), [], "a preset's models are the hub's to find");
});
