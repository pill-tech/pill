// The unified model picker cut over (spec 5.4; waves/active #12933), with no page: every screen's `thread/Picker.tsx`
// mounts the kit's `ModelPicker`, the catalogue is worked out once for every picker on the screen (`pickRows.ts`,
// `makeCatalogue`), a shut chip finds its row through lookups, a change of model keeps where it runs and a change of
// where it runs keeps the model, and the open picker does no rows-times-rows work (the tab stop and the stars).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

// Node resolves solid-js to its server build, which keeps no memo: the catalogue's tests need the browser's.
const require = createRequire(import.meta.url);
const solidUrl = pathToFileURL(join(dirname(require.resolve("solid-js/package.json")), "dist/solid.js")).href;
const solid = await import(solidUrl);
const { createRoot, createSignal, flush } = solid;

const pick = await load("kit/modelPick");
const R = await load("thread/pickRows", { "solid-js": `import { createMemo } from ${JSON.stringify(solidUrl)};` });

const HARNESSES = ["claude-code", "codex", "opencode", "pi", "antigravity", "muse"];
/** A provider that is on and serves every model named: every harness runs on it (`api`). */
const provider = (names) => ({ name: "Provider", state: "on", kind: "api", models: Object.fromEntries(names.map((n) => [n, n])) });
const model = (name, efforts = ["low", "medium", "high"], extra = {}) => ({ name, efforts, names: { harnesses: HARNESSES.map((h) => ({ harness: h, name })) }, accounts: [], ...extra });
const apiAuth = (p) => () => ({ mode: "api", provider: p, account: null });

/** A realistic catalogue: `per` models under each of the six harnesses; `later`, models its provider serves too, added later. */
function catalogue(per, later = []) {
  const names = Array.from({ length: per }, (_, i) => `model-${String(i).padStart(3, "0")}`);
  const models = names.map((n, i) => model(n, i % 3 === 0 ? [] : ["low", "medium", "high", "xhigh"]));
  const p = provider([...names, ...later]);
  return { models, accounts: [p], authOf: apiAuth(p), added: HARNESSES };
}

const naiveRowOf = (rows, v) => (v?.model ? (rows.find((r) => r.model === v.model && (!v.harness || r.harness === v.harness)) ?? null) : null);

// ---- the kit's lookups and its one-pass helpers ------------------------------------------------------------------

const ROWS = [
  { harness: "claude-code", harnessName: "Claude", model: "north-large", name: "north-large", efforts: ["low", "high"] },
  { harness: "claude-code", harnessName: "Claude", model: "north-small", name: "north-small" },
  { harness: "codex", harnessName: "ChatGPT", model: "terra", name: "terra", efforts: ["low", "high"], state: "Limited" },
  { harness: "opencode", harnessName: "OpenCode", model: "north-large", name: "north-large", provider: "OpenRouter", state: "Sign in again" },
];

test("a shut chip's row through the lookups is the row a walk finds, for every value", () => {
  const index = pick.indexRows(ROWS);
  const values = [
    { model: "north-large", harness: "opencode", effort: null },
    { model: "north-large", harness: null, effort: "high" },
    { model: "north-large", harness: "codex", effort: null },
    { model: "gone", harness: null, effort: null },
    { model: null, harness: null, effort: null },
    { model: "terra", harness: "codex", effort: "low" },
  ];
  for (const v of values) assert.equal(pick.rowIn(index, v), naiveRowOf(ROWS, v), JSON.stringify(v));
  // The chip's face is the same either way.
  for (const v of values) assert.deepEqual(pick.chipFaceOf(pick.rowIn(index, v), v, "Auto"), pick.chipFace(ROWS, v, "Auto"));
});

test("the box's size, the dock and the strip read every row once, and answer as the walks did", () => {
  const naiveAnyDock = (rows) => rows.some((r) => (r.efforts?.length ?? 0) > 0 || rows.filter((x) => x.model === r.model).length > 1);
  const naiveMost = (rows, favs, clear) => Math.max(3, favs, ...[...new Set(rows.map((r) => r.harness))].map((h) => rows.filter((r) => r.harness === h).length)) + (clear ? 1 : 0);
  const cases = [ROWS, ROWS.slice(1, 2), [ROWS[1], { ...ROWS[1], harness: "codex", harnessName: "ChatGPT" }], [], ROWS.map((r) => ({ ...r, efforts: [] }))];
  for (const rows of cases) {
    assert.equal(pick.anyDock(rows), naiveAnyDock(rows), JSON.stringify(rows));
    assert.equal(pick.mostRows(rows, 2, true), naiveMost(rows, 2, true));
  }
  assert.deepEqual(
    pick.harnessesOf(ROWS).map((x) => [x.id, x.name]),
    [
      ["claude-code", "Claude"],
      ["codex", "ChatGPT"],
      ["opencode", "OpenCode"],
    ],
  );
});

test("the list's one tab stop: the row last focused, else the chosen one, else the first that picks none, else the first", () => {
  const keys = new Set(["a", "b", "c"]);
  assert.equal(pick.tabStopOf(keys, "a", "b", "c", false), "b", "the row last focused, while shown");
  assert.equal(pick.tabStopOf(keys, "a", "z", "c", false), "c", "a stop no longer shown gives way to the chosen row");
  assert.equal(pick.tabStopOf(keys, "a", null, "z", true), "", "the first row that picks none, while nothing is typed");
  assert.equal(pick.tabStopOf(keys, "a", "", null, true), "", "it was focused, and still shows");
  assert.equal(pick.tabStopOf(keys, "a", "", null, false), "a", "typed: it is gone, so the first row");
  assert.equal(pick.tabStopOf(new Set(), null, null, null, false), null);
});

// ---- the catalogue: once for every picker ------------------------------------------------------------------------

test("a row in the kit's shape: the harness's name, the provider where it shows one, the efforts and the state", () => {
  const faced = [
    { key: "opencode\u0001m", harness: "opencode", model: { name: "m", efforts: ["low", "", null, "high"] }, name: "m", lower: "m", face: { harness: "opencode", name: "OpenCode", provider: "OpenRouter" }, state: "Limited" },
    { key: "claude-code\u0001n", harness: "claude-code", model: { name: "n" }, name: "n", lower: "n", face: { harness: "claude-code", name: "Claude", provider: null }, state: "" },
  ];
  const out = R.kitRows(faced, new Map());
  assert.deepEqual(out, [
    { harness: "opencode", harnessName: "OpenCode", model: "m", name: "m", provider: "OpenRouter", efforts: ["low", "high"], state: "Limited" },
    { harness: "claude-code", harnessName: "Claude", model: "n", name: "n" },
  ]);
  // A row that did not change maps to the very same kit row.
  const again = R.kitRows(faced, new Map(faced.map((r, i) => [r, out[i]])));
  assert.equal(again[0], out[0]);
  assert.equal(again[1], out[1]);
});

test("the catalogue is worked out once for a dozen pickers, again once per change, and a row that held is the same object", () => {
  const c = catalogue(20, ["model-new"]);
  createRoot((dispose) => {
    const [models, setModels] = createSignal(c.models);
    const cat = R.makeCatalogue({ models, added: () => c.added, accounts: () => c.accounts, authOf: c.authOf, pillRouter: () => null });
    // Settings: twelve pickers, each reading the rows (open) and the lookups (shut chip).
    const seen = Array.from({ length: 12 }, () => [cat.rows(), cat.index()]);
    assert.equal(cat.builds(), 1, "one build for twelve pickers");
    assert.equal(cat.rows().length, 20 * HARNESSES.length);
    for (const [rows] of seen) assert.equal(rows, seen[0][0], "the very same rows for every picker");
    // A model added: worked out once more, every row that held kept.
    const before = cat.rows();
    setModels([...c.models, model("model-new", [])]);
    flush();
    const after = Array.from({ length: 12 }, () => cat.rows())[0];
    assert.equal(cat.builds(), 2, "once per change");
    assert.equal(after.length, before.length + HARNESSES.length);
    assert.equal(after.filter((r) => before.includes(r)).length, before.length, "every unchanged row is the same object");
    assert.ok(pick.rowIn(cat.index(), { model: "model-new", harness: "codex", effort: null }), "the lookups follow");
    dispose();
  });
});

test("a picker that offers fewer models filters the shared rows by model, every harness's row of a kept model kept", () => {
  const c = catalogue(6);
  createRoot((dispose) => {
    const cat = R.makeCatalogue({ models: () => c.models, added: () => c.added, accounts: () => c.accounts, authOf: c.authOf, pillRouter: () => null });
    const keep = new Set(["model-001", "model-004"]);
    let asked = 0;
    const out = R.rowsFor(cat.rows(), c.models, (m) => (asked++, keep.has(m.name)));
    assert.equal(asked, c.models.length, "asked once per model, not once per row");
    assert.deepEqual([...new Set(out.map((r) => r.model))], ["model-001", "model-004"]);
    assert.equal(out.length, 2 * HARNESSES.length);
    for (const r of out) assert.ok(cat.rows().includes(r), "the shared row itself");
    assert.equal(cat.builds(), 1);
    dispose();
  });
});

test("every picker on a screen shares one catalogue (usePickerData): built only once one reads it, once for twelve, let go with the last", async () => {
  const c = catalogue(10);
  const solidImports = `import { createMemo, createRoot, createSignal, onCleanup, runWithOwner } from ${JSON.stringify(solidUrl)};`;
  const D = await load("thread/pickerData", {
    "solid-js": solidImports,
    // The page's reads, stood in: the rows a screen has, and each harness's sign-in.
    "../sync": "const hubSaidFeatures = () => true, useRows = () => () => [];",
    "./sharedRows": "const SHARED_GRACE_MS = 1, useSharedRows = (kind) => ({ rows: () => (kind === 'account' ? globalThis.__pd.accounts : globalThis.__pd.harnesses), loaded: () => true, whole: () => true });",
    "../settings/accountsRead": "const useAuthOf = () => ({ authOf: (h) => globalThis.__pd.authOf(h) });",
    "../kit/ModelPicker": "const useMemberFavs = () => ({ has: () => false, toggle() {} });",
    "../settings/sourcesOn": "const routingRead = (r) => r ?? null;",
  });
  globalThis.__pd = { accounts: c.accounts, harnesses: HARNESSES.map((name) => ({ name, state: "on" })), authOf: c.authOf };
  const m = { models: () => c.models, workspace: () => ({}) };
  const owners = [];
  const seen = [];
  const faces = [];
  for (let i = 0; i < 12; i++) createRoot((dispose) => (owners.push(dispose), seen.push(D.usePickerData(m))));
  assert.ok(seen.every((d) => d === seen[0]), "one data for every picker");
  assert.equal(seen[0].builds(), 0, "nothing worked out while no picker reads it (a place-only composer's)");
  // Each shut chip's face reads its row through the lookups, as ModelPicker's does: tracked, so the catalogue stays.
  for (let i = 0; i < 12; i++) {
    const d = seen[i];
    createRoot((dispose) => {
      owners.push(dispose);
      const face = solid.createMemo(() => pick.rowIn(d.index(), { model: `model-00${i % 10}`, harness: HARNESSES[i % 6], effort: null }));
      faces.push(face);
    });
  }
  for (const f of faces) assert.ok(f(), "a shut chip finds its row");
  flush();
  assert.equal(seen[0].builds(), 1, "worked out once for twelve pickers");
  // An open reads the rows untracked (ModelPicker snapshots them): the kept catalogue, nothing worked out again.
  for (let i = 0; i < 3; i++) (solid.untrack(() => seen[0].baseRows()), flush());
  assert.equal(seen[0].builds(), 1, "opening works nothing out again");
  assert.equal(seen[0].baseRows().length, 10 * HARNESSES.length);
  // The last picker gone, the shared reads go too; the next screen starts its own.
  for (const dispose of owners) dispose();
  await new Promise((r) => setTimeout(r, 5));
  let next;
  createRoot((dispose) => ((next = D.usePickerData(m)), owners.push(dispose)));
  assert.notEqual(next, seen[0], "a new screen's own");
  owners.at(-1)();
  delete globalThis.__pd;
});

test("the shared catalogue is ready once the accounts, the harnesses, the models and the workspace are all in, whichever comes last", async () => {
  // The shared lists themselves (`./sharedRows`), over a copy that has not caught up: every row in is enough.
  const D = await load("thread/pickerData", {
    "solid-js": `import { createMemo, createRoot, createSignal, onCleanup, runWithOwner } from ${JSON.stringify(solidUrl)};`,
    "../sync": "const hubSaidFeatures = () => true, useRows = () => () => [], engine = () => 1, status = () => null, useRowsIn = (kind) => ({ rows: () => [], loaded: () => globalThis.__pd.in[kind]() });",
    "../settings/accountsRead": "const useAuthOf = () => ({ authOf: () => null });",
    "../kit/ModelPicker": "const useMemberFavs = () => ({ has: () => false, toggle() {} });",
    "../settings/sourcesOn": "const routingRead = (r) => r ?? null;",
  });
  const KINDS = ["account", "harness", "model", "workspace"];
  for (const last of KINDS) {
    const reads = Object.fromEntries(KINDS.map((kind) => [kind, createSignal(false)]));
    globalThis.__pd = { in: Object.fromEntries(KINDS.map((kind) => [kind, reads[kind][0]])) };
    const m = { models: () => [], modelsLoaded: reads.model[0], workspace: () => undefined, workspaceLoaded: reads.workspace[0] };
    const { d, dispose } = createRoot((end) => ({ d: D.usePickerData(m), dispose: end }));
    flush();
    for (const kind of [...KINDS.filter((k) => k !== last), last]) {
      assert.equal(d.ready(), false, `${kind} still out, ${last} last`);
      reads[kind][1](true);
      flush();
    }
    assert.equal(d.ready(), true, `all in, ${last} last`);
    dispose();
  }
  await new Promise((r) => setTimeout(r, 5));
  delete globalThis.__pd;
});

test("a picker opened before the hub's first welcome shows the rows this device kept at once, and every source of a harness on several once the hub has said it offers them", async () => {
  // `hubSaidFeatures` as `sync.ts` has it, over a status the test sets; and the gate on several sources (`routingRead`) as it is.
  const real = read("sync.ts").match(/export (function hubSaidFeatures\([\s\S]*?\n\})/)?.[1]?.replace("(): boolean", "()");
  assert.ok(real, "hubSaidFeatures in sync.ts");
  const D = await load("thread/pickerData", {
    "solid-js": `import { createMemo, createRoot, createSignal, onCleanup, runWithOwner } from ${JSON.stringify(solidUrl)};`,
    "../sync": `const status = () => globalThis.__pd.status(); ${real}\nconst useRows = () => () => [], engine = () => 1, useRowsIn = (kind) => ({ rows: () => globalThis.__pd[kind](), loaded: () => true });`,
    "../features": "const hasFeature = (id) => globalThis.__pd.status()?.features?.includes('feat:' + id) === true;",
    "../settings/accountsRead": "const useAuthOf = () => ({ authOf: globalThis.__pd.authOf });",
    "../kit/ModelPicker": "const useMemberFavs = () => ({ has: () => false, toggle() {} });",
  });
  const O = await load("kit/openRows", { "solid-js": `import { createEffect, createSignal, untrack } from ${JSON.stringify(solidUrl)};` });
  const key = (name) => ({ name, kind: "key", state: "ok", api: { preset: "custom", label: name, wire: "openai_compatible", harnesses: [], tested: null }, models: { kimi: "kimi" }, catalog: { models: { kimi: { id: "kimi", source: "discovered", enabled: true } } } });
  const account = [key("One"), key("Two")];
  const harnesses = { opencode: { mode: "api", provider: "One" } };
  const onSeveral = { harnesses, harness_sources: { opencode: { account: false, pill_router: false, providers: ["One", "Two"] } } };
  const several = ["feat:multi_source_harnesses"];
  const kimi = { name: "kimi", names: { harnesses: [], providers: [] }, accounts: [] };
  /** Every row goes: no harness is there to run a model. */
  const GONE = { gone: true };
  /** And all are back. */
  const BACK = { gone: false };
  /**
   * A picker opened as the line is first dialled, then the line (or the catalogue) as each of `steps` has it in turn: at
   * each, whether the catalogue has settled, and the sources the picker shows.
   */
  const run = async (steps, routing = onSeveral) => {
    const m = { models: () => [kimi], workspace: () => ({ routing }) };
    const [status, setStatus] = createSignal({ line: "dialling" });
    const [harness, setHarness] = createSignal([{ name: "opencode", state: "on" }]);
    globalThis.__pd = { status, account: () => account, harness, authOf: () => ({ mode: "api", provider: account[0], account: null }) };
    const [open, setOpen] = createSignal(false);
    const { d, held, dispose } = createRoot((end) => {
      const d = D.usePickerData(m);
      return { d, held: O.openRows(open, d.baseRows, d.ready, d.settled), dispose: end };
    });
    flush();
    held.take();
    setOpen(true);
    flush();
    const now = () => {
      assert.equal(d.ready(), true, "the line has no part in whether the catalogue is whole");
      return [d.settled(), held.rows().map((r) => r.source ?? null)];
    };
    const out = [now()];
    for (const s of steps) {
      if ("gone" in s) setHarness(s.gone ? [] : [{ name: "opencode", state: "on" }]);
      else setStatus(s);
      flush();
      out.push(now());
    }
    dispose();
    await new Promise((r) => setTimeout(r, 5));
    return out;
  };
  const both = ["api:One", "api:Two"];
  const dialling = { line: "dialling" }, up = { line: "open" }, offline = { line: "offline" };
  const welcomed = { line: "open", features: several };
  assert.deepEqual(
    await run([up, welcomed, { line: "dialling", features: several }, { line: "offline", features: several }, { line: "open", features: [] }, welcomed, GONE, BACK]),
    [[false, [null]], [false, [null]], ...Array(7).fill([true, both])],
    "a dial that hangs: the kept rows all through it, a row for each source on the welcome, and none moved by a later one",
  );
  assert.deepEqual(
    await run([offline, dialling, up, welcomed, GONE]),
    [...Array(4).fill([false, [null]]), [true, both], [true, both]],
    "offline between two dials: not taken for good there either",
  );
  assert.deepEqual(await run([GONE, BACK, GONE, welcomed]), [...Array(4).fill([false, [null]]), [true, [null]]], "no row moves before the welcome, nor goes with one that leaves none");
  assert.deepEqual(await run([up, { line: "open", features: [] }, GONE]), [[false, [null]], [false, [null]], [true, [null]], [true, [null]]], "a hub that offers none: the one way in");
  assert.deepEqual(await run([offline]), [[false, [null]], [false, [null]]], "no hub to be reached: the copy this device kept");
  // None on several sources: nothing the welcome says changes the rows, so they are as they will stay from the start.
  for (const routing of [{ harnesses }, {}, null]) {
    assert.deepEqual(await run([up, GONE, BACK, GONE, welcomed], routing), Array(6).fill([true, [null]]), `settled from the start: ${JSON.stringify(routing)}`);
  }
  delete globalThis.__pd;
});

test("the open picker is told when its catalogue has settled: by its screen, else by the hub's first welcome", () => {
  const kit = read("kit/ModelPicker.tsx");
  assert.match(kit, /openRows\(\s*open,\s*rowsNow,\s*\(\) => props\.ready\?\.\(\) \?\? true,\s*\(\) => \(props\.settled \? props\.settled\(\) : hubSaidFeatures\(\)\),?\s*\)/);
  assert.match(read("thread/Picker.tsx"), /ready=\{d\.ready\}\s*settled=\{d\.settled\}/);
});

// ---- the choice: model and place kept apart ----------------------------------------------------------------------

test("a change of model keeps where it runs; a change of where it runs keeps the model, its harness and its effort", () => {
  const c = { model: "a", harness: "codex", effort: "high", place: "plc_1", target: "node:x" };
  assert.deepEqual(R.withModel(c, { model: "b", harness: "pi", effort: null }), { model: "b", harness: "pi", effort: null, place: "plc_1", target: "node:x" });
  assert.deepEqual(R.withModel(c, { model: null, harness: null, effort: null }), { model: null, harness: null, effort: null, place: "plc_1", target: "node:x" }, "the first row that picks none");
  assert.deepEqual(R.withPlace(c, { target: "sandbox:y" }), { ...c, target: "sandbox:y" });
  assert.deepEqual(R.withPlace(c, { place: null }), { ...c, place: null });
});

test("a row's state words: Down, Limited, Sign in again, or none", () => {
  assert.equal(R.stateOf({ state: { kind: "down" } }), "Down");
  assert.equal(R.stateOf({ state: "limited" }), "Limited");
  assert.equal(R.stateOf({ state: { state: "sign_in" } }), "Sign in again");
  assert.equal(R.stateOf({}), "");
});

// ---- open is instant ---------------------------------------------------------------------------------------------

/** CPU milliseconds (user + system) this process spends in `fn`: unlike the wall clock, no wait for a busy machine's other work. */
function cpuMs(fn) {
  const from = process.cpuUsage();
  fn();
  const { user, system } = process.cpuUsage(from);
  return (user + system) / 1000;
}

/** What one `fn()` costs in CPU ms: the mean over at least `ms` of it, so its share of the collector's work and a coarse clock are read well. */
function cpuEach(fn, ms) {
  let spent = 0;
  let runs = 0;
  while (spent < ms) {
    spent += cpuMs(fn);
    runs++;
  }
  return spent / runs;
}

/**
 * How many times the CPU `big` takes of `small`'s, `big` being ten times the input: about 10x for linear work, about 100x
 * for quadratic. The fastest of each, so a pause in either is not read as its work; `small` is warmed first, as one not
 * compiled yet costs more, and would hide quadratic work. Both are read again (five times at most) only while the growth
 * is not under `limit`; a runaway `big` (15s of CPU) is read once.
 */
function growthOf(small, big, limit) {
  cpuEach(small, 100);
  let each = Infinity;
  let ms = Infinity;
  for (let i = 0; i < 5 && ms >= limit * each && (i === 0 || ms < 15_000); i++) {
    each = Math.min(each, cpuEach(small, 20));
    ms = Math.min(ms, cpuMs(big));
  }
  return { growth: ms / each, ms };
}

/** The least CPU ms of each of `sample()`'s parts over five samples, after five more to warm: a pause in one is not read as the work's. */
function bestOf5(sample) {
  for (let i = 0; i < 5; i++) sample();
  const runs = Array.from({ length: 5 }, sample);
  return Object.fromEntries(Object.keys(runs[0]).map((k) => [k, Math.min(...runs.map((r) => r[k]))]));
}

test("perf: Settings' dozen shut chips and an open over a 150-row catalogue cost little CPU, each catalogue built afresh", () => {
  const c = catalogue(25); // 25 models under 6 harnesses: 150 rows
  const favs = Array.from({ length: 30 }, (_, i) => ({ harness: HARNESSES[i % 6], model: `model-0${String(i % 25).padStart(2, "0")}` }));
  const v = { model: "model-010", harness: "codex", effort: "high" };
  // A root and a catalogue of its own each time, so its memos are worked out, never read back.
  const sample = () =>
    createRoot((dispose) => {
      const cat = R.makeCatalogue({ models: () => c.models, added: () => c.added, accounts: () => c.accounts, authOf: c.authOf, pillRouter: () => null });
      let rows;
      let index;
      const build = cpuMs(() => ((rows = cat.rows()), (index = cat.index())));
      assert.equal(cat.builds(), 1, "built in this sample");
      assert.equal(rows.length, 150);

      // Twelve shut chips: each its face through the lookups.
      const chips = cpuMs(() => {
        for (let i = 0; i < 12; i++) pick.chipFaceOf(pick.rowIn(index, { model: `model-0${String(i).padStart(2, "0")}`, harness: HARNESSES[i % 6], effort: "high" }), { model: "x", harness: null, effort: "high" });
      });

      // One open, as ModelPicker and PickPanel do it: the box's size, the strip, the opening view, the list, the tab
      // stop as every row reads it, and the star of every row.
      const open = cpuMs(() => {
        const stars = new Set(favs.map((f) => pick.favKey(f.harness, f.model)));
        const isFav = (k) => stars.has(k);
        pick.mostRows(rows, rows.filter((r) => isFav(pick.favKey(r.harness, r.model))).length, true);
        pick.anyDock(rows);
        pick.harnessesOf(rows);
        const view = pick.openingView(rows, v, isFav);
        const shown = pick.shownRows(rows, view, "", isFav);
        const keys = new Set(shown.map((r) => pick.favKey(r.harness, r.model)));
        const stop = pick.tabStopOf(keys, keys.values().next().value ?? null, null, pick.favKey("codex", "model-010"), true);
        for (const r of shown) void (stop === pick.favKey(r.harness, r.model), isFav(pick.favKey(r.harness, r.model)));
        // A search across every harness.
        pick.shownRows(rows, view, "model-01", isFav);
      });
      dispose();
      return { build, chips, open };
    });
  const { build, chips, open } = bestOf5(sample);
  console.log(`perf: catalogue build ${build.toFixed(2)}ms of CPU (150 rows, once per screen), 12 shut chips ${chips.toFixed(3)}ms, open ${open.toFixed(3)}ms`);
  assert.ok(build < 150, `build ${build}ms of CPU`);
  assert.ok(chips < 25, `chips ${chips}ms of CPU`);
  assert.ok(open < 150, `open ${open}ms of CPU`);
});

/** A mixed workspace: sign-ins with catalogs, an API provider of every model, pill-router, accounts off. */
function mixedWorkspace(count) {
  // `count` models: some named for every harness, some for none (served by family), some off, some only on pill-router.
  const names = Array.from({ length: count }, (_, i) => `mix-${String(i).padStart(3, "0")}`);
  const models = names.map((n, i) =>
    i % 7 === 0
      ? { name: n, efforts: ["low", "high"], accounts: [], state: { kind: "off" } }
      : i % 5 === 0
        ? { name: n, efforts: [], accounts: [] }
        : model(n, i % 2 ? ["low", "medium", "high", "xhigh"] : []),
  );
  const servedBy = (pred) => Object.fromEntries(names.filter((_, i) => pred(i)).map((n) => [n, n]));
  const api = { name: "Router API", state: "on", kind: "api", api: { preset: "openrouter" }, models: servedBy(() => true) };
  const claude = { name: "Claude sign-in", state: "on", kind: "sign_in", provider: "anthropic", models: servedBy((i) => i % 3 === 0) };
  const codex = {
    name: "ChatGPT sign-in",
    state: "on",
    kind: "sign_in",
    provider: "openai",
    models: servedBy((i) => i % 4 === 0),
    catalog: { discovery: { ok: true, hidden: [names[8]] }, models: Object.fromEntries(names.slice(0, count * 0.4).map((n, i) => [n, i % 11 === 0 ? { refused: true } : {}])) },
  };
  const off = { name: "Old key", state: "off", kind: "api", models: servedBy((i) => i % 2 === 0) };
  const own = { name: "Laptop", state: "on", serves: { kind: "own_turns" }, models: servedBy(() => true) };
  const accounts = [api, claude, codex, off, own];
  const pillRouter = { enabled: true, models: Object.fromEntries(names.filter((_, i) => i % 3 === 1).map((n) => [n, { wires: ["anthropic", "openai_responses", "openai_chat"] }])) };
  const auths = {
    "claude-code": { mode: "account", account: claude, explicit: true },
    codex: { mode: "account", account: codex, explicit: true },
    opencode: { mode: "api", provider: api, name: api.name, explicit: true },
    pi: { mode: "pill_router", explicit: true },
    antigravity: { mode: "pill_router", explicit: true },
    muse: { mode: "api", provider: off, name: off.name, explicit: true },
  };
  return { names, models, accounts, pillRouter, auths };
}

test("perf: a mixed workspace (sign-ins with catalogs, an API provider of 300 models, pill-router, accounts off) costs little CPU to build, and not a hundred times a tenth of it", () => {
  const whole = mixedWorkspace(300);
  const { names } = whole;
  /** A catalogue of `w` worked out from nothing: a root and memos of its own each time. */
  const built = (w) =>
    createRoot((dispose) => {
      const cat = R.makeCatalogue({ models: () => w.models, added: () => HARNESSES, accounts: () => w.accounts, authOf: (h) => w.auths[h] ?? { mode: "none" }, pillRouter: () => w.pillRouter });
      const out = { rows: cat.rows(), index: cat.index() };
      assert.equal(cat.builds(), 1, "worked out for this root");
      dispose();
      return out;
    });
  const { rows } = built(whole);
  const per = Object.fromEntries(pick.harnessesOf(rows).map((x) => [x.id, rows.filter((r) => r.harness === x.id).length]));
  assert.ok(rows.length > 0, "a catalogue");
  assert.ok(!rows.some((r) => r.model === names[7]), "an off model that names no harness is offered nowhere");
  assert.ok(!rows.some((r) => r.harness === "muse"), "a harness on a provider that is off runs nothing");
  const { build, lookups } = bestOf5(() => {
    let index;
    const build = cpuMs(() => (index = built(whole).index));
    const lookups = cpuMs(() => {
      for (let i = 0; i < 12; i++) pick.rowIn(index, { model: names[i * 3 + 1], harness: HARNESSES[i % 6], effort: null });
    });
    return { build, lookups };
  });
  // Against 30 models, not 3,000: `harnessModelOn` and `offOwnSignIn` list a provider's every model for each model, a
  // few milliseconds here but most of the time at 3,000 (20x to 90x of this).
  const tenth = mixedWorkspace(30);
  assert.ok(rows.length > 5 * built(tenth).rows.length, "ten times the models, many times the rows");
  const { growth } = growthOf(() => built(tenth), () => built(whole), 40);
  console.log(`perf: mixed workspace, 300 models x 6 harnesses: ${rows.length} rows ${JSON.stringify(per)}, built in ${build.toFixed(2)}ms of CPU (once per screen), 12 lookups ${lookups.toFixed(3)}ms, ${growth.toFixed(1)}x 30 models'`);
  assert.ok(build < 150, `build ${build}ms of CPU`);
  assert.ok(lookups < 25, `lookups ${lookups}ms of CPU`);
  assert.ok(growth < 40, `ten times the models takes ${growth.toFixed(1)}x the CPU`);
});

test("perf: the open work grows with the rows, not with rows times rows (2,400 rows against 24,000)", () => {
  const work = (count) => {
    const models = count / HARNESSES.length;
    const big = Array.from({ length: count }, (_, i) => ({ harness: HARNESSES[i % 6], model: `m${i % models}`, efforts: i % 2 ? ["low"] : undefined }));
    return () => {
      pick.anyDock(big.map((r) => ({ ...r, efforts: undefined })));
      pick.mostRows(big, 0, false);
      pick.harnessesOf(big);
      const index = pick.indexRows(big);
      const keys = new Set(big.map((r) => pick.favKey(r.harness, r.model)));
      for (const r of big) pick.tabStopOf(keys, null, pick.favKey(r.harness, r.model), null, false);
      for (let i = 0; i < models; i++) pick.rowIn(index, { model: `m${i}`, harness: null, effort: null });
    };
  };
  const { growth, ms } = growthOf(work(2_400), work(24_000), 40);
  console.log(`perf: every row's tab stop and every model's lookup: 24,000 rows ${ms.toFixed(1)}ms of CPU, ${growth.toFixed(1)}x 2,400 rows'`);
  assert.ok(growth < 40, `ten times the rows takes ${growth.toFixed(1)}x the CPU`);
  assert.ok(ms < 1_000, `${ms}ms of CPU`);
});

// ---- the part itself, as its source has it -----------------------------------------------------------------------

test("every screen's picker is the kit's: thread/Picker.tsx mounts ModelPicker and no modal list of its own", () => {
  const picker = read("thread/Picker.tsx");
  assert.match(picker, /import \{ ModelPicker(?:, \w+)* \} from "\.\.\/kit\/ModelPicker";/);
  assert.doesNotMatch(picker, /@ui-sdk\/solid\/dialog|@ui-sdk\/solid\/segmented-control|<Dialog\b|<SegmentedControl\b/, "no legacy model modal");
  // What every screen gives the picker reaches it.
  for (const prop of ["rows={rows}", "ready={d.ready}", "index={d.index}", "favs={d.favs}", "iconOf={d.iconOf}", "none={props.none}", "clear={props.clear}", "label={props.label}", "onClose={props.onClose}", "side={side()}"])
    assert.ok(picker.includes(prop), `ModelPicker is given ${prop}`);
  // Where it runs is its own chip beside it; with no model, only that chip.
  assert.match(picker, /<Show when=\{!props\.modelless\}>\s*<ModelPicker/);
  assert.match(picker, /<Show when=\{props\.modelless \|\| !props\.placeless\}>\s*<Show when=\{lock\(\)\} fallback=\{placeChip\(\)\}>[\s\S]*?<\/Show>\s*<\/Show>/);
  // The places a model is chosen all mount it through thread/Picker; New project's sheet (its roles' models, no place)
  // mounts the kit's ModelPicker itself. Either way the kit's picker, and no modal list of its own.
  const sites = ["thread/Composer.tsx", "settings/Settings.tsx", "settings/Harnesses.tsx", "settings/Memory.tsx", "settings/Dictation.tsx", "roles/Roles.tsx", "roles/controls.tsx", "roles/Fallbacks.tsx", "roles/AddRole.tsx", "runs/Runs.tsx"];
  for (const s of sites) assert.match(read(s), /import \{ Picker \} from "(\.\.\/thread|\.)\/Picker";/, s);
  const np = read("project/NewProject.tsx");
  assert.match(np, /import \{ ModelPicker \} from "\.\.\/kit\/ModelPicker";|import \{ Picker \} from "\.\.\/thread\/Picker";/, "project/NewProject.tsx");
  assert.doesNotMatch(np, /@ui-sdk\/solid\/dialog|<Dialog\b|\.pkdlg/, "New project: no legacy model modal");
  assert.match(read("settings/Settings.tsx"), /export function AssistantModelPicker[\s\S]*?<Picker\b/, "the Assistant's model too");
});

test("New project's role pickers read the screen's shared catalogue (usePickerData) and build none of their own", () => {
  const np = read("project/NewProject.tsx");
  assert.match(np, /import \{ usePickerData \} from "\.\.\/thread\/pickerData";/);
  assert.match(np, /const data = usePickerData\(useModel\(\)\);/, "one shared catalogue for the sheet's pickers");
  // Every role's ModelPicker is given the shared rows, lookups, stars and icons.
  const site = /<ModelPicker\b([\s\S]*?)\/>/.exec(np)?.[1] ?? "";
  for (const prop of ["rows={props.data.baseRows}", "ready={props.data.ready}", "index={props.data.index}", "favs={props.data.favs}", "iconOf={props.data.iconOf}"])
    assert.ok(site.includes(prop), `New project's ModelPicker is given ${prop}`);
  // So does every other screen that mounts the kit's picker itself: opened before the whole catalogue is in, it waits.
  for (const [rel, ready] of [["asks/ModelPart.tsx", "data.ready"], ["asks/ProposalEditor.tsx", "props.data.ready"], ["thread/NoModel.tsx", "data.ready"]])
    assert.ok((/<ModelPicker\b([\s\S]*?)\/>/.exec(read(rel))?.[1] ?? "").includes(`ready={${ready}}`), `${rel}: ModelPicker is given ready`);
  // No catalogue worked out locally: no walk of the models and harnesses, no catalogue of its own.
  assert.doesNotMatch(np, /\bfaceRows\(|\bpickerRows\(|\bmakeCatalogue\(/, "New project builds no catalogue of its own");
  assert.doesNotMatch(np, /from "\.\.\/thread\/(modelHarnesses|pickRows)"/, "nor imports the catalogue's builders");
});

test("the open picker does no rows-times-rows work, and the desktop's popover walks no page to make it inert", () => {
  const mp = read("kit/ModelPicker.tsx");
  assert.match(mp, /const tabStop = createMemo\(/, "the tab stop is a memo every row reads");
  assert.match(mp, /const shownKeys = createMemo\(\(\) => new Set\(/, "the shown rows' keys, a set made once per list");
  assert.doesNotMatch(mp, /keys\.includes\(/, "no walk of the keys per row");
  assert.match(mp, /const stars = createMemo\(\(\) => favSet\(/, "the stars as a set");
  assert.match(mp, /has: \(key\) => stars\(\)\.has\(key\)/);
  assert.match(mp, /modal=\{phone\(\) \? true : "trap-focus"\}/, "desktop: focus kept, the page live");
  assert.match(mp, /<Show when=\{open\(\)\}>\s*<PickPanel/, "no panel while shut");
  assert.match(mp, /props\.index \? rowIn\(props\.index\(\), v\)/, "a shut chip reads its row through the lookups");
  // A harness's own picture reaches every mark.
  assert.match(mp, /iconOf\?: IconOf;/);
  assert.match(mp, /<Pg harness=\{props\.harness\} icon=\{props\.icon \?\? null\} \/>/);
  // The data is shared: one catalogue and one set of stars for every picker.
  const data = read("thread/pickerData.ts");
  assert.match(data, /makeCatalogue\(/);
  assert.match(data, /favs: useMemberFavs\(\)/);
});

test("onClose is told once for every close and never for an unmount", () => {
  // The transitions: only a real close tells the screen; a second shut (Escape and a press outside both sending one), an
  // open while open and a shut while shut change nothing.
  assert.equal(pick.openChange(false, true), "open");
  assert.equal(pick.openChange(true, false), "close");
  assert.equal(pick.openChange(true, true), null);
  assert.equal(pick.openChange(false, false), null);
  // A run of requests as a person's presses send them: open, Escape, a press outside (late), open, a pick that ends it.
  let open = false;
  let told = 0;
  for (const want of [true, false, false, true, false]) {
    const change = pick.openChange(open, want);
    if (change) open = want;
    if (change === "close") told++;
  }
  assert.equal(told, 2, "two closes, told twice");
  // The part itself: onClose is called in one place only, behind the transition, and no cleanup calls it.
  const mp = read("kit/ModelPicker.tsx");
  assert.equal(mp.match(/props\.onClose\?\.\(/g)?.length, 1, "one call of onClose");
  assert.match(mp, /if \(change === "close"\) props\.onClose\?\.\(!left && stoodAway\(stand, why\), left, wentTo\(why\)\);/);
  assert.match(mp, /onAddressChange\(\(\) => untrack\(open\) && shut\(false, undefined, true\)\);/, "closed by the address, and said so");
  assert.doesNotMatch(mp, /onCleanup\([^)]*onClose/, "an unmount says no close");
});

test("the sync package's stars and the kit's set agree", async () => {
  const mp = read("kit/ModelPicker.tsx");
  assert.match(mp, /favoriteModelKey\(f\)/, "the set is keyed as the sync package keys a star");
  assert.equal(pick.favKey("codex", "terra"), "codex\u0001terra");
});
