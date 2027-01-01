// A thread's files (thread/DeliverableCard.tsx `useThreadDeliverables`) are read by the thread id as the hub parses it
// (Thread.tsx `tid`): a malformed route id (a hand-typed or made-up link) asks the hub nothing, on open, when a turn
// settles or on the reread alike, since `deliverables.list` with an id the hub cannot parse is only ever refused.

import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const J = JSON.stringify;
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const { isThreadId } = await load("ids");
// The hub's lines as `sync.ts` counts them: one more each time a line opens.
const [link, setLink] = solid.createSignal(0, { ownedWrite: true });
globalThis.__dlcTidLink = link;
const lineOpens = () => setLink((n) => n + 1);

// Each `deliverables.list` asked, as the hub would get it.
const calls = (globalThis.__dlcTidCalls = []);
// The deliverables said changed (`deliverableBus.ts`), and what the hub lists where a test says so.
const said = (globalThis.__dlcTidSaid = []);
const { useThreadDeliverables } = await load("thread/DeliverableCard", {
  "solid-js": `import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from ${J(SOLID)};`,
  "../sync": "const link = () => globalThis.__dlcTidLink();",
  "../route": "const go = () => {}, phone = () => false, place = () => ({ project: null });",
  "../deliverables/hubBridge":
    "const listDeliverables = (args) => (globalThis.__dlcTidCalls.push(args), globalThis.__dlcTidAnswer?.() ?? Promise.resolve({ deliverables: globalThis.__dlcTidFiles ?? [{ id: `dlv-${args.thread}` }], more: false })), notifyDeliverableChanged = (id) => void globalThis.__dlcTidSaid.push(id), getDeliverable = () => Promise.reject(new Error(\"none\"));",
  "../deliverables/DeliverableView": "const DeliverableView = () => null;",
  "../deliverables/viewport": "const useNearViewport = () => () => true;",
  "./besideStore": "const besideOf = () => null, openBeside = () => {}, sameTarget = () => false;",
  "../ui": "const Ic = () => null;",
  "../deliverables/release/releaseTypes": "const isReleaseDeliverable = () => false;",
  "../deliverables/pullRequest/prFeature": "const prCardHidden = () => false;",
  "./deliverablePlacement": "const keepRecords = (was, got) => got;",
  "../files/desktopNative": "const isLocalAbsolutePath = () => false, localNodeOr = (n, h) => h, mintedStage = (f) => f, useNativeFileDrag = () => ({ available: false, down: () => {}, staging: () => null, bind: () => {} });",
  "./thisComputer": "const useThisComputer = () => () => false;",
  "../shell/popout": "const canOpenNewWindow = () => false, capturePopoutClicks = () => {}, deliverablePopoutTarget = () => null, openInNewWindow = () => {}, takePopoutClick = () => false;",
  "../deliverables/DeliverableSignatureBadge": "const SignatureToken = () => null, useSignature = () => () => null;",
});

const GOOD = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const OTHER = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const REREAD_MS = 20_000;
/** The least time between two reads a settle asks for (`spacedReads.ts`). */
const GAP_MS = 1_000;
// The real one, whatever a test mocks.
const wait = setTimeout;
const tick = () => new Promise((r) => wait(r, 0));
async function settle(n = 4) {
  for (let i = 0; i < n; i++) {
    solid.flush();
    await tick();
  }
}

/** The hook as Thread.tsx calls it: by `tid`, the route's id or null. */
function mount(route) {
  const [raw, setRaw] = solid.createSignal(route, { ownedWrite: true });
  const [moved, setMoved] = solid.createSignal(0, { ownedWrite: true });
  const tid = () => (isThreadId(raw()) ? raw() : null);
  let files;
  const dispose = solid.createRoot((d) => {
    files = useThreadDeliverables(tid, () => moved());
    return d;
  });
  return { files, setRaw, settleMoved: () => setMoved((n) => n + 1), dispose };
}

test("a malformed route id asks the hub for no files: not on open, a settle, nor the reread", async () => {
  mock.timers.enable({ apis: ["setInterval"] });
  try {
    calls.length = 0;
    const m = mount("thr_not-a-real-id");
    await settle();
    assert.deepEqual(calls, [], "on open");
    m.settleMoved();
    await settle();
    assert.deepEqual(calls, [], "a turn settled");
    mock.timers.tick(REREAD_MS);
    await settle();
    assert.deepEqual(calls, [], "the reread");
    assert.deepEqual(m.files.list(), []);
    m.dispose();
  } finally {
    mock.timers.reset();
  }
});

test("a thread id the hub parses is read as before; one changed to a malformed id is let go of and not asked", async () => {
  mock.timers.enable({ apis: ["setInterval"] });
  try {
    calls.length = 0;
    const m = mount(GOOD);
    await settle();
    assert.deepEqual(calls, [{ thread: GOOD, limit: 50 }], "on open");
    assert.deepEqual(m.files.list().map((d) => d.id), [`dlv-${GOOD}`]);
    mock.timers.tick(REREAD_MS);
    await settle();
    assert.equal(calls.length, 2, "the reread");
    m.setRaw("not-a-thread");
    await settle();
    assert.equal(calls.length, 2, "nothing asked for the malformed id");
    assert.deepEqual(m.files.list(), [], "the last thread's files let go of");
    m.settleMoved();
    mock.timers.tick(REREAD_MS);
    await settle();
    assert.equal(calls.length, 2, "nor on a settle or the reread");
    m.dispose();
  } finally {
    mock.timers.reset();
  }
});

test("while the page is hidden no reread is kept; shown again, the files are read at once and the reread runs, until the thread closes", async () => {
  const page = Object.assign(new EventTarget(), { visibilityState: "visible" });
  const see = (state) => ((page.visibilityState = state), page.dispatchEvent(new Event("visibilitychange")));
  const had = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "document", { configurable: true, value: page });
  mock.timers.enable({ apis: ["setInterval"] });
  try {
    calls.length = 0;
    const m = mount(GOOD);
    await settle();
    mock.timers.tick(REREAD_MS);
    await settle();
    assert.equal(calls.length, 2, "on open, then the reread");
    see("hidden");
    mock.timers.tick(3 * REREAD_MS);
    await settle();
    assert.equal(calls.length, 2, "nothing while hidden");
    see("visible");
    await settle();
    assert.equal(calls.length, 3, "at once when shown");
    see("visible");
    await settle();
    assert.equal(calls.length, 3, "said again while shown: nothing more");
    mock.timers.tick(REREAD_MS);
    await settle();
    assert.equal(calls.length, 4, "one reread, never two");
    m.dispose();
    see("hidden");
    see("visible");
    mock.timers.tick(REREAD_MS);
    await settle();
    assert.equal(calls.length, 4, "nothing once the thread closed");
  } finally {
    mock.timers.reset();
    if (had) Object.defineProperty(globalThis, "document", had);
    else delete globalThis.document;
  }
});

/** Runs `body` on a page of its own visibility, with the timers mocked and the reread's live ones counted. */
async function onPage(visibilityState, body) {
  const page = Object.assign(new EventTarget(), { visibilityState });
  const had = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "document", { configurable: true, value: page });
  mock.timers.enable({ apis: ["setInterval"] });
  const live = new Set();
  const { setInterval: start, clearInterval: stop } = globalThis;
  globalThis.setInterval = (fn, ms, ...rest) => {
    const t = start(fn, ms, ...rest);
    if (ms === REREAD_MS) live.add(t);
    return t;
  };
  globalThis.clearInterval = (t) => (live.delete(t), stop(t));
  try {
    calls.length = 0;
    await body({ page, timers: () => live.size, see: (state) => ((page.visibilityState = state), page.dispatchEvent(new Event("visibilitychange"))) });
  } finally {
    globalThis.setInterval = start;
    globalThis.clearInterval = stop;
    mock.timers.reset();
    if (had) Object.defineProperty(globalThis, "document", had);
    else delete globalThis.document;
  }
}

test("a thread opened while the page is hidden keeps no reread; shown, its files are read at once and one reread runs", () =>
  onPage("hidden", async ({ timers, see }) => {
    const m = mount(GOOD);
    await settle();
    assert.equal(timers(), 0, "no timer while hidden");
    assert.equal(calls.length, 1, "read on open");
    mock.timers.tick(3 * REREAD_MS);
    await settle();
    assert.equal(calls.length, 1, "no reread while hidden");
    see("visible");
    assert.equal(timers(), 1, "one timer when shown");
    await settle();
    assert.equal(calls.length, 2, "read at once when shown");
    mock.timers.tick(REREAD_MS);
    await settle();
    assert.equal(calls.length, 3, "then one reread");
    m.dispose();
    assert.equal(timers(), 0, "none once the thread closed");
  }));

test("a line that opens starts the reread the page never said it could: one timer while seen, none while hidden", () =>
  onPage("hidden", async ({ page, timers }) => {
    const m = mount(GOOD);
    await settle();
    lineOpens();
    await settle();
    assert.equal(calls.length, 2, "read again on the new line");
    assert.equal(timers(), 0, "still no timer while hidden");
    // The web view is back but never says `visibilitychange`.
    page.visibilityState = "visible";
    lineOpens();
    await settle();
    assert.equal(calls.length, 3, "read on the line that opened");
    assert.equal(timers(), 1, "the reread runs again");
    mock.timers.tick(REREAD_MS / 2);
    lineOpens();
    await settle();
    assert.equal(calls.length, 4, "read on another line");
    assert.equal(timers(), 1, "never a second timer");
    mock.timers.tick(REREAD_MS / 2);
    await settle();
    assert.equal(calls.length, 5, "the running timer kept its time, and fired once");
    // Hidden, and never said either: the next line lets the timer go.
    page.visibilityState = "hidden";
    lineOpens();
    await settle();
    assert.equal(timers(), 0, "let go of while hidden");
    page.visibilityState = "visible";
    m.setRaw(OTHER);
    await settle();
    assert.equal(timers(), 1, "another thread opened: one timer");
    m.dispose();
    lineOpens();
    await settle();
    assert.equal(timers(), 0, "none once the thread closed");
  }));

test("with no thread (the stepper unsaid) no timer and no listener are kept; given one, both are, until it is gone", async () => {
  const page = Object.assign(new EventTarget(), { visibilityState: "visible", heard: 0 });
  const [add, remove] = [page.addEventListener.bind(page), page.removeEventListener.bind(page)];
  page.addEventListener = (...a) => (page.heard++, add(...a));
  page.removeEventListener = (...a) => (page.heard--, remove(...a));
  const had = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "document", { configurable: true, value: page });
  const timers = new Set();
  const [set, clear] = [globalThis.setInterval, globalThis.clearInterval];
  globalThis.setInterval = (...a) => { const t = set(...a); timers.add(t); return t; };
  globalThis.clearInterval = (t) => (timers.delete(t), clear(t));
  try {
    calls.length = 0;
    const m = mount("no thread");
    await settle();
    assert.deepEqual([timers.size, page.heard, calls.length], [0, 0, 0], "nothing kept, nothing asked");
    lineOpens();
    await settle();
    assert.deepEqual([timers.size, page.heard, calls.length], [0, 0, 0], "nor by a line that opens");
    m.setRaw(GOOD);
    await settle();
    assert.deepEqual([timers.size, page.heard, calls.length], [1, 1, 1], "a thread: its reread and its listener");
    m.setRaw(GOOD.replace(/V$/, "W"));
    await settle();
    assert.deepEqual([timers.size, page.heard, calls.length], [1, 1, 2], "another: read, one of each still");
    m.setRaw("no thread");
    await settle();
    assert.deepEqual([timers.size, page.heard], [0, 0], "none again: both let go of");
    m.setRaw(GOOD);
    await settle();
    m.dispose();
    assert.deepEqual([timers.size, page.heard], [0, 0], "and as it closes");
  } finally {
    for (const t of timers) clear(t);
    globalThis.setInterval = set;
    globalThis.clearInterval = clear;
    if (had) Object.defineProperty(globalThis, "document", had);
    else delete globalThis.document;
  }
});

test("a list handed on from another page of the thread stands until this one's own read lands", async () => {
  mock.timers.enable({ apis: ["setInterval"] });
  try {
    const seed = { list: [{ id: "one" }, { id: "two" }], more: true, of: GOOD };
    let files;
    const dispose = solid.createRoot((d) => {
      files = useThreadDeliverables(() => GOOD, () => null, seed);
      return d;
    });
    assert.deepEqual([files.list(), files.more(), files.of()], [seed.list, true, GOOD], "at once");
    await settle();
    assert.deepEqual([files.list().map((d) => d.id), files.more(), files.of()], [[`dlv-${GOOD}`], false, GOOD], "then its own");
    dispose();
  } finally {
    mock.timers.reset();
  }
});

test("a thread opened again draws the files this page last read of it, then reads them again", async () => {
  mock.timers.enable({ apis: ["setInterval"] });
  try {
    const id = "thr_01ARZ3NDEKTSV4RRFFQ69G5FB1";
    const first = mount(id);
    assert.deepEqual([first.files.list(), first.files.of()], [[], null], "never read: nothing yet");
    await settle();
    first.dispose();
    calls.length = 0;
    const again = mount(id);
    assert.deepEqual([again.files.list().map((d) => d.id), again.files.of()], [[`dlv-${id}`], id], "at once, before anything is asked");
    await settle();
    assert.equal(calls.length, 1, "and read again all the same");
    again.setRaw("no thread");
    await settle();
    assert.deepEqual([again.files.list(), again.files.of()], [[], null], "never another's");
    again.dispose();
  } finally {
    mock.timers.reset();
  }
});

test("a pane kept out of sight reads no files and keeps no timer; back on screen it reads them once", () =>
  onPage("visible", async ({ timers, see }) => {
    const [away, setAway] = solid.createSignal(false, { ownedWrite: true });
    const [moved, setMoved] = solid.createSignal(0, { ownedWrite: true });
    const dispose = solid.createRoot((d) => (useThreadDeliverables(() => GOOD, () => moved(), undefined, away), d));
    await settle();
    assert.deepEqual([calls.length, timers()], [1, 1], "on screen: read, and its reread waits");
    setAway(true);
    await settle();
    assert.equal(timers(), 0, "no timer out of sight");
    setMoved(1);
    lineOpens();
    see("hidden");
    see("visible");
    mock.timers.tick(3 * REREAD_MS);
    await settle();
    assert.deepEqual([calls.length, timers()], [1, 0], "whatever moves meanwhile");
    setAway(false);
    await settle();
    assert.deepEqual([calls.length, timers()], [2, 1], "read once as it is back, its reread waiting again");
    dispose();
    assert.equal(timers(), 0);
  }));

test("a promoted working asset, new to the list, says its parent changed once; a first read says nothing (#37772 M1)", async () => {
  const file = (id, more = {}) => ({ id, rev: 1, revision_count: 1, ...more });
  const film = file("del_film");
  const stem = file("del_stem", { parent_deliverable: "del_film" });
  mock.timers.enable({ apis: ["setInterval", "setTimeout"] });
  try {
    said.length = 0;
    globalThis.__dlcTidFiles = [film, stem];
    const opened = mount(GOOD);
    await settle();
    assert.deepEqual(said, [], "opened after the promote: nothing just changed");
    opened.dispose();

    globalThis.__dlcTidFiles = [film];
    const m = mount(GOOD);
    await settle();
    // `deliverable_promote` returned: the hub lists the stem, and `settle` moves.
    globalThis.__dlcTidFiles = [film, stem, file("del_take", { parent_deliverable: "del_film" }), file("del_notes")];
    m.settleMoved();
    await settle();
    assert.deepEqual(said, ["del_film"], "its parent, once for both; a new file with none says nothing");
    mock.timers.tick(GAP_MS);
    calls.length = 0;
    m.settleMoved();
    await settle();
    assert.equal(calls.length, 1, "read again");
    assert.deepEqual(said, ["del_film"], "and not again");
    globalThis.__dlcTidFiles = [film, stem, file("del_raw", { parent_deliverable: "del_other", role: "working_asset" })];
    mock.timers.tick(GAP_MS);
    m.settleMoved();
    await settle();
    assert.equal(calls.length, 2, "and again");
    assert.deepEqual(said, ["del_film"], "a working asset still one is not promoted");
    m.dispose();
  } finally {
    mock.timers.reset();
    delete globalThis.__dlcTidFiles;
  }
});

test("a hub slow to answer has every answer drawn while the steps go on, none older than what is drawn (#105746)", async () => {
  mock.timers.enable({ apis: ["setInterval", "setTimeout"] });
  const held = [];
  globalThis.__dlcTidAnswer = () => new Promise((ok) => held.push(ok));
  const answer = async (n) => (held[n - 1]({ deliverables: [{ id: `dlv-${n}`, rev: 1 }], more: false }), await settle());
  const after = async (ms) => (mock.timers.tick(ms), await settle());
  const m = mount("thr_01ARZ3NDEKTSV4RRFFQ69G5FB3");
  const shown = () => m.files.list()[0]?.id;
  const step = async () => (m.settleMoved(), await settle());
  try {
    await settle();
    await answer(1);
    await step();
    await step();
    await after(10_000);
    assert.equal(held.length, 3, "the second is let go of, and the step behind it read");
    await after(2_000);
    await answer(2);
    assert.equal(shown(), "dlv-2", "its answer after twelve seconds is drawn, though the third is out");
    await step();
    await after(8_000);
    assert.ok(held.length >= 4);
    const last = held.length;
    await answer(last);
    assert.equal(shown(), `dlv-${last}`);
    await answer(3);
    assert.equal(shown(), `dlv-${last}`, "one older than what is drawn is not");

    await after(1_000);
    await step();
    const before = held.length;
    assert.ok(before > last);
    lineOpens();
    await settle();
    assert.equal(held.length, before + 1, "another line reads again");
    await answer(before);
    assert.equal(shown(), `dlv-${last}`, "nor one asked for on the line before");
    await answer(before + 1);
    assert.equal(shown(), `dlv-${before + 1}`);

    await after(1_000);
    await step();
    const first = held.length;
    assert.equal(first, before + 2);
    m.setRaw(OTHER);
    await settle();
    m.setRaw("thr_01ARZ3NDEKTSV4RRFFQ69G5FB3");
    await settle();
    await answer(first);
    assert.equal(shown(), `dlv-${before + 1}`, "nor one from before another thread was opened");
  } finally {
    m.dispose();
    mock.timers.reset();
    delete globalThis.__dlcTidAnswer;
  }
});

test("a script's quick steps read its files once a second at most, each answer drawn, and the last step always (#105424)", async () => {
  mock.timers.enable({ apis: ["setInterval", "setTimeout"] });
  // The hub answers a read 400 ms after it is asked, with a file for every step there was by then.
  let steps = 0;
  const [moved, setMoved] = solid.createSignal(0, { ownedWrite: true });
  const [away, setAway] = solid.createSignal(false, { ownedWrite: true });
  const step = () => (steps++, setMoved(steps));
  const after = async (ms) => (mock.timers.tick(ms), await settle());
  globalThis.__dlcTidAnswer = () => {
    const deliverables = Array.from({ length: steps }, (_, i) => ({ id: `dlv-${i}`, rev: 1 }));
    return new Promise((ok) => setTimeout(ok, 400, { deliverables, more: false }));
  };
  try {
    calls.length = 0;
    let files;
    const dispose = solid.createRoot((d) => ((files = useThreadDeliverables(() => "thr_01ARZ3NDEKTSV4RRFFQ69G5FB2", () => moved(), undefined, away)), d));
    await settle();
    await after(400);
    assert.equal(calls.length, 1, "on open");
    step();
    await settle();
    assert.equal(calls.length, 2, "the first step is read at once");
    // 5 s of a step every 100 ms, none of them a pause the old reads could land in.
    const drawn = new Set();
    for (let i = 0; i < 50; i++) {
      await after(100);
      drawn.add(files.list().length);
      step();
      await settle();
    }
    assert.ok(calls.length >= 6 && calls.length <= 8, `once a second, not once a step: ${calls.length}`);
    assert.ok(drawn.size >= 5, `its files are drawn as it goes: ${[...drawn]}`);
    await after(1_000);
    await after(400);
    assert.equal(files.list().length, steps, "the last step's file is there");
    const all = calls.length;
    await after(5_000);
    assert.equal(calls.length, all, "nothing more once the steps stop");

    // Out of sight with a step waiting: it is not read until the pane is back, and once then.
    step();
    await settle();
    await after(400);
    step();
    await settle();
    assert.equal(calls.length, all + 1, "one read, and one that waits");
    setAway(true);
    await settle();
    await after(5_000);
    assert.equal(calls.length, all + 1, "nothing out of sight");
    setAway(false);
    await settle();
    await after(5_000);
    assert.deepEqual([calls.length, files.list().length], [all + 2, steps], "read once as it is back");

    step();
    await settle();
    step();
    await settle();
    dispose();
    await after(5_000);
    assert.equal(calls.length, all + 3, "nothing waits once the thread closed");
  } finally {
    mock.timers.reset();
    delete globalThis.__dlcTidAnswer;
  }
});

test("Thread.tsx reads its files by the parsed id, as it reads its children", () => {
  const src = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/thread/Thread.tsx"), "utf8");
  assert.match(src, /const tid = \(\) => \(isThreadId\(props\.id\) \? props\.id : null\);/);
  assert.match(src, /useThreadDeliverables\(\s*tid,/);
  assert.match(src, /useChildThreadsLoaded\(\s*tid,/);
});
