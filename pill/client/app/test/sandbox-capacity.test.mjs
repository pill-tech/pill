// Cloud sandbox providers put in order by hand, how many run at once, and what a wait for one says: the rules with no
// page (settings/sandboxOrder.ts, settings/sandboxCaps.ts, queue/waits.ts), and how the screens use them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (f) => readFileSync(resolve(SRC, f), "utf8");
const { asideBy, inOrder, keyStep, moveId, slotOver } = await load("settings/sandboxOrder");
const caps = await load("settings/sandboxCaps");
const { entryIn, groupRunning, jobEntries, jobRoom, placeInQueue, queueOrder, sandboxRoom, slotWords, waitsFor, waitsKey } = await load("queue/waits");

test("a row moved lands where it was let go; past an end, at that end; unmoved, nothing changes", () => {
  const ids = ["a", "b", "c", "d"];
  assert.deepEqual(moveId(ids, "a", 2), ["b", "c", "a", "d"]);
  assert.deepEqual(moveId(ids, "d", 0), ["d", "a", "b", "c"]);
  assert.deepEqual(moveId(ids, "b", 99), ["a", "c", "d", "b"]);
  assert.deepEqual(moveId(ids, "b", -1), ["b", "a", "c", "d"]);
  assert.deepEqual(moveId(ids, "b", 1), ids);
  assert.deepEqual(moveId(ids, "x", 1), ids);
  assert.deepEqual(ids, ["a", "b", "c", "d"], "never the list it was given");
});

test("where a held row lands: past a neighbour's middle by its own edge, whatever each one's height", () => {
  const rest = [{ top: 0, h: 40 }, { top: 40, h: 60 }, { top: 100, h: 40 }, { top: 140, h: 60 }];
  assert.equal(slotOver(rest, 1, 0), 1, "where it stands");
  assert.equal(slotOver(rest, 1, 20), 1, "its end on the next one's middle, not past it");
  assert.equal(slotOver(rest, 1, 21), 2);
  assert.equal(slotOver(rest, 1, 100), 3);
  assert.equal(slotOver(rest, 1, -20), 1);
  assert.equal(slotOver(rest, 1, -21), 0);
  // One row (all of a height): half a row of travel parts the next.
  const even = [0, 1, 2, 3].map((n) => ({ top: n * 50, h: 50 }));
  assert.deepEqual([24, 26, 74, 76, 150].map((dy) => slotOver(even, 0, dy)), [0, 1, 1, 2, 3]);
});

test("the others step aside for the row held, so none is covered and each stands by its rank", () => {
  const rest = [{ top: 0, h: 40 }, { top: 40, h: 60 }, { top: 100, h: 40 }, { top: 140, h: 60 }];
  for (let from = 0; from < rest.length; from++) {
    for (let to = 0; to < rest.length; to++) {
      const aside = rest.map((r, i) => (i === from ? 0 : asideBy(i, from, to, rest[from].h)));
      // Dropped there, each other row stands exactly where it had stepped: nothing jumps as the row lands.
      const ids = moveId(rest.map((_, i) => i), from, to);
      let top = 0;
      for (const i of ids) {
        if (i !== from) assert.equal(rest[i].top + aside[i], top, `row ${i}, ${from} held over ${to}`);
        top += rest[i].h;
      }
    }
  }
});

test("the arrow keys move a row one place, with Alt or without; every other key is the page's", () => {
  assert.equal(keyStep({ key: "ArrowUp" }), -1);
  assert.equal(keyStep({ key: "ArrowDown", altKey: true }), 1);
  for (const e of [{ key: "Enter" }, { key: " " }, { key: "ArrowUp", metaKey: true }, { key: "ArrowDown", ctrlKey: true }, { key: "ArrowDown", shiftKey: true }]) assert.equal(keyStep(e), 0, JSON.stringify(e));
});

test("an order held is shown while it names the same rows, else the saved one", () => {
  const list = [{ id: "a" }, { id: "b" }, { id: "c" }];
  assert.deepEqual(inOrder(list, ["c", "a", "b"]).map((p) => p.id), ["c", "a", "b"]);
  assert.equal(inOrder(list, null), list);
  assert.equal(inOrder(list, ["c", "a"]), list, "one added since");
  assert.equal(inOrder(list, ["c", "a", "x"]), list, "one replaced since");
});

test("limits left out follow as the hub has them, and Max sandboxes bounds both", () => {
  const { effective } = caps;
  assert.deepEqual(effective({}, 8), { sandboxes: "unlimited", jobs: 8, threads: "unlimited" }, "nothing set: as before there were any");
  assert.deepEqual(effective({ sandboxes: 50 }, 8), { sandboxes: 50, jobs: 50, threads: 50 });
  assert.deepEqual(effective({ sandboxes: "unlimited" }, 8), { sandboxes: "unlimited", jobs: "unlimited", threads: "unlimited" }, "never held by the default 8");
  assert.deepEqual(effective({ sandboxes: 5, jobs: 20, threads: "unlimited" }, 8), { sandboxes: 5, jobs: 5, threads: 5 });
  assert.deepEqual(effective({ sandboxes: 50, jobs: 20, threads: 40 }, 8), { sandboxes: 50, jobs: 20, threads: 40 });
});

test("each limit says where it comes from, in a word or two; one set to the most follows it", () => {
  const { capLine, underMax } = caps;
  assert.equal(capLine({}, "jobs"), "Default");
  assert.equal(capLine({ sandboxes: "unlimited" }, "threads"), "", "Max sandboxes is not on the page to be named");
  assert.equal(capLine({ sandboxes: 50 }, "threads"), "Same as Max sandboxes");
  assert.equal(capLine({ jobs: 20 }, "jobs"), "");
  assert.equal(underMax(20, 50), 20);
  assert.equal(underMax(50, 50), 0, "none of its own: it follows Max sandboxes from here on");
});

test("Unlimited off starts at no less than runs now, and off again follows where there is a number to follow", () => {
  const { kindUnlimited, sandboxesFrom } = caps;
  assert.equal(sandboxesFrom({}, 8, 0), 10);
  assert.equal(sandboxesFrom({}, 8, 57), 57, "never under what is awake");
  assert.equal(sandboxesFrom({ jobs: 60 }, 8, 3), 60, "nor under what jobs may run");
  assert.equal(kindUnlimited({}, "jobs", 8, true, 0), "unlimited");
  assert.equal(kindUnlimited({ jobs: "unlimited" }, "jobs", 8, false, 0), 0, "its default again");
  assert.equal(kindUnlimited({ sandboxes: "unlimited" }, "jobs", 8, false, 25), 25);
  assert.equal(kindUnlimited({ sandboxes: "unlimited", jobs: 5 }, "jobs", 8, true, 0), 0, "follows the unlimited one, no word of its own");
  assert.equal(kindUnlimited({ sandboxes: 50, threads: "unlimited" }, "threads", 8, false, 0), 0);
  assert.equal(kindUnlimited({}, "threads", 8, false, 0), 10);
});

test("Reset is offered for what it takes back, and takes back all of it", () => {
  const { canReset, resetTo } = caps;
  assert.equal(canReset({}), false);
  assert.equal(canReset({ sandboxes: 50 }), false, "Max sandboxes has its own switch");
  assert.equal(canReset({ jobs: 5 }), true);
  assert.deepEqual(resetTo({ sandboxes: 50, jobs: 5 }), { jobs: 0, threads: 0 });
  assert.deepEqual(resetTo({ sandboxes: "unlimited" }), { jobs: 0, threads: 0, sandboxes: 0 });
});

test("the note counts, in tokens", () => {
  const { capacityParts } = caps;
  assert.deepEqual(capacityParts(57, 100, 4), ["57 of 100 live", "4 queued"]);
  assert.deepEqual(capacityParts(57, "unlimited", 0), ["57 live"]);
});

const HOME = "sbx_home";
const now = { running: 32, max: 40, thread_vms: 68, live_sandboxes: 100, sandboxes_max: 100, threads_max: "unlimited", providers: [{ id: HOME, running: 8, max: 10, thread_vms: 42, live_sandboxes: 50, max_sandboxes: 50, max_threads: 45 }, { id: "sbx_free", running: 0, max: 8, thread_vms: 3, live_sandboxes: 3, max_sandboxes: "unlimited", max_threads: "unlimited" }] };
const facts = (over = {}) => ({ places: new Map(), roles: new Map(), models: [], resources: [], compartments: [], accounts: [], hubState: "running", projectState: () => "active", running: [], ownAssistant: null, projectName: () => "Home", sandboxes: [{ id: HOME, name: "Home Sandbox" }], sandboxNow: now, ...over });
const waits = (provider, over = {}) => ({ who: { kind: "thread", thread: "thr_me" }, waits_for: { kind: "sandbox", ...(provider ? { provider } : {}) }, entered_at: 1000, why: "full", ...over });

test("how full a provider, or all of them, are: by the limit nearest to full; none with no number", () => {
  assert.deepEqual(sandboxRoom(now, HOME), { used: 50, limit: 50 });
  assert.deepEqual(sandboxRoom({ providers: [{ id: HOME, thread_vms: 45, max_threads: 45, live_sandboxes: 46, max_sandboxes: 50 }] }, HOME), { used: 45, limit: 45 }, "threads' own, when that is what is full");
  assert.deepEqual(sandboxRoom(now), { used: 100, limit: 100 });
  assert.equal(sandboxRoom(now, "sbx_free"), null);
  assert.equal(sandboxRoom(null, HOME), null);
});

test("a thread waiting for a sandbox says so as one waiting for a place does", () => {
  assert.deepEqual(slotWords(waits(HOME), facts()), { reason: "Waiting for a sandbox slot", what: "Home Sandbox (50 of 50)", runNext: true });
  assert.deepEqual(slotWords(waits(), facts()), { reason: "Waiting for a sandbox slot", what: "Cloud sandboxes (100 of 100)", runNext: true });
  assert.deepEqual(slotWords(waits(HOME), facts({ sandboxNow: null })), { reason: "Waiting for a sandbox slot", what: "Home Sandbox", runNext: true }, "before the counts are read");
  assert.deepEqual(slotWords(waits("sbx_gone"), facts()), { reason: "Waiting for a sandbox slot", what: "Cloud sandboxes", runNext: true }, "never an id");
  assert.equal(slotWords(waits(HOME, { held: { by: "project", state: "paused" } }), facts()).reason, "Project paused", "what holds it comes first");
  assert.deepEqual(waitsFor(waits(HOME), facts()), ["Home Sandbox", "50 of 50", false]);
  assert.notEqual(waitsKey(waits(HOME)), waitsKey(waits()));
});

test("where a waiting thread stands: said next, then a person waiting, then by age", () => {
  const at = (thread, entered_at, over = {}) => waits(HOME, { who: { kind: "thread", thread }, entered_at, ...over });
  const [old, young, asked, said] = [at("old", 1), at("young", 2), at("asked", 3, { person_waiting: true }), at("said", 4, { run_next: 9 })];
  const all = [young, old, said, asked];
  assert.deepEqual(queueOrder(all).map((e) => e.who.thread), ["said", "asked", "old", "young"]);
  assert.equal(placeInQueue([...all, at("other", 0, { waits_for: { kind: "sandbox" } })], old), 3);
});

test("sandbox jobs waiting are the queue's too, the longest waiting first, under the provider each named", () => {
  const jobs = [
    { id: "job_2", thread: "thr_a", state: "queued", command: "cargo test\n--all", sandbox: { provider: HOME }, at: 20 },
    { id: "job_1", thread: "thr_b", state: "queued", command: "npm test", sandbox: {}, at: 10 },
    { id: "job_3", thread: "thr_a", state: "running", command: "x", sandbox: {}, at: 1 },
    { id: "job_4", thread: "thr_a", state: "queued", command: "local", at: 1 },
  ];
  const got = jobEntries(jobs, (t) => (t === "thr_a" ? "prj_1" : undefined));
  assert.deepEqual(got.map((e) => [e.who.job, e.title, e.project, e.entered_at]), [["job_1", "npm test", null, 10], ["job_2", "cargo test", "prj_1", 20]]);
  assert.notEqual(waitsKey(got[1]), waitsKey(waits(HOME)), "never in one line with threads");
  // Said to run next: first, the latest said ahead, as the scheduler serves them.
  const said = jobEntries([...jobs, { id: "job_5", thread: "thr_a", state: "queued", command: "a", sandbox: {}, at: 30, run_next: 5 }, { id: "job_6", thread: "thr_a", state: "queued", command: "b", sandbox: {}, at: 40, run_next: 6 }], () => null);
  assert.deepEqual(said.map((e) => [e.who.job, e.run_next]), [["job_6", 6], ["job_5", 5], ["job_1", undefined], ["job_2", undefined]]);
});

test("a job whose thread is not here yet is no project's, nor Home's", () => {
  const job = (id, thread) => ({ id, thread, state: "queued", command: "npm test", sandbox: {}, at: 1 });
  const [home, mine, unknown] = jobEntries([job("job_1", "thr_home"), job("job_2", "thr_mine"), job("job_3", "thr_new")], (t) => ({ thr_home: null, thr_mine: "prj_1" })[t]);
  assert.deepEqual([home, mine, unknown].map((e) => entryIn(e, null)), [true, false, false]);
  assert.deepEqual([home, mine, unknown].map((e) => entryIn(e, "prj_1")), [false, true, false]);
  assert.equal(entryIn(waits(HOME), null), true, "a thread's own entry says its project itself");
});

test("a waiting job's limit is the one that holds it: jobs' own, or the one on jobs and threads together", () => {
  const at = (over) => ({ providers: [{ id: HOME, running: 2, max: 10, live_sandboxes: 4, max_sandboxes: 20, ...over }] });
  assert.equal(jobRoom(at({}), HOME), "2 of 10 jobs");
  assert.equal(jobRoom(at({ live_sandboxes: 20 }), HOME), "20 of 20", "threads fill it: never 2 of 10");
  assert.equal(jobRoom(at({ running: 10, live_sandboxes: 20 }), HOME), "10 of 10 jobs", "both full: its own");
  assert.equal(jobRoom(at({ max: "unlimited", max_sandboxes: "unlimited" }), HOME), "2 jobs");
  assert.equal(jobRoom(at({ max: "unlimited", live_sandboxes: 20 }), HOME), "20 of 20");
  assert.equal(jobRoom(now), "100 of 100");
  assert.equal(jobRoom(null), "Jobs");
  const entry = (provider) => ({ who: { kind: "job", job: "job_1" }, waits_for: { kind: "sandbox_job", provider } });
  assert.deepEqual(waitsFor(entry(HOME), facts()), ["Home Sandbox", "50 of 50", false]);
  assert.deepEqual(waitsFor(entry(null), facts({ sandboxNow: null })), ["Cloud sandboxes", "Jobs", false]);
});

test("Running says how full a limited provider is, and how many run in any other", () => {
  const t = { id: "thr_1", state: "running" };
  const ctx = (roomOf) => ({ places: new Map(), nodes: new Map(), projects: new Map(), workspace: {}, sandboxOf: () => ({ key: `sandbox:${HOME}`, name: "Home Sandbox" }), roomOf });
  const [full] = groupRunning([t], [t], ctx((id) => sandboxRoom(now, id)), false);
  assert.deepEqual([full.used, full.slots], [50, 50]);
  const [free] = groupRunning([t], [t], ctx(() => null), false);
  assert.deepEqual([free.used, free.slots], [1, 0]);
});

test("the screens: the grip beside the row's press, both lists put in order alike, capacity only where the hub says so", () => {
  const order = source("settings/SandboxOrder.tsx");
  assert.match(order, /aria-keyshortcuts="ArrowUp ArrowDown Alt\+ArrowUp Alt\+ArrowDown"/);
  assert.match(order, /aria-label=\{`Reorder \$\{name\(\)\}`\}/);
  assert.match(source("settings/DetailParts.tsx"), /<li \{\.\.\.\(props\.data \?\? \{\}\)\} class=\{cls\(\)\}>\s*\{props\.grip\}/, "never inside the row's button");
  const S = source("settings/Sandboxes.tsx");
  assert.equal((S.match(/const grip = order\.grip\(id, \(\) => str\(p\(\)\.name\)\);/g) ?? []).length, 2, "made once, with the row");
  assert.equal((S.match(/grip=\{grip\}/g) ?? []).length, 2);
  assert.match(S, /const capacity = \(\) => hasFeature\("sandbox_capacity_limits"\);/);
  const css = source("design/r5b-ops.css");
  assert.match(css, /\.us-grip\{[^}]*touch-action:none/);
  // Names past one column, as Machines' are: 28px, and 32px on the phone; the grip a finger's 44 either way.
  assert.match(css, /\.sbx-order\{--sbx-col:28px\}\s*html\[data-u-at="phone"\] \.sbx-order\{--sbx-col:32px\}/);
  assert.match(css, /@media \(pointer:coarse\)\{\s*(?:\/\*[^*]*\*\/\s*)?\.us-grip\{width:44px;height:44px;/);
  // The keyboard on a grip is said by a fill: the app takes every outline off (no-focus-outline.css).
  // One size everywhere, inside the finger's target and never all of it.
  assert.match(css, /\.us-grip::before\{[^}]*width:24px;height:32px;border-radius:var\(--u-r-pill\)\}/);
  assert.match(css, /\.us-grip:focus-visible\{color:var\(--u-text\)\}\s*\.us-grip:focus-visible::before\{background:var\(--u-step\)\}/);
  assert.match(css, /\.us-grip:hover~\.us-row::before\{background:var\(--u-hover\)\}/, "the row stays lit under a pointer on its grip");
  // Held, a row floats: the page's own tone would not show in Paper, where --u-control is the ground's.
  const held = css.match(/\.us-rows>li:is\(\.sbx-held,\[data-settling\]\)::before\{[^}]*\}/)?.[0] ?? "";
  assert.match(held, /background:var\(--u-float\)/);
  assert.doesNotMatch(held, /shadow|border:/, "a flat tone, no shadow");
  assert.doesNotMatch(css, /sbx-drop/, "the gap is where it lands: no line");
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\.sbx-lifting>li\.us-grip-r:not\(\.sbx-held\)\{transition:none\}\}/);
  // The way into the area's page is no provider: a list of its own, named by what the page holds.
  assert.match(S, /<LRows label="All cloud sandboxes">\s*<LRow name=\{areaWords\(\)\}/);
  assert.match(S, /capacity\(\) \? "Providers and capacity" : "Providers and jobs"/);
  // Unlimited on again is as it was with none set, never the word that lifts jobs' default limit too.
  assert.match(source("settings/SandboxCapacity.tsx"), /props\.write\(\{ sandboxes: on \? 0 : sandboxesFrom\(/);
  for (const f of ["settings/SandboxCapacity.tsx", "settings/sandboxCaps.ts", "settings/SandboxOrder.tsx", "queue/sandboxNow.ts"]) assert.doesNotMatch(source(f), /·/, f);
});
