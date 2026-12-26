// One PDF being edited: the revision's bytes as it was opened (the origin base), the session's history of steps (typed
// `pill-pdf-wasm` operations, grouped in undo steps) with a cursor (the steps applied now) and the document those steps
// make (the view). Every view is made from the base with every applied op (never chained on an earlier view), so an op
// naming a mark the file already had ("12 0") always finds it, and Undo is the cursor stepping back.
//
// Every edit saves itself (`save`, a moment after the last one): what is stored is the base with every applied op but
// staged redactions, snapshotted in the queue and uploaded outside it, so editing never waits on a save. The history
// stays whole across saves: Undo walks back past a save, and the state it leaves is saved in turn. Redactions are held
// back from the view and from every autosave (their boxes are drawn over the page instead) and applied only by
// `applyRedactions`, asked first: true removal is final, so it happens once, on purpose, and the bytes it makes are the
// new base (nothing before it can be undone into a save that would bring the removed words back).
//
// Framework-free, so it is tested with no page. Changes run in order through one queue; steps staged before the first
// save are journaled in `sessionStorage` under the exact bytes they were made on, so a crash or a reload keeps them.

import type { DeliverableSaveInfo, DeliverableSaveSink } from "../hostContext";
import { isSaveConflict } from "../hostContext";
import { isPdfCrash, isPdfRefusal, type PdfEngineClient } from "./pdfClient";
import { engineOps, isHeldLive, isLiveObject, lastPageChange, liveRefusal, resolveOps } from "./pdfObjects";
import { SAVE_ONLY_OPS, type PdfApplied, type PdfInspection, type PdfLiveOp, type PdfStagedOp } from "./pdfTypes";

export const PDF_SESSION_WORDS = {
  restored: "Your unsaved edits are back.",
  notKept: "Edits are kept until you leave this page.",
  tooMany: "That's as many edits as one version takes. Give it a moment to save, then keep going.",
  conflict: "This PDF changed since you opened it. Your edits weren't saved.",
  saveFailed: "Your edits weren't saved. Try again.",
  held: "Your unsaved edits couldn't be put back yet.",
  readonly: "This PDF can't be edited here.",
  refused: "That edit couldn't be made on this PDF.",
  crashed: "The PDF editor stopped. Try that again.",
  /** The same, where there is nothing to try again. */
  stopped: "The PDF editor stopped.",
  tooLarge: "PDFs over 256 MB can't be edited here.",
} as const;

/** Most steps one session keeps (and journals). */
export const PDF_MOST_STEPS = 400;
/** Most operations one save takes (the engine's own limit). */
export const PDF_MOST_OPS = 2000;
/** Most bytes one PDF may be to open in the engine (`crates/pdf-wasm/src/api.rs` `BYTES_MOST`): past it, never read whole. */
export const PDF_MOST_BYTES = 256 << 20;
/** Most characters one journal may take (signatures drawn by hand are long). */
export const PDF_JOURNAL_MOST_CHARS = 1_500_000;

export interface PdfStep {
  label: string;
  ops: PdfStagedOp[];
  /** Steps of one gesture repeated (arrow-key nudges, a size stepped up and up) share a key and stand as one step. */
  merge?: string;
}

export interface PdfSessionOptions {
  /**
   * Named marks (`pdfObjects.ts`) placed after the last page change are drawn by the editor, not the engine, until
   * Save: moving, resizing or retyping one never waits on the engine or redraws the page. On unless `false` (ops
   * with no name are always drawn by the engine).
   */
  live?: boolean;
}

export interface PdfView {
  /** The document as the staged edits make it, redactions aside (the base itself when nothing is staged). */
  bytes: Uint8Array;
  pageCount: number;
}

export interface PdfSessionState {
  view: PdfView;
  /** Steps applied now (what Undo walks back). */
  staged: number;
  /** Steps undone that Redo puts back. */
  redo: number;
  /** Ops the applied steps leave. */
  ops: number;
  /** Redaction boxes staged: applied only by `applyRedactions`, never by an autosave. */
  redactions: number;
  /** What the applied steps make (redactions aside) differs from what was last stored: an autosave is due. */
  unsaved: boolean;
  kept: boolean;
  held: boolean;
}

export type PdfStageResult = { ok: true } | { ok: false; message: string };
/** `version` and `sha256`: the revision the save made and its bytes' sha256 (null when nothing was stored). */
export type PdfSaveResult = { ok: true; version: string | null; sha256: string | null } | { ok: false; conflict: boolean; message: string };

export type PdfSessionEngine = Pick<PdfEngineClient, "inspect" | "apply">;

// ------------------------------------------------------------------------------------------------ journal

export interface PdfJournalKey {
  deliverableId: string;
  baseRevisionId: string | null;
  baseSha256: string | null;
}

export interface PdfJournalStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

export const PDF_JOURNAL_PREFIX = "pill.pdf.journal:";

export function pdfJournalKey(k: PdfJournalKey): string {
  return `${PDF_JOURNAL_PREFIX}${k.deliverableId}:${k.baseRevisionId ?? "-"}:${k.baseSha256 ?? "-"}`;
}

function sessionStore(): PdfJournalStorage | null {
  try {
    return typeof sessionStorage === "undefined" ? null : sessionStorage;
  } catch {
    return null;
  }
}

/** Staged steps kept under the exact bytes they were made on; a journal for other bytes is never applied. */
export class PdfJournal {
  private readonly key: string;
  constructor(
    key: PdfJournalKey | null,
    private readonly storage: PdfJournalStorage | null = sessionStore(),
  ) {
    this.key = key ? pdfJournalKey(key) : "";
  }

  load(): PdfStep[] {
    if (!this.storage || !this.key) return [];
    try {
      const text = this.storage.getItem(this.key);
      if (!text) return [];
      const entry = JSON.parse(text) as { v?: unknown; steps?: unknown };
      if (entry.v !== 1 || !Array.isArray(entry.steps)) throw new Error("not a journal");
      return (entry.steps as unknown[])
        .filter((s): s is PdfStep => {
          const x = s as { label?: unknown; ops?: unknown } | null;
          return typeof x?.label === "string" && Array.isArray(x.ops) && x.ops.every((o: unknown) => typeof (o as { op?: unknown } | null)?.op === "string");
        })
        .slice(0, PDF_MOST_STEPS);
    } catch {
      this.clear();
      return [];
    }
  }

  /** False when the steps could not be kept (too large, storage full or blocked): they still stand in the editor. */
  save(steps: readonly PdfStep[]): boolean {
    if (!this.storage || !this.key) return false;
    if (steps.length === 0) return this.clear(), true;
    const text = JSON.stringify({ v: 1, steps, at: Date.now() });
    if (text.length > PDF_JOURNAL_MOST_CHARS) return false;
    try {
      this.storage.setItem(this.key, text);
      return true;
    } catch {
      return false;
    }
  }

  clear(): void {
    try {
      if (this.key) this.storage?.removeItem(this.key);
    } catch {
      // Nothing to clear.
    }
  }
}

// ------------------------------------------------------------------------------------------------ words

/** What a failed engine call says to a person. */
export function pdfFailureWords(e: unknown): string {
  if (isPdfRefusal(e)) {
    if (e.code === "readonly") return e.message || PDF_SESSION_WORDS.readonly;
    if (e.code === "too_large") return PDF_SESSION_WORDS.tooLarge;
    if (e.code === "engine_bug") return PDF_SESSION_WORDS.crashed;
    return e.message ? `${PDF_SESSION_WORDS.refused} ${e.message}` : PDF_SESSION_WORDS.refused;
  }
  if (isPdfCrash(e)) return PDF_SESSION_WORDS.crashed;
  return e instanceof Error && e.message ? e.message : PDF_SESSION_WORDS.refused;
}

// ------------------------------------------------------------------------------------------------ session

type Listener = (s: PdfSessionState) => void;

/** Every op as the steps leave it (a named object as it stands now, dropped ones gone). */
const allOps = (steps: readonly PdfStep[]): PdfLiveOp[] => resolveOps(steps);
/** What an autosave stores: every op but staged redactions (they wait for `applyRedactions`). */
const autosavedOps = (steps: readonly PdfStep[]): PdfLiveOp[] => allOps(steps).filter((o) => !SAVE_ONLY_OPS.has(o.op));
/** What an autosave would store, as words: the same words, the same bytes. */
const autosaveKey = (steps: readonly PdfStep[]): string => JSON.stringify(engineOps(autosavedOps(steps)));
/** Nothing applied: the base itself. */
const NOTHING = JSON.stringify([]);
/** Ops as staged, before resolving (what the step and op limits count). */
const rawCount = (steps: readonly PdfStep[]) => steps.reduce((n, s) => n + s.ops.length, 0);
/** What the view is built from: redactions held for Save, and live marks the editor draws itself held back too. */
function previewOps(steps: readonly PdfStep[], live: boolean): PdfLiveOp[] {
  const ops = allOps(steps);
  const last = live ? lastPageChange(ops) : -1;
  return ops.filter((o, i) => !SAVE_ONLY_OPS.has(o.op) && !(live && isHeldLive(ops, i, last)));
}
/** A step's ops folded into the one before it: a named object's op replaces its own there. */
function mergedOps(before: readonly PdfStagedOp[], next: readonly PdfStagedOp[]): PdfStagedOp[] {
  const out = [...before];
  for (const o of next) {
    const oid = (o as { oid?: string }).oid;
    const i = oid === undefined || o.op === "drop" ? -1 : out.findIndex((x) => x.op !== "drop" && (x as { oid?: string }).oid === oid);
    if (i >= 0) out[i] = o;
    else out.push(o);
  }
  return out;
}

export class PdfEditSession {
  /** Every step of the session, oldest first: `cursor` of them applied, the rest undone (Redo puts them back). */
  private history: PdfStep[] = [];
  private cursor = 0;
  /** What the last save stored, as `autosaveKey` words: the base itself until one lands. */
  private savedKey = NOTHING;
  /** The bytes the last save stored (null until one lands): what the file shows once editing is left. */
  private savedBytes: Uint8Array | null = null;
  /** A save landed this session: the journal (keyed by the bytes opened) is no longer the file's truth. */
  private journalOff = false;
  private queue: Promise<unknown> = Promise.resolve();
  private listeners = new Set<Listener>();
  /** When this editing began: the date new marks carry (one date for a session, so Undo rebuilds the same file). */
  private readonly date = new Date().toISOString().replace(/\.\d+Z$/, "Z");
  private kept = true;
  private held = false;
  /** The last view built and the ops it was built from: the same ops never ask the engine again. */
  private built: { key: string; view: PdfView } | null = null;
  private readonly live: boolean;
  view: PdfView;

  private constructor(
    private base: Uint8Array,
    private baseInspection: PdfInspection,
    private readonly engine: PdfSessionEngine,
    private readonly journal: PdfJournal,
    options: PdfSessionOptions,
  ) {
    this.view = { bytes: base, pageCount: baseInspection.page_count };
    this.live = options.live !== false;
  }

  /** Opens a revision's bytes; steps journaled for exactly these bytes are applied again (`restored` counts them). */
  static async open(bytes: Uint8Array, engine: PdfSessionEngine, journal: PdfJournal, options: PdfSessionOptions = {}): Promise<{ session: PdfEditSession; restored: number }> {
    const inspection = await engine.inspect(bytes);
    const s = new PdfEditSession(bytes, inspection, engine, journal, options);
    const journaled = inspection.capabilities.level === "editable" ? journal.load() : [];
    if (journaled.length === 0) return { session: s, restored: 0 };
    // Steps that cancel out have nothing to put back: no "your edits are back" for zero edits.
    if (allOps(journaled).length === 0) return journal.clear(), { session: s, restored: 0 };
    try {
      s.view = await s.compute(journaled);
      // Live marks the view leaves out are put to the engine too: a journal it would refuse at a save is refused now.
      await s.checkHeld(journaled, s.view);
      s.history = journaled;
      s.cursor = journaled.length;
      return { session: s, restored: journaled.length };
    } catch (e) {
      // A refusal: the edits no longer fit these bytes. A crash says nothing about them: kept, held for `restore()`.
      if (isPdfRefusal(e)) journal.clear();
      else s.held = true;
      return { session: s, restored: 0 };
    }
  }

  get inspection(): PdfInspection {
    return this.baseInspection;
  }

  get editable(): boolean {
    return this.baseInspection.capabilities.level === "editable";
  }

  /** The steps applied now. */
  private get steps(): PdfStep[] {
    return this.history.slice(0, this.cursor);
  }

  get state(): PdfSessionState {
    const ops = allOps(this.steps);
    return {
      view: this.view,
      staged: this.cursor,
      redo: this.history.length - this.cursor,
      ops: ops.length,
      redactions: ops.filter((o) => o.op === "redact").length,
      unsaved: this.dirty,
      kept: this.kept,
      held: this.held,
    };
  }

  /**
   * Something for an autosave to store: what the applied steps make (redactions aside) is not what was last stored. A
   * mark placed then deleted, or an edit undone back to the last save, leaves nothing; an undo past a save does.
   */
  get dirty(): boolean {
    return autosaveKey(this.steps) !== this.savedKey;
  }

  /** Redaction boxes staged and not yet applied. */
  get redactions(): number {
    return allOps(this.steps).filter((o) => o.op === "redact").length;
  }

  get baseBytes(): Uint8Array {
    return this.base;
  }

  /** The bytes the last save stored, or null when none landed this session. */
  get lastSaved(): Uint8Array | null {
    return this.savedBytes;
  }

  /** The staged operations as they stand, oldest first (copies; named objects keep their `oid`). */
  get stagedOps(): PdfLiveOp[] {
    return allOps(this.steps).map((o) => ({ ...o }));
  }

  subscribe(fn: Listener): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private emit(): void {
    const s = this.state;
    for (const fn of [...this.listeners]) fn(s);
  }

  private serial<T>(run: () => Promise<T>): Promise<T> {
    const next = this.queue.then(run, run);
    this.queue = next.catch(() => undefined);
    return next;
  }

  /** Resolves once every change asked so far has run. */
  idle(): Promise<void> {
    return this.serial(async () => undefined);
  }

  private async compute(steps: readonly PdfStep[]): Promise<PdfView> {
    const ops = engineOps(previewOps(steps, this.live));
    if (ops.length === 0) return { bytes: this.base, pageCount: this.baseInspection.page_count };
    const key = JSON.stringify(ops);
    if (this.built?.key === key) return this.built.view;
    const out: PdfApplied = await this.engine.apply(this.base, ops, this.date);
    const view = { bytes: out.bytes, pageCount: out.page_count };
    this.built = { key, view };
    return view;
  }

  /** Every live mark the view leaves out, applied once to it: throws the engine's refusal (or crash), as a save would. */
  private async checkHeld(steps: readonly PdfStep[], view: PdfView): Promise<void> {
    if (!this.live) return;
    const ops = allOps(steps);
    const last = lastPageChange(ops);
    const held = ops.filter((o, i) => isHeldLive(ops, i, last) && !SAVE_ONLY_OPS.has(o.op));
    if (held.length > 0) await this.engine.apply(view.bytes, engineOps(held), this.date);
  }

  /**
   * A live mark the engine never draws until a save is still refused here, as every staged op is: what the editor knows
   * the engine refuses (words its font lacks, an arrow with one end) at once, and a new mark or new words put to the
   * engine once on the view (a refusal stages nothing and says why; a crash is no verdict).
   */
  private async refusal(step: PdfStep, view: PdfView): Promise<string | null> {
    if (!this.live) return null;
    const now = new Map<string, PdfLiveOp>();
    for (const o of allOps(this.steps)) if (o.oid) now.set(o.oid, o);
    const fresh: PdfLiveOp[] = [];
    for (const o of step.ops) {
      // A redaction is checked when it is applied (true removal rewrites the file): never a dry run per box drawn.
      if (o.op === "drop" || !isLiveObject(o) || SAVE_ONLY_OPS.has(o.op)) continue;
      const said = liveRefusal(o);
      if (said) return said;
      const was = now.get(o.oid);
      const words = (x: PdfLiveOp | undefined) => (x?.op === "text_box" ? x.text : x?.op === "note" ? x.contents : x?.op === "stamp" ? x.text : null);
      if (!was || words(was) !== words(o)) fresh.push(o);
    }
    if (fresh.length === 0) return null;
    try {
      await this.engine.apply(view.bytes, engineOps(fresh), this.date);
      return null;
    } catch (e) {
      return isPdfRefusal(e) ? pdfFailureWords(e) : null;
    }
  }

  /**
   * Journals the applied steps until the first save lands (then the file itself holds them, saved a moment after each
   * edit); steps that cancel out (a mark placed, then deleted) keep nothing to put back on reopening.
   */
  private persist(): void {
    if (this.journalOff) return;
    this.kept = this.journal.save(allOps(this.steps).length > 0 ? this.steps : []);
  }

  /**
   * Stages one step: the view is made again with it; a refusal stages nothing and says why. A crash is tried once more.
   * A step whose `merge` key is the last step's (with nothing to redo) is folded into that step instead. Steps undone
   * are dropped (a new edit after Undo, as every editor has it). `wanted` is asked as the step's turn comes (every change
   * asked before it has run) and again before it stands: a step no longer wanted changes nothing.
   */
  stage(step: PdfStep, wanted: () => boolean = () => true): Promise<PdfStageResult> {
    return this.serial(async () => {
      if (step.ops.length === 0 || !wanted()) return { ok: true } as PdfStageResult;
      if (!this.editable) return { ok: false, message: this.baseInspection.capabilities.reason ?? PDF_SESSION_WORDS.readonly };
      if (this.held) return { ok: false, message: PDF_SESSION_WORDS.held };
      const applied = this.steps;
      const last = applied.at(-1);
      const folds = !!step.merge && last?.merge === step.merge && this.cursor === this.history.length;
      const kept = folds ? applied.slice(0, -1) : applied;
      const made: PdfStep = folds ? { label: step.label, ops: mergedOps(last!.ops, step.ops), merge: step.merge } : { label: step.label, ops: [...step.ops], ...(step.merge ? { merge: step.merge } : {}) };
      if (kept.length >= PDF_MOST_STEPS || rawCount(kept) + made.ops.length > PDF_MOST_OPS) return { ok: false, message: PDF_SESSION_WORDS.tooMany };
      const next = [...kept, made];
      let view: PdfView;
      try {
        view = await this.compute(next);
      } catch (e) {
        if (!isPdfCrash(e)) return { ok: false, message: pdfFailureWords(e) };
        try {
          view = await this.compute(next);
        } catch (again) {
          return { ok: false, message: pdfFailureWords(again) };
        }
      }
      const refused = await this.refusal(made, view);
      if (refused) return { ok: false, message: refused } as PdfStageResult;
      if (!wanted()) return { ok: true } as PdfStageResult;
      this.view = view;
      this.history = next;
      this.cursor = next.length;
      this.persist();
      this.emit();
      return { ok: true } as PdfStageResult;
    });
  }

  /** Undo or Redo: the cursor steps, the view is made again; a save before it is never in the way. */
  private move(way: "undo" | "redo"): Promise<PdfStageResult> {
    return this.serial(async () => {
      if (this.held) return { ok: false, message: PDF_SESSION_WORDS.held };
      const to = way === "undo" ? this.cursor - 1 : this.cursor + 1;
      if (to < 0 || to > this.history.length) return { ok: true } as PdfStageResult;
      try {
        this.view = await this.compute(this.history.slice(0, to));
      } catch (e) {
        return { ok: false, message: pdfFailureWords(e) };
      }
      this.cursor = to;
      this.persist();
      this.emit();
      return { ok: true } as PdfStageResult;
    });
  }

  undo(): Promise<PdfStageResult> {
    return this.move("undo");
  }

  redo(): Promise<PdfStageResult> {
    return this.move("redo");
  }

  /** Tries held steps again (after a crash on opening). */
  restore(): Promise<PdfStageResult> {
    return this.serial(async () => {
      if (!this.held) return { ok: true } as PdfStageResult;
      const journaled = this.journal.load();
      try {
        if (journaled.length > 0) {
          const view = await this.compute(journaled);
          // As on opening: live marks the engine would refuse at a save are refused now, never put back.
          await this.checkHeld(journaled, view);
          this.view = view;
        }
        this.history = journaled;
        this.cursor = journaled.length;
        this.held = false;
        this.emit();
        return { ok: true } as PdfStageResult;
      } catch (e) {
        if (isPdfRefusal(e)) {
          this.journal.clear();
          this.held = false;
          this.emit();
        }
        return { ok: false, message: pdfFailureWords(e) };
      }
    });
  }

  /** The bytes made new base: the history goes (nothing before them can be undone), the view is the base. */
  private async rebase(bytes: Uint8Array, pageCount: number): Promise<void> {
    let inspection: PdfInspection;
    try {
      inspection = await this.engine.inspect(bytes);
    } catch {
      inspection = { ...this.baseInspection, page_count: pageCount, annotations: [], form_fields: [] };
    }
    this.base = bytes;
    this.baseInspection = inspection;
    this.built = null;
    this.view = { bytes, pageCount: inspection.page_count ?? pageCount };
    this.history = [];
    this.cursor = 0;
    this.savedKey = NOTHING;
  }

  /**
   * Drops every edit not yet stored (staged redactions with them) and its journal: the file stands as the last save
   * left it (the bytes opened, when none landed). Asked by a conflict's or held edits' Discard edits.
   */
  discard(): Promise<void> {
    return this.serial(async () => {
      const saved = this.savedBytes;
      if (saved) await this.rebase(saved, this.view.pageCount);
      else {
        this.history = [];
        this.cursor = 0;
        this.view = { bytes: this.base, pageCount: this.baseInspection.page_count };
        this.built = null;
      }
      this.journal.clear();
      this.kept = true;
      this.held = false;
      this.emit();
    });
  }

  /**
   * Drops the staged redactions alone (the person chose not to apply them): every other edit stays, Undo and Redo with
   * it, and what was stored is untouched (a redaction never is, until applied).
   */
  dropRedactions(): Promise<void> {
    return this.serial(async () => {
      const strip = (steps: readonly PdfStep[]) => steps.map((st) => ({ ...st, ops: st.ops.filter((o) => o.op !== "redact") })).filter((st) => st.ops.length > 0);
      const applied = strip(this.steps);
      const rest = strip(this.history.slice(this.cursor));
      this.history = [...applied, ...rest];
      this.cursor = applied.length;
      this.view = await this.compute(applied).catch(() => this.view);
      this.persist();
      this.emit();
    });
  }

  /**
   * The document with every applied op, redactions and live marks included: what a download of this version takes (the
   * view leaves those out). Nothing held back: the view itself.
   */
  private async written(steps: readonly PdfStep[], redactions: boolean): Promise<PdfView> {
    const ops = redactions ? allOps(steps) : autosavedOps(steps);
    // Nothing the view leaves out (no live mark held back, no redaction or none asked for): the view of these steps.
    if (ops.length === previewOps(steps, this.live).length) return this.compute(steps);
    const done = await this.engine.apply(this.base, engineOps(ops), this.date);
    return { bytes: done.bytes, pageCount: done.page_count };
  }

  /** The bytes a download of this version takes: every applied op, redactions included. Throws if it can't be made. */
  async exportBytes(): Promise<Uint8Array> {
    return (await this.exportWith([])).bytes;
  }

  /**
   * The same, with `more` over the applied steps: edits not staged, each taken if the engine takes it. Those it doesn't
   * (refused, or stopping the engine twice, as `stage` tries it) are `left` out, by their place in `more`, with why.
   * Nothing is staged by it. Throws only if the applied steps alone can't be made.
   */
  exportWith(more: readonly (readonly PdfStagedOp[])[]): Promise<{ bytes: Uint8Array; left: { at: number; message: string }[] }> {
    return this.serial(async () => {
      const make = async (of: readonly PdfStep[]) => {
        try {
          return await this.written(of, true);
        } catch (e) {
          if (!isPdfCrash(e)) throw e;
          return this.written(of, true);
        }
      };
      let steps = this.steps;
      let made = await make(steps);
      const left: { at: number; message: string }[] = [];
      for (const [at, ops] of more.entries()) {
        const known = ops.map((o) => (o.op === "drop" ? null : liveRefusal(o))).find((why) => why !== null);
        if (known) {
          left.push({ at, message: known });
          continue;
        }
        const next = [...steps, { label: "", ops: [...ops] }];
        try {
          made = await make(next);
          steps = next;
        } catch (e) {
          left.push({ at, message: pdfFailureWords(e) });
        }
      }
      return { bytes: made.bytes, left };
    });
  }

  /**
   * An autosave: what the applied steps make, staged redactions aside, snapshotted in the queue and stored outside it
   * (editing goes on while it uploads), refused if the file moved on. Stored: what it stored is the saved state (an edit
   * made meanwhile, or an undo, is unsaved again) and the journal goes. Refused or failed: every step stays. Nothing to
   * store (the saved state already): resolves at once, storing nothing.
   */
  async save(sink: DeliverableSaveSink, info: DeliverableSaveInfo): Promise<PdfSaveResult> {
    let snap: { bytes: Uint8Array; key: string } | null;
    try {
      snap = await this.serial(async () => {
        const steps = this.steps;
        const key = autosaveKey(steps);
        if (key === this.savedKey) return null;
        return { bytes: (await this.written(steps, false)).bytes, key };
      });
    } catch (e) {
      return { ok: false, conflict: false, message: pdfFailureWords(e) };
    }
    if (!snap) return { ok: true, version: null, sha256: null };
    try {
      const out = await sink.save(new Blob([snap.bytes as Uint8Array<ArrayBuffer>], { type: info.mediaType }), info);
      this.savedKey = snap.key;
      this.savedBytes = snap.bytes;
      this.journalOff = true;
      this.kept = true;
      this.journal.clear();
      this.emit();
      return { ok: true, version: out.version ?? null, sha256: out.sha256 ?? null };
    } catch (e) {
      const conflict = isSaveConflict(e);
      return { ok: false, conflict, message: conflict ? PDF_SESSION_WORDS.conflict : e instanceof Error && e.message ? e.message : PDF_SESSION_WORDS.saveFailed };
    }
  }

  /**
   * Applies the staged redactions: every applied op, redactions included, written from the base and stored as a new
   * revision in one step of the queue (nothing is staged meanwhile). Stored: those bytes are the new base and the
   * history goes, so no undo can bring the removed words back into a later save. The caller asks the person first.
   */
  applyRedactions(sink: DeliverableSaveSink, info: DeliverableSaveInfo): Promise<PdfSaveResult> {
    return this.serial(async () => {
      let out: PdfView;
      try {
        out = await this.written(this.steps, true);
      } catch (e) {
        return { ok: false, conflict: false, message: pdfFailureWords(e) } as PdfSaveResult;
      }
      try {
        const r = await sink.save(new Blob([out.bytes as Uint8Array<ArrayBuffer>], { type: info.mediaType }), info);
        await this.rebase(out.bytes, out.pageCount);
        this.savedBytes = out.bytes;
        this.journalOff = true;
        this.kept = true;
        this.journal.clear();
        this.emit();
        return { ok: true, version: r.version ?? null, sha256: r.sha256 ?? null } as PdfSaveResult;
      } catch (e) {
        const conflict = isSaveConflict(e);
        return { ok: false, conflict, message: conflict ? PDF_SESSION_WORDS.conflict : e instanceof Error && e.message ? e.message : PDF_SESSION_WORDS.saveFailed } as PdfSaveResult;
      }
    });
  }

  /**
   * A long session folded down once it is saved and nothing waits (no redo, no redaction): what was stored becomes the
   * base, so the step and op limits (one save's) never stop the person. Undo then starts from there.
   */
  compact(): Promise<boolean> {
    return this.serial(async () => {
      const saved = this.savedBytes;
      if (!saved || this.cursor !== this.history.length || this.redactions > 0 || this.dirty) return false;
      if (this.history.length < PDF_MOST_STEPS / 2 && rawCount(this.history) < PDF_MOST_OPS / 2) return false;
      await this.rebase(saved, this.view.pageCount);
      this.emit();
      return true;
    });
  }
}
