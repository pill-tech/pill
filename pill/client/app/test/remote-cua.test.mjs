// Remote computer use through the hub (P1, `pill_proto::remote_cua`): a thread in a cloud sandbox, or on another
// machine, drives a machine that allows it. Places says which machines take calls from other places and lets the member
// switch it; a thread's steps and hold name the machine they ran on, and the thread's preview, stop, permissions and
// "Offline" follow the machine it drives, not the one it runs on. The rules are read as they are (thread/cua.ts, the
// pure parts of settings/Places.tsx); the parts that draw them are held to their wiring by their source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

const stub = new Proxy(function () {}, { get: (_, k) => (k === Symbol.toPrimitive ? () => "" : stub), apply: () => stub });

/** Imports `src/<rel>.tsx` with no page: its imports stood in for but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__rcua_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-rcua-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const plural = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;
const perm = await load("kit/permission");
const refusals = await load("shell/refusals");
// The real computer use rules: Places reads a permission's state through them (`cua/access.ts` `kitState`).
const access = await load("cua/access");
// Why a machine is away, in words (a pure module).
const placesWords = await load("settings/placesWords");
const places = await loadTsx("settings/Places", { "../ui": { str }, "./placesWords": placesWords, "./Overlay": { plural }, "../kit/permission": perm, "../shell/refusals": { plainWords: refusals.plainWords }, "../cua/access": access });
const C = await load("thread/cua");

const T = "thr_this";
const node = (over = {}) => ({ id: "nod_1", name: "Studio", os: "macOS 27", cua: { enabled: true }, computer_use: { available: true, running: true, permissions: { items: [] } }, ...over });

test("Places, Computer use: a ready machine says whether threads at other places may use it; every other state is kept", () => {
  assert.equal(places.cuaListState(node(), true).word, "On, remote", "on by default");
  assert.equal(places.cuaListState(node({ cua: { enabled: true, remote_enabled: true } }), true).word, "On, remote");
  assert.equal(places.cuaListState(node({ cua: { enabled: true, remote_enabled: false } }), true).word, "On, local only");
  assert.equal(places.cuaListState(node(), false).word, "Offline");
  assert.equal(places.cuaListState(node(), false, "Updating").word, "Updating", "away for its update: as its State says it");
  assert.equal(places.cuaListState(node({ cua: { enabled: false, remote_enabled: true } }), true).word, "Off");
  const needs = places.cuaListState(node({ computer_use: { available: true, running: true, permissions: { items: [{ name: "accessibility", state: "denied", required: true }] } } }), true);
  assert.deepEqual(needs, { word: "Needs permissions", stands: true });
  // The machine's own row keeps its one word.
  assert.equal(places.cuaState(node(), true).word, "Ready");
  const p = source("settings/Places.tsx");
  assert.match(p, /value=\{cuaListState\(n\(\), online\(n\(\)\), awayWord\(n\(\)\)\)\.word\}/, "the list reads it");
});

test("Places, a machine's Computer use: “Allow from other places” under Status, and Stop names the machine", () => {
  const p = source("settings/Places.tsx");
  assert.match(p, /<LSwitch\s+name="Allow from other places"/);
  assert.match(p, /checked=\{set\(\)\.remote_enabled !== false\}/);
  assert.match(p, /disabled=\{!props\.online\(\) \|\| !on\(\) \|\| own\.busy\(\)\}/);
  assert.match(p, /onChange=\{\(v\) => \(void cfg\(\{ remote_enabled: v \}\), true\)\}/);
  assert.match(p, /stop\.act\("thread\.cua_stop", \{ thread: t, node: id\(\) \}\)/);
  // Under Status: after the switch for computer use itself, before its state.
  const at = p.indexOf('<LSection name="Status"');
  const status = p.slice(at, p.indexOf('<LRow name="State"', at));
  assert.ok(status.includes('name="Allow from other places"'), "in Status");
});

const act = (seq, id, status, more = {}) => ({ seq, at: seq, entry: { kind: "cua_action", action: { action_id: id, thread_id: T, tool: "click", kind: "click", summary: `Clicked ${id}`, status, started_at: seq, ...more } } });
const lease = (seq, state, more = {}) => ({ seq, at: seq, entry: { kind: "cua_lease", lease: { thread_id: T, state, at: seq, ...more } } });

test("A thread's steps and hold name the machine they ran on, when it drove another machine", () => {
  const r = C.readCua([lease(1, "active", { node: "nod_mac", machine: "MacBook Pro" }), act(2, "a", "running", { node: "nod_mac", machine: "MacBook Pro" }), act(3, "a", "completed")], T);
  assert.deepEqual(r.lease, { state: "active", at: 1, node: "nod_mac", machine: "MacBook Pro" });
  assert.equal(r.steps[0].status, "completed");
  assert.equal(r.steps[0].node, "nod_mac", "kept from its start when its end says none");
  assert.equal(r.steps[0].machine, "MacBook Pro");
  // The newest entry's machine is the thread's: the last one says none here.
  assert.equal(r.node, "");
  const queued = C.readCua([lease(1, "queued", { position: 1, holder_thread_id: "thr_h", node: "nod_mac", machine: "MacBook Pro" })], T);
  assert.equal(queued.node, "nod_mac");
  assert.equal(queued.machine, "MacBook Pro");
  // Its own machine's entries name none, as before.
  const own = C.readCua([lease(1, "active")], T);
  assert.deepEqual(own.lease, { state: "active", at: 1 });
  assert.equal(own.node, "");
});

test("The thread follows the machine it drives: its preview, hold, stop, permissions, machine name and Offline", () => {
  const th = source("thread/Thread.tsx");
  // Found by the lease that holds or queues it on any machine, else by its entries, else where it runs.
  assert.match(th, /const machines = useSharedRows\("node"\)\.rows;/);
  assert.match(th, /str\(l\.holder\) === props\.id \|\| \(Array\.isArray\(l\.queued\) && \(l\.queued as unknown\[\]\)\.map\(str\)\.includes\(props\.id\)\)/);
  assert.match(th, /return str\(leased\?\.id\) \|\| cuaRead\(\)\.node \|\| str\(row\(\)\?\.node\) \|\| null;/);
  assert.match(th, /const node = useRow\("node", \(\) => cuaNodeId\(\)\);/, "the machine computer use is drawn from");
  assert.match(th, /const machine = \(\) => str\(node\(\)\?\.name\) \|\| cuaRead\(\)\.machine;/);
  assert.match(th, /useThisComputer\(\(\) => str\(node\(\)\?\.id\)\)/, "this computer is the driven machine, by its id");
  assert.match(th, /holdOf\(leaseFromNode\(node\(\)\?\.computer_use, props\.id\), cuaRead\(\)\.lease\)/);
  assert.match(th, /const pipOn = \(\) => \(\(node\(\)\?\.cua/);
  assert.match(th, /const offline = \(\) => \(cuaElsewhere\(\) \? !cuaNodeUp\(\) : nodeAway\(\)\) \|\| status\(\)\?\.line === "offline";/);
  assert.match(th, /send\("thread\.cua_stop", \{ thread: props\.id, node: on \}\)/);
  // Slice 6B: the recovery card is the shared access panel, given the driven machine.
  assert.match(th, /<CuaAccessPanel\s+id=\{`cua-rc-\$\{props\.id\}`\}\s+node=\{str\(node\(\)\?\.id\) \|\| cuaNodeId\(\)\}/);
  assert.match(th, /const cuaPhase = createMemo\(\(\) => accessPhase\(node\(\) as Row \| null \| undefined, cuaNodeUp\(\)\)\);/);
  assert.doesNotMatch(th, /useRow\("node", \(\) => str\(row\(\)\?\.node\) \|\| null\)/, "no part of computer use reads only the machine the thread runs on");
  assert.match(source("cua/CuaAccessPanel.tsx"), /go\(settingsAt\("places", str\(props\.node\), "computer-use"\)\)/, "its settings are the driven machine's");
});

test("A preview of a machine driven from another place names that machine beside the app (Tile and Wide)", () => {
  assert.equal(C.headOf("Safari", "MacBook Pro", true), "Safari · MacBook Pro");
  assert.equal(C.headOf("Safari", "MacBook Pro"), "Safari", "the thread's own machine: the app alone, as before");
  assert.equal(C.headOf("Safari", "MacBook Pro", false), "Safari");
  assert.equal(C.headOf("", "MacBook Pro", true), "MacBook Pro");
  assert.equal(C.headOf("", "", true), "Computer use");
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /elsewhere\?: boolean;/);
  assert.match(pv, /const head = \(\) => headOf\(frame\(\)\?\.app \?\? "", props\.machine, props\.elsewhere === true && form\(\) !== "fold"\);/);
  const th = source("thread/Thread.tsx");
  assert.match(th, /elsewhere=\{cuaElsewhere\(\)\}/);
});

test("The phone's fold names the driven machine once, on its own line; the Tile and Wide heads name it beside the app", () => {
  const pv = source("thread/CuaPreview.tsx");
  // The head each form draws, from the same rule the component reads.
  const headIn = (form) => C.headOf("Safari", "MacBook Pro", true && form !== "fold");
  assert.equal(headIn("tile"), "Safari · MacBook Pro");
  assert.equal(headIn("wide"), "Safari · MacBook Pro");
  assert.equal(headIn("fold"), "Safari", "the fold's machine line says it already");
  assert.equal(C.formFor({ pane: 390, coarse: true, phone: true }), "fold");
  // The fold's own second line names the machine (`foldSecond`), so its head never does: never the machine twice.
  assert.equal(C.foldSecond(headIn("fold"), "MacBook Pro", false), "MacBook Pro");
  assert.equal(C.foldSecond("MacBook Pro", "MacBook Pro", false), "", "a head that is the machine has no second line");
  assert.match(pv, /const second = \(\) => foldSecond\(head\(\), props\.machine, props\.here\);/);
  assert.match(pv, /<Show when=\{second\(\)\}>\s*<span class="one q">\{second\(\)\}<\/span>/);
  assert.match(pv, /aria-label=\{foldOpen\(\) \? `\$\{second\(\) \? `\$\{head\(\)\}, \$\{second\(\)\}` : head\(\)\}\. Hide preview`/);
});

test("A machine that went away with the thread's lease on its row gives way to an online one that holds it", () => {
  const th = source("thread/Thread.tsx");
  assert.match(th, /const leased = leasing\.find\(\(n\) => upNow\(str\(n\.id\)\)\) \?\? leasing\[0\];/);
  assert.match(th, /const cuaNodeUp = \(\) => upNow\(cuaNodeId\(\) \?\? ""\);/);
});

test("Locked words: Machine and Place, never Node, in what the member reads", () => {
  const p = source("settings/Places.tsx");
  const lines = [...p.matchAll(/(?:name|line|label)="([^"]*)"/g)].map((m) => m[1]).filter((w) => /other (places|machines)/i.test(w));
  assert.ok(lines.length >= 2);
  for (const w of lines) assert.doesNotMatch(w, /\bnode\b|Needs You/i, w);
  assert.doesNotMatch("On, remote On, local only", /node/i);
});
