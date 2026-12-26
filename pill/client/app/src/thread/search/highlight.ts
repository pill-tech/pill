// In-thread Find on the page: the matches in what a pane has drawn, as ranges, painted with the CSS Custom Highlight
// API (`::highlight(pill-find)` and `::highlight(pill-find-current)`, search.css), so nothing the thread drew is
// rewritten and the virtual list keeps measuring its own nodes. A match may run across elements (`foo` in `fo<b>o</b>`):
// the words under a root are read as one text. A browser without the API still brings the current match into view.

import { foldQuery, foldText } from "./model";
import { lessMotion } from "../../appearance/motion";

/** What Find never reads: the Find bar itself, what is hidden, and the turn's own chrome (times, buttons, labels). */
const SKIP =
  "script,style,iframe,textarea,input,select,[hidden],[aria-hidden=true],.sr,.u-sr,.tf-bar,.tf-panel,.tf-strip,.tf-jump,.th-earlier,.btn,.ib,.lk.more,[data-find-skip],time,svg";

/** The words drawn under `root`, as text nodes in reading order, what Find never reads left out. */
export function textNodes(root: Node): Text[] {
  const doc = root.ownerDocument ?? (root as Document);
  const out: Text[] = [];
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (n) => {
      const el = n.parentElement;
      if (!el || !n.nodeValue) return NodeFilter.FILTER_REJECT;
      if (el.closest(SKIP)) return NodeFilter.FILTER_REJECT;
      return NodeFilter.FILTER_ACCEPT;
    },
  });
  for (let n = walker.nextNode(); n; n = walker.nextNode()) out.push(n as Text);
  return out;
}

/**
 * Every match of `query` under `root`, in reading order, as ranges: case and accents aside, as the hub matches. The
 * words of all its text nodes are read as one, so a match across an element's edge is found too.
 */
export function rangesIn(root: Node | null | undefined, query: string): Range[] {
  if (!root) return [];
  const q = foldQuery(query);
  if (!q.trim()) return [];
  const nodes = textNodes(root);
  if (!nodes.length) return [];
  // One folded text for the whole root, with where each node starts in it.
  let folded = "";
  const at: number[] = [];
  const maps: number[][] = [];
  for (const n of nodes) {
    const f = foldText(n.nodeValue ?? "");
    at.push(folded.length);
    maps.push(f.map);
    folded += f.folded;
  }
  const doc = root.ownerDocument ?? (root as Document);
  // Where folded offset `i` falls: its node, and the offset in the node's own words.
  let cursor = 0;
  const point = (i: number, end: boolean): [Text, number] => {
    // The node holding folded unit `i` (an end lands at the close of the node before).
    while (cursor + 1 < nodes.length && (end ? at[cursor + 1]! < i : at[cursor + 1]! <= i)) cursor++;
    const n = nodes[cursor]!;
    const local = Math.min(i - at[cursor]!, maps[cursor]!.length - 1);
    return [n, maps[cursor]![local]!];
  };
  const out: Range[] = [];
  for (let i = folded.indexOf(q); i >= 0; i = folded.indexOf(q, i + q.length)) {
    const [sn, so] = point(i, false);
    const [en, eo] = point(i + q.length, true);
    if (sn === en && eo <= so) continue;
    try {
      const r = doc.createRange();
      r.setStart(sn, so);
      r.setEnd(en, eo);
      out.push(r);
    } catch {
      // A node that changed between the read and the range: the next paint finds it again.
    }
  }
  return out;
}

// ------------------------------------------------------------------------------------------------- painting

type Registry = { set: (name: string, h: unknown) => void; delete: (name: string) => void };
const registry = (): Registry | null => (globalThis as { CSS?: { highlights?: Registry } }).CSS?.highlights ?? null;
const Ctor = (): (new (...r: Range[]) => unknown) | null => (globalThis as { Highlight?: new (...r: Range[]) => unknown }).Highlight ?? null;

/** Whether this browser paints matches (the CSS Custom Highlight API). */
export const canPaint = (): boolean => !!registry() && !!Ctor();

/** The names the stylesheet paints: every match, and the one stepped onto. */
export const PAINT = { all: "pill-find", current: "pill-find-current" } as const;

/** Each pane's own matches, by its key: one pane clearing its own never clears another's (a run and its thread). */
const painted = new Map<string, { all: Range[]; current: Range | null }>();

function repaint(): void {
  const reg = registry();
  const H = Ctor();
  if (!reg || !H) return;
  const all = [...painted.values()].flatMap((p) => p.all);
  const current = [...painted.values()].map((p) => p.current).filter((r): r is Range => !!r);
  if (all.length) reg.set(PAINT.all, new H(...all));
  else reg.delete(PAINT.all);
  if (current.length) reg.set(PAINT.current, new H(...current));
  else reg.delete(PAINT.current);
}

/** Paints `all` for the pane `key`, `current` set apart. */
export function paint(key: string, all: Range[], current: Range | null): void {
  painted.set(key, { all, current });
  repaint();
}

/** Takes away what the pane `key` painted, and only that. */
export function unpaint(key: string): void {
  if (!painted.delete(key)) return;
  repaint();
}

/** The same match: two ranges over the same words. */
export function sameRange(a: Range | null | undefined, b: Range | null | undefined): boolean {
  if (!a || !b) return false;
  return a.compareBoundaryPoints(Range.START_TO_START, b) === 0 && a.compareBoundaryPoints(Range.END_TO_END, b) === 0;
}

/**
 * Brings a match into the middle of its scroller (`scroller`), never the page's frame; the bar over the top
 * (`clearTop`) and the banner at the foot (`clearBottom`) kept clear. Smooth unless the reader asked for less motion.
 */
export function revealRange(r: Range, scroller: HTMLElement, clearTop = 0, clearBottom = 0, before?: () => void): void {
  const rect = r.getBoundingClientRect();
  const box = scroller.getBoundingClientRect();
  if (!rect.height && !rect.width) {
    r.startContainer.parentElement?.scrollIntoView({ block: "center" });
    return;
  }
  const top = box.top + clearTop;
  const bottom = box.bottom - clearBottom;
  if (rect.top >= top + 8 && rect.bottom <= bottom - 8) return;
  const mid = top + (bottom - top) / 2;
  const delta = rect.top + rect.height / 2 - mid;
  // About to move the screen: whoever holds it (a thread held at its end) lets go first, or it would take it back.
  before?.();
  const reduce = lessMotion();
  scroller.scrollBy({ top: delta, behavior: reduce ? "auto" : "smooth" });
}
