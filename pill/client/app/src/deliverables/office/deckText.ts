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
/** Most pairs of changed words compared; past it (a long text typed over whole) the change goes in as one. */
const PAIRS_MOST = 2_000_000;

/** Which tokens of `a` are still in `b`, as `[i, j]` in order: the most telling ones, the earliest where it is equal. */
function shared(a: readonly string[], b: readonly string[]): [number, number][] {
  if (a.length * b.length > PAIRS_MOST) return [];
  const wide = b.length + 1;
  const best = new Uint32Array((a.length + 1) * wide);
  const met = (i: number, j: number) => (a[i] === b[j] ? worth(a[i]!) + best[(i + 1) * wide + j + 1]! : -1);
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) best[i * wide + j] = Math.max(met(i, j), best[(i + 1) * wide + j]!, best[i * wide + j + 1]!);
  const out: [number, number][] = [];
  for (let i = 0, j = 0; i < a.length && j < b.length; ) {
    const most = best[i * wide + j]!;
    if (met(i, j) === most) out.push([i++, j++]);
    else if (best[(i + 1) * wide + j] === most) i++;
    else j++;
  }
  // Spaces and points alone say nothing: a stretch with neither a word nor a line's end is part of the change.
  const told: [number, number][] = [];
  for (let k = 0, from = 0; k < out.length; k++) {
    const [i, j] = out[k]!;
    const next = out[k + 1];
    if (next && next[0] === i + 1 && next[1] === j + 1) continue;
    const stretch = out.slice(from, k + 1);
    if (stretch.some(([i]) => worth(a[i]!) > 1)) told.push(...stretch);
    from = k + 1;
  }
  return told;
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
  return edits.reverse().map((d) => {
    const start = raw[d.start]!;
    const end = raw[d.end]!;
    return { from: placeOf(start), to: placeOf(end), expect: own.slice(start, end).join(""), insert: d.insert };
  });
}
