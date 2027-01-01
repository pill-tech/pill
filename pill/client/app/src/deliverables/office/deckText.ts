// What changed in a slide's text box, as the edits `pptx_replace_text_range` takes: only the words typed, replaced or
// taken away, so every other word and line keeps its look.

import { textDiff, type TextEdit } from "./officeOps";

/** A place in a shape's text as the engine counts it: paragraph, then code points into it. */
type Place = [paragraph: number, at: number];

export interface ShapeTextEdit {
  from: Place;
  to: Place;
  expect: string;
  insert: string;
}

/** A word (scripts written with no spaces between words go letter by letter), a line's end, or anything else. */
const TOKEN = /(?:(?![\u0E00-\u109F\u1780-\u17FF\u2E80-\u{10FFFF}])[\p{Alphabetic}\p{M}\p{N}\u200C\u200D])+|[\s\S]/gu;
const WORD = /[\p{Alphabetic}\p{N}]/u;
/** What finding a word, a line's end or anything else in both texts is worth: words say where things are. */
const worth = (token: string) => (WORD.test(token) ? 1000 : token === "\n" ? 20 : 1);
/** Most pairs of changed words compared; past it, words either text has once say what is still there (`landmarks`). */
const PAIRS_MOST = 2_000_000;
/** Most stretches kept in so long a change: each more is one more edit for the engine to read the slide for. */
const STRETCHES_MOST = 200;
/** Most times words are looked for between others found so: past it, what lies between is changed whole. */
const NESTED_MOST = 50;

/** Tokens of one text still in another, as `[i, j]` in order. */
type Pairs = [number, number][];

/** Every pair of tokens compared: the most telling ones, the earliest where it is equal. */
function compared(a: readonly string[], b: readonly string[]): Pairs {
  const wide = b.length + 1;
  const best = new Uint32Array((a.length + 1) * wide);
  const met = (i: number, j: number) => (a[i] === b[j] ? worth(a[i]!) + best[(i + 1) * wide + j + 1]! : -1);
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) best[i * wide + j] = Math.max(met(i, j), best[(i + 1) * wide + j]!, best[i * wide + j + 1]!);
  const out: Pairs = [];
  for (let i = 0, j = 0; i < a.length && j < b.length; ) {
    const most = best[i * wide + j]!;
    if (met(i, j) === most) out.push([i++, j++]);
    else if (best[(i + 1) * wide + j] === most) i++;
    else j++;
  }
  return out;
}

/** The words both texts have exactly once, the most of them that come in the same order in both. */
function landmarks(a: readonly string[], b: readonly string[]): Pairs {
  const once = (tokens: readonly string[]) => {
    const at = new Map<string, number>();
    tokens.forEach((t, i) => WORD.test(t) && at.set(t, at.has(t) ? -1 : i));
    return at;
  };
  const inB = once(b);
  // `ends[n]`: the run of n + 1 words that ends earliest in `b`, by its last one.
  type Link = { pair: [number, number]; before: Link | undefined };
  const ends: Link[] = [];
  for (const [word, i] of once(a)) {
    const j = inB.get(word) ?? -1;
    if (i < 0 || j < 0) continue;
    let low = 0;
    for (let high = ends.length; low < high; ) {
      const mid = (low + high) >> 1;
      if (ends[mid]!.pair[1] < j) low = mid + 1;
      else high = mid;
    }
    ends[low] = { pair: [i, j], before: ends[low - 1] };
  }
  const out: Pairs = [];
  for (let link = ends.at(-1); link; link = link.before) out.push(link.pair);
  return out.reverse();
}

/** Which tokens of `a` are still in `b`. */
function shared(a: readonly string[], b: readonly string[]): Pairs {
  const out: Pairs = [];
  let left = PAIRS_MOST;
  const between = (i: number, iEnd: number, j: number, jEnd: number, nested: number): void => {
    for (; i < iEnd && j < jEnd && a[i] === b[j]; i++, j++) out.push([i, j]);
    let same = 0;
    while (iEnd - same > i && jEnd - same > j && a[iEnd - 1 - same] === b[jEnd - 1 - same]) same++;
    const [was, now] = [a.slice(i, iEnd - same), b.slice(j, jEnd - same)];
    const pairs = was.length * now.length;
    if (pairs <= left) {
      left -= pairs;
      for (const [x, y] of compared(was, now)) out.push([i + x, j + y]);
    } else if (nested < NESTED_MOST) {
      const marks = landmarks(was, now);
      let [x, y] = [0, 0];
      for (const [nx, ny] of marks) {
        between(i + x, i + nx, j + y, j + ny, nested + 1);
        out.push([i + nx, j + ny]);
        [x, y] = [nx + 1, ny + 1];
      }
      if (marks.length) between(i + x, iEnd - same, j + y, jEnd - same, nested + 1);
    }
    for (; same; same--) out.push([iEnd - same, jEnd - same]);
  };
  between(0, a.length, 0, b.length, 0);

  // Spaces and points alone say nothing: a stretch with neither a word nor a line's end is part of the change.
  let told: Pairs[] = [];
  for (let k = 0, from = 0; k < out.length; k++) {
    const [i, j] = out[k]!;
    const next = out[k + 1];
    if (next && next[0] === i + 1 && next[1] === j + 1) continue;
    const stretch = out.slice(from, k + 1);
    if (stretch.some(([i]) => worth(a[i]!) > 1)) told.push(stretch);
    from = k + 1;
  }
  if (a.length * b.length > PAIRS_MOST && told.length > STRETCHES_MOST) {
    const longest = new Set([...told].sort((one, other) => other.length - one.length).slice(0, STRETCHES_MOST));
    told = told.filter((stretch) => longest.has(stretch));
  }
  return told.flat();
}

/**
 * Lines added or taken away, where the same letters could be read as others: a line typed between two is one of its own
 * after the first, never the end of the one and the start of the next. Not past `floor`, where the change before ends.
 */
function wholeLines(text: readonly string[], d: TextEdit, floor: number): TextEdit {
  const moved = [...(d.insert || d.expect)];
  if ((d.insert && d.expect) || !moved.includes("\n")) return d;
  const ends = (at: number) => at >= text.length || text[at] === "\n";
  const starts = (at: number) => at === 0 || text[at - 1] === "\n";
  let own: TextEdit | null = null;
  // Each turn reads the change a letter earlier.
  for (let { start, end } = d; ; start--, end--) {
    const here = (): TextEdit => {
      const words = moved.join("");
      return d.insert ? { start, end, expect: "", insert: words } : { start, end, expect: words, insert: "" };
    };
    const last = moved.at(-1)!;
    if (moved[0] === "\n" && ends(end)) return here();
    if (!own && last === "\n" && starts(start)) own = here();
    if (start <= floor || text[start - 1] !== last) return own ?? d;
    moved.unshift(moved.pop()!);
  }
}

/**
 * The edits turning `before` (a shape's text as the engine reads it) into `after` (its box's, lines ending in `\n`
 * alone), the last one first: each leaves the places of those still to come as they are.
 */
export function shapeTextEdits(before: string, after: string): ShapeTextEdit[] {
  // The box shows a carriage return as a line's end, with its newline or alone; `raw` is where each letter shown is.
  const text: string[] = [];
  const raw: number[] = [0];
  const own = [...before];
  for (let i = 0; i < own.length; ) {
    const wide = own[i] === "\r" && own[i + 1] === "\n" ? 2 : 1;
    text.push(own[i] === "\r" ? "\n" : own[i]!);
    raw.push((i += wide));
  }
  const a = text.join("").match(TOKEN) ?? [];
  const b = after.match(TOKEN) ?? [];
  let lead = 0;
  while (lead < a.length && lead < b.length && a[lead] === b[lead]) lead++;
  let trail = 0;
  while (trail < a.length - lead && trail < b.length - lead && a[a.length - 1 - trail] === b[b.length - 1 - trail]) trail++;
  const was = a.slice(lead, a.length - trail);
  const now = b.slice(lead, b.length - trail);

  const edits: TextEdit[] = [];
  let at = [...a.slice(0, lead).join("")].length;
  let floor = 0;
  let i = 0;
  let j = 0;
  for (const [ni, nj] of [...shared(was, now), [was.length, now.length] as const]) {
    const gone = was.slice(i, ni).join("");
    const d = textDiff(gone, now.slice(j, nj).join(""));
    if (d) {
      const edit = wholeLines(text, { ...d, start: at + d.start, end: at + d.end }, floor);
      edits.push(edit);
      floor = edit.end;
    }
    at += [...gone].length + [...(was[ni] ?? "")].length;
    i = ni + 1;
    j = nj + 1;
  }

  const placeOf = (at: number): Place => {
    const lines = own.slice(0, at).join("").split("\n");
    return [lines.length - 1, [...lines.at(-1)!].length];
  };
  // The last edit first, with the letter that will stand where the one after it starts.
  const out: ShapeTextEdit[] = [];
  let nextStart = -1;
  let nextLetter: string | undefined;
  for (let n = edits.length - 1; n >= 0; n--) {
    let start = raw[edits[n]!.start]!;
    let insert = edits[n]!.insert;
    const end = raw[edits[n]!.end]!;
    const floor = raw[edits[n - 1]?.end ?? 0]!;
    const follows = nextStart === end ? nextLetter : own[end];
    // A lone carriage return is a line's end until a newline comes after it, and then one with it: written as a newline.
    for (; start > floor && own[start - 1] === "\r" && (insert[0] ?? follows) === "\n"; start--) insert = `\n${insert}`;
    out.push({ from: placeOf(start), to: placeOf(end), expect: own.slice(start, end).join(""), insert });
    nextStart = start;
    nextLetter = insert[0] ?? follows;
  }
  return out;
}
