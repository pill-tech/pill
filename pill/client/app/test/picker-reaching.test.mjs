// `#12889` N-1, drawn: the real `useTargets` (settings/PlaceTargetPicker.tsx) and the real `<Picker>`
// (thread/Picker.tsx), built by Vite into a page of their own and run in a headless Chrome, with the hub (`read`),
// the device's rows and the model stood in for. `useTargets` never shows one work's answer (its targets, its
// `reaching`) for another's, not even within the flush that moves to it, keeps its answer while it reads the same
// work again, and reads again when a compartment is sealed or a project moves between compartments. The picker
// offers the models the device's own reach serves while it is whole, and those the hub's `reaching` serves while the
// device's is incomplete (a parent not come yet, removed, or past what it watches); a hub that says none leaves the
// device's. And the place chip names where the work is set to run from its first draw: the same words before the answer
// as after it, never the thread's place (where it last ran), nor while the line is down (#64000 m3). The list it opens
// before the answer is the one the answer gives, and a pick from it says where it runs, never a place.
// CHROME=… node --test test/picker-reaching.test.mjs

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession, wordsSaid } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// What stands in for each module, by its path under `src/`: the hub, the device's rows, the model, and the parts of
// the picker that read accounts and harnesses. Each stand-in keeps a handle (`ctl`) the page drives.
const STUBS = {
  sync: `
    import { createSignal } from "solid-js";
    const [link, setLink] = createSignal(0);
    export { link };
    export const lineDown = (e) => ["offline", "the line dropped"].includes(e?.message);
    let answer = () => ({ groups: [] });
    const rows = new Map();
    const rowsOf = (kind) => (rows.has(kind) ? rows : rows.set(kind, createSignal([]))).get(kind);
    export const ctl = { reads: [], answer: (f) => (answer = f), setRows: (kind, r) => rowsOf(kind)[1](() => r), redial: () => setLink((n) => n + 1) };
    export const read = (name, args) => (ctl.reads.push([name, args]), new Promise((ok) => ok(answer(name, args))));
    export const useHealth = () => () => null;
    export const useRows = (kind) => rowsOf(kind)[0];
    export const useRowsIn = (kind) => ({ rows: rowsOf(kind)[0], loaded: () => true });
    export const useRow = () => () => null;
    export const engine = () => null;
    export const status = () => null;
    export const hubSaidFeatures = () => true;
    export const the = () => ({ row: () => undefined, setMemberUiPrefs: () => {} });`,
  model: `
    import { createSignal } from "solid-js";
    const [projects, setProjects] = createSignal([]);
    const [models, setModels] = createSignal([]);
    const [places, setPlaces] = createSignal([]);
    const [workspace, setWorkspace] = createSignal({});
    export const ctlM = { setProjects: (p) => setProjects(() => p), setModels: (m) => setModels(() => m), setPlaces: (p) => setPlaces(() => p), setWorkspace: (w) => setWorkspace(() => w) };
    const M = { projects, models, places, workspace };
    export const useModel = () => M;`,
  route: `export const phone = () => false; export const place = () => ""; export const stepInFlight = () => false;`,
  ui: `
    export const Ic = () => null;
    export const Pg = () => null;
    export const markOf = () => null;
    export const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));
    export const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : "");`,
  Select: `export const Select = () => null;`,
  "thread/sharedRows": `
    import { useRows } from "prs:sync";
    export const useSharedRows = (kind) => ({ rows: useRows(kind), loaded: () => true, whole: () => true });`,
  "thread/ExecBadge": `
    import { useRows } from "prs:sync";
    import { useModel } from "prs:model";
    export const useExecEnv = () => ({ nodes: useRows("node"), workspace: useModel().workspace, offline: () => new Set() });
    export const AgentManagedPill = () => null;`,
  // The pickers' shared reads (`usePickerData`), with the real catalogue (`makeCatalogue`) worked out over them, once.
  "thread/pickerData": `
    import { createRoot, createSignal } from "solid-js";
    import { makeCatalogue } from ${J(join(SRC, "thread/pickRows.ts"))};
    const [accounts, setAccounts] = createSignal([]);
    export const ctlD = { setAccounts: (a) => setAccounts(() => a) };
    let data;
    export const usePickerData = (m) =>
      (data ??= createRoot(() => {
        const added = () => ["claude-code"];
        const authOf = () => ({ mode: "none" });
        const pillRouter = () => null;
        const cat = makeCatalogue({ models: m.models, added, accounts, authOf, pillRouter });
        const favs = { has: () => false, toggle: () => {} };
        return { accounts, added, iconOf: () => null, authOf, pillRouter, running: () => [], placing: () => {}, baseRows: cat.rows, index: cat.index, builds: cat.builds, favs };
      }));`,
  // Whether a model is served, and by which account, as the app reads it; each model one row under the one harness,
  // faced as `faceRows` faces it for the catalogue (`pickRows.ts`, `kitRows`).
  "thread/modelHarnesses": `
    export { serves, isOn, modelState, splitKey, pickedRow, findRows, effortHarness } from ${J(join(SRC, "thread/modelHarnesses.ts"))};
    export const pickerRows = (models, added) => models.map((model) => ({ harness: added[0], model }));
    export const faceRows = (rows) => rows.map(({ harness, model }) => ({ key: harness + "\\u0001" + model.name, harness, model, name: model.name, lower: model.name.toLowerCase(), face: { name: "Claude", provider: null }, state: "" }));`,
};

function stubs() {
  return {
    name: "picker-reaching-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source.startsWith("prs:")) return `\0${source}`; // one stand-in read by another
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0prs:${key}` : null;
    },
    load(id) {
      return id.startsWith("\0prs:") ? STUBS[id.slice(5)] : null;
    },
  };
}

// The page: the real hook and the real picker, and what the test runs in it.
const ENTRY = `
import { createEffect, createRoot, createSignal, flush } from "solid-js";
import { render } from "@solidjs/web";
import { reachingOf, reachingWork } from "@pill/sync";
import { useTargets } from "../src/settings/PlaceTargetPicker";
import { Picker } from "../src/thread/Picker";
import { ctl } from "../src/sync";
import { ctlM } from "../src/model";
import { ctlD } from "../src/thread/pickerData";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const side = (project, compartment, sealed, root) => ({ project, compartment, sealed, root, line: null });
const work = (s) => ({ own: s, root: s, between: [] });
const SETTLE = 120;

window.__targets = async () => {
  const out = {};
  ctl.reads.length = 0;
  // Each thread's answer names it as its root, so an answer shown for the wrong work is seen at once.
  ctl.answer((name, args) => ({ groups: [], reaching: work(side(null, null, false, args.thread)) }));
  let t;
  let setScope;
  // Whatever reads the targets with the scope, in the very flush that moves the scope: the pairs it ever saw.
  const pairs = [];
  const dispose = createRoot((d) => {
    const [scope, set] = createSignal({ thread: "thr_a" });
    setScope = set;
    t = useTargets(scope);
    createEffect(() => [scope().thread, t()?.reaching?.own.root ?? null], (pair) => void pairs.push(pair));
    return d;
  });
  flush();
  out.before = t();
  await sleep(SETTLE);
  out.a = t()?.reaching?.own.root ?? null;
  out.readsA = ctl.reads.length;
  // (a) Another thread: nothing of the first one's, from the flush that moves to it, before its own read starts.
  setScope({ thread: "thr_b" });
  flush();
  out.atSwitch = t();
  out.readsAtSwitch = ctl.reads.length;
  await sleep(SETTLE);
  out.b = t()?.reaching?.own.root ?? null;
  out.readsB = ctl.reads.length;
  out.lastScope = ctl.reads.at(-1)?.[1] ?? null;
  // (b) The same thread read again (a node came): its answer kept while the read goes, then the new one.
  const held = t();
  ctl.setRows("node", [{ id: "nod_1", name: "Mac", state: "running" }]);
  flush();
  out.keptAtRefresh = t() === held;
  await sleep(10);
  out.keptMidRefresh = t() === held;
  await sleep(SETTLE);
  out.readsRefresh = ctl.reads.length;
  out.refreshScope = ctl.reads.at(-1)?.[1] ?? null;
  out.afterRefresh = t()?.reaching?.own.root ?? null;
  // (c) A compartment sealed, then unsealed, then renamed (nothing a reach reads); a project moved into one, then out.
  const step = async (what, change) => {
    const n = ctl.reads.length;
    change();
    flush();
    await sleep(SETTLE);
    out[what] = ctl.reads.length - n;
  };
  await step("compartmentAdded", () => ctl.setRows("compartment", [{ id: "cmp_x", sealed: false, name: "Vault" }]));
  await step("sealed", () => ctl.setRows("compartment", [{ id: "cmp_x", sealed: true, name: "Vault" }]));
  await step("unsealed", () => ctl.setRows("compartment", [{ id: "cmp_x", sealed: false, name: "Vault" }]));
  await step("renamed", () => ctl.setRows("compartment", [{ id: "cmp_x", sealed: false, name: "Vault 2" }]));
  await step("projectAdded", () => ctlM.setProjects([{ id: "prj_1", name: "Launch", compartment: null }]));
  await step("movedIn", () => ctlM.setProjects([{ id: "prj_1", name: "Launch", compartment: "cmp_x" }]));
  await step("movedOut", () => ctlM.setProjects([{ id: "prj_1", name: "Launch", compartment: null }]));
  await step("projectRenamed", () => ctlM.setProjects([{ id: "prj_1", name: "Launch 2", compartment: null }]));
  out.pairs = pairs;
  dispose();
  ctl.setRows("node", []);
  ctl.setRows("compartment", []);
  ctlM.setProjects([]);
  return out;
};

// The picker, drawn: the device's reach (Home work, open) and the hub's (sealed V), each read while it is the one.
const SEALED = side("prj_vault", "cmp_sealed", true, "thr_swept");
window.__picker = async () => {
  ctlM.setModels([{ name: "Open model" }, { name: "Vault model" }, { name: "Free model" }]);
  ctlD.setAccounts([
    { id: "acc_open", name: "Open key", state: "on", models: { "Open model": "" } },
    { id: "acc_vault", name: "Vault key", state: "on", models: { "Vault model": "" }, reach: { projects: { kind: "compartments", compartments: ["cmp_sealed"] }, threads: { kind: "none" } } },
  ]);
  // The hub tells the handoff's reach through its swept parent; an older hub says none.
  ctl.answer((name, args) => (args.thread === "thr_hand" ? { groups: [], reaching: work(SEALED) } : { groups: [] }));
  ctl.reads.length = 0;
  const local = reachingWork(null, { project: () => undefined, compartment: () => undefined });
  const offered = () => [...document.querySelectorAll(".u-mp .u-mp-row .u-mp-n")].map((e) => e.textContent);
  const open = async () => {
    document.querySelector(".u-mp-chip").click();
    for (let i = 0; i < 100 && !offered().length; i++) await sleep(20);
  };
  // Shut, and gone: Escape where the focus is, else a press on the chip again.
  const close = async () => {
    for (let i = 0; i < 3 && document.querySelector(".u-mp"); i++) {
      (document.activeElement ?? document).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await sleep(50);
    }
    if (document.querySelector(".u-mp")) document.querySelector(".u-mp-chip").click();
    for (let i = 0; i < 100 && document.querySelector(".u-mp"); i++) await sleep(20);
    if (document.querySelector(".u-mp")) throw new Error("the picker did not close");
  };
  const out = {};
  for (const thread of ["thr_hand", "thr_old"]) {
    const root = document.body.appendChild(document.createElement("div"));
    const [incomplete, setIncomplete] = createSignal(false);
    const stop = render(() => <Picker value={{ model: null, harness: null, effort: null, place: null }} onChange={() => {}} reaching={local} reachingIncomplete={incomplete()} where={{ project: null, thread }} />, root);
    flush();
    await sleep(SETTLE);
    await open();
    // The kit's picker keeps the rows it opened on (a row never moves under the pointer): each reach is read as the
    // picker opens again under it.
    const seen = { whole: offered() };
    await close();
    setIncomplete(true);
    flush();
    await sleep(30);
    await open();
    seen.incomplete = offered();
    await close();
    setIncomplete(false);
    flush();
    await sleep(30);
    await open();
    seen.wholeAgain = offered();
    out[thread] = seen;
    await close();
    stop();
    root.remove();
  }
  // No device reach at all (\`reaching\` left out) while its copy is incomplete: the hub's still filters the models
  // offered (\`reaching()\`, not the prop, says whether the picker offers the whole catalogue).
  for (const thread of ["thr_hand", "thr_old"]) {
    const root = document.body.appendChild(document.createElement("div"));
    const stop = render(() => <Picker value={{ model: null, harness: null, effort: null, place: null }} onChange={() => {}} reachingIncomplete={true} where={{ project: null, thread }} />, root);
    flush();
    await sleep(SETTLE);
    await open();
    out[thread + ":noLocal"] = offered();
    await close();
    stop();
    root.remove();
  }
  out.reads = ctl.reads.map(([name, args]) => [name, args.thread ?? null]);
  return out;
};
// The place chip of a thread opened again, from its first draw until the hub's answer is in: every word it said, and
// every name it was given. The thread last ran at "This Mac", a place whose machine goes by "Studio".
window.__placeChip = async () => {
  const N1 = "nod_1", N2 = "nod_2";
  const nodes = [
    { id: N1, name: "Studio", state: "running", microvm: { available: true }, vm: { enabled: true } },
    { id: N2, name: "Loft", state: "running" },
  ];
  const places = [{ id: "plc_1", name: "This Mac", node: N1, kind: "node", state: "on", at_once: 4 }, { id: "plc_2", name: "Loft", node: N2, kind: "node", state: "on", at_once: 4 }];
  const pool = { id: "sbx_1", name: "Cloud pool", kind: "custom", capabilities: { endpoint: true } };
  ctl.setRows("node", nodes);
  ctlM.setPlaces(places);
  ctlM.setWorkspace({ hub_state: "running", sandbox_providers: [pool] });
  const t = (kind, target, label) => ({ kind, target, label, available: true });
  const hub = () => ({
    groups: [
      { kind: "sandbox", name: "Sandbox providers", targets: [t("sandbox", "sandbox:sbx_1", "Cloud pool")] },
      { kind: "vm", name: "Isolated VMs on machines", targets: [t("vm", "vm:" + N1, "Studio, Isolated VM")] },
      { kind: "node", name: "Machines (direct)", targets: [t("node", "node:" + N2, "Loft"), t("node", "node:" + N1, "Studio")] },
    ],
  });
  const settled = async (value, where, between, more = {}) => {
    const root = document.body.appendChild(document.createElement("div"));
    const said = [];
    const named = [];
    const look = () => {
      const chip = root.querySelector(".pkc.plc");
      const word = chip?.textContent.trim() ?? null;
      const name = chip?.getAttribute("aria-label") ?? null;
      if (said.at(-1) !== word) said.push(word);
      if (named.at(-1) !== name) named.push(name);
    };
    const eye = new MutationObserver(look);
    const n = ctl.reads.length;
    const stop = render(() => <Picker value={{ model: null, harness: null, effort: null, place: "plc_1", ...value }} onChange={() => {}} where={{ project: null, thread: "thr_1", ...where }} {...more} />, root);
    flush();
    look();
    const early = ctl.reads.length === n;
    eye.observe(root, { subtree: true, childList: true, characterData: true, attributes: true });
    await sleep(SETTLE);
    if (between) {
      await between();
      flush();
      await sleep(SETTLE);
    }
    look();
    eye.disconnect();
    const reads = ctl.reads.length - n;
    stop();
    root.remove();
    return { said, named, early, reads };
  };
  const out = {};
  ctl.answer(hub);
  out.none = await settled({}, {});
  out.inheritsMachine = await settled({}, { inherited: "node:" + N1 });
  out.inheritsSandbox = await settled({}, { inherited: "sandbox:auto" });
  out.set = await settled({ target: "vm:" + N1 }, { inherited: "node:" + N2 });
  // Its parent swept: the device's reach fails closed, and only the hub's answer says what the work reaches.
  const none = () => undefined;
  const swept = { reaching: reachingOf({ id: "thr_1", parent: { thread: "thr_swept" } }, { thread: none, project: none, compartment: none }), reachingIncomplete: true };
  const told = () => ({ ...hub(), reaching: work(side(null, null, false, "thr_1")) });
  ctl.answer(told);
  out.sweptSet = await settled({ target: "node:" + N1 }, { inherited: "node:" + N2 }, null, swept);
  out.sweptInherits = await settled({}, { inherited: "node:" + N1 }, null, swept);
  // Two providers tried in order: the first and its count, in their parts from the first draw.
  const both = { hub_state: "running", sandbox_providers: [{ ...pool, id: "sbx_2", name: "Lab" }, pool] };
  ctlM.setWorkspace(both);
  ctl.answer(() => ({ groups: [{ kind: "sandbox", name: "Sandbox providers", targets: [t("sandbox", "sandbox:sbx_2", "Lab"), t("sandbox", "sandbox:sbx_1", "Cloud pool"), t("sandbox", "sandbox:auto", "Lab → Cloud pool")] }, ...hub().groups.slice(1)] }));
  out.chain = await settled({}, { inherited: "sandbox:auto" });
  ctlM.setWorkspace({ hub_state: "running", sandbox_providers: [pool] });
  // Opened with the line down, then dialled again: still no answer until the hub gives one.
  ctl.answer(() => {
    throw new Error("offline");
  });
  out.offline = await settled({}, {}, () => {
    ctl.answer(hub);
    ctl.redial();
  });
  // Refused for a moment (the hub's reads queue full): no answer, so what the rows say stands, and it is asked again.
  let refusals = 1;
  ctl.answer(() => {
    if (refusals-- > 0) throw new Error("too many reads wait already");
    return hub();
  });
  out.refused = await settled({}, {}, () => sleep(1100));
  // A hub from before the read has none to offer: its places are the choice, and it is not asked again.
  ctl.answer(() => {
    throw new Error("\`places.targets\` is not one of the reads");
  });
  out.lacks = await settled({}, {}, () => sleep(1100));
  // A hub that offers no targets: its places are the choice, so the thread's place is what the chip says.
  ctl.answer(() => ({ groups: [] }));
  out.older = await settled({}, {});
  // The chip pressed before the answer: the list then, and the same list once the answer is in, still open.
  const LIST = ".pkp.plp";
  const list = () => {
    const pop = document.querySelector(LIST);
    if (!pop) return null;
    const words = (e) => e.textContent.trim();
    return {
      name: pop.getAttribute("aria-label"),
      head: words(pop.querySelector(".pkh")),
      groups: [...pop.querySelectorAll(".pkgl")].map(words),
      options: [...pop.querySelectorAll("[role=option]")].map((o) => [words(o), o.getAttribute("aria-selected") === "true", o.getAttribute("aria-disabled") === "true" || o.hasAttribute("data-disabled")]),
    };
  };
  // \`down\`: no answer because the line is down, until it is dialled again.
  const pressed = async (value, where, { pick, down, more = {} } = {}) => {
    let tell = () => (ctl.answer(hub), ctl.redial(), flush());
    if (down)
      ctl.answer(() => {
        throw new Error("offline");
      });
    else ctl.answer(() => new Promise((ok) => (tell = () => ok(hub()))));
    const root = document.body.appendChild(document.createElement("div"));
    const picks = [];
    const stop = render(() => <Picker value={{ model: null, harness: null, effort: null, place: "plc_1", ...value }} onChange={(c) => picks.push([c.target ?? null, c.place ?? null])} where={{ project: null, thread: "thr_1", ...where }} {...more} />, root);
    flush();
    await sleep(SETTLE);
    root.querySelector(".pkc.plc").click();
    for (let i = 0; i < 100 && !document.querySelector(LIST + " [role=option]"); i++) await sleep(20);
    const seen = { chip: root.querySelector(".pkc.plc").textContent.trim(), reading: list() };
    if (pick) {
      [...document.querySelectorAll(LIST + " [role=option]")].find((o) => o.textContent.trim() === pick)?.click();
      await sleep(50);
    }
    tell();
    await sleep(SETTLE);
    seen.answered = list();
    seen.picks = picks;
    stop();
    root.remove();
    await sleep(50);
    return seen;
  };
  out.openNone = await pressed({}, {});
  out.openSet = await pressed({ target: "vm:" + N1 }, { inherited: "node:" + N2 });
  out.openSwept = await pressed({ target: "vm:" + N1 }, { inherited: "node:" + N2 }, { more: swept });
  // Its parent not come yet: the loaded part (its own project) does not reach Loft, which is where it is set to run.
  ctlM.setPlaces([places[0], { ...places[1], reach: { projects: { kind: "only", projects: ["prj_other"] }, threads: { kind: "none" } } }]);
  const late = { reaching: reachingWork("prj_1", { project: () => undefined, compartment: () => undefined }), reachingIncomplete: true, reachingPending: true };
  out.openPending = await pressed({}, {}, { more: late });
  out.openPendingSet = await pressed({ target: "node:" + N2 }, {}, { more: late });
  ctlM.setPlaces(places);
  out.openDown = await pressed({}, {}, { down: true });
  out.openPick = await pressed({}, {}, { pick: "Loft" });
  out.openPickDown = await pressed({}, {}, { pick: "Loft", down: true });
  ctl.setRows("node", []);
  ctlM.setPlaces([]);
  ctlM.setWorkspace({});
  return out;
};
window.__ready = true;
`;

let server;
let chrome;
let out;
before(async () => {
  out = mkdtempSync(join(tmpdir(), "pill-picker-reaching-"));
  const dir = mkdtempSync(join(APP, ".picker-reaching-"));
  try {
    writeFileSync(join(dir, "index.html"), `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>picker reaching</title></head><body><script type="module" src="./entry.tsx"></script></body></html>`);
    const src = relative(dir, SRC).split("\\").join("/");
    writeFileSync(join(dir, "entry.tsx"), ENTRY.replaceAll('"../src/', `"${src}/`));
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    await build({
      root: dir,
      configFile: false,
      logLevel: "warn",
      plugins: [stubs(), solid()],
      define: { __PILL_APP_VERSION__: J("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir: out, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  server = await serve(out);
  chrome = await openChrome(`http://127.0.0.1:${server.address().port}/`);
  await chrome.until("window.__ready === true", 20_000);
});
after(async () => {
  await chrome?.close();
  server?.close();
  if (out) rmSync(out, { recursive: true, force: true });
});

test("useTargets never shows one work's answer for another's, keeps its own while reading again, and reads again when a wall moves", async () => {
  const t = await chrome.run("window.__targets()");
  assert.equal(t.before, null, "null until the first answer");
  assert.deepEqual([t.a, t.readsA], ["thr_a", 1]);
  // (a) Moved to another thread: nothing, from that very flush, while its read waits out the 40 ms.
  assert.equal(t.atSwitch, null, "the first thread's answer is never shown for the second");
  assert.equal(t.readsAtSwitch, 1, "its own read not started yet");
  assert.deepEqual([t.b, t.readsB, t.lastScope], ["thr_b", 2, { thread: "thr_b" }]);
  for (const [thread, root] of t.pairs) assert.ok(root === null || root === thread, `a thread paired with another's answer: ${J(t.pairs)}`);
  assert.ok(t.pairs.some(([thread, root]) => thread === "thr_b" && root === null), `the switch seen with nothing: ${J(t.pairs)}`);
  // (b) The same thread read again: its answer stays while the read goes.
  assert.equal(t.keptAtRefresh, true, "kept in the flush that asks again");
  assert.equal(t.keptMidRefresh, true, "kept while the read waits");
  assert.deepEqual([t.readsRefresh, t.refreshScope, t.afterRefresh], [3, { thread: "thr_b" }, "thr_b"]);
  // (c) A wall that moves reads again; a name that changes does not.
  assert.equal(t.compartmentAdded, 1);
  assert.equal(t.sealed, 1, "a compartment sealed: read again");
  assert.equal(t.unsealed, 1, "and unsealed");
  assert.equal(t.renamed, 0, "a compartment renamed: nothing to read");
  assert.equal(t.projectAdded, 1);
  assert.equal(t.movedIn, 1, "a project moved into a compartment: read again");
  assert.equal(t.movedOut, 1, "and out of it");
  assert.equal(t.projectRenamed, 0, "a project renamed: nothing to read");
});

test("the picker offers what the device's reach serves while it is whole, and what the hub's serves while it is not", async () => {
  const p = await chrome.run("window.__picker()");
  // The device reads Home work (open): the open account's model, and the one no account serves.
  assert.deepEqual(p.thr_hand.whole, ["Open model", "Free model"]);
  // Incomplete (a swept parent): the hub's sealed V, so only what names V, and the one no account serves.
  assert.deepEqual(p.thr_hand.incomplete, ["Vault model", "Free model"], "the hub's reaching wins while the device's is incomplete");
  assert.deepEqual(p.thr_hand.wholeAgain, ["Open model", "Free model"], "the device's again once whole");
  // An older hub says no reaching: the device's own, whole or not.
  assert.deepEqual(p.thr_old.whole, ["Open model", "Free model"]);
  assert.deepEqual(p.thr_old.incomplete, ["Open model", "Free model"], "no hub reaching: the device's");
  // No device reach given at all, incomplete: the hub's sealed V still filters (not the whole catalogue).
  assert.deepEqual(p["thr_hand:noLocal"], ["Vault model", "Free model"], "the hub's reaching filters even with no reaching prop");
  // Neither says a reach: every model is offered.
  assert.deepEqual(p["thr_old:noLocal"], ["Open model", "Vault model", "Free model"], "no reach anywhere: the whole catalogue");
  assert.ok(p.reads.some(([name, thread]) => name === "places.targets" && thread === "thr_hand"), J(p.reads));
});

test("the place chip says where the work is set to run from its first draw, never where it last ran (#64000 m3)", async () => {
  const c = await chrome.run("window.__placeChip()");
  // An Isolated VM's chip is its machine and the badge, "VM"; its name, and the list below, say it in full.
  for (const [what, word, full = word] of [
    ["none", "Any place"],
    ["inheritsMachine", "Studio"],
    ["inheritsSandbox", "Cloud sandbox"],
    ["set", "StudioVM", "Studio, Isolated VM"],
    ["sweptSet", "Studio"],
    ["sweptInherits", "Studio"],
    ["offline", "Any place"],
    ["refused", "Any place"],
  ]) {
    assert.equal(c[what].early, true, `${what}: watched from before the hub is asked`);
    assert.deepEqual(c[what].said, [word], `${what}: one word throughout`);
    assert.deepEqual(c[what].named, [`Where it runs: ${full}`], `${what}: and one name`);
  }
  assert.deepEqual(c.chain.said, ["Lab+1 failover"], "providers in order: the first and its count throughout, never the whole order for a moment");
  assert.deepEqual(c.chain.named, ["Where it runs: Lab → Cloud pool"]);
  assert.equal(c.none.reads, 1);
  assert.equal(c.offline.reads, 2, "asked again on the next line");
  assert.equal(c.refused.reads, 2, "refused for a moment: asked again");
  assert.deepEqual([c.lacks.said.at(-1), c.lacks.reads], ["This Mac", 1], "a hub with no such read: its places, asked once");
  assert.equal(c.older.said.at(-1), "This Mac", "a hub that offers no targets: the thread's place, once it has said so");
  // Pressed before the answer, it opens the list the answer gives, on what the chip says: never the places, with the
  // one it last ran at ticked. The list stays as it is when the answer comes.
  const listed = ["Cloud pool", "Studio, Isolated VM", "Loft", "Studio"];
  for (const [what, chip, first, ticked] of [
    ["openNone", "Any place", "Anywhere with room, Where new runs start", "Anywhere with room, Where new runs start"],
    ["openSet", "StudioVM", "Loft, Where new runs start", "Studio, Isolated VM"],
    ["openSwept", "StudioVM", "Loft, Where new runs start", "Studio, Isolated VM"],
    ["openDown", "Any place", "Anywhere with room, Where new runs start", "Anywhere with room, Where new runs start"],
  ]) {
    assert.equal(c[what].chip, chip, what);
    assert.deepEqual(c[what].reading, { name: "Where it runs", head: "Where it runs", groups: ["Sandbox providers", "Isolated VMs on machines", "Machines (direct)"], options: [first, ...listed].map((w) => [w, w === ticked, false]) }, what);
    assert.deepEqual(c[what].answered, c[what].reading, `${what}: the same list once the answer is in`);
  }
  // A parent not come yet: Loft, which the loaded part does not reach, is offered only once the hub says it may be.
  const words = (l) => l.options.map(([w, on]) => (on ? "✓ " : "") + w);
  assert.deepEqual(words(c.openPending.reading), ["✓ Anywhere with room, Where new runs start", "Cloud pool", "Studio, Isolated VM", "Studio"]);
  assert.equal(c.openPendingSet.chip, "Loft", "set there: named, never lost");
  // Ticked with the machines from the start, never a row apart that moves there as the answer comes.
  assert.deepEqual(words(c.openPendingSet.reading), ["Anywhere with room, Where new runs start", "Cloud pool", "Studio, Isolated VM", "✓ Loft", "Studio"]);
  assert.deepEqual(c.openPendingSet.answered, c.openPendingSet.reading, "the same list once the answer is in");
  for (const what of ["openPick", "openPickDown"]) assert.deepEqual(c[what].picks, [["node:nod_2", "plc_1"]], `${what}: a pick made then is where it runs, never a place`);
});

// ------------------------------------------------------------------------------------------------ the page

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".json": "application/json" };
function serve(root) {
  const s = createServer(async (req, res) => {
    let path;
    try {
      path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    } catch {
      return res.writeHead(400).end(); // a malformed escape (`/%zz`)
    }
    const file = join(root, path === "/" ? "index.html" : path);
    if (!file.startsWith(root + sep)) return res.writeHead(403).end();
    try {
      const body = await readFile(file);
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  return new Promise((r) => s.listen(0, "127.0.0.1", () => r(s)));
}

/** A headless Chrome on the page, spoken to over its debugging protocol: run, until and close. */
async function openChrome(url) {
  const bin = process.env.CHROME;
  if (!bin) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const browser = spawn(bin, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const close = async () => {
    browser.kill("SIGKILL");
    await sleep(200);
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  try {
    const wsUrl = await new Promise((res, rej) => {
      let text = "";
      browser.stderr.on("data", (d) => {
        text += d;
        const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
        if (m) res(m[1]);
      });
      browser.on("exit", (c) => rej(new Error(`the browser stopped (${c}): ${text.slice(-2000)}`)));
    });
    const ws = new WebSocket(wsUrl);
    await new Promise((r) => (ws.onopen = r));
    let n = 0;
    const waiting = new Map();
    const said = [];
    const hear = wordsSaid(said, { consoleErrors: true });
    ws.onmessage = (e) => {
      const m = JSON.parse(String(e.data));
      hear(m);
      const w = waiting.get(m.id);
      if (!w) return;
      waiting.delete(m.id);
      m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
    };
    const send = (method, params = {}, sessionId) =>
      new Promise((res, rej) => {
        const id = ++n;
        waiting.set(id, { resolve: res, reject: rej });
        ws.send(J({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
      });
    const { targetId } = await send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
    await send("Runtime.enable", {}, sessionId);
    await send("Page.enable", {}, sessionId);
    await send("Page.navigate", { url }, sessionId);
    // The page's own exception keeps its details, with what the page said; a promise is held by the page till it
    // settles (evalInSession).
    const run = (expression) =>
      evalInSession(send, sessionId, expression).catch((e) => {
        if (e?.exceptionDetails) e.message += `\nthe page said: ${said.join("\n")}`;
        throw e;
      });
    const until = async (expression, ms = 10_000) => {
      const end = Date.now() + ms;
      for (;;) {
        const v = await run(expression).catch(() => null);
        if (v) return v;
        if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n")}`);
        await sleep(50);
      }
    };
    return {
      run,
      until,
      close: async () => {
        try {
          ws.close();
        } catch {}
        await close();
      },
    };
  } catch (e) {
    await close();
    throw e;
  }
}
