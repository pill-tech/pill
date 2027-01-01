// A text file edited in the page (Markdown, code, plain text, and a CSV/TSV's own lines): how the file wrote its line
// ends and whether it began with a byte-order mark (both kept on save), whether its bytes are UTF-8 at all (only then
// is it edited and written back as UTF-8), an undo history kept as small changes rather than whole copies, and Tab's
// indent of the lines chosen. Pure, no page: the tests load it as is.

import { encodingOf } from "../../files/textEncoding";

export { encodingOf };

export type Eol = "\n" | "\r\n" | "\r";

/** How a text file is laid out on disk, beyond its words: kept so a save changes only what was edited. */
export interface TextLayout {
  /** It began with a UTF-8 byte-order mark. */
  bom: boolean;
  /** Its line end: its first one (a file with none is `\n`), the one a line typed in it is written with. */
  eol: Eol;
  /** Its last line ended with a line end. */
  trailing: boolean;
}

/** A text's layout: its byte-order mark, its first line end, and whether it ends with one. */
export function textLayoutOf(text: string): TextLayout {
  const bom = text.charCodeAt(0) === 0xfeff;
  const nl = text.indexOf("\n");
  const cr = text.indexOf("\r");
  let eol: Eol = "\n";
  if (cr !== -1 && (nl === -1 || cr < nl)) eol = text[cr + 1] === "\n" ? "\r\n" : "\r";
  const last = text[text.length - 1];
  return { bom, eol, trailing: last === "\n" || last === "\r" };
}

/** Every line end as `\n`, as a text field holds it (a browser's `<textarea>` gives `\n` whatever it was given). */
export const lfOnly = (text: string): string => (text.includes("\r") ? text.replace(/\r\n?/g, "\n") : text);

/** A text with `\n` line ends written with `eol`, a byte-order mark first when the file had one. */
export function withLayout(text: string, layout: Pick<TextLayout, "bom" | "eol">): string {
  const body = layout.eol === "\n" ? text : text.replace(/\n/g, layout.eol);
  return layout.bom ? `\ufeff${body}` : body;
}

/**
 * `lf` (a text with `\n` line ends, edited from `raw`) written with `raw`'s own line ends wherever it was not edited:
 * a file (or a cell) that mixes `\r\n`, `\n` and `\r` keeps each untouched one, and only the line ends in the part
 * edited are written as `eol`. With nothing edited, `raw` itself. No byte-order mark here: `raw` has none.
 * A `raw` with no `\r` left (its last CRLF taken out by an earlier save) still keeps its `\n`s: only an `\n` file
 * skips the splice. Where a lone `\r` would fuse with an `\n` next to the edit into one `\r\n` (a line lost or
 * gained), the whole text is written with `eol` instead, so what is saved always reads back as `lf`.
 */
export function keepLineEnds(raw: string, lf: string, eol: Eol): string {
  if (eol === "\n" && !raw.includes("\r")) return lf;
  const was = lfOnly(raw);
  if (was === lf) return raw;
  const c = changeOf(was, lf);
  const tail = was.length - c.at - c.removed.length;
  // Where the edit's two ends fall in `raw`: a `\r\n` is one `\n` in `lf`, so an end never falls inside one.
  let start = 0;
  for (let k = 0; k < c.at; k++) start += raw[start] === "\r" && raw[start + 1] === "\n" ? 2 : 1;
  let end = raw.length;
  for (let k = 0; k < tail; k++) end -= raw[end - 1] === "\n" && raw[end - 2] === "\r" ? 2 : 1;
  const mid = eol === "\n" ? c.inserted : c.inserted.replace(/\n/g, eol);
  const out = raw.slice(0, start) + mid + raw.slice(end);
  return lfOnly(out) === lf ? out : eol === "\n" ? lf : lf.replace(/\n/g, eol);
}

/** A text as the UTF-8 bytes a save stores. */
export const utf8Bytes = (text: string): Uint8Array => new TextEncoder().encode(text);

/** Bytes as text, in the encoding their byte-order mark names (the mark taken off by the decoder, whichever it is). */
export const decodeText = (bytes: Uint8Array): string => new TextDecoder(encodingOf(bytes), { fatal: false }).decode(bytes);

/** Whether bytes are UTF-8 (a byte-order mark allowed): only such a file is edited and written back. */
export function isUtf8(bytes: Uint8Array): boolean {
  if (encodingOf(bytes) !== "utf-8") return false;
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    return true;
  } catch {
    return false;
  }
}

// ------------------------------------------------------------------------------------------------ undo history

/** A choice of text: its start and end (UTF-16 offsets). */
export type Sel = readonly [number, number];

/** One change: at `at`, `removed` gave way to `inserted`; the choice before and after it. */
interface Change {
  at: number;
  removed: string;
  inserted: string;
  before: Sel;
  after: Sel;
  time: number;
}

/** The smallest change from `prev` to `next`: their common start and end kept out. */
export function changeOf(prev: string, next: string): { at: number; removed: string; inserted: string } {
  let a = 0;
  const most = Math.min(prev.length, next.length);
  while (a < most && prev.charCodeAt(a) === next.charCodeAt(a)) a++;
  let b = 0;
  while (b < most - a && prev.charCodeAt(prev.length - 1 - b) === next.charCodeAt(next.length - 1 - b)) b++;
  return { at: a, removed: prev.slice(a, prev.length - b), inserted: next.slice(a, next.length - b) };
}

/** Typing within this long of the last change, at its end, is the same undo step. */
export const TYPING_MS = 1000;
/** At most this many steps are kept. */
export const HISTORY_MOST = 500;

/**
 * A text field's own undo: each change kept as what it removed and inserted (never a whole copy of a large file),
 * typing at the same place within `TYPING_MS` merged into one step, and a new change dropping what was undone.
 */
export class TextHistory {
  private done: Change[] = [];
  private undone: Change[] = [];

  get canUndo(): boolean {
    return this.done.length > 0;
  }
  get canRedo(): boolean {
    return this.undone.length > 0;
  }

  /** `prev` became `next` (the choice `before`, then `after`), at `now` ms; the change, null when there was none. */
  record(prev: string, next: string, before: Sel, after: Sel, now: number): { at: number; removed: string; inserted: string } | null {
    if (prev === next) return null;
    const c = changeOf(prev, next);
    this.undone = [];
    const last = this.done[this.done.length - 1];
    // Typing on (or deleting back) where the last step left off, soon after it and on one line: the same step.
    if (
      last &&
      now - last.time < TYPING_MS &&
      !c.inserted.includes("\n") &&
      !last.inserted.includes("\n") &&
      ((c.removed === "" && last.removed === "" && c.at === last.at + last.inserted.length) ||
        (c.inserted === "" && last.inserted === "" && c.at + c.removed.length === last.at))
    ) {
      if (c.removed === "") last.inserted += c.inserted;
      else {
        last.removed = c.removed + last.removed;
        last.at = c.at;
      }
      last.after = after;
      last.time = now;
      return c;
    }
    this.done.push({ ...c, before, after, time: now });
    if (this.done.length > HISTORY_MOST) this.done.shift();
    return c;
  }

  /** The text before the last step, and the choice it had; null with nothing to undo. */
  undo(current: string): { text: string; sel: Sel } | null {
    const c = this.done.pop();
    if (!c) return null;
    this.undone.push(c);
    return { text: current.slice(0, c.at) + c.removed + current.slice(c.at + c.inserted.length), sel: c.before };
  }

  /** The text with the last undone step again; null with nothing to redo. */
  redo(current: string): { text: string; sel: Sel } | null {
    const c = this.undone.pop();
    if (!c) return null;
    this.done.push({ ...c, time: 0 });
    return { text: current.slice(0, c.at) + c.inserted + current.slice(c.at + c.removed.length), sel: c.after };
  }

  clear(): void {
    this.done = [];
    this.undone = [];
  }
}

// ------------------------------------------------------------------------------------------------ line numbers

/** How long the line numbers `1\n2\n…\nn` are: so many digits, and a line end between each two. */
export function numbersLength(n: number): number {
  let len = n - 1;
  for (let from = 1, digits = 1; from <= n; from *= 10, digits++) len += (Math.min(n, from * 10 - 1) - from + 1) * digits;
  return len;
}

/**
 * The line numbers of a text, one per line, kept from one count to the next: lines added are numbered on, lines taken
 * out are cut off the end. Never written out whole again as a long file's line count changes (a 4 MiB file has some
 * 100,000 of them).
 */
export function lineNumbers(): (n: number) => string {
  let s = "1";
  let shown = 1;
  return (n) => {
    n = Math.max(1, n);
    if (n > shown) {
      const more: string[] = [];
      for (let i = shown + 1; i <= n; i++) more.push(`\n${i}`);
      s += more.join("");
    } else if (n < shown) s = s.slice(0, numbersLength(n));
    shown = n;
    return s;
  };
}

/** How many line ends a text holds. */
export const endsIn = (text: string): number => {
  let n = 0;
  for (let i = text.indexOf("\n"); i !== -1; i = text.indexOf("\n", i + 1)) n++;
  return n;
};

// ------------------------------------------------------------------------------------------------ indent

export const INDENT = "  ";

/**
 * Tab in an editor: with nothing chosen across lines, `INDENT` typed at the caret (in place of what is chosen); with
 * a choice across lines, each line it touches indented. Shift+Tab takes up to one indent (or a tab) off each line
 * touched. The text and the choice after.
 */
export function indentText(text: string, start: number, end: number, outdent: boolean): { text: string; start: number; end: number } {
  const lineStart = text.lastIndexOf("\n", start - 1) + 1;
  const multi = text.slice(start, end).includes("\n");
  if (!outdent && !multi) return { text: text.slice(0, start) + INDENT + text.slice(end), start: start + INDENT.length, end: start + INDENT.length };
  // The lines touched: from the first one's start to the end of the last (a choice ending at a line's very start leaves
  // that line alone).
  const lastEnd = end > start && text[end - 1] === "\n" ? end - 1 : end;
  const blockEnd = (() => {
    const nl = text.indexOf("\n", lastEnd);
    return nl === -1 ? text.length : nl;
  })();
  const lines = text.slice(lineStart, blockEnd).split("\n");
  let firstShift = 0;
  let total = 0;
  const out = lines.map((l, i) => {
    let next: string;
    if (!outdent) next = INDENT + l;
    else if (l.startsWith("\t")) next = l.slice(1);
    else next = l.replace(new RegExp(`^ {1,${INDENT.length}}`), "");
    const d = next.length - l.length;
    if (i === 0) firstShift = d;
    total += d;
    return next;
  });
  const joined = out.join("\n");
  const nextText = text.slice(0, lineStart) + joined + text.slice(blockEnd);
  const s = Math.max(lineStart, start + firstShift);
  return { text: nextText, start: s, end: Math.max(s, end + total) };
}
