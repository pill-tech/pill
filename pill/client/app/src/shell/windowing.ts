// Which rows of a long list are drawn, and where each sits: the pure part of `window.tsx`.

/**
 * Which keys of a list are in view, plus `margin` rows each side, rows all `rowHeight` tall. Before the list is laid
 * out (or when it is hidden) the first `first` keys are drawn.
 */
export function windowOf(opts: { count: number; rowHeight: number; margin: number; first: number; listTop: number; viewTop: number; viewHeight: number }): { start: number; end: number } {
  const { count, rowHeight } = opts;
  if (count <= 0) return { start: 0, end: 0 };
  if (rowHeight <= 0) return { start: 0, end: Math.min(count, opts.first) };
  const off = new Float64Array(count + 1);
  for (let i = 0; i < count; i++) off[i + 1] = off[i]! + rowHeight;
  return windowAt({ ...opts, offsets: off });
}

/**
 * Each row's top from the list's, and the list's whole height last (`count + 1` entries): the rows' own heights,
 * the gap after each included, summed in order. A row never measured is `guess` tall.
 */
export function offsetsOf(keys: readonly string[], sizes: ReadonlyMap<string, number>, guess: number): Float64Array {
  const off = new Float64Array(keys.length + 1);
  for (let i = 0; i < keys.length; i++) off[i + 1] = off[i]! + (sizes.get(keys[i]!) ?? guess);
  return off;
}

/** The row `y` (from the list's top) falls in: the last whose top is at or above it, clamped to the list. */
export function rowAt(off: Float64Array, y: number): number {
  const n = off.length - 1;
  if (n <= 0) return 0;
  let lo = 0;
  let hi = n - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (off[mid]! <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/**
 * Which rows are in view, plus `margin` rows each side, from each row's top (`offsets`, as `offsetsOf` gives).
 * Before the list is laid out (or when it is hidden) the first `first` rows are drawn.
 */
export function windowAt(opts: { offsets: Float64Array; margin: number; first: number; listTop: number; viewTop: number; viewHeight: number }): { start: number; end: number } {
  const off = opts.offsets;
  const count = off.length - 1;
  if (count <= 0) return { start: 0, end: 0 };
  if (opts.viewHeight <= 0 || off[count]! <= 0) return { start: 0, end: Math.min(count, opts.first) };
  const top = opts.viewTop - opts.listTop;
  const bottom = top + opts.viewHeight;
  // Scrolled past the end: the last rows stay drawn.
  if (top >= off[count]!) return { start: Math.max(0, count - 1 - opts.margin), end: count };
  const first = top < 0 ? 0 : rowAt(off, top);
  const last = bottom <= 0 ? 0 : rowAt(off, bottom);
  // A row ending where the view starts is not in it; one starting where the view ends is not either.
  const end = Math.min(count, last + (off[last]! < bottom ? 1 : 0) + opts.margin);
  const start = Math.max(0, Math.min(first, end - 1) - opts.margin);
  return { start, end: Math.max(end, start + 1) };
}

/**
 * Where the list's top stands for its rows' heights as known now (`off`), told by a row in view: its place and its top
 * on screen. Heights just measured are not laid out yet (the spacers still stand for the old ones), so the list's own
 * top would place the view by heights that are gone, rows away from the one being read. With no row in view, or with the
 * scroller at its very top (`anchorShift` holds no row there), the list's own top as laid out.
 */
export function listTopBy(off: Float64Array, row: { index: number; top: number } | null, laidOut: { listTop: number; scrollTop: number }): number {
  if (!row || laidOut.scrollTop <= 0 || row.index < 0 || row.index >= off.length - 1) return laidOut.listTop;
  return row.top - off[row.index]!;
}

/** What `rows` places stand for in a spacer: their summed heights, less the one gap the spacer itself is followed by. */
export function spanOf(off: Float64Array, from: number, to: number, gap: number): number {
  if (to <= from) return 0;
  return Math.max(0, off[to]! - off[from]! - gap);
}

/**
 * How far to scroll so the row read at the top of the view stays put when the rows above it change height:
 * how far it moved within the list since it was last seen. Nothing when it is a row at another place now (the list
 * was reordered: the reader follows the places, never one row through a reorder), when the scroller was at its very
 * top (a list read from its start stays at its start), or for a move under half a pixel.
 */
export function anchorShift(was: { index: number; offset: number; scrollTop: number } | null, now: { index: number; offset: number } | null): number {
  if (!was || !now) return 0;
  if (was.index !== now.index || was.scrollTop <= 0) return 0;
  const d = now.offset - was.offset;
  return Math.abs(d) < 0.5 ? 0 : d;
}

/** The row holding focus as it stood just before the list changed. */
export interface FocusSeen {
  key: string;
  /** The whole list's order then. */
  keys: readonly string[];
  /** How far down what its scroller holds it was: the same wherever that is scrolled to. */
  offset: number;
  scrollTop: number;
  /** Whether any of it was in view. */
  inView: boolean;
}

/** The length of the longest rising run to be picked out of `xs`, in order: how many rows can be said to have stayed. */
function longestRising(xs: readonly number[]): number {
  const ends: number[] = [];
  for (const x of xs) {
    let lo = 0;
    let hi = ends.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (ends[mid]! < x) lo = mid + 1;
      else hi = mid;
    }
    ends[lo] = x;
  }
  return ends.length;
}

/**
 * Whether `key` is what moved between two orders of a list, rather than the rows around it: the fewest rows that can
 * have moved to make the one from the other say so. Rows gone or new say nothing. Two neighbours that swapped say
 * neither: the one now above is then taken to have moved, as threads come up a list (to its top, or to under the pinned
 * ones), so a row with another put over it did not move, and one put over another did.
 */
export function movedItself(key: string, was: readonly string[], now: readonly string[]): boolean {
  if (was === now) return false;
  const at = new Map<string, number>();
  was.forEach((k, i) => at.set(k, i));
  const from = at.get(key);
  if (from === undefined) return true;
  const order: number[] = [];
  for (const k of now) {
    const i = at.get(k);
    if (i !== undefined) order.push(i);
  }
  const to = order.indexOf(from);
  if (to < 0) return true;
  const before = order.slice(0, to);
  const after = order.slice(to + 1);
  const passed = before.some((i) => i > from);
  const passing = after.some((i) => i < from);
  if (!passed && !passing) return false;
  const stayed = longestRising(before.filter((i) => i < from)) + 1 + longestRising(after.filter((i) => i > from));
  const without = longestRising([...before, ...after]);
  if (stayed !== without) return stayed < without;
  return passing;
}

/** Whether all that changed about `key` is that it and the row under it swapped: moved one place down with the keyboard, if it was. */
export function swappedDown(key: string, was: readonly string[], now: readonly string[]): boolean {
  const i = was.indexOf(key);
  return i >= 0 && i + 1 < was.length && now[i] === was[i + 1] && now[i + 1] === key;
}

/**
 * How far to scroll so a focused row in view stays where it is on screen when rows are put in, taken out or moved above
 * it: how far it was pushed. Nothing when it was out of view (never pulled back into it), when it moved itself (never
 * followed), when it is gone, when the scroller was at its very top (read from its start, it stays at its start), or for
 * a push under half a pixel.
 */
export function focusAnchorShift(was: FocusSeen | null, now: { keys: readonly string[]; offset: number } | null): number {
  if (!was || !now || !was.inView || was.scrollTop <= 0) return 0;
  const d = now.offset - was.offset;
  if (Math.abs(d) < 0.5 || movedItself(was.key, was.keys, now.keys)) return 0;
  return d;
}
