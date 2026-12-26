// Going up by a crumb (wiki ux/structured-breadcrumbs, "What a press does"; `shell/breadcrumbs.ts` `climb`, `route.ts`),
// over a browser's history stood in for: the stack each press leaves, what each entry was opened under (`Under`) through
// Back, Forward, a reload and the 200-entry cap, a phone's roots, leave guards that say no or answer late, and a file open
// in place with unsaved work, asked about once whichever way its screen is left.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

const listeners = {};
let stack = [{ state: null, url: "#/" }];
let at = 0;
let phoneWide = false;
/** `history.go` lands in a later task, as a browser lands it. */
let late = false;
globalThis.location = { hash: "#/" };
const moveTo = (i) => {
  const was = location.hash;
  at = Math.max(0, Math.min(stack.length - 1, i));
  location.hash = stack[at].url;
  for (const f of listeners.popstate ?? []) f();
  if (location.hash !== was) for (const f of listeners.hashchange ?? []) f();
};
const step = (n) => (late ? void setTimeout(() => moveTo(at + n), 0) : moveTo(at + n));
globalThis.history = {
  get state() {
    return stack[at].state;
  },
  get length() {
    return stack.length;
  },
  pushState: (s, _t, url) => {
    stack.splice(at + 1, Infinity, { state: structuredClone(s), url });
    at = stack.length - 1;
    location.hash = url;
  },
  replaceState: (s, _t, url) => {
    stack[at] = { state: structuredClone(s), url };
    location.hash = url;
  },
  go: step,
};
const kept = new Map();
globalThis.sessionStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)) };
globalThis.window = { matchMedia: (q) => ({ matches: phoneWide && /max-width/.test(String(q)), addEventListener() {} }), addEventListener: (type, f) => (listeners[type] ??= []).push(f) };

/** The device's copy: rows by `kind id`; nothing for the rest. */
const rows = {};
globalThis.__copy = { view() {}, row: (kind, id) => rows[`${kind} ${id}`] ?? null, list: () => [] };
const STUBS = {
  "./sync": "const the = () => globalThis.__copy, warm = () => {};",
  "../sync": "const the = () => globalThis.__copy;",
};
const { flush } = await import(import.meta.resolve("solid-js"));

const MODULES = ["route", "shell/breadcrumbs", "deliverables/inPlaceLeave", "shell/shownPlace", "asks/openAsk"];
/** The app's modules loaded afresh; `reload`: over the history and the storage as they stand, as a reload does. */
async function app(hash, opts = {}) {
  for (const k of Object.keys(listeners)) delete listeners[k];
  phoneWide = !!opts.phone;
  late = !!opts.late;
  if (!opts.reload) {
    kept.clear();
    stack = [{ state: null, url: hash }];
    at = 0;
    location.hash = hash;
  }
  const [R, B, G, S, A] = await loadMany(MODULES, STUBS);
  return { R, B, G, S, A };
}
const P = (project, screen) => ({ project, screen });
const X = "prj_x";
const LIST = P(X, { kind: "none" });
const thr = (id, more = {}) => P(X, { kind: "thread", id, ...more });
const ask = (id, project = null) => P(project, { kind: "needs", ask: id });
const file = (id) => P(X, { kind: "deliverable", id });
const INBOX = P(null, { kind: "needs" });

for (const [id, parent] of [["a"], ["b", "a"], ["c", "b"], ["b2", "a"], ["x"]]) rows[`thread ${id}`] = { id, title: id.toUpperCase(), project: X, ...(parent ? { parent: { thread: parent } } : {}) };
rows["ask k"] = { id: "k", title: "Sign-off", thread: "c", state: "open" };
rows["ask k2"] = { id: "k2", title: "Next", thread: "c", state: "open" };

const R_ = (m, p) => m.R.hashOf(p);
const urls = () => stack.map((e) => e.url);
const here = () => stack[at].url;
const says = ({ B, S }) => B.trailOf(S.shownPlace(), S.shownUnder(), B.liveRows).map((c) => c.label);
const tick = () => new Promise((r) => setTimeout(r, 0));
async function settle(n = 12) {
  for (let i = 0; i < n; i++) await tick();
  flush();
}
const open = (R, ...places) => places.forEach((p) => (R.go(p), flush()));

// ------------------------------------------------------------------ the climb table

test("back to a screen above that is behind: one step, those left ahead as Forward, and Back then leaves it for what was before", async () => {
  const m = await app("#/");
  const { R, B } = m;
  open(R, LIST, thr("a"), thr("b"), thr("c"));
  B.climb(thr("a"));
  flush();
  assert.equal(here(), R.hashOf(thr("a")));
  assert.deepEqual(urls(), ["#/", ...[LIST, thr("a"), thr("b"), thr("c")].map(R.hashOf)], "nothing written: stepped back");
  assert.deepEqual(R.nextPlace(), thr("b"));
  assert.equal(R.back(), true);
  flush();
  assert.equal(here(), R.hashOf(LIST));
});

test("opened cold: the screen above is written over the entry, and Back goes up from there", async () => {
  const { R, B } = await app("#/p/prj_x/t/c");
  B.climb(thr("a"));
  flush();
  assert.deepEqual(urls(), [R.hashOf(thr("a"))]);
  assert.equal(R.canGoBackHistory(), false);
});

test("across a jump: written over this entry, the jump's own screen still behind it", async () => {
  const { R, B } = await app("#/");
  open(R, LIST, thr("a"));
  R.asJump(() => R.go(thr("x")));
  flush();
  open(R, thr("c"));
  B.climb(thr("a"));
  flush();
  assert.deepEqual(urls(), ["#/", ...[LIST, thr("a"), thr("x"), thr("a")].map(R.hashOf)]);
  assert.deepEqual(R.previousPlace(), thr("x"));
});

test("several screens under it with it not among them: they are stepped over, never left behind to reopen", async () => {
  const { R, B } = await app("#/");
  open(R, LIST, thr("b"), thr("c"));
  B.climb(thr("a"));
  flush();
  assert.equal(here(), R.hashOf(thr("a")));
  assert.deepEqual(R.previousPlace(), LIST);
  assert.equal(R.back(), true);
  flush();
  assert.equal(here(), R.hashOf(LIST));
});

test("a sibling between them is under it too, by its own row", async () => {
  const { R, B } = await app("#/");
  open(R, LIST, thr("a"), thr("b2"), thr("b"));
  B.climb(thr("a"));
  flush();
  assert.equal(at, 2, "stepped back over both");
  assert.equal(here(), R.hashOf(thr("a")));
});

test("runs: the steps their screen said know which entries stand under which, after it is gone", async () => {
  const m = await app("#/");
  const { R, B } = m;
  const run = (r) => thr("a", { run: r });
  open(R, LIST, thr("a"));
  for (const [r, up] of [["r1", []], ["r2", ["r1"]], ["r3", ["r2", "r1"]]]) {
    open(R, run(r));
    const stop = B.sayAbove(run(r), [...up.map((x) => ({ to: run(x), label: x })), { to: thr("a") }]);
    flush();
    if (r === "r3") assert.deepEqual(says(m), [B.trailOf(run("r1"), null, B.liveRows)[0].label, "A", "r1", "r2"]);
    else (stop(), flush());
  }
  B.climb(run("r1"));
  flush();
  assert.equal(here(), R.hashOf(run("r1")));
  assert.deepEqual(R.previousPlace(), thr("a"));
});

test("runs: one whose screen never said a thing is known from the trail; a sibling, from what its own screen said before it went", async () => {
  const { R, B } = await app("#/");
  const run = (r) => thr("a", { run: r });
  const steps = (...up) => [...up.map((x) => ({ to: run(x), label: x })), { to: thr("a") }];
  open(R, LIST, thr("a"), run("s1"), run("s2"), run("s3"));
  B.sayAbove(run("s3"), steps("s2", "s1"));
  flush();
  B.climb(run("s1"));
  flush();
  assert.equal(at, 3, "s2 said nothing: the trail of s3 names it");
  open(R, run("s4"));
  B.sayAbove(run("s4"), steps("s1"))();
  open(R, run("s5"));
  B.sayAbove(run("s5"), steps("s1"));
  flush();
  B.climb(run("s1"));
  flush();
  assert.equal(at, 3, "s4 is in no trail shown: it said so while it was");
});

test("a local step runs what it does and moves nothing", async () => {
  const { R, B } = await app("#/runs/rtn_1");
  let ran = 0;
  B.climb({ key: "form", to: null, run: () => ran++, label: "Nightly", icon: { kind: "sprite", i: "i-rout" }, pending: false });
  assert.equal(ran, 1);
  assert.deepEqual(urls(), ["#/runs/rtn_1"]);
  void R;
});

// ------------------------------------------------------------------ what an entry was opened under

test("opened under, through Back, Forward and a reload: the same trail; a link, Search and a cold address take the default one", async () => {
  let m = await app("#/");
  open(m.R, thr("c"), ask("k"), file("del_1"));
  assert.deepEqual(says(m).slice(1), ["A", "B", "C", "Sign-off"]);
  m.R.back();
  flush();
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"], "Back: the ask under its thread");
  m.R.goForward();
  flush();
  assert.deepEqual(says(m).slice(1), ["A", "B", "C", "Sign-off"], "Forward");
  assert.doesNotMatch(kept.get("pill.nav.stack.v1"), /Sign-off|title/, "kept as addresses, never a name");
  m = await app(null, { reload: true });
  assert.deepEqual(m.R.place(), file("del_1"));
  assert.deepEqual(says(m).slice(1), ["A", "B", "C", "Sign-off"], "a reload");
  m.R.back();
  flush();
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
  // The same ask by Search, by a link in a message, and cold.
  m = await app("#/");
  open(m.R, thr("c"));
  m.R.asJump(() => m.R.go(ask("k"), { via: "jump" }));
  flush();
  assert.deepEqual(says(m), ["Inbox"], "Search");
  m = await app("#/");
  open(m.R, thr("c"));
  m.R.go(ask("k"), { via: "jump", under: null });
  flush();
  assert.deepEqual(says(m), ["Inbox"], "a link");
  m = await app("#/inbox/k");
  assert.deepEqual(says(m), ["Inbox"], "cold");
});

test("a copy of the stack that is not the app's own shape is read without it, never thrown over", async () => {
  await app("#/");
  let m = await app("#/");
  open(m.R, thr("c"), ask("k"));
  const good = JSON.parse(kept.get("pill.nav.stack.v1"));
  assert.equal(good.under.length, 1);
  for (const bad of [undefined, null, "x", [[1]], [["a", ["#/"]]], [[99, ["#/"]]], [[good.under[0][0], ["javascript:1"]]], [[good.under[0][0], [7]]], [null]]) {
    kept.set("pill.nav.stack.v1", JSON.stringify({ ...good, under: bad }));
    m = await app(null, { reload: true });
    assert.deepEqual(says(m), ["Inbox"], JSON.stringify(bad));
    assert.deepEqual(m.R.previousPlace(), thr("c"), "the stack itself is kept");
  }
});

test("the 200-entry cap: what the oldest entry was opened under goes with it, the rest stays with its own", async () => {
  const m = await app("#/");
  const { R } = m;
  open(R, thr("c"), ask("k"));
  for (let i = 0; i < 205; i++) R.go(P(X, { kind: "board", channel: `c${i}` }));
  open(R, thr("c"), ask("k"));
  const saved = JSON.parse(kept.get("pill.nav.stack.v1"));
  assert.equal(saved.entries.length, 200);
  assert.deepEqual(saved.under.map(([i]) => i), [saved.cursor], "one left: the shown ask's");
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
});

test("written over in place: the next ask of the same thread keeps it; a pushed entry after a Back takes nothing from the one it replaces", async () => {
  const m = await app("#/");
  const { R } = m;
  open(R, thr("c"), ask("k"));
  R.go(ask("k2"), { replace: true });
  flush();
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
  R.back();
  flush();
  open(R, P(X, { kind: "board" }));
  assert.equal(R.currentUnder(), null);
  assert.deepEqual(says(m), ["Project"]);
  // Two back and one on: nothing is kept for the entry that is no more.
  R.back();
  flush();
  open(R, ask("k"), file("del_1"));
  R.back();
  flush();
  R.back();
  flush();
  open(R, P(X, { kind: "board" }));
  assert.deepEqual(JSON.parse(kept.get("pill.nav.stack.v1")).under, []);
});

test("climbed to, an entry keeps its own part of the trail; written over, it is given it", async () => {
  // Stepped back to: its own entry.
  let m = await app("#/");
  open(m.R, thr("c"), ask("k"), file("del_1"));
  m.B.climb(ask("k"));
  flush();
  assert.deepEqual(m.R.currentUnder(), { at: thr("c") });
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
  // Written over the file's entry, on a reload with nothing behind it.
  open(m.R, file("del_1"));
  const saved = JSON.parse(kept.get("pill.nav.stack.v1"));
  const own = saved.under.find(([i]) => i === saved.cursor);
  kept.set("pill.nav.stack.v1", JSON.stringify({ ...saved, entries: saved.entries.slice(-1), base: saved.cursor, under: [own] }));
  m = await app(null, { reload: true });
  assert.equal(m.R.canGoBackHistory(), false);
  m.B.climb(ask("k"));
  flush();
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
});

test("a step over several screens to one written there gives it what it stands under, before and after it lands", async () => {
  const m = await app("#/", { late: true });
  const { R, B } = m;
  // The ask is reached from its file's own history: two of the file's screens behind, never the ask.
  open(R, LIST);
  R.go(file("del_1"), { under: { at: ask("k"), under: { at: thr("c") } } });
  R.go(P(X, { kind: "deliverable", id: "del_1", view: "compare" }), { under: { at: ask("k"), under: { at: thr("c") } } });
  flush();
  B.climb(ask("k"));
  flush();
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"], "from its first frame");
  await settle();
  assert.equal(here(), "#/inbox/k");
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"], "landed");
  assert.deepEqual(R.currentUnder(), { at: thr("c") }, "the ask's own, not the file's it was written over");
  assert.deepEqual(R.previousPlace(), LIST);
});

test("Back with nothing behind it: a sub-agent goes to the thread above it, an ask to where it was opened under", async () => {
  const { R } = await app("#/p/prj_x/t/c");
  assert.deepEqual(R.backTarget(), thr("b"));
  R.back();
  flush();
  assert.deepEqual(urls(), [R.hashOf(thr("b"))]);
  R.back();
  flush();
  R.back();
  flush();
  assert.deepEqual(urls(), [R.hashOf(LIST)]);
  assert.equal(R.isAncestor(thr("a"), thr("c")), true);
  assert.equal(R.isAncestor(thr("c"), thr("a")), false);
});

test("16 up: isAncestor reads as far as a trail goes", async () => {
  for (let i = 0; i < 20; i++) rows[`thread n${i}`] = { id: `n${i}`, title: `N${i}`, project: X, ...(i ? { parent: { thread: `n${i - 1}` } } : {}) };
  const { R } = await app("#/");
  assert.equal(R.isAncestor(thr("n3"), thr("n19")), true, "the 16th");
  assert.equal(R.isAncestor(thr("n2"), thr("n19")), false, "the 17th");
});

test("a structure that fails never keeps Back from going: the address says the way up", async () => {
  const { R } = await app("#/p/prj_x/t/c");
  R.registerStructure({ above: () => { throw new Error("rows"); }, under: () => { throw new Error("rows"); } });
  const said = [];
  const error = console.error;
  console.error = (...a) => said.push(a);
  try {
    assert.deepEqual(R.backTarget(), LIST);
    open(R, thr("b"));
    assert.equal(here(), R.hashOf(thr("b")));
  } finally {
    console.error = error;
  }
  assert.ok(said.length > 0, "said in the console");
});

// ------------------------------------------------------------------ a phone's roots

test("on a phone a crumb to the project's list or the Inbox starts the stack again, as the dock does; one between plays as a pop", async () => {
  const m = await app("#/", { phone: true });
  const { R, B } = m;
  open(R, LIST, thr("a"), thr("b"), thr("c"));
  const ways = [];
  R.onNavTransition((dir) => ways.push(dir));
  B.climb(thr("a"));
  flush();
  assert.deepEqual([here(), ways.at(-1)], [R.hashOf(thr("a")), "pop"]);
  B.climb(LIST);
  flush();
  assert.equal(here(), R.hashOf(LIST));
  assert.equal(R.canGoBackHistory(), false, "nothing behind a root");
  assert.equal(R.back(), false);
  open(R, thr("c"), ask("k"));
  B.climb(LIST);
  flush();
  assert.equal(R.canGoBackHistory(), false);
  assert.equal(R.currentUnder(), null);
  // Over the stack's first entry too, itself opened under something.
  R.go(ask("k"), { replace: true, under: { at: thr("c") } });
  flush();
  assert.deepEqual(R.currentUnder(), { at: thr("c") });
  R.go(INBOX);
  flush();
  assert.deepEqual([here(), R.currentUnder()], ["#/inbox", null]);
});

// ------------------------------------------------------------------ leave guards

test("a guard that says no, at once or later: nothing moves; a yes later makes the climb, and presses meanwhile are dropped", async () => {
  const m = await app("#/", { late: true });
  const { R, B } = m;
  open(R, LIST, thr("a"), thr("b"), thr("c"));
  await settle();
  const was = urls();
  let answer = () => false;
  let asked = 0;
  const stop = R.beforeLeave(() => (asked++, answer()));
  B.climb(thr("a"));
  await settle();
  assert.deepEqual([here(), urls()], [R.hashOf(thr("c")), was], "no");
  let reply;
  answer = () => new Promise((r) => (reply = r));
  asked = 0;
  B.climb(thr("a"));
  B.climb(LIST);
  B.climb(thr("b"));
  assert.equal(asked, 1, "one question");
  reply(false);
  await settle();
  assert.deepEqual([here(), urls()], [R.hashOf(thr("c")), was], "no, later");
  B.climb(thr("a"));
  reply(true);
  await settle();
  assert.equal(here(), R.hashOf(thr("a")), "yes, later");
  stop();
});

// ------------------------------------------------------------------ opened from outside the screen shown

/** The shell's own opener of a notification, a link or a widget (`BridgeRuntime.tsx`), over the router here. */
async function shellOpener(R) {
  const body = source("shell/BridgeRuntime.tsx").match(/function openTarget\(t: DeepLinkTarget\) \{\n([\s\S]*?)\n\}\n/)?.[1];
  assert.ok(body, "the shell's opener is found");
  const [W, D] = await loadMany(["shell/widgetLaunch", "platform/deepLink"], STUBS);
  const open = new Function("inAppHashOf", "hashFor", "linkRoute", "go", "parseHash", "t", body);
  return (t) => (open(() => null, D.hashFor, W.linkRoute, R.go, R.parseHash, t), flush());
}

test("a notification's ask, opened while its raising thread is shown, stands in the Inbox: only one pressed there stands under the thread", async () => {
  const m = await app("#/");
  const notified = await shellOpener(m.R);
  open(m.R, thr("c"));
  notified({ kind: "inbox", id: "k" });
  assert.deepEqual([m.R.place().screen, says(m)], [ask("k").screen, ["Inbox"]]);
  m.R.back();
  flush();
  open(m.R, ask("k"));
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"], "the same ask, pressed in its thread");
});

test("a toast's View on the thread that raised the ask opens it in the Inbox; the thread's own card opens it under the thread", async () => {
  const m = await app("#/");
  open(m.R, thr("c"));
  m.A.openAsk("k", { under: null });
  flush();
  assert.deepEqual([m.R.place().screen, m.S.shownUnder(), says(m).at(-1)], [ask("k").screen, null, "Inbox"]);
  m.R.back();
  flush();
  m.A.openAsk("k");
  flush();
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
  for (const path of ["asks/UndoToast.tsx", "viz/HtmlView.tsx", "asks/PageReview.tsx"]) assert.match(source(path), /run: \(\) => openAsk\([^,()]+, \{ under: null \}\)/, path);
  assert.match(source("wiki/WikiMove.tsx"), /const toInbox = \(ask: string \| null\) => go\([^\n]*, \{ under: null \}\);/);
});

test("a discussion picked in the sidebar from Agent Activity stands in its project; one picked in its list stands under it", async () => {
  const m = await app("#/");
  const agents = P(X, { kind: "agent-discussions" });
  open(m.R, agents);
  m.R.openThread("x", X, { under: null });
  flush();
  assert.equal(m.S.shownUnder(), null);
  assert.equal(says(m).length, 1);
  open(m.R, agents);
  m.R.openThread("x", X);
  flush();
  assert.deepEqual(says(m).slice(1), ["Agent Activity"]);
  // The sidebar's own two openers, and every way in from outside the pane, say so.
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /^const go = \(to: Place, opts\?: GoOpts\): void => goTo\(to, \{ under: null, \.\.\.opts \}\);$/m);
  assert.match(side, /^const openThread = \(id: string, project: string \| null\): void => openThreadAt\(id, project, \{ under: null \}\);$/m);
  assert.equal((side.match(/\b(?:goTo|openThreadAt)\(/g) ?? []).length, 2, "nothing in the sidebar goes round them");
  for (const path of ["shell/BridgeRuntime.tsx", "shell/Dock.tsx", "shell/MoreSheet.tsx", "shell/MiniActivityPill.tsx", "shell/SessionChromePill.tsx", "shell/settle.tsx", "tray/CompanionSync.tsx"]) {
    const calls = source(path).split("\n").filter((l) => !/^\s*(?:\/\/|\*|\/\*)/.test(l) && /(?<![.\w])(?:go|openThread)\((?!\))/.test(l));
    assert.ok(calls.length, path);
    for (const l of calls) assert.match(l, /under: null/, `${path}: ${l.trim()}`);
  }
  assert.match(source("App.tsx"), /usePopoutNavigation\(\(hash\) => go\(parseHash\(hash\), \{ under: null \}\)\)/);
});

test("an ask passed on, opened from the thread it came to: the thread that raised it says the way up, and keeps nothing of the other", async () => {
  rows["ask v"] = { id: "v", title: "Passed on", thread: "c", via: "x", state: "open" };
  try {
    const m = await app("#/");
    open(m.R, P(X, { kind: "agent-discussions" }), thr("x"), ask("v"));
    assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
    m.B.climb(thr("c"));
    flush();
    assert.deepEqual([here(), m.S.shownUnder(), says(m).slice(1)], [R_(m, thr("c")), null, ["A", "B"]], "nothing of x, nor of what x stood under");
    // From a thread above the one that raised it, what that one stood under still counts once the way up reaches it.
    open(m.R, P(X, { kind: "agent-discussions" }), thr("a"), ask("k"));
    assert.deepEqual(says(m).slice(1), ["Agent Activity", "A", "B", "C"]);
  } finally {
    delete rows["ask v"];
  }
});

test("what a screen stood under, given back once to a refused address, never to a later one", async () => {
  const m = await app("#/");
  const { R, S } = m;
  let yes = false;
  open(R, thr("c"), ask("k"));
  assert.deepEqual(says(m).slice(1), ["A", "B", "C"]);
  const stop = R.beforeLeave(() => yes);
  const typed = (url) => {
    stack.splice(at + 1, Infinity, { state: null, url });
    at = stack.length - 1;
    location.hash = url;
    for (const f of listeners.popstate ?? []) f();
    for (const f of listeners.hashchange ?? []) f();
    flush();
  };
  typed(R.hashOf(thr("x")));
  assert.deepEqual([here(), says(m).slice(1)], ["#/inbox/k", ["A", "B", "C"]], "refused: as it stood");
  // Left, and opened again from nowhere in particular: the next refusal gives back what it stands under now, nothing.
  yes = true;
  open(R, LIST);
  R.go(ask("k"), { under: null });
  flush();
  assert.deepEqual([S.shownUnder(), says(m)], [null, ["Inbox"]]);
  yes = false;
  typed(R.hashOf(thr("x")));
  assert.deepEqual([here(), S.shownUnder(), says(m)], ["#/inbox/k", null, ["Inbox"]]);
  stop();
});

/** A file's close steps as `DeliverableSurface` keeps them: a yes stands a while for the move it was asked for. */
function openFile(answers) {
  const f = { open: true, unsaved: true, prompts: 0, closed: 0, approved: false };
  f.steps = async () => {
    if (f.approved) return true;
    f.prompts++;
    const ok = await answers();
    if (ok) f.approved = true;
    return ok;
  };
  f.file = { open: () => f.open, save: () => () => (f.unsaved ? "unsaved" : null), check: () => f.steps };
  f.close = () => (f.closed++, (f.open = false));
  return f;
}

test("a file open in place with unsaved work: Back, the browser's Back and a move run its close steps, once each; a no keeps the screen", async () => {
  const m = await app("#/", { late: true });
  const { R, G } = m;
  open(R, thr("c"), ask("k"));
  await settle();
  let yes = false;
  const f = openFile(async () => yes);
  const stop = G.guardInPlace(f.file);
  R.back();
  await settle();
  assert.deepEqual([f.prompts, here()], [1, "#/inbox/k"], "the app's Back, refused");
  history.go(-1);
  await settle(40);
  assert.deepEqual([f.prompts, here()], [2, "#/inbox/k"], "the browser's, refused: stepped back to the ask");
  R.go(thr("x"));
  await settle();
  assert.deepEqual([f.prompts, here()], [3, "#/inbox/k"]);
  yes = true;
  R.back();
  await settle();
  assert.deepEqual([f.prompts, here()], [4, R.hashOf(thr("c"))], "a yes leaves, asked once");
  stop();
});

test("the browser's Back while the file is asking already (Escape): the one question, and its answer is both's", async () => {
  const [{ oneAtATime }] = await loadMany(["deliverables/hostContext"], STUBS);
  const m = await app("#/", { late: true });
  const { R, G } = m;
  open(R, thr("c"), ask("k"));
  await settle();
  let answer;
  const f = openFile(() => new Promise((done) => (answer = done)));
  const check = oneAtATime(f.steps);
  const stop = G.guardInPlace({ ...f.file, check: () => check });
  for (const [yes, there, prompts] of [[false, "#/inbox/k", 1], [true, R.hashOf(thr("c")), 2]]) {
    const escape = check();
    history.go(-1);
    await settle();
    assert.equal(f.prompts, prompts, "asked once");
    answer(yes);
    assert.equal(await escape, yes);
    await settle(40);
    assert.deepEqual([f.prompts, here()], [prompts, there]);
  }
  stop();
  // A step that throws leaves the way open for the next one.
  let n = 0;
  const broken = oneAtATime(async () => { if (n++ === 0) throw new Error("offline"); return true; });
  await assert.rejects(broken());
  assert.equal(await broken(), true);
});

test("a file with nothing unsaved, or back in its column, holds nothing: every move is made at once", async () => {
  const { R, G } = await app("#/");
  open(R, thr("c"), ask("k"));
  const f = openFile(async () => false);
  f.unsaved = false;
  const stop = G.guardInPlace(f.file);
  R.back();
  assert.equal(here(), R.hashOf(thr("c")));
  f.unsaved = true;
  f.open = false;
  R.go(thr("x"));
  assert.equal(here(), R.hashOf(thr("x")));
  assert.equal(f.prompts, 0);
  stop();
});

test("a crumb pressed on a file in place: its close steps once, the file closed, then up; the screen under it is reached by the close alone; a no changes nothing", async () => {
  const m = await app("#/", { late: true });
  const { R, B, G, S } = m;
  open(R, thr("a"), thr("c"), ask("k"));
  await settle();
  let yes = false;
  const f = openFile(async () => yes);
  const stop = G.guardInPlace(f.file);
  const trail = B.trailThrough(S.shownPlace(), S.shownUnder(), B.liveRows, "shots.pdf");
  assert.deepEqual(trail.slice(1).map((c) => c.label), ["A", "B", "C", "Sign-off"]);
  const held = { check: f.file.check, close: f.close, self: ask("k") };
  await B.leaveInPlace(trail[1], held);
  assert.deepEqual([f.prompts, f.closed, here()], [1, 0, "#/inbox/k"], "no");
  // The guard still up as the climb is made (the close is read a beat later): the yes given stands, none asked twice.
  yes = true;
  f.close = () => f.closed++;
  await B.leaveInPlace(trail[1], { ...held, close: f.close });
  await settle();
  assert.deepEqual([f.prompts, f.closed, here()], [2, 1, R.hashOf(thr("a"))]);
  stop();
  // The ask itself: closed, and no move at all.
  open(R, ask("k"));
  await settle();
  const g = openFile(async () => true);
  const before = urls();
  await B.leaveInPlace(trail.at(-1), { check: g.file.check, close: g.close, self: ask("k") });
  await settle();
  assert.deepEqual([g.prompts, g.closed, here()], [1, 1, "#/inbox/k"]);
  assert.deepEqual(urls(), before);
  // A step that failed is a no.
  await B.leaveInPlace(trail[1], { check: () => async () => { throw new Error("offline"); }, close: () => assert.fail("closed"), self: ask("k") });
  assert.equal(here(), "#/inbox/k");
});

test("the three hosts of a file open in place hold their screen by its own close steps and save state, for as long as they live", () => {
  const hosts = {
    "asks/AskPin.tsx": 'open: () => props.open !== "panel"',
    "asks/NoticeView.tsx": 'open: () => props.placement !== "panel"',
    "deliverables/DeliverableOverlay.tsx": "open: () => true",
  };
  for (const [path, open] of Object.entries(hosts)) assert.ok(source(path).includes(`onCleanup(guardInPlace({ ${open}, save: () => save, check: () => check }));`), path);
  const surface = source("deliverables/DeliverableSurface.tsx");
  assert.match(surface, /const closeSteps = oneAtATime\(async \(\): Promise<boolean> => \{\s*if \(closeApproved\) return true;/, "asked once at a time, and the yes a move shares with the close it follows");
  // An older mount going never takes the close steps of the one after it.
  assert.match(source("asks/AskPin.tsx"), /const closeCheckOf = \(\) => \{\s*let mine: typeof check = null;\s*return \(c: typeof check\) => \{\s*if \(c\) mine = check = c;\s*else if \(mine && check === mine\) check = null;/);
  assert.match(source("asks/AskPin.tsx"), /const closeCheck = closeCheckOf\(\);[\s\S]*?closeCheck=\{closeCheck\}/);
  // The Overlay stands over every screen of the app, so it goes with the one it was opened on.
  assert.match(source("deliverables/DeliverableOverlay.tsx"), /onLeave\(\(\) => \{\s*left = true;\s*closeDeliverableOverlay\(o, \{ landed: true \}\);/);
  assert.match(surface, /props\.closeCheck\?\.\(closeSteps\);/);
});
