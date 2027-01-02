// PO-1B: Pill Office built in, with no page. The engine's worker client (typed refusals, a `panic = "abort"` trap or a
// stuck call ending the worker and starting a fresh one), the staged-operation journal (bounded, quota-safe, keyed by
// the exact bytes), the drawing engine's guard (0.23.1's methods), the edit session (stage, refuse, undo, redo, save,
// conflict, crash and restore), the operations each editor stages, the words people read, and Compare's lines. Then,
// when the prebuilt `pill-office-wasm` is in the tree, the real engine end to end: edits staged as the editors stage
// them, saved, opened again under the default limits, and written out for the third-party readers (`OFFICE_ROUNDTRIP_OUT`).

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { closureOf, closureOfAll } from "./office-closure.mjs";
import { rooted, S as Idle } from "./office-commit-race.mjs";
import * as Files from "./office-unopened-files.mjs";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const OFFICE = resolve(APP, "src/deliverables/office");

const [W, J, G, S, O, R, D, H, F, AC, M, AR] = await loadMany([
  "deliverables/office/wasmClient",
  "deliverables/office/opJournal",
  "deliverables/office/workerGuard",
  "deliverables/office/editSession",
  "deliverables/office/officeOps",
  "deliverables/office/refusalWords",
  "deliverables/office/diffWords",
  "deliverables/hostContext",
  "deliverables/office/saveFlow",
  "deliverables/adapterContract",
  "deliverables/office/sheetEditorModel",
  "deliverables/around",
]);

const code = (rel) =>
  asEnglish(readFileSync(resolve(OFFICE, rel), "utf8"), { tr: "" })
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

// ------------------------------------------------------------------------------------------------- fakes

/**
 * A worker that answers each request with `answer(req)`: `{ ok, result | error }`, `"crash"` (a trap on that call's
 * input, the module loaded), `"startCrash"` (a trap while the module loads, `atStart`), or null for none.
 */
function fakeWorker(answer = () => ({ ok: true, result: null })) {
  const w = {
    sent: [],
    terminated: false,
    onmessage: null,
    onerror: null,
    onmessageerror: null,
    postMessage(msg, transfer) {
      w.sent.push({ msg, transfer });
      const a = answer(msg);
      if (a === null) return;
      queueMicrotask(() => {
        if (a === "crash") w.onmessage?.({ data: { id: msg.id, ok: false, crashed: true, error: "unreachable" } });
        else if (a === "startCrash") w.onmessage?.({ data: { id: msg.id, ok: false, crashed: true, atStart: true, error: "unreachable" } });
        else w.onmessage?.({ data: { id: msg.id, ...a } });
      });
    },
    terminate() {
      w.terminated = true;
    },
  };
  return w;
}

function memoryStorage({ quota = Infinity, broken = false } = {}) {
  const m = new Map();
  return {
    m,
    getItem: (k) => (broken ? (() => { throw new Error("blocked"); })() : (m.get(k) ?? null)),
    setItem: (k, v) => {
      if (broken) throw new Error("blocked");
      if (v.length > quota) throw Object.assign(new Error("QuotaExceededError"), { name: "QuotaExceededError" });
      m.set(k, v);
    },
    removeItem: (k) => m.delete(k),
  };
}

const KEY = { deliverableId: "del_1", baseRevisionId: "rev_3", baseSha256: "ab".repeat(32) };

/** An engine whose document is a list of applied op names: enough to see what a session sends and keeps. */
function fakeEngine({ refuse = () => null, crashTimes = 0 } = {}) {
  let crashes = crashTimes;
  const enc = (list) => new TextEncoder().encode(JSON.stringify(list));
  const dec = (bytes) => JSON.parse(new TextDecoder().decode(bytes));
  const engine = {
    calls: [],
    async inspectDocument(bytes) {
      const list = dec(bytes);
      return { kind: "xlsx", base_hash: `h${list.length}:${list.join(",")}`, audit: { kind: "xlsx" }, capabilities: { kind: "xlsx", level: "editable", operations: [], features: [] }, targets: { sheets: [], blocks: [], slides: [] }, applied: list };
    },
    async applyOperationsDetailed(bytes, batch) {
      engine.calls.push(batch.ops.map((o) => o.op));
      if (crashes > 0) {
        crashes--;
        throw new W.WasmWorkerCrashedError();
      }
      const r = refuse(batch);
      if (r) throw new W.OfficeRefusal(r);
      const list = [...dec(bytes), ...batch.ops.map((o) => o.cell ?? o.op)];
      return { bytes: enc(list), base_hash: "", result_hash: "", modified_parts: [], added_parts: [], removed_parts: [], untouched_verified: 0, recalc_on_load: false, changes: { changes: [] } };
    },
  };
  return { engine, enc, dec };
}

const setOp = (cell) => ({ op: "xlsx_set_cell_value", sheet: { name: "S" }, cell, value: { type: "number", value: 1 } });

// ------------------------------------------------------------------------------------------------- the worker client

describe("pill-office-wasm worker client", () => {
  test("calls cross as { id, method, args }; bytes are copied and transferred, the caller's kept", async () => {
    const w = fakeWorker((m) => ({ ok: true, result: m.method === "inspect_document" ? { kind: "docx" } : "0.1.0" }));
    const c = new W.OfficeWasmClient(() => w);
    assert.equal(await c.engineVersion(), "0.1.0");
    const mine = new Uint8Array([1, 2, 3]);
    assert.equal((await c.inspectDocument(mine)).kind, "docx");
    const sent = w.sent[1];
    assert.equal(sent.msg.method, "inspect_document");
    assert.deepEqual([...sent.msg.args[0]], [1, 2, 3]);
    assert.notEqual(sent.msg.args[0], mine, "a copy crosses");
    assert.equal(sent.transfer[0], sent.msg.args[0].buffer);
    assert.equal(mine.length, 3, "the caller's bytes stay usable");
    c.destroy();
  });

  test("a refusal is typed; a plain failure is an Error", async () => {
    const w = fakeWorker((m) => (m.method === "apply_operations_detailed" ? { ok: false, error: { code: "stale_hash", op_index: 2, op: "xlsx_set_cell_value", message: "changed" } } : { ok: false, error: "fetch failed" }));
    const c = new W.OfficeWasmClient(() => w);
    const e = await c.applyOperationsDetailed(new Uint8Array(1), { ops: [] }).catch((x) => x);
    assert.ok(W.isRefusal(e));
    assert.equal(e.code, "stale_hash");
    assert.equal(e.opIndex, 2);
    const plain = await c.engineVersion().catch((x) => x);
    assert.equal(W.isRefusal(plain), false);
    assert.equal(plain.message, "fetch failed");
    c.destroy();
  });

  test("panic=abort: a trap rejects every waiting call as crashed, ends the worker and the next call starts a fresh one", async () => {
    const workers = [];
    let n = 0;
    const c = new W.OfficeWasmClient(() => {
      const first = n++ === 0;
      // The first worker starts (answers its first call), then traps on an edit while another call waits.
      const w = fakeWorker((m) => (first && m.method === "apply_operations_detailed" ? "crash" : first && m.id === 1 ? { ok: true, result: "started" } : first ? null : { ok: true, result: "fresh" }));
      workers.push(w);
      return w;
    });
    const heard = [];
    c.onCrash((e) => heard.push(e.message));
    assert.equal(await c.engineVersion(), "started");
    const waiting = c.engineVersion();
    const trap = c.applyOperationsDetailed(new Uint8Array(1), { ops: [] });
    await assert.rejects(trap, (e) => W.isWasmCrash(e) && e instanceof W.WasmWorkerCrashedError);
    await assert.rejects(waiting, (e) => W.isWasmCrash(e));
    assert.equal(workers[0].terminated, true);
    assert.equal(workers.length, 1, "nothing is started until a call needs it (#18966 P1-1)");
    assert.equal(heard.length, 1);
    assert.equal(await c.engineVersion(), "fresh");
    assert.equal(workers.length, 2);
    assert.equal(c.respawns, 1);
    c.destroy();
  });

  test("an error event or a call with no answer in time is a crash too; a stale worker's words are ignored", async () => {
    // Review 2 m2: one that never answers in time is said as a timeout (a crash), not as an engine that couldn't start.
    const silent = fakeWorker(() => null);
    const c = new W.OfficeWasmClient(() => silent, 20);
    // A worker that starts (answers once) and then stops answering is a crash.
    const w0 = fakeWorker(() => ({ ok: true, result: "v" }));
    const started = new W.OfficeWasmClient(() => w0, 20);
    assert.equal(await started.engineVersion(), "v");
    const p = started.engineVersion();
    w0.onerror({ message: "out of memory" });
    await assert.rejects(p, (e) => W.isWasmCrash(e) && /out of memory/.test(e.message));
    // The old worker speaking late changes nothing.
    w0.onmessage?.({ data: { id: 99, ok: true } });
    started.destroy();
    await assert.rejects(started.engineVersion(), /closed/);
    await assert.rejects(c.engineVersion(), (e) => W.isWasmCrash(e) && !W.isEngineUnavailable(e) && e.message === W.WASM_WORDS.noAnswer);
    assert.equal(silent.terminated, true);
    c.destroy();
  });

  test("Review 2 m2: a slow first call that times out is no failed start: it never trips the page-wide pause", async () => {
    let now = 1_000;
    const workers = [];
    const c = new W.OfficeWasmClient(
      () => {
        const w = fakeWorker(() => null);
        workers.push(w);
        return w;
      },
      10,
      () => now,
    );
    for (let k = 0; k < W.WASM_MOST_FAILED_STARTS + 2; k++) {
      const e = await c.engineVersion().catch((x) => x);
      assert.ok(W.isWasmCrash(e), `timeout ${k} is a crash`);
      assert.equal(W.isEngineUnavailable(e), false, `timeout ${k} is not "couldn't start"`);
      assert.equal(R.failureWords(e, "open"), R.SESSION_WORDS.openCrashed);
    }
    assert.equal(workers.length, W.WASM_MOST_FAILED_STARTS + 2, "every call is tried on a worker: no pause");
    // An error event before any answer still counts: the script did not load.
    const broken = new W.OfficeWasmClient(
      () => {
        const w = fakeWorker(() => null);
        queueMicrotask(() => w.onerror?.({ message: "Failed to load worker script" }));
        return w;
      },
      60_000,
      () => now,
    );
    const e = await broken.engineVersion().catch((x) => x);
    assert.ok(W.isEngineUnavailable(e));
    assert.equal(e.message, W.WASM_WORDS.unavailable);
    c.destroy();
    broken.destroy();
  });

  test("Review 2 P2-A: an engine that traps on every start never loops: failed starts trip the pause, onCrash fires at most once", async () => {
    let now = 1_000;
    const workers = [];
    const inspection = { kind: "xlsx", base_hash: "h0", audit: { kind: "xlsx" }, capabilities: { kind: "xlsx", level: "editable", operations: [], features: [] }, targets: { sheets: [], blocks: [], slides: [] } };
    const c = new W.OfficeWasmClient(
      () => {
        const first = workers.length === 0;
        // Only the very first worker answers one call (it opens the file), then traps on an edit; every later worker
        // traps while its module loads.
        const w = fakeWorker((m) => (first && m.id === 1 ? { ok: true, result: inspection } : first ? "crash" : "startCrash"));
        workers.push(w);
        return w;
      },
      60_000,
      () => now,
    );
    let crashes = 0;
    // The worst a listener could do (the old onCrash -> recover() hook): call the engine again at once.
    c.onCrash(() => {
      crashes++;
      void c.engineVersion().catch(() => undefined);
    });
    const { session } = await S.OfficeEditSession.open(new Uint8Array([1]), c, new J.OpJournal(KEY, memoryStorage()));
    for (let k = 0; k < 6; k++) {
      const r = await session.stage({ label: `Edit A${k}`, ops: [setOp(`A${k}`)] });
      assert.equal(r.ok, false);
    }
    await new Promise((r) => setTimeout(r, 30));
    const made = workers.length;
    assert.ok(made <= 1 + W.WASM_MOST_FAILED_STARTS, `bounded: ${made} workers`);
    assert.ok(crashes <= 1, `onCrash fired ${crashes} times`);
    // Paused: refused at once, in words that do not blame the connection, and no worker is made.
    const paused = await c.engineVersion().catch((x) => x);
    assert.ok(W.isEngineUnavailable(paused));
    assert.equal(paused.message, W.WASM_WORDS.keepsStopping);
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(workers.length, made, "nothing starts on its own");
    assert.equal(session.dirty, false, "nothing the engine did not take is staged");
    // From a cold start too: a trap while the module loads is a failed start each time.
    const cold = [];
    const c2 = new W.OfficeWasmClient(
      () => {
        const w = fakeWorker(() => "startCrash");
        cold.push(w);
        return w;
      },
      60_000,
      () => now,
    );
    let heard = 0;
    c2.onCrash(() => heard++);
    for (let k = 0; k < 10; k++) await assert.rejects(c2.engineVersion(), (e) => W.isWasmCrash(e) || W.isEngineUnavailable(e));
    assert.equal(cold.length, W.WASM_MOST_FAILED_STARTS);
    assert.equal(heard, 0);
    c.destroy();
    c2.destroy();
  });

  test("Review 1 N1: an edit that always panics fails alone: edit-time traps never pause the page's other Office calls", async () => {
    let now = 1_000;
    const workers = [];
    const inspection = { kind: "xlsx", base_hash: "h0", audit: { kind: "xlsx" }, capabilities: { kind: "xlsx", level: "editable", operations: [], features: [] }, targets: { sheets: [], blocks: [], slides: [] } };
    const c = new W.OfficeWasmClient(
      () => {
        // Every worker loads; only applying that one edit traps (on its input, so untagged).
        const w = fakeWorker((m) => (m.method === "apply_operations_detailed" ? "crash" : m.method === "inspect_document" ? { ok: true, result: inspection } : { ok: true, result: "0.1.0" }));
        workers.push(w);
        return w;
      },
      60_000,
      () => now,
    );
    let crashes = 0;
    // The worst a listener could do: call the engine again at once, on every crash.
    c.onCrash(() => {
      crashes++;
      void c.engineVersion().catch(() => undefined);
    });
    const { session } = await S.OfficeEditSession.open(new Uint8Array([1]), c, new J.OpJournal(KEY, memoryStorage()));
    const STAGES = 6;
    for (let k = 0; k < STAGES; k++) {
      const r = await session.stage({ label: `Edit A${k}`, ops: [setOp(`A${k}`)] });
      // Said as that edit's crash every time, never as the engine that keeps stopping.
      assert.deepEqual(r, { ok: false, message: R.SESSION_WORDS.crashed }, `edit ${k}`);
    }
    await new Promise((r) => setTimeout(r, 30));
    const made = workers.length;
    // Each edit is tried at most twice (stage's one retry): one worker per crash at most, never a loop.
    assert.ok(made <= 1 + 2 * STAGES, `bounded: ${made} workers`);
    assert.ok(crashes <= 2 * STAGES, `onCrash fired ${crashes} times`);
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(workers.length, made, "nothing starts on its own");
    // No pause: opening another file and asking the version still work, on this page, right now.
    assert.equal(await c.engineVersion(), "0.1.0");
    assert.equal((await c.inspectDocument(new Uint8Array([2]))).kind, "xlsx");
    assert.equal(session.dirty, false, "nothing the engine did not take is staged");
    // From a cold start: a trap on a loaded worker's first call is that call's crash, not a failed start.
    const cold = [];
    const c2 = new W.OfficeWasmClient(
      () => {
        const w = fakeWorker(() => "crash");
        cold.push(w);
        return w;
      },
      60_000,
      () => now,
    );
    for (let k = 0; k < W.WASM_MOST_FAILED_STARTS + 2; k++) {
      const e = await c2.engineVersion().catch((x) => x);
      assert.ok(W.isWasmCrash(e) && !W.isEngineUnavailable(e), `call ${k} is a crash, not a pause`);
    }
    assert.equal(cold.length, W.WASM_MOST_FAILED_STARTS + 2, "every call is tried on a worker: no pause");
    // Load traps still count after edit traps: an edit trap resets the count, three load traps in a row pause.
    let loadTraps = false;
    const mixed = [];
    const c3 = new W.OfficeWasmClient(
      () => {
        const w = fakeWorker(() => (loadTraps ? "startCrash" : "crash"));
        mixed.push(w);
        return w;
      },
      60_000,
      () => now,
    );
    await assert.rejects(c3.engineVersion(), (e) => W.isWasmCrash(e));
    loadTraps = true;
    for (let k = 0; k < W.WASM_MOST_FAILED_STARTS; k++) await assert.rejects(c3.engineVersion(), (e) => W.isWasmCrash(e));
    const paused = await c3.engineVersion().catch((x) => x);
    assert.ok(W.isEngineUnavailable(paused));
    assert.equal(paused.message, W.WASM_WORDS.keepsStopping);
    assert.equal(mixed.length, 1 + W.WASM_MOST_FAILED_STARTS, "paused: no worker made");
    c.destroy();
    c2.destroy();
    c3.destroy();
  });

  test("#18966 P1-1: a worker that cannot load never respawns in a loop; after 3 failed starts calls wait out a pause", async () => {
    let now = 1_000;
    const workers = [];
    const c = new W.OfficeWasmClient(
      () => {
        const w = fakeWorker(() => null);
        workers.push(w);
        // Its script 404s: an error event straight away, before any answer.
        queueMicrotask(() => w.onerror?.({ message: "Failed to load worker script" }));
        return w;
      },
      60_000,
      () => now,
    );
    let crashes = 0;
    c.onCrash(() => crashes++);
    for (let k = 0; k < W.WASM_MOST_FAILED_STARTS; k++) await assert.rejects(c.engineVersion(), (e) => W.isEngineUnavailable(e));
    assert.equal(workers.length, W.WASM_MOST_FAILED_STARTS, "one worker per call, none started on its own");
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(workers.length, W.WASM_MOST_FAILED_STARTS, "no loop: nothing starts while nothing is asked");
    assert.equal(crashes, 0, "a failed start is no crash: no session replays its steps");
    // Paused: refused at once, no worker made.
    await assert.rejects(c.engineVersion(), (e) => W.isEngineUnavailable(e));
    assert.equal(workers.length, W.WASM_MOST_FAILED_STARTS);
    // After the pause, one more try.
    now += W.WASM_RETRY_PAUSE_MS + 1;
    await assert.rejects(c.engineVersion(), (e) => W.isEngineUnavailable(e));
    assert.equal(workers.length, W.WASM_MOST_FAILED_STARTS + 1);
    c.destroy();
  });

  test("#18966 M2: a call queued behind a slow one does not time out early: only the call being run has a clock", async () => {
    const answers = [];
    const w = fakeWorker(() => null);
    const c = new W.OfficeWasmClient(() => w, 40);
    const a = c.engineVersion();
    const b = c.engineVersion();
    // The first takes 30 ms, the second 30 ms after it: 60 ms in all, each under its own 40 ms.
    setTimeout(() => w.onmessage({ data: { id: w.sent[0].msg.id, ok: true, result: "a" } }), 30);
    setTimeout(() => w.onmessage({ data: { id: w.sent[1].msg.id, ok: true, result: "b" } }), 60);
    answers.push(await a, await b);
    assert.deepEqual(answers, ["a", "b"]);
    c.destroy();
  });

  test("createBlankOffice gives a typed Blob from the engine", async () => {
    const w = fakeWorker(() => ({ ok: true, result: new Uint8Array([80, 75, 3, 4]) }));
    const c = new W.OfficeWasmClient(() => w);
    for (const kind of ["xlsx", "docx", "pptx"]) {
      const blob = await W.createBlankOffice(kind, c);
      assert.equal(blob.type, W.OFFICE_MEDIA_TYPES[kind]);
      assert.equal(blob.size, 4);
    }
    c.destroy();
  });

  test("the worker loads the .wasm lazily from itself only, single-threaded, and closes after a trap", () => {
    const worker = code("wasm.worker.ts");
    assert.match(worker, /new URL\("\.\/wasm\/pill_office_wasm_bg\.wasm", import\.meta\.url\)/);
    assert.match(worker, /if \(isTrap\(e\)\) \{[\s\S]*?crashed: true[\s\S]*?scope\.close\(\);/);
    // Review 1 N1: a trap is tagged `atStart` only while the module loads; `loaded` is set before the call runs.
    assert.match(worker, /let loaded = false;\s*start\(\)\.then\(\s*\(\) => \{\s*loaded = true;\s*let result: unknown;\s*try \{\s*result = run\(method, args\);\s*\} catch \(e\) \{\s*fail\(id, e, loaded\);/);
    // #21955 residual 4: run() and the reply each have their own catch; a load that fails is the same fail().
    assert.match(worker, /\(e: unknown\) => fail\(id, e, loaded\),\s*\);/);
    assert.match(worker, /crashed: true, atStart: !loaded,/);
    // #18966 P2-1: a module load that fails is tried again by the next request, never kept.
    assert.match(worker, /\.catch\(\(e: unknown\) => \{\s*ready = null;\s*throw e;/);
    assert.doesNotMatch(worker, /SharedArrayBuffer|Atomics|crossOriginIsolated/);
    const client = code("wasmClient.ts");
    assert.match(client, /new Worker\(new URL\("\.\/wasm\.worker\.ts", import\.meta\.url\), \{ type: "module"/);
    // Nothing else in the app names the .wasm: it stays out of every page chunk.
    for (const f of ["OfficeView.tsx", "editSession.ts", "wasmClient.ts", "officeAdapter.ts"]) assert.doesNotMatch(code(f), /pill_office_wasm_bg\.wasm/, f);
  });

  test("#21955 residual 4: the worker, run against a stand-in engine, answers every call once, whatever run() or its reply throws", async () => {
    // The worker's own source, compiled as the app's modules are, with a stand-in for the engine's module: its load and
    // each call do what `globalThis.__office` says. Each `boot` is a fresh worker (a fresh module, its own scope).
    const ts = (await import("typescript")).default;
    const dir = mkdtempSync(join(tmpdir(), "pill-office-worker-"));
    const toJs = (rel) => ts.transpileModule(asEnglish(readFileSync(resolve(OFFICE, rel), "utf8"), { tr: "" }), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
    writeFileSync(join(dir, "wasmProtocol.mjs"), toJs("wasmProtocol.ts"));
    const methods = ["engine_version", "inspect_document", "inspect_capabilities", "apply_operations_detailed", "diff_documents", "create_blank", "target_hash", "render_copy"];
    writeFileSync(
      join(dir, "engine.mjs"),
      ["export default function init() { return globalThis.__office.init(); }", ...methods.map((m) => `export function ${m}(...a) { return globalThis.__office.call(${JSON.stringify(m)}, a); }`)].join("\n"),
    );
    let src = toJs("wasm.worker.ts");
    const engineImport = /from\s+"\.\/wasm\/pill_office_wasm\.js"/;
    const protocolImport = /from\s+"\.\/wasmProtocol"/;
    assert.match(src, engineImport);
    assert.match(src, protocolImport);
    src = src.replace(engineImport, 'from "./engine.mjs"').replace(protocolImport, 'from "./wasmProtocol.mjs"');
    writeFileSync(join(dir, "worker.mjs"), src);

    const had = Object.getOwnPropertyDescriptor(globalThis, "self");
    let n = 0;
    const boot = async (office) => {
      const scope = { posted: [], closed: false, refuse: null, onmessage: null };
      scope.postMessage = (m, transfer) => {
        if (scope.refuse?.(m)) throw new Error("could not be cloned");
        scope.posted.push({ m, transfer });
      };
      scope.close = () => (scope.closed = true);
      globalThis.__office = office;
      Object.defineProperty(globalThis, "self", { value: scope, configurable: true, writable: true });
      await import(`${pathToFileURL(join(dir, "worker.mjs")).href}?n=${++n}`);
      return scope;
    };
    const settle = async () => {
      for (let i = 0; i < 10; i++) await new Promise((r) => setImmediate(r));
    };
    const ask = async (scope, id, method = "engine_version", args = []) => {
      scope.onmessage({ data: { id, method, args } });
      await settle();
      const answers = scope.posted.filter((p) => p.m.id === id);
      assert.equal(answers.length, 1, `call ${id}: one answer, never none (the client's timeout) or two`);
      return answers[0];
    };

    try {
      // A loaded engine: answers, refusals and plain throws in run() are each this call's answer; the worker goes on.
      let behave = () => "0.23.1";
      const w = await boot({ init: async () => undefined, call: (m, a) => behave(m, a) });
      assert.deepEqual((await ask(w, 1)).m, { id: 1, ok: true, result: "0.23.1" });
      const bytes = new Uint8Array([80, 75, 3, 4]);
      behave = () => bytes;
      assert.deepEqual((await ask(w, 2, "create_blank", ["xlsx"])).transfer, [bytes.buffer], "bytes are moved, not copied");
      behave = () => {
        throw { code: "stale_hash", op_index: 0, op: null, message: "changed" };
      };
      assert.deepEqual((await ask(w, 3)).m, { id: 3, ok: false, error: { code: "stale_hash", op_index: 0, op: null, message: "changed" } });
      behave = () => {
        throw new Error("boom");
      };
      assert.deepEqual((await ask(w, 4)).m, { id: 4, ok: false, error: "boom" });
      // A result that cannot be sent back is this call's failure, said as text: never an answer that never comes.
      behave = () => "0.23.1";
      w.refuse = (m) => m.ok === true;
      assert.deepEqual((await ask(w, 5)).m, { id: 5, ok: false, error: "could not be cloned" });
      // A refusal that cannot be cloned either is still answered, as text.
      behave = () => {
        throw { code: "invalid", message: "x", keep: () => 1 };
      };
      w.refuse = (m) => m.ok === false && typeof m.error === "object";
      assert.deepEqual((await ask(w, 6)).m, { id: 6, ok: false, error: "could not be cloned" });
      w.refuse = null;
      assert.equal(w.closed, false, "none of those ends the worker");
      // Review 1 N1: a trap in run(), the module loaded, is this input's crash: never a failed start.
      behave = () => {
        throw new WebAssembly.RuntimeError("unreachable");
      };
      assert.deepEqual((await ask(w, 7)).m, { id: 7, ok: false, crashed: true, atStart: false, error: "unreachable" });
      assert.equal(w.closed, true, "a trap ends the worker");
      assert.deepEqual((await ask(w, 8)).m, { id: 8, ok: false, crashed: true, error: "the engine stopped" });

      // A trap while the module loads is a failed start (atStart).
      const s = await boot({
        init: async () => {
          throw new WebAssembly.RuntimeError("unreachable");
        },
        call: () => "never",
      });
      assert.deepEqual((await ask(s, 1)).m, { id: 1, ok: false, crashed: true, atStart: true, error: "unreachable" });
      assert.equal(s.closed, true);

      // #18966 P2-1: a load that fails (a network blip) is said as text and tried again by the next call.
      let loads = 0;
      const f = await boot({
        init: async () => {
          if (++loads === 1) throw new Error("fetch failed");
        },
        call: () => "0.23.1",
      });
      assert.deepEqual((await ask(f, 1)).m, { id: 1, ok: false, error: "fetch failed" });
      assert.deepEqual((await ask(f, 2)).m, { id: 2, ok: true, result: "0.23.1" });
      assert.equal(loads, 2);
      assert.equal(f.closed, false);
    } finally {
      if (had) Object.defineProperty(globalThis, "self", had);
      else delete globalThis.self;
      delete globalThis.__office;
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

// ------------------------------------------------------------------------------------------------- the journal

describe("staged-operation journal", () => {
  test("keyed by deliverable, revision and sha; load gives back exactly what was kept", () => {
    const store = memoryStorage();
    const j = new J.OpJournal(KEY, store);
    assert.deepEqual(j.load(), []);
    assert.equal(j.save([{ label: "Edit A1", ops: [setOp("A1")] }]), true);
    assert.equal(J.journalKey(KEY), `pill.office.journal:del_1:rev_3:${"ab".repeat(32)}`);
    assert.deepEqual(new J.OpJournal(KEY, store).load(), [{ label: "Edit A1", ops: [setOp("A1")] }]);
    // Other bytes (a newer revision, another sha) never see it.
    assert.deepEqual(new J.OpJournal({ ...KEY, baseRevisionId: "rev_4" }, store).load(), []);
    assert.deepEqual(new J.OpJournal({ ...KEY, baseSha256: "cd".repeat(32) }, store).load(), []);
    j.clear();
    assert.deepEqual(j.load(), []);
  });

  test("bounded and quota-safe: too many, too large, full or blocked storage never throws", () => {
    const tiny = new J.OpJournal(KEY, memoryStorage({ quota: 50 }));
    assert.equal(tiny.save([{ label: "Edit A1", ops: [setOp("A1")] }]), false);
    const j = new J.OpJournal(KEY, memoryStorage());
    assert.equal(j.save(Array.from({ length: J.JOURNAL_MOST_STEPS + 1 }, (_, i) => ({ label: `E${i}`, ops: [setOp("A1")] }))), false);
    assert.equal(j.save([{ label: "big", ops: [{ ...setOp("A1"), value: { type: "text", value: "x".repeat(J.JOURNAL_MOST_CHARS) } }] }]), false);
    const blocked = new J.OpJournal(KEY, memoryStorage({ broken: true }));
    assert.equal(blocked.save([{ label: "E", ops: [setOp("A1")] }]), false);
    assert.deepEqual(blocked.load(), []);
    blocked.clear();
    assert.equal(new J.OpJournal(KEY, null).save([{ label: "E", ops: [] }]), false);
  });

  test("a malformed entry is dropped, not applied", () => {
    const store = memoryStorage();
    store.setItem(J.journalKey(KEY), "{not json");
    assert.deepEqual(new J.OpJournal(KEY, store).load(), []);
    assert.equal(store.m.size, 0);
    store.setItem(J.journalKey(KEY), JSON.stringify({ v: 1, steps: [{ label: "ok", ops: [setOp("B2")] }, { label: 3, ops: [] }, { label: "bad", ops: [{ nope: 1 }] }] }));
    assert.deepEqual(new J.OpJournal(KEY, store).load(), [{ label: "ok", ops: [setOp("B2")] }]);
  });
});

// ------------------------------------------------------------------------------------------------- the worker guard

describe("drawing engine guard (office-engine 0.23.1)", () => {
  test("the editors' methods pass, including docx.edit, pptx.setText and the sheet's reads", () => {
    for (const m of ["open", "docx.start", "docx.edit", "pptx.setText", "pptx.svg", "xlsx.block", "xlsx.stats", "xlsx.listValues", "xlsx.refused", "xlsx.filterValues", "xlsx.fillTarget", "xlsx.find"]) {
      assert.equal(G.checkEngineRequest({ id: 1, method: m, args: [] }).ok, true, m);
    }
  });

  test("collaboration, font fetching, raw parts and exports stay refused", () => {
    for (const m of G.REFUSED_ENGINE_METHODS) {
      assert.equal(G.ALLOWED_ENGINE_METHODS.has(m), false, m);
      const r = G.checkEngineRequest({ id: 7, method: m, args: [] });
      assert.equal(r.ok, false, m);
      assert.equal(r.id, 7);
    }
    assert.ok(G.REFUSED_ENGINE_METHODS.includes("collab.xlsx.apply"));
    assert.ok(G.REFUSED_ENGINE_METHODS.includes("fonts.set"));
    assert.ok(G.REFUSED_ENGINE_METHODS.includes("part"));
  });
});

// ------------------------------------------------------------------------------------------------- the edit session

describe("edit session", () => {
  const sink = (fail) => {
    const s = {
      saved: [],
      async save(blob, info) {
        if (fail === "conflict") throw new H.DeliverableSaveConflict();
        if (fail) throw new Error("disk full");
        s.saved.push({ text: await blob.text(), info });
        return { version: "rev_4" };
      },
    };
    return s;
  };
  const INFO = { name: "a.xlsx", mediaType: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", expectHead: "rev_3", expectSha256: "ab".repeat(32) };

  test("stages in order, applying only the new step on the view; undo and redo work it out again from the base", async () => {
    const { engine, enc } = fakeEngine();
    const store = memoryStorage();
    const { session, restored } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store));
    assert.equal(restored, 0);
    const seen = [];
    session.subscribe((s) => seen.push(s.staged));
    // Two quick edits never race: the second waits for the first.
    const [a, b] = await Promise.all([session.stage({ label: "Edit A1", ops: [setOp("A1")] }), session.stage({ label: "Edit A2", ops: [setOp("A2")] })]);
    assert.deepEqual([a.ok, b.ok], [true, true]);
    assert.deepEqual(session.view.inspection.applied, ["A1", "A2"]);
    assert.deepEqual(engine.calls, [["xlsx_set_cell_value"], ["xlsx_set_cell_value"]], "each step applied on the view alone");
    assert.equal(new J.OpJournal(KEY, store).load().length, 2, "journaled");
    await session.undo();
    assert.deepEqual(session.view.inspection.applied, ["A1"]);
    assert.equal(session.state.redo, 1);
    await session.redo();
    assert.deepEqual(session.view.inspection.applied, ["A1", "A2"]);
    assert.deepEqual(seen, [1, 2, 1, 2]);
    // A new edit after an undo drops what could be redone.
    await session.undo();
    await session.stage({ label: "Edit A3", ops: [setOp("A3")] });
    assert.equal(session.state.redo, 0);
    assert.deepEqual(session.view.inspection.applied, ["A1", "A3"]);
  });

  test("a step looked at before it stands is kept only where nothing is said against it", async () => {
    const { engine, enc } = fakeEngine();
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, memoryStorage()));
    const seen = [];
    const look = (say) => async (was, now) => {
      seen.push([was.inspection.applied, now.inspection.applied]);
      return typeof say === "function" ? say() : say;
    };
    assert.deepEqual(await session.stage({ label: "Edit A1", ops: [setOp("A1")] }, look("Not this one.")), { ok: false, message: "Not this one." });
    assert.deepEqual([session.view.inspection.applied, session.state.staged, session.dirty], [[], 0, false], "as if never made");
    assert.equal((await session.stage({ label: "Edit A1", ops: [setOp("A1")] }, look(() => Promise.reject(new Error("unread"))))).ok, false, "one that cannot be looked at is not kept");
    assert.equal((await session.stage({ label: "Edit A1", ops: [setOp("A1")] }, look(null))).ok, true);
    assert.deepEqual(session.view.inspection.applied, ["A1"]);
    assert.deepEqual(seen, [[[], ["A1"]], [[], ["A1"]], [[], ["A1"]]]);
  });

  test("a refusal stages nothing and is said in plain words", async () => {
    const { engine, enc } = fakeEngine({ refuse: (b) => (b.ops[0].cell === "Z9" ? { code: "unsupported", op_index: 0, op: "xlsx_set_cell_value", message: "patch 0: unsupported: the cell holds tracked changes" } : null) });
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, memoryStorage()));
    const r = await session.stage({ label: "Edit Z9", ops: [setOp("Z9")] });
    assert.equal(r.ok, false);
    assert.equal(r.message, "This part can't be edited here: it holds tracked changes.");
    assert.equal(session.state.staged, 0);
    assert.equal(session.dirty, false);
  });

  test("a crash while staging is tried once more on the fresh worker; twice is said and kept out", async () => {
    const once = fakeEngine({ crashTimes: 1 });
    const { session } = await S.OfficeEditSession.open(once.enc([]), once.engine, new J.OpJournal(KEY, memoryStorage()));
    assert.equal((await session.stage({ label: "Edit A1", ops: [setOp("A1")] })).ok, true);
    const twice = fakeEngine({ crashTimes: 2 });
    const s2 = (await S.OfficeEditSession.open(twice.enc([]), twice.engine, new J.OpJournal(KEY, memoryStorage()))).session;
    const r = await s2.stage({ label: "Edit A1", ops: [setOp("A1")] });
    assert.deepEqual(r, { ok: false, message: R.SESSION_WORDS.crashed });
    assert.equal(s2.state.staged, 0);
  });

  test("journaled edits come back after a reload or a crash, on exactly the same bytes", async () => {
    const store = memoryStorage();
    const { engine, enc } = fakeEngine();
    const first = (await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store))).session;
    await first.stage({ label: "Edit A1", ops: [setOp("A1")] });
    await first.stage({ label: "Edit B1", ops: [setOp("B1")] });
    const again = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store));
    assert.equal(again.restored, 2);
    assert.equal(again.dropped, 0);
    assert.deepEqual(again.session.view.inspection.applied, ["A1", "B1"]);
    assert.equal(again.session.dirty, true);
    // #18966 P2-2: a crash or a timeout while restoring keeps the journal (held), and restore() applies it later.
    const flaky = fakeEngine({ crashTimes: 1 });
    const kept = await S.OfficeEditSession.open(enc([]), flaky.engine, new J.OpJournal(KEY, store));
    assert.equal(kept.restored, 0);
    assert.equal(kept.held, 2);
    assert.equal(kept.dropped, 0, "held edits are not dropped");
    assert.equal(new J.OpJournal(KEY, store).load().length, 2, "never dropped on a crash");
    assert.deepEqual(await kept.session.restore(), { ok: true });
    assert.deepEqual(kept.session.view.inspection.applied, ["A1", "B1"]);
    assert.equal(kept.session.dirty, true);
    // A journal the engine no longer takes is dropped rather than half applied.
    const picky = fakeEngine({ refuse: () => ({ code: "stale_hash", message: "changed" }) });
    const dropped = await S.OfficeEditSession.open(enc([]), picky.engine, new J.OpJournal(KEY, store));
    assert.equal(dropped.restored, 0);
    assert.equal(dropped.held, 0);
    // #21955 residual 3: the dropped edits are counted, so the view says so rather than losing them without a word.
    assert.equal(dropped.dropped, 2);
    assert.equal(dropped.session.dirty, false);
    assert.deepEqual(new J.OpJournal(KEY, store).load(), []);
    assert.equal((await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store))).dropped, 0, "nothing left to drop");
  });

  test("save stores the view's bytes with its base; saved clears the journal, a conflict keeps every edit", async () => {
    const store = memoryStorage();
    const { engine, enc } = fakeEngine();
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store));
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    const refused = await session.save(sink("conflict"), INFO);
    assert.deepEqual(refused, { ok: false, conflict: true, message: R.SESSION_WORDS.conflict });
    assert.equal(session.dirty, true);
    assert.equal(new J.OpJournal(KEY, store).load().length, 1, "the journal survives a conflict");
    const failed = await session.save(sink(true), INFO);
    assert.equal(failed.ok, false);
    assert.equal(failed.conflict, false);
    const ok = sink();
    assert.deepEqual(await session.save(ok, INFO), { ok: true, version: "rev_4", sha256: null });
    assert.equal(ok.saved[0].text, JSON.stringify(["A1"]));
    assert.deepEqual(ok.saved[0].info, INFO);
    assert.equal(session.dirty, false);
    assert.deepEqual(new J.OpJournal(KEY, store).load(), []);
    // Undo and Redo outlive the save (instant auto-save): the step saved can still be undone.
    assert.equal(session.state.staged, 1);
    // Nothing staged: nothing sent.
    const idle = sink();
    assert.deepEqual(await session.save(idle, INFO), { ok: true, version: null });
    assert.equal(idle.saved.length, 0);
  });

  test("#18966 P2-3: undo queued behind an edit acts on the lists as they are when it runs; idle() waits for all", async () => {
    let release;
    const gate = new Promise((r) => (release = r));
    const { engine, enc } = fakeEngine();
    const slow = { ...engine, async applyOperationsDetailed(b, batch) {
      if (batch.ops.some((o) => o.cell === "A2")) await gate;
      return engine.applyOperationsDetailed(b, batch);
    } };
    const { session } = await S.OfficeEditSession.open(enc([]), slow, new J.OpJournal(KEY, memoryStorage()));
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    const staging = session.stage({ label: "Edit A2", ops: [setOp("A2")] });
    // Pressed while A2 is still being applied: it undoes A2 (the newest step), and Redo brings A2 back.
    const undo = session.undo();
    let idle = false;
    const waited = session.idle().then(() => (idle = true));
    await new Promise((r) => setTimeout(r, 5));
    assert.equal(idle, false, "idle waits for the edit and the undo");
    release();
    await Promise.all([staging, undo, waited]);
    assert.deepEqual(session.view.inspection.applied, ["A1"]);
    assert.equal(session.state.redo, 1);
    await session.redo();
    assert.deepEqual(session.view.inspection.applied, ["A1", "A2"]);
  });

  test("discard drops every edit and its journal; past the batch bound staging says save first", async () => {
    const store = memoryStorage();
    const { engine, enc } = fakeEngine();
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store));
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    await session.discard();
    assert.equal(session.dirty, false);
    assert.deepEqual(session.view.inspection.applied, []);
    assert.equal(store.m.size, 0);
    const many = Array.from({ length: S.SESSION_MOST_OPS + 1 }, (_, i) => setOp(`A${i + 1}`));
    assert.deepEqual(await session.stage({ label: "Paste", ops: many }), { ok: false, message: R.SESSION_WORDS.tooMany });
  });

  test("instant auto-save: Undo and Redo walk across saves; walking past the saved point is an edit that saves itself", async () => {
    const store = memoryStorage();
    const { engine, enc } = fakeEngine();
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store));
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    await session.stage({ label: "Edit A2", ops: [setOp("A2")] });
    const ok = sink();
    assert.equal((await session.save(ok, INFO)).ok, true);
    assert.equal(session.dirty, false);
    assert.deepEqual([session.state.staged, session.state.redo, session.state.ops, session.state.dirty], [2, 0, 0, false], "both steps can still be undone");
    // Undo past the saved point: dirty, the view the step before, and it is that view the next save stores.
    assert.deepEqual(await session.undo(), { ok: true });
    assert.equal(session.dirty, true);
    assert.equal(session.state.ops, 1);
    assert.deepEqual(session.view.inspection.applied, ["A1"]);
    await session.save(ok, INFO);
    assert.equal(ok.saved.at(-1).text, JSON.stringify(["A1"]));
    assert.equal(session.dirty, false);
    // Redo past it again: dirty, saved in turn.
    await session.redo();
    assert.equal(session.dirty, true);
    assert.deepEqual(session.view.inspection.applied, ["A1", "A2"]);
    await session.save(ok, INFO);
    assert.equal(ok.saved.at(-1).text, JSON.stringify(["A1", "A2"]));
    assert.equal(session.dirty, false);
    // Back to the opened bytes by undo alone, saved as they were.
    await session.undo();
    await session.undo();
    assert.deepEqual(session.view.inspection.applied, []);
    assert.equal(session.state.staged, 0);
    await session.save(ok, INFO);
    assert.equal(ok.saved.at(-1).text, JSON.stringify([]));
    // An edit after undoing past a save drops the redo steps: the saved state is reached by no step, so dirty until saved.
    await session.redo();
    await session.save(ok, INFO);
    await session.undo();
    await session.stage({ label: "Edit B1", ops: [setOp("B1")] });
    assert.equal(session.dirty, true);
    assert.equal(session.state.redo, 0);
    await session.save(ok, INFO);
    assert.equal(ok.saved.at(-1).text, JSON.stringify(["B1"]));
    assert.equal(session.dirty, false);
  });

  test("instant auto-save: the upload runs outside the edit queue, so edits made meanwhile stay dirty for the next save", async () => {
    let release;
    const gate = new Promise((r) => (release = r));
    const { engine, enc } = fakeEngine();
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, memoryStorage()));
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    const uploads = [];
    const gated = {
      async save(blob) {
        uploads.push(await blob.text());
        await gate;
        return { version: "rev_4", sha256: "cd".repeat(32) };
      },
    };
    const saving = session.save(gated, INFO);
    await new Promise((r) => setTimeout(r, 0));
    // Staged while the save uploads: never waits for it.
    let staged = false;
    const edit = session.stage({ label: "Edit A2", ops: [setOp("A2")] }).then((r) => (staged = r.ok));
    await new Promise((r) => setTimeout(r, 5));
    assert.equal(staged, true, "the edit landed while the save was still uploading");
    assert.deepEqual(uploads, [JSON.stringify(["A1"])], "the snapshot taken when the save started");
    release();
    assert.deepEqual(await saving, { ok: true, version: "rev_4", sha256: "cd".repeat(32) });
    await edit;
    assert.equal(session.dirty, true, "the edit made meanwhile waits for the follow-up save");
    assert.equal(session.state.ops, 1);
    assert.deepEqual(session.view.inspection.applied, ["A1", "A2"]);
    assert.equal(session.state.staged, 2);
  });

  test("instant auto-save: the journal follows each save's head; edits after it are kept on the bytes it stored", async () => {
    const store = memoryStorage();
    const { engine, enc } = fakeEngine();
    const NEXT = { deliverableId: KEY.deliverableId, baseRevisionId: "rev_4", baseSha256: "cd".repeat(32) };
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store), (version, sha256) => new J.OpJournal({ deliverableId: KEY.deliverableId, baseRevisionId: version, baseSha256: sha256 }, store));
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    await session.save({ save: async () => ({ version: "rev_4", sha256: "cd".repeat(32) }) }, INFO);
    assert.deepEqual(new J.OpJournal(KEY, store).load(), [], "the old head's journal goes");
    assert.deepEqual(new J.OpJournal(NEXT, store).load(), [], "nothing unsaved yet");
    await session.stage({ label: "Edit A2", ops: [setOp("A2")] });
    assert.deepEqual(new J.OpJournal(NEXT, store).load().map((x) => x.label), ["Edit A2"], "only the step past the save, on its bytes");
    // A reload of the head the save made applies exactly that step on its bytes.
    const again = await S.OfficeEditSession.open(enc(["A1"]), engine, new J.OpJournal(NEXT, store));
    assert.equal(again.restored, 1);
    assert.deepEqual(again.session.view.inspection.applied, ["A1", "A2"]);
  });

  test("instant auto-save: old saved steps fold into the origin, so a long session never reaches the most one rebuild takes", async () => {
    const { engine, enc } = fakeEngine();
    const { session } = await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, memoryStorage()));
    const half = Math.ceil(S.SESSION_MOST_OPS * 0.6);
    const many = (p) => Array.from({ length: half }, (_, i) => setOp(`${p}${i + 1}`));
    assert.equal((await session.stage({ label: "Paste", ops: many("A") })).ok, true);
    // Not saved yet: both together are more than one rebuild takes.
    assert.deepEqual(await session.stage({ label: "Paste", ops: many("B") }), { ok: false, message: R.SESSION_WORDS.tooMany });
    await session.save(sink(), INFO);
    // Saved: the first paste folds into the origin and the second fits.
    assert.equal((await session.stage({ label: "Paste", ops: many("B") })).ok, true);
    assert.equal(session.state.staged, 1, "undo stops at the save the steps were folded into");
    await session.undo();
    assert.equal(session.view.inspection.applied.length, half, "the folded paste stays");
    assert.equal(session.dirty, false, "back at the saved bytes");
  });

  test("Review 2 P2-B: held edits lock editing, so the journal holding them is never overwritten; Discard and a refused restore end the hold", async () => {
    const store = memoryStorage();
    const { engine, enc } = fakeEngine();
    const first = (await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store))).session;
    await first.stage({ label: "Edit A1", ops: [setOp("A1")] });
    await first.stage({ label: "Edit B1", ops: [setOp("B1")] });
    const journaled = () => store.m.get(J.journalKey(KEY));
    const before = JSON.parse(journaled()).steps;
    // The engine crashes while the journal is applied on opening: held.
    const flaky = fakeEngine({ crashTimes: 1 });
    const { session, held } = await S.OfficeEditSession.open(enc([]), flaky.engine, new J.OpJournal(KEY, store));
    assert.equal(held, 2);
    assert.equal(session.isHeld, true);
    assert.equal(session.state.held, true);
    const calls = flaky.engine.calls.length;
    // Staging, undoing and redoing are refused while held; nothing reaches the engine or the journal.
    assert.deepEqual(await session.stage({ label: "Edit C1", ops: [setOp("C1")] }), { ok: false, message: R.SESSION_WORDS.held });
    assert.deepEqual(await session.undo(), { ok: false, message: R.SESSION_WORDS.held });
    assert.deepEqual(await session.redo(), { ok: false, message: R.SESSION_WORDS.held });
    assert.equal(flaky.engine.calls.length, calls);
    assert.deepEqual(JSON.parse(journaled()).steps, before, "the held journal is intact");
    assert.equal(session.dirty, false);
    // Try again applies them and ends the hold; editing works again.
    const seen = [];
    session.subscribe((st) => seen.push(st.held));
    assert.deepEqual(await session.restore(), { ok: true });
    assert.equal(session.isHeld, false);
    assert.deepEqual(seen, [false]);
    assert.deepEqual(session.view.inspection.applied, ["A1", "B1"]);
    assert.equal((await session.stage({ label: "Edit C1", ops: [setOp("C1")] })).ok, true);
    assert.equal(JSON.parse(journaled()).steps.length, 3);

    // Discard ends a hold and drops the journal.
    const flaky2 = fakeEngine({ crashTimes: 1 });
    const second = (await S.OfficeEditSession.open(enc([]), flaky2.engine, new J.OpJournal(KEY, store))).session;
    assert.equal(second.isHeld, true);
    await second.discard();
    assert.equal(second.isHeld, false);
    assert.equal(second.state.held, false);
    assert.equal(journaled(), undefined);
    assert.equal((await second.stage({ label: "Edit D1", ops: [setOp("D1")] })).ok, true);

    // A restore the engine refuses drops the journal and ends the hold (said, never stuck on Try again).
    await second.discard();
    await first.discard();
    const third = (await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store))).session;
    await third.stage({ label: "Edit E1", ops: [setOp("E1")] });
    let refuse = false;
    const turns = fakeEngine({ crashTimes: 1, refuse: () => (refuse ? { code: "stale_hash", message: "changed" } : null) });
    const fourth = (await S.OfficeEditSession.open(enc([]), turns.engine, new J.OpJournal(KEY, store))).session;
    assert.equal(fourth.isHeld, true);
    refuse = true;
    const heard = [];
    fourth.subscribe((st) => heard.push(st.held));
    const r = await fourth.restore();
    assert.equal(r.ok, false);
    // Review 1 N3: said plainly, the held edits no longer fit and were dropped (not the refusal's "try the edit again").
    assert.equal(r.message, S.HELD_WORDS.dropped);
    assert.equal(S.restoreNotice(r, fourth.isHeld), S.HELD_WORDS.dropped);
    assert.equal(fourth.isHeld, false);
    assert.deepEqual(heard, [false], "the hold's end is told");
    assert.equal(journaled(), undefined);
    // A crash while trying again keeps them held.
    await third.stage({ label: "Edit F1", ops: [setOp("F1")] });
    const twice = fakeEngine({ crashTimes: 2 });
    const fifth = (await S.OfficeEditSession.open(enc([]), twice.engine, new J.OpJournal(KEY, store))).session;
    const crashed = await fifth.restore();
    assert.deepEqual(crashed, { ok: false, message: R.SESSION_WORDS.crashed });
    assert.equal(fifth.isHeld, true);
    // Review 1 N2: a crash that keeps them held raises no second line under the held one.
    assert.equal(S.restoreNotice(crashed, fifth.isHeld), null);
    // A pause is still said while held; a success says nothing here.
    assert.equal(S.restoreNotice({ ok: false, message: W.WASM_WORDS.keepsStopping }, true), W.WASM_WORDS.keepsStopping);
    assert.equal(S.restoreNotice({ ok: false, message: W.WASM_WORDS.unavailable }, true), W.WASM_WORDS.unavailable);
    // Review 1 M1: a plain failure while held (the module's fetch failing offline: "That edit couldn't be applied.") adds no line.
    assert.equal(S.restoreNotice({ ok: false, message: R.SESSION_WORDS.editFailed }, true), null);
    assert.equal(S.restoreNotice({ ok: false, message: R.failureWords(new Error("fetch failed"), "edit") }, true), null);
    assert.equal(S.restoreNotice({ ok: true }, false), null);
    assert.equal(JSON.parse(journaled()).steps.length, 2);
  });
});

// ------------------------------------------------------------------------------------------------- save, settle, guard

describe("save flow: open drafts, one save at a time, the close guard (Review 2 m1)", () => {
  const INFO = { name: "a.xlsx", mediaType: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", expectHead: "rev_3", expectSha256: "ab".repeat(32) };
  /** A sink that stores what it is given; `gate` holds each save until released; `fail` refuses. */
  const slowSink = ({ gate = null, fail = false } = {}) => {
    const k = {
      saved: [],
      calls: 0,
      async save(blob, info) {
        k.calls++;
        if (gate) await gate;
        if (fail) throw new Error("disk full");
        k.saved.push({ text: await blob.text(), info });
        return { version: `rev_${3 + k.saved.length}` };
      },
    };
    return k;
  };
  /** A sink that, as the hub does, refuses a save not standing on its head: rev_3, then each revision it made. */
  const headSink = () => {
    const k = {
      saved: [],
      infos: [],
      calls: 0,
      head: "rev_3",
      async save(blob, info) {
        k.calls++;
        k.infos.push(info);
        if (info.expectHead !== k.head) throw new H.DeliverableSaveConflict();
        k.saved.push({ text: await blob.text(), info });
        k.head = `rev_${3 + k.saved.length}`;
        return { version: k.head };
      },
    };
    return k;
  };
  /** The views' `saveNow` (`OfficeView.tsx`, `pdfEditController.ts`): each save stands on the revision the last one made. */
  const advancing = (sink) => {
    let base = INFO.expectHead;
    let baseSha = INFO.expectSha256;
    return async (s) => {
      const r = await s.save(sink, { ...INFO, expectHead: base, expectSha256: baseSha });
      if (r.ok && r.version) {
        base = r.version;
        baseSha = null;
      }
      return r.ok;
    };
  };
  const flowOf = (session, sink, { drop = false, saveNow = null } = {}) => {
    const asked = [];
    const flow = new F.OfficeSaveFlow({
      session: () => session,
      saveNow: saveNow ?? (async (s) => (await s.save(sink, INFO)).ok),
      confirmDrop: async () => {
        asked.push(true);
        return drop;
      },
    });
    return { flow, asked };
  };
  const opened = async (engine, enc) => (await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, memoryStorage()))).session;

  test("(a) Cmd/Ctrl+S with only an open draft: the draft is staged, then saved", async () => {
    const { engine, enc } = fakeEngine();
    const session = await opened(engine, enc);
    const sink = slowSink();
    const { flow } = flowOf(session, sink);
    // A cell being typed, not staged yet: nothing is dirty until the flush.
    flow.onFlush(() => session.stage({ label: "Edit A1", ops: [setOp("A1")] }));
    // A draft that throws never stops the others.
    flow.onFlush(() => {
      throw new Error("bad draft");
    });
    assert.equal(session.dirty, false);
    assert.equal(await flow.save(), true);
    assert.deepEqual(sink.saved.map((x) => x.text), [JSON.stringify(["A1"])]);
    assert.equal(session.dirty, false);
    // A removed flusher is not run again.
    const { flow: f2 } = flowOf(session, sink);
    let ran = 0;
    const off = f2.onFlush(() => ran++);
    off();
    await f2.save();
    assert.equal(ran, 0);
  });

  test("(b) the close guard during a save in flight waits for it, never calling it failed or saving twice", async () => {
    let release;
    const gate = new Promise((r) => (release = r));
    const { engine, enc } = fakeEngine();
    const session = await opened(engine, enc);
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    const sink = slowSink({ gate });
    const { flow, asked } = flowOf(session, sink);
    const saving = flow.save();
    assert.equal(flow.save(), saving, "a second Save joins the one running");
    assert.equal(flow.saving, true);
    let closed = null;
    const guard = flow.guard().then((v) => (closed = v));
    await new Promise((r) => setTimeout(r, 5));
    assert.equal(closed, null, "the guard waits for the save");
    release();
    assert.equal(await saving, true);
    await guard;
    assert.equal(closed, true);
    assert.equal(sink.calls, 1, "saved once");
    assert.deepEqual(asked, [], "nothing to drop: never asked");
    assert.equal(flow.saving, false);
  });

  test("(b') a save in flight that fails: the guard tries once more, then asks to drop; No keeps the surface open", async () => {
    let release;
    const gate = new Promise((r) => (release = r));
    const { engine, enc } = fakeEngine();
    const session = await opened(engine, enc);
    await session.stage({ label: "Edit A1", ops: [setOp("A1")] });
    const sink = slowSink({ gate, fail: true });
    const keep = flowOf(session, sink);
    const saving = keep.flow.save();
    const guard = keep.flow.guard();
    release();
    assert.equal(await saving, false);
    assert.equal(await guard, false, "kept open");
    assert.equal(sink.calls, 2);
    assert.equal(keep.asked.length, 1);
    assert.equal(session.dirty, true, "nothing dropped");
    const drop = flowOf(session, sink, { drop: true });
    assert.equal(await drop.flow.guard(), true);
    assert.equal(session.dirty, false, "dropped on Yes");
  });

  test("(c) an edit still being applied when the surface closes is counted and saved", async () => {
    let release;
    const gate = new Promise((r) => (release = r));
    const { engine, enc } = fakeEngine();
    const slow = { ...engine, async applyOperationsDetailed(b, batch) {
      await gate;
      return engine.applyOperationsDetailed(b, batch);
    } };
    const session = await opened(slow, enc);
    const sink = slowSink();
    const { flow, asked } = flowOf(session, sink);
    const staging = session.stage({ label: "Edit A2", ops: [setOp("A2")] });
    assert.equal(session.dirty, false, "not staged yet");
    let closed = null;
    const guard = flow.guard().then((v) => (closed = v));
    await new Promise((r) => setTimeout(r, 5));
    assert.equal(closed, null, "the guard waits for the edit");
    release();
    await staging;
    await guard;
    assert.equal(closed, true);
    assert.deepEqual(sink.saved.map((x) => x.text), [JSON.stringify(["A2"])]);
    assert.deepEqual(asked, []);
    // Nothing open, nothing staged: the guard lets it close without a save.
    const idle = slowSink();
    assert.equal(await flowOf(session, idle).flow.guard(), true);
    assert.equal(idle.calls, 0);
    assert.equal(await flowOf(null, idle).flow.guard(), true);
  });

  test("(d) close during read: an insert that finishes after the view closed never lands in its journal", async () => {
    // OfficeView's `stage`, as it stands: closed (its cleanup ran) means nothing is staged. Pinned to the source below.
    const hostOf = (session) => {
      let disposed = false;
      return {
        close: () => (disposed = true),
        stage: async (label, ops) => (disposed ? false : (await session.stage({ label, ops })).ok),
      };
    };
    const view = code("OfficeView.tsx");
    const stageSrc = view.slice(view.indexOf("const stage = async (label: string, ops: OfficePatch[], at?: number, cell?: CellWrite | null): Promise<boolean> => {"));
    assert.match(stageSrc, /^const stage = async \(label: string, ops: OfficePatch\[\], at\?: number, cell\?: CellWrite \| null\): Promise<boolean> => \{\s*if \(disposed\) return false;\s*const s = live;/, "closed is checked before the session is touched");
    assert.match(view, /return \(\) => \{\s*disposed = true;\s*flow\.stop\(\);\s*unsubscribe\?\.\(\);/, "the view's cleanup is what closes it (and stops saving by itself)");
    const PICTURE = [setOp("P1")];
    const timeline = async (gated) => {
      const { engine, enc } = fakeEngine();
      const store = memoryStorage();
      const session = (await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store))).session;
      const sink = slowSink();
      const { flow, asked } = flowOf(session, sink);
      const host = hostOf(session);
      let read;
      const reading = new Promise((r) => (read = r));
      const insert = (async () => {
        await reading;
        return gated ? host.stage("Insert image", PICTURE) : (await session.stage({ label: "Insert image", ops: PICTURE })).ok;
      })();
      // The guard finds nothing dirty and closes; the photo is read after.
      assert.equal(await flow.guard(), true, "nothing dirty: it closes");
      host.close();
      read();
      const landed = await insert;
      return { landed, sink, asked, session, reopened: await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store)) };
    };
    // Without the check the picture lands in the closed session and the next open says "Unsaved edits restored."
    const bare = await timeline(false);
    assert.equal(bare.landed, true, "the hazard is real");
    assert.equal(bare.reopened.restored, 1, "journaled into the closed session");
    // With it: nothing staged, journaled, restored, saved or asked.
    const r = await timeline(true);
    assert.equal(r.landed, false, "not added");
    assert.equal(r.session.dirty, false);
    assert.equal(r.reopened.restored, 0, "the next open restores nothing");
    assert.deepEqual(r.reopened.session.view.inspection.applied, []);
    assert.equal(r.sink.calls, 0);
    assert.deepEqual(r.asked, []);
  });

  test("(e) close during an Undo wait: an insert resuming from its own idle() is waited for by the guard and saved with the close", async () => {
    // The real order (`readyOnceSettled`): an edit still applying, Cmd+Z queued behind it, the insert waiting on the
    // session's idle() (queued before the guard's settle), then staging a few microtasks after it resumes. The view
    // closes the instant the guard says yes; its stage refuses from then on.
    const PICTURE = [setOp("P1")];
    const timeline = async ({ ticks, quiet }) => {
      let release;
      const gate = new Promise((r) => (release = r));
      const { engine, enc } = fakeEngine();
      let first = true;
      const slow = { ...engine, async applyOperationsDetailed(b, batch) {
        if (first) {
          first = false;
          await gate;
        }
        // The picture takes longer than a task, as a worker's answer does: waiting a task alone never covers it.
        if (batch.ops.some((o) => o.cell === "P1")) await new Promise((r) => setTimeout(r, 5));
        return engine.applyOperationsDetailed(b, batch);
      } };
      const store = memoryStorage();
      const session = (await S.OfficeEditSession.open(enc([]), slow, new J.OpJournal(KEY, store))).session;
      // `quiet: false`: a session as the flow saw it before, with no `quiet` (the flow falls back to idle()).
      const flowSession = quiet ? session : { get dirty() { return session.dirty; }, idle: () => session.idle(), discard: () => session.discard(), save: (k, i) => session.save(k, i) };
      const sink = slowSink();
      const { flow, asked } = flowOf(flowSession, sink);
      let disposed = false;
      const editing = session.stage({ label: "Edit A1", ops: [setOp("A1")] });
      const undoing = session.undo();
      const insert = (async () => {
        await session.idle();
        for (let i = 0; i < ticks; i++) await null;
        return disposed ? false : (await session.stage({ label: "Insert image", ops: PICTURE })).ok;
      })();
      const guard = flow.guard().then((v) => {
        if (v) disposed = true;
        return v;
      });
      release();
      await Promise.all([editing, undoing]);
      const [closed, landed] = await Promise.all([guard, insert]);
      await session.idle();
      return { closed, landed, sink, asked, reopened: await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, store)) };
    };
    // Ticks 4-6 are Docs' insertBlock (`await behindWords();`, then the view's stage): later than
    // quiet()'s own idle() looks, so only its one-task yield catches them (without it the guard closes and drops it).
    for (const ticks of [0, 1, 2, 3, 4, 5, 6]) {
      // Settling on idle() alone: the insert's stage is queued behind the guard's wait, the guard finds nothing dirty
      // and closes; the picture is journaled into the closed session (or, later still, refused by the closed view).
      const bare = await timeline({ ticks, quiet: false });
      assert.equal(bare.closed, true, `ticks ${ticks}`);
      assert.equal(bare.sink.calls, 0, `ticks ${ticks}: the guard never saw it`);
      assert.equal(bare.reopened.restored, bare.landed ? 1 : 0, `ticks ${ticks}: journaled into the closed session`);
      if (ticks <= 2) {
        assert.equal(bare.landed, true, `ticks ${ticks}: staged before the view closed`);
        assert.equal(bare.reopened.restored, 1, `ticks ${ticks}: the hazard is real`);
      }
      // Settling until quiet: the guard waits for it, saves it with the close, and nothing is left to restore.
      const r = await timeline({ ticks, quiet: true });
      assert.equal(r.closed, true, `ticks ${ticks}`);
      assert.equal(r.landed, true, `ticks ${ticks}`);
      assert.deepEqual(r.sink.saved.map((x) => x.text), [JSON.stringify(["P1"])], `ticks ${ticks}: saved with the close`);
      assert.deepEqual(r.asked, [], `ticks ${ticks}`);
      assert.equal(r.reopened.restored, 0, `ticks ${ticks}: the next open restores nothing`);
    }
    // The flow settles with the session's quiet() where it has one.
    assert.match(code("saveFlow.ts"), /await \(s\.quiet \? s\.quiet\(\) : s\.idle\(\)\);/);
  });

  test("(g) close-save, then an insert resuming from it: the guard settles again and saves that too, and never loops", async () => {
    // The insert (`readyOnceSettled`) waits on the session while the close's own save runs, resumes once it has, and
    // stages a few microtasks later (Docs' insertBlock: `await behindWords();`). The view closes
    // the instant the guard says yes; its stage refuses from then on.
    const PICTURE = [setOp("P1")];
    // `head`: the sink checks heads; "advancing" saves stand on the last save's revision, "stale" on the opened one.
    const timeline = async ({ ticks, onePass, head = null }) => {
      const { engine, enc } = fakeEngine();
      const slow = { ...engine, async applyOperationsDetailed(b, batch) {
        // The picture takes longer than a task, as a worker's answer does.
        if (batch.ops.some((o) => o.cell === "P1")) await new Promise((r) => setTimeout(r, 5));
        return engine.applyOperationsDetailed(b, batch);
      } };
      const store = memoryStorage();
      // As OfficeView opens it: each save moves the journal to the head it made (`journalFor`), so "the next open" reads
      // the journal of the head last saved.
      let lastKey = KEY;
      const journalFor = (version, sha256) => new J.OpJournal((lastKey = { ...KEY, baseRevisionId: version, baseSha256: sha256 }), store);
      const session = (await S.OfficeEditSession.open(enc([]), slow, new J.OpJournal(KEY, store), journalFor)).session;
      await session.stage({ label: "Edit B1", ops: [setOp("B1")] });
      let disposed = false;
      let insert = null;
      const sink = head ? headSink() : slowSink();
      const store1 = sink.save;
      sink.save = (blob, info) => {
        // The close's save is running: the insert waits on the session behind it.
        insert ??= (async () => {
          await session.idle();
          for (let i = 0; i < ticks; i++) await null;
          return disposed ? false : (await session.stage({ label: "Insert image", ops: PICTURE })).ok;
        })();
        // The hub names each revision's bytes too (its sha256), as the view's sink does.
        return store1(blob, info).then((o) => ({ ...o, sha256: `sha_${o.version}` }));
      };
      const { flow, asked } = flowOf(session, sink, { saveNow: head === "advancing" ? advancing(sink) : null });
      // `onePass`: the guard as it was, one settle and one save.
      const guard = onePass ? (async () => (await flow.settle(session), !session.dirty || (await flow.save())))() : flow.guard();
      const closed = await guard.then((v) => {
        if (v) disposed = true;
        return v;
      });
      const landed = await insert;
      await session.idle();
      return { closed, landed, sink, asked, reopened: await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(lastKey, store)) };
    };
    for (const ticks of [0, 1, 2, 3, 4, 5, 6]) {
      // One settle, one save: the insert lands after it, journaled into the closed session (or refused by the closed
      // view): never saved with the close.
      const once = await timeline({ ticks, onePass: true });
      assert.equal(once.closed, true, `ticks ${ticks}`);
      assert.deepEqual(once.sink.saved.map((x) => x.text), [JSON.stringify(["B1"])], `ticks ${ticks}: saved before the insert only`);
      assert.equal(once.reopened.restored, once.landed ? 1 : 0, `ticks ${ticks}`);
      if (ticks === 0) assert.equal(once.reopened.restored, 1, "the hazard is real");
      // Settling again after each save: the insert is saved with the close, and nothing is left to restore.
      const r = await timeline({ ticks, onePass: false });
      assert.equal(r.closed, true, `ticks ${ticks}`);
      assert.equal(r.landed, true, `ticks ${ticks}`);
      assert.deepEqual(r.sink.saved.map((x) => x.text), [JSON.stringify(["B1"]), JSON.stringify(["B1", "P1"])], `ticks ${ticks}: saved with the close`);
      assert.deepEqual(r.asked, [], `ticks ${ticks}`);
      assert.equal(r.reopened.restored, 0, `ticks ${ticks}: the next open restores nothing`);
      // Against a sink that checks heads (P2-1): the second save stands on the revision the first one made.
      const h = await timeline({ ticks, onePass: false, head: "advancing" });
      assert.equal(h.closed, true, `ticks ${ticks}`);
      assert.equal(h.landed, true, `ticks ${ticks}`);
      assert.deepEqual(h.sink.saved.map((x) => x.text), [JSON.stringify(["B1"]), JSON.stringify(["B1", "P1"])], `ticks ${ticks}: both saved`);
      assert.deepEqual(h.sink.infos.map((x) => x.expectHead), ["rev_3", "rev_4"], `ticks ${ticks}`);
      assert.deepEqual(h.sink.infos.map((x) => x.expectSha256), ["ab".repeat(32), null], `ticks ${ticks}`);
      assert.deepEqual(h.asked, [], `ticks ${ticks}`);
      assert.equal(h.reopened.restored, 0, `ticks ${ticks}: the next open restores nothing`);
      // A view that sends the opened revision on every save: the second save is refused as a conflict, so it asks.
      const stale = await timeline({ ticks, onePass: false, head: "stale" });
      assert.equal(stale.closed, false, `ticks ${ticks}: No keeps it open`);
      assert.deepEqual(stale.sink.saved.map((x) => x.text), [JSON.stringify(["B1"])], `ticks ${ticks}`);
      assert.deepEqual(stale.sink.infos.map((x) => x.expectHead), ["rev_3", "rev_3"], `ticks ${ticks}: the second stands on the opened revision`);
      assert.equal(stale.asked.length, 1, `ticks ${ticks}: the conflict asks to drop`);
    }
    // A draft staged again on every settle: the guard saves at most GUARD_MOST_SAVES times, then asks to drop.
    assert.ok(F.GUARD_MOST_SAVES >= 2);
    const { engine, enc } = fakeEngine();
    const session = await opened(engine, enc);
    const sink = slowSink();
    const keep = flowOf(session, sink);
    let n = 0;
    keep.flow.onFlush(() => session.stage({ label: "Typing", ops: [setOp(`C${++n}`)] }));
    let timer;
    try {
      const bounded = Promise.race([keep.flow.guard(), new Promise((_, no) => (timer = setTimeout(() => no(new Error("the guard never ended")), 2000)))]);
      assert.equal(await bounded, false, "No keeps it open");
    } finally {
      clearTimeout(timer);
    }
    assert.equal(sink.calls, F.GUARD_MOST_SAVES, "bounded saves");
    assert.equal(keep.asked.length, 1);
    assert.equal(session.dirty, true, "nothing dropped");
    // Yes at the cap: every save succeeded, the edits still coming are dropped and the surface closes.
    const other = fakeEngine();
    const typing = await opened(other.engine, other.enc);
    const capped = slowSink();
    const yes = flowOf(typing, capped, { drop: true });
    let m = 0;
    yes.flow.onFlush(() => typing.stage({ label: "Typing", ops: [setOp(`D${++m}`)] }));
    assert.equal(await yes.flow.guard(), true, "Yes closes it");
    assert.equal(capped.calls, F.GUARD_MOST_SAVES, "bounded saves");
    assert.equal(yes.asked.length, 1);
    assert.equal(typing.dirty, false, "dropped on Yes");
  });

  test("(f) quiet(): resolves with nothing asked, waits for changes asked meanwhile, and two at once never keep each other going", async () => {
    const { engine, enc } = fakeEngine();
    const session = await opened(engine, enc);
    await session.quiet();
    // Two quiet() waits and an idle() at once: only changes repeat a wait, never another wait.
    await Promise.race([
      Promise.all([session.quiet(), session.quiet(), session.idle()]),
      new Promise((_, no) => setTimeout(() => no(new Error("quiet() never resolved")), 500)),
    ]);
    // A change asked after quiet()'s own idle() has resolved, within microtasks: still waited for.
    let staged = false;
    void session.idle().then(() => session.stage({ label: "Edit A1", ops: [setOp("A1")] }).then(() => (staged = true)));
    await session.quiet();
    assert.equal(staged, true);
    assert.equal(session.dirty, true);
    // A refused change is counted as run all the same.
    const picky = fakeEngine({ refuse: () => ({ code: "unsupported", message: "no" }) });
    const s2 = await opened(picky.engine, picky.enc);
    assert.equal((await s2.stage({ label: "x", ops: [setOp("A1")] })).ok, false);
    await Promise.race([s2.quiet(), new Promise((_, no) => setTimeout(() => no(new Error("quiet() after a refusal never resolved")), 500))]);
  });
});

describe("save flow: instant auto-save (AUTOSAVE_MS after the last edit, one at a time, no retry storm)", () => {
  const INFO = { name: "a.xlsx", mediaType: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", expectHead: "rev_3", expectSha256: "ab".repeat(32) };
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const opened = async () => {
    const { engine, enc } = fakeEngine();
    return (await S.OfficeEditSession.open(enc([]), engine, new J.OpJournal(KEY, memoryStorage()))).session;
  };
  /** The view's own flow: the saving outcome as `OfficeView.saveNow` gives it ("more" when edits came meanwhile). */
  const autoFlow = (session, sink, o = {}) => {
    const k = { failed: false, drafts: 0 };
    k.flow = new F.OfficeSaveFlow({
      session: () => session,
      saveNow: async (s) => {
        const r = await s.save(sink, INFO);
        if (!r.ok) {
          k.failed = true;
          return false;
        }
        return s.dirty ? "more" : true;
      },
      confirmDrop: async () => false,
      mayAutoSave: () => !k.failed,
      autosaveMs: o.ms ?? 20,
    });
    k.flow.onFlush(() => void k.drafts++);
    return k;
  };
  const counting = ({ gate = null, fail = false } = {}) => {
    const k = {
      saved: [],
      async save(blob) {
        k.saved.push(await blob.text());
        if (gate) await gate;
        if (fail) throw new Error("disk full");
        return { version: `rev_${3 + k.saved.length}`, sha256: null };
      },
    };
    return k;
  };

  test("the shared debounce is 700ms, and the view's flow uses it", () => {
    assert.equal(AC.AUTOSAVE_MS, 700);
    assert.match(asEnglish(readFileSync(resolve(OFFICE, "saveFlow.ts"), "utf8"), { tr: "" }), /this\.host\.autosaveMs \?\? AUTOSAVE_MS/);
  });

  test("quick edits coalesce into one save a beat after the last; a save by itself never commits an open draft", async () => {
    const session = await opened();
    const sink = counting();
    const k = autoFlow(session, sink);
    for (const c of ["A1", "A2", "A3"]) {
      await session.stage({ label: c, ops: [setOp(c)] });
      k.flow.schedule();
      await wait(5);
    }
    assert.equal(sink.saved.length, 0, "nothing while edits keep coming");
    assert.equal(k.flow.scheduled, true);
    await wait(60);
    assert.deepEqual(sink.saved, [JSON.stringify(["A1", "A2", "A3"])]);
    assert.equal(session.dirty, false);
    assert.equal(k.drafts, 0, "the draft being typed is left as it is");
    // Clean: scheduling saves nothing.
    k.flow.schedule();
    await wait(40);
    assert.equal(sink.saved.length, 1);
  });

  test("edits made while a save uploads go in one follow-up save once it lands, never a second save racing it", async () => {
    let release;
    const gate = new Promise((r) => (release = r));
    const session = await opened();
    const sink = counting({ gate });
    const k = autoFlow(session, sink);
    await session.stage({ label: "A1", ops: [setOp("A1")] });
    k.flow.schedule();
    await wait(40);
    assert.equal(k.flow.saving, true);
    for (const c of ["A2", "A3"]) {
      await session.stage({ label: c, ops: [setOp(c)] });
      k.flow.schedule();
    }
    await wait(40);
    assert.equal(sink.saved.length, 1, "one save in flight at a time");
    release();
    await wait(60);
    assert.deepEqual(sink.saved, [JSON.stringify(["A1"]), JSON.stringify(["A1", "A2", "A3"])], "one follow-up with every edit made meanwhile");
    assert.equal(session.dirty, false);
  });

  test("a failed save stops saving by itself until the next try (no retry storm); flush tries again at once", async () => {
    const session = await opened();
    const sink = counting({ fail: true });
    const k = autoFlow(session, sink);
    await session.stage({ label: "A1", ops: [setOp("A1")] });
    k.flow.schedule();
    await wait(60);
    assert.equal(sink.saved.length, 1);
    k.flow.schedule();
    await wait(60);
    assert.equal(sink.saved.length, 1, "nothing retried by itself after a failure");
    // Retry, Cmd/Ctrl+S or leaving the page: the view clears the failure and flushes.
    k.failed = false;
    assert.equal(await k.flow.flush(), false, "still failing: said, not looped");
    assert.equal(sink.saved.length, 2);
    assert.equal(k.drafts, 1, "a flush commits the open draft first");
  });

  test("flush saves until nothing is left (an edit made during its save goes in the next); stop() ends saving by itself", async () => {
    let release;
    const gate = new Promise((r) => (release = r));
    const session = await opened();
    const sink = counting({ gate });
    const k = autoFlow(session, sink);
    await session.stage({ label: "A1", ops: [setOp("A1")] });
    const flushing = k.flow.flush();
    await wait(5);
    await session.stage({ label: "A2", ops: [setOp("A2")] });
    release();
    assert.equal(await flushing, true);
    assert.deepEqual(sink.saved, [JSON.stringify(["A1"]), JSON.stringify(["A1", "A2"])]);
    k.flow.stop();
    await session.stage({ label: "A3", ops: [setOp("A3")] });
    k.flow.schedule();
    await wait(40);
    assert.equal(sink.saved.length, 2, "a view gone saves nothing by itself");
  });
});

// ------------------------------------------------------------------------------------------------- operations

describe("the operations the editors stage", () => {
  test("Review 2 m4: right to left is read from the first letter, as the engine's is_rtl_text; digits and punctuation pass", () => {
    assert.equal(O.isRtlText("٣. Introduction"), false, "Arabic-Indic digit, then a Latin letter");
    assert.equal(O.isRtlText("٣. مقدمة"), true);
    assert.equal(O.isRtlText("2024 שלום"), true);
    assert.equal(O.isRtlText("؟! Hello"), false, "Arabic punctuation is no letter");
    assert.equal(O.isRtlText("Hello عربي"), false);
    assert.equal(O.isRtlText("«مرحبا»"), true);
    assert.equal(O.isRtlText("٣٤٥"), false, "digits alone");
    assert.equal(O.isRtlText(""), false);
    assert.equal(O.isRtlText("\u{10900}"), true, "Phoenician, past the BMP");
    assert.equal(O.isRtlText("\u{1E900}"), true, "Adlam, past the BMP");
  });

  test("cell input: formula, clear, number, truth value, text and a leading apostrophe", () => {
    const one = (input) => O.cellInputOps("Q3", "B2", input)[0];
    assert.deepEqual(one("=SUM(A1:A3)"), { op: "xlsx_set_cell_formula", sheet: { name: "Q3" }, cell: "B2", formula: "SUM(A1:A3)" });
    assert.deepEqual(one(""), { op: "xlsx_clear_cell", sheet: { name: "Q3" }, cell: "B2" });
    assert.deepEqual(one(" 42.5 ").value, { type: "number", value: 42.5 });
    assert.deepEqual(one("-1e3").value, { type: "number", value: -1000 });
    assert.deepEqual(one("TRUE").value, { type: "bool", value: true });
    assert.deepEqual(one("الإيرادات").value, { type: "text", value: "الإيرادات" });
    assert.deepEqual(one("'007").value, { type: "text", value: "007" });
    assert.deepEqual(one("12 apples").value, { type: "text", value: "12 apples" });
    assert.deepEqual(one("=").value, { type: "text", value: "=" });
  });

  test("sheet names follow Excel's rules; new sheets get the first free name", () => {
    assert.equal(O.sheetNameProblem("Q3/Q4", []), "A sheet's name can't use \\ / ? * [ ] : or start or end with '.");
    assert.equal(O.sheetNameProblem("x".repeat(32), []), "A sheet's name has 31 characters at most.");
    assert.equal(O.sheetNameProblem("sheet1", ["Sheet1"]), "Another sheet has that name.");
    assert.equal(O.sheetNameProblem("ملاحظات", ["Sheet1"]), null);
    assert.equal(O.nextSheetName(["Sheet1", "Sheet3"]), "Sheet4");
    assert.equal(O.nextSheetName(["Sheet1", "Sheet2"]), "Sheet3");
    assert.deepEqual(O.renameSheetOps("A", "A"), []);
  });

  test("a paragraph edit replaces only the changed span, in code points (emoji and Arabic included)", () => {
    assert.deepEqual(O.textDiff("Hello world", "Hello brave world"), { start: 6, end: 6, expect: "", insert: "brave " });
    assert.equal(O.textDiff("same", "same"), null);
    // 😀 is one code point (two UTF-16 units): offsets after it count it once.
    assert.deepEqual(O.textDiff("a😀b", "a😀c"), { start: 2, end: 3, expect: "b", insert: "c" });
    const d = O.textDiff("مرحبا بالعالم", "مرحبا يا عالم");
    assert.deepEqual(O.paragraphTextOps(4, "مرحبا بالعالم", "مرحبا يا عالم"), [{ op: "docx_replace_text_range", block_index: 4, start: d.start, end: d.end, expect_text: d.expect, new_text: d.insert }]);
    assert.equal(d.start, 6);
    assert.equal(O.codePointOffset("a😀b", 3), 2);
    assert.equal(O.codePointOffset("a😀b", 2), 1, "a split pair counts as before it");
    assert.deepEqual(O.runFormatOps(0, "a😀bc", 3, 5, { bold: true }), [{ op: "docx_set_run_format", block_index: 0, start: 2, end: 4, expect_text: "bc", format: { bold: true } }]);
    assert.deepEqual(O.runFormatOps(0, "a😀bc", 2, 2, { italic: true }), [{ op: "docx_set_run_format", block_index: 0, expect_text: "a😀bc", format: { italic: true } }]);
    assert.deepEqual(O.runFormatOps(0, "", 0, 0, { italic: true }), []);
  });

  test("slides move as a whole new order, every slide once", () => {
    assert.deepEqual(O.moveSlideOps([256, 257, 258], 0, 2), [{ op: "pptx_reorder_slides", slide_ids: [257, 258, 256] }]);
    assert.deepEqual(O.moveSlideOps([256, 257], 1, 1), []);
    assert.deepEqual(O.moveSlideOps([256, 257], 0, 5), []);
    assert.deepEqual(O.shapeById(4, 1), { id: 4 });
    assert.deepEqual(O.shapeById(null, 1), { index: 1 });
    const box = O.addTextBoxOps(0, 256, 12192000, 6858000, "Note")[0];
    assert.equal(box.op, "pptx_add_text_box");
    assert.ok(box.x > 0 && box.y > 0 && box.x + box.cx < 12192000);
  });

  test("the capability map: locked targets and the disclosure's items, view-only first", () => {
    const map = {
      kind: "pptx",
      level: "editable",
      operations: [],
      features: [
        { feature: "text_shapes", level: "editable", count: 3, parts: [], targets: ["slide:0/shape:2"] },
        { feature: "animations", level: "preview_only", count: 1, reason: "Animations are kept; animated shapes cannot be deleted here.", parts: [], targets: ["slide:0"] },
        { feature: "smartart", level: "unsupported", count: 2, parts: [], targets: ["slide:1/shape:7"] },
      ],
    };
    assert.deepEqual([...O.lockedTargets(map)].sort(), ["slide:0", "slide:1/shape:7"]);
    const items = O.disclosureItems(map);
    assert.deepEqual(items.map((i) => [i.label, i.level]), [["Animations", "preview_only"], ["SmartArt", "unsupported"]]);
    assert.equal(O.disclosureItems({ ...map, features: [map.features[0]] }).length, 0, "nothing to disclose: nothing shown");
    assert.equal(O.featureWords("custom_xml_parts"), "Custom xml parts");
  });

  test("tracked changes and comments the engine edits are still disclosed while the editor has no controls for them", () => {
    const editable = (feature) => ({ feature, level: "editable", count: 2, parts: [], targets: [] });
    const features = ["paragraphs", "tracked_changes", "comments"].map(editable);
    const items = O.disclosureItems({ kind: "docx", level: "editable", operations: [], features });
    assert.deepEqual(items.map((i) => [i.label, i.level, i.count, i.reason]), [
      ["Comments", "preview_only", 2, "Comments are shown and kept."],
      ["Tracked changes", "preview_only", 2, "Tracked changes are kept; accept or reject them in Word."],
    ]);
    assert.equal(features[1].level, "editable", "the engine's map is not changed");
  });
});

// ------------------------------------------------------------------------------------------------- words

describe("the words people read", () => {
  test("every refusal has short words with no codes, parts or hashes", () => {
    for (const [code, words] of Object.entries(R.REFUSAL_WORDS)) {
      assert.ok(words.length < 90, code);
      assert.doesNotMatch(words, /_|\.xml|[0-9a-f]{16}|patch \d/, code);
    }
    const refusal = (message, code = "unsupported") => R.failureWords(new W.OfficeRefusal({ code, message }));
    assert.equal(refusal("patch 1: unsupported: the paragraph anchors a comment"), "This part can't be edited here: it anchors a comment.");
    assert.equal(refusal("patch 1: unsupported: word/document.xml has an altChunk"), R.REFUSAL_WORDS.unsupported, "innards are never shown");
    assert.equal(refusal("the result would exceed the package limits: x", "limit_exceeded"), R.REFUSAL_WORDS.limit_exceeded);
    assert.equal(R.failureWords(new W.WasmWorkerCrashedError()), R.SESSION_WORDS.crashed);
  });

  test("Compare's lines say where and what", () => {
    assert.deepEqual(D.changeLine({ type: "cell_changed", sheet_name: "Q3", cell: "B2", before_value: { type: "number", value: 1 }, after_value: { type: "empty" }, after_formula: "A1*2" }), { where: "Q3!B2", what: "1 → =A1*2" });
    assert.deepEqual(D.changeLine({ type: "slide_moved", slide_id: 257, before_index: 0, after_index: 2 }), { where: "Slide 1", what: "moved to 3" });
    assert.deepEqual(D.changeLine({ type: "paragraph_added", block_index: 0, text: "x".repeat(80) }).what.length, 'added “'.length + 60 + 1);
    assert.deepEqual(D.changeLine({ type: "something_new" }), { where: "Document", what: "changed" });
  });

  test("Compare's stepper walks the same changes as What changed (itm_01MA2AQ3B2QJEZNGMKM1DYQRPH)", () => {
    assert.deepEqual(D.compareChangeOf({ type: "paragraph_changed", block_index: 2, before: "18%", after: "21%" }), { selector: null, where: "Paragraph 3", how: "changed" });
    assert.deepEqual(D.compareChangeOf({ type: "paragraph_added", block_index: 6, text: "Signed" }), { selector: null, where: "Paragraph 7", how: "added" });
    assert.deepEqual(D.compareChangeOf({ type: "slide_removed", slide_index: 1 }), { selector: null, where: "Slide 2", how: "removed" });
    assert.deepEqual(D.compareChangeOf({ type: "slide_moved", slide_id: 257, before_index: 0, after_index: 2 }).how, "moved");
    assert.deepEqual(D.compareChangeOf({ type: "sheet_renamed", before: "Q3", after: "Q4" }), { selector: null, where: "Q3", how: "renamed" });
    assert.deepEqual(D.compareChangeOf({ type: "cell_changed", sheet_name: "Q3", cell: "B2" }), { selector: { kind: "cells", sheet_name: "Q3", range: "B2" }, where: "Q3!B2", how: "changed" });
    // A whole change set: listed changes; none listed but parts differ, one whole-file line; only "No changes" is none.
    const set = (over) => ({ kind: "docx", summary: "", changes: [], total_changes: 0, truncated: false, ...over });
    assert.deepEqual(D.officeCompareChanges(set({ changes: [{ type: "paragraph_added", block_index: 0, text: "a" }], total_changes: 1 })).map((c) => c.where), ["Paragraph 1"]);
    assert.deepEqual(D.officeCompareChanges(set({ summary: "No content changes; 2 parts differ", parts: { added: [], removed: [], modified: ["word/styles.xml", "docProps/core.xml"] } })), [{ selector: null, where: "Whole file", how: "changed" }]);
    assert.deepEqual(D.officeCompareChanges(set({ parts: { added: ["customXml/item1.xml"] } })).length, 1);
    assert.deepEqual(D.officeCompareChanges(set({ summary: "No changes", parts: { added: [], removed: [], modified: [] } })), []);
    assert.deepEqual(D.officeCompareChanges(set({ summary: "No changes" })), []);
    // The view tells the surface its diff, and lets it go when it unmounts; the surface reconciles it into the stepper.
    // Neither callback hands Solid a value as an effect's cleanup (`void`, a statement body): "e is not a function".
    const view = code("OfficeView.tsx");
    assert.match(view, /createEffect\(diff, \(d\) => void props\.onCompareChanges\?\.\(d \? officeCompareChanges\(d\) : null\)\);/);
    assert.match(view, /onCleanup\(\(\) => props\.onCompareChanges\?\.\(null\)\)/);
    // A new pair drops the last diff before it reads the other side.
    assert.match(view, /const inCompare = createMemo\(\(\) => props\.placement === "compare"\);/);
    assert.match(view, /setDiff\(null\);\s*if \(!other \|\| !view \|\| !comparing \|\| !readableUrl\(other\)\) return;/);
    const surface = asEnglish(readFileSync(resolve(here, "../src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(surface, /onCompareChanges=\{\(c: readonly CompareChange\[\] \| null\) => \{\s*if \(current\(\)\) setAdapterChanges\(c\);\s*\}\}/);
    assert.match(surface, /\(\) => \{\s*setAdapterChanges\(null\);\s*setStep\(0\);\s*\},\s*\{ defer: true \}/);
    assert.match(surface, /reconcileCompareChanges\(compareChanges\(props\.revision\), adapterChanges\(\), comparing\(\)\?\.revision \?\? null, props\.revision\)/);
  });

  test("Compare edits nothing, so it never says what can be edited: no disclosure there", () => {
    // In Compare the edit tools are gone, and the disclosure alone once took a whole row of a phone's surface.
    const view = code("OfficeView.tsx");
    assert.match(view, /<Show when=\{props\.placement !== "compare"\}>\s*<CapabilityDisclosure items=\{items\(\)\} readOnlyWhy=\{readOnlyWhy\(\)\} \/>\s*<\/Show>/);
  });

  test("OfficeView: built in for OOXML, Cmd/Ctrl+S, close guard, conflict keeps the journal", () => {
    const view = code("OfficeView.tsx");
    assert.match(view, /e\.metaKey \|\| e\.ctrlKey/);
    assert.match(view, /host\?\.guardClose\?\.\(guard\)/);
    // The head the next save expects is held here and moved by each save (the surface takes its revision in place), so
    // a second save on one mount (the close guard may save twice) stands on the revision the last one made, as
    // `editSave.ts`; never the opened revision read again.
    assert.match(view, /let expectHead: string \| null = untrack\(\(\) => props\.revision\?\.id \?\? null\);/);
    assert.match(view, /expectHead,\s*expectSha256,\s*\}\);/);
    assert.match(view, /if \(r\.version\) expectHead = r\.version;/);
    assert.doesNotMatch(view, /expectHead: props\.revision/);
    const pdf = code("../pdf/pdfEditController.ts");
    assert.match(pdf, /expectHead: head\?\.id \?\? props\.revision\?\.id \?\? null,/);
    assert.match(pdf, /const rev = untrack\(\(\) => props\.revision\);\s*head = \{ id: rev\?\.id \?\? null, sha256: rev\?\.sha256 \?\? null \};/);
    assert.match(pdf, /if \(r\.ok\) \{\s*if \(r\.version !== null \|\| r\.sha256 !== null\) \{\s*head = \{ id: r\.version \?\? head\?\.id \?\? null, sha256: r\.sha256 \};/);
    assert.doesNotMatch(pdf, /expectHead: props\.revision/);
    assert.match(view, /if \(r\.conflict\) \{\s*markConflict\(true\);\s*report\("conflict"/);
    // #18966 P1-2: Save, Cmd/Ctrl+S and the close guard commit open drafts and wait for edits in flight first; the
    // guard waits for a save already running instead of calling it failed.
    // Settle, save and the close guard are `saveFlow.ts`'s (its behaviour is tested above, with no page).
    assert.match(view, /new OfficeSaveFlow\(\{/);
    assert.match(view, /const guard = \(\) => flow\.guard\(\);/);
    assert.doesNotMatch(view, /saveRun/);
    // Review 2 P2-A: a crash never replays the session from here (a trap on every start looped).
    assert.doesNotMatch(view, /onCrash|recover\(/);
    // Review 2 P2-B: held edits lock editing and can be tried again or discarded; both actions grouped.
    assert.match(view, /const canEdit = \(\) => [^\n]*!held\(\);/);
    assert.match(view, /\{OFFICE_WORDS\.tryAgain\}[\s\S]*?onClick=\{\(\) => void discardHeld\(\)\}/);
    assert.equal((view.match(/class="dlv-notice-actions"/g) ?? []).length, 3, "conflict, held and failed-save notices group their actions");
    // Review 1 N2: a failed Try again is said through restoreNotice (a crash that keeps the edits held adds no line).
    assert.match(view, /const r = await s\.restore\(\);\s*if \(!r\.ok\) \{\s*const words = restoreNotice\(r, s\.isHeld\);\s*if \(words\) say\(words\);/);
    assert.doesNotMatch(view, /s\.restore\(\);\s*if \(!r\.ok\) say\(r\.message\)/);
    // Review 1 N5 (#20494): in a conflict, no disabled Undo, Redo or primary Save competes with the notice's actions.
    // Review 1 M3: with the Save it pressed gone, focus that fell to the page moves to Download my version.
    assert.match(view, /ref=\{\(el\) => queueMicrotask\(\(\) => \(!document\.activeElement \|\| document\.activeElement === document\.body\) && el\.focus\(\{ preventScroll: true \}\)\)\} onClick=\{downloadMine\}/);
    // Iter 1.5: one condition for Undo, Redo and Save wherever they stand (the surface's bar for a deck, a document's
    // and a workbook's own strip, a phone's bar).
    assert.match(view, /const showHistory = \(\) => \(canEdit\(\) \|\| dirty\(\)\) && !conflict\(\);/);
    assert.match(view, /<Show when=\{showHistory\(\)\}>\s*<ToolGroup label="History">\s*\{undoTool\(\)\}/);
    assert.match(view, /const undoTool = \(\) => <IconTool icon="i-undo" label="Undo"/);
    assert.doesNotMatch(view, />\s*(Try again|Discard|Dismiss)\s*</, "button words are copy constants");
    for (const f of ["SpreadsheetEditor.tsx", "DocumentEditor.tsx", "PresentationEditor.tsx"]) assert.match(code(f), /props\.api\.onFlush\(/, `${f} registers its open draft`);
    // An editable file never opens saying Read-only: whether editing is on is read from the session itself, not from a
    // signal Solid has not flushed yet (seen in the PO-1B E2E run: "Read-only" over an editable workbook).
    assert.match(view, /live = s;/);
    assert.match(view, /const inspection = \(\) => \{\s*state\(\);\s*return live\?\.view\.inspection \?\? null;/);
    assert.doesNotMatch(view, /untrack\(session\)/);
  });

  test("a deliverable titled for people opens editable: its extension from its file or its type (P0 human titles)", async () => {
    const [Fm, T] = await loadMany(["deliverables/office/officeFormats", "deliverables/office/officeTypes"]);
    const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
    const PPTX = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
    const node = (path) => ({ kind: "node", node: "nod_1", path });
    // Its name first, then its machine's file, then its type.
    assert.equal(Fm.deliverableExt({ name: "Q3 model.xlsx", media_type: "", source: node("/w/x.docx") }), "xlsx");
    assert.equal(Fm.deliverableExt({ name: "Q1 Operating Plan (XLSX)", media_type: XLSX, source: node("/w/q1_operating_plan.xlsx") }), "xlsx");
    assert.equal(Fm.deliverableExt({ name: "Q1 Operating Plan (XLSX)", media_type: XLSX, source: { kind: "artifact", attachment: "att_1" } }), "xlsx");
    assert.equal(Fm.deliverableExt({ name: "Product Launch Brief (DOCX)", media_type: DOCX }), "docx");
    assert.equal(Fm.deliverableExt({ name: "Launch Review Deck", media_type: `${PPTX}; charset=binary` }), "pptx");
    // A title's version or bracket is no extension.
    assert.equal(Fm.deliverableExt({ name: "Launch Brief v1.2", media_type: DOCX }), "docx");
    assert.equal(Fm.deliverableExt({ name: "Plan.(Draft)", media_type: XLSX }), "xlsx");
    assert.equal(Fm.deliverableExt({ name: "README", media_type: "application/octet-stream" }), "");
    // An unknown suffix gives way to a type that names one; text and plain bytes keep any extension they carry.
    assert.equal(Fm.deliverableExt({ name: "Board deck.final", media_type: PPTX }), "pptx");
    assert.equal(Fm.deliverableExt({ name: "Acme Inc.Q1", media_type: XLSX, source: node("/w/acme.q1") }), "xlsx");
    assert.equal(Fm.deliverableExt({ name: "main.rs", media_type: "text/plain" }), "rs");
    assert.equal(Fm.deliverableExt({ name: "events.parquet", media_type: "application/octet-stream" }), "parquet");
    assert.equal(Fm.deliverableExt({ name: "Q4 budget.xls", media_type: XLSX }), "xls", "a known extension still decides: a legacy file is never read as OOXML");
    assert.equal(Fm.extensionOfMime("constructor"), "", "own keys only");
    // OOXML by its extension where it has one; by its type where it has none.
    assert.equal(T.ooxmlKindOf("xlsx"), "xlsx");
    assert.equal(T.ooxmlKindOf("", XLSX), "xlsx");
    assert.equal(T.ooxmlKindOf("", DOCX), "docx");
    assert.equal(T.ooxmlKindOf("", PPTX), "pptx");
    assert.equal(T.ooxmlKindOf("", "application/vnd.ms-excel.sheet.macroEnabled.12"), "xlsx");
    assert.equal(T.ooxmlKindOf("xls", XLSX), null, "a legacy file is never OOXML, whatever its type says");
    assert.equal(T.ooxmlKindOf("", "application/vnd.ms-excel"), null);
    assert.equal(T.ooxmlKindOf("", "text/csv"), null);
    assert.equal(T.ooxmlKindOf("", "__proto__"), null);
    // The Office view and every adapter read the deliverable's extension, never its name's alone.
    const view = code("OfficeView.tsx");
    assert.match(view, /i\.kind === ooxmlKindOf\(deliverableExt\(props\.deliverable\), props\.deliverable\.media_type\)/);
    assert.doesNotMatch(view, /extensionOf\(props\.deliverable\.name\)/);
    const src = resolve(APP, "src/deliverables");
    for (const f of ["DeliverableSurface.tsx", "FallbackCard.tsx", "fileTypes.ts", "adapters/CodeAndDocsAdapter.tsx", "adapters/DataGridAdapter.tsx", "adapters/ImageAdapter.tsx", "adapters/Model3dAdapter.tsx"]) {
      const text = asEnglish(readFileSync(join(src, f), "utf8"), { tr: "" });
      assert.doesNotMatch(text, /ext(?:ensionOf|Of)\(props\.deliverable\.name\)|ext\(deliverable\.name\)|extensionOf\(d\.name\)/, f);
      assert.match(text, /deliverableExt\(/, f);
    }
  });

  test("#21955 residual 2: in a conflict Cmd/Ctrl+S, Save, closing and sending never send the refused save again", () => {
    const view = code("OfficeView.tsx");
    // The conflict is held plainly too, so a key pressed right after it reads it at once (Solid 2 flushes writes later).
    assert.match(view, /let inConflict = false;\s*const markConflict = \(on: boolean\) => \{\s*inConflict = on;\s*setConflict\(on\);/);
    assert.equal((view.match(/setConflict\(/g) ?? []).length, 1, "every conflict change goes through markConflict");
    assert.match(view, /await s\.discard\(\);\s*markConflict\(false\);/);
    // Cmd/Ctrl+S: still kept from the browser (no page download), then nothing is sent while the conflict stands.
    const key = view.slice(view.indexOf("const onKey = (e: KeyboardEvent) => {"));
    assert.match(key, /^const onKey = \(e: KeyboardEvent\) => \{[^}]*?e\.preventDefault\(\);\s*if \(inConflict\) return;\s*void flushNow\(\);/);
    // Every save path (Save, Cmd/Ctrl+S, the close guard, "Send updates to thread") goes through saveNow, which refuses
    // before it reports "saving" or calls the sink.
    const now = view.slice(view.indexOf("async function saveNow("));
    assert.ok(now.indexOf("if (inConflict) return false;") > 0);
    assert.ok(now.indexOf("if (inConflict) return false;") < now.indexOf('report("saving"'));
    assert.ok(now.indexOf("if (inConflict) return false;") < now.indexOf("s.save(sink"));
    assert.match(view, /saveNow: \(s\) => saveNow\(s\)/);
    assert.match(view, /return inConflict \? SESSION_WORDS\.conflict/);
  });

  test("#21955 residual 3: a journal the engine refuses on opening is said dropped, never lost without a word", () => {
    const view = code("OfficeView.tsx");
    assert.match(view, /const \{ session: s, restored, dropped \} = editable\s*\? await OfficeEditSession\.open\(bytes, wasm, journal, journalFor\)\s*: await OfficeEditSession\.open\(/);
    assert.match(view, /if \(dropped > 0\) say\(HELD_WORDS\.dropped\);/);
    // The same words Try again says when held edits are dropped (Review 1 N3).
    assert.equal(S.HELD_WORDS.dropped, "Your unsaved edits no longer fit this version and were dropped.");
  });

  test("PO-Retire: no source under src speaks of the retired full-editing frame or its hub reads", () => {
    // Spelled in pieces, so a search of the tree for the retired names finds only real uses, never this test.
    // Exact retired symbols only: "collaborative"/"collaboration" and a pricing tier's "Tier 2 plan" stay free to use.
    const retired = new RegExp(
      ["colla" + "bora(?!t)", "\\bwo" + "pi\\b", "office" + "_(?:session|status|close)", "Edit in" + " full(?![- ]?screen)", "tier2" + "Available", "Tier2" + "View", 'data-tier="' + '2"'].join("|"),
      "i",
    );
    for (const free of ["collaborative editing", "real-time collaboration", "Tier 2 plan", "context tier 2: usd_out"]) assert.ok(!retired.test(free), `${free} is not a retired name`);
    for (const gone of ["Colla" + "boraFrame", "tier2" + "Available", "Tier2" + "View", 'data-tier="' + '2"', "office" + "_session", "/wo" + "pi/files"]) assert.ok(retired.test(gone), `${gone} is caught`);
    // Review 2 R2-M2: the retired "Edit in full" label is caught; the locked glossary's "Full screen" stays free.
    for (const gone of ["Edit in" + " full", "Edit in" + " Full", "Edit in" + " full.", "Edit in" + " full editor"]) assert.ok(retired.test(gone), `${gone} is caught`);
    for (const free of ["Edit in Full screen", "Edit in full screen", "Edit in full-screen", "Edit in fullscreen"]) assert.ok(!retired.test(free), `${free} is not a retired name`);
    const SRC = resolve(APP, "src");
    const VENDOR = resolve(SRC, "board/pillPal/vendor");
    const hits = [];
    const walk = (dir) => {
      for (const e of readdirSync(dir, { withFileTypes: true })) {
        const p = join(dir, e.name);
        if (e.isDirectory()) {
          if (p !== VENDOR) walk(p);
        } else if (/\.(ts|tsx|js|mjs|css|html|json)$/.test(e.name)) {
          asEnglish(readFileSync(p, "utf8"), { tr: "" }).split("\n").forEach((line, i) => retired.test(line) && hits.push(`${p.slice(SRC.length + 1)}:${i + 1}`));
        }
      }
    };
    walk(SRC);
    assert.deepEqual(hits, []);
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

const WASM = resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm");

describe("the real engine end to end (prebuilt pill-office-wasm)", { skip: existsSync(WASM) ? false : "no prebuilt pill-office-wasm in the tree" }, () => {
  /** The engine as the session uses it, on the prebuilt module, in this process. */
  const realEngine = async () => {
    const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
    glue.initSync({ module: readFileSync(WASM) });
    const refusalOf = (e) => (typeof e === "object" && e && "code" in e ? new W.OfficeRefusal(e) : e);
    return {
      glue,
      engine: {
        async inspectDocument(bytes) {
          try {
            return glue.inspect_document(bytes);
          } catch (e) {
            throw refusalOf(e);
          }
        },
        async applyOperationsDetailed(bytes, batch) {
          try {
            return glue.apply_operations_detailed(bytes, JSON.stringify(batch));
          } catch (e) {
            throw refusalOf(e);
          }
        },
      },
    };
  };

  test("the module ships without its functions' names (pill/crates/office-wasm/symbols has them)", () => {
    assert.equal(WebAssembly.Module.customSections(new WebAssembly.Module(readFileSync(WASM)), "name").length, 0);
  });

  test("a file that never opens: what the engine makes of each, and that no editor or tools row takes it", async () => {
    const { engine, glue } = await realEngine();
    const book = glue.create_blank("xlsx");
    const open = (bytes) => S.OfficeEditSession.open(bytes, engine, new J.OpJournal({ ...KEY, deliverableId: "unopened" }, memoryStorage()));
    const seen = async (bytes) => {
      const { audit, kind, capabilities } = (await open(bytes)).session.view.inspection;
      return { kind, encrypted: audit.is_encrypted, signed: audit.has_digital_signatures, level: capabilities.level };
    };
    assert.deepEqual(await seen(Files.locked()), { kind: "unknown", encrypted: true, signed: false, level: "unsupported" });
    // Only its sheets encrypted: the engine still says xlsx, so the kind alone never decides that a file opens.
    assert.deepEqual(await seen(Files.lockedInside(book)), { kind: "xlsx", encrypted: true, signed: false, level: "unsupported" });
    assert.deepEqual(await seen(Files.foreign()), { kind: "unknown", encrypted: false, signed: false, level: "unsupported" });
    for (const bytes of [Files.text(), Files.legacy(), Buffer.alloc(0)]) await assert.rejects(open(bytes), (e) => W.isRefusal(e) && e.code === "unreadable");
    // A signed one opens, to be read.
    assert.deepEqual(await seen(Files.signed(book)), { kind: "xlsx", encrypted: false, signed: true, level: "preview_only" });

    // What the page shows of each is read in `office-unopened-browser.test.mjs`; here, what the source must keep.
    const view = code("OfficeView.tsx");
    assert.match(view, /return !needsPassword\(\) && \(k === "xlsx" \|\| k === "docx" \|\| k === "pptx"\) \? k : null;/);
    assert.match(view, /<Show when=\{!compact\(\) && phase\(\) === "ready" && kind\(\) === "pptx"\}>\s*<ChromeTools label="Edit">/);
    assert.match(view, /<Match when=\{unopened\(\)\}>\{\(why\) => <FallbackCard \{\.\.\.props\} said=\{unopenedSaid\(why\(\)\)\} \/>\}<\/Match>/);
    assert.doesNotMatch(view, /capabilities\.reason \?\? OFFICE_WORDS\.openFailed/, "the engine's own sentence never stands in the body");
  });

  test("a file past one of the engine's limits opens in its own program, never said damaged: each limit, on a file past it", async () => {
    const { engine, glue } = await realEngine();
    const book = glue.create_blank("xlsx");
    const open = (bytes) => S.OfficeEditSession.open(bytes, engine, new J.OpJournal({ ...KEY, deliverableId: "large" }, memoryStorage()));
    const past = Files.pastLimits(book);
    // A limit the engine gains is met here first: a file past it, and its words, are owed before it reaches a person.
    const limits = /pub struct PackageLimits \{([\s\S]*?)\n\}/.exec(readFileSync(resolve(APP, "../../crates/office/src/package.rs"), "utf8"))[1];
    assert.deepEqual(Object.keys(past).sort(), [...limits.matchAll(/pub (max_\w+):/g)].map((m) => m[1]).sort());
    for (const [limit, bytes] of Object.entries(past)) {
      // The engine's code is the damaged file's; only its words tell them apart, so new words there fail here.
      await assert.rejects(open(bytes), (e) => (assert.equal(e.code, "unreadable", limit), assert.equal(R.unopenedBy(e), "large", `${limit}: ${e.message}`), true));
    }
    // The large workbook is a good one: half its columns, and it opens to be edited.
    assert.equal((await open(Files.large(book, 50_000, 5))).session.view.inspection.capabilities.level, "editable");
    for (const bytes of [Files.text(), Files.legacy(), Buffer.alloc(0)]) await assert.rejects(open(bytes), (e) => R.unopenedBy(e) === "unreadable");
    // A failure of anything but the file is none of the card's.
    for (const e of [new Error("Failed to fetch"), Object.assign(new Error("unreachable"), { crashed: true }), new W.OfficeRefusal({ code: "protected", message: "the package is encrypted" })]) assert.equal(R.unopenedBy(e), null, e.message);
  });

  test("a file that never opens says what is wrong and the way back in, in its own program's name", () => {
    const say = (...a) => Object.values(R.unopenedWords(...a));
    const upload = ", then upload the revised file.";
    for (const [why, kind, ext, title, step] of [
      ["password", "xlsx", "xlsx", "Locked with a password", "Remove the password in Excel"],
      ["password", "docx", "docx", "Locked with a password", "Remove the password in Word"],
      ["foreign", "xlsx", "xlsx", "This isn't an Excel file", "Export it as .xlsx from the app that made it"],
      ["foreign", "docx", "docx", "This isn't a Word file", "Export it as .docx from the app that made it"],
      ["foreign", "pptx", "pptx", "This isn't a PowerPoint file", "Export it as .pptx from the app that made it"],
      ["unreadable", "pptx", "ppsx", "This file can't be read", "Open it in PowerPoint and save it as .ppsx"],
      // A file with no extension of its own takes its kind's.
      ["unreadable", "docx", "", "This file can't be read", "Open it in Word and save it as .docx"],
    ]) {
      // Upload is said only where the surface offers it.
      assert.deepEqual(say(why, kind, ext, true), [title, step + upload]);
      assert.deepEqual(say(why, kind, ext, false), [title, `${step}.`]);
    }
    // Saving a good file again never helps one past the engine's limits, wherever it is shown.
    for (const offered of [true, false]) {
      assert.deepEqual(say("large", "xlsx", "xlsx", offered), ["Opens in Excel", ""]);
      assert.deepEqual(say("large", "pptx", "pptx", offered), ["Opens in PowerPoint", ""]);
    }
    for (const why of ["password", "foreign", "large", "unreadable"]) for (const kind of ["xlsx", "docx", "pptx"]) assert.doesNotMatch(say(why, kind, kind, true).join(" "), /encrypt|Open XML|OOXML|zip|package|node/i);
    // One answer to whether upload is offered: the surface's own, which More's "Upload revised file" follows too.
    const surface = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(surface, /offersUpload: \(\) => offersUpload\(\),/);
    assert.match(surface, /<Show when=\{offersUpload\(\)\}>\s*<MenuItem class="mi" value="upload">\s*Upload revised file\s*</);
    assert.match(code("OfficeView.tsx"), /unopenedWords\([^\n]*host\?\.offersUpload\?\.\(\) \?\? false\)/);
  });

  const out = process.env.OFFICE_ROUNDTRIP_OUT;
  if (out) mkdirSync(out, { recursive: true });

  const roundTrip = async (kind, steps, keep = true) => {
    const { glue, engine } = await realEngine();
    const blank = glue.create_blank(kind);
    const store = memoryStorage();
    const { session } = await S.OfficeEditSession.open(blank, engine, new J.OpJournal({ ...KEY, deliverableId: kind }, store));
    for (const make of steps) {
      const step = make(session.view.inspection);
      const r = await session.stage(step);
      assert.equal(r.ok, true, `${step.label}: ${r.message ?? ""}`);
    }
    await session.undo();
    await session.redo();
    const saved = [];
    const r = await session.save({ save: async (blob) => (saved.push(new Uint8Array(await blob.arrayBuffer())), { version: "rev_2" }) }, { name: `x.${kind}`, mediaType: W.OFFICE_MEDIA_TYPES[kind], expectHead: "rev_1", expectSha256: null });
    assert.equal(r.ok, true);
    // Re-opens under the default limits (the full 100:1 ratio bound), and edits again.
    const again = glue.inspect_document(saved[0]);
    assert.equal(again.kind, kind);
    assert.equal(again.capabilities.level, "editable");
    if (out && keep) writeFileSync(join(out, `built-in.${kind}`), saved[0]);
    return { again, bytes: saved[0], glue };
  };

  test("spreadsheet: values, formula, style, rows and a new sheet, saved and read back", async () => {
    const { again, bytes, glue } = await roundTrip("xlsx", [
      () => ({ label: "Edit A1", ops: O.cellInputOps("Sheet1", "A1", "الإيرادات") }),
      () => ({ label: "Edit B1", ops: O.cellInputOps("Sheet1", "B1", "42") }),
      () => ({ label: "Edit C1", ops: O.cellInputOps("Sheet1", "C1", "=B1*2") }),
      () => ({ label: "Bold", ops: O.cellStyleOps("Sheet1", "A1:C1", { bold: true, fill_color: O.hexColor("#fff2cc") }) }),
      () => ({ label: "Insert row", ops: O.rowOps("insert", "Sheet1", 1, 1) }),
      () => ({ label: "Add sheet", ops: O.addSheetOps("ملاحظات") }),
      () => ({ label: "Rename", ops: O.renameSheetOps("Sheet1", "Revenue") }),
    ]);
    assert.deepEqual(again.workbook.sheets.map((s) => s.name), ["Revenue", "ملاحظات"]);
    const diff = glue.diff_documents(glue.create_blank("xlsx"), bytes);
    assert.ok(diff.changes.some((c) => c.type === "cell_changed" && c.cell === "A2"), "the edits moved down with the inserted row");
  });

  test("document: text range, run format, heading, inserted and deleted paragraphs", async () => {
    const { again } = await roundTrip("docx", [
      () => ({ label: "Type", ops: O.paragraphTextOps(0, "", "Quarterly letter") }),
      () => ({ label: "Title", ops: O.paragraphStyleOps(0, "Title") }),
      () => ({ label: "Add paragraph", ops: O.insertParagraphOps(0, "مرحبا بالعالم — the second line") }),
      (i) => ({ label: "Bold", ops: O.runFormatOps(1, i.document.blocks[1].text, 0, 5, { bold: true }) }),
      (i) => ({ label: "Edit", ops: O.paragraphTextOps(1, i.document.blocks[1].text, `${i.document.blocks[1].text}!`) }),
      () => ({ label: "Add paragraph", ops: O.insertParagraphOps(1, "to delete") }),
      () => ({ label: "Delete paragraph", ops: O.deleteParagraphOps(2, "to delete") }),
    ]);
    assert.deepEqual(again.document.blocks.map((b) => b.text), ["Quarterly letter", "مرحبا بالعالم — the second line!"]);
    assert.equal(again.document.blocks[0].style_id, "Title");
  });

  test("presentation: shape text, format, notes, duplicate, reorder and delete", async () => {
    const { again } = await roundTrip("pptx", [
      (i) => {
        const s = i.deck.slides[0];
        const sh = s.shapes.find((x) => x.has_text_frame);
        return { label: "Edit title", ops: O.shapeTextOps(0, s.slide_id, O.shapeById(sh.shape_id, sh.shape_index), sh.text, "Launch plan") };
      },
      (i) => {
        const s = i.deck.slides[0];
        const sh = s.shapes.find((x) => x.has_text_frame);
        return { label: "Bold", ops: O.shapeFormatOps(0, s.slide_id, O.shapeById(sh.shape_id, sh.shape_index), { bold: true }) };
      },
      (i) => ({ label: "Duplicate", ops: O.duplicateSlideOps(0, i.deck.slides[0].slide_id) }),
      (i) => ({ label: "Add text box", ops: O.addTextBoxOps(1, i.deck.slides[1].slide_id, i.deck.slide_width ?? 12192000, i.deck.slide_height ?? 6858000, "عنوان") }),
      (i) => ({ label: "Move", ops: O.moveSlideOps(i.deck.slides.map((s) => s.slide_id), 1, 0) }),
      (i) => ({ label: "Duplicate", ops: O.duplicateSlideOps(0, i.deck.slides[0].slide_id) }),
      (i) => ({ label: "Delete", ops: O.deleteSlideOps(2, i.deck.slides[2].slide_id) }),
    ]);
    assert.equal(again.deck.slides.length, 2);
    // A blank deck has no notes master: speaker notes are refused in plain words, nothing staged.
    const { glue, engine } = await realEngine();
    const { session } = await S.OfficeEditSession.open(glue.create_blank("pptx"), engine, new J.OpJournal({ ...KEY, deliverableId: "notes" }, memoryStorage()));
    const notes = await session.stage({ label: "Notes", ops: O.speakerNotesOps(0, "", "Say hello first") });
    assert.equal(notes.ok, false);
    assert.doesNotMatch(notes.message, /\.xml|patch \d/);
    assert.ok(again.deck.slides.every((s) => s.shapes.some((x) => x.text === "Launch plan")));
    assert.ok(again.deck.slides[0].shapes.some((x) => x.text === "عنوان"));
  });

  test("R4: a highly repetitive edit saves, and the saved file opens again under the default limits", async () => {
    const { again } = await roundTrip("docx", [() => ({ label: "Paste", ops: O.insertParagraphOps(null, "ب".repeat(1_000_000)) })], false);
    assert.equal(again.kind, "docx");
  });
});

describe("instant auto-save Step 4 (#43660): leaving flushes drafts, a failed save keeps Retry", () => {
  test("M5: a page hidden or left commits an open draft and saves even when nothing else was staged", () => {
    const view = code("OfficeView.tsx");
    // Step 4b P2-B: leaving commits drafts and flushes whenever there is anything (staged, or an open box's words);
    // hiding stages the open boxes without closing them.
    assert.match(view, /const hasWork = \(\) => !!live && !inConflict && !saveFailed && untrack\(mayEdit\) && \(live\.dirty \|\| draftOpen\);/);
    assert.match(view, /const onPageHide = \(\) => \{\s*if \(hasWork\(\)\) void flow\.flush\(\);/);
    assert.doesNotMatch(view, /if \(!live\?\.dirty \|\| inConflict \|\| saveFailed/, "never waits on staged edits alone before committing a draft");
    assert.match(view, /window\.addEventListener\("pagehide", onPageHide\);/);
    assert.match(view, /document\.addEventListener\("visibilitychange", onHide\);/);
  });

  test("M2: a failed save offers Retry and no dead-end Dismiss; other notices are dismissed", () => {
    const view = code("OfficeView.tsx");
    assert.match(view, /<Show\s+when=\{failed\(\)\}\s+fallback=\{\s*<button type="button" class="dlv-link" onClick=\{\(\) => setNotice\(null\)\}>\s*\{OFFICE_WORDS\.dismiss\}\s*<\/button>\s*\}\s*>\s*<button type="button" class="dlv-retry" onClick=\{retry\}>/);
  });
});

describe("a failed save is let go only by a change that stands (itm_01MAVEKNYF)", () => {
  const FAILED = "disk full. Your edits are kept here.";
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const refuseZ9 = { refuse: (b) => (b.ops.some((o) => o.cell === "Z9") ? { code: "unsupported", op_index: 0, op: "xlsx_set_cell_value", message: "patch 0: unsupported: the cell holds tracked changes" } : null) };
  /** The view's own failure, words, editing and saving over a real session, whose sink fails while `sink.fail`; A1 staged and its save failed. */
  const failedView = async () => {
    const fake = fakeEngine(refuseZ9);
    const { session } = await S.OfficeEditSession.open(fake.enc([]), fake.engine, new J.OpJournal(KEY, memoryStorage()));
    const sink = {
      fail: true,
      tries: [],
      async save(blob) {
        sink.tries.push(await blob.text());
        if (sink.fail) throw new Error("disk full");
        return { version: `rev_${3 + sink.tries.length}`, sha256: null };
      },
    };
    const reports = [];
    const env = {
      live: session,
      disposed: false,
      draftOpen: false,
      inConflict: false,
      inFlight: 0,
      expectHead: "rev_3",
      expectSha256: null,
      savedSha256: null,
      shown: null,
      failed: false,
      host: { saveSink: sink },
      props: { deliverable: { name: "a.xlsx", media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" } },
      SESSION_WORDS: R.SESSION_WORDS,
      keptWords: AC.keptWords,
      closed: AR.closed,
      sentences: AR.sentences,
      OfficeSaveFlow: class extends F.OfficeSaveFlow {
        constructor(host) {
          super({ ...host, autosaveMs: 20 });
        }
      },
      untrack: (f) => f(),
      canEdit: () => true,
      mayEdit: () => true,
      writable: () => true,
      setFailed: (on) => (env.failed = on),
      setInFlight: (f) => (env.inFlight = f(env.inFlight)),
      notice: () => env.shown,
      setNotice: (words) => (env.shown = words),
      report: (word, detail) => reports.push({ word, ...detail }),
      redline: () => false,
    };
    const view = closureOfAll(
      "OfficeView.tsx",
      [
        ["let saveFailed = false;", "/**\n   * The revision the next save expects"],
        ["const say = (text: string)", "/** A Word file's tracked changes"],
        ["const reportStaged = ", "/** Each editor's way to stage its open box"],
        ["const changed = (s: SessionState)", "// ----"],
        ["let asks = 0;", "// The surface hands this mount its own save's revision"],
        ["const retry = () => {", "/**\n   * Held edits, tried again"],
      ],
      env,
      ["stage", "history", "changed", "retry", "flushNow", "reportStaged"],
    );
    session.subscribe((next) => view.changed(next));
    const put = (cell) => view.stage(`Edit ${cell}`, [setOp(cell)]);
    assert.equal(await put("A1"), true);
    await wait(60);
    assert.deepEqual(sink.tries, [JSON.stringify(["A1"])]);
    assert.equal(env.failed, true);
    assert.equal(env.shown, FAILED);
    return { ...view, env, session, sink, reports, put };
  };

  test("an edit refused keeps the failure and its Retry, says both, and Retry saves what was left", async () => {
    const v = await failedView();
    assert.equal(await v.put("Z9"), false);
    assert.equal(v.env.failed, true, "Retry, never a Dismiss over edits not saved");
    assert.ok(v.env.shown.endsWith(` ${FAILED}`) && v.env.shown.length > FAILED.length + 1, v.env.shown);
    // Refused again: the failure is said once.
    await v.put("Z9");
    assert.equal(v.env.shown.split(FAILED).length, 2);
    // What the bar is told is the save's own failure, not the edit's.
    v.reportStaged(v.session.state);
    assert.deepEqual(v.reports.at(-1), { word: "unsaved", pendingEdits: 1, failed: true, message: FAILED });
    await wait(60);
    assert.equal(v.sink.tries.length, 1, "nothing changed: nothing saved by itself");
    v.sink.fail = false;
    v.retry();
    await wait(60);
    assert.equal(v.sink.tries.length, 2);
    assert.equal(v.session.dirty, false);
    assert.equal(v.env.failed, false);
    assert.equal(v.env.shown, null);
  });

  test("Cmd/Ctrl+S after an edit refused: once saved, no word of the failure is left", async () => {
    const v = await failedView();
    await v.put("Z9");
    v.sink.fail = false;
    assert.equal(await v.flushNow(), true);
    assert.equal(v.env.failed, false);
    assert.equal(v.env.shown, null);
  });

  test("an edit that stands lets the failure go before it is scheduled, so it saves by itself with those before it", async () => {
    const v = await failedView();
    v.sink.fail = false;
    assert.equal(await v.put("A2"), true);
    assert.equal(v.env.failed, false);
    await wait(60);
    assert.deepEqual(v.sink.tries, [JSON.stringify(["A1"]), JSON.stringify(["A1", "A2"])]);
    assert.equal(v.session.dirty, false);
    assert.equal(v.env.shown, null);
  });

  test("Redo with no step to take, or an Undo that fails, keeps the failure; an Undo that stands lets it go", async () => {
    const v = await failedView();
    await v.history(true);
    assert.equal(v.env.failed, true, "no step to take");
    assert.equal(v.env.shown, FAILED);
    const undo = v.session.undo;
    v.session.undo = async () => ({ ok: false, message: "Not undone." });
    await v.history(false);
    assert.equal(v.env.failed, true, "an Undo that fails");
    assert.equal(v.env.shown, `Not undone. ${FAILED}`);
    v.session.undo = undo;
    await v.history(false);
    assert.equal(v.session.dirty, false);
    assert.equal(v.env.failed, false, "an Undo that stands");
    assert.equal(v.env.shown, null, "back to what is saved: no word of the failure, nor of the Undo refused before it");
    // Redo brings the edit back, and it saves by itself.
    v.sink.fail = false;
    await v.history(true);
    await wait(60);
    assert.deepEqual(v.sink.tries, [JSON.stringify(["A1"]), JSON.stringify(["A1"])]);
    assert.equal(v.session.dirty, false);
  });

  test("an Undo that leaves edits unsaved keeps the failure's words; back to what is saved, they go", async () => {
    const v = await failedView();
    // A2 tries the save again, which fails too: two edits wait, and the failure is said anew.
    assert.equal(await v.put("A2"), true);
    await wait(60);
    assert.equal(v.sink.tries.length, 2);
    assert.equal(v.env.failed, true);
    await v.history(false);
    assert.equal(v.session.dirty, true);
    assert.equal(v.env.shown, FAILED, "A1 is still not saved");
    await v.history(false);
    assert.equal(v.session.dirty, false);
    assert.equal(v.env.failed, false);
    assert.equal(v.env.shown, null);
    const tries = v.sink.tries.length;
    await wait(60);
    assert.equal(v.sink.tries.length, tries, "nothing left to save by itself");
  });

  test("an Undo back to what is saved leaves a notice that says nothing of the failure", async () => {
    const v = await failedView();
    v.env.shown = "Clear filters to sort";
    await v.history(false);
    assert.equal(v.session.dirty, false);
    assert.equal(v.env.shown, "Clear filters to sort");
  });

  test("a notice that ends in no stop is closed before the failure's words follow it, in each language", async () => {
    const [Current, T, Contract, Around, Simplified, Traditional] = await loadMany(["i18n/current", "i18n/t", "deliverables/adapterContract", "deliverables/around", "i18n/catalogs/zh-CN/index", "i18n/catalogs/zh-TW/index"], {
      "./catalogs": "const wordsOf = (locale, namespace) => globalThis.__officeWords[locale]?.[namespace];",
    });
    globalThis.__officeWords = { "zh-CN": Simplified.words, "zh-TW": Traditional.words };
    let locale = "en";
    Current.localeReadBy(() => locale);
    /** What the view's own `say` shows for a word of the catalog, with a save failed or not. */
    const shown = (key, saveFailed = true) => {
      const env = { saveFailed, failMessage: Contract.keptWords(T.t("deliverables.session.saveFailed")), ...Around, setNotice: (words) => (env.shown = words) };
      closureOf("OfficeView.tsx", "const say = (text: string)", "/** A Word file's tracked changes", env, ["say"]).say(T.t(key));
      return env.shown;
    };
    const each = (key, saveFailed) => ["en", "zh-CN", "zh-TW"].map((l) => ((locale = l), shown(key, saveFailed)));
    try {
      assert.deepEqual(each("deliverables.sheet.sortFiltered"), [
        "Clear filters to sort. Couldn't save. Your edits are kept here.",
        "清除筛选后才能排序。未保存。你的编辑会保留在这里。",
        "清除篩選後才能排序。未儲存。你的編輯會保留在這裡。",
      ]);
      assert.equal(each("deliverables.picture.wrongType")[0], "Pick a PNG, JPEG or GIF. Couldn't save. Your edits are kept here.");
      // One that ends in its own stop takes no second.
      for (const words of each("deliverables.session.notKept")) assert.doesNotMatch(words, /[.。]\s*[.。]/);
      // With no failed save the notice is said as it is written.
      assert.deepEqual(each("deliverables.sheet.sortFiltered", false), ["Clear filters to sort", "清除筛选后才能排序", "清除篩選後才能排序"]);
    } finally {
      delete globalThis.__officeWords;
    }
  });
});

// ------------------------------------------------------------------------------------------------- one Undo

describe("one Undo everywhere: the bar's, the menus' and the keys' (itm_01MAHTT215)", () => {
  const refuseZ9 = { refuse: (b) => (b.ops.some((o) => o.cell === "Z9") ? { code: "unsupported", op_index: 0, op: "xlsx_set_cell_value", message: "patch 0: unsupported: the cell holds tracked changes" } : null) };
  /** `OfficeView`'s own `stage`, `step` and `history` on a real session and save flow, with an editor's box over them. */
  const viewOf = async (fake = fakeEngine(refuseZ9)) => {
    const { session } = await S.OfficeEditSession.open(fake.enc([]), fake.engine, new J.OpJournal(KEY, memoryStorage()));
    const said = [];
    const env = {
      live: session,
      disposed: false,
      saveFailed: false,
      draftOpen: false,
      inFlight: 0,
      may: true,
      SESSION_WORDS: R.SESSION_WORDS,
      untrack: (f) => f(),
      canEdit: () => env.may,
      markFailed: () => undefined,
      setInFlight: (f) => (env.inFlight = f(env.inFlight)),
      say: (t) => said.push(t),
      notice: () => null,
      setNotice: () => undefined,
      // No review of tracked changes (`redlineOps`: docs-redline-ui.test.mjs): each edit is staged as it is given.
      redline: () => false,
    };
    env.flow = new F.OfficeSaveFlow({ session: () => session, saveNow: async () => true, confirmDrop: async () => false });
    const view = closureOf("OfficeView.tsx", "let asks = 0;", "/** Open drafts, the save by itself", env, ["stage", "takeBack", "history", "asked", "refused"]);
    /** The words of an open box; `keep`: refused, they are back in it (a paragraph's `keepDraft`), else the box closes. */
    const box = { cell: null, keep: false };
    env.flow.onFlush(async () => {
      const cell = box.cell;
      if (!cell) return;
      box.cell = null;
      const ok = await view.stage(`Edit ${cell}`, [setOp(cell)]);
      if (!ok && box.keep) box.cell = cell;
      env.draftOpen = box.cell !== null;
    });
    const type = (cell, keep = false) => {
      Object.assign(box, { cell, keep });
      env.draftOpen = true;
    };
    const applied = () => session.view.inspection.applied;
    return { ...view, env, session, said, box, type, applied };
  };
  const put = (v, ...cells) => Promise.all(cells.map((c) => v.stage(`Edit ${c}`, [setOp(c)])));

  test("words that stage are what Undo undoes, and Redo brings them back", async () => {
    const v = await viewOf();
    await put(v, "A1");
    v.type("A2");
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1"]);
    assert.equal(v.session.state.redo, 1);
    await v.history(true);
    assert.deepEqual(v.applied(), ["A1", "A2"]);
  });

  test("words refused undo nothing: the edit before them stays, and why is said once", async () => {
    const v = await viewOf();
    await put(v, "A1");
    v.type("Z9");
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1"], "never the edit before them");
    assert.equal(v.said.length, 1);
    assert.equal(v.env.draftOpen, false);
    // The box closed with them: Undo pressed again is meant for the edit before.
    await v.history(false);
    assert.deepEqual(v.applied(), []);
    // Redo too: what was undone is not brought back over refused words.
    v.type("Z9");
    await v.history(true);
    assert.deepEqual(v.applied(), []);
    await v.history(true);
    assert.deepEqual(v.applied(), ["A1"]);
  });

  test("words refused and back in their box stay protected however often Undo is pressed, until they are let go", async () => {
    const v = await viewOf();
    await put(v, "A1");
    v.type("Z9", true);
    await v.history(false);
    await Promise.all([v.history(false), v.history(false)]);
    assert.deepEqual(v.applied(), ["A1"]);
    v.box.cell = null;
    v.env.draftOpen = false;
    await v.history(false);
    assert.deepEqual(v.applied(), []);
  });

  test("pressed twice at once: the words, then the edit before them; after refused words, the second alone counts", async () => {
    const v = await viewOf();
    await put(v, "A1", "A2");
    v.type("A3");
    await Promise.all([v.history(false), v.history(false)]);
    assert.deepEqual(v.applied(), ["A1"]);
    const w = await viewOf();
    await put(w, "A1", "A2");
    w.type("Z9");
    await Promise.all([w.history(false), w.history(false)]);
    assert.deepEqual(w.applied(), ["A1"], "the first ended with the refused words, their box closed");
  });

  test("the box's own pause-save landing while Undo waits counts as its words staged", async () => {
    const v = await viewOf();
    await put(v, "A1");
    v.env.draftOpen = true;
    void v.stage("Edit A2", [setOp("A2")]).then(() => (v.env.draftOpen = false));
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1"]);
  });

  test("with no words waiting it runs at once, in flight (`busy`) until done; not while editing is off", async () => {
    const v = await viewOf();
    await put(v, "A1", "A2");
    const both = [v.history(false), v.history(false)];
    assert.equal(v.env.inFlight, 2, "asked in the same task");
    await Promise.all(both);
    assert.deepEqual([v.applied(), v.env.inFlight], [[], 0]);
    v.env.may = false;
    await v.history(true);
    assert.deepEqual(v.applied(), []);
  });

  test("words staged as saved steps fold away still count: fewer steps than before is no refusal", async () => {
    const v = await viewOf();
    const half = Math.ceil(S.SESSION_MOST_OPS * 0.4);
    const many = (p) => Array.from({ length: half }, (_, i) => setOp(`${p}${i + 1}`));
    await v.stage("Paste", many("A"));
    await v.stage("Paste", many("B"));
    await v.session.save({ save: async () => ({ version: "rev_4" }) }, { name: "a.xlsx", mediaType: "x", expectHead: "rev_3", expectSha256: null });
    assert.equal(v.session.state.staged, 2);
    let staged = 0;
    v.env.draftOpen = true;
    v.env.flow.onFlush(async () => {
      if (!v.env.draftOpen) return;
      await v.stage("Paste", many("C"));
      staged = v.session.state.staged;
      v.env.draftOpen = false;
    });
    await v.history(false);
    assert.equal(staged, 1, "the saved pastes folded as the words were staged");
    assert.equal(v.applied().length, half * 2, "the words undone, the saved pastes kept");
  });

  test("the editors' menus and keys ask the view's own Undo, never the session's", async () => {
    for (const f of ["SpreadsheetEditor.tsx", "PresentationEditor.tsx", "DocumentEditor.tsx"]) assert.doesNotMatch(code(f), /session\.(undo|redo)\(/, f);
    assert.match(code("OfficeView.tsx"), /const api: OfficeEditorApi = \{[\s\S]*?\n    history,\n/);
    const asked = [];
    const props = { api: { history: async (redo) => void asked.push(redo) } };
    let on = true;
    const sheet = closureOf("SpreadsheetEditor.tsx", "const history = (redo: boolean) => {", "// A cell brought into view without", { props, tooled: () => on }, ["history"]);
    sheet.history(false);
    sheet.history(true);
    on = false;
    sheet.history(false);
    assert.deepEqual(asked, [false, true], "none where the sheet is only read");
  });

  test("Slides: paste and duplicate wait until Undo has run, its open boxes' words staged first; their commits never wait for it", async () => {
    const waits = [];
    const busy = [];
    const props = { api: { history: () => new Promise((ok, no) => waits.push({ ok, no })) } };
    const env = { props, createSignal: (v) => [() => v, (n) => busy.push((v = n))] };
    const { runHistory, historyBusy } = closureOf("PresentationEditor.tsx", "let historyNow = 0;", "/** Every shape's box as this revision opened", env, ["runHistory", "historyBusy"]);
    runHistory(false);
    runHistory(true);
    assert.equal(historyBusy(), true);
    waits[0].ok();
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(historyBusy(), true, "one still on its way");
    waits[1].no(new Error("lost"));
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(historyBusy(), false, "let go however it ended");
    const src = code("PresentationEditor.tsx");
    const cut = (a, b) => src.slice(src.indexOf(a), src.indexOf(b, src.indexOf(a)));
    for (const piece of [cut("const stage = (label", "createEffect("), cut("function commit(): Promise<void>", "const styleFor ="), cut("const commitNotes = ", "const boxStage =")]) {
      assert.ok(piece.length > 0);
      assert.doesNotMatch(piece, /\bidle\(\)|historyBusy|historyNow/, "else Undo and the words it waits for would hold each other");
    }
  });

  test("Docs: a box with nothing new is closed, not committed (that read as refused words); one with words is the view's to stage", () => {
    const run = (o) => {
      const did = [];
      const env = {
        props: { api: { history: (redo) => void did.push(redo ? "redo" : "undo") } },
        editable: () => o.editable ?? true,
        editNow: o.para ? { block: 1 } : null,
        draftNow: o.para?.typed ?? "",
        blockAt: () => ({ text: o.para?.text }),
        cellNow: o.cell ? { block: 2, row: 0, col: 0 } : null,
        cellDraftNow: o.cell?.typed ?? "",
        liveTable: () => ({}),
        editableCellText: () => o.cell?.text ?? null,
        cellUnsaved: (_at, was, now) => was !== now,
        boxStage: { cancel: () => did.push("no pause") },
        cellStage: { cancel: () => did.push("no pause") },
        edit: (v) => did.push(v === null && "box closed"),
        editCell: (v) => did.push(v === null && "cell closed"),
      };
      closureOf("DocumentEditor.tsx", "function undoRedo(redo: boolean): void {", "// ------", env, ["undoRedo"]).undoRedo(o.redo ?? false);
      return did;
    };
    assert.deepEqual(run({}), ["undo"]);
    assert.deepEqual(run({ redo: true }), ["redo"]);
    assert.deepEqual(run({ editable: false }), []);
    assert.deepEqual(run({ para: { text: "Same", typed: "Same" } }), ["no pause", "box closed", "undo"]);
    assert.deepEqual(run({ para: { text: "Same", typed: "Same and more" } }), ["undo"]);
    assert.deepEqual(run({ cell: { text: "4", typed: "4" } }), ["no pause", "cell closed", "undo"]);
    assert.deepEqual(run({ cell: { text: "4", typed: "5" } }), ["undo"]);
    assert.deepEqual(run({ cell: { text: null, typed: "5" } }), ["no pause", "cell closed", "undo"], "a cell the file cut is never written");
  });

  // The editors' own commits under the view's own Undo, with nothing standing in for when they say a draft is over.
  const tick = () => new Promise((r) => setTimeout(r, 0));
  /** Each of the engine's edits waits for its turn while `held`: a stage on its way for as long as the test says. */
  const gated = () => {
    const fake = fakeEngine(refuseZ9);
    const apply = fake.engine.applyOperationsDetailed;
    const gate = { held: false, waiting: [] };
    fake.engine.applyOperationsDetailed = async (...a) => {
      if (gate.held) await new Promise((r) => gate.waiting.push(r));
      return apply(...a);
    };
    /** The oldest one waiting goes through, and what follows from it runs. */
    gate.land = async () => {
      gate.waiting.shift()();
      await tick();
    };
    return { fake, gate };
  };

  /**
   * `SpreadsheetEditor`'s formula bar and cell editor: its commits, its flag, its pause and its read of a cell, on the
   * view. What a cell takes is named by the words typed. The redraw after an edit reads the cell again only when the
   * test calls `loadDraft`: until then the workbook is still being opened anew.
   */
  const sheetOf = async ({ rules = null } = {}) => {
    const { fake, gate } = gated();
    const v = await viewOf(fake);
    await put(v, "A1", "A2");
    const at = { r: 0, c: 0 };
    const features = rules ? [{ feature: "data_validation" }] : [];
    const env = {
      cd: new M.CellDraft(),
      props: { api: { stage: v.stage, asked: v.asked, refused: v.refused, busy: () => false, say: (t) => v.said.push(t), onFlush: (f) => v.env.flow.onFlush(f), draft: (on) => (v.env.draftOpen = on), view: () => ({ inspection: { capabilities: { features } } }) } },
      proj: { client: () => env.cl },
      cl: { call: async (what, _sheet, x) => (what === "xlsx.refused" ? rules(x[0].input) : { input: "" }) },
      commitChain: Idle.commitChain,
      idleStage: () => ({ poke: () => undefined, cancel: () => undefined }),
      untrack: (f) => f(),
      onCleanup: () => undefined,
      typable: () => true,
      tooled: () => true,
      sheet: () => ({ name: "S" }),
      active: () => 0,
      activeAt: () => at,
      latest: { cell: 0 },
      a1Of: (r, c) => `R${r}C${c}`,
      cellInput: (d) => d.input,
      cellInputOps: (_name, _at, text) => [setOp(text)],
      refusalText: (ref) => ref.message,
      setDraft: () => undefined,
      setInline: () => undefined,
      setKept: () => undefined,
      setInvalid: () => undefined,
      endCellFx: () => undefined,
      gridKeepsFocus: () => false,
    };
    const sheet = closureOfAll(
      "SpreadsheetEditor.tsx",
      [
        ["const landing = commitChain(", "/** The formula bar's text (and"],
        ["const drawDraft = () => {", "const [renaming, setRenaming]"],
        ["let reading: Promise<unknown> | null = null;", "/** Focus is in the grid, or on nothing"],
        ["function askAgain() {", "// Picked while the tools were away"],
        ["let commits: Promise<unknown> = Promise.resolve();", "/** A value chosen from the cell's list"],
        ["const commitBar = () => {", "/**\n   * Opens the inline editor on a cell"],
        ["function commitInline(): Promise<boolean> {", "/**\n   * Escape in the formula bar"],
        ["let stagedWhileOpen = false;", "// The page hidden: the cell's words"],
        ["const commitDraft = () =>", "/** Moves the selection by a step"],
      ],
      env,
      ["typeDraft", "commitBar", "commitInline", "commitAt", "loadDraft"],
    );
    const pick = (r) => ((at.r = r), sheet.loadDraft(r, 0));
    await pick(0);
    /** Words typed over the cell in its own editor, left open. */
    const typeInCell = (text) => {
      env.cd.start(at.r, at.c, text);
      sheet.typeDraft(text);
    };
    return { ...v, ...sheet, gate, pick, typeInCell, up: () => v.env.draftOpen };
  };

  test("Sheets: words entered from the bar are what Undo undoes, before the redraw has read the cell again and before they land", async () => {
    const v = await sheetOf();
    v.typeDraft("B1");
    assert.equal(v.up(), true);
    await v.commitBar();
    await tick();
    assert.deepEqual(v.applied(), ["A1", "A2", "B1"]);
    assert.equal(v.up(), false, "landed: no draft is left, whatever the redraw is still doing");
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1", "A2"]);
    await v.loadDraft(0, 0, true);
    assert.equal(v.up(), false);
    // At once after Enter, the edit still on its way.
    const w = await sheetOf();
    w.gate.held = true;
    w.typeDraft("B1");
    void w.commitBar();
    const undo = w.history(false);
    await tick();
    assert.equal(w.up(), true, "on its way: still a draft");
    w.gate.held = false;
    await w.gate.land();
    await undo;
    assert.deepEqual(w.applied(), ["A1", "A2"]);
  });

  test("Sheets: Undo pressed twice at once undoes the words and the edit before them, typed in the cell, in the bar or just entered", async () => {
    for (const [how, words] of [
      ["a cell's editor open", (v) => v.typeInCell("B1")],
      ["the bar", (v) => v.typeDraft("B1")],
      ["the bar, Enter pressed", (v) => (v.typeDraft("B1"), void v.commitBar())],
      ["a cell, Enter pressed", (v) => (v.typeInCell("B1"), void v.commitInline())],
    ]) {
      const v = await sheetOf();
      words(v);
      await Promise.all([v.history(false), v.history(false)]);
      assert.deepEqual(v.applied(), ["A1"], how);
      assert.equal(v.up(), false, how);
    }
  });

  test("Sheets: cells committed one after another are a draft until the last has landed, another cell picked meanwhile or not", async () => {
    const v = await sheetOf();
    v.gate.held = true;
    v.typeDraft("B1");
    void v.commitBar();
    await v.pick(1);
    assert.equal(v.up(), true, "the pick takes nothing back");
    v.typeDraft("B2");
    void v.commitBar();
    await tick();
    await v.gate.land();
    assert.deepEqual([v.applied(), v.up()], [["A1", "A2", "B1"], true], "the second still on its way");
    await v.gate.land();
    assert.deepEqual([v.applied(), v.up()], [["A1", "A2", "B1", "B2"], false]);
    // A value cleared or chosen from a list, never typed: a draft while it is on its way too.
    void v.commitAt(1, 0, "", true);
    assert.equal(v.up(), true);
    await tick();
    await v.gate.land();
    assert.equal(v.up(), false);
  });

  test("Sheets: a refused cell keeps its words in the bar, a draft Undo never goes past; one its list rule refuses leaves none", async () => {
    const v = await sheetOf();
    v.typeDraft("Z9");
    await v.commitBar();
    await tick();
    assert.equal(v.up(), true, "the words are in the bar still");
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1", "A2"]);
    const w = await sheetOf({ rules: () => ({ message: "Not in the list" }) });
    w.typeDraft("Plum");
    const entered = w.commitBar();
    // While the rule is still asked: the words were the last thing done, and refused, so nothing is undone.
    await Promise.all([w.history(false), entered]);
    assert.deepEqual([w.applied(), w.up(), w.said], [["A1", "A2"], false, ["Not in the list"]]);
    await w.history(false);
    assert.deepEqual(w.applied(), ["A1"], "nothing left in the bar: Undo is the edit before's");
  });

  test("Sheets: a cell still on its way as the next one's words are refused is not what Undo undoes (itm_01MAJQWZ 2)", async () => {
    const rules = (input) => (input === "Plum" ? { message: "Not in the list" } : null);
    for (const [how, bad, opts] of [
      ["refused by the engine", "Z9", {}],
      ["refused by its list rule", "Plum", { rules }],
    ])
      for (const entered of [false, true]) {
        const v = await sheetOf(opts);
        v.gate.held = true;
        v.typeInCell("B1");
        void v.commitInline();
        await v.pick(1);
        v.typeInCell(bad);
        if (entered) void v.commitInline();
        const undo = v.history(false);
        await tick();
        v.gate.held = false;
        await v.gate.land();
        await undo;
        assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "A2", "B1"], 0, 1], `${how}, ${entered ? "entered" : "still open"}`);
      }
    // The other way round: the first refused, the last one's words are staged, and are what Undo undoes.
    const w = await sheetOf();
    w.gate.held = true;
    w.typeInCell("Z9");
    void w.commitInline();
    await w.pick(1);
    w.typeInCell("B1");
    const undo = w.history(false);
    await tick();
    w.gate.held = false;
    await w.gate.land();
    await undo;
    assert.deepEqual([w.applied(), w.session.state.redo], [["A1", "A2"], 1]);
  });

  test("a refusal before Undo was asked holds nothing back: the words staged since are undone (itm_01MAJQWZ 2)", async () => {
    const v = await viewOf();
    await put(v, "A1", "Z9");
    v.refused();
    v.type("A2");
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1"]);
    assert.match(code("OfficeView.tsx"), /const api: OfficeEditorApi = \{[\s\S]*?\n    asked,\n    refused,\n/);
  });

  /** A sheet whose list rule answers when the test says: `answer(null)` takes the entry, a refusal does not. */
  const ruledSheet = async () => {
    const asked = [];
    const v = await sheetOf({ rules: () => new Promise((r) => asked.push(r)) });
    const enter = async (text, r) => {
      await v.pick(r);
      v.typeInCell(text);
      void v.commitInline();
      await tick();
    };
    const answer = async (ref) => {
      while (!asked.length) await tick();
      asked.shift()(ref);
      await tick();
    };
    return { ...v, enter, answer };
  };
  const no = { message: "Not in the list" };

  test("Sheets: a tool's edit asked after words their list rule then refuses is what one Undo undoes, whenever it lands (itm_01MAJWFH 2)", async () => {
    for (const how of ["landed before Undo", "on its way as Undo is pressed", "asked while Undo waits"]) {
      const v = await ruledSheet();
      await v.enter("Plum", 0);
      let undo;
      const bold = () => v.stage("Bold", [setOp("A3")]);
      if (how === "landed before Undo") {
        await bold();
        undo = v.history(false);
      } else if (how === "on its way as Undo is pressed") {
        v.gate.held = true;
        void bold();
        undo = v.history(false);
        await tick();
        v.gate.held = false;
        await v.gate.land();
      } else {
        undo = v.history(false);
        await tick();
        await bold();
      }
      assert.deepEqual(v.applied(), ["A1", "A2", "A3"], `${how}: neither run nor given up while the rule is asked`);
      await v.answer(no);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said], [["A1", "A2"], 1, ["Not in the list"]], how);
    }
    // Taken by its rule and refused by the engine after: entered before the tool all the same.
    const w = await ruledSheet();
    await w.enter("Z9", 0);
    const undo = w.history(false);
    await w.stage("Bold", [setOp("A3")]);
    await w.answer(null);
    await undo;
    assert.deepEqual([w.applied(), w.said.length], [["A1", "A2"], 1]);
  });

  test("Sheets: a tool's edit asked before the words is never what Undo undoes, though it lands after they are refused (itm_01MAJWFH 2)", async () => {
    for (const entered of [false, true]) {
      const v = await ruledSheet();
      v.gate.held = true;
      void v.stage("Bold", [setOp("A3")]);
      v.typeInCell("Plum");
      if (entered) void v.commitInline();
      const undo = v.history(false);
      await tick();
      await v.answer(no);
      assert.deepEqual([v.applied(), v.said.length], [["A1", "A2"], 1], "refused, the tool's edit still on its way");
      v.gate.held = false;
      await v.gate.land();
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo], [["A1", "A2", "A3"], 0], entered ? "entered" : "still open");
      await v.history(false);
      assert.deepEqual(v.applied(), ["A1", "A2"], "the next press is the tool's");
    }
  });

  test("Sheets: a cell entered before the refused one stays, though a tool's edit was asked after both and it landed last (itm_01MAJWFH 2)", async () => {
    const v = await ruledSheet();
    await v.enter("Fig", 0);
    await v.enter("Plum", 1);
    const undo = v.history(false);
    await v.stage("Bold", [setOp("A3")]);
    await v.answer(null);
    await v.answer(no);
    await undo;
    assert.deepEqual([v.applied(), v.session.state.redo], [["A1", "A2", "A3", "Fig"], 0], "the last step is Fig, from before the words refused");
  });

  test("Sheets: words that stage are what Undo undoes, a tool's edit refused or landed while their rule was asked (itm_01MAJWFH 2)", async () => {
    for (const [tool, left] of [
      ["Z9", ["A1", "A2"]],
      ["A3", ["A1", "A2", "A3"]],
    ]) {
      const v = await ruledSheet();
      await v.enter("Fig", 0);
      const undo = v.history(false);
      await v.stage("Bold", [setOp(tool)]);
      await v.answer(null);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo], [left, 1], tool);
    }
  });

  test("words refused with no mark of when are refused as they are said: an edit landing after stays, one asked after is undone (itm_01MAJWFH 2)", async () => {
    for (const [asked, left] of [
      ["before", ["A1", "A3"]],
      ["after", ["A1"]],
    ]) {
      const { fake, gate } = gated();
      const v = await viewOf(fake);
      await put(v, "A1");
      gate.held = true;
      if (asked === "before") void v.stage("Bold", [setOp("A3")]);
      v.env.draftOpen = true;
      v.env.flow.onFlush(async () => {
        if (!v.env.draftOpen) return;
        v.refused();
        v.env.draftOpen = false;
        if (asked === "after") void v.stage("Bold", [setOp("A3")]);
      });
      const undo = v.history(false);
      await tick();
      gate.held = false;
      await gate.land();
      await undo;
      assert.deepEqual(v.applied(), left, asked);
    }
  });

  test("an edit refused late never takes back what was refused after it: two on their way, the first refused, the second landing (itm_01MAKBJK 3)", async () => {
    const { fake, gate } = gated();
    const v = await viewOf(fake);
    await put(v, "A1");
    gate.held = true;
    void v.stage("Bold", [setOp("Z9")]);
    void v.stage("Bold", [setOp("A3")]);
    v.env.draftOpen = true;
    v.env.flow.onFlush(async () => {
      if (!v.env.draftOpen) return;
      v.refused();
      v.env.draftOpen = false;
    });
    const undo = v.history(false);
    await tick();
    gate.held = false;
    await gate.land();
    await undo;
    assert.deepEqual([v.applied(), v.session.state.redo], [["A1", "A3"], 0], "asked before the words refused last: not what Undo was pressed for");
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1"]);
  });

  /**
   * `DocumentEditor`'s own commits, tools and edits to a picture on the view. Its one paragraph, and its one cell, hold
   * what was last applied, and take words by their name; a tool's edit is `T1`.
   * `read(gone)` answers each read of the file from then on, its picture gone or there; an edit of `DEL` takes it away.
   *
   * `file`: the document's pictures before and after `DEL`, its picture at 2 picked, followed and let go of by the editor
   * itself; `redraw` draws the file as it is now. `drawing`: Replace waits for the drawing as the editor does, done as
   * `drawn` is called; else it is always done.
   */
  const pictureOn = async ({ file = null, drawing = false } = {}) => {
    const { fake, gate } = gated();
    const v = await viewOf(fake);
    await put(v, "A1");
    const reads = [];
    let answered = false;
    const env = {
      gone: false,
      pictureEdits: 0,
      pendingCommit: Promise.resolve(),
      picNow: null,
      /** Whether the picture an edit is for is still the one picked. */
      picked: false,
      samePicture: () => env.picked,
      clearPicture: () => (env.picked = false),
      focusLost: () => false,
      pagesOn: () => false,
      editable: () => true,
      untrack: (f) => f(),
      settledEdits: () => v.session.idle(),
      readyOnceSettled: async (ready, _may, settled) => ready() || (await settled(), ready()),
      docxPictureRefs: () => (answered ? Promise.resolve(new Map()) : new Promise((r) => reads.push(r))),
      pickMoved: () => false,
      pickBecame: new WeakMap(),
      markAllTwinned: () => undefined,
      pictureFollowed: () => (env.gone || v.applied().includes("DEL") ? null : { block: 1, imageIndex: 0 }),
      holdWhile: (p) => p,
      syncDraft: () => (v.env.draftOpen = env.commits.active()),
      DOCS_WORDS: { pictureChanged: "changed", pictureRetry: "retry", pictureViewOnly: "view only" },
      props: { placement: "side", api: { stage: v.stage, asked: v.asked, refused: v.refused, busy: () => v.env.inFlight > 0, mayEdit: () => true, say: (t) => v.said.push(t), session: v.session } },
      ...{ editNow: null, draftNow: "", cellNow: null, cellDraftNow: "", refusedDraft: null, leaving: null, captured: null, cellPlace: null, seekFrom: null },
      /** The paragraph and the cell are there; what a tool has to do. */
      there: true,
      toolOps: [setOp("T1")],
      text: () => v.applied().at(-1),
      blockAt: () => (env.there ? { block_index: 1, kind: "paragraph", text: env.text() } : undefined),
      rtlTables: () => new Set(),
      liveTable: () => ({}),
      liveDoc: () => ({ blocks: [{ block_index: 1 }], tables: [{ block_index: 1 }] }),
      editableCellText: () => (env.there ? env.text() : null),
      edit: (at, text = "") => Object.assign(env, { editNow: at, draftNow: text }),
      editCell: (at, text = "") => Object.assign(env, { cellNow: at, cellDraftNow: text }),
      paragraphTextOps: (_i, was, now) => (was === now ? [] : [setOp(now)]),
      ownFormat: () => null,
      tableCellOps: (_i, _r, _c, was, now) => (was === now ? [] : [setOp(now)]),
      writeCell: (_at, was, now) => ({ ops: env.tableCellOps(0, 0, 0, was, now), inPlace: null, left: null }),
      cellUnsaved: (_at, was, now) => was !== now,
      cellLeftAs: null,
      idleStage: (o) => ({ cancel: () => undefined, now: () => o.stage() }),
      keepDraft: () => undefined,
      keepCellDraft: () => undefined,
      whereNow: (e) => e,
      letGo: () => false,
      paragraphHeld: () => [],
      REDLINE_WORDS: { wordsMoved: "moved" },
      startEdit: () => undefined,
      startCellEdit: () => undefined,
      openCell: () => true,
      lockedAt: () => false,
      toolBlock: () => 1,
      insertAfter: () => 1,
      tableAt: () => ({ block: 1, row: 0, col: 0 }),
      tableShape: () => ({ rows: 1, cols: 1 }),
      cellAfterTableTool: () => null,
      TABLE_TOOLS: [{ id: "row-below", label: "Row below" }],
      sel: () => ({ block: 1, from: 0, to: 1 }),
      engineOf: () => new Map(),
      nextParagraphStyle: () => undefined,
      bidiAfter: () => false,
      findQuery: () => "x",
      replaceWith: () => "y",
      activeMatch: () => ({}),
      sameMatch: () => true,
      liveMatches: () => [{ block: 1, from: 0, editable: true }],
      drawnNow: async () => undefined,
      SESSION_MOST_OPS: 100,
      ...Object.fromEntries(["setTableAt", "setCurrent", "setSel", "setFindKept", "setFindLeft", "findStep"].map((k) => [k, () => undefined])),
      ...Object.fromEntries(["tableToolOps", "tableRowOps", "runFormatOps", "insertParagraphOps", "deleteParagraphOps"].map((k) => [k, () => env.toolOps])),
      replaceOps: () => ({ ops: env.toolOps, skipped: 0, left: 0 }),
    };
    env.commits = Idle.commitChain(() => env.syncDraft());
    v.env.flow.onFlush(() => env.pendingCommit);
    const fileNow = () => file[v.applied().includes("DEL") ? 1 : 0];
    if (file) {
      const read = env.docxPictureRefs;
      Object.assign(env, {
        pictureFollowed: O.pictureFollowed,
        docxPictureRefs: () => read().then(() => fileNow().pictures),
        docSeen: file[0],
        picNow: { block: 2, imageIndex: 0, part: "p.png", paraId: null, seen: file[0] },
        altNow: null,
        dragHeld: false,
        refocusPicture: false,
        pickPicture: (p) => (env.picNow = p),
        ...Object.fromEntries(["cancelResize", "setPicDrag", "dropAlt", "focusPaper", "focusPicture", "placeChrome"].map((k) => [k, () => undefined])),
      });
    }
    if (drawing) env.turn = 0;
    const { changePicture, ...own } = closureOfAll(
      "DocumentEditor.tsx",
      [
        ["function commitEdit(", "// Cmd/Ctrl+S, leaving the page"],
        ["const onEditKey = ", "const grow = "],
        ["function commitCell(", "onCleanup(props.api.onStageOpen"],
        ["async function moveCell(", "/**\n   * Where the caret goes in a cell a key moved to"],
        ["async function runFormat(", "async function format("],
        ["async function onParagraph(", "// On opening, the tools act on"],
        ["async function insertBlock(", "const insertTable = "],
        ["const asDrawn = ", "/** What a table tool stages for the cell"],
        ["async function tableTool(", "/**\n   * Puts the selection back on the formatted words"],
        ["async function deleteParagraph(", "// ----"],
        ["function replaceInTurn(", "/** Replace: the current match"],
        ["async function replaceCurrentNow(", "/**\n   * Replace all"],
        ["async function replaceEveryNow(", "// ----"],
        ["function changePicture(", "async function deletePicture("],
        ...(file
          ? [
              ["const samePicture = ", "export default function DocumentEditor("],
              ["function clearPicture(", "/**\n   * The picture let go by anything but Escape"],
              ["function pictureRedrawn(", "// Read only, Pages, Find or Link opened"],
            ]
          : []),
        ...(drawing ? [["let drawnFor: ", "// Keyed on memos of the view"]] : []),
      ],
      env,
      [...(file ? ["clearPicture", "pictureRedrawn"] : []), ...(drawing ? ["settle"] : []), "changePicture", "commitEdit", "commitCell", "onEditKey", "boxStage", "cellStage", "moveCell", "runFormat", "onParagraph", "insertParagraph", "insertBlock", "tableTool", "deleteParagraph", "replaceCurrentNow", "replaceEveryNow"],
    );
    return {
      ...v,
      ...own,
      docs: env,
      gate,
      /** Words typed in the paragraph's box, or the cell's, left open. */
      typeWords: (text) => env.edit({ block: 1 }, text),
      typeCell: (text) => env.editCell({ block: 1, row: 0, col: 0 }, text),
      /** Alt text finished: left by a press elsewhere, or (`held`) saved with its picture then let go. */
      alt: (cell, held = false) => changePicture(file ? env.picNow : { block: 1, imageIndex: 0, part: "p.png", paraId: null }, "Alt text", () => [setOp(cell)], held),
      redraw: () => {
        env.docSeen = fileNow();
        own.pictureRedrawn(env.docSeen.pictures);
      },
      drawn: () => own.settle(0, v.session.view.bytes),
      read: async (gone) => {
        env.gone = gone;
        await tick();
        answered = true;
        for (const r of reads.splice(0)) r(new Map());
        await tick();
      },
    };
  };

  test("Docs: a tool's edit asked after a picture's words is what one Undo undoes, the words refused before they are staged (itm_01MAKBJK 3)", async () => {
    for (const how of ["landed before Undo", "asked while Undo waits"]) {
      const v = await pictureOn();
      void v.alt("P1");
      await tick();
      let undo;
      if (how === "asked while Undo waits") undo = v.history(false);
      await v.stage("Bold", [setOp("A3")]);
      undo ??= v.history(false);
      await v.read(true);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said], [["A1"], 1, ["changed"]], how);
      assert.equal(v.env.draftOpen, false);
    }
  });

  test("Docs: an edit asked for while a picture is looked for has run before its words are staged, though the one ahead of it is refused (itm_01MAKBJK 1)", async () => {
    const v = await pictureOn();
    const words = v.alt("P1");
    await tick();
    v.gate.held = true;
    void v.stage("Bold", [setOp("Z9")]);
    await v.read(false);
    void v.stage("Delete paragraph", [setOp("DEL")]);
    await v.gate.land();
    v.gate.held = false;
    await v.gate.land();
    assert.equal(await words, false);
    assert.deepEqual([v.applied(), v.said.at(-1)], [["A1", "DEL"], "changed"], "never staged onto what stands there now");
  });

  test("Docs: a picture's words refused never undo the edit before them; taken, they are what Undo undoes (itm_01MAKBJK 3)", async () => {
    for (const [gone, cell, redo] of [
      [true, "P1", 0],
      [false, "Z9", 0],
      [false, "P1", 1],
    ]) {
      const v = await pictureOn();
      await v.stage("Bold", [setOp("A3")]);
      void v.alt(cell);
      const undo = v.history(false);
      await v.read(gone);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "A3"], redo, redo ? 0 : 1], `${cell}, ${gone}`);
      await v.history(false);
      assert.deepEqual(v.applied(), ["A1"], "the next press is the edit before's: nothing is left waiting");
    }
    // Let go on purpose while on its way: nothing said, nothing staged, and nothing left waiting.
    const v = await pictureOn();
    void v.alt("P1", true);
    const undo = v.history(false);
    await v.read(false);
    await undo;
    assert.deepEqual([v.applied(), v.said], [["A1"], []]);
    await v.history(false);
    assert.deepEqual(v.applied(), []);
  });

  /** What is on its way goes through, oldest first, and the file is read, its picture `gone` or there. */
  const goOn = async (v, gone) => {
    await tick();
    v.gate.held = false;
    await v.gate.land();
    await v.read(gone);
  };
  /** A picture's words asked for last: refused by the editor before they are staged, or by the engine. */
  const refusals = [
    ["the editor", "P1", true],
    ["the engine", "Z9", false],
  ];

  test("Docs: a picture's edit let go of on purpose refuses nothing: Undo undoes the words before it at the first press (itm_01MAKJ1H M2)", async () => {
    for (const [when, picked, onWait, onRead] of [
      ["before its turn", false],
      ["while an edit on its way is waited out", true, true],
      ["while the file is read", true, false, true],
    ]) {
      const v = await pictureOn();
      v.docs.picked = picked;
      if (onWait) v.docs.readyOnceSettled = async () => ((v.docs.picked = false), true);
      v.gate.held = true;
      v.typeWords("W1");
      void v.commitEdit();
      const edit = v.alt("P1", true);
      const undo = v.history(false);
      await tick();
      v.gate.held = false;
      await v.gate.land();
      if (onRead) v.docs.picked = false;
      await v.read(false);
      assert.equal(await edit, false, when);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said, v.env.draftOpen], [["A1"], 1, [], false], when);
    }
    // Not made though still wanted: refused, by the editor or the engine, and the words before it stay.
    for (const [by, cell, gone] of refusals) {
      const v = await pictureOn();
      v.docs.picked = true;
      v.gate.held = true;
      v.typeWords("W1");
      void v.commitEdit();
      void v.alt(cell, true);
      const undo = v.history(false);
      await goOn(v, gone);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "W1"], 0, 1], `refused by ${by}`);
      await v.history(false);
      assert.deepEqual(v.applied(), ["A1"], `refused by ${by}: the next press is theirs`);
    }
    // One that throws is refused too.
    const v = await pictureOn();
    v.docs.readyOnceSettled = () => Promise.reject(new Error("broke"));
    v.gate.held = true;
    v.typeWords("W1");
    void v.commitEdit();
    v.docs.picked = true;
    void v.alt("P1", true);
    const undo = v.history(false);
    await goOn(v, false);
    await undo;
    assert.deepEqual([v.applied(), v.session.state.redo], [["A1", "W1"], 0], "thrown");
  });

  /** A document's pictures, a paragraph each by its drawing's id (null: a paragraph of words), none with an id of its own. */
  const picturesAt = (hash, ...ids) => ({
    hash,
    pictures: new Map(ids.flatMap((id, block) => (id ? [[block, [{ imageIndex: 0, part: "p.png", drawingId: id }]]] : []))),
    blocks: ids.map((_, block_index) => ({ block_index, para_id: null })),
  });

  test("Docs: a picture that moves, or goes, with a paragraph's delete refuses the edit waiting on it: Undo leaves the delete (itm_01MAKNXE 1)", async () => {
    const before = picturesAt("h0", null, null, "8", "9");
    const files = { moved: picturesAt("h1", null, "8", "9"), gone: picturesAt("h1", null, "9"), "no telling which": picturesAt("h1", null, "8", "8") };
    /** Delete (or Save in the Alt text panel) pressed on the picture before the paragraph's delete lands, the page drawn again at each of the three waits. */
    const run = async (after, when, onDrawn = () => undefined) => {
      const v = await pictureOn({ file: [before, after] });
      v.docs.toolOps = [setOp("DEL")];
      v.gate.held = true;
      const draw = () => (v.redraw(), onDrawn(v));
      if (when === "before its turn") {
        v.typeWords("");
        v.onEditKey({ key: "Backspace", currentTarget: { value: "", selectionStart: 0 }, preventDefault: () => undefined });
        v.typeWords("W2");
        void v.commitEdit();
      } else void v.deleteParagraph();
      if (when === "while the delete is waited out") {
        const { settledEdits } = v.docs;
        v.docs.settledEdits = async () => (await settledEdits(), draw());
      }
      const edit = v.alt("P1", true);
      const undo = v.history(false);
      await tick();
      await v.gate.land();
      if (when !== "while the delete is waited out") draw();
      v.gate.held = false;
      if (when === "before its turn") await v.gate.land();
      await v.read(false);
      assert.equal(await edit, false, when);
      await undo;
      assert.equal(v.env.draftOpen, false, when);
      return v;
    };
    for (const [when, landed] of [
      ["before its turn", ["A1", "DEL", "W2"]],
      ["while the delete is waited out", ["A1", "DEL"]],
      ["while the file is read", ["A1", "DEL"]],
    ]) {
      for (const [what, after] of Object.entries(files)) {
        const v = await run(after, when);
        const say = `${what}, drawn ${when}`;
        assert.deepEqual([v.applied(), v.session.state.redo, v.said], [landed, 0, ["changed"]], say);
        assert.equal(v.docs.picNow?.block ?? null, what === "moved" ? 1 : null, `${say}: the pick`);
        await v.history(false);
        assert.deepEqual(v.applied(), landed.slice(0, -1), `${say}: the next press is the delete's`);
      }
      // Let go of on purpose once it has moved: nothing refused, and the first press is the delete's.
      for (const [how, away] of [
        ["Escape, or a press elsewhere", (v) => v.clearPicture()],
        ["another picture", (v) => (v.docs.picNow = { block: 2, imageIndex: 0, part: "p.png", paraId: null, seen: v.docs.docSeen })],
        ["Pages", (v) => (v.docs.pagesOn = () => true)],
        ["Compare", (v) => (v.docs.props.placement = "compare")],
      ]) {
        const v = await run(files.moved, when, away);
        assert.deepEqual([v.applied(), v.session.state.redo, v.said], [landed.slice(0, -1), 1, []], `${how}, ${when}`);
      }
    }
  });

  test("Docs: a second edit waiting on a picture the first found changed, not drawn again yet, is refused too: Undo leaves the edit between them (itm_01MAKTE3 2)", async () => {
    const files = [picturesAt("h0", null, null, "8", "9"), picturesAt("h1", null, "8", "9")];
    for (const [how, between, then, refused] of [
      ["one pick", () => undefined, () => undefined, true],
      ["drawn again between them, at its place", (v) => v.redraw(), () => undefined, true],
      ["let go of and picked again", () => undefined, (v) => {
        const s = v.docs.picNow;
        v.clearPicture();
        v.docs.picNow = { ...s };
      }, true],
      ["let go of on purpose", () => undefined, (v) => v.clearPicture(), false],
    ]) {
      const v = await pictureOn({ file: files });
      v.docs.toolOps = [setOp("DEL")];
      v.gate.held = true;
      void v.deleteParagraph();
      const first = v.alt("P1", true);
      v.typeWords("W2");
      void v.commitEdit();
      between(v);
      const second = v.alt("P2", true);
      then(v);
      const undo = v.history(false);
      await goOn(v, false);
      assert.deepEqual([await first, await second], [false, false], how);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said], refused ? [["A1", "DEL", "W2"], 0, ["changed", "changed"]] : [["A1", "DEL"], 1, []], how);
      assert.equal(v.docs.picNow, null, how);
    }
  });

  test("Docs: a commit waiting behind its box's pause-save is not what Undo undoes when a picture's words asked after it are refused (itm_01MAKBJK P2-1)", async () => {
    const boxes = [
      ["a paragraph", "W2", (v) => (v.typeWords("E1"), void v.boxStage.now(), v.typeWords("W2"), void v.commitEdit())],
      ["a paragraph, Enter", "W2", (v) => {
        v.docs.splitAt = (text) => ({ head: text, tail: "" });
        v.docs.toolOps = [];
        v.typeWords("E1");
        void v.boxStage.now();
        v.typeWords("W2");
        void v.commitEdit({ caret: 2 });
      }],
      ["a cell", "W2", (v) => (v.typeCell("E1"), void v.cellStage.now(), v.typeCell("W2"), v.commitCell())],
      ["a paragraph emptied and deleted", "T1", (v) => {
        v.typeWords("E1");
        void v.boxStage.now();
        v.onEditKey({ key: "Backspace", currentTarget: { value: "", selectionStart: 0 }, preventDefault: () => undefined });
      }],
    ];
    for (const [box, words, close] of boxes)
      for (const [by, cell, gone] of refusals) {
        const v = await pictureOn();
        v.gate.held = true;
        close(v);
        void v.alt(cell);
        const undo = v.history(false);
        await goOn(v, gone);
        await undo;
        assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "E1", words], 0, 1], `${box}, refused by ${by}`);
        await v.history(false);
        assert.deepEqual(v.applied(), ["A1", "E1"], `${box}: the next press is theirs`);
      }
  });

  /** Each tool that waits for the box's words: how it is pressed, and what closes with it. */
  const tools = [
    ["Insert a block", (v) => v.insertBlock("Table", () => v.docs.toolOps)],
    ["Insert a paragraph", (v) => v.insertParagraph()],
    ["a paragraph's look", (v) => v.onParagraph("Align", () => v.docs.toolOps)],
    ["a word's look", (v) => v.runFormat("Bold", {})],
    ["Replace", (v) => v.replaceCurrentNow()],
    ["Replace all", (v) => v.replaceEveryNow()],
    ["a table tool", (v) => v.tableTool("row-below"), "cell"],
    ["Tab in the last cell", (v) => v.moveCell("append"), "cell"],
  ];
  const typed = (v, text, where) => (where === "cell" ? v.typeCell(text) : v.typeWords(text));

  test("Docs: a tool waiting for the box's words is not what Undo undoes when a picture's words asked after it are refused (itm_01MAKBJK P2-1)", async () => {
    for (const [tool, press, where] of tools)
      for (const [by, cell, gone] of refusals) {
        const v = await pictureOn();
        v.gate.held = true;
        typed(v, "W1", where);
        void press(v);
        void v.alt(cell);
        const undo = v.history(false);
        await goOn(v, gone);
        await undo;
        assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "W1", "T1"], 0, 1], `${tool}, refused by ${by}`);
      }
    // Delete drops what its paragraph's box holds, and waits for the pause-save alone.
    const v = await pictureOn();
    v.gate.held = true;
    v.typeWords("E1");
    void v.boxStage.now();
    v.typeWords("W2");
    void v.deleteParagraph();
    void v.alt("P1");
    const undo = v.history(false);
    await goOn(v, true);
    await undo;
    assert.deepEqual([v.applied(), v.session.state.redo], [["A1", "E1", "T1"], 0]);
  });

  test("Docs: a tool pressed before a picture's edits runs before them, so the last of them is what Undo undoes at the first press (itm_01MAKJ1H M3)", async () => {
    for (const [tool, press, where] of tools) {
      const v = await pictureOn();
      v.gate.held = true;
      typed(v, "W1", where);
      void press(v);
      void v.alt("Z9");
      const last = v.alt("P2");
      const undo = v.history(false);
      await goOn(v, false);
      assert.equal(await last, true, tool);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "W1", "T1"], 1, 1], tool);
      await v.history(true);
      assert.deepEqual(v.applied(), ["A1", "W1", "T1", "P2"], `${tool}: in the order asked`);
    }
  });

  /** The two Replaces, pressed. */
  const replaces = [
    ["Replace", (v) => v.replaceCurrentNow()],
    ["Replace all", (v) => v.replaceEveryNow()],
  ];

  test("Docs: a Replace waiting for the drawing keeps its turn: a picture's edits asked after it wait for it, and the last of them is what Undo undoes (itm_01MAKNXE 2)", async () => {
    for (const [tool, press] of replaces) {
      const v = await pictureOn({ drawing: true });
      v.gate.held = true;
      v.typeWords("W1");
      const pressed = press(v);
      void v.alt("Z9");
      const last = v.alt("P2");
      const undo = v.history(false);
      await goOn(v, false);
      // Long enough for a picture's edit to be looked for, staged and answered, were it let past.
      for (let k = 0; k < 30; k++) await tick();
      assert.deepEqual([v.applied(), v.said, v.env.draftOpen], [["A1", "W1"], [], true], `${tool}: not drawn yet, nothing after it runs`);
      v.drawn();
      await pressed;
      assert.equal(await last, true, tool);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "W1", "T1"], 1, 1], tool);
      await v.history(true);
      assert.deepEqual(v.applied(), ["A1", "W1", "T1", "P2"], `${tool}: in the order asked`);

      // Pressed alone: it is on its way, so an Undo pressed meanwhile waits for it, and undoes it.
      const alone = await pictureOn({ drawing: true });
      void press(alone);
      const its = alone.history(false);
      await tick();
      assert.deepEqual([alone.applied(), alone.env.draftOpen], [["A1"], true], tool);
      alone.drawn();
      await its;
      assert.deepEqual([alone.applied(), alone.session.state.redo], [["A1"], 1], `${tool}: never the edit before it`);

      // Nothing to write, or no match left: its number is never refused, and what waits behind it goes on.
      for (const none of [{ toolOps: [] }, { sameMatch: () => false, replaceOps: () => ({ ops: [], skipped: 1, left: 0 }) }]) {
        const w = await pictureOn({ drawing: true });
        Object.assign(w.docs, none);
        w.gate.held = true;
        w.typeWords("W1");
        void press(w);
        const back = w.history(false);
        await goOn(w, false);
        w.drawn();
        await back;
        assert.deepEqual([w.applied(), w.session.state.redo, w.said], [["A1"], 1, []], `${tool}: Undo is still the words'`);
        assert.equal(await w.alt("P2"), true, tool);
      }
    }
  });

  /** Saves and the close guard as the editor and the view have them: what each save stored is in `saved`. */
  const savedBy = (v) => {
    const saved = [];
    Object.assign(v.docs, { commitEdit: v.commitEdit, commitCell: v.commitCell, onCleanup: () => undefined });
    v.docs.props.api.onFlush = (fn) => v.env.flow.onFlush(fn);
    closureOf("DocumentEditor.tsx", "onCleanup(\n    props.api.onFlush(", "// ----", v.docs, []);
    v.env.flow.host.saveNow = async (s) => {
      saved.push(v.applied());
      return (await s.save({ save: async () => ({ version: "rev_4", sha256: "cd".repeat(32) }) }, { name: "a", mediaType: "b", expectHead: null })).ok;
    };
    return saved;
  };

  test("Docs: an open box's pause-save takes its turn behind a Replace or a picture's edit still waiting; Save and closing wait for both (itm_01MAKTE3 1)", async () => {
    const waiting = [
      ...replaces.map(([name, press]) => [name, press, ["T1"], (v) => v.drawn()]),
      ["a picture's edit", (v) => v.alt("P1"), ["P1"], (v) => v.read(false)],
      ["a picture's edit the engine refuses", (v) => v.alt("Z9"), [], (v) => v.read(false)],
    ];
    const boxes = [
      ["a paragraph", (v, text) => v.typeWords(text), (v) => v.boxStage.now(), "paragraphTextOps"],
      ["a cell", (v, text) => v.typeCell(text), (v) => v.cellStage.now(), "tableCellOps"],
    ];
    const leaves = [
      ["Save", (v) => v.env.flow.flush()],
      ["closing", (v) => v.env.flow.guard()],
    ];
    for (const [first, press, its, go] of waiting)
      for (const [box, type, pause, opsOf] of boxes)
        for (const more of [null, "W2"])
          for (const [how, leave] of leaves) {
            const say = `${first}, then ${box}${more ? " typed in again" : ""}, ${how}`;
            const v = await pictureOn({ drawing: true });
            const saved = savedBy(v);
            /** What each edit of the box was made against. */
            const against = [];
            const ops = v.docs[opsOf];
            v.docs[opsOf] = (...a) => {
              const made = ops(...a);
              if (made.length) made[0].was = a.find((x) => typeof x === "string");
              return made;
            };
            const { stage } = v.docs.props.api;
            v.docs.props.api.stage = (label, list, at) => (list[0]?.was && against.push(list[0].was), stage(label, list, at));
            void press(v);
            type(v, "E1");
            void pause(v);
            if (more) type(v, more);
            assert.equal(v.env.draftOpen, true, `${say}: on its way, so leaving asks`);
            let left = false;
            const leaving = leave(v).then((ok) => ((left = true), ok));
            for (let k = 0; k < 30; k++) await tick();
            assert.deepEqual([v.applied(), saved, left], [["A1"], [], false], `${say}: nothing passes it, and it is waited for`);
            await go(v);
            assert.equal(await leaving, true, say);
            const all = ["A1", ...its, "E1", ...(more ? [more] : [])];
            assert.deepEqual([v.applied(), saved], [all, [all]], `${say}: in the order asked, each once, all of it saved`);
            assert.deepEqual(against, all.slice(its.length, all.length - 1), `${say}: against the words its turn finds`);
            for (let k = 0; k < 5; k++) await tick();
            assert.deepEqual([v.applied(), v.env.draftOpen], [all, false], `${say}: nothing lands after`);
          }
  });

  test("Docs: a pause-save waiting its turn is numbered at the pause: a picture's words refused after it leave it, and Undo with none refused is its own (itm_01MAKTE3 1)", async () => {
    for (const [name, press] of replaces)
      for (const [box, type, pause] of [
        ["a paragraph", (v) => v.typeWords("E1"), (v) => v.boxStage.now()],
        ["a cell", (v) => v.typeCell("E1"), (v) => v.cellStage.now()],
      ])
        for (const refused of [true, false]) {
          const v = await pictureOn({ drawing: true });
          void press(v);
          type(v);
          void pause(v);
          if (refused) void v.alt("Z9");
          const undo = v.history(false);
          await tick();
          v.drawn();
          await v.read(false);
          await undo;
          const say = `${name}, ${box}`;
          assert.deepEqual([v.applied(), v.session.state.redo], refused ? [["A1", "T1", "E1"], 0] : [["A1", "T1"], 1], say);
        }
    // On its way it is a draft, so leaving asks and a flush waits.
    for (const pause of [(v) => (v.typeWords("E1"), v.boxStage.now()), (v) => (v.typeCell("E1"), v.cellStage.now())]) {
      const v = await pictureOn();
      const paused = pause(v);
      assert.equal(v.env.draftOpen, true);
      await paused;
      assert.deepEqual([v.applied(), v.env.draftOpen], [["A1", "E1"], false]);
    }
    // Its paragraph or cell gone by its turn: nothing written over another, nothing refused by the box still open.
    for (const [type, pause] of [
      [(v) => v.typeWords("E1"), (v) => v.boxStage.now()],
      [(v) => v.typeCell("E1"), (v) => v.cellStage.now()],
    ]) {
      const v = await pictureOn({ drawing: true });
      let refusals = 0;
      v.docs.props.api.refused = () => refusals++;
      void replaces[0][1](v);
      type(v);
      const paused = pause(v);
      v.docs.there = false;
      v.drawn();
      await paused;
      assert.deepEqual([v.applied(), refusals], [["A1", "T1"], 0]);
    }
  });

  test("Docs: Undo while a Replace with nothing to write waits for the drawing undoes the edit before it at the first press (itm_01MAKTE3 3)", async () => {
    const nothing = [
      ["the words already", { toolOps: [] }],
      ["no match left", { sameMatch: () => false, liveMatches: () => [], replaceOps: () => ({ ops: [], skipped: 0, left: 0 }) }],
      ["a match kept as it is", { liveMatches: () => [{ block: 1, from: 0, editable: false }], replaceOps: () => ({ ops: [], skipped: 1, left: 0 }) }],
    ];
    /** An edit in, then the Replace pressed with no words landing beside it. */
    const pressed = async (press, none, before = () => undefined) => {
      const v = await pictureOn({ drawing: true });
      Object.assign(v.docs, none);
      await put(v, "A2");
      await before(v);
      void press(v);
      return v;
    };
    const drawnAfter = async (v, ...running) => {
      await tick();
      assert.deepEqual([v.applied(), v.env.draftOpen], [["A1", "A2"], true], "it waits its turn");
      v.drawn();
      await Promise.all(running);
    };
    for (const [name, press] of replaces)
      for (const [what, none] of nothing) {
        const say = `${name}, ${what}`;
        const v = await pressed(press, none);
        await drawnAfter(v, v.history(false));
        assert.deepEqual([v.applied(), v.session.state.redo, v.said, v.env.draftOpen], [["A1"], 1, [], false], say);

        const twice = await pressed(press, none);
        await drawnAfter(twice, twice.history(false), twice.history(false));
        assert.deepEqual([twice.applied(), twice.session.state.redo], [[], 2], `${say}: pressed twice, one edit each`);

        // Something refused, and said, before it was pressed holds nothing back.
        const after = await pressed(press, none, async (w) => {
          await w.read(false);
          assert.equal(await w.alt("Z9"), false);
        });
        await drawnAfter(after, after.history(false));
        assert.deepEqual([after.applied(), after.session.state.redo], [["A1"], 1], `${say}: after an earlier refusal`);

        // A picture's edit asked after it and refused is what Undo was pressed for.
        const refused = await pressed(press, none);
        void refused.alt("Z9");
        const undo = refused.history(false);
        await drawnAfter(refused);
        await refused.read(false);
        await undo;
        assert.deepEqual([refused.applied(), refused.session.state.redo], [["A1", "A2"], 0], `${say}: beside a refusal`);

        // Save waits for it all the same.
        const w = await pressed(press, none);
        const saved = savedBy(w);
        const save = w.env.flow.flush();
        await tick();
        assert.deepEqual(saved, [], say);
        await drawnAfter(w, save);
        assert.deepEqual(saved, [["A1", "A2"]], say);
      }
  });

  test("Docs: whatever is asked while other edits are on their way lands in the order asked, and one Undo is the last one's (itm_01MAKNXE 2)", async () => {
    let seed = 20261224;
    const random = (n) => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return Math.floor((seed / 2 ** 32) * n);
    };
    const kinds = {
      words: (v, cell) => (v.typeWords(cell), void v.commitEdit()),
      cell: (v, cell) => (v.typeCell(cell), v.commitCell()),
      picture: (v, cell) => void v.alt(cell),
      insert: (v, cell) => void v.insertBlock("Table", () => [setOp(cell)]),
      look: (v, cell) => void v.onParagraph("Align", () => [setOp(cell)]),
      Replace: (v, cell) => ((v.docs.one = cell), void v.replaceCurrentNow()),
      "Replace all": (v, cell) => ((v.docs.every = cell), void v.replaceEveryNow()),
    };
    for (let round = 0; round < 80; round++) {
      const v = await pictureOn({ drawing: true });
      // Replace all alone says how many edits there is room for.
      v.docs.replaceOps = (_m, _b, _t, _w, room) => ({ ops: [setOp(room === undefined ? v.docs.one : v.docs.every)], skipped: 0, left: 0 });
      v.gate.held = true;
      const left = Object.keys(kinds);
      const asked = [];
      for (let k = 2 + random(5); k > 0; k--) {
        // Words or a picture's edit first: with none on their way Undo runs at once.
        const kind = left[random(asked.length ? left.length : 3)];
        // One Replace of a kind at a time, as the editor has it.
        if (kind.startsWith("Replace")) left.splice(left.indexOf(kind), 1);
        const cell = random(4) === 0 ? "Z9" : `${kind[0].toUpperCase()}${asked.length + 2}`;
        asked.push([kind, cell]);
        kinds[kind](v, cell);
      }
      let done = false;
      const undo = v.history(false).then(() => (done = true));
      for (let k = 0; !done && k < 400; k++) {
        const next = random(3);
        if (next === 0) v.drawn();
        else if (next === 1) await v.read(false);
        else if (v.gate.waiting.length) await v.gate.land();
        await tick();
      }
      const say = `${round}: ${JSON.stringify(asked)}`;
      assert.ok(done, say);
      await undo;
      const landed = asked.map(([, cell]) => cell).filter((cell) => cell !== "Z9");
      const last = asked.at(-1)[1] !== "Z9";
      assert.deepEqual([v.applied(), v.session.state.redo], [["A1", ...(last ? landed.slice(0, -1) : landed)], last ? 1 : 0], say);
    }
  });

  test("Docs: a tool refused is known to be asked after the words it closed: Undo leaves them; words refused leave the tool its Undo (itm_01MAKBJK P2-1)", async () => {
    for (const [tool, press, where] of tools) {
      const v = await pictureOn();
      v.docs.toolOps = [setOp("Z9")];
      v.gate.held = true;
      typed(v, "W1", where);
      void press(v);
      // Undo waits for a draft still on its way after the tool's: a second box's, with nothing new in it.
      const before = v.docs.pendingCommit;
      v.docs.pendingCommit = v.docs.commits.after(before, () => tick());
      const undo = v.history(false);
      await goOn(v, false);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo, v.said.length], [["A1", "W1"], 0, 1], `${tool} refused`);
    }
    const v = await pictureOn();
    v.gate.held = true;
    v.typeWords("Z9");
    const pressed = v.insertBlock("Table", () => v.docs.toolOps);
    await goOn(v, false);
    await pressed;
    await v.history(false);
    assert.deepEqual([v.applied(), v.session.state.redo], [["A1"], 1], "the words refused, the tool's edit in");
  });

  test("Docs: a box closed with nothing new, or a tool with nothing to do, refuses nothing: Undo still undoes the words before it (itm_01MAKBJK P2-1)", async () => {
    const v = await pictureOn();
    v.gate.held = true;
    v.typeWords("E1");
    void v.boxStage.now();
    void v.commitEdit();
    const undo = v.history(false);
    await goOn(v, false);
    await undo;
    assert.deepEqual([v.applied(), v.session.state.redo], [["A1"], 1], "the pause-save held them all");
    for (const [tool, press, where] of tools) {
      const w = await pictureOn();
      w.docs.toolOps = [];
      w.gate.held = true;
      typed(w, "W1", where);
      void press(w);
      const back = w.history(false);
      await goOn(w, false);
      await back;
      assert.deepEqual([w.applied(), w.session.state.redo], [["A1"], 1], tool);
    }
  });

  test("Docs: words whose paragraph or cell has gone as their turn comes are refused, never taken for the edit before them (itm_01MAKBJK P2-1)", async () => {
    for (const [box, close] of [
      ["a paragraph", (v) => (v.typeWords("E1"), void v.boxStage.now(), v.typeWords("W2"), void v.commitEdit())],
      ["a cell", (v) => (v.typeCell("E1"), void v.cellStage.now(), v.typeCell("W2"), v.commitCell())],
      ["Backspace", (v) => {
        v.typeWords("E1");
        void v.boxStage.now();
        v.onEditKey({ key: "Backspace", currentTarget: { value: "", selectionStart: 0 }, preventDefault: () => undefined });
      }],
    ]) {
      const v = await pictureOn();
      v.gate.held = true;
      close(v);
      // The pause-save is with the engine; the commit behind it still waits.
      await tick();
      v.docs.there = false;
      const undo = v.history(false);
      await goOn(v, false);
      await undo;
      assert.deepEqual([v.applied(), v.session.state.redo], [["A1", "E1"], 0], box);
    }
  });

  test("words let go without a word (nothing staged, nothing refused) undo nothing", async () => {
    const v = await viewOf();
    await put(v, "A1");
    v.env.draftOpen = true;
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1"]);
    // An edit numbered as it was asked for that comes to be staged with nothing to write is no such words: Undo is the last edit's.
    for (const [at, left] of [[undefined, ["A1"]], [v.asked(), []]]) {
      const off = v.env.flow.onFlush(async () => assert.equal(await v.stage("Replace", [], at), false));
      v.env.draftOpen = true;
      await v.history(false);
      off();
      assert.deepEqual(v.applied(), left);
    }
    assert.deepEqual(v.said, []);
  });

  test("Sheets: Undo while a list rule is still asked waits for the value, and undoes it", async () => {
    let answer;
    const v = await sheetOf({ rules: () => new Promise((r) => (answer = r)) });
    v.typeInCell("Fig");
    void v.commitInline();
    await v.pick(1);
    const undo = v.history(false);
    await tick();
    await tick();
    assert.deepEqual(v.applied(), ["A1", "A2"], "neither run nor given up");
    answer(null);
    await undo;
    assert.deepEqual([v.applied(), v.session.state.redo], [["A1", "A2"], 1], "Fig staged, then undone");
  });

  /** `PresentationEditor`'s text box on the view: its commit, its pause-save, Escape and its shape's Delete. */
  const PAUSE = 20;
  const deckOf = async ({ many = false } = {}) => {
    const v = await viewOf();
    await put(v, "A1", "A2");
    const shape = () => ({ text: v.applied().at(-1), shape_id: 7, shape_index: 0 });
    const pauses = { n: 0 };
    const env = {
      props: { api: { busy: () => false, draft: (on) => (v.env.draftOpen = on), takeBack: v.takeBack } },
      stage: v.stage,
      commitChain: Idle.commitChain,
      idleStage: (o) => rooted(() => Idle.idleStage({ ...o, ms: PAUSE, stage: () => (pauses.n++, o.stage()) })).out,
      untrack: (f) => f(),
      editingNow: false,
      draftNow: "",
      notesDraft: null,
      formatting: 0,
      setEditing: () => undefined,
      slide: () => ({ slide_id: 1, slide_index: 0 }),
      slides: () => [],
      freshSlide: () => ({ slide_id: 1, slide_index: 0 }),
      sel: () => ({}),
      selShape: shape,
      resolveRef: shape,
      editorText: (t) => t,
      shapeKey: () => "k",
      pendingKeyOf: () => "k",
      pending: () => ({}),
      heldLook: () => undefined,
      shapeById: (id) => id,
      textCommitOps: (_i, _id, _shape, _was, after) => [setOp(after)],
      multi: () => many,
      picked: () => [{ deletable: true, shape: shape() }],
      can: () => true,
      setSel: () => undefined,
      rootEl: null,
      deleteShapeOps: () => [setOp(env.gone)],
      deleteShapesOps: () => [setOp(env.gone)],
      gone: "D1",
    };
    const box = closureOfAll(
      "PresentationEditor.tsx",
      [
        ["let commitRun: Promise<void> = Promise.resolve();", "/** Of a style, the parts a shape takes"],
        ["const boxStage = idleStage({", "/** The same for speaker notes being typed"],
        ["const deleteMany = () => {", "/** Duplicates the slide at"],
      ],
      env,
      ["commit", "dropEdit", "syncDraft", "boxStage", "deleteShape"],
    );
    v.env.flow.onFlush(() => box.commit());
    const type = (text) => {
      env.editingNow = true;
      env.draftNow = text;
      box.syncDraft();
      box.boxStage.poke();
    };
    return { v, env, box, type, pauses };
  };

  test("Slides: a shape deleted with its text box still open leaves no draft, so the first Undo is the delete's or, refused, the edit before's (itm_01MAJQWZ 1)", async () => {
    for (const many of [false, true]) {
      const { v, env, box, type, pauses } = await deckOf({ many });
      type("B1");
      box.deleteShape();
      assert.deepEqual([env.editingNow, v.env.draftOpen], [false, false], "closed, and the view told");
      await tick();
      assert.deepEqual(v.applied(), ["A1", "A2", "D1"]);
      await new Promise((r) => setTimeout(r, PAUSE * 4));
      assert.deepEqual([v.applied(), pauses.n], [["A1", "A2", "D1"], 0], "its words are never saved after it");
      await v.history(false);
      assert.deepEqual(v.applied(), ["A1", "A2"]);
      // Refused (a connector holds it): the box is closed all the same, and Undo is not swallowed.
      env.gone = "Z9";
      type("B2");
      box.deleteShape();
      await tick();
      assert.equal(v.said.length, 1);
      await v.history(false);
      assert.deepEqual(v.applied(), ["A1"]);
    }
  });

  test("Slides: Escape drops a text box's words, so the first Undo after it is the edit before's, and their pause-save never comes", async () => {
    const { v, box, type, pauses } = await deckOf();
    type("B1");
    assert.equal(v.env.draftOpen, true);
    box.dropEdit();
    assert.equal(v.env.draftOpen, false);
    await v.history(false);
    assert.deepEqual(v.applied(), ["A1"], "the first Undo");
    await new Promise((r) => setTimeout(r, PAUSE * 4));
    assert.deepEqual([v.applied(), pauses.n, v.session.state.redo], [["A1"], 0, 1], "nothing staged after it, and Redo still there");
    // The pause still saves a box left open.
    type("B2");
    await new Promise((r) => setTimeout(r, PAUSE * 4));
    assert.deepEqual([v.applied(), v.env.draftOpen], [["A1", "B2"], false]);
    assert.match(code("PresentationEditor.tsx"), /if \(e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*dropEdit\(\);\s*refocus\(\);/);
  });
});
