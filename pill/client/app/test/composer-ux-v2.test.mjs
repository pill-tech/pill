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
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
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

test("a model's chip with room for its mark alone hides every other part of it", () => {
  const parts = new Set(source("kit/ModelPicker.tsx").match(/\bu-mp-chip-[a-z]+\b/g));
  assert.ok(parts.has("u-mp-chip-n") && parts.has("u-mp-chip-src"), J([...parts]));
  const hidden = source("design/composer-next.css").match(/>\[data-pk-mark\]>\.u-mp-chip:has\(>\.u-mp-mk\)>:is\(([^)]*)\)\{display:none\}/)?.[1].split(",") ?? [];
  assert.deepEqual([...parts].filter((p) => !hidden.includes(`.${p}`)), []);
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
/** A thread of the test's own with a turn running in it, on screen: the stand-in plays it for some twenty seconds. */
async function running(app, title) {
  const made = await app.run(`__pill.the().send("thread.create", ${J({ project: app.world.projects[0], title, harness: "claude-code" })}).answer`);
  assert.ok(made.ok, J(made));
  const t = made.output.row.id;
  await app.run(`__pill.the().send("thread.send", ${J({ thread: t, text: "show me live work" })}).answer.then(() => true)`);
  await app.run(`(__pill.go(${J({ project: app.world.projects[0], screen: { kind: "thread", id: t } })}), true)`);
  await app.until(`!!${M} && (${ends}).includes('Stop') && __pill.the().row('thread', ${J(t)})?.state === 'running'`, 40_000).catch(say(app, ends));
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
/** Keeps back what the @ list reads (its threads, which the rest waits on), until `letGo`: the lists as asked for by it alone. */
const holdReads = (app) =>
  app.run(`(() => {
    window.__hold = true;
    window.__held = [];
    if (window.__holds) return true;
    window.__holds = true;
    const p = __pill.the(), list = p.list.bind(p), watch = p.watchList.bind(p);
    const its = (s) => window.__hold && JSON.stringify(s) === ${J(J({ kind: "thread", order: [{ field: "last_at", desc: true }] }))};
    p.list = (s) => (its(s) ? undefined : list(s));
    p.watchList = (s, fn) => watch(s, (keys) => (its(s) ? void window.__held.push(() => fn(keys)) : fn(keys)));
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
        const p = await app.run(`(() => { const r = document.querySelector('.cmp .sendc .stp').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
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
    const rest = `!!document.querySelector('form.comp.comp-rest')`;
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
    await app.until(`location.hash.includes(${J(own)}) && !!${M}`, 15_000);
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
    await app.until(`!!document.querySelector('form.comp.comp-rest')`, 5_000);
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
    await app.until(`location.hash.includes(${J(id)}) && !!${M} && ${offered}`, 15_000);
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

test("on a phone the composer stays open under the snippets and the vault's picker, though the focus is in their own field", { timeout: 120_000 }, async (t) => {
  // Both of the composer's parts at once, as a Redpill hub offers them.
  const app = await appOn("none,composer_superpowers,composer_ux_v2", { signal: t.signal });
  try {
    const project = app.world.projects[0];
    const id = await app.run(`__pill.the().send("thread.create", ${J({ project, title: "Picks from the vault", harness: "claude-code" })}).answer.then((a) => a.output.row.id)`);
    await app.run(`(__pill.go(${J({ project, screen: { kind: "thread", id } })}), true)`);
    await finger(app, 390, 844);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await app.until(`!!document.querySelector('form.comp.comp-rest')`, 15_000);
    await tap(app, ".cmp #msg");
    await app.until(`!document.querySelector('form.comp.comp-rest') && document.activeElement === ${M}`, 5_000);
    await app.send("Input.insertText", { text: "@" });
    await app.until(`${listOpen} && (${groups}).includes('Threads')`, 15_000).catch(say(app, groups));
    await key(app, "Escape");
    const rest = `!!document.querySelector('form.comp.comp-rest')`;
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
