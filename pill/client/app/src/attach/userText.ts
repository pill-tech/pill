// A message of the member's, read for drawing as it was written: every line
// break, indent and list kept, fenced code as code, inline code as code, and
// what the message points at in place: entities (`pill-ref://`, the composer's
// own `[[pill:ref:…]]` before the hub's copy comes, a bare or backticked id),
// attachments (`pill-att://`), files on a node (`pill-file://`), entries of the
// vault, by name alone (`pill-vault://`), and long pastes, whose words are never
// read for any of these (`thread/sentPaste.ts`). Pure.

import { codeSpans, idPattern, isEntityId, kindOfId } from "./entityIds";
import type { EntityKind } from "./entityIds";
import { baseName, chipLabel, readToken, tokensIn, vaultNameOf } from "../thread/composerModel";
import { hidePastes, pasteParts, pastesAsLabels, sentPastes } from "../thread/sentPaste";
import { kindWord } from "./kindWords";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/threadBoot";

export { chipLabel };

export type Block = { t: "text"; s: string } | { t: "code"; lang: string; s: string };

export type Piece =
  | { t: "text"; s: string }
  | { t: "code"; s: string }
  | { t: "ref"; kind: EntityKind; id: string; label: string }
  /** A bare or backticked id: a chip only once it resolves, else its words (`code`: it was backticked). */
  | { t: "id"; kind: EntityKind; id: string; code: boolean }
  | { t: "att"; id: string; name: string; image: boolean }
  | { t: "file"; node: string; path: string; name: string }
  /** An entry of the vault: the name it is asked for by, and what it is called. Never what it holds. */
  | { t: "vault"; name: string; label: string }
  /** A long paste sent as a chip: its words, exactly as pasted. */
  | { t: "paste"; id: string; text: string };

const FENCE_OPEN = /^\s{0,3}([`~]{3,})\s*([^\s`]*)[^\n]*$/;

/**
 * The message cut into its fenced code blocks and the words between them. A long paste stays whole in its words, any
 * fence in it its own; `allowTokens: false` (`piecesOf`) reads no paste, all being its sender's words.
 */
export function blocksOf(text: string, opts?: { allowTokens?: boolean }): Block[] {
  const out: Block[] = [];
  let at = 0;
  for (const span of codeSpans(opts?.allowTokens === false ? text : hidePastes(text))) {
    const body = text.slice(span.start, span.end);
    const first = body.split("\n", 1)[0]!;
    const open = FENCE_OPEN.exec(first);
    // Inline code stays in its words.
    if (!open || !/^\s{0,3}[`~]{3,}/.test(body)) continue;
    if (span.start > at) out.push({ t: "text", s: trimBreaks(text.slice(at, span.start)) });
    const lines = body.split("\n").slice(1);
    const last = lines[lines.length - 1]?.trim() ?? "";
    if (last.startsWith(open[1]!) && /^[`~]+$/.test(last)) lines.pop();
    out.push({ t: "code", lang: open[2] ?? "", s: lines.join("\n") });
    at = span.end;
  }
  if (at < text.length) out.push({ t: "text", s: trimBreaks(text.slice(at)) });
  return out.filter((b) => b.t === "code" || b.s.length > 0);
}

/** A block's words without the line breaks that only joined it to a code block. */
function trimBreaks(s: string): string {
  return s.replace(/^\n+/, "").replace(/\n+$/, "");
}

const IMAGE_NAME = /\.(png|jpe?g|gif|webp|svg|avif|heic|bmp)$/i;

export function looksLikeImage(name: string): boolean {
  return IMAGE_NAME.test(name);
}

/** A link the hub wrote into the message, read: `pill-ref://kind/id`, `pill-att://id`, `pill-file://node/path`; or the composer (`vaultLink`): `pill-vault://name`. */
function readLink(label: string, href: string, image: boolean): Piece | null {
  const ref = /^pill-ref:\/\/([a-z_]+)\/([a-z]+_[0-7][0-9A-HJKMNP-TV-Z]{25})\/?$/.exec(href);
  if (ref) {
    const kind = kindOfId(ref[2]!);
    return kind && kind === ref[1] ? { t: "ref", kind, id: ref[2]!, label } : null;
  }
  const att = /^pill-att:\/\/(att_[0-7][0-9A-HJKMNP-TV-Z]{25})\/?$/.exec(href);
  if (att) return { t: "att", id: att[1]!, name: label, image: image || looksLikeImage(label) };
  const file = /^pill-file:\/\/([^/]*)\/(.+)$/.exec(href);
  if (file) {
    let path = file[2]!;
    try {
      path = decodeURIComponent(path);
    } catch {
      // Left as it came.
    }
    const name = label || path.split(/[\\/]/).filter(Boolean).pop() || path;
    return { t: "file", node: file[1]!, path, name };
  }
  const vault = /^pill-vault:\/\/(.+)$/.exec(href);
  if (vault) {
    const name = vaultNameOf(vault[1]!);
    return name ? { t: "vault", name, label: label.trim() || name } : null;
  }
  return null;
}

/** Links, the composer's tokens and bare ids, in one pass over words that hold no code. */
const POINTERS = new RegExp(
  [
    // ![alt](pill-att://…) / [label](pill-ref|att|file|vault://…): the label may hold escaped brackets.
    String.raw`(!?)\[((?:\\.|[^\]\\\n])*)\]\((pill-(?:ref|att|file|vault):\/\/[^)\s]+)\)`,
    // The composer's own token, to its first `]]` (a single `]` is part of a name or a path).
    String.raw`\[\[pill:(ref|att|file|vault):([^\n]*?)\]\]`,
    idPattern().source,
  ].join("|"),
  "g",
);

function pointers(s: string, out: Piece[]): void {
  const re = new RegExp(POINTERS.source, "g");
  let at = 0;
  const words = (to: number) => {
    if (to > at) out.push({ t: "text", s: s.slice(at, to) });
  };
  for (let m = re.exec(s); m; m = re.exec(s)) {
    let piece: Piece | null = null;
    if (m[3]) {
      const scheme = /^pill-(ref|att|file|vault):/.exec(m[3])![1] as "ref" | "att" | "file" | "vault";
      piece = readLink(chipLabel(m[2] ?? "", scheme), m[3], m[1] === "!");
    }
    else if (m[4]) {
      const tok = readToken(m[4], m[5] ?? "");
      if (tok?.t === "ref") piece = { t: "ref", kind: tok.kind, id: tok.id, label: "" };
      else if (tok?.t === "att") piece = { t: "att", id: tok.id, name: tok.name, image: looksLikeImage(tok.name) };
      else if (tok?.t === "vault") piece = { t: "vault", name: tok.name, label: tok.label };
      else if (tok?.t === "file") piece = { t: "file", node: tok.node, path: tok.path, name: tok.path.split(/[\\/]/).filter(Boolean).pop() || tok.path };
    } else {
      const kind = kindOfId(m[0]);
      if (kind) piece = { t: "id", kind, id: m[0], code: false };
    }
    if (!piece) continue;
    // A `!` typed right before a vault chip is the sentence's own: only a picture's link takes it.
    words(piece.t === "vault" && m[1] ? m.index + 1 : m.index);
    out.push(piece);
    at = m.index + m[0].length;
  }
  words(s.length);
}

/**
 * One block of words as pieces: inline code as code (a lone id in backticks as an id), the rest read for pointers.
 * `allowTokens: false` (`mayCarryInline`: a message a channel brought in, a contact's) reads no pointer at all: no
 * composer token, no long paste, no `pill-(ref|att|file|vault)://` link, no bare or backticked id; only inline code as code and the rest as
 * its sender's words, so nothing in it is drawn as a chip that opens what it names.
 */
export function piecesOf(s: string, opts?: { allowTokens?: boolean }): Piece[] {
  const allow = opts?.allowTokens !== false;
  // Each paste apart from the words on either side of it, which are read without it.
  if (allow && sentPastes(s).length) return pasteParts(s).flatMap((p): Piece[] => (typeof p === "string" ? piecesOf(p) : [{ t: "paste", id: p.id, text: p.text }]));
  const out: Piece[] = [];
  let at = 0;
  const words = (w: string) => {
    if (!w) return;
    if (allow) pointers(w, out);
    else out.push({ t: "text", s: w });
  };
  for (const span of codeSpans(s)) {
    if (span.start > at) words(s.slice(at, span.start));
    const raw = s.slice(span.start, span.end);
    const ticks = /^`+/.exec(raw)?.[0].length ?? 0;
    const inner = ticks ? raw.slice(ticks, raw.length - ticks) : raw;
    const trimmed = inner.trim();
    const kind = allow && ticks === 1 && isEntityId(trimmed) ? kindOfId(trimmed) : null;
    out.push(kind ? { t: "id", kind, id: trimmed, code: true } : { t: "code", s: ticks ? inner.replace(/^ (.*) $/s, "$1") : raw });
    at = span.end;
  }
  if (at < s.length) words(s.slice(at));
  return out;
}

/** Whether a block's pieces name an entity (a link of the hub's, a composer token, a bare or backticked id). */
export function namesEntity(pieces: readonly Piece[]): boolean {
  return pieces.some((p) => p.t === "ref" || p.t === "id");
}

/**
 * Short words (a table's cell) as read with each entity they name by `title` (else a link's words, else the id as
 * written), a file by its name: what a cell sorts by and how wide it reads.
 */
export function readAs(s: string, title: (id: string) => string): string {
  return readPieces(piecesOf(s), title);
}

/** Pieces already read (`piecesOf`) as words, as `readAs` reads them. */
export function readPieces(pieces: readonly Piece[], title: (id: string) => string): string {
  let out = "";
  for (const p of pieces) {
    if (p.t === "text" || p.t === "code") out += p.s;
    else if (p.t === "ref") out += title(p.id) || p.label || p.id;
    else if (p.t === "id") out += title(p.id) || p.id;
    else if (p.t === "vault") out += p.label;
    else if (p.t === "paste") out += p.text;
    else out += p.name;
  }
  return out;
}

/** The ids a message names that need resolving to be drawn as chips (bare and backticked). */
export function idsToResolve(text: string): string[] {
  const ids = new Set<string>();
  for (const b of blocksOf(text)) {
    if (b.t !== "text") continue;
    for (const p of piecesOf(b.s)) if (p.t === "id" || p.t === "ref") ids.add(p.id);
  }
  return [...ids];
}

/**
 * A message's blocks as plain words read them, in their order: each chip, token or link by its title or its name, a file
 * carried by its name too; never a token, nor an id it did not write bare. The composer's tokens are read first
 * (`markTokens`), so one in code or with a backtick in its name reads as anywhere else. A long paste by its name too
 * (`Log, 84 lines`), never its words. `code`: a fenced block's, without its fences. `said`: given each entity read by
 * its own name (never one only its kind's word or its bare id stands for).
 */
function plainBlocks(full: string, title: (id: string) => string, said?: (id: string) => void): { code: boolean; s: string }[] {
  const text = pastesAsLabels(full);
  const called = (id: string) => {
    const name = title(id);
    if (name) said?.(id);
    return name;
  };
  const named = (kind: string, id: string) => called(id) || kindWord(kind) || t("threadBoot.entity.reference");
  // What a chip is called is one line, whatever its name holds: the lines are the message's own.
  const line = (s: string) => s.replace(/\s+/g, " ");
  const { marked, restore } = markTokens(text, (tok) =>
    line(tok.t === "att" ? fileName(tok.name, looksLikeImage(tok.name)) : tok.t === "ref" ? named(tok.kind, tok.id) : tok.t === "paste" ? pasteName(tok.id) : tok.t === "vault" ? tok.label : baseName(tok.path)),
  );
  return blocksOf(marked).map((b) => {
    if (b.t === "code") return { code: true, s: restore(b.s) };
    // Each token by its words where it stands, piece by piece, as `gistOf` reads them: a title or an id is added as it
    // is, never read again for marks.
    let out = "";
    for (const p of piecesOf(b.s)) {
      if (p.t === "text" || p.t === "code") out += restore(p.s);
      else if (p.t === "ref") {
        const label = p.label ? restore(p.label) : "";
        if (label) said?.(p.id);
        out += line(label || named(p.kind, p.id));
      } else if (p.t === "id") out += line(called(p.id) || p.id);
      else if (p.t === "file") out += line((p.name ? restore(p.name) : "") || baseName(p.path));
      else if (p.t === "vault") out += line(restore(p.label));
      else if (p.t === "paste") continue;
      else out += line(fileName(restore(p.name), p.image));
    }
    return { code: false, s: out };
  });
}

/** A message's words as one plain line reads them (the Queued strip): its blocks (`plainBlocks`), its lines run together. */
export function plainOf(full: string): string {
  let out = "";
  // A fenced block's code, apart from the words on either side of it.
  for (const b of plainBlocks(full, titleOf)) out += b.code ? ` ${b.s} ` : `${b.s} `;
  // A mark read nowhere (a fence's first line, a link's address) never reaches these words; one that came back inside
  // a title, a name or a path (a token's own words) is dropped, so it never reads as a token.
  return out.replace(MARKS, "").replace(/\s+/g, " ").trim();
}

/**
 * Of the references listed after a message, those its words (`plainOf`) do not already say by name. The hub lists one
 * cited inline too, so a line that says the words and then the list would say its name twice.
 */
export function unsaidRefs<R extends { id: string }>(words: string, refs: readonly R[]): R[] {
  if (!refs.length) return [];
  const said = new Set<string>();
  plainBlocks(words, titleOf, (id) => said.add(id));
  return refs.filter((r) => !said.has(r.id));
}

/**
 * A message's words as `plainOf` reads them, its own lines kept: a list, a heading or a quote still starts its line, each
 * fenced block's code is on lines of its own. What a landmark's label is read from (`firstWords`). `title`: what an id is
 * called, asked only for one the message does not name itself.
 */
export function plainLinesOf(full: string, title: (id: string) => string = titleOf): string {
  return plainBlocks(full, title)
    .map((b) => b.s)
    .join("\n")
    .replace(MARKS, "")
    .replace(/[^\S\n]+/g, " ")
    .replace(/ ?\n ?/g, "\n")
    .trim();
}

/** What a carried file with no name is. */
const unnamed = (image: boolean): string => (image ? t("threadBoot.attach.file.image") : t("threadBoot.attach.file.attachment"));

/** A carried file as one line names it: its name, else what it is; never its id. */
function fileName(name: string, image: boolean): string {
  return carriedName(name) || unnamed(image);
}

/** What a long paste's chip is called (`thread/smartPaste.ts` registers it): `Log, 84 lines`, else `Pasted text`. */
let pasteLabelOf: (id: string) => string = () => "";
export function setPasteLabel(of: (id: string) => string): void {
  pasteLabelOf = of;
}
const pasteName = (id: string): string => pasteLabelOf(id) || t("threadBoot.attach.pastedText");

/** What an id is called, when the caller knows (`setTitles`); pure until then. */
let titleOf: (id: string) => string = () => "";
export function setTitles(of: (id: string) => string): void {
  titleOf = of;
}

/** A file a message carries, kept by the hub: its id (never shown), its name, and whether it is a picture. */
export interface Carried {
  id: string;
  name: string;
  image: boolean;
}

/** A message's words read for one line (a draft's row in the sidebar): never a token, a link or an attachment's id. */
export interface Gist {
  /** Its first line of words, each reference by its title and each file on a node by its name; the files it carries
   * left out of it. Empty when it holds no words. Not cut. */
  words: string;
  /** The files it carries, in the order they stand, each once. */
  attachments: Carried[];
}

/**
 * A message's words read for one line, every line of it looked at (a picture on the first line, the words on the
 * next): references by `title` (asked only for a message that names one), else their kind's word; files on a node by
 * their name; the files it carries listed apart, and the spaces they stood between closed up. An id written bare reads
 * as its title once known, else as it was written.
 *
 * The composer's tokens are read first (`markTokens`), so a name holding a backtick never opens code, and a file on a
 * fence's first line is still carried though that line is not read for words. A long paste is said by its name.
 */
export function gistOf(full: string, title: (id: string) => string = (id) => titleOf(id)): Gist {
  const text = pastesAsLabels(full);
  // Each file where it stands in the message, listed in that order once all is read: one read out of turn (a token on
  // a fence's first line, in a link's words) keeps its place.
  const found: (Carried & { at: number })[] = [];
  const carry = (at: number, id: string, name: string, image: boolean) => found.push({ at, id, name: carriedName(name), image });
  // Where the next file a link carries is looked for: links are read in the order they stand.
  let linkAt = 0;
  // A token's words where it stands (a file carried: where it stood).
  const { marked, toks, read, restore } = markTokens(text, (tok) => {
    if (tok.t === "att") return (carry(tok.start, tok.id, tok.name, looksLikeImage(tok.name)), GONE);
    if (tok.t === "ref") return title(tok.id) || kindWord(tok.kind) || t("threadBoot.entity.reference");
    if (tok.t === "paste") return pasteName(tok.id);
    if (tok.t === "vault") return tok.label;
    return baseName(tok.path);
  });
  // A link's own words, any token in them read where it stands; none when nothing is left to read.
  const said = (s: string) => {
    const r = s ? restore(s) : "";
    return oneLine(r) ? r : "";
  };
  const lines: string[] = [];
  for (const b of blocksOf(marked)) {
    if (b.t === "code") {
      lines.push(...restore(b.s).split("\n"));
      continue;
    }
    let out = "";
    for (const p of piecesOf(b.s)) {
      if (p.t === "text" || p.t === "code") out += restore(p.s);
      else if (p.t === "ref") out += said(p.label) || title(p.id) || kindWord(p.kind) || t("threadBoot.entity.reference");
      else if (p.t === "id") out += title(p.id) || p.id;
      else if (p.t === "file") out += said(p.name) || baseName(p.path);
      else if (p.t === "vault") out += said(p.label) || p.name;
      else if (p.t === "paste") continue;
      else {
        const stands = text.indexOf(p.id, linkAt);
        if (stands >= 0) linkAt = stands + p.id.length;
        carry(stands >= 0 ? stands : linkAt, p.id, restore(p.name), p.image);
        out += GONE;
      }
    }
    lines.push(...out.split("\n"));
  }
  // A file whose token stood where no words are read (a fence's first line) is carried all the same.
  toks.forEach((tok, n) => {
    if (tok.t === "att" && !read.has(n)) carry(tok.start, tok.id, tok.name, looksLikeImage(tok.name));
  });
  const attachments: Carried[] = [];
  const seen = new Set<string>();
  for (const { id, name, image } of found.sort((x, y) => x.at - y.at)) {
    if (seen.has(id)) continue;
    seen.add(id);
    attachments.push({ id, name, image });
  }
  const words = lines.map(oneLine).find(Boolean) ?? "";
  return { words, attachments };
}

type Token = ReturnType<typeof tokensIn>[number];

/**
 * A message with the composer's tokens read first, across the whole of it, as the composer reads them (`makeCodec`):
 * each stands as a mark of its own while the rest is read as markdown, so code, a fence or a backtick in a name never
 * cuts one or keeps it as words. `restore` puts each mark in words back as `word` says, once per place it is read;
 * `read` holds the tokens it put back, by their place in `toks`. Marks typed in the message are dropped first, so none
 * reads as a token it does not stand for. Shared by `gistOf` and `plainBlocks`.
 */
function markTokens(text: string, word: (tok: Token) => string) {
  const toks = tokensIn(text);
  const read = new Set<number>();
  let marked = "";
  let at = 0;
  toks.forEach((tok, n) => {
    marked += typed(text.slice(at, tok.start)) + MARK_OPEN + n + MARK_CLOSE;
    at = tok.end;
  });
  marked += typed(text.slice(at));
  const restore = (s: string) =>
    s.replace(MARKS, (whole, n: string) => {
      const tok = toks[Number(n)];
      if (!tok) return whole;
      read.add(Number(n));
      return word(tok);
    });
  return { marked, toks, read, restore };
}

/** Where a composer's token stood while the rest is read (`markTokens`): its place in the message's tokens, between
 * two characters of the private use area that nothing in markdown reads. */
const MARK_OPEN = "\uE001";
const MARK_CLOSE = "\uE002";
const MARKS = /\uE001(\d+)\uE002/g;
/** Every character this reading uses as a mark of its own (`GONE`, `MARK_OPEN`, `MARK_CLOSE`), as typed. */
const OUR_MARKS = /[\uE000-\uE002]/g;
/** Words typed between tokens, with every mark of this reading's own taken out (a whole mark, then any of its
 * characters left alone), so none reads as a token it does not stand for. */
const typed = (s: string) => s.replace(MARKS, "").replace(OUR_MARKS, "");

/** Where a file carried stood in the words: taken out, with the space before what follows it closed up. */
const GONE = "\uE000";
const GONE_BEFORE_MARK = /(?:[^\S\n]*\uE000)+[^\S\n]*(?=[,.;:!?)])/g;

/** A line read for one line: where a file stood before a mark (`, . ; : ! ? )`), no space left; spaces run together. */
function oneLine(line: string): string {
  return line.replace(MARKS, "").replace(GONE_BEFORE_MARK, "").replace(/\uE000/g, "").replace(/[^\S\n]+/g, " ").trim();
}

/** A carried file's name, never its id (a link whose words are only the id names nothing). */
function carriedName(name: string): string {
  const n = name.replace(MARKS, "").replace(OUR_MARKS, "").trim();
  return ATT_IN_NAME.test(n) ? "" : n;
}
const ATT_IN_NAME = /att_[0-9A-HJKMNP-TV-Z]{26}/;

/** What a list of carried files is called on one line: one by its name; more by how many, and of what. */
export function carriedLabel(files: readonly Carried[]): string {
  if (!files.length) return "";
  if (files.length === 1) return files[0]!.name || unnamed(files[0]!.image);
  const n = String(files.length);
  return files.every((f) => f.image) ? t("threadBoot.attach.file.images", { n }) : files.every((f) => !f.image) ? t("threadBoot.attach.file.files", { n }) : t("threadBoot.attach.file.attachments", { n });
}
