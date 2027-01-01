// evalInSession (browser.mjs), without a browser: a stand-in page that runs the expressions in a context of their own
// (node:vm) and answers the CDP calls `run` makes as Chrome does, so the page's side of the hold (a promise kept from
// `globalThis` till it settles, never awaited over CDP) runs for real. And cdpError: a reply's error with the caller's
// stack and the method, and the expression it was running.

import { test } from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import { getEventListeners } from "node:events";
import { readdirSync, readFileSync } from "node:fs";
import { cdpError, deadlined, evalInSession, exceptionSaid, RUN_TIMEOUT_MS, saidSince, snippetOf, throwDescribed, wordsSaid } from "./browser.mjs";

/**
 * A page, as far as `Runtime.evaluate`, `Runtime.callFunctionOn` and `Runtime.releaseObject` go: its objects handed
 * out by id (and taken back), values by value as JSON carries them, a thrown exception as `exceptionDetails`.
 * `navigate()` starts a new document (a new realm, nothing of the old one's globals kept). `world()` makes an isolated
 * world (a realm of its own, as `Page.createIsolatedWorld` does) and gives its `contextId`: an evaluate naming it runs
 * there, and a function called on an object runs in the realm the object came from, as Chrome does. Every call is in
 * `calls`.
 */
function fakePage() {
  const page = { calls: [], objects: new Map(), released: [], failNext: null };
  let ctx;
  let next = 0;
  let worlds = new Map();
  const realm = () => vm.createContext({ setTimeout, clearTimeout });
  page.navigate = () => {
    ctx = realm();
    worlds = new Map();
  };
  page.navigate();
  page.world = () => {
    const contextId = 100 + worlds.size;
    worlds.set(contextId, realm());
    return contextId;
  };
  const contextOf = (contextId) => {
    if (contextId == null) return ctx;
    const c = worlds.get(contextId);
    if (!c) throw new Error("Cannot find context with specified id");
    return c;
  };
  page.eval = (src, c = ctx) => vm.runInContext(src, c);
  const isObject = (v) => v !== null && (typeof v === "object" || typeof v === "function");
  const handle = (v, c) => {
    const objectId = `obj-${++next}`;
    page.objects.set(objectId, { v, c });
    return objectId;
  };
  const remote = (v, c) => {
    if (!isObject(v)) return v === null ? { type: "object", subtype: "null", value: null } : v === undefined ? { type: "undefined" } : { type: typeof v, value: v };
    const subtype = page.eval("(v) => v instanceof Promise ? 'promise' : Array.isArray(v) ? 'array' : v instanceof Error ? 'error' : undefined", c)(v);
    return { type: typeof v, ...(subtype ? { subtype } : {}), className: v.constructor?.name ?? "Object", description: String(v), objectId: handle(v, c) };
  };
  const byValue = (v) => (v === undefined ? { type: "undefined" } : { type: v === null ? "object" : typeof v, value: JSON.parse(JSON.stringify(v)) });
  const threw = (e, c) => ({
    result: remote(e, c),
    exceptionDetails: { exceptionId: 1, text: "Uncaught", lineNumber: 0, columnNumber: 0, exception: { type: "object", subtype: "error", className: e?.constructor?.name ?? "Error", description: e?.stack ?? String(e), objectId: handle(e, c) } },
  });
  page.send = async (method, params = {}, sessionId) => {
    page.calls.push({ method, params, sessionId });
    if (page.failNext && page.failNext.method === method) {
      const { error } = page.failNext;
      page.failNext = null;
      throw new Error(error);
    }
    if (method === "Runtime.evaluate") {
      const c = contextOf(params.contextId);
      let v;
      try {
        v = page.eval(params.expression, c);
      } catch (e) {
        return threw(e, c);
      }
      return { result: params.returnByValue ? byValue(v) : remote(v, c) };
    }
    if (method === "Runtime.callFunctionOn") {
      if (!page.objects.has(params.objectId)) throw new Error("Could not find object with given id");
      const { v: self, c } = page.objects.get(params.objectId);
      const fn = page.eval(`(${params.functionDeclaration})`, c);
      let v;
      try {
        v = fn.call(self);
      } catch (e) {
        return threw(e, c);
      }
      return { result: params.returnByValue ? byValue(v) : remote(v, c) };
    }
    if (method === "Runtime.releaseObject") {
      page.released.push(params.objectId);
      page.objects.delete(params.objectId);
      return {};
    }
    throw new Error(`fake page: ${method} not handled`);
  };
  /** The promises the page (or the world `contextId`) holds for evalInSession, now. */
  page.held = (contextId) => page.eval("globalThis.__pillEval ? globalThis.__pillEval.held.size : 0", contextOf(contextId));
  return page;
}

const neverAwaited = (page) => assert.ok(page.calls.every((c) => c.params?.awaitPromise !== true), "no call asks CDP to await a promise");
const settle = () => new Promise((r) => setTimeout(r, 0));

test("a primitive comes back in one Runtime.evaluate, never awaited over CDP", async () => {
  for (const [expr, want] of [["undefined", undefined], ["null", null], ["1 + 41", 42], ["'pill'.toUpperCase()", "PILL"], ["3 > 2", true], ["void 0", undefined]]) {
    const page = fakePage();
    assert.deepEqual(await evalInSession(page.send, "S1", expr), want, expr);
    assert.equal(page.calls.length, 1, `${expr}: one round trip`);
    assert.deepEqual(page.calls[0], { method: "Runtime.evaluate", params: { expression: expr, awaitPromise: false, returnByValue: false }, sessionId: "S1" });
  }
});

test("the expression is sent as it is: statements, a trailing comment, an object literal", async () => {
  const page = fakePage();
  const expr = "let x = 2;\nconst y = 3;\nx * y // six";
  assert.equal(await evalInSession(page.send, "S", expr), 6);
  assert.equal(page.calls[0].params.expression, expr);
  assert.deepEqual(await evalInSession(page.send, "S", "({ a: 1, b: [2, 'three'], c: { d: null } })"), { a: 1, b: [2, "three"], c: { d: null } });
});

test("an object or array comes back by value and its handle is released", async () => {
  const page = fakePage();
  assert.deepEqual(await evalInSession(page.send, "S", "[...'abc'].map((c, i) => ({ c, i }))"), [{ c: "a", i: 0 }, { c: "b", i: 1 }, { c: "c", i: 2 }]);
  assert.deepEqual(
    page.calls.map((c) => c.method),
    ["Runtime.evaluate", "Runtime.callFunctionOn", "Runtime.releaseObject"]
  );
  const objectId = page.calls[1].params.objectId;
  assert.equal(page.calls[2].params.objectId, objectId);
  assert.equal(page.objects.size, 0, "nothing left in the page's object table");
  assert.equal(page.held(), 0);
  neverAwaited(page);
});

test("a promise is held by the page, polled till it fulfils, its value returned and the hold let go", async () => {
  const page = fakePage();
  const v = await evalInSession(page.send, "S", "new Promise((r) => setTimeout(() => r({ ok: 42, list: [1, 2] }), 60))", { pollMs: 5 });
  assert.deepEqual(v, { ok: 42, list: [1, 2] });
  neverAwaited(page);
  assert.ok(page.calls.filter((c) => c.method === "Runtime.evaluate").length > 3, "polled more than once");
  assert.equal(page.held(), 0, "the hold let go");
  await settle();
  assert.equal(page.objects.size, 0, "the promise's handle released");
});

test("while pending the promise is held strongly from globalThis, keyed by the document's token", async () => {
  const page = fakePage();
  let seen = null;
  const send = async (method, params, s) => {
    const r = await page.send(method, params, s);
    if (method === "Runtime.evaluate" && params.expression.includes("__pillEval") && !seen) seen = page.eval("JSON.stringify([...globalThis.__pillEval.held.values()].map((e) => e.p instanceof Promise))");
    return r;
  };
  assert.equal(await evalInSession(send, "S", "(async () => { await new Promise((r) => setTimeout(r, 30)); return 7; })()", { pollMs: 5 }), 7);
  assert.equal(seen, "[true]");
  assert.equal(page.eval("Object.keys(globalThis).includes('__pillEval')"), false, "not enumerable");
  assert.match(page.eval("globalThis.__pillEval.token"), /^[a-z0-9]{6,}$/);
});

test("a thenable that is not a promise is adopted as awaitPromise did", async () => {
  const page = fakePage();
  assert.equal(await evalInSession(page.send, "S", "({ then(r) { setTimeout(() => r(5), 10); } })", { pollMs: 5 }), 5);
  assert.equal(page.held(), 0);
});

test("a rejection is thrown with its exceptionDetails, and the hold let go", async () => {
  const page = fakePage();
  const e = await evalInSession(page.send, "S", "new Promise((_, no) => setTimeout(() => no(new TypeError('nope')), 20))", { pollMs: 5 }).catch((x) => x);
  assert.ok(e instanceof Error);
  // Its first line, as Chrome says an uncaught rejection: "Uncaught (in promise) TypeError: nope".
  assert.equal(e.exceptionDetails.text, "Uncaught (in promise) TypeError: nope");
  assert.equal(e.exceptionDetails.exception.subtype, "error");
  assert.equal(e.exceptionDetails.exception.className, "TypeError");
  assert.match(e.exceptionDetails.exception.description, /^TypeError: nope/);
  assert.equal(page.held(), 0);
  neverAwaited(page);
  // Not an Error: its value, as CDP gives a thrown primitive.
  const s = await evalInSession(page.send, "S", "new Promise((_, no) => setTimeout(() => no('plain'), 5))", { pollMs: 5 }).catch((x) => x);
  assert.equal(s.exceptionDetails.exception.type, "string");
  assert.equal(s.exceptionDetails.exception.value, "plain");
  assert.equal(s.exceptionDetails.text, "Uncaught (in promise) plain");
  assert.equal(page.held(), 0);
});

test("a synchronous throw keeps exceptionDetails as run always has", async () => {
  const page = fakePage();
  const e = await evalInSession(page.send, "S", "throw new Error('boom')").catch((x) => x);
  assert.ok(e.exceptionDetails);
  assert.match(e.exceptionDetails.exception.description, /boom/);
  assert.equal(e.message, JSON.stringify(e.exceptionDetails).slice(0, 1500));
  assert.doesNotMatch(e.message, /while running/, "the page's own exception is said as it is");
  await settle();
  assert.equal(page.objects.size, 0, "the exception's handle released");
});

test("a page that navigates while a promise is pending fails at once, naming the expression", async () => {
  const page = fakePage();
  const at = Date.now();
  const p = evalInSession(page.send, "S", "new Promise(() => {}) /* never */", { pollMs: 5 });
  setTimeout(() => page.navigate(), 40);
  const e = await p.catch((x) => x);
  assert.match(e.message, /document changed \(navigated or reloaded\)/);
  assert.match(e.message, /while running: new Promise\(\(\) => \{\}\) \/\* never \*\//);
  assert.ok(Date.now() - at < 2_000, "not a wait without end");
  assert.ok(!e.exceptionDetails);
});

test("an abort stops the polling at once and lets the hold go", async () => {
  const page = fakePage();
  const stop = new AbortController();
  const p = evalInSession(page.send, "S", "new Promise(() => {})", { signal: stop.signal, pollMs: 5 });
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(page.held(), 1);
  const before = page.calls.length;
  stop.abort();
  const e = await p.catch((x) => x);
  assert.equal(e.name, "AbortError");
  await settle();
  assert.equal(page.held(), 0, "let go on abort");
  const after = page.calls.length;
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(page.calls.length, after, "no polling after the abort");
  assert.ok(after - before <= 2, "at most the poll in flight and the release");
  // Already aborted: nothing sent.
  const quiet = fakePage();
  await assert.rejects(evalInSession(quiet.send, "S", "1", { signal: AbortSignal.abort() }), (x) => x.name === "AbortError");
  assert.equal(quiet.calls.length, 0);
});

test("a protocol error keeps the caller's stack and method, and says the expression, cut short", async () => {
  // As openApp's and connectExternal's send do: the origin made before the message goes, the error made in the
  // socket's handler later.
  const send = (method) => {
    const origin = new Error();
    return new Promise((_, reject) => setImmediate(() => reject(cdpError(method, { code: -32000, message: "Promise was collected" }, origin))));
  };
  const long = `window.__pill.showSync(${JSON.stringify({ phase: "history", pad: "x".repeat(800) })})`;
  async function auditTheSyncChrome() {
    return await evalInSession(send, "S", long);
  }
  const e = await auditTheSyncChrome().catch((x) => x);
  assert.equal(e.cdpMethod, "Runtime.evaluate");
  assert.equal(e.code, -32000);
  assert.match(e.message, /^Promise was collected \(Runtime\.evaluate\)\n {2}while running: window\.__pill\.showSync/);
  const ran = e.message.split("while running: ")[1];
  assert.ok(ran.length <= 301 && ran.endsWith("…"), `cut to 300: ${ran.length}`);
  assert.equal(e.stack.split("\n")[0], `Error: ${e.message.split("\n")[0]}`);
  assert.match(e.stack, /auditTheSyncChrome/, "the caller's frame");
  assert.match(e.stack, /evalInSession/);
  assert.doesNotMatch(e.stack, /processImmediate/, "not the handler's");
});

test("a protocol error mid-poll lets the hold go and names the expression", async () => {
  const page = fakePage();
  const p = evalInSession(page.send, "S", "new Promise((r) => setTimeout(r, 1000))", { pollMs: 5 });
  await new Promise((r) => setTimeout(r, 20));
  page.failNext = { method: "Runtime.evaluate", error: "Execution context was destroyed." };
  const e = await p.catch((x) => x);
  assert.match(e.message, /^Execution context was destroyed\.\n {2}while running: new Promise/);
  await settle();
  assert.equal(page.held(), 0);
});

test("cdpError without an origin, and snippetOf", () => {
  const e = cdpError("Page.navigate", { message: "Cannot navigate", data: "bad url" });
  assert.equal(e.message, "Cannot navigate (Page.navigate): bad url");
  assert.equal(snippetOf("a\n\n   b"), "a b");
  assert.equal(snippetOf("y".repeat(10), 4), "yyyy…");
});

test("a rejection with no words says Uncaught (in promise) alone, its description kept whole", async () => {
  const page = fakePage();
  const e = await evalInSession(page.send, "S", "Promise.reject('')", { pollMs: 5 }).catch((x) => x);
  assert.equal(e.exceptionDetails.text, "Uncaught (in promise)");
  const many = await evalInSession(page.send, "S", "Promise.reject(new Error('first line\\nsecond line'))", { pollMs: 5 }).catch((x) => x);
  assert.equal(many.exceptionDetails.text, "Uncaught (in promise) Error: first line", "the first line only");
  assert.match(many.exceptionDetails.exception.description, /^Error: first line\nsecond line\n/, "the description whole");
});

/** The timers Node holds open now: one left behind keeps a test's process alive after it ends. */
const timers = () => process.getActiveResourcesInfo().filter((r) => r === "Timeout").length;

test("timeoutMs: a promise not settled by then fails naming the expression, and its hold is let go", async () => {
  const page = fakePage();
  const at = Date.now();
  const e = await evalInSession(page.send, "S", "new Promise(() => {}) /* hangs */", { pollMs: 5, timeoutMs: 60 }).catch((x) => x);
  assert.ok(e instanceof Error);
  assert.match(e.message, /^timed out after 60ms\n {2}while running: new Promise\(\(\) => \{\}\) \/\* hangs \*\/$/);
  assert.equal(e.message.split("\n  while running: ").length, 2, "said once");
  assert.ok(!e.exceptionDetails, "not the page's own exception");
  assert.notEqual(e.name, "AbortError");
  assert.ok(Date.now() - at < 2_000, "not a wait without end");
  const drop = page.calls.at(-1);
  assert.equal(drop.method, "Runtime.evaluate");
  assert.match(drop.params.expression, /held\.delete\(id\); return true;/, "the last call lets the hold go");
  await settle();
  assert.equal(page.held(), 0, "let go on the deadline");
  const after = page.calls.length;
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(page.calls.length, after, "no polling after the deadline");
  neverAwaited(page);
});

test("timeoutMs: no timer is left behind, whichever way the wait ends", async () => {
  const page = fakePage();
  const before = timers();
  assert.equal(await evalInSession(page.send, "S", "Promise.resolve(3)", { pollMs: 5, timeoutMs: 600_000 }), 3);
  assert.equal(await evalInSession(page.send, "S", "4", { timeoutMs: 600_000 }), 4);
  await evalInSession(page.send, "S", "Promise.reject(new Error('x'))", { pollMs: 5, timeoutMs: 600_000 }).catch(() => {});
  await evalInSession(page.send, "S", "throw new Error('y')", { timeoutMs: 600_000 }).catch(() => {});
  const stop = new AbortController();
  const p = evalInSession(page.send, "S", "new Promise(() => {})", { pollMs: 5, timeoutMs: 600_000, signal: stop.signal });
  await new Promise((r) => setTimeout(r, 20));
  stop.abort();
  // The caller's abort wins over the deadline: an AbortError, as it always was.
  assert.equal((await p.catch((x) => x)).name, "AbortError");
  await evalInSession(page.send, "S", "new Promise(() => {})", { pollMs: 5, timeoutMs: 20 }).catch(() => {});
  await settle();
  assert.equal(timers(), before, "every deadline's timer cleared");
  // A deadline that is not a positive finite number is none.
  for (const timeoutMs of [0, -1, Infinity, NaN, "50"]) {
    const quick = fakePage();
    assert.equal(await evalInSession(quick.send, "S", "new Promise((r) => setTimeout(() => r(1), 30))", { pollMs: 5, timeoutMs }), 1, String(timeoutMs));
  }
});

/** `page`'s send, but the reply to the `n`th call kept back till `answer()` (the call itself still reaches the page). */
function keptBack(page, n) {
  let asked = 0;
  let answer;
  const opened = new Promise((r) => (answer = r));
  const send = async (...call) => {
    const mine = ++asked;
    const reply = await page.send(...call);
    if (mine === n) await opened;
    return reply;
  };
  return { send, answer };
}

test("a reply the page does not give ends with timeoutMs or the signal, and what it left is let go when it comes", async () => {
  const before = timers();
  // Each call of a promise's evaluation in turn: the expression, its hold, (its handle let go), a poll, the take.
  for (const [n, what] of [[1, "the expression"], [2, "the hold"], [4, "a poll"], [5, "the take"]]) {
    for (const by of ["timeoutMs", "signal"]) {
      const page = fakePage();
      const { send, answer } = keptBack(page, n);
      const stop = new AbortController();
      const reason = new Error("the test is over");
      const at = Date.now();
      if (by === "signal") setTimeout(() => stop.abort(reason), 30);
      const e = await evalInSession(send, "S", "Promise.resolve({ a: 1 })", by === "signal" ? { pollMs: 5, signal: stop.signal } : { pollMs: 5, timeoutMs: 30 }).catch((x) => x);
      assert.ok(Date.now() - at < 2_000, `${what}, ${by}: not a wait without end`);
      if (by === "signal") assert.equal(e, reason, `${what}: the caller's reason as it is`);
      else assert.match(e.message, /^timed out after 30ms\n {2}while running: Promise\.resolve/, what);
      answer();
      await new Promise((r) => setTimeout(r, 10));
      assert.equal(page.held(), 0, `${what}, ${by}: no hold left in the page`);
      assert.equal(page.objects.size, 0, `${what}, ${by}: no handle left in the page`);
      assert.equal(getEventListeners(stop.signal, "abort").length, 0, `${what}, ${by}: nothing left on the signal`);
    }
  }
  assert.equal(timers(), before, "no timer left");
});

test("an expression that throws after the wait ended has its handles released, and a late failure is nobody's", async () => {
  const page = fakePage();
  const { send, answer } = keptBack(page, 1);
  await assert.rejects(evalInSession(send, "S", "throw new Error('late')", { timeoutMs: 20 }), /^Error: timed out after 20ms/);
  answer();
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(page.objects.size, 0);
  let fail;
  const dead = () => new Promise((_, rej) => (fail = rej));
  await assert.rejects(evalInSession(dead, "S", "1", { timeoutMs: 20 }), /timed out after 20ms/);
  // Unhandled, it would fail this file.
  fail(new Error("the socket closed"));
  await settle();
});

test("timeoutMs: its error has the caller's stack, as a protocol error's has", async () => {
  const page = fakePage();
  async function whoAsked() {
    await evalInSession(page.send, "S", "new Promise(() => {})", { pollMs: 5, timeoutMs: 20 });
  }
  const e = await whoAsked().catch((x) => x);
  assert.match(e.stack, /^Error: timed out after 20ms\n {2}while running: new Promise/);
  assert.match(e.stack, /at .*whoAsked/);
  assert.match(e.stack, /browser-eval\.test\.mjs/);
});

test("openApp's run and a page()'s run wait RUN_TIMEOUT_MS by default, unless a signal bounds the wait", () => {
  assert.equal(RUN_TIMEOUT_MS, 60_000);
  const signal = new AbortController().signal;
  assert.deepEqual(deadlined(undefined), { timeoutMs: 60_000 });
  assert.deepEqual(deadlined({ signal }), { signal, timeoutMs: undefined });
  assert.deepEqual(deadlined({ timeoutMs: 5 }), { timeoutMs: 5 });
  assert.deepEqual(deadlined({ signal, timeoutMs: 5 }), { signal, timeoutMs: 5 });
  assert.deepEqual(deadlined({ userGesture: true, contextId: 3 }), { userGesture: true, contextId: 3, timeoutMs: 60_000 }, "the other options go through");
  // Past openApp's `stallMs`, and the look into one, so that a stall is what is reported.
  assert.deepEqual([0, 1_500, 45_000, 120_000].map((stallMs) => deadlined(undefined, stallMs).timeoutMs), [60_000, 60_000, 60_000, 135_000]);
  assert.deepEqual(deadlined({ timeoutMs: 5 }, 120_000), { timeoutMs: 5 }, "a caller's own is kept");
  const text = readFileSync(new URL("./browser.mjs", import.meta.url), "utf8");
  assert.ok(text.includes("const run = (expression, opts) => evalInSession(send, sessionId, seenOnly(expression), deadlined(opts, stallMs));"), "openApp's run");
  assert.ok(text.includes("const runOn = (expression, opts) => evalInSession(send, s, seenOnly(expression), deadlined(opts, stallMs));"), "a page()'s run");
});

test("userGesture goes on the expression's own evaluate only", async () => {
  const page = fakePage();
  assert.equal(await evalInSession(page.send, "S", "new Promise((r) => setTimeout(() => r('ok'), 20))", { pollMs: 5, userGesture: true }), "ok");
  const evaluates = page.calls.filter((c) => c.method === "Runtime.evaluate");
  assert.deepEqual(evaluates[0].params, { expression: "new Promise((r) => setTimeout(() => r('ok'), 20))", awaitPromise: false, returnByValue: false, userGesture: true });
  assert.ok(evaluates.slice(1).every((c) => !("userGesture" in c.params)), "not on the polls");
  const plain = fakePage();
  await evalInSession(plain.send, "S", "1", { userGesture: false });
  assert.ok(!("userGesture" in plain.calls[0].params), "false sends none");
});

test("contextId: the expression, its hold, every poll, the take and the drop are all in that world", async () => {
  const page = fakePage();
  const world = page.world();
  // A global only the world has: the expression ran there.
  assert.equal(await evalInSession(page.send, "S", "globalThis.where = 'world'", { contextId: world }), "world");
  assert.equal(page.eval("typeof where"), "undefined", "not set in the page's main world");
  page.calls.length = 0;
  const v = await evalInSession(page.send, "S", "new Promise((r) => setTimeout(() => r({ in: typeof where }), 30))", { pollMs: 5, contextId: world });
  assert.deepEqual(v, { in: "string" }, "ran in the world, where `where` is set");
  const evaluates = page.calls.filter((c) => c.method === "Runtime.evaluate");
  assert.ok(evaluates.length >= 3, "the expression, a poll and the take");
  assert.ok(evaluates.every((c) => c.params.contextId === world), "every evaluate names the world");
  assert.match(evaluates.at(-1).params.expression, /s\?\.held\.delete\(id\); return e\?\.v;/, "the take, in the world");
  assert.equal(page.held(world), 0, "the world's hold let go");
  assert.equal(page.eval("typeof globalThis.__pillEval"), "undefined", "nothing held in the page's main world");
  // Let go on the deadline: the drop goes to the world too.
  const hang = await evalInSession(page.send, "S", "new Promise(() => {})", { pollMs: 5, contextId: world, timeoutMs: 40 }).catch((x) => x);
  assert.match(hang.message, /^timed out after 40ms/);
  const drop = page.calls.at(-1);
  assert.match(drop.params.expression, /held\.delete\(id\); return true;/);
  assert.equal(drop.params.contextId, world, "the drop in the world");
  await settle();
  assert.equal(page.held(world), 0);
});

test("contextId: a poll in another world than the hold's would not find it (why every evaluate names it)", async () => {
  const page = fakePage();
  const world = page.world();
  // Forwarding contextId to the expression alone: the hold is made in the world, the polls read the main world's.
  const send = (method, params, s) => (params?.expression?.includes("__pillEval") ? page.send(method, { ...params, contextId: undefined }, s) : page.send(method, params, s));
  const e = await evalInSession(send, "S", "new Promise((r) => setTimeout(r, 30))", { pollMs: 5, contextId: world }).catch((x) => x);
  assert.match(e.message, /document changed/);
});

test("Runtime.exceptionRevoked takes the exception it revokes back out of what the page said, by session and id", () => {
  const said = [];
  const thrown = new Map();
  const threw = (sessionId, exceptionId, description) => exceptionSaid(said, thrown, { method: "Runtime.exceptionThrown", sessionId, params: { exceptionDetails: { exceptionId, text: "Uncaught", exception: { description } } } });
  const revoked = (sessionId, exceptionId) => exceptionSaid(said, thrown, { method: "Runtime.exceptionRevoked", sessionId, params: { reason: "Handler added to rejected promise", exceptionId } });
  assert.equal(threw("A", 1, "Error: early"), true);
  said.push({ level: "log", text: "between" });
  threw("B", 1, "Error: other session, same id");
  threw("A", 2, "Error: kept");
  assert.deepEqual(said[0], { level: "error", text: "Error: early" }, "an entry is { level, text } and no more");
  assert.equal(revoked("A", 1), true);
  assert.deepEqual(said.map((s) => s.text), ["between", "Error: other session, same id", "Error: kept"], "only A's 1 taken out");
  revoked("A", 1);
  revoked("A", 9);
  assert.equal(said.length, 3, "a revoke again, or of one never said, changes nothing");
  // A test that emptied what was said meanwhile: nothing else taken out.
  threw("", 3, "Error: no session");
  said.splice(0);
  said.push({ level: "error", text: "later" });
  revoked(undefined, 3);
  assert.deepEqual(said, [{ level: "error", text: "later" }]);
  assert.equal(thrown.size, 2, "B's 1 and A's 2 still revocable");
  // Its text as before: the exception's description, else the details' text.
  exceptionSaid(said, thrown, { method: "Runtime.exceptionThrown", params: { exceptionDetails: { text: "Uncaught SyntaxError" } } });
  exceptionSaid(said, thrown, { method: "Runtime.exceptionThrown", params: {} });
  assert.deepEqual(said.slice(-2), [{ level: "error", text: "Uncaught SyntaxError" }, { level: "error", text: "exception" }]);
  assert.equal(exceptionSaid(said, thrown, { method: "Runtime.consoleAPICalled", params: {} }), false, "anything else is not its");
  // openApp's listener hands both to it.
  const text = readFileSync(new URL("./browser.mjs", import.meta.url), "utf8");
  assert.ok(text.includes(`else if (m.method === "Runtime.exceptionThrown" || m.method === "Runtime.exceptionRevoked") exceptionSaid(said, thrown, m);`));
});

test("wordsSaid: a revoke takes its own words out of an array of plain words, and never another's the same", () => {
  const said = [];
  const hear = wordsSaid(said, { consoleErrors: true });
  const threw = (exceptionId, description, sessionId) => hear({ method: "Runtime.exceptionThrown", sessionId, params: { exceptionDetails: { exceptionId, text: "Uncaught", exception: { description } } } });
  const revoked = (exceptionId, sessionId) => hear({ method: "Runtime.exceptionRevoked", sessionId, params: { exceptionId } });
  const logged = (...args) => hear({ method: "Runtime.consoleAPICalled", params: { type: "error", args } });
  logged({ value: "Error: x" });
  threw(1, "Error: x");
  threw(1, "Error: x", "B");
  threw(2, "Error: y");
  assert.equal(revoked(1), true);
  assert.deepEqual(said, ["Error: x", "Error: x", "Error: y"]);
  revoked(1);
  revoked(9);
  assert.equal(said.length, 3, "a revoke again, or of one never said, changes nothing");
  revoked(1, "B");
  assert.deepEqual(said, ["Error: x", "Error: y"], "the console's words, the same, stay");
  // Emptied by the harness between two of its shots, then a console error in the words of one thrown before.
  said.length = 0;
  logged({ value: "Error: y" });
  revoked(2);
  assert.deepEqual(said, ["Error: y"], "an old revoke takes nothing new out");
  threw(3, "Error: z");
  said.length = 0;
  revoked(3);
  assert.deepEqual(said, []);
  logged({ value: "a" }, { description: "b" }, {});
  hear({ method: "Runtime.exceptionThrown", params: { exceptionDetails: { text: "Uncaught SyntaxError" } } });
  hear({ method: "Runtime.exceptionThrown", params: {} });
  revoked(undefined);
  assert.deepEqual(said, ["a b ", "Uncaught SyntaxError", "exception"]);
  assert.equal(hear({ method: "Runtime.consoleAPICalled", params: { type: "log", args: [] } }), false, "anything else is not its");
  const quiet = [];
  assert.equal(wordsSaid(quiet)({ method: "Runtime.consoleAPICalled", params: { type: "error", args: [{ value: "x" }] } }), false);
  assert.deepEqual(quiet, [], "console errors only where asked for");
});

test("saidSince: what was said after the mark, whatever was taken back or emptied from before it", () => {
  const said = [{ text: "a" }, { text: "b" }];
  const since = saidSince(said);
  assert.deepEqual(since(), []);
  said.push({ text: "b" });
  said.shift();
  assert.deepEqual(since(), [{ text: "b" }], "a revoke from before the mark hides nothing said after it");
  said.length = 0;
  said.push({ text: "c" });
  assert.deepEqual(since(), [{ text: "c" }]);
});

test("the harnesses that keep what a page said in words hear Chrome take an exception back", () => {
  for (const name of [
    "appdrop-release-shots.mjs",
    "asks-interactive-shots.mjs",
    "chat-infinite-scroll.test.mjs",
    "cua-ask-shots.mjs",
    "data-sources-shots.mjs",
    "deliverables-chip-geometry.test.mjs",
    "deliverables-image-fit.test.mjs",
    "deliverables-inline-edit-browser.test.mjs",
    "deliverables-step4c.test.mjs",
    "deliverables-strip-fade-resize.test.mjs",
    "deliverables-un1-browser.test.mjs",
    "deliverables-un1-shots.mjs",
    "deliverables-voice-harness.mjs",
    "deliverables-zoom-expand-swipe.test.mjs",
    "integration-health-shots.mjs",
    "media-render-shots.mjs",
    "pdf-acrobat-parity.test.mjs",
    "pdf-editor-browser.test.mjs",
    "pdf-iter2-browser.test.mjs",
    "pdf-iter3a-browser.test.mjs",
    "pdf-iter3b-browser.test.mjs",
    "picker-reaching.test.mjs",
    "provider-picker-browser.test.mjs",
    "reply-stream.test.mjs",
    "tray-fresh-load-browser.test.mjs",
    "ux-audit-wave-e1-shots.mjs",
    "vault-shots.mjs",
  ]) {
    const text = readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
    assert.match(text, /\bhear\(m\);/, `${name} hands its messages to wordsSaid`);
    assert.ok(!text.includes('"Runtime.exceptionThrown"'), `${name} reads no exception itself`);
  }
});

/**
 * A mark by count on what a page said: `const before = app.said.length;`, by any name (`lab.page.said`, `pages[0].said`,
 * `said` alone), with or without a fallback. Not a list kept under it (`v.said.lists.length`), what a call gives
 * (`said().length`), a sum (`+=`) or a comparison, nor a page fixture's own (`globalThis.__said`). Rarer spellings go
 * unseen, as no harness has one: `(app.said || []).length`, the whole in parentheses, a comment after it, and a count
 * kept as a property or handed on (`{ from: app.said.length }`).
 */
const COUNT_MARK = /(?<![=!<>+*/-])=\s*\(*(?:[\w$]+(?:\[[^\]\n]*\])*\??\.)*said(?:\s*\?\?\s*\[\]\s*\))?\)*\??\.length\s*(?:\?\?\s*0\s*)?(?:[;,]|$)/m;

test("a mark by count is known by any name, and nothing else is taken for one", () => {
  for (const mark of ["const n = app.said.length;", "n = b.said.length;", "const n = (page.said ?? []).length;", "const n = lab.said.length;", "const n = this.page.said.length;", "const n = pages[0].said.length;", "const n = app?.said?.length ?? 0;", "const n = said.length;", "let a = tab.said.length, b = 1;", "const n = win.said.length\nnext();"]) assert.match(mark, COUNT_MARK);
  for (const other of ["const saidAt = globalThis.__said.length;", "const n = v.said.lists.length;", "const n = smoke.said().length;", "const n = (await said(app)).length;", "seen += said.length;", "if (n === app.said.length) go();", "ok = n === app.said.length;", "until(() => said.length === 2);", "app.said.length = 0;", "const none = app.said.length === 0;", "const since = saidSince(app.said);"]) assert.doesNotMatch(other, COUNT_MARK);
});

test("every harness here that hears an uncaught exception hears Chrome take it back, and none marks what was said by a count", () => {
  const here = new URL("./", import.meta.url);
  // The helpers themselves, and the two tests that hand them events of their own making.
  const theirs = new Set(["browser-eval.test.mjs", "ni-p3-asks-lab.test.mjs", "eval-in-session.mjs"]);
  for (const name of readdirSync(here).filter((n) => n.endsWith(".mjs") && !theirs.has(n))) {
    const text = readFileSync(new URL(name, here), "utf8");
    if (text.includes("Runtime.exceptionThrown")) assert.ok(text.includes("Runtime.exceptionRevoked") || /\b(?:hear|exceptionSaid)\(/.test(text), `${name}: Runtime.exceptionThrown without Runtime.exceptionRevoked (exceptionSaid, wordsSaid)`);
    assert.doesNotMatch(text, COUNT_MARK, `${name}: a mark by count misses what is said after a revoke (saidSince)`);
  }
});

test("throwDescribed: the page's exception as its description alone, its details kept; any other failure as it is", async () => {
  const page = fakePage();
  const e = await evalInSession(page.send, "S", "Promise.reject(new TypeError('nope'))", { pollMs: 5 }).catch(throwDescribed).catch((x) => x);
  assert.match(e.message, /^TypeError: nope/);
  assert.equal(e.exceptionDetails.exception.className, "TypeError");
  const bare = { exceptionDetails: { text: "Uncaught SyntaxError" } };
  assert.throws(() => throwDescribed(bare), { message: "Uncaught SyntaxError", exceptionDetails: bare.exceptionDetails });
  const gone = new Error("No session with given id");
  assert.throws(() => throwDescribed(gone), (x) => x === gone);
});
