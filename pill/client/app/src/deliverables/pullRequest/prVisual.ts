// What a pull request's card draws (NI-W2), read off the snapshot alone: how it stands as one tone, the order its checks
// run round the ring, how many of them count, the shares of a diff, a map of its files by weight and the words each
// place on it has room for, a person's letters and hue. Pure: no page, no Solid, so the tests read it as it is.

import { addedToken, checkRollup, checksOut, commitsToken, filesToken, mergeableFault, mergeableNotable, mergeableSaid, mergeableToken, prClear, prReady, removedToken, shortSha, type PrCheckSnapshot, type PrCheckState, type PrFileSnapshot, type PrReviewSnapshot, type PrVerdict, type PullRequestSnapshotV1 } from "./prTypes";

/**
 * How a pull request stands, as the one thing its drawing says before a word is read: `merged` and `closed` are done;
 * `draft` is not asking yet; `blocked` has something in its way (the forge says Blocked or Conflicts, or that it does not
 * merge, or a check failed, required or not); `waiting` would merge but for a base that moved on or checks still out; `ready` is what puts Merge first in the
 * bar too (`prReady`), so the seal and the button never disagree; `open` is every other one.
 */
export type PrTone = "ready" | "open" | "waiting" | "blocked" | "draft" | "merged" | "closed";

export function prTone(s: PullRequestSnapshotV1): PrTone {
  if (s.state === "merged" || s.state === "closed" || s.state === "draft") return s.state;
  if ((mergeableSaid(s) && mergeableFault(s)) || checkRollup(s.checks).counts.failed > 0) return "blocked";
  if (s.mergeable_label === "Behind") return "waiting";
  if (prReady(s)) return "ready";
  return prClear(s) && checksOut(s.checks) ? "waiting" : "open";
}

/** What stands at the gate between head and base, in a word; "" where the state's own word already says it. */
export function gateWord(s: PullRequestSnapshotV1): string {
  const tone = prTone(s);
  if (tone === "ready") return "Ready";
  if (tone !== "waiting" && tone !== "blocked") return "";
  if (mergeableNotable(s)) return mergeableToken(s);
  return tone === "blocked" ? "Checks failed" : checkRollup(s.checks).counts.running ? "Checks running" : "Checks queued";
}

/**
 * How the two sides of Compare's Merge stand, each in its gate's word, else the forge's own (a dash once it can no longer
 * merge). Where both gates say the same, the forge's words are what moved.
 */
export function mergeWords(before: PullRequestSnapshotV1, after: PullRequestSnapshotV1, forge: { before: string[]; after: string[] }): { before: string; after: string } {
  const [b, a] = [gateWord(before), gateWord(after)];
  return b === a ? { before: forge.before.join(", "), after: forge.after.join(", ") } : { before: b || forge.before.join(", "), after: a || forge.after.join(", ") };
}

/** The capsule's words, for a reader: the drawing said whole. */
export function capsuleWords(s: PullRequestSnapshotV1): string {
  return [`${s.head_branch} into ${s.base_branch}`, s.is_fork ? "from a fork" : "", s.author ? `by ${s.author}` : "", s.head_sha ? `at ${shortSha(s.head_sha)}` : "", gateWord(s)].filter(Boolean).join(", ");
}

// ------------------------------------------------------------------------------------------------------- checks

/** The order checks are listed in: what needs looking at first. */
const CHECK_ORDER: readonly PrCheckState[] = ["failed", "running", "queued", "cancelled", "passed", "skipped"];

/** Checks as the card lists them: failures first, then what runs and waits, then the rest, each kind as the forge sent it. */
export function orderedChecks(checks: readonly PrCheckSnapshot[]): PrCheckSnapshot[] {
  return [...checks].sort((a, b) => CHECK_ORDER.indexOf(a.state) - CHECK_ORDER.indexOf(b.state));
}

/** The ring fills from its top the way a run does: what passed, what failed, what runs, what waits, then what never ran. */
const TRACK: readonly PrCheckState[] = ["passed", "failed", "running", "queued", "cancelled", "skipped"];

export function checkTrack(checks: readonly PrCheckSnapshot[]): PrCheckSnapshot[] {
  return [...checks].sort((a, b) => TRACK.indexOf(a.state) - TRACK.indexOf(b.state));
}

/** How many checks passed, of those that count: one the forge skipped is never one that is still to pass. */
export function checkScore(checks: readonly Pick<PrCheckSnapshot, "state">[]): { passed: number; of: number } {
  const { counts } = checkRollup(checks);
  return { passed: counts.passed, of: checks.length - counts.skipped };
}

/** A count beside its glyph: what a row says after its figure. `words` is what a reader hears and a pointer reads. */
export interface PrTally {
  key: PrCheckState | PrVerdict | "files" | "commits";
  n: number;
  words: string;
}

/** The checks that did not pass, by state, failures first: the ring's figure already says how many did. */
export function checkTallies(checks: readonly Pick<PrCheckSnapshot, "state">[]): PrTally[] {
  const { counts } = checkRollup(checks);
  const order: PrCheckState[] = ["failed", "running", "queued", "cancelled", "skipped"];
  return order.filter((k) => counts[k] > 0).map((k) => ({ key: k, n: counts[k], words: `${counts[k]} ${k}` }));
}

/** The reviews that ask for changes, as a count; none where no one does. The figure says the approvals, the faces the rest. */
export function heldBy(reviews: readonly Pick<PrReviewSnapshot, "verdict">[]): PrTally[] {
  const n = reviews.filter((r) => r.verdict === "changes_requested").length;
  return n ? [{ key: "changes_requested", n, words: `${n} changes requested` }] : [];
}

/** How big it is beside its lines: its files (where its lines do not already leave them to the figure) and its commits. */
export function sizeTallies(s: PullRequestSnapshotV1): PrTally[] {
  const out: PrTally[] = [];
  if (s.changed_files > 0 && s.additions + s.deletions > 0) out.push({ key: "files", n: s.changed_files, words: filesToken(s) });
  if (s.commits) out.push({ key: "commits", n: s.commits, words: commitsToken(s.commits) });
  return out;
}

// --------------------------------------------------------------------------------------------------------- diff

/** The least share a side that has any line is drawn at, so one line removed of a thousand is still seen. */
const LEAST = 0.03;

/** The two sides of a diff as shares of one bar (they add up to 1); both 0 where no line moved. */
export function diffShares(additions: number, deletions: number): { add: number; del: number } {
  const all = additions + deletions;
  if (all <= 0) return { add: 0, del: 0 };
  const del = deletions === 0 ? 0 : additions === 0 ? 1 : Math.min(1 - LEAST, Math.max(LEAST, deletions / all));
  return { add: 1 - del, del };
}

/** The lines a file changes, added and removed. */
export const fileWeight = (f: Pick<PrFileSnapshot, "additions" | "deletions">): number => f.additions + f.deletions;

/** Files by the lines they change, most first; those that change none keep the forge's order at the end. */
export function byWeight(files: readonly PrFileSnapshot[]): PrFileSnapshot[] {
  return [...files].sort((a, b) => fileWeight(b) - fileWeight(a));
}

/** A path in two: its folders, and its name with the slash before it. Cut short, the folders go first, never the name. */
export function splitPath(path: string): [folders: string, name: string] {
  const at = path.replace(/\/+$/, "").lastIndexOf("/");
  return at > 0 ? [path.slice(0, at), path.slice(at)] : ["", path];
}

/** One place on the map: a file, or (`file` null) the small ones that share the last one, `more` of them. */
export interface PrCell {
  x: number;
  y: number;
  w: number;
  h: number;
  file: PrFileSnapshot | null;
  more: number;
}

/** What a place has room to say: its file's name whole, cut before its extension, or not at all; its lines under it. And how it is drawn so that no edge runs through them: `low` has room for one line, in its middle; `foot` stands its words at its foot, on what the file removes; `beside` lays what it adds and removes side by side, not one over the other. */
export interface PlaceWords {
  name: "whole" | "cut" | "none";
  lines: boolean;
  low: boolean;
  foot: boolean;
  beside: boolean;
}

/** The room between two places. */
const GAP = 3;
/** The least share of the map the files folded together take, in pixels, so their count can be read. */
const REST_LEAST = 2400;
/** The most files the map names. */
const NAMED_MOST = 5;
/** From this many on the map says enough: fewer are named only where these can't be read. */
const NAMED_ENOUGH = 3;
/** The room a place's words are drawn in: its padding either side, a letter's width in the code face at 12px, a line's height. */
const PAD = 16;
/** What a place keeps clear over its words and under them (pr-card.css `.fpr-place`). */
const RISE = 7;
const LETTER = 7.25;
const LINE = 16;
/** The lowest place a name is drawn in, and the lowest that holds its lines too. */
const NAME_TALL = LINE + 6;
const LINES_TALL = 2 * LINE + 2 * RISE;
/** The fewest letters of a name worth drawing before what cuts it short. */
const STEM_LEAST = 5;
/** The narrowest place the folded files' count is drawn in. */
const COUNT_WIDE = 36;

/** A file's name in two: what it is called, and its extension (`settlement_stream`, `.rs`). Cut short, only the first part gives way. */
export function nameParts(path: string): [stem: string, ext: string] {
  const name = path.split("/").pop() || path;
  const at = name.lastIndexOf(".");
  return at > 0 && name.length - at <= 8 ? [name.slice(0, at), name.slice(at)] : [name, ""];
}

/** A place as it is drawn: a hair short of the next one, flush with the map's own edges. */
export function placeRoom(c: Pick<PrCell, "x" | "y" | "w" | "h">, w: number, h: number): { w: number; h: number } {
  return { w: c.w - (c.x + c.w < w - 1 ? GAP : 0), h: c.h - (c.y + c.h < h - 1 ? GAP : 0) };
}

/**
 * What a place drawn `w` by `h` says of `file`, each on one line: never a name broken, nor one cut inside its extension,
 * nor the edge between what it adds and removes drawn through its words. They stand at its top; where the edge would
 * cross them, at its foot; where neither holds both lines, the name alone; in a place too low for that, side by side.
 */
export function placeWords(file: PrFileSnapshot, w: number, h: number): PlaceWords {
  const letters = Math.floor((w - PAD) / LETTER);
  const [stem, ext] = nameParts(file.path);
  const whole = [...stem].length + ext.length;
  const name = h < NAME_TALL ? "none" : whole <= letters ? "whole" : letters >= STEM_LEAST + 1 + ext.length ? "cut" : "none";
  const low = h < LINES_TALL;
  if (name === "none" || low) return { name, lines: false, low, foot: false, beside: low };
  const figures = [addedToken(file.additions), removedToken(file.deletions)].filter(Boolean).join(" ").length <= letters;
  /** Where what it adds ends; at either end of the place there is no edge. */
  const edge = h * diffShares(file.additions, file.deletions).add;
  const plain = edge <= 0 || edge >= h;
  for (const lines of figures ? [true, false] : [false]) {
    const tall = RISE + (lines ? 2 : 1) * LINE + 1;
    if (plain || edge >= tall) return { name, lines, low, foot: false, beside: false };
    if (h - edge >= tall) return { name, lines, low, foot: true, beside: false };
  }
  return { name, lines: false, low, foot: false, beside: true };
}

/** A file or the folded ones, as the map lays them out: `a` the pixels it takes. */
type Item = { file: PrFileSnapshot | null; more: number; a: number };
/** A way to lay items out: how many names it cuts, how far its places are from an easy shape, and the places. */
type Way = { cut: number; off: number; cells: PrCell[] };

/**
 * The best way to fill a box with items in their order: every split of them in two, side by side or one over the other,
 * down to one a place. Fewest names cut first, then the easiest shapes, the big ones counting most. Null where some
 * place could not say what it is.
 */
function layOut(items: readonly Item[], box: { x: number; y: number; w: number; h: number }, map: { w: number; h: number }): Way | null {
  const { x, y, w, h } = box;
  if (w < COUNT_WIDE || h < NAME_TALL) return null;
  if (items.length === 1) {
    const { file, more, a } = items[0]!;
    const room = placeRoom(box, map.w, map.h);
    const said = file ? placeWords(file, room.w, room.h).name : room.w >= COUNT_WIDE && room.h >= NAME_TALL ? "whole" : "none";
    if (said === "none") return null;
    return { cut: said === "cut" ? 1 : 0, off: Math.abs(Math.log(w / h / 1.4)) * (a / (map.w * map.h)), cells: [{ x, y, w, h, file, more }] };
  }
  const all = items.reduce((n, i) => n + i.a, 0);
  let best: Way | null = null;
  let first = 0;
  for (let at = 1; at < items.length; at++) {
    first += items[at - 1]!.a;
    const share = first / all;
    for (const beside of [true, false]) {
      const a = layOut(items.slice(0, at), beside ? { x, y, w: w * share, h } : { x, y, w, h: h * share }, map);
      if (!a || (best && a.cut > best.cut)) continue;
      const b = layOut(items.slice(at), beside ? { x: x + w * share, y, w: w * (1 - share), h } : { x, y: y + h * share, w, h: h * (1 - share) }, map);
      if (!b) continue;
      const cut = a.cut + b.cut;
      const off = a.off + b.off;
      if (!best || cut < best.cut || (cut === best.cut && off < best.off)) best = { cut, off, cells: [...a.cells, ...b.cells] };
    }
  }
  return best;
}

/**
 * The diff as a map `w` by `h`: each file a place whose area is its share of the lines changed, the heaviest first. It
 * names as many files as can be read whole on it; the others share one last place with whatever the snapshot leaves out
 * (`unlisted`). Where no way reads whole, a long name is cut short; where none reads at all, the heaviest file and the
 * rest stand as they fall. Empty where no line moved.
 */
export function diffMap(files: readonly PrFileSnapshot[], w: number, h: number, unlisted = 0): PrCell[] {
  const all = byWeight(files);
  const heavy = all.filter((f) => fileWeight(f) > 0);
  if (!heavy.length || w <= 0 || h <= 0) return [];
  const total = heavy.reduce((n, f) => n + fileWeight(f), 0);
  /** The heaviest `k` named and the rest folded, each as the pixels it takes: what is folded, however few its lines, takes a readable place. */
  const items = (k: number): Item[] => {
    const more = all.length - k + unlisted;
    const left = heavy.slice(k).reduce((n, f) => n + fileWeight(f), 0);
    const rest = more > 0 ? Math.max(left, (total * REST_LEAST) / (w * h)) : 0;
    const px = (w * h) / (total - left + rest);
    return [...heavy.slice(0, k).map((file) => ({ file, more: 0, a: fileWeight(file) * px })), ...(more > 0 ? [{ file: null, more, a: rest * px }] : [])];
  };
  let short: Way | null = null;
  for (let k = Math.min(heavy.length, NAMED_MOST); k > 0; k--) {
    const way = layOut(items(k), { x: 0, y: 0, w, h }, { w, h });
    if (!way) continue;
    if (!way.cut && (k >= NAMED_ENOUGH || !short)) return way.cells;
    if (!short || way.cut < short.cut) short = way;
  }
  if (short) return short.cells;
  let x = 0;
  return items(1).map(({ file, more, a }) => {
    const cell = { x, y: 0, w: a / h, h, file, more };
    x += cell.w;
    return cell;
  });
}

// ------------------------------------------------------------------------------------------------------- people

/** A person's two letters: the first of their name's first two parts (`dana-okafor` DO), else its first two (`ines` IN). */
export function initials(name: string): string {
  const parts = name.replace(/\[bot\]$/i, "").split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const of = (s: string, n: number) => [...s].slice(0, n).join("");
  return (parts.length > 1 ? of(parts[0]!, 1) + of(parts[1]!, 1) : of(parts[0] ?? "?", 2)).toUpperCase();
}

/** The app's people hues that are not a state's own here (its greens, reds and blues are the checks' and the verdicts'). */
const HUES = [6, 8, 1, 9, 5] as const;

/**
 * The hue of each person on one pull request among the app's (`--u0`..`--u9`): their own (FNV-1a of their name), or the
 * next free one where someone before them on it has that already, so no two side by side look alike while hues last.
 * `names` in the order they are drawn, its author first.
 */
export function peopleHues(names: readonly string[]): ReadonlyMap<string, number> {
  const out = new Map<string, number>();
  for (const name of names) {
    if (out.has(name)) continue;
    let h = 0x811c9dc5;
    for (const c of name.toLowerCase()) h = Math.imul(h ^ c.codePointAt(0)!, 0x01000193) >>> 0;
    let at = ((h ^ (h >>> 15)) >>> 0) % HUES.length;
    const taken = new Set(out.values());
    if (taken.size < HUES.length) while (taken.has(HUES[at]!)) at = (at + 1) % HUES.length;
    out.set(name, HUES[at]!);
  }
  return out;
}

/** Everyone on a pull request, its author first. */
export const peopleOn = (s: PullRequestSnapshotV1): string[] => [...(s.author ? [s.author] : []), ...s.reviews.map((r) => r.author)];
