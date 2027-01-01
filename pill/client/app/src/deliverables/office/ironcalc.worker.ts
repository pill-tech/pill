// IronCalc in a Web Worker of its own, to calculate formula results only: a plain ES module worker, single-threaded
// WebAssembly with unshared memory (no `SharedArrayBuffer`, no COOP/COEP). Its `.wasm` is a file of the build, fetched
// from this origin when the worker first calculates (nothing of it is in the page's first chunk; the build serves a
// brotli copy beside it), never from elsewhere. The workbook is read with `Model.fromXlsx`, from a copy with what
// IronCalc needs put in where the file leaves it out (`ironcalcCompat.ts`); nothing here writes one.
//
// Requests are `{ id, type: "recalc", req }`, `{ type: "warm" }` (start IronCalc now, no answer),
// `{ type: "commit", written, key, dropped }` and `{ type: "dispose" }`;
// a recalculation says `{ id, started: true }` once IronCalc has started (its bound runs from there), then answers
// `{ id, ok: true, result }` or `{ id, ok: false, error, crashed? }`. A trap leaves the instance unusable: the worker
// says `crashed` and closes itself, and the client starts a fresh one.

import init, { Model } from "@ironcalc/wasm-xlsx";
import wasmUrl from "@ironcalc/wasm-xlsx/wasm_bg.wasm?url";
import { CalcCore, type CalcModel, type RecalcRequest } from "./ironcalcBridge";
import { compatibleReader } from "./ironcalcCompat";

interface Scope {
  onmessage: ((event: { data: unknown }) => void) | null;
  postMessage(message: unknown): void;
  close(): void;
}

const scope = self as unknown as Scope;
let ready: Promise<unknown> | null = null;
let dead = false;
/** The calculation asked for last: the next waits for it, as what is committed after is keyed to the model the last one left. */
let last: Promise<unknown> = Promise.resolve();

/** Loads the module once from the build's own file; a failed load is tried again by the next request. */
const start = () =>
  (ready ??= init({ module_or_path: new URL(wasmUrl, import.meta.url) }).catch((e: unknown) => {
    ready = null;
    throw e;
  }));

/** The time zone `NOW()` and `TODAY()` are calculated in: the person's own, else UTC. */
function timeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

const isTrap = (e: unknown) => (typeof WebAssembly !== "undefined" && e instanceof WebAssembly.RuntimeError) || e instanceof RangeError;

const open = (bytes: Uint8Array): CalcModel => {
  const read = (zone: string) => Model.fromXlsx(bytes, "Workbook", "en", zone, "en") as unknown as CalcModel;
  const zone = timeZone();
  try {
    return read(zone);
  } catch (e) {
    // A time zone IronCalc does not know: read in UTC. After a trap the instance is unusable, so nothing is tried on it.
    if (isTrap(e) || zone === "UTC") throw e;
    return read("UTC");
  }
};

const reader = compatibleReader(open);
const core = new CalcCore(reader.load);

scope.onmessage = (event) => {
  const msg = event.data as { id?: unknown; type?: unknown; req?: RecalcRequest; written?: unknown; key?: unknown; dropped?: unknown };
  if (typeof msg?.id !== "number") return;
  const id = msg.id;
  if (msg.type === "dispose") {
    core.dispose();
    scope.close();
    return;
  }
  if (msg.type === "warm") {
    // IronCalc started ahead of the first recalculation; a failure here is met again (and said) by that one.
    if (!dead) void start().catch(() => undefined);
    return;
  }
  if (msg.type === "commit") {
    const dropped = Array.isArray(msg.dropped) ? msg.dropped.filter((d): d is string => typeof d === "string") : [];
    core.commit(msg.written === true, typeof msg.key === "string" ? msg.key : null, dropped);
    return;
  }
  if (dead) {
    scope.postMessage({ id, ok: false, crashed: true, error: "the calculation stopped" });
    return;
  }
  if (msg.type !== "recalc" || !msg.req || !(msg.req.bytes instanceof Uint8Array)) {
    scope.postMessage({ id, ok: false, error: "not a request the calculation takes" });
    return;
  }
  const req = msg.req;
  last = last
    .then(start)
    .then(async () => {
      if (dead) return;
      scope.postMessage({ id, started: true });
      scope.postMessage({ id, ok: true, result: await reader.run(() => core.recalc(req)) });
    })
    .catch((e: unknown) => {
      if (isTrap(e)) {
        dead = true;
        scope.postMessage({ id, ok: false, crashed: true, error: e instanceof Error ? e.message : String(e) });
        scope.close();
        return;
      }
      // A workbook IronCalc cannot read: nothing is calculated, the model is dropped and read again next time.
      core.dispose();
      scope.postMessage({ id, ok: false, error: e instanceof Error ? e.message : String(e) });
    });
};
