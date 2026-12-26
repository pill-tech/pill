// How tall a turn not drawn yet is likely to be, from what it holds and how wide the pane is: no page read for it. The
// long thread's list (virtual.ts) stands each turn not measured yet by it, so the spacer above the turns drawn is near
// what they come to once drawn, and scrolling up through a long thread draws them with little to take up. Erring a
// little tall: what the spacer is short of is taken from it, what it has over is given back once the scroll rests.

import { fontPx, linePx } from "../appearance/typeScale";
import { metrics } from "../appearance/metrics";
import { mayCarryInline } from "../attach/format";
import type { Block, Turn } from "./blocks";
import { pastesAsLabels } from "./sentPaste";

/** Between two blocks of a reply (board 9a `.ag` gap). */
const GAP = 12;
/**
 * Reading words: a line's height, and the width of a character on average (px; `--t-read`, 14/22 to 15/24), at the
 * member's reading size.
 */
const LINE = 23;
const CHAR = 7.4;
/**
 * Code, output: a line's height, and the width of its every character (px; `--t-code`, 13/20, in the mono face). A long
 * line scrolls sideways, or goes on below where the member has long lines wrap (`metrics().wrap`).
 */
const CODE_LINE = 20;
const CODE_CHAR = 7.8;
/** A row of the interface's own (a folded run of work, a line of a system turn), at the member's text size. */
const scaled = (px: number): number => px * (linePx(20, metrics().text) / 20);
const lineNow = (): number => LINE * (linePx(24, metrics().read) / 24);
const charNow = (): number => CHAR * (fontPx(15, metrics().read) / 15);
const codeLineNow = (): number => CODE_LINE * (linePx(20, metrics().mono) / 20);
const codeCharNow = (): number => CODE_CHAR * (fontPx(13, metrics().mono) / 13);
/** A block's padding, over and under its lines and at their two ends. */
const CODE_PAD = 24;
/** The pane's padding and scrollbar beside the turns (px), and its width before it is laid out. */
const PANE_PAD = 24;
const WIDTH = 720;
/** A message's bubble: its padding. How wide it may be goes with the reading width (`metrics().bubble`). */
const ME_PAD_X = 32;
const ME_PAD_Y = 24;
/** A file sent with a message, as its chip or picture is drawn. */
const FILE = 64;
/** Erring tall, by this share. */
const OVER = 1.08;
/** The widths a turn is worked out for, in steps this wide (px). */
const STEP = 16;
/** Words past this many characters are taken as they average so far: a huge reply is not read through for a guess. */
const READ_MAX = 40_000;

/** How tall `text` is drawn as markdown `width` wide (px). */
export function textHeight(text: string, width: number): number {
  const [line, codeLine] = [lineNow(), codeLineNow()];
  const cols = Math.max(16, Math.floor(Math.max(1, width) / charNow()));
  const codeCols = metrics().wrap ? Math.max(8, Math.floor((width - CODE_PAD) / codeCharNow())) : Infinity;
  const cut = text.length > READ_MAX ? text.slice(0, READ_MAX) : text;
  let h = 0;
  let code = false;
  let gap = false;
  for (const raw of cut.split("\n")) {
    const words = raw.trimEnd();
    if (/^\s*(```|~~~)/.test(words)) {
      // A fence: its padding and the gap before it once, on the way in.
      if (!code) h += CODE_PAD + (h > 0 ? GAP : 0);
      code = !code;
      gap = false;
      continue;
    }
    if (code) {
      h += Math.max(1, Math.ceil(words.length / codeCols)) * codeLine;
      continue;
    }
    if (words.trim() === "") {
      gap = h > 0;
      continue;
    }
    if (gap) h += GAP;
    gap = false;
    if (/^\s*#{1,6}\s/.test(words)) h += (30 / LINE) * line;
    else if (/^\s*\|/.test(words)) h += /^\s*\|[\s:|-]+\|?\s*$/.test(words) ? 0 : 36 - LINE + line;
    else h += Math.max(1, Math.ceil(words.length / cols)) * line;
  }
  if (text.length > cut.length && cut.length > 0) h *= text.length / cut.length;
  return Math.max(line, h);
}

/** How tall one block of a reply is drawn `width` wide (px). */
function blockHeight(b: Block, width: number): number {
  switch (b.kind) {
    case "text":
      return textHeight(b.text, width);
    case "work":
      // A run of work folds into one row; opened, a row an item.
      return scaled(b.open ? 36 + Math.min(b.items.length, 40) * 28 : 36);
    case "agent":
      return scaled(104);
    case "ask":
      return scaled(180);
    case "changes":
      return scaled(76);
    case "note":
    case "compaction":
      return scaled(36);
    case "helper":
      return scaled(56);
    case "background":
    case "discussion":
      return scaled(30);
    case "integration_suggest":
    case "integration_request":
      return scaled(160);
    default:
      // A question between threads, its answer, a second opinion: a card.
      return scaled(140);
  }
}

/** How tall `turn` is likely to be drawn in a pane `width` wide, with what one turn adds to the list (px). */
export function turnHeight(turn: Turn, width: number): number {
  const w = Math.max(200, (width > 0 ? width : WIDTH) - PANE_PAD);
  let h: number;
  switch (turn.kind) {
    case "me": {
      const inner = Math.min(metrics().bubble.most, w * metrics().bubble.share) - ME_PAD_X;
      // A long paste is drawn as its chip where it may be one, never by its lines.
      const words = mayCarryInline(turn) ? pastesAsLabels(turn.text) : turn.text;
      const text = words.trim() ? textHeight(words, inner) : 0;
      const files = Math.min(turn.files?.length ?? 0, 6) * FILE;
      h = text || files ? text + files + ME_PAD_Y : 0;
      break;
    }
    case "sys":
    case "agent":
      h = 36;
      break;
    case "divider":
      h = 44;
      break;
    case "ag": {
      // Its line above (who answered, when), then its blocks a gap apart.
      h = 24;
      for (const b of turn.blocks) h += GAP + blockHeight(b, w);
      break;
    }
    default:
      h = 60;
  }
  return Math.round(h * OVER) + metrics().gap;
}

/** What a turn holds, as far as its height goes: the same turn drawn the same way is not guessed again. */
function shape(turn: Turn): string {
  switch (turn.kind) {
    case "me":
      return `me:${turn.text.length}:${turn.files?.length ?? 0}`;
    case "ag": {
      let s = `ag:${turn.blocks.length}`;
      for (const b of turn.blocks) s += b.kind === "text" ? `:t${b.text.length}` : b.kind === "work" ? `:w${b.open ? b.items.length : 0}` : `:${b.kind[0]}`;
      return s;
    }
    default:
      return turn.kind;
  }
}

/**
 * `turnHeight`, kept by turn and width: a thread's turns are made anew as each piece streams in, and the guesses for the
 * thousands above the screen are not worked out again for it.
 */
export function turnEstimator(): (turn: Turn, width: number) => number {
  const known = new Map<string, { shape: string; width: number; at: number; h: number }>();
  return (turn, at) => {
    // In steps of 16px (as the list asks, virtual.ts `estimateWidth`): a pane resized a pixel at a time works out no turn
    // again until it crossed one.
    const width = at > 0 ? Math.max(STEP, Math.round(at / STEP) * STEP) : at;
    const s = shape(turn);
    const was = known.get(turn.key);
    // Worked out at another size or width of the page: worked out again.
    const { revision } = metrics();
    if (was && was.width === width && was.at === revision && was.shape === s) return was.h;
    const h = turnHeight(turn, width);
    known.set(turn.key, { shape: s, width, at: revision, h });
    return h;
  };
}
