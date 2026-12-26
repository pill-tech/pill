// Notes on a document's words, marked where the words are: each passage tinted in place (the CSS Custom Highlight API,
// so nothing the document drew is touched) and its number in the margin beside its first line, which opens the note. A
// note whose words are not drawn (cut from this revision, or in a part not shown) is `lost`: its host lists it instead.
//
// The words a note keeps (`exact`, `prefix`, `suffix`) are what the reader's selection said, which breaks a line where a
// block ends; the drawn text nodes do not. So both are matched with their white space taken out.

import { createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import { lessMotion } from "../appearance/motion";
import type { DeliverableNoteInfo, SelectorOf } from "./adapters/types";
import { textPieces } from "./findInFile";
import { notePlaceLost, noteSelectorFor } from "./types";

/** A place in the drawn text: which text node, and where in it. */
export interface TextPoint {
  piece: number;
  at: number;
}
export interface Passage {
  from: TextPoint;
  /** Past its last character. */
  to: TextPoint;
  /** How much of what the note kept around its words stands around this copy: 1 all of it (or none was kept), 0 none. */
  match: number;
}

const SPACE = /\s/;
/** `SPACE` told by a character's code: a long document is millions of them, nearly all ASCII. */
const isSpace = (c: number): boolean => c === 32 || (c >= 9 && c <= 13) || (c >= 160 && SPACE.test(String.fromCharCode(c)));
const bare = (s: string): string => s.replace(/\s+/g, "");

/** The pieces as one run of characters with no white space, each knowing the piece and the offset it came from. */
export interface Run {
  text: string;
  piece: Uint32Array;
  at: Uint32Array;
}
export function runOf(pieces: readonly string[]): Run {
  const most = pieces.reduce((n, p) => n + p.length, 0);
  const piece = new Uint32Array(most);
  const at = new Uint32Array(most);
  const out: string[] = [];
  let n = 0;
  pieces.forEach((p, k) => {
    for (let i = 0; i < p.length; i++) {
      if (isSpace(p.charCodeAt(i))) continue;
      piece[n] = k;
      at[n++] = i;
    }
    out.push(bare(p));
  });
  return { text: out.join(""), piece, at };
}

/** How many characters `a`'s end and `b`'s end share. */
function sharedEnd(a: string, b: string): number {
  let n = 0;
  while (n < a.length && n < b.length && a[a.length - 1 - n] === b[b.length - 1 - n]) n++;
  return n;
}
function sharedStart(a: string, b: string): number {
  let n = 0;
  while (n < a.length && n < b.length && a[n] === b[n]) n++;
  return n;
}

/**
 * Where a note's words are drawn: of several copies, the one whose surroundings share the most with what the note kept
 * around it (the first, where none does); null when they are not drawn at all.
 */
export function passageIn(run: Run, sel: { exact: string; prefix?: string; suffix?: string }): Passage | null {
  const want = bare(sel.exact);
  if (!want) return null;
  const before = bare(sel.prefix ?? "").slice(-64);
  const after = bare(sel.suffix ?? "").slice(0, 64);
  let best = -1;
  let score = -1;
  for (let i = run.text.indexOf(want); i >= 0; i = run.text.indexOf(want, i + 1)) {
    const s = sharedEnd(run.text.slice(Math.max(0, i - 64), i), before) + sharedStart(run.text.slice(i + want.length, i + want.length + 64), after);
    if (s > score) ((best = i), (score = s));
  }
  if (best < 0) return null;
  const last = best + want.length - 1;
  return { from: { piece: run.piece[best]!, at: run.at[best]! }, to: { piece: run.piece[last]!, at: run.at[last]! + 1 }, match: before.length + after.length ? score / (before.length + after.length) : 1 };
}

/** Numbers in the margin kept clear of each other: each at least `gap` under the one before, in the order drawn. */
export function spread(tops: readonly number[], gap: number): number[] {
  let least = Number.NEGATIVE_INFINITY;
  return tops.map((t) => (least = Math.max(t, least + gap)));
}

type Tint = { priority: number; add: (r: Range) => unknown; delete: (r: Range) => unknown };
const NOTE = "dlv-note";
/** The picked note's. Over the others' wherever they overlap, whichever was drawn first. */
const NOTE_ON = "dlv-note-on";
const tints = new Map<string, Tint | null>();
/** The page's one highlight of this name, shared by every document drawn: each adds its own ranges and takes them back. */
function tint(name: string): Tint | null {
  if (tints.has(name)) return tints.get(name)!;
  const reg = (globalThis as { CSS?: { highlights?: { set: (n: string, h: unknown) => void } } }).CSS?.highlights;
  const Ctor = (globalThis as { Highlight?: new () => Tint }).Highlight;
  if (name === NOTE_ON) tint(NOTE);
  const h = reg && Ctor ? new Ctor() : null;
  if (h) {
    h.priority = name === NOTE_ON ? 1 : 0;
    reg!.set(name, h);
  }
  tints.set(name, h);
  return h;
}

export interface TextNote {
  note: DeliverableNoteInfo;
  sel: SelectorOf<"text">;
  n: number;
  /** The hub says its words are not in this revision: never looked for, so no other copy of them is marked. */
  gone: boolean;
}

/**
 * The notes on a document's words, each where it is on the revision viewed: the place the hub moved it to there, else its
 * own (`noteSelectorFor`, as the Office editors draw theirs). One whose place there is no longer words is `gone` too.
 */
export function textNotesOn(notes: readonly DeliverableNoteInfo[], viewing: string | undefined): TextNote[] {
  const out: TextNote[] = [];
  notes.forEach((note, i) => {
    const at = noteSelectorFor(note, viewing);
    const sel = at.kind === "text" ? at : note.selector.kind === "text" ? note.selector : null;
    if (sel) out.push({ note, sel, n: note.number ?? i + 1, gone: at.kind !== "text" || notePlaceLost(note, viewing) });
  });
  return out;
}

export interface TextMark {
  /** The notes it stands for: every one of its number (several on one passage share theirs), the first opened by it. */
  ids: readonly string[];
  n: number;
  /** From the top of the document's own box (px). */
  top: number;
  resolved: boolean;
}

/** The distance two numbers in the margin keep (px): a number's own height and a little air. */
const MARK_GAP = 24;

/** One mark for each number, at the first of its passages; resolved once all its notes are. In the order drawn. */
export function marksOf(found: readonly { id: string; n: number; top: number; resolved: boolean }[]): TextMark[] {
  const byNumber = new Map<number, { ids: string[]; n: number; top: number; resolved: boolean }>();
  for (const f of [...found].sort((a, b) => a.top - b.top || a.n - b.n)) {
    const has = byNumber.get(f.n);
    if (!has) byNumber.set(f.n, { ids: [f.id], n: f.n, top: f.top, resolved: f.resolved });
    else (has.ids.push(f.id), (has.resolved &&= f.resolved));
  }
  const marks = [...byNumber.values()];
  const tops = spread(marks.map((m) => m.top), MARK_GAP);
  return marks.map((m, i) => ({ ...m, top: Math.round(tops[i]!) }));
}

/**
 * How far above and below its middle a finger's press on a number reaches (px): 22 each way, 44 in all, or half way to the
 * number beside it where that is nearer, so a press between two is always the nearest one's.
 */
export function pressOf(marks: readonly TextMark[], n: number): { above: number; below: number } {
  const i = marks.findIndex((m) => m.n === n);
  const half = (a: TextMark | undefined, b: TextMark | undefined) => (a && b ? Math.min(22, (b.top - a.top) / 2) : 22);
  return { above: half(marks[i - 1], marks[i]), below: half(marks[i], marks[i + 1]) };
}

const sameList = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((x, i) => x === b[i]);

/** Of a long document, how much longer than it took the page is left alone before its notes are looked for again. */
const REST = 9;
/** How long (ms) a passage just reached in a long document is held in view, since a part round it last took its real height. */
const SETTLE = 1000;

/** How long (ms) after the reader's hand on a file its scrolling is taken for theirs. */
const HAND = 1000;

/** Of a document still arriving, the least a copy of a note's words matches what it kept around them to be gone to: a lesser one may be another's. */
const LIKELY = 0.5;

/** The air a passage in view keeps from the edges of what is seen (px). */
const AIR = 8;

/** What is seen of a document: down from `top`, `seen` px of it; 0 where none is. */
export interface Seen {
  top: number;
  seen: number;
}

/** Whether a passage stands in what is seen: whole, or from its first line where it is taller than that. */
export function standsIn(at: { top: number; bottom: number }, { top, seen }: Seen): boolean {
  // Less a pixel: a box scrolls by whole ones.
  const air = AIR - 1;
  return seen > 0 && at.top >= top + air && (at.bottom <= top + seen - air || (at.bottom - at.top > seen - 2 * AIR && at.top < top + seen / 2));
}

/** How far the box scrolls for a passage to stand in the middle of what is seen, or at its top when it is taller. */
export function scrollFor(at: { top: number; bottom: number }, { top, seen }: Seen): number {
  const tall = at.bottom - at.top;
  return tall > seen - 2 * AIR ? at.top - top - AIR : at.top + tall / 2 - (top + seen / 2);
}

/**
 * The notes of a drawn document (`root`) as marks: `marks` for the margin, `lost` for those whose words are not drawn,
 * `noteAt` for a press on a tinted passage. Placed again as the document's size or words change (a diagram landing, a
 * font, a resize), a frame later, never per change.
 *
 * A `long` document is drawn a part at a time, and its parts off the screen have a guessed height, those with a note on
 * them aside (`data-noted`): where a passage stands in a part not laid out says nothing of the page. Its notes are looked
 * for as its parts land, for at most a tenth of the time; one not found while parts are still `coming` is not lost.
 */
export function useTextMarks(o: { root: () => HTMLElement | undefined; notes: () => readonly TextNote[]; selected: () => string | null; on: () => boolean; long: () => boolean; coming: () => boolean }) {
  const [marks, setMarks] = createSignal<readonly TextMark[]>([], { ownedWrite: true });
  const [lost, setLost] = createSignal<readonly string[]>([], { ownedWrite: true });
  let ranges: { id: string; n: number; resolved: boolean; range: Range; match: number }[] = [];
  let shown: { range: Range; on: boolean }[] = [];
  /** The picked note already brought into view: placing the notes again (a resize, a diagram landing) never moves the page. */
  let reached: string | null = null;
  /** What was last seen of the document, and whether the reached passage stood in it: Notes opening takes room from it. */
  let look: Seen = { top: 0, seen: 0 };
  let inView = false;
  /** When it was reached while the document was still arriving: another copy of its words, arriving later, may be the one it is on. */
  let early: number | null = null;
  /** Until when a passage reached in a long document is held in view as the parts round it take their real heights. */
  let settles = 0;
  /** When the reader's own hand was last on the file, its Notes aside: a page also scrolls by itself, as it grows or shrinks. */
  let hand = Number.NEGATIVE_INFINITY;
  const untint = () => {
    for (const s of shown) tint(s.on ? NOTE_ON : NOTE)?.delete(s.range);
    shown = [];
  };
  const paint = () => {
    untint();
    const sel = untrack(o.selected);
    shown = ranges.map((r) => ({ range: r.range, on: r.id === sel }));
    for (const s of shown) tint(s.on ? NOTE_ON : NOTE)?.add(s.range);
  };
  const boxOf = (root: HTMLElement) => root.closest<HTMLElement>(".dla-md") ?? root;
  const placeOf = (id: string | null) => ranges.find((x) => x.id === id)?.range.getBoundingClientRect();
  /**
   * What is seen of the document now. A half sheet of Notes takes its room from the document's own box (deliverables.css,
   * `data-sheet=half`), so the box says it; a whole one stands over all of it. Read by its state, never by where its edge
   * is: that is still on its way when the box is already its new size.
   */
  const lookAt = (box: HTMLElement): Seen => {
    const notes = box.closest(".dlv-body")?.querySelector<HTMLElement>(":scope>.dlv-notes");
    const whole = notes?.dataset.detent === "full" && getComputedStyle(notes).position === "absolute";
    const view = box.getBoundingClientRect();
    // Preview and Source stand over the page's top however far it is read (adapters.css): what is under them is not seen.
    const under = Math.max(0, ...[...box.querySelectorAll<HTMLElement>(":scope>.dla-tools")].filter((t) => getComputedStyle(t).position === "sticky").map((t) => t.offsetHeight));
    return { top: view.top + under, seen: whole ? 0 : Math.max(0, view.height - under) };
  };
  /**
   * The picked note's passage brought into view when it is out of it, once for each pick: as it is picked, or (`late`: a
   * note opened by its link, picked before its words are drawn) as it is first placed, at once rather than on a glide.
   */
  const reach = (root: HTMLElement, late: boolean) => {
    const id = untrack(o.selected);
    if (!id || id === reached) return;
    const at = placeOf(id);
    if (!at) return;
    const coming = untrack(o.coming);
    if (coming && ranges.find((x) => x.id === id)!.match < LIKELY) return;
    const box = boxOf(root);
    look = lookAt(box);
    // Nothing of it is seen yet (parked, or a whole sheet over it): it is reached once some is.
    if (look.seen === 0) return;
    reached = id;
    early = coming ? performance.now() : null;
    inView = true;
    if (standsIn(at, look)) return;
    // Nor on a glide through a long document: each part passed on the way changes height, and moves what it glides to.
    const long = untrack(o.long);
    if (long) settles = performance.now() + SETTLE;
    const still = late || long || lessMotion();
    // By the passage itself, never its paragraph, which may be taller than what is seen.
    box.scrollBy({ top: scrollFor(at, look), behavior: still ? "auto" : "smooth" });
  };
  /**
   * What is seen of the document changed (Notes opened, stepped, or put away; the window): a passage that stood in it and
   * lost its room is brought back into it, and one picked under a whole sheet is reached. One the reader scrolled away
   * from is left there.
   */
  const reseen = (root: HTMLElement) => {
    look = lookAt(boxOf(root));
    const at = reached === null ? undefined : placeOf(reached);
    const lost = !!at && inView && look.seen > 0 && !standsIn(at, look);
    if (lost) reached = null;
    reach(root, !lost);
  };
  /** The reader's own scrolling. Under a whole sheet none is theirs: there the box only settles to its new size. */
  const scrolled = () => {
    // A note picked before its words arrived, and the reader read on: its words arriving never take the page back to them.
    if (reached === null && untrack(o.coming) && performance.now() - hand < HAND) reached = untrack(o.selected);
    if (performance.now() < settles) return;
    const at = look.seen > 0 && reached !== null ? placeOf(reached) : undefined;
    if (at) inView = standsIn(at, look);
  };
  const clear = () => {
    untint();
    ranges = [];
    layOut();
    setMarks([]);
    setLost([]);
  };
  let noted = new Set<Element>();
  /** The parts the found passages stand in, laid out wherever they are (adapters.css). */
  const layOut = () => {
    const now = new Set<Element>();
    for (const { range } of ranges) {
      const last = range.endContainer.parentElement?.closest(".dla-md-part") ?? null;
      for (let p = range.startContainer.parentElement?.closest(".dla-md-part") ?? null; p; p = p === last ? null : p.nextElementSibling) now.add(p);
    }
    for (const p of noted) if (!now.has(p)) p.removeAttribute("data-noted");
    for (const p of now) if (!noted.has(p)) p.setAttribute("data-noted", "");
    noted = now;
  };
  /** The found passages' numbers put beside them, where they stand now. */
  const put = (root: HTMLElement) => {
    const box = root.getBoundingClientRect();
    const next = marksOf(
      ranges.map((r) => {
        const line = r.range.getClientRects()[0] ?? r.range.getBoundingClientRect();
        return { id: r.id, n: r.n, top: line.top - box.top + line.height / 2, resolved: r.resolved };
      }),
    );
    const same = (a: readonly TextMark[], b: readonly TextMark[]) => a.length === b.length && a.every((x, i) => x.n === b[i]!.n && x.top === b[i]!.top && x.resolved === b[i]!.resolved && sameList(x.ids, b[i]!.ids));
    if (!same(untrack(marks), next)) setMarks(next);
  };
  const place = (root: HTMLElement) => {
    const notes = untrack(o.notes);
    const nodes = textPieces(root);
    const run = runOf(nodes.map((t) => t.data));
    const coming = untrack(o.coming);
    const found: typeof ranges = [];
    const gone: string[] = [];
    for (const m of notes) {
      const p = m.gone ? null : passageIn(run, m.sel);
      if (!p) {
        if (m.gone || !coming) gone.push(m.note.id);
        continue;
      }
      const range = root.ownerDocument.createRange();
      range.setStart(nodes[p.from.piece]!, p.from.at);
      range.setEnd(nodes[p.to.piece]!, p.to.at);
      found.push({ id: m.note.id, n: m.n, resolved: m.note.status === "resolved", range, match: p.match });
    }
    // Reached while the document was arriving, and the copy it is on has come since: it is reached there, unless the
    // reader's own hand has been on the file.
    if (reached !== null && early !== null) {
      const was = ranges.find((r) => r.id === reached)?.range;
      const now = found.find((r) => r.id === reached)?.range;
      if (hand > early) early = null;
      else if (was && now && !was.collapsed && root.contains(was.startContainer) && (was.startContainer !== now.startContainer || was.startOffset !== now.startOffset)) reached = null;
      if (!coming) early = null;
    }
    ranges = found;
    layOut();
    paint();
    put(root);
    if (!sameList(untrack(lost), gone)) setLost(gone);
    reach(root, true);
  };
  /** The notes as words, so a poll that reads the same ones again places nothing. */
  const key = createMemo(() => o.notes().map((m) => JSON.stringify([m.note.id, m.n, m.note.status, m.gone, m.sel.exact, m.sel.prefix, m.sel.suffix])).join());
  const on = createMemo(o.on);
  createEffect(
    () => ({ root: o.root(), on: on(), key: key() }),
    ({ root, on, key }) => {
      if (!root || !on || !key) return void clear();
      let frame = 0;
      let rest: ReturnType<typeof setTimeout> | undefined;
      /** When a long document's notes may be looked for again. */
      let free = 0;
      const again = () => {
        if (frame || rest !== undefined) return;
        const wait = untrack(o.long) ? free - performance.now() : 0;
        if (wait > 0) return void (rest = setTimeout(() => ((rest = undefined), again()), wait));
        frame = requestAnimationFrame(() => {
          frame = 0;
          if (!root.isConnected) return;
          const from = performance.now();
          place(root);
          const to = performance.now();
          free = to + REST * (to - from);
        });
      };
      again();
      let moving = 0;
      /** The document's size changed. A long one's does as it is scrolled: its words are the same, only where they stand is not. */
      const moved = () => {
        if (!untrack(o.long)) return again();
        moving ||= requestAnimationFrame(() => {
          moving = 0;
          if (!root.isConnected) return;
          put(root);
          const at = performance.now() < settles && reached !== null ? placeOf(reached) : undefined;
          if (at) settles = performance.now() + SETTLE;
          if (at && look.seen > 0 && !standsIn(at, look)) boxOf(root).scrollBy({ top: scrollFor(at, look) });
        });
      };
      const sized = typeof ResizeObserver === "function" ? new ResizeObserver(moved) : null;
      sized?.observe(root);
      const room = typeof ResizeObserver === "function" ? new ResizeObserver(() => reseen(root)) : null;
      const box = boxOf(root);
      room?.observe(box);
      box.addEventListener("scroll", scrolled, { passive: true });
      // The reader's own hand on the file, its bar or its Find too, ends the holding at once.
      const theirs = (e: Event) => {
        settles = 0;
        if (!(e.target as Element | null)?.closest?.(".dlv-notes")) hand = performance.now();
      };
      const hands = box.closest(".dlv") ?? box;
      for (const by of ["wheel", "touchmove", "keydown", "pointerdown"]) hands.addEventListener(by, theirs, { capture: true, passive: true });
      // A whole sheet put away leaves the box the size it was: only the surface's own word for the sheet says so.
      const sheet = typeof MutationObserver === "function" ? new MutationObserver(() => reseen(root)) : null;
      const surface = box.closest(".dlv");
      if (surface) sheet?.observe(surface, { attributeFilter: ["data-sheet"] });
      const words = typeof MutationObserver === "function" ? new MutationObserver(again) : null;
      words?.observe(root, { subtree: true, childList: true, characterData: true });
      return () => {
        cancelAnimationFrame(frame);
        cancelAnimationFrame(moving);
        clearTimeout(rest);
        for (const by of ["wheel", "touchmove", "keydown", "pointerdown"]) hands.removeEventListener(by, theirs, { capture: true });
        sized?.disconnect();
        room?.disconnect();
        box.removeEventListener("scroll", scrolled);
        sheet?.disconnect();
        words?.disconnect();
      };
    },
  );
  // A note picked in Notes: its passage a tone up, and brought into view when it is out of it. Another pick, or none,
  // and the last one is reached again when it is picked again.
  createEffect(o.selected, (id) => {
    if (id !== reached) reached = null;
    if (!ranges.length) return;
    paint();
    const root = untrack(o.root);
    if (root) reach(root, false);
  });
  onCleanup(untint);
  /** The note whose passage is under the point, if any: the shortest, where passages overlap. */
  const noteAt = (x: number, y: number): string | null => {
    const hit = ranges.filter((r) => [...r.range.getClientRects()].some((b) => x >= b.left && x <= b.right && y >= b.top && y <= b.bottom));
    return hit.sort((a, b) => a.range.toString().length - b.range.toString().length)[0]?.id ?? null;
  };
  return { marks, lost, noteAt };
}
