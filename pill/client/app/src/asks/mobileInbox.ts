// The phone's Inbox (`MobileInbox.tsx`), its pure rules: which of its two tabs (Asks, Notices) a look lands on and
// keeps, what each tab counts, a notice's words as a row's title and preview (no markdown wall in a list), and the
// short time a row's meta line ends with. No page, no model: the tests run these as they are.

import { BLOCK_TAGS as WORD_BLOCK_TAGS, plainMarkdownLine } from "../kit/plainMarkdown";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";
import { joinFacts } from "../i18n/join";

export type InboxTab = "asks" | "notices";

/** The scope a tab is kept for: a project's own Inbox, or Home's (every project). */
export const tabScope = (where: string | null | undefined): string => where || "__all";

// The tab picked in each scope, kept while the app runs: back from an ask or a notice, the Inbox is on the tab it was.
const picked = new Map<string, InboxTab>();

/** The member picks a tab: kept for this scope. */
export function chooseTab(where: string | null | undefined, tab: InboxTab): void {
  picked.set(tabScope(where), tab);
}

/** What the member picked in this scope, if they did. */
export const pickedTab = (where: string | null | undefined): InboxTab | null => picked.get(tabScope(where)) ?? null;

/** Forgets every pick (tests; a member signing out). */
export function forgetTabs(): void {
  picked.clear();
}

/**
 * The tab a look lands on: the member's own pick in this scope, else Asks; but Notices when no ask waits and a notice
 * does, so an empty tab never greets them while something else is there.
 */
export function landingTab(where: string | null | undefined, asks: number, notices: number): InboxTab {
  const own = pickedTab(where);
  if (own) return own;
  return asks === 0 && notices > 0 ? "notices" : "asks";
}

/**
 * How long an Inbox that has loaded with nothing in its scope waits before it is counted empty. The device's copy can
 * say the notices have loaded a beat before one just posted (before the Inbox opened) comes in: counted at once, the
 * phone's Inbox would land on an empty Asks and stay there while that notice lands on Notices a few ms later.
 */
export const EMPTY_SETTLE_MS = 600;

/**
 * Whether the Inbox's notices are counted, for the tab a look lands on: the list and its first page in, and the
 * threads they are filed by (`noticeThreadOf`: a notice that names no project takes that thread's). Some in scope count at
 * once; none counts only once the Inbox has been loaded and empty for `EMPTY_SETTLE_MS` (`settled`).
 */
export function noticesCounted(i: { listed: boolean; postersIn: boolean; inScope: number; settled: boolean }): boolean {
  if (!i.listed || !i.postersIn) return false;
  return i.inScope > 0 || i.settled;
}

/**
 * Each tab's count. Asks: the open asks (never one from a channel) and the open access requests, the Dock's own count
 * (`shell/inbox.ts`, `inboxCounts`). Notices: the notices still listed. No combined count is drawn anywhere.
 */
export function tabCounts(i: { asks: number; requests: number; notices: number }): { asks: number; notices: number } {
  return { asks: i.asks + i.requests, notices: i.notices };
}

/** A tab's accessible name: its word, and how many it holds. */
export const tabLabel = (tab: InboxTab, n: number): string => t("inbox.tab.label", { tab: t(tab === "asks" ? "inbox.asks" : "inbox.notices"), n: String(n) });

/** What the Inbox says when the tab shown is empty: the whole Inbox's words when both are. */
export function emptyWords(tab: InboxTab, counts: { asks: number; notices: number }, narrowed = false): string {
  if (counts.asks === 0 && counts.notices === 0) return narrowed ? t("inbox.nothingHere") : t("inbox.nothingInbox");
  return tab === "asks" ? t("inbox.noOpenAsks") : t("inbox.noNotices");
}

// ---- A notice's words, for its row ----

/**
 * A heading's closing hashes and the space around them (`## Ready ##`), in one pass from the end: never a pattern that
 * tries each space of a long run of them in turn (`/\s+#+\s*$/` is quadratic there, #28340 Note 5).
 */
function closingHashes(line: string): string {
  const space = (at: number) => /\s/.test(line[at] ?? "");
  let end = line.length;
  while (end > 0 && space(end - 1)) end--;
  let hashes = end;
  while (hashes > 0 && line[hashes - 1] === "#") hashes--;
  if (hashes === end || hashes === 0 || !space(hashes - 1)) return line;
  let start = hashes;
  while (start > 0 && space(start - 1)) start--;
  return line.slice(0, start);
}

/**
 * A line's own marks at its start, however they nest (`> - x`, `> > 1) - [x] x`, `> ## x`): quotes, list bullets and
 * numbers (CommonMark's 1 to 9 digits, so `2026. Year` alone is a list), task boxes and headings, taken off until none
 * is left; then a heading's closing hashes. A heading's words are inline text in CommonMark: once its marks are off,
 * nothing more is, so `## 2026. Year in review` and `# 1. Overview` keep their numbers (#28340). What a head and a row
 * both read as the line's words, never a block.
 */
function lineMarks(line: string): string {
  let out = line;
  let headed = false;
  for (;;) {
    const next = out.replace(/^\s*>\s?/, "").replace(/^\s*(?:[-*+]|\d{1,9}[.)])\s+(?:\[[ xX]\]\s+)?/, "");
    const heading = next.replace(/^\s{0,3}#{1,6}\s+/, "");
    if (heading !== next) {
      out = heading;
      headed = true;
      break;
    }
    if (next === out) break;
    out = next;
  }
  return headed ? closingHashes(out) : out;
}

// The tags that open an HTML block at a line's start in CommonMark (its kinds 1 and 6), whatever follows them there.
const BLOCK_TAGS =
  "address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|pre|script|search|section|style|summary|table|tbody|td|textarea|tfoot|th|thead|title|tr|track|ul";

// One whole such tag and the space after it, read from where `lastIndex` stands: those the row's words drop
// (`plainLine`), never one they keep as written (`<section>`), which is escaped below and so stands here too.
const BLOCK_TAG = new RegExp(`<\\/?(?:${[...WORD_BLOCK_TAGS].join("|")})(?=[\\s/>])[^<>]*>\\s*`, "iy");

// What still opens an HTML block once those are gone: such a tag left open, a comment, `<?`, `<!X` or `<![CDATA[`. An
// autolink (`<https://…>`) or an inline tag (`<kbd>`) opens none, so it is never escaped.
const HTML_START = new RegExp(`^<(?=[!?]|\\/?(?:${BLOCK_TAGS})(?:[\\s/>]|$))`, "i");

/**
 * The mark that would open a block at the start of a line, escaped, so the line draws as inline text: a heading's
 * words that begin `2026.`, `1)`, `-`, `+`, `*`, `>`, `#` or a fence's ticks or tildes (CommonMark would open a list,
 * a quote, a heading or a code block). Their words stay as written. An HTML block's opening tags go, as the row's words
 * drop them (`<div> Release` reads `Release`); what is left of one (a comment, a tag never closed) is escaped, so it
 * stands as written. A link reference or footnote definition (`[PR 42]: https://…`, `[^1]: …`) is escaped too: it
 * would draw nothing at all, and a head drawn empty is never filled from the plain title; its label may hold an escaped
 * bracket (`[a\]b]: …`), read one escape at a time (#40610 N1).
 */
function inlineStart(md: string): string {
  let at = 0;
  for (;;) {
    BLOCK_TAG.lastIndex = at;
    if (!BLOCK_TAG.test(md)) break;
    at = BLOCK_TAG.lastIndex;
  }
  return md
    .slice(at)
    .replace(HTML_START, "\\<")
    .replace(/^\[(?=(?:\\.|[^\]\\])*\]:)/, "\\[")
    .replace(/^([~`]{3,})/, "\\$1")
    .replace(/^(\d{1,9})([.)])(?=\s|$)/, "$1\\$2")
    .replace(/^([-+*])(?=\s|$)/, "\\$1")
    .replace(/^>/, "\\>")
    .replace(/^(#{1,6})(?=\s|$)/, "\\$1");
}

/**
 * How much of one line is read for a row's words. The row shows a title and some 280 characters, and a few patterns
 * here (links, pictures) try each opener of a long crafted run in turn, quadratic there: a line past this is read for
 * its first `LINE_MAX` characters only, and the sheet opens its body with the whole line.
 */
export const LINE_MAX = 4000;

/**
 * A line past `LINE_MAX` as it is read: a link's or a picture's target of 256 characters or more (a signed URL, a
 * `data:` image) emptied first, so the cut never falls inside one and leaves its raw markdown (or base64) in the row's
 * words. Its label and alt text stay, and a title after the target goes with it (`[q](<url> "Title")`, `'Title'`). One
 * pass: a target and its title hold no `]`, so no `](` is tried twice; the title is only tried after a space the
 * target cannot hold, never against the target's own characters (`{256,}[^)\]]*` would be quadratic). The sheet's
 * body still opens with the whole line, every target in it.
 */
const readOf = (line: string): string =>
  line.length > LINE_MAX ? line.replace(/\]\([^)\s\]]{256,}(?:\s[^)\]]*)?\)/g, "]()").slice(0, LINE_MAX) : line;

/** A line with its quote marks off (`> > | a |`): a table in a quote is a table. */
const unquoted = (line: string): string => line.replace(/^\s*(?:>\s*)+/, "");

/** How deep in quotes a line stands (`> > | a |` is 2): a table's row and its divider stand in the same quote. */
const quoteDepth = (line: string): number => /^\s*(?:>\s*)+/.exec(line)?.[0].match(/>/g)?.length ?? 0;

/**
 * One line of markdown as plain words: no heading marks, emphasis, link targets, code ticks or list bullets. Read as every
 * toast and notification is (`plainMarkdownLine`), so a notice is named alike in its row, its sheet, its toast and its
 * push. A table's divider with no table over it is words, as markdown draws it.
 */
export function plainLine(line: string): string {
  const own = unquoted(line);
  return divider(own) ? own.replace(/\s+/g, " ").trim() : plainMarkdownLine(line);
}

/**
 * A line that says nothing in a row: a rule, a fence, a table's divider. Its leading spaces off first, so a long run of
 * them is never tried space by space between two of the divider's optional runs (quadratic, as closing hashes were).
 */
const bare = (line: string) => /^(?:[-*_]\s*){3,}$|^(```|~~~)|^\|?\s*:?-{3,}/.test(line.trimStart());

/** A setext heading's underline (`Title` over `===` or `---`): marks, never words, under the line they make a heading. */
const UNDERLINE = /^ {0,3}(?:=+|-+)[ \t]*$/;

/**
 * Whether a line is a paragraph's, so a setext underline under it makes it a heading: not blank, a fence, a rule, an
 * underline, an ATX heading, a quote or a list item (an underline under those is a rule, or their lazy words).
 */
const paragraphLine = (line: string | undefined): boolean =>
  !!line?.trim() && !/^\s*(```|~~~)/.test(line) && !bare(line) && !UNDERLINE.test(line) && !/^\s{0,3}(?:#{1,6}(?:\s|$)|>|[-*+]\s|\d{1,9}[.)]\s)/.test(line);

/** A block quote's mark at a line's start (`> `, up to three spaces before it). */
const QUOTE = /^ {0,3}> ?/;

/** A list item's marker at a line's start and the spaces after it (one to four, then words): its words' column. */
const ITEM = /^ {0,3}(?:[-*+]|\d{1,9}[.)]) {1,4}(?=\S)/;

/**
 * A line's containers, however they nest (`> - Title`): each quote a 0, each list item the column its words stand at;
 * and its words inside them. One mark taken off at a time from the start, each at most a few characters: linear.
 */
function shapeOf(line: string): { shape: number[]; inner: string } {
  const shape: number[] = [];
  let inner = line;
  for (;;) {
    const mark = QUOTE.exec(inner) ?? ITEM.exec(inner);
    if (!mark) return { shape, inner };
    shape.push(mark[0].includes(">") ? 0 : mark[0].length);
    inner = inner.slice(mark[0].length);
  }
}

/**
 * A line read inside a shape's containers (`> ===` in a quote, `  ===` in a list item): its words there, or null where
 * it stands outside one of them (a lazy line, which never underlines a heading).
 */
function within(line: string, shape: readonly number[]): string | null {
  let inner = line;
  for (const column of shape) {
    if (column === 0) {
      const mark = QUOTE.exec(inner);
      if (!mark) return null;
      inner = inner.slice(mark[0].length);
    } else {
      if (inner.length < column || !/^ *$/.test(inner.slice(0, column))) return null;
      inner = inner.slice(column);
    }
  }
  return inner;
}

/**
 * Whether line `at` is a setext underline under the paragraph line above it, in the same quotes and list items as it
 * (`Title` over `===`, `> Title` over `> ===`, `- Title` over `  ===`). A lazy line never is (`- Title` over `===`).
 */
function underlines(raw: readonly string[], at: number): boolean {
  const above = raw[at - 1];
  const line = raw[at]!;
  if (above === undefined || !/[=-]$/.test(line.trimEnd())) return false;
  const { shape, inner } = shapeOf(above);
  const own = within(line, shape);
  return own !== null && UNDERLINE.test(own) && paragraphLine(inner);
}

/**
 * Where a setext heading that opens on line `at` ends: its underline's line, when the paragraph the line opens runs
 * (in its quotes and list items, or as lazy lines) to one (`Title` / `continued` / `===`); else -1. Read once, for the
 * title alone, and for at most `LINE_MAX` characters past its first line: a heading longer than that is read as its
 * first line.
 */
function setextEnd(raw: readonly string[], at: number): number {
  const { shape, inner } = shapeOf(raw[at]!);
  if (!paragraphLine(inner)) return -1;
  let read = 0;
  for (let next = at + 1; next < raw.length; next++) {
    const line = raw[next]!;
    const own = within(line, shape);
    if (own !== null && UNDERLINE.test(own)) return next;
    if (!paragraphLine(own ?? line)) return -1;
    read += line.length + 1;
    if (read > LINE_MAX) return -1;
  }
  return -1;
}

/** How long a row's preview may get before it is cut (two lines at a phone's width, and some to spare). */
export const PREVIEW_MAX = 280;

/** How long a notice's title may be in its sheet's head before it is cut at a word (as Notice Focus's). */
export const TITLE_MAX = 120;

/**
 * A line that says something: where it stands in the text, its plain words, and whether it is code. A setext heading
 * over several lines is one (`Title` / `continued` / `===`): `end` is its underline's line, `md` its lines' markdown
 * joined as one line, in its quotes and list items.
 */
type Line = { at: number; end: number; words: string; fenced: boolean; md?: string; pictures?: string };

// A link's or a picture's target in its parentheses, one pair inside it too (`(https://x.y/notes_(draft))`).
const TARGET = String.raw`\((?:[^()]|\([^()]*\))*\)`;

/**
 * A picture in a heading's later lines (`![alt](src)`, or one inside a link): the body's, as written, never the title's
 * (`Title` / `![](shot.png)` / `===`). Read on at most `LINE_MAX` characters (`setextEnd`), so its tries stay bounded.
 */
const HEAD_PICTURE = new RegExp(String.raw`\[!\[[^\]]*\]${TARGET}\]${TARGET}|!\[[^\]]*\]${TARGET}`, "g");

/**
 * A table row's cells as words: each `|` and the spaces around it one space. Split, never a pattern that tries each
 * space of a long run in turn before finding no `|` (spaces, a bar, spaces: quadratic there, as closing hashes were).
 */
const cells = (line: string): string =>
  line.includes("|")
    ? line
        .split("|")
        .map((cell, i, all) => {
          let out = i > 0 ? cell.trimStart() : cell;
          if (i < all.length - 1) out = out.trimEnd();
          return out;
        })
        .join(" ")
    : line;

/**
 * A table's divider row (`| --- | :-: |`, `-|-`): its cells' dashes, colons and bars only, a bar among them. Read
 * trimmed, so no run of spaces is tried twice.
 */
const divider = (line: string): boolean => {
  const t = line.trim();
  return t.includes("|") && /^\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?$/.test(t);
};

/**
 * How many of a notice's lines are read: all of them, or only as many as its title needs (the sheet), or its title
 * and a preview past `PREVIEW_MAX` (the row). The rest would say nothing more, and each line read costs its length.
 */
type Reach = "all" | "title" | "preview";

/**
 * A notice's lines that say something, in plain words: where each stands in the text, and whether it is code. A
 * table's rows read as their cells' words (its divider says nothing); a `|` anywhere else is a word as written, as
 * markdown draws it there (`Fix a || b`). A line is read for its first `LINE_MAX` characters at most.
 */
function wordLines(text: string, reach: Reach = "all"): { raw: string[]; lines: Line[] } {
  const raw = String(text ?? "").split(/\r?\n/);
  const lines: Line[] = [];
  let fenced = false;
  let table = false;
  // The title's line once read, and how long the rest's words are joined (the row's preview).
  let titled = false;
  let said = -1;
  for (let at = 0; at < raw.length; at++) {
    const line = raw[at]!;
    if (/^\s*(```|~~~)/.test(line)) {
      fenced = !fenced;
      table = false;
      continue;
    }
    let words: string;
    if (fenced) {
      // A code block's lines are words too, as they read (their ticks gone).
      words = line.replace(/\s+/g, " ").trim();
    } else {
      // A table opens on a row with a bar over a divider row (GFM), and runs to a blank line; in a quote too, the row
      // and its divider in the same one (`| a |` over `> |---|` is no table, #40780).
      const row = unquoted(line);
      const below = raw[at + 1] ?? "";
      if (!row.trim()) table = false;
      else if (!table && row.includes("|") && divider(unquoted(below)) && quoteDepth(line) === quoteDepth(below)) table = true;
      else if (table && divider(row)) continue;
      if (bare(line)) continue;
      // A setext underline (`Title` over `=====`, in a quote `> ===` or a list item `  ===` too) says nothing: its line
      // is the heading's words.
      if (!table && underlines(raw, at)) continue;
      const read = readOf(table ? row : line);
      words = plainLine(table ? cells(read.replace(/^\s*\|(.*)\|\s*$/, "$1")) : read);
      // The title's heading may run over several lines to its underline (`Title` / `continued` / `===`): one title,
      // its lines' words joined, and no line of it (nor its underline) left for the body or the preview. It opens on
      // the title's own line: a line with no words above it (a picture with no alt text) stays the body's.
      const end = words && !table && !titled ? setextEnd(raw, at) : -1;
      if (end > at) {
        const shape = shapeOf(line).shape;
        // A picture on a later line of it is taken out of the title and opens the body as written, so it is drawn
        // still, never inside a heading; its alt text is the preview's, never said twice in the title.
        const pictures: string[] = [];
        const lift = (l: string) => l.replace(HEAD_PICTURE, (p) => (pictures.push(p), " "));
        const md = end > at + 1 ? [line, ...raw.slice(at + 1, end).map((l) => lift(within(l, shape) ?? l))].join(" ") : undefined;
        if (md) words = plainLine(readOf(md));
        lines.push({ at, end, words, fenced, md, ...(pictures.length ? { pictures: pictures.join("\n\n") } : {}) });
        const alts = pictures.map((p) => plainLine(/!\[([^\]]*)\]/.exec(p)?.[1] ?? "")).filter(Boolean).join(" ");
        if (alts) {
          lines.push({ at, end: at, words: alts, fenced });
          said += alts.length + 1;
        }
        titled = true;
        at = end;
        if (reach === "title") break;
        continue;
      }
    }
    if (!words) continue;
    lines.push({ at, end: at, words, fenced });
    if (!fenced && !titled) titled = true;
    else said += words.length + 1;
    if (reach === "title" && titled) break;
    if (reach === "preview" && titled && said > PREVIEW_MAX) break;
  }
  return { raw, lines };
}

/** The line that names a notice: its first line of words outside code, else its first line of code. */
const titleLine = (lines: Line[]): Line | undefined => lines.find((l) => !l.fenced) ?? lines[0];

/**
 * A notice as a row draws it: its title (the first line that says something, in plain words, outside code where it
 * can) and a preview (every other line, in plain words on one line, cut). A notice of one line has no preview.
 */
export function noticePreviewParts(text: string): { title: string; preview: string } {
  const { lines } = wordLines(text, "preview");
  const head = titleLine(lines);
  let preview = lines
    .filter((l) => l !== head)
    .map((l) => l.words)
    .join(" ");
  if (preview.length > PREVIEW_MAX) preview = `${preview.slice(0, PREVIEW_MAX - 1).trimEnd()}…`;
  return { title: head?.words ?? "", preview };
}

// A picture's markdown, `![alt](src)`: its alt text is its words.
const PICTURE = new RegExp(String.raw`!\[([^\]]*)\]${TARGET}`, "g");

/**
 * Whether a line of markdown carries something to open: a link (a picture inside one counts) or an autolink. A bare
 * picture does not: it is not drawn in a head, and its alt text is its words.
 */
export const hasLink = (line: string): boolean => /\[[^\]]*\]\([^)]*\)|\[[^\]]+\]\[[^\]]*\]|<https?:\/\/[^>\s]+>|https?:\/\/\S|(?:^|[\s*_~(])www\.[^\s.]/i.test(line.replace(PICTURE, ""));

/**
 * A title line as the sheet's head draws it: inline markdown only (links, emphasis), so it reads as the row's title.
 * Its line marks go (heading, quote, list bullet or number, task box), a picture leaves its alt text, and code its
 * words, every ASCII punctuation mark escaped so they stay as written (`1. step` draws no list, `- x` no bullet).
 */
const headMd = (line: string): string =>
  inlineStart(
    lineMarks(line.replace(PICTURE, "$1"))
      .replace(/`+([^`]*)`+/g, (_, code: string) => code.replace(/[!-/:-@[-`{-~]/g, "\\$&"))
      .trim(),
  );

const HEADING = /^\s{0,3}#{1,6}\s+/;

/** A title line as the body opens with it: its heading marks dropped, the rest as written (code, pictures and all). */
const bodyMd = (line: string): string => closingHashes(line.replace(HEADING, "")).trim();

/**
 * A whole title line as the body opens with it (`bodyMd`). A heading's words are inline text, so once its marks go
 * whatever they open with is escaped (`## 2026. Year` opens no list, `## > x` no quote, `## ~~~ x` no code block). Any
 * other line keeps its own marks: it opened that block in the notice too.
 */
const wholeMd = (line: string): string => (HEADING.test(line) ? inlineStart(bodyMd(line)) : line.trim());

/**
 * Whether markdown ends in a bare URL and the space after it: an "…" put there would run on into the URL's link (GFM
 * autolinks trim only ASCII punctuation). Links and autolinks in brackets end where they say, so they do not count.
 */
const endsInBareUrl = (md: string): boolean =>
  /(?:https?:\/\/|www\.)\S*\s+$/i.test(md.replace(PICTURE, "$1").replace(/\[[^\]]*\]\([^)]*\)/g, "x").replace(/<https?:\/\/[^>\s]+>/gi, "x"));

/** Lines longer than this are never searched for where a cut title falls: the body opens with the whole line. */
const SPLIT_MAX = 2000;

/**
 * Where in a title line's markdown its cut title ends, when that is between words outside a link and outside emphasis:
 * the markdown before it reads exactly as the cut title, and the markdown after it, as the body opens with it, as the
 * rest. Null when no such place
 * is (the cut falls inside a link's words, an emphasis or a word, or just after a bare URL, which the "…" would join).
 */
function splitAt(line: string, kept: string, rest: string): number | null {
  if (line.length > SPLIT_MAX) return null;
  // Plain words are never longer than their markdown, so no other place can read as these: few are left to read.
  for (let at = Math.max(1, kept.length); at <= line.length - rest.length; at++) {
    if (!/\s/.test(line[at - 1]!) || /\s/.test(line[at]!)) continue;
    if (plainLine(line.slice(0, at)) !== kept || plainLine(bodyMd(line.slice(at))) !== rest) continue;
    // A rest that opens with `www.` after the "…" is no autolink in GFM (one starts a line or follows a space): never cut there.
    if (/^www\./i.test(line.slice(at))) continue;
    if (!endsInBareUrl(line.slice(0, at))) return at;
  }
  return null;
}

/**
 * A notice as its sheet draws it: the title in its head (cut at a word past `TITLE_MAX`, with "…") and the body under
 * it as markdown, with the title's own line taken out, so no words are said twice. A title cut short goes on at the top
 * of the body ("…" and the rest of that line), so no words are lost either. A title read from code leaves the body whole.
 *
 * A title line that carries a link (a PR, a file) keeps it: short enough to stand whole, the line is the head's own
 * markdown (`titleMd`: inline markdown only, its line marks and code ticks dropped), so its links open there; longer,
 * the line is split at the cut when it falls between words outside a link: the head is the markdown before it (with
 * "…"; plain words when it holds no link) and the body goes on from it ("…" and the rest, links and all). Cut inside a
 * link, the head is plain words and the body opens with the whole line, so no link is lost and none is cut. So does a
 * line past `LINE_MAX`, link or none: its title is read from its start alone.
 */
export function noticeSheetParts(text: string): { title: string; titleMd: string; body: string } {
  const { raw, lines } = wordLines(text, "title");
  const head = titleLine(lines);
  const whole = String(text ?? "").trim();
  if (!head) return { title: "", titleMd: "", body: whole };
  if (head.fenced) return { title: cutTitle(head.words).title, titleMd: "", body: whole };
  const { title, rest } = cutTitle(head.words);
  const line = head.md ?? raw[head.at] ?? "";
  // Less a rule left standing over where the title was, the body's last line too (`---` then the title, and nothing more).
  // A setext heading's lines and underline (`Title` over `===` or `---`, in a quote or a list item, over several lines)
  // go with the title: the body never opens on its marks, nor on a line of the heading drawn as a heading of its own.
  // A picture taken out of a heading's later lines opens it, as written (`Line.pictures`).
  const left = raw
    .filter((_, at) => at < head.at || at > head.end)
    .join("\n")
    .trim()
    .replace(/^(?:(?:[-*_][ \t]*){3,}(?:\n+|$))+/, "")
    .trim();
  const others = [head.pictures ?? "", left].filter(Boolean).join("\n\n");
  const wholeLine = () => ({ title, titleMd: "", body: [wholeMd(line), others].filter(Boolean).join("\n\n") });
  // A line past `LINE_MAX` was read for its start only: its words go on past `rest`, so the body opens with all of it.
  if (line.length > LINE_MAX) return wholeLine();
  if (hasLink(line)) {
    if (!rest) return { title, titleMd: headMd(line), body: others };
    // Cut between words and outside its links, the line is split there: the head is the markdown before the cut (its
    // links open there) and the body goes on from the cut, links and all. Else the body opens with the whole line.
    const at = splitAt(line, title.slice(0, -1).trimEnd(), rest);
    if (at === null) return wholeLine();
    const before = line.slice(0, at);
    return { title, titleMd: hasLink(before) ? `${headMd(before)}…` : "", body: [`…${bodyMd(line.slice(at))}`, others].filter(Boolean).join("\n\n") };
  }
  const body = rest ? [`…${rest}`, others].filter(Boolean).join("\n\n") : others;
  return { title, titleMd: "", body };
}

/** A title cut at a word before `TITLE_MAX`, and what it left. */
function cutTitle(words: string): { title: string; rest: string } {
  if (words.length <= TITLE_MAX) return { title: words, rest: "" };
  let at = words.lastIndexOf(" ", TITLE_MAX - 1);
  if (at < TITLE_MAX / 2) at = TITLE_MAX - 1;
  return { title: `${words.slice(0, at).trimEnd()}…`, rest: words.slice(at).trim() };
}

// ---- Who ----

/** The thread a notice is filed by: the one that posted it, else (the hub's, a member's) the one it is about, if any. */
export function noticeThreadOf(n: { from?: unknown; thread?: unknown }): string {
  const id = (v: unknown): string => (typeof v === "string" ? v : "");
  return id((n.from as { thread?: unknown } | null | undefined)?.thread) || id(n.thread);
}

/** The meta line's words on the left: who it is from, joined by commas only (never a mid-dot). */
export const metaWords = (...parts: Array<string | null | undefined | false>): string => joinFacts(parts.filter((p): p is string => !!p && !!p.trim()));
