// The Queue as a flat Unified UX ledger (Wave G): Running and Queued are open sections, one h2 each over a hairline,
// never the old filled rounded .sec cards; and a running place's kind reads in the locked glossary (Place / Machine),
// never "Node". Pure: `queue/waits.ts` read with no page, and the screen's own source and CSS read as text. The page
// itself (the title's start edge, folds, Run next, Take out of the queue) is held in app.test.mjs's queue step.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
// The real `allTargets` and `vmOf` (sync/src/targets.ts), in place of the package import the app's bundler resolves.
const targetsJs = ts
  .transpileModule(readFileSync(resolve(SRC, "../../sync/src/targets.ts"), "utf8"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } })
  .outputText.replace(/^export /gm, "")
  .replace(/^import .*$/gm, "");
// waits reads no sync package of its own: loaded alone, as the slot-wait tests load it, it still loads.
const { placeKind } = await load("queue/waits");
const [{ groupRunning, byTurns, runningOnPlace, waitsFor }, { runningSandboxOf }] = await loadMany(["queue/waits", "thread/execLocation"], { "@pill/sync": targetsJs });

test("a running place's kind: Hub, VM or Machine, never Node", () => {
  assert.equal(placeKind(undefined), "", "no place, no word");
  assert.equal(placeKind({ id: "plc_h", kind: "hub", where: "here" }), "Hub");
  assert.equal(placeKind({ id: "plc_m", kind: "node", where: "here" }), "Machine", "this computer, run as a node of its own");
  assert.equal(placeKind({ id: "plc_a", kind: "node", where: "away", provider: "ssh" }), "Machine", "another machine over SSH");
  assert.equal(placeKind({ id: "plc_v", kind: "node", where: "vm" }), "VM");
  assert.equal(placeKind({ id: "plc_o", where: "away" }), "Machine", "a record with no kind reads as a node: a machine");
  for (const p of [{ kind: "node" }, { kind: "job_server" }, { kind: "" }, {}]) assert.notEqual(placeKind(p), "Node", JSON.stringify(p));
});

/** The CSS with comments out and whitespace squeezed, so a check reads rules, not how they are laid out. */
const squeeze = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ").replace(/\s*([{}:;,>+])\s*/g, "$1");
/** Every declaration block for exactly this selector, at any depth (inside @media too), as a map of property to value. */
function decls(css, sel) {
  const out = [];
  const re = new RegExp(`(?:^|[{};])${squeeze(sel).replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{([^{}]*)\\}`, "g");
  for (const m of css.matchAll(re)) out.push(Object.fromEntries(m[1].split(";").filter(Boolean).map((d) => [d.slice(0, d.indexOf(":")), d.slice(d.indexOf(":") + 1)])));
  return out;
}

test("the Queue screen draws flat ledger sections, one h2 each, and never says Node", () => {
  const tsx = readFileSync(resolve(SRC, "queue/Queue.tsx"), "utf8");
  assert.doesNotMatch(tsx, /class="sec"/, "no boxed .sec panel");
  assert.equal((tsx.match(/<section class="q-sec" aria-labelledby="q-(rh|qh)">/g) ?? []).length, 2, "Running and Queued, each a flat section");
  assert.match(tsx, /<h2 id=\{id\} class="q-sh">/, "one h2 head");
  assert.doesNotMatch(tsx, /<h3\b/, "no phone-only h3 head");
  assert.doesNotMatch(tsx, /"Node"/, "no Node word");
  assert.doesNotMatch(tsx, /·/, "no mid-dot");

  const raw = readFileSync(resolve(SRC, "design/r5a-work.css"), "utf8");
  const css = squeeze(raw);
  // The section's own rule, beside the coarse-pointer one that only sets --tap (checked below).
  const [sec, ...more] = decls(css, ".s10h .q-sec").filter((d) => !("--tap" in d));
  assert.ok(sec && more.length === 0, "one rule for the section itself");
  assert.equal(sec.background, "none", "no filled panel");
  assert.equal(sec["border-radius"], "0", "no rounded card");
  assert.equal(sec.padding, "0", "no card inset: flush on the page title's start edge");
  assert.equal(decls(css, ".phn .s10h .q-sec").length, 0, "no phone-only inset either");
  assert.equal(decls(css, ".s10h .q-sec+.q-sec")[0]?.["margin-top"], "16px", "the kit's space between sections");
  const head = decls(css, ".s10h .q-sec>.q-sh")[0];
  assert.ok(head, "the head's own rule");
  assert.equal(head["border-bottom"], "1px solid var(--u-rule,var(--line))", "the one hairline under the head");
  assert.equal(head.color, "var(--u-text-2,var(--text-2))", "a section's head in the second colour, apart from the group names");
  assert.equal(decls(css, ".s10h .q-sec>.q-sh>.ct")[0]?.["font-variant-numeric"], "tabular-nums", "the count in tabular figures");
  for (const sel of [".s10h .q-sec .qg+.qg", ".s10h .q-sec .qes>li+li"]) assert.equal(decls(css, sel)[0]?.["border-top"], "1px solid var(--u-rule,var(--line))", `the one hairline: ${sel}`);
  // A finger's target: the queue takes a phone's --tap on a coarse pointer, and sets no min-height of its own that
  // would beat a two-line head's 52px.
  assert.match(css, /@media \(any-hover:none\),\(pointer:coarse\)\{\.s10h \.q-sec\{--tap:44px\}\}/, "44px targets for a finger");
  const block = raw.slice(raw.indexOf("/* Queue as a flat Unified UX ledger"), raw.indexOf("/* Long and many-lined outcomes and tasks"));
  assert.doesNotMatch(squeeze(block), /min-height:44px/, "no 44px floor over the 52px two-line heads");
  assert.doesNotMatch(squeeze(block), /#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i, "tokens only: no literal colour, so no orange");
  assert.doesNotMatch(block, /·/, "no mid-dot");
});

// ------------------------------------------------------------ Running, by place and by cloud sandbox

const BOAT = "sbx_01JD0000000000000000000001";
const OTHER = "sbx_01JD0000000000000000000002";
const MAC = "plc_01JD0000000000000000000001";
const VMP = "plc_01JD0000000000000000000002";
const N_MAC = "nod_01JD0000000000000000000001";
const N_POOL = "nod_01JD0000000000000000000009";
const places = new Map([
  [MAC, { id: MAC, name: "This Mac", kind: "node", where: "here", node: N_MAC, at_once: 4 }],
  [VMP, { id: VMP, name: "Build VM", kind: "node", where: "vm", at_once: 2 }],
]);
const nodes = new Map([
  [N_MAC, { id: N_MAC, name: "This Mac", state: "running" }],
  [N_POOL, { id: N_POOL, name: "", sandbox: BOAT, state: "running" }],
]);
const workspace = { hub_state: "running", sandbox_providers: [{ id: BOAT, name: "boat.dev", kind: "custom" }, { id: OTHER, name: "", kind: "custom" }] };
const ctx = (more = {}) => ({ places, nodes, projects: new Map(), workspace, sandboxOf: runningSandboxOf, ...more });
let n = 0;
const run = (more = {}) => ({ id: `thr_${++n}`, title: `T${n}`, state: "running", ...more });
/** A group as a line a member reads: its name, its quiet word (when it has one), its count. */
const said = (g) => [g.name, g.kind, g.sandbox ? `${g.threads.length} running` : `${g.used} of ${g.slots} slots`].filter(Boolean).join(" · ");
const IDS = /\b(nod|plc|sbx|thr|prj)_/;

test("no running thread, no group", () => {
  assert.deepEqual(groupRunning([], [], ctx(), false), []);
  assert.deepEqual(groupRunning([], [run({ place: MAC })], ctx(), true), [], "only what this page shows is grouped");
});

test("a cloud sandbox's runs group under their provider and say Sandbox, never A place with 1 of 0 slots", () => {
  // In a sandbox of its own: no node, its target names the provider, at no place.
  const own = run({ target: `sandbox:${BOAT}` });
  // One a hub from before let in at the Mac: still grouped where it runs.
  const stale = run({ target: `sandbox:${BOAT}`, place: MAC });
  // On the provider's pool sandbox, connected as a node: at no place either.
  const pooled = run({ node: N_POOL });
  const onMac = run({ node: N_MAC, place: MAC });
  const all = [own, stale, pooled, onMac];
  const gs = groupRunning(all, all, ctx(), false);
  assert.deepEqual(gs.map(said), ["boat.dev · Sandbox · 3 running", "This Mac · Machine · 2 of 4 slots"], "the pool's and a sandbox of its own: one boat.dev group");
  const [boat, mac] = gs;
  assert.deepEqual(boat, { key: `sandbox:${BOAT}`, sandbox: true, place: "", name: "boat.dev", kind: "Sandbox", threads: [own, stale, pooled], used: 3, slots: 0 });
  assert.deepEqual(mac, { key: `place:${MAC}`, sandbox: false, place: MAC, name: "This Mac", kind: "Machine", threads: [onMac], used: 2, slots: 4 }, "used is the hub's own count: every run whose row names the Mac, the one an older hub left there too");
  const now = [own, pooled, onMac];
  assert.deepEqual(groupRunning(now, now, ctx(), false).map(said), ["boat.dev · Sandbox · 2 running", "This Mac · Machine · 1 of 4 slots"], "no sandbox's run takes the Mac's slot");
  for (const g of gs) {
    assert.doesNotMatch(said(g), /A place|of 0 slots|\bNode\b|Remote node/, said(g));
    assert.doesNotMatch(said(g), IDS, said(g));
  }
});

test("auto, a list of providers, one unknown or with no name: one Cloud sandbox group, never two, never an id", () => {
  const ts = ["sandbox:auto", `sandbox:${BOAT},${OTHER}`, "sandbox:sbx_unknown", `sandbox:${OTHER}`].map((target) => run({ target }));
  const gs = groupRunning(ts, ts, ctx(), false);
  assert.deepEqual(gs.map(said), ["Cloud sandbox · 4 running"], "its name says sandbox: no Sandbox beside it");
  assert.equal(gs[0].key, "sandbox");
  assert.equal(gs[0].kind, "");
  // Its project's target or the workspace's says the same as its own.
  const inherited = [run({ project: "prj_a" }), run({ project: "prj_b" })];
  const projects = new Map([["prj_a", { id: "prj_a", target: `sandbox:${BOAT}` }]]);
  const gi = groupRunning(inherited, inherited, ctx({ projects, workspace: { ...workspace, default_target: "sandbox:auto" } }), false);
  assert.deepEqual(gi.map(said), ["boat.dev · Sandbox · 1 running", "Cloud sandbox · 1 running"], "a project's target, then the workspace's");
});

test("used counts every project's runs; a place's as the hub fills its slots, a sandbox group's where they run", () => {
  const mine = [run({ project: "prj_a", place: MAC }), run({ project: "prj_a", target: `sandbox:${BOAT}` })];
  const others = [run({ project: "prj_b", place: MAC }), run({ project: "prj_b", target: `sandbox:${BOAT}` }), run({ project: "prj_b", node: N_POOL })];
  const gs = groupRunning(mine, [...mine, ...others], ctx(), false);
  assert.deepEqual(gs.map(said), ["This Mac · Machine · 2 of 4 slots", "boat.dev · Sandbox · 1 running"], "the Mac's slots hold both projects' runs there, and none of boat.dev's");
  assert.equal(gs[0].used, runningOnPlace([...mine, ...others], MAC));
  assert.equal(gs[1].used, 3, "the sandbox's used: every project's");
});

test("Running's place reads as full as Queued's wait for it; a sandbox run with no place fills no A place", () => {
  // Runs at This Mac, both projects'; others on boat.dev's pool sandbox and one in a sandbox of its own, all at no
  // place.
  const onMac = run({ project: "prj_a", node: N_MAC, place: MAC });
  const pooled = [1, 2].map(() => run({ project: "prj_a", node: N_POOL }));
  const otherProject = run({ project: "prj_b", node: N_MAC, place: MAC });
  const own = run({ project: "prj_a", target: `sandbox:${BOAT}` });
  const all = [onMac, ...pooled, otherProject, own];
  const visible = all.filter((t) => t.project === "prj_a");
  const gs = groupRunning(visible, all, ctx(), false);
  assert.deepEqual(gs.map(said), ["This Mac · Machine · 2 of 4 slots", "boat.dev · Sandbox · 3 running"]);
  const facts = { places, running: all };
  const [name, full] = waitsFor({ waits_for: { kind: "place", place: MAC } }, facts);
  assert.equal(`${name} · ${full}`, "This Mac · 2 of 4", "Queued's wait on the Mac");
  assert.equal(`${gs[0].used} of ${gs[0].slots}`, full, "Running's Mac: the same count as Queued's");
  // A run in a sandbox of its own, no place: in its sandbox's group, and in no "A place" count.
  const placeless = run({ project: "prj_a" });
  const withPlaceless = groupRunning([own, placeless], [own, placeless, ...pooled], ctx(), false);
  assert.deepEqual(withPlaceless.map(said), ["boat.dev · Sandbox · 1 running", "A place · 1 of 0 slots"]);
  assert.equal(withPlaceless[1].key, "place:");
  assert.equal(withPlaceless[1].used, 1, "only the placeless machine run: the own-sandbox run, with no place too, is not counted");
  assert.equal(withPlaceless[0].used, 3, "boat.dev: the own-sandbox run and the two on its pool");
});

test("regular place groups stay as they were: by place, its name, kind and slots, in the order first met", () => {
  const a = run({ place: VMP });
  const b = run({ place: MAC, node: N_MAC });
  const c = run({ place: VMP });
  const d = run({ place: "plc_gone" });
  const e = run({});
  const gs = groupRunning([a, b, c, d, e], [a, b, c, d, e], ctx(), false);
  assert.deepEqual(gs.map((g) => g.key), [`place:${VMP}`, `place:${MAC}`, "place:plc_gone", "place:"]);
  assert.deepEqual(gs.map(said), ["Build VM · VM · 2 of 2 slots", "This Mac · Machine · 1 of 4 slots", "A place · 1 of 0 slots", "A place · 1 of 0 slots"]);
  assert.deepEqual(gs[0].threads, [a, c]);
  // No workspace row yet: a sandbox target still never borrows a place.
  const s = run({ target: `sandbox:${BOAT}`, place: MAC });
  assert.deepEqual(groupRunning([s], [s], ctx({ workspace: undefined }), false).map(said), ["Cloud sandbox · 1 running"]);
});

test("All projects: each group's runs take turns by project, a sandbox's as a place's", () => {
  const at = (project, more) => run({ project, ...more });
  const onMac = [at("prj_a", { place: MAC }), at("prj_a", { place: MAC }), at("prj_a", { place: MAC }), at("prj_b", { place: MAC }), at("", { place: MAC })];
  const inBoat = [at("prj_a", { target: `sandbox:${BOAT}` }), at("prj_a", { node: N_POOL }), at("prj_b", { target: `sandbox:${BOAT}` }), at("prj_b", { node: N_POOL })];
  const all = [...onMac, ...inBoat];
  const turns = groupRunning(all, all, ctx(), true);
  assert.deepEqual(turns[0].threads.map((t) => t.project), ["prj_a", "prj_b", "", "prj_a", "prj_a"]);
  assert.deepEqual(turns[1].threads.map((t) => t.project), ["prj_a", "prj_b", "prj_a", "prj_b"]);
  assert.deepEqual(turns[1].threads, byTurns(inBoat));
  const kept = groupRunning(all, all, ctx(), false);
  assert.deepEqual(kept[0].threads, onMac, "one project's: kept in order");
  assert.deepEqual(kept[1].threads, inBoat);
  assert.deepEqual(turns.map(said), kept.map(said), "the same counts either way");
});

test("Queue, waits and execLocation never say Node, nor Remote node", () => {
  for (const f of ["queue/Queue.tsx", "queue/waits.ts", "thread/execLocation.ts"]) {
    const code = readFileSync(resolve(SRC, f), "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
    assert.doesNotMatch(code, /"Node"|'Node'|>\s*Node\b|Remote node/, f);
  }
  const tsx = readFileSync(resolve(SRC, "queue/Queue.tsx"), "utf8");
  assert.match(tsx, /keyed=\{\(g\) => g\.key\}/, "Running groups keyed by place or sandbox");
  assert.match(tsx, /g\(\)\.sandbox && !g\(\)\.slots \? `\$\{g\(\)\.threads\.length\.toLocaleString\("en-US"\)\} running` : `\$\{g\(\)\.used\} of \$\{g\(\)\.slots\} slots`/, "a sandbox with no limit says how many run; a place, or one with a limit, how full");
  assert.match(tsx, /useRows\("node", \(\) => \(\{ kind: "node" \}\)\)/, "the nodes, to find a pool sandbox");
});
