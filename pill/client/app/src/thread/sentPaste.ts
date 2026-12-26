// A long paste as a sent message carries it: its words where its chip stood, a mark on the line before and after them
// (`<!-- pill:paste:<id> -->` … `<!-- /pill:paste:<id> -->`, a blank line around the whole), so an agent reads the words in
// place and the app draws the chip again, on any device, with nothing asked of the hub. `join` says which side of the chip
// ran on on its line: `both`, `before` (words before it), `after`, or, left out, neither.
//
// What stands between the marks is the paste's alone. Everything that reads a message (its brief, quotes, code, cards,
// chips, ids) reads it with its pastes hidden (`hidePastes`), so nothing pasted is ever taken for the message's own.
// Only a message that may carry the app's inline pointers (`mayCarryInline`) is read for pastes: anywhere else the marks
// are its sender's words. The hub reads the same marks the same way (`sent_pastes` in `pill_proto::attach`). Pure.

export type PasteKind = "Log" | "JSON" | "Code" | "Markdown" | "Text";

/** Line ends as one kind: `\r\n` and a lone `\r` made `\n`. */
export const normalizeLines = (text: string): string => text.replace(/\r\n?/g, "\n");

/** How many lines the words hold: a last line end with nothing after it opens no line of its own. */
export function lineCount(text: string): number {
  const t = normalizeLines(text);
  if (!t) return 0;
  const n = t.split("\n").length;
  return t.endsWith("\n") ? n - 1 : n;
}

const LOG_LINE = /^\s*(?:\[?\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}|\[?\d{2}:\d{2}:\d{2}|\[?(?:TRACE|DEBUG|INFO|WARN|WARNING|ERROR|FATAL|ERR)\b|(?:\w+\s+)?\d+\s+\d{2}:\d{2}:\d{2}|at\s+[\w$.<>]+\s*\(|Traceback \(most recent|\s*File "[^"]+", line \d+)/i;
const CODE_LINE = /^\s*(?:import\s|export\s|from\s+\S+\s+import\s|def\s+\w+|class\s+\w+|function\b|const\s+\w+|let\s+\w+|var\s+\w+|fn\s+\w+|pub\s|use\s+\w|package\s+\w|func\s+\w|#include|return\b|if\s*\(|for\s*\(|while\s*\(|}\s*$|{\s*$|\/\/|\/\*|\*\s|#!\/)/;
const MD_LINE = /^\s*(?:#{1,6}\s+\S|[-*+]\s+\S|\d+\.\s+\S|>\s|```|\|.*\|\s*$|!\[|\[[^\]]+\]\([^)]+\))/;

/**
 * What kind of words a paste is, by its look alone: JSON that parses, a log (most lines a timestamp, a level or a
 * stack frame), code, Markdown, else words. A short token for its chip, never a sentence.
 */
export function detectPasteKind(text: string): PasteKind {
  const t = normalizeLines(text).trim();
  if (!t) return "Text";
  if (/^[[{]/.test(t)) {
    try {
      JSON.parse(t);
      return "JSON";
    } catch {
      /* not JSON: read on */
    }
  }
  const lines = t.split("\n").filter((l) => l.trim());
  const share = (re: RegExp) => lines.filter((l) => re.test(l)).length / Math.max(1, lines.length);
  if (/^```/.test(t)) return "Code";
  if (share(LOG_LINE) >= 0.4) return "Log";
  if (share(CODE_LINE) >= 0.3) return "Code";
  if (share(MD_LINE) >= 0.2) return "Markdown";
  return "Text";
}

/** Bytes as read at a glance: `812 B`, `4.2 KB`, `1.3 MB`. */
export function sizeWord(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** A paste's facts for its chip: `84 lines, 4.2 KB`. */
export function pasteMetrics(text: string): string {
  const n = lineCount(text);
  return `${n} ${n === 1 ? "line" : "lines"}, ${sizeWord(new TextEncoder().encode(text).length)}`;
}

/** The first line with words in it, cut to `most` characters: what a chip is known by. */
export function pastePreview(text: string, most = 80): string {
  const line = normalizeLines(text).split("\n").find((l) => l.trim())?.trim() ?? "";
  return line.length > most ? `${line.slice(0, most - 1).trimEnd()}…` : line;
}

/** What a paste's chip is called: its kind and its lines (`Log, 84 lines`). */
export function pasteLabel(text: string): string {
  const n = lineCount(text);
  return `${detectPasteKind(text)}, ${n} ${n === 1 ? "line" : "lines"}`;
}

/** The icon of each kind of paste. */
export const PASTE_KIND_ICON: Readonly<Record<PasteKind, string>> = { Log: "i-term", JSON: "i-code", Code: "i-code", Markdown: "i-doc", Text: "i-doc" };

/** A paste in a sent message: its words exactly as pasted, and where it stands, its marks included (`[start, end)`). */
export interface SentPaste {
  id: string;
  text: string;
  /** Whether words ran on into it on its line, and on from it. */
  before: boolean;
  after: boolean;
  start: number;
  end: number;
}

const OPEN = "<!-- pill:paste:";
const CLOSE = "<!-- /pill:paste:";
const OPEN_LINE = /^<!-- pill:paste:(sp_[A-Za-z0-9]+)(?: join=(both|before|after))? -->$/;
const CLOSE_LINE = /\n<!-- \/pill:paste:(sp_[A-Za-z0-9]+) -->(?=\n|$)/g;
const FENCE = /^ {0,3}(`{3,}|~{3,})/;

/** The messages last read: each is read for its pastes by everything that draws it. */
const read = new Map<string, readonly SentPaste[]>();
const READ_KEPT = 24;
const NONE: readonly SentPaste[] = [];
/** Lets go of the messages last read (this device signed out: `smartPaste.ts`). */
export const forgetSentPastes = (): void => read.clear();

/**
 * The pastes in a sent message, in order: an opening mark on a line of its own after a blank line (or first), outside a
 * fenced block, to the closing mark of the same id. One with no such close is words. One pass, whatever is in it.
 */
export function sentPastes(text: string): readonly SentPaste[] {
  if (!text.includes(OPEN)) return NONE;
  const had = read.get(text);
  if (had) return had;
  const out = scan(text);
  read.set(text, out);
  if (read.size > READ_KEPT) read.delete(read.keys().next().value!);
  return out;
}

function scan(text: string): SentPaste[] {
  // Where each id is closed, in order: looked up as an opening is met, never searched for from there.
  const closes = new Map<string, { at: number[]; next: number }>();
  for (const m of text.matchAll(CLOSE_LINE)) {
    const c = closes.get(m[1]!);
    if (c) c.at.push(m.index);
    else closes.set(m[1]!, { at: [m.index], next: 0 });
  }
  const out: SentPaste[] = [];
  if (!closes.size) return out;
  let fence = "";
  let blank = true;
  let at = 0;
  while (at < text.length) {
    const nl = text.indexOf("\n", at);
    const eol = nl < 0 ? text.length : nl;
    const line = text.slice(at, eol);
    if (fence) {
      // Closed as `codeSpans` closes one: the same fence or longer, and nothing else.
      const t = line.trim();
      if (t.startsWith(fence) && /^[`~]+$/.test(t)) fence = "";
    } else {
      const open = blank ? OPEN_LINE.exec(line) : null;
      const c = open ? closes.get(open[1]!) : undefined;
      if (open && c) {
        while (c.next < c.at.length && c.at[c.next]! <= eol) c.next++;
        const close = c.at[c.next];
        if (close !== undefined) {
          const id = open[1]!;
          const end = close + 1 + CLOSE.length + id.length + " -->".length;
          const join = open[2];
          out.push({ id, text: text.slice(eol + 1, close), before: join === "both" || join === "before", after: join === "both" || join === "after", start: at, end });
          at = end + 1;
          blank = false;
          continue;
        }
      }
      fence = FENCE.exec(line)?.[1] ?? "";
    }
    blank = !line.trim();
    at = eol + 1;
  }
  return out;
}

/** Stands for a paste while the words around it are read (private use: nothing in Markdown or the app's tokens). */
const HIDDEN = "\uE003";

/** A message with each paste, its marks included, hidden: the same length, so a place found in it is one in the message. */
export function hidePastes(text: string): string {
  const pastes = sentPastes(text);
  if (!pastes.length) return text;
  let out = "";
  let at = 0;
  for (const p of pastes) {
    out += text.slice(at, p.start) + HIDDEN.repeat(p.end - p.start);
    at = p.end;
  }
  return out + text.slice(at);
}

/**
 * A message as it was written: its words and its pastes in order, the words spaced from each paste as they were in the
 * composer (what `writePastes` put between them taken back off).
 */
export function pasteParts(text: string): Array<string | SentPaste> {
  const pastes = sentPastes(text);
  if (!pastes.length) return [text];
  const out: Array<string | SentPaste> = [];
  let at = 0;
  const words = (to: number, prev: SentPaste | undefined, next: SentPaste | undefined) => {
    let s = text.slice(at, to);
    if (prev) s = s.replace(prev.after ? /^\n{1,2}/ : /^\n/, "");
    if (next) s = s.replace(next.before ? /\n{1,2}$/ : /\n$/, "");
    if (s) out.push(s);
  };
  pastes.forEach((p, i) => {
    words(p.start, pastes[i - 1], p);
    out.push(p);
    at = p.end;
  });
  words(text.length, pastes[pastes.length - 1], undefined);
  return out;
}

/** A paste to write into a message. */
export type PasteWords = Pick<SentPaste, "id" | "text">;

/**
 * A message from its words and its pastes, by turns (`words[i]` stands before `pastes[i]`, one more after the last;
 * `pasteParts` reads it back). Each paste goes between its marks with a blank line on either side: the spaces and line
 * breaks typed next to it stay, with the line breaks they lack for that added. A paste whose words hold its own closing
 * mark goes under an id from `fresh`, so none ever ends early.
 */
export function writePastes(words: readonly string[], pastes: readonly PasteWords[], fresh: () => string): string {
  const last = pastes.length;
  // Blank words that open or end the message are none.
  const said = words.map((s, i) => ((i === 0 || i === last) && !s.trim() ? "" : s));
  /** Whether the words before (after) paste `i` run into it (on from it) on its line. */
  const into = (i: number) => (i > 0 || !!said[0]) && !/\n[^\S\n]*$/.test(said[i]!);
  const on = (i: number) => (i + 1 < last || !!said[last]) && !/^[^\S\n]*\n/.test(said[i + 1]!);
  let out = "";
  said.forEach((s, i) => {
    if (i > 0 && (i < last || s)) out += on(i - 1) ? "\n\n" : "\n";
    if (i === last) return void (out += s);
    const before = into(i);
    // On a line of its own, spaces before it would keep the line above from being blank.
    if (i > 0 || s) out += before ? `${s}\n\n` : `${s.replace(/[^\S\n]+$/, "")}\n`;
    const { text, id } = markable(pastes[i]!, fresh);
    const after = on(i);
    out += `${OPEN}${id}${before && after ? " join=both" : before ? " join=before" : after ? " join=after" : ""} -->\n${text}\n${CLOSE}${id} -->`;
  });
  return out;
}

/** A paste's words, line ends as one kind, under an id whose closing mark they do not hold, in any case. */
function markable(p: PasteWords, fresh: () => string): PasteWords {
  const text = normalizeLines(p.text);
  const low = text.toLowerCase();
  let id = p.id;
  while (low.includes(`${CLOSE}${id}`.toLowerCase())) id = fresh();
  return { id, text };
}

/** A message with each paste said by its name where it stands (`Log, 84 lines`): a line's worth, never its words. */
export function pastesAsLabels(text: string): string {
  if (!sentPastes(text).length) return text;
  return pasteParts(text).map((p) => (typeof p === "string" ? p : pasteLabel(p.text))).join("");
}

/**
 * A message's words with its pastes' in place, a blank line around each, and no mark: what Copy takes and an edit's field
 * opens with.
 */
export function stripSentPasteMarkers(text: string): string {
  if (!sentPastes(text).length) return text;
  return pasteParts(text)
    .map((p, i) => {
      if (typeof p !== "string") return p.text.replace(/^\n+/, "").trimEnd();
      // Its first line's indent is its own only where it began the line.
      const s = i ? p.replace(/^(?:[^\S\n]*\n)+/, "") : p;
      return (i && s === p ? s.trimStart() : s).trimEnd();
    })
    .filter((s) => s.trim())
    .join("\n\n");
}

/**
 * A message as the composer writes it, each paste its chip's token again (`[[pill:paste:<id>]]`), and the pastes those
 * name, for the composer to hold (`smartPaste.ts`'s `holdSentPastes`). Two pastes under one id with other words (a message
 * recalled, changed and sent again) come apart: `named`, what each id stands for already in the messages read together.
 */
export function sentPastesAsTokens(text: string, named: Map<string, string> = new Map()): { text: string; pastes: PasteWords[] } {
  const pastes: PasteWords[] = [];
  if (!sentPastes(text).length) return { text, pastes };
  const words = pasteParts(text)
    .map((p) => {
      if (typeof p === "string") return p;
      let id = p.id;
      for (let n = 2; (named.get(id) ?? p.text) !== p.text; n++) id = `${p.id}v${n}`;
      named.set(id, p.text);
      if (!pastes.some((x) => x.id === id)) pastes.push({ id, text: p.text });
      return `[[pill:paste:${id}]]`;
    })
    .join("");
  return { text: words, pastes };
}

/**
 * An edit's words (`stripSentPasteMarkers` of `sent`, changed) with each of its pastes marked again where its words still
 * stand whole, apart from the rest, in their order: a paste the edit left alone keeps its chip, one it changed is words.
 */
export function remarkPastes(edited: string, sent: string, fresh: () => string): string {
  const words: string[] = [];
  const pastes: PasteWords[] = [];
  let at = 0;
  let after = false;
  /** Whether `body` found at `i` stands apart there: an empty line, or nothing, on either side. A line put right under it,
   *  indented or not, is part of what the paste was changed to. */
  const apart = (i: number, body: string) => {
    const end = i + body.length;
    const ends = end === edited.length || edited.startsWith("\n\n", end) || (end === edited.length - 1 && edited[end] === "\n");
    return ends && (i === 0 || edited.startsWith("\n\n", i - 2));
  };
  for (const p of sentPastes(sent)) {
    const body = p.text.replace(/^\n+/, "").trimEnd();
    if (!body) continue;
    let found = edited.indexOf(body, at);
    while (found >= 0 && !apart(found, body)) found = edited.indexOf(body, found + 1);
    if (found < 0) continue;
    words.push(seam(edited.slice(at, found), pastes.length ? after : null, p.before));
    pastes.push({ id: p.id, text: p.text });
    at = found + body.length;
    after = p.after;
  }
  if (!pastes.length) return edited;
  words.push(seam(edited.slice(at), after, null));
  const out = writePastes(words, pastes, fresh);
  return sentPastes(out).length === pastes.length ? out : edited;
}

/** An edit's words next to its marked pastes, spaced as the sent message had them: on the paste's line, or not (null: no paste on that side). */
function seam(s: string, after: boolean | null, before: boolean | null): string {
  const words = s.replace(/^(?:[^\S\n]*\n)+/, "").trimEnd();
  if (!words) return after && before ? " " : "\n";
  return `${after === null ? "" : after ? " " : "\n"}${words}${before === null ? "" : before ? " " : "\n"}`;
}
