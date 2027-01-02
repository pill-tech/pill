// [Pill PDF Engine · Phase 1] with no page: the engine's worker client (typed refusals, a trap or a stuck call ending
// the worker and starting a fresh one), the journal (keyed by the exact bytes, bounded, quota-safe), the edit session
// (every view made from the base, redactions held back until Save, undo, redo, save, conflict, crash and restore), the
// editor's model (page space, staged marks and fields, page orders, Compare's lines), and the read path never loading
// the engine. Then, when the prebuilt `pill-pdf-wasm` is in the tree, the real engine end to end as the editor stages.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { samplePdf } from "./pdf-fixtures.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const PDFDIR = resolve(APP, "src/deliverables/pdf");

const [C, S, M, H, E] = await loadMany(["deliverables/pdf/pdfClient", "deliverables/pdf/pdfEditSession", "deliverables/pdf/pdfEditModel", "deliverables/hostContext", "deliverables/pdf/pdfEditController"]);

const code = (rel) =>
  asEnglish(readFileSync(resolve(APP, "src/deliverables", rel), "utf8"), { tr: "" })
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

// ------------------------------------------------------------------------------------------------- fakes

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
    getItem: (k) => {
      if (broken) throw new Error("blocked");
      return m.get(k) ?? null;
    },
    setItem: (k, v) => {
      if (broken) throw new Error("blocked");
      if (v.length > quota) throw Object.assign(new Error("QuotaExceededError"), { name: "QuotaExceededError" });
      m.set(k, v);
    },
    removeItem: (k) => m.delete(k),
  };
}

const KEY = { deliverableId: "del_pdf", baseRevisionId: "rev_2", baseSha256: "cd".repeat(32) };
const enc = (v) => new TextEncoder().encode(JSON.stringify(v));
const dec = (b) => JSON.parse(new TextDecoder().decode(b));

/** An engine whose "PDF" is the JSON list of op names applied: enough to see what a session sends, keeps and saves. */
function fakeEngine({ refuse = () => null, crashTimes = 0, level = "editable", code: roCode, Refusal = C.PdfRefusal, crashOn = () => false } = {}) {
  let crashes = crashTimes;
  const engine = {
    calls: [],
    inspected: 0,
    async inspect(bytes) {
      engine.inspected += 1;
      const list = dec(bytes);
      return { engine_version: "t", page_count: 1 + list.filter((o) => o === "insert_blank").length, pages: [], form_fields: [], annotations: [{ id: "7 0", page: 0, subtype: "Square", rect: [1, 1, 9, 9], editable: true }], encrypted: false, signed: false, capabilities: level === "editable" ? { level } : { level, code: roCode, reason: "Read-only here" } };
    },
    async apply(bytes, ops, date) {
      engine.calls.push({ ops: ops.map((o) => o.op), date });
      if (crashes > 0) {
        crashes -= 1;
        throw new C.PdfEngineCrashedError();
      }
      if (crashOn(ops)) throw new C.PdfEngineCrashedError();
      const r = refuse(ops);
      if (r) throw new Refusal(r);
      const list = [...dec(bytes), ...ops.map((o) => o.op)];
      return { bytes: enc(list), mode: "incremental", page_count: 1 + list.filter((o) => o === "insert_blank").length, applied: ops.length };
    },
  };
  return engine;
}

const sink = (fail = null) => {
  const saved = [];
  return {
    saved,
    async save(blob, info) {
      if (fail === "conflict") throw new H.DeliverableSaveConflict();
      if (fail) throw new Error(fail);
      saved.push({ list: dec(new Uint8Array(await blob.arrayBuffer())), info });
      return { version: `rev_${saved.length + 2}` };
    },
  };
};
const INFO = { name: "contract.pdf", mediaType: "application/pdf", expectHead: "rev_2", expectSha256: null };
const open = async (engine = fakeEngine(), storage = memoryStorage(), base = []) => {
  const journal = new S.PdfJournal(KEY, storage);
  const r = await S.PdfEditSession.open(enc(base), engine, journal);
  return { ...r, engine, storage, journal };
};

// ------------------------------------------------------------------------------------------------- client

describe("PdfEngineClient", () => {
  test("typed calls, bytes copied before they cross, ops sent as JSON with the session's date", async () => {
    const w = fakeWorker((m) => ({ ok: true, result: m.method === "apply_pdf_ops" ? { bytes: new Uint8Array([9]), page_count: 1 } : { page_count: 2 } }));
    const c = new C.PdfEngineClient(() => w);
    const mine = new Uint8Array([1, 2, 3]);
    assert.equal((await c.inspect(mine)).page_count, 2);
    assert.deepEqual([...mine], [1, 2, 3], "the caller's bytes stay usable");
    assert.notEqual(w.sent[0].msg.args[0], mine);
    await c.apply(mine, [{ op: "rotate", pages: [0], degrees: 90 }], "2026-12-18T10:00:00Z");
    assert.deepEqual(JSON.parse(w.sent[1].msg.args[1]), { ops: [{ op: "rotate", pages: [0], degrees: 90 }], date: "2026-12-18T10:00:00Z" });
    assert.equal(w.sent[1].transfer.length, 1);
  });

  test("a refusal is a PdfRefusal with its code and op; nothing crashes", async () => {
    const w = fakeWorker(() => ({ ok: false, error: { code: "readonly", op_index: 2, message: "signed" } }));
    const c = new C.PdfEngineClient(() => w);
    const e = await c.apply(new Uint8Array(1), []).catch((x) => x);
    assert.ok(C.isPdfRefusal(e));
    assert.equal(e.code, "readonly");
    assert.equal(e.opIndex, 2);
    assert.equal(w.terminated, false);
  });

  test("a trap ends the worker, fails what waited, and the next call starts a fresh one", async () => {
    const made = [];
    const c = new C.PdfEngineClient(() => {
      const nth = made.length;
      let calls = 0;
      const w = fakeWorker(() => (nth === 0 ? (calls++ === 0 ? { ok: true, result: "v" } : "crash") : { ok: true, result: "again" }));
      made.push(w);
      return w;
    });
    assert.equal(await c.engineVersion(), "v");
    const e = await c.engineVersion().catch((x) => x);
    assert.ok(C.isPdfCrash(e));
    assert.equal(made[0].terminated, true);
    assert.equal(await c.engineVersion(), "again");
    assert.equal(made.length, 2);
    assert.equal(c.respawns, 1);
  });

  test("a trap on the very first call is a crash (tried again), not a failed start", async () => {
    const made = [];
    const c = new C.PdfEngineClient(() => {
      const w = fakeWorker(() => (made.length === 1 ? "crash" : { ok: true, result: "again" }));
      made.push(w);
      return w;
    });
    const e = await c.engineVersion().catch((x) => x);
    assert.ok(C.isPdfCrash(e), String(e?.message));
    assert.notEqual(e.message, C.PDF_ENGINE_WORDS.unavailable);
    assert.equal(await c.engineVersion(), "again");
    const ctl = code("pdf/pdfEditController.ts");
    assert.match(ctl, /PdfEditSession\.open\(bytes, engineOf\(\), journal\)\.catch\([\s\S]*?isPdfCrash\(e\)[\s\S]*?PdfEditSession\.open\(/, "Edit opens once more after a crash");
  });

  test("a call with no answer in time is a crash; a module that never loads pauses new starts", async () => {
    let now = 0;
    const c = new C.PdfEngineClient(() => fakeWorker(() => null), 10, () => now);
    const e = await c.engineVersion().catch((x) => x);
    assert.ok(C.isPdfCrash(e));
    assert.equal(e.message, C.PDF_ENGINE_WORDS.noAnswer);
    let n = 0;
    const d = new C.PdfEngineClient(() => {
      n++;
      const w = fakeWorker(() => null);
      queueMicrotask(() => w.onerror?.({ message: "404" }));
      return w;
    }, 1000, () => now);
    for (let i = 0; i < C.PDF_MOST_FAILED_STARTS; i++) await d.engineVersion().catch(() => null);
    const paused = await d.engineVersion().catch((x) => x);
    assert.equal(paused.message, C.PDF_ENGINE_WORDS.unavailable);
    assert.equal(n, C.PDF_MOST_FAILED_STARTS, "no worker started during the pause");
    now += C.PDF_RETRY_PAUSE_MS + 1;
    await d.engineVersion().catch(() => null);
    assert.equal(n, C.PDF_MOST_FAILED_STARTS + 1);
  });
});

// ------------------------------------------------------------------------------------------------- journal

describe("PdfJournal", () => {
  test("keyed by the exact bytes; malformed entries dropped; quota and blocked storage never throw", () => {
    const st = memoryStorage();
    const j = new S.PdfJournal(KEY, st);
    assert.equal(j.save([{ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] }]), true);
    assert.equal(new S.PdfJournal(KEY, st).load().length, 1);
    assert.equal(new S.PdfJournal({ ...KEY, baseSha256: "ef".repeat(32) }, st).load().length, 0, "other bytes: nothing");
    st.setItem(S.pdfJournalKey(KEY), "{not json");
    assert.deepEqual(j.load(), []);
    assert.equal(st.m.has(S.pdfJournalKey(KEY)), false);
    assert.equal(new S.PdfJournal(KEY, memoryStorage({ quota: 10 })).save([{ label: "x", ops: [{ op: "rotate", pages: [0], degrees: 90 }] }]), false);
    const blocked = new S.PdfJournal(KEY, memoryStorage({ broken: true }));
    assert.equal(blocked.save([{ label: "x", ops: [{ op: "rotate", pages: [0], degrees: 90 }] }]), false);
    assert.deepEqual(blocked.load(), []);
    assert.ok(S.pdfJournalKey(KEY).startsWith("pill.pdf.journal:"), "never an Office journal's key");
  });
});

// ------------------------------------------------------------------------------------------------- session

describe("PdfEditSession", () => {
  test("every view is made from the base with every staged op; undo and redo rebuild", async () => {
    const { session: s, engine } = await open();
    assert.equal((await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] })).ok, true);
    assert.equal((await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [0, 0], to: [9, 9] }] })).ok, true);
    assert.deepEqual(dec(s.view.bytes), ["rect", "arrow"]);
    assert.deepEqual(engine.calls.map((c) => c.ops), [["rect"], ["rect", "arrow"]], "the base each time, never an earlier view");
    assert.equal(new Set(engine.calls.map((c) => c.date)).size, 1, "one date for the session");
    await s.undo();
    assert.deepEqual(dec(s.view.bytes), ["rect"]);
    assert.equal(s.state.redo, 1);
    await s.redo();
    assert.deepEqual(dec(s.view.bytes), ["rect", "arrow"]);
    await s.undo();
    await s.undo();
    assert.deepEqual(dec(s.view.bytes), [], "nothing staged: the base itself");
    assert.equal(s.dirty, false);
  });

  test("redactions are held back from the view and from every autosave; Apply redactions writes them from the base", async () => {
    const { session: s, engine } = await open();
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    await s.stage({ label: "Redact", ops: [{ op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20]] }] }] });
    assert.deepEqual(dec(s.view.bytes), ["rect"], "the view never shows the removal before it is applied");
    assert.equal(s.state.redactions, 1);
    const k = sink();
    const r = await s.save(k, INFO);
    assert.equal(r.ok, true);
    assert.deepEqual(k.saved[0].list, ["rect"], "an autosave never burns a staged redaction");
    assert.equal(s.dirty, false, "nothing else to autosave");
    assert.equal(s.state.redactions, 1, "the redaction still waits, staged");
    assert.equal((await s.save(k, INFO)).version, null, "a second autosave stores nothing: the redaction alone is no change");
    assert.equal(k.saved.length, 1);
    const a = await s.applyRedactions(k, { ...INFO, expectHead: "rev_3" });
    assert.equal(a.ok, true);
    assert.deepEqual(k.saved[1].list, ["rect", "redact"]);
    assert.deepEqual(engine.calls.at(-1).ops, ["rect", "redact"], "written from the base with every op");
    assert.equal(s.dirty, false);
    assert.equal(s.state.redactions, 0);
    assert.deepEqual(dec(s.baseBytes), ["rect", "redact"], "what was applied is the new base");
    assert.deepEqual([s.state.staged, s.state.redo], [0, 0], "nothing before the removal can be undone into a later save");
  });

  test("staged redactions can be removed alone: every other edit, and its undo, stays", async () => {
    const { session: s } = await open();
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    await s.stage({ label: "Redact", ops: [{ op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20]] }] }] });
    await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [0, 0], to: [9, 9] }] });
    await s.dropRedactions();
    assert.equal(s.state.redactions, 0);
    assert.equal(s.state.staged, 2, "the redaction's own step goes");
    assert.deepEqual(dec(s.view.bytes), ["rect", "arrow"]);
    await s.undo();
    assert.deepEqual(dec(s.view.bytes), ["rect"]);
  });

  test("undo and redo walk back past an autosave; the state they leave is unsaved and saved in turn", async () => {
    const { session: s } = await open();
    const k = sink();
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [0, 0], to: [9, 9] }] });
    assert.equal((await s.save(k, INFO)).ok, true);
    assert.deepEqual(k.saved[0].list, ["rect", "arrow"]);
    assert.equal(s.dirty, false);
    assert.deepEqual([s.state.staged, s.state.redo], [2, 0], "the history stays whole across a save");
    await s.undo();
    assert.deepEqual(dec(s.view.bytes), ["rect"]);
    assert.equal(s.dirty, true, "an undo past the save is an edit to save");
    assert.equal(s.state.unsaved, true);
    assert.equal((await s.save(k, INFO)).ok, true);
    assert.deepEqual(k.saved[1].list, ["rect"], "the undone state is what is stored");
    await s.redo();
    assert.equal(s.dirty, true);
    await s.undo();
    assert.equal(s.dirty, false, "back to what was stored last: nothing to save");
    await s.undo();
    assert.equal(s.dirty, true);
    assert.equal((await s.save(k, INFO)).ok, true);
    assert.deepEqual(k.saved[2].list, [], "every edit undone: the bytes opened, stored again");
    assert.deepEqual(dec(s.baseBytes), [], "the base is the revision opened, never chained on a save");
  });

  test("an autosave uploads outside the queue: edits go on while it lands, and stay unsaved after it", async () => {
    const { session: s } = await open();
    let release;
    const gate = new Promise((r) => (release = r));
    const uploads = [];
    const slow = {
      async save(blob) {
        uploads.push(dec(new Uint8Array(await blob.arrayBuffer())));
        await gate;
        return { version: "rev_3", sha256: "ab".repeat(32) };
      },
    };
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    const saving = s.save(slow, INFO);
    // The upload waits; staging an edit and undoing never wait for it.
    const staged = await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [0, 0], to: [9, 9] }] });
    assert.equal(staged.ok, true);
    assert.deepEqual(dec(s.view.bytes), ["rect", "arrow"]);
    release();
    const r = await saving;
    assert.deepEqual(r, { ok: true, version: "rev_3", sha256: "ab".repeat(32) }, "the revision and its bytes, for the surface to take in place");
    assert.deepEqual(uploads[0], ["rect"], "the snapshot taken when it started");
    assert.equal(s.dirty, true, "the edit made while it landed waits for the next save");
    assert.deepEqual(dec(s.lastSaved), ["rect"]);
  });

  test("a long saved session folds down to the saved bytes, so one save's limits never stop the person", async () => {
    const { session: s } = await open();
    const k = sink();
    for (let i = 0; i < S.PDF_MOST_STEPS / 2; i++) await s.stage({ label: "Turn", ops: [{ op: "rotate", pages: [0], degrees: 90 }] });
    assert.equal((await s.save(k, INFO)).ok, true);
    assert.equal(await s.compact(), true);
    assert.deepEqual([s.state.staged, s.dirty], [0, false]);
    assert.equal(dec(s.baseBytes).length, S.PDF_MOST_STEPS / 2, "the saved bytes are the base");
    assert.equal((await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] })).ok, true);
    assert.equal(await s.compact(), false, "never while an edit waits");
  });

  test("a download of this version carries the redactions the view leaves out, or nothing", async () => {
    const { session: s, engine } = await open();
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    assert.deepEqual(dec(await s.exportBytes()), ["rect"], "nothing held back: the view itself");
    await s.stage({ label: "Redact", ops: [{ op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20]] }] }] });
    assert.deepEqual(dec(s.view.bytes), ["rect"]);
    assert.deepEqual(dec(await s.exportBytes()), ["rect", "redact"], "built from the base with every op, as Save builds it");
    assert.deepEqual(engine.calls.at(-1).ops, ["rect", "redact"]);
    assert.equal(s.dirty, true, "a download saves nothing");
    const { session: t } = await open(fakeEngine({ refuse: (ops) => (ops.some((o) => o.op === "redact") ? { code: "op_failed", message: "no" } : null) }));
    await t.stage({ label: "Redact", ops: [{ op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20]] }] }] });
    await assert.rejects(t.exportBytes(), (e) => C.isPdfRefusal(e), "never the unredacted view instead");
    const ctl = code("pdf/pdfEditController.ts");
    assert.match(ctl, /const downloadMine = async[\s\S]*?await s\.exportWith\(/);
    assert.doesNotMatch(ctl.slice(ctl.indexOf("const downloadMine")), /^[^\n]*s\.view\.bytes/m);
  });

  test("a refusal stages nothing and says why; a crash is tried once more", async () => {
    const { session: s } = await open(fakeEngine({ refuse: (ops) => (ops.some((o) => o.op === "crop") ? { code: "invalid", message: "no such page" } : null) }));
    const r = await s.stage({ label: "Crop", ops: [{ op: "crop", page: 9, rect: [0, 0, 1, 1] }] });
    assert.equal(r.ok, false);
    assert.match(r.message, /no such page/);
    assert.equal(s.dirty, false);
    const { session: t, engine } = await open(fakeEngine({ crashTimes: 1 }));
    assert.equal((await t.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] })).ok, true);
    assert.equal(engine.calls.length, 2);
  });

  test("a read-only PDF (signed, encrypted) stages nothing and never restores a journal", async () => {
    const st = memoryStorage();
    new S.PdfJournal(KEY, st).save([{ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] }]);
    const { session: s, restored, engine } = await open(fakeEngine({ level: "readonly", code: "signed" }), st);
    assert.equal(restored, 0);
    assert.equal(s.editable, false);
    const r = await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    assert.equal(r.ok, false);
    assert.equal(engine.calls.length, 0);
  });

  test("journaled steps come back on opening; a refusal drops them; a crash holds them for Try again", async () => {
    const st = memoryStorage();
    const steps = [{ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] }];
    new S.PdfJournal(KEY, st).save(steps);
    const a = await open(fakeEngine(), st);
    assert.equal(a.restored, 1);
    assert.deepEqual(dec(a.session.view.bytes), ["rect"]);
    const b = await open(fakeEngine({ refuse: () => ({ code: "invalid", message: "gone" }) }), st);
    assert.equal(b.restored, 0);
    assert.equal(st.m.size, 0, "a refusal drops the journal");
    new S.PdfJournal(KEY, st).save(steps);
    const c = await open(fakeEngine({ crashTimes: 5 }), st);
    assert.equal(c.session.state.held, true);
    assert.equal((await c.session.stage({ label: "x", ops: [{ op: "rotate", pages: [0], degrees: 90 }] })).ok, false, "nothing else while held");
    assert.equal(st.m.size, 1, "kept");
  });

  test("save: conflict keeps every step; a failure keeps them; success clears the journal", async () => {
    const st = memoryStorage();
    const { session: s } = await open(fakeEngine(), st);
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    const c = await s.save(sink("conflict"), INFO);
    assert.deepEqual([c.ok, c.conflict, c.message], [false, true, S.PDF_SESSION_WORDS.conflict]);
    assert.equal(s.dirty, true);
    const f = await s.save(sink("network"), INFO);
    assert.deepEqual([f.ok, f.conflict], [false, false]);
    assert.equal(st.m.size, 1);
    const k = sink();
    const ok = await s.save(k, INFO);
    assert.equal(ok.ok, true);
    assert.equal(ok.version, "rev_3");
    assert.equal(s.dirty, false);
    assert.equal(k.saved[0].info.expectHead, "rev_2", "the compare-and-swap names the revision the edits were made on");
    assert.equal(st.m.size, 0);
  });

  test("bounded: past the most steps or ops, it says so and stages nothing", async () => {
    const { session: s } = await open();
    const many = Array.from({ length: S.PDF_MOST_OPS + 1 }, () => ({ op: "rotate", pages: [0], degrees: 90 }));
    const r = await s.stage({ label: "x", ops: many });
    assert.deepEqual(r, { ok: false, message: S.PDF_SESSION_WORDS.tooMany });
  });

  test("Discard edits drops what wasn't stored: the file stands as the last save left it", async () => {
    const { session: s } = await open();
    const k = sink();
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    await s.save(k, INFO);
    await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [0, 0], to: [9, 9] }] });
    await s.discard();
    assert.equal(s.dirty, false);
    assert.deepEqual(dec(s.view.bytes), ["rect"], "the saved edit stays");
    assert.deepEqual(dec(s.baseBytes), ["rect"]);
  });

  test("the controller saves by itself: 700ms after the last edit, one at a time, no Save tool, Retry on a failure", () => {
    const c = code("pdf/pdfEditController.ts");
    assert.match(c, /import \{ AUTOSAVE_MS, keptWords, type SaveState, type SaveStateDetail \} from "\.\.\/adapterContract";/);
    assert.match(c, /function schedule\(ms = AUTOSAVE_MS\)/);
    assert.doesNotMatch(c, /OfficeSaveFlow/, "its own flow: no Office save flow");
    // Editing never waits on a background save: only a conflict, held edits, or redactions being applied hold it.
    assert.match(c, /const canEdit = \(\) => active\(\) && editable\(\) && offered\(\) && !applying\(\) && !conflict\(\) && !\(state\(\)\?\.held \?\? false\);/);
    assert.match(c, /const busy = \(\) => inFlight\(\) > 0 \|\| applying\(\);/);
    // A failure stops the loop: said with `failed: true`, nothing scheduled again until the next edit or Retry.
    assert.match(c, /report\("unsaved", \{ message: r\.message, failed: true, pendingEdits: pendingOf\(s\.state\) \}\)/);
    assert.match(c, /!s\.dirty \|\| inConflict \|\| failure \|\|/);
    // What the guards read is held plainly: a signal just written reads its old value until the flush.
    assert.doesNotMatch(c, /untrack\((?:conflict|saveError)\)/);
    assert.equal((c.match(/setConflict\(/g) ?? []).length, 1, "every conflict change goes through markConflict");
    assert.equal((c.match(/setSaveError\(/g) ?? []).length, 1, "every failure change goes through markSaveError");
    // Every report after a save carries the revision it made and its bytes' sha256: the surface takes it in place.
    assert.match(c, /const detail = r\.version !== null \|\| r\.sha256 !== null \? \{ version: r\.version, sha256: r\.sha256 \} : \{\};/);
    assert.match(c, /report\("unsaved", \{ \.\.\.detail, pendingEdits: pendingOf\(st\) \}\);/);
    assert.match(c, /report\("saved", detail\);/);
    // Leaving the page saves what waits.
    assert.match(c, /addEventListener\("visibilitychange", away\)/);
    assert.match(c, /addEventListener\("pagehide", flushHidden\)/);
    // Redactions: applied only on purpose, asked first; leaving with some staged asks to apply or remove them.
    assert.match(c, /const applyRedactions = async[\s\S]*?confirmDiscard\(host, PDF_EDIT_WORDS\.redactAsk\(marks\)\)[\s\S]*?applyNow\(s\)/);
    assert.match(c, /const settleRedactions = async[\s\S]*?redactAsk\(marks\)[\s\S]*?redactDropAsk\(marks\)[\s\S]*?dropRedactions\(\)/);
    const bar = code("pdf/PdfEditToolbar.tsx");
    assert.match(bar, /class="pdfe-chip pdfe-apply-redactions"[\s\S]*?onClick=\{\(\) => void c\.applyRedactions\(\)\}/);
    assert.match(bar, /<Show when=\{!c\.conflict\(\) && c\.saveError\(\)\}>[\s\S]*?onClick=\{\(\) => void c\.retry\(\)\}>\s*\{PDF_EDIT_WORDS\.retry\}/);
    // Step 4 (#43660 P2-2): Apply redactions stays in the sub-bar under every tool while areas are staged, out of
    // Redact's own options; P2-3: staged redactions are said with every save word, so leaving the page asks.
    assert.match(bar, /const showSub = \(\) => !!sel\(\) \|\| \(c\.tool\(\) !== "select" && c\.tool\(\) !== "form"\) \|\| staged\(\) > 0;/);
    assert.match(bar, /<Show when=\{staged\(\) > 0\}>\s*<div class="pdfe-seg pdfe-apply-seg">/);
    assert.match(c, /const staged = !detail\?\.reset && \(live\?\.state\.redactions \?\? 0\) > 0;\s*const said = staged \? \{ \.\.\.detail, stagedRedactions: true \} : detail;/);
    // Words in an open box are in no save yet: said as unsaved in the place of "saved", and flagged with every other word.
    assert.match(c, /if \(!draftOpen \|\| s === "readonly"\) return props\.onSaveStateChange\(s, said\);/);
    assert.match(c, /if \(s === "saved"\) props\.onSaveStateChange\("unsaved", \{ pendingEdits: 0, \.\.\.rest, openDraft: true \}\);\s*else props\.onSaveStateChange\(s, \{ \.\.\.rest, openDraft: true \}\);/);
    // An editor's word is its own: a viewer's hook would say "saved" over edits that wait each time readOnly is read.
    assert.doesNotMatch(code("adapters/PdfAdapter.tsx"), /useViewerSaveState/);
    // A typed box is written once, never by an attribute set again as the page is drawn at another scale.
    const overlay = code("pdf/PdfPageOverlay.tsx");
    assert.doesNotMatch(overlay, /value=\{t\.text\}/);
    assert.match(overlay, /el\.value = t\.text;/);
    // M2: a failed save offers Retry, never a dead-end Dismiss.
    assert.doesNotMatch(bar, /dismissSaveError/);
    // Its words never fold away: a pill on a tone step, drawn at every width and at a phone's foot.
    const pcss = readFileSync(resolve(APP, "src/deliverables/pdf/pdf-editor.css"), "utf8");
    assert.match(pcss, /\.pdfe-chip\.pdfe-apply-redactions\{[^}]*border-radius:var\(--u-r-pill,999px\);background-color:var\(--u-control\)/);
    assert.match(pcss, /\.pdfe-sub \.pdfe-seg \.pdfe-chip\.pdfe-apply-redactions>\.pdfe-tool-word,\.dlv-bottom \.pdfe-bar \.pdfe-seg \.pdfe-chip\.pdfe-apply-redactions>\.pdfe-tool-word\{position:static;/);
    // A conflict and held edits keep their Discard edits.
    assert.equal([...bar.matchAll(/\{PDF_EDIT_WORDS\.discard\}/g)].length, 2);
    // The view keeps its document when the surface takes the save's revision in place.
    const adapter = code("adapters/PdfAdapter.tsx");
    assert.match(adapter, /const own = untrack\(doc\) && untrack\(editBytes\) \? edit\.ownBytes\(untrack\(\(\) => props\.revision\)\) : null;\s*if \(url && own\) \{\s*if \(editDrawn\) letGoBase\(null\);\s*opened = untrack\(shownView\);/);
  });
});

// ------------------------------------------------------------------------------------------------- model

describe("pdfEditModel", () => {
  test("page space from the drawn page, rectangles ordered and clamped, tiny drags ignored", () => {
    assert.deepEqual(M.toPoint(150, 300, 1.5), [100, 200]);
    assert.deepEqual(M.rectBetween([50, 80], [10, 10], { width: 40, height: 100 }), [10, 10, 40, 80]);
    assert.equal(M.tooSmall([0, 0, 3, 30]), true);
    assert.deepEqual(M.shifted([10, 10, 20, 20], [100, -50], { width: 50, height: 50 }), [40, 0, 50, 10]);
    assert.deepEqual(M.boxStyle([61.2, 79.2, 306, 158.4], { width: 612, height: 792 }), { left: "10%", top: "10%", width: "40%", height: "10%" });
  });

  test("a text choice's line boxes merge per line, in page space", () => {
    const rects = M.selectionRects(
      [
        { left: 110, top: 210, right: 150, bottom: 222 },
        { left: 151, top: 210, right: 200, bottom: 222 },
        { left: 110, top: 230, right: 180, bottom: 242 },
      ],
      { left: 100, top: 200 },
      2,
    );
    assert.deepEqual(rects, [
      [5, 5, 50, 11],
      [5, 15, 40, 21],
    ]);
  });

  test("a field's name in words: its own, sentence case, an initialism and another script left as they are", () => {
    for (const [name, said] of [
      ["company", "Company"],
      ["person.address.postal_code", "Postal code"],
      ["dateOfBirth", "Date of birth"],
      ["companyVAT", "Company VAT"],
      ["TAX_ID", "TAX ID"],
      ["Company Name", "Company Name"],
      ["e-mail", "E-mail"],
      ["form1[0].#subform[0].total_due[0]", "Total due"],
      ["会社名", "会社名"],
      ["اسم_الشركة", "اسم الشركة"],
      ["a.", "A."],
      ["", ""],
    ])
      assert.equal(M.fieldLabel(name), said, name);
  });

  test("staged ops: deleted marks go, moved marks move, fields show staged values", () => {
    const annots = [
      { id: "1 0", page: 0, subtype: "Square", rect: [0, 0, 1, 1], editable: true },
      { id: "2 0", page: 0, subtype: "Ink", rect: [0, 0, 1, 1], editable: true },
    ];
    const after = M.marksAfter(annots, [
      { op: "delete_annots", items: [{ page: 0, id: "1 0" }] },
      { op: "move_annot", page: 0, id: "2 0", rect: [5, 5, 6, 6] },
    ]);
    assert.deepEqual(after.map((a) => [a.id, a.rect]), [["2 0", [5, 5, 6, 6]]]);
    const fields = [
      { name: "name", type: "text", value: "", widgets: [{ page: 0, rect: [0, 0, 1, 1] }] },
      { name: "agree", type: "checkbox", value: "Off", widgets: [{ page: 0, rect: [0, 0, 1, 1] }] },
      { name: "sig", type: "signature", widgets: [{ page: 0, rect: [0, 0, 1, 1] }] },
    ];
    const v = M.fieldValues(fields, [{ op: "set_field", name: "name", value: "Ada" }]);
    assert.equal(v.get("name"), "Ada");
    assert.equal(v.get("agree"), false);
    assert.deepEqual(fields.filter(M.fillable).map((f) => f.name), ["name", "agree"]);
    assert.equal(M.movable({ subtype: "Highlight" }), false);
    assert.equal(M.movable({ subtype: "Stamp" }), true);
    for (const op of [{ op: "rotate", pages: [0], degrees: 90 }, { op: "crop", page: 0, rect: [0, 0, 9, 9] }, { op: "uncrop", pages: [0] }, { op: "set_pages", order: [1, 0] }, { op: "insert_blank", at: 0 }])
      assert.equal(M.changesPages([op]), true, `${op.op} moves the file's own marks and fields`);
    assert.equal(M.changesPages([{ op: "rect", page: 0, rect: [0, 0, 9, 9] }]), false);
  });

  test("redaction previews follow later page ops; a later turn or crop hides them, counted", () => {
    const red = { op: "redact", areas: [{ page: 1, rects: [[1, 2, 3, 4]] }, { page: 0, rects: [[5, 6, 7, 8]] }] };
    assert.deepEqual(M.redactionPreview([red], 1), { rects: [[1, 2, 3, 4]], hidden: 0 });
    // Page 1 deleted: the box on page 2 is now on page 1; nothing on the page that moved up's old place.
    assert.deepEqual(M.redactionPreview([red, { op: "set_pages", order: [1] }], 0), { rects: [[1, 2, 3, 4]], hidden: 0 });
    // Repeated: both copies show it. Moved: it moves with its page.
    const rep = [red, { op: "set_pages", order: [0, 1, 1] }];
    assert.deepEqual([1, 2].map((p) => M.redactionPreview(rep, p).rects), [[[1, 2, 3, 4]], [[1, 2, 3, 4]]]);
    assert.deepEqual(M.redactionPreview([red, { op: "set_pages", order: [1, 0] }], 0).rects, [[1, 2, 3, 4]]);
    // An insert before shifts it.
    assert.deepEqual(M.redactionPreview([red, { op: "insert_blank", at: 0, count: 2 }], 3).rects, [[1, 2, 3, 4]]);
    // Turned or cropped after: hidden, counted; boxes drawn after a turn are drawn.
    assert.deepEqual(M.redactionPreview([red, { op: "rotate", pages: [1], degrees: 90 }], 1), { rects: [], hidden: 1 });
    assert.deepEqual(M.redactionPreview([red, { op: "crop", page: 0, rect: [0, 0, 9, 9] }], 1), { rects: [[1, 2, 3, 4]], hidden: 1 });
    assert.deepEqual(M.redactionPreview([{ op: "rotate", pages: [1], degrees: 90 }, red], 1), { rects: [[1, 2, 3, 4]], hidden: 0 });
  });

  test("a PDF sheet is the kit's own sheet drag: pulled down by its grab or head it goes, a short pull springs back, and nothing else in it pulls", async () => {
    const [Sh] = await loadMany(["deliverables/pdf/pdfSheet"]);
    // A stand-in for an element: `closest` answers for the selectors it is said to match.
    const node = (...is) => ({ closest: (sel) => (sel.split(",").some((p) => is.includes(p.trim())) ? {} : null) });
    const HEAD = ".pdfe-dialog-head";
    assert.equal(Sh.pdfSheetIgnores(node(".pdfe-grab"), HEAD, true), false, "the grab bar pulls");
    assert.equal(Sh.pdfSheetIgnores(node(HEAD), HEAD, true), false, "the head pulls");
    assert.equal(Sh.pdfSheetIgnores(node(HEAD, "button"), HEAD, true), true, "a control in the head is pressed, never pulled");
    assert.equal(Sh.pdfSheetIgnores(node(HEAD, '[role="tab"]'), HEAD, true), true, "Draw and Type are pressed");
    assert.equal(Sh.pdfSheetIgnores(node(".pdfe-pad"), HEAD, true), true, "the pad draws a signature, never pulls");
    assert.equal(Sh.pdfSheetIgnores(node(".pdfe-grab"), HEAD, false), true, "not a sheet now (a wide screen): nothing pulls");
    assert.equal(Sh.pdfSheetIgnores(null, HEAD, true), true);

    // Driven as a finger drives it, through the kit's drag on a stand-in sheet: a long pull from the grab closes it once
    // it has left; a short one springs back; a pull on the pad does nothing.
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const sheetRig = () => {
      const on = new Map();
      const props = new Map();
      const sheet = {
        dataset: {},
        style: { setProperty: (n, v) => props.set(n, v), removeProperty: (n) => props.delete(n), props },
        addEventListener: (t, fn) => on.set(t, fn),
        removeEventListener: (t) => on.delete(t),
        getBoundingClientRect: () => ({ top: 444, height: 400 }),
        querySelector: (sel) => (sel === ".pdfe-grab" ? { getClientRects: () => ({ length: 1 }) } : null),
        closest: () => null,
      };
      let closed = 0;
      const stop = Sh.pullToClose(sheet, HEAD, () => closed++);
      const drag = async (target, ys) => {
        const ev = (type, y) => {
          const t = { clientX: 100, clientY: y, identifier: 0 };
          on.get(type)?.({ type, touches: type === "touchend" ? [] : [t], changedTouches: [t], target, cancelable: true, preventDefault() {} });
        };
        ev("touchstart", ys[0]);
        for (const y of ys.slice(1)) {
          await sleep(30);
          ev("touchmove", y);
        }
        ev("touchend", ys.at(-1));
        await sleep(400);
      };
      return { sheet, props, stop, drag, get closed() { return closed; } };
    };
    const a = sheetRig();
    await a.drag(node(".pdfe-grab"), [450, 500, 560, 640]);
    assert.equal(a.closed, 1, "pulled 190px of 400 from its grab: it goes");
    a.stop();
    const b = sheetRig();
    await b.drag(node(HEAD), [450, 462, 474, 486]);
    assert.equal(b.closed, 0, "a short, slow pull springs back");
    assert.equal(b.props.has("translate"), false, "and lets go of all it put on the sheet");
    await b.drag(node(".pdfe-pad"), [450, 560, 680, 800]);
    assert.equal(b.closed, 0, "a stroke on the pad is the pad's");
    b.stop();
    // Both sheets are wired by it, and no other pull of their own is left.
    for (const f of ["pdf/PdfSignaturePad.tsx", "pdf/PdfPageOrganizer.tsx"]) assert.match(code(f), /pullToClose\(/, f);
    assert.doesNotMatch(code("pdf/pdfSheet.ts"), /addEventListener\("pointer/, "the kit's touch drag, not a pointer drag of its own");
    const css = readFileSync(resolve(PDFDIR, "pdf-editor.css"), "utf8");
    assert.match(css, /-webkit-tap-highlight-color:transparent/);
    assert.match(css, /\.pdfe-tool:active:not\(:disabled\)/, "a press answers");
    assert.match(css, /\.pdfe-thumbs\{[^}]*overscroll-behavior:contain/);
    assert.match(css, /\.pdfe-dialog\{overscroll-behavior:contain\}/);
    assert.match(css, /padding-bottom:max\(16px,var\(--u-safe-b/, "the phone sheet clears the home bar");
  });

  test("page orders: move, delete (never the last page), repeat", () => {
    assert.deepEqual(M.movedOrder(4, 0, 2), [1, 2, 0, 3]);
    assert.deepEqual(M.movedOrder(3, 2, 1), [0, 2, 1]);
    assert.deepEqual(M.deletedOrder(3, 1), [0, 2]);
    assert.equal(M.deletedOrder(1, 0), null);
    assert.deepEqual(M.duplicatedOrder(3, 1), [0, 1, 1, 2]);
    assert.equal(M.isIdentity([0, 1, 2]), true);
  });

  test("Compare: added pages, text changes with their words, each pointing at its page", () => {
    const changes = M.pdfCompareChanges({
      pages_before: 2,
      pages_after: 3,
      pages: [
        { before: 0, after: 0, status: "changed" },
        { before: 1, after: 1, status: "same" },
        { before: null, after: 2, status: "added" },
      ],
      changes: [{ kind: "text", page_before: 0, page_after: 0, before: "Net 30", after: "Net 45", rect_before: null, rect_after: null }],
      summary: { changed_pages: 1, added_pages: 1, removed_pages: 0, changes: 2 },
    });
    assert.deepEqual(changes.map((c) => [c.where, c.how, c.selector?.page_index]), [
      ["Page 3", "added", 2],
      ["Page 1 “Net 45”", "changed", 0],
    ]);
    assert.deepEqual(M.pdfCompareChanges({ pages_before: 1, pages_after: 1, pages: [{ before: 0, after: 0, status: "same" }], changes: [], summary: { changed_pages: 0, added_pages: 0, removed_pages: 0, changes: 0 } }), []);
  });

  test("every tool group has words, an icon and tools; every op has a step label", () => {
    for (const g of M.TOOL_GROUPS) {
      assert.ok(g.label && g.icon && g.tools.length > 0);
      for (const t of g.tools) assert.ok(M.TOOL_WORDS[t].label);
    }
    const ops = ["highlight", "underline", "strike", "note", "ink", "rect", "arrow", "text_box", "stamp", "signature", "set_field", "move_annot", "edit_note", "delete_annots", "rotate", "crop", "uncrop", "insert_blank", "set_pages", "redact"];
    for (const op of ops) assert.ok(M.stepLabel({ op, items: [], text: "X", name: "f" }), op);
  });
});

// ------------------------------------------------------------------------------------------------- the read path

describe("zero read-only regression", () => {
  test("viewing never loads the engine: only Edit or Compare asks for it, through its own worker", () => {
    const adapter = code("adapters/PdfAdapter.tsx");
    assert.doesNotMatch(adapter, /pill_pdf_wasm|pdf\/pdf\.worker|pdfClient/, "the adapter never names the engine's module");
    const controller = code("pdf/pdfEditController.ts");
    assert.doesNotMatch(controller, /sharedPdfEngine\(\)\.|engineOf\(\)\s*;/, "no engine call at module or mount time");
    const client = code("pdf/pdfClient.ts");
    assert.match(client, /new Worker\(new URL\("\.\/pdf\.worker\.ts", import\.meta\.url\)/);
    const worker = code("pdf/pdf.worker.ts");
    assert.match(worker, /new URL\("\.\/wasm\/pill_pdf_wasm_bg\.wasm", import\.meta\.url\)/);
    assert.doesNotMatch(worker, /SharedArrayBuffer|Atomics|crossOriginIsolated/);
  });

  test("editing is offered only where a save can land: never a card, Compare or a read-only view", () => {
    const c = code("pdf/pdfEditController.ts");
    assert.match(c, /const offered = \(\) => !props\.readOnly && !!host\?\.saveSink && props\.placement !== "inline" && props\.placement !== "compare"/);
  });

  test("the editor's controls carry names; coarse pointers get 44px targets", () => {
    const css = readFileSync(resolve(PDFDIR, "pdf-editor.css"), "utf8");
    assert.match(css, /\.pdfe-tool,\.pdfe-chip,\.pdfe-mini\{[^}]*min-width:var\(--u-tap/);
    assert.match(css, /height:var\(--u-tap/);
    assert.match(css, /\.pdfe-overlay\[data-tool="select"\] \.pdfe-mark\{touch-action:none\}/, "a finger moves a mark instead of panning");
    assert.match(css, /\.pdfe-dialog\{box-sizing:border-box;/, "the signature sheet's padding stays inside its width");
    assert.match(css, /\.pdfe-bar,\.pdfe-organizer,\.pdfe-dialog-head,\.pdfe-dialog-foot\{-webkit-user-select:none;user-select:none\}/);
    const bar = code("pdf/PdfEditToolbar.tsx");
    for (const m of bar.matchAll(/<button\b[^>]*class="pdfe-tool"[^>]*>/g)) assert.match(m[0], /aria-label=/, m[0]);
    // In the surface's tool slot, Undo, Redo and Edit are its icon tools, as Office's are (Review 1 #27666 P2-2), and no
    // Save (every edit saves itself): what they draw and say (named, their tip their name, the sprite's glyph, no word
    // on their face, Edit pressed while editing, their keys) is held by behaviour in pdf-editor-browser.test.mjs
    // ("a finger at a phone's left edge…"), not by their source text.
    // Never a word's pill in the slot: no button of the tools is written by hand there, and the sprite has every glyph.
    const slot = bar.slice(bar.indexOf("export function PdfChromeTools"), bar.indexOf("export function PdfEditToolbar"));
    assert.doesNotMatch(slot, /<button\b/);
    const sprite = readFileSync(resolve(APP, "src/design/sprite.svg"), "utf8");
    for (const m of slot.matchAll(/<IconTool icon="(i-[a-z-]+)"/g)) assert.ok(sprite.includes(`id="${m[1]}"`), `${m[1]} is in the sprite`);
    assert.equal([...slot.matchAll(/<IconTool icon="/g)].length, 3, "Edit, Undo, Redo: no Save");
    assert.doesNotMatch(bar, /icon="i-save"|dlv-save-tool|<ToolSep/, "no Save tool anywhere in the PDF editor");
    assert.doesNotMatch(bar.slice(bar.indexOf('aria-label="Page"')), /label=\{PDF_EDIT_WORDS\.discard\}/, "no Discard edits in the editing bar");
    // The file keeps Edit in the bar at any width (ChromeTools' `kept`): a PDF that is only read draws no row for one
    // pencil under a narrow bar, and the tool is where it was when it is pressed again. Undo, Redo and Save stand where
    // a file's tools do, only while there is an edit to walk or to save. One toolbar, in the order it is read.
    // Iter 1.5: under a narrow bar, with the editor on, they lead the editor's own bar instead (no row stacks over it).
    // Iter 1.5 P2-4: a phone's Edit is the top bar's (\`host.navMount\`); elsewhere the bar's kept tool, as before.
    assert.match(slot, /when=\{host\?\.navMount\?\.\(\) \?\? null\}/);
    assert.match(slot, /<ChromeTools label="Edit" kept=\{edit\(\)\}>[\s\S]{0,240}?<Show when=\{\(c\.active\(\) \|\| c\.dirty\(\)\) && !\(c\.active\(\) && host\?\.toolsInRow\?\.\(\)\)\}>\s*<PdfHistoryTools ctl=\{c\} \/>/);
    assert.equal([...slot.matchAll(/<ChromeTools\b/g)].length, 1);
    const tools = code("ChromeTools.tsx");
    assert.match(tools, /const keeps = "kept" in props;/);
    assert.match(tools, /const apart = \(\) => \{\s*const bar = keeps \? \(host\?\.toolsMount\(true\) \?\? null\) : null;\s*return bar && bar !== host\?\.toolsMount\(\) \? bar : null;\s*\};/);
    // Where the tools share a place the kept one stands at the toolbar's anchored end, in the order it is read: first
    // where the tools fill their bar from its start (a phone's bottom bar: `host.keptFirst`), last in the top bar.
    assert.match(tools, /const first = \(\) => !!host\?\.keptFirst\?\.\(\);/);
    assert.match(
      tools,
      /<Show when=\{keeps && !apart\(\) && first\(\)\}>\{kept\(\)\}<\/Show>\s*\{props\.children\}\s*<Show when=\{keeps && !apart\(\) && !first\(\)\}>\{kept\(\)\}<\/Show>\s*<\/div>/,
      "with the rest of the tools, before them on a phone, after them in the bar",
    );
    assert.match(code("DeliverableSurface.tsx"), /keptFirst: \(\) => props\.placement === "mobile",/);
    assert.match(tools, /<Show when=\{apart\(\)\} keyed>\s*\{\(el\) => \(\s*<Portal mount=\{el\}>\s*<div class="dlv-tools">\{kept\(\)\}<\/div>\s*<\/Portal>\s*\)\}\s*<\/Show>/, "alone in the bar, where the rest take the row");
    assert.match(code("DeliverableSurface.tsx"), /const toolsMount = \(inBar = false\) => \(chrome\(\)\.center === "bottom" \? bottomEl\(\) : narrow\(\) && !inBar \? toolRowEl\(\) : centerEl\(\)\);/);
    // They are drawn as the surface draws its tools (pressed, busy, Dark and Light): the editor's sheet says nothing
    // of its own for them.
    assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /\.pdfe-toggle/);
    const surface = readFileSync(resolve(APP, "src/deliverables/deliverables.css"), "utf8");
    // The kept tool: a rule between it and the other tools while they are there, on the side they stand on. Nothing
    // of its own for a phone's bottom bar: first there, it is at the bar's start as any first tool is (Review 2
    // #28628 note 1: at the bar's end it stood where the tray's Send updates arrives).
    assert.match(
      surface,
      /\.dlv-tools-kept:not\(:first-child\)::before,\.dlv-tools-kept:first-child:not\(:last-child\)::after\{content:"";flex:none;align-self:center;width:1px;height:16px;margin:0 6px;background:var\(--u-rule\)\}/,
    );
    assert.doesNotMatch(surface, /\.dlv-bottom[^{}]*\.dlv-tools-kept/, "no place of its own in the bottom bar");
    assert.doesNotMatch(surface, /\.dlv-tools[^{}]*\{[^{}]*\border:/, "the kept tool stands where it is drawn, never by an order of its own");
    assert.doesNotMatch(readFileSync(resolve(APP, "src/deliverables/office/css/office.css"), "utf8"), /dlv-save-busy/, "one rule, in the surface's sheet");
  });
});

// ------------------------------------------------------------------------------------------------- Compare read again

describe("PdfBytesCache: one GET per address while held", () => {
  const deferred = () => {
    let resolve, reject;
    const promise = new Promise((a, b) => ((resolve = a), (reject = b)));
    return { promise, resolve, reject };
  };
  const tick = () => new Promise((r) => setTimeout(r, 0));

  test("reads at once share one load; a read nothing holds is let go once it settles", async () => {
    const c = new E.PdfBytesCache();
    let loads = 0;
    const d = deferred();
    const load = () => (loads++, d.promise);
    const a = c.read("/a", load);
    const b = c.read("/a", load);
    assert.equal(a, b);
    assert.equal(loads, 1);
    d.resolve(new Uint8Array([1]));
    assert.deepEqual([...(await a)], [1]);
    await tick();
    assert.equal(c.size, 0, "nothing holds it: let go");
    await c.read("/a", async () => (loads++, new Uint8Array([2])));
    assert.equal(loads, 2);
  });

  test("held: read again from memory, never loaded again; the last release lets it go at once", async () => {
    const c = new E.PdfBytesCache();
    let loads = 0;
    const load = async () => (loads++, new Uint8Array([7]));
    const r1 = c.retain("/a");
    const r2 = c.retain("/a");
    const first = await c.read("/a", load);
    await tick();
    const again = await c.read("/a", load);
    assert.equal(again, first, "the same bytes");
    assert.equal(loads, 1);
    r1();
    r1();
    assert.equal(c.size, 1, "a release is idempotent: the other hold keeps it");
    assert.equal(await c.read("/a", load), first);
    r2();
    assert.equal(c.size, 0, "the last release lets it go");
    r2();
    assert.equal(c.size, 0);
    await c.read("/a", load);
    assert.equal(loads, 2);
  });

  test("a failed read is never kept: held or not, the next read loads again", async () => {
    const c = new E.PdfBytesCache();
    let loads = 0;
    const release = c.retain("/a");
    await assert.rejects(c.read("/a", async () => (loads++, Promise.reject(Object.assign(new Error("gone"), { status: 404 })))), /gone/);
    await tick();
    assert.equal(c.size, 1, "the hold stays");
    assert.deepEqual([...(await c.read("/a", async () => (loads++, new Uint8Array([3]))))], [3]);
    assert.equal(loads, 2);
    release();
    await assert.rejects(c.read("/b", () => Promise.reject(new Error("no"))));
    await assert.rejects(c.read("/c", () => { throw new Error("thrown"); }), /thrown/, "a load that throws is a failed read");
    await tick();
    assert.equal(c.size, 0, "unheld failures leave nothing behind");
  });

  test("has: only an address whose whole bytes are held or in flight; a bare hold reads nothing", async () => {
    const c = new E.PdfBytesCache();
    const release = c.retain("/a");
    assert.equal(c.has("/a"), false, "held, never read: a range reader opens it");
    assert.equal(c.has("/z"), false);
    const d = deferred();
    const p = c.read("/a", () => d.promise);
    assert.equal(c.has("/a"), true, "in flight");
    d.resolve(new Uint8Array([4]));
    await p;
    await tick();
    assert.equal(c.has("/a"), true, "held and read");
    release();
    assert.equal(c.has("/a"), false, "let go");
    const r2 = c.retain("/b");
    await assert.rejects(c.read("/b", () => Promise.reject(new Error("gone"))));
    await tick();
    assert.equal(c.has("/b"), false, "a failed read is never kept");
    r2();
  });

  test("held while in flight: settled, it stays for the next reader; released first, it is let go", async () => {
    const c = new E.PdfBytesCache();
    const d = deferred();
    const release = c.retain("/a");
    const p = c.read("/a", () => d.promise);
    d.resolve(new Uint8Array([9]));
    await p;
    await tick();
    assert.equal(c.size, 1);
    release();
    assert.equal(c.size, 0);
    const d2 = deferred();
    const r2 = c.retain("/b");
    const p2 = c.read("/b", () => d2.promise);
    r2();
    assert.equal(c.size, 0, "released while in flight: let go at once");
    d2.resolve(new Uint8Array([1]));
    await p2;
    await tick();
    assert.equal(c.size, 0);
    assert.ok(E.sharedPdfBytes instanceof E.PdfBytesCache, "one shared cache for the app");
  });

  test("rehold: a hold moved to a fresh address takes the bytes along, and the old address is let go", async () => {
    const c = new E.PdfBytesCache();
    const never = () => assert.fail("read again");
    const first = new Uint8Array([1, 2]);
    const r1 = c.retain("/a");
    await c.read("/a", async () => first);
    const r2 = c.rehold(r1, "/a", "/b");
    await tick();
    assert.deepEqual([c.has("/a"), c.has("/b"), c.size], [false, true, 1]);
    assert.equal(await c.read("/b", never), first, "the same bytes, never read again");
    r1();
    assert.equal(c.size, 1, "the old release is spent");
    // Held by another view too (Compare): its hold on the old address stays.
    const other = c.retain("/b");
    const r3 = c.rehold(r2, "/b", "/c");
    await tick();
    assert.deepEqual([c.has("/b"), c.has("/c"), c.size], [true, true, 2]);
    other();
    r3();
    assert.equal(c.size, 0, "the fresh hold's release lets it go");
    // Nothing read at the old address: nothing is at the fresh one.
    const r4 = c.rehold(c.retain("/d"), "/d", "/e");
    await tick();
    assert.deepEqual([c.has("/d"), c.has("/e"), c.size], [false, false, 1]);
    r4();
    assert.equal(c.size, 0);
  });

  test("rehold while the old address is being read: its bytes come over once they land, a failure never does, nor bytes landing after the fresh hold is let go", async () => {
    const c = new E.PdfBytesCache();
    const d = deferred();
    const r1 = c.retain("/a");
    const p = c.read("/a", () => d.promise);
    const r2 = c.rehold(r1, "/a", "/b");
    assert.deepEqual([c.has("/a"), c.has("/b")], [false, false], "not at the fresh address before they land");
    const bytes = new Uint8Array([7]);
    d.resolve(bytes);
    assert.equal(await p, bytes, "whoever asked still gets them");
    await tick();
    assert.equal(c.has("/b"), true);
    r2();
    assert.equal(c.size, 0);

    const gone = deferred();
    const r3 = c.retain("/a");
    const failed = c.read("/a", () => gone.promise);
    const r4 = c.rehold(r3, "/a", "/b");
    gone.reject(Object.assign(new Error("gone"), { status: 404 }));
    await assert.rejects(failed, /gone/);
    await tick();
    assert.equal(c.has("/b"), false, "the fresh address is read for itself");
    assert.deepEqual([...(await c.read("/b", async () => new Uint8Array([8])))], [8]);
    r4();
    assert.equal(c.size, 0);

    const late = deferred();
    const r5 = c.retain("/a");
    const q = c.read("/a", () => late.promise);
    c.rehold(r5, "/a", "/b")();
    late.resolve(bytes);
    await q;
    await tick();
    assert.equal(c.size, 0, "nothing holds the fresh address any more");
  });
});

describe("Compare read again: wiring", () => {
  test("Compare keys on the two addresses as words and holds both sides' bytes while comparing", () => {
    const c = code("pdf/pdfEditController.ts");
    assert.match(c, /const compareKey = createMemo\(\(\) => \{/);
    assert.match(c, /JSON\.stringify\(\[other, mine\]\) : ""/);
    assert.match(c, /createEffect\(compareKey, \(key\) => \{/);
    assert.doesNotMatch(c, /createEffect\(\s*\(\) => \(\{ other/, "no fresh object as the effect's key");
    assert.match(c, /const relOther = sharedPdfBytes\.retain\(other\);\s*const relMine = sharedPdfBytes\.retain\(mine\);/);
    assert.match(c, /stale = true;\s*relOther\(\);\s*relMine\(\);/);
    // Keyed anew or gone while its sides were read: the engine is never asked for that diff, and nothing lands.
    assert.match(c, /\.then\(\(\[before, after\]\) => \(stale \|\| disposed \? null : engineOf\(\)\.diff\(before, after\)\)\)/);
    assert.match(c, /\.then\(\(d\) => d && !stale && !disposed && props\.onCompareChanges\?\.\(pdfCompareChanges\(d\)\)\)/);
    assert.equal([...c.matchAll(/engineOf\(\)\.diff\(/g)].length, 1, "one diff, behind the stale check");
  });

  test("the view holds its own address, shares its bytes, hands pdf.js a copy, and mints only its own address again", () => {
    const a = code("adapters/PdfAdapter.tsx");
    assert.match(a, /import \{ createPdfEditController, isOversizedPdfRevision, readHeldPdfBytes, sharedPdfBytes \} from "\.\.\/pdf\/pdfEditController";/);
    // An inline card never Edits or Compares and stays mounted near the viewport: it holds no bytes.
    // Nor does a PDF read by range over pill.link (`localRangeOf`, #31391): its parts are its own, Compare and Edit read it whole.
    assert.match(a, /let release = localFileOf\(url\) \|\| localRangeOf\(url\) \|\| untrack\(\(\) => props\.placement\) === "inline" \? null : sharedPdfBytes\.retain\(url\);/);
    // Two places: the address it opens, and (instant auto-save, #43660) the address of its own save's revision, taken in
    // place by the surface, under which the bytes that save stored are held, never read again.
    assert.equal([...a.matchAll(/sharedPdfBytes\.retain\(/g)].length, 2, "the view retains in two places");
    assert.match(a, /const keep = sharedPdfBytes\.retain\(url\);\s*void sharedPdfBytes\.read\(url, \(\) => Promise\.resolve\(own\)\)/);
    assert.match(a, /release\?\.\(\);/);
    // An address minted again under the open document: the hold goes with it, never a third one of its own.
    assert.match(a, /r\.adopt\(url\);\s*rehold\?\.\(url\);\s*return;/);
    assert.match(a, /release = sharedPdfBytes\.rehold\(release, held, fresh\);\s*held = fresh;/);
    assert.match(a, /readBytesFor\(url, true, superseded\.signal\)\.then\(\(shared\) =>\s*openAfterTeardowns\(\(\) => \{[\s\S]*?const buf = shared\.slice\(\);\s*task = p\.getDocument\(\{ data: buf,/);
    assert.match(a, /getDocument\(\{ data: bytes\.slice\(\),/);
    assert.match(a, /return await sharedPdfBytes\.read\(url, \(\) => fetchWhole\(url\)\);/);
    assert.match(a, /if \(!allowRemint \|\| /, "a remint only for the view's own address");
    assert.match(a, /return sharedPdfBytes\.read\(again, \(\) => fetchWhole\(again\)\);/);
    assert.match(a, /readBytes: \(url, signal\) => readBytesFor\(url, url === untrack\(fileUrl\), signal\),/, "Compare's other side is never minted again");
    assert.doesNotMatch(a, /readWhole\(/);
    // pdf.js refuses a document on its shared worker port while a task is torn down: every teardown is tracked, and
    // every document waits for them.
    // A destroy that throws at once is a teardown that ended, never an uncaught throw from `close`.
    assert.match(a, /const run = async \(\) => \(\(state\.began = Date\.now\(\)\), begin\(\), t\.destroy\(\)\);/);
    // An open queued behind a teardown still waiting on opens is woken when its `destroy()` is called (n1).
    assert.match(a, /await Promise\.race\(\[Promise\.all\(\[\.\.\.destroying\.keys\(\)\]\), \.\.\.waiting\.map\(\(s\) => s\.begun\), new Promise<void>/);
    // Idle, called at once; else after the other opens settle; tracked from the call either way.
    assert.match(a, /const done = \(othersOpen\(t\.promise\)\.length > 0 \? opensSettled\(t\.promise\)\.then\(run\) : run\(\)\)\.catch\(\(\) => undefined\);\s*destroying\.set\(done, state\);/);
    assert.equal([...a.matchAll(/\.destroy\(\)/g)].length, 1, "every task is destroyed through destroyTask");
    // The waits are bounded, their timers cleared, and the document opens (and is tracked as opening) in the very turn
    // the last teardown is seen gone.
    assert.match(a, /const TEARDOWN_WAIT_MS = 5_000;/);
    assert.match(a, /async function openAfterTeardowns<T>\(open: \(progressed: \(\) => void\) => Promise<T> \| null\): Promise<T \| null> \{/);
    assert.match(a, /while \(destroying\.size > 0\) \{[\s\S]*?finally \{\s*clearTimeout\(timer\);\s*\}\s*\}\s*return trackOpen\(open\);\s*\}/);
    // An open reading parts by range says each one came in: a teardown waits on it from its last part, not its start.
    // One let go for hung that reads a part again is tracked again; a settled one never is (m1).
    assert.match(a, /const p: Promise<T> \| null = open\(\(\) => \{\s*if \(!o \|\| !p \|\| done\) return;\s*o\.since = Date\.now\(\);\s*opening\.set\(p, o\);\s*\}\);/);
    assert.match(a, /void settled\.then\(\(\) => \{\s*done = true;\s*opening\.delete\(p\);\s*\}\);/);
    assert.match(a, /openAfterTeardowns\(\(progressed\) => \{[\s\S]*?rangeTransport\(p, r, src\.total, src\.initial, partFailed, progressed\)/);
    assert.match(a, /const partFailed = \(retry: \(\) => void\) => \{\s*if \(!live\) return;\s*if \(baseLetGo\) return close\(\);\s*setPartLost\(\(\) => retry\);\s*\};/);
    assert.match(a, /if \(reader\.aborted\) return;\s*progressed\(\);\s*this\.onDataRange\(begin, chunk\);/);
    // One clock read a round: the opens kept, their `left` and the bound all from the same `now`, so the bound is never
    // reached with an open kept a millisecond short of its wait.
    assert.match(a, /async function opensSettled\(own: unknown\): Promise<void> \{\s*const until = Date\.now\(\) \+ TEARDOWN_WAIT_MS;\s*for \(;;\) \{\s*const now = Date\.now\(\);\s*const others = othersOpen\(own, now\);\s*if \(others\.length === 0\) break;\s*const left = Math\.min\(until, \.\.\.others\.map\(\(o\) => o\.since \+ TEARDOWN_WAIT_MS\)\) - now;\s*if \(left <= 0\) break;[\s\S]*?finally \{\s*clearTimeout\(timer\);\s*\}\s*\}\s*\}/);
    assert.match(a, /function othersOpen\(own: unknown, now = Date\.now\(\)\): Open\[\] \{\s*const out: Open\[\] = \[\];/);
    // An open past the wait is let go (M1), and an open's clock runs from the latest `destroy()` called, at most twice
    // the wait (M2).
    assert.match(a, /if \(now - o\.since >= TEARDOWN_WAIT_MS\) opening\.delete\(p\);/);
    assert.match(a, /const most = from \+ 2 \* TEARDOWN_WAIT_MS;/);
    // A teardown still waiting on opens gives no clock: the open is held to twice the wait (`most`), no longer; else it
    // is timed from the latest `destroy()` called, within `most`.
    assert.match(a, /const until = waiting\.length > 0 \? most : Math\.min\(most, Math\.max\(from, \.\.\.states\.map\(\(s\) => s\.began \?\? from\)\) \+ TEARDOWN_WAIT_MS\);/);
    assert.equal([...a.matchAll(/trackOpen\(/g)].length, 1, "opens are tracked in one place: where every open waits");
    assert.doesNotMatch(a, /teardownsDone/);
    assert.equal([...a.matchAll(/openAfterTeardowns\(\(\) => \{\s*if \(!live\) return null;\s*(?:\/\/[^\n]*\s*)?(?:const buf = shared\.slice\(\);\s*)?(?:task = |const t = )p\.getDocument\(/g)].length, 3, "a held file, Compare's shared bytes and an edit wait for teardowns");
    // So does a stream read a part at a time (`pdfRange.ts`), whole or by range, once its first part is in.
    assert.match(a, /return r\.open\(\)\.then\(\(src\) =>\s*openAfterTeardowns\(\(progressed\) => \{\s*if \(!live \|\| r\.aborted\) return null;/);
    // Compare's side, and an address whose whole bytes are held, open from the shared bytes: one GET of each address.
    // A Compare side recorded as larger than the engine opens is read by range instead, never whole.
    assert.match(a, /if \(\(untrack\(\(\) => props\.placement\) === "compare" && !isOversizedPdfRevision\(untrack\(\(\) => props\.revision\)\)\) \|\| sharedPdfBytes\.has\(url\)\) \{\s*return readBytesFor\(url, true, superseded\.signal\)/);
  });
});

// The open and teardown coordination itself, cut from the adapter as it ships (its module-level state fresh for each
// test), its wait shortened and its timers counted: every timer it sets is cleared or has fired once it is done.
async function coordination(waitMs = 120) {
  const ts = (await import("typescript")).default;
  const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/adapters/PdfAdapter.tsx"), "utf8"), { tr: "" });
  const from = src.indexOf("const destroying = new Map");
  const to = src.indexOf("/** A PDF outline's entries");
  assert.ok(from > 0 && to > from, "the coordination is where it was");
  const cut = src.slice(from, to);
  assert.ok(cut.includes("const TEARDOWN_WAIT_MS = 5_000;"));
  const body = cut.replace("const TEARDOWN_WAIT_MS = 5_000;", `const TEARDOWN_WAIT_MS = ${waitMs};`);
  const timers = new Set();
  globalThis.__pdfCoordTimers = {
    setTimeout: (f, ms) => {
      const h = setTimeout(() => (timers.delete(h), f()), ms);
      timers.add(h);
      return h;
    },
    clearTimeout: (h) => (timers.delete(h), clearTimeout(h)),
  };
  const head = "const { setTimeout, clearTimeout } = globalThis.__pdfCoordTimers;\n";
  const tail = "\nexport { destroying, opening, destroyTask, openAfterTeardowns, TEARDOWN_WAIT_MS };\n";
  const js = ts.transpileModule(head + body + tail, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const { mkdtempSync, rmSync, writeFileSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const dir = mkdtempSync(resolve(tmpdir(), "pill-pdf-coord-"));
  try {
    const file = resolve(dir, "coord.mjs");
    writeFileSync(file, js);
    const m = await import(pathToFileURL(file).href);
    return { ...m, timers };
  } finally {
    // Loaded, the module needs its file no more.
    rmSync(dir, { recursive: true, force: true });
  }
}

describe("pdf.js open and teardown on the shared worker port", () => {
  const deferred = () => {
    let resolve, reject;
    const promise = new Promise((a, b) => ((resolve = a), (reject = b)));
    return { promise, resolve, reject };
  };
  const tick = () => new Promise((r) => setTimeout(r, 0));
  const ticks = async (n = 5) => {
    for (let i = 0; i < n; i++) await tick();
  };
  /** A loading task as pdf.js gives one: its document's promise, and a destroy logged when it is called. */
  const task = (log, name, destroy = () => Promise.resolve()) => {
    const d = deferred();
    return { d, promise: d.promise, destroy: () => (log.push(`destroy ${name}`), destroy()) };
  };

  test("idle: a teardown is called at once, and an open after it waits for it", async () => {
    const c = await coordination();
    const log = [];
    const gone = deferred();
    const t = task(log, "a", () => gone.promise);
    c.destroyTask(t);
    assert.deepEqual(log, ["destroy a"], "called in the same turn, as before");
    assert.equal(c.destroying.size, 1);
    const opened = c.openAfterTeardowns(() => (log.push("open b"), Promise.resolve("b")));
    await ticks();
    assert.deepEqual(log, ["destroy a"], "no open while a teardown is under way");
    gone.resolve();
    assert.equal(await opened, "b");
    assert.deepEqual(log, ["destroy a", "open b"]);
    assert.equal(c.destroying.size, 0);
    await ticks();
    assert.equal(c.opening.size, 0);
    assert.equal(c.timers.size, 0, "no timer left");
  });

  test("a teardown begun while another document opens waits for it; an open begun meanwhile waits for the teardown", async () => {
    const c = await coordination();
    const log = [];
    const first = deferred();
    const firstOpen = c.openAfterTeardowns(() => (log.push("open a"), first.promise));
    assert.equal(c.opening.size, 1, "tracked as opening from the turn it opens");
    // An earlier draw let go (Edit's `setTimeout(() => destroyTask(before), 1500)`) while `a` is mid-open.
    const old = task(log, "old");
    old.d.resolve("old doc");
    c.destroyTask(old);
    assert.deepEqual(log, ["open a"], "not destroyed under an open");
    assert.equal(c.destroying.size, 1, "but tracked as a teardown at once");
    const second = c.openAfterTeardowns(() => (log.push("open b"), Promise.resolve("b")));
    await ticks();
    assert.deepEqual(log, ["open a"], "a later open waits for the teardown, which waits for `a`");
    first.resolve("a");
    assert.equal(await firstOpen, "a");
    assert.equal(await second, "b");
    assert.deepEqual(log, ["open a", "destroy old", "open b"], "never an open and a teardown at once, either way round");
    await ticks();
    assert.equal(c.opening.size, 0);
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0, "every wait's timer cleared");
  });

  test("a task's own open never holds its teardown: a view closed mid-open aborts it at once", async () => {
    const c = await coordination();
    const log = [];
    const t = task(log, "a");
    const opened = c.openAfterTeardowns(() => t.promise);
    c.destroyTask(t);
    assert.deepEqual(log, ["destroy a"], "its own open is not waited for");
    t.d.reject(Object.assign(new Error("destroyed"), { name: "AbortException" }));
    await assert.rejects(opened);
    await ticks();
    assert.equal(c.opening.size, 0);
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("Edit's draw letting its own task go from inside its open never deadlocks", async () => {
    const c = await coordination();
    const log = [];
    const t = task(log, "edit");
    // As the edit path opens: the open is `t.promise.then(…)`, and a draw no longer wanted lets `t` go from inside.
    const opened = c.openAfterTeardowns(() => t.promise.then(() => void c.destroyTask(t)));
    t.d.resolve("doc");
    await opened;
    await ticks();
    assert.deepEqual(log, ["destroy edit"], "destroyed once its own open has settled");
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("bounded: an open that never settles holds a teardown no longer than the wait, and its timer is cleared", async () => {
    const c = await coordination();
    const log = [];
    c.openAfterTeardowns(() => (log.push("open stuck"), new Promise(() => {})));
    const t = task(log, "a");
    const began = Date.now();
    c.destroyTask(t);
    assert.deepEqual(log, ["open stuck"]);
    const next = c.openAfterTeardowns(() => (log.push("open b"), Promise.resolve("b")));
    assert.equal(await next, "b");
    assert.ok(Date.now() - began >= c.TEARDOWN_WAIT_MS - 5, "it waited");
    assert.ok(Date.now() - began < 3 * c.TEARDOWN_WAIT_MS, "only as long as the wait");
    assert.deepEqual(log, ["open stuck", "destroy a", "open b"]);
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0, "the wait's timer cleared or fired, none left");
  });

  test("a teardown that throws at once or rejects, and an open that fails, end the waits without a throw", async () => {
    const c = await coordination();
    const log = [];
    const failing = deferred();
    const opened = c.openAfterTeardowns(() => (log.push("open bad"), failing.promise));
    const thrower = { promise: undefined, destroy: () => (log.push("destroy throws"), (() => { throw new Error("sync"); })()) };
    const rejecter = task(log, "rejects", () => Promise.reject(new Error("async")));
    c.destroyTask(thrower);
    c.destroyTask(rejecter);
    assert.deepEqual(log, ["open bad"]);
    failing.reject(new Error("not a PDF"));
    await assert.rejects(opened, /not a PDF/);
    const after = await c.openAfterTeardowns(() => (log.push("open c"), Promise.resolve("c")));
    assert.equal(after, "c");
    assert.deepEqual(log, ["open bad", "destroy throws", "destroy rejects", "open c"]);
    // Idle, a sync throw is still never thrown out of `destroyTask` (`close` runs it on cleanup).
    assert.doesNotThrow(() => c.destroyTask({ destroy: () => { throw new Error("sync"); } }));
    await ticks();
    assert.equal(c.destroying.size, 0);
    assert.equal(c.opening.size, 0);
    assert.equal(c.timers.size, 0);
  });
  test("an open past the wait is let go: a teardown after one that waited it out runs at once", async () => {
    const c = await coordination();
    const log = [];
    c.openAfterTeardowns(() => (log.push("open stuck"), new Promise(() => {})));
    // Begun in the same turn as the open, most often the same millisecond: the open's wait and `a`'s bound end together,
    // and the round that reaches the bound reads one clock for both, so it lets the open go as it goes ahead.
    const a = task(log, "a");
    c.destroyTask(a);
    const next = c.openAfterTeardowns(() => (log.push("open b"), Promise.resolve("b")));
    assert.equal(await next, "b");
    assert.deepEqual(log, ["open stuck", "destroy a", "open b"], "the first teardown pays the wait once");
    await ticks();
    assert.equal(c.opening.size, 0, "the hung open let go, never waited on again");
    // A second teardown, as the next view or edit lets its task go: called in the same turn.
    const b = task(log, "b2");
    c.destroyTask(b);
    assert.deepEqual(log.slice(-1), ["destroy b2"], "no second wait on the hung open");
    const began = Date.now();
    assert.equal(await c.openAfterTeardowns(() => (log.push("open c"), Promise.resolve("c"))), "c");
    assert.ok(Date.now() - began < c.TEARDOWN_WAIT_MS / 2, "and no open queued behind it pays one either");
    await ticks();
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("an open is waited on for the wait from when it began, by every teardown together", async () => {
    const c = await coordination(300);
    const log = [];
    const began = Date.now();
    c.openAfterTeardowns(() => (log.push("open stuck"), new Promise(() => {})));
    c.destroyTask(task(log, "a"));
    // Half way through `a`'s wait another teardown begins: it waits out only what is left of the open's.
    await new Promise((r) => setTimeout(r, c.TEARDOWN_WAIT_MS / 2));
    c.destroyTask(task(log, "b"));
    while (log.length < 3) await tick();
    assert.deepEqual([log[0], ...log.slice(1).sort()], ["open stuck", "destroy a", "destroy b"], "both at the open's end");
    assert.ok(Date.now() - began < 1.4 * c.TEARDOWN_WAIT_MS, "`b` waited no longer than the open's own wait");
    await ticks();
    assert.equal(c.opening.size, 0);
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("an open still reading parts is no hung one: a teardown waits on it from its last part, past its first wait", async () => {
    const c = await coordination(300);
    const log = [];
    const slow = deferred();
    let progressed;
    c.openAfterTeardowns((p) => ((progressed = p), log.push("open ranged"), slow.promise));
    // Timed from the open's start, set before anything else: a part comes in at 0.8 of the wait, before its first wait
    // ends at 1.0, and the open settles at 1.3, past that end. What ends `a`'s wait then is its own bound: begun at 0.5,
    // it waits on opens until 1.5 (its part keeps the open to 1.8, later still). Timers fire in order of their ends, so a
    // stalled loop never runs the teardown's wake (1.0) before the part, nor `a`'s bound (1.5) before the settle (1.3);
    // an age alone would let the open go at 1.0 and destroy under it.
    setTimeout(() => progressed(), c.TEARDOWN_WAIT_MS * 0.8);
    setTimeout(() => (log.push("ranged opened"), slow.resolve("doc")), c.TEARDOWN_WAIT_MS * 1.3);
    await new Promise((r) => setTimeout(r, c.TEARDOWN_WAIT_MS / 2));
    c.destroyTask(task(log, "a"));
    while (log.length < 3) await tick();
    assert.deepEqual(log, ["open ranged", "ranged opened", "destroy a"], "destroyed only once the ranged open had settled");
    await ticks();
    assert.equal(c.opening.size, 0);
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("an open that stops reading parts is let go the wait after its last one", async () => {
    const c = await coordination(300);
    const log = [];
    let progressed;
    c.openAfterTeardowns((p) => ((progressed = p), log.push("open stalled"), new Promise(() => {})));
    await new Promise((r) => setTimeout(r, c.TEARDOWN_WAIT_MS * 0.5));
    progressed();
    const last = Date.now();
    await new Promise((r) => setTimeout(r, c.TEARDOWN_WAIT_MS * 0.2));
    c.destroyTask(task(log, "a"));
    while (log.length < 2) await tick();
    const waited = Date.now() - last;
    assert.ok(waited >= c.TEARDOWN_WAIT_MS - 10, "waited on from its last part");
    assert.ok(waited < 1.4 * c.TEARDOWN_WAIT_MS, "and no longer");
    assert.deepEqual(log, ["open stalled", "destroy a"]);
    await ticks();
    assert.equal(c.opening.size, 0, "the stalled open let go");
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("an open let go for hung that reads a part again is waited on again, until it settles", async () => {
    const c = await coordination(300);
    const log = [];
    const slow = deferred();
    let progressed;
    c.openAfterTeardowns((p) => ((progressed = p), log.push("open ranged"), slow.promise));
    // Its parts stall past the wait while teardown `a` waits on it: `a` takes it for hung and goes ahead.
    c.destroyTask(task(log, "a"));
    while (log.length < 2) await tick();
    assert.deepEqual(log, ["open ranged", "destroy a"]);
    assert.equal(c.opening.size, 0, "let go for hung");
    // Then a part comes in: it is opening again, and the next teardown waits for it rather than destroying under it.
    progressed();
    assert.equal(c.opening.size, 1, "tracked again from its part");
    c.destroyTask(task(log, "b"));
    assert.deepEqual(log, ["open ranged", "destroy a"], "`b` waits on the open");
    setTimeout(() => (log.push("ranged opened"), slow.resolve("doc")), c.TEARDOWN_WAIT_MS * 0.4);
    while (log.length < 4) await tick();
    assert.deepEqual(log, ["open ranged", "destroy a", "ranged opened", "destroy b"], "destroyed only once it had settled");
    await ticks();
    assert.equal(c.opening.size, 0);
    // Settled, it is let go for good: a part its pages read later tracks nothing, and a teardown then runs at once.
    progressed();
    assert.equal(c.opening.size, 0, "a settled open never tracked again");
    c.destroyTask(task(log, "c"));
    assert.deepEqual(log.slice(-1), ["destroy c"]);
    await ticks();
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("an open behind a teardown that spent its wait on a slow open never opens mid-destroy", async () => {
    const c = await coordination(300);
    const log = [];
    const slow = deferred();
    c.openAfterTeardowns(() => (log.push("open slow"), slow.promise));
    // The teardown waits on `slow`, then its `destroy()` takes a while of its own.
    const a = task(log, "a", () => new Promise((r) => setTimeout(() => (log.push("destroyed a"), r()), c.TEARDOWN_WAIT_MS / 2)));
    c.destroyTask(a);
    const began = Date.now();
    const next = c.openAfterTeardowns(() => (log.push("open b"), Promise.resolve("b")));
    // `slow` settles just inside the teardown's wait: `a` destroys from then, past the open's own first wait.
    setTimeout(() => slow.resolve("slow"), c.TEARDOWN_WAIT_MS * 0.9);
    assert.equal(await next, "b");
    assert.deepEqual(log, ["open slow", "destroy a", "destroyed a", "open b"], "opened once `a` was gone, never during its destroy");
    assert.ok(Date.now() - began > c.TEARDOWN_WAIT_MS * 1.3, "past the open's own wait: its clock began at `a`'s destroy");
    await ticks();
    assert.equal(c.opening.size, 0);
    assert.equal(c.destroying.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("bounded still: an open goes ahead the wait after a destroy that never ends, called late in its teardown's wait", async () => {
    const c = await coordination(300);
    const log = [];
    const slow = deferred();
    let destroyed = 0;
    c.openAfterTeardowns(() => (log.push("open slow"), slow.promise));
    c.destroyTask(task(log, "a", () => ((destroyed = Date.now()), new Promise(() => {}))));
    const next = c.openAfterTeardowns(() => (log.push("open b"), Promise.resolve("b")));
    // `slow` settles at 0.7 of the wait: `a`'s destroy is called then and never ends. `b` waits the wait from it (1.7),
    // inside its own bound of twice the wait (2.0), with room for a loaded loop to run late.
    setTimeout(() => slow.resolve("slow"), c.TEARDOWN_WAIT_MS * 0.7);
    assert.equal(await next, "b");
    const after = Date.now() - destroyed;
    assert.ok(destroyed > 0, "`a`'s destroy was called");
    assert.ok(after >= c.TEARDOWN_WAIT_MS - 10, "the destroy given its full wait");
    assert.ok(after < 1.5 * c.TEARDOWN_WAIT_MS, "and no more");
    assert.deepEqual(log, ["open slow", "destroy a", "open b"]);
    await ticks();
    assert.equal(c.timers.size, 0);
  });

  test("bounded still: past twice the wait an open goes ahead, though a teardown begun late gives it a later clock", async () => {
    const c = await coordination(300);
    const W = c.TEARDOWN_WAIT_MS;
    const log = [];
    let progressed;
    let cBegan = 0;
    // A ranged open whose own task is `a`: `a`'s teardown never waits on it, so it is called at once, and never ends.
    const a = task(log, "a", () => new Promise(() => {}));
    c.openAfterTeardowns((p) => ((progressed = p), log.push("open ranged"), a.promise));
    // Its parts keep coming in, so it is never let go for hung: a later teardown waits on it to its own bound.
    const parts = setInterval(() => progressed(), W * 0.2);
    try {
      c.destroyTask(a);
      assert.deepEqual(log, ["open ranged", "destroy a"]);
      const began = Date.now();
      const next = c.openAfterTeardowns(() => (log.push("open x"), Promise.resolve("x")));
      // At 0.75 of the wait `c` is let go while the ranged open still moves: its teardown waits on that open to its own
      // bound (1.75), when `c`'s destroy begins, and gives `x` no clock until then. Timed from `c`'s destroy, `x` would
      // wait to 2.75; twice the wait (2.0) ends it.
      await new Promise((r) => setTimeout(r, W * 0.75));
      c.destroyTask(task(log, "c", () => ((cBegan = Date.now()), new Promise(() => {}))));
      assert.equal(await next, "x");
      const opened = Date.now();
      assert.deepEqual(log, ["open ranged", "destroy a", "destroy c", "open x"]);
      assert.ok(cBegan - began >= 1.7 * W, "`c` waited on the moving open to its own bound");
      assert.ok(opened - began >= 2 * W - 10, "`x` waited out twice the wait");
      assert.ok(opened - began < 2.5 * W, "and no more: never the wait from `c`'s destroy (2.75)");
      assert.ok(opened - cBegan < 0.6 * W, "gone ahead well before the wait from `c`'s destroy");
      await ticks();
      assert.equal(c.timers.size, 0);
    } finally {
      clearInterval(parts);
      a.d.resolve("doc");
    }
  });

  test("bounded still: an open goes ahead at twice the wait though a teardown is still waiting on opens then", async () => {
    const c = await coordination(300);
    const W = c.TEARDOWN_WAIT_MS;
    const log = [];
    let progressed;
    // A ranged open whose own task is `a`, its parts coming in all along: `a`'s destroy is called at once and never ends,
    // and every later teardown waits on the open to its own bound.
    const a = task(log, "a", () => new Promise(() => {}));
    c.openAfterTeardowns((p) => ((progressed = p), log.push("open ranged"), a.promise));
    const parts = setInterval(() => progressed(), W * 0.2);
    try {
      c.destroyTask(a);
      const began = Date.now();
      const next = c.openAfterTeardowns(() => (log.push("open x"), Promise.resolve("x")));
      // `c1` is let go at 0.3 and waits to 1.3; `c2` at 1.4, waiting to 2.4. `x` wakes at 1.0 (the wait from `a`'s
      // destroy) while `c1` still waits, so it has no clock but twice the wait (2.0); it wakes again at 1.3 as `c1`'s
      // destroy begins, where nothing waits and the wait from that destroy (2.3) is still capped at 2.0; at 2.0 `c2`
      // still waits, so `x` goes ahead then, before `c2`'s destroy. Margins, not proof against a stalled loop: `c1` must
      // begin waiting before 1.0 (~0.7 of the wait to spare), `c2` before 2.0 (~0.6), and `c2`'s bound lands ~0.4 past
      // 2.0, so its wakes on the open's parts never meet `x`'s at 2.0.
      setTimeout(() => c.destroyTask(task(log, "c1")), W * 0.3);
      setTimeout(() => c.destroyTask(task(log, "c2")), W * 1.4);
      assert.equal(await next, "x");
      const opened = Date.now();
      assert.deepEqual(log, ["open ranged", "destroy a", "destroy c1", "open x"], "gone ahead before `c2`'s destroy");
      assert.ok([...c.destroying.values()].some((s) => s.began === null), "`c2` still waiting on the open as `x` opened");
      assert.ok(opened - began >= 2 * W - 10, "`x` waited out twice the wait");
      while (log.length < 5) await tick();
      assert.deepEqual(log.slice(-1), ["destroy c2"], "`c2` destroyed at its own bound");
    } finally {
      clearInterval(parts);
      a.d.resolve("doc");
    }
    await ticks();
    assert.equal(c.opening.size, 0);
    assert.equal(c.timers.size, 0);
  });

  test("an open queued behind a teardown still waiting on opens is timed from that teardown's destroy, not twice the wait", async () => {
    const c = await coordination(300);
    const log = [];
    const slow = deferred();
    c.openAfterTeardowns(() => (log.push("open slow"), slow.promise));
    let destroyed = 0;
    c.destroyTask(task(log, "a", () => ((destroyed = Date.now()), new Promise(() => {}))));
    const began = Date.now();
    const next = c.openAfterTeardowns(() => (log.push("open b"), Promise.resolve("b")));
    // `slow` settles early: `a`'s destroy is called at 0.3 of the wait and never ends. `b` is woken then and waits the
    // wait from it (1.3), never on to its own bound of twice the wait (2.0).
    setTimeout(() => slow.resolve("slow"), c.TEARDOWN_WAIT_MS * 0.3);
    assert.equal(await next, "b");
    const opened = Date.now();
    assert.ok(destroyed > 0, "`a`'s destroy was called");
    assert.ok(opened - destroyed >= c.TEARDOWN_WAIT_MS - 10, "the destroy given its full wait");
    assert.ok(opened - began < c.TEARDOWN_WAIT_MS * 1.7, "timed from the destroy, not from twice the wait");
    assert.deepEqual(log, ["open slow", "destroy a", "open b"]);
    await ticks();
    assert.equal(c.timers.size, 0);
  });
});

describe("Compare's older side: one mount while its revision stays", () => {
  test("the older side is given as an accessor and keyed on its revision's id, as the main side is", () => {
    const s = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(s, /const beforeCanvas = \(before: \(\) => \{ revision: DeliverableRevisionRecord; fileUrl: string \}\) => \(/);
    assert.match(s, /<For each=\{\[mountKey\(adapter\(\)\.id, props\.deliverable\.id, before\(\)\.revision\.id\)\]\}>/);
    // Its address through a memo of its own (`deliverables-reread-stability`): a fresh `compare` object with the same
    // address never wakes the view's address effects, and a new address still flows in.
    assert.match(s, /const beforeFileUrl = createMemo\(\(\) => before\(\)\.fileUrl\);/);
    assert.match(s, /revision=\{before\(\)\.revision\}\s*fileUrl=\{beforeFileUrl\(\)\}/, "a new record or address flows into the mounted view");
    assert.match(s, /\{beforeCanvas\(before\)\}/);
    assert.doesNotMatch(s, /beforeCanvas\(before\(\)\)/, "never read in the render expression: a fresh object would mount it again");
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

const WASM = resolve(PDFDIR, "wasm/pill_pdf_wasm_bg.wasm");
const GLUE = resolve(PDFDIR, "wasm/pill_pdf_wasm.js");

describe("pill-pdf-wasm, the real engine", { skip: !existsSync(WASM) && "the prebuilt engine is not in the tree" }, () => {
  test("SHA256SUMS holds every prebuilt file", async () => {
    const sums = readFileSync(resolve(PDFDIR, "wasm/SHA256SUMS"), "utf8").trim().split("\n");
    assert.ok(sums.length >= 3);
    for (const line of sums) {
      const [sum, name] = line.trim().split(/\s+/);
      assert.equal(createHash("sha256").update(readFileSync(resolve(PDFDIR, "wasm", name))).digest("hex"), sum, name);
    }
  });

  test("the module ships without its functions' names (pill/crates/pdf-wasm/symbols has them)", () => {
    assert.equal(WebAssembly.Module.customSections(new WebAssembly.Module(readFileSync(WASM)), "name").length, 0);
  });

  /** The engine as a fresh worker has it: an instance of its own, the stamps' faces not in. */
  const freshEngine = async (name) => {
    const g = await import(`${pathToFileURL(GLUE).href}?${name}`);
    g.initSync({ module: readFileSync(WASM) });
    assert.equal(g.bundled_fonts_ready(), false);
    return g;
  };
  const addFaces = (g) => {
    for (const f of g.bundled_font_files()) g.add_bundled_font(f, readFileSync(resolve(PDFDIR, "wasm/fonts", f)));
    assert.equal(g.bundled_fonts_ready(), true);
  };
  const DATE = "2026-12-18T10:00:00Z";
  /** A PDF's sha256 but for its trailers' `/ID`, which every save makes new. */
  const madeSha = (bytes) => createHash("sha256").update(Buffer.from(bytes).toString("latin1").replace(/\/ID\s*\[[^\]]*\]/g, "/ID[]"), "latin1").digest("hex");
  /** `samplePdf` with a saved text box: its bytes and the box's id. */
  const withTextBox = (g, text) => {
    const { bytes } = g.apply_pdf_ops(samplePdf(), JSON.stringify({ ops: [{ op: "text_box", page: 0, rect: [100, 300, 400, 340], text }], date: DATE }));
    return { bytes, id: g.inspect_pdf(bytes).annotations.find((a) => a.subtype === "FreeText").id };
  };

  test("a form and a text box take the same words before and after the stamps' faces are in", async () => {
    const g = await freshEngine("faces");
    // Every letter that could stand in for œ is taken.
    const latin1 = Array.from({ length: 95 }, (_, k) => String.fromCharCode(0xa1 + k)).join("");
    const words = ["Ada", "Привет", "Привет شركة", "Итого: 100 ₽", "100 ₸", "Tokyo 東京", "a → b", "příteľ", `${latin1} œ`];
    const box = withTextBox(g, "Reviewed by the vendor's own legal team");
    // The same box as another program can have saved it, with a letter Helvetica lacks: its words' string written over
    // in place, as long as it was, so every offset in the file stands.
    const arrow = Buffer.from(box.bytes);
    const was = "(Reviewed by the vendor's own legal team)";
    const at = arrow.indexOf(`/Contents${was}`) + "/Contents".length;
    assert.ok(at > "/Contents".length, "the box's words, written plainly");
    arrow.write("<FEFF00610020219200200062>".padEnd(was.length), at, "latin1");
    assert.equal(g.inspect_pdf(arrow).annotations.find((a) => a.id === box.id).contents, "a → b");
    const asked = [
      ...words.map((value) => [samplePdf(), { op: "set_field", name: "name", value }]),
      ...words.map((text) => [samplePdf(), { op: "text_box", page: 0, rect: [100, 200, 300, 220], text }]),
      ...words.map((contents) => [box.bytes, { op: "edit_note", page: 0, id: box.id, contents }]),
      [box.bytes, { op: "move_annot", page: 0, id: box.id, rect: [120, 400, 420, 440] }],
      [arrow, { op: "move_annot", page: 0, id: box.id, rect: [120, 400, 420, 440] }],
      [arrow, { op: "edit_note", page: 0, id: box.id, contents: "a → c" }],
      [arrow, { op: "edit_note", page: 0, id: box.id, contents: "a to b" }],
    ];
    const answers = () =>
      asked.map(([pdf, op]) => {
        try {
          const { bytes } = g.apply_pdf_ops(pdf, JSON.stringify({ ops: [op], date: DATE }));
          return madeSha(bytes);
        } catch (e) {
          // The engine's refusal alone: anything else is this test's own mistake.
          if (!e?.code) throw e;
          return e.message;
        }
      });
    const before = answers();
    const MADE = /^[0-9a-f]{64}$/;
    const REFUSED = /^no font on this system has .* for a text box$/;
    const n = words.length;
    assert.deepEqual(before.slice(2, 6), [
      "A form field can't hold “П” and “ش” together.",
      "A form field can't hold “И” and “₽” together.",
      "A form field can't hold “₸”.",
      "A form field can't hold “東”.",
    ]);
    for (const from of [n, 2 * n]) {
      assert.match(before[from], MADE);
      for (const said of before.slice(from + 1, from + n)) assert.match(said, REFUSED);
    }
    const [moved, movedArrow, keptArrow, putRight] = before.slice(3 * n);
    assert.match(moved, MADE);
    assert.match(movedArrow, REFUSED);
    assert.match(keptArrow, REFUSED);
    assert.match(putRight, MADE);
    addFaces(g);
    assert.deepEqual(answers(), before);
  });

  test("a reload before the first save puts back every edit, a refused edit to the file's text box never among them", async () => {
    /** The engine behind a worker of its own, the faces fetched as `pdf.worker.ts` fetches them: at the first stamp. */
    const worker = async (name) => {
      const g = await freshEngine(name);
      const call = (run) => {
        try {
          return run();
        } catch (e) {
          throw e?.code ? new C.PdfRefusal(e) : e;
        }
      };
      return {
        inspect: async (bytes) => call(() => g.inspect_pdf(bytes)),
        apply: async (bytes, ops, date) => {
          const json = JSON.stringify({ ops, date });
          if (/"op":"stamp"/.test(json) && !g.bundled_fonts_ready()) addFaces(g);
          return call(() => g.apply_pdf_ops(bytes, json));
        },
        faces: () => g.bundled_fonts_ready(),
      };
    };
    const { bytes, id } = withTextBox(await freshEngine("reload-file"), "Reviewed");
    const st = memoryStorage();
    const first = await worker("reload-first");
    const { session: s } = await S.PdfEditSession.open(bytes, first, new S.PdfJournal(KEY, st));
    const stage = (label, op) => s.stage({ label, ops: [op] });
    assert.equal((await stage("Highlight", { op: "highlight", page: 0, rects: [[72, 74, 300, 94]], oid: "a" })).ok, true);
    assert.equal((await stage("Stamp", { op: "stamp", page: 0, center: [450, 500], width: 150, text: "APPROVED", oid: "b" })).ok, true);
    assert.equal(first.faces(), true, "the stamp brought the faces in");
    const edit = (contents) => stage("Edit note", { op: "edit_note", page: 0, id, contents, oid: `note:${id}` });
    const refused = await edit("Привет");
    assert.equal(refused.ok, false, "refused with the faces in, as without them");
    assert.match(refused.message, /no font on this system has 'П' \(U\+041F\) for a text box/);
    assert.equal((await edit("Checked by Šárka")).ok, true);
    assert.equal(s.state.staged, 3);

    const next = await worker("reload-next");
    const again = await S.PdfEditSession.open(bytes, next, new S.PdfJournal(KEY, st));
    assert.equal(again.restored, 3);
    assert.equal(again.session.state.staged, 3);
    const box = (await next.inspect(again.session.view.bytes)).annotations.find((a) => a.id === id);
    assert.equal(box.contents, "Checked by Šárka");
  });

  test("inspect, then the editor's ops staged as the editor stages them, then opened again", async () => {
    const g = await import(pathToFileURL(GLUE).href);
    g.initSync({ module: readFileSync(WASM) });
    // The faces stamps are drawn in, as the worker fetches them beside the module.
    for (const f of g.bundled_font_files()) g.add_bundled_font(f, readFileSync(resolve(PDFDIR, "wasm/fonts", f)));
    assert.equal(g.bundled_fonts_ready(), true);
    const base = samplePdf();
    const i = g.inspect_pdf(base);
    assert.equal(i.page_count, 1);
    assert.equal(i.capabilities.level, "editable");
    assert.equal(i.form_fields[0]?.name, "name");
    const ops = [
      { op: "highlight", page: 0, rects: [[72, 74, 300, 94]], color: [1, 0.9, 0.25], opacity: 0.45 },
      { op: "rect", page: 0, rect: [60, 300, 260, 380], color: [0.16, 0.4, 0.86], width: 2 },
      { op: "ink", page: 0, strokes: [[[80, 420], [120, 440], [160, 430]]], color: [0.86, 0.2, 0.18], width: 2 },
      { op: "text_box", page: 0, rect: [300, 300, 520, 330], text: "Checked by Pill", size: 12, color: [0.1, 0.1, 0.12] },
      { op: "stamp", page: 0, center: [450, 500], width: 150, text: "APPROVED", color: [0.75, 0.13, 0.13] },
      { op: "signature", page: 0, rect: [80, 650, 250, 700], ink: { kind: "strokes", strokes: [[[0, 20], [20, 0], [40, 30], [60, 5]]], pad: [480, 180], width: 2.5 } },
      { op: "set_field", name: "name", value: "Ada Lovelace" },
      { op: "insert_blank", at: 1, count: 1 },
      { op: "rotate", pages: [1], degrees: 90 },
    ];
    const out = g.apply_pdf_ops(base, JSON.stringify({ ops, date: "2026-12-18T10:00:00Z" }));
    assert.ok(out.bytes instanceof Uint8Array && out.bytes.length > base.length);
    assert.equal(out.page_count, 2);
    const again = g.inspect_pdf(out.bytes);
    assert.equal(again.page_count, 2);
    const kinds = again.annotations.map((a) => a.subtype).sort();
    for (const k of ["FreeText", "Highlight", "Ink", "Square", "Stamp"]) assert.ok(kinds.includes(k), `${k} in ${kinds}`);
    assert.equal(again.form_fields.find((f) => f.name === "name")?.value, "Ada Lovelace");
    assert.equal(again.pages[1].rotation, 90);

    // Delete and move the file's own marks by the ids inspect gave.
    const sq = again.annotations.find((a) => a.subtype === "Square");
    const moved = g.apply_pdf_ops(out.bytes, JSON.stringify({ ops: [{ op: "move_annot", page: 0, id: sq.id, rect: [100, 320, 300, 400] }] }));
    const m = g.inspect_pdf(moved.bytes).annotations.find((a) => a.id === sq.id || a.subtype === "Square");
    assert.ok(Math.abs(m.rect[0] - 100) < 2, JSON.stringify(m.rect));
    const del = g.apply_pdf_ops(out.bytes, JSON.stringify({ ops: [{ op: "delete_annots", items: [{ page: 0, id: sq.id }] }] }));
    assert.equal(g.inspect_pdf(del.bytes).annotations.some((a) => a.subtype === "Square"), false);
  });

  test("redaction removes the words for good; the diff sees the change; refusals are typed", async () => {
    const g = await import(pathToFileURL(GLUE).href);
    g.initSync({ module: readFileSync(WASM) });
    const base = samplePdf({ field: false });
    const red = g.apply_pdf_ops(base, JSON.stringify({ ops: [{ op: "redact", areas: [{ page: 0, rects: [[60, 70, 560, 100]] }] }] }));
    assert.equal(red.mode, "rewrite");
    assert.ok(!Buffer.from(red.bytes).toString("latin1").includes("SECRET-42"), "the redacted words are gone from the bytes");
    const d = g.diff_pdfs(base, red.bytes);
    assert.equal(d.pages_before, 1);
    assert.ok(d.summary.changes > 0 || d.pages.some((p) => p.status === "changed"), JSON.stringify(d).slice(0, 300));
    let e = null;
    try {
      g.apply_pdf_ops(base, "{not json");
    } catch (x) {
      e = x;
    }
    assert.equal(e?.code, "invalid");
    e = null;
    try {
      g.apply_pdf_ops(base, JSON.stringify({ ops: [{ op: "rotate", pages: [7], degrees: 90 }] }));
    } catch (x) {
      e = x;
    }
    assert.ok(e && typeof e.code === "string" && typeof e.message === "string");
  });
});

// ------------------------------------------------------------------------------------------------- Iter 2D: Acrobat UX

describe("Iter 2D: page orders, zoom presets and the chrome's hygiene", () => {
  test("pages chosen move together into a gap, are kept alone (Extract) or deleted, never every page", () => {
    // One page into a gap: the same as `movedOrder`.
    assert.deepEqual(M.blockMovedOrder(5, [0], 3), M.movedOrder(5, 0, 2));
    assert.deepEqual(M.blockMovedOrder(5, [4], 0), M.movedOrder(5, 4, 0));
    // Several, kept in their order, wherever they were.
    assert.deepEqual(M.blockMovedOrder(6, [1, 4], 0), [1, 4, 0, 2, 3, 5]);
    assert.deepEqual(M.blockMovedOrder(6, [4, 1, 1], 6), [0, 2, 3, 5, 1, 4]);
    assert.deepEqual(M.blockMovedOrder(6, [0, 1], 4), [2, 3, 0, 1, 4, 5]);
    // Nothing moves: dropped where they are, every page, none, out of range.
    assert.equal(M.blockMovedOrder(5, [2], 2), null);
    assert.equal(M.blockMovedOrder(5, [2], 3), null);
    assert.equal(M.blockMovedOrder(3, [0, 1, 2], 0), null);
    assert.equal(M.blockMovedOrder(3, [], 0), null);
    assert.equal(M.blockMovedOrder(3, [7, -1], 0), null);
    // Extract and delete.
    assert.deepEqual(M.keptOrder(5, [3, 1, 3]), [1, 3]);
    assert.equal(M.keptOrder(3, [0, 1, 2]), null, "keeping every page changes nothing");
    assert.equal(M.keptOrder(3, []), null);
    assert.deepEqual(M.deletedPagesOrder(5, [0, 4]), [1, 2, 3]);
    assert.equal(M.deletedPagesOrder(2, [0, 1]), null, "a PDF keeps one page at least");
    assert.equal(M.deletedPagesOrder(2, [9]), null);
    assert.deepEqual(M.ZOOM_PRESETS, [0.5, 0.75, 1, 1.25, 1.5, 2]);
  });

  const iter2 = ["adapters/PdfAdapter.tsx", "pdf/PdfPageOverlay.tsx", "pdf/PdfPageOrganizer.tsx", "pdf/PdfViewTools.tsx", "pdf/PdfEditToolbar.tsx", "pdf/pdfThumbs.ts"];

  test("no HTML5 drag and drop or boolean spellcheck; a drag is Pointer Events, one step through set_pages", () => {
    for (const f of iter2) {
      const c = code(f);
      assert.doesNotMatch(c, /\bdraggable=\{/, `${f}: no boolean draggable`);
      assert.doesNotMatch(c, /\bspellcheck=\{/, `${f}: no boolean spellcheck`);
      assert.doesNotMatch(c, /\bon(Drag|Drop)[A-Z]?\w*=/, `${f}: no HTML5 drag events`);
    }
    const org = code("pdf/PdfPageOrganizer.tsx");
    assert.match(org, /onPointerMove=\{onMove\}/);
    assert.match(org, /const order = blockMovedOrder\(count\(\), d\.pages, g\);\s*void stageOrder\(order,/);
    assert.match(org, /c\.stage\(\{ op: "set_pages", order \}, label\)/);
    // A finger drags from the grip; a press that never moves still goes to its page.
    assert.match(org, /if \(touch && !target\?\.closest\?\.\("\.pdfe-thumb-grip"\)\) return;/);
    assert.match(org, /list\?\.setPointerCapture\?\.\(e\.pointerId\);/);
    // Step 4 P2-1: a held press is let go wherever it is released (the document hears it), never left to make a drag.
    assert.match(org, /document\.addEventListener\("pointerup", onRelease, true\);\s*document\.addEventListener\("pointercancel", onRelease, true\);/);
    assert.match(org, /if \(e\.pointerType !== "touch" && e\.buttons === 0\) return endDrag\(false\);/);
    const ov = code("pdf/PdfPageOverlay.tsx");
    assert.match(ov, /document\.addEventListener\("pointerup", release, true\);\s*document\.addEventListener\("pointercancel", release, true\);/);
    assert.match(ov, /<Show when=\{a\(\)\.editable && \(a\(\)\.subtype === "Text" \|\| a\(\)\.subtype === "FreeText"\)\}>/, "Edit only on a note the engine can edit");
  });

  test("the words bar shows only in Select while editing; markup tools keep marking on release; reading is untouched", () => {
    const o = code("pdf/PdfPageOverlay.tsx");
    assert.match(o, /if \(untrack\(tool\) !== "select" \|\| !untrack\(c\.canEdit\) \|\| untrack\(typing\) \|\| pressing\) return void setPicked\(null\);/);
    assert.match(o, /if \(rects\.length === 0 \|\| !textTool\(\)\) return;/, "the markup tools' own marking stays");
    // Marking from the bar never leaves Select (place() switches tools only for marks placed one at a time).
    const c = code("pdf/pdfEditController.ts");
    assert.match(c, /const SELECT_AFTER: ReadonlySet<PdfTool> = new Set\(\["text", "note", "rect", "arrow", "stamp", "sign"\]\);/);
    // Reading never mounts the overlay, and the read path's own selection is the adapter's, untouched while editing.
    const a = code("adapters/PdfAdapter.tsx");
    assert.match(a, /<Show when=\{edit\.active\(\) && size\(\)\}>\{\(sz\) => <PdfPageOverlay/);
    assert.match(a, /if \(props\.readOnly \|\| drag\(\) \|\| !pageBox \|\| edit\.active\(\)\) return;/);
    // Select hands the page's words to the text layer: only marks, handles and bars take presses.
    const css = readFileSync(resolve(PDFDIR, "pdf-editor.css"), "utf8");
    assert.match(css, /\.pdfe-overlay:is\(\[data-tool="select"\],\[data-tool="highlight"\],\[data-tool="underline"\],\[data-tool="strike"\]\)\{pointer-events:none\}/);
  });

  test("the new chrome: hover only where it hovers, focus rings on keys alone, pills and soft panels, no glyph stand-ins", () => {
    const css = readFileSync(resolve(PDFDIR, "pdf-editor.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    // Every :hover sits inside @media (hover:hover).
    let depth = 0;
    let hoverBlock = -1;
    const rules = css.split(/(?=[{}])|(?<=[{}])/);
    let selector = "";
    for (const part of rules) {
      if (part === "{") {
        if (/@media \(hover:hover\)/.test(selector)) hoverBlock = depth;
        if (/:hover/.test(selector) && !/@media/.test(selector)) assert.ok(hoverBlock >= 0 && depth > hoverBlock, `:hover outside @media (hover:hover): ${selector.trim()}`);
        depth++;
        selector = "";
      } else if (part === "}") {
        depth--;
        if (depth === hoverBlock) hoverBlock = -1;
        selector = "";
      } else selector += part;
    }
    // Outlines on the new controls only for :focus-visible.
    for (const m of css.matchAll(/([^{}]+)\{[^{}]*outline:2px[^{}]*\}/g)) {
      if (/pdfe-(menu|pop|rail|act|zoom|thumb)/.test(m[1])) assert.match(m[1], /:focus-visible/, m[1]);
    }
    // A floating row of discs is a capsule round them, Find's one row a pill, a menu of rows a soft panel: none has a line.
    for (const [sel, corner] of [[".pdfe-sel-actions,.pdfe-pop{", "calc(var(--pdfe-act)/2 + 4px)"], [".pdfe-menu{", "var(--u-r-panel)"], [".pdfe-find{", "var(--u-r-pill)"]]) {
      const rule = css.slice(css.indexOf(sel), css.indexOf("}", css.indexOf(sel)));
      assert.ok(rule.includes(`border-radius:${corner}`), `${sel} ${rule}`);
      assert.doesNotMatch(rule, /border:1px|inset 0 0 0 1px/, sel);
    }
    assert.doesNotMatch(css, /\.pdfe-mark-del/, "no round × on a file's mark");
    // Step 4 M3: the page's own chrome floats on the panel's tone: the hidden-redactions line a soft panel, the markup
    // tool's button a pill.
    for (const [sel, corner] of [[".pdfe-hidden-redactions{", "var(--u-r-window)"], [".pdfe-mark-words{", "var(--u-r-pill)"]]) {
      // The rule of its own (a line of its own), not a selector that ends with it.
      const at = css.indexOf(`\n${sel}`) + 1;
      const rule = css.slice(at, css.indexOf("}", at));
      assert.ok(rule.includes(`border-radius:${corner};background-color:var(--u-panel);color:var(--u-text)`), `${sel} ${rule}`);
    }
    const o = code("pdf/PdfPageOverlay.tsx");
    assert.doesNotMatch(o, />\s*×\s*</, "no glyph standing in for an icon");
    assert.doesNotMatch(code("pdf/PdfViewTools.tsx"), /▾/);
    // The primary fill's words are never overridden here.
    assert.doesNotMatch(css, /\.is-primary[^{]*\{[^}]*color:/);
  });
});

// #39958: a PDF opened over a pill.link relay alone (no direct HTTP stream: the iOS and iPadOS Capacitor shell, Android
// and the PWA, the desktop Tauri shell) is read by range under a `local:range-N` address (`localBytes.ts`). Edit and
// Compare read it whole as `PdfAdapter`'s `readBytesFor` does; only an address held now is one, and `isSafeFileUrl`
// still refuses every `local:` address (nothing a browser may link to, fetch or save).
const RELAY_SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const relaySolid = await import(RELAY_SOLID);
const RELAY_HOST = "__pdfRelayTestHost";
// One `loadMany`: `RCl.PdfRefusal` and `RS.PDF_MOST_BYTES` are the very ones `RC` refuses with and reads.
const [RC, RL, RT, RCl, RS] = await loadMany(["deliverables/pdf/pdfEditController", "deliverables/localBytes", "deliverables/types", "deliverables/pdf/pdfClient", "deliverables/pdf/pdfEditSession"], {
  "solid-js": `import { createEffect, createMemo, createSignal, onCleanup, untrack } from ${JSON.stringify(RELAY_SOLID)};`,
  // The surface's host, without a page: a store for bytes (so Edit is offered) and no question asked.
  "../hostContext": `const useDeliverableHost = () => globalThis.${RELAY_HOST} ?? null; const confirmDiscard = async (host, words) => host?.confirm ? host.confirm(words) : true; const isSaveConflict = (e) => typeof e === "object" && e !== null && e.conflict === true;`,
});

describe("#39958 PDF Edit and Compare over a pill.link relay (local:range-N)", () => {
  const UUID = "0f8fad5b-d9cb-469f-a165-70867728950e";
  const SURFACES = [
    ["iOS / iPadOS Capacitor", { protocol: "capacitor:", host: "localhost", hostname: "localhost", origin: "capacitor://localhost", href: "capacitor://localhost/index.html" }],
    ["macOS / Linux Tauri", { protocol: "tauri:", host: "localhost", hostname: "localhost", origin: "tauri://localhost", href: "tauri://localhost/index.html" }],
    ["Android Capacitor", { protocol: "https:", host: "localhost", hostname: "localhost", origin: "https://localhost", href: "https://localhost/" }],
    ["PWA / desktop web on the relay", { protocol: "https:", host: "app.pill.link", hostname: "app.pill.link", origin: "https://app.pill.link", href: "https://app.pill.link/" }],
  ];
  const atLocation = async (loc, fn) => {
    const had = Object.getOwnPropertyDescriptor(globalThis, "location");
    Object.defineProperty(globalThis, "location", { value: loc, configurable: true, writable: true });
    try {
      return await fn();
    } finally {
      if (had) Object.defineProperty(globalThis, "location", had);
      else delete globalThis.location;
    }
  };

  /**
   * A range read over the line, as `files/relayRange.ts` gives one: counts its whole reads and its closing, and keeps the
   * signal each probe (`probeSignals`) and whole read (`signals`) was handed.
   */
  const relayRange = (bytes) => {
    const r = {
      whole: 0,
      closed: 0,
      signals: [],
      probeSignals: [],
      probe: async (signal) => (r.probeSignals.push(signal), { size: bytes.length, mime: "application/pdf", block0: bytes.slice(0, 64) }),
      readRange: async (start, end) => bytes.slice(start, end),
      readAll: async (signal) => (r.signals.push(signal), r.whole++, new Blob([bytes], { type: "application/pdf" })),
    };
    return r;
  };
  const hold = (list) => {
    const range = relayRange(enc(list));
    const url = RL.holdLocalRange(range, () => range.closed++);
    return { url, range };
  };
  /**
   * A range read that says it is `size` bytes long (no such buffer is made): its whole read, were it ever made, gives
   * `list`'s bytes, and is counted.
   */
  const holdSized = (size, list = ["base"]) => {
    const range = relayRange(enc(list));
    const probe = range.probe;
    range.probe = async (signal) => ({ ...(await probe(signal)), size });
    const url = RL.holdLocalRange(range, () => range.closed++);
    return { url, range };
  };
  /** The refusal a PDF larger than the engine opens is met with, before any byte of it is read whole. */
  const tooLarge = (e) => {
    assert.ok(e instanceof RCl.PdfRefusal, `a PdfRefusal, not ${e?.name}`);
    assert.equal(e.code, "too_large");
    assert.equal(e.opIndex, null);
    assert.equal(e.message, RS.PDF_SESSION_WORDS.tooLarge);
    return true;
  };

  /**
   * The editor on a view whose `readBytes` is `PdfAdapter.readBytesFor`'s: what is held here (`readHeldPdfBytes`), then a GET.
   * `engine.asked` counts `engineOf()` calls; `engine.inspected` its `inspect()`s, `engine.calls` its `apply()`s.
   * `dispose` also aborts `wholeSignal` as `PdfAdapter`'s `onCleanup` does; that production abort is pinned in relay-range-stream.test.mjs.
   */
  function relayController({ fileUrl, placement = "full", compareWith = null, streamed = new Map(), revision = { id: "rev_2", sha256: null } }) {
    const engine = fakeEngine();
    engine.asked = 0;
    engine.diffs = [];
    engine.diff = async (before, after) => {
      engine.diffs.push([dec(before), dec(after)]);
      return { pages: [{ status: "added", before: null, after: 1 }], changes: [] };
    };
    const reads = [];
    const fetched = [];
    const compared = [];
    const wholeReads = new AbortController();
    const readBytesFor = async (url) => {
      const held = await RC.readHeldPdfBytes(url, wholeReads.signal);
      if (held) return held;
      return RC.sharedPdfBytes.read(url, async () => {
        fetched.push(url);
        const b = streamed.get(url);
        if (!b) throw Object.assign(new Error("The PDF did not load (404)"), { status: 404 });
        return b;
      });
    };
    globalThis[RELAY_HOST] = { saveSink: sink(), toolsMount: () => null };
    const view = {
      props: {
        deliverable: { id: "del_pdf_relay", name: "contract.pdf", media_type: "application/pdf" },
        revision,
        fileUrl,
        placement,
        readOnly: false,
        onSaveStateChange: () => {},
        compareWith,
        onCompareChanges: (c) => compared.push(c),
      },
      page: () => 0,
      go: () => {},
      scale: () => 1,
      readBytes: (url) => (reads.push(url), readBytesFor(url)),
      showBytes: () => {},
    };
    let ctl;
    const dispose = relaySolid.createRoot((d) => {
      ctl = RC.createPdfEditController(view, () => (engine.asked++, engine));
      return d;
    });
    delete globalThis[RELAY_HOST];
    relaySolid.flush();
    return { ctl, engine, reads, fetched, compared, wholeSignal: wholeReads.signal, dispose: () => (dispose(), wholeReads.abort()) };
  }
  const settle = async () => {
    for (let i = 0; i < 8; i++) {
      await new Promise((r) => setTimeout(r, 0));
      relaySolid.flush();
    }
  };

  for (const [surface, loc] of SURFACES) {
    test(`isReadablePdfUrl under ${surface}: a range read held now, and what isSafeFileUrl takes; nothing else`, () =>
      atLocation(loc, () => {
        const { url, range } = hold(["base"]);
        assert.match(url, /^local:range-\d+$/);
        assert.equal(RC.isReadablePdfUrl(url), true, "a relay PDF held now");
        assert.equal(RT.isSafeFileUrl(url), false, "never a browser-linkable address");
        assert.equal(RC.isReadablePdfUrl("/files/stream/tkt_1"), true);
        assert.equal(RC.isReadablePdfUrl("https://docs.example/contract.pdf"), true);
        assert.equal(RC.isReadablePdfUrl(`blob:${loc.origin}/${UUID}`), true, "its own blob");
        for (const bad of ["local:range-999999", "local:svg-1", "local:range-", "local:range-1x", "javascript:alert(1)", `blob:https://evil.example/${UUID}`, "", null, undefined, 7, {}]) assert.equal(RC.isReadablePdfUrl(bad), false, String(bad));
        RL.dropLocalFile(url);
        assert.equal(range.closed, 1, "let go: its range read closed");
        assert.equal(RC.isReadablePdfUrl(url), false, "a dropped handle is never readable again");
      }));
  }

  test("an SVG held on this device (local:svg-N) is never a readable PDF address", () => {
    const svg = RL.holdLocalFile(new Blob(["<svg xmlns='http://www.w3.org/2000/svg'/>"], { type: "image/svg+xml" }), { name: "x.svg" });
    assert.match(svg, /^local:svg-\d+$/);
    assert.equal(RC.isReadablePdfUrl(svg), false);
    assert.equal(RT.isSafeFileUrl(svg), false);
    RL.dropLocalFile(svg);
  });

  test("the guard is wired into Edit and Compare, isSafeFileUrl stays as it was", () => {
    const c = code("pdf/pdfEditController.ts");
    assert.match(c, /import \{ localFileOf, localRangeOf, readHeldBounded \} from "\.\.\/localBytes";/);
    assert.match(c, /export function isReadablePdfUrl\(url: unknown\): url is string \{\s*return isSafeFileUrl\(url\) \|\| \(typeof url === "string" && Boolean\(localRangeOf\(url\)\)\);\s*\}/);
    // A session kept live across Edit off and on (instant auto-save keeps its undo) reads nothing again.
    assert.match(c, /if \(!live && !isReadablePdfUrl\(url\)\) return void setNotice\("This file's address can't be opened"\);/);
    assert.match(c, /other && mine && isReadablePdfUrl\(other\) && isReadablePdfUrl\(mine\) \? JSON\.stringify\(\[other, mine\]\) : ""/);
    assert.doesNotMatch(c, /isSafeFileUrl\(other\)|isSafeFileUrl\(mine\)|!isSafeFileUrl\(url\)/);
    assert.doesNotMatch(code("types.ts"), /local:|localBytes|localRangeOf/, "isSafeFileUrl knows nothing of local: addresses");
  });

  test("PdfAdapter's readBytesFor reads what is held here through readHeldPdfBytes, never readAll of its own", () => {
    const a = code("adapters/PdfAdapter.tsx");
    assert.match(a, /import \{ createPdfEditController, isOversizedPdfRevision, readHeldPdfBytes, sharedPdfBytes \} from "\.\.\/pdf\/pdfEditController";/);
    const start = a.indexOf("const readBytesFor = async (url: string, allowRemint: boolean, signal: AbortSignal = wholeReads.signal)");
    assert.ok(start > 0, "readBytesFor is there");
    const body = a.slice(start, a.indexOf("\n  };", start));
    assert.match(body, /const held = await readHeldPdfBytes\(url, signal\);\s*if \(held\) return held;/);
    assert.ok(body.indexOf("readHeldPdfBytes(") < body.indexOf("sharedPdfBytes.read("), "what is held here comes before any GET");
    assert.doesNotMatch(body, /readAll\(|localFileOf\(|localRangeOf\(/, "no whole read of its own");
    // The view still opens a large relay PDF by range (`probe` and its parts), never through the size guard.
    assert.match(a, /const ranged = localRangeOf\(url\);\s*if \(ranged\) \{/);
    assert.match(a, /const local = localFileOf\(url\);\s*if \(local\) \{/);
  });

  test("PDF_MOST_BYTES is the engine's own BYTES_MOST (256 MiB)", () => {
    assert.equal(RS.PDF_MOST_BYTES, 256 << 20);
    assert.equal(S.PDF_MOST_BYTES, 256 << 20);
    const api = readFileSync(resolve(APP, "../../crates/pdf-wasm/src/api.rs"), "utf8");
    const m = api.match(/pub const BYTES_MOST: usize = (\d+) << (\d+);/);
    assert.ok(m, "BYTES_MOST in crates/pdf-wasm/src/api.rs");
    assert.equal(RS.PDF_MOST_BYTES, Number(m[1]) * 2 ** Number(m[2]));
  });

  test("readHeldPdfBytes: up to the most read whole once; past it refused unread; not held is null", async () => {
    const fits = hold(["base", "rect"]);
    const exact = enc(["base", "rect"]).length;
    const atMost = holdSized(RS.PDF_MOST_BYTES);
    const over = holdSized(RS.PDF_MOST_BYTES + 1);
    const bytes = enc(["blob"]);
    const blob = RL.holdLocalFile(new Blob([bytes], { type: "application/pdf" }), { name: "x.pdf" });
    const signal = new AbortController().signal;
    try {
      assert.deepEqual(dec(await RC.readHeldPdfBytes(fits.url, signal, exact)), ["base", "rect"], "size === most: read");
      assert.equal(fits.range.whole, 1, "read whole once");
      assert.deepEqual(dec(await RC.readHeldPdfBytes(atMost.url, signal)), ["base"], "size === PDF_MOST_BYTES: read");
      assert.equal(atMost.range.whole, 1);

      await assert.rejects(RC.readHeldPdfBytes(over.url, signal), tooLarge);
      assert.equal(over.range.whole, 0, "past the most: never read whole");
      await assert.rejects(RC.readHeldPdfBytes(fits.url, signal, exact - 1), tooLarge);
      assert.equal(fits.range.whole, 1, "one byte past a smaller most: not read again");

      assert.deepEqual(dec(await RC.readHeldPdfBytes(blob, signal, bytes.length)), ["blob"], "a held Blob as large as the most");
      await assert.rejects(RC.readHeldPdfBytes(blob, signal, bytes.length - 1), tooLarge, "a held Blob past the most");

      for (const url of ["/files/stream/tkt_1", "https://docs.example/contract.pdf", "local:range-999999", "local:svg-1"]) assert.equal(await RC.readHeldPdfBytes(url, signal), null, url);
      assert.equal(fits.range.whole + atMost.range.whole + over.range.whole, 2, "an address not held reads nothing held");

      const stop = new AbortController();
      stop.abort();
      const aborted = hold(["base"]);
      await assert.rejects(RC.readHeldPdfBytes(aborted.url, stop.signal), (e) => e?.name === "AbortError");
      assert.equal(aborted.range.whole, 0, "stopped: never read whole");
      RL.dropLocalFile(aborted.url);
    } finally {
      for (const u of [fits.url, atMost.url, over.url, blob]) RL.dropLocalFile(u);
    }
  });

  for (const [surface, loc] of SURFACES) {
    test(`Edit refuses a relay PDF past PDF_MOST_BYTES before reading it whole under ${surface}`, () =>
      atLocation(loc, async () => {
        const { url, range } = holdSized(RS.PDF_MOST_BYTES + 1);
        const h = relayController({ fileUrl: url });
        try {
          await h.ctl.enter();
          relaySolid.flush();
          assert.equal(h.ctl.phase(), "off");
          assert.equal(h.ctl.notice(), S.PDF_SESSION_WORDS.tooLarge);
          assert.deepEqual(h.reads, [url]);
          assert.equal(range.whole, 0, "never read whole");
          assert.deepEqual(h.fetched, [], "never a fetch");
          assert.equal(h.engine.asked, 0, "the engine never asked");
          assert.equal(h.engine.inspected, 0, "nothing inspected");
          assert.equal(h.engine.calls.length, 0, "nothing applied");
        } finally {
          h.dispose();
          RL.dropLocalFile(url);
        }
      }));
  }

  test("Compare with a side past PDF_MOST_BYTES: that side never read whole, no diff, its changes null", async () => {
    const big = holdSized(RS.PDF_MOST_BYTES + 1);
    const newer = hold(["base", "rect"]);
    for (const [other, mine] of [
      [big.url, newer.url],
      [newer.url, big.url],
    ]) {
      const h = relayController({ fileUrl: mine, placement: "compare", compareWith: { fileUrl: other } });
      try {
        await settle();
        assert.deepEqual(h.engine.diffs, [], "no diff");
        assert.deepEqual(h.compared, [null], "Compare's changes: none to show");
        assert.deepEqual(h.fetched, []);
        assert.deepEqual(h.reads, [], "neither side read: both are known to fit first");
        assert.equal(big.range.whole, 0, "the side past the most is never read whole");
        assert.equal(newer.range.whole, 0, "nor is the side that fits, in either order");
      } finally {
        h.dispose();
      }
    }
    assert.equal(big.range.whole, 0, "the side past the most is never read whole");
    assert.equal(newer.range.whole, 0);
    assert.equal(RC.sharedPdfBytes.size, 0);
    RL.dropLocalFile(big.url);
    RL.dropLocalFile(newer.url);
  });

  for (const [surface, loc] of SURFACES) {
    test(`Edit opens a relay PDF read whole from its range read under ${surface}`, () =>
      atLocation(loc, async () => {
        const { url, range } = hold(["base"]);
        const h = relayController({ fileUrl: url });
        try {
          assert.equal(h.ctl.phase(), "off");
          await h.ctl.enter();
          relaySolid.flush();
          assert.equal(h.ctl.notice(), null, "no refusal of the address");
          assert.equal(h.ctl.phase(), "on", "the editor is open");
          assert.deepEqual(h.reads, [url]);
          assert.equal(range.whole, 1, "read whole once, from the range read");
          assert.deepEqual(h.fetched, [], "never a fetch of a local: address");
          assert.equal(RC.sharedPdfBytes.has(url), false, "a range read is never held in the shared cache");
        } finally {
          h.dispose();
          RL.dropLocalFile(url);
        }
      }));
  }

  for (const [why, addr] of [
    ["never held", () => "local:range-999999"],
    [
      "let go",
      () => {
        const { url } = hold(["base"]);
        RL.dropLocalFile(url);
        return url;
      },
    ],
    ["an SVG's", () => "local:svg-1"],
  ]) {
    test(`Edit refuses a local: address ${why}, as before`, async () => {
      const url = addr();
      const h = relayController({ fileUrl: url });
      try {
        await h.ctl.enter();
        relaySolid.flush();
        assert.equal(h.ctl.notice(), "This file's address can't be opened");
        assert.equal(h.ctl.phase(), "off");
        assert.deepEqual(h.reads, [], "nothing read");
        assert.equal(h.engine.asked, 0, "the engine never asked");
        assert.equal(h.engine.inspected, 0, "nothing inspected");
        assert.equal(h.engine.calls.length, 0, "nothing applied");
      } finally {
        h.dispose();
      }
    });
  }

  test("Compare diffs two relay PDFs held now, and a relay PDF beside a streamed one", async () => {
    const older = hold(["base"]);
    const newer = hold(["base", "rect"]);
    const h = relayController({ fileUrl: newer.url, placement: "compare", compareWith: { fileUrl: older.url } });
    try {
      await settle();
      assert.deepEqual(h.engine.diffs, [[["base"], ["base", "rect"]]], "one diff, the older side first");
      assert.deepEqual(h.compared, [[{ selector: { kind: "page", page_index: 1 }, where: "Page 2", how: "added" }]]);
      assert.equal(older.range.whole, 1);
      assert.equal(newer.range.whole, 1);
      assert.deepEqual(h.fetched, []);
    } finally {
      h.dispose();
    }
    assert.equal(RC.sharedPdfBytes.size, 0, "both sides let go: nothing held in the shared cache");

    const stream = "/files/stream/tkt_relay_mixed";
    const m = relayController({ fileUrl: newer.url, placement: "compare", compareWith: { fileUrl: stream }, streamed: new Map([[stream, enc(["base"])]]) });
    try {
      await settle();
      assert.deepEqual(m.engine.diffs, [[["base"], ["base", "rect"]]]);
      assert.deepEqual(m.fetched, [stream], "the streamed side one GET");
      assert.equal(m.compared.length, 1);
      assert.notEqual(m.compared[0], null);
    } finally {
      m.dispose();
    }
    assert.equal(RC.sharedPdfBytes.size, 0);
    RL.dropLocalFile(older.url);
    RL.dropLocalFile(newer.url);
  });

  test("Compare never diffs when a side is a local: address not held", async () => {
    const newer = hold(["base", "rect"]);
    const gone = hold(["base"]);
    RL.dropLocalFile(gone.url);
    for (const other of ["local:range-999999", gone.url, "local:svg-1"]) {
      const h = relayController({ fileUrl: newer.url, placement: "compare", compareWith: { fileUrl: other } });
      try {
        await settle();
        assert.deepEqual(h.engine.diffs, [], other);
        assert.deepEqual(h.reads, [], other);
        assert.deepEqual(h.compared, [], other);
      } finally {
        h.dispose();
      }
    }
    assert.equal(newer.range.whole, 0, "the side held is never read for a Compare that can't be made");
    RL.dropLocalFile(newer.url);
  });
  // ------------------------------------------------------------------ size guard follow-ups (M1, M2, M3)

  test("readHeldPdfBytes hands its signal to the range read's whole read, and a stop mid-read is honoured", async () => {
    const fits = hold(["base"]);
    try {
      const signal = new AbortController().signal;
      await RC.readHeldPdfBytes(fits.url, signal);
      assert.equal(fits.range.probeSignals[0], signal, "the probe is handed the very signal");
      assert.equal(fits.range.signals.length, 1);
      assert.equal(fits.range.signals[0], signal, "readAll is handed the very signal");
    } finally {
      RL.dropLocalFile(fits.url);
    }

    // Stopped while the whole read is under way (its probe done, so the check after the probe lets it through).
    const slow = hold(["base"]);
    let release;
    const gate = new Promise((r) => (release = r));
    const readAll = slow.range.readAll;
    let began;
    const reading = new Promise((r) => (began = r));
    slow.range.readAll = async (signal) => {
      began();
      await gate;
      return readAll(signal);
    };
    const stop = new AbortController();
    try {
      const read = RC.readHeldPdfBytes(slow.url, stop.signal);
      await reading;
      assert.equal(stop.signal.aborted, false, "not stopped before the whole read began");
      stop.abort();
      release();
      await assert.rejects(read, (e) => e?.name === "AbortError");
      assert.equal(slow.range.signals[0], stop.signal, "the whole read was handed the signal that stopped it");
      assert.equal(slow.range.signals[0].aborted, true);
    } finally {
      RL.dropLocalFile(slow.url);
    }
  });

  // The view's abort on cleanup (`onCleanup(() => wholeReads.abort())`) is PdfAdapter's, pinned in relay-range-stream.test.mjs;
  // here only that both reads carry that signal.
  test("Edit and Compare read a relay PDF whole with the view's own signal", async () => {
    const one = hold(["base"]);
    const h = relayController({ fileUrl: one.url });
    try {
      await h.ctl.enter();
      relaySolid.flush();
      assert.equal(h.ctl.phase(), "on");
      assert.equal(one.range.signals.length, 1);
      assert.equal(one.range.signals[0], h.wholeSignal, "Edit's whole read carries the view's very signal");
    } finally {
      h.dispose();
    }
    RL.dropLocalFile(one.url);

    const older = hold(["base"]);
    const newer = hold(["base", "rect"]);
    const c = relayController({ fileUrl: newer.url, placement: "compare", compareWith: { fileUrl: older.url } });
    try {
      await settle();
      assert.equal(c.engine.diffs.length, 1);
      assert.equal(older.range.signals.length, 1);
      assert.equal(older.range.signals[0], c.wholeSignal, "Compare's older side carries the view's very signal");
      assert.equal(newer.range.signals.length, 1);
      assert.equal(newer.range.signals[0], c.wholeSignal, "and its newer side");
    } finally {
      c.dispose();
    }
    RL.dropLocalFile(older.url);
    RL.dropLocalFile(newer.url);
  });

  test("assertHeldPdfFits: a held side is known to fit by its size alone; nothing held is let through unread", async () => {
    const signal = new AbortController().signal;
    const fits = hold(["base", "rect"]);
    const exact = enc(["base", "rect"]).length;
    const atMost = holdSized(RS.PDF_MOST_BYTES);
    const over = holdSized(RS.PDF_MOST_BYTES + 1);
    const bytes = enc(["blob"]);
    const blob = RL.holdLocalFile(new Blob([bytes], { type: "application/pdf" }), { name: "x.pdf" });
    try {
      await RC.assertHeldPdfFits(fits.url, signal, exact);
      await assert.rejects(RC.assertHeldPdfFits(fits.url, signal, exact - 1), tooLarge);
      await RC.assertHeldPdfFits(atMost.url, signal);
      await assert.rejects(RC.assertHeldPdfFits(over.url, signal), tooLarge);
      assert.equal(fits.range.probeSignals.length, 2, "probed each time");
      assert.equal(fits.range.probeSignals[0], signal, "with the very signal");
      assert.equal(fits.range.whole + atMost.range.whole + over.range.whole, 0, "never read whole");

      await RC.assertHeldPdfFits(blob, signal, bytes.length);
      await assert.rejects(RC.assertHeldPdfFits(blob, signal, bytes.length - 1), tooLarge);

      const realFetch = globalThis.fetch;
      let fetches = 0;
      globalThis.fetch = async () => (fetches++, new Response(""));
      try {
        for (const url of ["/files/stream/tkt_1", "https://docs.example/contract.pdf", "local:range-999999", "local:svg-1"]) assert.equal(await RC.assertHeldPdfFits(url, signal, 0), undefined, url);
      } finally {
        globalThis.fetch = realFetch;
      }
      assert.equal(fetches, 0, "an address not held here is never fetched");

      const stop = new AbortController();
      stop.abort();
      await assert.rejects(RC.assertHeldPdfFits(fits.url, stop.signal), (e) => e?.name === "AbortError");
      await assert.rejects(RC.assertHeldPdfFits(over.url, stop.signal), (e) => e?.name === "AbortError", "stopped before its size is weighed");
    } finally {
      for (const u of [fits.url, atMost.url, over.url, blob]) RL.dropLocalFile(u);
    }
  });

  test("Compare with a relay side past PDF_MOST_BYTES beside a streamed side: nothing read, nothing fetched", async () => {
    const big = holdSized(RS.PDF_MOST_BYTES + 1);
    const stream = "/files/stream/tkt_relay_big_mixed";
    for (const [other, mine] of [
      [big.url, stream],
      [stream, big.url],
    ]) {
      const h = relayController({ fileUrl: mine, placement: "compare", compareWith: { fileUrl: other }, streamed: new Map([[stream, enc(["base"])]]) });
      try {
        await settle();
        assert.deepEqual(h.fetched, [], "the streamed side is never fetched");
        assert.deepEqual(h.reads, []);
        assert.deepEqual(h.compared, [null]);
        assert.deepEqual(h.engine.diffs, []);
      } finally {
        h.dispose();
      }
    }
    assert.equal(big.range.whole, 0);
    assert.equal(RC.sharedPdfBytes.size, 0);
    RL.dropLocalFile(big.url);
  });

  test("Compare let go while a side's size is being probed: the probe is stopped, nothing read, nothing lands", async () => {
    const older = hold(["base"]);
    const newer = hold(["base", "rect"]);
    let release;
    const gate = new Promise((r) => (release = r));
    const probe = older.range.probe;
    older.range.probe = async (signal) => {
      const got = await probe(signal);
      await gate;
      return got;
    };
    const h = relayController({ fileUrl: newer.url, placement: "compare", compareWith: { fileUrl: older.url } });
    await settle();
    assert.equal(older.range.probeSignals.length, 1, "probing");
    assert.equal(older.range.probeSignals[0].aborted, false);
    assert.deepEqual(h.compared, [], "nothing yet");
    h.dispose();
    const landed = h.compared.length;
    assert.equal(older.range.probeSignals[0].aborted, true, "the probe's signal is stopped with Compare");
    release();
    await settle();
    assert.equal(h.compared.length, landed, "no changes land from a Compare let go");
    assert.ok(h.compared.every((c) => c === null));
    assert.deepEqual(h.reads, [], "neither side read");
    assert.deepEqual(h.engine.diffs, []);
    assert.equal(older.range.whole + newer.range.whole, 0);
    assert.equal(RC.sharedPdfBytes.size, 0);
    RL.dropLocalFile(older.url);
    RL.dropLocalFile(newer.url);
  });

  test("isOversizedPdfRevision: only a finite recorded size past the most", () => {
    assert.equal(RC.isOversizedPdfRevision({ byte_size: RS.PDF_MOST_BYTES }), false, "=== most");
    assert.equal(RC.isOversizedPdfRevision({ byte_size: RS.PDF_MOST_BYTES + 1 }), true, "most + 1");
    assert.equal(RC.isOversizedPdfRevision({ byte_size: 11 }, 10), true, "a smaller most");
    assert.equal(RC.isOversizedPdfRevision({ byte_size: 10 }, 10), false);
    for (const r of [null, undefined, {}, { byte_size: null }, { byte_size: undefined }, { byte_size: Number.NaN }, { byte_size: Number.POSITIVE_INFINITY }, { byte_size: "300000000" }]) assert.equal(RC.isOversizedPdfRevision(r), false, JSON.stringify(r) ?? String(r));
  });

  test("Edit refuses a streamed revision recorded past PDF_MOST_BYTES before reading a byte; at the most it opens", async () => {
    const stream = "/files/stream/tkt_big_edit";
    const big = relayController({ fileUrl: stream, streamed: new Map([[stream, enc(["base"])]]), revision: { id: "rev_big", sha256: null, byte_size: RS.PDF_MOST_BYTES + 1 } });
    try {
      await big.ctl.enter();
      relaySolid.flush();
      assert.equal(big.ctl.phase(), "off");
      assert.equal(big.ctl.notice(), S.PDF_SESSION_WORDS.tooLarge);
      assert.deepEqual(big.reads, [], "nothing read");
      assert.deepEqual(big.fetched, [], "nothing fetched");
      assert.equal(big.engine.asked, 0, "the engine never asked");
      assert.equal(big.engine.inspected, 0, "nothing inspected");
      assert.equal(big.engine.calls.length, 0, "nothing applied");
    } finally {
      big.dispose();
    }

    const fits = relayController({ fileUrl: stream, streamed: new Map([[stream, enc(["base"])]]), revision: { id: "rev_most", sha256: null, byte_size: RS.PDF_MOST_BYTES } });
    try {
      await fits.ctl.enter();
      relaySolid.flush();
      assert.equal(fits.ctl.notice(), null);
      assert.equal(fits.ctl.phase(), "on", "a revision as large as the most opens");
      assert.deepEqual(fits.reads, [stream]);
      assert.deepEqual(fits.fetched, [stream]);
      assert.equal(fits.engine.asked, 1, "the engine asked for once");
      assert.equal(fits.engine.inspected, 1, "the open inspected once");
    } finally {
      fits.dispose();
    }
    assert.equal(RC.sharedPdfBytes.size, 0);
  });

  test("Compare on streamed revisions with either side recorded past PDF_MOST_BYTES: nothing read or fetched", async () => {
    const a = "/files/stream/tkt_cmp_a";
    const b = "/files/stream/tkt_cmp_b";
    const streamed = new Map([
      [a, enc(["base"])],
      [b, enc(["base", "rect"])],
    ]);
    const big = { id: "rev_big", sha256: null, byte_size: RS.PDF_MOST_BYTES + 1 };
    const fits = { id: "rev_fits", sha256: null, byte_size: RS.PDF_MOST_BYTES };
    for (const [why, mineRev, otherRev] of [
      ["this side past the most", big, fits],
      ["the older side past the most", fits, big],
      ["both past the most", big, big],
    ]) {
      for (const [other, mine] of [
        [a, b],
        [b, a],
      ]) {
        const h = relayController({ fileUrl: mine, placement: "compare", compareWith: { fileUrl: other, revision: otherRev }, streamed, revision: mineRev });
        try {
          await settle();
          assert.deepEqual(h.reads, [], why);
          assert.deepEqual(h.fetched, [], why);
          assert.deepEqual(h.compared, [null], why);
          assert.deepEqual(h.engine.diffs, [], why);
          assert.equal(h.engine.asked, 0, why);
          assert.equal(RC.sharedPdfBytes.size, 0, why);
        } finally {
          h.dispose();
        }
      }
    }
    // Both as large as the most: compared as before.
    const h = relayController({ fileUrl: b, placement: "compare", compareWith: { fileUrl: a, revision: fits }, streamed, revision: fits });
    try {
      await settle();
      assert.deepEqual(h.engine.diffs, [[["base"], ["base", "rect"]]]);
      assert.equal(h.engine.asked, 1, "the engine asked for once");
      assert.deepEqual([...h.fetched].sort(), [a, b]);
      assert.notEqual(h.compared[0], null);
    } finally {
      h.dispose();
    }
    assert.equal(RC.sharedPdfBytes.size, 0);
  });

  test("the size guards are wired: Edit and Compare by recorded size, Compare's held sides probed first, the viewer reads by range", () => {
    const c = code("pdf/pdfEditController.ts");
    assert.match(c, /revision: \{ id: string; sha256\?: string \| null; byte_size\?: number \| null \} \| null;/);
    assert.match(c, /compareWith\?: \{ revision\?: \{ byte_size\?: number \| null \} \| null; fileUrl: string \} \| null;/);
    assert.match(c, /if \(!live && !isReadablePdfUrl\(url\)\) return void setNotice\("This file's address can't be opened"\);\s*(\/\/[^\n]*\n\s*)*if \(!live && isOversizedPdfRevision\(untrack\(\(\) => props\.revision\)\)\) return void setNotice\(PDF_SESSION_WORDS\.tooLarge\);\s*setPhase\("opening"\);/);
    assert.match(c, /const \[other, mine\] = JSON\.parse\(key\) as \[string, string\];\s*(\/\/[^\n]*\n\s*)*if \(isOversizedPdfRevision\(untrack\(\(\) => props\.compareWith\?\.revision\)\) \|\| isOversizedPdfRevision\(untrack\(\(\) => props\.revision\)\)\) \{\s*props\.onCompareChanges\?\.\(null\);\s*return;\s*\}\s*const relOther = sharedPdfBytes\.retain\(other\);/);
    assert.match(c, /void Promise\.all\(\[assertHeldPdfFits\(other, stop\.signal\), assertHeldPdfFits\(mine, stop\.signal\)\]\)\s*\.then\(\(\) => \{\s*if \(stale \|\| disposed\) throw new DOMException\("Aborted", "AbortError"\);\s*return Promise\.all\(\[view\.readBytes\(other, stop\.signal\), view\.readBytes\(mine, stop\.signal\)\]\);\s*\}\)/);
    assert.match(c, /stale = true;\s*relOther\(\);\s*relMine\(\);\s*stop\.abort\(\);/);
    const a = code("adapters/PdfAdapter.tsx");
    assert.match(a, /if \(\(untrack\(\(\) => props\.placement\) === "compare" && !isOversizedPdfRevision\(untrack\(\(\) => props\.revision\)\)\) \|\| sharedPdfBytes\.has\(url\)\) \{\s*return readBytesFor\(url, true, superseded\.signal\)/);
  });
});

describe("a form value the engine refuses: one record of it, unsaved while it stands", () => {
  const WHY = "A form field can't hold “東”.";
  const city = { name: "city", type: "text", value: "Tallinn", read_only: false, widgets: [{ page: 0, rect: [0, 0, 100, 50] }] };
  const name = { ...city, name: "name", value: "" };
  const agree = { ...city, name: "agree", type: "checkbox", value: "Off" };
  const refuseHan = (ops) => (ops.some((o) => o.op === "set_field" && String(o.value).includes("東")) ? { code: "op_failed", message: WHY } : null);

  /**
   * The editor opened on a form: what it tells the surface (`last`), what it asks, and its close and its Send as the
   * surface runs them. The engine's bytes name each value they were given (`city=Tartu`); `hold()` keeps its answers until
   * the function it gives is called.
   */
  async function form({ refuse = refuseHan, save = sink(), crashOn } = {}) {
    const engine = fakeEngine({ refuse, crashOn, Refusal: RCl.PdfRefusal });
    const inspect = engine.inspect;
    engine.inspect = async (bytes) => ({ ...(await inspect(bytes)), form_fields: [city, name, agree] });
    let gate = Promise.resolve();
    const hold = () => {
      let release;
      gate = new Promise((r) => (release = r));
      return release;
    };
    const apply = engine.apply;
    engine.apply = async (bytes, ops, date) => {
      await gate;
      const out = await apply(bytes, ops, date);
      return { ...out, bytes: enc([...dec(bytes), ...ops.map((o) => (o.op === "set_field" ? `${o.name}=${o.value}` : o.op === "text_box" ? `text=${o.text}` : o.op))]) };
    };
    const told = [];
    const asked = [];
    const answers = [];
    let close;
    let send;
    globalThis[RELAY_HOST] = { saveSink: save, toolsMount: () => null, guardClose: (fn) => ((close = fn), () => {}), flushEdits: (fn) => ((send = fn), () => {}), confirm: async (w) => (asked.push(w), answers.shift() ?? false) };
    const view = {
      props: { deliverable: { id: "del_form", name: "form.pdf", media_type: "application/pdf" }, revision: { id: "rev_2", sha256: null }, fileUrl: "/files/stream/tkt_form", placement: "full", readOnly: false, onSaveStateChange: (s, d) => told.push([s, d]) },
      page: () => 0,
      go: () => {},
      scale: () => 1,
      readBytes: async () => enc([]),
      showBytes: () => {},
    };
    let ctl;
    const dispose = relaySolid.createRoot((d) => {
      ctl = RC.createPdfEditController(view, () => engine);
      return d;
    });
    delete globalThis[RELAY_HOST];
    await ctl.enter();
    relaySolid.flush();
    assert.equal(ctl.phase(), "on");
    const last = () => {
      const [state, d] = told.at(-1);
      return { state, open: !!d?.openDraft };
    };
    /** A box of the page's, holding `value` and not left yet. */
    const typed = (field, value) => {
      const box = { value };
      const drops = [];
      ctl.setDraft(box, { field, op: () => ({ op: "set_field", name: field, value: box.value }), stage: async () => { if ((await ctl.fillField(field, box.value)) !== "held") ctl.setDraft(box, null); }, drop: () => drops.push(field) });
      return { box, drops };
    };
    const now = (fn) => (relaySolid.flush(), fn());
    /** What the field holds as the staged edits leave it: the last value staged, null when none is. */
    const holds = (field) => ctl.ops().filter((o) => o.op === "set_field" && o.name === field).at(-1)?.value ?? null;
    return { ctl, engine, told, asked, answers, last, typed, now, hold, holds, close: () => close(), send: () => send(), dispose };
  }
  /** The value a stored file holds for a field: the last one written in it. */
  const inFile = (file, field) => file?.list.filter((x) => x.startsWith(`${field}=`)).at(-1)?.slice(field.length + 1) ?? null;
  const turns = async (n = 20) => {
    for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
    relaySolid.flush();
  };
  const SAVED = { state: "saved", open: false };
  const UNSAVED = { state: "unsaved", open: true };
  const EDIT_BOX = { op: "rect", page: 0, rect: [0, 0, 50, 50], color: [1, 0, 0], width: 2 };

  test("a fill says where its value went: staged, refused (kept here), or held (kept nowhere)", async () => {
    const h = await form({ save: sink("conflict") });
    try {
      assert.equal(await h.ctl.fillField("city", "Tallinn"), "staged", "its own value already");
      assert.equal(await h.ctl.fillField("city", "東京"), "refused");
      assert.equal(h.now(() => h.ctl.refusals().get("city").value), "東京");
      assert.equal(await h.ctl.fillField("city", "Tartu"), "staged");
      assert.equal(h.now(() => h.ctl.refusals().size), 0);
      // Changed by someone else meanwhile: editing is held, nothing is taken, nothing is recorded.
      await h.ctl.save();
      assert.equal(h.now(() => h.ctl.conflict()), true);
      assert.equal(await h.ctl.fillField("name", "Ada"), "held");
      const { box } = h.typed("name", "Ada");
      await h.ctl.stageDrafts();
      assert.equal(h.ctl.hasDraft(box), true, "its box holds on to it");
    } finally {
      h.dispose();
    }
  });

  test("refused: unsaved though no draft is open; Revert makes the file clean, a draft typed over it gone too", async () => {
    const h = await form();
    try {
      assert.deepEqual(h.last(), SAVED);
      const { box } = h.typed("city", "東京");
      assert.deepEqual(h.last(), UNSAVED);
      await h.ctl.stageDrafts();
      assert.equal(h.ctl.hasDraft(box), false, "the record has it, not the box");
      assert.deepEqual(h.last(), UNSAVED);
      const again = h.typed("city", "東京!");
      assert.equal(h.ctl.revertField("city"), true);
      assert.equal(h.ctl.hasDraft(again.box), false);
      assert.equal(h.now(() => h.ctl.refusals().size), 0);
      assert.deepEqual(h.ctl.reverted(), { names: ["city"] });
      assert.deepEqual(h.last(), SAVED);
      assert.equal(await h.close(), true);
      assert.deepEqual(h.asked, []);
    } finally {
      h.dispose();
    }
  });

  test("a box is measured against the staged value, never the refused one", async () => {
    const h = await form();
    try {
      assert.equal(h.ctl.unstaged("city", "Tallinn"), false);
      assert.equal(h.ctl.unstaged("city", "東京"), true);
      await h.ctl.fillField("city", "東京");
      assert.equal(h.ctl.unstaged("city", "東京"), true, "typed back to what was refused: still in no save");
      assert.equal(h.ctl.unstaged("city", "Tallinn"), true, "typed back to its own: submitted, which clears the refusal");
      assert.equal(await h.ctl.fillField("city", "Tallinn"), "staged");
      assert.equal(h.ctl.unstaged("city", "Tallinn"), false);
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("a field's draft is known by the field, whichever box holds it, until it is answered", async () => {
    const h = await form();
    try {
      await h.ctl.fillField("city", "東京");
      assert.equal(h.ctl.fieldHasDraft("city"), false, "a refused value is no draft");
      h.typed("city", "Tartu");
      assert.equal(h.ctl.fieldHasDraft("city"), true);
      assert.equal(h.ctl.fieldHasDraft("name"), false);
      await h.ctl.stageDrafts();
      assert.equal(h.ctl.fieldHasDraft("city"), false);
      assert.equal(h.holds("city"), "Tartu");
    } finally {
      h.dispose();
    }
  });

  test("an Undo that clears a refusal clears the draft over it; one of another field leaves both", async () => {
    const h = await form();
    try {
      await h.ctl.fillField("city", "Tartu");
      await h.ctl.fillField("name", "Ada");
      await h.ctl.fillField("city", "東京");
      const { box } = h.typed("city", "東京!");
      await h.ctl.undo();
      assert.equal(h.now(() => h.ctl.refusals().has("city")), true, "the name's Undo");
      assert.equal(h.ctl.hasDraft(box), true);
      await h.ctl.undo();
      assert.equal(h.now(() => h.ctl.refusals().has("city")), false);
      assert.equal(h.ctl.hasDraft(box), false);
      assert.deepEqual(h.last(), SAVED, "nothing left to save");
    } finally {
      h.dispose();
    }
  });

  test("closing asks and Done stays; a no names the field again, dismissed or not; a yes drops it", async () => {
    const h = await form();
    try {
      await h.ctl.fillField("city", "東京");
      relaySolid.flush();
      h.ctl.dismissNotice();
      assert.equal(h.now(() => h.ctl.notice()), null);
      await h.ctl.leave();
      assert.equal(h.now(() => h.ctl.phase()), "on", "Done stays");
      assert.equal(h.ctl.notice(), `City not saved. ${WHY}`);
      h.ctl.dismissNotice();
      relaySolid.flush();
      h.answers.push(false);
      assert.equal(await h.close(), false);
      assert.equal(h.asked.length, 1);
      assert.equal(h.now(() => h.ctl.notice()), `City not saved. ${WHY}`);
      assert.equal(h.ctl.refusals().get("city").value, "東京");
      h.answers.push(true);
      assert.equal(await h.close(), true);
      assert.equal(h.now(() => h.ctl.refusals().size), 0);
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("a value refused for a reason that has passed is taken by the next save", async () => {
    let full = true;
    const h = await form({ refuse: (ops) => (full && ops.some((o) => o.op === "set_field") ? { code: "op_failed", message: "no room" } : null) });
    try {
      assert.equal(await h.ctl.fillField("city", "Tartu"), "refused");
      full = false;
      assert.equal(await h.ctl.save(), true);
      assert.equal(h.now(() => h.ctl.refusals().size), 0);
      assert.deepEqual(h.last(), SAVED);
      assert.equal(await h.close(), true);
      assert.deepEqual(h.asked, []);
    } finally {
      h.dispose();
    }
  });

  // ------------------------------------------------------------------ a value entered while another is on its way

  test("the field's own value typed back before the engine answered the one it replaces: that is what is saved", async () => {
    const save = sink();
    const h = await form({ save });
    try {
      const release = h.hold();
      const first = h.ctl.fillField("city", "Mistyped");
      assert.equal(h.ctl.filling("city"), "Mistyped");
      assert.equal(h.ctl.unstaged("city", "Tallinn"), true, "its own value is something to submit: another is about to land");
      assert.equal(h.ctl.unstaged("city", "Mistyped"), false, "the one on its way is not");
      const { box } = h.typed("city", "Tallinn");
      const second = h.ctl.stageDrafts();
      assert.equal(h.ctl.filling("city"), "Tallinn", "the newest");
      release();
      assert.equal(await first, "staged");
      await second;
      assert.equal(h.ctl.filling("city"), undefined);
      assert.equal(h.ctl.hasDraft(box), false);
      assert.equal(h.holds("city"), "Tallinn");
      assert.equal(await h.ctl.save(), true);
      assert.equal(inFile(save.saved.at(-1), "city"), "Tallinn");
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("a checkbox ticked and unticked before the engine answered ends unticked; three presses end ticked", async () => {
    for (const presses of [[true, false], [true, false, true]]) {
      const save = sink();
      const h = await form({ save });
      try {
        const release = h.hold();
        const answers = presses.map((on) => h.ctl.fillField("agree", on));
        release();
        assert.deepEqual(await Promise.all(answers), presses.map(() => "staged"));
        await h.ctl.save();
        assert.equal(h.holds("agree"), presses.at(-1));
        assert.equal(inFile(save.saved.at(-1), "agree"), String(presses.at(-1)));
      } finally {
        h.dispose();
      }
    }
  });

  test("typed back before the engine refused the one it replaces: nothing staged, nothing to undo, nothing said", async () => {
    const h = await form();
    try {
      const release = h.hold();
      const first = h.ctl.fillField("city", "東京");
      const second = h.ctl.fillField("city", "Tallinn");
      release();
      await first;
      assert.equal(await second, "staged");
      assert.equal(h.now(() => h.ctl.refusals().size), 0);
      assert.equal(h.ctl.notice(), null);
      assert.equal(h.ctl.state().staged, 0);
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("Revert while a save submits the refused value again, taken this time: the field's own value is what is saved", async () => {
    let full = true;
    const save = sink();
    const h = await form({ save, refuse: (ops) => (full && ops.some((o) => o.op === "set_field") ? { code: "op_failed", message: "no room" } : null) });
    try {
      assert.equal(await h.ctl.fillField("city", "Tartu"), "refused");
      full = false;
      const release = h.hold();
      const saved = h.ctl.save();
      await turns();
      assert.equal(h.ctl.filling("city"), "Tartu", "on its way again");
      assert.equal(h.ctl.revertField("city"), true);
      release();
      assert.equal(await saved, true);
      assert.equal(h.holds("city"), null, "never staged");
      assert.equal(h.ctl.state().staged, 0, "nothing to undo");
      assert.equal(save.saved.length, 0);
      assert.deepEqual(h.last(), SAVED);
      // The same value again, meant this time, is taken.
      assert.equal(await h.ctl.fillField("city", "Tartu"), "staged");
      assert.equal(h.holds("city"), "Tartu");
    } finally {
      h.dispose();
    }
  });

  test("a Redo that gives the field another value clears its refusal and the draft over it", async () => {
    const h = await form();
    try {
      await h.ctl.fillField("name", "Ada");
      await h.ctl.fillField("city", "Tartu");
      await h.ctl.undo();
      await h.ctl.undo();
      assert.equal(await h.ctl.fillField("city", "東京"), "refused");
      const { box } = h.typed("city", "東京!");
      await h.ctl.redo();
      assert.equal(h.holds("name"), "Ada");
      assert.equal(h.now(() => h.ctl.refusals().has("city")), true, "the name's Redo");
      assert.equal(h.ctl.hasDraft(box), true);
      await h.ctl.redo();
      assert.equal(h.now(() => h.ctl.refusals().has("city")), false);
      assert.equal(h.ctl.hasDraft(box), false);
      assert.deepEqual(h.ctl.reverted(), { names: ["city"] });
      assert.equal(h.holds("city"), "Tartu");
      assert.equal(await h.close(), true);
      assert.deepEqual(h.asked, []);
    } finally {
      h.dispose();
    }
  });

  // ------------------------------------------------------------------ what is in no save, as the file is sent, hidden or copied

  test("Send stops for a refused value, naming its field; reverted, it goes", async () => {
    const h = await form();
    try {
      await h.ctl.fillField("city", "東京");
      relaySolid.flush();
      h.ctl.dismissNotice();
      assert.equal(await h.send(), `City not saved. ${WHY}`);
      assert.equal(h.now(() => h.ctl.notice()), `City not saved. ${WHY}`, "said in the bar again");
      assert.deepEqual(h.asked, []);
      h.ctl.revertField("city");
      assert.equal(await h.send(), null);
      // Words typed and not left yet go with it.
      h.typed("name", "Ada");
      assert.equal(await h.send(), null);
      assert.equal(h.holds("name"), "Ada");
    } finally {
      h.dispose();
    }
  });

  test("Send in a conflict says the conflict, not the words it holds up", async () => {
    const h = await form({ save: sink("conflict") });
    try {
      await h.ctl.fillField("city", "Tartu");
      await h.ctl.save();
      h.typed("name", "Ada");
      assert.equal(await h.send(), RS.PDF_SESSION_WORDS.conflict);
    } finally {
      h.dispose();
    }
  });

  /** `body` with a page of its own round it: `window`, `document` and the bytes a download was given. */
  async function onAPage(body) {
    const had = ["window", "document", "setTimeout"].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
    const urls = [URL.createObjectURL, URL.revokeObjectURL];
    const { setTimeout: later } = globalThis;
    const page = { window: new EventTarget(), document: Object.assign(new EventTarget(), { visibilityState: "visible", createElement: () => ({ click() {} }) }), downloads: [] };
    for (const k of ["window", "document"]) Object.defineProperty(globalThis, k, { value: page[k], configurable: true, writable: true });
    URL.createObjectURL = (blob) => (page.downloads.push(blob), "blob:mine");
    URL.revokeObjectURL = () => {};
    // The download's address is let go a minute later: not waited for here.
    globalThis.setTimeout = (fn, ms, ...rest) => (ms >= 60_000 ? 0 : later(fn, ms, ...rest));
    try {
      await body(page);
    } finally {
      [URL.createObjectURL, URL.revokeObjectURL] = urls;
      for (const [k, d] of had) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
    }
  }

  test("the page hidden or let go: the words in an open box are saved with the edits that wait", async () => {
    for (const how of ["visibilitychange", "pagehide"])
      await onAPage(async (page) => {
        const save = sink();
        const h = await form({ save });
        try {
          await h.ctl.fillField("city", "Tartu");
          const { box } = h.typed("name", "Ada");
          page.document.visibilityState = "hidden";
          (how === "pagehide" ? page.window : page.document).dispatchEvent(new Event(how));
          await turns();
          assert.equal(save.saved.length, 1, `${how}: one save`);
          assert.equal(inFile(save.saved[0], "name"), "Ada", how);
          assert.equal(inFile(save.saved[0], "city"), "Tartu", how);
          assert.equal(h.ctl.hasDraft(box), false);
          assert.deepEqual(h.last(), SAVED);
        } finally {
          h.dispose();
        }
      });
  });

  // ------------------------------------------------------------------ an edit still being staged, held by no box

  /** The file left as `surfaceLeaves` does: at once where it reads as saved, else through the editor's close steps. */
  const leaves = async (h) => h.last().state === "saved" || (await h.close());
  const EDITS = {
    "a checkbox": { make: (c) => c.fillField("agree", true), has: (file) => inFile(file, "agree") === "true" },
    "a choice": { make: (c) => c.fillField("city", "Tartu"), has: (file) => inFile(file, "city") === "Tartu" },
    "a drawn mark": { make: (c) => c.place(EDIT_BOX), has: (file) => file.list.includes("rect") },
    "a page turned": { make: (c) => c.stage({ op: "rotate", pages: [0], degrees: 90 }), has: (file) => file.list.includes("rotate") },
  };
  for (const [what, { make, has }] of Object.entries(EDITS))
    test(`${what} the engine is still staging: unsaved, and leaving waits for it and saves it`, async () => {
      const save = sink();
      const h = await form({ save });
      try {
        const release = h.hold();
        assert.deepEqual(h.last(), SAVED);
        const made = make(h.ctl);
        assert.deepEqual(h.last(), UNSAVED, "from the press, not from the engine's answer");
        const left = leaves(h);
        await turns();
        assert.equal(save.saved.length, 0, "nothing to save yet");
        release();
        assert.equal(await left, true);
        await made;
        assert.equal(save.saved.length, 1);
        assert.equal(has(save.saved[0]), true, `saved: ${JSON.stringify(save.saved[0].list)}`);
        assert.deepEqual(h.asked, []);
        assert.deepEqual(h.last(), SAVED);
      } finally {
        h.dispose();
      }
    });

  test("edits queued behind one another: unsaved until the last is answered, and all of them saved", async () => {
    const save = sink();
    const h = await form({ save });
    try {
      const release = h.hold();
      const made = [h.ctl.fillField("agree", true), h.ctl.fillField("city", "Tartu"), h.ctl.fillField("agree", false), h.ctl.fillField("name", "Ada")];
      release();
      await made[0];
      assert.deepEqual(h.last(), UNSAVED);
      const next = h.hold();
      const left = leaves(h);
      next();
      assert.equal(await left, true);
      await Promise.all(made);
      assert.deepEqual(["agree", "city", "name"].map((f) => inFile(save.saved.at(-1), f)), ["false", "Tartu", "Ada"]);
      assert.deepEqual(h.asked, []);
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("a save that lands while another edit is being staged never calls the file saved", async () => {
    const save = sink();
    const store = save.save;
    let land;
    save.save = async (...a) => {
      if (!land) await new Promise((r) => (land = r));
      return store(...a);
    };
    const h = await form({ save });
    try {
      await h.ctl.fillField("city", "Tartu");
      const saved = h.ctl.save();
      await turns();
      assert.equal(h.last().state, "saving");
      const release = h.hold();
      const made = h.ctl.fillField("agree", true);
      land();
      await turns();
      assert.equal(save.saved.length, 1, "the first landed");
      assert.deepEqual(h.last(), UNSAVED, "the second is in no save");
      const left = leaves(h);
      release();
      assert.equal(await left, true);
      await Promise.all([saved, made]);
      assert.equal(inFile(save.saved.at(-1), "agree"), "true");
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("an Undo or a Redo still being made is unsaved; with no step to take, nothing is said", async () => {
    const save = sink();
    const h = await form({ save });
    try {
      await h.ctl.place(EDIT_BOX);
      await h.ctl.stage({ op: "rotate", pages: [0], degrees: 90 });
      await h.ctl.save();
      assert.deepEqual(h.last(), SAVED);
      for (const [step, has] of [["undo", false], ["redo", true]]) {
        const release = h.hold();
        const made = h.ctl[step]();
        assert.deepEqual(h.last(), UNSAVED, step);
        const left = leaves(h);
        release();
        assert.equal(await left, true);
        await made;
        assert.equal(save.saved.at(-1).list.includes("rotate"), has, step);
        assert.deepEqual(h.last(), SAVED);
      }
      const said = h.told.length;
      await h.ctl.redo();
      assert.equal(h.told.length, said, "nothing left to redo");
    } finally {
      h.dispose();
    }
  });

  test("an edit that comes to nothing leaves the file saved again", async () => {
    const h = await form({ refuse: (ops) => (ops.some((o) => o.op === "rect") ? { code: "op_failed", message: "no" } : null) });
    try {
      assert.equal(await h.ctl.place(EDIT_BOX), null);
      assert.deepEqual(h.last(), SAVED);
      assert.equal(await h.close(), true);
      assert.deepEqual(h.asked, []);
    } finally {
      h.dispose();
    }
  });

  test("a failed save, then an edit undone back to the file: saved again, never left unsaved with nothing to save", async () => {
    const h = await form({ save: sink("no room") });
    try {
      await h.ctl.fillField("agree", true);
      assert.equal(await h.ctl.save(), false);
      relaySolid.flush();
      assert.equal(h.last().state, "unsaved");
      await h.ctl.undo();
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  /** A store that refuses while `refusing`, and holds its answers until `gate` resolves: `calls` says what each save came to. */
  const moody = () => {
    const store = sink();
    const s = {
      calls: [],
      saved: store.saved,
      refusing: true,
      gate: Promise.resolve(),
      async save(blob, info) {
        await s.gate;
        if (s.refusing) {
          s.calls.push("refused");
          throw new Error("no room");
        }
        const out = await store.save(blob, info);
        s.calls.push("saved");
        return out;
      },
    };
    return s;
  };
  /** Waits for the save an edit makes by itself (`AUTOSAVE_MS` after it), however busy the machine. */
  const savedByItself = async (save, calls) => {
    for (let i = 0; i < 500 && save.calls.length < calls; i++) await new Promise((r) => setTimeout(r, 20));
    await turns();
  };

  test("a failed save, then another edit: it saves by itself, both edits in it, and the failure goes", async () => {
    const save = moody();
    const h = await form({ save });
    try {
      await h.ctl.fillField("agree", true);
      assert.equal(await h.ctl.save(), false);
      assert.match(h.now(() => h.ctl.saveError()), /no room/);
      assert.equal(h.last().state, "unsaved");
      save.refusing = false;
      await h.ctl.fillField("city", "Tartu");
      assert.equal(h.now(() => h.ctl.saveError()), null, "no longer said once there is a new edit");
      await savedByItself(save, 2);
      assert.deepEqual(save.calls, ["refused", "saved"]);
      assert.equal(inFile(save.saved[0], "agree"), "true");
      assert.equal(inFile(save.saved[0], "city"), "Tartu");
      assert.equal(h.ctl.saveError(), null);
      assert.equal(h.ctl.state().unsaved, false);
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("a failed save, then Undo or Redo with something still to save: it saves by itself", async () => {
    const save = moody();
    const h = await form({ save });
    try {
      await h.ctl.fillField("agree", true);
      await h.ctl.fillField("city", "Tartu");
      assert.equal(await h.ctl.save(), false);
      save.refusing = false;
      await h.ctl.undo();
      await savedByItself(save, 2);
      assert.deepEqual(save.calls, ["refused", "saved"], "Undo");
      assert.equal(inFile(save.saved[0], "city"), null);
      save.refusing = true;
      await h.ctl.fillField("name", "Ada");
      await h.ctl.undo();
      await h.ctl.fillField("name", "Eve");
      assert.equal(await h.ctl.save(), false);
      await h.ctl.undo();
      save.refusing = false;
      await h.ctl.redo();
      await savedByItself(save, 4);
      assert.deepEqual(save.calls, ["refused", "saved", "refused", "saved"], "Redo");
      assert.equal(inFile(save.saved[1], "name"), "Eve");
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("a failed save tried again, an edit made while it lands: that one is saved in turn, on the revision just made", async () => {
    // Retry clears the failure first; a close saves with it still standing, so only the save landing clears it.
    for (const how of ["retry", "close"]) {
      const save = moody();
      const h = await form({ save });
      try {
        await h.ctl.fillField("agree", true);
        assert.equal(await h.ctl.save(), false);
        relaySolid.flush();
        save.refusing = false;
        let release;
        save.gate = new Promise((r) => (release = r));
        const tried = how === "retry" ? h.ctl.retry() : h.close();
        await turns();
        assert.equal(h.ctl.saving(), true, how);
        await h.ctl.fillField("city", "Tartu");
        assert.deepEqual(save.calls, ["refused"], `${how}: one save at a time`);
        release();
        assert.equal(await tried, true, how);
        await turns();
        assert.deepEqual(save.calls, ["refused", "saved", "saved"], how);
        assert.equal(inFile(save.saved[0], "city"), null, how);
        assert.equal(inFile(save.saved[1], "city"), "Tartu", how);
        assert.equal(save.saved[1].info.expectHead, "rev_3", how);
        assert.equal(h.ctl.saveError(), null, how);
        assert.deepEqual(h.last(), SAVED, how);
        assert.deepEqual(h.asked, [], how);
      } finally {
        h.dispose();
      }
    }
  });

  test("a failed save dismissed, the page let go in the same turn: what waits is saved", () =>
    onAPage(async (page) => {
      const save = moody();
      const h = await form({ save });
      try {
        await h.ctl.fillField("agree", true);
        assert.equal(await h.ctl.save(), false);
        relaySolid.flush();
        save.refusing = false;
        page.window.dispatchEvent(new Event("pagehide"));
        await turns();
        assert.deepEqual(save.calls, ["refused"], "a failure standing: Retry is the person's");
        h.ctl.dismissSaveError();
        page.window.dispatchEvent(new Event("pagehide"));
        await turns();
        assert.deepEqual(save.calls, ["refused", "saved"]);
        assert.deepEqual(h.last(), SAVED);
      } finally {
        h.dispose();
      }
    }));

  test("a failed save's edits discarded: the next edit saves by itself, without them", async () => {
    const save = moody();
    const h = await form({ save });
    try {
      await h.ctl.fillField("agree", true);
      assert.equal(await h.ctl.save(), false);
      h.answers.push(true);
      await h.ctl.discard();
      assert.equal(h.now(() => h.ctl.saveError()), null);
      assert.deepEqual(h.last(), SAVED);
      save.refusing = false;
      await h.ctl.fillField("city", "Tartu");
      await savedByItself(save, 2);
      assert.deepEqual(save.calls, ["refused", "saved"]);
      assert.equal(inFile(save.saved[0], "agree"), null);
      assert.equal(inFile(save.saved[0], "city"), "Tartu");
      assert.deepEqual(h.last(), SAVED);
    } finally {
      h.dispose();
    }
  });

  test("the page hidden or let go while an edit is being staged: saved once it is", async () => {
    for (const how of ["visibilitychange", "pagehide"])
      await onAPage(async (page) => {
        const save = sink();
        const h = await form({ save });
        try {
          const release = h.hold();
          const made = h.ctl.fillField("agree", true);
          page.document.visibilityState = "hidden";
          (how === "pagehide" ? page.window : page.document).dispatchEvent(new Event(how));
          release();
          await made;
          await turns();
          assert.equal(save.saved.length, 1, `${how}: at once, not a pause later`);
          assert.equal(inFile(save.saved[0], "agree"), "true", how);
          assert.deepEqual(h.last(), SAVED);
        } finally {
          h.dispose();
        }
      });
  });

  test("the page only shown again stages nothing", () =>
    onAPage(async (page) => {
      const h = await form();
      try {
        const { box } = h.typed("name", "Ada");
        page.document.dispatchEvent(new Event("visibilitychange"));
        await turns();
        assert.equal(h.ctl.hasDraft(box), true);
        assert.equal(h.holds("name"), null);
      } finally {
        h.dispose();
      }
    }));

  test("a conflict's Download has the words in open boxes; a value the engine refuses there is said", () =>
    onAPage(async (page) => {
      const h = await form({ save: sink("conflict") });
      const copy = async () => dec(new Uint8Array(await page.downloads.at(-1).arrayBuffer()));
      try {
        await h.ctl.fillField("agree", true);
        await h.ctl.fillField("city", "東京");
        await h.ctl.save();
        assert.equal(h.now(() => h.ctl.conflict()), true);
        const { box, drops } = h.typed("name", "Ada");
        const text = { value: "Typed" };
        h.ctl.setDraft(text, { stage: async () => {}, drop: () => {}, op: () => ({ op: "text_box", page: 0, rect: [0, 0, 90, 20], text: text.value }) });
        await h.ctl.downloadMine();
        assert.deepEqual((await copy()).filter((x) => x.includes("=")), ["agree=true", "name=Ada", "text=Typed"]);
        assert.equal(h.now(() => h.ctl.notice()), `${RS.PDF_SESSION_WORDS.conflict} City isn't in the download. ${WHY}`, "the conflict, then what the copy is without");
        text.value = "東";
        await h.ctl.downloadMine();
        assert.equal(h.now(() => h.ctl.notice()), `${RS.PDF_SESSION_WORDS.conflict} City isn't in the download. ${WHY} Your text box isn't in the download. A text box can't hold “東”.`, "no note is suggested: none can be placed");
        text.value = "Typed";
        assert.equal(h.ctl.hasDraft(box), true, "nothing staged by it");
        assert.equal(h.holds("name"), null);

        // Typed over with one it can hold: that one is in it, and the conflict is said again.
        h.typed("city", "Tartu");
        await h.ctl.downloadMine();
        assert.deepEqual((await copy()).filter((x) => x.startsWith("city=")), ["city=Tartu"]);
        assert.equal(h.now(() => h.ctl.notice()), RS.PDF_SESSION_WORDS.conflict);

        h.answers.push(true);
        await h.ctl.discard();
        assert.deepEqual(drops, ["name"]);
        assert.equal(h.ctl.hasDraft(box), false);
      } finally {
        h.dispose();
      }
    }));

  test("a conflict's Download with a value that stops the engine: the staged edits are downloaded, once, and its field named", () =>
    onAPage(async (page) => {
      const h = await form({ save: sink("conflict"), crashOn: (ops) => ops.some((o) => o.value === "Boom") });
      try {
        await h.ctl.fillField("agree", true);
        assert.equal(await h.ctl.fillField("city", "Boom"), "refused");
        await h.ctl.save();
        assert.equal(h.now(() => h.ctl.conflict()), true);
        await h.ctl.downloadMine();
        assert.equal(page.downloads.length, 1);
        assert.deepEqual(dec(new Uint8Array(await page.downloads[0].arrayBuffer())).filter((x) => x.includes("=")), ["agree=true"]);
        assert.equal(h.now(() => h.ctl.notice()), `${RS.PDF_SESSION_WORDS.conflict} City isn't in the download. The PDF editor stopped.`, "it was tried again already: nothing says to");
      } finally {
        h.dispose();
      }
    }));

  test("Send with a text box that can't be staged says why, never a Retry that isn't there", async () => {
    const h = await form();
    const why = "A text box can't hold “東”. Use a note for it instead.";
    try {
      h.ctl.setDraft({ value: "東" }, { stage: () => h.ctl.setNotice(why), drop: () => {} });
      assert.equal(await h.send(), why);
    } finally {
      h.dispose();
    }
  });

  test("exportWith: an edit that stops the engine is tried twice, then left out by place; the staged edits alone failing throws", async () => {
    let base = 0;
    const boom = (ops) => ops.some((o) => o.name === "boom") || (ops.some((o) => o.op === "redact") && base-- > 0);
    const { session, engine } = await open(fakeEngine({ crashOn: boom }));
    // A redaction is held back from the view, so what is staged is first written by the export.
    await session.stage({ label: "Redact", ops: [{ op: "redact", areas: [{ page: 0, rects: [[0, 0, 9, 9]] }] }] });
    const field = (n) => [{ op: "set_field", name: n, value: "x" }];
    engine.calls.length = 0;
    const out = await session.exportWith([field("a"), field("boom"), field("b")]);
    assert.deepEqual(dec(out.bytes), ["redact", "set_field", "set_field"]);
    assert.deepEqual(out.left, [{ at: 1, message: S.PDF_SESSION_WORDS.crashed }]);
    assert.equal(engine.calls.length, 5, "what is staged, a, boom twice, b");
    base = 1;
    assert.deepEqual(dec(await session.exportBytes()), ["redact"], "stopped once: tried again");
    base = 2;
    await assert.rejects(session.exportWith([field("a")]), (e) => C.isPdfCrash(e), "nothing to download without them");
    assert.equal(session.state.staged, 1);
  });

  test("exportWith: each edit the engine takes is in the copy, those it refuses are left out by place, none is staged", async () => {
    const { session } = await open(fakeEngine({ refuse: (ops) => (ops.some((o) => o.name === "bad") ? { code: "op_failed", message: "no" } : null) }));
    await session.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }] });
    const field = (n) => [{ op: "set_field", name: n, value: "x" }];
    const out = await session.exportWith([field("a"), field("bad"), [{ op: "text_box", page: 0, rect: [0, 0, 9, 9], text: "東" }], field("b")]);
    assert.deepEqual(dec(out.bytes), ["rect", "set_field", "set_field"]);
    assert.deepEqual(out.left.map((l) => l.at), [1, 2]);
    assert.match(out.left[1].message, /東/);
    assert.equal(session.state.staged, 1);
    assert.deepEqual(dec(await session.exportBytes()), ["rect"]);
  });
});
