// The PDF editor's state for one open PDF, shared by its bar, its page overlay, its page organizer and its signature
// pad: Edit on or off, the tool and its ink, the session (`pdfEditSession.ts`) and what it stages, Undo and Redo, the
// save every edit makes by itself (`AUTOSAVE_MS` after the last one; at once with Cmd/Ctrl+S, on leaving the page, and
// before the surface closes or sends to the thread), staged redactions applied only on purpose (Apply redactions), a
// conflict, a failed save (Retry) or a refusal in one line, and Compare's changes. The engine (`pill-pdf-wasm`) is first asked for when someone presses Edit or opens Compare:
// reading a PDF never loads it.

import { createEffect, createMemo, createSignal, onCleanup, untrack, type Accessor } from "solid-js";
import { AUTOSAVE_MS, keptWords, type SaveState, type SaveStateDetail } from "../adapterContract";
import { sentences } from "../around";
import type { CompareChange } from "../notes/notesModel";
import { confirmDiscard, useDeliverableHost } from "../hostContext";
import { localFileOf, localRangeOf, readHeldBounded } from "../localBytes";
import { typingIn } from "../../shell/typing";
import { isSafeFileUrl } from "../types";
import { isPdfCrash, PdfRefusal, sharedPdfEngine, type PdfEngineClient } from "./pdfClient";
import { PdfEditSession, PdfJournal, PDF_MOST_BYTES, PDF_SESSION_WORDS, pdfFailureWords, type PdfSaveResult, type PdfSessionState } from "./pdfEditSession";
import { PDF_COLORS, STAMP_WORDS, TOOL_GROUPS, changesPages, fieldLabel, fieldValues, groupOf, marksAfter, movable, pdfCompareChanges, shifted, stepLabel, toolForKey, type PdfFormStep, type PdfTool, type PdfToolGroup } from "./pdfEditModel";
import { PDF_OBJECT_WORDS, canMove, duplicated, hasWords, liveObjects, newOid, objectWord, restyled, styleOf, translated, type PdfObject, type PdfObjectStyle } from "./pdfObjects";
import type { PdfInspection, PdfLiveOp, PdfOp, PdfStagedOp, Point, Rect, Rgb, SignatureInk } from "./pdfTypes";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

export const PDF_EDIT_WORDS = {
  get redactPreview() { return t("deliverables.deploy.preview"); },
  get applyRedactions() { return t("deliverables.pdf.applyRedactions"); },
  get edit() { return t("deliverables.edit"); },
  get opening() { return t("deliverables.pdf.openingTheEditor"); },
  get undo() { return t("deliverables.undo"); },
  get redo() { return t("deliverables.redo"); },
  get pages() { return t("deliverables.pdf.pages"); },
  get keepCopy() { return t("deliverables.save.downloadMyVersion"); },
  get keepCopyFailed() { return t("deliverables.pdf.copyFailed"); },
  /** The same in a conflict, whose line is all a phone draws of it: what is wrong with the file stays said. */
  get keepCopyFailedNewer() { return t("deliverables.pdf.copyFailedNewer"); },
  get discard() { return t("deliverables.save.discardEdits"); },
  get discardAsk() { return t("deliverables.save.dropYourUnsavedEdits"); },
  get closeUnsaved() { return t("deliverables.save.closeUnsaved"); },
  get dismiss() { return t("deliverables.dismiss"); },
  get retry() { return t("deliverables.retry"); },
  get tryAgain() { return t("deliverables.tryAgain"); },
  redactAsk: (n: number): string => (n === 1 ? t("deliverables.pdf.redactOne") : t("deliverables.pdf.redactMany", { n: String(n) })),
  redactDropAsk: (n: number): string => (n === 1 ? t("deliverables.pdf.dropRedactOne") : t("deliverables.pdf.dropRedactMany", { n: String(n) })),
  get redactPending() { return t("deliverables.pdf.redactPending"); },
  get readOnlyEncrypted() { return t("deliverables.pdf.lockedRead"); },
  get readOnlySigned() { return t("deliverables.pdf.signedRead"); },
  get sendBlocked() { return t("deliverables.office.unsavedSend"); },
  fieldRefused: (field: string) => t("deliverables.pdf.fieldRefused", { field }),
  leftOut: (what: string) => t("deliverables.pdf.leftOut", { what }),
  get revert() { return t("deliverables.pdf.revert"); },
  revertField: (field: string) => t("deliverables.pdf.revertField", { field }),
} as const;

/** What a form field takes: words or a choice, a box ticked or not, several choices. */
export type PdfFieldValue = string | boolean | string[];

/** A field's value that was not staged: what was entered (still shown in the field), and why, without the field's name. */
export interface PdfFieldRefusal {
  value: PdfFieldValue;
  why: string;
  /** Its notice was dismissed: it isn't said again when another field's notice goes, or when the same value is refused again. */
  dismissed?: boolean;
}

/**
 * How a field's fill was answered: `staged` (or already its value); `refused`, the value now kept in `refusals`; or
 * `held`, not taken and kept nowhere (editing is held, or a Revert came first), so the box that has it holds on to it.
 */
export type PdfFill = "staged" | "refused" | "held";

/** What the bar's one line says: words of its own, or a field whose value was refused (why is in `refusals`). */
export type PdfNotice = string | { readonly field: string };
/** The refused field a notice names, if it names one: by its whole name (`buyer.name` and `seller.name` read the same). */
export const refusedField = (n: PdfNotice | null | undefined): string | null => (n && typeof n !== "string" ? n.field : null);

export type PdfEditPhase = "off" | "opening" | "on";

/** The adapter props the editor reads (both adapter contracts give them). */
export interface PdfEditProps {
  deliverable: { id: string; name: string; media_type: string };
  revision: { id: string; sha256?: string | null; byte_size?: number | null } | null;
  fileUrl: string;
  placement: string;
  readOnly: boolean;
  onSaveStateChange: (state: SaveState, detail?: SaveStateDetail) => void;
  compareWith?: { revision?: { byte_size?: number | null } | null; fileUrl: string } | null;
  onCompareChanges?: (changes: readonly CompareChange[] | null) => void;
}

/** What the PDF view lends the editor. */
export interface PdfEditHostView {
  props: PdfEditProps;
  /** The page shown (0-based) and going to another. */
  page: Accessor<number>;
  go: (page: number) => void;
  /** CSS pixels a point of the page is drawn at now. */
  scale: Accessor<number>;
  /** The bytes at an address, through `sharedPdfBytes` (only the view's own stream address that ran out is minted again); `signal`: no longer wanted. */
  readBytes: (url: string, signal?: AbortSignal) => Promise<Uint8Array>;
  /** Draws these bytes in place of the revision's (null: back to the revision's). */
  showBytes: (bytes: Uint8Array | null) => void;
}

/** A text box or note being typed: a new one, a placed one's words again (`oid`), or a file note's (`markId`). */
export interface PdfTyping {
  kind: "text" | "note";
  page: number;
  rect: Rect;
  at: Point;
  text: string;
  oid?: string;
  markId?: string;
}

/**
 * What an open box holds that the engine has not answered yet: staged (settling once it has), or dropped. A form value it
 * refused is no draft: `refusals` alone keeps it.
 */
export interface PdfDraft {
  stage: () => unknown;
  drop: () => void;
  /** What staging it would stage: for a copy of the file made while nothing can be staged (a conflict). */
  op?: () => PdfStagedOp | null | undefined;
  /** The form field the box fills, by its whole name. */
  field?: string;
}

/** The tool whose ink an object takes (its colour is remembered per tool, as Acrobat's tool properties are). */
export function toolOfOp(op: PdfLiveOp["op"]): PdfTool {
  switch (op) {
    case "text_box":
      return "text";
    case "signature":
      return "sign";
    case "highlight":
    case "underline":
    case "strike":
    case "note":
    case "ink":
    case "rect":
    case "arrow":
    case "stamp":
    case "redact":
      return op;
    default:
      return "select";
  }
}

const COLOR_OF = (id: string) => PDF_COLORS.find((k) => k.id === id)!.rgb;
/** Each tool's first ink: highlights yellow, text black, marks on the page red, as a reviewer's pens are. */
const FIRST_COLORS: Partial<Record<PdfTool, Rgb>> = {
  highlight: COLOR_OF("yellow"),
  underline: COLOR_OF("blue"),
  strike: COLOR_OF("red"),
  ink: COLOR_OF("red"),
  rect: COLOR_OF("red"),
  arrow: COLOR_OF("red"),
  text: COLOR_OF("ink"),
  note: COLOR_OF("yellow"),
  stamp: [0.75, 0.13, 0.13],
  sign: [0.08, 0.13, 0.32],
};

/** Places that put a new mark straight into Select, chosen (Preview's way): one at a time is the usual case. */
const SELECT_AFTER: ReadonlySet<PdfTool> = new Set(["text", "note", "rect", "arrow", "stamp", "sign"]);

export interface PendingSignature {
  ink: SignatureInk;
  /** Width over height of the signature's box. */
  aspect: number;
}

/**
 * Whether Edit and Compare may read a PDF's whole bytes from this address: one a browser may fetch (`isSafeFileUrl`), or
 * a range read held on this device now (`local:range-…`, a PDF over a pill.link relay, `localBytes.ts`), which
 * `PdfAdapter`'s `readBytesFor` reads whole without a fetch. A `local:` address nothing holds (never held, or let go) is
 * not one; `isSafeFileUrl` itself still refuses every `local:` address, as nothing a browser may link to or save.
 */
export function isReadablePdfUrl(url: unknown): url is string {
  return isSafeFileUrl(url) || (typeof url === "string" && Boolean(localRangeOf(url)));
}

/**
 * A PDF's whole bytes held on this device (a held Blob, or a range read over pill.link read whole), for Edit and Compare:
 * null for an address not held here (the caller fetches it). One larger than the engine opens (`most`) is refused as it
 * would be there (`too_large`), known by its size alone: never read whole, so nothing past it is downloaded.
 */
export async function readHeldPdfBytes(url: string, signal: AbortSignal, most: number = PDF_MOST_BYTES): Promise<Uint8Array | null> {
  const res = await readHeldBounded(url, most, signal);
  if (!res) return null;
  if (res.s === "big") throw new PdfRefusal({ code: "too_large", op_index: null, message: PDF_SESSION_WORDS.tooLarge });
  return res.bytes;
}

/**
 * Whether a PDF held on this device is larger than the engine opens (`most`), known by its size alone and refused as the
 * engine would refuse it (`too_large`): a held Blob by its size, a range read by its probe. Nothing is read whole, and an
 * address not held here is let through unread (no fetch). Compare asks it of both sides before it reads either whole.
 */
export async function assertHeldPdfFits(url: string, signal: AbortSignal, most: number = PDF_MOST_BYTES): Promise<void> {
  const local = localFileOf(url);
  if (local) {
    if (local.size > most) throw new PdfRefusal({ code: "too_large", op_index: null, message: PDF_SESSION_WORDS.tooLarge });
    return;
  }
  const range = localRangeOf(url);
  if (!range) return;
  const { size } = await range.probe(signal);
  if (signal.aborted) throw new DOMException("Aborted", "AbortError");
  if (size > most) throw new PdfRefusal({ code: "too_large", op_index: null, message: PDF_SESSION_WORDS.tooLarge });
}

/**
 * Whether a revision's recorded size (`byte_size`) is larger than the engine opens (`most`): Edit and Compare refuse it
 * before a byte of it is read, and the Compare viewer reads it by range instead of whole. No size known is no refusal.
 */
export function isOversizedPdfRevision(revision: { byte_size?: number | null } | null | undefined, most: number = PDF_MOST_BYTES): boolean {
  return typeof revision?.byte_size === "number" && Number.isFinite(revision.byte_size) && revision.byte_size > most;
}

/**
 * A PDF's whole bytes by address, read once while anything holds them: the view drawing a revision, and Compare reading
 * both sides, share one GET per address (a record read again never reads its bytes again). `retain` holds an address
 * (its release is idempotent, and the last one lets the bytes go at once); `read` answers a read in flight or held,
 * else loads it. A failed read is never kept, and a read nothing holds is let go once it settles. The bytes are shared:
 * whoever hands them on to a worker that takes its buffer (pdf.js does) hands on a copy.
 */
export class PdfBytesCache {
  private readonly entries = new Map<string, { refs: number; bytes: Promise<Uint8Array> | null }>();

  retain(url: string): () => void {
    let e = this.entries.get(url);
    if (!e) this.entries.set(url, (e = { refs: 0, bytes: null }));
    e.refs++;
    const held = e;
    let released = false;
    return () => {
      if (released) return;
      released = true;
      held.refs--;
      if (held.refs <= 0 && this.entries.get(url) === held) this.entries.delete(url);
    };
  }

  read(url: string, load: () => Promise<Uint8Array>): Promise<Uint8Array> {
    const found = this.entries.get(url);
    if (found?.bytes) return found.bytes;
    const e = found ?? { refs: 0, bytes: null };
    if (!found) this.entries.set(url, e);
    const bytes = (async () => load())();
    e.bytes = bytes;
    bytes.then(
      () => {
        if (e.refs <= 0 && this.entries.get(url) === e) this.entries.delete(url);
      },
      () => {
        if (e.bytes === bytes) e.bytes = null;
        if (e.refs <= 0 && this.entries.get(url) === e) this.entries.delete(url);
      },
    );
    return bytes;
  }

  /**
   * A hold moved to the fresh address of the same file (a ticket minted again): the old address is let go through its
   * `release`, and the fresh one is held, with the bytes read at the old one. A read still in flight hands them on once
   * it lands, and nothing if it fails: the fresh address is then read for itself. Answers the fresh hold's release.
   */
  rehold(release: () => void, from: string, to: string): () => void {
    const bytes = this.entries.get(from)?.bytes;
    const keep = this.retain(to);
    release();
    bytes?.then(
      (b) => void (this.entries.has(to) && this.read(to, () => Promise.resolve(b))),
      () => undefined,
    );
    return keep;
  }

  /** Whether an address's whole bytes are held or being read now. */
  has(url: string): boolean {
    return Boolean(this.entries.get(url)?.bytes);
  }

  /** Addresses held or in flight (tests). */
  get size(): number {
    return this.entries.size;
  }
}

/** The app's one cache of PDF bytes, shared by every PDF view and its Compare. */
export const sharedPdfBytes = new PdfBytesCache();

// What the PDF view reads of the editor's model (the rail's Annotations, the zoom keys): through the controller, the one
// door it has into the editor's logic.
export { annotationRows, marksAfter, wheelZoom, zoomKey, type PdfAnnotRow, type PdfMarkIn } from "./pdfEditModel";
export { objectWord } from "./pdfObjects";
export type { Rect, Rgb } from "./pdfTypes";

export type PdfEditController = ReturnType<typeof createPdfEditController>;

export function createPdfEditController(view: PdfEditHostView, engineOf: () => PdfEngineClient = sharedPdfEngine) {
  const host = useDeliverableHost();
  const props = view.props;
  const [phase, setPhase] = createSignal<PdfEditPhase>("off", { ownedWrite: true });
  const [state, setState] = createSignal<PdfSessionState | null>(null, { ownedWrite: true });
  const [inspection, setInspection] = createSignal<PdfInspection | null>(null, { ownedWrite: true });
  const [tool, setToolRaw] = createSignal<PdfTool>("select", { ownedWrite: true });
  const [colors, setColors] = createSignal<Partial<Record<PdfTool, Rgb>>>({ ...FIRST_COLORS }, { ownedWrite: true });
  const [textSize, setTextSize] = createSignal(12, { ownedWrite: true });
  const [textAlign, setTextAlign] = createSignal<0 | 1 | 2>(0, { ownedWrite: true });
  const [strokeWidth, setStrokeWidth] = createSignal(2, { ownedWrite: true });
  /** Ink's nib for the next stroke: 1 a pen, 0.4 a marker (`INK_NIBS`). */
  const [inkOpacity, setInkOpacity] = createSignal(1, { ownedWrite: true });
  /** The form field filled in the foot's sheet (a finger on a field too small for its words), if one is. */
  const [formSheet, setFormSheet] = createSignal<PdfFormStep | null>(null, { ownedWrite: true });
  /**
   * Values the engine refused, by field: each field goes on showing its own, marked, until it takes one. The one record of
   * them, whatever box they were typed in, and unsaved while any is in it. `refused` is the record as it stands (a signal
   * just written reads its old value until the flush); `fileRefusals` alone writes both.
   */
  const [refusals, setRefusals] = createSignal<ReadonlyMap<string, PdfFieldRefusal>>(new Map(), { ownedWrite: true });
  let refused: ReadonlyMap<string, PdfFieldRefusal> = new Map();
  /** Redact's Preview: staged areas drawn as Save leaves them (solid black), not as red outlines. */
  const [redactPreview, setRedactPreview] = createSignal(false, { ownedWrite: true });
  /** The tool each group last used: the group's button shows and chooses it. */
  const [groupTools, setGroupTools] = createSignal<Partial<Record<PdfToolGroup, PdfTool>>>({}, { ownedWrite: true });
  /** A change to an object shown at once, while its step is staged (a dragged box never springs back for a frame). */
  const [pending, setPending] = createSignal<ReadonlyMap<string, PdfLiveOp>>(new Map(), { ownedWrite: true });
  const [typing, setTyping] = createSignal<PdfTyping | null>(null, { ownedWrite: true });
  const [stampWord, setStampWord] = createSignal(STAMP_WORDS[0]!, { ownedWrite: true });
  const [signature, setSignature] = createSignal<PendingSignature | null>(null, { ownedWrite: true });
  const [padOpen, setPadOpen] = createSignal(false, { ownedWrite: true });
  const [organizer, setOrganizer] = createSignal(false, { ownedWrite: true });
  const [selected, setSelected] = createSignal<string | null>(null, { ownedWrite: true });
  /** The fields last given their own value back (Revert, Undo, Discard): each shows it even while it has the keys. */
  const [reverted, setReverted] = createSignal<{ readonly names: readonly string[] } | null>(null, { ownedWrite: true });
  const [said, setSaid] = createSignal<PdfNotice | null>(null, { ownedWrite: true });
  const setNotice = (words: string | null) => void setSaid(words);
  /** The notice in words. */
  const notice = (): string | null => {
    const n = said();
    if (n === null || typeof n === "string") return n;
    const r = refusals().get(n.field);
    return r ? refusedWords(n.field, r.why) : null;
  };
  const [conflict, setConflict] = createSignal(false, { ownedWrite: true });
  /** The conflict as it stands, held plainly as `refused` is; `markConflict` alone writes both. */
  let inConflict = false;
  const markConflict = (on: boolean) => {
    inConflict = on;
    setConflict(on);
  };
  /** A save is landing in the background: editing goes on meanwhile. */
  const [saving, setSaving] = createSignal(false, { ownedWrite: true });
  /** Staged redactions being applied: the one save that holds editing until it lands. */
  const [applying, setApplying] = createSignal(false, { ownedWrite: true });
  /** Why the last save failed (not a conflict): said with Retry; nothing is saved by itself again until the next edit. */
  const [saveError, setSaveError] = createSignal<string | null>(null, { ownedWrite: true });
  /**
   * The same as it stands, held plainly: the edit that clears a failure schedules its save in the same turn, and the
   * signal still reads the failure until the flush. `markSaveError` alone writes both.
   */
  let failure: string | null = null;
  const markSaveError = (why: string | null) => {
    failure = why;
    setSaveError(why);
  };
  const [inFlight, setInFlight] = createSignal(0, { ownedWrite: true });
  let live: PdfEditSession | null = null;
  let disposed = false;
  let unsubscribe: (() => void) | null = null;
  /** The autosave's timer. */
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** The save running now (an autosave or Apply redactions): one at a time. */
  let running: Promise<boolean> | null = null;
  /** A save's own state words are said by the save; the session's emits meanwhile say none. */
  let inSave = false;
  /**
   * The revision the edits stand on (the compare-and-swap's `expect_head`): the one opened, then each one a save here
   * made, ahead of the surface taking it in place (an edit typed while one saved goes out before the surface has it).
   */
  let head: { id: string | null; sha256: string | null } | null = null;
  /** A save landed here (the bytes it stored are the file's now). */
  let savedAny = false;
  onCleanup(() => {
    disposed = true;
    clearTimeout(timer);
    unsubscribe?.();
  });

  const report = (s: SaveState, detail?: SaveStateDetail) => {
    if (disposed) return;
    // Staged redactions are never saved by themselves: said with every word while they wait, so leaving the page asks.
    // The session's own state, never the signal (written just before, it reads its old value until the flush).
    const staged = !detail?.reset && (live?.state.redactions ?? 0) > 0;
    const said = staged ? { ...detail, stagedRedactions: true } : detail;
    if (!draftOpen || s === "readonly") return props.onSaveStateChange(s, said);
    // Words in an open box, or an edit the engine is still staging, are in no save yet: the file is never "saved" while
    // they wait, so leaving it runs its close steps.
    const { reset: _, ...rest } = said ?? {};
    if (s === "saved") props.onSaveStateChange("unsaved", { pendingEdits: 0, ...rest, openDraft: true });
    else props.onSaveStateChange(s, { ...rest, openDraft: true });
  };

  /**
   * Words typed in an open box (a text box, a note, a form's field on the page or in the sheet) and not yet staged, by
   * the box: how to stage them, and how the box goes back to what is staged. Held here, never read off the focus: a box
   * the surface's move re-inserted (WebKit, no `moveBefore`) has lost it with no `blur`, its words still in it.
   */
  const drafts = new Map<HTMLElement, PdfDraft>();
  /** Some box held a draft, some field a refused value, or some edit was being staged, when the surface was last told. */
  let draftOpen = false;
  /** Whether something typed is in no staged edit: a box's draft, or a value the engine refused. */
  const unstagedWords = () => drafts.size > 0 || refused.size > 0;
  /**
   * Edits asked for and not yet answered by the engine (a step, an Undo, a Redo), those waiting their turn too. Most have
   * no box to hold them (a checkbox, a choice, a drawn mark, a page turned), and the session knows none of them yet.
   */
  let staging = 0;
  const countStaging = (by: 1 | -1) => {
    staging += by;
    tellUnstaged();
  };
  /** A box's draft as it stands: null once it is answered, dropped, or typed back to what is staged. */
  const setDraft = (box: HTMLElement, d: PdfDraft | null) => {
    if (d) {
      drafts.set(box, d);
      // The same field typed in another box since: that one is what it holds now.
      if (d.field !== undefined) for (const [other, x] of [...drafts]) if (other !== box && x.field === d.field) drafts.delete(other);
    } else drafts.delete(box);
    tellUnstaged();
  };
  const fileRefusals = (next: ReadonlyMap<string, PdfFieldRefusal>) => {
    refused = next;
    setRefusals(next);
    tellUnstaged();
  };
  /** The surface told as the first unstaged words or edit come, and as the last go. */
  const tellUnstaged = () => {
    const open = unstagedWords() || staging > 0;
    if (open === draftOpen) return;
    draftOpen = open;
    const st = live?.state;
    // A save landing, a conflict and a failed save have their own word, and each says the drafts as it changes.
    if (!st || inSave || inConflict || failure) return;
    if (st.unsaved || st.redactions > 0) report("unsaved", { pendingEdits: pendingOf(st) });
    else report(props.readOnly ? "readonly" : "saved", { reset: true });
  };
  // The word it opens with, and again as the file turns read-only or writable: only then (the surface moved, or its own
  // save's revision taken in place, reads the same answer again), and never over the word of edits that wait, a save
  // that is out, a conflict or a failure: the surface would take the file for saved and let it go without asking.
  createEffect(
    createMemo(() => props.readOnly),
    (ro) => {
      const st = live?.state;
      if (unstagedWords() || staging > 0 || inSave || inConflict || failure || st?.unsaved || (st?.redactions ?? 0) > 0) return;
      report(ro ? "readonly" : "saved");
    },
  );
  const hasDraft = (box: HTMLElement) => drafts.has(box);
  /** Whether some box holds a draft for the form field: words typed over what it has, in whichever of its boxes. */
  const fieldHasDraft = (name: string) => [...drafts.values()].some((d) => d.field === name);
  /** Stages the open drafts (those `of` picks), whatever has the focus; one that cannot be staged stays open. */
  const stageDrafts = async (of: (box: HTMLElement, d: PdfDraft) => boolean = () => true) => {
    for (const [box, d] of [...drafts]) {
      if (!of(box, d)) continue;
      try {
        await d.stage();
      } catch {
        // It says why itself; the rest still settle.
      }
    }
  };
  /**
   * The person chose to drop what is unsaved: the open drafts and the refused values with it, before their boxes go (a
   * box going stages its own). Each field shows its own value again.
   */
  const dropDrafts = () => {
    const all = [...drafts.values()];
    const names = [...new Set([...refused.keys(), ...all.flatMap((d) => d.field ?? [])])];
    // An answer still on its way says nothing now.
    for (const [name, fill] of fills) fills.set(name, fill + 1);
    retrying.clear();
    drafts.clear();
    if (refusedField(untrack(said)) !== null) setSaid(null);
    // Told by whoever drops them, once the edits are dropped too.
    draftOpen = false;
    refused = new Map();
    setRefusals(refused);
    for (const d of all) d.drop();
    if (names.length > 0) setReverted({ names });
    setTyping(null);
  };

  /** Where editing may be offered at all: a writable place, a host that stores bytes, not a card or Compare. */
  const offered = () => !props.readOnly && !!host?.saveSink && props.placement !== "inline" && props.placement !== "compare";
  const active = () => phase() === "on";
  const editable = () => inspection()?.capabilities.level === "editable";
  // A background save never holds editing: only a conflict, held edits, or redactions being applied do.
  const canEdit = () => active() && editable() && offered() && !applying() && !conflict() && !(state()?.held ?? false);
  /** Edits not yet stored: an autosave due, or staged redactions waiting to be applied (never stored by themselves). */
  const dirty = () => !!state()?.unsaved || (state()?.redactions ?? 0) > 0;
  /** An edit being staged (the engine drawing it): Undo and Redo wait for it, never for a save landing. */
  const busy = () => inFlight() > 0 || applying();
  const ops = (): PdfLiveOp[] => {
    state();
    return live?.stagedOps ?? [];
  };
  const pagesChanged = () => changesPages(ops());

  const readOnlyWords = (i: PdfInspection) =>
    i.capabilities.code === "encrypted" ? PDF_EDIT_WORDS.readOnlyEncrypted : i.capabilities.code === "signed" ? PDF_EDIT_WORDS.readOnlySigned : (i.capabilities.reason ?? PDF_SESSION_WORDS.readonly);

  const setTool = (t: PdfTool) => {
    setToolRaw(t);
    setSelected(null);
    if (t !== "form") setFormSheet(null);
    setGroupTools((m) => ({ ...m, [groupOf(t)]: t }));
    if (t === "sign" && !untrack(signature)) setPadOpen(true);
  };
  /** A group's button: the tool last used in it (its first, until one is). */
  const groupTool = (g: PdfToolGroup): PdfTool => groupTools()[g] ?? TOOL_GROUPS.find((x) => x.id === g)?.tools[0] ?? "select";

  // ------------------------------------------------------------------------------------------------ live objects

  /** The marks placed while editing that are still live (selectable, movable, editable), with changes on their way. */
  const objects = createMemo<PdfObject[]>(() => {
    const p = pending();
    const list = liveObjects(ops());
    return p.size === 0 ? list : list.map((o) => (p.has(o.oid) ? { ...o, op: { ...p.get(o.oid)!, oid: o.oid } as PdfObject["op"] } : o));
  });
  const objectById = (oid: string | null) => (oid ? untrack(objects).find((o) => o.oid === oid) : undefined);
  /** The chosen object, only while its page is the one shown (nothing acts on a mark out of sight). */
  const selectedObject = () => {
    const id = selected();
    return id ? objects().find((o) => o.oid === id && o.page === view.page()) : undefined;
  };
  /** The file's own mark chosen, as the staged ops leave it. */
  const selectedMark = () => {
    const id = selected();
    const i = inspection();
    if (!id || !i || pagesChanged()) return undefined;
    return marksAfter(i.annotations, ops()).find((a) => a.id === id && a.editable && a.page === view.page());
  };
  // Redact's Preview stands only while its row does (Redact the tool, or a redaction chosen) and something is staged to
  // preview: Redact left, or its last area undone or deleted, it is off, so no stale black mask rides another tool or
  // greets the next area drawn.
  const previewable = createMemo(() => (tool() === "redact" || selectedObject()?.op.op === "redact") && (state()?.redactions ?? 0) > 0);
  createEffect(previewable, (ok) => void (!ok && untrack(redactPreview) && setRedactPreview(false)));
  // Pages rearranged: the form's fields stand aside until Save (their pages moved), so the field sheet closes; what was
  // typed in it is staged into its field as it goes.
  const pagesMoved = createMemo(pagesChanged);
  createEffect(pagesMoved, (moved) => void (moved && untrack(formSheet) && setFormSheet(null)));
  // Another page shown: nothing stays chosen or open to type on the page left behind.
  createEffect(view.page, () => {
    if (untrack(selected)) setSelected(null);
    const t = untrack(typing);
    if (t && t.page !== untrack(view.page)) setTyping(null);
  });

  /**
   * One gesture's repeats fold into one undo step (arrow-key nudges, a size stepped up and up): a gesture ends when
   * another mark is chosen or after a pause, so changes minutes apart stay steps of their own.
   */
  let gesture = 0;
  const lastAt = new Map<string, number>();
  createEffect(selected, () => void (gesture += 1));
  const mergeKey = (kind: string) => {
    const now = Date.now();
    const last = lastAt.get(kind) ?? 0;
    if (now - last > 1500) gesture += 1;
    lastAt.set(kind, now);
    return `${kind}#${gesture}`;
  };

  /** The ink the current tool (or the chosen object) takes. */
  const inkTool = (): PdfTool => {
    const o = selectedObject();
    return o ? toolOfOp(o.op.op) : tool();
  };
  const color = (): Rgb => {
    const o = selectedObject();
    const own = o ? styleOf(o.op).color : undefined;
    return own ?? colors()[inkTool()] ?? PDF_COLORS[0]!.rgb;
  };
  /** The style shown in the bar: the chosen object's own, else what the next mark takes. */
  const style = (): Required<PdfObjectStyle> => {
    const o = selectedObject();
    const own = o ? styleOf(o.op) : {};
    return { color: color(), size: own.size ?? textSize(), align: own.align ?? textAlign(), width: own.width ?? strokeWidth(), opacity: own.opacity ?? inkOpacity() };
  };

  /** Changes one object: shown at once, staged as one step (`merge` folds a gesture's repeats into one). */
  const changeObject = async (oid: string, next: PdfLiveOp, label: string, merge?: string): Promise<boolean> => {
    const op = { ...next, oid } as PdfLiveOp;
    setPending((m) => new Map(m).set(oid, op));
    try {
      return await stage(op, label, merge);
    } finally {
      setPending((m) => {
        if (m.get(oid) !== op) return m;
        const n = new Map(m);
        n.delete(oid);
        return n;
      });
    }
  };

  /** Places a new mark as a live object; marks placed one at a time are chosen at once, in Select. */
  const place = async (op: PdfOp): Promise<string | null> => {
    const oid = newOid();
    const placing = untrack(tool);
    if (!(await stage({ ...op, oid } as PdfLiveOp))) return null;
    if (SELECT_AFTER.has(placing) && untrack(tool) === placing) {
      setToolRaw("select");
      setSelected(oid);
    }
    return oid;
  };

  /** A new style: what the next mark takes, and the chosen object's own (restyled live, one step per control). */
  const setStyle = (s: PdfObjectStyle) => {
    const o = untrack(selectedObject);
    const t = untrack(inkTool);
    if (s.color) setColors((m) => ({ ...m, [t]: s.color }));
    if (s.size !== undefined) setTextSize(s.size);
    if (s.align !== undefined) setTextAlign(s.align);
    if (s.width !== undefined) setStrokeWidth(s.width);
    if (s.opacity !== undefined) setInkOpacity(s.opacity);
    if (!o || !untrack(canEdit)) return;
    const next = restyled(o.op, s, pageSize, measureText);
    if (JSON.stringify(next) === JSON.stringify(o.op)) return;
    const what = s.size !== undefined ? "size" : s.align !== undefined ? "alignment" : s.width !== undefined ? "stroke" : s.opacity !== undefined ? "nib" : "colour";
    void changeObject(o.oid, next, `Change ${objectWord(o.op)} ${what}`, mergeKey(`style:${what}:${o.oid}`));
  };
  const setColor = (c: Rgb) => setStyle({ color: c });
  /** The ink a tool's next mark takes (the words bar of Select marks with the markup tools' own). */
  const inkOf = (t: PdfTool): Rgb => colors()[t] ?? PDF_COLORS[0]!.rgb;

  /** Words' width in points at a size, set as the engine sets text boxes (Helvetica): wraps a grown text box. */
  let ctx2d: CanvasRenderingContext2D | null | undefined;
  const measureText = (text: string, size: number): number => {
    if (ctx2d === undefined) ctx2d = typeof document === "undefined" ? null : document.createElement("canvas").getContext("2d");
    if (!ctx2d) return text.length * size * 0.5;
    ctx2d.font = `100px Helvetica, Arial, sans-serif`;
    return (ctx2d.measureText(text).width / 100) * size;
  };

  /** The page's size in points, as the page overlay last measured it (for keeping moves on the page). */
  let pageSize: { width: number; height: number } | undefined;
  const setPageSize = (s: { width: number; height: number }) => void (pageSize = s);

  /** Moves the chosen object or mark by `d` points: arrow keys nudge (repeats fold into one step). */
  const nudge = (d: Point) => {
    const o = untrack(selectedObject);
    if (o) {
      if (!canMove(o.op)) return;
      const next = translated(o.op, d, pageSize);
      if (next !== o.op) void changeObject(o.oid, next, `Move ${objectWord(o.op)}`, mergeKey(`nudge:${o.oid}`));
      return;
    }
    const m = untrack(selectedMark);
    if (!m || !movable(m)) return;
    const box = shifted(m.rect, d, pageSize);
    void stage({ op: "move_annot", page: m.page, id: m.id, rect: box, oid: `mark:${m.id}` } as PdfLiveOp, "Move mark", mergeKey(`nudge:${m.id}`));
  };

  /** A copy of the chosen object, a little down and to the right, chosen in its place. */
  const duplicateSelected = async () => {
    const o = untrack(selectedObject);
    // Marks on their words stay there: a copy beside them would mark nothing.
    if (!o || !canMove(o.op)) return;
    const oid = newOid();
    if (await stage(duplicated(o.op, oid, pageSize), `Duplicate ${objectWord(o.op)}`)) setSelected(oid);
  };

  /** Opens a text box's or note's words to type again (a placed one, or a note the file already had). */
  const editWords = (id?: string) => {
    const key = id ?? untrack(selected);
    const o = objectById(key ?? null);
    if (o && hasWords(o.op)) {
      const op = o.op;
      if (op.op === "text_box") setTyping({ kind: "text", page: op.page, rect: op.rect, at: [op.rect[0], op.rect[1]], text: op.text, oid: o.oid });
      else if (op.op === "note") setTyping({ kind: "note", page: op.page, rect: [op.at[0], op.at[1], op.at[0] + 200, op.at[1] + 64], at: op.at, text: op.contents, oid: o.oid });
      return true;
    }
    const m = key ? untrack(inspection)?.annotations.find((a) => a.id === key) : undefined;
    if (m && m.editable && (m.subtype === "Text" || m.subtype === "FreeText")) {
      const at = marksAfter([m], untrack(ops))[0]?.rect ?? m.rect;
      setTyping({ kind: "note", page: m.page, rect: [at[0], at[1], at[0] + 200, at[1] + 64], at: [at[0], at[1]], text: untrack(noteWords).get(m.id) ?? m.contents ?? "", markId: m.id });
      return true;
    }
    return false;
  };
  /** A file note's words as the staged edits leave them. */
  const noteWords = createMemo(() => {
    const out = new Map<string, string>();
    for (const o of ops()) if (o.op === "edit_note") out.set(o.id, o.contents);
    return out;
  });

  /** Page tools in the bar: turn the page shown, or add a blank page after it (and go to it). */
  const turnPage = (degrees: 90 | -90) => void stage({ op: "rotate", pages: [untrack(view.page)], degrees }, degrees > 0 ? "Turn page right" : "Turn page left");
  const addBlankPage = async () => {
    const at = untrack(view.page) + 1;
    if (await stage({ op: "insert_blank", at, count: 1 }, "Insert page")) view.go(at);
  };

  // ------------------------------------------------------------------------------------------------ Edit on and off

  const enter = async () => {
    if (untrack(phase) !== "off" || !untrack(offered)) return;
    const url = untrack(() => props.fileUrl);
    if (!live && !isReadablePdfUrl(url)) return void setNotice(t("deliverables.office.thisFilesAddressCantBeOpened"));
    // A revision recorded as larger than the engine opens is refused by its size, before a byte of it is read.
    if (!live && isOversizedPdfRevision(untrack(() => props.revision))) return void setNotice(PDF_SESSION_WORDS.tooLarge);
    setPhase("opening");
    setNotice(null);
    try {
      if (!live) {
        const bytes = await view.readBytes(url);
        if (disposed) return;
        const rev = untrack(() => props.revision);
        head = { id: rev?.id ?? null, sha256: rev?.sha256 ?? null };
        const journal = new PdfJournal({ deliverableId: untrack(() => props.deliverable.id), baseRevisionId: rev?.id ?? null, baseSha256: rev?.sha256 ?? null });
        // The engine stopping on the first call is tried once more on a fresh one before Edit says so.
        const { session, restored } = await PdfEditSession.open(bytes, engineOf(), journal).catch((e: unknown) => {
          if (!isPdfCrash(e) || disposed) throw e;
          return PdfEditSession.open(bytes, engineOf(), journal);
        });
        if (disposed) return;
        live = session;
        setInspection(session.inspection);
        setState(session.state);
        unsubscribe = session.subscribe((next) => {
          setState(next);
          setInspection(session.inspection);
          view.showBytes(next.view.bytes);
          // A save says its own words when it lands; an edit (or Undo, Redo) meanwhile is saved by the next one.
          if (inSave) return;
          changed(next);
        });
        if (restored > 0) {
          setNotice(PDF_SESSION_WORDS.restored);
          view.showBytes(session.view.bytes);
          changed(session.state);
        }
      } else if (savedAny) {
        // Back to the editor's own view (live marks drawn over the page, redactions as boxes), from the saved file.
        view.showBytes(live.view.bytes);
      }
      if (!live.editable) {
        setNotice(readOnlyWords(live.inspection));
        setPhase("off");
        return;
      }
      setPhase("on");
    } catch (e) {
      if (disposed) return;
      setNotice(pdfFailureWords(e));
      setPhase("off");
    }
  };

  /**
   * Staged redactions are applied or removed before the editor is left, the file closed or the edits sent: asked once
   * to apply them (what's under them goes for good), else whether to remove them; a no to both stays.
   */
  const settleRedactions = async (): Promise<boolean> => {
    const s = live;
    const marks = s?.state.redactions ?? 0;
    if (!s || marks === 0) return true;
    if (await confirmDiscard(host, PDF_EDIT_WORDS.redactAsk(marks))) return applyNow(s);
    if (!(await confirmDiscard(host, PDF_EDIT_WORDS.redactDropAsk(marks)))) return false;
    await s.dropRedactions();
    setRedactPreview(false);
    return true;
  };

  /** Done: staged redactions settled, every edit saved first; a save that fails keeps the editor open. */
  const leave = async () => {
    if (untrack(phase) !== "on") return;
    const s = live;
    if (s) {
      await settle(s);
      // Words that can't be staged (said why): the editor stays, with them.
      if (unstagedWords()) return sayRefused();
      if (!(await settleRedactions())) return;
      if (!(await saveAll())) return;
    }
    setToolRaw("select");
    setSelected(null);
    setTyping(null);
    setFormSheet(null);
    setRedactPreview(false);
    setOrganizer(false);
    setPhase("off");
    // The file as stored now (live marks drawn by the engine, not the editor), once a save landed this session.
    const saved = s?.lastSaved;
    if (saved) view.showBytes(saved);
  };

  // ------------------------------------------------------------------------------------------------ staging

  const stage = async (op: PdfStagedOp | PdfStagedOp[], label?: string, merge?: string, refused: (why: string) => void = setNotice, wanted?: () => boolean): Promise<boolean> => {
    const s = live;
    const list = Array.isArray(op) ? op : [op];
    if (!s || !untrack(canEdit) || list.length === 0) return false;
    const first = list[0]!;
    setInFlight((n) => n + 1);
    countStaging(1);
    try {
      const r = await s.stage({ label: label ?? (first.op === "drop" ? "Delete" : stepLabel(first)), ops: list, ...(merge ? { merge } : {}) }, wanted);
      if (!r.ok) refused(r.message);
      else if (untrack(notice) === PDF_SESSION_WORDS.restored) setNotice(null);
      if (r.ok && !s.state.kept && untrack(notice) !== PDF_SESSION_WORDS.notKept) setNotice(PDF_SESSION_WORDS.notKept);
      return r.ok;
    } finally {
      countStaging(-1);
      setInFlight((n) => n - 1);
    }
  };

  /** Why a field's value was refused, the field named in place of "That edit": the engine's own reason follows its name. */
  const whyOf = (message: string) => {
    const general = PDF_SESSION_WORDS.refused;
    return message !== general && message.startsWith(general) ? message.slice(general.length).trimStart() : message;
  };
  const refusedWords = (name: string, why: string) => sentences(PDF_EDIT_WORDS.fieldRefused(fieldLabel(name)), why);
  /** Refused fields given another value the engine hasn't answered yet: what they refused before is no longer said. */
  const retrying = new Set<string>();
  /** A notice naming one of `names` goes: the latest other field still refused is named instead, if there is one. */
  const passNotice = (names: readonly string[]) => {
    setSaid((now) => {
      const field = refusedField(now);
      if (field === null || !names.includes(field)) return now;
      const next = [...refused].filter(([n, r]) => !names.includes(n) && !r.dismissed && !retrying.has(n)).at(-1);
      return next ? { field: next[0] } : null;
    });
  };
  /** Fields' refused values let go (each took another, or went back to its own), with the notice that named one. */
  const clearRefusals = (names: readonly string[]) => {
    if (!names.some((n) => refused.has(n))) return;
    passNotice(names);
    fileRefusals(new Map([...refused].filter(([n]) => !names.includes(n))));
  };
  /** Fields put back to their own values: what they refused goes, and with it any words typed over it since. */
  const putBack = (names: readonly string[]) => {
    if (names.length === 0) return;
    for (const [box, d] of [...drafts]) if (d.field !== undefined && names.includes(d.field)) drafts.delete(box);
    clearRefusals(names);
    tellUnstaged();
    setReverted({ names });
  };
  /** Done or a close held by a refused value: named again, even one whose notice was dismissed. */
  const sayRefused = () => {
    const name = [...refused.keys()].at(-1);
    if (name === undefined || inConflict || refusedField(untrack(said)) !== null) return;
    fileRefusals(new Map([...refused].map(([n, r]) => [n, n === name ? { value: r.value, why: r.why } : r])));
    setSaid({ field: name });
  };
  /**
   * The notice dismissed: the refusal it said stays marked in its field, and isn't said again until another value is
   * refused there. `pressed` is the notice the press began on: one that took its place meanwhile (the press itself saves
   * the field being typed in) was never read, and stays.
   */
  const dismissNotice = (pressed: PdfNotice | null = untrack(said)) => {
    if (pressed === null || untrack(said) !== pressed) return;
    const name = refusedField(pressed);
    if (name !== null) fileRefusals(new Map([...refused].map(([n, r]) => [n, n === name ? { ...r, dismissed: true } : r])));
    setSaid(null);
  };
  /**
   * Revert: a refused field goes back to its own value (as last saved, or staged since), with nothing to retype. False
   * where there is nothing to revert: not refused, or corrected and on its way to the engine.
   */
  const revertField = (name: string): boolean => {
    if (!refused.has(name) || retrying.has(name)) return false;
    // The refused words submitted again (the field left still showing them, or a save) and still on their way: not staged
    // now, even if the engine takes them this time, and their answer says nothing.
    const fill = fills.get(name) ?? 0;
    withdrawn.set(name, fill);
    fills.set(name, fill + 1);
    coming.delete(name);
    putBack([name]);
    return true;
  };
  /** Every field's value as the staged edits leave it (a refused one is never among them). */
  const fieldNow = () => fieldValues(live?.inspection.form_fields ?? [], live?.stagedOps ?? []);
  /** Whether `value` is what the field holds staged now. */
  const isStaged = (name: string, value: PdfFieldValue) => {
    const held = fieldNow().get(name);
    const now = Array.isArray(held) && !Array.isArray(value) ? (held[0] ?? "") : held;
    return JSON.stringify(now) === JSON.stringify(value);
  };
  /** Each field's last fill: an earlier one's answer, landing late, says nothing about the field now. */
  const fills = new Map<string, number>();
  /** Each field's last fill a Revert took back: it and those before it stage nothing, wherever they are on their way. */
  const withdrawn = new Map<string, number>();
  /** Each field's newest value on its way to the engine: what the field is about to hold, whatever is staged now. */
  const coming = new Map<string, { readonly value: PdfFieldValue }>();
  /** The newest value a field was given that the engine hasn't answered, if there is one. */
  const filling = (name: string): PdfFieldValue | undefined => coming.get(name)?.value;
  /**
   * Whether a box holding `value` has something to submit: measured against the value on its way to the engine if there is
   * one, else the field's staged value, never against one it refused, and always while it has refused one (typed back to
   * the staged value, that is what clears the refusal).
   */
  const unstaged = (name: string, value: PdfFieldValue) => {
    if (refused.has(name)) return true;
    const next = filling(name);
    return next === undefined ? !isStaged(name, value) : JSON.stringify(next) !== JSON.stringify(value);
  };
  /**
   * Fills a form field, from the page or from the foot's sheet. A value the engine refuses stages nothing, but is never
   * dropped: the field goes on showing it, marked, and the notice names the field. The answer says where the value went.
   */
  const fillField = async (name: string, value: PdfFieldValue): Promise<PdfFill> => {
    const fill = (fills.get(name) ?? 0) + 1;
    fills.set(name, fill);
    // Its own value already, with no other on its way to replace it.
    if (!coming.has(name) && isStaged(name, value)) {
      retrying.delete(name);
      clearRefusals([name]);
      return "staged";
    }
    // Another value than the refused one: the old notice goes now, not when the engine answers (a new refusal says so).
    const was = refused.get(name);
    let kept = false;
    const taken = () => fill <= (withdrawn.get(name) ?? 0);
    // Whether it changes anything is known as its turn comes: the fills before it have landed, or been refused, by then.
    const wanted = () => !taken() && !isStaged(name, value);
    const mine = { value };
    if (live && untrack(canEdit)) coming.set(name, mine);
    if (was && live && untrack(canEdit) && JSON.stringify(was.value) !== JSON.stringify(value)) {
      retrying.add(name);
      passNotice([name]);
    }
    const ok = await stage({ op: "set_field", name, value }, undefined, undefined, (message) => {
      if (fills.get(name) !== fill) return;
      kept = true;
      const why = whyOf(message);
      // The same value for the same reason (the field left as it was, or a save trying it again): nothing new to say, so a
      // notice dismissed stays so, and one still up is still the one a press on it began on.
      const last = refused.get(name);
      const again = !!last && !retrying.has(name) && last.why === why && JSON.stringify(last.value) === JSON.stringify(value);
      const dismissed = again && !!last.dismissed;
      // Filed last: the latest refused is the one named.
      fileRefusals(new Map([...refused].filter(([n]) => n !== name)).set(name, { value, why, ...(dismissed ? { dismissed } : {}) }));
      if (!dismissed) setSaid((now) => (again && refusedField(now) === name ? now : { field: name }));
    }, wanted).catch(() => false);
    if (coming.get(name) === mine) coming.delete(name);
    if (taken()) return "held";
    if (fills.get(name) === fill) {
      retrying.delete(name);
      if (ok) clearRefusals([name]);
    }
    return ok ? "staged" : kept ? "refused" : "held";
  };
  /** The notice, unless the foot's sheet is up on the field it names: the sheet says why itself. */
  const shownNotice = (): PdfNotice | null => {
    const n = said();
    const name = refusedField(n);
    return name !== null && name === formSheet()?.name ? null : n;
  };

  const history = async (redo: boolean) => {
    const s = live;
    if (!s || !untrack(canEdit)) return;
    setTyping(null);
    const before = refused.size > 0 ? fieldNow() : null;
    // With no step to take, and none on its way that would make one, nothing changes: nothing is said.
    const steps = staging > 0 || (redo ? s.state.redo : s.state.staged) > 0;
    if (steps) countStaging(1);
    const r = await (redo ? s.redo() : s.undo()).finally(() => void (steps && countStaging(-1)));
    if (!r.ok) setNotice(r.message);
    // A field Undo or Redo gave another value shows that one, not what it refused.
    if (before) {
      const now = fieldNow();
      putBack([...refused.keys()].filter((name) => JSON.stringify(before.get(name)) !== JSON.stringify(now.get(name))));
    }
    // A chosen object Undo didn't take away stays chosen (an undone move leaves it chosen where it was).
    const id = untrack(selected);
    const after = s.stagedOps;
    if (id && !liveObjects(after).some((o) => o.oid === id) && !marksAfter(untrack(inspection)?.annotations ?? [], after).some((x) => x.id === id)) setSelected(null);
  };

  // ------------------------------------------------------------------------------------------------ saving

  const pendingOf = (st: PdfSessionState) => Math.max(st.ops, st.redactions);
  const info = () => ({
    name: props.deliverable.name,
    mediaType: props.deliverable.media_type || "application/pdf",
    expectHead: head?.id ?? props.revision?.id ?? null,
    expectSha256: head ? head.sha256 : (props.revision?.sha256 ?? null),
  });

  /** After an edit, an Undo or a Redo: the state said (nothing in the bar while it waits), and a save a moment later. */
  function changed(st: PdfSessionState) {
    if (inConflict) return;
    // The next edit after a failed save tries again (Retry does the same at once).
    if (failure) markSaveError(null);
    if (st.unsaved || st.redactions > 0) report("unsaved", { pendingEdits: pendingOf(st) });
    else report(props.readOnly ? "readonly" : "saved", { reset: true });
    schedule();
  }

  /** One save `AUTOSAVE_MS` after the last edit (sooner: `ms`); never while in conflict or after a failure. */
  function schedule(ms = AUTOSAVE_MS) {
    clearTimeout(timer);
    const s = live;
    if (!s || disposed || !s.dirty || inConflict || failure || !host?.saveSink) return;
    timer = setTimeout(() => {
      if (disposed) return;
      // A save landing now saves what is left when it lands (`saveNow`).
      if (running) return;
      void save();
    }, ms);
  }

  /** One at a time: waits for a save running now, then runs. */
  const exclusive = (fn: () => Promise<boolean>): Promise<boolean> => {
    const before = running;
    const run = (before ? before.catch(() => false) : Promise.resolve(true))
      .then(fn)
      .finally(() => {
        if (running === run) running = null;
      });
    running = run;
    return run;
  };

  /** Says how a save landed: its revision taken in place by the surface, or why it didn't land. */
  const landed = (s: PdfEditSession, r: PdfSaveResult): boolean => {
    if (r.ok) {
      if (r.version !== null || r.sha256 !== null) {
        head = { id: r.version ?? head?.id ?? null, sha256: r.sha256 };
        savedAny = true;
      }
      markSaveError(null);
      setInspection(s.inspection);
      const st = s.state;
      const detail = r.version !== null || r.sha256 !== null ? { version: r.version, sha256: r.sha256 } : {};
      if (st.unsaved || st.redactions > 0) {
        // Edits made while it landed (or redactions waiting): the next save takes them.
        report("unsaved", { ...detail, pendingEdits: pendingOf(st) });
        if (st.unsaved) schedule(0);
        return !st.unsaved;
      }
      report("saved", detail);
      void s.compact();
      return true;
    }
    if (r.conflict) {
      markConflict(true);
      setNotice(r.message);
      report("conflict", { message: r.message, pendingEdits: pendingOf(s.state) });
    } else {
      markSaveError(keptWords(r.message));
      report("unsaved", { message: r.message, failed: true, pendingEdits: pendingOf(s.state) });
    }
    return false;
  };

  /** Stores what is staged now (redactions aside), in the background: editing goes on. True once nothing is left. */
  async function saveNow(s: PdfEditSession): Promise<boolean> {
    clearTimeout(timer);
    const sink = host?.saveSink;
    if (!sink || inConflict) return !s.dirty;
    if (!s.dirty) return true;
    inSave = true;
    setSaving(true);
    report("saving", { pendingEdits: pendingOf(s.state) });
    try {
      return landed(s, await s.save(sink, info()));
    } finally {
      inSave = false;
      setSaving(false);
    }
  }

  /** Applies the staged redactions (asked already): editing waits for it, then the bytes it made are the new base. */
  async function applyNow(s: PdfEditSession): Promise<boolean> {
    const sink = host?.saveSink;
    if (!sink || inConflict) return false;
    return exclusive(async () => {
      if (s.state.redactions === 0) return true;
      inSave = true;
      setApplying(true);
      setSaving(true);
      report("saving", { pendingEdits: pendingOf(s.state) });
      try {
        const ok = landed(s, await s.applyRedactions(sink, info()));
        if (ok) setRedactPreview(false);
        return ok;
      } finally {
        inSave = false;
        setApplying(false);
        setSaving(false);
      }
    });
  }

  /** The background save: one at a time; a second while one lands is that one (it saves what's left when it lands). */
  function save(): Promise<boolean> {
    if (running) return running;
    const s = live;
    if (!s) return Promise.resolve(true);
    return exclusive(() => saveNow(s));
  }

  /** Every editor's open draft (a field, a text box being typed) committed, then every change asked so far run. */
  const flushers = new Set<() => unknown>();
  const settle = async (s: PdfEditSession) => {
    const before = [...refused];
    for (const fn of [...flushers]) {
      try {
        await fn();
      } catch {
        // A draft that cannot be staged says why itself; the rest still settle.
      }
    }
    // Then those no focus told of.
    await stageDrafts();
    // And the refused values not just submitted again: one refused for want of room, or as the engine stopped, may be
    // taken now.
    for (const [name, r] of before) if (refused.get(name) === r) await fillField(name, r.value);
    await s.idle();
  };
  /** An open draft (a field or text box being typed in), committed before a flush, close or send. Returns the remover. */
  const onFlush = (fn: () => unknown) => {
    flushers.add(fn);
    return () => void flushers.delete(fn);
  };

  /** What drops the drag, stroke or box under way on the page (the overlay's, while it is drawn), as Escape does. */
  const cancellers = new Set<() => unknown>();
  const onCancelDraft = (fn: () => unknown) => {
    cancellers.add(fn);
    return () => void cancellers.delete(fn);
  };
  /** A pinch began mid-stroke: the stroke is dropped and nothing of it is staged. */
  const cancelDraft = () => cancellers.forEach((fn) => fn());

  /** Saves until nothing is left (an edit made while one landed goes in the next), a conflict, or a failure. */
  const saveAll = async (): Promise<boolean> => {
    const s = live;
    if (!s) return true;
    for (let i = 0; i < 3; i++) {
      if (running) await running.catch(() => false);
      await s.idle();
      if (!s.dirty) return true;
      if (inConflict) return false;
      if (!(await save().catch(() => false)) && (inConflict || failure)) return false;
    }
    return !s.dirty;
  };

  /** Cmd/Ctrl+S, Retry: open drafts committed and every edit saved now (a failure tried again). */
  const flushNow = async (): Promise<boolean> => {
    const s = live;
    if (!s) return true;
    markSaveError(null);
    await settle(s);
    return saveAll();
  };

  /** Apply redactions (the Redact row's own action): asked first, as it removes what's under them for good. */
  const applyRedactions = async (): Promise<boolean> => {
    const s = live;
    const marks = s?.state.redactions ?? 0;
    if (!s || marks === 0 || !untrack(canEdit)) return false;
    await settle(s);
    if (!(await confirmDiscard(host, PDF_EDIT_WORDS.redactAsk(marks)))) return false;
    return applyNow(s);
  };

  const discard = async () => {
    const s = live;
    if (!s) return;
    if ((s.dirty || unstagedWords()) && !(await confirmDiscard(host, PDF_EDIT_WORDS.discardAsk))) return;
    clearTimeout(timer);
    dropDrafts();
    await s.discard();
    markConflict(false);
    markSaveError(null);
    setNotice(null);
    setRedactPreview(false);
    report(props.readOnly ? "readonly" : "saved", { reset: true });
  };

  /**
   * After a conflict: the edited PDF downloaded, so nothing is lost. Built from the base with every applied op,
   * redactions included (the view leaves them out); when it can't be built, nothing is downloaded. Nothing can be staged
   * now, so the words in open boxes and the values refused before go into the copy alone; one the engine doesn't take
   * there is said after the conflict, before Discard edits drops it. A copy that can't be built says so, the conflict still
   * in the same line.
   */
  const downloadMine = async () => {
    const s = live;
    if (!s || typeof document === "undefined") return;
    const open = [...drafts.values()];
    const more: PdfStagedOp[] = [];
    for (const [name, r] of refused) if (!open.some((d) => d.field === name)) more.push({ op: "set_field", name, value: r.value });
    for (const d of open) {
      const op = d.op?.();
      if (op) more.push(op);
    }
    const what = (op: PdfStagedOp) => (op.op === "set_field" ? fieldLabel(op.name) : op.op === "text_box" ? t("deliverables.pdf.yourTextBox") : op.op === "drop" ? t("deliverables.pdf.yourDeletion") : t("deliverables.pdf.yourNote"));
    let bytes: Uint8Array;
    try {
      const made = await s.exportWith(more.map((op) => [op]));
      bytes = made.bytes;
      // No note can be placed now either, so none is suggested; nor is trying again, which the copy did already.
      const why = (message: string) => (message === PDF_SESSION_WORDS.crashed ? PDF_SESSION_WORDS.stopped : whyOf(message).replace(PDF_OBJECT_WORDS.useNote, "").trimEnd());
      const left = made.left.map(({ at, message }) => sentences(PDF_EDIT_WORDS.leftOut(what(more[at]!)), why(message)));
      if (inConflict) setNotice(sentences(PDF_SESSION_WORDS.conflict, ...left));
    } catch (e) {
      setNotice(sentences(inConflict ? PDF_EDIT_WORDS.keepCopyFailedNewer : PDF_EDIT_WORDS.keepCopyFailed, pdfFailureWords(e)));
      return;
    }
    if (disposed) return;
    const url = URL.createObjectURL(new Blob([bytes as Uint8Array<ArrayBuffer>], { type: "application/pdf" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = props.deliverable.name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  };

  const retryHeld = async () => {
    const s = live;
    if (!s) return;
    const r = await s.restore();
    if (!r.ok) setNotice(r.message);
  };

  /**
   * Whether `revision` is one a save here made (the surface takes it in place): its bytes, the ones that save stored,
   * so the view keeps the document it draws rather than reading the file again. Null for anyone else's revision.
   */
  const ownBytes = (revision: { id: string; sha256?: string | null } | null | undefined): Uint8Array | null => {
    const saved = live?.lastSaved ?? null;
    if (!saved || !savedAny || !revision || !head) return null;
    return revision.id === head.id || (!!head.sha256 && revision.sha256 === head.sha256) ? saved : null;
  };
  // A save whose answer named no revision: the head is known by the bytes it stored once the surface takes it.
  createEffect(
    () => props.revision,
    (r) => {
      if (r && head && head.id !== r.id && !!head.sha256 && r.sha256 === head.sha256) head = { id: r.id, sha256: head.sha256 };
    },
    { defer: true },
  );

  // Before the surface closes: drafts committed, staged redactions settled, every edit saved first. Edits still left
  // (a save that fails, a conflict, or more still coming after `saveAll`'s last pass) ask whether to drop them.
  const unguard = host?.guardClose?.(async () => {
    const s = live;
    if (!s) return true;
    await settle(s);
    if (running) await running.catch(() => false);
    if (!(await settleRedactions())) return false;
    // Drafts still open and refused values could not be staged: they are asked about with the edits a save left.
    if ((await saveAll()) && !unstagedWords()) return true;
    if (!(await confirmDiscard(host, PDF_EDIT_WORDS.closeUnsaved))) {
      sayRefused();
      return false;
    }
    clearTimeout(timer);
    dropDrafts();
    await s.discard();
    report(props.readOnly ? "readonly" : "saved", { reset: true });
    return true;
  });
  onCleanup(() => unguard?.());
  // "Send updates to thread": every staged edit saved before the member's edits are read and sent.
  const unflush = host?.flushEdits?.(async () => {
    const s = live;
    if (!s) return null;
    await settle(s);
    // Words that can't be staged are in no save: not sent without them, as Done and a close stop for them.
    if (unstagedWords() && !inConflict) {
      sayRefused();
      const name = refusedField(untrack(said)) ?? [...refused.keys()].at(-1);
      const r = name === undefined ? undefined : refused.get(name);
      // A box's own words (a text box holding what it can't) are said in the bar, with no Retry to press.
      return r ? refusedWords(name!, r.why) : (untrack(notice) ?? PDF_EDIT_WORDS.sendBlocked);
    }
    if (!(await settleRedactions())) return PDF_EDIT_WORDS.redactPending;
    if (await saveAll()) return null;
    return inConflict ? PDF_SESSION_WORDS.conflict : (failure ?? PDF_EDIT_WORDS.sendBlocked);
  });
  onCleanup(() => unflush?.());
  // Leaving the page (a tab hidden, the page let go): what waits is saved at once, as far as it gets, the words in open
  // boxes with it (a tab the browser drops in the background says no `blur`) and the edits still being staged.
  if (typeof window !== "undefined" && typeof document !== "undefined") {
    const away = () => {
      if (document.visibilityState === "hidden" || !document.visibilityState) flushHidden();
    };
    const flushHidden = () => {
      const s = live;
      const store = () => void (live?.dirty && !inConflict && !failure && save());
      if (!s || inConflict || (drafts.size === 0 && staging === 0)) return store();
      void stageDrafts().then(() => s.idle()).then(store);
    };
    document.addEventListener("visibilitychange", away);
    window.addEventListener("pagehide", flushHidden);
    onCleanup(() => {
      document.removeEventListener("visibilitychange", away);
      window.removeEventListener("pagehide", flushHidden);
    });
  }

  // ------------------------------------------------------------------------------------------------ keys

  const onKey = (e: KeyboardEvent) => {
    if (props.placement === "compare" || props.placement === "inline") return;
    const mod = e.metaKey || e.ctrlKey;
    const k = e.key.toLowerCase();
    if (mod && !e.altKey && k === "s") {
      // While editing, Cmd/Ctrl+S is always the editor's (never the browser's Save page), even with nothing staged yet:
      // it saves at once what waits (a failed save tried again, a field being typed in committed first); nothing waiting,
      // it does nothing.
      if (!untrack(active) && !live?.dirty) return;
      e.preventDefault();
      void flushNow();
      return;
    }
    if (!untrack(active) || typingIn(e.target, { anyField: true }) || e.defaultPrevented) return;
    if (mod && !e.altKey && k === "z") {
      e.preventDefault();
      void history(e.shiftKey);
    } else if (mod && !e.altKey && k === "y") {
      e.preventDefault();
      void history(true);
    }
  };
  if (typeof window !== "undefined") {
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  }

  /**
   * The editor's own keys, heard on the PDF surface alone (its root, capture phase, so the view's arrow keys never also
   * turn the page): Delete, Cmd/Ctrl+D, arrows (1pt, Shift 10pt), Enter to type a mark's words again, Escape, and one
   * letter per tool. Keys meant for anything else (a menu, a field, a key another handler already took) are left alone,
   * and nothing is stopped past the surface. `cancel` drops a drag in progress first (Escape).
   */
  const onSurfaceKey = (e: KeyboardEvent, cancel?: () => boolean) => {
    if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || !untrack(active) || !untrack(canEdit)) return;
    if (typingIn(e.target, { anyField: true })) return;
    const el = e.target as HTMLElement | null;
    // A menu, list or dialog of the surface's own takes its keys; the overlay the whole surface stands in (a dialog
    // itself) never counts.
    const widget = el?.closest?.('[role="menu"], [role="listbox"], [role="dialog"]');
    const surface = e.currentTarget instanceof Element ? e.currentTarget : null;
    if (widget && (!surface || surface.contains(widget))) return;
    const mod = e.metaKey || e.ctrlKey;
    const k = e.key.toLowerCase();
    // Taken: preventDefault, which every other listener honours. Only arrows also stop here, inside the surface, since
    // the view's own arrow keys (the next page) don't ask.
    const took = (stop = false) => {
      e.preventDefault();
      if (stop) e.stopPropagation();
    };
    if (e.key === "Escape") {
      // A drag, a chosen mark, then a tool: each Escape takes one back (Expanded's own Escape only once none is left).
      if (cancel?.()) took();
      else if (untrack(selected)) (setSelected(null), took());
      else if (untrack(tool) !== "select") (setTool("select"), took());
      return;
    }
    const d = ({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] } as Record<string, Point | undefined>)[e.key];
    const chosen = !!(untrack(selectedObject) || untrack(selectedMark));
    if (d && !mod && !e.altKey) {
      if (!chosen) return;
      took(true);
      const by = e.shiftKey ? 10 : 1;
      nudge([d[0] * by, d[1] * by]);
    } else if (mod && !e.altKey && k === "d") {
      if (!untrack(selectedObject)) return;
      took();
      void duplicateSelected();
    } else if ((e.key === "Delete" || e.key === "Backspace") && chosen) {
      took();
      // The mark's own element goes with it: the keys stay with the page.
      if (el?.closest?.("[data-obj], [data-mark]")) el.closest<HTMLElement>(".dla-pdf")?.querySelector<HTMLElement>(".dla-pdf-view")?.focus({ preventScroll: true });
      deleteSelected();
    } else if (e.key === "Enter" || e.key === " ") {
      // A focused mark not yet chosen is chosen first; Enter on the chosen one opens its words.
      const own = (el?.closest?.("[data-obj], [data-mark]") as HTMLElement | null)?.dataset;
      const id = own?.obj ?? own?.mark;
      if (id && id !== untrack(selected)) return void (setSelected(id), took());
      if (e.key === "Enter" && chosen && !el?.closest?.("button, a") && editWords()) took();
    } else if (!mod && !e.altKey && !e.shiftKey && e.key.length === 1) {
      const t = toolForKey(e.key);
      if (!t) return;
      took();
      setTool(t);
    }
  };

  /** Deletes the chosen object (one step) or the file's own mark. */
  const deleteSelected = () => {
    const id = untrack(selected);
    if (!id) return;
    const o = objectById(id);
    setSelected(null);
    if (o) return void stage({ op: "drop", oid: o.oid }, `Delete ${objectWord(o.op)}`);
    const a = untrack(inspection)?.annotations.find((x) => x.id === id);
    if (a) void stage({ op: "delete_annots", items: [{ page: a.page, id: a.id }] });
  };

  // ------------------------------------------------------------------------------------------------ Compare

  // Both addresses as words: a record read again (a new `compareWith`, a new revision object, the same addresses) never
  // reads, diffs or resets Compare again; both sides' bytes are held while this pair is compared.
  const compareKey = createMemo(() => {
    if (props.placement !== "compare") return "";
    const other = props.compareWith?.fileUrl ?? "";
    const mine = props.fileUrl ?? "";
    return other && mine && isReadablePdfUrl(other) && isReadablePdfUrl(mine) ? JSON.stringify([other, mine]) : "";
  });
  createEffect(compareKey, (key) => {
    if (!key) return;
    const [other, mine] = JSON.parse(key) as [string, string];
    // A side recorded as larger than the engine opens: nothing to diff, and neither side is read.
    if (isOversizedPdfRevision(untrack(() => props.compareWith?.revision)) || isOversizedPdfRevision(untrack(() => props.revision))) {
      props.onCompareChanges?.(null);
      return;
    }
    const relOther = sharedPdfBytes.retain(other);
    const relMine = sharedPdfBytes.retain(mine);
    const stop = new AbortController();
    let stale = false;
    // Both sides held here are known to fit before either is read whole: one past the most never reads the other.
    void Promise.all([assertHeldPdfFits(other, stop.signal), assertHeldPdfFits(mine, stop.signal)])
      .then(() => {
        if (stale || disposed) throw new DOMException("Aborted", "AbortError");
        return Promise.all([view.readBytes(other, stop.signal), view.readBytes(mine, stop.signal)]);
      })
      // Gone or keyed anew while reading: the engine is never asked for a diff nothing will show.
      .then(([before, after]) => (stale || disposed ? null : engineOf().diff(before, after)))
      .then((d) => d && !stale && !disposed && props.onCompareChanges?.(pdfCompareChanges(d)))
      .catch(() => !stale && !disposed && props.onCompareChanges?.(null));
    return () => {
      stale = true;
      relOther();
      relMine();
      stop.abort();
    };
  });
  onCleanup(() => props.onCompareChanges?.(null));

  return {
    phase,
    active,
    offered,
    editable,
    canEdit,
    dirty,
    busy,
    state,
    inspection,
    ops,
    pagesChanged,
    tool,
    group: () => groupOf(tool()),
    setTool,
    color,
    setColor,
    style,
    setStyle,
    inkTool,
    inkOf,
    groupTool,
    objects,
    selectedObject,
    selectedMark,
    changeObject,
    place,
    nudge,
    duplicateSelected,
    editWords,
    noteWords,
    typing,
    setTyping,
    setPageSize,
    turnPage,
    addBlankPage,
    stampWord,
    setStampWord,
    signature,
    setSignature,
    padOpen,
    setPadOpen,
    formSheet,
    setFormSheet,
    redactPreview,
    setRedactPreview,
    organizer,
    setOrganizer,
    selected,
    setSelected,
    refusals,
    fillField,
    unstaged,
    filling,
    notice,
    shownNotice,
    setNotice,
    dismissNotice,
    revertField,
    reverted,
    conflict,
    saving,
    applying,
    saveError,
    dismissSaveError: () => markSaveError(null),
    enter,
    leave,
    stage,
    undo: () => history(false),
    redo: () => history(true),
    save: flushNow,
    retry: flushNow,
    applyRedactions,
    ownBytes,
    onFlush,
    setDraft,
    hasDraft,
    fieldHasDraft,
    stageDrafts,
    onCancelDraft,
    cancelDraft,
    discard,
    downloadMine,
    retryHeld,
    deleteSelected,
    onSurfaceKey,
    page: view.page,
    go: view.go,
    scale: view.scale,
  };
}
