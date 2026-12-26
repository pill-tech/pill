// A document's specimen: its title, and its first lines as what they are (a heading, a list, a quote, a small table),
// read out of Markdown, plain text, RTF or a Word file's own paragraphs. Pure, bounded, and never a renderer: the tile
// sets these few lines in type of its own.

import { plainMarkdownLine } from "../../kit/plainMarkdown";
import type { DocumentInspection } from "../office/officeTypes";
import { clip } from "./bounds";
import type { ProseBlock, Specimen } from "./specimen";

type Prose = Extract<Specimen, { k: "prose" }>;

/** As much of a document as a tile can show, and a little more: past either, nothing is read into the specimen. */
const BLOCKS_MOST = 14;
const CHARS_MOST = 900;
/** The most of a file's text looked at for its opening lines; its words are counted over all of what was read. */
const HEAD_MOST = 48_000;
/** A first line longer than this is a paragraph, not a title. */
const TITLE_MOST = 120;
/** The most of a title shown, and of a line or a cell read: a heading may be as long as its file. */
const TITLE_SHOWN = 240;
const LINE_MOST = 2_000;
const CELL_SHOWN = 160;

export const wordsIn = (text: string): number => {
  let n = 0;
  for (const _ of text.matchAll(/[\p{L}\p{N}][\p{L}\p{N}'’\-.]*/gu)) n++;
  return n;
};

const RTL = /[\u0591-\u07ff\ufb1d-\ufdfd\ufe70-\ufefc]/;
const LETTER = /\p{L}/u;
/** Whether words read right to left: by their first letter, as a browser's `dir=auto` does. */
const readsRtl = (s: string): boolean => {
  for (const c of s) if (LETTER.test(c)) return RTL.test(c);
  return false;
};

const nameTitle = (name: string): string => name.replace(/\.[a-z0-9]{1,10}$/i, "").trim() || name;

/** Its blocks held to what a tile shows, its title taken out of them: the first heading, else a short first line, else its name. */
function compose(blocks: ProseBlock[], name: string, words: number, paper: Prose["paper"]): Prose {
  let title = "";
  let rest = blocks;
  const first = blocks[0];
  if (first && (first.t === "h" || (first.t === "p" && first.text.length <= TITLE_MOST && !/[.;:,]$/.test(first.text) && blocks.length > 1))) {
    title = first.text;
    rest = blocks.slice(1);
  }
  const out: ProseBlock[] = [];
  let chars = 0;
  for (const b of rest) {
    if (out.length >= BLOCKS_MOST || chars >= CHARS_MOST) break;
    const text = b.text.slice(0, CHARS_MOST - chars);
    chars += text.length + (b.cells?.join("").length ?? 0);
    out.push({ ...b, text });
  }
  const t = clip(title || nameTitle(name), TITLE_SHOWN);
  return { k: "prose", title: t, blocks: out, words, paper, rtl: readsRtl(t + " " + (out[0]?.text ?? "")) };
}

const FENCE = /^\s{0,3}(```+|~~~+)/;
const HEADING = /^\s{0,3}#{1,6}(?=\s)/;
/** A heading's words, the marks that may close it left off. Counted back from its end: one pass, however it is spaced. */
const headingIn = (line: string): string | null => {
  const mark = HEADING.exec(line);
  if (!mark) return null;
  const words = line.slice(mark[0].length).trim();
  let end = words.length;
  while (end > 0 && words[end - 1] === "#") end--;
  return end === 0 || /\s/.test(words[end - 1]!) ? words.slice(0, end).trimEnd() : words;
};
const ITEM = /^\s*(?:([-*+•])|(\d{1,4})[.)])\s+(?:\[([ xX])\]\s+)?(.*)$/;
const RULE = /^\s{0,3}([-*_])(?:\s*\1){2,}\s*$/;
const TABLE_RULE = /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/;
const cellsOf = (line: string): string[] =>
  line
    .trim()
    .replace(/^\||\|$/g, "")
    .split(/(?<!\\)\|/)
    .slice(0, 3)
    .map((c) => clip(plainMarkdownLine(c.replace(/\\\|/g, "|")), CELL_SHOWN));

/** Markdown, its marks read and dropped: front matter, comments, pictures and rules leave nothing. */
export function readMarkdown(source: string, name: string): Prose {
  const body = source.replace(/^\ufeff?---\r?\n[\s\S]{0,8000}?\r?\n(?:---|\.\.\.)[ \t]*(?:\r?\n|$)/, "");
  const lines = body.slice(0, HEAD_MOST).replace(/<!--[\s\S]*?(?:-->|$)/g, "").split(/\r?\n/).map((l) => l.slice(0, LINE_MOST));
  const blocks: ProseBlock[] = [];
  let para: string[] = [];
  let quote: string[] = [];
  const flush = () => {
    const p = plainMarkdownLine(para.join(" "));
    if (p) blocks.push({ t: "p", text: p });
    const q = plainMarkdownLine(quote.join(" "));
    if (q) blocks.push({ t: "quote", text: q });
    para = [];
    quote = [];
  };
  for (let i = 0; i < lines.length && blocks.length < BLOCKS_MOST + 4; i++) {
    const line = lines[i]!;
    const fence = FENCE.exec(line);
    if (fence) {
      flush();
      const kept: string[] = [];
      for (i++; i < lines.length && !lines[i]!.trimStart().startsWith(fence[1]!.slice(0, 3)); i++) if (kept.length < 4 && lines[i]!.trim()) kept.push(lines[i]!.slice(0, 80));
      if (kept.length) blocks.push({ t: "code", text: kept.join("\n") });
      continue;
    }
    if (!line.trim()) {
      flush();
      continue;
    }
    const h = headingIn(line);
    if (h !== null) {
      flush();
      const text = plainMarkdownLine(h);
      if (text) blocks.push({ t: "h", text });
      continue;
    }
    // A heading underlined.
    if (para.length === 1 && /^\s{0,3}(=+|-+)\s*$/.test(line)) {
      const text = plainMarkdownLine(para[0]!);
      para = [];
      if (text) blocks.push({ t: "h", text });
      continue;
    }
    if (RULE.test(line)) {
      flush();
      continue;
    }
    if (line.includes("|") && TABLE_RULE.test(lines[i + 1] ?? "")) {
      flush();
      blocks.push({ t: "row", text: "", cells: cellsOf(line), head: true });
      for (i += 2; i < lines.length && lines[i]!.includes("|") && lines[i]!.trim(); i++) if (blocks.length < BLOCKS_MOST + 4) blocks.push({ t: "row", text: "", cells: cellsOf(lines[i]!) });
      i--;
      continue;
    }
    const item = ITEM.exec(line);
    if (item) {
      flush();
      const text = plainMarkdownLine(item[4]!);
      if (text) blocks.push({ t: "li", text, ...(item[2] ? { mark: `${item[2]}.` } : {}), ...(item[3] !== undefined ? { mark: "task", done: item[3] !== " " } : {}) });
      continue;
    }
    const q = /^\s{0,3}>\s?(.*)$/.exec(line);
    if (q) {
      if (para.length) flush();
      quote.push(q[1]!.replace(/^\[!\w+\]\s*/, ""));
      continue;
    }
    if (quote.length) flush();
    para.push(line.trim());
  }
  flush();
  return compose(blocks, name, wordsIn(body), "note");
}

/** Plain text: its paragraphs, as they are broken. */
export function readText(source: string, name: string): Prose {
  const blocks = source
    .slice(0, HEAD_MOST)
    .split(/\r?\n\s*\r?\n|\r?\n(?=\s*[-*•]\s)/)
    .map((whole): ProseBlock => {
      const p = whole.trim().slice(0, LINE_MOST);
      const item = ITEM.exec(p);
      return item && item[1] ? { t: "li", text: item[4]!.replace(/\s+/g, " ").trim() } : { t: "p", text: p.replace(/\s+/g, " ").trim() };
    })
    .filter((b) => b.text)
    .slice(0, BLOCKS_MOST + 4)
    // A few words on a line of their own, over a paragraph, are what heads it.
    .map((b, i, all): ProseBlock => (b.t === "p" && b.text.length <= 48 && !/[.,;:!?]$/.test(b.text) && (all[i + 1]?.text.length ?? 0) > b.text.length ? { ...b, t: "h" } : b));
  return compose(blocks, name, wordsIn(source), "typed");
}

/** The groups of an RTF file that hold no words of its own: its fonts, colours, styles, pictures and notes to readers. */
const RTF_SKIP = /^\\(?:\*|fonttbl|colortbl|stylesheet|info|pict|object|header|footer|headerl|headerr|footerl|footerr|listtable|listoverridetable|themedata|datastore|generator|rsidtbl)\b/;

/** An RTF file's own words, its control words dropped: one pass, a group's kind known by its first word. */
export function rtfText(source: string): string {
  let out = "";
  const skip: boolean[] = [false];
  for (let i = 0; i < source.length && out.length < HEAD_MOST; i++) {
    const c = source[i]!;
    const off = skip[skip.length - 1]!;
    if (c === "{") {
      skip.push(off || RTF_SKIP.test(source.slice(i + 1, i + 24)));
    } else if (c === "}") {
      if (skip.length > 1) skip.pop();
    } else if (c === "\\") {
      const hex = /^\\'([0-9a-f]{2})/i.exec(source.slice(i, i + 4));
      if (hex) {
        if (!off) out += new TextDecoder("windows-1252").decode(Uint8Array.of(parseInt(hex[1]!, 16)));
        i += 3;
        continue;
      }
      const word = /^\\([a-z]{1,32})(-?\d{1,10})? ?/i.exec(source.slice(i, i + 48));
      if (!word) {
        if (!off && /[\\{}]/.test(source[i + 1] ?? "")) out += source[i + 1];
        i++;
        continue;
      }
      i += word[0].length - 1;
      if (off) continue;
      if (word[1] === "par" || word[1] === "line" || word[1] === "sect") out += "\n\n";
      else if (word[1] === "tab" || word[1] === "cell") out += " ";
      else if (word[1] === "u" && word[2]) {
        out += String.fromCharCode((Number(word[2]) + 65_536) % 65_536);
        // Its stand-in for a reader with no Unicode: one character, or one escaped.
        if (/^\\'[0-9a-f]{2}/i.test(source.slice(i + 1, i + 5))) i += 4;
        else if (source[i + 1] === "?") i++;
      } else if (word[1] === "bullet") out += "• ";
      else if (word[1] === "emdash") out += "\u2014";
      else if (word[1] === "endash") out += "\u2013";
      else if (word[1] === "rquote") out += "’";
      else if (word[1] === "lquote") out += "‘";
      else if (word[1] === "rdblquote") out += "”";
      else if (word[1] === "ldblquote") out += "“";
    } else if (!off && c !== "\r" && c !== "\n") out += c;
  }
  return out;
}

/** A Word document, from the Office engine's own reading of its paragraphs, tables and outline. */
export function readWord(doc: NonNullable<DocumentInspection["document"]>, name: string): Prose {
  const heads = new Set(doc.outline.map((o) => o.block_index));
  const tables = new Map(doc.tables.map((t) => [t.block_index, t]));
  const blocks: ProseBlock[] = [];
  let words = 0;
  for (const b of doc.blocks) {
    words += wordsIn(b.text);
    if (blocks.length >= BLOCKS_MOST + 4) continue;
    const table = tables.get(b.block_index);
    if (table) {
      (table.preview ?? []).slice(0, 5).forEach((row, i) => blocks.push({ t: "row", text: "", cells: row.slice(0, 3).map((c) => clip(c.replace(/\s+/g, " ").trim(), CELL_SHOWN)), ...(i === 0 ? { head: true } : {}) }));
      continue;
    }
    const text = b.text.replace(/\s+/g, " ").trim();
    if (!text) continue;
    const style = (b.style_id ?? "").toLowerCase();
    blocks.push({ t: heads.has(b.block_index) || /^(title|heading)/.test(style) ? "h" : /list|bullet/.test(style) ? "li" : /quote/.test(style) ? "quote" : "p", text });
  }
  return compose(blocks, name, words, "page");
}
