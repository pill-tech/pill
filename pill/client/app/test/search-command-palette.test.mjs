// Wave N10, the actionable ⌘K palette: the device's frecency (`search/frecency.ts`), the command registry and its
// built-in commands (`search/commands.ts`), the threads "Settle idle threads" settles, the fields Search picks for them
// (`search/order.ts`), and how Search.tsx wires them. Pure modules run as they are; Search.tsx and search.css read.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish, englishWords } from "./i18n-english.mjs";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const search = asEnglish(read("search/Search.tsx"));
const css = read("search/search.css");
const commandsSrc = read("search/commands.ts");

const F = await load("search/frecency");
const C = await load("search/commands");
const order = await load("search/order", { "@pill/sync": 'import { THREADS_PAGE_QUERY_MAX } from "../../../sync/src/frames";' });
const { SLIM_THREAD } = await load("../../sync/src/frames");

const DAY = 24 * 60 * 60 * 1000;
const T0 = 1_800_000_000_000;

function memoryStore(init = {}) {
  const m = new Map(Object.entries(init));
  return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => void m.set(k, v), m };
}

function ctxOf(over = {}) {
  return {
    project: "prj_a",
    screen: "thread",
    thread: { id: "thr_1", title: "Launch plan", project: "prj_a", pinned: false, movable: true },
    theme: "dark",
    shown: "dark",
    asks: { count: 0, first: null },
    deliverable: { beside: false, screen: false },
    idle: [],
    apple: true,
    newShortcutWorks: true,
    ...over,
  };
}

function fakeFx() {
  const calls = [];
  const rec = (name) => (...args) => void calls.push([name, ...args]);
  return {
    calls,
    fx: {
      setTheme: rec("setTheme"),
      pin: rec("pin"),
      moveThread: rec("moveThread"),
      openAsk: rec("openAsk"),
      openDeliverablePanel: rec("openDeliverablePanel"),
      closeDeliverablePanel: rec("closeDeliverablePanel"),
      leaveDeliverable: rec("leaveDeliverable"),
      settleIdle: rec("settleIdle"),
      newDiscussion: rec("newDiscussion"),
      openSettings: rec("openSettings"),
      addToVault: rec("addToVault"),
      toast: rec("toast"),
    },
  };
}

const byId = (list) => new Map(list.map((c) => [c.id, c]));

// ---- frecency ----------------------------------------------------------------------------------------------------

test("frecency: a score halves every seven days; a visit adds one to the decayed score", () => {
  assert.equal(F.FRECENCY_KEY, "pill.search.frecency.v1");
  assert.equal(F.HALF_LIFE_MS, 7 * DAY);
  assert.equal(F.decayed(4, T0, T0 + 7 * DAY), 2);
  assert.equal(F.decayed(4, T0, T0 + 14 * DAY), 1);
  assert.equal(F.decayed(4, T0, T0 - DAY), 4, "never grows for a clock that went back");
  const t = { kind: "thread", id: "thr_1", project: "prj_a", title: "One" };
  let e = F.bump([], t, T0);
  assert.equal(e.length, 1);
  assert.equal(e[0].score, 1);
  e = F.bump(e, t, T0 + 7 * DAY);
  assert.equal(e[0].score, 1.5, "half of one, plus one");
  assert.equal(e[0].at, T0 + 7 * DAY);
});

test("frecency: a second visit within 15s is the same visit, its name brought up to date", () => {
  const t = { kind: "thread", id: "thr_1", project: "prj_a" };
  let e = F.bump([], t, T0);
  e = F.bump(e, { ...t, title: "Renamed" }, T0 + F.DEDUPE_MS - 1);
  assert.equal(e[0].score, 1);
  assert.equal(e[0].at, T0);
  assert.equal(e[0].title, "Renamed");
  e = F.bump(e, t, T0 + F.DEDUPE_MS);
  assert.ok(e[0].score > 1.99 && e[0].score < 2, "a visit past the window counts");
  assert.equal(e[0].title, "Renamed", "a visit with no name keeps the one it had");
});

test("frecency: at most 60 kept, the lowest scores dropped; ranked highest first, the latest breaking a tie", () => {
  let e = [];
  for (let i = 0; i < 70; i++) e = F.bump(e, { kind: "thread", id: `thr_${i}`, project: null }, T0 + i * 1000 * 60);
  assert.equal(e.length, F.FRECENCY_CAP);
  const ids = new Set(e.map((x) => x.id));
  assert.ok(!ids.has("thr_0") && ids.has("thr_69"), "the oldest went first");
  const r = F.ranked(e, T0 + 70 * 60_000, { limit: 3 });
  assert.deepEqual(r.map((x) => x.id), ["thr_69", "thr_68", "thr_67"]);
  // One opened often a while ago outranks one opened once just now.
  let f = [];
  for (let i = 0; i < 5; i++) f = F.bump(f, { kind: "outcome", id: "out_often", project: "prj_a" }, T0 + i * 60_000);
  f = F.bump(f, { kind: "outcome", id: "out_once", project: "prj_a" }, T0 + 2 * DAY);
  assert.equal(F.ranked(f, T0 + 2 * DAY)[0].id, "out_often");
  assert.deepEqual(F.ranked(f, T0, { keep: (x) => x.id !== "out_often" }).map((x) => x.id), ["out_once"]);
});

test("frecency: a target is its kind, place and id; commands' scores read by id", () => {
  assert.equal(F.frecencyKey({ kind: "thread", id: "thr_1", project: null }), "thread::thr_1");
  assert.equal(F.frecencyKey({ kind: "screen", id: "needs", project: "prj_a" }), "screen:prj_a:needs");
  let e = F.bump([], { kind: "command", id: "settings", project: null }, T0);
  e = F.bump(e, { kind: "thread", id: "thr_1", project: null }, T0);
  const s = F.commandScores(e, T0);
  assert.deepEqual([...s.keys()], ["settings"]);
  assert.deepEqual(F.forget(e, { kind: "thread", id: "thr_1", project: null }).map((x) => x.id), ["settings"]);
});

test("frecency: the store's text is read safely; broken text, other shapes and bad entries are dropped", () => {
  assert.deepEqual(F.parseFrecency(null), []);
  assert.deepEqual(F.parseFrecency("{not json"), []);
  assert.deepEqual(F.parseFrecency('"text"'), []);
  const good = { kind: "thread", id: "thr_1", project: null, score: 1, at: T0 };
  const out = F.parseFrecency(JSON.stringify([good, { ...good }, { kind: "nope", id: "x", project: null, score: 1, at: T0 }, { ...good, id: "" }, { ...good, id: "thr_2", score: -1 }, { ...good, id: "thr_3", score: Infinity }, null, 7]));
  assert.deepEqual(out, [good], "one of each, only the well formed");
});

test("frecency: kept in the store under its key; a store that throws keeps it for the page alone", () => {
  const store = memoryStore();
  F.resetFrecency();
  F.recordVisit({ kind: "thread", id: "thr_1", project: "prj_a", title: "Kept" }, { now: T0, store });
  const kept = JSON.parse(store.m.get(F.FRECENCY_KEY));
  assert.equal(kept[0].id, "thr_1");
  assert.equal(F.loadFrecency({ store })[0].title, "Kept");
  const throwing = { getItem: () => { throw new Error("denied"); }, setItem: () => { throw new Error("full"); } };
  assert.deepEqual(F.loadFrecency({ store: throwing }), []);
  assert.doesNotThrow(() => F.saveFrecency(kept, { store: throwing }));
  F.resetFrecency();
  let heard = 0;
  const stop = F.onFrecencyChange(() => heard++);
  F.recordVisit({ kind: "thread", id: "thr_9", project: null }, { now: T0, store: throwing });
  assert.equal(heard, 1);
  assert.equal(F.frecencyEntries({ store: throwing })[0].id, "thr_9", "held for the page");
  stop();
  F.recordVisit({ kind: "thread", id: "", project: null }, { now: T0, store: throwing });
  assert.equal(heard, 1, "no target, no visit; and no longer heard");
  F.resetFrecency();
});

test("frecency P2-1: a place just visited is always kept, however high the 60 older scores", () => {
  let e = [];
  for (let i = 0; i < F.FRECENCY_CAP; i++) for (let v = 0; v < 6; v++) e = F.bump(e, { kind: "thread", id: `thr_${i}`, project: null }, T0 + v * F.DEDUPE_MS + i);
  assert.equal(e.length, F.FRECENCY_CAP);
  e = F.bump(e, { kind: "outcome", id: "out_new", project: "prj_a" }, T0 + 6 * F.DEDUPE_MS + 100);
  assert.equal(e.length, F.FRECENCY_CAP);
  assert.equal(e[0].id, "out_new", "the new place is kept");
  assert.ok(F.ranked(e, T0 + 6 * F.DEDUPE_MS + 100).some((x) => x.id === "out_new"));
});

test("frecency P2-B: new places opened in turn are both kept past 60 places visited more this week", () => {
  let e = [];
  // 60 places, each opened twice over the week.
  for (let i = 0; i < 60; i++) for (const d of [0, 3]) e = F.bump(e, { kind: "thread", id: `thr_${i}`, project: null }, T0 + d * DAY + i * 60_000);
  assert.equal(e.length, F.FRECENCY_CAP);
  // Then two new threads, A and B, opened in turn ten minutes apart, four times each.
  const start = T0 + 6 * DAY;
  for (let k = 0; k < 8; k++) e = F.bump(e, { kind: "thread", id: k % 2 ? "thr_B" : "thr_A", project: null }, start + k * 10 * 60_000);
  const now = start + 8 * 10 * 60_000;
  assert.equal(e.length, F.FRECENCY_CAP);
  const a = e.find((x) => x.id === "thr_A");
  const b = e.find((x) => x.id === "thr_B");
  assert.ok(a && b, "both kept");
  for (const x of [a, b]) assert.ok(F.decayed(x.score, x.at, now) > 3.98 && F.decayed(x.score, x.at, now) < 4, `${x.id}: ${F.decayed(x.score, x.at, now)}`);
  assert.deepEqual(F.ranked(e, now, { limit: 5 }).slice(0, 2).map((x) => x.id).sort(), ["thr_A", "thr_B"], "and lead Recent");
});

test("frecency P2-2: each member's places are their own, on the same device", () => {
  const store = memoryStore();
  F.resetFrecency();
  assert.equal(F.frecencyStoreKey(null), F.FRECENCY_KEY);
  assert.equal(F.frecencyStoreKey(""), F.FRECENCY_KEY);
  assert.equal(F.frecencyStoreKey("mem_a"), `${F.FRECENCY_KEY}:mem_a`);
  F.recordVisit({ kind: "thread", id: "thr_secret", project: "prj_a", title: "Salary review" }, { member: "mem_a", now: T0, store });
  assert.deepEqual(F.frecencyEntries({ member: "mem_b", store }), [], "another member reads nothing of the first's");
  F.recordVisit({ kind: "thread", id: "thr_b", project: null, title: "B's own" }, { member: "mem_b", now: T0, store });
  assert.deepEqual(F.frecencyEntries({ member: "mem_a", store }).map((x) => x.title), ["Salary review"], "read again for the first member");
  assert.deepEqual(JSON.parse(store.m.get(`${F.FRECENCY_KEY}:mem_b`)).map((x) => x.id), ["thr_b"]);
  assert.equal(store.m.has(F.FRECENCY_KEY), false, "nothing kept under the bare key");
  F.resetFrecency();
});

/** A store as the browser's: keys listed, removed. */
function fullStore(init = {}) {
  const m = new Map(Object.entries(init));
  return {
    m,
    getItem: (k) => (m.has(k) ? m.get(k) : null),
    setItem: (k, v) => void m.set(k, String(v)),
    removeItem: (k) => void m.delete(k),
    key: (i) => [...m.keys()][i] ?? null,
    get length() {
      return m.size;
    },
  };
}

test("frecency: a sign-out here wipes every member's Recent and the page's copy, and says so", () => {
  const store = fullStore({ "pill.theme": "dark", "pill:draft:thr_1": "kept by drafts' own wipe" });
  F.resetFrecency();
  F.recordVisit({ kind: "thread", id: "thr_a", project: null }, { member: "mem_a", now: T0, store });
  F.recordVisit({ kind: "thread", id: "thr_b", project: null }, { member: "mem_b", now: T0, store });
  store.m.set(F.FRECENCY_KEY, "[]");
  store.m.set("pill.search.frecency.v0", "[]");
  let heard = 0;
  const stop = F.onFrecencyChange(() => heard++);
  F.clearAllFrecency(store);
  assert.deepEqual([...store.m.keys()].sort(), ["pill.theme", "pill:draft:thr_1"], "every pill.search.frecency.* key gone, nothing else");
  assert.equal(heard, 1, "told");
  assert.deepEqual(F.frecencyEntries({ member: "mem_b", store }), [], "the page's copy is gone too");
  assert.equal(F.FRECENCY_PREFIX, "pill.search.frecency.");
  assert.doesNotThrow(() => F.clearAllFrecency(null), "no store: only the page's copy");
  assert.doesNotThrow(() => F.clearAllFrecency({ getItem: () => null, setItem: () => {} }), "a store it cannot list");
  stop();
  F.resetFrecency();
});

test("frecency: deleted outcomes and Views are forgotten, once, and nothing else", () => {
  const store = fullStore();
  F.resetFrecency();
  const at = { member: "mem_a", store };
  for (const t of [
    { kind: "outcome", id: "out_live", project: "prj_a" },
    { kind: "outcome", id: "out_gone", project: "prj_a" },
    { kind: "view", id: "board", project: "prj_a" },
    { kind: "view", id: "old-view", project: null },
    { kind: "thread", id: "thr_1", project: "prj_a" },
    { kind: "command", id: "settings", project: null },
  ])
    F.recordVisit(t, { ...at, now: T0 });
  let heard = 0;
  const stop = F.onFrecencyChange(() => heard++);
  const outcomes = new Set(["out_live"]);
  const views = new Set(["prj_a:board"]);
  const keep = (e) => (e.kind === "outcome" ? outcomes.has(e.id) : e.kind === "view" ? views.has(`${e.project ?? ""}:${e.id}`) : true);
  assert.equal(F.pruneFrecency(keep, at), 2);
  assert.deepEqual(F.frecencyEntries(at).map((e) => e.id).sort(), ["board", "out_live", "settings", "thr_1"]);
  assert.deepEqual(JSON.parse(store.m.get(`${F.FRECENCY_KEY}:mem_a`)).map((e) => e.id).sort(), ["board", "out_live", "settings", "thr_1"], "kept so");
  assert.equal(heard, 1);
  assert.equal(F.pruneFrecency(keep, at), 0, "nothing more to drop: nothing written or told");
  assert.equal(heard, 1);
  F.forgetVisit({ kind: "thread", id: "thr_1", project: "prj_a" }, at);
  assert.ok(!F.frecencyEntries(at).some((e) => e.id === "thr_1"));
  stop();
  F.resetFrecency();
});

test("frecency: two tabs never write over each other; another tab's change is read as it lands", () => {
  const store = fullStore();
  F.resetFrecency();
  const at = { member: "mem_a", store };
  // This tab holds its copy; another tab keeps a visit of its own in the same store.
  F.recordVisit({ kind: "thread", id: "thr_here", project: null }, { ...at, now: T0 });
  const other = F.bump(F.parseFrecency(store.m.get(`${F.FRECENCY_KEY}:mem_a`)), { kind: "thread", id: "thr_there", project: null }, T0 + 1_000);
  store.m.set(`${F.FRECENCY_KEY}:mem_a`, JSON.stringify(other));
  // This tab's next visit is kept over both.
  F.recordVisit({ kind: "outcome", id: "out_1", project: "prj_a" }, { ...at, now: T0 + 2_000 });
  assert.deepEqual(F.frecencyEntries(at).map((e) => e.id).sort(), ["out_1", "thr_here", "thr_there"], "the other tab's visit kept");
  assert.deepEqual(JSON.parse(store.m.get(`${F.FRECENCY_KEY}:mem_a`)).map((e) => e.id).sort(), ["out_1", "thr_here", "thr_there"]);
  // Two visits to one target from two tabs count as both.
  F.recordVisit({ kind: "thread", id: "thr_there", project: null }, { ...at, now: T0 + 60_000 });
  assert.ok(F.frecencyEntries(at).find((e) => e.id === "thr_there").score > 1.99);

  // The storage event: heard while anyone listens, and only then.
  const was = globalThis.window;
  const win = new EventTarget();
  globalThis.window = win;
  try {
    let heard = 0;
    const stop = F.onFrecencyChange(() => heard++);
    const storage = (key) => win.dispatchEvent(Object.assign(new Event("storage"), { key }));
    store.m.set(`${F.FRECENCY_KEY}:mem_a`, JSON.stringify([{ kind: "screen", id: "needs", project: null, score: 1, at: T0 }]));
    storage(`${F.FRECENCY_KEY}:mem_a`);
    assert.equal(heard, 1, "another tab's change is told");
    assert.deepEqual(F.frecencyEntries(at).map((e) => e.id), ["needs"], "and read again");
    storage("pill.theme");
    assert.equal(heard, 1, "another key is not");
    storage(null);
    assert.equal(heard, 2, "a store cleared is");
    stop();
    storage(`${F.FRECENCY_KEY}:mem_a`);
    assert.equal(heard, 2, "no longer heard once none listens");
  } finally {
    if (was === undefined) delete globalThis.window;
    else globalThis.window = was;
    F.resetFrecency();
  }
});

// ---- commands ----------------------------------------------------------------------------------------------------

test("the built-in commands: the eight of the spec, Add item to vault, Back and Forward, theme as three plus the empty open's one toggle", () => {
  assert.deepEqual(
    C.BUILT_IN.map((c) => c.id),
    ["thread.pin", "thread.move", "deliverable.panel", "asks.next", "new", "vault.add", "threads.settle-idle", "theme.toggle", "theme.dark", "theme.light", "theme.system", "settings", "nav.back", "nav.forward"],
  );
  const b = byId(C.BUILT_IN);
  assert.equal(b.get("theme.toggle").offer, "empty");
  for (const t of ["dark", "light", "system"]) assert.equal(b.get(`theme.${t}`).offer, "query");
  assert.equal(b.get("thread.move").keepOpen, true, "Move thread to… stays in the palette");
});

test("Back and Forward: found by their names while there is somewhere to go, never on an empty open, each with the keys that run it", () => {
  C.resetPaletteRegistry();
  const none = byId(C.paletteCommands(ctxOf()));
  assert.ok(!none.has("nav.back") && !none.has("nav.forward"), "nowhere to go: not offered");
  const ctx = ctxOf({ canBack: true, canForward: true, apple: true });
  const list = C.paletteCommands(ctx);
  assert.deepEqual(byId(list).get("nav.back").shortcut, ["⌘", "["]);
  assert.deepEqual(byId(list).get("nav.forward").shortcut, ["⌘", "]"]);
  const other = byId(C.paletteCommands(ctxOf({ canBack: true, canForward: true, apple: false })));
  assert.deepEqual([other.get("nav.back").shortcut, other.get("nav.forward").shortcut], [["Alt", "←"], ["Alt", "→"]]);
  assert.equal(C.matchCommands(list, "back")[0].id, "nav.back");
  assert.equal(C.matchCommands(list, "forward")[0].id, "nav.forward");
  assert.ok(!C.emptyActions(list, ctx, new Map([["nav.back", 99]]), 50).some((c) => c.id.startsWith("nav.")), "an empty open is as it was");
  const ran = [];
  byId(list).get("nav.back").run(ctx, { back: () => ran.push("back"), forward: () => ran.push("forward") });
  byId(list).get("nav.forward").run(ctx, { back: () => ran.push("back"), forward: () => ran.push("forward") });
  assert.deepEqual(ran, ["back", "forward"]);
  assert.match(readFileSync(resolve(SRC, "search/Search.tsx"), "utf8"), /canBack: canGoBack\(\),\s*canForward: canGoForwardHistory\(\),/);
});

test("contextual gating: no thread, no pin, move or panel; an Assistant contact's chat is never moved", () => {
  C.resetPaletteRegistry();
  const home = byId(C.paletteCommands(ctxOf({ project: null, screen: "needs", thread: null })));
  for (const id of ["thread.pin", "thread.move", "deliverable.panel"]) assert.ok(!home.has(id), id);
  for (const id of ["asks.next", "new", "threads.settle-idle", "settings", "theme.toggle"]) assert.ok(home.has(id), id);
  const chat = byId(C.paletteCommands(ctxOf({ thread: { id: "thr_c", title: "Sam", project: null, pinned: false, movable: false } })));
  assert.ok(chat.has("thread.pin") && !chat.has("thread.move"));
  const deliverable = byId(C.paletteCommands(ctxOf({ screen: "deliverable", thread: null, deliverable: { beside: false, screen: true } })));
  assert.equal(deliverable.get("deliverable.panel").title, "Close Deliverable panel");
});

test("the words a command says follow the context: Pin or Unpin, Open or Close, the opposite theme, Current, the place", () => {
  const d = (ctx) => byId(C.paletteCommands(ctx));
  assert.equal(d(ctxOf()).get("thread.pin").title, "Pin current thread");
  assert.equal(d(ctxOf({ thread: { ...ctxOf().thread, pinned: true } })).get("thread.pin").title, "Unpin current thread");
  assert.equal(d(ctxOf()).get("deliverable.panel").title, "Open Deliverable panel");
  assert.equal(d(ctxOf({ deliverable: { beside: true, screen: false } })).get("deliverable.panel").title, "Close Deliverable panel");
  assert.equal(d(ctxOf({ shown: "dark" })).get("theme.toggle").title, "Switch to Light theme");
  assert.equal(d(ctxOf({ shown: "light", theme: "light" })).get("theme.toggle").title, "Switch to Dark theme");
  const sys = d(ctxOf({ theme: "system" }));
  assert.equal(sys.get("theme.system").meta, "Current");
  assert.equal(sys.get("theme.dark").meta, undefined);
  assert.equal(d(ctxOf()).get("new").title, "New discussion");
  assert.equal(d(ctxOf({ project: null, thread: null })).get("new").title, "New thread");
  assert.equal(d(ctxOf({ asks: { count: 3, first: { id: "ask_1", project: "prj_b" } } })).get("asks.next").meta, "3 waiting");
  assert.equal(d(ctxOf()).get("asks.next").meta, "Inbox clear");
  assert.equal(d(ctxOf({ idle: ["thr_2", "thr_3"] })).get("threads.settle-idle").meta, "2 idle", "no place name: the count alone");
  assert.equal(d(ctxOf()).get("threads.settle-idle").meta, undefined, "none seen idle is no promise: no count");
  // The place it settles is named (the scope pick beside it may read All projects): a token, never a sentence.
  assert.equal(d(ctxOf({ idle: ["thr_2", "thr_3"], placeName: "Cobalt" })).get("threads.settle-idle").meta, "2 in Cobalt");
  assert.equal(d(ctxOf({ project: null, thread: null, idle: ["thr_2"], placeName: "Home" })).get("threads.settle-idle").meta, "1 in Home");
  assert.equal(d(ctxOf({ idle: ["thr_2", "thr_3"], placeName: "  " })).get("threads.settle-idle").meta, "2 idle", "a blank name: the count alone");
  assert.equal(d(ctxOf({ idle: ["thr_2", "thr_3"], placeName: null })).get("threads.settle-idle").meta, "2 idle");
  assert.equal(d(ctxOf({ placeName: "Cobalt" })).get("threads.settle-idle").meta, undefined, "none seen idle: still no count");
  assert.equal(C.idleInWord(3, " Cobalt "), "3 in Cobalt");
  assert.equal(C.idleInWord(0, "Cobalt"), "None idle");
});

test("shortcuts: only real ones, ⌘N on an Apple device and Ctrl+N elsewhere, on New discussion alone, never in a browser tab", () => {
  assert.deepEqual(byId(C.paletteCommands(ctxOf({ apple: true }))).get("new").shortcut, ["⌘", "N"]);
  assert.deepEqual(byId(C.paletteCommands(ctxOf({ apple: false }))).get("new").shortcut, ["Ctrl", "N"]);
  assert.equal(byId(C.paletteCommands(ctxOf({ newShortcutWorks: false }))).get("new").shortcut, undefined, "a browser tab keeps ⌘N for itself");
  assert.equal(byId(C.paletteCommands(ctxOf({ newShortcutWorks: false, apple: false }))).get("new").shortcut, undefined);
  for (const c of C.paletteCommands(ctxOf({ idle: ["thr_2"] }))) if (c.id !== "new") assert.equal(c.shortcut, undefined, c.id);
});

test("the empty open's Actions: contextual first, then the most run, then the default order; nothing that would do nothing", () => {
  C.resetPaletteRegistry();
  const ctx = ctxOf();
  const list = C.paletteCommands(ctx);
  const empty = C.emptyActions(list, ctx, new Map());
  assert.deepEqual(empty.map((c) => c.id), ["thread.pin", "thread.move", "deliverable.panel", "asks.next", "new", "theme.toggle", "settings"]);
  assert.ok(!empty.some((c) => /^theme\.(dark|light|system)$/.test(c.id)), "the three theme commands wait for words");
  assert.ok(!empty.some((c) => c.id === "threads.settle-idle"), "none idle: not offered empty");
  const ranked = C.emptyActions(list, ctx, new Map([["settings", 5], ["new", 2]]));
  assert.deepEqual(ranked.slice(3, 5).map((c) => c.id), ["settings", "new"], "the most run lead the rest");
  const idle = ctxOf({ idle: ["thr_2"], thread: null, screen: "needs" });
  assert.ok(C.emptyActions(C.paletteCommands(idle), idle, new Map()).some((c) => c.id === "threads.settle-idle"));
});

test("Settle idle threads' answer: the hub's titles and place stand in for a row this device does not hold; only thread ids are left out", async () => {
  const T = await load("shell/settleToast");
  const hub = T.settledByHub({ kind: "threads_settled", threads: ["thr_A", "thr_B", "thr_A", "", 7], titles: { thr_A: "Venue shortlist", thr_B: "Press kit", thr_X: "  ", thr_Y: 3 } });
  assert.deepEqual(hub.threads, ["thr_A", "thr_B"], "each once, strings alone");
  assert.deepEqual([...hub.titles], [["thr_A", "Venue shortlist"], ["thr_B", "Press kit"]]);
  assert.deepEqual(T.settledByHub({ threads: ["thr_A"] }).titles.size, 0, "an older hub names no titles");
  assert.deepEqual(T.settledByHub(null), { threads: [], titles: new Map() });
  const local = { thr_B: { title: "Press kit copy (renamed)", project: "prj_b" } };
  const about = T.settledFromHub(T.settledByHub({ threads: ["thr_A", "thr_B", "thr_C"], titles: { thr_A: "Venue shortlist" } }), "prj_a", (id) => local[id]);
  assert.deepEqual(about, [
    { id: "thr_A", title: "Venue shortlist", project: "prj_a" },
    { id: "thr_B", title: "Press kit copy (renamed)", project: "prj_b" },
    { id: "thr_C", title: "New thread", project: "prj_a" },
  ], "the hub's title and the place settled in, where the row is not held; the device's own row first");
  assert.deepEqual(T.settledFromHub(T.settledByHub({ threads: ["thr_H"], titles: { thr_H: "Home notes" } }), null, () => undefined), [{ id: "thr_H", title: "Home notes", project: null }]);
  const good = "thr_01MABMC12CRN9Q5WEM2MA7SZXB";
  assert.deepEqual(T.settleExclude([good, good, "thr_bad", "new:home", "", "thr_81MABMC12CRN9Q5WEM2MA7SZXB", "thr_01MABMC12CRN9Q5WEM2MA7SZXI"]), [good], "a corrupt id never fails the call");
});

test("priority: a provider's command with a priority leads the empty open's rest, past the 8-row cut, frecency unchanged below it", () => {
  C.resetPaletteRegistry();
  assert.equal(C.EMPTY_ACTIONS_LIMIT, 8);
  const ctx = ctxOf({ idle: ["thr_2"] });
  const base = C.emptyActions(C.paletteCommands(ctx), ctx, new Map([["settings", 5]]));
  assert.equal(base.length, 8);
  const off = C.registerPaletteCommandProvider("review", () => [{ id: "review.next", title: "Open next review", priority: 1, run: () => {} }]);
  const list = C.paletteCommands(ctx);
  const ranked = C.emptyActions(list, ctx, new Map([["settings", 5]]));
  assert.equal(ranked.length, 8);
  assert.deepEqual(ranked.slice(0, 3).map((c) => c.id), ["thread.pin", "thread.move", "deliverable.panel"], "the contextual ones still first");
  assert.equal(ranked[3].id, "review.next", "the priority command leads the rest");
  assert.ok(!base.some((c) => c.id === "review.next"));
  // Without a priority it would sit at the end of the built-ins, past the cut.
  const plain = C.registerPaletteCommandProvider("review", () => [{ id: "review.next", title: "Open next review", run: () => {} }]);
  assert.ok(!C.emptyActions(C.paletteCommands(ctx), ctx, new Map([["settings", 5]])).some((c) => c.id === "review.next"), "no priority: past the cut");
  // Below it the built-ins keep their frecency order.
  assert.deepEqual(ranked.slice(4).map((c) => c.id), base.slice(3, 7).map((c) => c.id), "the default ordering below the priority one");
  assert.equal(base[3].id, "settings", "the most run lead the built-ins");
  off();
  plain();
  C.resetPaletteRegistry();
});

test("the 8-row cut: on a thread with asks waiting and threads idle, the theme toggle still shows on an empty open", () => {
  C.resetPaletteRegistry();
  // Quick review (asks waiting) is contextual: the thread's three, it, Jump to next waiting Ask, New discussion and
  // Settle idle threads take seven rows; the eighth is the theme toggle, Open Settings past the cut (words find it).
  const off = C.registerPaletteCommandProvider("asks.quick-review", () => [{ id: "asks.quick-review", title: "Quick review", meta: "3 waiting", contextual: true, run: () => {} }]);
  const ctx = ctxOf({ idle: ["thr_2", "thr_3"], placeName: "Cobalt", asks: { count: 3, first: { id: "ask_1", project: "prj_a" } } });
  const ids = C.emptyActions(C.paletteCommands(ctx), ctx, new Map()).map((c) => c.id);
  assert.deepEqual(ids, ["thread.pin", "thread.move", "deliverable.panel", "asks.quick-review", "asks.next", "new", "threads.settle-idle", "theme.toggle"]);
  assert.equal(C.matchCommands(C.paletteCommands(ctx), "sett")[0].id, "settings", "words still find Open Settings");
  // Add item to vault, where it is offered, is one row more, so it takes the place of none of those.
  assert.match(search, /EMPTY_ACTIONS_LIMIT \+ \(ctx\(\)\.vaultAdd \? 1 : 0\)\)/);
  const vault = { ...ctx, vaultAdd: true };
  assert.deepEqual(C.emptyActions(C.paletteCommands(vault), vault, new Map(), C.EMPTY_ACTIONS_LIMIT + 1).map((c) => c.id).filter((id) => id !== "vault.add"), ids);
  off();
  C.resetPaletteRegistry();
});

test("a bulk command with no keywords is never found by words, whatever is typed (commands.ts: its keywords are the words that ask for it)", () => {
  C.resetPaletteRegistry();
  const bare = { id: "x.bulk-bare", title: "Archive every thread", icon: "i-check", bulk: true, run: () => {} };
  const empty = { ...bare, id: "x.bulk-empty", keywords: [] };
  const list = [...C.paletteCommands(ctxOf({ idle: ["thr_2"] })), bare, empty];
  for (const q of ["a", "ar", "archive", "Archive every thread", "archive every", "every", "thread", "threads", "every thread", "archive  every  thread", "x.bulk-bare", "bulk"]) {
    const ids = C.matchCommands(list, q, 50).map((c) => c.id);
    assert.ok(!ids.includes("x.bulk-bare") && !ids.includes("x.bulk-empty"), `${JSON.stringify(q)} found a keywordless bulk command (${ids})`);
  }
  // Scored alone its name would match: only the bulk rule keeps it out.
  assert.ok(C.scoreCommand(bare, "archive every thread") > 0);
  assert.ok(C.matchCommands([{ ...bare, bulk: false }], "archive").length === 1, "the same command, not bulk, is found");
});

test("the theme commands draw the theme glyph, a half-filled circle the sprite holds", () => {
  const b = byId(C.BUILT_IN);
  for (const id of ["theme.toggle", "theme.dark", "theme.light", "theme.system"]) assert.equal(b.get(id).icon, "i-theme", id);
  const sprite = read("design/sprite.svg");
  const sym = sprite.match(/<symbol id="i-theme" viewBox="0 0 24 24">([\s\S]*?)<\/symbol>/)?.[1];
  assert.ok(sym, "i-theme is in the sprite");
  // A disc in the line, and its one solid part on one side of it.
  assert.match(sym, /<circle [^>]*cx="12" cy="12" r="8\.5"\/>/);
  const pill = sym.match(/<rect fill="currentColor" stroke="none" x="([\d.]+)"/);
  assert.ok(pill && Number(pill[1]) >= 12, "its dark half is the end side's");
});

test("words find commands by their names' words and keywords, best first; the toggle never shows for words", () => {
  C.resetPaletteRegistry();
  const list = C.paletteCommands(ctxOf());
  assert.deepEqual(C.matchCommands(list, "theme").map((c) => c.id), ["theme.dark", "theme.light", "theme.system"]);
  assert.equal(C.matchCommands(list, "dark")[0].id, "theme.dark");
  assert.equal(C.matchCommands(list, "switch theme to l")[0].id, "theme.light");
  assert.equal(C.matchCommands(list, "move")[0].id, "thread.move");
  assert.equal(C.matchCommands(list, "pin")[0].id, "thread.pin");
  assert.equal(C.matchCommands(list, "settle idle")[0].id, "threads.settle-idle");
  assert.equal(C.matchCommands(list, "next ask")[0].id, "asks.next");
  assert.equal(C.matchCommands(list, "waiting")[0].id, "asks.next");
  assert.ok(!C.matchCommands(list, "inbox").some((c) => c.id === "asks.next"), "inbox stays Go to's Inbox");
  assert.equal(C.matchCommands(list, "deliv")[0].id, "deliverable.panel");
  assert.deepEqual(C.matchCommands(list, "zzz"), []);
  assert.equal(C.scoreCommand({ title: "Open Settings" }, ""), 0);
  assert.ok(C.scoreCommand({ title: "Open Settings" }, "sett") > C.scoreCommand({ title: "Open Settings", keywords: [] }, "ttin"));
});

test("a bulk command never outranks a safe one on the start of a word: Enter on se, set, sett opens Settings", () => {
  C.resetPaletteRegistry();
  const list = C.paletteCommands(ctxOf({ idle: ["thr_2", "thr_3"] }));
  assert.equal(byId(C.BUILT_IN).get("threads.settle-idle").bulk, true, "Settle idle threads changes many threads at once");
  // Scored alone it would lead (the name's start counts most): bulk, it needs a whole keyword and comes last.
  assert.ok(C.scoreCommand(byId(list).get("threads.settle-idle"), "sett") > C.scoreCommand(byId(list).get("settings"), "sett"));
  for (const q of ["s", "se", "set", "sett", "SETT ", "settl"]) {
    const ids = C.matchCommands(list, q).map((c) => c.id);
    assert.ok(!ids.includes("threads.settle-idle"), `${JSON.stringify(q)}: the start of a word never finds a bulk command (${ids})`);
  }
  for (const q of ["se", "set", "sett"]) assert.equal(C.matchCommands(list, q)[0]?.id, "settings", q);
  // A whole keyword finds it, and then a partial word or one of its name beside it.
  for (const q of ["settle", "settle i", "settle idle", "settle threads", "idle", "Idle threads", "tidy", "tidy threads", "sweep"]) assert.equal(C.matchCommands(list, q)[0]?.id, "threads.settle-idle", q);
  // Words that look for a thread, or name another thing done to one, never do: Enter on them would settle every idle one.
  for (const q of ["thread", "threads", "Threads", "archive", "archive threads", "clean", "clean up"]) {
    const ids = C.matchCommands(list, q).map((c) => c.id);
    assert.ok(!ids.includes("threads.settle-idle"), `${JSON.stringify(q)}: no word that asks for it (${ids})`);
  }
  // Found, it is listed after every other command the words find, whatever its score.
  const bulky = { id: "x.bulk", title: "Pin all threads", keywords: ["pin"], bulk: true, run: () => {} };
  const pinned = C.matchCommands([bulky, ...list], "pin").map((c) => c.id);
  assert.equal(pinned[0], "thread.pin");
  assert.equal(pinned.at(-1), "x.bulk");
  assert.ok(C.scoreCommand(bulky, "pin") >= C.scoreCommand(byId(list).get("thread.pin"), "pin"), "it would tie or lead by score alone");
});

test("running a command: each built-in does what it says through the effects", () => {
  C.resetPaletteRegistry();
  const run = (id, ctx) => {
    const { fx, calls } = fakeFx();
    byId(C.paletteCommands(ctx)).get(id).run(ctx, fx);
    return calls;
  };
  assert.deepEqual(run("thread.pin", ctxOf()), [["pin", "thr_1", true]]);
  assert.deepEqual(run("thread.pin", ctxOf({ thread: { ...ctxOf().thread, pinned: true } })), [["pin", "thr_1", false]]);
  assert.deepEqual(run("thread.move", ctxOf()), [["moveThread"]]);
  assert.deepEqual(run("deliverable.panel", ctxOf()), [["openDeliverablePanel", "thr_1"]]);
  assert.deepEqual(run("deliverable.panel", ctxOf({ deliverable: { beside: true, screen: false } })), [["closeDeliverablePanel", "thr_1"]]);
  assert.deepEqual(run("deliverable.panel", ctxOf({ thread: null, screen: "deliverable", deliverable: { beside: false, screen: true } })), [["leaveDeliverable"]]);
  assert.deepEqual(run("asks.next", ctxOf({ asks: { count: 2, first: { id: "ask_9", project: "prj_b" } } })), [["openAsk", "prj_b", "ask_9"]]);
  assert.deepEqual(run("asks.next", ctxOf()), [["openAsk", "prj_a", null]], "Inbox clear: the Inbox");
  // Always the hub's call (`threads.settle_idle`), whatever the copy counts: never the thread shown.
  assert.deepEqual(run("threads.settle-idle", ctxOf({ idle: ["thr_2", "thr_3"] })), [["settleIdle", "prj_a", ["thr_1"]]]);
  assert.deepEqual(run("threads.settle-idle", ctxOf()), [["settleIdle", "prj_a", ["thr_1"]]], "none seen idle: the hub still decides");
  assert.deepEqual(run("threads.settle-idle", ctxOf({ project: null, thread: null, screen: "needs" })), [["settleIdle", null, []]]);
  assert.deepEqual(run("theme.toggle", ctxOf({ shown: "dark" })), [["setTheme", "light"]]);
  assert.deepEqual(run("theme.system", ctxOf()), [["setTheme", "system"]]);
  assert.deepEqual(run("new", ctxOf({ project: null, thread: null })), [["newDiscussion", null]]);
  assert.deepEqual(run("settings", ctxOf()), [["openSettings", "prj_a"]]);
});

test("the registry: a command or a provider added from another screen (Wave N11's Review queue), and taken away again", () => {
  C.resetPaletteRegistry();
  let heard = 0;
  const stopHearing = C.onPaletteRegistryChange(() => heard++);
  const ran = [];
  const off = C.registerPaletteCommand({ id: "review.open", title: "Open Review queue", keywords: ["review"], run: () => ran.push("review") });
  const offP = C.registerPaletteCommandProvider("n11", (ctx) => (ctx.thread ? [{ id: "review.thread", title: "Review this thread", contextual: true, run: () => ran.push("thread") }] : []));
  C.registerPaletteCommandProvider("broken", () => {
    throw new Error("boom");
  });
  C.registerPaletteCommand({ id: "never", title: "Never", when: () => { throw new Error("boom"); }, run: () => {} });
  assert.equal(heard, 4);
  const list = byId(C.paletteCommands(ctxOf()));
  assert.ok(list.has("review.open") && list.has("review.thread"));
  assert.ok(!list.has("never"), "a when that throws offers nothing");
  assert.ok(!byId(C.paletteCommands(ctxOf({ thread: null }))).has("review.thread"), "made from the context each time");
  assert.equal(C.matchCommands([...list.values()], "review queue")[0].id, "review.open");
  assert.equal(C.matchCommands([...list.values()], "review")[0].id, "review.thread", "the name's start counts most");
  // A registered command takes a built-in's place by its id.
  const offSettings = C.registerPaletteCommand({ id: "settings", title: "Open Settings here", run: () => {} });
  assert.equal(byId(C.paletteCommands(ctxOf())).get("settings").title, "Open Settings here");
  offSettings();
  assert.equal(byId(C.paletteCommands(ctxOf())).get("settings").title, "Open Settings");
  off();
  offP();
  const after = byId(C.paletteCommands(ctxOf()));
  assert.ok(!after.has("review.open") && !after.has("review.thread"));
  stopHearing();
  C.resetPaletteRegistry();
  assert.match(commandsSrc, /export function registerPaletteCommandProvider\(id: string, provider: PaletteCommandProvider\): \(\) => void/);
  assert.match(commandsSrc, /export function registerPaletteCommand\(cmd: PaletteCommand\): \(\) => void/);
});

// The desktop app's main window has two models while its Menu Bar is on, and each adds Quick review under one id.
for (const [what, add] of [
  ["provider", (title) => C.registerPaletteCommandProvider("asks.quick-review", () => [{ id: "asks.quick-review", title, run: () => {} }])],
  ["command", (title) => C.registerPaletteCommand({ id: "asks.quick-review", title, run: () => {} })],
]) {
  test(`the registry: a ${what} added twice under one id is the latest's while it is there, then the earlier one's, in any order`, () => {
    C.resetPaletteRegistry();
    let heard = 0;
    const stopHearing = C.onPaletteRegistryChange(() => heard++);
    const told = () => heard - (heard = 0);
    const now = () => C.paletteCommands(ctxOf()).filter((c) => c.id === "asks.quick-review").map((c) => c.title);
    assert.deepEqual(now(), []);

    // The Menu Bar turned on and off, twice.
    const app = add("app");
    for (let i = 0; i < 2; i++) {
      const menuBar = add("menu bar");
      assert.deepEqual(now(), ["menu bar"], "offered once, by the latest");
      menuBar();
      assert.deepEqual(now(), ["app"], "the app's own again");
      told();
      menuBar();
      assert.deepEqual(now(), ["app"], "taken away twice takes nothing else with it");
      assert.equal(told(), 0, "and nobody is told");
    }

    // The earlier one goes first.
    const second = add("second");
    told();
    app();
    assert.deepEqual(now(), ["second"]);
    assert.equal(told(), 1);
    second();
    assert.deepEqual(now(), []);
    assert.equal(told(), 1);
    app();
    second();
    assert.equal(told(), 0);

    // From before a reset: what was added since stays.
    const stale = add("stale");
    C.resetPaletteRegistry();
    assert.deepEqual(now(), []);
    const fresh = add("fresh");
    told();
    stale();
    assert.deepEqual(now(), ["fresh"]);
    assert.equal(told(), 0);
    fresh();
    assert.deepEqual(now(), []);
    stopHearing();
    C.resetPaletteRegistry();
  });
}

test("the registry: the same provider or command added twice is two, each taken away by its own", () => {
  C.resetPaletteRegistry();
  const cmd = { id: "same", title: "Same", run: () => {} };
  const provider = () => [cmd];
  for (const add of [() => C.registerPaletteCommandProvider("same", provider), () => C.registerPaletteCommand(cmd)]) {
    const offered = () => byId(C.paletteCommands(ctxOf())).has("same");
    const first = add();
    const second = add();
    first();
    first();
    assert.equal(offered(), true, "the second still offers it");
    second();
    assert.equal(offered(), false);
  }
  C.resetPaletteRegistry();
});

test("Settle idle threads (P1-1) settles only listed threads nothing holds, in this place, never the thread shown", () => {
  const at = T0;
  const roles = { hive: new Set(["rol_hive"]), workspace: new Set(["rol_ws"]) };
  const base = { project: "prj_a", state: "warm", title: "t", "origin.kind": "member" };
  const picked = {
    ok: { ...base },
    movedIn: { ...base, role: "rol_ws" },
    current: { ...base },
    home: { ...base, project: undefined },
    other: { ...base, project: "prj_b" },
    archived: { ...base, state: "archived" },
    parked: { ...base, state: "parked" },
    snoozed: { ...base, snoozed_until: at + DAY },
    wokeUp: { ...base, state: "asleep", snoozed_until: at - DAY },
    unknownState: { ...base, state: "idle" },
    noState: { ...base, state: undefined },
    claimed: { ...base },
    pinned: { ...base, pinned: true },
    running: { ...base, state: "running" },
    turn: { ...base, turn: { id: "t" } },
    queuedState: { ...base, state: "queued" },
    queuedSend: { ...base, queued: [{ text: "x" }] },
    stuck: { ...base, "quiet.stuck_at": at },
    holds: { ...base, holds_work: true },
    helpers: { ...base, waits_on_helpers: ["thr_h"] },
    forever: { ...base, helper_wait_indefinite: true },
    jobWaiter: { ...base },
    wakeWaiter: { ...base },
    askedMember: { ...base },
    askedForHive: { ...base },
    drafted: { ...base },
    checkIn: { ...base, "origin.hidden": true },
    contact: { ...base, "assistant.contact_id": "ctc_1" },
    helper: { ...base, "parent.as": "helper" },
    routineRun: { ...base, "origin.kind": "routine" },
    task: { ...base, "origin.kind": "thread", role: "rol_task" },
    agentUnjoined: { ...base, "origin.kind": "thread", role: "rol_hive" },
  };
  const facts = {
    project: "prj_a",
    current: "current",
    roles,
    // The member's Ask and one raised for Hive (or held): both keep their thread.
    asked: new Set(["askedMember", "askedForHive"]),
    claimed: new Set(["claimed"]),
    jobThreads: new Set(["jobWaiter"]),
    wakeThreads: new Set(["wakeWaiter"]),
    drafted: (id) => id === "drafted",
    at,
  };
  assert.deepEqual(C.idleThreads(Object.keys(picked), picked, facts), ["ok", "movedIn", "wokeUp"]);
  assert.deepEqual(C.idleThreads(Object.keys(picked), picked, { ...facts, roles: undefined }), [], "nothing while the roles are still read");
  const home = { mine: { state: "asleep", "origin.kind": "member" }, channel: { state: "asleep", "origin.kind": "channel" }, theirs: { state: "asleep", "origin.kind": "member", project: "prj_a" } };
  assert.deepEqual(C.idleThreads(Object.keys(home), home, { ...facts, project: null, current: null }), ["mine"], "Home: never a channel chat");
});

// ---- the fields Search picks, the copy, the wiring -----------------------------------------------------------------

test("Search picks what the palette's commands read: the sidebar's grouping fields, queued sends, a contact's chat; each in a slim row", () => {
  const f = order.SEARCH_THREAD_FIELDS;
  assert.equal(new Set(f).size, f.length, "each once");
  const grouped = JSON.parse(read("shell/settle.tsx").match(/export const GROUPED_BY = (\[[^\]]*\]);/)[1]);
  for (const x of [...grouped, "queued", "assistant.contact_id"]) assert.ok(f.includes(x), x);
  for (const x of f) assert.ok(SLIM_THREAD.includes(x.split(".")[0]), `${x} is held in a slim row`);
  assert.deepEqual(order.KINDS.map((k) => k.name), ["All", "Discussions", "Threads", "Tasks", "Outcomes"], "the kinds unchanged");
});

test("copy floor: no mid-dot, no retired name, words not sentences in every command and token", () => {
  C.resetPaletteRegistry();
  const ctxs = [ctxOf(), ctxOf({ project: null, thread: null }), ctxOf({ theme: "light", shown: "light", asks: { count: 12, first: { id: "a", project: null } }, idle: ["x"] })];
  const words = new Set();
  for (const ctx of ctxs) for (const c of C.paletteCommands(ctx)) for (const w of [c.title, c.meta ?? ""]) words.add(w);
  for (const w of [...words, "Recent", "Actions", "Views", "Projects", "Here now", "Move thread to", "No match", "Find a project"]) {
    assert.doesNotMatch(w, /\u00b7/, w);
    assert.doesNotMatch(w, /\bNeeds you\b|Sidebar page|Agent discussions|\bNode\b|^\s*(Ink|Paper)\s*$/i, w);
    assert.doesNotMatch(w, /\.$/, `${w}: no sentence`);
  }
  for (const f of ["search/Search.tsx", "search/commands.ts", "search/frecency.ts", "search/search.css"]) assert.doesNotMatch(read(f), /\u00b7/, f);
  assert.doesNotMatch(css, /orange|#f[0-9a-f]{2}[0-9]{2}\b|rgb\(\s*2[0-5]\d\s*,\s*1[0-6]\d\s*,\s*\d{1,2}\s*\)/i, "no orange");
});

test("Search.tsx wiring: frecency kept out of Search's own file, visits recorded from the place, Recent and Actions on an empty open", () => {
  assert.doesNotMatch(search, /localStorage/, "the device's store is frecency.ts's alone");
  assert.match(read("search/frecency.ts"), /localStorage/);
  assert.match(search, /createEffect\(place, \(p\) => \{\s*const t = visitOf\(p\);\s*(?:\/\/[^\n]*\n\s*)*if \(t && member\(\)\) recordVisit\(\{ \.\.\.t, title: hits\.titleOf\(t\) \}, \{ member: member\(\) \}\);/, "never kept before the member is known");
  assert.match(search, /if \(member\(\)\) recordVisit\(\{ kind: "command", id: c\.id, project: null, title: c\.title \}, \{ member: member\(\) \}\);\s*(?:\/\/[^\n]*\n\s*)*if \(!c\.keepOpen\) \(setOpen\(false\), setQuery\(""\)\);\s*(?:\/\/[^\n]*\n\s*)*try \{\s*asJump\(\(\) => c\.run\(at, fx\)\);\s*\} catch \(err\) \{\s*console\.error\("palette command failed:", c\.id, err\);/);
  // Step 4b: fail closed until every safety list has answered and the roles are read; a live claim keeps its thread.
  assert.match(search, /const safetyLoaded = \[useListLoaded\(queuedJobSpec\), useListLoaded\(runningJobSpec\), useListLoaded\(wakeSpec\), useListLoaded\(askSpec\)\];/);
  assert.match(search, /const safetyReady = \(\) => safetyLoaded\.every\(\(l\) => l\(\) !== undefined\);/);
  assert.match(search, /idle: open\(\) && safetyReady\(\) && hits\.roles\(\) && status\(\)\?\.caughtUp \? idleThreads\(/, "a preview only once the copy has caught up");
  // The hub decides what is settled; the thread shown and those with a draft are left out.
  assert.match(search, /settleIdle: \(project, exclude\) => void settleIdleSaid\(project, \[\.\.\.exclude, \.\.\.draftedThreads\(\)\]\),/);
  const settleSrc = read("shell/settle.tsx");
  assert.match(settleSrc, /send\("threads\.settle_idle", \{ project, exclude: settleExclude\(exclude\) \}\)/, "only well-formed ids are sent");
  assert.match(settleSrc, /const about = settledFromHub\(hub, project, \(id\) => the\(\)\.row\("thread", id\) \?\? undefined\);/, "named and placed by the hub off the working set");
  // Recent forgets deleted outcomes and Views once both lists are read whole on a copy caught up.
  assert.match(search, /if \(!outcomesRead\.loaded\(\) \|\| !viewsRead\.loaded\(\) \|\| !status\(\)\?\.caughtUp\) return null;/);
  assert.match(search, /pruneFrecency\(\(e\) => \(e\.kind === "outcome" \? have\.outcomes\.has\(e\.id\) : e\.kind === "view" \? have\.views\.has\(/);
  assert.match(search, /claimed: hits\.claimedThreads\(\),/);
  assert.match(search, /if \(c && typeof c\.thread === "string" && \(!lease \|\| lease > at\)\) out\.add\(c\.thread\);/);
  // Step 4: Recent is the member's own; every close starts the next open afresh; Settle idle reads the sidebar's facts.
  assert.match(search, /const member = \(\) => status\(\)\?\.member \?\? null;/);
  assert.match(search, /frecencyEntries\(\{ member: member\(\) \}\)/);
  assert.match(search, /createEffect\(open, \(o\) => \{\s*if \(!o\) \{\s*setSub\(null\);\s*setQuery\(""\);/);
  assert.match(search, /roles: hits\.roles\(\), claimed: hits\.claimedThreads\(\), asked: askedThreads\(\), jobThreads: jobThreads\(\), wakeThreads: wakeThreads\(\)/);
  assert.match(search, /const wakeSpec = \(\): ListSpec \| null => \(open\(\) \? \{ kind: "wake", where: \{ state: "pending", "target\.kind": "thread" \} \} : null\);[\s\S]*usePicks\(wakeSpec, \["target\.thread"\]\)/);
  assert.match(search, /const askSpec = \(\): ListSpec \| null => \(open\(\) \? \{ kind: "ask", where: \{ state: "open" \} \} : null\);[\s\S]*usePicks\(askSpec, \["thread"\]\)/);
  assert.match(search, /theme: shownTheme\(\),/);
  // The next waiting Ask opens in its own project, read by the one rule Quick review counts by.
  assert.match(search, /\basks: nextWaitingAsk\(m\),/);
  assert.match(read("asks/reviewQueuePalette.ts"), /project: read\.projectOf\(first\) \|\| null/);
  // P2-3: an answer after the member moved on opens nothing and says nothing.
  assert.match(search, /\(l\) => \{\s*if \(!still\(\)\) return;/);
  assert.match(search, /\(\) => void \(still\(\) && toast\(/);
  assert.match(search, /<Fixed name="Recent" hits=\{recent\(\)\} \/>[\s\S]*<Actions list=\{actions\(\)\} \/>[\s\S]*<Fixed name="Go to" hits=\{goTo\(\)\} \/>[\s\S]*<Category g=\{g\(\)\} \/>[\s\S]*<Fixed name="Views" hits=\{views\(\)\} \/>[\s\S]*<Fixed name=\{t\(f\(\)\[0\]\)\} hits=\{f\(\)\[1\]\} \/>/, "Recent, Actions, Go to, the categories, Views, then Rules and Routines");
  assert.match(search, /if \(!open\(\) \|\| sub\(\) \|\| kind\(\) !== "all" \|\| query\(\)\.trim\(\)\) return \[\];/, "Recent only on an empty open of every kind");
  assert.match(search, /if \(!open\(\) \|\| sub\(\) \|\| kind\(\) !== "all"\) return \[\];/, "Actions only while every kind shows");
  assert.match(search, /frecencyKey\(x\) !== hereKey/, "never the place shown now");
  assert.match(search, /if \(out\.length >= 5\) break;/, "five at most");
});

test("Search.tsx wiring: Open Settings and Go to's Settings of the place shown are one row; Home's leads with a house; the place named", () => {
  // "sett": Open Settings (Actions) opens the place shown's Settings, so Go to drops that page while it is listed.
  assert.match(search, /const opensHere = actions\(\)\.some\(\(c\) => c\.id === "settings"\);/);
  assert.match(search, /const here = `settings-page:\$\{place\(\)\.project \?\? "home"\}`;/);
  assert.match(search, /return \[\.\.\.hits\.goTo\(\)\.filter\(\(h\) => !\(opensHere && h\.kind === "screen" && h\.id === here\)\), \.\.\.hits\.openTerminals\(\)\];/);
  assert.match(search, /\(\{ key: screenKey\(screen\), name: t\(name\), english: englishName\(name\), also: alsoFound\(screen\), screen \}\)/, "Go to's ids start with the screen's key");
  assert.deepEqual(goTo("sett", { here: PILL.id }).map((h) => h.id), [`settings-page:${PILL.id}`, "settings-page:home"], "Go to's ids, as the filter spells them");
  assert.match(search, /const screenKey = \(screen: Screen\): string => \(screen\.kind === "needs" && screen\.history \? "needs-history" : screen\.kind\);/, "Settings' key is its kind, as the filter spells it");
  // The Open Settings action and Go to's project Settings go to the same page.
  assert.match(search, /openSettings: \(project\) => go\(project \? settingsAt\("projects", project\) : settingsAt\(\)\),/);
  assert.match(search, /screen\.kind === "settings-page" \? go\(project \? settingsAt\("projects", project\) : settingsAt\(\)\)/);
  // Home's screen beside a project's leads with the house, so its name starts on the same edge: any hit of no project
  // does, unless its kind has a mark of its own (a Start's), which a Go to screen's has not.
  assert.match(search, /fallback=\{<Ic i=\{props\.icon \?\? "i-home"\} class="ic s pi rc-out" \/>\}/);
  assert.match(search, /icon=\{h\(\)\.kind === "start" \? "i-compose" : undefined\}/);
  // The place a command acts on, named for its token.
  assert.match(search, /placeName: p\.project \? str\(hits\.projects\(\)\.get\(p\.project\)\?\.name\) \|\| null : "Home",/);
});

test("search.css: the Search window anti-boxy, one flat panel 16px round, the field an inset capsule, no 1px ring or line", () => {
  assert.match(css, /\.bd \.app>\.srw \.pal\{border-radius:var\(--u-r-window,16px\);background:var\(--u-panel,var\(--panel\)\)\}/);
  assert.match(css, /\.bd \.app>\.srw \.pal>\.pcm>\.pf\{box-sizing:border-box;height:44px;margin:8px 8px 0;padding:0 8px;border:0;border-radius:var\(--u-r-pill,999px\);background:var\(--u-control,var\(--control\)\)\}/);
  assert.match(css, /\.sfr\{[^}]*border:0\}/, "the filter row draws no line");
  assert.doesNotMatch(css, /\.pf\.nilq\+\.sfr/, "no line over the filter row on an empty open, so the first letter typed moves nothing");
  // No 1px line on the window, its field or its filter row nor on the sub-mode's chip (a tone off its field).
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => ({ sel: sel.trim(), body }));
  for (const r of rules.filter((x) => /\.(pal|sfr|psub)\b|>\.pf\b/.test(x.sel))) assert.doesNotMatch(r.body, /border(-(top|bottom|left|right))?\s*:\s*1px/, `${r.sel} draws a 1px line`);
  // The window's border is app.css's alone (none at rest, a frame in forced colours): one set here, on a selector that
  // outranks it, would take the frame away in High Contrast.
  const windowRules = rules.map((r) => ({ ...r, sel: r.sel.replace(/\/\*[^]*?\*\//g, "").trim() })).filter((r) => r.sel.split(",").some((one) => /\.app>\.srw \.pal$/.test(one.trim())));
  assert.ok(windowRules.length >= 2, `the window's rules found: ${windowRules.map((r) => r.sel).join(" | ")}`);
  for (const r of windowRules) assert.doesNotMatch(r.body, /(^|;)\s*border(?!-radius)[\w-]*\s*:/, `${r.sel} sets the window's border`);
  // The project pick in the capsule sets the fill's colour only (never the shorthand that resets its clip, #42427).
  assert.match(css, /\.bd \.app>\.srw \.pal>\.pcm>\.pf \.spj-b\{background-color:transparent\}/);
  // Attach (`.srw.rfw`, over the window and not in `.app`) shares `.pal>.pcm>.pf`: every rule on it here is Search's own.
  for (const x of rules.filter((y) => /\.pal>\.pcm>\.pf\b/.test(y.sel))) for (const one of x.sel.replace(/\/\*[^]*?\*\//g, "").split(",")) assert.match(one, /\.app>\.srw \.pal/, `${one.trim()} reaches Attach's field`);
  // The open project list floats on the window: the floating tone, never the window's own.
  assert.match(css, /\.bd \.app>\.srw \.pal \.spj-l\{top:calc\(100% \+ 12px\);background:var\(--u-control,var\(--control\)\);/);
  // An Action's name first, its token cut to what is left.
  assert.match(css, /\.srw \.rr\.pa\{grid-template-columns:16px auto minmax\(0,1fr\)\}/);
});

test("Search.tsx wiring: Move thread to… inside the palette; Escape and the phone's Back leave it first", () => {
  assert.match(search, /if \(sub\(\)\) return void \(e\.preventDefault\(\), e\.stopPropagation\(\), leaveSub\(\)\);\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*setOpen\(false\);/);
  assert.match(search, /aria-label="Back" onClick=\{\(\) => \(sub\(\) \? leaveSub\(\) : setOpen\(false\)\)\}/);
  assert.match(search, /moveRows\(m\.projects\(\), ctx\(\)\.thread\?\.project \?\? null\)/);
  assert.match(search, /findMoveRows\(moveList\(\), query\(\)\)/);
  assert.match(search, /<span class="ra">Here now<\/span>/);
  assert.match(search, /<div class="rr pmh" role="option" aria-disabled="true" aria-selected="false">/);
  assert.match(search, /<CommandGroupLabel class="rgl">Projects<\/CommandGroupLabel>/, "never Places: the locked Place is another thing");
  assert.match(search, /<Show when=\{sub\(\) === "move" && moveShown\(\)\.length > 0\}>/, "no heading over No match");
  assert.match(search, /aria-label="Move thread to, back to Search"/, "the visible words begin the name (WCAG 2.5.3)");
  // The head's own move (`thread/MoveTo.tsx`'s `moveThreadSaid`), never a copy of it here.
  assert.doesNotMatch(search, /send\("thread\.move"/);
  assert.match(search, /import \{ moveThreadSaid \} from "\.\.\/thread\/MoveTo";/);
  assert.match(search, /moveThreadSaid\(\{ thread: t\.id, to: r, from, backTo: from \? from\.id : t\.project, title: t\.title \|\| undefined, follow: sc\.kind === "thread" && sc\.id === t\.id \}\);/);
  const moveTo = read("thread/MoveTo.tsx");
  assert.match(moveTo, /export function moveThreadSaid\(/);
  assert.match(moveTo, /if \(from\) actions\.push\(\{ label: t\("composer\.box\.undo"\), undo: true, run: \(\) => \(\(undone = true\), o\.onUndo\?\.\(\), moveBack\(thread, from, title, moved, to\.id\)\) \}\);/, "Undo moves it back, an Open where the screen went elsewhere");
  assert.match(moveTo, /const title = o\.title && !RAW_ID\.test\(o\.title\) \? o\.title : undefined;/, "never an id in the toast");
  assert.match(moveTo, /if \(showingThread\(to\.id, thread\)\) go\(threadIn\(o\.backTo, thread\), \{ replace: true \}\);/);
  assert.match(search, /const fx: PaletteEffects = \{ \.\.\.EFFECTS, moveThread: enterMove \};/);
  assert.match(search, /setOpen\(false\);\s*setSub\(null\);\s*setQuery\(""\);\s*(?:\/\/[^\n]*\n\s*)*const from = moveList\(\)\.find/, "a move picked: the next open starts empty");
  // The field stays the one SearchField, drawn twice (the desktop row and the phone's header).
  assert.equal(search.match(/<SearchField \/>/g)?.length, 2);
});

test("search.css: key caps and 44px rows to a finger; the chip a 44px press with a 28px face; tokens only", () => {
  assert.match(css, /@media \(any-hover:none\),\(pointer:coarse\)\{\s*\.srw \.rr>\.pam \.u-kbd\{display:none\}\s*\.srw \.res \.rr:not\(\.r2\)\{min-height:44px\}\s*(?:\/\*[^*]*\*\/\s*)?\.psub\{box-sizing:border-box;height:44px;min-width:44px;border-block:8px solid transparent;border-inline:0;border-radius:14px\/22px;background-clip:padding-box\}/, "the chip a 44px press with the 28px face (#42427)");
  assert.match(css, /\.srp \.pgh>\.pf>\.psub\{margin-inline:-4px 4px\}/, "the phone's chip 8px in from the field's start, as above and below");
  assert.match(css, /\.srp \.pgh>\.pf\{min-width:0\}/, "the phone's field keeps its inset with the chip in it");
  const added = css.slice(css.indexOf("/* The palette (Wave N10)"));
  assert.doesNotMatch(added, /#[0-9a-f]{3,8}\b|rgb\(/i, "colours from the tokens alone");
});

test("search.css: the pick's, the kinds' and the chip's states and the phone's set the fill's colour, never the shorthand that resets its clip (#42427)", () => {
  // A finger's press is 44px with its 28px face clipped to the padding box; a later `background:` on a state (hover,
  // checked) or the phone's chip resets `background-clip` to the border box and paints the 44px blob again.
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => ({ sel: sel.trim(), body }));
  const states = rules.filter((r) => /\.(spj-b|skd-k|psub)\b/.test(r.sel) && /:hover|\[aria-checked|\.srp/.test(r.sel));
  assert.ok(states.length >= 5, `the state rules found: ${states.map((r) => r.sel).join(" | ")}`);
  for (const r of states) assert.doesNotMatch(r.body, /(^|;)\s*background\s*:/, `${r.sel} sets the background shorthand`);
});

// ---- a project's screens carry its name (itm_01MAGW6SQFPFTK58T8QP0K4P76) --------------------------------------------

// Search.tsx's own list of screens and their keys, read from its source; where each is offered is `order.offered`.
const SCREENS = [...search.match(/const SCREENS: Array<\[ScreenName, Screen\]> = \[([\s\S]*?)\n\];/)[1].matchAll(/\["([^"]+)", \{ kind: "([^"]+)"(, history: true)? \}\]/g)].map(([, name, kind, history]) => ({ key: history ? `${kind}-history` : kind, name: englishWords().get(name), screen: { kind, ...(history ? { history: true } : {}) } }));

const PILL = { id: "prj_01PILL", name: "pill", archived: false };
const LINK = { id: "prj_01LINK", name: "Pill Link", archived: false };
const OLD = { id: "prj_01OLD", name: "Harbor", archived: true };

function goTo(words, { here = null, projects = [PILL, LINK, OLD], choice = { kind: "all" } } = {}) {
  return order.goToMatches(words, { screens: SCREENS, here, projects, within: (p) => order.inChoice(choice, p), offered: order.offered });
}
const names = (hits) => hits.map((h) => h.name);

test("a screen's name: a project's carries the project's, Home's is bare, and no id ever shows", () => {
  for (const name of ["Inbox", "Inbox history", "Routines", "Wiki", "Settings", "Files"]) {
    assert.equal(order.screenDisplayName(name, "pill"), `pill ${name}`);
    for (const none of [undefined, null, "", "   "]) assert.equal(order.screenDisplayName(name, none), name, "Home, or a project not held here");
  }
  assert.equal(order.screenDisplayName("Inbox", "  Pill Link "), "Pill Link Inbox", "trimmed at its ends, its own spaces kept");
});

test("Go to inside a project: its own screen by its name, then Home's, each once", () => {
  assert.deepEqual(goTo("inbox", { here: PILL.id }).map((h) => [h.id, h.name, h.project]), [
    [`needs:${PILL.id}`, "pill Inbox", PILL.id],
    ["needs:home", "Inbox", null],
    [`needs-history:${PILL.id}`, "pill Inbox history", PILL.id],
    ["needs-history:home", "Inbox history", null],
  ]);
  assert.deepEqual(names(goTo("sett", { here: PILL.id })), ["pill Settings", "Settings"]);
  assert.deepEqual(names(goTo("rout", { here: PILL.id })), ["pill Routines", "Routines"]);
  assert.deepEqual(names(goTo("wiki", { here: PILL.id })), ["pill Wiki"], "Home has no Wiki");
  assert.deepEqual(names(goTo("files", { here: PILL.id })), ["Files"], "Files belong to no project");
  assert.deepEqual(names(goTo("pill inbox", { here: PILL.id })), ["pill Inbox", "pill Inbox history"], "by the name its row shows, once");
  assert.deepEqual(names(goTo("inbox")), ["Inbox", "Inbox history"], "from Home, Home's alone");
});

test("Go to a project's screen from anywhere: its whole name, a space and the start of the screen's", () => {
  for (const words of ["pill inbox", "PILL Inb", "  pill   inbox "]) for (const here of [null, LINK.id]) assert.deepEqual(goTo(words, { here }).map((h) => [h.name, h.project]), [["pill Inbox", PILL.id], ["pill Inbox history", PILL.id]], words);
  assert.deepEqual(names(goTo("pill link wiki")), ["Pill Link Wiki"], "a name that starts with another's");
  assert.deepEqual(goTo("pill files"), [], "Files are Home's alone");
  assert.deepEqual(goTo("harbor inbox"), [], "never an archived project's");
  assert.deepEqual(names(goTo("harbor inbox", { here: OLD.id })), ["Harbor Inbox", "Harbor Inbox history"], "but the one shown, archived or not");
  assert.deepEqual(goTo("pill inbox", { choice: { kind: "home" } }), [], "never outside the project choice");
  assert.deepEqual(goTo("pill inbox", { choice: { kind: "project", id: LINK.id } }), []);
  assert.deepEqual(names(goTo("pill rout", { choice: { kind: "project", id: PILL.id } })), ["pill Routines"]);
});

test("a project's name alone lists none of its screens, on Home or inside it", () => {
  for (const here of [null, PILL.id]) for (const words of ["", "  ", "p", "pi", "pill", "pill ", "pill x", "pillinbox"]) assert.deepEqual(goTo(words, { here }), [], `${JSON.stringify(words)} from ${here}`);
});

test("Go to with a project not held here, or one with no name: the bare name, never its id", () => {
  assert.deepEqual(names(goTo("wiki", { here: "prj_01GONE" })), ["Wiki"]);
  assert.deepEqual(names(goTo("wiki", { here: PILL.id, projects: [{ ...PILL, name: "" }] })), ["Wiki"]);
  assert.deepEqual(goTo("prj_01pill inbox"), []);
  assert.doesNotMatch(JSON.stringify(names(goTo("inbox", { here: "prj_01GONE" }))), /prj_/);
});

test("the screens read from Search.tsx: all thirteen, Inbox history apart from the Inbox, each offered where it belongs", () => {
  assert.equal(SCREENS.length, 13, SCREENS.map((s) => s.name).join(", "));
  assert.equal(new Set(SCREENS.map((s) => s.key)).size, SCREENS.length, "a key each");
  assert.match(search, /const screenKey = \(screen: Screen\): string => \(screen\.kind === "needs" && screen\.history \? "needs-history" : screen\.kind\);/);
  const at = (project) => SCREENS.filter((s) => order.offered(s.screen, project)).map((s) => s.name);
  assert.deepEqual(SCREENS.map((s) => s.name).filter((n) => !at(null).includes(n)), ["Overview", "Wiki", "Roles", "Agent Activity"], "a project's own, never Home's");
  assert.deepEqual(SCREENS.map((s) => s.name).filter((n) => !at(PILL.id).includes(n)), ["Files", "Terminal"], "Home's alone");
});

test("the project's part of a name (`lead`) is what the name starts with; Home's and a nameless project's have none", () => {
  assert.deepEqual(goTo("inbox", { here: PILL.id }).map((h) => h.lead), ["pill", undefined, "pill", undefined]);
  const [spaced] = goTo("wiki", { here: PILL.id, projects: [{ ...PILL, name: "  Pill Link " }] });
  assert.deepEqual([spaced.lead, spaced.name, spaced.name.slice(spaced.lead.length)], ["Pill Link", "Pill Link Wiki", " Wiki"], "trimmed, the space kept with the screen's part");
  for (const projects of [[], [{ ...PILL, name: "" }], [{ ...PILL, name: "   " }]]) assert.deepEqual(goTo("wiki", { here: PILL.id, projects }).map((h) => [h.name, h.lead]), [["Wiki", undefined]]);
});

test("two projects of one name: the one shown comes first, whatever their order", () => {
  const twin = { id: "prj_01TWIN", name: "Pill", archived: false };
  for (const projects of [[PILL, twin], [twin, PILL]]) {
    for (const here of [PILL.id, twin.id]) assert.equal(goTo("pill rout", { here, projects })[0].project, here);
    assert.deepEqual(goTo("pill rout", { projects }).map((h) => h.project), projects.map((p) => p.id), "from Home, in the order given");
  }
});

test("a row short of room cuts the project's name, never the screen's; Home's screens lead with the house", () => {
  assert.match(search, /<span class="rn one">\s*<Show when=\{h\(\)\.lead\} fallback=\{h\(\)\.name\}>\s*\{\(lead\) => \(\s*<span class="rnp" dir="auto">\s*<span class="one">\{lead\(\)\}<\/span>\s*<span class="rnp-t">\{h\(\)\.name\.slice\(lead\(\)\.length\)\}<\/span>/);
  assert.match(css, /\.srw \.rnp\{display:inline-flex;max-width:100%;vertical-align:top\}\s*\.srw \.rnp>\.one\{flex:0 1 auto;min-width:0\}\s*\.srw \.rnp-t\{flex:none;white-space:pre\}/);
  assert.match(search, /icon=\{h\(\)\.kind === "start" \? "i-compose" : undefined\}/, "the clock is Inbox history's own icon");
  assert.match(css, /\.srw \.pic\.ltr\.pi\{background:color-mix\(in srgb,var\(--u-text\) 12%,transparent\);color:var\(--u-text\);font-size:10px;line-height:16px\}/);
  assert.match(css, /\.srw \.rr\[aria-selected=true\]>svg\.pi\{color:var\(--u-text\)\}/);
});

test("Search.tsx wiring: Recent and Go to name a screen through screenDisplayName, on one line", () => {
  assert.match(search, /const projectName = e\.project \? str\(projects\(\)\.get\(e\.project\)\?\.name\) : "";\s*return \{ \.\.\.base, name: screenDisplayName\(t\(baseName\), projectName\), lead: projectName\.trim\(\) \|\| undefined, second: undefined, project: e\.project, screen: true, go: openScreen\(screen, e\.project\) \};/, "read live, so a rename shows");
  assert.match(search, /const goTo = createMemo<Hit\[\]>\(\(\) => \{\s*if \(!q\(\)\) return \[\];\s*return goToMatches\(q\(\), \{[\s\S]*?here: place\(\)\.project,[\s\S]*?archived: p\.state === "archived"[\s\S]*?within,\s*offered,\s*\}\)\.map\(\(\{ id, name, lead, project, screen \}\) => \(\{ kind: "screen", id, name, lead, second: undefined, project, screen: true, go: openScreen\(screen, project\) \}\)\)/);
  assert.match(search, /<CommandItem\s[^>]*label=\{h\(\)\.name\}\n/, "the row's label is the name shown");
  assert.match(search, /<Show when=\{h\(\)\.project && !h\(\)\.screen && h\(\)\.kind !== "start"\}>/, "a reader never hears the project twice");
});

test("a capsule project's icon, an empty span named .cap, is never hidden for being empty nor styled as a caption", () => {
  assert.match(read("ui.tsx"), /<span class=\{`pic cap\$\{extra\(\)\}`\} style=\{capsuleArt\(capsule\(\)!\)\} aria-hidden="true" \/>/, "a capsule is drawn by its background alone");
  for (const name of readdirSync(SRC, { recursive: true }).filter((n) => n.endsWith(".css"))) {
    const sheet = read(name).replace(/\/\*[\s\S]*?\*\//g, "");
    assert.doesNotMatch(sheet, /\.(?:pi|pic|cap)(?:\.[\w-]+)*:empty/, `${name} hides an empty mark (drawn: search-project-icon.test.mjs)`);
    // The boards' captions were .cap too: their padding, margin and 70% ink fell on every capsule under them.
    assert.doesNotMatch(sheet, /(?<!\.pic)\.cap(?![\w-])/, `${name} styles .cap: say .pic.cap for a capsule, and name anything else otherwise`);
  }
});

// ---- in Chinese --------------------------------------------------------------------------------------------------

/** The palette's rules as they are in `locale`, its words those of the catalogs as written. */
async function inChinese(locale) {
  const words = {};
  for (const ns of ["common", "search", "panels"]) words[ns] = (await load(`i18n/catalogs/${locale}/${ns}`))[ns];
  const [commands, rules, starts, current] = await loadMany(["search/commands", "search/order", "search/starts", "i18n/current"], {
    "@pill/sync": 'import { THREADS_PAGE_QUERY_MAX } from "../../../sync/src/frames";',
    "./catalogs": `const wordsOf = (at, namespace) => (at === "en" ? undefined : (${JSON.stringify(words)})[namespace]);`,
    "../platform/shareHandoff": "const giveSharedWords = () => false;",
    "../deliverables/threadBrief": "const seedNewDraft = () => {};",
  });
  current.localeReadBy(() => locale);
  return { words, commands, rules, starts };
}

for (const [locale, said] of [
  ["zh-CN", { settings: "设置", open: "打开设置", settle: ["归档", "归档空闲会话"], inbox: "收件", home: "官网" }],
  ["zh-TW", { settings: "設定", open: "開啟設定", settle: ["封存", "封存閒置的對話串"], inbox: "收件", home: "官網" }],
]) {
  test(`${locale}: a command is found by its name and words in the language shown, and by the English ones all the same`, async () => {
    const { commands: Z } = await inChinese(locale);
    const list = Z.paletteCommands(ctxOf());
    assert.equal(byId(list).get("settings").title, said.open);
    for (const q of [said.settings, said.open, "settings", "Open Settings", "sett", "preferences"]) assert.equal(Z.matchCommands(list, q)[0]?.id, "settings", q);
    for (const q of ["theme", "dark"]) assert.ok(Z.matchCommands(list, q).some((c) => c.id === "theme.dark"), q);
    // A bulk one by a word that asks for it, whole, in either; never by the start of one, nor by its name.
    for (const q of ["settle", "idle", said.settle[0]]) assert.ok(Z.matchCommands(list, q).some((c) => c.id === "threads.settle-idle"), q);
    for (const q of ["settl", said.settle[0][0], said.settle[1]]) assert.ok(!Z.matchCommands(list, q).some((c) => c.id === "threads.settle-idle"), q);
    // The English order is what it is in English, whatever is shown.
    for (const q of ["new", "open", "theme", "back", "thread", "deliverable", "ask"]) assert.equal(Z.matchCommands(list, q)[0]?.id, C.matchCommands(C.paletteCommands(ctxOf()), q)[0]?.id, q);
  });

  test(`${locale}: Go to finds a screen by either name, and a project's with no space before a Chinese one`, async () => {
    const { words, rules: R } = await inChinese(locale);
    const chinese = Object.fromEntries([...englishWords()].flatMap(([key, english]) => (key.startsWith("common.") || key === "panels.search.inboxHistory" ? [[english, words[key.split(".")[0]][key.slice(key.indexOf(".") + 1)]]] : [])));
    const screens = SCREENS.map((s) => ({ ...s, name: chinese[s.name], english: s.name }));
    const site = { id: "prj_01SITE", name: said.home, archived: false };
    const to = (q, here = null) => R.goToMatches(q, { screens, here, projects: [PILL, site], within: () => true, offered: R.offered });
    for (const q of [said.settings, "settings", "Sett"]) assert.deepEqual(to(q).map((h) => [h.id, h.name]), [["settings-page:home", said.settings]], q);
    assert.deepEqual(to(`pill ${said.inbox}`).map((h) => h.id), [`needs:${PILL.id}`, `needs-history:${PILL.id}`]);
    assert.equal(to(`pill${said.inbox}`)[0].name, `pill ${words.common.inbox}`, "a space beside a Latin name");
    for (const q of [`${said.home}${said.inbox}`, `${said.home} ${said.inbox}`, `${said.home} inbox`]) assert.equal(to(q)[0]?.name, `${said.home}${words.common.inbox}`, `${q}: none beside a Chinese one`);
    assert.deepEqual(to(said.home), [], "its name alone lists none");
  });
}

