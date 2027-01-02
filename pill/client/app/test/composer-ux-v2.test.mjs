// The composer as one shape (thread/Composer.tsx, design/composer-next.css): what each control says and does, on the real
// app and a real hub.
//   Everywhere: Stop alone while a turn runs and nothing is typed, Queue and Steer once something is, Queue's own key, a
//   second tap of Steer never stopping the turn; a queued message edited under its own line, with the draft given back; a
//   phone's composer resting as one line; a past message saying how far back it is; a drop shown by tone alone.
//   Only where the hub offers `composer_ux_v2`: @ cites threads, outcomes and tasks beside its tags, a finger has a button
//   for it, and a long draft opens to the thread's height (a project's page too). A hub that does not say it shows, reads and takes none of them.
// Where things stand and how large they are: composer-alignment.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { addChain } from "./failover-world.mjs";
import { load } from "./ts.mjs";

const J = JSON.stringify;
const HERE = dirname(fileURLToPath(import.meta.url));
const source = (path) => readFileSync(resolve(HERE, "../src", path), "utf8");
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------ what can be cited, with no page

const C = await load("thread/citable");
const id = (kind, n) => `${kind}_${String(n).padStart(26, "0")}`;
const OPEN = id("prj", 1), OTHER = id("prj", 2), VAULT = id("prj", 3), VAULT_TOO = id("prj", 4), CMP = id("cmp", 1), CMP_TOO = id("cmp", 2);
const thread = (n, title, more = {}) => ({ id: id("thr", n), title, state: "asleep", ...more });
const WORLD = {
  projects: [{ id: OPEN, name: "Launch" }, { id: OTHER, name: "Site" }, { id: VAULT, name: "Vault", compartment: CMP }, { id: VAULT_TOO, name: "Second vault", compartment: CMP_TOO }],
  compartments: [{ id: CMP, name: "Clients", sealed: true }, { id: CMP_TOO, name: "Others", sealed: true }],
  threads: [
    thread(1, "Site banners", { project: OTHER }),
    thread(2, "Launch notes", { project: OPEN }),
    thread(3, "Home errand"),
    thread(4, "Vault audit", { project: VAULT }),
    thread(5, "Second vault audit", { project: VAULT_TOO }),
    // A helper with no project of its own, of the vault's.
    thread(6, "Vault helper", { parent: { thread: id("thr", 4), as: "helper" } }),
    thread(7, "Maya", { assistant: { contact_name: "Maya" }, origin: { kind: "channel" } }),
    thread(8, "Archived notes", { project: OPEN, state: "archived" }),
    thread(9, "Hidden check-in", { project: OPEN, origin: { kind: "hub", hidden: true } }),
    thread(10, "", { project: OPEN }),
  ],
  outcomes: [
    { id: id("out", 1), title: "Later goal", project: OPEN, state: "later" },
    { id: id("out", 2), title: "Site goal", project: OTHER, state: "open" },
    { id: id("out", 3), title: "Launch goal", project: OPEN, state: "open" },
    { id: id("out", 4), title: "Done goal", project: OPEN, state: "done" },
    { id: id("out", 5), title: "Vault goal", project: VAULT, state: "open" },
  ],
  items: [
    { id: id("itm", 1), title: "Site task", project: OTHER, state: "open" },
    { id: id("itm", 2), title: "Launch task", project: OPEN, state: "open" },
    { id: id("itm", 3), title: "Vault task", project: VAULT, state: "open" },
    { id: id("itm", 4), title: "Closed task", project: OPEN, state: "closed" },
  ],
  ownAssistant: null,
};
const listed = (to, world = WORLD) => Object.fromEntries(C.citeGroupsOf({ row: null, ...to }, world).map((g) => [g.label, g.items.map((c) => c.ref.title)]));

test("cited from an open project: its own first, then the rest; never a sealed one's, a contact's conversation, or what is put away", () => {
  assert.deepEqual(listed({ project: OPEN }), {
    Threads: ["Launch notes", "Site banners", "Home errand"],
    Outcomes: ["Launch goal", "Later goal", "Site goal"],
    Tasks: ["Launch task", "Site task"],
  });
  const self = WORLD.threads[1];
  assert.deepEqual(listed({ project: OPEN, row: self, self: self.id }).Threads, ["Site banners", "Home errand"], "never itself");
  const [threads, outcomes] = C.citeGroupsOf({ project: OPEN, row: null }, WORLD);
  assert.deepEqual(threads.items[2], { key: `ref:thread:${id("thr", 3)}`, ref: { kind: "thread", id: id("thr", 3), title: "Home errand" }, icon: "i-bubble", where: "Home" });
  assert.equal(outcomes.items[2].where, "Site");
  assert.ok(threads.items.every((c) => C.isCiteKey(c.key)) && !["role:rol_1", "model:codex\u0001GPT-6", "project:prj_1"].some(C.isCiteKey), "told from a tag by its key");
});

test("cited from sealed work: its own compartment's alone, a helper's told by the work it came from", () => {
  for (const [name, to] of [
    ["a new thread in it", { project: VAULT }],
    ["a thread of it", { project: VAULT, row: WORLD.threads[3] }],
    ["its helper, with no project of its own", { project: null, row: WORLD.threads[5] }],
  ]) {
    const got = listed(to);
    assert.deepEqual([...got.Threads].sort(), ["Vault audit", "Vault helper"], name);
    assert.deepEqual([got.Outcomes, got.Tasks], [["Vault goal"], ["Vault task"]], name);
  }
  // From Home and from open work, the helper is sealed work too, however long ago its parent last spoke.
  const old = Array.from({ length: 200 }, (_, i) => thread(100 + i, `Newer ${i}`));
  const world = { ...WORLD, threads: [WORLD.threads[5], ...old, WORLD.threads[3]] };
  for (const project of [null, OPEN]) assert.ok(!listed({ project }, world).Threads.some((t) => /Vault/.test(t)), `from ${project ?? "Home"}`);
});

test("cited: a contact's conversation from Home alone, never from a project, a routine's run or another contact's", () => {
  assert.ok(listed({ project: null }).Threads.includes("Maya"));
  assert.ok(!listed({ project: OPEN }).Threads.includes("Maya"));
  assert.ok(!listed({ project: null, row: thread(20, "Run", { origin: { kind: "routine" } }) }).Threads.includes("Maya"));
  assert.ok(!listed({ project: null, row: thread(21, "Omar", { assistant: { contact_name: "Omar" } }) }).Threads.includes("Maya"));
});

test("cited: sixty of a kind at most, the latest threads; three of each seen before a name is typed", () => {
  const many = Array.from({ length: 90 }, (_, i) => thread(300 + i, `Thread ${i}`));
  const [{ items }] = C.citeGroupsOf({ project: null, row: null }, { ...WORLD, threads: many, outcomes: [], items: [] });
  assert.equal(items.length, C.CITE_READ);
  assert.equal(C.CITE_READ, 60);
  assert.equal(items.at(-1).ref.title, "Thread 59");
  const goals = Array.from({ length: 90 }, (_, i) => ({ id: id("out", 300 + i), title: `Goal ${i}`, state: "open" }));
  const tasks = Array.from({ length: 90 }, (_, i) => ({ id: id("itm", 300 + i), title: `Task ${i}`, state: "open" }));
  assert.deepEqual(C.citeGroupsOf({ project: null, row: null }, { ...WORLD, threads: [], outcomes: goals, items: tasks }).map((g) => g.items.length), [60, 60]);
  assert.deepEqual(items.filter((_, at) => !C.citeWaits(at, " ")).map((c) => c.ref.title), ["Thread 0", "Thread 1", "Thread 2"]);
  assert.ok(items.every((_, at) => !C.citeWaits(at, "z")), "each there for its name");
});

test("cited: sixty newer ones elsewhere leave a sealed compartment's thread, and a project's, its own", () => {
  const newer = (kind, more) => Array.from({ length: 90 }, (_, i) => ({ id: id(kind, 400 + i), title: `Elsewhere ${i}`, project: OTHER, state: "open", ...more }));
  const world = { ...WORLD, threads: [...newer("thr", { state: "asleep" }), ...WORLD.threads], outcomes: [...newer("out"), ...WORLD.outcomes], items: [...newer("itm"), ...WORLD.items] };
  const sealed = listed({ project: VAULT }, world);
  assert.deepEqual([[...sealed.Threads].sort(), sealed.Outcomes, sealed.Tasks], [["Vault audit", "Vault helper"], ["Vault goal"], ["Vault task"]]);
  const open = listed({ project: OPEN }, world);
  assert.deepEqual([open.Threads[0], open.Outcomes.slice(0, 2), open.Tasks[0]], ["Launch notes", ["Launch goal", "Later goal"], "Launch task"], "its own, and first");
  assert.deepEqual([open.Threads.length, open.Outcomes.length, open.Tasks.length], [60, 60, 60], "and still sixty at most");
  assert.ok(!open.Tasks.includes("Vault task"));
});

test("cited: a project's own hundreds leave room for the newest of the others'", () => {
  const some = (kind, from, n, name, project, more) => Array.from({ length: n }, (_, i) => ({ id: id(kind, from + i), title: `${name} ${i}`, project, state: "open", ...more }));
  // The latest are the other project's, as a busy one's are; how many of its own there are makes no difference to them.
  const from = (own, elsewhere = 20) => {
    const both = (kind, more) => [...some(kind, 2_000, elsewhere, "Elsewhere", OTHER, more), ...some(kind, 3_000, own, "Own", OPEN, more)];
    return listed({ project: OPEN }, { ...WORLD, threads: both("thr", { state: "asleep" }), outcomes: both("out"), items: both("itm") });
  };
  for (const own of [1, 10, 59, 60, 61, 1_256]) {
    const got = from(own);
    for (const kind of ["Threads", "Outcomes", "Tasks"]) {
      const names = got[kind], mine = Math.min(own, C.CITE_OWN);
      assert.deepEqual(names.slice(0, mine), Array.from({ length: mine }, (_, i) => `Own ${i}`), `${kind}, ${own} of its own: its latest, and first`);
      assert.deepEqual(names.slice(mine), Array.from({ length: 20 }, (_, i) => `Elsewhere ${i}`), `${kind}, ${own} of its own: the others' newest twenty`);
    }
  }
  // With fewer elsewhere its own have the room they leave, and with none all of it.
  const counts = (got) => [got.Tasks.filter((x) => x.startsWith("Own")).length, got.Tasks.length];
  assert.deepEqual([counts(from(90, 5)), counts(from(90, 0)), counts(from(90, 90))], [[55, 60], [60, 60], [40, 60]]);
});

test("cited: what is shown keeps its place while the list is up; what comes in is last of its kind, what is taken back goes", () => {
  const names = (gs) => gs.map((g) => [g.label, g.items.map((c) => c.ref.title)]);
  const group = (label, ...titles) => ({ label, items: titles.map((t) => ({ key: `ref:thread:${t}`, ref: { kind: "thread", id: t, title: t }, icon: "", where: "" })) });
  const was = [group("Threads", "a", "b", "c")];
  assert.deepEqual(names(C.heldOrder(was, [group("Threads", "new", "c", "a"), group("Tasks", "y", "x")])), [["Threads", ["a", "c", "new"]], ["Tasks", ["y", "x"]]]);
  assert.deepEqual(names(C.heldOrder([], [group("Threads", "c", "a")])), [["Threads", ["c", "a"]]], "none shown yet: as read");
});

test("every open task is read for the @ list, and sixty counted only once it is known which may be cited", () => {
  const src = source("thread/Composer.tsx");
  const read = src.match(/const citeItems = .*;/)?.[0] ?? "";
  assert.match(read, /usePicksLoaded\(.*kind: "item", where: \{ state: "open" \}/);
  assert.doesNotMatch(read, /limit/);
});

test("a drop is said by the composer's tone alone: no words, no ring", () => {
  const files = readdirSync(resolve(HERE, "../src"), { recursive: true }).filter((f) => /\.(tsx?|css)$/.test(f));
  assert.ok(files.length > 100);
  for (const f of files) assert.doesNotMatch(source(f), /Drop to add|comp-over/, f);
  const css = source("design/composer-next.css");
  const drop = [...css.matchAll(/^[^\n{]*\.drop[^\n{]*\{[^}]*\}/gm)].map((m) => m[0]);
  assert.deepEqual(drop, [
    ".bd form.comp.drop{--control:color-mix(in srgb,var(--text) 14%,var(--panel));box-shadow:none;border-radius:var(--u-r-window,16px);background:color-mix(in srgb,var(--text) 7%,var(--panel))}",
    ".bd form.comp.drop .u-btn:is(.u-mp-chip,.u-mp-place){--u-step:color-mix(in srgb,var(--u-text) 7%,var(--u-control))}",
  ]);
});

test("a model's chip with room for its mark alone hides every other part of it but its speed", () => {
  const parts = new Set(source("kit/ModelPicker.tsx").match(/\bu-mp-chip-[a-z]+\b/g));
  assert.ok(parts.has("u-mp-chip-n") && parts.has("u-mp-chip-src"), J([...parts]));
  const hidden = source("design/composer-next.css").match(/>\[data-pk-mark\]>\.u-mp-chip:has\(>\.u-mp-mk\)>:is\(([^)]*)\)\{display:none\}/)?.[1].split(",") ?? [];
  assert.deepEqual([...parts].filter((p) => !hidden.includes(`.${p}`)), ["u-mp-chip-s"]);
});

// ------------------------------------------------------------------ in the app

const FEATURE = "feat:composer_ux_v2";
async function appOn(features, { signal, ...opts }) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    return await openAppWithRoom({ width: 1440, height: 900, hover: true, ...opts, signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const M = `document.querySelector('.cmp #msg')`;
const FORM = `document.querySelector('.cmp > form.comp')`;
const offered = `(__pill.the().status.features ?? []).includes(${J(FEATURE)})`;
const listOpen = `!!document.querySelector('[data-slot=trigger-menu-content][data-open]')`;
const groups = `[...document.querySelectorAll('[data-slot=trigger-menu-content] .mng:not([hidden]) .mng-lbl')].map((l) => l.textContent)`;
const names = `[...document.querySelectorAll('[data-slot=trigger-menu-content][data-open] [role=option] .pkn')].filter((o) => o.getClientRects().length).map((o) => o.textContent)`;
/** The row's end: the buttons drawn there, by what they are called. */
const ends = `[...document.querySelectorAll('.cmp .sendc button')].filter((b) => b.getClientRects().length).map((b) => b.getAttribute('aria-label') || b.textContent.trim())`;
const CODES = { Tab: 9, Enter: 13, Escape: 27, PageUp: 33, PageDown: 34, ArrowUp: 38, ArrowDown: 40, n: 78, p: 80 };
async function key(app, name, modifiers = 0) {
  const k = { key: name, code: name, windowsVirtualKeyCode: CODES[name], nativeVirtualKeyCode: CODES[name], modifiers };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
}
const words = (app, text) => app.run(`(() => { const t = ${M}; t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
const typed = async (app, text) => (await words(app, ""), await app.send("Input.insertText", { text }));
const value = (app) => app.run(`${M}.value`);
const press = (app, label) => app.run(`(() => { const b = [...document.querySelectorAll('.cmp .sendc button, .cmp-ed button')].filter((x) => x.getClientRects().length).find((x) => (x.getAttribute('aria-label') || x.textContent.trim()) === ${J(label)}); b?.click(); return !!b; })()`);
const say = (app, seen) => async (e) => { throw new Error(`${e.message}: ${J(await app.run(seen).catch((x) => String(x)))}`); };
const row = (app, t) => rows(app.hub, "thread").find((x) => x.id === t);
const queue = (app, t) => (row(app, t)?.queued ?? []).map((q) => String(q.text));
/** A command given to the hub, which takes it: the id of the row it made. */
function made(app, name, args) {
  const a = cmd(app.hub, name, args);
  assert.equal(a.ok, true, `${name}: ${J(a)}`);
  return a.result?.output?.row?.id ?? a.output?.row?.id ?? a.result?.row?.id ?? a.row?.id ?? null;
}
async function hubSays(what, f, ms = 10_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(150)) if (await f()) return;
  assert.fail(`not in ${ms} ms: ${what}`);
}
/**
 * A thread of the test's own with a turn running in it, on screen: the stand-in plays it for some twenty seconds. The
 * turn told too: it runs from when the hub hands it over, the message in it drawn (and a past message for Up) only
 * once the node has written it.
 */
async function running(app, title) {
  const made = await app.run(`__pill.the().send("thread.create", ${J({ project: app.world.projects[0], title, harness: "claude-code" })}).answer`);
  assert.ok(made.ok, J(made));
  const t = made.output.row.id;
  await app.run(`__pill.the().send("thread.send", ${J({ thread: t, text: "show me live work" })}).answer.then(() => true)`);
  await app.run(`(__pill.go(${J({ project: app.world.projects[0], screen: { kind: "thread", id: t } })}), true)`);
  await app.until(`!!${M} && (${ends}).includes('Stop') && __pill.the().row('thread', ${J(t)})?.state === 'running' && [...document.querySelectorAll('.th article.me[data-k]')].some((a) => a.textContent.includes('show me live work'))`, 40_000).catch(say(app, ends));
  return t;
}
async function finger(app, width, height) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.until(`innerWidth === ${width} && matchMedia('(pointer: coarse)').matches && !matchMedia('(any-hover: hover)').matches`, 10_000);
}
async function tap(app, sel) {
  const p = await app.until(`(() => { const r = document.querySelector(${J(sel)})?.getBoundingClientRect(); return !!r && r.width > 0 && { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`, 5_000).catch(say(app, `${J(sel)}`));
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}
async function click(app, sel) {
  const p = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
}
/** Keeps back what the @ list reads (its threads, which the rest waits on), until `letGo`: the lists as asked for by it alone.
 *  One that has stopped watching by then is told nothing, as by the client itself: a list shut since would open next with its
 *  threads taken as read. */
const holdReads = (app) =>
  app.run(`(() => {
    window.__hold = true;
    window.__held = [];
    if (window.__holds) return true;
    window.__holds = true;
    const p = __pill.the(), list = p.list.bind(p), watch = p.watchList.bind(p);
    const its = (s) => window.__hold && JSON.stringify(s) === ${J(J({ kind: "thread", order: [{ field: "last_at", desc: true }] }))};
    p.list = (s) => (its(s) ? undefined : list(s));
    p.watchList = (s, fn) => {
      let on = true;
      const stop = watch(s, (keys) => (its(s) ? void window.__held.push(() => on && fn(keys)) : fn(keys)));
      return () => ((on = false), stop());
    };
    return true;
  })()`);
const letGo = (app) => app.run(`(() => { window.__hold = false; for (const f of window.__held.splice(0)) f(); return true; })()`);
/** What the page asked the hub to do from now on, by name and words. */
const listen = (app) => app.run(`(() => { if (!window.__told) { const p = __pill.the(), o = p.send.bind(p); p.send = (n, a, x) => { window.__told.push([n, a?.text ?? null]); return o(n, a, x); }; } window.__told = []; return true; })()`);
const told = `window.__told.filter(([n, t]) => n.startsWith('thread.') && t !== null).map(([, t]) => t)`;
/** A key the field hears as an IME gives it: held for a word still being composed. */
const composed = (app, name, how) => app.run(`(() => { const e = new KeyboardEvent('keydown', { key: ${J(name)}, bubbles: true, cancelable: true, isComposing: ${how === "composing"} }); if (${how === "229"}) Object.defineProperty(e, 'keyCode', { value: 229 }); ${M}.dispatchEvent(e); return e.defaultPrevented; })()`);
const LONG = Array.from({ length: 24 }, (_, i) => `line ${i} of a long draft`).join("\n");

test("on a hub that does not offer it: @ lists tags alone, no @ button under a finger, no expanded draft; the rest of the composer is there", { timeout: 240_000 }, async (t) => {
  const app = await appOn("none", { signal: t.signal });
  try {
    assert.equal(await app.run(offered), false);
    const a = await running(app, "Composer controls");

    step("nothing typed: Stop alone; words: Stop, Queue, Steer");
    assert.deepEqual(await app.run(ends), ["Stop"]);
    await words(app, "queued by its key");
    await app.until(`(${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
    step("Ctrl+Shift+Enter queues; Steer goes into the turn, and Stop pressed at once after it does not stop it");
    await key(app, "Enter", 8 | 2);
    await hubSays("the words in the queue", () => queue(app, a).includes("queued by its key"));
    assert.equal(await value(app), "");
    await words(app, "steered by its button");
    assert.ok(await press(app, "Steer"));
    const steeredAt = await app.run("performance.now()");
    await app.until(`${M}.value === '' && (${ends}).includes('Stop')`, 5_000);
    await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); window.__sent = []; p.send = (n, a, x) => { window.__sent.push(n); return o(n, a, x); }; return true; })()`);
    // The second tap came right after the first, and is heard well past the guard's 600ms: a phone busy drawing what was
    // sent. Its press says when it was made; its click says that too in Chromium, and on iOS when the page got to it.
    await sleep(900);
    const stops = `window.__sent.filter((n) => /stop|interrupt/.test(n))`;
    for (const [engine, clicked] of [["Chromium", steeredAt + 150], ["iOS", null]]) {
      const heard = await app.run(`(() => {
        const b = document.querySelector('.cmp .sendc .stp'), at = (e, ms) => (ms === null || Object.defineProperty(e, "timeStamp", { value: ms }), e);
        const how = { bubbles: true, cancelable: true, detail: 1, pointerId: 7, pointerType: "touch", isPrimary: true };
        b.dispatchEvent(at(new PointerEvent("pointerdown", how), ${steeredAt} + 150));
        b.dispatchEvent(at(new PointerEvent("pointerup", how), ${steeredAt} + 200));
        const click = at(new PointerEvent("click", how), ${clicked});
        b.dispatchEvent(click);
        return click.timeStamp;
      })()`);
      if (clicked === null) assert.ok(heard - steeredAt > 850, `the premise: stamped as it is heard, ${heard - steeredAt} ms on`);
      await sleep(700);
      assert.deepEqual(await app.run(stops), [], `the second tap of the same press, as ${engine} stamps it`);
    }
    assert.equal(row(app, a).state, "running");
    assert.ok(!queue(app, a).some((q) => q.includes("steered")), "steered, never queued");
    step("Enter with nothing typed is no send: Stop pressed after it stops the turn");
    await app.run(`${M}.focus()`);
    await key(app, "Enter");
    assert.ok(await press(app, "Stop"));
    assert.deepEqual(await app.run(stops), ["thread.interrupt"], "a script's click is a press of its own");
    await hubSays("the turn stopped", () => row(app, a)?.state !== "running", 15_000);
    step("Stop pressed for itself a while after Steer stops the turn, by a pointer and by a key");
    for (const how of ["a pointer", "a key"]) {
      const c = await running(app, `Composer stopped by ${how}`);
      await words(app, "steered, then stopped");
      assert.ok(await press(app, "Steer"));
      await app.until(`${M}.value === '' && (${ends}).join() === 'Stop'`, 5_000).catch(say(app, ends));
      await sleep(800);
      await app.run(`(window.__sent = [], true)`);
      if (how === "a key") {
        await app.run(`(document.querySelector('.cmp .sendc .stp').focus(), true)`);
        const enter = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "\r", ...enter });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...enter });
      } else {
        await click(app, ".cmp .sendc .stp");
      }
      await app.until(`(${stops}).length > 0`, 3_000).catch(say(app, `window.__sent`));
      assert.deepEqual(await app.run(stops), ["thread.interrupt"], how);
      await hubSays(`the turn stopped by ${how}`, () => row(app, c)?.state !== "running", 15_000);
    }

    step("a queued message edited: said over the words with its place, Save and Cancel, the draft given back after either");
    const b = await running(app, "Composer queue");
    for (const text of ["first in the queue", "second in the queue"]) {
      await words(app, text);
      assert.ok(await press(app, "Queue"));
      await hubSays(text, () => queue(app, b).includes(text));
    }
    await words(app, "the draft under the edit");
    await app.until(`document.querySelector('.qs .qhp')?.textContent === 'first in the queue'`, 5_000).catch(say(app, `document.querySelector('.qs')?.innerText ?? null`));
    await app.run(`(document.querySelector('.qs .qh').click(), true)`);
    const edit = `[...document.querySelectorAll('.qs .qr [aria-label="Edit in the composer"]')]`;
    await app.until(`(${edit}).length === 2`, 5_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.qs .qr .qgn')].map((n) => n.textContent.trim())`), ["1", "2"], "numbered");
    // By the keyboard: the row the focus is in shows its three, and which one it is on by a tone, never a ring.
    await app.run(`(document.querySelector('.qs .qr .qg').focus(), true)`);
    const marked = `[...document.querySelectorAll('.qs .qr:first-child > .qa > .qb')].map((b) => [b.getAttribute('aria-label') || b.textContent.trim(), getComputedStyle(b).backgroundColor !== 'rgba(0, 0, 0, 0)', getComputedStyle(b).outlineStyle])`;
    for (const at of [0, 1, 2]) {
      await key(app, "Tab");
      await app.until(`document.activeElement === document.querySelectorAll('.qs .qr:first-child > .qa > .qb')[${at}]`, 3_000).catch(say(app, marked));
      await sleep(200);
      assert.deepEqual(await app.run(marked), ["Edit in the composer", "Send now", "Remove from queue"].map((l, i) => [l, i === at, "none"]));
    }
    await app.run(`((${edit})[1].click(), true)`);
    await app.until(`!!document.querySelector('.cmp-ed') && ${M}.value === 'second in the queue'`, 5_000);
    assert.equal(await app.run(`document.querySelector('.cmp-ed').innerText.replace(/\\s+/g, ' ').trim()`), "Editing queued message 2 of 2 Cancel");
    assert.ok((await app.run(ends)).includes("Save") && !(await app.run(ends)).some((l) => ["Queue", "Steer", "Send"].includes(l)), J(await app.run(ends)));
    await words(app, "second, then changed");
    for (const how of ["composing", "229"]) await composed(app, "Escape", how);
    await sleep(200);
    assert.ok((await app.run(`!!document.querySelector('.cmp-ed')`)) && (await value(app)) === "second, then changed", "an Escape that ends a composed word never lets the edit go");
    await key(app, "Enter", 8 | 2);
    assert.ok(await app.run(`!!document.querySelector('.cmp-ed')`), "Queue's key does nothing to an edit");
    assert.ok(await press(app, "Save"));
    // Its turn may end meanwhile, and take the first: the one edited is read by its own words.
    const kept = () => queue(app, b).includes("second, then changed") && !queue(app, b).includes("second in the queue");
    await hubSays("the edit kept", kept).catch((e) => assert.fail(`${e.message}: ${J({ queue: queue(app, b), state: row(app, b)?.state })}`));
    await app.until(`!document.querySelector('.cmp-ed') && ${M}.value === 'the draft under the edit'`, 5_000).catch(say(app, `${M}.value`));
    await app.until(`(${edit}).length > 0`, 5_000);
    await app.run(`((${edit})[0].click(), true)`);
    await app.until(`!!document.querySelector('.cmp-ed')`, 5_000);
    await words(app, "thrown away");
    assert.ok(await press(app, "Cancel"));
    await app.until(`!document.querySelector('.cmp-ed') && ${M}.value === 'the draft under the edit'`, 5_000).catch(say(app, `${M}.value`));
    assert.ok(kept() && !queue(app, b).includes("thrown away"), J(queue(app, b)));

    step("Up: a past message says how far back it is, and Escape gives the draft back");
    const back = `(document.querySelector('.comp-hst')?.innerText.replace(/\\s+/g, ' ').trim() ?? null)`;
    await words(app, "");
    await key(app, "ArrowUp");
    await app.until(`(${back} ?? '').startsWith('Past message 1 back')`, 5_000).catch(say(app, back));
    await key(app, "ArrowUp");
    await app.until(`(${back} ?? '').startsWith('Past message 2 back')`, 5_000).catch(say(app, back));
    assert.match(await app.run(back), /esc$/i);
    await key(app, "Escape");
    await app.until(`${back} === null && ${M}.value === ''`, 5_000).catch(say(app, back));

    step("a file dragged over: one tone up, no words, no ring, nothing moved, and the drop goes into the words");
    await words(app, "words under a drop");
    const look = `(() => { const f = ${FORM}, s = getComputedStyle(f), r = f.getBoundingClientRect(); return { on: f.classList.contains('drop'), bg: s.backgroundColor, chip: getComputedStyle(f.querySelector('.comp-r .u-btn')).backgroundColor, stop: f.querySelector('.stp') ? getComputedStyle(f.querySelector('.stp')).backgroundColor : null, ring: [s.boxShadow, s.outlineStyle, s.borderTopWidth], said: f.innerText, parts: [...f.querySelectorAll('.comp-w, .comp-bar, .tools, .comp-r, .sendc')].map((e) => { const b = e.getBoundingClientRect(); return [b.left - r.left, b.top - r.top, b.width, b.height, getComputedStyle(e).visibility].join(); }) }; })()`;
    const drag = (type) => `(() => { const d = new DataTransfer(); d.items.add(new File(['x'], 'notes.txt', { type: 'text/plain' })); document.querySelector('.cmp .comp-bar').dispatchEvent(new DragEvent(${J(type)}, { dataTransfer: d, bubbles: true, cancelable: true })); return true; })()`;
    for (const text of ["words under a drop", ""]) {
      await words(app, text);
      await sleep(250);
      const before = await app.run(look);
      await app.run(drag("dragover"));
      await app.until(`${FORM}.classList.contains('drop')`, 3_000);
      await sleep(250);
      const during = await app.run(look);
      assert.notEqual(during.bg, before.bg, "a tone up");
      assert.ok(during.chip !== before.chip && ![during.chip, during.stop].includes(during.bg), `its controls with it, still apart from it: ${J([before, during])}`);
      assert.deepEqual(during.ring, ["none", "none", "0px"]);
      assert.equal(during.said, before.said, "no words of its own");
      assert.deepEqual(during.parts, before.parts, "nothing in it moved");
      await app.run(drag("dragleave"));
      await app.until(`!${FORM}.classList.contains('drop')`, 3_000);
    }
    await app.run(drag("drop"));
    await app.until(`!!document.querySelector('.cmp #msg .ich') && !${FORM}.classList.contains('drop')`, 15_000);

    step("@: roles and projects, as ever");
    await typed(app, "Ask @");
    await app.until(listOpen, 10_000);
    await sleep(500);
    assert.deepEqual(await app.run(groups), ["Roles", "Projects"]);
    assert.equal(await app.run(`document.querySelector('[data-slot=trigger-menu-content] [role=listbox]').getAttribute('aria-label')`), "Roles and projects");
    assert.equal(await app.run(`document.querySelectorAll('[data-slot=trigger-menu-content] .mni-ref').length`), 0);
    await key(app, "Escape");
    step("a long draft scrolls in its box: no button to open it");
    await words(app, LONG);
    await sleep(300);
    assert.ok(await app.run(`${M}.scrollHeight > ${M}.clientHeight + 40`));
    assert.equal(await app.run(`!!document.querySelector('.comp-full') || ${FORM}.matches('.comp-long, .comp-tall')`), false);
    await words(app, "");

    step("a phone: at rest one line, open once written in, its place list held open, at rest again; no @ button");
    await finger(app, 390, 844);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    const rest = `!!document.querySelector('form.comp.comp-rest:not([data-parked] *)')`;
    await app.until(rest, 5_000);
    const line = await app.run(`(() => { const c = document.querySelector('.cmp').getBoundingClientRect(), s = getComputedStyle(document.querySelector('.cmp')); const q = document.querySelector('.cmp > .qs')?.getBoundingClientRect().height ?? 0; return { h: c.height - q, chips: document.querySelector('.cmp .comp-r').getClientRects().length }; })()`);
    assert.ok(Math.abs(line.h - 72) <= 1 && line.chips === 0, `one 72px line: ${J(line)}`);
    await tap(app, ".cmp #msg");
    await app.until(`!(${rest}) && !!document.querySelector('.cmp .comp-r .plc')?.getClientRects().length`, 5_000);
    assert.equal(await app.run(`document.querySelectorAll('.comp-at').length`), 0);
    await tap(app, ".cmp .comp-r .plc");
    await app.until(`!!document.querySelector('.pkp.plp')`, 5_000);
    await sleep(900);
    assert.ok(await app.run(`!!document.querySelector('.pkp.plp') && !(${rest})`), "the list opened from it is not closed under the finger");
    await key(app, "Escape");
    await app.until(`!document.querySelector('.pkp.plp')`, 5_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await app.until(rest, 5_000);
    // A past message says so whole at every width, with a turn running or none: no part of its row over another or past
    // the box, nor cut, and the place its name or its mark. In a narrow pane it is on a line of its own, over the row.
    const pastFits = async (where) => {
      for (const [width, height] of [[1194, 834], [834, 1194], [390, 844], [360, 740]]) {
        await finger(app, width, height);
        await words(app, "");
        await app.run(`(${M}.focus(), true)`);
        await key(app, "ArrowUp");
        await app.until(`(${back} ?? '').startsWith('Past message 1 back')`, 5_000).catch(say(app, back));
        await sleep(300);
        const past = await app.run(`(() => { const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom }; }; const n = document.querySelector('.cmp .plc .u-mp-place-n'); return { bar: box(document.querySelector('.cmp .comp-bar')), form: box(${FORM}), on: [...document.querySelectorAll('.cmp .comp-bar > *')].filter((e) => e.getBoundingClientRect().width).map((e) => ({ is: e.className, ...box(e), cut: e.matches('.comp-r, .comp-hst') && e.scrollWidth > e.clientWidth + 1 })), stub: !!n?.getClientRects().length && n.scrollWidth > n.clientWidth + 1 && n.clientWidth < 64 }; })()`);
        const at = `${where}, ${width}: ${J(past)}`, line = past.on.find((e) => /comp-hst/.test(e.is));
        assert.ok(line && !past.stub && past.on.every((e) => !e.cut && e.l >= past.bar.l - 0.5 && e.r <= past.bar.r + 0.5 && e.b <= past.form.b + 0.5), at);
        assert.ok(past.on.every((e, i) => past.on.every((o, j) => j <= i || e.r <= o.l + 0.5 || o.r <= e.l + 0.5 || e.b <= o.t + 0.5 || o.b <= e.t + 0.5)), `apart: ${at}`);
        if (width < 900) assert.ok(past.on.every((e) => e === line || e.t >= line.b - 0.5), `on its own line: ${at}`);
        await key(app, "Escape");
        await app.until(`${back} === null && ${M}.value === ''`, 5_000).catch(say(app, back));
      }
    };
    await pastFits(`its turn ${await app.run(`(${ends}).includes('Stop')`) ? "running" : "ended"}`);
    await running(app, "A past message while it runs");
    await pastFits("a turn running");
    await finger(app, 390, 844);
    // Words, kept as the focus goes, hold it open.
    await words(app, "a draft");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await sleep(700);
    assert.equal(await app.run(rest), false, "a draft keeps it open");
  } finally {
    await app.close();
  }
});

test("on a hub that offers it: @ cites a thread, an outcome or a task as a chip, sealed work never; a finger's button; a long draft opened; taken back with the hub's word", { timeout: 240_000 }, async (t) => {
  const app = await appOn("none,composer_ux_v2", { restartable: true, signal: t.signal });
  try {
    await app.until(offered, 30_000);
    const project = app.world.projects[0];
    made(app, "compartment.create", { name: "Vault", sealed: true });
    const sealed = made(app, "project.create", { name: "Sealed clients" });
    made(app, "project.set_compartment", { project: sealed, compartment: rows(app.hub, "compartment").find((c) => c.name === "Vault").id });
    const mine = made(app, "thread.create", { title: "Zebra audit, sealed", project: sealed });
    const zebra = made(app, "thread.create", { title: "Zebra crossing", project });
    assert.ok(sealed && mine && zebra, J({ sealed, mine, zebra }));
    // Later ones of the project's own: the one looked for is not among the three seen before its name is typed.
    for (const n of [1, 2, 3, 4]) made(app, "thread.create", { title: `Later talk ${n}`, project });
    await app.run(`(__pill.go(${J({ project, screen: { kind: "new" } })}), true)`);
    await app.until(`!!${M}`, 15_000);
    const chips = `[...${M}.querySelectorAll('.ich')].map((c) => c.textContent.trim())`;

    step("@: tags first, then three each of threads, outcomes and tasks");
    await typed(app, "Same cause as @");
    await app.until(`${listOpen} && (${groups}).includes('Threads')`, 15_000).catch(say(app, groups));
    const kinds = await app.run(groups);
    assert.deepEqual(kinds, ["Roles", "Projects", "Threads", "Outcomes", "Tasks"].filter((g) => kinds.includes(g)), "in that order");
    assert.ok(kinds[0] === "Roles" && kinds.includes("Outcomes") && kinds.includes("Tasks"), J(kinds));
    const shown = await app.run(`[...document.querySelectorAll('[data-slot=trigger-menu-content] .mng:not([hidden])')].filter((g) => g.querySelector('.mni-ref')).map((g) => [...g.querySelectorAll('[role=option]')].filter((o) => o.getClientRects().length).length)`);
    assert.ok(shown.every((n) => n > 0 && n <= 3), J(shown));
    assert.equal(await app.run(`document.querySelector('[data-slot=trigger-menu-content] [role=listbox]').getAttribute('aria-label')`), "Roles, projects, threads, outcomes and tasks");
    await app.until(`document.querySelector('[data-announcer=polite]')?.textContent.trim() === (${names}).length + ' suggestions. Up and Down to choose, Enter to insert'`, 5_000).catch(say(app, `[document.querySelector('[data-announcer=polite]')?.textContent, (${names}).length]`));
    assert.ok(!/(?:thr|out|itm|prj)_/.test(await app.run(`document.querySelector('[data-slot=trigger-menu-content]').textContent`)), "no id said");

    step("the keys walk what is seen alone, past a kind of sixty");
    assert.ok(await app.run(`document.querySelectorAll('[data-slot=trigger-menu-content] .mni-more').length`) > 50, "more unseen than scripts may nest");
    const seen = await app.run(names);
    assert.ok(!seen.includes("Zebra crossing"), J(seen));
    // A thread started while the list is up would be the latest: it comes in last, and no row seen moves.
    made(app, "thread.create", { title: "Just started", project });
    await app.until(`[...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option] .pkn')].some((o) => o.textContent === 'Just started')`, 10_000);
    assert.deepEqual(await app.run(names), seen, "nothing moves under the keys");
    const on = `document.querySelector('[data-slot=trigger-menu-content] [role=option][data-highlighted] .pkn')?.textContent`;
    const walked = [await app.run(on)];
    for (let i = 1; i < seen.length; i++) {
      await key(app, "ArrowDown");
      walked.push(await app.run(on));
    }
    assert.deepEqual(walked, seen, "each press is the next row seen");
    await key(app, "ArrowDown");
    assert.equal(await app.run(on), seen[0], "past the last seen is the first");
    await key(app, "ArrowUp");
    assert.equal(await app.run(on), seen.at(-1), "and back");

    step("a name typed at once, that no row seen has: the thread of this project, never the sealed one; Enter puts a chip in its place, and sends nothing");
    await app.send("Input.insertText", { text: "zebra" });
    await app.until(`(${names}).join() === 'Zebra crossing'`, 10_000).catch(say(app, names));
    await key(app, "Enter");
    await app.until(`${M}.value.includes(${J(`[[pill:ref:thread:${zebra}]]`)})`, 5_000).catch(say(app, `${M}.value`));
    assert.ok(!(await value(app)).includes("@"), "its @name is gone");
    assert.deepEqual(await app.run(chips), ["Zebra crossing"]);
    assert.equal(await app.run(`document.querySelectorAll('.rte-tag').length`), 0, "a chip, not a tag");
    assert.match(await app.run(`location.hash`), /new/, "nothing sent");

    step("from the sealed project: its own alone");
    await app.run(`(__pill.go(${J({ project: sealed, screen: { kind: "new" } })}), true)`);
    await app.until(`location.hash.includes(${J(sealed)}) && !!${M}`, 15_000);
    await typed(app, "As @zebra");
    await app.until(`(${names}).join() === 'Zebra audit, sealed'`, 15_000).catch(say(app, names));
    await key(app, "Enter");
    await app.until(`${M}.value.includes(${J(mine)})`, 5_000);
    await words(app, "");

    step("sixty newer tasks of another project's: the sealed project's own task, and an open project's, are offered still");
    made(app, "item.file", { project: sealed, title: "Quokka ledger, sealed", auto_dispatch: false });
    made(app, "item.file", { project, title: "Quokka ledger", auto_dispatch: false });
    const elsewhere = app.world.projects[1];
    assert.ok(elsewhere && elsewhere !== project);
    for (let i = 0; i < 65; i++) made(app, "item.file", { project: elsewhere, title: `Newer elsewhere ${i}`, auto_dispatch: false });
    for (const [at, title] of [[sealed, "Quokka ledger, sealed"], [project, "Quokka ledger"]]) {
      await app.run(`(__pill.go(${J({ project: at, screen: { kind: "new" } })}), true)`);
      await app.until(`location.hash.includes(${J(at)}) && !!${M}`, 15_000);
      await typed(app, "By @quokka");
      await app.until(`(${names}).join() === ${J(title)}`, 15_000).catch(say(app, names));
      await key(app, "Escape");
      await words(app, "");
    }

    step("a long draft: opened to the thread's height, its words and its row of controls kept, Escape or the button gives it back");
    const own = made(app, "thread.create", { title: "A long draft", project });
    await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id: own } })}), true)`);
    await app.until(`location.hash.includes(${J(own)}) && !!document.querySelector('.th:not(.fresh,.home-th)>.cmp #msg')`, 15_000);
    await words(app, "a short draft");
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.comp-full')`), false, "not for a short one");
    await words(app, LONG);
    await app.until(`document.querySelector('.comp-full')?.getAttribute('aria-pressed') === 'false'`, 5_000);
    const tall = `(() => { const f = ${FORM}.getBoundingClientRect(), b = document.querySelector('.cmp .comp-bar').getBoundingClientRect(); return { words: ${M}.clientHeight, top: f.top, bar: b.bottom, H: innerHeight }; })()`;
    const small = await app.run(tall);
    await app.run(`(document.querySelector('.comp-full').click(), true)`);
    await app.until(`${M}.clientHeight > ${small.words + 80}`, 5_000).catch(say(app, tall));
    const toggle = `(() => { const b = document.querySelector('.comp-full'); return b && [b.getAttribute('aria-label'), b.getAttribute('aria-pressed')]; })()`;
    assert.deepEqual(await app.run(toggle), ["Expanded", "true"], "one name, pressed or not");
    const large = await app.run(tall);
    assert.ok(large.top >= 0 && Math.abs(large.bar - small.bar) <= 1 && large.bar <= large.H, `on screen, its controls where they were: ${J([small, large])}`);
    // An empty thread's Desk has its intro over the box: more words than the room left scroll in it, none past the edge.
    await words(app, `${LONG}\n${LONG}\n${LONG}`);
    await sleep(300);
    const most = await app.run(tall);
    assert.ok(most.top >= 0 && Math.abs(most.bar - small.bar) <= 1, `however long: ${J([small, most])}`);
    assert.ok(await app.run(`${M}.scrollHeight > ${M}.clientHeight + 100`), "the rest scrolls");
    await words(app, LONG);
    await sleep(300);
    assert.equal(await app.run(`document.activeElement === ${M}`), true, "the words keep the focus");
    for (const how of ["composing", "229"]) await composed(app, "Escape", how);
    await sleep(200);
    assert.ok(await app.run(`${M}.clientHeight > ${small.words + 80}`), "an Escape that ends a composed word leaves it open");
    await app.run(`(window.__esc = 0, window.addEventListener('keydown', (e) => void (e.key === 'Escape' && !e.defaultPrevented && window.__esc++)), true)`);
    await key(app, "Escape");
    await app.until(`${M}.clientHeight === ${small.words}`, 5_000).catch(say(app, tall));
    assert.equal(await value(app), LONG, "the words as they were");
    assert.equal(await app.run(`window.__esc`), 0, "taken: nothing else on the page acts on the same press");
    // Changed while it was open, against the thread's own height: still past what the box shows, so still offered.
    await sleep(400);
    assert.deepEqual(await app.run(toggle), ["Expanded", "false"], "its button stays");
    await app.run(`(document.querySelector('.comp-full').click(), true)`);
    await app.until(`${M}.clientHeight > ${small.words + 80}`, 5_000).catch(say(app, tall));
    await words(app, "cut down to a line");
    await sleep(200);
    await app.run(`(document.querySelector('.comp-full').click(), true)`);
    await app.until(`!document.querySelector('.comp-full')`, 5_000).catch(say(app, toggle));
    step("a draft that fits is past the box once the box is narrower, with nothing typed, and fits again as it widens");
    await words(app, "words enough for some six lines of the box as it is ".repeat(12));
    await sleep(400);
    assert.equal(await app.run(`!!document.querySelector('.comp-full')`), false, J(await app.run(`[${M}.scrollHeight, ${M}.clientHeight, ${M}.clientWidth]`)));
    await app.send("Emulation.setDeviceMetricsOverride", { width: 640, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`!!document.querySelector('.comp-full')`, 5_000).catch(say(app, `[${M}.scrollHeight, ${M}.clientHeight, ${M}.clientWidth]`));
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`!document.querySelector('.comp-full')`, 5_000).catch(say(app, `[${M}.scrollHeight, ${M}.clientHeight, ${M}.clientWidth]`));

    step("the project's page: a long draft opens there too, its controls in view whatever the window's height");
    await app.run(`(__pill.go(${J({ project, screen: { kind: "none" } })}), true)`);
    await app.until(`!!document.querySelector('.main.dk > .cmp #msg')`, 15_000);
    for (const height of [900, 560]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height, deviceScaleFactor: 0, mobile: false });
      await words(app, "");
      await words(app, `${LONG}\n${LONG}`);
      await app.until(`document.querySelector('.comp-full')?.getAttribute('aria-pressed') === 'false'`, 5_000).catch(say(app, tall));
      const shut = await app.run(tall);
      await app.run(`(document.querySelector('.comp-full').click(), true)`);
      await app.until(`${M}.clientHeight >= ${shut.words + 30}`, 5_000).catch(say(app, tall));
      await sleep(300);
      const open = await app.run(tall);
      assert.ok(open.words >= shut.words + (height === 900 ? 150 : 30) && open.top >= 0 && open.bar <= open.H, `at ${height}: grown and all on screen: ${J([shut, open])}`);
      assert.ok(await app.run(`${M}.scrollHeight > ${M}.clientHeight + 100`), "the rest scrolls in it");
      await key(app, "Escape");
      await app.until(`${M}.clientHeight === ${shut.words}`, 5_000).catch(say(app, tall));
      assert.deepEqual(await app.run(toggle), ["Expanded", "false"]);
    }
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await words(app, "");
    await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id: own } })}), true)`);
    await app.until(`location.hash.includes(${J(own)}) && !!document.querySelector('.th > .cmp #msg')`, 15_000);

    step("comments past the strip's end fade toward it, whichever way the page reads");
    const fade = (dir) => app.run(`(() => { const root = document.documentElement, was = root.getAttribute('dir'); root.setAttribute('dir', ${J(dir)}); const a = document.createElement('div'); a.className = 'acs'; document.querySelector('.cmp.cmp-one').prepend(a); const s = getComputedStyle(a, '::after').backgroundImage; a.remove(); was === null ? root.removeAttribute('dir') : root.setAttribute('dir', was); return s; })()`);
    assert.match(await fade("ltr"), /^linear-gradient\(to left/);
    assert.match(await fade("rtl"), /^linear-gradient\(to right/);

    step("a finger's @ button opens the list; the resting line has none");
    await words(app, "");
    await finger(app, 390, 844);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await app.until(`!!document.querySelector('form.comp.comp-rest:not([data-parked] *)')`, 5_000);
    assert.equal(await app.run(`document.querySelector('.comp-at').getClientRects().length`), 0);
    await tap(app, ".cmp #msg");
    await app.until(`!!document.querySelector('.comp-at')?.getClientRects().length`, 5_000);
    const at = await app.run(`(() => { const b = document.querySelector('.comp-at'), r = b.getBoundingClientRect(); return [r.width, r.height, b.getAttribute('aria-label')]; })()`);
    assert.ok(at[0] >= 44 && at[1] >= 44 && at[2] === "Tag or cite", J(at));
    await tap(app, ".comp-at");
    await app.until(`${listOpen} && ${M}.value.endsWith('@') && (${groups}).includes('Threads')`, 10_000).catch(say(app, groups));
    const fit = await app.run(`(() => { const r = document.querySelector('[data-slot=trigger-menu-content]').getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, w: innerWidth, rows: [...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]')].filter((o) => o.getClientRects().length).every((o) => o.offsetHeight >= 44) }; })()`);
    assert.ok(fit.l >= 0 && fit.r <= fit.w && fit.t >= 0 && fit.rows, J(fit));
    await key(app, "Escape");

    step("the hub goes back to not offering it, the page open all the while: the opened draft closes, its button and @'s go");
    await words(app, LONG);
    await app.until(`!!document.querySelector('.comp-full')`, 5_000);
    await app.run(`(document.querySelector('.comp-full').click(), true)`);
    await app.until(`${FORM}.classList.contains('comp-tall')`, 5_000);
    await app.restartHub("0.1.1+abc123", { PILL_HUB_FEATURES: "none" });
    await app.until(`!(${offered}) && !document.querySelector('.comp-full, .comp-at') && !${FORM}.matches('.comp-tall, .comp-long')`, 40_000).catch(say(app, `[${offered}, ${FORM}.className]`));
    assert.equal(await value(app), LONG, "every word kept");
  } finally {
    await app.close();
  }
});

/** Each of `keys` (its name, and its modifiers) pressed under an @ list held open with no row: the list goes, and the key is the words'. */
async function steps(app, keys) {
  // How far into the words the caret is.
  const caret = `(() => { const e = ${M}, r = document.createRange(), s = getSelection(); r.setStart(e, 0); r.setEnd(s.focusNode, s.focusOffset); return r.toString().length; })()`;
  const held = `[${listOpen}, (${names}).length, ${M}.value.split('\\n').at(-1)]`;
  for (const [k, modifiers = 0] of keys) {
    await app.until(`!document.querySelector('[data-slot=trigger-menu-content]')`, 5_000);
    await holdReads(app);
    await words(app, "the first of two lines\n");
    await app.run(`(getSelection().selectAllChildren(${M}), getSelection().collapseToEnd(), true)`);
    await app.send("Input.insertText", { text: "ping @samwhoever" });
    await app.until(`JSON.stringify(${held}) === ${J(J([true, 0, "ping @samwhoever"]))}`, 5_000).catch(say(app, `[${J(k)}, ${held}, ${M}.value, document.activeElement?.id, document.hasFocus()]`));
    await sleep(300);
    const had = await value(app), at = await app.run(caret);
    await app.run(`(window.__kept = null, document.querySelector('.cmp').addEventListener('keydown', (e) => { window.__kept = e.defaultPrevented; }, { once: true }), true)`);
    await key(app, k, modifiers);
    await app.until(`!(${listOpen})`, 5_000).catch(say(app, held));
    assert.equal(await app.run("window.__kept"), false, `${k} is not the list's`);
    if (k === "ArrowUp") assert.ok((await app.run(caret)) < at - 10, `up a line: ${at}, then ${await app.run(caret)}`);
    assert.deepEqual([await value(app), await app.run(told)], [had, []], `${k}: nothing sent, nothing lost`);
    await letGo(app);
  }
  await words(app, "");
}

test("the @ list never keeps Enter to itself with nothing to put in: while its kinds are read, and once they are; a / that names nothing neither", { timeout: 180_000 }, async (t) => {
  const app = await appOn("none,composer_superpowers,composer_ux_v2", { signal: t.signal });
  try {
    const project = app.world.projects[0];
    const id = await app.run(`__pill.the().send("thread.create", ${J({ project, title: "Names nobody has", harness: "claude-code" })}).answer.then((a) => a.output.row.id)`);
    await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id } })}), true)`);
    await app.until(`location.hash.includes(${J(id)}) && !!document.querySelector('.th:not(.fresh,.home-th)>.cmp #msg') && ${offered}`, 15_000);
    await listen(app);
    const shown = `[${listOpen}, (${names}).length, ${M}.value]`;
    // The last list gone from the page, not only shutting.
    const gone = () => app.until(`!document.querySelector('[data-slot=trigger-menu-content]')`, 5_000);
    for (const text of ["ping @samwhoever", "look in /tmpwhatever"]) {
      const cites = text.includes("@");
      step(`${text}: Enter while the list's kinds are still read`);
      await gone();
      await holdReads(app);
      await typed(app, text);
      await sleep(600);
      assert.deepEqual(await app.run(shown), [cites, 0, text], cites ? "held open for them, with nothing in it" : "a / waits on none of them");
      if (cites) assert.equal(await app.run(`getComputedStyle(document.querySelector('[data-slot=trigger-menu-content]')).visibility`), "hidden", "and not drawn empty");
      await key(app, "Enter");
      await app.until(`${M}.value === '' && (${told}).includes(${J(text)})`, 5_000).catch(say(app, `[${shown}, ${told}]`));
      step(`${text}: once they are read, with no key since`);
      await listen(app);
      await gone();
      await typed(app, text);
      await sleep(600);
      assert.equal(await app.run(listOpen), cites);
      assert.equal(await app.run(`window.__held.length > 0`), cites, "a / asks for none of them");
      await letGo(app);
      await app.until(`!(${listOpen})`, 5_000).catch(say(app, shown));
      await key(app, "Enter");
      await app.until(`${M}.value === '' && (${told}).includes(${J(text)})`, 5_000).catch(say(app, `[${shown}, ${told}]`));
      await listen(app);
    }

    step("nor the keys that step through its rows: each is the words' own by its first press");
    await steps(app, [["ArrowUp"], ["PageUp"], ["ArrowDown"], ["PageDown"]]);
    // Ctrl+P last: let go by the list, it is the app's own (Go to file), which takes the focus.
    step("nor, on a Mac, Ctrl+N and Ctrl+P, which step through them there");
    const url = await app.run("location.href");
    await app.send("Emulation.setUserAgentOverride", { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36", platform: "MacIntel" });
    await app.run("(window.__before = true)");
    await app.send("Page.reload");
    await app.until(`!window.__before && navigator.platform === 'MacIntel' && typeof __pill !== 'undefined' && location.href === ${J(url)} && !!${M} && ${offered} && __pill.the().status.caughtUp && !!__pill.the().row('thread', ${J(id)})`, 30_000);
    // The words are the page's own to give back as it settles (the thread's row, its draft): typed only after.
    await sleep(1_500);
    await listen(app);
    await steps(app, [["n", 2], ["p", 2]]);
    await sleep(500);
    if (await app.run(`document.activeElement !== ${M}`)) await key(app, "Escape");
    await words(app, "");
    await app.until(`document.activeElement === ${M} && !document.querySelector('dialog[open], [role=dialog]')`, 5_000).catch(say(app, `[document.activeElement?.className, document.querySelector('dialog[open], [role=dialog]')?.className]`));
    await listen(app);

    step("a row that is shown is still Enter's, whatever is still read");
    await gone();
    await holdReads(app);
    await typed(app, "@");
    await app.until(`${listOpen} && (${names}).length > 0`, 5_000).catch(say(app, shown));
    assert.equal(await app.run(`getComputedStyle(document.querySelector('[data-slot=trigger-menu-content]')).visibility`), "visible");
    const first = await app.run(`document.querySelector('[data-slot=trigger-menu-content] [role=option][data-highlighted] .pkn').textContent`);
    await key(app, "Enter");
    await app.until(`${M}.value === ${J(`@${first} `)}`, 5_000).catch(say(app, shown));
    assert.deepEqual(await app.run(told), [], "put in, not sent");

    step("a send the secret guard holds back is no send: Stop pressed at once after it stops the turn");
    await letGo(app);
    const busy = await running(app, "Held back");
    made(app, "ask.raise", { thread: busy, title: "Add the release token", context: "The composer test needs a token.", parts: [{ id: "s", kind: "secret", name: "ux-release-token", what: "A token for the test" }] });
    await hubSays("the ask on the page", () => app.run(`document.body.innerText.includes('Add the release token')`));
    await words(app, `the key is ${"ghp_" + "Z7k2Qm9Lr4Tx8Wp1Ns6Vb3Hc5Jd0Fg2Ya4E"}`);
    await app.until(`(${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
    await listen(app);
    await app.run(`(() => { const b = (l) => [...document.querySelectorAll('.cmp .sendc button')].find((x) => (x.getAttribute('aria-label') || x.textContent.trim()) === l); b('Steer').click(); b('Stop').click(); return true; })()`);
    assert.deepEqual([await app.run(told), (await value(app)).startsWith("the key is")], [[], true], "held back, its words kept");
    assert.deepEqual(await app.run(`window.__told.map(([n]) => n).filter((n) => n === 'thread.interrupt')`), ["thread.interrupt"], "Stop asked, once");
    await hubSays("the turn stopped", () => row(app, busy)?.state !== "running", 8_000);
    await words(app, "");
    await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id } })}), true)`);
    await app.until(`location.hash.includes(${J(id)}) && !!${M}`, 15_000);
    await listen(app);
    await holdReads(app);

    step("under a finger Enter is a new line there, as anywhere");
    await finger(app, 390, 844);
    await tap(app, ".cmp #msg");
    await gone();
    await typed(app, "ping @samwhoever");
    await sleep(600);
    assert.deepEqual(await app.run(shown), [true, 0, "ping @samwhoever"]);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, text: "\r" });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
    await app.until(`${M}.value.startsWith('ping @samwhoever\\n')`, 5_000).catch(say(app, shown));
    assert.deepEqual([await app.run(told), await app.run(listOpen)], [[], false]);
    await letGo(app);
  } finally {
    await app.close();
  }
});

test("a phone's row while a turn runs: Steer by its word, each button a finger's whole size, and the model never a stub of its name", { timeout: 180_000 }, async (t) => {
  const app = await appOn("none", { signal: t.signal });
  try {
    await finger(app, 390, 844);
    const live = async (args) => {
      const made = await app.run(`__pill.the().send("thread.create", ${J({ harness: "claude-code", ...args })}).answer`);
      assert.ok(made.ok, J(made));
      const id = made.output.row.id;
      await app.run(`(__pill.go(${J({ project: args.project ?? null, screen: { kind: "thread", id } })}), true)`);
      await app.until(`location.hash.includes(${J(id)}) && !!${M}`, 15_000);
      await app.run(`__pill.the().send("thread.send", ${J({ thread: id, text: "show me live work" })}).answer.then(() => true)`);
      await app.until(`(${ends}).includes('Stop')`, 40_000);
      await words(app, "Leave out the excess, I know it already");
      await app.until(`(${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
    };
    const look = `(() => {
      const f = ${FORM}, box = f.getBoundingClientRect(), on = [...f.querySelectorAll('.comp-bar button')].filter((b) => b.getClientRects().length);
      const said = f.querySelector('.snd-st > .snd-l').getBoundingClientRect(), chip = f.querySelector('.u-mp-chip'), n = chip?.querySelector('.u-mp-chip-n');
      const drawn = chip?.getClientRects().length ? [...chip.children].filter((e) => e.getClientRects().length).map((e) => (e.classList.contains('u-mp-mk') ? 'mark' : e === n ? (parseFloat(getComputedStyle(e).fontSize) ? e.textContent : getComputedStyle(e, '::after').content === 'none' ? '' : e.dataset.short) : 'more')) : null;
      return {
        inside: on.every((b) => { const r = b.getBoundingClientRect(); return r.left >= box.left && r.right <= box.right; }),
        apart: on.map((b) => b.getBoundingClientRect()).sort((a, b) => a.left - b.left).every((r, i, all) => !i || r.left >= all[i - 1].right - 0.5),
        small: on.map((b) => [b.getAttribute('aria-label') || b.textContent.trim(), b.getBoundingClientRect().width, b.getBoundingClientRect().height]).filter(([, w, h]) => w < 44 || h < 44),
        gaps: (() => { const [stop, queue, steer] = ['.stp', '.btn.snd-w', '.snd-st'].map((s) => { const e = f.querySelector('.sendc > ' + s), r = e.getBoundingClientRect(), c = getComputedStyle(e); return [r.left + parseFloat(c.borderLeftWidth), r.right - parseFloat(c.borderRightWidth)]; }); return [queue[0] - stop[1], steer[0] - queue[1]].map(Math.round); })(),
        steer: said.width > 20 ? 'word' : 'arrow', arrow: !!f.querySelector('.snd-st > .ic').getClientRects().length,
        // How far the chip's words stand from Queue's: the middle of each word's own line.
        line: (() => { const q = f.querySelector('.btn.snd-w'), r = document.createRange(); r.selectNodeContents(q); const mid = (b) => (b.top + b.bottom) / 2; return n?.getClientRects().length ? mid(n.getBoundingClientRect()) - mid(r.getBoundingClientRect()) + (getComputedStyle(n).display === 'flex' || parseFloat(getComputedStyle(n).fontSize) ? 0 : 99) : 0; })(),
        chip: drawn, cut: !!n?.getClientRects().length && n.scrollWidth > n.clientWidth + 1, called: chip?.getAttribute('aria-label') ?? null,
      };
    })()`;
    const at = async (width, height = 844) => {
      await finger(app, width, height);
      await sleep(300);
      const m = await app.run(look);
      assert.ok(m.inside && m.apart && !m.small.length && !m.cut, `${width}: ${J(m)}`);
      if (width < 600) assert.notEqual(m.steer === "word", m.arrow, `one or the other: ${J(m)}`);
      assert.deepEqual(m.gaps, [8, 8], `${width}: evenly apart, as painted: ${J(m)}`);
      return m;
    };
    step("in a project, which picks no model: its word on every phone");
    await live({ project: app.world.projects[0], title: "Steered in a project" });
    for (const width of [430, 390, 360, 320]) assert.equal((await at(width)).steer, "word", `${width}`);
    step("on a tablet: both, and as evenly apart");
    const wide = await at(834, 1194);
    assert.deepEqual([wide.steer, wide.arrow], ["word", true], J(wide));
    step("at Home with no model picked: the word, and what is picked there by one word");
    await live({ project: null, title: "No model picked" });
    const none = await at(390);
    assert.deepEqual([none.steer, none.chip, none.called], ["word", ["Model"], "Model: Choose a model"], J(none));
    assert.ok(Math.abs(none.line) <= 0.5, `on the line of the words beside it: ${none.line}px off`);
    assert.deepEqual([(await at(360)).steer, (await at(320)).chip], ["arrow", null], "narrower, the arrow; at the least, no model beside it");
    step("with one picked: its mark, called by its whole name; and its name where there is room");
    await live({ project: null, title: "A model picked", model: "Sonnet 5.5", effort: "High" });
    const one = await at(390);
    assert.deepEqual([one.steer, one.chip], ["word", ["mark"]], J(one));
    assert.match(one.called, /^Model: Sonnet 5\.5, High/);
    await words(app, "");
    await app.until(`(${ends}).join() === 'Stop'`, 5_000);
    await sleep(300);
    assert.ok((await app.run(look.replace(`f.querySelector('.snd-st > .snd-l').getBoundingClientRect()`, "{ width: 0 }").replace(`!!f.querySelector('.snd-st > .ic').getClientRects().length`, "false").replace(/gaps: .*/, ""))).chip.includes("Sonnet 5.5"), "the name is back with the room");
  } finally {
    await app.close();
  }
});

/**
 * Lets a test hold a thread as the page has it. `__keep(id, as)`: its row stays as it is, with `as` over it, whatever the
 * hub says from then on; `__still(id)`: its transcript stays too. The stand-in's turn ends in some twenty seconds; held,
 * it runs on the page for as long as its row of controls is read. Asked for before the thread is opened.
 */
const holdThreads = (app) =>
  app.run(`(() => {
    const p = __pill.the(), row = p.row.bind(p), watchRow = p.watchRow.bind(p), watchThread = p.watchThread.bind(p);
    const kept = new Map(), still = new Set(), hears = new Set();
    p.row = (kind, key) => (kind === 'thread' && kept.get(key)) || row(kind, key);
    p.watchRow = (kind, key, fn) => {
      if (kind !== 'thread') return watchRow(kind, key, fn);
      const h = { key, fn }, stop = watchRow(kind, key, (r) => { if (!kept.has(key)) fn(r); });
      hears.add(h);
      return () => (hears.delete(h), stop());
    };
    p.watchThread = (t, fn, limit) => watchThread(t, (w) => { if (!still.has(t)) fn(w); }, limit);
    window.__keep = (key, as) => { const r = { ...p.row('thread', key), ...as }; kept.set(key, r); for (const h of [...hears]) if (h.key === key) h.fn(r); return true; };
    window.__still = (key) => (still.add(key), true);
    return true;
  })()`);

/**
 * The composer's row of controls as drawn: each button that acts on the turn, and the microphone, with what is under a
 * press at five points across it when that is not itself, and the widest any chip goes into it; which chips there are,
 * and by what; and the room the pane has.
 */
const ACTS = `(() => {
  const f = ${FORM}, bar = f.querySelector(':scope > .comp-bar'), th = f.closest('.th'), pad = getComputedStyle(th);
  const drawn = (e) => !!e && e.getClientRects().length > 0 && e.getBoundingClientRect().width > 2;
  const n = (x) => Math.round(x * 10) / 10;
  const box = (e) => { const b = e.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom }; };
  const chip = bar.querySelector('.comp-r > .u-mp-chip'), place = bar.querySelector('.comp-r > .u-mp-place'), at = bar.querySelector('.tools > .comp-at'), steer = bar.querySelector('.sendc > .snd-st');
  const chips = [chip, place, at].filter(drawn).map((e) => [e, box(e)]);
  const acts = { Microphone: ':scope > .vb > button', Stop: '.sendc > .stp', Queue: '.sendc > .btn.snd-w', Steer: '.sendc > .snd-st', Send: '.sendc > .snd:not(.snd-w)' };
  const on = Object.entries(acts).map(([name, sel]) => [name, bar.querySelector(sel)]).filter(([, e]) => drawn(e)).map(([name, e]) => {
    const b = box(e), under = [0.1, 0.3, 0.5, 0.7, 0.9].map((x) => document.elementFromPoint(b.l + (b.r - b.l) * x, (b.t + b.b) / 2)).filter((hit) => !e.contains(hit)).map((hit) => (hit?.closest('button') ?? hit)?.className ?? 'nothing');
    return { name, l: n(b.l), r: n(b.r), h: n(b.b - b.t), under, into: n(Math.max(0, ...chips.map(([, c]) => Math.min(b.r, c.r) - Math.max(b.l, c.l)))) };
  });
  return {
    room: n(th.clientWidth - parseFloat(pad.paddingLeft) - parseFloat(pad.paddingRight)), phone: !!f.closest('.phn'), end: n(box(bar).r), on,
    model: drawn(chip) ? (drawn(chip.querySelector('.u-mp-chip-n')) ? 'name' : 'mark') : null, place: drawn(place) ? (drawn(place.querySelector('.u-mp-place-n')) ? 'name' : 'mark') : null, at: drawn(at),
    steer: drawn(steer) ? [drawn(steer.querySelector('.snd-l')) && 'word', drawn(steer.querySelector('.ic')) && 'arrow'].filter(Boolean).join() : null,
  };
})()`;

/** A machine paired and never connected: offered where work runs, and unavailable. */
const addOffline = (app, name) => {
  const paired = JSON.parse(execFileSync(resolve(HERE, "../../../target/release/pill-hub"), ["pair", name, "--data", app.hub], { encoding: "utf8" }));
  assert.ok(paired.node, J(paired));
  return paired.node;
};

/**
 * What `seen` reads once it has stopped moving: a row's chips are fitted a frame or two after its pane's width changes.
 * Two frames are drawn before each read: a busy full Chrome can draw none for longer than the wait, and two reads from
 * before the change would then agree.
 */
async function unmoved(app, seen) {
  let was = "";
  for (let i = 0; i < 40; i++) {
    await sleep(80);
    await app.run("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))");
    const now = J(await app.run(seen));
    if (now === was) break;
    was = now;
  }
  return JSON.parse(was);
}

/** What a row with words or a reference to send shows beside Stop and Queue, by the room its pane has. */
function gives({ room, phone }, home) {
  const steer = home && room >= 360 && room < 390 ? "arrow" : room < 500 ? "word" : "word,arrow";
  return { model: home && room >= 360, place: room >= (home ? 480 : 390) && !phone, steer, at: false };
}

test("a turn runs in a pane of any width: no chip over Stop, Queue, Steer, Send or the microphone, with words, a reference alone, nothing typed, or Stop beside Send; a press on Stop stops it", { timeout: 600_000 }, async (t) => {
  const app = await appOn("none,composer_ux_v2", { signal: t.signal });
  let chain = null;
  try {
    await app.until(offered, 30_000);
    chain = addChain(app.hub);
    const project = app.world.projects[0], studio = `node:${rows(app.hub, "node").find((n) => n.name === "Studio server").id}`;
    // The model and the count of failovers are put on the row as the page has it: set at the hub, the turn would wait for
    // an account that runs the one, or for a sandbox.
    const astra = { model: "GPT 6.3 Astra", effort: "high", harness: "codex" }, count = { target: "sandbox:auto" }, vm = { target: studio.replace("node:", "vm:") };
    const ROWS = [
      ["Home, a place", null, astra],
      ["Home, a failover count", null, { ...astra, ...count }],
      ["Home, no model picked, a failover count", null, count],
      ["a project's place", project, {}],
      // One it cannot leave: a lock and the `VM` badge in the place's chip.
      ["Home, a locked place", null, { ...astra, ...vm }],
      ["Home, no model picked, a locked place", null, vm],
      ["a project's locked place", project, vm],
    ];
    /** What the place's chip shows once the row's target is drawn in it. */
    const drawn = { [count.target]: ".cmp .u-mp-place .u-mp-place-b", [vm.target]: ".cmp .u-mp-place[data-locked] .u-mp-place-v" };
    const MOUSE = [[620, 900], [700, 900], [1440, 900]];
    const TOUCH = [[320, 844], [360, 844], [390, 844], [430, 844], [615, 1000], [664, 1000], [674, 1000], [700, 1000], [744, 1133], [810, 1080], [834, 1194]];
    /** A thread with a turn running in it, on screen. */
    const begin = async (title, project) => {
      const id = made(app, "thread.create", { title, project, harness: "claude-code" });
      made(app, "thread.set_target", { thread: id, target: studio });
      await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id } })}), true)`);
      await app.until(`location.hash.includes(${J(id)}) && !!document.querySelector('.th:not(.fresh,.home-th) > .cmp #msg')`, 20_000);
      made(app, "thread.send", { thread: id, text: "show me live work" });
      await app.until(`(${ends}).includes('Stop') && __pill.the().row('thread', ${J(id)})?.state === 'running'`, 40_000).catch(say(app, `[${ends}, __pill.the().row('thread', ${J(id)})]`));
      return id;
    };
    const size = async (touch, width, height) => {
      if (touch) return finger(app, width, height);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.until(`innerWidth === ${width}`, 10_000);
    };
    const settled = () => unmoved(app, ACTS);
    const wrong = [];
    let read = 0;
    const sweep = async (touch, row, state) => {
      const home = row.startsWith("Home"), sends = state === "words" || state === "a reference";
      for (const [width, height] of touch ? TOUCH : MOUSE) {
        await size(touch, width, height);
        const m = await settled(), where = `${width} ${touch ? "touch" : "mouse"}, ${row}, ${state}`;
        const bad = (why) => wrong.push(`${where}: ${why}`);
        read++;
        const names = m.on.map((b) => b.name).join();
        const want = { "nothing typed": "Microphone,Stop", "Stop beside Send": "Microphone,Stop,Send" }[state] ?? "Microphone,Stop,Queue,Steer";
        if (names !== want) bad(`${names} drawn, not ${want}`);
        for (const b of m.on) {
          if (touch && b.h < 43.9) bad(`${b.name} is ${b.h} tall`);
          // Known, and its own task: under a finger, with no model picked, a failover count and nothing typed, the chips touch the microphone.
          if (b.name === "Microphone" && row === "Home, no model picked, a failover count" && state === "nothing typed" && touch && m.room < 390) continue;
          if (b.under.length) bad(`${b.name} is under ${b.under.join(" and ")}`);
          if (b.into > 1) bad(`a chip goes ${b.into} into ${b.name}`);
        }
        if (m.on.length && m.on.at(-1).r > m.end + 0.5) bad(`${m.on.at(-1).name} ends ${m.on.at(-1).r - m.end} past the row`);
        if (!sends) continue;
        const has = { model: !!m.model, place: !!m.place, steer: m.steer, at: m.at }, should = gives(m, home);
        if (J(has) !== J(should)) bad(`in ${m.room}: ${J(has)}, not ${J(should)}`);
        // By its name wherever there is room for it: a finger's row, with a model picked or a plain place.
        if (touch && row === "Home, a place" && m.room >= 360 && m.room < 480 && m.model !== (m.room < 430 ? "mark" : "name")) bad(`in ${m.room} the model is its ${m.model}`);
        if (touch && row === "a project's place" && m.room >= 430 && !m.phone && m.place !== "name") bad(`in ${m.room} the place is its ${m.place}`);
        const [mic, stop] = ["Microphone", "Stop"].map((name) => m.on.find((b) => b.name === name));
        if (m.room < 360 && mic && stop && stop.l - mic.r > 4) bad(`the microphone is ${stop.l - mic.r} from Stop`);
      }
    };

    // A mouse first: a Chrome that had touch loses the mouse its launch flags gave it.
    for (const touch of [false, true]) {
      if (touch) {
        step("a finger, a window of 615: a press on Stop with words typed stops the turn");
        await finger(app, 615, 1000);
        await app.run(`__keep(${J(await begin("Stopped by a finger", null))}, ${J({ ...astra, state: "running" })})`);
        await words(app, "Leave out the excess, I know it already");
        await app.until(`(${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
        await settled();
        await listen(app);
        await tap(app, ".cmp .sendc .stp");
        await sleep(500);
        const asked = await app.run(`window.__told.map(([n]) => n).filter((n) => n === 'thread.interrupt')`);
        if (J(asked) !== J(["thread.interrupt"])) wrong.push(`615 touch, a press on Stop: asked ${J(asked)}, ${await app.run(`document.querySelector('.pkp.plp') ? 'and opened Where it runs' : 'and opened nothing'`)}`);
        await key(app, "Escape");
      } else await holdThreads(app);
      for (const [row, at, as] of ROWS) {
        step(`${touch ? "a finger" : "a mouse"}: ${row}`);
        await size(touch, touch ? 834 : 1440, touch ? 1194 : 900);
        const id = await begin(`${row}, ${touch ? "a finger" : "a mouse"}`, at);
        // The turn run ahead of the queue: the record says queued while it streams, so Stop stands beside Send.
        await app.run(`__keep(${J(id)}, ${J({ ...as, state: "queued", queued: [] })})`);
        await words(app, "");
        await app.until(`(${ends}).join() === 'Stop,Send'`, 10_000).catch(say(app, ends));
        await app.run(`__still(${J(id)})`);
        if (as.target) await app.until(`!!document.querySelector(${J(drawn[as.target])})`, 15_000);
        await sweep(touch, row, "Stop beside Send");
        await app.run(`__keep(${J(id)}, { state: "running" })`);
        await app.until(`(${ends}).join() === 'Stop'`, 5_000).catch(say(app, ends));
        await sweep(touch, row, "nothing typed");
        await words(app, "Leave out the excess, I know it already");
        await app.until(`(${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
        await sweep(touch, row, "words");
        await words(app, "");
        await app.until(`(${ends}).join() === 'Stop'`, 5_000).catch(say(app, ends));
        await app.run(`__pill.drafts.ref(${J(id)}, ${J({ kind: "thread", id: app.world.threads[0], title: "Supplier quotes" })}).then(() => true)`);
        await app.until(`${FORM}.classList.contains('comp-has') && (${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
        await sweep(touch, row, "a reference");
      }
    }
    assert.equal(read, ROWS.length * 4 * (MOUSE.length + TOUCH.length), "every row, state and width read");
    assert.equal(wrong.length, 0, `${wrong.length} wrong:\n${wrong.join("\n")}`);
  } finally {
    chain?.done();
    await app.close();
  }
});

/**
 * The model picker, or Where it runs, as it is open on screen: its box, whether it is what is seen over all of it, whether
 * it has the focus; the composer's shape (from the first of its parts drawn) and the chip it opens from, if that is drawn.
 */
const PICKER = `(() => {
  const p = document.querySelector('.u-mp[data-open], .pkp.plp[data-open]'), f = ${FORM};
  if (!p) return null;
  const n = Math.round, box = (e) => { const b = e.getBoundingClientRect(); return { l: n(b.left), r: n(b.right), t: n(b.top), b: n(b.bottom) }; };
  const b = p.getBoundingClientRect(), part = [...f.parentElement.children].find((e) => e.matches('.qs,.brc,.acs,.cmp-up,.cmp-ed,form') && e.getClientRects().length);
  const chip = f.querySelector(p.matches('.u-mp') ? '.comp-r > .u-mp-chip' : '.comp-r > .u-mp-place');
  const seen = [0.1, 0.5, 0.9].every((x) => [0.1, 0.5, 0.9].every((y) => p.contains(document.elementFromPoint(b.left + b.width * x, b.top + b.height * y))));
  return { what: p.matches('.u-mp') ? 'model' : 'place', ...box(p), seen, focus: p.contains(document.activeElement), shape: { ...box(part), r: box(f).r }, chip: chip?.getClientRects().length ? box(chip) : null };
})()`;

test("a turn runs in a narrow pane: /model opens over the composer once its chip has stepped out, in its own pane, with the focus; a picker already open stays; a phone's is its sheet", { timeout: 600_000 }, async (t) => {
  const app = await appOn("none,composer_superpowers,composer_ux_v2", { signal: t.signal });
  try {
    await app.until(offered, 30_000);
    await holdThreads(app);
    const studio = `node:${rows(app.hub, "node").find((n) => n.name === "Studio server").id}`, astra = { model: "GPT 6.3 Astra", effort: "high", harness: "codex" };
    const WORDS = "Leave out the excess, I know it already";
    const begin = async (title, project, as) => {
      const id = made(app, "thread.create", { title, project, harness: "claude-code" });
      made(app, "thread.set_target", { thread: id, target: studio });
      await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id } })}), true)`);
      await app.until(`location.hash.includes(${J(id)}) && !!document.querySelector('.th:not(.fresh,.home-th) > .cmp #msg')`, 20_000);
      made(app, "thread.send", { thread: id, text: "show me live work" });
      await app.until(`(${ends}).includes('Stop') && __pill.the().row('thread', ${J(id)})?.state === 'running'`, 40_000).catch(say(app, ends));
      await app.run(`(__keep(${J(id)}, ${J({ ...as, state: "running", queued: [] })}), __still(${J(id)}))`);
      return id;
    };
    const size = async (touch, width, height) => {
      if (touch) return finger(app, width, height);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.until(`innerWidth === ${width}`, 10_000);
    };
    const wrong = [];
    let read = 0;
    /** Reads the open picker and says what is wrong with it; `on`: what it is to stand on. */
    const look = async (where, on) => {
      read++;
      const m = await unmoved(app, PICKER), bad = (why) => wrong.push(`${where}: ${why}, ${J(m)}`);
      if (!m) return bad(`nothing is open, the focus on ${await app.run("document.activeElement?.outerHTML.slice(0, 120)")}`);
      if (!m.seen) bad("it is not what is seen where it stands");
      if (!m.focus) bad("it has not the focus");
      const H = await app.run("innerHeight"), W = await app.run("innerWidth");
      if (on === "sheet") {
        if (m.l !== 0 || m.r !== W || Math.abs(m.b - H) > 1) bad(`it is no sheet from the foot of ${W} by ${H}`);
        return;
      }
      if (!!m.chip !== (on === "chip")) return bad(`its chip is ${m.chip ? "" : "not "}drawn`);
      const base = m.chip ?? m.shape, gap = m.what === "model" ? 4 : 8;
      if (Math.abs(base.t - m.b - gap) > 1) bad(`it ends ${base.t - m.b} over its ${on}, not ${gap}`);
      if (on === "composer" && (Math.abs(m.l - base.l) > 1 || m.r > base.r + 1)) bad("it is not lined up with the composer, inside its ends");
      if (m.t < 0) bad("it runs off the top");
    };
    const shut = async (where, want, has = `document.activeElement === ${M}`) => {
      await key(app, "Escape");
      // Gone, its way out done: until then a phone's sheet keeps the page behind it from being pressed.
      await app.until(`!document.querySelector('.u-mp, .pkp.plp') && !${FORM}.closest('[inert]')`, 5_000).catch(say(app, PICKER));
      await app.until(has, 3_000).catch(async () => wrong.push(`${where}: closed, the focus is wrong: ${await app.run("document.activeElement?.outerHTML.slice(0, 120)")}`));
      if ((await value(app)).trim() !== want) wrong.push(`${where}: closed, the words are ${J(await value(app))}`);
    };
    const slash = async () => {
      await app.run(`(${M}.focus(), true)`);
      await app.send("Input.insertText", { text: (await value(app)) ? " /mod" : "/mod" });
      await app.until(`${listOpen} && (${names}).length > 0`, 10_000).catch(say(app, `${M}.value`));
      await key(app, "Enter");
      await app.until(`!!document.querySelector('.u-mp[data-open], .pkp.plp[data-open]')`, 5_000).catch(() => {});
    };
    const project = app.world.projects[0];
    const HOME = ["Home", null, astra], WORK = ["a project", project, {}];
    // A mouse first: a Chrome that had touch loses the mouse its launch flags gave it.
    for (const touch of [false, true]) {
      for (const [name, at, as] of [HOME, WORK]) {
        step(`${touch ? "a finger" : "a mouse"}: ${name}`);
        const sizes = touch ? [[615, 1000], ...(at ? [[664, 1000]] : []), [320, 844]] : [[620, 900], ...(at ? [[664, 900]] : [])];
        await size(touch, touch ? 834 : 1440, touch ? 1194 : 900);
        const id = await begin(`${name}, ${touch ? "a finger" : "a mouse"}`, at, as);
        const running = (state) => app.run(`__keep(${J(id)}, ${J({ state })})`);
        for (const [width, height] of sizes) {
          const phone = width < 600, where = (state) => `${width} ${touch ? "touch" : "mouse"}, ${name}, ${state}`;
          await size(touch, width, height);
          await words(app, "");
          await slash();
          await look(where("nothing else typed"), phone ? "sheet" : "chip");
          await shut(where("nothing else typed"), "");
          await words(app, WORDS);
          await app.until(`(${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
          await slash();
          await look(where("words"), phone ? "sheet" : "composer");
          await shut(where("words"), WORDS);
          // Opened from its chip while nothing ran: the chip steps out under it as a turn starts.
          await running("asleep");
          await app.until(`(${ends}).join() === 'Send'`, 5_000).catch(say(app, ends));
          await unmoved(app, ACTS);
          await (touch ? tap : click)(app, `.cmp .comp-r > ${at ? ".u-mp-place" : ".u-mp-chip"}`);
          await look(where("words, opened with nothing running"), phone ? "sheet" : "chip");
          await running("running");
          await app.until(`(${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
          await look(where("words, already open as the turn starts"), phone ? "sheet" : "composer");
          const stood = await app.run(PICKER);
          await running("asleep");
          await app.until(`(${ends}).join() === 'Send'`, 5_000).catch(say(app, ends));
          const now = await unmoved(app, PICKER);
          if (!now || now.l !== stood?.l || now.b !== stood?.b) wrong.push(`${where("words, the turn over")}: it moved from ${J(stood)} to ${J(now)}`);
          await running("running");
          // A mouse's keys go back to the words, never to the microphone; a finger's keyboard stays down.
          await shut(where("words, already open as the turn starts"), WORDS, touch ? `${FORM}.contains(document.activeElement) && document.activeElement !== ${M}` : undefined);
          // The chips are back where they fit, though their row was there all along.
          await words(app, "");
          await app.until(`(${ends}).join() === 'Stop'`, 5_000).catch(say(app, ends));
          const back = await unmoved(app, ACTS);
          await size(touch, width + 100, height);
          await unmoved(app, ACTS);
          await size(touch, width, height);
          const fresh = await unmoved(app, ACTS);
          if (J(back) !== J(fresh)) wrong.push(`${where("words cleared")}: ${J(back)}, not ${J(fresh)}`);
        }
        await app.run(`__pill.drafts.ref(${J(id)}, ${J({ kind: "thread", id: app.world.threads[0], title: "Supplier quotes" })}).then(() => true)`);
        await app.until(`${FORM}.classList.contains('comp-has') && (${ends}).join() === 'Stop,Queue,Steer'`, 5_000).catch(say(app, ends));
        for (const [width, height] of sizes) {
          const where = `${width} ${touch ? "touch" : "mouse"}, ${name}, a reference`;
          await size(touch, width, height);
          await slash();
          await look(where, width < 600 ? "sheet" : "composer");
          await shut(where, "");
        }
      }
    }
    // Five looks at each size: one with nothing else typed, three with words, one with a reference.
    assert.equal(read, 5 * (1 + 2 + 2 + 3), "every size and state read");
    assert.equal(wrong.length, 0, `${wrong.length} wrong:\n${wrong.join("\n")}`);
  } finally {
    await app.close();
  }
});

/** Where it runs, as it is open: its list, the place chosen in it, and what of them is in sight, clear of the band its top fades in; `gutter`, the room past that place's end for the scrollbar. `foot` tells a phone's sheet still rising from one at rest. */
const PLACES = `(() => {
  const p = document.querySelector('.pkp.plp[data-open]');
  if (!p) return null;
  const list = p.querySelector('.pkl'), on = list.querySelector('[role=option][aria-selected=true]'), head = p.querySelector('.pkh');
  const box = (e) => e.getBoundingClientRect(), n = (x) => Math.round(x * 10) / 10, whole = (e, by) => box(e).top >= box(by).top - 0.5 && box(e).bottom <= box(by).bottom + 0.5;
  const rows = [...list.querySelectorAll('[role=option]')];
  return {
    chosen: on?.textContent ?? null, seen: !!on && whole(on, list) && box(on).top >= box(list).top + parseFloat(getComputedStyle(list).paddingTop) - 0.5, gutter: on && n(box(list).right - box(on).right), head: whole(head, p), long: list.scrollHeight > list.clientHeight + 1, at: list.scrollTop, panel: p.scrollTop, page: document.scrollingElement.scrollTop,
    rows: rows.length, least: n(Math.min(...rows.map((r) => box(r).height))), round: rows.every((r) => parseFloat(getComputedStyle(r).borderRadius) >= 12), inside: box(p).top >= 0 && box(p).bottom <= innerHeight + 0.5, foot: n(box(p).bottom),
    spilt: rows.filter((r) => [...r.querySelectorAll('.pkn,.pka')].some((c) => !whole(c, r))).map((r) => r.textContent),
  };
})()`;

test("the pickers over a composer: Where it runs opens on the place chosen, its rows a finger's; each is held to its pane as that narrows, stays as its chip comes back, and goes with its row or the address", { timeout: 600_000 }, async (t) => {
  const app = await appOn("none,composer_superpowers,composer_ux_v2", { signal: t.signal });
  let chain = null;
  try {
    await app.until(offered, 30_000);
    chain = addChain(app.hub);
    await holdThreads(app);
    const project = app.world.projects[0], studio = `node:${rows(app.hub, "node").find((n) => n.name === "Studio server").id}`;
    const astra = { model: "GPT 6.3 Astra", effort: "high", harness: "codex" };
    const WORDS = "Leave out the excess, I know it already", DRAFT = Array.from({ length: 16 }, (_, i) => `line ${i} of a long draft`).join("\n");
    const OPEN = `document.querySelector('.u-mp[data-open], .pkp.plp[data-open]')`;
    const begin = async (title, project, as) => {
      const id = made(app, "thread.create", { title, project, harness: "claude-code" });
      made(app, "thread.set_target", { thread: id, target: studio });
      await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id } })}), true)`);
      await app.until(`location.hash.includes(${J(id)}) && !!document.querySelector('.th:not(.fresh,.home-th) > .cmp #msg')`, 20_000);
      made(app, "thread.send", { thread: id, text: "show me live work" });
      // Held only once the hub has said what the turn takes: until then the head of the queue may be the turn's, and is drawn as sent, never on the strip.
      await app.until(`(${ends}).includes('Stop') && (({ state, turn_unsaid } = {}) => state === 'running' && !turn_unsaid)(__pill.the().row('thread', ${J(id)}) ?? {})`, 40_000).catch(say(app, ends));
      await app.run(`(__keep(${J(id)}, ${J({ ...as, state: "running", queued: [] })}), __still(${J(id)}))`);
      return id;
    };
    const size = async (touch, width, height) => {
      if (touch) return finger(app, width, height);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.until(`innerWidth === ${width}`, 10_000);
    };
    /** `/model`, with `text` in the composer: opens what the composer offers, and gives it once it stands still. */
    const slash = async (text, seen = PICKER) => {
      await words(app, text);
      await app.until(`(${ends}).join() === ${J(text ? "Stop,Queue,Steer" : "Stop")}`, 5_000).catch(say(app, ends));
      await app.run(`(${M}.focus(), getSelection().selectAllChildren(${M}), getSelection().collapseToEnd(), true)`);
      await app.send("Input.insertText", { text: text ? " /mod" : "/mod" });
      await app.until(`${listOpen} && (${names}).length > 0`, 10_000).catch(say(app, `${M}.value`));
      await key(app, "Enter");
      await app.until(`!!${OPEN}`, 5_000).catch(say(app, `document.activeElement?.outerHTML.slice(0, 200)`));
      return unmoved(app, seen);
    };
    const shut = async () => {
      await key(app, "Escape");
      await app.until(`!document.querySelector('.u-mp, .pkp.plp') && !${FORM}.closest('[inert]')`, 5_000).catch(say(app, PICKER));
    };
    const gone = (why) => app.until(`!${OPEN}`, 3_000).catch(async () => assert.fail(`still open ${why}: ${J(await app.run(PICKER))}`));

    const last = { target: studio }, among = { target: `sandbox:${chain.ids["boat.dev"]}` };
    const long = (m, where, place = "Studio server") => {
      assert.ok(m?.long, `${where}: the list has more than it has room for: ${J(m)}`);
      assert.ok(m.chosen === place && m.seen && m.at > 0, `${where}: scrolled to the place chosen: ${J(m)}`);
      assert.ok(m.gutter >= 8, `${where}: the scrollbar beside the place chosen, not over it: ${J(m)}`);
      assert.deepEqual(m.spilt, [], `${where}: each row as high as its words: ${J(m)}`);
      assert.deepEqual([m.head, m.panel, m.page, m.inside, m.round], [true, 0, 0, true, true], `${where}: only its list has scrolled: ${J(m)}`);
    };
    step("a mouse, a narrow and low window, a long draft: on the place chosen, its rows as low as ever");
    await size(false, 1440, 900);
    const work = await begin("Many places, a mouse", project, last);
    await size(false, 620, 560);
    let m = await slash(DRAFT, PLACES);
    long(m, "620 mouse");
    assert.equal(m.least, 32, J(m));
    await shut();
    await app.run(`__keep(${J(work)}, ${J(among)})`);
    long(await slash(DRAFT, PLACES), "620 mouse, a place among the others", "boat.dev");
    await shut();
    await app.run(`__keep(${J(work)}, ${J(last)})`);

    /** The last queued message sent with a picker open on its strip: the picker comes down onto the composer, and is as wide as that is from then on. */
    const drained = async (at, id, gap, from) => {
      await size(false, from, 900);
      const strip = `!!${FORM}.parentElement.querySelector(':scope > .qs')?.getClientRects().length`;
      await app.run(`__keep(${J(id)}, ${J({ queued: [{ id: "qm_strip", text: "Then check the delivery dates", by: { kind: "member", member: rows(app.hub, "member")[0].id }, at: Date.now() }] })})`);
      await app.until(strip, 5_000).catch(say(app, `[(({ queued, turn_message, turn_unsaid }) => ({ queued, turn_message, turn_unsaid }))(__pill.the().row('thread', ${J(id)})), ${FORM}.parentElement.innerHTML.slice(0, 300)]`));
      const on = await slash(WORDS), form = `(({ left, right, top }) => ({ l: Math.round(left), r: Math.round(right), t: Math.round(top) }))(${FORM}.getBoundingClientRect())`;
      assert.ok(on.chip === null && on.shape.t < (await app.run(form)).t, `${at}: its chip stepped out, on the strip: ${J(on)}`);
      assert.equal(on.shape.t - on.b, gap, `${at}: over the strip: ${J(on)}`);
      await app.run(`__keep(${J(id)}, { queued: [] })`);
      await app.until(`!(${strip})`, 5_000);
      const down = await unmoved(app, PICKER), f = await app.run(form);
      assert.ok(down && down.focus, `${at}: open still, with the focus: ${J(down)}`);
      assert.deepEqual([f.t - down.b, down.l], [gap, f.l], `${at}: come down onto the composer: ${J(down)}, ${J(f)}`);
      await size(false, 620, 900);
      const less = await unmoved(app, PICKER), n = await app.run(form);
      assert.ok(n.r - n.l < f.r - f.l && less && less.l === n.l && less.r <= n.r, `${at}: held to the composer as that narrows: ${J(f)} to ${J(n)}, ${J(less)}`);
      assert.equal(await app.run(`parseFloat(${OPEN}.style.maxWidth)`), await app.run(`${FORM}.offsetWidth`), `${at}: its width is the composer's to say`);
      await shut();
    };
    let home = null;
    step("the turn over with it open over the composer: it stays where it stands; what is queued sent: it comes down onto the composer");
    for (const [at, text] of [["a project", WORDS], ["Home", WORDS]]) {
      const id = at === "Home" ? await (async () => { await size(false, 1440, 900); return begin("Home, a mouse", null, astra); })() : work;
      await size(false, 620, 900);
      const stood = await slash(text);
      assert.equal(stood.chip, null, `${at}: its chip has stepped out: ${J(stood)}`);
      await app.run(`__keep(${J(id)}, { state: "asleep" })`);
      await app.until(`(${ends}).join() === 'Send'`, 5_000).catch(say(app, ends));
      const now = await unmoved(app, PICKER);
      if (at === "Home") home = id;
      assert.ok(now?.chip, `${at}: its chip is back: ${J(now)}`);
      assert.deepEqual([now.l, now.r, now.b], [stood.l, stood.r, stood.b], `${at}: ${J(stood)} to ${J(now)}`);
      await shut();
      await app.run(`__keep(${J(id)}, { state: "running" })`);
      await drained(at, id, ...(at === "Home" ? [4, 632] : [8, 664]));
    }

    /** The window narrowed and widened under a picker over the composer: never wider than the composer is by then. */
    const narrowed = async (what, from) => {
      await size(false, from, 900);
      const wide = await slash(WORDS);
      assert.deepEqual([wide.what, wide.chip, wide.l, wide.r], [what, null, wide.shape.l, wide.shape.r], `as wide as the composer: ${J(wide)}`);
      await size(false, 620, 900);
      const less = await unmoved(app, PICKER);
      assert.ok(less && less.shape.r - less.shape.l < wide.shape.r - wide.shape.l, `the composer is narrower: ${J(less)}`);
      assert.deepEqual([less.l, less.r], [less.shape.l, less.shape.r], `and so is the picker: ${J(less)}`);
      await size(false, from, 900);
      const again = await unmoved(app, PICKER);
      assert.deepEqual([again?.l, again?.r], [wide.l, wide.r], J(again));
    };
    step("the window narrowed and widened under the model picker: never wider than the composer it stands on");
    await narrowed("model", 632);

    step("its row put away under it, as dictation does: closed, on the composer or on its chip, and not back with the row");
    const inWords = `document.activeElement === ${M}`;
    const hide = (on) => app.run(`(${FORM}.querySelector('.comp-r').style.display = ${J(on ? "none" : "")}, true)`);
    const putAway = async (why) => {
      await hide(true);
      await gone(why);
      await hide(false);
      await sleep(400);
      assert.equal(await app.run(`!!${OPEN}`), false, `${why}: back with its row`);
    };
    await putAway("the model picker over the composer");

    step("a dictation takes the row from under what /model opened: closed, the focus the recording's, not the words'");
    await slash(WORDS);
    await app.run(`__pill.dictation.stage("recording")`);
    await app.until(`!!${FORM}.querySelector('.comp-bar > .vcb')`, 5_000);
    await gone("under a recording");
    await sleep(400);
    assert.deepEqual(await app.run(`[${inWords}, !!document.activeElement?.closest('.vcb')]`), [false, true], await app.run("document.activeElement?.outerHTML.slice(0, 200)"));
    await app.run(`__pill.dictation.stage(null)`);
    await app.until(`!${FORM}.querySelector('.comp-bar > .vcb') && ${FORM}.querySelector('.comp-r').getClientRects().length > 0`, 5_000);
    assert.equal(await app.run(`!!${OPEN}`), false, "and not back with the row");
    await words(app, "");
    await size(false, 1440, 900);
    await unmoved(app, ACTS);
    for (const chip of [".u-mp-chip", ".u-mp-place"]) {
      await click(app, `.cmp .comp-r > ${chip}`);
      await app.until(`!!${OPEN}`, 5_000);
      await unmoved(app, PICKER);
      await putAway(`on its chip, ${chip}`);
      // Its row away, there is nothing for it to move onto: it never stood on the composer, so the words are given nothing.
      assert.equal(await app.run(inWords), false, `on its chip, ${chip}: the words took the focus`);
    }
    await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id: work } })}), true)`);
    await app.until(`location.hash.includes(${J(work)}) && !!document.querySelector('.cmp .comp-r > .u-mp-place')`, 20_000);
    await narrowed("place", 664);
    await putAway("Where it runs over the composer");

    /** Goes to the thread's Lineage and back, with Where it runs open: on another address, and on the same thread's own again. */
    const lineage = async (id, on, of = project) => {
      await app.run(`(__pill.go(${J({ project: of, screen: { kind: "thread", id, ...(on ? { lineage: true } : {}) } })}), true)`);
      await app.until(`location.hash.includes('lineage') === ${on}`, 10_000);
    };
    const kinds = [["the list", last, ".u-mp-place:not(.pkc-lock)"], ["the locked place's note", { target: studio.replace("node:", "vm:") }, ".pkc-lock"]];
    step("the address changed on a desktop, the composer in sight throughout: the list and the locked place's note each closed");
    await size(false, 1440, 900);
    await words(app, "");
    const stayed = [];
    for (const [what, as, chip] of kinds) {
      await app.run(`__keep(${J(work)}, ${J(as)})`);
      await app.until(`!!document.querySelector(${J(`.cmp .comp-r > ${chip}`)})?.getClientRects().length`, 10_000).catch(say(app, ACTS));
      await unmoved(app, ACTS);
      await click(app, `.cmp .comp-r > ${chip}`);
      await app.until(`!!${OPEN} && ${OPEN}.matches('.pkp-lock') === ${chip === ".pkc-lock"}`, 5_000).catch(say(app, PICKER));
      await unmoved(app, PICKER);
      await lineage(work, true);
      await sleep(1000);
      assert.ok(await app.run(`document.querySelector(${J(`.cmp .comp-r > ${chip}`)}).getClientRects().length > 0`), `${what}: its chip is in sight still, so only the address closes it`);
      if (await app.run(`!!${OPEN}`)) stayed.push(what), await shut();
      await lineage(work, false);
      await sleep(400);
      assert.equal(await app.run(`!!${OPEN}`), false, `${what}: back with the address`);
    }
    assert.deepEqual(stayed, [], "still open on another address");
    await app.run(`__keep(${J(work)}, ${J(last)})`);

    step("the address changed under what /model opened, the composer in sight, a keyboard at hand: closed, and the words keep the focus they had");
    for (const [what, id, of] of [["the model picker", home, null], ["the list", work, project]]) {
      await lineage(id, false, of);
      await app.until(`location.hash.includes(${J(id)}) && !!${M}`, 10_000);
      await slash("");
      await lineage(id, true, of);
      await gone(`${what}, on another address`);
      await sleep(400);
      assert.deepEqual(await app.run(`[${M}.getClientRects().length > 0, ${inWords}]`), [true, true], `${what}: the words lost the focus to ${await app.run("document.activeElement?.outerHTML.slice(0, 120)")}`);
      await lineage(id, false, of);
    }

    step("a finger, a tablet's narrow window and a phone: on the place chosen, each row 44 at least");
    await size(true, 834, 1194);
    const touchedHome = await begin("Home, a finger", null, astra);
    const touched = await begin("Many places, a finger", project, last);
    for (const [width, height, text] of [[615, 700, DRAFT], [390, 560, WORDS]]) {
      await size(true, width, height);
      m = await slash(text, PLACES);
      long(m, `${width} touch`);
      assert.ok(m.least >= 44, `${width}: a finger's rows: ${J(m)}`);
      if (width === 615) {
        // Once a person has scrolled it, it is theirs.
        await app.run(`(() => { const l = document.querySelector('.pkp.plp .pkl'); l.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); l.scrollTop = 0; return true; })()`);
        await size(true, width, height - 24);
        assert.equal((await unmoved(app, PLACES)).at, 0, "left where they put it");
      }
      if (width !== 390) await shut();
    }

    step("the address changed under a phone's sheet whose chip has stepped out: closed, on the same thread's own screen too");
    await lineage(touched, true);
    await gone("on another screen of the thread");
    await lineage(touched, false);
    await app.until(`!!${M}`, 10_000);
    await sleep(400);
    assert.equal(await app.run(`!!${OPEN}`), false, "and not back with it");

    step("a phone: once the address has closed what /model opened, the chip's own sheet gives the focus back to its chip, never to the words, which would bring the keyboard up");
    await size(true, 390, 844);
    /** The turn over, its chip is back beside the words, which have not the focus; its own sheet, opened and shut, gives the focus back to it. */
    const toChip = async (what, id, chip) => {
      const at = `.cmp .comp-r > ${chip}`;
      await app.run(`__keep(${J(id)}, { state: "asleep" })`);
      await app.until(`!!document.querySelector(${J(at)})?.getClientRects().length`, 10_000).catch(say(app, ACTS));
      await unmoved(app, ACTS);
      assert.equal(await app.run(inWords), false, `${what}: the words took the focus`);
      await tap(app, at);
      await app.until(`!!${OPEN}`, 5_000).catch(say(app, ACTS));
      await unmoved(app, PICKER);
      await shut();
      await sleep(400);
      const focus = await app.run(`(() => { const e = document.activeElement; return { words: e === ${M}, chip: e === document.querySelector(${J(at)}), is: e?.className ?? null }; })()`);
      assert.deepEqual([focus.words, focus.chip], [false, true], `${what}: ${J(focus)}`);
    };
    for (const [what, as, chip, id, of] of [...kinds.map((k) => [...k, touched, project]), ["the model picker", astra, ".u-mp-chip", touchedHome, null]]) {
      await lineage(id, false, of);
      await app.until(`location.hash.includes(${J(id)}) && !!${M}`, 10_000);
      await app.run(`__keep(${J(id)}, ${J({ ...as, state: "running" })})`);
      await slash(WORDS);
      await lineage(id, true, of);
      await gone(`${what}, on another address`);
      await lineage(id, false, of);
      await toChip(what, id, chip);
    }

    step("a phone: the place locked, or free again, under what /model opened: closed, the words not given the focus, and the next close the chip's own");
    await lineage(touched, false);
    await app.until(`location.hash.includes(${J(touched)}) && !!${M}`, 10_000);
    for (const [[what, as], [, then, chip]] of [[kinds[0], kinds[1]], [kinds[1], kinds[0]]]) {
      await app.run(`__keep(${J(touched)}, ${J({ ...as, state: "running" })})`);
      await slash(WORDS);
      assert.equal(await app.run(`${OPEN}.matches('.pkp-lock')`), as === kinds[1][1], `${what} is what opened`);
      await app.run(`__keep(${J(touched)}, ${J(then)})`);
      await gone(`${what}, its chip gone`);
      await sleep(400);
      assert.equal(await app.run(`!!${OPEN}`), false, `${what}: nothing opened in its place`);
      await toChip(`${what}, its chip gone`, touched, chip);
    }

    step("a phone: a task's holders, more than there is room for, which share these lists' rules: scrolled to the one chosen, out to the popover's own edges");
    const LONG_ROLE = "Release changelog and upgrade notes writer";
    const scope = { kind: "project", project }, held = ["Researcher", "Copy editor", "Data analyst", "Bookkeeper", "Translator", "Release manager", "Support", "Archivist", LONG_ROLE].map((name, i) => made(app, "role.create", { scope, name, harness: i % 2 ? "codex" : "claude-code" }));
    const task = rows(app.hub, "item").find((i) => i.title === "Restart the dashboard proxy on dev"), outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1");
    made(app, "item.hold", { item: task.id, holder: { kind: "agent", role: held[6] }, auto_dispatch: false });
    await app.run(`(__pill.go(${J({ project, screen: { kind: "outcome", id: outcome.id, item: task.id } })}), true)`);
    await app.until(`document.querySelector('.itm .chip')?.textContent.includes('Support')`, 20_000).catch(say(app, `document.querySelector('.itm')?.textContent`));
    const holdersOpen = async () => {
      await app.run(`(document.querySelector('.itm .chip').click(), true)`);
      await app.until(`[...document.querySelectorAll('.hdp[data-open] [role=option]')].some((r) => r.textContent.includes('Archivist'))`, 10_000);
    };
    const holdersShut = async () => {
      await key(app, "Escape");
      await app.until(`!document.querySelector('.hdp')`, 5_000);
    };
    /** The task on a screen of this size, its chip saying `held`: a phone's and a wider one's are two panels, so what was open on the one is gone on the other. */
    const taskAt = async (width, height, held) => {
      await size(true, width, height);
      await app.until(`!!document.querySelector('.app.phn') === ${width <= 600} && !!document.querySelector('.itm .chip')?.textContent.includes(${J(held)})`, 10_000).catch(say(app, `document.querySelector('.itm')?.textContent`));
    };
    await holdersOpen();
    const holders = await unmoved(app, `(() => {
      const p = document.querySelector('.hdp[data-open]'), list = p.querySelector('.pkl'), on = list.querySelector('[role=option][aria-selected=true]'), c = getComputedStyle(list);
      const n = (x) => Math.round(x * 10) / 10, [P, L, R] = [p, list, on].map((e) => e?.getBoundingClientRect());
      return { chosen: on?.querySelector('.pkn').textContent.trim(), long: list.scrollHeight > list.clientHeight + 1, at: list.scrollTop, panel: p.scrollTop, top: n(L.top - P.top), right: n(P.right - L.right), gutter: R && n(L.right - R.right), seen: !!R && R.top >= L.top - 0.5 && R.bottom <= L.bottom + 0.5, fades: (c.maskImage || c.webkitMaskImage) !== 'none' };
    })()`);
    assert.ok(holders.long && holders.at > 0 && holders.panel === 0 && holders.chosen === "Support" && holders.seen, `its list scrolled to the holder chosen: ${J(holders)}`);
    assert.deepEqual([holders.top, holders.right], [0, 0], `the list's top and right edges are the popover's: ${J(holders)}`);
    assert.ok(holders.gutter >= 8 && !holders.fades, `the scrollbar clear of the rows, which fade under nothing: ${J(holders)}`);

    step("a holder of a long name: it wraps between its words where it has no room, and every harness keeps its own whole, on one line and one edge");
    await holdersShut();
    for (const [width, height, wraps] of [[390, 844, true], [320, 700, true], [834, 1194, false]]) {
      await taskAt(width, height, "Support");
      await holdersOpen();
      const m = await unmoved(app, `(() => {
        const p = document.querySelector('.hdp[data-open]'), list = p.querySelector('.pkl'), L = list.getBoundingClientRect();
        /** How many lines each of its words is on. */
        const words = (e) => {
          const all = [];
          for (const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); walk.nextNode(); )
            for (const w of walk.currentNode.data.matchAll(/\\S+/g)) {
              const r = document.createRange();
              r.setStart(walk.currentNode, w.index), r.setEnd(walk.currentNode, w.index + w[0].length);
              const rects = [...r.getClientRects()];
              all.push({ w: w[0], lines: new Set(rects.map((b) => Math.round(b.top))).size, t: Math.round(rects[0].top), l: Math.round(rects[0].left), r: Math.max(...rects.map((b) => b.right)) });
            }
          return all;
        };
        const rows = [...list.querySelectorAll('[role=option]')].map((o) => ({ o: o.getBoundingClientRect(), n: words(o.querySelector('.pkn')), a: o.querySelector('.pka') && words(o.querySelector('.pka')) }));
        const long = rows.find((r) => r.n.map((w) => w.w).join(' ') === ${J(LONG_ROLE)});
        const roles = rows.filter((r) => r.a), lines = (ws) => new Set(ws.map((w) => w.t)).size;
        return {
          long: long && { lines: lines(long.n), under: new Set(long.n.filter((w, i, all) => !i || w.t !== all[i - 1].t).map((w) => w.l)).size === 1, h: long.o.height },
          broken: rows.flatMap((r) => [...r.n, ...(r.a ?? [])]).filter((w) => w.lines !== 1).map((w) => w.w), wrapped: roles.filter((r) => lines(r.a) !== 1).length,
          edges: new Set(roles.map((r) => r.a[0].l)).size, over: rows.filter((r) => r.a && Math.max(...r.n.map((w) => w.r)) > r.a[0].l).length, past: rows.flatMap((r) => [...r.n, ...(r.a ?? [])]).filter((w) => w.r > L.right - 8).length,
          least: Math.min(...rows.map((r) => r.o.height)), sideways: list.scrollWidth - list.clientWidth, roles: roles.length,
        };
      })()`);
      assert.ok(m.long && m.roles > held.length - 1, `${width}: listed: ${J(m)}`);
      assert.deepEqual([m.broken, m.wrapped, m.edges, m.over, m.past, m.sideways], [[], 0, 1, 0, 0, 0], `${width}: each word whole: ${J(m)}`);
      assert.equal(m.long.lines > 1, wraps, `${width}: ${J(m)}`);
      assert.ok(m.long.under && m.long.h >= m.long.lines * 20 && m.least >= 44, `${width}: its lines under each other, in its row: ${J(m)}`);
      await holdersShut();
    }

    step("held by the role of the long name: its chip keeps the name inside its pill, cut short before the chevron only where it has no room, and then the pill ends where the row's rule does");
    /**
     * The task's chip as painted: its border is clear, so its pill ends before its box does. `own`: as wide as its words
     * ask, by its box with no cap. `sideways`: what round it could be scrolled sideways, the page with it.
     */
    const CHIP = `(() => {
      const chip = document.querySelector('.itm .chip'), [name, ic] = [chip.querySelector('.hdn'), chip.lastElementChild], [C, N, I, R] = [chip, name, ic, chip.closest('.tkfd')].map((e) => e.getBoundingClientRect());
      const n = (x) => Math.round(x * 100) / 100, pill = C.right - parseFloat(getComputedStyle(chip).borderInlineEndWidth), sideways = [];
      for (let e = chip.parentElement; e; e = e.parentElement) if ((e === document.documentElement || /auto|scroll/.test(getComputedStyle(e).overflowX)) && e.scrollWidth > e.clientWidth) sideways.push([e.className || e.tagName, e.scrollWidth - e.clientWidth]);
      const seen = { pill: n(pill), rule: n(R.right), cut: name.scrollWidth > name.clientWidth, dots: getComputedStyle(name).textOverflow, clear: I.left >= N.right, inside: I.width > 0 && I.right <= pill, lines: Math.round(N.height / 20), sideways };
      const cap = chip.style.maxWidth;
      chip.style.maxWidth = 'none';
      const own = Math.abs(chip.getBoundingClientRect().width - C.width) < 0.5;
      chip.style.maxWidth = cap;
      return { ...seen, own };
    })()`;
    const chipHolds = async (what, cut) => {
      const c = await unmoved(app, CHIP);
      assert.ok(c.pill <= c.rule + 0.5 && c.clear && c.inside && c.lines === 1 && c.dots === "ellipsis", `${what}: the chip holds its name and chevron: ${J(c)}`);
      assert.deepEqual([c.cut, c.own, c.sideways], [cut, !cut, []], `${what}: ${J(c)}`);
      if (cut) assert.ok(Math.abs(c.pill - c.rule) <= 0.5, `${what}: a cut name's pill ends where the row's rule does: ${J(c)}`);
    };
    for (const [width, height] of [[390, 844], [320, 700]]) {
      await taskAt(width, height, "Support");
      await chipHolds(`${width}, a short name`, false);
    }
    made(app, "item.hold", { item: task.id, holder: { kind: "agent", role: held.at(-1) }, auto_dispatch: false });
    await app.until(`document.querySelector('.itm .chip')?.textContent.includes(${J(LONG_ROLE)})`, 10_000);
    for (const [width, height, cut] of [[390, 844, true], [320, 700, true], [834, 1194, false]]) {
      await taskAt(width, height, LONG_ROLE);
      await chipHolds(`${width}`, cut);
    }
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await size(false, 960, 900);
    await app.until(`!matchMedia('(pointer: coarse)').matches && !document.querySelector('.app.phn') && !!document.querySelector('.itm .chip')?.textContent.includes(${J(LONG_ROLE)})`, 10_000).catch(say(app, `document.querySelector('.itm')?.textContent`));
    await chipHolds("960, a mouse, the task in a narrow pane", true);
  } finally {
    chain?.done();
    await app.close();
  }
});

/**
 * An open list of names (Where it runs, a task's holders) as it is laid out: for each row its name and the word beside it,
 * how many lines each is on, whether any word of them is broken over two, and what is past the list's end, over the other or
 * outside its row's round corners.
 */
const NAMES = `(() => {
  const p = document.querySelector('.pkp.plp[data-open]');
  if (!p) return null;
  const list = p.querySelector('.pkl'), L = list.getBoundingClientRect();
  const read = (e) => {
    if (!e) return null;
    const all = [];
    for (const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); walk.nextNode(); )
      for (const w of walk.currentNode.data.matchAll(/\\S+/g)) {
        const r = document.createRange();
        r.setStart(walk.currentNode, w.index), r.setEnd(walk.currentNode, w.index + w[0].length);
        const at = [...r.getClientRects()];
        all.push({ w: w[0], on: new Set(at.map((b) => Math.round(b.top))).size, t: Math.round(at[0].top), l: Math.round(at[0].left), r: Math.max(...at.map((b) => b.right)), b: Math.max(...at.map((b) => b.bottom)) });
      }
    return { says: all.map((w) => w.w).join(' '), lines: new Set(all.map((w) => w.t)).size, broken: all.filter((w) => w.on > 1).map((w) => w.w), l: Math.min(...all.map((w) => w.l)), r: Math.max(...all.map((w) => w.r)), t: Math.min(...all.map((w) => w.t)), b: Math.max(...all.map((w) => w.b)) };
  };
  const rows = [...list.querySelectorAll('[role=option]:not(.pkfr)')].map((o) => {
    const b = o.getBoundingClientRect(), name = read(o.querySelector('.pkn')), word = read(o.querySelector('.pka')), parts = [name, word].filter(Boolean);
    // How far in the row's painted edge is, at the height of the first and the last line.
    const round = parseFloat(getComputedStyle(o).borderTopLeftRadius), c = Math.min(round, b.height / 2);
    const edge = (y) => (y >= c ? 0 : c - Math.sqrt(c * c - (c - Math.max(0, y)) ** 2));
    return { name: name.says, lines: name.lines, word: word?.says ?? null, wordLines: word?.lines ?? 0, on: o.getAttribute('aria-selected') === 'true', h: Math.round(b.height * 10) / 10, broken: parts.flatMap((x) => x.broken), over: !!word && name.r > word.l, past: parts.some((x) => x.r > L.right - 8), spilt: parts.some((x) => x.t < b.top || x.b > b.bottom), pill: round >= Math.min(24, b.height / 2), cut: parts.some((x) => Math.min(x.l - b.left, b.right - x.r) < Math.max(edge(x.t - b.top), edge(b.bottom - x.b))) };
  });
  return { rows, wrong: rows.filter((r) => r.broken.length || r.over || r.past || r.spilt || r.cut || !r.pill), least: Math.min(...rows.map((r) => r.h)), sideways: [list.scrollWidth - list.clientWidth, p.scrollWidth - p.clientWidth, document.documentElement.scrollWidth - innerWidth] };
})()`;

test("names longer than their list: a task's holder who is not in it stands first, chosen and whole; a machine's wraps beside its word, neither broken inside a word nor past the list", { timeout: 300_000 }, async (t) => {
  const app = await appOn("none,composer_superpowers,composer_ux_v2", { signal: t.signal });
  try {
    await app.until(offered, 30_000);
    const project = app.world.projects[0];
    const size = async (touch, width, height) => {
      if (touch) return finger(app, width, height);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.until(`innerWidth === ${width}`, 10_000);
    };
    const shut = async () => {
      await key(app, "Escape");
      await app.until(`!document.querySelector('.pkp.plp')`, 5_000);
    };
    // A mouse first: a Chrome that had touch loses the mouse its launch flags gave it.
    const SIZES = [[false, 1440, 900], [true, 834, 1194], [true, 390, 844], [true, 320, 700]];
    const whole = (m, where, touch) => {
      assert.ok(m, `${where}: open`);
      assert.deepEqual([m.wrong, m.sideways], [[], [0, 0, 0]], `${where}: each word whole, in its row and the list: ${J(m)}`);
      assert.ok(m.least >= (touch ? 44 : 32), `${where}: its rows' height: ${J(m)}`);
    };

    const BROKER = "The customs broker handling the March furniture shipment through Rotterdam", WATCHER = "Nightly delivery tracker that reports each container as it clears the port";
    const task = rows(app.hub, "item").find((i) => i.title === "Restart the dashboard proxy on dev"), outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1");
    const role = made(app, "role.create", { scope: { kind: "project", project }, name: "Release changelog writer", harness: "claude-code" });
    const held = () => rows(app.hub, "item").find((i) => i.id === task.id).holder;
    const open = async (says) => {
      await app.until(`!!document.querySelector('.itm .chip')?.textContent.includes(${J(says)})`, 20_000).catch(say(app, `document.querySelector('.itm')?.textContent`));
      await app.run(`(document.querySelector('.itm .chip').click(), true)`);
      await app.until(`[...document.querySelectorAll('.hdp[data-open] [role=option]')].some((r) => r.textContent.includes('Release changelog writer'))`, 10_000);
      return unmoved(app, NAMES);
    };
    const STARTS = "Workshop render machine in the back room by the north window, kept for the long overnight exports and nothing else", AWAY = "Travelling edit suite that comes along to every client visit";
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server").id;
    made(app, "node.rename", { node: studio, name: STARTS });
    made(app, "workspace.set_target", { target: `node:${studio}` });
    addOffline(app, AWAY);
    const thread = made(app, "thread.create", { title: "Where the renders run", project, harness: "claude-code" });

    for (const [touch, width, height] of SIZES) {
      await size(touch, width, height);
      await app.run(`(__pill.go(${J({ project, screen: { kind: "outcome", id: outcome.id, item: task.id } })}), true)`);
      for (const [holder, says] of [[{ kind: "outside", who: BROKER }, BROKER], [{ kind: "system", name: WATCHER }, WATCHER]]) {
        const where = `${width}, held by ${holder.kind}`;
        step(`a task's holders: ${where}`);
        made(app, "item.hold", { item: task.id, holder });
        const m = await open(says);
        whole(m, where, touch);
        assert.deepEqual([m.rows[0].name, m.rows.map((r) => r.on).indexOf(true), m.rows.filter((r) => r.on).length], [says, 0, 1], `${where}: first, and the one chosen: ${J(m)}`);
        assert.equal(await app.run(`document.querySelectorAll('.hdp [title], .itm .chip[title]').length`), 0, `${where}: said by its row, never by a tooltip`);
        // Its own row picked: it is the holder already, so nothing is asked for, and the list stays, as on any row chosen.
        const before = held();
        await app.run(`(document.querySelector('.hdp[data-open] [role=option]').click(), true)`);
        await sleep(300);
        assert.deepEqual(held(), before, `${where}: still held by it`);
        await shut();
        if (width === 1440) {
          // Its groups are folded when the list was drawn before the task came to wait on this holder: opened, as by a press.
          const HELD = `[...document.querySelectorAll('.s10e .ar.ot > .l2 > .ho')].find((e) => e.textContent === ${J(says)})`;
          await app.until(`(() => { for (const id of ['og-waiting-b', 'ow-outside-b']) document.querySelector('#' + id + '[aria-expanded=false]')?.click(); return !!${HELD}; })()`, 10_000).catch(say(app, `[document.querySelector('.s10e')?.textContent, [...document.querySelectorAll('.s10e [aria-expanded]')].map((e) => [e.id, e.ariaExpanded])]`));
          const line = await app.run(`(() => { const e = ${HELD}; return { cut: e.scrollWidth > e.clientWidth, as: [getComputedStyle(e).display, getComputedStyle(e).textOverflow], past: e.getBoundingClientRect().right > e.parentElement.getBoundingClientRect().right + 0.5 }; })()`);
          assert.deepEqual(line, { cut: true, as: ["block", "ellipsis"], past: false }, `${where}: its line in the outcome's list ends in an ellipsis`);
        }
      }

      const where = `${width}, where it runs`;
      step(where);
      await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id: thread } })}), true)`);
      await app.until(`location.hash.includes(${J(thread)}) && !!document.querySelector('.th:not(.fresh,.home-th) > .cmp #msg')`, 20_000);
      // A phone's composer rests as one line, its chips drawn once it is written in.
      if (width < 600) await app.run(`(${M}.focus(), true)`);
      await app.until(`!!document.querySelector('.cmp .comp-r > .u-mp-place')?.getClientRects().length`, 10_000);
      await app.run(`(document.querySelector('.cmp .comp-r > .u-mp-place').click(), true)`);
      await app.until(`!!(${NAMES})?.rows.some((r) => r.name === ${J(AWAY)} && r.word === 'Unavailable')`, 15_000).catch(say(app, NAMES));
      const m = await unmoved(app, NAMES), first = m.rows[0], off = m.rows.find((r) => r.name === AWAY && r.word);
      whole(m, where, touch);
      assert.deepEqual([first.name, first.word, off.word], [STARTS, "Where new runs start", "Unavailable"], `${where}: ${J(m)}`);
      assert.ok(first.wordLines <= 2 && off.wordLines === 1 && first.lines > 1, `${where}: the word keeps room for two of its own to a line: ${J(m)}`);
      await shut();
    }

    step("given to a role: the row that was the holder's alone goes");
    await app.run(`(__pill.go(${J({ project, screen: { kind: "outcome", id: outcome.id, item: task.id } })}), true)`);
    await open(WATCHER);
    await app.run(`([...document.querySelectorAll('.hdp[data-open] [role=option]')].find((r) => r.textContent.includes('Release changelog writer')).click(), true)`);
    await hubSays("held by the role", () => held().role === role);
    const given = await open("Release changelog writer");
    assert.ok(!given.rows.some((r) => r.name === WATCHER) && given.rows.find((r) => r.on)?.name === "Release changelog writer", J(given));
    await shut();
  } finally {
    await app.close();
  }
});

test("a picker the composer opened, closed: the words have the focus again, but not from another field gone to, nor a phone's as the address changes; a finger's within its press", { timeout: 300_000 }, async (t) => {
  const app = await appOn("none,composer_superpowers,composer_ux_v2", { signal: t.signal });
  try {
    await app.until(offered, 30_000);
    await holdThreads(app);
    const project = app.world.projects[0], studio = `node:${rows(app.hub, "node").find((n) => n.name === "Studio server").id}`;
    const astra = { model: "GPT 6.3 Astra", effort: "high", harness: "codex", state: "asleep" }, WORDS = "Leave out the excess, I know it already";
    const OPEN = `document.querySelector('.u-mp[data-open], .pkp.plp[data-open]')`, inWords = `document.activeElement === ${M}`, has = "document.activeElement?.outerHTML.slice(0, 160)";
    const thread = (title, of) => {
      const id = made(app, "thread.create", { title, project: of, harness: "claude-code" });
      made(app, "thread.set_target", { thread: id, target: studio });
      return id;
    };
    const HOME = ["the model picker", thread("Home's own", null), null, astra], WORK = ["Where it runs", thread("A project's own", project), project, { state: "asleep" }];
    const show = async (id, of, as) => {
      await app.run(`(__pill.go(${J({ project: of, screen: { kind: "thread", id } })}), true)`);
      await app.until(`location.hash.includes(${J(id)}) && !location.hash.includes('lineage') && !!document.querySelector('.th:not(.fresh,.home-th) > .cmp #msg') && !!__pill.the().row('thread', ${J(id)})`, 20_000);
      await app.run(`__keep(${J(id)}, ${J(as)})`);
      await sleep(600);
    };
    const elsewhere = async (id, of, what) => {
      await app.run(`(__pill.go(${J({ project: of, screen: { kind: "thread", id, lineage: true } })}), true)`);
      await gone(`${what}, on another address`);
      await sleep(400);
    };
    const gone = (why) => app.until(`!${OPEN}`, 3_000).catch(async () => assert.fail(`still open ${why}: ${J(await app.run(PICKER))}`));
    const opened = (what) => app.until(`!!${OPEN}`, 5_000).then(() => unmoved(app, PICKER)).catch(async () => assert.fail(`${what} did not open, the focus on ${await app.run(has)}`));
    const slash = async (what) => {
      await words(app, "");
      await app.run(`(${M}.focus(), true)`);
      await app.send("Input.insertText", { text: "/mod" });
      await app.until(`${listOpen} && (${names}).length > 0`, 10_000).catch(say(app, `${M}.value`));
      await key(app, "Enter");
      return opened(what);
    };
    // A thread that names no model, on a harness that runs nothing without one: sending asks for one, with the picker opened
    // from the words. Sent as Enter sends, the focus in the words, as an iPhone leaves it there under a press on Send.
    const gones = { ...astra, model: "", role: null, follows_assistant: false };
    await app.run(`(() => { const p = __pill.the(), read = p.read.bind(p); p.read = (name, ...a) => (name === 'settings.defaults' ? read(name, ...a).then((d) => ({ ...d, own_harness: false, harnesses_needing_a_model: ['codex'] })) : read(name, ...a)); return true; })()`);
    // The page asks for its defaults again once there is another model.
    made(app, "model.add", { name: "One more model", names: { harnesses: [{ harness: "codex", name: "one-more-model" }] } });
    await sleep(1_000);
    const send = async (what) => {
      await words(app, WORDS);
      await app.run(`(${M}.focus(), document.querySelector('.cmp > form.comp').requestSubmit(), true)`);
      return opened(what);
    };
    /** Another field of the page's, clear of the composer and what opens over it. */
    const field = () => app.run(`(() => { document.querySelector('#elsewhere')?.remove(); const f = document.createElement('input'); f.id = 'elsewhere'; f.style.cssText = 'position:fixed;top:4px;right:4px;width:120px;height:44px;z-index:99999'; document.body.append(f); return true; })()`);
    const pressed = async (what, press) => {
      await field();
      await press(app, "#elsewhere");
      await gone(`${what}, another field pressed`);
      await sleep(400);
      assert.equal(await app.run("document.activeElement?.id"), "elsewhere", `${what}: the field pressed lost the focus to ${await app.run(has)}`);
      await app.run(`(document.querySelector('#elsewhere').remove(), true)`);
    };

    step("a mouse and a keyboard: another field pressed keeps the focus; the address changed, the words keep theirs");
    for (const [what, id, of, as] of [HOME, WORK]) {
      await show(id, of, as);
      await slash(what);
      await pressed(what, click);
      await slash(what);
      await key(app, "Escape");
      await gone(`${what}, Escape`);
      await app.until(inWords, 3_000).catch(say(app, has));
    }
    // In a thread of its own: its lineage stays open for the visit, and on a tablet would lie over the composer.
    const apart = thread("Home's other", null);
    await show(apart, null, gones);
    await send("the model picker, asked for by a send");
    await elsewhere(apart, null, "asked for by a send");
    assert.ok(await app.run(inWords), `asked for by a send: the words lost the focus to ${await app.run(has)}`);

    step("a tablet's finger: another field tapped keeps the focus");
    await finger(app, 834, 1194);
    for (const [what, id, of, as] of [HOME, WORK]) {
      await show(id, of, as);
      await slash(what);
      await pressed(`${what}, a finger`, tap);
    }

    step("a phone: closed by a press, the words have the focus within that press, the one time it brings an iPhone's keyboard up");
    await finger(app, 390, 844);
    await app.run(`(() => {
      const raf = window.requestAnimationFrame.bind(window);
      let press = false, frame = false;
      window.requestAnimationFrame = (f) => raf((at) => { frame = true; try { f(at); } finally { frame = false; } });
      window.addEventListener('click', () => { press = true; setTimeout(() => (press = false)); }, true);
      window.__given = [];
      document.addEventListener('focusin', (e) => { if (e.target === ${M}) window.__given.push(press && !frame ? 'press' : 'later'); }, true);
      return true;
    })()`);
    const at = async (x, y) => {
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    };
    for (const [how, close] of [["its Close", () => tap(app, ".u-mp [aria-label=Close]")], ["a press on the page over it", () => at(195, 12)]]) {
      for (const [from, as, open] of [["/model", astra, slash], ["a send", gones, send]]) {
        const what = `the model picker, opened by ${from}, closed by ${how}`;
        await show(HOME[1], null, as);
        await open(what);
        await app.run(`(window.__given = [], true)`);
        await close();
        await gone(what);
        await sleep(400);
        assert.deepEqual(await app.run(`[${inWords}, window.__given[0] ?? null]`), [true, "press"], `${what}: ${await app.run(has)}`);
      }
    }

    step("a phone: Add models pressed, which goes to Settings: the words are not given the focus on the way out");
    for (const [from, as, open] of [["/model", astra, slash], ["a send", gones, send]]) {
      const what = `the model picker, opened by ${from}, left by Add models`;
      await show(HOME[1], null, as);
      await open(what);
      await app.run(`(window.__given = [], true)`);
      await tap(app, ".u-mp-add");
      await gone(what);
      await app.until(`!location.hash.includes(${J(HOME[1])})`, 10_000).catch(say(app, "location.hash"));
      await sleep(400);
      assert.deepEqual(await app.run("window.__given"), [], `${what}: ${await app.run(has)}`);
    }

    step("a phone: asked for by a send, then the address changed: the words are not given the focus, nor the keyboard with it");
    await show(HOME[1], null, gones);
    await send("asked for by a send");
    await app.run(`(window.__given = [], true)`);
    await elsewhere(HOME[1], null, "asked for by a send, a phone");
    assert.deepEqual(await app.run(`[${inWords}, window.__given]`), [false, []], await app.run(has));
  } finally {
    await app.close();
  }
});

test("on a phone the composer stays open under the snippets and the vault's picker, though the focus is in their own field", { timeout: 120_000 }, async (t) => {
  // Both of the composer's parts at once, as a Redpill hub offers them.
  const app = await appOn("none,composer_superpowers,composer_ux_v2", { signal: t.signal });
  try {
    const project = app.world.projects[0];
    const id = await app.run(`__pill.the().send("thread.create", ${J({ project, title: "Picks from the vault", harness: "claude-code" })}).answer.then((a) => a.output.row.id)`);
    await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id } })}), true)`);
    await finger(app, 390, 844);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await app.until(`!!document.querySelector('form.comp.comp-rest:not([data-parked] *)')`, 15_000);
    await tap(app, ".cmp #msg");
    await app.until(`!document.querySelector('form.comp.comp-rest:not([data-parked] *)') && document.activeElement === ${M}`, 5_000);
    await app.send("Input.insertText", { text: "@" });
    await app.until(`${listOpen} && (${groups}).includes('Threads')`, 15_000).catch(say(app, groups));
    await key(app, "Escape");
    const rest = `!!document.querySelector('form.comp.comp-rest:not([data-parked] *)')`;
    for (const [what, slash, title, over] of [
      ["the snippets", "/snippet", "Manage snippets", ".snp-sheet"],
      ["the vault's picker", "/vault", null, ".vpk"],
    ]) {
      step(`under ${what}`);
      if (await app.run(rest)) await tap(app, ".cmp #msg");
      await app.until(`!(${rest}) && document.activeElement === ${M}`, 5_000);
      await words(app, "");
      await app.send("Input.insertText", { text: slash });
      await app.until(listOpen, 5_000).catch(say(app, `${M}.value`));
      if (title) await app.run(`([...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]')].find((o) => o.querySelector('.pkn').textContent === ${J(title)}).click(), true)`);
      else await key(app, "Enter");
      await app.until(`document.querySelector(${J(over)})?.contains(document.activeElement) && ${M}.value.trim() === ''`, 10_000).catch(say(app, `[${M}.value, document.activeElement?.outerHTML.slice(0, 200)]`));
      const open = await app.run(`${FORM}.getBoundingClientRect().height`);
      // Well past the time a composer left alone takes to rest.
      await sleep(1500);
      assert.deepEqual(await app.run(`[${FORM}.classList.contains('comp-rest'), ${FORM}.getBoundingClientRect().height]`), [false, open], `open under ${what}, and as tall as it was`);
      await key(app, "Escape");
      await app.until(`!document.querySelector(${J(over)})`, 5_000);
      // The app gives the focus back to the words a frame after the sheet goes: taken off them then too.
      await app.until(`(document.activeElement?.blur?.(), ${rest})`, 5_000);
    }
  } finally {
    await app.close();
  }
});

test("a brief unfolded over a draft that is expanded: each scrolls in its own part of the thread, the row of controls and Start on the screen", { timeout: 240_000 }, async (t) => {
  const app = await appOn("none,composer_ux_v2", { signal: t.signal });
  try {
    const project = app.world.projects[0];
    const instruction = Array.from({ length: 30 }, (_, i) => `${i + 1}. Read this deal and say when price first came up, who raised it and what we answered.`).join("\n");
    const brief = { project, kind: "Objections", subject: "It costs too much", title: "Objection: It costs too much", facts: [["Heard", "12 deals, last 90 days"], ["Outcome", "5 won, 4 lost, 3 open"]], instruction };
    const look = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => {
      const q = (s) => document.querySelector('.th.fresh > .cmp ' + s), box = (e) => { const b = e.getBoundingClientRect(); return { t: b.top, b: b.bottom, h: b.height }; };
      const hit = (e) => { const b = e.getBoundingClientRect(), at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return !!at && (e === at || e.contains(at)); };
      const p = q('.brp'), w = q('.rte');
      r({ H: innerHeight, pane: box(document.querySelector('.th.fresh')), head: box(document.querySelector('.th.fresh > .thh')), brc: box(q('.brc')), line: box(q('.brh')), room: p.clientHeight, all: p.scrollHeight, form: box(q('form.comp')), words: box(w), more: w.scrollHeight - w.clientHeight, bar: box(q('.comp-bar')), hits: [q('.brt'), q('.brh > .ib'), q('.comp-full'), q('.snd-start'), w].map(hit) });
    })))`;
    const press = (sel) => app.run(`(document.querySelector(${J(sel)}).click(), true)`);
    for (const [name, width, height, touch, keys] of [["desktop", 1440, 900, false, 0], ["short", 1280, 560, false, 0], ["tablet", 834, 1194, true, 0], ["phone", 390, 844, true, 508]]) {
      if (touch) await finger(app, width, height);
      else await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.run(`(__pill.briefs.set(null), __pill.go(${J({ project, screen: { kind: "new" } })}), true)`);
      await app.until(`!!document.querySelector('.app > .th.fresh > .cmp #msg') && !document.querySelector('.brc')`, 15_000);
      await app.run(`(__pill.briefs.set(${J(brief)}), true)`);
      await app.until(`!!document.querySelector('.th.fresh > .cmp > .brc .brt') && !!document.querySelector('.snd-start')`, 5_000);
      await words(app, `${LONG}\n${LONG}`);
      await app.until(`document.querySelector('.comp-full')?.getAttribute('aria-pressed') === 'false'`, 5_000);
      await press(".brc .brt");
      await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'true'`, 5_000);
      await sleep(400);
      const shut = await app.run(look);
      await press(".comp-full");
      await app.until(`${FORM}.classList.contains('comp-tall')`, 5_000);
      await sleep(400);
      const check = (m, where) => {
        const say = `${where}: ${J(m)}`;
        assert.ok(m.brc.t >= m.head.b - 0.5 && m.brc.b <= m.form.t + 0.5, `the brief under the head, over the words, ${say}`);
        assert.ok(m.line.t >= m.brc.t && m.line.b <= m.brc.b, `its own line whole, ${say}`);
        assert.ok(m.words.b <= m.bar.t + 0.5 && m.bar.b <= Math.min(m.H, m.pane.b) + 0.5, `the words end over the row of controls, and that is on the screen, ${say}`);
        assert.ok(m.room >= 72 && m.all > m.room + 1, `the brief has room to read, and scrolls, ${say}`);
        assert.ok(m.words.h >= 72 && m.more > 50, `the words too, ${say}`);
        assert.deepEqual(m.hits, [true, true, true, true, true], `its fold, its Remove, Expanded, Start and the words are under the pointer, ${say}`);
      };
      const both = await app.run(look);
      check(both, `${name}, both open`);
      // What the pane makes room by (`data-more`, app.css) is said with the brief, and goes with it.
      assert.equal(await app.run(`document.querySelector('.th.fresh > .cmp').matches('[data-more]')`), true);
      if (height > 600) assert.ok(both.words.h > shut.words.h + 40, `${name}: the words grew: ${J([shut.words, both.words])}`);
      assert.ok(both.brc.h <= both.pane.b - both.pane.t - both.words.h, `${name}: ${J(both)}`);
      const end = await app.run(`(() => { const p = document.querySelector('.brc .brp'); p.scrollTop = 1e6; return p.getBoundingClientRect().bottom - p.lastElementChild.getBoundingClientRect().bottom; })()`);
      assert.ok(end >= 15.5, `${name}: the brief's last word is reached, clear of the fade: ${end}`);
      if (keys) {
        await finger(app, width, keys);
        await sleep(500);
        check(await app.run(look), `${name}, the keys up`);
        await finger(app, width, height);
        await sleep(300);
      }
      // Folded, the brief gives its room to the words; unfolded again it takes it back.
      await press(".brc .brt");
      await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'false'`, 5_000);
      await sleep(400);
      const folded = await app.run(`[document.querySelector('.brc').offsetHeight, ${M}.clientHeight]`);
      assert.ok(folded[0] <= 54 && folded[1] > both.words.h + 40, `${name}: ${J([folded, both.words.h])}`);
      await app.run(`${M}.focus()`);
      await key(app, "Escape");
      await app.until(`!${FORM}.classList.contains('comp-tall')`, 5_000);
      await app.run(`(__pill.briefs.set(null), true)`);
      await app.until(`!document.querySelector('.brc') && !document.querySelector('.th.fresh > .cmp').matches('[data-more]')`, 5_000);
      await words(app, "");
    }
  } finally {
    await app.close();
  }
});
