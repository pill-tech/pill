// The leave guard (waves/active #44160): leaving a screen over unsaved edits asks first, once.
//
//   - `route.ts`'s `beforeLeave`: every way of leaving (`go`, `back`, `goBack`, `goForward`, `closeTo`, `discussBrief`,
//     the browser's own Back and Forward) asks the guards before anything moves; nothing registered, the same
//     address, or every guard saying `true` keeps each move synchronous; a no moves nothing (no brief, no onLeave), Back held is still handled (`true`), the browser's Back held steps the history back to the entry shown,
//     a check on its way drops further moves, and a step the app took after its guards said go on is never asked again;
//   - `sharedSurface.tsx`'s `surfaceStays`: the moves that keep the shared surface mounted (the same file, View or thread;
//     Expanded ↔ the Side Panel holding the same file in every browser) ask nothing;
//   - the wiring, read as source: one guard for every shared-surface host, Files' reader guard and Start thread, the
//     one-shot yes that keeps a move from asking twice, and Start thread asking before any draft is seeded.
//
// Pure modules run in Node over a browser history stood in for, as `unified-back-nav.test.mjs` runs them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

// ------------------------------------------------------------------ a browser's history, stood in for

const entries = [];
const listeners = {};
let stack = [{ state: null, url: "#/" }];
let at = 0;
globalThis.location = { hash: "#/" };
// As a browser orders a traversal: popstate at once (its microtasks run before anything else), hashchange in a later
// task, and only when the address changed.
const moveTo = (i, ev) => {
  const was = globalThis.location.hash;
  at = Math.max(0, Math.min(stack.length - 1, i));
  globalThis.location.hash = stack[at].url;
  for (const f of listeners.popstate ?? []) f(ev);
  if (globalThis.location.hash === was) return;
  const newURL = `http://app.test/${stack[at].url}`;
  const changed = () => {
    for (const f of listeners.hashchange ?? []) f({ newURL });
  };
  // Kept (`lateHash`) until the next traversal landed: heard after its popstate, before its own hashchange.
  if (kept.length < Number(lateHash)) return void kept.push(changed);
  const due = [...kept, changed];
  kept = [];
  setTimeout(() => due.forEach((f) => f()), 0);
};
// Whether a traversal's hashchange comes only once the next one landed (set by a test), as a browser may order the Back
// a no holds and the step back it takes: popstate, popstate, hashchange, hashchange. A number: once that many landed.
let lateHash = false;
let kept = [];
globalThis.history = {
  get state() {
    return stack[at].state;
  },
  get length() {
    return stack.length;
  },
  pushState: (s, _t, url) => {
    entries.push(["push", url]);
    stack.splice(at + 1, Infinity, { state: s, url });
    at = stack.length - 1;
    globalThis.location.hash = url;
  },
  replaceState: (s, _t, url) => {
    entries.push(["replace", url]);
    stack[at] = { state: s, url };
    globalThis.location.hash = url;
  },
  go: (n) => step(n),
  back: () => step(-1),
  forward: () => step(1),
};
// `history.go` lands in the same tick, unless `asyncGo` (`routeAt`): then in a later task, as a browser lands it, so an
// answer can come between a traversal's popstate and its hashchange, and before the step back a no takes.
let asyncGo = false;
let engine = null;
const step = (n, ev) => {
  entries.push(["go", n]);
  if (engine) engine.go(n);
  else if (asyncGo) setTimeout(() => moveTo(at + n, ev), 0);
  else moveTo(at + n, ev);
};
// A phone-wide window (`phoneWide`) answers the width's query alone: never reduced motion, so a phone's moves are said.
let phoneWide = false;
globalThis.window = { matchMedia: (q) => ({ matches: phoneWide && /max-width/.test(String(q)), addEventListener() {} }), addEventListener: (type, f) => (listeners[type] ??= []).push(f) };
globalThis.performance ??= { now: () => 0 };

const STUBS = {
  "./sync": "const the = () => ({ view() {} }), warm = () => {};",
};
const { flush } = await import(import.meta.resolve("solid-js"));

/** `route.ts` loaded afresh at `hash`, with no history of its own. */
async function routeAt(hash = "#/", opts = {}) {
  for (const k of Object.keys(listeners)) delete listeners[k];
  phoneWide = !!opts.phone;
  asyncGo = !!opts.asyncGo;
  lateHash = false;
  kept = [];
  stack = [{ state: null, url: hash }];
  at = 0;
  globalThis.location.hash = hash;
  const [R] = await loadMany(["route"], STUBS);
  entries.length = 0;
  return R;
}
const P = (project, screen) => ({ project, screen });
const A = P("prj_1", { kind: "deliverable", id: "del_a" });
const B = P("prj_1", { kind: "thread", id: "thr_b" });
const C = P(null, { kind: "needs" });
/** B's address, for a load that opens there with nothing behind it. */
const R0hash = () => "#/p/prj_1/t/thr_b";
const tick = () => new Promise((r) => setTimeout(r, 0));
/** Every traversal's hashchange (and the step back a held one takes) run, then Solid's sets read back. */
async function settle() {
  for (let i = 0; i < 4; i++) await tick();
  flush();
}
/** `settle` where `history.go` lands in a later task (`asyncGo`): enough turns for a loop of asks to show itself. */
async function settleAsync() {
  for (let i = 0; i < 40; i++) await tick();
  flush();
}
/** A promise and the hand that answers it. */
function later() {
  let answer;
  const p = new Promise((r) => (answer = r));
  return { p, answer };
}

// ------------------------------------------------------------------ 1. route.ts: beforeLeave

test("nothing registered, the same address, or every guard saying true: each move stays synchronous", async () => {
  const R = await routeAt("#/");
  R.go(A);
  assert.equal(location.hash, R.hashOf(A), "no guard: moved in the same tick");
  const asked = [];
  const off = R.beforeLeave((next, from) => (asked.push([R.hashOf(from), R.hashOf(next)]), true));
  R.go(B);
  assert.equal(location.hash, R.hashOf(B), "a guard that says true: moved in the same tick");
  assert.deepEqual(asked, [[R.hashOf(A), R.hashOf(B)]], "asked with where it leaves and where it goes");
  R.go(B);
  assert.equal(asked.length, 1, "the same address again asks nothing");
  flush();
  assert.equal(R.back(), true);
  assert.equal(location.hash, R.hashOf(A), "Back stays synchronous: its step is taken in the same tick");
  assert.equal(asked.length, 2);
  await settle();
  assert.deepEqual(R.place(), A, "landed");
  assert.equal(asked.length, 2, "the step's own hashchange, a task later, asks nothing again (P2-1)");
  assert.equal(R.goForward(), true);
  assert.equal(location.hash, R.hashOf(B), "Forward stays synchronous");
  await settle();
  assert.equal(asked.length, 3, "Forward asked once");
  let taken = 0;
  R.discussBrief({ project: "prj_1", kind: "New role", title: "t", facts: [], instruction: "i" }, () => taken++);
  assert.equal(taken, 1, "what the brief was made from is told it was taken");
  assert.equal(location.hash, "#/p/prj_1/new", "discussBrief stays synchronous");
  flush();
  assert.equal(R.brief()?.kind, "New role");
  off();
  R.go(C);
  assert.equal(asked.length, 4, "a guard let go is never asked again");
});

test("a guard that says no moves nothing: no address, no entry, no onLeave, no brief", async () => {
  const R = await routeAt("#/");
  R.go(A);
  flush();
  entries.length = 0;
  const left = [];
  R.onLeave((next) => left.push(R.hashOf(next)));
  let asks = 0;
  R.beforeLeave(() => (asks++, false));
  R.go(B);
  R.go(C, { replace: true });
  R.discussBrief({ project: "prj_1", kind: "New role", title: "t", facts: [], instruction: "i" }, () => left.push("taken"));
  R.closeTo(C, (p) => p.screen.kind === "deliverable");
  flush();
  assert.equal(asks, 4, "every way of leaving asked");
  assert.equal(location.hash, R.hashOf(A), "the address stays");
  assert.deepEqual(entries, [], "no entry written");
  assert.deepEqual(left, [], "nothing told it was left");
  assert.equal(R.brief(), null, "no brief left behind");
  assert.deepEqual(R.place(), A, "the place stays");
});

test("Back held is still handled: true, so Android's Back or an edge swipe never leaves the app", async () => {
  const R = await routeAt("#/");
  R.go(A);
  R.go(B);
  flush();
  entries.length = 0;
  R.beforeLeave(() => false);
  assert.equal(R.back(), true, "handled");
  assert.equal(R.goBack(), true, "handled");
  assert.equal(R.goForward(), false, "nothing ahead: nothing asked");
  flush();
  assert.equal(location.hash, R.hashOf(B));
  assert.deepEqual(entries, [], "no step taken");
  assert.equal(R.canGoBackHistory(), true, "the stack is as it was");
});

test("an async guard: nothing moves until it answers; a check on its way drops further moves (one question)", async () => {
  const R = await routeAt("#/");
  R.go(A);
  flush();
  const left = [];
  R.onLeave((next) => left.push(R.hashOf(next)));
  const answers = [];
  let asks = 0;
  R.beforeLeave(() => {
    asks++;
    const l = later();
    answers.push(l.answer);
    return l.p;
  });
  R.discussBrief({ project: "prj_1", kind: "New role", title: "t", facts: [], instruction: "i" });
  assert.equal(location.hash, R.hashOf(A), "nothing moved yet");
  assert.equal(R.leaveCheckInFlight(), true);
  R.go(B);
  R.go(C);
  R.back();
  assert.equal(asks, 1, "the presses meanwhile asked nothing");
  flush();
  assert.equal(R.brief(), null, "no brief before the answer");
  answers[0](false);
  await tick();
  flush();
  assert.equal(location.hash, R.hashOf(A), "a no: stays");
  assert.equal(R.brief(), null, "and no brief");
  assert.deepEqual(left, []);
  assert.equal(R.leaveCheckInFlight(), false);
  R.discussBrief({ project: "prj_1", kind: "New role", title: "t", facts: [], instruction: "i" });
  answers[1](true);
  await tick();
  flush();
  assert.equal(location.hash, "#/p/prj_1/new", "a yes: moved once");
  assert.equal(R.brief()?.kind, "New role", "the brief taken with the move");
  assert.deepEqual(left, ["#/p/prj_1/new"], "left once");
  assert.equal(asks, 2);
});

test("guards are asked in turn: after an async one, the next is asked only once it said yes", async () => {
  const R = await routeAt("#/");
  R.go(A);
  flush();
  const order = [];
  const first = later();
  R.beforeLeave(() => (order.push("first"), first.p));
  R.beforeLeave(() => (order.push("second"), false));
  R.go(B);
  assert.deepEqual(order, ["first"], "the second waits for the first");
  first.answer(true);
  await tick();
  await tick();
  flush();
  assert.deepEqual(order, ["first", "second"]);
  assert.equal(location.hash, R.hashOf(A), "the second's no holds the screen");
});

test("a guard that throws is passed over: it never traps the screen", async () => {
  const R = await routeAt("#/");
  R.go(A);
  flush();
  const err = console.error;
  console.error = () => {};
  try {
    R.beforeLeave(() => {
      throw new Error("broken guard");
    });
    R.go(B);
  } finally {
    console.error = err;
  }
  assert.equal(location.hash, R.hashOf(B));
});

test("the browser's own Back held: the history steps back to the entry shown; the screen is never left", async () => {
  const R = await routeAt("#/");
  R.go(A);
  R.go(B);
  flush();
  const left = [];
  R.onLeave((next) => left.push(R.hashOf(next)));
  let asks = 0;
  const off = R.beforeLeave((next, from) => {
    asks++;
    assert.equal(R.hashOf(from), R.hashOf(B), "asked from the screen shown");
    assert.equal(R.hashOf(next), R.hashOf(A), "for the entry the browser went to");
    return false;
  });
  entries.length = 0;
  history.back();
  await settle();
  assert.equal(asks, 1, "asked once: the step back to the entry shown asks nothing");
  assert.equal(location.hash, R.hashOf(B), "the address is the screen's again");
  assert.deepEqual(R.place(), B, "the place never moved");
  assert.deepEqual(left, [], "nothing told it was left");
  assert.deepEqual(entries, [["go", -1], ["go", 1]], "the browser's step, then one step back to the entry shown");
  assert.deepEqual(R.previousPlace(), A, "the stack is as it was");
  assert.equal(R.canGoForwardHistory(), false);
  off();
  history.back();
  await settle();
  assert.equal(location.hash, R.hashOf(A), "let go: Back goes back");
  assert.deepEqual(left, [R.hashOf(A)]);
});

test("the browser's Back with an async guard: a no steps back to the entry shown; a yes puts the screen up", async () => {
  const R = await routeAt("#/");
  R.go(A);
  R.go(B);
  flush();
  const answers = [];
  R.beforeLeave(() => {
    const l = later();
    answers.push(l.answer);
    return l.p;
  });
  history.back();
  await settle();
  assert.equal(answers.length, 1, "asked at its hashchange");
  assert.deepEqual(R.place(), B, "the place waits for the answer");
  R.go(C);
  assert.equal(answers.length, 1, "a move asked meanwhile is dropped");
  answers[0](false);
  await settle();
  assert.equal(location.hash, R.hashOf(B), "a no: the entry shown again");
  assert.deepEqual(R.place(), B);
  assert.equal(answers.length, 1, "the step back to the entry shown asks nothing");
  history.back();
  await settle();
  answers[1](true);
  await settle();
  assert.equal(location.hash, R.hashOf(A), "a yes: Back went back");
  assert.deepEqual(R.place(), A);
  assert.deepEqual(R.nextPlace(), B, "Forward still holds the screen left");
});

test("a step the app took after its guards said yes is never asked again by its hashchange", async () => {
  const R = await routeAt("#/");
  R.go(A);
  R.go(B);
  flush();
  let asks = 0;
  const l = later();
  const left = [];
  R.onLeave((next) => left.push(R.hashOf(next)));
  R.beforeLeave(() => (asks++, l.p));
  assert.equal(R.goBack(), true);
  l.answer(true);
  // As a browser orders it: popstate (its microtask lands the step: `stepping` is let go), then hashchange a task later.
  await settle();
  assert.equal(location.hash, R.hashOf(A), "stepped back");
  assert.deepEqual(R.place(), A, "the screen it stepped to is put up, never stepped back from");
  assert.equal(asks, 1, "asked once, before the step; its hashchange never again");
  assert.deepEqual(left, [R.hashOf(A)], "left once");
  // The same for a guard that answers at once, and for Forward.
  let now = 0;
  R.beforeLeave(() => (now++, true));
  assert.equal(R.goForward(), true);
  await settle();
  assert.deepEqual(R.place(), B);
  assert.equal(now, 1, "Forward asked once");
  assert.equal(R.back(), true);
  await settle();
  assert.deepEqual(R.place(), A);
  assert.equal(now, 2, "Back asked once");
});

test("a step the app took is told apart from the browser's own Back that follows it", async () => {
  const R = await routeAt("#/");
  R.go(A);
  R.go(B);
  R.go(C);
  flush();
  let asks = 0;
  let answer = true;
  R.beforeLeave(() => (asks++, answer));
  assert.equal(R.back(), true);
  await settle();
  assert.deepEqual(R.place(), B);
  assert.equal(asks, 1);
  // Its mark is let go once read: the browser's Back after it is asked, and held.
  answer = false;
  history.back();
  await settle();
  assert.equal(asks, 2, "the browser's own Back asks");
  assert.deepEqual(R.place(), B, "held");
  assert.equal(location.hash, R.hashOf(B));
});

test("discussBrief inside asJump stays a jump, whether asked at once or after a guard said yes", async () => {
  const R = await routeAt("#/");
  R.go(A);
  flush();
  R.asJump(() => R.discussBrief({ project: "prj_1", kind: "New role", title: "t", facts: [], instruction: "i" }));
  assert.equal(R.currentEntryIsJump(), true, "discussBrief: a jump");
  R.go(B);
  assert.equal(R.currentEntryIsJump(), false);
  const l = later();
  R.beforeLeave(() => l.p);
  R.asJump(() => R.discussBrief({ project: "prj_2", kind: "New role", title: "u", facts: [], instruction: "i" }));
  l.answer(true);
  await settle();
  assert.equal(location.hash, "#/p/prj_2/new");
  assert.equal(R.currentEntryIsJump(), true, "after its guard said yes: still a jump");
  assert.equal(R.brief()?.title, "u");
});

test("an address typed in (no entry of this load) held: written over with the screen shown", async () => {
  const R = await routeAt("#/");
  R.go(A);
  flush();
  R.beforeLeave(() => false);
  // A hash the browser set with no stamp of this load: a stack of one.
  stack.splice(at + 1, Infinity, { state: null, url: R.hashOf(C) });
  moveTo(at + 1);
  await settle();
  assert.equal(location.hash, R.hashOf(A), "the screen shown, written back");
  assert.deepEqual(R.place(), A);
});

// ------------------------------------------------------------------ 1b. route.ts: the leave guard with Wave N9b's transitions

/** Every way said (`onNavTransition`), in order. */
const heard = (R) => {
  const dirs = [];
  R.onNavTransition((dir) => dirs.push(dir));
  return dirs;
};
/** A guard whose answers the test gives, one per question. */
function askingGuard(R) {
  const answers = [];
  const off = R.beforeLeave(() => {
    const l = later();
    answers.push(l.answer);
    return l.p;
  });
  return { answers, off, answer: async (yes) => (answers.at(-1)(yes), await settle()) };
}

test("N9b: goBack, back and closeTo held by a guard say no move; a yes says one pop, the app's own Back across the await", async () => {
  // goBack up to a fallback that is no screen above (nothing behind in this session): a pop only because it is the
  // app's own Back (`goingUp`), which must hold across the guard's await.
  const D = P("prj_1", { kind: "deliverable", id: "del_z" });
  let R = await routeAt(R0hash(), { phone: true });
  let dirs = heard(R);
  let g = askingGuard(R);
  assert.equal(R.goBack(D), true);
  await g.answer(false);
  assert.deepEqual(dirs, [], "goBack held: nothing said");
  assert.deepEqual(R.place(), B);
  assert.equal(R.goBack(D), true);
  await g.answer(true);
  assert.deepEqual(R.place(), D);
  assert.deepEqual(dirs, ["pop"], "goBack approved: one pop (goingUp kept across the await)");

  // back() with a screen behind: a step through the history, said once at its hashchange.
  R = await routeAt("#/", { phone: true });
  R.go(A);
  R.go(B);
  flush();
  dirs = heard(R);
  g = askingGuard(R);
  assert.equal(R.back(), true);
  await g.answer(false);
  assert.deepEqual(dirs, [], "back held: nothing said");
  assert.equal(R.back(), true);
  await g.answer(true);
  assert.deepEqual(R.place(), A);
  assert.deepEqual(dirs, ["pop"], "back approved: one pop");

  // closeTo with no flow behind (the plain close), then over a flow of two (one step back onto its first).
  R = await routeAt("#/", { phone: true });
  R.go(A);
  flush();
  dirs = heard(R);
  g = askingGuard(R);
  R.closeTo(D, (p) => p.screen.kind === "deliverable" && p.screen.id === "del_a");
  await g.answer(false);
  assert.deepEqual(dirs, [], "closeTo held: nothing said");
  R.closeTo(D, (p) => p.screen.kind === "deliverable" && p.screen.id === "del_a");
  await g.answer(true);
  assert.deepEqual(R.place(), D);
  assert.deepEqual(dirs, ["pop"], "closeTo approved: one pop");

  const F1 = P("prj_1", { kind: "outcome", id: "out_1" });
  const F2 = P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" });
  const owns = (p) => p.screen.kind === "outcome";
  R = await routeAt("#/", { phone: true });
  R.go(C);
  R.go(F1);
  R.go(F2);
  flush();
  dirs = heard(R);
  g = askingGuard(R);
  R.closeTo(D, owns);
  await g.answer(false);
  assert.deepEqual(dirs, [], "closeTo over a flow held: nothing said, nothing stepped");
  assert.deepEqual(R.place(), F2);
  R.closeTo(D, owns);
  await g.answer(true);
  assert.deepEqual(R.place(), D);
  assert.deepEqual(dirs, ["pop"], "closeTo over a flow approved: one pop, said once (its step's hashchange says nothing more)");
});

test("N9b: the browser's own drawn Back (hasUAVisualTransition) held is reverted with nothing said and no mark left; a yes takes the mark", async () => {
  const R = await routeAt("#/", { phone: true });
  R.go(A);
  R.go(B);
  flush();
  const dirs = heard(R);
  const g = askingGuard(R);
  moveTo(at - 1, { hasUAVisualTransition: true });
  await settle();
  assert.equal(g.answers.length, 1, "asked at its hashchange");
  await g.answer(false);
  assert.deepEqual(R.place(), B, "held");
  assert.deepEqual(dirs, [], "reverted: no transition said");
  // No mark left armed: the app's own Back after it is a pop the page slides.
  g.off();
  assert.equal(R.back(), true);
  await settle();
  assert.deepEqual(R.place(), A);
  assert.deepEqual(dirs, ["pop"], "the next Back is slid: the held one's mark never leaked");

  // Approved: the browser drew this Back itself, so its pop is not slid again ("none"), and the mark is taken.
  R.go(B);
  flush();
  dirs.length = 0;
  const g2 = askingGuard(R);
  moveTo(at - 1, { hasUAVisualTransition: true });
  await settle();
  await g2.answer(true);
  assert.deepEqual(R.place(), A);
  assert.deepEqual(dirs, ["none"], "a yes: said once, the browser's own pop never slid twice");
  g2.off();
  R.go(B);
  flush();
  dirs.length = 0;
  assert.equal(R.back(), true);
  await settle();
  assert.deepEqual(dirs, ["pop"], "the mark was taken by the move it landed as");
});

test("N9b: a guard that says yes at once keeps every move synchronous and its way said once", async () => {
  const R = await routeAt("#/", { phone: true });
  R.beforeLeave(() => true);
  const dirs = heard(R);
  R.go(A);
  R.go(B);
  assert.deepEqual(dirs, ["push", "push"]);
  assert.equal(R.back(), true);
  await settle();
  assert.deepEqual(dirs, ["push", "push", "pop"]);
});

// ------------------------------------------------------------------ 2. sharedSurface.tsx: surfaceStays

/** A function (or const) of a module's source, compiled on its own: `deps` are names it reads, from `globalThis`. */
async function pick(path, names, deps = []) {
  const text = source(path);
  const parts = names.map((name) => {
    const start = text.search(new RegExp(`export (async )?(function|const) ${name}\\b`));
    assert.ok(start >= 0, `${name} in ${path}`);
    // The declaration runs to its first line that closes at column 0 (a function) or ends in `;` at depth 0 (a const).
    let depth = 0;
    let i = start;
    for (; i < text.length; i++) {
      const ch = text[i];
      if (ch === "{" || ch === "(" || ch === "[") depth++;
      else if (ch === "}" || ch === ")" || ch === "]") {
        depth--;
        if (depth === 0 && ch === "}" && text[i + 1] === "\n" && /function/.test(text.slice(start, start + 40))) break;
      } else if (ch === ";" && depth === 0) break;
    }
    return text.slice(start, i + 1);
  });
  const head = deps.map((d) => `const ${d} = globalThis.__dep_${d};`).join("\n");
  const js = ts.transpileModule(`${head}\n${parts.join("\n")}`, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  return import(`data:text/javascript;base64,${Buffer.from(js).toString("base64")}`);
}

const beside = await load("thread/besideStore");
globalThis.__dep_sameTarget = beside.sameTarget;
const { surfaceStays } = await pick("deliverables/sharedSurface.tsx", ["surfaceStays"], ["sameTarget"]);

test("surfaceStays: the same file, View or thread keeps the surface; another screen does not", () => {
  const target = { kind: "deliverable", id: "del_a" };
  const ctx = { phone: false, target, besideOf: () => null };
  const D = (id, extra = {}) => P("prj_1", { kind: "deliverable", id, ...extra });
  assert.equal(surfaceStays(D("del_a", { view: "compare" }), D("del_a"), ctx), true, "Expanded ↔ Compare of the same file");
  assert.equal(surfaceStays(D("del_a", { note: "dn_1" }), D("del_a"), ctx), true, "a note opened on it");
  assert.equal(surfaceStays(D("del_b"), D("del_a"), ctx), false, "another file");
  assert.equal(surfaceStays(D("del_a", { page: true }), D("del_a"), ctx), false, "a page of the same id is another file");
  const V = (slug, project = "prj_1") => P(project, { kind: "view", slug });
  assert.equal(surfaceStays(V("plan"), V("plan"), ctx), true, "the same pinned View");
  assert.equal(surfaceStays(V("plan", "prj_2"), V("plan"), ctx), false, "another project's View");
  assert.equal(surfaceStays(V("other"), V("plan"), ctx), false);
  const T = (id) => P("prj_1", { kind: "thread", id });
  assert.equal(surfaceStays({ ...T("thr_1"), screen: { kind: "thread", id: "thr_1", lineage: true } }, T("thr_1"), ctx), true, "the same thread: its Side Panel stays");
  assert.equal(surfaceStays(T("thr_2"), T("thr_1"), ctx), false, "another thread");
  assert.equal(surfaceStays(P("prj_1", { kind: "none" }), D("del_a"), ctx), false, "the project's Home");
  assert.equal(surfaceStays(P(null, { kind: "new" }), D("del_a"), ctx), false, "Start thread's new draft");
});

test("surfaceStays: Expanded ↔ the Side Panel holding the same file keeps it in every browser, never on a phone", () => {
  const target = { kind: "deliverable", id: "del_a" };
  const besideOf = (t) => (t === "thr_1" ? { target: { kind: "deliverable", id: "del_a" } } : t === "thr_2" ? { target: { kind: "deliverable", id: "del_z" } } : null);
  const desk = { phone: false, target, besideOf };
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  const T1 = P("prj_1", { kind: "thread", id: "thr_1" });
  const T2 = P("prj_1", { kind: "thread", id: "thr_2" });
  assert.equal(surfaceStays(T1, D, desk), true, "Expanded → the thread with it beside");
  assert.equal(surfaceStays(D, T1, desk), true, "the Side Panel → Expanded of the same file");
  assert.equal(surfaceStays(T2, D, desk), false, "a thread with another file beside");
  assert.equal(surfaceStays(P("prj_1", { kind: "deliverable", id: "del_z" }), T1, desk), false, "Expanded of another file");
  assert.equal(surfaceStays(T1, D, { ...desk, phone: true }), false, "a phone never hands off");
  assert.equal(surfaceStays(T1, D, { ...desk, target: null }), false, "nothing shown: nothing kept");
  const page = { ...desk, target: { kind: "page", page: "pag_1" } };
  assert.equal(surfaceStays(P("prj_1", { kind: "deliverable", id: "pag_1", page: true }), T1, page), true, "a page Expanded from beside");
});

// ------------------------------------------------------------------ 3. the wiring, read as source

const strip = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

test("one leave guard for every shared-surface host: clean or kept goes at once, else its close steps", () => {
  const s = strip(source("deliverables/sharedSurface.tsx"));
  assert.match(s, /onSettled\(\(\) => beforeLeave\(surfaceLeaves\)\)/, "registered once, by the one host the app mounts");
  const body = s.slice(s.indexOf("function surfaceLeaves"), s.indexOf("export function remountSurface"));
  assert.match(body, /claims\)\.length === 0 \|\| !save \|\| !check \|\| save\(\) === null\) return true/, "clean: true at once");
  assert.match(body, /surfaceStays\(next, from, \{ phone: untrack\(phone\), target,/);
  assert.match(body, /return check\(\);/, "any other exit: the close steps");
});

test("DeliverableSurface: a yes to the close steps stands for its move once; Start thread asks before any draft", () => {
  const s = strip(source("deliverables/DeliverableSurface.tsx"));
  const steps = s.slice(s.indexOf("const closeSteps = oneAtATime(async"), s.indexOf("props.closeCheck?.(closeSteps)"));
  assert.match(steps, /if \(closeApproved\) return true;/);
  assert.match(steps, /const dirty = guards\.size > 0 && unsavedNow\(\) !== null;/);
  assert.match(steps, /if \(ok && dirty\) \{\s*closeApproved = true;/);
  assert.match(s, /const requestClose = async \(\) => \{\s*if \(!props\.closeKeeps && !\(await closeSteps\(\)\)\) return;/, "Close runs the same steps, unless it closes nothing");
  assert.match(s, /if \(!detail\?\.reset && isDirty\(state\)\) forgetApproval\(\);/, "new unsaved edits are asked about again");
  assert.match(s, /onCleanup\(\(\) => \{\s*forgetApproval\(\);\s*props\.closeCheck\?\.\(null\);/, "the surface gone");
  const send = s.slice(s.indexOf("const sendAllNow = async"), s.indexOf("const flushEdits = async"));
  const guard = send.indexOf("if ((keepEdits || unsavedNow() !== null) && !(await closeSteps())) return false;");
  assert.ok(guard > 0, "Start thread asks first");
  assert.ok(guard < send.indexOf("await props.onStartThread("), "before the host seeds a draft or moves");
  assert.match(s, /if \(\(await sendQueued\(line, null\)\) === false\) return;\s*setAskedAgain\(true\);/, "Ask again after a no stays offered (M5)");
  assert.match(s, /const sendAll = \(text: string, about: DeliverableSelector \| null\): Promise<void> => \{\s*return sendQueued\(text, about\)\.then\(\(\) => undefined\);/, "sendAll keeps its shape");
});

test("Files: the reader's save state and close steps guard every way out, Start thread included", () => {
  const s = strip(source("files/Files.tsx"));
  assert.match(s, /saveCheck=\{\(c\) => \(readerSave = c\)\}/);
  assert.match(s, /closeCheck=\{\(c\) => \(readerCheck = c\)\}/);
  const guard = s.slice(s.indexOf("beforeLeave((next) =>"), s.indexOf("const leaveFile = async"));
  assert.match(guard, /if \(!f \|\| !readerSave \|\| readerSave\(\) === null\) return true;/, "clean: at once");
  assert.match(guard, /next\.screen\.kind === "files" && next\.screen\.node === untrack\(nodeId\) && plainPath\(next\.screen\.path \?\? ""\) === f\) return true;/, "the same file another way");
  assert.match(guard, /return readerLeaves\(\);/);
  const start = s.slice(s.indexOf("const startThread = async"), s.indexOf("const copyPath"));
  assert.ok(start.indexOf("if (!(await readerLeaves())) return;") < start.indexOf("seedNewDraft("), "asked before a draft is seeded");
  assert.match(start, /try \{[\s\S]*\} catch \(e\) \{\s*[\s\S]*toast\(\{ text:[^}]*tone: "fault" \}\);/, "a throw is said, never an unhandled rejection (M6)");
  assert.match(s, /onStartThread=\{\(text, about\) => \(startThread\(s, text, about\), Promise\.resolve\(null\)\)\}/);
});

// ------------------------------------------------------------------ 4. DeliverablePage: every Back asks the surface first

// Review 1 (#40091) of wave #38479: with a Deliverable Expanded (`DeliverablePage`), the route's own Back (`goBack()`: a
// swipe, Android's), Cmd+[ (`navKeys`, the app's `back`) and the browser's own Back must leave the page as a crumb does: the shared surface's one leave guard (`surfaceLeaves`) runs its close steps (an Office
// editor's unsaved edits saved first, R-5) before anything moves, and a no keeps the file where it is.

test("DeliverablePage over unsaved edits: the route's Back, Cmd+[ and the browser's Back each run the close steps first", async () => {
  for (const k of Object.keys(listeners)) delete listeners[k];
  phoneWide = false;
  asyncGo = false;
  stack = [{ state: null, url: "#/" }];
  at = 0;
  globalThis.location.hash = "#/";
  const [R, K] = await loadMany(["route", "shell/navKeys"], STUBS);
  const T = P("prj_1", { kind: "thread", id: "thr_1" });
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  R.go(T);
  R.go(D);
  await settle();
  entries.length = 0;
  // A stand-in for `surfaceLeaves` (module-private in `sharedSurface.tsx`, its module state the mounted host's): the
  // same composition, the real `surfaceStays` first, then the close steps (`closeSteps`, async: R-5 saves first)
  // answering what `answer` says, for the file Expanded on a desktop with nothing beside the thread. Its own body
  // (clean at once, `surfaceStays`, then `check()`) is pinned as source by "one leave guard for every shared-surface host".
  const ctx = { phone: false, target: { kind: "deliverable", id: "del_a" }, besideOf: () => null };
  const asked = [];
  let answer = false;
  R.beforeLeave((next, from) => {
    if (surfaceStays(next, from, ctx)) return true;
    asked.push([R.hashOf(from), R.hashOf(next)]);
    return Promise.resolve(answer);
  });
  const kept = (how) => {
    assert.deepEqual(R.place(), D, `${how}: the file stays`);
    assert.equal(location.hash, R.hashOf(D), `${how}: the address is the file's`);
    assert.equal(R.canGoBackHistory(), true, `${how}: the stack is as it was`);
  };

  // The route's own (a swipe, Android's): `goBack()`, no fallback.
  assert.equal(R.goBack(), true, "the route's Back is handled");
  await settle();
  assert.deepEqual(asked, [[R.hashOf(D), R.hashOf(T)]], "it asked the close steps, for the thread behind");
  assert.deepEqual(entries, [], "held: no step taken");
  kept("the route's Back");

  // Cmd+[, as the app installs the keys (`App.tsx`): over the route's own Back.
  const on = {};
  const win = { addEventListener: (t, f) => (on[t] = f), removeEventListener: (t) => delete on[t] };
  const doc = { querySelectorAll: () => [], activeElement: null };
  const stop = K.installNavKeys(win, doc, { back: R.back, forward: R.goForward, canBack: R.canGoBack, canForward: R.canGoForwardHistory });
  const press = () => {
    const e = { key: "[", code: "BracketLeft", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false, defaultPrevented: false, repeat: false, target: { closest: () => null }, prevented: false, preventDefault() { this.prevented = true; } };
    on.keydown(e);
    on.keyup?.();
    return e.prevented;
  };
  assert.equal(press(), true, "Cmd+[ is the app's: the browser's own Back never runs on top of it");
  await settle();
  assert.equal(asked.length, 2, "Cmd+[ asked the close steps");
  assert.deepEqual(entries, [], "held: no step taken");
  kept("Cmd+[");

  // The browser's own Back (its button, a trackpad swipe): asked at its hashchange, stepped back to the file when held.
  history.back();
  await settle();
  assert.equal(asked.length, 3, "the browser's Back asked the close steps once (the step back to the file asks nothing)");
  assert.deepEqual(entries, [["go", -1], ["go", 1]], "the browser's step, then one step back to the file");
  kept("the browser's Back");

  // A view of the same file (Compare) keeps the surface: nothing asked.
  R.go({ ...D, screen: { ...D.screen, view: "compare" } }, { replace: true });
  await settle();
  assert.equal(asked.length, 3, "Expanded ↔ Compare of the same file asks nothing");
  R.go(D, { replace: true });
  await settle();
  // The page's own Compare toggle (`DeliverablePage`'s `onPhase`): `replacePlace`, written over the entry in place.
  entries.length = 0;
  R.replacePlace({ ...D, screen: { ...D.screen, view: "compare" } });
  flush();
  assert.equal(location.hash, R.hashOf({ ...D, screen: { ...D.screen, view: "compare" } }), "Compare, by replacePlace");
  R.replacePlace(D);
  flush();
  await settle();
  assert.equal(asked.length, 3, "replacePlace's Expanded ↔ Compare asks nothing either");
  assert.deepEqual(entries.map(([k]) => k), ["replace", "replace"], "written over the entry: no step, no new entry");
  kept("replacePlace's Compare toggle");
  assert.deepEqual(R.previousPlace(), T, "Back still goes to the thread");

  // Saved (the close steps say yes): Cmd+[ leaves for the thread.
  answer = true;
  assert.equal(press(), true);
  await settle();
  assert.equal(asked.length, 4);
  assert.deepEqual(R.place(), T, "saved: Back lands on the thread");
  stop();
});

// Review 1 (#49491) M1: the browser's own Back (its button, a trackpad or edge swipe, Android's Back) landing while the
// close steps of the app's own Back are still asked (`asking`): the history and the cursor moved, the screen did not. A
// no steps the history back to the file, its stray hashchange asking nothing; a yes lands where the browser went, one
// entry back, never stepping again from the entry the browser already moved to (two back), on every surface.

/** Each surface's own Backs: the app's (`how`), and the browser's under it (drawn by the browser itself, or not). */
const SURFACES = [
  { name: "Desktop", phone: false, app: "goBack", drawn: false },
  { name: "iPad", phone: false, app: "back", drawn: true },
  { name: "Mobile", phone: true, app: "back", drawn: true },
  { name: "PWA", phone: true, app: "goBack", drawn: false },
];
/** The browser's own Back: its button or Android's (logged as a step), or an edge swipe the browser drew itself. */
const browserBack = (drawn) => (drawn ? moveTo(at - 1, { hasUAVisualTransition: true }) : history.back());

/** The entries up to C (the Inbox): on a phone a root, written over the first entry (#62368); else one of its own. */
const toC = (R, surface) => (surface.phone ? [R.hashOf(C)] : ["#/", R.hashOf(C)]);
/** C, then a thread T, then the file D Expanded over unsaved edits, every leave asked by the test's guard. */
async function fileOverThread(surface, opts = {}) {
  const R = await routeAt("#/", { phone: surface.phone, ...opts });
  const T = P("prj_1", { kind: "thread", id: "thr_1" });
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  R.go(C);
  R.go(T);
  R.go(D);
  await settle();
  const dirs = heard(R);
  const g = askingGuard(R);
  const appBack = () => (surface.app === "goBack" ? R.goBack() : R.back());
  return { R, T, D, dirs, g, appBack };
}

for (const surface of SURFACES) {
  test(`M1 ${surface.name}: the browser's Back during the app's Back's close steps, a no: the file stays, the history back on it`, async () => {
    const { R, T, D, dirs, g, appBack } = await fileOverThread(surface);
    assert.equal(appBack(), true, "the app's Back is handled");
    assert.equal(R.leaveCheckInFlight(), true, "its close steps asked");
    browserBack(surface.drawn);
    await settle();
    assert.equal(g.answers.length, 1, "the browser's Back meanwhile asked nothing a second time");
    assert.equal(location.hash, R.hashOf(T), "the browser moved its history");
    assert.deepEqual(R.place(), D, "the screen did not");
    entries.length = 0;
    await g.answer(false);
    assert.equal(location.hash, R.hashOf(D), "a no: the address is the file's again");
    assert.deepEqual(R.place(), D, "a no: the file stays");
    assert.deepEqual(entries, [["go", 1]], "one step back onto the file's own entry");
    assert.equal(g.answers.length, 1, "neither the stray hashchange nor the step back asked again");
    assert.deepEqual(R.previousPlace(), T, "the stack is as it was: Back still goes to the thread");
    assert.deepEqual(R.nextPlace(), null, "nothing ahead");
    assert.deepEqual(dirs, [], "nothing said");
    // The cursor stands on the file: the next Back, approved, lands one entry back.
    assert.equal(appBack(), true);
    await g.answer(true);
    assert.deepEqual(R.place(), T, "the next Back lands on the thread");
    assert.equal(location.hash, R.hashOf(T));
    assert.deepEqual(R.previousPlace(), C);
    g.off();
  });

  test(`M1 ${surface.name}: the browser's Back during the app's Back's close steps, a yes: lands one entry back, never two`, async () => {
    const { R, T, D, dirs, g, appBack } = await fileOverThread(surface);
    assert.equal(appBack(), true);
    browserBack(surface.drawn);
    await settle();
    entries.length = 0;
    await g.answer(true);
    assert.deepEqual(R.place(), T, "a yes: the thread the browser went to");
    assert.equal(location.hash, R.hashOf(T), "the address and the screen agree");
    assert.deepEqual(entries, [], "no step of the app's own on top of the browser's: no overshoot");
    assert.deepEqual(R.previousPlace(), C, "Back from here goes to C");
    assert.deepEqual(R.nextPlace(), D, "Forward still holds the file");
    assert.equal(g.answers.length, 1, "asked once");
    if (surface.phone) assert.deepEqual(dirs, [surface.drawn ? "none" : "pop"], "said once: a pop, never slid again over the browser's own");
    else assert.equal(dirs.length, 1, "said once");
    g.off();
    assert.equal(R.back(), true);
    await settle();
    assert.deepEqual(R.place(), C, "the stack is whole: the next Back lands on C");
  });
}

test("M1: a Back then a Forward of the browser's during the close steps leaves the app's own Back to run, once", async () => {
  const { R, T, D, g, appBack } = await fileOverThread(SURFACES[0]);
  assert.equal(appBack(), true);
  history.back();
  await settle();
  history.forward();
  await settle();
  assert.equal(location.hash, R.hashOf(D), "back on the file's entry");
  entries.length = 0;
  await g.answer(true);
  assert.deepEqual(R.place(), T, "the app's Back ran from the file: one entry back");
  assert.deepEqual(entries, [["go", -1]], "its own one step");
  assert.deepEqual(R.previousPlace(), C);
  assert.equal(g.answers.length, 1);
  g.off();
});

test("M1: the close steps failing (a rejected check) with the browser's Back meanwhile stays, the history back on the file", async () => {
  const { R, T, D, g } = await fileOverThread(SURFACES[0]);
  g.off();
  let fail;
  const off = R.beforeLeave(() => new Promise((_, no) => (fail = no)));
  assert.equal(R.goBack(), true);
  history.back();
  await settle();
  assert.equal(location.hash, R.hashOf(T));
  fail(new Error("save failed"));
  await settle();
  assert.equal(location.hash, R.hashOf(D), "back on the file's entry");
  assert.deepEqual(R.place(), D);
  assert.deepEqual(R.previousPlace(), T);
  off();
});

// Review 1 (#53818) R1 and m1 to m4: the browser's own Back over a check that answers at once (a refused save, then a
// Cancel) or between the traversal's popstate and its hashchange, in the order a browser runs them (`asyncGo`).

/** The browser's own Back in a later task: its button, or an edge swipe it drew itself. */
const laterBack = (drawn) => step(-1, drawn ? { hasUAVisualTransition: true } : undefined);
/** Runs `fn` right after the route heard the next popstate: before its hashchange, a later task. */
const atPopstate = (fn) => {
  const once = () => {
    listeners.popstate.splice(listeners.popstate.indexOf(once), 1);
    fn();
  };
  listeners.popstate.push(once);
};

for (const surface of SURFACES) {
  for (const [how, no] of [
    ["at once", () => false],
    ["in a microtask", () => Promise.resolve(false)],
    ["as a failed check", () => Promise.reject(new Error("save refused"))],
  ]) for (const late of [false, true]) {
    test(`R1 ${surface.name}: the browser's Back answered no ${how} asks once, and the stack stays whole, Forward included${late ? ", its hashchange after the step back" : ""}`, async () => {
      const { R, T, D, dirs, g } = await fileOverThread(surface, { asyncGo: true });
      g.off();
      // A screen ahead of the file: a second question used to step onto it and write the file over it.
      const X = P("prj_1", { kind: "thread", id: "thr_x" });
      R.go(X);
      laterBack(false);
      await settleAsync();
      assert.deepEqual(R.place(), D);
      dirs.length = 0;
      entries.length = 0;
      let asks = 0;
      const off = R.beforeLeave(() => (asks++, no()));
      const order = [];
      for (const k of ["popstate", "hashchange"]) listeners[k].push(() => order.push(k));
      lateHash = late;
      laterBack(surface.drawn);
      await settleAsync();
      if (late) assert.deepEqual(order, ["popstate", "popstate", "hashchange", "hashchange"], "the step back landed first");
      assert.equal(order.length, 4, "each heard once");
      assert.equal(asks, 1, "asked once");
      assert.equal(R.leaveCheckInFlight(), false);
      assert.deepEqual(entries, [["go", -1], ["go", 1]], "the browser's step, then one step back onto the file");
      assert.equal(location.hash, R.hashOf(D));
      assert.deepEqual(R.place(), D, "the file stays");
      assert.deepEqual(R.previousPlace(), T);
      assert.deepEqual(R.nextPlace(), X, "Forward still holds the screen ahead");
      assert.deepEqual(stack.map((e) => e.url), [...toC(R, surface), R.hashOf(T), R.hashOf(D), R.hashOf(X)], "no entry written over");
      assert.deepEqual(dirs, [], "nothing said");
      // Nothing is left armed: the next Back asks again, once.
      laterBack(surface.drawn);
      await settleAsync();
      assert.equal(asks, 2, "a second Back is a second question");
      assert.deepEqual(R.place(), D);
      off();
      lateHash = false;
      laterBack(surface.drawn);
      await settleAsync();
      assert.deepEqual(R.place(), T, "let go: Back goes back");
    });
  }

  for (const [how, no] of [
    ["at once", () => false],
    ["in a microtask", () => Promise.resolve(false)],
  ]) {
    test(`R1 ${surface.name}: a second Back landing before the step back's own hashchange, both answered no ${how}, asks once each and writes over no entry`, async () => {
      const { R, T, D, dirs, g } = await fileOverThread(surface, { asyncGo: true });
      g.off();
      let asks = 0;
      const off = R.beforeLeave(() => (asks++, no()));
      const order = [];
      for (const k of ["popstate", "hashchange"]) listeners[k].push(() => order.push(k));
      // The step back's hashchange kept, the second Back pressed as its popstate is heard and landing first.
      listeners.popstate.push(() => {
        lateHash = order.filter((k) => k === "popstate").length === 2;
        if (lateHash) laterBack(surface.drawn);
      });
      laterBack(surface.drawn);
      await settleAsync();
      assert.equal(order.filter((k) => k === "popstate").length, 4, "two Backs, a step back each");
      assert.equal(asks, 2, "each Back asked once");
      assert.equal(R.leaveCheckInFlight(), false);
      assert.equal(location.hash, R.hashOf(D));
      assert.deepEqual(R.place(), D, "the file stays");
      assert.deepEqual(R.previousPlace(), T);
      assert.deepEqual(stack.map((e) => e.url), [...toC(R, surface), R.hashOf(T), R.hashOf(D)], "no entry written over");
      assert.deepEqual(dirs, [], "nothing said");
      off();
    });
  }

  for (const [yes, late] of [[false, false], [false, true], [true, false]]) {
    test(`m1 ${surface.name}: the app's Back answered ${yes ? "yes" : "no"} between the browser's popstate and its hashchange${late ? ", that after the step back" : ""}`, async () => {
      const { R, T, D, dirs, g, appBack } = await fileOverThread(surface, { asyncGo: true });
      assert.equal(appBack(), true);
      let hash = null;
      entries.length = 0;
      lateHash = late;
      atPopstate(() => ((hash = location.hash), g.answers[0](yes)));
      laterBack(surface.drawn);
      await settleAsync();
      assert.equal(hash, R.hashOf(T), "answered with the browser's Back landed");
      assert.equal(g.answers.length, 1, "its hashchange asked nothing again");
      assert.deepEqual(R.place(), yes ? T : D);
      assert.equal(location.hash, R.hashOf(yes ? T : D), "the address and the screen agree");
      assert.deepEqual(entries, yes ? [["go", -1]] : [["go", -1], ["go", 1]], "a yes steps no further; a no takes one step back onto the file");
      assert.deepEqual(R.previousPlace(), yes ? C : T);
      assert.deepEqual(R.nextPlace(), yes ? D : null);
      assert.equal(dirs.length, yes ? 1 : 0);
      g.off();
    });
  }

  test(`m3 ${surface.name}: Compare, then a revision picked while the browser's Back is asked: the latest is the file's on a no, and no other entry is written over`, async () => {
    for (const started of ["browser", "app"]) {
      for (const yes of [false, true]) {
        const { R, T, D, g, appBack } = await fileOverThread(surface, { asyncGo: true });
        if (started === "app") assert.equal(appBack(), true);
        laterBack(surface.drawn);
        await settleAsync();
        assert.equal(R.leaveCheckInFlight(), true);
        assert.equal(location.hash, R.hashOf(T), "the browser stands on the thread's entry");
        entries.length = 0;
        R.replacePlace({ ...D, screen: { ...D.screen, view: "compare" } });
        const rev = { ...D, screen: { ...D.screen, rev: "2" } };
        R.replacePlace(rev);
        flush();
        assert.deepEqual(entries, [], "nothing written over the thread's entry");
        assert.deepEqual(R.place(), D);
        g.answers[0](yes);
        await settleAsync();
        assert.equal(g.answers.length, 1);
        assert.deepEqual(R.place(), yes ? T : rev, `${started}, ${yes}: never past the thread`);
        assert.equal(location.hash, R.hashOf(yes ? T : rev));
        assert.deepEqual(stack.map((e) => e.url), [...toC(R, surface), R.hashOf(T), R.hashOf(yes ? D : rev)], "every other entry is as it was");
        g.off();
        // Nothing is kept for a later answer: the next no leaves the file as it is.
        if (yes) continue;
        const off = R.beforeLeave(() => false);
        laterBack(surface.drawn);
        await settleAsync();
        off();
        assert.deepEqual(R.place(), rev);
      }
    }
  });
}

test("#54367 n2: a pick taken back while the browser's Back is asked, or made again once the browser is on the file, is the one that counts", async () => {
  const at = (D, extra) => ({ ...D, screen: { ...D.screen, ...extra } });
  for (const [how, then, want] of [
    ["taken back", (R, D) => R.replacePlace(D), {}],
    ["the browser on the file again", async (R, D) => (step(1), await settleAsync(), R.replacePlace(at(D, { rev: "2" }))), { rev: "2" }],
    ["the browser on the file again, nothing more picked", async () => (step(1), await settleAsync()), { view: "compare" }],
  ]) for (const started of ["browser", "app"]) {
    const { R, T, D, g, appBack } = await fileOverThread(SURFACES[0], { asyncGo: true });
    if (started === "app") assert.equal(appBack(), true);
    laterBack(false);
    await settleAsync();
    R.replacePlace(at(D, { view: "compare" }));
    await then(R, D);
    g.answers[0](false);
    await settleAsync();
    const said = `${started}, ${how}`;
    assert.deepEqual(R.place(), at(D, want), said);
    assert.equal(location.hash, R.hashOf(at(D, want)), said);
    assert.deepEqual(stack.map((e) => e.url), [...toC(R, SURFACES[0]), R.hashOf(T), R.hashOf(at(D, want))], said);
    assert.equal(g.answers.length, 1, said);
    g.off();
  }
});

test("m3: Compare while the app's own Back is asked, the browser still on the file, is written in place as ever", async () => {
  const { R, T, D, g, appBack } = await fileOverThread(SURFACES[0], { asyncGo: true });
  const compare = { ...D, screen: { ...D.screen, view: "compare" } };
  assert.equal(appBack(), true);
  R.replacePlace(compare);
  flush();
  assert.deepEqual(R.place(), compare);
  assert.equal(location.hash, R.hashOf(compare));
  g.answers[0](true);
  await settleAsync();
  assert.deepEqual(R.place(), T, "a yes: one entry back");
  assert.deepEqual(R.nextPlace(), compare);
  g.off();
});

test("m2: the browser's Back during the check of another move wins on a yes: that move is dropped, its brief too", async () => {
  const X = P("prj_1", { kind: "thread", id: "thr_x" });
  for (const [name, move] of [
    ["go", (R) => R.go(X)],
    ["discussBrief", (R) => R.discussBrief({ project: "prj_1", kind: "New role", title: "t", facts: [], instruction: "i" })],
  ]) {
    const { R, T, D, g } = await fileOverThread(SURFACES[0], { asyncGo: true });
    move(R);
    assert.equal(R.leaveCheckInFlight(), true, name);
    laterBack(false);
    await settleAsync();
    g.answers[0](true);
    await settleAsync();
    assert.deepEqual(R.place(), T, `${name}: lands where the browser went`);
    assert.equal(location.hash, R.hashOf(T));
    assert.deepEqual(R.nextPlace(), D, `${name}: no entry pushed`);
    assert.equal(R.brief(), null, `${name}: no brief taken`);
    assert.equal(g.answers.length, 1);
    g.off();
  }
});

test("m4: a check the browser's Back started keeps the drawn mark of the latest traversal, as one the app's Back started", async () => {
  for (const started of ["browser", "app"]) {
    for (const [first, last] of [[true, false], [false, true]]) {
      const { R, dirs, g, appBack } = await fileOverThread(SURFACES[2], { asyncGo: true });
      if (started === "app") assert.equal(appBack(), true);
      laterBack(first);
      await settleAsync();
      laterBack(last);
      await settleAsync();
      assert.equal(g.answers.length, 1);
      g.answers[0](true);
      await settleAsync();
      assert.deepEqual(R.place(), C, "both steps back taken");
      assert.equal(location.hash, R.hashOf(C));
      assert.equal(dirs.length, 1);
      if (last) assert.deepEqual(dirs, ["none"], `${started}: the latest was drawn by the browser`);
      else assert.deepEqual(dirs, ["pop"], `${started}: the latest was not drawn: the app's own pop`);
      g.off();
    }
  }
});

// Backs landing while the step back a no takes is on its way (#56669), over a clock of the test's own. What becomes of
// that step is the browser's: `order` (Firefox) lands every traversal in the order asked, each from the entry the one
// before went to; `crossed` (Firefox too, now and then) reads the entry a step forward goes from a moment before it lands, so
// a Back asked beside it may land in between; `latest` (WebKit) keeps only the latest asked, so a Back
// lands and the step never does; `either` (Chromium) does one or the other. A traversal past either end lands nowhere.

const ENGINES = ["order", "crossed", "latest", "either"];
/** The last timer `clocked` gave out, never given again: the route may yet clear one of an earlier clock's. */
let timers = 0;
/** Runs `body` with the route's timers and the history's landings on one clock, the moves of `seed` ever the same. */
async function clocked(kind, seed, body) {
  const real = globalThis.setTimeout;
  const realClear = globalThis.clearTimeout;
  const breath = () => new Promise((r) => setImmediate(r));
  let state = seed;
  // mulberry32: a small seeded generator.
  const rand = () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const upTo = (n) => Math.floor(rand() * (n + 1));
  let now = 0;
  const queue = new Map();
  const later = (f, ms = 0) => (queue.set(++timers, { at: now + ms, f }), timers);
  // Landings, and hashchanges among themselves, keep the order they were made in.
  let landBy = 0;
  let hashBy = 0;
  const asked = [];
  const land = (to) => {
    at = to;
    const was = location.hash;
    location.hash = stack[at].url;
    clock.landed++;
    for (const f of listeners.popstate) f();
    if (location.hash === was) return;
    hashBy = Math.max(hashBy, now + upTo(6));
    later(() => listeners.hashchange.forEach((f) => f({})), hashBy - now);
  };
  const clock = {
    rand,
    upTo,
    later,
    landed: 0,
    /** The next `lost` steps are never taken, as by a browser that will not step. */
    lost: 0,
    /**
     * The next step lands `ms` after it is asked, whatever is asked or lands meanwhile: on the entry it was asked for, or
     * (`moved`) as far from the one the browser stands on by then.
     */
    late: null,
    go(n) {
      if (clock.lost > 0) return void clock.lost--;
      if (clock.late) {
        const { ms, moved } = clock.late;
        const on = at;
        clock.late = null;
        return void later(() => land((moved ? at : on) + n), ms);
      }
      if (kind === "latest" || (kind === "either" && rand() < 0.5)) for (const k of asked.splice(0)) queue.delete(k);
      let from = null;
      const crosses = kind === "crossed" && n > 0;
      if (crosses) later(() => (from = at), upTo(4));
      else landBy = Math.max(landBy, now + 1 + upTo(4));
      const k = later(() => {
        asked.splice(asked.indexOf(k), 1);
        const to = (from ?? at) + n;
        if (to < 0 || to >= stack.length || n === 0) return;
        land(to);
      }, crosses ? 4 + upTo(4) : landBy - now);
      asked.push(k);
    },
    /** Nothing asked from now on lands for `ms`, then all of it at once, as by a browser held up. */
    stall(ms) {
      landBy = Math.max(landBy, now + ms);
    },
    /** Everything asked, run in time's order, up to `ms` from now (all of it when left out). */
    async run(ms = Infinity) {
      const end = now + ms;
      for (;;) {
        await breath();
        const next = [...queue].sort(([i, a], [j, b]) => a.at - b.at || i - j)[0];
        if (!next || next[1].at > end) break;
        queue.delete(next[0]);
        now = Math.max(now, next[1].at);
        next[1].f();
      }
      if (end !== Infinity) now = end;
      flush();
    },
  };
  globalThis.setTimeout = later;
  globalThis.clearTimeout = (k) => void queue.delete(k);
  engine = clock;
  try {
    return await body(clock);
  } finally {
    engine = null;
    globalThis.setTimeout = real;
    globalThis.clearTimeout = realClear;
  }
}
const thread = (id) => P("prj_1", { kind: "thread", id: `thr_${id}` });
/** The longest a slow guard of a random run takes to answer: well past a way back given up (1.4 s) and a step lapsed (1.5 s). */
const SLOW = 4000;
/** The browser opened anew at Home, over the route already loaded: its stack a new one. */
function reopened() {
  stack = [{ state: null, url: "#/" }];
  at = 0;
  location.hash = "#/";
  for (const f of listeners.popstate) f();
}
/** C, then the threads `behind`, the file D, and the threads `ahead` of it: the file shown. */
async function fileAmong(R, clock, behind, ahead) {
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  for (const p of [C, ...behind.map(thread), D, ...ahead.map(thread)]) R.go(p);
  await clock.run();
  if (ahead.length) history.go(-ahead.length);
  await clock.run();
  assert.deepEqual(R.place(), D);
  entries.length = 0;
  clock.landed = 0;
  return { D, urls: stack.map((e) => e.url) };
}
/** The screen, the address, the entry the browser stands on and the ones either side of it, all agreeing. */
function agrees(R, urls, said) {
  assert.deepEqual(stack.map((e) => e.url), urls, `${said}: no entry written over`);
  assert.equal(R.hashOf(R.place()), location.hash, `${said}: the address and the screen agree`);
  assert.equal(R.leaveCheckInFlight(), false, `${said}: nothing left asking`);
  const hash = (p) => (p ? R.hashOf(p) : null);
  assert.deepEqual([hash(R.previousPlace()), hash(R.nextPlace())], [urls[at - 1] ?? null, urls[at + 1] ?? null], `${said}: Back and Forward say the entries either side`);
}
const NOES = [
  ["at once", () => false],
  ["in a microtask", () => Promise.resolve(false)],
  ["as a failed check", () => Promise.reject(new Error("save refused"))],
];

test("#60015 n3: a timer of an earlier clock, cleared late, never takes one of a later clock's away", async () => {
  let stale;
  await clocked("order", 1, async (clock) => {
    stale = [setTimeout(() => {}, 1), setTimeout(() => {}, 1)];
    await clock.run();
  });
  await clocked("order", 1, async (clock) => {
    let ran = 0;
    for (const _ of stale) setTimeout(() => ran++, 1);
    for (const k of stale) clearTimeout(k);
    await clock.run();
    assert.equal(ran, stale.length);
  });
});

for (const surface of SURFACES) {
  for (const [how, no] of NOES) {
    test(`#56669 ${surface.name}: Backs pressed together, all answered no ${how}, write over no entry, whatever becomes of the step back`, async () => {
      const R = await routeAt("#/", { phone: surface.phone });
      const dirs = heard(R);
      for (const kind of ENGINES) for (const backs of [2, 3]) for (const gap of [0, 1, 3]) for (let seed = 1; seed <= 4; seed++) {
        const said = `${kind}, ${backs} Backs ${gap} ms apart, seed ${seed}`;
        reopened();
        await clocked(kind, seed, async (clock) => {
          const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
          dirs.length = 0;
          let asks = 0;
          const off = R.beforeLeave(() => (asks++, no()));
          for (let i = 0; i < backs; i++) clock.later(() => history.back(), i * gap);
          await clock.run();
          assert.deepEqual(R.place(), D, `${said}: the file stays`);
          agrees(R, urls, said);
          assert.ok(asks >= 1 && asks <= backs, `${said}: at most one question for each Back, not ${asks}`);
          assert.deepEqual(dirs, [], `${said}: nothing said`);
          // Nothing is left armed: let go, Back and Forward go where they say.
          off();
          history.back();
          await clock.run();
          assert.deepEqual(R.place(), thread("t"), `${said}: then Back goes back`);
          history.go(2);
          await clock.run();
          assert.deepEqual(R.place(), thread("x"), `${said}: and Forward to the screen that was ahead`);
          agrees(R, urls, said);
        });
      }
    });
  }

  test(`m1 ${surface.name}: a Back, its step back and a second Back all landed before the first's hashchange: one question each`, async () => {
    const { R, T, D, dirs, g } = await fileOverThread(surface, { asyncGo: true });
    g.off();
    let asks = 0;
    const off = R.beforeLeave(() => (asks++, false));
    const order = [];
    for (const k of ["popstate", "hashchange"]) listeners[k].push(() => order.push(k));
    lateHash = Infinity;
    listeners.popstate.push(() => {
      if (order.length === 2) laterBack(surface.drawn);
      if (order.length !== 3) return;
      // The second Back landed: all three hashchanges come now, before the step back its own no takes.
      queueMicrotask(() => {
        lateHash = false;
        for (const changed of kept.splice(0)) changed();
      });
    });
    laterBack(surface.drawn);
    await settleAsync();
    assert.deepEqual(order, ["popstate", "popstate", "popstate", "hashchange", "hashchange", "hashchange", "popstate", "hashchange"], "three hashchanges waited, heard while the browser is on its way back");
    assert.equal(asks, 2, "each Back asked once");
    assert.deepEqual(R.place(), D);
    assert.equal(location.hash, R.hashOf(D));
    assert.deepEqual(R.previousPlace(), T);
    assert.deepEqual(stack.map((e) => e.url), [...toC(R, surface), R.hashOf(T), R.hashOf(D)], "no entry written over");
    assert.deepEqual(dirs, []);
    off();
  });
}

test("#56669: a Back let through while an earlier no is on its way back stays where it went", async () => {
  const R = await routeAt("#/");
  const dirs = heard(R);
  for (const kind of ENGINES) for (const wait of [0, 30, 900]) for (let seed = 1; seed <= 12; seed++) {
    const said = `${kind}, answered after ${wait} ms, seed ${seed}`;
    reopened();
    await clocked(kind, seed, async (clock) => {
      const { urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      const asked = [];
      const off = R.beforeLeave((next) => {
        asked.push(R.hashOf(next));
        return asked.length === 1 ? false : wait ? new Promise((r) => clock.later(() => r(true), wait)) : true;
      });
      dirs.length = 0;
      history.back();
      history.back();
      await clock.run();
      agrees(R, urls, said);
      // The second Back lands on `s`, or the browser took it from the file (the step back landed first).
      assert.equal(location.hash, asked.length === 2 ? asked[1] : R.hashOf(P("prj_1", { kind: "deliverable", id: "del_a" })), `${said}: on the screen that was asked for`);
      assert.equal(dirs.length, asked.length - 1, `${said}: the one move said once`);
      off();
    });
  }
});

test("#56669: traversals heard while a check still holds the page (Firefox under `window.confirm`) are one question", async () => {
  for (const started of ["browser", "app"]) for (const [yes, more] of [[false, 0], [false, 1], [true, 0], [true, 1]]) for (const promised of [false, true]) {
    const said = `${started}, ${yes ? "yes" : "no"}${promised ? " promised" : ""}, ${more} more Backs`;
    const { R, T, D, dirs, g } = await fileOverThread(SURFACES[0], { asyncGo: true });
    g.off();
    let asks = 0;
    const off = R.beforeLeave(() => {
      asks++;
      if (asks > 5) return true;
      // The dialog is open: the browser's Back lands, or the hashchange of the one asked for comes.
      if (started === "browser") for (const f of listeners.hashchange) f({});
      for (let i = started === "browser" ? 0 : -1; i < more; i++) {
        at--;
        location.hash = stack[at].url;
        for (const k of ["popstate", "hashchange"]) for (const f of listeners[k]) f({});
      }
      return promised ? Promise.resolve(yes) : yes;
    });
    if (started === "app") assert.equal(R.goBack(), true);
    else laterBack(false);
    await settleAsync();
    assert.equal(asks, 1, `${said}: asked once`);
    assert.equal(R.leaveCheckInFlight(), false, said);
    assert.deepEqual(R.place(), !yes ? D : more ? C : T, `${said}: a no stays, a yes goes where the browser went`);
    assert.equal(location.hash, R.hashOf(R.place()), said);
    assert.equal(dirs.length, yes ? 1 : 0, said);
    assert.deepEqual(stack.map((e) => e.url), ["#/", R.hashOf(C), R.hashOf(T), R.hashOf(D)], `${said}: no entry written over`);
    off();
  }
});

test("#56669: moves of the app's own asked while the browser is on its way back wait for it, or are dropped as Back is", async () => {
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  const N = thread("new");
  const compare = { ...D, screen: { ...D.screen, view: "compare" } };
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (let seed = 1; seed <= 6; seed++) {
    /** `move` made right after a no to the browser's Back, before the step back landed; the guard then lets go. */
    const during = (move, check) => (reopened(), clocked(kind, seed, async (clock) => {
      const { urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      const off = R.beforeLeave(() => false);
      history.back();
      listeners.popstate.push(function once() {
        listeners.popstate.splice(listeners.popstate.indexOf(once), 1);
        assert.equal(location.hash, R.hashOf(thread("t")), "the browser is still on the thread's entry");
        off();
        move(R);
      });
      await clock.run();
      check(R, urls);
    }));
    await during((R) => R.go(N), (R, urls) => {
      assert.deepEqual(R.place(), N);
      agrees(R, [...urls.slice(0, -1), R.hashOf(N)], `${kind}: go, from the file's entry`);
    });
    await during((R) => R.replacePlace(compare), (R, urls) => {
      assert.deepEqual(R.place(), compare);
      agrees(R, urls.map((u) => (u === R.hashOf(D) ? R.hashOf(compare) : u)), `${kind}: Compare, over the file's own entry`);
    });
    for (const back of [(R) => assert.equal(R.back(), true, "handled"), (R) => assert.equal(R.goBack(), true, "handled"), (R) => R.goForward()]) {
      await during(back, (R, urls) => {
        assert.deepEqual(R.place(), D);
        agrees(R, urls, `${kind}: the app's Back or Forward`);
      });
    }
  }
});

test("#56669: the app's Back asked as the step back lands is asked once: the held Back's late hashchange never ends its step", async () => {
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (let seed = 1; seed <= 24; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      let asks = 0;
      const off = R.beforeLeave(() => ++asks > 1);
      history.back();
      listeners.popstate.push(function home() {
        if (location.hash !== R.hashOf(D)) return;
        listeners.popstate.splice(listeners.popstate.indexOf(home), 1);
        assert.equal(R.goBack(), true);
      });
      await clock.run();
      const said = `${kind}, seed ${seed}`;
      assert.equal(asks, 2, `${said}: the browser's Back and the app's, once each`);
      assert.deepEqual(R.place(), thread("t"), said);
      agrees(R, urls, said);
      off();
    });
  }
});

test("#56669: a step back the browser never takes leaves nothing stuck: Back, Forward, a move or an address typed then goes", async () => {
  const N = thread("new");
  const typed = "#/p/prj_1/t/thr_typed";
  // Lost once or twice it is taken again; every time, it is given up.
  const R = await routeAt("#/");
  for (const lost of [1, 2, Infinity]) for (const soon of [true, false]) {
    for (const [name, then, lands] of [
      // From where the browser stands: the file once the step was taken again, else the thread behind it.
      ["Back", () => history.back(), (home) => (home ? thread("t") : thread("s"))],
      ["Forward", () => history.forward(), (home, D) => (home ? thread("x") : D)],
      ["Forward past the file", (home) => history.go(home ? 1 : 2), () => thread("x")],
      ["a move", () => R.go(N), () => N],
      ["an address typed", () => {
        // A browser's own: a new entry after the one it stands on, its popstate, then its hashchange.
        stack.splice(at + 1, Infinity, { state: null, url: typed });
        at = stack.length - 1;
        location.hash = typed;
        for (const f of listeners.popstate) f();
        for (const f of listeners.hashchange) f({});
      }, () => thread("typed")],
    ]) {
      const said = `${lost} lost, ${name} ${soon ? "at once" : "later"}`;
      reopened();
      await clocked("order", 1, async (clock) => {
        const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
        let asks = 0;
        const off = R.beforeLeave(() => (asks++, false));
        history.back();
        clock.lost = lost;
        await clock.run(soon ? 20 : Infinity);
        assert.equal(asks, 1, `${said}: asked once, however often the step is taken again`);
        assert.deepEqual(R.place(), D, `${said}: the file stays`);
        assert.deepEqual(stack.map((e) => e.url), urls, `${said}: no entry written over`);
        off();
        clock.lost = 0;
        const home = location.hash === R.hashOf(D);
        assert.equal(home, !soon && lost !== Infinity, `${said}: taken again, or given up`);
        then(home);
        await clock.run();
        assert.deepEqual(R.place(), lands(home, D), `${said}: lands where it goes`);
        assert.equal(location.hash, R.hashOf(lands(home, D)), said);
        // Nothing armed: a guard then is asked once, and its no holds.
        R.go(thread("last"));
        await clock.run();
        const again = [];
        const off2 = R.beforeLeave((next) => (again.push(R.hashOf(next)), false));
        history.back();
        await clock.run();
        off2();
        assert.equal(again.length, 1, `${said}: the next Back asks once`);
        assert.deepEqual(R.place(), thread("last"));
        assert.equal(location.hash, R.hashOf(thread("last")));
      });
    }
  }
});

test("#56669: a step back that lands short is taken again as it lands, never left to the wait", async () => {
  const R = await routeAt("#/");
  for (let seed = 1; seed <= 12; seed++) {
    reopened();
    await clocked("order", seed, async (clock) => {
      const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      const off = R.beforeLeave(() => false);
      history.back();
      history.back();
      // Two Backs, a step short and one more: 5 ms each at the most here, well inside the first wait (200 ms).
      await clock.run(60);
      assert.deepEqual(R.place(), D);
      agrees(R, urls, `seed ${seed}`);
      off();
      await clock.run();
    });
  }
});

test("#56669: steps taken again while the browser is held up, all landing at once, never leave it past the file", async () => {
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (const ms of [150, 250, 650, 1000]) for (const backs of [1, 2, 3]) for (let seed = 1; seed <= 6; seed++) {
    const said = `${kind}, held up ${ms} ms, ${backs} Backs, seed ${seed}`;
    reopened();
    await clocked(kind, seed, async (clock) => {
      const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x", "y"]);
      let asks = 0;
      const off = R.beforeLeave(() => (asks++, false));
      for (let i = 0; i < backs; i++) history.back();
      listeners.popstate.push(function held() {
        listeners.popstate.splice(listeners.popstate.indexOf(held), 1);
        clock.stall(ms);
      });
      await clock.run();
      assert.deepEqual(R.place(), D, `${said}: the file stays`);
      assert.ok(asks <= backs, `${said}: at most one question for each Back, not ${asks}`);
      agrees(R, urls, said);
      off();
    });
  }
});

test("#56669: a step gone past the file is stepped back as it lands, never left to the wait", async () => {
  const R = await routeAt("#/");
  await clocked("order", 1, async (clock) => {
    const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x", "y"]);
    const off = R.beforeLeave(() => false);
    for (let i = 0; i < 3; i++) history.back();
    await clock.run(4);
    // The step back (one entry), then the ones taken again from further behind: past the file, on `x`, at 650 ms.
    clock.stall(650);
    await clock.run(720);
    assert.deepEqual(R.place(), D);
    agrees(R, urls, "home within 70 ms of the browser going on");
    off();
    await clock.run();
  });
});

test("#56669: a step landing short on a slow browser is taken again, however long it had been waited for", async () => {
  const R = await routeAt("#/");
  await clocked("order", 1, async (clock) => {
    const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
    let asks = 0;
    const off = R.beforeLeave(() => (asks++, false));
    const went = [];
    const { go } = clock;
    // The first step back lands at 1 s, short of the file; the two taken again meanwhile (the last given 800 ms) never do.
    clock.go = (n) => {
      if (n > 0) went.push(n);
      if (n > 0 && went.length === 1) return void clock.later(() => go(n), 1000);
      if (n > 0 && went.length <= 3) return;
      go(n);
    };
    for (let i = 0; i < 3; i++) history.back();
    await clock.run();
    assert.deepEqual(went, [1, 3, 3, 2], "the step, twice again from the furthest Back, then from where the first landed");
    assert.equal(asks, 3, "each Back asked once");
    assert.deepEqual(R.place(), D);
    agrees(R, urls, "home");
    off();
  });
});

test("#56669: once the way back is given up, a traversal as long as a step it asked is the member's own, and asks", async () => {
  const R = await routeAt("#/");
  await clocked("order", 1, async (clock) => {
    const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
    const asked = [];
    const off = R.beforeLeave((next) => (asked.push(R.hashOf(next)), false));
    // Two Backs, each step back lost until it is given up: the browser on `s`, the file still shown.
    for (let i = 0; i < 2; i++) {
      history.back();
      clock.lost = Infinity;
      await clock.run();
      clock.lost = 0;
    }
    assert.equal(location.hash, R.hashOf(thread("s")));
    assert.deepEqual(R.place(), D);
    history.forward();
    await clock.run();
    assert.deepEqual(asked, ["t", "s", "t"].map((id) => R.hashOf(thread(id))), "each asked, the Forward to the thread too");
    assert.deepEqual(R.place(), D);
    agrees(R, urls, "then home");
    off();
  });
});

test("#56669: any run of the browser's traversals, however they and their hashchanges land, answered yes or no: the stack stays whole", async () => {
  const R = await routeAt("#/");
  for (const kind of ENGINES) {
    for (let seed = 1; seed <= 400; seed++) {
      reopened();
      await clocked(kind, seed, async (clock) => {
        const { D, urls } = await fileAmong(R, clock, ["q", "r", "s", "t"], ["x", "y"]);
        const yes = seed % 2 === 0 ? 0.3 : 0;
        let asks = 0;
        const off = R.beforeLeave(() => {
          asks++;
          const word = clock.rand() < yes;
          const how = clock.upTo(3);
          if (how === 0) return word;
          if (how === 1) return Promise.resolve(word);
          if (how === 2 && !word) return Promise.reject(new Error("save refused"));
          return new Promise((r) => clock.later(() => r(word), clock.upTo(clock.rand() < 0.2 ? SLOW : 12)));
        });
        const moves = [];
        let t = 0;
        for (let i = 2 + clock.upTo(3); i > 0; i--) {
          const by = [-1, -1, -1, 1, -2][clock.upTo(4)];
          moves.push(`${by}@${t}`);
          clock.later(() => history.go(by), t);
          t += clock.rand() < 0.1 ? 250 : clock.upTo(8);
        }
        const heldUp = clock.rand() < 0.2 ? 50 + clock.upTo(900) : 0;
        if (heldUp) clock.later(() => clock.stall(heldUp), clock.upTo(20));
        await clock.run();
        off();
        const said = `${kind}, seed ${seed}${heldUp ? `, held up ${heldUp} ms` : ""} (${moves.join(" ")})`;
        if (!yes) assert.deepEqual(R.place(), D, `${said}: the file stays`);
        agrees(R, urls, said);
        // Held up, a late step of ours and a Forward of the member's may go as far: one of them then asks once more.
        assert.ok(asks <= moves.length + (heldUp ? 1 : 0), `${said}: at most one question for each traversal, not ${asks}`);
      });
    }
  }
});

test("#57752 m1: an app move refused once the way back is given up keeps the file's entry: no later Back or Compare writes over another", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const N = thread("new");
  const R = await routeAt("#/");
  for (const by of [-1, 1]) for (const [how, no] of NOES) for (const queued of [false, true]) {
    /** The browser's own step refused, its step back never taken, then a `go` refused too: the file shown, the browser off it. */
    const givenUp = (body) => (reopened(), clocked("order", 1, async (clock) => {
      const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x", "y"]);
      const asked = [];
      const off = R.beforeLeave((next) => (asked.push(R.hashOf(next)), no()));
      history.go(by);
      clock.lost = Infinity;
      // Asked while the way back is still tried (run as it is given up), or after.
      if (queued) {
        await clock.run(20);
        R.go(N);
      }
      await clock.run();
      if (!queued) R.go(N);
      await clock.run();
      clock.lost = 0;
      const said = `${by}, ${how}, ${queued ? "queued" : "after"}`;
      assert.deepEqual(asked, [urls[at], R.hashOf(N)], `${said}: each asked once`);
      assert.deepEqual(R.place(), D, `${said}: the file stays`);
      assert.notEqual(location.hash, R.hashOf(D), `${said}: the browser off the file's entry`);
      await body({ clock, D, urls, asked, off, said });
      off();
    }));
    await givenUp(async ({ clock, D, urls, asked, said }) => {
      history.go(by);
      await clock.run();
      assert.equal(asked.length, 3, `${said}: the next one asks once`);
      assert.deepEqual(R.place(), D);
      agrees(R, urls, `${said}: then refused again`);
    });
    await givenUp(async ({ clock, urls, asked, said, D }) => {
      R.replacePlace(compare);
      flush();
      assert.deepEqual(R.place(), compare, `${said}: Compare up`);
      assert.deepEqual(stack.map((e) => e.url), urls, `${said}: Compare writes over no other entry`);
      const compared = urls.map((u) => (u === R.hashOf(D) ? R.hashOf(compare) : u));
      history.go(by);
      await clock.run();
      assert.equal(asked.length, 3, `${said}: the next one asks once, coming home nothing`);
      assert.deepEqual(R.place(), compare);
      agrees(R, compared, `${said}: Compare on the file's own entry once home`);
    });
    await givenUp(async ({ clock, off, urls, said }) => {
      off();
      const stood = at;
      R.go(N);
      await clock.run();
      assert.deepEqual(R.place(), N, `${said}: let through, it goes`);
      agrees(R, [...urls.slice(0, stood + 1), R.hashOf(N)], `${said}: from where the browser stands`);
      // Nothing of the way back is left: a no then comes back to N.
      const off2 = R.beforeLeave(() => false);
      history.back();
      await clock.run();
      off2();
      assert.deepEqual(R.place(), N);
      agrees(R, [...urls.slice(0, stood + 1), R.hashOf(N)], `${said}: a no then stays on it`);
    });
  }
});

test("#75019: a refused Back the browser never undoes: the screen shown keeps what it was opened under, and so does what it opens", async () => {
  const N = thread("new");
  for (const [what, to] of [["the screen shown pressed", null], ["another opened from it", N]]) for (const [how, no] of NOES) {
    const R = await routeAt("#/");
    const opened = [];
    R.registerStructure({
      above: (_p, under) => (under ? [under.at] : []),
      under: (_to, { from, under }) => (opened.push([from, under]), { at: from }),
    });
    await clocked("order", 1, async (clock) => {
      const said = `${what}, ${how}`;
      const { D } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      assert.deepEqual(R.currentUnder(), { at: thread("t") });
      const off = R.beforeLeave(no);
      history.back();
      clock.lost = Infinity;
      await clock.run();
      clock.lost = 0;
      off();
      assert.deepEqual([R.place(), location.hash], [D, R.hashOf(thread("t"))], `${said}: the file up, the browser on the thread behind it`);
      assert.deepEqual(R.currentUnder(), { at: thread("t") }, `${said}: never what the thread was opened under`);
      opened.length = 0;
      R.go(to ?? D);
      await clock.run();
      assert.deepEqual([R.place(), location.hash], [to ?? D, R.hashOf(to ?? D)], said);
      assert.deepEqual(R.currentUnder(), { at: to ? D : thread("t") }, said);
      assert.deepEqual(opened, to ? [[D, { at: thread("t") }]] : [], `${said}: opened from the file, under what it was`);
    });
  }
});

test("#57752 m1: Compare queued on a way back that is given up writes over no other entry", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const R = await routeAt("#/");
  reopened();
  await clocked("order", 1, async (clock) => {
    const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
    let asks = 0;
    const off = R.beforeLeave(() => (asks++, false));
    history.back();
    clock.lost = Infinity;
    await clock.run(20);
    R.replacePlace(compare);
    await clock.run();
    assert.deepEqual(R.place(), compare);
    assert.deepEqual(stack.map((e) => e.url), urls, "no entry written over while the browser is off the file's");
    // The member's own Forward comes home: nothing asked.
    clock.lost = 0;
    history.forward();
    await clock.run();
    assert.equal(asks, 1, "coming home asks nothing");
    assert.deepEqual(R.place(), compare);
    agrees(R, urls.map((u) => (u === R.hashOf(D) ? R.hashOf(compare) : u)), "home");
    off();
  });
});

test("#54367: Compare picked once a way back is given up, then the file left: Back and Forward say the address the browser holds", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const raw = P("prj_1", { kind: "deliverable", id: "del_a", rev: "2" });
  const R = await routeAt("#/");
  for (const [how, leave, refused = -1] of [
    ["the browser's Back", () => history.back()],
    ["the browser's Forward, past the file", () => history.go(2)],
    ["a go", () => R.go(thread("new"))],
    // Pushed after the entry past the file: the file's own stays in the stack.
    ["a go, a Forward refused", () => R.go(thread("new")), 1],
  ]) {
    reopened();
    await clocked("order", 1, async (clock) => {
      const { urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      let yes = false;
      const off = R.beforeLeave(() => yes);
      history.go(refused);
      clock.lost = Infinity;
      await clock.run();
      R.replacePlace(compare);
      R.replacePlace(raw);
      flush();
      assert.deepEqual(R.place(), raw, `${how}: shown`);
      assert.deepEqual(stack.map((e) => e.url), urls, `${how}: the browser off the file's entry, nothing written`);
      clock.lost = 0;
      yes = true;
      leave();
      await clock.run();
      agrees(R, stack.map((e) => e.url), how);
      if (refused > 0) {
        history.back();
        await clock.run();
        assert.equal(stack[at - 1].url, urls[at - 1], `${how}: beside the file's entry, as the browser holds it`);
        agrees(R, stack.map((e) => e.url), `${how}, then Back`);
      }
      off();
    });
  }
});

test("#60015 n2: Compare picked once a way back is given up, then the app's own Back or Forward onto the file: Compare stays, on the file's one entry", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const R = await routeAt("#/");
  for (const [by, home] of [[-1, () => R.goForward()], [1, () => R.back()]]) for (const [how, no] of NOES) for (const dropped of [0, 1]) {
    reopened();
    await clocked("order", 1, async (clock) => {
      const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x", "y"]);
      const said = `${by}, ${how}, ${dropped} dropped`;
      let asks = 0;
      const left = [];
      const off = R.beforeLeave(() => (asks++, no()));
      const offLeave = R.onLeave((next) => left.push(R.hashOf(next)));
      history.go(by);
      clock.lost = Infinity;
      await clock.run();
      R.replacePlace(compare);
      clock.lost = dropped;
      assert.equal(home(), true);
      await clock.run();
      const compared = urls.map((u) => (u === R.hashOf(D) ? R.hashOf(compare) : u));
      assert.deepEqual(R.place(), compare, `${said}: Compare stays`);
      agrees(R, compared, said);
      assert.deepEqual([asks, left], [1, []], `${said}: no screen left, nothing more asked`);
      off();
      offLeave();
      // Each way from there, one entry of the file.
      for (const step of [1, -1, -1]) {
        history.go(step);
        await clock.run();
        agrees(R, compared, `${said}, then ${step}`);
      }
    });
  }
});

test("#60015: a way back given up is over once the browser stands on another entry of the screen's address, a move refused there or not", async () => {
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const R = await routeAt("#/");
  for (const [how, no] of NOES) for (const move of ["none", "go", "go, the Back landing while asked"]) {
    reopened();
    await clocked("order", 1, async (clock) => {
      const said = `${how}, ${move}`;
      for (const p of [C, D, thread("s"), D, thread("x")]) R.go(p);
      await clock.run();
      history.back();
      await clock.run();
      const urls = stack.map((e) => e.url);
      let slow = false;
      const off = R.beforeLeave(() => (slow ? new Promise((r) => clock.later(() => r(no()), 50)) : no()));
      history.back();
      clock.lost = Infinity;
      await clock.run();
      clock.lost = 0;
      assert.deepEqual([R.place(), location.hash], [D, R.hashOf(thread("s"))], `${said}: given up`);
      slow = move.endsWith("asked");
      if (slow) R.go(thread("new"));
      history.back();
      await clock.run();
      if (move === "go") R.go(thread("new"));
      await clock.run();
      assert.equal(at, 2, `${said}: on the file's other entry`);
      R.replacePlace(compare);
      flush();
      assert.deepEqual(R.place(), compare, said);
      agrees(R, urls.with(2, R.hashOf(compare)), `${said}: Compare written where the browser stands`);
      off();
    });
  }
});

/** `move` made as a refused Back of the browser's lands, its step back still to land; then what `check` finds. */
const onTheWayBack = (R, kind, seed, guard, move, check) => (reopened(), clocked(kind, seed, async (clock) => {
  const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
  const asked = [];
  const off = R.beforeLeave((next, from) => {
    asked.push([R.hashOf(next), R.hashOf(from)]);
    return asked.length === 1 ? false : guard();
  });
  history.back();
  listeners.popstate.push(function once() {
    listeners.popstate.splice(listeners.popstate.indexOf(once), 1);
    assert.equal(location.hash, R.hashOf(thread("t")), "the browser is still on the thread's entry");
    move(D);
  });
  await clock.run();
  off();
  check({ D, urls, asked, said: `${kind}, seed ${seed}` });
}));

test("#57752 m2: a queued replacePlace never writes over the entry a queued go opened", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const raw = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare", rev: "2" });
  const N = thread("new");
  const R = await routeAt("#/");
  assert.notEqual(R.hashOf(compare), R.hashOf(raw), "two addresses of the one file");
  const over = (urls, D, to) => urls.map((u) => (u === R.hashOf(D) ? R.hashOf(to) : u));
  for (const kind of ENGINES) for (let seed = 1; seed <= 6; seed++) {
    await onTheWayBack(R, kind, seed, () => true, () => (R.go(N), R.replacePlace(compare)), ({ urls, said }) => {
      assert.deepEqual(R.place(), N, `${said}: go, then Compare: the new screen stays`);
      agrees(R, [...urls.slice(0, -1), R.hashOf(N)], said);
    });
    await onTheWayBack(R, kind, seed, () => false, () => (R.go(N), R.replacePlace(compare)), ({ D, urls, said }) => {
      assert.deepEqual(R.place(), compare, `${said}: go refused, then Compare: the file compared`);
      agrees(R, over(urls, D, compare), said);
    });
    await onTheWayBack(R, kind, seed, () => true, () => (R.replacePlace(compare), R.replacePlace(raw)), ({ D, urls, said }) => {
      assert.deepEqual(R.place(), raw, `${said}: two in a row: the latest`);
      agrees(R, over(urls, D, raw), said);
    });
    await onTheWayBack(R, kind, seed, () => true, () => (R.replacePlace(compare), R.go(N), R.replacePlace(raw)), ({ D, urls, said }) => {
      assert.deepEqual(R.place(), N, `${said}: one before the go is made, one after it dropped`);
      agrees(R, [...over(urls, D, compare).slice(0, -1), R.hashOf(N)], said);
    });
  }
});

test("#54367 n1: the address shown picked again on the way back takes back a Compare picked before it", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (let seed = 1; seed <= 6; seed++) {
    let file;
    await onTheWayBack(R, kind, seed, () => true, (D) => (R.replacePlace(compare), R.replacePlace(D)), ({ D, urls, asked, said }) => {
      assert.equal(asked.length, 1, `${said}: asked once`);
      assert.deepEqual(R.place(), D, `${said}: the file as it was, the latest pick`);
      agrees(R, urls, said);
    });
    // The second of the two while another Back is asked about.
    await onTheWayBack(R, kind, seed, () => (R.replacePlace(file), false), (D) => ((file = D), R.replacePlace(compare), history.back()), ({ D, urls, asked, said }) => {
      assert.equal(asked.length, 2, `${said}: each Back asked once`);
      assert.deepEqual(R.place(), D, `${said}: taken back while asked, the file as it was`);
      agrees(R, urls, said);
    });
  }
});

/**
 * A refused Back of the browser's; as it lands, its step back still to land (an odd `seed`: never taken, as WebKit drops it for
 * a later one, so each engine comes to a pick), `first` made and `back` more entries gone back.
 * That one asked, `pick` is made after `wait` ms: with the browser off the file, which it is on again before the answer, or
 * already on it (`home`). Then a no, and what `check` finds. Says whether it came to that: `pick` made on the file.
 */
const pickedWhileAskedAgain = async (R, kind, seed, { first, pick, wait = 3, back = 1, home = false }, check) => {
  reopened();
  return clocked(kind, seed, async (clock) => {
    const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
    const file = at;
    const toFile = () => at !== file && history.go(file - at);
    let asked = 0;
    let made = false;
    const off = R.beforeLeave((next) => {
      if (R.hashOf(next) === R.hashOf(thread("new"))) return true;
      if (++asked !== 2) return false;
      return new Promise((r) => {
        if (home) clock.later(toFile, 1);
        clock.later(() => {
          if ((at === file) !== home || R.place().screen.id !== D.screen.id) return;
          made = true;
          R.replacePlace(pick(D));
        }, wait);
        clock.later(toFile, wait + 20);
        clock.later(() => r(false), wait + 60);
      });
    });
    history.back();
    clock.lost = seed % 2;
    listeners.popstate.push(function once() {
      listeners.popstate.splice(listeners.popstate.indexOf(once), 1);
      first();
      clock.lost = 0;
      history.go(-back);
    });
    await clock.run();
    off();
    if (made) check({ D, urls, said: `${kind}, seed ${seed}, ${back} back, picked after ${wait} ms${home ? " on the file" : ""}` });
    return made;
  });
};

test("#54367: a pick kept while a second Back is asked waits behind the moves made before it: never over the screen a go opened, never behind an older one", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const raw = P("prj_1", { kind: "deliverable", id: "del_a", rev: "2" });
  const N = thread("new");
  const R = await routeAt("#/");
  for (const kind of ENGINES) {
    const made = [0, 0];
    for (let seed = 1; seed <= 12; seed++) for (const back of [1, 2]) {
      made[0] += await pickedWhileAskedAgain(R, kind, seed, { first: () => R.go(N), pick: () => compare, back }, ({ urls, said }) => {
        assert.deepEqual(R.place(), N, `${said}: the screen the go opened stays`);
        agrees(R, [...urls.slice(0, -1), R.hashOf(N)], said);
      });
      made[1] += await pickedWhileAskedAgain(R, kind, seed, { first: () => R.replacePlace(compare), pick: () => raw, back }, ({ D, urls, said }) => {
        assert.deepEqual(R.place(), raw, `${said}: Compare, then a revision: the latest`);
        agrees(R, urls.map((u) => (u === R.hashOf(D) ? R.hashOf(raw) : u)), said);
      });
    }
    assert.ok(made.every((n) => n > 0), `${kind}: each came to a pick made while the second Back is asked: ${made}`);
  }
});

test("#54367: the address shown picked again while a second Back is asked takes back a Compare that waits, however long it is asked and wherever the browser stands", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const R = await routeAt("#/");
  // A step back is waited for 200 ms, then given up while a check is on its way.
  for (const kind of ENGINES) for (const home of [false, true]) for (const wait of [30, 190, 210, 900]) {
    let made = 0;
    for (let seed = 1; seed <= 12; seed++) made += await pickedWhileAskedAgain(R, kind, seed, { first: () => R.replacePlace(compare), pick: (D) => D, wait, home }, ({ D, urls, said }) => {
      assert.deepEqual(R.place(), D, `${said}: the file as it was`);
      agrees(R, urls, said);
    });
    assert.ok(made > 0, `${kind}, ${wait} ms, ${home ? "on" : "off"} the file: came to a pick`);
  }
});

test("#101156: a revision, then the file's own address, both picked on the file while a second Back is asked, take back a Compare that waits", async () => {
  const compare = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
  const raw = P("prj_1", { kind: "deliverable", id: "del_a", rev: "2" });
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (const wait of [30, 190, 210, 900]) {
    let made = 0;
    for (let seed = 1; seed <= 12; seed++) made += await pickedWhileAskedAgain(R, kind, seed, { first: () => R.replacePlace(compare), pick: (D) => (R.replacePlace(raw), D), wait, home: true }, ({ D, urls, said }) => {
      assert.deepEqual(R.place(), D, `${said}: the file's own address, the latest pick`);
      agrees(R, urls, said);
    });
    assert.ok(made > 0, `${kind}, ${wait} ms: came to the picks`);
  }
});

test("#54367: a pick made by a guard that says yes at once is not kept for a later no", async () => {
  const R = await routeAt("#/", { asyncGo: true });
  for (const p of [C, B, A]) R.go(p);
  const urls = stack.map((e) => e.url);
  const yes = R.beforeLeave(() => (R.replacePlace(P("prj_1", { ...A.screen, view: "compare" })), true));
  history.back();
  await settleAsync();
  yes();
  assert.deepEqual(R.place(), B);
  const no = R.beforeLeave(() => false);
  history.back();
  await settleAsync();
  no();
  assert.deepEqual(R.place(), B, "the thread stays");
  agrees(R, urls, "a later no");
});

test("#57752 m3: a go queued behind one that steps back is not asked about the file already let go", async () => {
  const N = thread("new");
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (let seed = 1; seed <= 6; seed++) {
    await onTheWayBack(R, kind, seed, () => true, () => (R.go(thread("t"), { replace: true }), R.go(N)), ({ D, urls, asked, said }) => {
      const t = R.hashOf(thread("t"));
      assert.deepEqual(asked, [[t, R.hashOf(D)], [t, R.hashOf(D)], [R.hashOf(N), t]], `${said}: the Back, the first go, then the second, asked of the screen the first went to`);
      assert.deepEqual(R.place(), N, said);
      agrees(R, [...urls.slice(0, urls.indexOf(t) + 1), R.hashOf(N)], said);
    });
  }
});

// A step of the app's own still to land, or dropped by the browser (#107097): its screen is up before the browser is on its
// entry (`stepBy`), so for that while the browser stands on another entry than the screen's, as on the way back from a no.

/** C, the threads `behind`, the file and the thread x: the browser on the last of `behind`, the file the next one on. */
async function beforeFile(R, clock, behind = ["s", "t"]) {
  const { D, urls } = await fileAmong(R, clock, behind, ["x"]);
  history.back();
  await clock.run();
  entries.length = 0;
  clock.landed = 0;
  return { D, urls, home: urls.indexOf(R.hashOf(D)) };
}
/** A guard of the file's alone, as its editor's: `says` answers each, and what it was asked is kept. */
function fileGuard(R, D, says) {
  const asked = [];
  const off = R.beforeLeave((next, from) => (R.hashOf(from) !== R.hashOf(D) ? true : (asked.push(R.hashOf(next)), says())));
  return { asked, off };
}
const COMPARE = P("prj_1", { kind: "deliverable", id: "del_a", view: "compare" });
const REVISION = P("prj_1", { kind: "deliverable", id: "del_a", rev: "2" });
/** How a browser leaves the app's step behind for the member's Back: WebKit by itself, the others where the step is lost. */
const OVERTAKEN = [["latest", 0], ["latest", 1], ["order", 1], ["crossed", 1], ["either", 1]];

test("#107097: the browser's Back landing while a step of the app's is in flight asks the screen that step put up, and a no keeps it", async () => {
  const R = await routeAt("#/");
  for (const [kind, lost] of OVERTAKEN) for (const [how, no] of NOES) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${lost} lost, ${how}, seed ${seed}`;
      const { D, urls, home } = await beforeFile(R, clock);
      const g = fileGuard(R, D, no);
      clock.lost = lost;
      assert.equal(R.goForward(), true);
      flush();
      assert.deepEqual(R.place(), D, `${said}: the file up at once`);
      history.back();
      await clock.run();
      assert.deepEqual(g.asked, [R.hashOf(thread("s"))], `${said}: asked once, for where the browser went`);
      assert.deepEqual(R.place(), D, `${said}: the file stays`);
      assert.equal(at, home, `${said}: on its own entry`);
      agrees(R, urls, said);
      g.off();
    });
  }
});

test("#107097: that Back answered yes goes where the browser went, and no later landing of the app's step moves it", async () => {
  const R = await routeAt("#/");
  for (const [kind, lost] of OVERTAKEN) for (const wait of [0, 50, 700]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${lost} lost, answered after ${wait}, seed ${seed}`;
      const { D, urls } = await beforeFile(R, clock);
      const g = fileGuard(R, D, () => (wait ? new Promise((r) => clock.later(() => r(true), wait)) : true));
      clock.lost = lost;
      R.goForward();
      history.back();
      await clock.run();
      assert.equal(g.asked.length, 1, `${said}: asked once`);
      assert.deepEqual(R.place(), thread("s"), said);
      agrees(R, urls, said);
      g.off();
    });
  }
});

test("#107097: what was asked of the file while the app's step was in flight is kept through a refused Back", async () => {
  const R = await routeAt("#/");
  const N = thread("new");
  for (const [kind, lost] of OVERTAKEN) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${lost} lost, seed ${seed}`;
      const { D, urls, home } = await beforeFile(R, clock);
      const off = R.beforeLeave((next, from) => !R.hashOf(from).includes("del_a") || R.hashOf(next) === R.hashOf(N));
      const ran = [];
      clock.lost = lost;
      R.goForward();
      R.replacePlace(COMPARE);
      R.afterStep(() => ran.push(at));
      history.back();
      await clock.run();
      assert.deepEqual(R.place(), COMPARE, `${said}: Compare stays`);
      agrees(R, urls.with(home, R.hashOf(COMPARE)), `${said}: written on the file's entry alone`);
      assert.deepEqual(ran, [home], `${said}: what waited for the step runs once, the browser home`);
      off();
    });
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${lost} lost, seed ${seed}: a go`;
      const { urls, home } = await beforeFile(R, clock);
      const off = R.beforeLeave((next, from) => !R.hashOf(from).includes("del_a") || R.hashOf(next) === R.hashOf(N));
      clock.lost = lost;
      R.goForward();
      R.go(N);
      history.back();
      await clock.run();
      assert.deepEqual(R.place(), N, `${said}: made from the file once the browser is home`);
      agrees(R, [...urls.slice(0, home + 1), R.hashOf(N)], said);
      off();
    });
  }
});

test("#107097: a step the browser dropped, then its Back refused: no entry is written over", async () => {
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (const [how, no] of NOES) for (const pick of [null, COMPARE]) for (let seed = 1; seed <= 3; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${how}, ${pick ? "Compare" : "no pick"}, seed ${seed}`;
      const { D, urls, home } = await beforeFile(R, clock);
      clock.lost = 1;
      R.goForward();
      await clock.run();
      assert.deepEqual([R.place(), at, R.stepInFlight()], [D, home - 1, false], `${said}: dropped, its screen up`);
      if (pick) R.replacePlace(pick);
      flush();
      assert.deepEqual(stack.map((e) => e.url), urls, `${said}: nothing written where the browser stands`);
      const off = R.beforeLeave((_next, from) => (R.hashOf(from).includes("del_a") ? no() : true));
      history.back();
      await clock.run();
      off();
      assert.deepEqual(R.place(), pick ?? D, `${said}: the file stays`);
      assert.equal(at, home, `${said}: on its own entry`);
      agrees(R, urls.with(home, R.hashOf(pick ?? D)), said);
    });
  }
});

test("#107097: a close over a flow the browser dropped, then its Back refused: no entry of the flow's is written over but its first", async () => {
  const out = (item) => P("prj_1", { kind: "outcome", id: "out_1", ...(item ? { item } : {}) });
  const list = P("prj_1", { kind: "none" });
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (const [how, no] of NOES) {
    reopened();
    await clocked(kind, 1, async (clock) => {
      const said = `${kind}, ${how}`;
      for (const p of [thread("s"), out(), out("itm_1"), out("itm_2")]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      clock.lost = 1;
      R.closeTo(list, (p) => p.screen.kind === "outcome");
      await clock.run();
      assert.deepEqual([R.place(), at], [list, 4], `${said}: closed, the browser where it was`);
      const off = R.beforeLeave(no);
      history.back();
      await clock.run();
      off();
      assert.deepEqual([R.place(), at], [list, 2], said);
      agrees(R, urls.with(2, R.hashOf(list)), said);
    });
  }
});

test("#107472: a close asked about while the browser steps to another entry of the file's address: it goes from the entry the browser is on, and writes over none", async () => {
  const ofFile = (p) => p.screen.kind === "deliverable";
  const list = P("prj_1", { kind: "none" });
  const R = await routeAt("#/");
  // The file on `n` entries at one address, closed on the one `from`, the browser `by` away by the answer.
  for (const kind of ENGINES) for (const [n, from, by] of [[2, 1, -1], [2, 0, 1], [3, 2, -1], [3, 2, -2], [3, 1, 1], [3, 0, 2]]) for (const target of [thread("s"), list]) for (const word of [true, false]) {
    reopened();
    await clocked(kind, 1, async (clock) => {
      const said = `${kind}, ${n} entries, from ${from} by ${by}, to ${R.hashOf(target)}, a ${word ? "yes" : "no"}`;
      R.go(thread("s"));
      // Two addresses in turn, as one pressed again adds no entry; then each entry said as the same one.
      for (let i = 0; i < n; i++) R.go(i % 2 ? COMPARE : REVISION);
      await clock.run();
      for (let i = n - 1; i >= 0; i--) {
        R.replacePlace(COMPARE);
        if (i > 0) R.goBack();
        await clock.run();
      }
      if (from > 0) history.go(from);
      await clock.run();
      const first = at - from;
      const urls = stack.map((e) => e.url);
      assert.deepEqual(urls.slice(first - 1), [R.hashOf(thread("s")), ...Array(n).fill(R.hashOf(COMPARE))], `${said}: as set out`);
      const off = R.beforeLeave(() => new Promise((r) => clock.later(() => r(word), 300)));
      R.closeTo(target, ofFile);
      history.go(by);
      await clock.run();
      off();
      if (!word) {
        assert.deepEqual([R.place(), at], [COMPARE, first + from + by], `${said}: the file stays, where the browser went`);
        return agrees(R, urls, said);
      }
      // The screen it was opened from is gone back to; any other is written over the file's first entry alone.
      const behind = target !== list;
      assert.deepEqual([R.place(), at], [target, behind ? first - 1 : first], `${said}: closed`);
      agrees(R, behind ? urls : urls.with(first, R.hashOf(list)), said);
    });
  }
});

test("#107472: a close asked about while the browser steps past the screen it goes to, onto the file opened before or after: it goes to that screen's own entry, and writes over none", async () => {
  const ofFile = (p) => p.screen.kind === "deliverable";
  const R = await routeAt("#/");
  // The file opened from s, then from t: closed on one, the browser on the other by the answer.
  for (const kind of ENGINES) for (const [from, by, target] of [[3, -2, "t"], [1, 2, "s"]]) for (const word of [true, false]) {
    reopened();
    await clocked(kind, 1, async (clock) => {
      const said = `${kind}, from ${from} by ${by}, to ${target}, a ${word ? "yes" : "no"}`;
      for (const p of [thread("s"), COMPARE, thread("t"), COMPARE]) R.go(p);
      await clock.run();
      const first = at - 3;
      if (from < 3) history.go(from - 3);
      await clock.run();
      const urls = stack.map((e) => e.url);
      assert.deepEqual([at, R.place(), R.beforeFlow(ofFile)], [first + from, COMPARE, thread(target)], `${said}: as set out`);
      const off = R.beforeLeave(() => new Promise((r) => clock.later(() => r(word), 300)));
      R.closeTo(thread(target), ofFile);
      history.go(by);
      await clock.run();
      off();
      assert.deepEqual([R.place(), at], word ? [thread(target), first + from - 1] : [COMPARE, first + from + by], `${said}: where it ends`);
      agrees(R, urls, said);
    });
  }
});

test("#107097: a pick made while a step onto another entry of the same address is in flight is written on that entry, and stays", async () => {
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (const [by, move] of [[-1, () => R.goBack()], [1, () => R.goForward()]]) {
    reopened();
    await clocked(kind, 1, async (clock) => {
      for (const p of [C, D, COMPARE, D]) R.go(p);
      await clock.run();
      history.back();
      await clock.run();
      R.replacePlace(D);
      const urls = stack.map((e) => e.url);
      const left = [];
      const offLeave = R.onLeave((next) => left.push(R.hashOf(next)));
      assert.equal(move(), true);
      R.replacePlace(REVISION);
      await clock.run();
      offLeave();
      assert.deepEqual([R.place(), left], [REVISION, []], `${kind}, ${by}: the pick stays`);
      agrees(R, urls.with(3 + by, R.hashOf(REVISION)), `${kind}, ${by}`);
    });
  }
});

test("#107097: a pick made while a refused Back is still asked about, the browser on another entry of the same address by then, is written on the screen's own", async () => {
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  const R = await routeAt("#/");
  for (const [how, no] of NOES) {
    reopened();
    await clocked("order", 1, async (clock) => {
      for (const p of [C, thread("s"), D, thread("t"), D]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      const off = R.beforeLeave(() => new Promise((r) => clock.later(() => r(no()), 100)));
      history.back();
      await clock.run(20);
      history.back();
      await clock.run(20);
      assert.deepEqual([at, location.hash], [3, R.hashOf(D)], `${how}: on the file's other entry, still asked`);
      R.replacePlace(COMPARE);
      history.back();
      await clock.run();
      off();
      assert.deepEqual([R.place(), at], [COMPARE, 5], `${how}: the file stays, compared, on its own entry`);
      agrees(R, urls.with(5, R.hashOf(COMPARE)), how);
    });
  }
});

test("#107097: once a way back is given up, picking the address the browser already stands on ends it: the next pick is written there", async () => {
  const D = P("prj_1", { kind: "deliverable", id: "del_a" });
  const R = await routeAt("#/");
  for (const [how, no] of NOES) {
    reopened();
    await clocked("order", 1, async (clock) => {
      for (const p of [C, COMPARE, D, thread("x")]) R.go(p);
      await clock.run();
      history.back();
      await clock.run();
      const urls = stack.map((e) => e.url);
      const off = R.beforeLeave(no);
      history.back();
      clock.lost = Infinity;
      await clock.run();
      clock.lost = 0;
      assert.deepEqual([R.place(), location.hash], [D, R.hashOf(COMPARE)], `${how}: given up`);
      R.replacePlace(COMPARE);
      flush();
      agrees(R, urls, `${how}: Compare, where the browser stands`);
      R.replacePlace(REVISION);
      flush();
      assert.deepEqual(R.place(), REVISION, how);
      agrees(R, urls.with(2, R.hashOf(REVISION)), `${how}: the next pick`);
      off();
    });
  }
});

test("#107097: once a way back is given up, or a step dropped, a go that replaces writes over the shown screen's entry, never the browser's", async () => {
  const N = thread("new");
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (const start of ["given up", "dropped"]) for (const then of ["the app's Forward", "a refused Back"]) {
    reopened();
    await clocked(kind, 1, async (clock) => {
      const said = `${kind}, ${start}, ${then}`;
      const { D, urls, home } = await beforeFile(R, clock);
      if (start === "dropped") {
        clock.lost = 1;
        R.goForward();
      } else {
        R.goForward();
        await clock.run();
        const off = R.beforeLeave(() => false);
        history.back();
        clock.lost = Infinity;
        await clock.run();
        clock.lost = 0;
        off();
      }
      await clock.run();
      assert.deepEqual([R.place(), at], [D, home - 1], said);
      R.go(N, { replace: true });
      flush();
      assert.deepEqual(R.place(), N, `${said}: up at once`);
      assert.deepEqual(stack.map((e) => e.url), urls, `${said}: the browser's entry is not the file's to write over`);
      const off = R.beforeLeave(() => false);
      if (then === "a refused Back") history.back();
      else assert.equal(R.goForward(), true);
      await clock.run();
      off();
      assert.deepEqual([R.place(), at], [N, home], said);
      agrees(R, urls.with(home, R.hashOf(N)), said);
    });
  }
});

test("#107097: what waited for a step of the app's that was dropped runs in the order asked, a close among it before the press after it", async () => {
  const [W, N] = [thread("up"), thread("new")];
  const R = await routeAt("#/");
  for (const kind of ENGINES) {
    reopened();
    await clocked(kind, 1, async (clock) => {
      const { D } = await beforeFile(R, clock);
      const gone = [];
      const off = R.onLeave((next) => gone.push(next));
      clock.lost = 1;
      R.goForward();
      R.afterStep(() => R.closeTo(W, (p) => p.screen.kind === "deliverable"));
      R.go(N);
      await clock.run();
      off();
      assert.deepEqual(gone, [D, W, N], `${kind}: the file, what its close goes to, then the screen pressed`);
      assert.deepEqual(R.place(), N, kind);
      agrees(R, stack.map((e) => e.url), kind);
    });
  }
});

// The follow-ups of #107299.

test("#107299: a Back then a Forward of the browser's while the Back is asked, then a late no: the file keeps what it was opened under", async () => {
  const R = await routeAt("#/");
  R.registerStructure({ above: (_p, under) => (under ? [under.at] : []), under: (_to, { from }) => ({ at: from }) });
  for (const kind of ENGINES) for (let seed = 1; seed <= 5; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, seed ${seed}`;
      const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      assert.deepEqual(R.currentUnder(), { at: thread("t") });
      const off = R.beforeLeave(() => new Promise((r) => clock.later(() => r(false), 400)));
      history.back();
      await clock.run(50);
      assert.equal(location.hash, R.hashOf(thread("t")), `${said}: the browser on the thread, the guard asking`);
      history.forward();
      await clock.run();
      off();
      assert.deepEqual(R.place(), D, `${said}: the file stays`);
      assert.deepEqual(R.currentUnder(), { at: thread("t") }, `${said}: under what it was`);
      agrees(R, urls, said);
    });
  }
});

test("#107299: a press that waits for the app's step, then the browser's Back overtaking it, answered yes late: the press is dropped, and what waits for the step runs once the browser is there", async () => {
  const R = await routeAt("#/");
  const back = R.hashOf(thread("s"));
  // `crossed` by itself too: there the step lands while the Back is asked, and the browser is off the entry the yes is for.
  for (const [kind, lost] of [["crossed", 0], ...OVERTAKEN]) for (const wait of [50, 700, 2500]) {
    let overtook = 0;
    for (let seed = 1; seed <= 20; seed++) {
      reopened();
      await clocked(kind, seed, async (clock) => {
        const { D, urls } = await beforeFile(R, clock);
        const g = fileGuard(R, D, () => new Promise((r) => clock.later(() => r(true), wait)));
        const ran = [];
        clock.lost = lost;
        R.goForward();
        R.go(thread("new"));
        R.afterStep(() => ran.push(location.hash));
        history.back();
        await clock.run();
        g.off();
        // The step landed first: the press went ahead, in its turn.
        if (g.asked[0] !== back) return;
        overtook++;
        const said = `${kind}, ${lost} lost, answered after ${wait}, seed ${seed}`;
        assert.deepEqual(g.asked, [back], `${said}: asked once`);
        // The step landing late from where the Back went comes to the entry it started from: Forward, then Back.
        const short = kind === "crossed" && !lost && location.hash === R.hashOf(thread("t"));
        assert.deepEqual(R.place(), thread(short ? "t" : "s"), `${said}: where the browser went, never the press`);
        assert.deepEqual(ran, [location.hash], `${said}: run once, the browser on that screen's entry`);
        agrees(R, urls, said);
      });
    }
    assert.ok(overtook > 0, `${kind}, ${lost} lost: the Back overtook the step`);
  }
});

test("#107299: the browser's Back then its Forward, hard on a step of the app's the Back overtook: the Forward is the member's own, never undone", async () => {
  const R = await routeAt("#/");
  for (const [kind, lost] of OVERTAKEN) for (const gap of [10, 40, 80, 120, 190, 260]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${lost} lost, ${gap} ms between, seed ${seed}`;
      const { urls } = await beforeFile(R, clock);
      clock.lost = lost;
      R.goForward();
      history.back();
      await clock.run(gap);
      assert.deepEqual(R.place(), thread("s"), `${said}: the Back went`);
      history.forward();
      await clock.run();
      assert.deepEqual([R.place(), location.hash], [thread("t"), R.hashOf(thread("t"))], `${said}: and the Forward after it`);
      agrees(R, urls, said);
    });
  }
});

// The follow-ups of #107374.

test("#107374: the app's Back overtaken by the browser's Forward, then the browser's Back hard on it: that Back is the member's own, never undone", async () => {
  const R = await routeAt("#/");
  for (const [kind, lost] of OVERTAKEN) for (const gap of [10, 40, 80, 120, 190, 260]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${lost} lost, ${gap} ms between, seed ${seed}`;
      const { D, urls } = await fileAmong(R, clock, ["s", "t"], ["x"]);
      clock.lost = lost;
      assert.equal(R.goBack(), true);
      flush();
      assert.deepEqual(R.place(), thread("t"), `${said}: the thread up at once`);
      history.forward();
      await clock.run(gap);
      assert.deepEqual(R.place(), thread("x"), `${said}: the Forward went`);
      history.back();
      await clock.run();
      assert.deepEqual([R.place(), location.hash], [D, R.hashOf(D)], `${said}: and the Back after it`);
      agrees(R, urls, said);
    });
  }
});

test("#107374: a press made after the browser's Back, before it lands over a step of the app's in flight, is dropped as one made before it is; pressed again, it goes", async () => {
  const N = thread("new");
  const R = await routeAt("#/");
  for (const [kind, lost] of OVERTAKEN) for (const order of ["after", "before"]) for (const wait of [0, 50]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, ${lost} lost, pressed ${order} the Back, answered after ${wait}, seed ${seed}`;
      const { D, urls } = await beforeFile(R, clock);
      const g = fileGuard(R, D, () => (wait ? new Promise((r) => clock.later(() => r(true), wait)) : true));
      const left = [];
      const off = R.onLeave((next) => left.push(next));
      clock.lost = lost;
      R.goForward();
      if (order === "before") R.go(N);
      history.back();
      if (order === "after") R.go(N);
      await clock.run();
      assert.deepEqual(g.asked, [R.hashOf(thread("s"))], `${said}: asked once, for the Back`);
      assert.deepEqual(left, [D, thread("s")], `${said}: the press never made`);
      assert.deepEqual(R.place(), thread("s"), `${said}: where the Back went`);
      agrees(R, urls, said);
      // Nothing of it is left waiting, and nothing keeps the next from being made.
      R.go(N);
      await clock.run();
      assert.deepEqual(R.place(), N, `${said}: pressed again, it goes`);
      agrees(R, [...urls.slice(0, urls.indexOf(R.hashOf(thread("s"))) + 1), R.hashOf(N)], said);
      off();
      g.off();
    });
  }
});

/** A flow of `n` screens opened on the thread s, and the two closes of it: onto that thread, and onto a list written over its first. */
const flowOf = (n) => [...Array(n)].map((_, i) => P("prj_1", { kind: "outcome", id: "out_1", ...(i ? { item: `itm_${i}` } : {}) }));
const inFlow = (p) => p.screen.kind === "outcome";
/** Each close, its flow's length, and how many entries back its one step goes. */
const CLOSES = [
  ["onto the screen behind", thread("s"), 2, 2],
  ["onto the screen behind", thread("s"), 3, 3],
  ["over its first", P("prj_1", { kind: "none" }), 3, 2],
  ["over its first", P("prj_1", { kind: "none" }), 4, 3],
];

test("#107374: a flow of several entries closed, its step overtaken by the browser's Back: the Backs after it are the member's own, never undone", async () => {
  const R = await routeAt("#/");
  for (const [how, target, n, by] of CLOSES) for (const [kind, lost] of OVERTAKEN) for (const gap of [10, 40, 80, 120, 190, 260]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${n} entries closed ${how}, ${kind}, ${lost} lost, ${gap} ms between, seed ${seed}`;
      for (const p of [thread("s"), ...flowOf(n)]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      const top = at;
      clock.lost = lost;
      R.closeTo(target, inFlow);
      flush();
      assert.deepEqual([R.place(), R.stepAhead()], [target, -by], `${said}: closed at once, in one step`);
      // The first overtakes the step; the last lands on the entry the step was going to.
      for (let i = 1; i <= by; i++) {
        history.back();
        await clock.run(gap);
        assert.equal(R.hashOf(R.place()), urls[top - i], `${said}: Back ${i} went`);
      }
      await clock.run();
      assert.equal(at, top - by, `${said}: and nothing took the browser off it`);
      agrees(R, urls, said);
    });
  }
});

test("#107374: the Backs after the one that overtook a close's step, landing while that one is still asked about: a yes or a no, the browser stays where the last went", async () => {
  const R = await routeAt("#/");
  for (const [how, target, n, by] of CLOSES) for (const [kind, lost] of OVERTAKEN) for (const word of [true, false]) for (const gap of [10, 80, 190]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${n} entries closed ${how}, ${kind}, ${lost} lost, a ${word ? "yes" : "no"}, ${gap} ms between, seed ${seed}`;
      for (const p of [thread("s"), ...flowOf(n)]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      const top = at;
      clock.lost = lost;
      R.closeTo(target, inFlow);
      let asks = 0;
      const off = R.beforeLeave(() => (asks++, new Promise((r) => clock.later(() => r(word), gap * by + 100))));
      // The last lands on the entry the step was going to, the first not answered yet.
      for (let i = 1; i <= by; i++) {
        history.back();
        await clock.run(gap);
        assert.deepEqual([at, R.leaveCheckInFlight()], [top - i, true], `${said}: Back ${i} landed, the first asked about`);
      }
      await clock.run();
      off();
      assert.equal(asks, 1, `${said}: asked once`);
      assert.deepEqual([R.place(), at], [target, top - by], `${said}: the screen the close put up, on its own entry`);
      // Written over the flow's first screen as the browser came to it, where that is what the close was to do.
      agrees(R, urls.with(top - by, R.hashOf(target)), said);
    });
  }
});

// The follow-ups of #107472.

test("#107472: a close's step landing after the browser's Back that overtook it: followed where it may be the member's next Back, undone where it can only be the step", async () => {
  const R = await routeAt("#/");
  // Never `latest`: there the Back drops the step for good.
  for (const [how, target, n, by] of CLOSES) for (const kind of ["order", "crossed", "either"]) for (const moved of [false, true]) for (const answer of ["yes at once", "yes", "no"]) for (const ms of [20, 100, 180, 260, 700]) for (let seed = 1; seed <= 2; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${n} entries closed ${how}, ${kind}, landing ${ms} ms late${moved ? ", from where the Back went" : ""}, ${answer}, seed ${seed}`;
      for (const p of [thread("s"), ...flowOf(n)]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      const top = at;
      clock.late = { ms, moved };
      R.closeTo(target, inFlow);
      const asked = [];
      // Answered at once, or for the Back once the step has landed.
      const off = R.beforeLeave((next) => (asked.push(R.hashOf(next)), answer === "yes at once" || new Promise((r) => clock.later(() => r(answer === "yes"), ms + 100))));
      history.back();
      await clock.run(10);
      assert.equal(at, top - 1, `${said}: the Back landed first`);
      await clock.run();
      off();
      const lands = (moved ? top - 1 : top) - by;
      // Two entries or more from where the Back went, on the very entry it was asked for: no Back of the member's goes so
      // far, so it is known for the step while one is waited for (200 ms), and the Back is the latest.
      const undone = !moved && by > 2 && ms < 200;
      const ends = answer === "no" ? top - by : undone ? top - 1 : lands;
      assert.equal(at, ends, `${said}: the entry the browser ends on`);
      // The close is written over the flow's first screen as the browser comes to it, but not once the Back was let through.
      const written = answer === "no" || (answer === "yes" && lands === top - by);
      const now = written ? urls.with(top - by, R.hashOf(target)) : urls;
      assert.equal(R.hashOf(R.place()), now[ends], `${said}: the screen that entry holds`);
      agrees(R, now, said);
      assert.deepEqual(asked, [urls[top - 1], ...(answer === "yes at once" && !undone ? [urls[lands]] : [])], `${said}: asked for the Back, and for the step only where it is followed`);
    });
  }
});

// The follow-ups of #107696.

test("#107696: a close made while a step taken by what waited before it is in flight: it goes to the entry it was asked for, however many are between by then, and writes over none but the flow's first", async () => {
  const list = P("prj_1", { kind: "none" });
  const R = await routeAt("#/");
  // Asked as the app's step lands (`afterStep`), or pressed on the way back after the press before it: only a
  // close over several entries from where the browser is by then waits there, any other is dropped, as a Back is.
  for (const kind of ENGINES) for (const how of ["as the step lands", "on the way back"]) for (const n of [1, 2, 3, 4]) for (const target of [thread("s"), list]) for (let seed = 1; seed <= 4; seed++) {
    if (how === "on the way back" && (target !== list || n < 4)) continue;
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, asked ${how}, ${n} entries, to ${R.hashOf(target)}, seed ${seed}`;
      const flow = flowOf(n);
      for (const p of [thread("r"), thread("s"), ...flow]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      const top = at;
      const first = top - n + 1;
      R.goBack();
      await clock.run();
      // The app's Forward, lost, its screen up; the browser's Back over it, refused: the flow's last is stepped back to.
      let word = false;
      const asked = [];
      const off = R.beforeLeave((next) => (asked.push(R.hashOf(next)), word));
      word = true;
      clock.lost = 1;
      R.goForward();
      word = false;
      asked.length = 0;
      if (how === "as the step lands") R.afterStep(() => R.closeTo(target, inFlow));
      const landed = clock.landed;
      history.back();
      while (clock.landed === landed) await clock.run(1);
      assert.deepEqual([at, R.place(), asked], [top - 2, flow.at(-1), [urls[top - 2]]], `${said}: refused, the browser on its way back`);
      word = true;
      // On the way back, the screen behind: a step taken once home, just before the close.
      const before = n > 1 ? flow.at(-2) : thread("s");
      R.go(before, { replace: true });
      if (how === "on the way back") R.closeTo(target, inFlow);
      const left = [];
      const offLeave = R.onLeave((next) => left.push(R.hashOf(next)));
      await clock.run();
      offLeave();
      off();
      assert.equal(left[0], R.hashOf(before), `${said}: the press before it made first`);
      // Out of the flow by that press: nothing is left to close, and the screen come to is not the flow's to write over.
      const over = target === list && n > 1;
      assert.deepEqual([at, R.hashOf(R.place())], over ? [first, R.hashOf(list)] : [first - 1, R.hashOf(thread("s"))], `${said}: closed`);
      agrees(R, over ? urls.with(first, R.hashOf(list)) : urls, said);
    });
  }
});

// The follow-ups of #108054.

test("#108054: a close asked as the step lands, behind a press that waited on the way back: never asked about while that press's step is in flight, and never made over the screen the step went to", async () => {
  const list = P("prj_1", { kind: "none" });
  const R = await routeAt("#/");
  // A yes before the press's step lands, and long after it has. `lost`: the browser will not step home, and the press is made
  // from where it stands: ahead of the close all the same.
  for (const kind of ENGINES) for (const lost of [false, true]) for (const n of [1, 2, 3, 4]) for (const target of [thread("s"), list]) for (const wait of [0, 40, 900, 2500]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}${lost ? ", the way back given up" : ""}, ${n} entries, to ${R.hashOf(target)}, answered after ${wait} ms, seed ${seed}`;
      const flow = flowOf(n);
      for (const p of [thread("r"), thread("s"), ...flow]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      const top = at;
      const first = top - n + 1;
      R.goBack();
      await clock.run();
      // The app's Forward, lost, its screen up; the browser's Back over it, refused: the flow's last is stepped back to.
      clock.lost = 1;
      R.goForward();
      const before = n > 1 ? flow.at(-2) : thread("s");
      let back = false;
      const asked = [];
      const off = R.beforeLeave((next, from) => {
        if (!back) {
          if (lost) clock.lost = Infinity;
          return false;
        }
        clock.lost = 0;
        asked.push([R.hashOf(from), R.hashOf(next), R.stepInFlight()]);
        return R.hashOf(next) === R.hashOf(before) || new Promise((r) => clock.later(() => r(true), wait));
      });
      // As the caller that waits for a step does (Files): only while the flow's screen is still the one shown.
      R.afterStep(() => void (inFlow(R.place()) && R.closeTo(target, inFlow)));
      const landed = clock.landed;
      history.back();
      while (clock.landed === landed) await clock.run(1);
      assert.deepEqual([at, R.place()], [top - 2, flow.at(-1)], `${said}: refused, the browser on its way back`);
      back = true;
      // The screen behind: a step taken once home, just before the close.
      R.go(before, { replace: true });
      await clock.run();
      off();
      // The close is asked about from the screen the press went to, once the browser is there; out of the flow by that
      // press, there is nothing left to close, and it is not asked about at all.
      const press = [R.hashOf(flow.at(-1)), R.hashOf(before), false];
      assert.deepEqual(asked, n > 1 ? [press, [R.hashOf(before), R.hashOf(target), false]] : [press], `${said}: what the guard was asked`);
      const over = target === list && n > 1;
      assert.deepEqual([at, R.hashOf(R.place())], over ? [first, R.hashOf(list)] : [first - 1, R.hashOf(thread("s"))], `${said}: closed`);
      agrees(R, over ? urls.with(first, R.hashOf(list)) : urls, said);
    });
  }
});

test("#108054: a go asked as the step lands, behind a press that waited on the way back: asked about once that press's step has landed, from the screen it went to", async () => {
  const R = await routeAt("#/");
  for (const kind of ENGINES) for (const wait of [0, 40, 900, 2500]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, answered after ${wait} ms, seed ${seed}`;
      const [first, last] = flowOf(2);
      const to = thread("x");
      for (const p of [thread("r"), thread("s"), first, last]) R.go(p);
      await clock.run();
      const urls = stack.map((e) => e.url);
      const top = at;
      R.goBack();
      await clock.run();
      clock.lost = 1;
      R.goForward();
      let back = false;
      const asked = [];
      const off = R.beforeLeave((next, from) => {
        if (!back) return false;
        asked.push([R.hashOf(from), R.hashOf(next), R.stepInFlight()]);
        return R.hashOf(next) === R.hashOf(first) || new Promise((r) => clock.later(() => r(true), wait));
      });
      R.afterStep(() => R.go(to));
      const landed = clock.landed;
      history.back();
      while (clock.landed === landed) await clock.run(1);
      back = true;
      R.go(first, { replace: true });
      await clock.run();
      off();
      assert.deepEqual(asked, [[R.hashOf(last), R.hashOf(first), false], [R.hashOf(first), R.hashOf(to), false]], `${said}: what the guard was asked`);
      assert.deepEqual([at, R.hashOf(R.place())], [top, R.hashOf(to)], `${said}: gone to`);
      agrees(R, urls.with(top, R.hashOf(to)), said);
    });
  }
});

// The follow-up of #108569.

/**
 * The thread t shown on its entry (the last of r, s, t), the app's Forward to it dropped by the browser, `queue` run while that
 * step is in flight, then the browser's Back over it, refused: the browser on r, on its way back to t. `lost`: that way
 * back is never taken (asked for as the Back lands, so lost from before it does), and given up in the end.
 */
async function refusedOverStep(R, clock, queue, lost = true) {
  for (const p of ["r", "s", "t"].map(thread)) R.go(p);
  await clock.run();
  const urls = stack.map((e) => e.url);
  const home = at;
  R.goBack();
  await clock.run();
  clock.lost = 1;
  R.goForward();
  queue();
  const off = R.beforeLeave(() => false);
  const landed = clock.landed;
  history.back();
  if (lost) clock.lost = Infinity;
  while (clock.landed === landed) await clock.run(1);
  off();
  assert.deepEqual([at, R.place()], [home - 2, thread("t")], "refused, the browser on its way back");
  return { urls, home };
}
/** How a guard says `yes`: at once, or `wait` ms later. */
const sayAfter = (clock, yes, wait) => (wait === null ? yes : new Promise((r) => clock.later(() => r(yes), wait)));
const WAITS = [null, 0, 40, 900, 2500];

test("#108569: a press that waited for the app's step, then one made on the way back the browser gives up, answered yes: the later one is where the member is left", async () => {
  const R = await routeAt("#/");
  const [X, Y] = [thread("x"), thread("y")];
  for (const kind of ENGINES) for (const wait of WAITS) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, answered ${wait === null ? "at once" : `after ${wait} ms`}, seed ${seed}`;
      const ran = [];
      const { urls, home } = await refusedOverStep(R, clock, () => (R.go(X), R.afterStep(() => ran.push(R.hashOf(R.place())))));
      const asked = [];
      const off = R.beforeLeave((next, from) => (asked.push([R.hashOf(from), R.hashOf(next)]), sayAfter(clock, true, wait)));
      R.go(Y);
      await clock.run();
      off();
      assert.deepEqual(asked, [[R.hashOf(thread("t")), R.hashOf(Y)]], `${said}: asked of the later press alone`);
      assert.deepEqual(R.place(), Y, `${said}: where it went`);
      assert.deepEqual(ran, [R.hashOf(Y)], `${said}: what waits for the step is no press: run once, behind the move`);
      agrees(R, [...urls.slice(0, home - 1), R.hashOf(Y)], said);
    });
  }
});

test("#108569: the browser home after all while that later press is asked about: the earlier one is dropped the same", async () => {
  const R = await routeAt("#/");
  const [X, Y] = [thread("x"), thread("y")];
  for (const kind of ENGINES) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, seed ${seed}`;
      const { urls, home } = await refusedOverStep(R, clock, () => R.go(X));
      const asked = [];
      const off = R.beforeLeave((next) => {
        asked.push(R.hashOf(next));
        // The member's own Forward, over the way back given up.
        clock.lost = 0;
        history.go(2);
        return sayAfter(clock, true, 900);
      });
      R.go(Y);
      await clock.run();
      off();
      assert.deepEqual(asked, [R.hashOf(Y)], `${said}: asked of the later press alone`);
      assert.deepEqual(R.place(), Y, said);
      agrees(R, [...urls.slice(0, home + 1), R.hashOf(Y)], said);
    });
  }
});

test("#108569: that later press answered no leaves the earlier one to be asked about in its turn", async () => {
  const R = await routeAt("#/");
  const [X, Y] = [thread("x"), thread("y")];
  for (const kind of ENGINES) for (const wait of WAITS) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}, answered ${wait === null ? "at once" : `after ${wait} ms`}, seed ${seed}`;
      const { urls, home } = await refusedOverStep(R, clock, () => R.go(X));
      const asked = [];
      const off = R.beforeLeave((next) => (asked.push(R.hashOf(next)), sayAfter(clock, R.hashOf(next) === R.hashOf(X), wait)));
      R.go(Y);
      await clock.run();
      off();
      assert.deepEqual(asked, [R.hashOf(Y), R.hashOf(X)], `${said}: both asked about, in turn`);
      assert.deepEqual(R.place(), X, said);
      agrees(R, [...urls.slice(0, home - 1), R.hashOf(X)], said);
    });
  }
});

test("#108569: a press behind what waits for the app's step (`afterStep`) still runs after the move that one makes, the way back given up or not", async () => {
  const R = await routeAt("#/");
  const [X, Z] = [thread("x"), thread("z")];
  for (const kind of ENGINES) for (const lost of [false, true]) for (let seed = 1; seed <= 4; seed++) {
    reopened();
    await clocked(kind, seed, async (clock) => {
      const said = `${kind}${lost ? ", the way back given up" : ""}, seed ${seed}`;
      const { urls, home } = await refusedOverStep(R, clock, () => (R.afterStep(() => R.go(Z)), R.go(X)), lost);
      const asked = [];
      const off = R.beforeLeave((next) => (asked.push(R.hashOf(next)), true));
      await clock.run();
      off();
      assert.deepEqual(asked, [R.hashOf(Z), R.hashOf(X)], `${said}: both asked about, in turn`);
      assert.deepEqual(R.place(), X, `${said}: the press last`);
      agrees(R, [...urls.slice(0, lost ? home - 1 : home + 1), R.hashOf(Z), R.hashOf(X)], said);
    });
  }
});

/**
 * One run of moves picked by `seed`, and all that must hold of it after. `rich` (#107097): several entries of the file, at one
 * address and at others, the app's own Back and Forward among the moves, started from any entry, and a guard of the file's alone,
 * so a step of the app's comes to the file too. Else one entry of the file, started on it, every screen guarded. `rich` closes
 * the file too (#107696), onto the screen behind it and onto one it was not opened from. `returning` (#108054), a `rich` one:
 * started on the way back to the file after a refused Back or Forward over a lost step of the app's, closes asked as that
 * step lands and mostly a press to the screen behind waiting already, more such closes among the moves.
 */
const anyRun = (R, kind, seed, rich, tally = { closed: 0, written: 0, deferred: 0 }, returning = false) => (reopened(), clocked(kind, seed, async (clock) => {
  const of = (extra) => P("prj_1", { kind: "deliverable", id: "del_a", ...extra });
  const D = of({});
  let urls;
  const opened = [C, thread("q"), COMPARE, thread("s"), D, thread("t"), D, COMPARE, D, thread("x")];
  // `returning`: the file's entry come to, and the way the app steps there; the browser's own step is the other way.
  const [onto, by] = [[3, 1], [5, 1], [8, 1], [8, 1], [3, -1], [8, -1]][returning ? clock.upTo(5) : 0];
  if (rich) {
    for (const p of opened) R.go(p);
    await clock.run();
    history.go(returning ? onto - by - at : -clock.upTo(8));
    await clock.run();
    clock.landed = 0;
    urls = stack.map((e) => e.url);
  } else ({ urls } = await fileAmong(R, clock, ["q", "r", "s", "t"], ["x", "y"]));
  const home = at;
  // Odd: every answer a no, so the file stays (`rich`: once come to) and only its own entry may change.
  const yes = seed % 2 === 0 ? (returning ? 0.6 : 0.3) : 0;
  // The entries as they should come to be, from the answers given and where the browser stood then, never read back from
  // the history written: a traversal changes none, and a `go` let through cuts what is ahead and adds its own. The file's
  // is known by its screen, its address any picked for it.
  const FILE = "the file";
  const screenOf = (url) => (url.includes("del_a") ? FILE : url);
  let expected = urls.map(screenOf);
  const picks = new Set(urls.filter((u) => screenOf(u) === FILE));
  const gone = new Set();
  let yeses = 0;
  const left = [];
  const started = screenOf(location.hash);
  // The file's address, as last picked or come to.
  let last = location.hash;
  // The closes onto a screen of their own not made yet, and those made but not seen written: each by the entry it is to be
  // written over (null: the one of the file's its screen was on, the browser on another). Written once the browser is there,
  // or never, its step lost and its screen left first.
  const did = [];
  const closes = new Set();
  const unwritten = new Map();
  const settle = () => {
    for (const [url, first] of unwritten) {
      const i = stack.findIndex((e) => e.url === url);
      if (i < 0) continue;
      const said = `${kind}, seed ${seed} (${did.join(" ")}): ${url}`;
      assert.equal(expected[i], FILE, `${said} is written over the file alone`);
      if (first !== null) assert.equal(i, first, `${said} is written over the first of the file's entries in a row`);
      expected = expected.with(i, url);
      unwritten.delete(url);
      tally.written++;
    }
  };
  const offLeave = R.onLeave((next) => {
    const to = R.hashOf(next);
    settle();
    left.push(screenOf(to));
    last = to;
    if (!closes.delete(to)) return;
    let first = at;
    while (expected[first - 1] === FILE) first--;
    const known = expected[at] === FILE && (first < at || location.hash === R.hashOf(R.place()));
    unwritten.set(to, known ? first : null);
    tally.closed++;
  });
  // The answer given at once, while one is set (`returning`, as it is started).
  let set = null;
  const asks = [];
  const off = R.beforeLeave((next, from) => {
    asks.push(R.hashOf(next));
    const open = set !== null || (rich && screenOf(R.hashOf(from)) !== FILE);
    const word = set ?? (open || clock.rand() < yes);
    const to = R.hashOf(next);
    const landed = clock.landed;
    const answer = () => {
      if (!word) return word;
      yeses++;
      // A traversal landed meanwhile, off the screen asked about, is the member's latest: the `go` is dropped for it.
      const overtaken = clock.landed !== landed && location.hash !== R.hashOf(R.place());
      // One already there is a traversal's: each `go` opens a screen of its own, once.
      if (gone.has(to) && !expected.includes(to) && !overtaken) settle(), expected = [...expected.slice(0, at + 1), to];
      return word;
    };
    return open || clock.rand() < 0.5 ? answer() : new Promise((r) => clock.later(() => r(answer()), clock.upTo(clock.rand() < 0.2 ? SLOW : 12)));
  });
  const pick = (extra) => {
    if (screenOf(R.hashOf(R.place())) !== FILE) return;
    picks.add((last = R.hashOf(of(extra))));
    R.replacePlace(of(extra));
  };
  // Each `go` to a screen of its own, so an entry says which made it.
  const goNew = () => {
    const to = thread(`new${gone.size}`);
    gone.add(R.hashOf(to));
    R.go(to);
  };
  // As the file's own Close: onto the screen it was opened from, or onto a fixed one, each such close's its own.
  const ofFile = (p) => p.screen.kind === "deliverable";
  let fixed = 0;
  const close = (behind) => {
    if (screenOf(R.hashOf(R.place())) !== FILE) return;
    const from = behind ? R.beforeFlow(ofFile) : null;
    if (behind && !from) return;
    const to = from ?? (fixed++ ? P("prj_1", { kind: "outcome", id: `out_${fixed}` }) : P(null, { kind: "settings-page" }));
    if (!from) closes.add(R.hashOf(to));
    // Neither asked about nor made as it is asked, and its flow read again later: one that waited.
    const [asked, gone] = [asks.length, left.length];
    let waited = false;
    R.closeTo(to, (p) => {
      if (waited) tally.deferred++;
      waited = false;
      return ofFile(p);
    });
    waited = !asks.slice(asked).includes(R.hashOf(to)) && !left.slice(gone).includes(screenOf(R.hashOf(to)));
  };
  const closeAsLands = () => R.afterStep(() => close(clock.rand() < 0.3));
  if (returning) {
    clock.lost = 1;
    set = true;
    if (by > 0) R.goForward();
    else R.goBack();
    set = false;
    for (let i = clock.upTo(2); i > 0; i--) closeAsLands();
    history.go(-by);
    while (clock.landed === 0) await clock.run(1);
    set = null;
    assert.deepEqual([at, screenOf(R.hashOf(R.place()))], [onto - 2 * by, FILE], `${kind}, seed ${seed}: refused, the browser on its way back`);
    if (clock.rand() < 0.7) R.go(opened[onto - 2], { replace: true });
  }
  let t = 0;
  for (let i = 3 + clock.upTo(4); i > 0; i--) {
    const [name, move] = [
      ["Back", () => history.back()],
      ["Back", () => history.back()],
      ["Forward", () => history.forward()],
      ["go", goNew],
      ["Compare", () => pick({ view: "compare" })],
      ["revision", () => pick({ rev: "2" })],
      ["the file", () => pick({})],
      ["lost", () => void (clock.lost = clock.rand() < 0.5 ? 1 : 4)],
      ["app Back", () => R.goBack()],
      ["app Forward", () => R.goForward()],
      ["app Forward", () => R.goForward()],
      ["close", () => close(true)],
      ["close to a fixed screen", () => close(false)],
      ["close to a fixed screen", () => close(false)],
      ["close as a step lands", closeAsLands],
      ["close as a step lands", closeAsLands],
    ][clock.upTo(returning ? 15 : rich ? 13 : 7)];
    did.push(`${name}@${t}`);
    clock.later(move, t);
    t += clock.rand() < 0.2 ? 1500 : clock.upTo(8);
  }
  await clock.run();
  // The browser steps again: one more refused, so a way back given up is taken to its end.
  clock.lost = 0;
  off();
  const off2 = R.beforeLeave(() => false);
  history.go(at > 0 ? -1 : 1);
  await clock.run();
  off2();
  offLeave();
  const said = `${kind}, seed ${seed}${returning ? ", on the way back" : rich ? ", rich" : ""} (${did.join(" ")})`;
  settle();
  assert.deepEqual(stack.map((e) => screenOf(e.url)), expected, `${said}: the entries the answers come to`);
  for (const { url } of stack) assert.ok(screenOf(url) !== FILE || picks.has(url), `${said}: the file's entry holds an address picked for it, not ${url}`);
  assert.equal(screenOf(R.hashOf(R.place())), left.at(-1) ?? started, `${said}: the screen last said to be gone to`);
  assert.ok(left.length <= yeses, `${said}: ${left.length} screens left on ${yeses} yeses`);
  if (!yes && rich) {
    const first = [started, ...left].indexOf(FILE);
    assert.ok(first < 0 || [started, ...left].slice(first).every((l) => l === FILE), `${said}: the file, once come to, is never left on a no`);
    assert.equal(R.hashOf(R.place()), last, `${said}: as last picked or come to`);
    agrees(R, stack.map((e) => e.url), said);
  } else if (!yes) {
    assert.equal(at, home, `${said}: on the file's entry`);
    assert.equal(R.hashOf(R.place()), last, `${said}: the file stays, as last picked`);
    agrees(R, urls.with(home, R.hashOf(R.place())), said);
  } else agrees(R, stack.map((e) => e.url), said);
}));

for (const rich of [false, true]) {
  test(`#57752${rich ? ", #107097" : ""}: any run of the browser's traversals and the app's own moves, steps back lost now and then${rich ? ", several entries of the file and the app's own Back, Forward and closes among them" : ""}: no entry is written over but the screen's own`, async () => {
    const R = await routeAt("#/");
    for (const kind of ENGINES) {
      const tally = { closed: 0, written: 0, deferred: 0 };
      for (let seed = 1; seed <= 300; seed++) await anyRun(R, kind, seed, rich, tally);
      assert.equal(tally.written > 0, rich, `${kind}: closes onto a fixed screen among them (${tally.closed}), and written (${tally.written})`);
    }
  });
}

test("#108054: any such run started on the way back after a refused Back, closes waiting for a step among its moves: no entry is written over but the file's own", async () => {
  const R = await routeAt("#/");
  for (const kind of ENGINES) {
    const tally = { closed: 0, written: 0, deferred: 0 };
    for (let seed = 1; seed <= 2000; seed++) await anyRun(R, kind, seed, true, tally, true);
    assert.ok(tally.deferred > 50 && tally.written > 0, `${kind}: closes that waited among them (${tally.deferred}), and written (${tally.written})`);
  }
});

test("DeliverablePage's Backs, read as source: every one goes through the route's guarded moves, none around them", () => {
  const sidebar = strip(source("shell/Sidebar.tsx"));
  assert.doesNotMatch(sidebar, /sh-back|\bgoBack\(/, "the sidebar has no Back");
  const page = strip(source("deliverables/DeliverablePage.tsx"));
  assert.match(page, /const stepBack = \(\) => void goBack\(up\(\)\);/, "the page's own Back is the route's goBack");
  // Shown as a move into the file's card (Wave N9e), or not at all: each is that same goBack, and the one a finger or an
  // iPad's Close makes asks the surface's close steps first, since neither went through its bar.
  assert.match(page, /const close = \(\) => \{[\s\S]{0,400}?if \(!\([^\n]*pull\?\.land\(\)\)\) stepBack\(\);\s*\};/, "every way it is closed ends in it");
  assert.match(page, /steps: async \(\) => !check \|\| \(await check\(\)\),\s*leave: async \(carried\) => \{[\s\S]{0,900}?stepBack\(\);[\s\S]{0,260}?return left \|\| stepInFlight\(\);/, "a file pulled away: its close steps, then that Back");
  assert.deepEqual([...page.matchAll(/\bgoBack\([^\n;]*/g)].map((m) => m[0]), ["goBack(up())"], "and nothing else steps back");
  assert.match(page, /onClose=\{pop \? undefined : close\}/, "a close runs the close steps (requestClose), then that Back");
  assert.doesNotMatch(page, /ScreenTrail|\bclimb\(/, "no trail in a file's bar");
  const surface = strip(source("deliverables/DeliverableSurface.tsx"));
  assert.doesNotMatch(surface, /dlv-back|onBack/, "the surface has no Back of its own: its host's Close is the way out");
  // Nothing steps the browser's history, writes an entry or sets the address on its own, past the guards.
  for (const [name, s] of [["Sidebar.tsx", sidebar], ["DeliverablePage.tsx", page], ["DeliverableSurface.tsx", surface], ["sharedSurface.tsx", strip(source("deliverables/sharedSurface.tsx"))]]) {
    assert.ok(!/\bhistory\.(back|go|forward)\(/.test(s), `${name} never steps the history past the guards`);
    assert.ok(!/\bhistory\.(push|replace)State\(/.test(s), `${name} never writes a history entry past the route`);
    assert.ok(!/\blocation\.hash\s*=(?!=)/.test(s), `${name} never sets the address past the route`);
    assert.ok(!/\blocation\.(assign|replace)\(\s*["'`]#/.test(s), `${name} never moves to an app address past the route`);
  }
});
