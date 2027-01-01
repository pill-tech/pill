// One open Office file being edited in the built-in editors: the bytes the session opened (the origin), the edits made
// on it as typed `crates/office` operations, grouped in undo steps (the history, with a cursor: steps under it are
// done, steps from it are undone and may be redone), and the document as those edits make it (the view: bytes the
// engine wrote and verified, and their inspection). The view saves itself (`OfficeView`, `AUTOSAVE_MS` after the last
// edit): each save stores the view's bytes as a new revision with a compare-and-swap on the head (the revision last
// saved), and marks the cursor it saved (`savedCursor`). Undo and Redo walk the whole history across saves: walking
// past the saved cursor is an edit like any other, and saves itself in turn.
//
// Framework-free, so it is tested with no page. Every change runs in order through one queue, so two quick edits never
// race; a save only snapshots the view there, and uploads outside it, so editing never waits on the network. The steps
// not yet saved are journaled (`opJournal.ts`) on the head's bytes: a crashed engine (`panic = "abort"`), a reload or a
// refused save keeps them.

import type { DeliverableSaveInfo, DeliverableSaveSink } from "../hostContext";
import { isSaveConflict } from "../hostContext";
import { JOURNAL_MOST_STEPS, OpJournal, type JournalStep } from "./opJournal";
import type { DocumentInspection, OfficePatch, OperationOutcome } from "./officeTypes";
import { failureWords, SESSION_WORDS } from "./refusalWords";
import { deltaOf, type CalcWritten, type SheetDelta } from "./sheetDelta";
import { isRefusal, isWasmCrash, WASM_WORDS, type OfficeWasmClient } from "./wasmClient";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

/** Most operations one save takes (`crates/office` `MAX_BATCH_OPS`). */
export const SESSION_MOST_OPS = 1000;

export type SessionEngine = Pick<OfficeWasmClient, "inspectDocument" | "applyOperationsDetailed">;

export interface SessionView {
  /** The document as the staged edits make it (the base itself when none are staged). */
  bytes: Uint8Array;
  inspection: DocumentInspection;
  /** A post-apply pass (`setPostApply`) ran on these bytes: a workbook's formula results are fresh. */
  recalculated?: boolean;
  /** The results that pass wrote, for a workbook's. */
  calc?: CalcWritten;
  /** A staged edit of plain cells: what it changed in the view before it, for the grid to draw that alone. */
  delta?: SheetDelta;
}

/** What a post-apply pass is told: the view before, the user's operations just applied, and whether only they changed. */
export interface PostApplyContext {
  prev: SessionView | null;
  ops: readonly OfficePatch[];
  /** Only `ops` were applied on `prev` (a staged edit); false after undo, redo or a restore (the view rebuilt). */
  incremental: boolean;
}

/**
 * Runs after the user's operations make a new view (a spreadsheet recalculating its formula results, say): the view it
 * gives replaces the one made, never a step of its own (the steps and their journal stay the user's edits). Null, a
 * throw or a refusal keeps the view as the user's operations made it.
 */
export type PostApply = (view: SessionView, ctx: PostApplyContext) => Promise<SessionView | null>;

export type StageResult = { ok: true } | { ok: false; message: string };

/** What Try again on held edits says when they can't be kept. */
export const HELD_WORDS = {
  get dropped() { return t("deliverables.session.dropped"); },
} as const;

/** The engine's pause words: the only failure worth a line of its own while edits stay held. */
const pauses = (message: string): boolean => message === WASM_WORDS.unavailable || message === WASM_WORDS.keepsStopping;

/**
 * The notice a failed `restore()` raises, or null for none. While the edits stay held, the held line already says
 * they're kept but couldn't be applied (Review 1 N2): only a pause adds to it, never a crash or a plain failure such
 * as an engine that could not be fetched. Edits no longer held (dropped) are said.
 */
export function restoreNotice(r: StageResult, stillHeld: boolean): string | null {
  if (r.ok) return null;
  if (!stillHeld) return r.message;
  return pauses(r.message) ? r.message : null;
}

export type SaveResult =
  | { ok: true; version: string | null; sha256?: string | null }
  | { ok: false; conflict: boolean; message: string };

/** Makes the journal for the head a save just made (its revision and bytes' sha256), or null for none. */
export type JournalFor = (version: string, sha256: string) => OpJournal | null;

export interface SessionState {
  view: SessionView;
  /** Steps that can be undone (the history's cursor): saves never clear them. */
  staged: number;
  redo: number;
  /** Operations not yet saved (the steps since the saved cursor, or every step when it is no longer reachable). */
  ops: number;
  /** The view is not what the head holds: a save is due. */
  dirty: boolean;
  /** The steps are journaled (false when the storage is full or blocked). */
  kept: boolean;
  /**
   * Journaled edits the engine failed to apply on opening (a crash, not a refusal): kept for `restore()`, and nothing
   * else may be staged, undone or redone until they are restored or discarded, so the journal is never overwritten.
   */
  held: boolean;
}

type Listener = (s: SessionState) => void;

/** A saved cursor no step of the history reaches any more (the history moved on from an undone save): dirty until saved. */
const UNREACHABLE = -1;

export class OfficeEditSession {
  /** Every step since the origin, done and undone. */
  private history: JournalStep[] = [];
  /** Steps under the cursor are done. */
  private cursor = 0;
  /** The cursor the head's bytes stand for (`UNREACHABLE` when no cursor does). */
  private savedCursor = 0;
  /** The bytes the head (the revision last saved, or the one opened) holds. */
  private head: Uint8Array;
  private headInspection: DocumentInspection;
  private queue: Promise<unknown> = Promise.resolve();
  /** Changes queued and changes run (edits, undo, redo, save, restore, discard; never an `idle()` wait): equal when quiet. */
  private queued = 0;
  private ran = 0;
  private listeners = new Set<Listener>();
  private kept = true;
  private held = false;
  private postApply: PostApply | null = null;
  private journalFor: JournalFor | null = null;
  /** Steps folded into the origin so far (`compact`): a save's snapshot finds its cursor again after a fold. */
  private folded = 0;
  view: SessionView;

  private constructor(
    /** The bytes every step of the history applies on: the bytes opened, or a saved state older steps were folded into. */
    private origin: Uint8Array,
    private originInspection: DocumentInspection,
    private readonly engine: SessionEngine,
    private journal: OpJournal,
  ) {
    this.head = origin;
    this.headInspection = originInspection;
    this.view = { bytes: origin, inspection: originInspection };
  }

  /**
   * The hash the history stands on (the origin): it changes only when old saved steps are folded into it, never on
   * each save, so what is drawn and kept for the view's parts (a deck's filmstrip) is not drawn again per save.
   */
  get baseHash(): string {
    return this.originInspection.base_hash;
  }

  /**
   * Opens a revision's bytes; edits journaled for exactly these bytes are applied again (`restored` counts them). A
   * journal the engine no longer takes is dropped, and `dropped` counts it so the view says so (`HELD_WORDS.dropped`,
   * as `restore()` does): edits are never lost without a word. `journalFor` gives the journal for the head each save
   * makes, so edits made after it are kept on the bytes it stored.
   */
  static async open(
    bytes: Uint8Array,
    engine: SessionEngine,
    journal: OpJournal,
    journalFor?: JournalFor,
  ): Promise<{ session: OfficeEditSession; restored: number; held: number; dropped: number }> {
    const inspection = await engine.inspectDocument(bytes);
    const session = new OfficeEditSession(bytes, inspection, engine, journal);
    session.journalFor = journalFor ?? null;
    const journaled = journal.load();
    if (journaled.length === 0) return { session, restored: 0, held: 0, dropped: 0 };
    try {
      session.view = await session.compute(journaled);
      session.history = journaled;
      session.cursor = journaled.length;
      return { session, restored: journaled.length, held: 0, dropped: 0 };
    } catch (e) {
      // Only a refusal says the edits no longer fit these bytes. A crash or a timeout says nothing about them: they stay
      // journaled (`held`) for `restore()` to try again, never dropped.
      if (isRefusal(e)) {
        journal.clear();
        return { session, restored: 0, held: 0, dropped: journaled.length };
      }
      session.held = true;
      return { session, restored: 0, held: journaled.length, dropped: 0 };
    }
  }

  /**
   * Tries the held edits again (after `open` held them because the engine failed): ok when they apply. A refusal drops
   * them (they no longer fit these bytes), ends the hold and says so (`HELD_WORDS.dropped`, Review 1 N3); a crash
   * keeps them held.
   */
  restore(): Promise<StageResult> {
    return this.serial(async () => {
      if (!this.held) return { ok: true } as StageResult;
      const journaled = this.journal.load();
      try {
        if (journaled.length > 0) {
          this.view = await this.rebuild(journaled);
          this.history = journaled;
          this.cursor = journaled.length;
          this.savedCursor = 0;
        }
        this.held = false;
        this.emit();
        return { ok: true } as StageResult;
      } catch (e) {
        if (isRefusal(e)) {
          this.journal.clear();
          this.held = false;
          this.emit();
          return { ok: false, message: HELD_WORDS.dropped } as StageResult;
        }
        return { ok: false, message: failureWords(e, "edit") };
      }
    });
  }

  /** Resolves once every change asked so far (edits, undo, a save's snapshot) has run. */
  idle(): Promise<void> {
    return this.serial(async () => undefined, false);
  }

  /**
   * As `idle()`, and then until nothing more is asked: what the close guard and a save count on. Whoever waited on an
   * earlier `idle()` (an insert waiting for an Undo to run, say) resumes within microtasks and may ask one more change,
   * queued behind this wait; a task later it is queued, so it is waited for too and counted. Only changes repeat the
   * wait, never another wait, so two of these never keep each other going.
   */
  async quiet(): Promise<void> {
    for (;;) {
      await this.idle();
      await new Promise<void>((r) => setTimeout(r, 0));
      if (this.queued === this.ran) return;
    }
  }

  get state(): SessionState {
    return {
      view: this.view,
      staged: this.cursor,
      redo: this.history.length - this.cursor,
      ops: this.pendingOps(),
      dirty: this.dirty,
      kept: this.kept,
      held: this.held,
    };
  }

  /** Journaled edits are held (see `SessionState.held`). */
  get isHeld(): boolean {
    return this.held;
  }

  /** The head's own bytes: the revision as opened, or as last saved here. */
  get baseBytes(): Uint8Array {
    return this.head;
  }

  /** The view is not what the head holds. */
  get dirty(): boolean {
    return this.cursor !== this.savedCursor;
  }

  /** The steps done, oldest first (copies). */
  get stagedSteps(): JournalStep[] {
    return this.history.slice(0, this.cursor).map((s) => ({ label: s.label, ops: [...s.ops] }));
  }

  /**
   * Sets the pass run after each staged edit, undo, redo or restore (one at a time; null removes it). Returns the
   * remover, which removes only this pass.
   */
  setPostApply(fn: PostApply | null): () => void {
    this.postApply = fn;
    // Edits restored from the journal at open were applied before any pass was set: their view runs it now (in the
    // queue, like any change), so a save before the next edit writes fresh results too.
    if (fn) {
      void this.serial(async () => {
        if (this.postApply !== fn || this.cursor === 0 || this.view.recalculated) return;
        const view = await this.after(this.view, { prev: null, ops: this.done().flatMap((s) => s.ops), incremental: false });
        if (view === this.view) return;
        this.view = view;
        this.emit();
      });
    }
    return () => {
      if (this.postApply === fn) this.postApply = null;
    };
  }

  /** The view after the post-apply pass, or `view` itself when there is none or it gave nothing. */
  private async after(view: SessionView, ctx: PostApplyContext): Promise<SessionView> {
    const fn = this.postApply;
    if (!fn) return view;
    try {
      return (await fn(view, ctx)) ?? view;
    } catch {
      return view;
    }
  }

  /** The view the steps make from the origin, after the post-apply pass when any are done. */
  private async rebuild(steps: readonly JournalStep[]): Promise<SessionView> {
    const view = await this.compute(steps);
    return steps.length > 0 ? this.after(view, { prev: null, ops: steps.flatMap((s) => s.ops), incremental: false }) : view;
  }

  subscribe(fn: Listener): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private emit(): void {
    const s = this.state;
    for (const fn of [...this.listeners]) fn(s);
  }

  private opCount(steps: readonly JournalStep[]): number {
    return steps.reduce((n, s) => n + s.ops.length, 0);
  }

  /** The steps done. */
  private done(): JournalStep[] {
    return this.history.slice(0, this.cursor);
  }

  /** Operations not saved: those past the saved cursor; walking back past it (or away from it) counts its distance. */
  private pendingOps(): number {
    if (!this.dirty) return 0;
    if (this.savedCursor !== UNREACHABLE && this.cursor > this.savedCursor) return Math.max(1, this.opCount(this.history.slice(this.savedCursor, this.cursor)));
    if (this.savedCursor !== UNREACHABLE) return Math.max(1, this.opCount(this.history.slice(this.cursor, this.savedCursor)));
    return Math.max(1, this.opCount(this.done()));
  }

  private serial<T>(run: () => Promise<T>, change = true): Promise<T> {
    if (change) this.queued++;
    const counted = change
      ? async () => {
          try {
            return await run();
          } finally {
            this.ran++;
          }
        }
      : run;
    const next = this.queue.then(counted, counted);
    this.queue = next.catch(() => undefined);
    return next;
  }

  private async applyOn(bytes: Uint8Array, hash: string, ops: OfficePatch[]): Promise<SessionView> {
    const outcome: OperationOutcome = await this.engine.applyOperationsDetailed(bytes, { base_hash: hash, ops });
    const inspection = await this.engine.inspectDocument(outcome.bytes);
    return { bytes: outcome.bytes, inspection };
  }

  /** The view the steps make, from the origin. */
  private compute(steps: readonly JournalStep[]): Promise<SessionView> {
    const ops = steps.flatMap((s) => s.ops);
    if (ops.length === 0) return Promise.resolve({ bytes: this.origin, inspection: this.originInspection });
    return this.applyOn(this.origin, this.originInspection.base_hash, ops);
  }

  /**
   * Journals what is not saved, on the head's bytes: the steps done past the saved cursor. A view walked back past the
   * saved cursor (or away from it) is no list of steps on the head's bytes; nothing is journaled for it, and it saves
   * itself within a beat. Nothing unsaved: the journal goes.
   */
  private persist(): void {
    if (!this.dirty) {
      this.journal.clear();
      this.kept = true;
      return;
    }
    if (this.savedCursor === UNREACHABLE || this.cursor < this.savedCursor) {
      this.journal.clear();
      return;
    }
    this.kept = this.journal.save(this.history.slice(this.savedCursor, this.cursor));
  }

  /**
   * Folds the oldest saved steps into the origin (the head's bytes are the view at the saved cursor), so a long session
   * never reaches the most steps the journal keeps or the most operations one rebuild takes. Undo stops at the head
   * then. Only steps already saved and done are folded; nothing unsaved is.
   */
  private compact(): void {
    if (this.savedCursor === UNREACHABLE || this.savedCursor === 0 || this.cursor < this.savedCursor) return;
    this.history = this.history.slice(this.savedCursor);
    this.cursor -= this.savedCursor;
    this.folded += this.savedCursor;
    this.savedCursor = 0;
    this.origin = this.head;
    this.originInspection = this.headInspection;
  }

  /** Whether `steps` more steps of `ops` operations done fit the most one rebuild and the journal take. */
  private fits(ops: number): boolean {
    return this.cursor < JOURNAL_MOST_STEPS && this.opCount(this.done()) + ops <= SESSION_MOST_OPS;
  }

  /** What an edit changed, for it to be drawn alone. The edit is made by then: whatever fails here, it is only drawn whole. */
  private deltaFrom(made: SessionView, ops: readonly OfficePatch[]): SheetDelta | null {
    try {
      return deltaOf(this.view, made, ops);
    } catch {
      return null;
    }
  }

  /**
   * Stages one edit: applied on the view at once (only its own operations), kept when the engine takes it; the steps
   * undone are dropped (a saved cursor among them is then reached by no step). A refusal stages nothing and says why.
   * A crash is tried once more on the engine's fresh worker.
   */
  stage(step: JournalStep, refuse?: (was: SessionView, now: SessionView) => Promise<string | null>): Promise<StageResult> {
    return this.serial(async () => {
      if (step.ops.length === 0) return { ok: true } as StageResult;
      if (this.held) return { ok: false, message: SESSION_WORDS.held };
      if (!this.fits(step.ops.length)) this.compact();
      if (!this.fits(step.ops.length)) return { ok: false, message: SESSION_WORDS.tooMany };
      const attempt = () => this.applyOn(this.view.bytes, this.view.inspection.base_hash, step.ops);
      let view: SessionView;
      try {
        view = await attempt();
      } catch (e) {
        if (!isWasmCrash(e)) return { ok: false, message: failureWords(e, "edit") };
        try {
          view = await attempt();
        } catch (again) {
          return { ok: false, message: failureWords(again, "edit") };
        }
      }
      const why = refuse ? await refuse(this.view, view).catch(() => SESSION_WORDS.editFailed) : null;
      if (why !== null) return { ok: false, message: why };
      const made = await this.after(view, { prev: this.view, ops: step.ops, incremental: true });
      const delta = this.deltaFrom(made, step.ops);
      this.view = delta ? { ...made, delta } : made;
      if (this.savedCursor > this.cursor) this.savedCursor = UNREACHABLE;
      this.history = [...this.done(), { label: step.label, ops: [...step.ops] }];
      this.cursor = this.history.length;
      this.persist();
      this.emit();
      return { ok: true } as StageResult;
    });
  }

  /**
   * Undo or redo, across saves: the cursor is taken when the change runs, not when it was asked (an undo queued behind
   * an edit, which drops the redo steps, acts on the history as it is then). Walking past the saved cursor makes the
   * view dirty: it saves itself in turn.
   */
  private move(way: "undo" | "redo"): Promise<StageResult> {
    return this.serial(async () => {
      if (this.held) return { ok: false, message: SESSION_WORDS.held };
      const to = way === "undo" ? this.cursor - 1 : this.cursor + 1;
      if (to < 0 || to > this.history.length) return { ok: true } as StageResult;
      return this.walk(to);
    });
  }

  /** The view as the first `to` steps make it, and the cursor there. */
  private async walk(to: number): Promise<StageResult> {
    try {
      this.view = await this.rebuild(this.history.slice(0, to));
    } catch (e) {
      // The cursor stays where it was: the view still matches the steps done.
      return { ok: false, message: failureWords(e, "edit") };
    }
    this.cursor = to;
    this.persist();
    this.emit();
    return { ok: true };
  }

  /**
   * Undoes the newest steps, all at once, when they are exactly these (`steps`: each one's operations as staged, oldest
   * first): what they changed comes back whole, its formatting too, and Redo brings them back. False, and nothing
   * changed, when they are not (another edit since, one undone, or folded into the origin) or the engine failed.
   */
  takeBack(steps: readonly (readonly OfficePatch[])[]): Promise<boolean> {
    return this.serial(async () => {
      const to = this.cursor - steps.length;
      if (this.held || !steps.length || to < 0) return false;
      const same = steps.every((ops, i) => {
        const done = this.history[to + i]!.ops;
        return done.length === ops.length && done.every((op, k) => op === ops[k]);
      });
      return same && (await this.walk(to)).ok;
    });
  }

  undo(): Promise<StageResult> {
    return this.move("undo");
  }

  redo(): Promise<StageResult> {
    return this.move("redo");
  }

  /**
   * Drops every edit not saved and its journal, held edits included: the view goes back to the head (the revision as
   * opened, or as last saved here). The history is cut there: nothing undone or unsaved is left to redo.
   */
  discard(): Promise<void> {
    return this.serial(async () => {
      this.folded += this.history.length;
      this.history = [];
      this.cursor = 0;
      this.savedCursor = 0;
      this.origin = this.head;
      this.originInspection = this.headInspection;
      this.view = { bytes: this.head, inspection: this.headInspection };
      this.journal.clear();
      this.kept = true;
      this.held = false;
      this.emit();
    });
  }

  /**
   * Stores the view's bytes (written and verified by the engine) as a new revision, refused if the file moved on
   * (`expectHead`, `expectSha256`). Only the snapshot is taken in the queue: the upload runs outside it, so edits, undo
   * and redo go on meanwhile (they stay dirty, for the next save). Saved: the head is the snapshot, its cursor the saved
   * one, and the journal moves to it (`journalFor`). Refused or failed: every step stays, journaled.
   */
  async save(sink: DeliverableSaveSink, info: DeliverableSaveInfo): Promise<SaveResult> {
    const snap = await this.serial(async () => (this.dirty ? { view: this.view, cursor: this.cursor, history: this.history, folded: this.folded } : null));
    if (!snap) return { ok: true, version: null } as SaveResult;
    const blob = new Blob([snap.view.bytes as Uint8Array<ArrayBuffer>], { type: info.mediaType });
    let out: { version: string | null; sha256?: string | null };
    try {
      out = await sink.save(blob, info);
    } catch (e) {
      const conflict = isSaveConflict(e);
      return { ok: false, conflict, message: conflict ? SESSION_WORDS.conflict : e instanceof Error && e.message ? e.message : SESSION_WORDS.saveFailed } as SaveResult;
    }
    // Marked in the queue, after the edits made while it uploaded: they stay dirty, past the snapshot's cursor.
    return this.serial(async () => {
      this.head = snap.view.bytes;
      this.headInspection = snap.view.inspection;
      // The snapshot's steps are still the history's first ones (less any folded into the origin meanwhile) unless an
      // edit after an undo dropped some of them: the saved state is then reached by no cursor, and the view stays dirty.
      const shift = this.folded - snap.folded;
      const at = snap.cursor - shift;
      const intact = at >= 0 && at <= this.history.length && this.history.slice(0, at).every((step, i) => step === snap.history[i + shift]);
      this.savedCursor = intact ? at : UNREACHABLE;
      // The journal moves to the new head: edits made after this save are kept on the bytes it stored. With no way to
      // name that head, nothing more is journaled (a journal on the old head's name would hold steps for other bytes).
      const next = out.version && out.sha256 && this.journalFor ? this.journalFor(out.version, out.sha256) : null;
      this.journal.clear();
      this.journal = next ?? new OpJournal({ deliverableId: "", baseRevisionId: null, baseSha256: null }, null);
      this.persist();
      this.emit();
      return { ok: true, version: out.version, sha256: out.sha256 ?? null } as SaveResult;
    });
  }
}
