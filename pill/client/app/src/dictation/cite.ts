// Citations: a passage picked from a thread, with what the member says of
// it, sent as a quote and a comment. Once sent above the message; now each
// stands where the member put it among their words (`composerModel.ts`'s
// quote chip), a blockquote on its own, blank lines around it, so every
// harness reads the reply in order.

import { codeSpans } from "../attach/entityIds";
import { hidePastes } from "../thread/sentPaste";

export interface Citation {
  id: string;
  excerpt: string;
  comment: string;
}

const EXCERPT_MOST = 2000;

/** The passage as it is quoted: one line, its quotes kept, cut at a length. */
export function excerptOf(text: string): string {
  const one = text.replace(/\s+/g, " ").trim();
  return one.length > EXCERPT_MOST ? `${one.slice(0, EXCERPT_MOST - 1)}…` : one;
}

/** One citation as the message carries it. */
export function citationBlock(c: Citation): string {
  const quote = `> "${excerptOf(c.excerpt)}"`;
  const comment = c.comment.trim();
  return comment ? `${quote}\nComment: ${comment.replace(/\s*\n\s*/g, " ")}` : quote;
}

/** The message with its citations above it. */
export function withCitations(citations: Citation[], body: string): string {
  const blocks = citations.filter((c) => c.excerpt.trim()).map(citationBlock);
  const words = body.trim();
  if (!blocks.length) return body;
  return words ? `${blocks.join("\n\n")}\n\n${words}` : blocks.join("\n\n");
}

export interface CitedPart {
  kind: "cite";
  excerpt: string;
  comment: string;
}

/**
 * A message's leading citations, read back, and the words after them. Only
 * blocks at the very start, each as `withCitations` writes it (the quote,
 * maybe its comment, then a blank line or the end): a quote the member
 * typed into his words, or one his words run straight on from, is his.
 */
export function readCitations(text: string): { cites: CitedPart[]; rest: string } {
  const cites: CitedPart[] = [];
  const lines = text.split("\n");
  let i = 0;
  for (;;) {
    while (i < lines.length && lines[i]!.trim() === "" && cites.length) i++;
    const m = /^> "(.*)"\s*$/.exec(lines[i] ?? "");
    if (!m) break;
    i++;
    let comment = "";
    const c = /^Comment: (.*)$/.exec(lines[i] ?? "");
    if (c) {
      comment = c[1]!.trim();
      i++;
    }
    cites.push({ kind: "cite", excerpt: m[1]!, comment });
    if (i < lines.length && lines[i]!.trim() !== "") return { cites: [], rest: text };
  }
  if (!cites.length) return { cites, rest: text };
  return { cites, rest: lines.slice(i).join("\n").replace(/^\s*\n/, "") };
}

export interface TextPart {
  kind: "text";
  text: string;
}

export type InterleavedPart = CitedPart | TextPart;

const QUOTE_LINE = /^> "(.*)"\s*$/;
const COMMENT_LINE = /^Comment: (.*)$/;

/**
 * Every citation block in words, where it stands: a quote line as `citationBlock` writes it, maybe its comment on the
 * next line, on its own (the start or a blank line before it, the end or a blank line after it), never inside code. A
 * quote the member's words run straight into or on from is theirs, as `readCitations` reads it. `end` stops before the
 * line break after the block. One in a long paste is the paste's own words (`hidePastes`: a place in what is read here is
 * the same in the message).
 */
export function citationBlocks(full: string): Array<CitedPart & { start: number; end: number }> {
  const text = full.includes('> "') ? hidePastes(full) : full;
  const out: Array<CitedPart & { start: number; end: number }> = [];
  if (!text.includes('> "')) return out;
  const code = codeSpans(text);
  const inCode = (at: number) => code.some((s) => at >= s.start && at < s.end);
  const lines = text.split("\n");
  const starts: number[] = [];
  let at = 0;
  for (const l of lines) {
    starts.push(at);
    at += l.length + 1;
  }
  for (let i = 0; i < lines.length; i++) {
    const m = QUOTE_LINE.exec(lines[i]!);
    if (!m || (i > 0 && lines[i - 1]!.trim() !== "") || inCode(starts[i]!)) continue;
    let last = i;
    let comment = "";
    const c = COMMENT_LINE.exec(lines[i + 1] ?? "");
    if (c) {
      comment = c[1]!.trim();
      last = i + 1;
    }
    if (last + 1 < lines.length && lines[last + 1]!.trim() !== "") continue;
    out.push({ kind: "cite", excerpt: m[1]!, comment, start: starts[i]!, end: starts[last]! + lines[last]!.length });
    i = last;
  }
  return out;
}

/**
 * A message read in the order it was written: its citations wherever they stand (leading, between its words, last),
 * and the words around them, each part without the blank lines that set it apart. A legacy message, its citations all
 * above its words, reads as those citations then its words. Words with no citation are one part.
 */
export function readInterleavedCitations(text: string): InterleavedPart[] {
  const out: InterleavedPart[] = [];
  const words = (s: string) => {
    const t = s.replace(/^(?:[ \t]*\n)+/, "").replace(/(?:\n[ \t]*)+$/, "");
    if (t.trim()) out.push({ kind: "text", text: t });
  };
  let at = 0;
  for (const b of citationBlocks(text)) {
    words(text.slice(at, b.start));
    out.push({ kind: "cite", excerpt: b.excerpt, comment: b.comment });
    at = b.end;
  }
  words(text.slice(at));
  return out;
}

/** A message's words alone, its citations taken out wherever they stand (a summary, a history entry). */
export function withoutCitations(text: string): string {
  return readInterleavedCitations(text)
    .flatMap((p) => (p.kind === "text" ? [p.text] : []))
    .join("\n\n");
}

let made = 0;
export const citationId = () => `c${Date.now().toString(36)}${(++made).toString(36)}`;
