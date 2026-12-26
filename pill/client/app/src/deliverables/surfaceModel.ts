// The surface's chrome as data: what each of the three slots holds in each placement, the revision badge's words,
// the save word. `DeliverableSurface.tsx` draws exactly this, so the grammar is tested without a page.

import { SAVE_STATE_WORDS, type DeliverablePlacement, type SaveState } from "./adapterContract";
import type { Actor, DeliverableRecord, DeliverableRevisionRecord } from "./types";

/** The three slots of the top bar, always all three, in this order, wherever a bar is drawn (a card has none). */
export const BAR_SLOTS = ["left", "center", "right"] as const;
export type BarSlot = (typeof BAR_SLOTS)[number];

export type LeftItem = "close" | "title" | "revision" | "save";
/**
 * The end slot's items (DELIVERABLES_UNIFIED_SPEC 5.6). `find` and `download`: Find in file and Download as icons of
 * their own, only where the bar has the room for them (Expanded, from 880px of surface); More keeps both everywhere.
 * `expand`: "Expand" (beside the thread, in Files, an ask or a notice). `placement`: "Show beside the thread"
 * (Expanded, from a thread with room). `close`: "Close" or "Close file".
 */
export type RightItem = "find" | "download" | "expand" | "compare" | "placement" | "notes" | "overflow" | "close";

export interface BarModel {
  /** Whether the surface draws a bar at all: a thread's card (`inline`) is the file alone (11.1). */
  bar: boolean;
  left: readonly LeftItem[];
  /** The focused adapter's tools; `bottom` on a phone held upright, where they sit in the deliverable's bottom bar instead. */
  center: "tools" | "bottom";
  right: readonly RightItem[];
}

/**
 * The bar for each placement, its end slot always in the order of 5.6 so its controls keep their distance. A phone's
 * tools stand at the foot, over the keys, while it is held upright; `shortWide` (`isShortWide`: a phone on its side)
 * folds them into the bar's middle slot, so the short screen draws one bar and the file has the height of the other.
 */
export function barModel(placement: DeliverablePlacement, shortWide = false): BarModel {
  switch (placement) {
    case "inline":
      return { bar: false, left: [], center: "tools", right: [] };
    case "panel":
      return { bar: true, left: ["title", "revision", "save"], center: "tools", right: ["notes", "expand", "overflow", "close"] };
    case "fullpage":
      return { bar: true, left: ["close", "title", "revision", "save"], center: "tools", right: ["find", "download", "compare", "notes", "placement", "overflow"] };
    case "compare":
      return { bar: true, left: ["close", "title", "revision", "save"], center: "tools", right: ["compare"] };
    case "mobile":
      return { bar: true, left: ["close", "title", "revision", "save"], center: shortWide ? "tools" : "bottom", right: ["notes", "overflow"] };
  }
}

/** The save state in words: never a dot, never a colour alone. */
export function saveWord(state: SaveState): string {
  return SAVE_STATE_WORDS[state];
}

/**
 * The bar's one state word (5.2), in its order of precedence: Read-only (a proposal or an older revision in view, or
 * no right to edit; `proposed` reads Read-only, the revision pill already says Proposed), Conflict, Save failed (an
 * auto-save that failed for a reason other than a conflict), then Pinned (from an ask) or Delivered (from a notice)
 * while the revision in view is the pinned one and nothing was edited, else nothing. Every edit saves itself
 * (`AUTOSAVE_MS`): edits waiting, a save landing and a save landed say nothing, so typing never flickers a word.
 */
export function stateWord(i: { state: SaveState; failed?: boolean; pinned?: boolean; delivered?: boolean; edited?: boolean }): string {
  switch (i.state) {
    case "readonly":
    case "proposed":
      return "Read-only";
    case "conflict":
      return "Conflict";
    case "unsaved":
      if (i.failed) return SAVE_FAILED_WORD;
      return "";
    case "saving":
      return "";
  }
  if (i.edited) return "";
  if (i.pinned) return "Pinned";
  if (i.delivered) return "Delivered";
  return "";
}

/** The bar's word for an auto-save that failed (not a conflict): with the file's own notice and its Retry. */
export const SAVE_FAILED_WORD = "Save failed";

/** The bar's class for its state word: `is-error` for Save failed, else `is-<state>`. */
export function stateClass(state: SaveState, failed?: boolean): string {
  return state === "unsaved" && failed ? "is-error" : `is-${state}`;
}

/** Whether a save state's detail says its last save failed (not a conflict). */
export function saveFailed(state: SaveState, detail?: { failed?: boolean } | null): boolean {
  return state === "unsaved" && !!detail?.failed;
}

/** The placements the placement toggle offers from a placement (a phone has none: it is always full screen). */
export function placementChoices(placement: DeliverablePlacement): readonly DeliverablePlacement[] {
  return placement === "mobile" ? [] : ["panel", "fullpage"];
}

/**
 * The placements in the locked words (rules, 2026-12-13): the Side Panel, Expanded, Full screen on a phone. The type's
 * own names stay; no label ever says the retired word for Expanded.
 */
export const PLACEMENT_WORDS: Readonly<Record<DeliverablePlacement, string>> = {
  inline: "In the thread",
  panel: "Side Panel",
  fullpage: "Expanded",
  compare: "Compare",
  mobile: "Full screen",
};

/** The control that moves a file to a placement: "Expand" to Expanded, "Show beside the thread" back. */
export const PLACEMENT_ACTIONS: Readonly<Record<"panel" | "fullpage", string>> = {
  panel: "Show beside the thread",
  fullpage: "Expand",
};

/** Compare shows both revisions side by side from this width of surface; below it, one at a time with a toggle (2.4, 10). */
export const COMPARE_SIDE_BY_SIDE_MIN = 1100;

export function compareLayout(width: number): "side" | "toggle" {
  return width >= COMPARE_SIDE_BY_SIDE_MIN ? "side" : "toggle";
}

/** From this width of surface Notes is a rail beside the file; under it, a sheet over the surface's foot (8.1). */
export const NOTES_RAIL_MIN = 720;
/**
 * From this width of surface Expanded opens Notes by its own default even with no notes to show; between
 * `NOTES_RAIL_MIN` and this (a tablet held upright, 834px) an empty rail ("No notes yet") would take 320px of the file
 * for nothing, so Notes opens by default only when there are notes.
 */
export const NOTES_EMPTY_RAIL_MIN = 1024;

/**
 * Whether Expanded's own default (no host said, no note asked for) has Notes open at `width` of surface. Under a finger
 * (`coarse`, Iter 1.6 canvas first) only from `NOTES_EMPTY_RAIL_MIN` and only with notes: a tablet upright (its sidebar
 * folded for focus, ~818px) keeps the file's room, Notes a press away.
 */
export function defaultNotesOpen(width: number, hasNotes: boolean, coarse = false): boolean {
  if (coarse) return width >= NOTES_EMPTY_RAIL_MIN && hasNotes;
  return width >= NOTES_RAIL_MIN && (width >= NOTES_EMPTY_RAIL_MIN || hasNotes);
}
/** From this width of surface the file's tools sit in the bar's middle slot; under it they take the tool row (5.5). */
export const TOOLS_IN_BAR_MIN = 880;

/** A phone held upright, by the surface's own width: an adapter's Find takes its top bar (the app's phone width, 600px). */
export const PHONE_FIND_MAX = 600;
/** At this height of surface and under, one wider than a phone held upright is short (`isShortWide`). */
export const SHORT_WIDE_MAX_H = 500;

/**
 * Whether a surface is short and wide: a phone on its side (932x430, 844x390, 667x375), a low split of a window. Every
 * row of chrome is then a tenth of the file's height, so a phone's tools and any Find stand in the one bar. Never a
 * phone held upright, a tablet or a desktop's window; an unmeasured surface (0) is none.
 */
export function isShortWide(width: number, height: number): boolean {
  return height > 0 && height <= SHORT_WIDE_MAX_H && width > PHONE_FIND_MAX;
}

/**
 * The surface's height as its shape is judged by (`isShortWide`), at each measure: what is measured, but never what the
 * on-screen keys (`keysUp`) took from a surface that kept its width. A tablet on its side is under 500px tall while its
 * keys are up: Find, whose field brought them up, would move from the file to the bar and lose the field they are in.
 */
export function shapeHeight(was: { width: number; height: number }, now: { width: number; height: number }, keysUp: boolean): number {
  return keysUp && was.width === now.width && now.height < was.height ? was.height : now.height;
}

/**
 * The surface's six regions, placed by name (3.1): a region that is not rendered leaves its own track at nothing, so
 * the body always takes the one track that stretches, whatever is drawn around it.
 */
export const SURFACE_REGIONS = ["bar", "row", "banner", "body", "nav", "foot"] as const;
export type SurfaceRegion = (typeof SURFACE_REGIONS)[number];

/** Which regions a placement may draw (3.2); the body always, the bar everywhere but a thread's card. */
export function regionsOf(placement: DeliverablePlacement): readonly SurfaceRegion[] {
  return placement === "inline" ? ["body"] : SURFACE_REGIONS;
}

/**
 * A file's name as its stem and its extension (the dot with it): a bar too narrow for the whole name cuts the stem and
 * keeps the kind ("Launch Review D….pptx"). A name with no extension, a dot-file, or a last part that is no extension
 * (a space in it, more than 8 letters, or figures alone: a title's version, "Launch Brief v1.2") is all stem.
 */
export function nameParts(name: string): { stem: string; ext: string } {
  const at = name.lastIndexOf(".");
  const ext = at > 0 ? name.slice(at) : "";
  return /^\.[A-Za-z0-9]{1,8}$/.test(ext) && /[A-Za-z]/.test(ext) ? { stem: name.slice(0, at), ext } : { stem: name, ext: "" };
}

/**
 * The Notes sheet's other height from the one it rests at, for the kit's drag (`kit/sheetDrag.ts` `stops`): `half` and
 * `whole` are the two it may stand at (px). At half there is room above it up to whole, and nothing under it: a pull
 * down puts Notes away. Whole (by its grab, or held whole by the keys while a note is written), half is under it.
 *
 * Said of where it rests, never of where it is: a sheet taken on its way between the two (eased there by a press on its
 * grab, or springing back from a short lift) is let go of that motion by the drag and stands at the height it was
 * going to, so that is the height its room is counted from.
 */
export function sheetStops(at: "half" | "whole", half: number, whole: number): { taller: number; shorter: number } {
  // Under 2px apart is one height: a body too short for two has nothing above its sheet and nothing under it.
  const gap = Number.isFinite(whole - half) && whole - half >= 2 ? Math.round(whole - half) : 0;
  return at === "half" ? { taller: gap, shorter: 0 } : { taller: 0, shorter: gap };
}

/**
 * When a touch or a press happened, on two clocks (`performance.now()`'s): `stamp`, the time the browser gave the event
 * (`eventStamp`), and `seen`, when the page got to it.
 */
export interface DragLiftClock {
  stamp: number;
  seen: number;
}

/** The time the browser gave `e` (`performance.now()`'s clock); none it can use (0, below it, not a number): `now`. */
export const eventStamp = (e: Pick<Event, "timeStamp">, now = performance.now()): number =>
  Number.isFinite(e.timeStamp) && e.timeStamp > 0 ? e.timeStamp : now;

/**
 * Whether a press came within `windowMs` of the lift that ended a drag, on either clock: the press a browser makes of
 * that touch, never one of its own.
 *
 * Both, because browsers stamp that press differently. Chrome (Chromium) gives it the touch's own time, so between the
 * two stamps it is within the window however long a busy page holds it up after the lift. WebKit (Safari, the iOS and
 * iPadOS app and PWA) gives `touchend` the touch's own time but the press it makes of it the wall clock as it makes it
 * (`completeSyntheticClick`), so a page held up before `touchend` is run pushes the press's stamp out: between when the
 * page got to each it is still within the window.
 */
export function isPostDragPress(lift: DragLiftClock, press: DragLiftClock, windowMs: number): boolean {
  return press.stamp - lift.stamp < windowMs || press.seen - lift.seen < windowMs;
}

/**
 * The revision badge: `Rev 12`; `Viewing rev 12, latest is 15` on an older revision; `Proposed rev 13` for a
 * proposal. "" when there is no revision yet.
 */
export function revisionLabel(revision: DeliverableRevisionRecord | null, deliverable: DeliverableRecord, latestSeq?: number): string {
  if (!revision) return "";
  if (revision.state === "proposed") return `Proposed rev ${revision.seq}`;
  const isHead = deliverable.head_revision === undefined || deliverable.head_revision === revision.id;
  if (!isHead && latestSeq !== undefined && latestSeq > revision.seq) return `Viewing rev ${revision.seq}, latest is ${latestSeq}`;
  if (!isHead) return `Viewing rev ${revision.seq}`;
  return `Rev ${revision.seq}`;
}

/**
 * The bar's revision switcher in short (`Rev N ▾`): `Rev 12`; `Rev 12 of 15` on an older revision; `Proposed rev 13`.
 * Its whole words (`revisionLabel`) are its title and its label. "" when there is no revision yet.
 */
export function revisionChip(revision: DeliverableRevisionRecord | null, deliverable: DeliverableRecord, latestSeq?: number): string {
  if (!revision) return "";
  if (revision.state === "proposed") return `Proposed rev ${revision.seq}`;
  const isHead = deliverable.head_revision === undefined || deliverable.head_revision === revision.id;
  if (!isHead && latestSeq !== undefined && latestSeq > revision.seq) return `Rev ${revision.seq} of ${latestSeq}`;
  return `Rev ${revision.seq}`;
}

/** A revision's state, as the switcher's badge says it: one word, or none for an older committed revision. */
export type RevisionBadge = "Latest" | "Proposed" | "Superseded" | "Rejected" | "";

/** One row of the bar's revision switcher (Version history). */
export interface RevisionRow {
  id: string;
  seq: number;
  /** `Rev 12`. */
  label: string;
  badge: RevisionBadge;
  /** The revision in view: its row is checked. */
  current: boolean;
  /** A proposal that was rejected or gave way is listed, never opened from here (as More's list always had it). */
  pickable: boolean;
  /** Who made it and when: the row's compact `Agent  3 h` (the surface names the actor). */
  actor: Actor;
  at: number;
  /** What it changed, in its maker's own words: its change set's headline, else its summary; "" when neither says. */
  what: string;
}

/** What a revision changed, in its maker's words: the headline, else the summary. */
export const revisionWhat = (r: Pick<DeliverableRevisionRecord, "summary" | "change_set_summary"> | null | undefined): string => (r?.change_set_summary?.headline || r?.summary || "").trim();

/**
 * The switcher's rows, in the order given (newest first): each revision's number and state word, the one in view
 * checked. The head is `Latest`; with no head said, the newest committed revision is.
 */
export function revisionRows(revisions: readonly DeliverableRevisionRecord[], viewing: string | undefined, head: string | undefined): RevisionRow[] {
  const latest = head ?? revisions.find((r) => r.state === "committed")?.id;
  return revisions.map((r) => {
    const badge: RevisionBadge =
      r.state === "proposed" ? "Proposed" : r.state === "rejected" ? "Rejected" : r.state === "superseded" ? "Superseded" : r.id === latest ? "Latest" : "";
    return { id: r.id, seq: r.seq, label: `Rev ${r.seq}`, badge, current: r.id === viewing, pickable: r.state !== "rejected" && r.state !== "superseded", actor: r.actor, at: r.created_at, what: revisionWhat(r) };
  });
}

/** The switcher opens a menu only when there is somewhere else to go: two revisions at least, and a host that shows one. */
export function revisionMenuOffered(count: number, canPick: boolean): boolean {
  return canPick && count > 1;
}

/** Whether the person may edit: not when told read-only, not on an old or proposed revision. */
export function effectiveReadOnly(readOnly: boolean, revision: DeliverableRevisionRecord | null, deliverable: DeliverableRecord): boolean {
  if (readOnly || deliverable.archived) return true;
  if (!revision) return false;
  if (revision.state !== "committed") return true;
  return deliverable.head_revision !== undefined && deliverable.head_revision !== revision.id;
}

/** The save state before the adapter says anything. */
export function initialSaveState(readOnly: boolean, revision: DeliverableRevisionRecord | null): SaveState {
  if (revision?.state === "proposed") return "proposed";
  return readOnly ? "readonly" : "saved";
}

/**
 * The edits the tray counts for a save state (`#20494`): in a conflict the file's own notice is the one place the
 * refused edits are spoken of (Download my version, Discard edits), so the tray offers none to send. Every edit saves
 * itself (#43660): edits waiting their pause or a save landing are never counted (a count that came and went under a
 * second on every key was an Unsaved word by another name); only edits a failed save left behind are.
 */
export function trayEdits(state: SaveState, pendingEdits: number, failed = false): number {
  if (state === "conflict") return 0;
  return failed ? pendingEdits : 0;
}

/** Save states holding edits the stored file does not have: leaving them drops work. */
export function isDirty(state: SaveState): boolean {
  return state === "unsaved" || state === "saving" || state === "conflict";
}

/**
 * What the main canvas is mounted for (`#10613` P1-4): the adapter, the deliverable and the revision. Never the file
 * address: a re-minted `/files/stream/<ticket>` for the same revision must not tear down an open Office engine worker.
 */
export function mountKey(adapterId: string, deliverableId: string, revisionId: string | undefined): string {
  return `${adapterId}|${deliverableId}|${revisionId ?? ""}`;
}

/** The moves that show the same file, at the same revision, in the same mount: only its size and its bar change. */
const SAME_MOUNT: readonly (readonly [DeliverablePlacement, DeliverablePlacement])[] = [
  ["panel", "fullpage"],
  ["panel", "mobile"],
  ["fullpage", "mobile"],
  ["fullpage", "compare"],
];

/**
 * Whether moving the surface from one placement to another runs its close steps first (`#13256` P2-7). Expand and back
 * (the panel, Expanded, a phone's Full screen), and Expanded and Compare turned into each other, never do: what was
 * loaded stays as it is, its scroll, zoom and unsaved edits with it (`#59658`). Any other move does, and a host that
 * keeps the same mount across one mounts the file again after it (`#14990` P2-N1). A move that takes the surface to
 * another host is that host's to guard (`sharedSurface.tsx` `surfaceStays`).
 */
export function placementCloses(from: DeliverablePlacement, to: DeliverablePlacement): boolean {
  if (from === to) return false;
  return !SAME_MOUNT.some(([a, b]) => (from === a && to === b) || (from === b && to === a));
}

export type MountStep = "keep" | "remount" | "hold";

/** A save made on the current mount: the revision it made, by id once known, else by the stored bytes' sha256. */
export interface OwnSave {
  version: string | null;
  sha256: string | null;
}

/** A revision id the hub minted: a ULID, so a later one sorts after an earlier one. */
const ULID_REV = /^rev_[0-9A-HJKMNP-TV-Z]{26}$/;

/** Whether the hub minted revision `a` after `b`. Only real ids say so; any other is never taken for newer. */
export function mintedAfter(a: string, b: string): boolean {
  return ULID_REV.test(a) && ULID_REV.test(b) && a > b;
}

/**
 * Whether `next` is a revision a save on the current mount made (so the mount takes it in place, never remounting): a
 * committed revision that is now the head, other than the one in view, named by one of `own`'s ids, or (while a save's
 * answer has not come back) holding exactly its bytes. At the number in view too: the hub replaces a held autosave with
 * the next in its slot (a new id, the same `seq`). An older revision (a lower number, or the save the one in view
 * replaced, from a late read), one picked from the switcher, a proposal, or anyone else's commit is never taken.
 */
export function ownSaveMatches(
  own: readonly OwnSave[],
  next: DeliverableRevisionRecord | null | undefined,
  cur: DeliverableRevisionRecord | null | undefined,
  deliverable: Pick<DeliverableRecord, "head_revision">,
): boolean {
  if (!next || own.length === 0 || next.state !== "committed") return false;
  if (cur && next.id === cur.id) return false;
  if (deliverable.head_revision !== undefined && deliverable.head_revision !== next.id) return false;
  if (cur && (next.seq < cur.seq || (next.seq === cur.seq && mintedAfter(cur.id, next.id)))) return false;
  return own.some((o) => (o.version ? o.version === next.id : !!o.sha256 && o.sha256 === next.sha256));
}

/** A new mount key: the same key keeps the adapter; a different one remounts, unless edits are unsaved (then hold). */
export function mountStep(current: string, next: string, state: SaveState): MountStep {
  if (current === next) return "keep";
  return isDirty(state) ? "hold" : "remount";
}

/** A thread's files in the order it made them; two made in the same millisecond keep one order, by their ids. */
export function filesInOrder(list: readonly DeliverableRecord[]): DeliverableRecord[] {
  return list.filter((d) => !d.archived && d.role !== "working_asset").sort((a, b) => Number(a.created_at) - Number(b.created_at) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}
