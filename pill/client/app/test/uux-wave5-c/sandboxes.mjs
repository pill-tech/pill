// Wave U5-C, Settings 14 and Delta 6 (UNIFIED_SPEC 7.12, Cloud sandboxes): the area's pages under
// `#/settings/places/sandboxes`, read with no page. The pure words are run from the source (the `.tsx` compiled with
// its JSX and imports stood in for); the pages and what they send are read from the source text.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { balanced, splitList } from "../css-selectors.mjs";
import { load } from "../ts.mjs";
import { AS_MARKUP, asEnglish } from "../i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);

/** Anything: callable, any property, iterable (`const [a, b] = createSignal()` at a module's top). */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** `src/<rel>.tsx` with no page: JSX draws nothing, imports are `stub` but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__u5cs_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-u5cs-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const cap = (name) => (name ? name.charAt(0).toUpperCase() + name.slice(1) : name);
/** A signal that holds a value, as Solid's does outside a page: enough for the area's book of names. */
const createSignal = (v) => {
  let x = v;
  return [() => x, (n) => (x = typeof n === "function" ? n(x) : n)];
};
const hubWords = (r, fallback) => str(r) || fallback;
let answer = { ok: true };
const send = () => ({ answer: answer instanceof Error ? Promise.reject(answer) : Promise.resolve(answer) });
/** thread/execLocation.ts's `sandboxRunsThreads`: an integrated provider with a private address, else a plugin whose sandboxes take an endpoint. */
const INTEGRATED_THREADS = new Set(["boat.dev", "instabox.sh", "daytona.io", "e2b.dev", "sprites.dev", "modal.com", "blaxel.ai"]);
const sandboxRunsThreads = (p) => (!p ? false : str(p.kind) === "integrated" ? INTEGRATED_THREADS.has(str(p.plugin)) : p.capabilities?.endpoint === true);
const { RUNS_FAIL } = await load("settings/placesWords");
/** What the hub says it offers, as a test sets it. */
const offers = new Set();
const sb = await loadTsx("settings/Sandboxes", { "./placesWords": { RUNS_FAIL }, "../ui": { str, cap }, "../kit/say": await load("kit/say"), "solid-js": { createSignal }, "./AttachPlugin": { hubWords }, "../sync": { send }, "../features": { hasFeature: (id) => offers.has(id) }, "../thread/execLocation": { sandboxRunsThreads }, "./sandboxNames": await load("settings/sandboxNames"), "../terminal/offered": { terminalOffered: () => true }, "../terminal/sandboxes": { awayWords: async () => new Map(), sandboxTerminal: () => null } });
const S = source("settings/Sandboxes.tsx");

test("Settings 14: a provider's row says what runs there now, and ends in its rank among several", () => {
  const p = { id: "sbx_1", name: "boat.dev", count: 3 };
  assert.deepEqual(sb.providerRow(p, undefined, { at: 0, of: 2 }), { line: "3 threads running", parts: [], end: "#1 Primary", fault: false });
  assert.deepEqual(sb.providerRow({ ...p, count: 0 }, undefined, { at: 1, of: 2 }), { line: "Nothing running", parts: [], end: "#2 Failover", fault: false });
  assert.equal(sb.providerRow(p, undefined, { at: 0, of: 1 }).end, "");
  const users = sb.providerUsers(p, "sandbox:sbx_1", [
    { name: "Atlas", target: "sandbox:sbx_1" },
    { name: "Old", target: "sandbox:sbx_1", state: "archived" },
    { name: "Elsewhere", target: "node:nod_1" },
  ]);
  assert.deepEqual(users, ["New runs", "Atlas"]);
});

test("itm_01M9XH4NMVBA1SRHFH7X6WNK0T: a provider used only by a role is used, and its removal says what becomes of the role", () => {
  const p = { id: "sbx_1", name: "boat.dev", count: 0 };
  const projects = [
    { id: "prj_a", name: "Atlas", target: "node:nod_1" },
    { id: "prj_old", name: "Old", state: "archived" },
  ];
  const roles = [
    { id: "rol_1", name: "workhorse", scope: { kind: "project", project: "prj_a" }, target: "sandbox:sbx_1" },
    { id: "rol_2", name: "reviewer", scope: { kind: "project", project: "prj_a" } },
    { id: "rol_3", name: "writer", scope: { kind: "project", project: "prj_old" }, target: "sandbox:sbx_1" },
  ];
  // Only a role names it: it is used, never "Unused", and the role is named with its project.
  const only = sb.providerUsers(p, "node:nod_1", projects, roles);
  assert.deepEqual(only, ["Workhorse role in Atlas"]);
  const uses = sb.providerUses(p, "node:nod_1", projects, roles);
  assert.deepEqual(uses, { newRuns: false, projects: [], discussions: [], roles: [{ name: "Workhorse role in Atlas", alone: true }] });
  // Pinned to it alone: the hub keeps the role's place, and its runs fail (fail loudly). It never moves by itself.
  assert.equal(sb.goneNote(uses.roles), "Fail until you choose another place");
});

test("itm_01M9XH4NMVBA1SRHFH7X6WNK0T: new runs, projects and roles each count once, by the provider's exact id", () => {
  const p = { id: "sbx_1", name: "boat.dev", count: 2 };
  const projects = [
    { id: "prj_a", name: "Atlas", target: "sandbox:sbx_1" },
    // A list names it after another: used too (`names_provider`), as the hub's removal reaches it.
    { id: "prj_b", name: "Birch", target: "sandbox:sbx_2,sbx_1" },
    // Another provider whose id starts with this one's, and `sandbox:auto`: neither names it.
    { id: "prj_c", name: "Cedar", target: "sandbox:sbx_10" },
    { id: "prj_d", name: "Dune", target: "sandbox:auto" },
  ];
  const roles = [
    { id: "rol_h", name: "hive", scope: { kind: "project", project: "prj_a" }, target: "sandbox:sbx_1" },
    { id: "rol_w", name: "workhorse", scope: { kind: "workspace" }, target: "sandbox:sbx_1, sbx_2" },
    { id: "rol_x", name: "reviewer", scope: { kind: "project", project: "prj_b" }, target: "sandbox:sbx_10" },
    { id: "rol_y", name: "writer", scope: { kind: "project", project: "prj_b" }, target: "sandbox:auto" },
    { id: "rol_z", name: "qa", scope: { kind: "project", project: "prj_b" }, target: "vm:nod_1" },
  ];
  const users = sb.providerUsers(p, "sandbox:sbx_1", projects, roles);
  assert.deepEqual(users, ["New runs", "Atlas", "Birch", "Hive role in Atlas", "Workhorse role"]);
  assert.equal(new Set(users).size, users.length, "no one twice");
  // Roles default to none: the older three-argument call still reads projects and new runs alone.
  assert.deepEqual(sb.providerUsers(p, "sandbox:sbx_1", projects), ["New runs", "Atlas", "Birch"]);
  const uses = sb.providerUses(p, "sandbox:sbx_1", projects, roles);
  assert.deepEqual(uses.roles, [{ name: "Hive role in Atlas", alone: true }, { name: "Workhorse role", alone: false }]);
  assert.equal(uses.newRuns, "alone");
  assert.equal(sb.providerUses(p, "sandbox:sbx_2,sbx_1", projects, roles).newRuns, "list");
  assert.equal(sb.goneNote(uses.roles), "Lists try the rest; others fail until you choose another place");
  assert.equal(sb.goneNote([{ name: "Workhorse role", alone: false }]), "Try the rest of their list");
  assert.equal(sb.goneNote([]), "");
  // The other provider is used by none of these but the one that names it exactly.
  assert.deepEqual(sb.providerUsers({ id: "sbx_10" }, "sandbox:sbx_1", projects, roles), ["Cedar", "Reviewer role in Birch"]);
  // How a target names it: alone, in a list, or not at all.
  assert.equal(sb.namesProvider("sandbox:sbx_1", "sbx_1"), "alone");
  assert.equal(sb.namesProvider(" sandbox:sbx_2, sbx_1 ", "sbx_1"), "list");
  assert.equal(sb.namesProvider("sandbox:auto", "auto"), null, "`sandbox:auto` names no provider, whatever the id");
  for (const t of ["sandbox:auto", "sandbox:sbx_10", "node:sbx_1", "vm:sbx_1", "", null, undefined]) assert.equal(sb.namesProvider(t, "sbx_1"), null, String(t));
});

test("itm_01M9XH4NMVBA1SRHFH7X6WNK0T: the page and the rows read roles once for the area, and the removal lists them", () => {
  // One subscription for every row and page, never one per provider.
  assert.equal((S.match(/useRows\("role"/g) ?? []).length, 1);
  assert.match(S, /const roleRows = shared\(\(\) => useRows\("role", \(\) => \(\{ kind: "role" \}\)\)\);/);
  assert.equal((S.match(/providerRow\(p\(\), jobsOf\(str\(p\(\)\.id\)\), /g) ?? []).length, 2, "both lists of providers say what runs there, from the one live read");
  assert.match(S, /\{ name: "Roles", items: roles\.map\(\(r\) => r\.name\), n: roles\.length, note: goneNote\(roles\) \}/);
  // Locked words (rules): a machine, never a node, in what a person reads.
  const both = [{ name: "A", alone: true }, { name: "B", alone: false }];
  assert.doesNotMatch(sb.goneNote(both), /\bnodes?\b/i);
});

test("itm_01M9Y9Q9PVQWZF477T1GSJ26X6 M1: the removal's lead reads where new runs start, never a project named \"New runs\"", () => {
  const p = { id: "sbx_1", name: "boat.dev", count: 0 };
  const projects = [{ id: "prj_n", name: "New runs", target: "sandbox:sbx_1" }];
  const uses = sb.providerUses(p, "node:nod_1", projects, []);
  assert.equal(uses.newRuns, false);
  assert.deepEqual(sb.usersList(uses), ["New runs"], "the project's name, as it is");
  // Nothing runs there and new runs start elsewhere: the project is listed, nothing is said to move or stop.
  assert.equal(sb.removeLead(uses, 0), "Nothing runs there now, but these use it.");
  assert.equal(sb.removeLead(uses, 2), "These stop.");
  const atDefault = sb.providerUses(p, "sandbox:sbx_1", projects, []);
  assert.equal(sb.removeLead(atDefault, 0), "New runs fail until you choose another place.");
  assert.equal(sb.removeLead(sb.providerUses(p, "sandbox:sbx_1,sbx_2", projects, []), 0), "New runs try the rest of the list.");
  assert.equal(sb.removeLead(sb.providerUses(p, "node:nod_1", [], []), 0), "Nothing runs there now.");
  assert.doesNotMatch(S, /users\(\)\.includes\("New runs"\)/, "no string test of a name");
});

test("itm_01M9Y9Q9PVQWZF477T1GSJ26X6 P2-1: running jobs count as active for the removal's lead, as its list counts them", () => {
  const p = { id: "sbx_1", name: "boat.dev", count: 0 };
  const used = sb.providerUses(p, "node:nod_1", [{ id: "prj_a", name: "Atlas", target: "sandbox:sbx_1" }], []);
  const none = sb.providerUses(p, "node:nod_1", [], []);
  // No active sandboxes reported yet, but jobs run: they stop, with users or without.
  assert.equal(sb.activeCount(0, 2), 2);
  assert.equal(sb.removeLead(used, sb.activeCount(0, 2)), "These stop.");
  assert.equal(sb.removeLead(none, sb.activeCount(0, 1)), "These stop.");
  // Threads are the rest of `count` once its jobs are taken: never counted twice, never below either.
  assert.equal(sb.activeCount(3, 1), 3);
  assert.equal(sb.activeCount(1, 3), 3);
  // Nothing running, or a running count that is missing or not a number: what is there decides.
  for (const r of [0, undefined, null, "x", -4]) assert.equal(sb.activeCount(0, r), 0, String(r));
  assert.equal(sb.removeLead(used, sb.activeCount(0, undefined)), "Nothing runs there now, but these use it.");
  assert.equal(sb.removeLead(none, sb.activeCount(0, 0)), "Nothing runs there now.");
  assert.match(S, /const jobs = runningOf\(j\?\.running\);/, "the list's Jobs count reads it the same way");
});

test("itm_01M9Y9Q9PVQWZF477T1GSJ26X6 M2: a project's discussions pinned to a provider use it, and its removal says what becomes of them", () => {
  const p = { id: "sbx_1", name: "boat.dev", count: 0 };
  const projects = [
    { id: "prj_a", name: "Atlas", target: "node:nod_1", discussion_target: "sandbox:sbx_1" },
    { id: "prj_b", name: "Birch", discussion_target: "sandbox:sbx_2,sbx_1" },
    { id: "prj_c", name: "Cedar", discussion_target: "sandbox:sbx_10" },
    { id: "prj_d", name: "Dune", discussion_target: "sandbox:auto" },
    { id: "prj_old", name: "Old", state: "archived", discussion_target: "sandbox:sbx_1" },
  ];
  const uses = sb.providerUses(p, "node:nod_1", projects, []);
  assert.deepEqual(uses.projects, []);
  assert.deepEqual(uses.discussions, [{ name: "Atlas", alone: true }, { name: "Birch", alone: false }]);
  // Used only by discussions: never "Unused".
  const users = sb.usersList(uses);
  assert.deepEqual(users, ["Atlas discussions", "Birch discussions"]);
  // One pinned alone keeps its place and fails there; a list keeps the rest (`chain_without`).
  assert.equal(sb.goneNote(uses.discussions), "Lists try the rest; others fail until you choose another place");
  assert.equal(sb.removeLead(uses, 0), "Nothing runs there now, but these use it.");
  // A project whose runs and discussions both start there is listed under each.
  const twice = sb.providerUses(p, "node:nod_1", [{ id: "prj_a", name: "Atlas", target: "sandbox:sbx_1", discussion_target: "sandbox:sbx_1" }], []);
  assert.deepEqual(sb.usersList(twice), ["Atlas", "Atlas discussions"]);
});

test("itm_01M9Y9Q9PVQWZF477T1GSJ26X6 M3/M5: each removal note says what the hub does, and reads as the label before the names", () => {
  // A place that goes stays chosen: pinned alone, its runs fail; in a list, they try the rest.
  assert.equal(sb.goneNote([{ name: "Atlas", alone: true }]), "Fail until you choose another place");
  assert.equal(sb.goneNote([{ name: "Birch", alone: false }]), "Try the rest of their list");
  assert.doesNotMatch(S, /wherever there is room/, "nothing moves by itself");
  for (const w of ["Places", "Sandboxes"]) assert.doesNotMatch(source(`settings/${w}.tsx`), /[Nn]ew runs start (on \$|wherever)/, `${w} promises no move`);
  // `stopLine` writes "{note}: {names}": no note ends in a word that asks for an object ("choose: Tester role").
  for (const note of [
    sb.goneNote([{ name: "A", alone: true }]),
    sb.goneNote([{ name: "A", alone: true }, { name: "B", alone: false }]),
  ]) {
    assert.doesNotMatch(note, /\b(choose|to|for|of|the|a)$/i, note);
    assert.ok(note.length <= 80, `short: ${note}`);
  }
});

test("itm_01M9Y9Q9PVQWZF477T1GSJ26X6 M4: a project's role whose project is not read yet is \"in a project\", never a workspace role or an id", () => {
  const p = { id: "sbx_1", name: "boat.dev", count: 0 };
  const roles = [
    { id: "rol_1", name: "tester", scope: { kind: "project", project: "prj_late" }, target: "sandbox:sbx_1" },
    { id: "rol_2", name: "workhorse", scope: { kind: "workspace" }, target: "sandbox:sbx_1" },
    { id: "rol_3", name: "writer", scope: { kind: "project", project: "prj_blank" }, target: "sandbox:sbx_1" },
  ];
  // No project rows yet, and one read with no name.
  for (const projects of [[], [{ id: "prj_blank" }]]) {
    const users = sb.providerUsers(p, "node:nod_1", projects, roles);
    assert.deepEqual(users, ["Tester role in a project", "Workhorse role", "Writer role in a project"]);
    for (const u of users) assert.doesNotMatch(u, /prj_|undefined|null|in $/, u);
  }
  // Once the project is read, it is named.
  assert.deepEqual(sb.providerUsers(p, "node:nod_1", [{ id: "prj_late", name: "Cobalt" }], roles.slice(0, 1)), ["Tester role in Cobalt"]);
});

test("itm_01MA4WR7899877CGHXGD59H3AK: a provider's row says its threads and jobs running, and nothing else", () => {
  // Every count of threads and jobs, singular, plural and zero.
  const cases = [
    [83, 45, "83 threads and 45 jobs running"],
    [1, 45, "1 thread and 45 jobs running"],
    [83, 1, "83 threads and 1 job running"],
    [1, 1, "1 thread and 1 job running"],
    [83, 0, "83 threads running"],
    [1, 0, "1 thread running"],
    [0, 45, "45 jobs running"],
    [0, 1, "1 job running"],
    [0, 0, "Nothing running"],
  ];
  for (const [t, j, line] of cases) assert.equal(sb.providerStatusLine(t, j), line, `${t}, ${j}`);
  const p = { id: "sbx_1", name: "Home Sandbox", count: 57 };
  // The hub's own count of threads running wins over the provider's count.
  assert.deepEqual(sb.providerRunningCounts(p, { running: 45, threads_running: 83 }), { threads: 83, jobs: 45 });
  assert.deepEqual(sb.providerRunningCounts(p, { running: 0, threads_running: 0 }), { threads: 0, jobs: 0 }, "zero from the hub is zero, not the count");
  for (const [t, j, line] of cases) assert.equal(sb.providerRow(p, { running: j, threads_running: t }, { at: 0, of: 2 }).line, line, `${t}, ${j}`);
  // An older hub (no `threads_running`) or no live read yet: threads are the rest of `count` once its jobs are taken.
  assert.deepEqual(sb.providerRunningCounts(p, undefined), { threads: 57, jobs: 0 });
  assert.deepEqual(sb.providerRunningCounts(p, { running: 12 }), { threads: 45, jobs: 12 });
  assert.deepEqual(sb.providerRunningCounts(p, { running: 12, threads_running: null }), { threads: 45, jobs: 12 });
  assert.deepEqual(sb.providerRunningCounts({ ...p, count: 3 }, { running: 9 }), { threads: 0, jobs: 9 }, "never below zero");
  assert.equal(sb.providerRow({ ...p, count: 0 }, { running: 97 }, { at: 1, of: 2 }).line, "97 jobs running");
  assert.equal(sb.providerRow({ id: "sbx_2", name: "boat.dev" }, { running: 4 }, null).line, "4 jobs running");
  assert.equal(sb.providerRow(p, { running: 1 }, null).line, "56 threads and 1 job running");
  // Not a number, missing or negative: zero.
  for (const v of [undefined, null, "x", -4]) {
    assert.deepEqual(sb.providerRunningCounts({ ...p, count: v }, { running: v }), { threads: 0, jobs: 0 }, String(v));
    assert.equal(sb.providerRow({ ...p, count: v }, { running: v, threads_running: v }, null).line, "Nothing running", String(v));
  }
  // Never who uses it, "active", "Unused" or the old contradiction, in any case at all; never parts.
  for (const count of [0, 1, 57, undefined, null])
    for (const j of [undefined, { running: 0 }, { running: 5 }, { running: 5, threads_running: 2 }, { cooling_s: 0 }]) {
      const r = sb.providerRow({ ...p, count, use_for_heavy_jobs: true }, j, { at: 0, of: 2 });
      assert.deepEqual(r.parts, []);
      assert.doesNotMatch(r.line, /active|Unused|Heavy jobs|projects?|\(auto\)|Not used yet|Used by|\u00b7/, r.line);
      assert.match(r.line, /^(\d+ threads? and \d+ jobs? running|\d+ threads? running|\d+ jobs? running|Nothing running)$/, r.line);
    }
  // A provider in trouble still says its trouble, ahead of what runs there.
  assert.equal(sb.providerRow(p, { skipped_after_failures: true, failures: 2, running: 3, threads_running: 5 }, null).line, "2 errors in a row. New jobs skip it for now.");
  assert.deepEqual(sb.providerRow(p, { cooling_s: 4, running: 3, threads_running: 5 }, { at: 0, of: 2 }), { line: "Ran out of capacity. New jobs skip it for a few seconds.", parts: [], end: "Cooling down", fault: false });
});

test("itm_01MA0E2BKC0NXY0MBT0CWCRMDZ: `sandbox:auto` and heavy jobs are said on the provider's page, in one short part, never in the removal", () => {
  const home = { id: "sbx_home", name: "Home Sandbox", kind: "custom", capabilities: { endpoint: true }, count: 57 };
  const boat = { id: "sbx_boat", name: "boat.dev", kind: "integrated", plugin: "boat.dev", count: 97, use_for_heavy_jobs: true };
  const eleven = Array.from({ length: 11 }, (_, i) => ({ id: `prj_${i}`, name: `Project ${i}`, target: "sandbox:auto" }));
  const withOld = [...eleven, { id: "prj_old", name: "Old", target: "sandbox:auto", discussion_target: "sandbox:auto", state: "archived" }];
  // 11 projects on auto: one part, counted, with "(auto)" once.
  assert.deepEqual(sb.providerDisplayUsers(home, "node:nod_1", withOld, []), ["11 projects (auto)"]);
  // Heavy jobs too, before the auto part.
  assert.deepEqual(sb.providerDisplayUsers(boat, "node:nod_1", withOld, []), ["Heavy jobs", "11 projects (auto)"]);
  // Heavy jobs alone, and `use_for_heavy_jobs` only when it is true.
  assert.deepEqual(sb.providerDisplayUsers(boat, "node:nod_1", [], []), ["Heavy jobs"]);
  for (const v of [false, undefined, null, "true", 1]) assert.deepEqual(sb.providerDisplayUsers({ ...boat, use_for_heavy_jobs: v }, "node:nod_1", [], []), [], String(v));
  // One project on auto: by its name.
  const atlas = [{ id: "prj_a", name: "Atlas", target: " sandbox:auto " }];
  assert.deepEqual(sb.providerDisplayUsers({ ...home, count: 0 }, "node:nod_1", atlas, []), ["Atlas (auto)"]);
  // Pinned first, then where new runs start on auto.
  const pinned = [{ id: "prj_a", name: "Atlas", target: "sandbox:sbx_home" }];
  assert.deepEqual(sb.providerDisplayUsers(home, "sandbox:auto", pinned, []), ["Atlas", "New runs (auto)"]);
  // Discussions: one by its project's name, several counted; archived left out.
  const disc = [
    { id: "prj_a", name: "Atlas", target: "node:nod_1", discussion_target: "sandbox:auto" },
    { id: "prj_b", name: "Birch", discussion_target: "sandbox:auto" },
    { id: "prj_c", name: "Cedar", discussion_target: "sandbox:auto", state: "archived" },
  ];
  assert.deepEqual(sb.providerDisplayUsers(home, "node:nod_1", disc.slice(0, 1), []), ["Atlas discussions (auto)"]);
  assert.deepEqual(sb.providerDisplayUsers(home, "node:nod_1", disc, []), ["2 discussions (auto)"]);
  // Roles: one by its name and project, several counted; a role of an archived project left out.
  const projects = [{ id: "prj_a", name: "Atlas" }, { id: "prj_old", name: "Old", state: "archived" }];
  const roles = [
    { id: "rol_1", name: "workhorse", scope: { kind: "project", project: "prj_a" }, target: "sandbox:auto" },
    { id: "rol_2", name: "writer", scope: { kind: "project", project: "prj_old" }, target: "sandbox:auto" },
    { id: "rol_3", name: "reviewer", scope: { kind: "workspace" }, target: "sandbox:sbx_other" },
  ];
  assert.deepEqual(sb.providerDisplayUsers(home, "node:nod_1", projects, roles), ["Workhorse role in Atlas (auto)"]);
  const more = [...roles, { id: "rol_4", name: "hive", scope: { kind: "workspace" }, target: "sandbox:auto" }, { id: "rol_5", name: "qa", scope: { kind: "project", project: "prj_unread" }, target: "sandbox:auto" }];
  assert.deepEqual(sb.providerDisplayUsers(home, "node:nod_1", projects, more), ["3 roles (auto)"]);
  assert.deepEqual(sb.providerDisplayUsers(home, "node:nod_1", projects, [more[4]]), ["Qa role in a project (auto)"]);
  // Every kind at once: pinned, heavy jobs, then one auto part in its order.
  const all = [...eleven, { id: "prj_p", name: "Pinned", target: "sandbox:sbx_boat", discussion_target: "sandbox:auto" }];
  assert.deepEqual(sb.providerDisplayUsers(boat, "sandbox:auto", all, [roles[0], more[3]]), ["Pinned", "Heavy jobs", "New runs, 11 projects, Pinned discussions, 2 roles (auto)"]);
  // Nothing at all: empty, and the row falls back as before.
  assert.deepEqual(sb.providerDisplayUsers({ id: "sbx_x" }, "node:nod_1", [{ id: "prj_n", name: "N", target: "node:nod_1" }], []), []);
  // A provider that runs only jobs: `sandbox:auto` never starts there, so no auto part; heavy jobs and pins still said.
  const jobsOnly = { id: "sbx_jobs", name: "Job Pool", kind: "custom", fields: { active_count: true }, use_for_heavy_jobs: true, count: 4 };
  assert.deepEqual(sb.providerDisplayUsers(jobsOnly, "sandbox:auto", withOld, roles), ["Heavy jobs"]);
  assert.deepEqual(sb.providerDisplayUsers({ ...jobsOnly, use_for_heavy_jobs: false }, "sandbox:auto", withOld, []), []);
  assert.deepEqual(sb.providerDisplayUsers({ ...jobsOnly, capabilities: { endpoint: false } }, "node:nod_1", [{ id: "prj_j", name: "J", target: "sandbox:sbx_jobs" }, ...eleven], []), ["J", "Heavy jobs"]);
  assert.deepEqual(sb.providerDisplayUsers({ ...home, kind: "integrated", plugin: "other" , capabilities: undefined }, "sandbox:auto", eleven, []), []);
  // A list that names another provider is not auto.
  assert.deepEqual(sb.providerDisplayUsers(home, "sandbox:auto,sbx_x", [{ id: "prj_n", name: "N", target: "sandbox:sbx_x" }], []), []);

  // The removal is untouched: it reads only those that name the provider, as `sandbox_provider_gone` reaches them.
  const uses = sb.providerUses(boat, "sandbox:auto", all, [roles[0], more[3]]);
  assert.deepEqual(uses, { newRuns: false, projects: [{ name: "Pinned", alone: true }], discussions: [], roles: [] });
  assert.deepEqual(sb.usersList(uses), ["Pinned"]);
  assert.deepEqual(sb.providerUsers(home, "sandbox:auto", withOld, roles), []);
  assert.equal(sb.removeLead(sb.providerUses(home, "sandbox:auto", withOld, roles), 0), "Nothing runs there now.");
  assert.equal(sb.removeLead(sb.providerUses(home, "sandbox:auto", withOld, roles), 57), "These stop.");
  assert.equal(sb.removeLead(uses, 0), "Nothing runs there now, but these use it.");
});

test("itm_01MA0E2BKC0NXY0MBT0CWCRMDZ: the page says display users; the rows say what runs; the removal still reads `uses` alone", () => {
  assert.match(S, /const displayUsersOf = \(m: ReturnType<typeof useModel>, p: Row\) => providerDisplayUsers\(p, m\.workspace\(\)\?\.default_target, m\.projects\(\), roleRows\(\)\(\)\);/);
  assert.doesNotMatch(S, /providerRow\(p\(\), (usersList|displayUsersOf)\(/, "no list of providers names who uses it (itm_01MA4WR7899877CGHXGD59H3AK)");
  // The page: "Used by" draws display users as parts, else how many are active, else "None".
  assert.match(S, /<LRow name="Used by" value=\{displayUsers\(\)\.length \? <Parts parts=\{displayUsers\(\)\} \/> : activeNow\(\) \? `\$\{activeNow\(\)\} active` : "None"\} \/>/);
  // As the lists count it: a provider whose count is 0 (or not read yet) with jobs running is never "None".
  assert.match(S, /const activeNow = \(\) => activeCount\(runningNow\(\), jobs\(\)\?\.running\);/);
  // Both lists draw a row's status line alone (itm_01MA4WR7899877CGHXGD59H3AK), never parts, through `ProviderLine`:
  // the Places list with its Access chip (Thread Mobility S3), the Providers page with its max job size, GPU and
  // Access chips.
  assert.equal((S.match(/line=\{row\(\)\.parts\.length \? <Parts parts=\{row\(\)\.parts\} \/> : row\(\)\.line\}/g) ?? []).length, 0);
  assert.match(S, /line=\{<ProviderLine parts=\{ready\(\) \? row\(\)\.parts : \[\]\} text=\{ready\(\) \? row\(\)\.line : ""\} chips=\{accessChips\(p\(\), name\)\} \/>\}/);
  assert.match(S, /<ProviderLine parts=\{ready\(\) \? row\(\)\.parts : \[\]\} text=\{ready\(\) \? row\(\)\.line : ""\} chips=\{chips\(\)\} \/>/);
  assert.match(S, /const chips = \(\) => \[\.\.\.sizeChips\(p\(\), integrated\(\), hasFeature\("sandbox_screens"\)\), \.\.\.accessChips\(p\(\), name\)\];/);
  assert.doesNotMatch(S, /<Parts parts=\{row\(\)\.parts\}/);
  // Parts stand apart with no character between (the copy floor), a comma for a screen reader alone.
  assert.match(S, /\{i > 0 \? <span class="u-sr">\{PART_SAID\}<\/span> : null\}/);
  assert.match(S, /const PART_SAID = ", ";/);
  const css = readFileSync(resolve(SRC, "design/r5b-ops.css"), "utf8");
  assert.match(css, /\.sbx-parts\{display:inline-flex;flex-wrap:wrap;[^}]*column-gap:14px/);
  // A part longer than its line wraps inside its column, never past it nor cut (A20); in Used by it keeps to the end.
  assert.match(css, /\.sbx-part\{white-space:normal;min-width:0;overflow-wrap:anywhere\}/);
  assert.match(css, /\.us-row-v>\.sbx-parts\{justify-content:flex-end;text-align:end\}/);
  assert.doesNotMatch(css, /\.sbx-part\{[^}]*nowrap/);
  // The removal: its lead and its list read `uses()`, never the display list.
  assert.match(S, /const uses = \(\) => usesOf\(m, p\(\)\);/);
  // Its lead and its "Threads" and "Jobs" count what runs there as the row does (`providerRunningCounts`).
  assert.match(S, /lead=\{removeLead\(uses\(\), removingNow\(\)\)\}/);
  assert.match(S, /const \{ threads, jobs: running \} = providerRunningCounts\(p\(\), jobs\(\)\);\s*return threads \+ running;/);
  assert.match(S, /const running = providerRunningCounts\(p\(\), jobs\(\)\);/);
  assert.match(S, /\{ name: "Threads", n: running\.threads \},\s*\{ name: "Jobs", n: running\.jobs \},/);
  assert.match(S, /const \{ projects, discussions, roles \} = uses\(\);/);
  assert.doesNotMatch(S, /removeLead\(displayUsers/);
  assert.doesNotMatch(S, /Not used yet|Nothing yet|`Used by /);
});

test("Settings 14: a failing provider is a fault, one cooling down is not, each with its line", () => {
  const p = { id: "sbx_1", name: "Spare", count: 0 };
  assert.deepEqual(sb.providerRow(p, { skipped_after_failures: true, failures: 3 }, { at: 0, of: 2 }), { line: "3 errors in a row. New jobs skip it for now.", parts: [], end: "Failing", fault: true });
  assert.equal(sb.providerTrouble({ skipped_after_failures: true }).line, "Errors in a row. New jobs skip it for now.");
  assert.deepEqual(sb.providerRow(p, { cooling_s: 12 }, { at: 1, of: 2 }), { line: "Ran out of capacity. New jobs skip it for a few seconds.", parts: [], end: "Cooling down", fault: false });
  assert.equal(sb.providerTrouble({ cooling_s: 0 }), null);
  assert.equal(sb.providerTrouble(undefined), null);
});

test("#6762 Minor 5: overflow is said and set only behind a provider that takes heavy jobs, never by place alone", () => {
  const own = { id: "sbx_own", use_for_heavy_jobs: false };
  const home = { id: "sbx_home", use_for_heavy_jobs: true };
  const spare = { id: "sbx_spare", use_for_heavy_jobs: true };
  // The demo's own is first and takes no heavy jobs: Home is the first that does, so it never takes overflow.
  assert.equal(sb.behindHeavy([own, home, spare], 0), false);
  assert.equal(sb.behindHeavy([own, home, spare], 1), false);
  assert.equal(sb.behindHeavy([own, home, spare], 2), true);
  // Once the first takes heavy jobs, the one behind it may take their overflow.
  assert.equal(sb.behindHeavy([{ ...own, use_for_heavy_jobs: true }, home], 1), true);
  assert.equal(sb.behindHeavy([home], 0), false);
  // The page reads it for both the jobs line and the Overflow field, never the bare place.
  assert.match(S, /jobsLine\(jobs\(\)!, behind\(\) && p\(\)\.use_for_heavy_jobs === true, aside\(\)\)/);
  assert.match(S, /<Show when=\{behind\(\)\}>\s*<LChoice\s*name="Overflow"/);
  assert.doesNotMatch(S, /const ranked = \(\) => at\(\) > 0/);
});

test("Delta 6: the jobs note, a budget's use with its words from half on, and main's bounds", () => {
  assert.equal(sb.jobsNote({ running: 11, max: 16, queued: 3 }), "11 of 16 jobs running, 3 queued");
  assert.equal(sb.jobsNote({ running: 90, max: "unlimited", queued: 0 }), "90 jobs running, unlimited, 0 queued");
  assert.deepEqual(sb.budgetWords(60, 120), { line: "60 of 120 minutes", word: "Over half used", fault: false });
  assert.deepEqual(sb.budgetWords(104.5, 120), { line: "104 of 120 minutes", word: "Nearly used up", fault: false });
  assert.deepEqual(sb.budgetWords(121, 120), { line: "121 of 120 minutes", word: "Used up", fault: true });
  assert.deepEqual(sb.budgetWords(50, null), { line: "", word: "", fault: false });
  assert.deepEqual(sb.wholeIn("64", 1, 64, 0), { n: 64 });
  assert.deepEqual(sb.wholeIn("65", 1, 64, 0), { bad: true });
  assert.deepEqual(sb.wholeIn("", 0, 3600, 90), { n: 90 });
  // A budget's text: blank is none, a whole number of minutes up to the most, else what is wrong.
  assert.equal(sb.budgetProblem("", "Daily"), "");
  assert.equal(sb.budgetProblem("120", "Monthly"), "");
  assert.match(sb.budgetProblem("lots", "Daily"), /^Daily minutes is 0 to \d+, or blank for no budget$/);
  assert.match(sb.budgetProblem("1.5", "Monthly"), /^Monthly minutes is 0 to/);
});

test("P2-5: Stop is decided by whether the provider resumes a thread's sandbox, not by can_wake", () => {
  assert.equal(sb.providerResumes({ kind: "integrated", plugin: "boat.dev" }), true);
  assert.equal(sb.providerResumes({ kind: "custom", capabilities: { resume: true } }), true);
  assert.equal(sb.providerResumes({ kind: "custom", capabilities: { endpoint: true } }), false);
  assert.equal(sb.providerResumes({ kind: "custom" }), false);
  assert.equal(sb.providerResumes(null), false);
  // A running thread's sandbox on boat.dev: the hub says can_wake false (it is not asleep), yet it sleeps on Stop.
  const running = { kind: "thread", state: "running", can_wake: false };
  assert.equal(sb.stopLead(running, true), "It sleeps until its thread needs it.");
  assert.equal(sb.stopAsks(running, true), false, "sleeps unasked");
  assert.equal(sb.stopLead(running, false), "It can't be woken again.");
  assert.equal(sb.stopAsks(running, false), true);
  assert.equal(sb.stopLead({ kind: "job" }, true), "The job in it ends.");
  assert.equal(sb.stopAsks({ kind: "job" }, true), true);
  assert.equal(sb.destroyLead({ kind: "job" }), "The job in it ends. Unsynced work is lost.");
  assert.equal(sb.destroyLead({ kind: "thread" }), "Unsynced work is lost.");
  assert.doesNotMatch(S, /s\(\)\.can_wake === true \? void/, "no Stop decided by can_wake");
  assert.match(S, /const stop = \(\) => \(stopAsks\(s\(\), resumes\(\)\) \? setAsking\("stop"\) : void act\("stop"\)\);/);
  assert.match(S, /lead=\{stopLead\(s\(\), resumes\(\)\)\}/);
});

test("itm_01MAZH3BJTYZ07K8HA73SCPC59: stopping a kept sandbox with no snapshots says it is erased, in both Stop dialogs", () => {
  const off = { kind: "job", state: "running", snapshots: false };
  const ERASES = "Snapshots are off, so stopping erases it. Any job in it ends. Unsynced work is lost.";
  for (const resumes of [true, false]) {
    assert.equal(sb.stopLead(off, resumes), ERASES);
    assert.equal(sb.stopAsks(off, resumes), true, "never stopped unasked");
  }
  assert.equal(sb.stopErases(off), true);
  // Said only when the hub says `false`: an older hub, or one with its snapshots on, reads as before.
  for (const snapshots of [undefined, null, true, "false", 0]) {
    assert.equal(sb.stopErases({ kind: "job", snapshots }), false, String(snapshots));
    assert.equal(sb.stopLead({ kind: "job", snapshots }, true), "The job in it ends.", String(snapshots));
  }
  // A thread's sandbox is checkpointed as it sleeps, whatever it says; one of no kind is not known to be a job's.
  for (const kind of ["thread", undefined]) {
    assert.equal(sb.stopErases({ kind, snapshots: false }), false);
    assert.equal(sb.stopLead({ kind, snapshots: false }, true), "It sleeps until its thread needs it.");
  }
  // Both Stop dialogs, the phone row's and the page's, press as Destroy's does when it erases.
  const list = S.slice(S.indexOf("function SandboxList("), S.indexOf("export const rankWords"));
  const page = S.slice(S.indexOf("function SandboxPage("));
  const dialogs = (src) => (src.match(/<Confirm\b[\s\S]*?\/>/g) ?? []).filter((c) => c.includes("stopLead("));
  assert.equal(dialogs(S).length, 2);
  assert.match(dialogs(list)[0], /lead=\{stopping\(\) \? stopLead\(stopping\(\)!\.s, resumes\(\)\) : ""\}[\s\S]*strong=\{stopping\(\) \? stopErases\(stopping\(\)!\.s\) : false\}/);
  assert.match(dialogs(page)[0], /lead=\{stopLead\(s\(\), resumes\(\)\)\}[^>]*strong=\{stopErases\(s\(\)\)\}/);
  // The page's fact: a label and a word, and no row at all otherwise.
  assert.match(page, /\["Snapshots", s\(\)\.snapshots === false \? "Off" : ""\]/);
});

/** What `const <name> = …` inside a component of `Sandboxes.tsx` is, from its source, with what it closes over given. */
function inner(within, name, until, closes) {
  const from = S.indexOf(`const ${name} = `, S.indexOf(`function ${within}(`));
  const src = S.slice(from, S.indexOf(until, from));
  assert.ok(from > 0 && src.length > 0 && src.length < 4000, `${within}'s ${name}`);
  const js = ts.transpileModule(src, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  return new Function(...Object.keys(closes), `${js}\nreturn ${name};`)(...Object.values(closes));
}

test("itm_01MAZH3BJTYZ07K8HA73SCPC59: a phone row read first without `snapshots` asks with the erase words once a read says them", () => {
  const asked = [], sent = [];
  const moreOf = inner("SandboxList", "moreOf", "// The live list (7.12)", {
    str,
    props: { list: "live" },
    phone: () => true,
    terminalOf: () => null,
    F: () => ({ stop_action: true }),
    rowBusy: () => false,
    rowAct: (...a) => sent.push(a),
    resumes: () => true,
    setStopping: (x) => asked.push(x),
    openTerminal: () => assert.fail("no terminal here"),
    stopErases: sb.stopErases,
    stopAsks: sb.stopAsks,
  });
  const stable = sb.stableRows();
  const read = (s) => stable([{ key: s.id, cells: ["docker compose up", "Job", "Running"], line: "Job \u00b7 Running", more: moreOf(s, "docker compose up") }])[0];
  const press = (row) => (row.more.onSelect(row.more.items.find((i) => i.label === "Stop").value), asked.at(-1).s);
  const s = { id: "bx_1", kind: "job", state: "running" };
  const first = read({ ...s });
  assert.equal(sb.stopLead(press(first), true), "The job in it ends.");
  const second = read({ ...s, snapshots: false });
  assert.notEqual(second, first, "the same words, and a new row");
  assert.equal(sb.stopLead(press(second), true), "Snapshots are off, so stopping erases it. Any job in it ends. Unsynced work is lost.");
  assert.equal(sb.stopErases(press(second)), true);
  assert.equal(read({ ...s, snapshots: false }), second, "a read that changes nothing keeps the row");
  assert.deepEqual(sent, [], "never stopped unasked");
});

test("itm_01MAZH3BJTYZ07K8HA73SCPC59: a Stop that erases leaves the sandbox's page for its provider's list, as Destroy does", async () => {
  /** What pressing `what` does on the page of `row`, and what the row says once the hub has answered. */
  const after = async (what, row, { ok = true, left = false } = {}) => {
    const did = [];
    let now = row;
    const act = inner("SandboxPage", "act", "// A thread's sandbox on a provider", {
      str,
      hubWords,
      props: { id: "bx_1", go: "go" },
      p: () => ({ id: "sbx_1" }),
      s: () => now,
      name: () => "docker compose up",
      n: 0,
      alive: !left,
      setAsking: () => {},
      setPending: () => {},
      setWhy: (w) => w && did.push(["why", w]),
      // By the time it is answered a read may have found it gone: what it was is read before the send.
      send: (command, args) => (did.push([command, !!args.kill]), (now = {}), { answer: Promise.resolve({ ok }) }),
      toast: (w) => did.push(["toast", w]),
      load: () => did.push(["load"]),
      toSandboxes: (...a) => did.push(["to", ...a]),
      stopErases: sb.stopErases,
    });
    await act(what);
    return did;
  };
  const off = { kind: "job", state: "running", snapshots: false };
  const to = ["to", "go", "sbx_1"];
  assert.deepEqual(await after("stop", off), [["sandbox.stop", false], ["toast", "docker compose up stopped"], to]);
  assert.deepEqual(await after("destroy", off), [["sandbox.stop", true], ["toast", "docker compose up destroyed"], to]);
  // One that is only stopped, or woken, or that the hub refused to stop, keeps its page.
  assert.deepEqual(await after("stop", { kind: "job", state: "running" }), [["sandbox.stop", false], ["toast", "docker compose up stopped"], ["load"]]);
  assert.deepEqual(await after("stop", { kind: "thread", state: "running", snapshots: false }), [["sandbox.stop", false], ["toast", "docker compose up stopped"], ["load"]]);
  assert.deepEqual(await after("wake", off), [["sandbox.wake", false], ["load"]]);
  assert.deepEqual((await after("stop", off, { ok: false })).map(([w]) => w), ["sandbox.stop", "why"]);
  assert.deepEqual(await after("stop", off, { left: true }), [["sandbox.stop", false]], "a member who has left is not moved");
});

test("P1-6: a write from a row answers in the ledger's words, and a refused one puts the row back to what is saved", async () => {
  answer = { ok: true };
  assert.equal(await sb.wrote("sandbox_provider.update", {}, "Not saved"), true);
  answer = { ok: false, reason: "Daily minutes is too many" };
  assert.equal(await sb.wrote("sandbox_provider.update", {}, "Not saved"), "Daily minutes is too many");
  answer = { ok: false };
  assert.equal(await sb.wrote("sandbox_provider.reorder", {}, "Not moved"), "Not moved");
  answer = new Error("down");
  assert.equal(await sb.wrote("sandbox_provider.reorder", {}, "Not moved"), "Couldn't reach your hub. Try again.");
  answer = { ok: true };
  // Priority is the ledger's choice: refused, it goes back to the saved rank and a toast says so (LChoice).
  assert.match(S, /<LChoice name="Priority" value=\{String\(at\(\)\)\} refused="Not moved" options=\{[^\n]*?\} onChange=\{\(v\) => rankTo\(Number\(v\)\)\} \/>/);
  assert.match(S, /return wrote\("sandbox_provider\.reorder", \{ providers: ids \}, "Not moved"\);/);
  // A count shows what was stepped until the hub answers; refused, what is saved again, and a toast: Form's HeldCount
  // (one for Places and Sandboxes, #22644 M8), each of this page's counts saying "Not saved" when the hub names nothing.
  const F = source("settings/Form.tsx");
  const held = F.slice(F.indexOf("export function HeldCount("), F.indexOf("\n}\n", F.indexOf("export function HeldCount(")));
  assert.match(held, /if \(w === true\) return;\s*setShown\(null\);\s*toast\(\{ text: typeof w === "string" && w \? w : \(props\.refused \?\? "Not changed"\), tone: "fault" \}\);/);
  // A change made elsewhere that comes in the same read again as a step's own write shows (heldSteps, #23779 Minor 3).
  assert.match(held, /createEffect\(\s*\(\) => props\.saved,\s*\(saved, was\) => void \(steps\.keeps\(saved, was\) \|\| setShown\(null\)\),\s*\);/);
  assert.doesNotMatch(S, /function HeldCount\(/);
  assert.equal((S.match(/<HeldCount\b/g) ?? []).length, 3);
  for (const count of S.match(/<HeldCount\b[\s\S]*?\/>/g) ?? []) assert.ok(count.includes('refused="Not saved"'), count.slice(0, 60));
  // No form seeded once: every job and budget field is its own row, written alone, read from the live row.
  assert.doesNotMatch(S, /Unsaved changes|function LimitsForm|function ProviderSheet/);
  for (const w of ["setJobs(n)", "update({ max_jobs: to }", "update({ overflow: v }", "update({ overflow_wait_s: n }", "update({ daily_minutes: minutes(v) }", "update({ monthly_minutes: minutes(v) }"]) assert.ok(S.includes(w), w);
  assert.match(S, /saved=\{Number\(limits\(\)\.max_jobs \?\? jobs\(\)\?\.max \?\? 8\) \|\| 8\}/);
  assert.match(S, /value=\{str\(limits\(\)\.overflow\) \|\| "after_wait"\}/);
  // The workspace's most at once: 1 to 10000, its default sent as 0.
  assert.match(S, /<HeldCount\s+name="Max at once"\s+saved=\{Number\(j\(\)\.max\)\}\s+min=\{1\}\s+max=\{JOBS_MOST\}/);
  assert.match(S, /jobs_at_once: n === j\(\)\.hub_max \? 0 : n/);
  // Unlimited, on the workspace and on a provider: a switch of its own, sent as the word; off is the default again
  // (0), and the count is shown only while a number holds.
  assert.match(S, /jobs_at_once: on \? jobsAtOnceOn\(j\(\)\.hub_max\) : jobsAtOnceOff\(j\(\)\.hub_max\)/);
  // Each write reads the polled count again before the switch or count lets go (no bounce back for a read).
  assert.equal((S.match(/if \(w === true\) await live\.load\(\);/g) ?? []).length, 5, "Jobs' three, and Capacity's one on each page");
  assert.doesNotMatch(S, /void live\.load\(\);\s*return w;/);
  assert.match(S, /min=\{1\} max=\{JOBS_MOST\} refused="Not saved" write=\{\(n\) => setJobs\(n\)\}/);
  // A provider's switch and count read the workspace row alone, never the polled count (it lags a write).
  assert.match(S, /onChange=\{\(on\) => setJobs\(on \? UNLIMITED : 0\)\}/);
  assert.match(S, /checked=\{isUnlimited\(limits\(\)\.max_jobs\)\}/);
  assert.doesNotMatch(S, /isUnlimited\(limits\(\)\.max_jobs \?\? jobs\(\)\?\.max\)/);
  assert.match(S, /<Show when=\{!isUnlimited\(j\(\)\.max\)\}>\s*<HeldCount\s+name="Max at once"/);
  assert.match(S, /<Show when=\{!isUnlimited\(limits\(\)\.max_jobs\)\}>\s*<HeldCount name="Max jobs at once"/);
});

test("a pinned-only provider is said so, with the time it has left, until that is up", () => {
  const NOW = 1_800_000_000_000;
  const MIN = 60_000;
  const kept = { routing: "pinned_only" };
  const timed = { routing: "pinned_only", pinned_until: NOW + 28 * MIN };
  for (const l of [{}, { routing: "normal" }, { max_jobs: 3 }, { pinned_until: NOW + MIN }, { routing: "pinned_only", pinned_until: NOW }]) {
    assert.deepEqual([sb.pinnedOnly(l, NOW), sb.pinnedLeft(l, NOW)], [false, ""], JSON.stringify(l));
  }
  assert.deepEqual([sb.pinnedOnly(kept, NOW), sb.pinnedLeft(kept, NOW)], [true, ""]);
  assert.deepEqual([sb.pinnedOnly(timed, NOW), sb.pinnedLeft(timed, NOW)], [true, "28 m"]);
  // To the next whole minute: never "0 m" while it lasts, and over the moment it is.
  assert.equal(sb.pinnedLeft(timed, NOW + 27 * MIN + 1), "1 m");
  assert.equal(sb.pinnedLeft(timed, NOW + 28 * MIN - 1), "1 m");
  assert.equal(sb.pinnedOnly(timed, NOW + 28 * MIN), false);
  assert.equal(sb.pinnedLeft({ ...timed, pinned_until: NOW + 95 * MIN }, NOW), "1 h 35 m");
  // Its row ends in it, in place of its rank.
  assert.deepEqual([sb.asideParts(""), sb.asideParts("28 m")], [["Pinned only"], ["Pinned only", "28 m left"]]);
  // Its jobs line says it in place of its overflow, which it does not take: the time left is Auto-reset's alone.
  const j = { running: 1, max: 8, queued: 0, overflow: "when_full" };
  assert.equal(sb.jobsLine(j, true), "1 of 8, overflow when full");
  for (const behind of [true, false]) assert.equal(sb.jobsLine(j, behind, true), "1 of 8, pinned only");
});

test("a pinned-only provider's row ends in that, not in a rank it takes no failover by; trouble and a row held still say theirs", () => {
  const ends = /value=\{order\.lifted\(\) \? rankWords\(order\.at\(id, i\(\)\)\) : row\(\)\.end \|\| \(aside\.on\(\) \? <Parts class="sbx-aside" parts=\{asideParts\(aside\.left\(\)\)\} \/> : undefined\)\}/g;
  assert.equal((S.match(ends) ?? []).length, 2, "both lists of providers");
  assert.equal((S.match(/aside\.on\(\) \? null : \{ at: order\.at\(id, i\(\)\), of: list\(\)\.length \}/g) ?? []).length, 2);
  // With no rank a row ends in nothing of its own, but in its trouble all the same.
  assert.equal(sb.providerRow({ id: "a" }, { running: 0 }, null).end, "");
  assert.equal(sb.providerRow({ id: "a" }, { running: 0, cooling_s: 5 }, null).end, "Cooling down");
  // On the phone its time left stands under the words, and every chip under the status, on every row alike.
  const css = source("design/r5b-ops.css");
  assert.match(css, /html\[data-u-at="phone"\] \.us-row-v>\.sbx-parts\.sbx-aside\{flex-direction:column;align-items:flex-end;row-gap:0\}/);
  assert.match(css, /html\[data-u-at="phone"\] \.sbx-line:has\(>\.sbx-chips\)\{flex-direction:column;align-items:flex-start\}/);
  assert.match(S, /<Show when=\{props\.chips\.length\}>\s*<span class="sbx-chips">/);
});

test("Auto-reset offers each length of time from now, and first the time one set already ends at", () => {
  const lengths = [["0", "Never"], ["900", "15 minutes"], ["1800", "30 minutes"], ["3600", "1 hour"], ["7200", "2 hours"], ["14400", "4 hours"], ["86400", "24 hours"]];
  assert.deepEqual(sb.autoResetChoices("").map((o) => [o.value, o.name]), lengths);
  assert.deepEqual(sb.autoResetChoices("14:32").map((o) => [o.value, o.name]), [["at", "At 14:32"], ...lengths]);
  // Made again only as they change, never each second (an open menu would lose its place); the time it ends at sends nothing.
  assert.match(S, /const resetOptions = createMemo\(\(\) => autoResetChoices\(resets\(\)\)\);/);
  assert.match(S, /const resets = createMemo\(/);
  assert.match(S, /options=\{resetOptions\(\)\}/);
  assert.match(S, /onChange=\{\(v\) => v === "at" \|\| update\(\{ routing: "pinned_only", pinned_for_s: Number\(v\) \}, "Not saved"\)\}/);
});

test("routing is drawn, sent and found only where the hub says it has it", () => {
  assert.match(S, /const routes = \(\) => hasFeature\("sandbox_provider_pinned_only"\);/);
  // Everything drawn of it reads a provider's limits through the one gate, and only of one that takes heavy jobs.
  assert.match(S, /const limits = \(p: Row\): Row => \(routes\(\) && p\.use_for_heavy_jobs === true \? limitsOf\(m\.workspace\(\), str\(p\.id\)\) : \{\}\);/);
  assert.equal((S.match(/const pinned = usePinned\(list\);/g) ?? []).length, 3, "both lists of providers, and a provider's page");
  assert.equal((S.match(/pinned(Only|Left)\(/g) ?? []).length, 3, "read there alone");
  assert.match(S, /<Show when=\{routes\(\) && p\(\)\.use_for_heavy_jobs === true\}>\s*<LChoice\s+name="Heavy-job routing"/);
  // With nowhere else for the rest to go it starts with an hour: with no end, those waiting would fail at once.
  assert.match(S, /const PINNED_ALONE_S = 3600;/);
  assert.match(S, /onChange=\{\(v\) => update\(v === "pinned_only" && !elsewhere\(\) \? \{ routing: v, pinned_for_s: PINNED_ALONE_S \} : \{ routing: v \}, "Not saved"\)\}/);
  assert.match(S, /<Show when=\{aside\(\)\}>\s*<LChoice\s+name="Auto-reset"/);
  assert.ok(!sb.sandboxesIndex().some((f) => /pinned only/.test(f.words)), "not found on a hub that says nothing of it");
  offers.add("sandbox_provider_pinned_only");
  try {
    assert.match(sb.sandboxesIndex().find((f) => f.path.join("/") === "sandboxes").words, / pinned only routing reserve$/);
  } finally {
    offers.clear();
  }
});

test("Unlimited job caps: said as unlimited in a provider's line, and never a cap note past what a number can be", () => {
  assert.equal(sb.UNLIMITED, "unlimited");
  assert.equal(sb.isUnlimited("unlimited"), true);
  assert.equal(sb.isUnlimited(64), false);
  assert.equal(sb.isUnlimited(undefined), false);
  assert.equal(sb.jobsLine({ running: 120, max: "unlimited", queued: 0 }, false), "120 running, unlimited");
  assert.equal(sb.jobsLine({ running: 3, max: 8, queued: 1 }, false), "3 of 8, 1 waiting");
  // The workspace unlimited: nothing is below a provider total.
  assert.equal(sb.capNote({ running: 0, max: "unlimited", max_set: true, hub_max: 64, queued: 0, cap_blocked: 0, providers_max: "unlimited", providers: [] }), "");
  // A number below an unlimited provider: said as below an unlimited total.
  assert.equal(sb.capNote({ running: 0, max: 10, max_set: true, hub_max: "unlimited", queued: 0, cap_blocked: 0, providers_max: "unlimited", providers: [] }), "Below provider total (unlimited)");
  // No 64 ceiling on the total said.
  assert.equal(sb.capNote({ running: 0, max: 64, max_set: true, hub_max: 120, queued: 0, cap_blocked: 0, providers_max: 120, providers: [] }), "Below provider total (120)");
  assert.equal(sb.capNote({ running: 0, max: 200, max_set: true, hub_max: 120, queued: 0, cap_blocked: 0, providers_max: 120, providers: [] }), "");
  // Unlimited off: the default again (0), or the floor (16) when the default is unlimited too.
  assert.equal(sb.jobsAtOnceOff(28), 0);
  assert.equal(sb.jobsAtOnceOff("unlimited"), 16);
  // Unlimited on: the word, or the default again (0) when the default is unlimited already, so it keeps following.
  assert.equal(sb.jobsAtOnceOn(28), "unlimited");
  assert.equal(sb.jobsAtOnceOn("unlimited"), 0);
  assert.equal(sb.JOBS_MOST, 10000);
});

test("P1-6: a table's rows stay the same objects while what they say stays the same", () => {
  const stable = sb.stableRows();
  const a = stable([{ key: "1", cells: ["one", "Running"] }, { key: "2", cells: ["two", "Sleeping"] }]);
  const b = stable([{ key: "1", cells: ["one", "Running"] }, { key: "2", cells: ["two", "Running"] }]);
  assert.equal(a[0], b[0], "unchanged row kept");
  assert.notEqual(a[1], b[1], "a changed row is new");
  const c = stable([{ key: "2", cells: ["two", "Running"] }]);
  assert.equal(c[0], b[1]);
});

test("P2-12: the attach pages are routed, each finish says its toast, and nothing moves a member who has left", () => {
  assert.match(S, /if \(b === "attach"\)[\s\S]{0,260}return <IntegratedPage go=\{props\.go\} slug=\{b\} \/>;/);
  for (const t of ["said: (name) => `${name || \"The provider\"} connected`", 'said: (name) => `${name || "The plugin"} attached`', "toast(props.said(str(to.name)))", "toast(`${name} removed`)", "toast(`${was} stopped`)", "toast(`${was} destroyed`)"]) assert.ok(S.includes(t), t);
  // Each finish checks the page is still the member's before it goes anywhere.
  assert.match(S, /onCleanup\(\(\) => \{\s*alive = false;\s*clearTimeout\(timer\);\s*\}\);/, "BoatPage and AttachPage, through useNewProvider");
  assert.match(S, /if \(ended \|\| !alive\) return;/);
  assert.ok((S.match(/onCleanup\(\(\) => void \(alive = false\)\)/g) ?? []).length >= 1, "ProviderPage");
  assert.match(S, /onCleanup\(\(\) => void \(\(alive = false\), n\+\+\)\);/, "SandboxPage");
  assert.match(S, /if \(!alive\) return;\s*setPending\(""\);/);
  assert.match(S, /if \(alive\) toSandboxes\(props\.go\);/);
  // A late read never writes over a newer answer: the page, the list and the jobs each keep their own sequence.
  assert.match(S, /if \(mine !== n \|\| !alive\) return;/);
  // The jobs: one shared read at a time (itm_01MA4WR7899877CGHXGD59H3AK), a second ask joining it, so its answer is
  // always the newest: no sequence of its own to check (itm_01MA6RDC8R68ABKDA82CYM8HCG cleanup).
  assert.match(S, /\.then\(\(a\) => \{\s*jobsPoll\.at = Date\.now\(\);\s*jobsPoll\.failed = 0;\s*setJobsNow\(/);
  assert.doesNotMatch(S, /jobsPoll\.seq/);
  assert.match(S, /if \(mine !== n\) return;\s*setGot\(a\);/);
  // A press stales any read already out.
  assert.match(S, /setPending\(what\);\s*\/\/[^\n]*\n\s*n\+\+;/);
});

test("itm_01MA4WR7899877CGHXGD59H3AK: every page that shows jobs shares one poll, kept across pages", () => {
  // One signal for the whole area, made once at the module's top, never per page.
  assert.equal((S.match(/createSignal<JobsNow \| null>/g) ?? []).length, 1);
  assert.match(S, /^const \[jobsNow, setJobsNow\] = createSignal<JobsNow \| null>\(null, \{ ownedWrite: true \}\);$/m);
  // Counted in and out: the timer and the listener start with the first page shown and stop with the last.
  assert.match(S, /if \(jobsPoll\.shown\+\+ === 0\) document\.addEventListener\("visibilitychange", jobsVisible\);/);
  assert.match(S, /if \(--jobsPoll\.shown > 0\) return;/);
  assert.match(S, /document\.removeEventListener\("visibilitychange", jobsVisible\);/);
  // A read on its way is joined, never doubled; a page opened just after another reads nothing new.
  assert.match(S, /if \(jobsPoll\.inFlight\) return jobsPoll\.inFlight;/);
  assert.match(S, /if \(Date\.now\(\) - jobsPoll\.at > JOBS_FRESH_MS\) void loadJobsNow\(\);/);
  // M-2: counted in only while enabled (compared, so a change of the providers alone never counts it out and in), and
  // out once with the page; the two lists poll only with a provider to count.
  assert.match(S, /function useJobsNow\(enabled: \(\) => boolean = \(\) => true\) \{\s*const on = createMemo\(\(\) => enabled\(\)\);\s*createEffect\(on, \(yes\) => \{\s*if \(!yes\) return;\s*jobsShown\(\);\s*return jobsHidden;\s*\}\);/);
  assert.equal((S.match(/const live = useJobsNow\(\(\) => list\(\)\.length > 0\);/g) ?? []).length, 2, "Places' section and the Providers page");
  assert.equal((S.match(/const live = useJobsNow\(\);/g) ?? []).length, 1, "a provider's page, only ever of one there is");
  assert.match(S, /export function SandboxesSection[\s\S]{0,200}const live = useJobsNow\(/);
  // M-3: a failed read or a missing answer is caught whole. R-1 (itm_01MA6RDC8R68ABKDA82CYM8HCG): only an answer counts
  // as loaded at once; a failure only when it is the second in a row, so a first read refused `offline` on a reload
  // (the line not open yet) never flashes the provider's own count before the answer.
  assert.match(S, /setJobsNow\(\(a\?\.sandbox_jobs as JobsNow \| undefined\) \?\? null\);\s*setJobsLoaded\(true\);\s*\}\)\s*\.catch\(\(\) => \{/);
  assert.match(S, /\.catch\(\(\) => \{[^}]*if \(\+\+jobsPoll\.failed >= JOBS_FAILS_SHOWN\) setJobsLoaded\(true\);\s*\}\)/);
  assert.match(S, /^const JOBS_FAILS_SHOWN = 2;$/m);
  assert.doesNotMatch(S, /\.finally\(\(\) => \{[^}]*setJobsLoaded/, "never loaded just for having come back");
  assert.equal((S.match(/setJobsLoaded\(/g) ?? []).length, 2, "an answer, or the second failure in a row");
  // R-1: a line that opens reads them at once (not at the next tick), only while a page shows them, the app in view.
  assert.match(S, /import \{ link, read, send, the, useRows, useRowsLoaded \} from "\.\.\/sync";/);
  assert.match(S, /createEffect\(link, \(\) => void \(on\(\) && !document\.hidden && loadJobsNow\(\)\), \{ defer: true \}\);/);
  // M-1: a row says nothing until the first read is back (or the stand-in is up): never a count guessed from `count` first.
  assert.match(S, /return \{ now: jobsNow, load: reloadJobsNow, loaded: jobsLoaded \};/);
  assert.equal((S.match(/const ready = \(\) => Boolean\(standIn\(\)\) \|\| live\.loaded\(\);/g) ?? []).length, 2);
  // Both lists (Places' through `ProviderLine` too, for its Access chip): the status waits, the chips do not.
  assert.equal((S.match(/text=\{ready\(\) \? row\(\)\.line : ""\}/g) ?? []).length, 2);
});

test("Settings 14: the page names, the wide measure and the finds, as the shell reads them", () => {
  assert.equal(sb.sandboxesTitle([]), "Cloud sandboxes");
  assert.equal(sb.sandboxesTitle(["add"]), "Add cloud sandboxes");
  assert.equal(sb.sandboxesTitle(["add", "boat"]), "boat.dev");
  assert.equal(sb.sandboxesTitle(["add", "attach"]), "Attach a plugin");
  assert.equal(sb.sandboxesTitle(["add", "attach", "/opt/pill-sandbox-spare"]), "Attach a plugin");
  assert.equal(sb.sandboxesTitle(["add", "attach", "folder"]), "Attach a plugin");
  assert.equal(sb.sandboxesTitle(["add", "nope"]), "Not found");
  // The page above: a choice made in Attach a plugin is that page still, and `managed` names none.
  for (const [path, up] of [[["add"], []], [["add", "attach"], ["add"]], [["add", "attach", "folder"], ["add"]], [["add", "boat"], ["add"]], [["sbx_1"], []], [["sbx_1", "vm_1"], ["sbx_1"]], [["managed", "hetzner-cloud"], []]]) assert.deepEqual(sb.sandboxesUp(path), up, path.join("/"));
  // Before the providers are read a provider's page waits under a plain name, never "Not found".
  assert.equal(sb.sandboxesTitle(["sbx_1"]), "Provider");
  sb.noteProviders([{ id: "sbx_1", name: "Spare pool" }], true);
  assert.equal(sb.sandboxesTitle(["sbx_1"]), "Spare pool");
  assert.equal(sb.sandboxesTitle(["sbx_gone"]), "Not found");
  assert.equal(sb.sandboxesTitle(["sbx_1", "sb-9"]), "Sandbox");
  sb.seenSandbox("sbx_1", { id: "sb-9", name: "Build box" });
  assert.equal(sb.sandboxesTitle(["sbx_1", "sb-9"]), "Build box");
  assert.equal(sb.sandboxesTitle(["sbx_1", "sb-9", "x"]), "Not found");
  // A provider removed while its page is open keeps its name: the page says it is gone under it.
  sb.noteProviders([], true);
  assert.equal(sb.sandboxesTitle(["sbx_1"]), "Spare pool");
  assert.equal(sb.sandboxesWide([]), true);
  assert.equal(sb.sandboxesWide(["sbx_1"]), true);
  assert.equal(sb.sandboxesWide(["add"]), false);
  assert.equal(sb.sandboxesWide(["sbx_1", "sb-9"]), false);
  const finds = sb.sandboxesIndex();
  assert.ok(finds.some((f) => f.name === "Cloud sandboxes" && f.path.join("/") === "sandboxes"));
  assert.ok(finds.some((f) => f.name === "Spare pool" && f.path.join("/") === "sandboxes/sbx_1"));
});

test("Settings 14: drawn on the ledger's parts, mounted as the shell mounts it, and no drawer code left", () => {
  assert.match(S, /export function SandboxesArea\(props: AreaProps\)/);
  assert.match(S, /export function SandboxesSection\(props: \{ go: GoTo \}\)/);
  assert.doesNotMatch(S, /\b(AreaPage|Ledger|LeadRow|InfoRow|NotFound|ProviderRows|SandboxProviders|AddSandbox|ProviderSheet|JobsAtOnce|ProviderText|function Pool|SandboxStep)\b/);
  assert.doesNotMatch(S, /class="(plc|uap)/, "no layout borrowed from Places' container");
  for (const part of ["<LPage", "<LSection", "<LRows", "<LRow", "<LTable", "<LText", "<LSwitch", "<LChoice", "<HeldCount", "<LDanger", "<LEmpty"]) assert.ok(S.includes(part), part);
  assert.match(S, /<LRow name="Add a machine instead" onOpen=\{\(\) => props\.go\("places", \["add"\]\)\} \/>/);
  assert.match(S, /label="Create a plugin with an agent" sub="An agent builds and checks it with you" class="us-row asr" brief=\{\(\) => newSandboxPlugin\(spec\)\} close=\{leaveSettings\}/);
  assert.match(S, /<AttachPlugin kind="sandbox" done=\{done\} \/>/);
  assert.match(S, /<LText name="API key" kind="key"/, "a key is never shown again");
  assert.match(S, /stops=\{stops\(\)\}/, "Remove lists what stops");
  assert.match(S, /\{ name: "Projects", items: projects\.map\(\(x\) => x\.name\), n: projects\.length, note: goneNote\(projects\) \}/);
  assert.match(S, /\{ name: "Discussions", items: discussions\.map\(\(x\) => x\.name\), n: discussions\.length, note: goneNote\(discussions\) \}/);
  assert.match(S, /lead=\{removeLead\(uses\(\), removingNow\(\)\)\}/);
  for (const w of ["This sandbox is no longer here.", "This provider is no longer here.", "Nothing runs there now.", "New runs try the rest of the list."]) assert.ok(S.includes(w), w);
  // No "2 sandboxs running": nothing here pluralises by adding an s.
  assert.doesNotMatch(S, /sandboxs|plural\(/);
});

// ------------------------------------------------------------------ Extra round 1 (Review 2, #10280)

/** Every selector of every rule in one stylesheet's text, one by one (a rule's list split at its top-level commas). */
const selectorsIn = (text, file) => {
  const css = text.replace(/\/\*[\s\S]*?\*\//g, "");
  const out = [];
  // A rule's selector list: what stands before each "{" since the last "{", "}" or ";".
  for (const m of css.matchAll(/([^{};]+)\{/g)) {
    const list = m[1].trim();
    if (!list || list.startsWith("@")) continue;
    for (const sel of splitList(list)) out.push({ file, sel });
  }
  return out;
};
/** Every selector of every rule in the app's stylesheets, one by one. */
function selectors() {
  const dir = resolve(SRC, "design");
  return readdirSync(dir)
    .filter((n) => n.endsWith(".css"))
    .flatMap((f) => selectorsIn(asEnglish(readFileSync(join(dir, f), "utf8"), {}, AS_MARKUP), f));
}
/** The app's own utilities, the same wherever they stand: Places' container dressing them is no layout of a page's. */
const UTILITY = new Set(["btn", "pri", "ton", "ic", "s", "q", "sp", "why", "sr", "lk", "fld", "srch", "sw", "set", "stf", "stfa", "stfb", "u-btn", "us-row", "olk", "asl", "asr"]);

/** A selector with its functional pseudo-classes' bodies (`:not()`, `:is()`, `:where()`, `:has()`) cut out, innermost
 *  first until none is left: a class inside one no longer says which element the rule lands on. */
const unwrapped = (sel) => {
  let s = sel;
  for (let prev = ""; prev !== s; ) [prev, s] = [s, s.replace(/:(?:not|is|where|has)\([^()]*\)/g, "")];
  return s;
};
/** A rule scoped under one of `sections` by a compound of its own, not by one inside a `:not()`/`:is()`/`:where()`/`:has()`. */
const scopedElsewhere = (sel, sections) => sections.some((c) => new RegExp(`\\.${c}(?![\\w-])`).test(unwrapped(sel)));

test("P1-4: a section's exemption holds only where the section scopes the rule, never inside a functional pseudo-class", () => {
  const add = ["prc-add"];
  for (const sel of [".plc2 .prc-add .us-row-e", ".plc2 .prc-add>.btn", ".plc2 .prc-add:hover .us-row-e", ".plc2 .prc-add:not(.x) .us-row-e"])
    assert.ok(scopedElsewhere(sel, add), sel);
  for (const sel of [
    ".plc2 :not(.prc-add) .us-row-e",
    ".plc2 :is(.prc-add,.sbxj) .us-row-e",
    ".plc2 :where(.prc-add) .us-row-e",
    ".plc2:has(.prc-add) .us-row-e",
    ".plc2 :not(:is(.prc-add)) .us-row-e",
    ".plc2 .prc-adder .us-row-e",
  ])
    assert.ok(!scopedElsewhere(sel, add), sel);
});

test("P1-4: a rule's selector list splits at its top-level commas only, so nested pseudo-classes keep their scope", () => {
  assert.deepEqual(splitList(".a, .b:not(.c, :is(.d, .e)) .f,.g[title='x,y'] , .h"), [".a", ".b:not(.c, :is(.d, .e)) .f", ".g[title='x,y']", ".h"]);
  const css = `/* a, b { } */
.x, .plc2 .us-row-e:not(.prc-add, :is(.y)) { color: red; }
.plc2 :is(.prc-add, :not(.x)) .us-row-e, .z { color: blue; }`;
  const got = selectorsIn(css, "t.css").map((x) => x.sel);
  assert.deepEqual(got, [".x", ".plc2 .us-row-e:not(.prc-add, :is(.y))", ".plc2 :is(.prc-add, :not(.x)) .us-row-e", ".z"]);
  const add = ["prc-add"];
  // Each whole selector reaches scopedElsewhere(): the class inside the pseudo-class exempts neither, and `.plc2` stays.
  for (const sel of got.filter((s) => s.includes("prc-add"))) {
    assert.ok(!scopedElsewhere(sel, add), sel);
    assert.match(sel, /^\.plc2 /, sel);
  }
  // Every selector of the app's own stylesheets comes out whole: its parentheses and brackets balance, those quoted or
  // escaped (`.a\(`, `[aria-label="Open ("]`) not counted (css-selectors.test.mjs holds balanced() to both sides).
  const quoted = selectorsIn(`.a\\(, [aria-label="Open (, now"] .b, .c[title='x]'] { color: red; }`, "q.css");
  assert.deepEqual(quoted.map((x) => x.sel), [".a\\(", '[aria-label="Open (, now"] .b', ".c[title='x]']"]);
  for (const x of quoted) assert.ok(balanced(x.sel), `quoted or escaped, never cut: "${x.sel}"`);
  for (const cut of [".a:not(.b", ".a)", "[title=\"x]", ".a\\"]) assert.ok(!balanced(cut), `still cut: "${cut}"`);
  for (const x of selectors()) assert.ok(balanced(x.sel), `${x.file}: "${x.sel}" is cut mid-selector`);
});

test("P1-4: no class of the sandbox pages is one an old `.plc` or `.plc2` rule lays out", () => {
  const used = new Set([...S.matchAll(/class="([^"]+)"/g)].flatMap((m) => m[1].split(/\s+/)).filter((c) => c && !UTILITY.has(c)));
  assert.ok(used.has("sbxj") && used.has("sbxl") && used.has("sbxf") && used.has("sbxt"), [...used].join(" "));
  for (const gone of ["ppg", "sbjs", "psl", "pst", "sbth"]) assert.ok(!used.has(gone), `${gone} is still used`);
  // A rule scoped under a machine page's own section (RC-2's Add approval row, `.prc-add`) reaches no sandbox page: the
  // sandbox pages never render that section, which this holds, so its utilities stay dressed there and only there.
  const elsewhere = ["prc-add"];
  for (const c of elsewhere) assert.ok(!used.has(c), `${c} is used on the sandbox pages`);
  const held = selectors().filter((x) => /(^|[\s>+~(,])\.plc2?(?![\w-])/.test(x.sel) && !scopedElsewhere(x.sel, elsewhere));
  for (const c of used)
    for (const x of held) assert.doesNotMatch(x.sel, new RegExp(`\\.${c}(?![\\w-])`), `${x.file}: "${x.sel}" lays out .${c}`);
});

test("P2-4: the sandbox pages' sections stand in U5-A's column directly, 32 apart: no wrapper of their own", () => {
  for (const page of ["function SandboxesPage(", "function ProviderPage("]) {
    const body = S.slice(S.indexOf(page));
    const col = body.slice(body.indexOf("<LPage"), body.indexOf("</LPage>"));
    assert.doesNotMatch(col, /<div\b/, `${page} wraps its sections`);
  }
  assert.doesNotMatch(S, /id="pl-sbx"/);
});

test("P2-4: add/attach/<plugin> and add/attach/folder pick that plugin, or another folder, in the app's form", () => {
  assert.deepEqual(sb.attachPick(["add", "attach", "lark"]), { plugin: "lark" });
  assert.deepEqual(sb.attachPick(["add", "attach", "folder"]), { folder: true });
  for (const p of [["add", "attach"], ["add", "attach", ""], ["add", "boat", "x"], []]) assert.equal(sb.attachPick(p), null, p.join("/"));
  assert.equal(sb.sandboxesTitle(["add", "attach", "lark"]), "Attach a plugin");
  assert.equal(sb.sandboxesTitle(["add", "attach", "folder"]), "Attach a plugin");
  // The plugin by its id, as the hub lists it; picked as the member would pick it, once its choice is drawn.
  assert.match(S, /read<Row>\("plugins\.available", \{ kind: "sandbox" \}\)/);
  assert.match(S, /input\[type="radio"\]\[value="\$\{CSS\.escape\(path\)\}"\]/);
  assert.match(S, /if \(!radio\.checked\) radio\.click\(\);/);
});

test("P2-4: boat.dev's and an attach's finish wait for the new provider's row, the snapshot taken just before the send", () => {
  const a = { id: "sbx_a", name: "A" };
  const b = { id: "sbx_b", name: "Lark" };
  assert.equal(sb.newProvider([a, b], new Set(["sbx_a"])), b);
  assert.equal(sb.newProvider([a], new Set(["sbx_a"])), undefined, "the row is not here yet: wait for it");
  assert.equal(sb.NEW_ROW_MS, 5000);
  // The snapshot: boat.dev's form says when it sends; the attach form's own submit is seen first, at the column.
  assert.match(S, /props\.onSend\?\.\(\);\s*if \(props\.have\) \{/);
  assert.match(S, /onSend=\{\(\) => \(\(had = have\(\)\), added\.mark\(\)\)\}/);
  assert.match(S, /scope\.addEventListener\("submit", sent, true\);/);
  assert.doesNotMatch(S, /const before = new Set\(providersOf\(m\.workspace\(\)\)/, "never a snapshot taken at mount");
  // Whichever comes first, the hub's answer or the row: the effect finds it, or the time limit opens the list.
  assert.match(S, /\(waiting\(\) && before \? \(newProvider\(providersOf\(m\.workspace\(\)\), before\) \?\? null\) : null\)/);
  assert.match(S, /timer = setTimeout\(\(\) => end\(null\), NEW_ROW_MS\);/);
  // Cancel goes back to "Add cloud sandboxes", never waits for a row.
  assert.match(S, /if \(cancelled\) return toSandboxes\(props\.go, "add"\);/);
});

// ------------------------------------------------------------------ itm_01M9Z0R46H5N9GYVJD7SW1V888 (Active table)

test("Active table: a sandbox is named by its thread's title or its job's command, never by an id", () => {
  const name = sb.sandboxDisplayName;
  // A thread's: its title, else the device's copy of it, else a friendly name of its own, else plainly untitled.
  assert.equal(name({ kind: "thread", thread_title: "Build the landing page", name: "pill-thr_01M9YYKF0000000000000000AB" }, "Sandbox 1"), "Build the landing page");
  assert.equal(sb.sandboxDisplayName.length, 2, "no device-copy lookup left over (M7)");
  assert.equal(name({ kind: "thread", name: "pill-thr_01M9YYKF0000000000000000AB" }, "Sandbox 1"), "Untitled thread");
  // A job's: its command, else its own friendly name ("nightly-build"), else the thread that started it, else its place.
  assert.equal(name({ kind: "job", job_name: "cargo test -p pill-hub", name: "nightly-build", thread_title: "Fix the hub" }, "Sandbox 2"), "cargo test -p pill-hub");
  assert.equal(name({ kind: "job", name: "nightly-build", thread_title: "Fix the hub" }, "Sandbox 2"), "nightly-build");
  assert.equal(name({ kind: "job", name: "pill-thr_01M9YYKF0000000000000000AB", thread_title: "Fix the hub" }, "Sandbox 2"), "Fix the hub");
  assert.equal(name({ kind: "job", name: "job_01M9YYKF0000000000000000AB" }, "Sandbox 2"), "Sandbox 2");
  // An older hub's: no kind.
  assert.equal(name({ name: "Sandbox 7" }, "Sandbox 3"), "Sandbox 3");
  assert.equal(name({ name: "build-box" }, "Sandbox 3"), "build-box");
  for (const id of ["pill-job-42", "thr_01M9YYKF0000000000000000AB", "pill-thr_01M9YYKF0000000000000000AB", "job_01M9YYKF0000000000000000AB", "sbx_01JD0000000000000000000001", "bx_01JD0000000000000000000001", "Sandbox 12", "", null]) assert.equal(sb.isInternalName(id), true, String(id));
  for (const ok of ["nightly-build", "Build box", "thr-1", "pill-base"]) assert.equal(sb.isInternalName(ok), false, ok);
  assert.deepEqual(sb.KIND_WORDS, { thread: "Thread", job: "Job" });
});

test("Cloud sandboxes: a time is said in the kit's own words, and is the date from a week on", () => {
  const [S_, MIN, H, D] = [1000, 60_000, 3_600_000, 86_400_000];
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  for (const [gone, text] of [
    [0, "Just now"],
    [5 * S_, "Just now"],
    [MIN - 1, "Just now"],
    [MIN, "1 min ago"],
    [5 * MIN, "5 min ago"],
    [3 * H, "3 h ago"],
    [6 * D, "6 d ago"],
    [7 * D - 1, "6 d ago"],
    [7 * D, "20 Dec"],
    [14 * D, "13 Dec"],
    [400 * D, "22 Nov 2025"],
  ]) assert.equal(sb.agoWords(now - gone, now), text, `${gone / S_} s`);
  assert.equal(sb.agoWords(Date.now()), "Just now", "with no moment given, now");
  for (const none of [undefined, null, 0, -1, Number.NaN, Infinity, "", "x"]) assert.equal(sb.agoWords(none, now), "", String(none));
  assert.doesNotMatch(S, /\$\{ago\([^)]*\)\} ago/, "every time is worded by agoWords");
});

test("Active table: Name, Type, State and size; the rest on the sandbox's page; the head never says active twice", () => {
  assert.match(S, /const liveCols = \(\) => \[\{ name: "Name" \}, \{ name: "Type" \}, \{ name: "State" \}, \.\.\.\(F\(\)\.resources \? \[\{ name: "CPU", num: true \}, \{ name: "RAM", num: true \}\] : \[\]\)\];/);
  const list = S.slice(S.indexOf("function SandboxList("), S.indexOf("export const rankWords"));
  for (const gone of ['name: "Project"', 'name: "Image"', 'name: "Up"', 'name: "Last active"', 'name: "Sandbox"']) assert.ok(!list.includes(gone), `${gone} left the table`);
  // On the phone: what it is and how it stands, its size at the end.
  assert.match(list, /line: \[kind, state\]\.filter\(Boolean\)\.join\(" \\u00b7 "\) \|\| undefined,/);
  assert.match(list, /value: size\.filter\(Boolean\)\.join\(" \\u00b7 "\) \|\| undefined,/);
  // A mid-dot parts a row's facts (design-system-and-ux §1, dec_01MAKQ0SYQGXTGWN81XQRSBY6R), written as its escape in a
  // join: never typed into a word drawn.
  assert.doesNotMatch(S, /·/, "a mid-dot typed in Sandboxes.tsx");
  // A provider's sandbox that says nothing of what it runs: a dash under Type, never "Job" on no evidence.
  assert.match(list, /cells: \[name, kind \|\| "—", state, \.\.\.size\],/);
  const page = S.slice(S.indexOf("function SandboxPage("));
  // The Terminal is reached on a sandbox's own page (and from a phone's More), never from a column of the table; its row
  // leads there as a machine's does (Places), or says why not.
  assert.doesNotMatch(list, /name: "Terminal"|<LTable[^>]* act=/);
  assert.match(page, /<Show when=\{one\(\)\.node\} fallback=\{<LRow name="Terminal" value=\{one\(\)\.word\} \/>\}>\s*\{\(node\) => <LRow name="Terminal" value="Ready" onOpen=/);
  for (const fact of ['name="Type"', 'name="Thread"', 'name="Job"', 'name="Project"', '["Image"', '["Up"', '["Last active", agoWords(', '["CPU"', '["RAM"']) assert.ok(page.includes(fact), `${fact} on the sandbox's page`);
  // What runs, as the hub counted the whole list (the same on every frame), else the provider's own count.
  assert.match(S, /<LSection name="Active" note=\{runningNow\(\) \|\| starting\(\) \? <Parts parts=\{activeNote\(runningNow\(\), listOther\(\), starting\(\)\)\} \/> : undefined\}>/);
  assert.match(S, /const runningNow = \(\) => listRunning\(\) \?\? count\(\);/);
  assert.match(S, /props\.onRunning\?\.\(a\.running, runningOf\(a\.running_other\), a\.capped === true\)/);
  assert.match(S, /onRunning=\{\(n, other, capped\) => void \(setListRunning\(n\), setListOther\(other\), setListCapped\(capped\)\)\}/);
  // N-1 (itm_01MA6RDC8R68ABKDA82CYM8HCG): the head counts what the provider lists; those neither a thread's nor a job's
  // (which the row, counting threads and jobs, leaves out) said apart, so "5 running" over "3 threads and 1 job
  // running" says where the fifth is. None from an older hub: the count alone, as before.
  assert.deepEqual(sb.activeNote(5, 0), ["5 running"]);
  assert.deepEqual(sb.activeNote(5, 1), ["5 running", "1 outside Pill"]);
  assert.deepEqual(sb.activeNote(2, 9), ["2 running", "2 outside Pill"], "never more than run");
  for (const bad of [undefined, null, -3, Number.NaN, "x"]) assert.deepEqual(sb.activeNote(4, bad), ["4 running"], String(bad));
  // What Pill counts as live and the provider does not list yet is being made here: said, so Active never says less
  // than Capacity under it. Never guessed before the list is read, nor from one cut short.
  assert.equal(sb.startingOf(1, 0, 0), 1);
  assert.equal(sb.startingOf(3, 2, 0), 1);
  assert.equal(sb.startingOf(3, 5, 2), 0, "two of those listed are not Pill's: three are");
  assert.equal(sb.startingOf(1, null, 0), 0);
  assert.equal(sb.startingOf(9, 5, 0, true), 0);
  assert.deepEqual(sb.activeNote(0, 0, 1), ["1 starting"]);
  assert.deepEqual(sb.activeNote(2, 1, 1), ["2 running", "1 starting", "1 outside Pill"]);
  for (const parts of [sb.activeNote(5, 1), sb.activeNote(1, 1)]) for (const t of parts) assert.doesNotMatch(t, /·|active/, t);
  // A sandbox's page read by its address names it as the list does (P2-3).
  assert.match(S, /seenSandbox\(str\(p\(\)\.id\), s, sandboxDisplayName\(s, ""\)\), setRow/);
  // The Jobs note under its section's name: "0 of 8", never "Jobs 0 of 8 jobs".
  assert.equal(sb.jobsLine({ running: 0, max: 8 }, false), "0 of 8");
  assert.equal(sb.jobsLine({ running: 3, max: 4, queued: 1 }, false), "3 of 4, 1 waiting");
  assert.equal(sb.jobsLine({ running: 0, max: "unlimited" }, false), "0 running, unlimited");
  assert.doesNotMatch(sb.jobsLine({ running: 2, max: "unlimited", queued: 1 }, true), /jobs/);
  assert.doesNotMatch(S, /\$\{count\(\)\} active`/);
});

test("Active table: the pager is one row under a Settings page, its parts never stacked by older rules", () => {
  const css = readFileSync(resolve(SRC, "design/settings2.css"), "utf8");
  for (const sel of [".us-page .ppg {", ".us-page .ppg .ppl {", ".us-page .ppg .ppl > li {", ".us-page .ppg .ppn {", ".us-page .ppg .ppi {", ".us-page .ppg .ppe {", 'html[data-u-at="phone"] .us-page .ppg .ppw {']) assert.ok(css.includes(sel), sel);
  const rule = (sel) => css.slice(css.indexOf(sel), css.indexOf("}", css.indexOf(sel)));
  for (const decl of ["display: flex;", "border-top: 1px solid var(--u-rule);", "padding-top: 12px;"]) assert.ok(rule(".us-page .ppg {").includes(decl), decl);
  // The page shown is the button's fill; a Previous or Next with nowhere to go a ghost with a hairline (P2-5).
  assert.match(rule('.us-page .ppg .ppi[aria-current="page"] {'), /background: var\(--u-button\);[\s\S]*color: var\(--u-on-button\);/);
  assert.match(css, /\.us-page \.ppg \.ppn:is\(\[aria-disabled="true"\], \[data-disabled\], :disabled\) \{[^}]*border-color: transparent;[^}]*background: transparent;[^}]*box-shadow: inset 0 0 0 1px var\(--u-rule\);/, "the ghost's hairline an inset shadow, never a border's side arcs under a finger (#26945)");
  // The phone: one row at any length, the page it stands on and Previous and Next alone (P2-2).
  assert.match(css, /html\[data-u-at="phone"\] \.us-page \.ppg > \.q,\s*html\[data-u-at="phone"\] \.us-page \.ppg :is\(\.ppi, \.ppe\) \{\s*display: none;/);
  assert.match(css, /@media \(pointer: coarse\) \{\s*\.us-page \.ppg \{\s*flex-wrap: nowrap;\s*\}\s*\.us-page \.ppg > \.q,\s*\.us-page \.ppg :is\(\.ppi, \.ppe\) \{\s*display: none;/, "a tablet's finger gets the phone's pager");
  assert.match(asEnglish(readFileSync(resolve(SRC, "settings/Overlay.tsx"), "utf8"), {}, AS_MARKUP), /<span class="ppc">\s*Page \{props\.page\} of \{Math\.max\(1, Math\.ceil\(props\.total \/ props\.per\)\)\}/);
  assert.match(rule(".us-page .ppg .ppl {"), /display: flex;/);
  assert.match(rule(".us-page .ppg .ppn {"), /display: inline-flex;[\s\S]*white-space: nowrap;/);
  assert.match(rule(".us-table-b {"), /display: block;[\s\S]*overflow: hidden;[\s\S]*text-overflow: ellipsis;[\s\S]*white-space: nowrap;/);
  const places = readFileSync(resolve(SRC, "design/places2.css"), "utf8");
  assert.match(places, /\.us-sec>\.sbxl\{margin-top:12px;gap:12px\}/);
  // The name cell says the whole name on hover.
  assert.match(asEnglish(readFileSync(resolve(SRC, "settings/DetailParts.tsx"), "utf8"), {}, AS_MARKUP), /class="us-table-b" title=\{cell\.c\}/);
});
