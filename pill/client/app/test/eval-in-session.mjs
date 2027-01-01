// An expression evaluated in a page over CDP, a promise's value once it settles, held from the page meanwhile: what every
// test and shot harness evaluates with, in place of asking CDP to await a promise. It starts no browser and no hub, so a
// test that drives a stand-in for them can import it and still run where there is neither (tools/list-unit-tests.mjs);
// browser.mjs, which starts both, passes it on.

/** `expression`, whitespace folded and cut to `most` characters, for an error saying what it was running. */
export const snippetOf = (expression, most = 300) => {
  const s = String(expression).replace(/\s+/g, " ").trim();
  return s.length > most ? `${s.slice(0, most)}…` : s;
};

// The page's side of evalInSession. A promise (or any thenable) the expression gave is held from `globalThis` in a
// per-document store, keyed by the store's random token and a counter, until it settles: never only weakly, as CDP's
// `awaitPromise` holds it (a pending one the GC takes fails as "Promise was collected"). Not enumerable, so no
// walk of `window` the app or a test makes meets it. A non-thenable is returned as it is, by value, as a plain
// `Runtime.evaluate({ returnByValue: true })` returns it; a thenable's handle, `token:id`, is a string, which an
// object never is.
const EVAL_STORE = "__pillEval";
const HOLD_FN = `function () {
  if (typeof this.then !== "function") return this;
  let s = globalThis.${EVAL_STORE};
  if (!s) Object.defineProperty(globalThis, "${EVAL_STORE}", { value: (s = { token: Math.random().toString(36).slice(2) + Date.now().toString(36), next: 0, held: new Map() }), configurable: true });
  const id = ++s.next;
  const e = { p: this, done: false, ok: false, v: undefined, err: null };
  s.held.set(id, e);
  Promise.resolve(this).then((v) => { e.done = true; e.ok = true; e.v = v; e.p = null; }, (err) => { e.done = true; e.err = err; e.p = null; });
  return s.token + ":" + id;
}`;
// Where a held promise is: 0 pending, 1 fulfilled (its value read next), "gone" the document it was held in is not
// the page's now (navigated, reloaded), "lost" its entry no longer there, or its rejection described (and let go).
const pollExpr = (token, id) => `((t, id) => {
  const s = globalThis.${EVAL_STORE};
  if (!s || s.token !== t) return "gone";
  const e = s.held.get(id);
  if (!e) return "lost";
  if (!e.done) return 0;
  if (e.ok) return 1;
  s.held.delete(id);
  const x = e.err;
  const isError = x instanceof Error || (x !== null && typeof x === "object" && typeof x.stack === "string" && typeof x.message === "string");
  const kind = x === null ? "object" : typeof x;
  let description;
  try { description = isError ? String(x.stack || x.name + ": " + x.message) : String(x); } catch { description = Object.prototype.toString.call(x); }
  const primitive = x === null || (kind !== "object" && kind !== "function" && kind !== "symbol" && kind !== "bigint");
  return { rejected: true, isError, primitive, kind, className: x?.constructor?.name ?? "", description, value: primitive ? x : undefined };
})(${JSON.stringify(token)}, ${id})`;
// A fulfilled promise's value, returned on its own (by value, as `awaitPromise` with `returnByValue` returned it) and
// its entry let go.
const takeExpr = (token, id) => `((t, id) => { const s = globalThis.${EVAL_STORE}; const e = s && s.token === t ? s.held.get(id) : undefined; s?.held.delete(id); return e?.v; })(${JSON.stringify(token)}, ${id})`;
const dropExpr = (token, id) => `((t, id) => { const s = globalThis.${EVAL_STORE}; if (s && s.token === t) s.held.delete(id); return true; })(${JSON.stringify(token)}, ${id})`;

/** The page's own exception as an Error, its `exceptionDetails` kept (as `run` has always thrown it). */
const pageThrew = (exceptionDetails) => Object.assign(new Error(JSON.stringify(exceptionDetails).slice(0, 1500)), { exceptionDetails });

/** A reply that threw: its handles (Chrome wraps the throw as the result and as the exception) let go. */
const releaseThrown = (send, sessionId, r) => {
  const ids = new Set(r?.exceptionDetails ? [r.result?.objectId, r.exceptionDetails.exception?.objectId] : []);
  for (const objectId of ids) if (objectId) send("Runtime.releaseObject", { objectId }, sessionId).catch(() => {});
};

const aborted = (signal) => signal.reason ?? Object.assign(new Error("evalInSession: aborted"), { name: "AbortError" });
const pause = (ms, signal) =>
  new Promise((res, rej) => {
    if (signal?.aborted) return rej(aborted(signal));
    const t = setTimeout(() => {
      signal?.removeEventListener("abort", stop);
      res();
    }, ms);
    const stop = () => {
      clearTimeout(t);
      rej(aborted(signal));
    };
    signal?.addEventListener("abort", stop, { once: true });
  });
/**
 * A reply already asked for, or `signal`'s abort if that comes first (a page whose thread is busy answers nothing for
 * as long as it is). A reply that comes after all goes to `late`, for what it left in the page to be let go; one that
 * fails by then has nobody to tell.
 */
const orAborted = (reply, signal, late = () => {}) =>
  !signal
    ? reply
    : new Promise((res, rej) => {
        let gone = false;
        const stop = () => {
          gone = true;
          rej(aborted(signal));
        };
        if (signal.aborted) stop();
        else signal.addEventListener("abort", stop, { once: true });
        reply.then(
          (v) => {
            signal.removeEventListener("abort", stop);
            if (gone) late(v);
            else res(v);
          },
          (e) => {
            signal.removeEventListener("abort", stop);
            rej(e);
          },
        );
      });

/**
 * `expression` evaluated in a page (CDP session `sessionId`, over `send(method, params, sessionId)`), its value back
 * by value, a promise's once it settles: what `Runtime.evaluate({ awaitPromise: true, returnByValue: true })` gives,
 * without CDP's weak hold on the promise. The expression is sent as it is (never wrapped), so any script that
 * evaluates does here too.
 * - A primitive (`undefined`, `null`, a number, a string, a boolean): one round trip.
 * - An object: its value read by `Runtime.callFunctionOn`, then its handle released.
 * - A promise or thenable: held from the page (HOLD_FN) and polled every `pollMs` till it settles, then let go. The
 *   page navigating or reloading meanwhile fails at once (its store is gone), as does `signal` aborting, and the
 *   hold is let go on any way out.
 * The page's exception, thrown or a rejection, is an Error with its `exceptionDetails`; any other failure (the
 * protocol's, the page gone, `timeoutMs` passing) says the expression it was running.
 * - `timeoutMs` (a positive number): the whole wait ends by then, whether for a promise still pending (let go) or for a
 *   reply the page has not given (a loop that never ends), its error saying so with the caller's own stack. `signal`
 *   ends either as soon.
 * - `userGesture`: evaluated as if the person had just pressed or clicked (full screen, the clipboard ask for one).
 * - `contextId`: evaluated in that execution context (an isolated world's), its hold polled and let go there too.
 */
export async function evalInSession(send, sessionId, expression, { signal, pollMs = 15, timeoutMs, userGesture, contextId } = {}) {
  let held = null;
  // `contextId` on every evaluate: the hold lives in the context the expression ran in, and is read and let go there.
  const inContext = contextId == null ? {} : { contextId };
  // A deadline: its own signal, aborted by the caller's too, so one wait (pause) hears either.
  const deadline = typeof timeoutMs === "number" && Number.isFinite(timeoutMs) && timeoutMs > 0;
  const ctl = deadline ? new AbortController() : null;
  // Made here, where the stack still has the caller in it: in the timer it would have only Node's. A plain Error, not
  // an AbortError: said below with the expression it was running.
  const tooLate = deadline ? new Error(`timed out after ${timeoutMs}ms`) : null;
  let timer = null;
  const forward = () => ctl.abort(signal.reason);
  if (ctl) {
    if (signal?.aborted) ctl.abort(signal.reason);
    else {
      signal?.addEventListener("abort", forward, { once: true });
      timer = setTimeout(() => ctl.abort(tooLate), timeoutMs);
    }
  }
  const wait = ctl ? ctl.signal : signal;
  const release = (objectId) => send("Runtime.releaseObject", { objectId }, sessionId).catch(() => {});
  const handleOf = (handle) => ({ token: handle.slice(0, handle.lastIndexOf(":")), id: Number(handle.slice(handle.lastIndexOf(":") + 1)) });
  const drop = ({ token, id }) => send("Runtime.evaluate", { expression: dropExpr(token, id), awaitPromise: false, returnByValue: true, ...inContext }, sessionId).catch(() => {});
  try {
    if (signal?.aborted) throw aborted(signal);
    const r = await orAborted(
      send("Runtime.evaluate", { expression, awaitPromise: false, returnByValue: false, ...(userGesture ? { userGesture: true } : {}), ...inContext }, sessionId),
      wait,
      (late) => (late?.exceptionDetails ? releaseThrown(send, sessionId, late) : late?.result?.objectId && release(late.result.objectId)),
    );
    releaseThrown(send, sessionId, r);
    if (r.exceptionDetails) throw pageThrew(r.exceptionDetails);
    const objectId = r.result?.objectId;
    if (!objectId) return r.result?.value;
    let got;
    try {
      got = await orAborted(
        send("Runtime.callFunctionOn", { objectId, functionDeclaration: HOLD_FN, awaitPromise: false, returnByValue: true }, sessionId),
        wait,
        (late) => typeof late?.result?.value === "string" && drop(handleOf(late.result.value)),
      );
    } finally {
      release(objectId);
    }
    if (got.exceptionDetails) throw pageThrew(got.exceptionDetails);
    // An object's value is never a string: a string is a held thenable's handle.
    if (typeof got.result?.value !== "string") return got.result?.value;
    held = handleOf(got.result.value);
    for (let first = true; ; first = false) {
      if (!first) await pause(pollMs, wait);
      else if (wait?.aborted) throw aborted(wait);
      const p = await orAborted(send("Runtime.evaluate", { expression: pollExpr(held.token, held.id), awaitPromise: false, returnByValue: true, ...inContext }, sessionId), wait);
      if (p.exceptionDetails) throw pageThrew(p.exceptionDetails);
      const state = p.result?.value;
      if (state === 0) continue;
      if (state === "gone" || state === "lost") {
        held = null;
        throw new Error(state === "gone" ? "the page's document changed (navigated or reloaded) before the promise settled" : "the page let go of the promise before it settled");
      }
      if (state === 1) {
        const t = await orAborted(send("Runtime.evaluate", { expression: takeExpr(held.token, held.id), awaitPromise: false, returnByValue: true, ...inContext }, sessionId), wait);
        held = null;
        if (t.exceptionDetails) throw pageThrew(t.exceptionDetails);
        return t.result?.value;
      }
      if (!state?.rejected) throw new Error(`the page's hold answered ${JSON.stringify(state)}`);
      held = null;
      // Rejected: as CDP's `awaitPromise` said it, its `exceptionDetails` the rejection's.
      const exception = state.isError
        ? { type: "object", subtype: "error", className: state.className || "Error", description: state.description }
        : state.primitive
          ? { type: state.kind, ...(state.value === null ? { subtype: "null" } : {}), value: state.value, description: state.description }
          : { type: state.kind, className: state.className, description: state.description };
      // Its first line in `text`, as Chrome's own "Uncaught (in promise) TypeError: nope" says it.
      const head = String(state.description ?? "").split("\n")[0].trim();
      throw pageThrew({ exceptionId: 0, text: head ? `Uncaught (in promise) ${head}` : "Uncaught (in promise)", lineNumber: 0, columnNumber: 0, exception });
    }
  } catch (e) {
    if (held) drop(held);
    if (e?.exceptionDetails || e?.name === "AbortError" || (signal?.aborted && e === signal.reason)) throw e;
    throw withExpression(e, expression);
  } finally {
    // Nothing left to keep Node alive or to hear the caller's signal after.
    if (timer) clearTimeout(timer);
    signal?.removeEventListener("abort", forward);
  }
}

/**
 * For evalInSession's `.catch`: the page's own exception thrown on as its description alone (its details kept), for a
 * harness whose errors are read as the page's words; any other failure as it is.
 */
export function throwDescribed(e) {
  const d = e?.exceptionDetails;
  throw d ? Object.assign(new Error(d.exception?.description ?? d.text), { exceptionDetails: d }) : e;
}

/** `e` with what was running when it failed (its message and stack's first line), once. */
function withExpression(e, expression) {
  if (!(e instanceof Error)) e = new Error(String(e));
  if (e.message.includes("\n  while running: ")) return e;
  const was = e.message;
  e.message = `${was}\n  while running: ${snippetOf(expression)}`;
  const head = `${e.name}: ${was}`;
  if (typeof e.stack === "string" && e.stack.startsWith(head)) e.stack = `${e.name}: ${e.message}${e.stack.slice(head.length)}`;
  return e;
}
