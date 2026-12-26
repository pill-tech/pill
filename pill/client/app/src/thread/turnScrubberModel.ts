// A long thread's landmarks (Wave N13, waves/active #38323 §3.A), as data: the member's own prompts, the asks raised in
// it and the deliverables it made, in the thread's order. The Turn Scrubber, its Turn Outline and the ⌘↑ / ⌘↓ hop read
// them. Pure, so it is tested with no page (`thread-ergonomics.test.mjs`); `TurnScrubber.tsx` draws it and
// `Thread.tsx` walks the virtual list to one.

import { COLUMN } from "../appearance/device";
import { metrics, threadColumn } from "../appearance/metrics";

export type LandmarkKind = "prompt" | "ask" | "deliverable";
export type OutlineFilter = "all" | LandmarkKind;

/** Where a landmark stands: in a turn the virtual list draws, above the first turn (the ask a discussion is about), or after the last. */
export type LandmarkPlace = "turn" | "top" | "bottom";

export interface Landmark {
  /** Stable while the thread is open: `p:<turn>`, `a:<ask>`, `d:<deliverable>`. Never drawn. */
  id: string;
  kind: LandmarkKind;
  /** One line, never a raw entity id. */
  label: string;
  /** A short token: an ask's state, a deliverable's revision. */
  meta: string;
  place: LandmarkPlace;
  /** Its turn's key, when it stands in one; null above the first turn or after the last. */
  turnKey: string | null;
  /** Its turn's index in the turns read in, when it stands in one. */
  turnIndex: number | null;
  /** What to bring into sight inside the turn (or at the thread's top or end): the turn, an ask's card, a file's card. */
  target: { kind: "turn" } | { kind: "ask"; ask: string } | { kind: "deliverable"; id: string };
}

/** What the landmarks are read from: the turns read in, their words already as the member sees them. */
export interface ScrubTurn {
  kind: string;
  key: string;
  /** A member's message: its words as drawn (no ask, brief or dictation it carries). */
  text?: string;
  /** A member's message: how many files it carried. */
  files?: number;
  /** An agent's turn: the asks it raised, in order. */
  asks?: readonly string[];
  /** An agent's turn: the live cards of the files it made or last changed (never an earlier revision's folded row). */
  deliverables?: readonly ScrubDeliverable[];
}

export interface ScrubDeliverable {
  id: string;
  name: string;
  revision_count: number;
  proposed?: boolean;
}

export interface ScrubAsk {
  title?: string | null;
  state?: string | null;
}

export interface LandmarkInput {
  turns: readonly ScrubTurn[];
  /** The ask a discussion was opened about: drawn above the first turn. */
  attachedAsk?: string | null;
  /** The thread's open asks no turn drew: after the last turn. */
  looseAsks?: readonly string[];
  /** Files no turn read in holds: after the last turn. */
  looseDeliverables?: readonly ScrubDeliverable[];
  ask: (id: string) => ScrubAsk | null | undefined;
}

/** How long a landmark's label may run before it is cut. */
export const LABEL_MOST = 72;

/** An entity's id (`del_…`, `ask_…`, `att_…`, `thr_…`): never drawn in a label or a name read aloud. */
const ENTITY_ID = /\b[a-z]{2,5}_[0-9A-HJKMNP-TV-Z]{26}\b/g;

/** A line of words with every entity id taken out and its spaces closed up. */
export function withoutIds(text: string): string {
  return text.replace(ENTITY_ID, "").replace(/\s{2,}/g, " ").trim();
}

/**
 * A message's first line of words, as a landmark's label: the first line with something on it, its Markdown marks
 * (a heading's `#`, a list's `-`, a quote's `>`, emphasis) and any entity id taken off, cut at `most` characters.
 */
export function firstWords(text: string, most = LABEL_MOST): string {
  // Every message of a thread is asked again for each piece that streams into its last reply (`buildLandmarks`).
  if (most !== LABEL_MOST) return readWords(text, most);
  const had = labels.get(text);
  if (had !== undefined) return had;
  const said = readWords(text, most);
  const size = text.length + said.length;
  if (size > LABEL_EACH) return said;
  if (labels.size >= LABELS_KEPT || labelChars + size > LABELS_CHARS) {
    labels.clear();
    labelChars = 0;
  }
  labels.set(text, said);
  labelChars += size;
  return said;
}

/**
 * Labels already read, by their message's words: a thread's worth, then started again. At most this many, of at most this
 * many characters in all (the messages and their labels); one longer than `LABEL_EACH` is read each time.
 */
const labels = new Map<string, string>();
let labelChars = 0;
export const LABELS_KEPT = 2_000;
export const LABELS_CHARS = 1 << 20;
export const LABEL_EACH = LABELS_CHARS >> 4;
/** How much is kept now: for the tests. */
export const labelsState = () => ({ labels: labels.size, chars: labelChars });

function readWords(text: string, most: number): string {
  for (const raw of text.split("\n")) {
    let line = raw.trim();
    if (!line) continue;
    if (/^(```|~~~)/.test(line)) continue;
    line = line
      .replace(/^(#{1,6}\s+|>\s*|[-*+]\s+|\d+[.)]\s+)+/, "")
      .replace(/\*\*|__|`/g, "")
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1");
    line = withoutIds(line);
    if (!line) continue;
    const chars = [...line];
    return chars.length > most ? `${chars.slice(0, most - 1).join("").trimEnd()}…` : line;
  }
  return "";
}

/** An ask's state as one word: never its id. */
export function askStateWord(state: string | null | undefined): string {
  switch (state) {
    case "open":
      return "Waiting";
    case "answered":
      return "Answered";
    case "dismissed":
      return "Dismissed";
    case "withdrawn":
      return "Withdrawn";
    case "expired":
      return "Expired";
    default:
      return "";
  }
}

/** A deliverable's token: Proposed, its revision past the first, or what it is. */
export function deliverableToken(d: Pick<ScrubDeliverable, "revision_count" | "proposed">): string {
  if (d.proposed) return "Proposed";
  return d.revision_count > 1 ? `Rev ${d.revision_count}` : "Deliverable";
}

const askLandmark = (id: string, input: LandmarkInput, place: LandmarkPlace, turnKey: string | null, turnIndex: number | null): Landmark => {
  const row = input.ask(id);
  return { id: `a:${id}`, kind: "ask", label: withoutIds(String(row?.title ?? "")) || "Question", meta: askStateWord(row?.state ?? null), place, turnKey, turnIndex, target: { kind: "ask", ask: id } };
};

const fileLandmark = (d: ScrubDeliverable, place: LandmarkPlace, turnKey: string | null, turnIndex: number | null): Landmark => ({
  id: `d:${d.id}`,
  kind: "deliverable",
  label: withoutIds(d.name) || "Deliverable",
  meta: deliverableToken(d),
  place,
  turnKey,
  turnIndex,
  target: { kind: "deliverable", id: d.id },
});

/**
 * The thread's landmarks in its order: the ask a discussion is about, then turn by turn the member's prompts, the asks an
 * agent turn raised and the files it made, then the files and open asks after the last turn. Each at most once.
 */
export function buildLandmarks(input: LandmarkInput): Landmark[] {
  const out: Landmark[] = [];
  const seen = new Set<string>();
  const push = (l: Landmark) => {
    if (seen.has(l.id)) return;
    seen.add(l.id);
    out.push(l);
  };
  if (input.attachedAsk) push(askLandmark(input.attachedAsk, input, "top", null, null));
  input.turns.forEach((t, i) => {
    if (t.kind === "me") {
      const words = firstWords(t.text ?? "");
      const files = t.files ?? 0;
      if (!words && !files) return;
      push({ id: `p:${t.key}`, kind: "prompt", label: words || (files ? "Sent files" : "Message"), meta: "", place: "turn", turnKey: t.key, turnIndex: i, target: { kind: "turn" } });
      return;
    }
    if (t.kind !== "ag") return;
    for (const a of t.asks ?? []) push(askLandmark(a, input, "turn", t.key, i));
    for (const d of t.deliverables ?? []) push(fileLandmark(d, "turn", t.key, i));
  });
  for (const d of input.looseDeliverables ?? []) push(fileLandmark(d, "bottom", null, null));
  for (const a of input.looseAsks ?? []) push(askLandmark(a, input, "bottom", null, null));
  return out;
}

/** The same landmarks as drawn: a streamed piece that changes none of them redraws nothing. */
export function sameLandmarks(a: readonly Landmark[], b: readonly Landmark[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i]!;
    const y = b[i]!;
    if (x.id !== y.id || x.label !== y.label || x.meta !== y.meta || x.turnIndex !== y.turnIndex || x.turnKey !== y.turnKey || x.place !== y.place) return false;
  }
  return true;
}

export function filterLandmarks(list: readonly Landmark[], filter: OutlineFilter): Landmark[] {
  return filter === "all" ? [...list] : list.filter((l) => l.kind === filter);
}

/** How many landmarks of each kind: what the Outline's filter pills count. */
export function landmarkCounts(list: readonly Landmark[]): Record<OutlineFilter, number> {
  const n: Record<OutlineFilter, number> = { all: list.length, prompt: 0, ask: 0, deliverable: 0 };
  for (const l of list) n[l.kind]++;
  return n;
}

/** The Outline's filter pills: All, then only the kinds the thread has. */
export function outlineFilters(list: readonly Landmark[]): Array<{ id: OutlineFilter; label: string; count: number }> {
  const n = landmarkCounts(list);
  const pills: Array<{ id: OutlineFilter; label: string; count: number }> = [{ id: "all", label: "All", count: n.all }];
  if (n.prompt) pills.push({ id: "prompt", label: "Prompts", count: n.prompt });
  if (n.ask) pills.push({ id: "ask", label: "Asks", count: n.ask });
  if (n.deliverable) pills.push({ id: "deliverable", label: "Deliverables", count: n.deliverable });
  return pills;
}

/**
 * Where ⌘↑ (-1) or ⌘↓ (+1) goes from the landmark the reader is at (`active`, its id; null before any is known): the
 * previous or next one in the filtered list, by the thread's order. Read above its top (`aligned` false), ⌘↑ goes to the
 * active landmark's own top first. At either end it stays: null, never a wrap round to the other end.
 */
export function hopTarget(all: readonly Landmark[], filter: OutlineFilter, active: string | null, dir: -1 | 1, aligned = true): Landmark | null {
  const list = filterLandmarks(all, filter);
  if (!list.length) return null;
  const order = new Map(all.map((l, i) => [l.id, i] as const));
  const at = active !== null && order.has(active) ? order.get(active)! : -1;
  if (at < 0) return dir > 0 ? list[0]! : list[list.length - 1]!;
  if (dir < 0 && !aligned && list.some((l) => l.id === active)) return all[at]!;
  if (dir > 0) return list.find((l) => order.get(l.id)! > at) ?? null;
  for (let i = list.length - 1; i >= 0; i--) if (order.get(list[i]!.id)! < at) return list[i]!;
  return null;
}

/** The keys that hop: ⌘↑ / ⌘↓ on a Mac or an iPad, Ctrl+↑ / Ctrl+↓ elsewhere; nothing else held, nothing composing. */
export function scrubberHopDirection(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey" | "isComposing" | "defaultPrevented">, mac: boolean): -1 | 0 | 1 {
  if (e.defaultPrevented || e.isComposing || e.altKey || e.shiftKey) return 0;
  if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return 0;
  const held = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
  if (!held) return 0;
  return e.key === "ArrowUp" ? -1 : 1;
}

/**
 * Whether the focus is where the arrow keys are the field's own: a text field, a list or a menu, the title being
 * renamed, or a composer with words in it. An empty composer and the message pane hop.
 */
export function hopBlockedAt(f: { tag: string; editable: boolean; empty: boolean; role?: string | null; renaming?: boolean }): boolean {
  const tag = f.tag.toUpperCase();
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  if (f.renaming) return true;
  if (f.role && /^(listbox|menu|menuitem|option|slider|spinbutton|tree|grid|combobox)$/.test(f.role)) return true;
  if (f.editable && !f.empty) return true;
  return false;
}

/**
 * The landmark the reader is at: the last one whose top is at or above the reading band (`tops`: each drawn landmark's
 * top in the pane, in px from the pane's top). None drawn above it: the turn landmark before the first turn landmark
 * drawn (it is above the screen, not drawn by the virtual list), else that first one. No turn landmark drawn at all (the
 * ask above the first turn or the asks and files after the last may be): by the first turn drawn (`firstTurn`).
 */
export function pickActive(all: readonly Landmark[], tops: ReadonlyMap<string, number>, band: number, firstTurn: number): string | null {
  if (!all.length) return null;
  let best: number = -1;
  let firstDrawn = -1;
  all.forEach((l, i) => {
    const top = tops.get(l.id);
    if (top === undefined) return;
    // The ask above the first turn and what stands after the last are drawn wherever the list is: never where it is.
    if (firstDrawn < 0 && l.place === "turn") firstDrawn = i;
    if (top <= band) best = i;
  });
  if (best >= 0) return all[best]!.id;
  if (firstDrawn > 0) {
    // Only one above the screen that the list has not drawn: a turn before the first drawn, or the top's ask (drawn
    // only when the list starts at turn 0, so when it is not drawn it is above the screen; Review 2 M-a).
    for (let i = firstDrawn - 1; i >= 0; i--) {
      const l = all[i]!;
      if (l.place !== "bottom" && !tops.has(l.id)) return l.id;
    }
  }
  if (firstDrawn >= 0) return all[firstDrawn]!.id;
  let at: string | null = null;
  for (const l of all) {
    if (l.place === "top" || (l.turnIndex !== null && l.turnIndex <= firstTurn)) at = l.id;
  }
  return at ?? all[0]!.id;
}

/** Where the reader is among the landmarks, as the Turn Scrubber says it: `at` counted from 1 (0 before it is known), of `of`. */
export interface ScrubPlace {
  at: number;
  of: number;
}

export function placeOf(all: readonly Landmark[], id: string | null): ScrubPlace {
  return { at: id === null ? 0 : all.findIndex((l) => l.id === id) + 1, of: all.length };
}

/**
 * Which way the capsule's mark rolls from the landmark it stood for (`was`) to the one it stands for now: the way the thread went.
 * Not at all for the same landmark, nor when earlier turns read in above gave every landmark a new number: the reader
 * has gone nowhere then.
 */
export function rollOf(all: readonly Landmark[], was: { id: string | null; at: number } | undefined, now: { id: string | null; at: number }): -1 | 0 | 1 {
  if (!was?.at || !now.at || was.id === now.id || was.at === now.at) return 0;
  if (placeOf(all, was.id).at !== was.at) return 0;
  return now.at > was.at ? 1 : -1;
}

/** How far a press on the Turn Scrubber moves before it is a drag, never a click: a finger wanders as it taps (the kit's
 * own `TAP_SLOP`, sheetDrag.ts), a mouse hardly does. */
export const SCRUB_SLOP = { mouse: 5, touch: 10 } as const;
export const scrubSlop = (pointerType: string): number => (pointerType === "mouse" ? SCRUB_SLOP.mouse : SCRUB_SLOP.touch);

/**
 * How far a press moved `dy` px has dragged: nothing within the slop on either side of where it was pressed, then on from
 * there. So it sets out from the reader's own row however wide the slop, and a hand that turns back to where it pressed is
 * on that row again, never past it the other way (at 3px a row, a finger's 10px slop was three rows).
 */
export const scrubPull = (dy: number, slop: number): number => Math.sign(dy) * Math.max(0, Math.abs(dy) - slop);

/**
 * How far past the slop a drag has to pull before coming back to its own row gives it up, in px. By the row alone a finger
 * that wandered 14px out and back had left it wherever a row is 8px or less (31 landmarks and more), and its tap was lost.
 */
export const SCRUB_STRAY = 6;

/** Whether a drag pulled `pull` px has left the row it set out from: come to another (`at`), and pulled on purpose. */
export const scrubStrayed = (from: number, at: number, pull: number): boolean => at !== from && Math.abs(pull) >= SCRUB_STRAY;

/**
 * How far a drag goes for each landmark, in px: a calm 18 in a short thread, less in a long one, so its whole length is
 * within 240px of the hand and never finer than 3px (about 80 landmarks; a longer thread takes a longer drag).
 */
export function scrubStep(count: number): number {
  return Math.max(3, Math.min(18, 240 / Math.max(1, count - 1)));
}

/** The row a drag of `dy` px from the row `from` has come to: clamped at either end, never past it. */
export function scrubTo(from: number, dy: number, count: number): number {
  if (count <= 0) return -1;
  return Math.max(0, Math.min(count - 1, Math.max(0, from) + Math.round(dy / scrubStep(count))));
}

/**
 * What a drag let go of does. On another row than it set out from (`from`), it goes there (`jump`). On its own row the
 * thread stays: a drag that never left it (`strayed` false, `scrubStrayed`) was a press whose hand wandered (`press`), one
 * that came back to it is given up (`stay`), as one the system took away is (`land` false).
 */
export function dragEnd(d: { from: number; at: number; strayed: boolean }, land: boolean): "jump" | "press" | "stay" {
  if (!land || d.at < 0) return "stay";
  if (d.at !== d.from) return "jump";
  return d.strayed ? "stay" : "press";
}

/** The row of `list` a drag starts from: the reader's landmark, or in a filter that leaves it out, the last one before it. */
export function scrubFrom(all: readonly Landmark[], list: readonly Landmark[], active: string | null): number {
  const here = all.findIndex((l) => l.id === active);
  if (here < 0) return Math.max(0, list.length - 1);
  const order = new Map(all.map((l, i) => [l.id, i] as const));
  let from = 0;
  list.forEach((l, i) => {
    if (order.get(l.id)! <= here) from = i;
  });
  return from;
}

/** A landmark's kind as a word, for a row's token and what is said aloud on a jump. */
export const KIND_WORD: Readonly<Record<LandmarkKind, string>> = { prompt: "Prompt", ask: "Ask", deliverable: "Deliverable" };

/**
 * Where the scrubber shows: in the pane's end gutter, or nowhere (the Outline then from More, and the keys). Never while
 * a preview stands in that gutter as its Tile (computer use, a metered session: `tile`), which it would cover, nor where
 * the messages are too short to hold it whole (`height`, a short window or an iPad with its keyboard up), or its Outline at
 * its least, a mouse's 120px with the filter (`outlineMost`).
 */
export function railShown(i: { phone: boolean; covered: boolean; width: number; height?: number; coarse: boolean; landmarks: number; tile?: boolean }): boolean {
  if (i.phone || i.covered || i.tile || i.landmarks < 2) return false;
  const size = i.coarse ? RAIL_SIZE.coarse : RAIL_SIZE.fine;
  if (i.height !== undefined && i.height < Math.max(120, size.h + 32)) return false;
  return i.width >= railLeast(i.coarse);
}

/**
 * The scrubber's own box, what is pressed (`w` by `h`), and how far in from it the capsule is drawn, at its sides and at its
 * ends (`side`, `cap`: thread-ergonomics.css's `--_side` and `--_cap`). A mouse's is 28 by 76, drawn 18 by 56, each part
 * 24px at least; a finger's 44 by 132, drawn 22 by 72, each part 44.
 */
export const RAIL_SIZE = { fine: { w: 28, h: 76, side: 5, cap: 10 }, coarse: { w: 44, h: 132, side: 11, cap: 30 } } as const;

/** The Outline beside the capsule at its tallest: its head, its filter, its list's own room and fifteen rows of a mouse's. */
export const OUTLINE_MOST = 568;
/** What stands in it, in px (thread-ergonomics.css): the head, the filter, the list's room over and under its rows, a row. */
export const OUTLINE_PARTS = { fine: { head: 44, filter: 28, pad: 16, row: 32 }, coarse: { head: 44, filter: 44, pad: 12, row: 44 } } as const;

/**
 * How tall the Outline beside the capsule may be in a box `height` tall: a whole number of rows, one at the least, so a
 * drag through a list longer than it never has a row cut in half at either end.
 */
export function outlineMost(height: number, coarse: boolean, filter: boolean): number {
  const p = coarse ? OUTLINE_PARTS.coarse : OUTLINE_PARTS.fine;
  const rest = p.head + (filter ? p.filter : 0) + p.pad;
  return rest + Math.max(1, Math.floor((Math.min(OUTLINE_MOST, height) - rest) / p.row)) * p.row;
}

/** The band Jump to latest comes in at the messages' foot, at its tallest: 44px, 50 while an ask waits (`.desk-band`, r5d-pals-desk.css). */
export const JUMP_BAND = 50;

/**
 * The messages' height as the scrubber stands in it: less Jump to latest's band, there (`band`, its height) or not. That
 * band comes the moment a step back leaves the thread's end and takes its height from the messages, so a capsule centred in
 * what is left would move from under the pointer, and the next press on back would fall on the mark.
 */
export const steadyHeight = (messages: number, band: number): number => Math.max(0, messages - Math.max(0, JUMP_BAND - band));

/** How far the scrubber stands in from the pane's end edge: 16px where the gutter is wide, its middle where it is not. */
export const railEnd = (width: number, w: number, coarse = false): number => Math.round(Math.min(16, (gutterOf(width, coarse) - w) / 2));

/** The thread's reading column by default, in px: `--th-col` (app.css). Another reading width is `threadColumn`'s. */
export const THREAD_COL = COLUMN;
/** The pane's width (side region left out) from which the gutter holds it: the column and 56px each side. */
export const railLeast = (coarse: boolean): number => (metrics().width === "full" ? THREAD_COL : threadColumn(0, coarse)) + (coarse ? 128 : 112);
/** The same at the default reading width: under a finger its 44px needs a wider gutter, 10px each side of it at least. */
export const RAIL_LEAST = THREAD_COL + 112;
export const RAIL_LEAST_COARSE = THREAD_COL + 128;

/** The end gutter beside the reading column: as `--th-x` reads it (app.css), half of what the column leaves. */
export const gutterOf = (width: number, coarse = false): number => Math.max(16, (width - threadColumn(width, coarse)) / 2);

/** Where the Outline stands: a popover beside the rail, over the pane's end (a narrow pane), or a sheet on a phone. */
export function outlineMode(i: { phone: boolean; rail: boolean }): "pop" | "over" | "sheet" {
  if (i.phone) return "sheet";
  return i.rail ? "pop" : "over";
}
