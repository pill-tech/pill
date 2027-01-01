// What the composer holds, apart from how it is drawn: words with chips among
// them (an entity, an uploaded picture or file, a file on a node), each where
// it was put. Written out in place as the wire contract's tokens, so the
// agent reads every chip at its exact position in the message:
//
//   [[pill:ref:<kind>:<id>]]          an entity (also in `refs`)
//   [[pill:att:<att_id>:<name>]]      an uploaded attachment (also in `attachments`)
//   [[pill:file:<node_or_empty>:<path>]]  a file on a node (also in `files`)
//   [[pill:paste:<sp_id>]]             a long paste kept with the draft (`smartPaste.ts`): this device's own,
//                                      never sent as it is (its words take its place as the message goes)
//   [[pill:vault:<name>:<label>]]      an entry of the vault, by its name and what it is called (the label left out
//                                      where it is the name): never its value, nor any part of one. The draft's own
//                                      form: a message goes with a link in its place (`vaultsAsLinks`), which reads
//                                      in words to every harness
//
// A quote (a passage cited from a thread or a deliverable) is no token: it goes
// as the plain Markdown every harness reads, a blockquote on its own line with
// blank lines around it, maybe its comment under it (`dictation/cite.ts`):
//
//   > "<one-line excerpt>"
//   Comment: <one line>
//
// Copied, cut or dragged inside the field, a quote is its own self-delimiting token instead (`[[pill:quote:<base64url
// JSON>]]`, `quoteClip`), so it comes back a chip whatever words stand right beside it; the codec reads both. It never
// goes on the wire: `serialize` writes the Markdown.
//
// Read back the same way for a draft kept on the device. Pure: the editor
// (`RichEditor.tsx`) is `@ui-sdk/solid/token-input`, whose value is this
// array of words and tokens.

import { ENTITY_KINDS, PASTE_CAP, codeSpans, findIds, kindOfId } from "../attach/entityIds";
import type { Entity, EntityKind, Span } from "../attach/entityIds";
import { citationBlock, citationBlocks, citationId, excerptOf } from "../dictation/cite";
import { hidePastes, sentPastes } from "./sentPaste";

/** A token as the editor holds it (`@ui-sdk/core/token-input`'s `Token`). */
export interface Chip {
  type: string;
  value: string;
  label: string;
  id?: string;
  status?: "pending" | "unresolved";
  data?: Record<string, unknown>;
}

export type Value = Array<string | Chip>;

export type ChipType = "ref" | "att" | "file" | "quote" | "paste" | "vault";

/** The ref kinds the wire takes. */
export const REF_KINDS: readonly string[] = ENTITY_KINDS;

const isChip = (s: string | Chip): s is Chip => typeof s === "object" && s !== null;

/** A name kept to one line, with nothing that would end its token early. */
export function cleanName(name: string): string {
  return name.replace(/[\r\n]+/g, " ").replace(/\]\]/g, "] ]").replace(/\[\[/g, "[ [").trim();
}

/** The last part of a path, either slash. */
export function baseName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** How a chip's token is written. */
export function formatChip(c: Pick<Chip, "type" | "value" | "label" | "data">): string {
  if (c.type === "ref") {
    const kind = String(c.data?.kind ?? kindOfId(c.value) ?? "");
    return `[[pill:ref:${kind}:${c.value}]]`;
  }
  if (c.type === "att") return `[[pill:att:${c.value}:${cleanName(c.label)}]]`;
  if (c.type === "file") return `[[pill:file:${String(c.data?.node ?? "")}:${cleanName(String(c.data?.path ?? c.value))}]]`;
  if (c.type === "quote") return citationBlock({ id: "", excerpt: c.label, comment: String(c.data?.comment ?? "") });
  if (c.type === "paste") return `[[pill:paste:${c.value}]]`;
  if (c.type === "vault") {
    const label = cleanVaultLabel(c.label);
    // A label's own `]` at its end stands off the token's `]]`, so it is read back whole.
    return `[[pill:vault:${vaultPath(c.value)}${label && label !== c.value ? `:${label}${label.endsWith("]") ? " " : ""}` : ""}]]`;
  }
  return c.label;
}

/** A name the hub may keep an entry under (`secret_name_ok`; a synced one's holds `/`): no space, no control character. */
export const vaultNameOk = (name: string): boolean => name.length > 0 && name.length <= 128 && !/[\s\p{Cc}\p{Cs}]/u.test(name);

/** A vault entry's name as a token or a link's address holds it: percent-encoded, its `/` kept to read by. */
export const vaultPath = (name: string): string =>
  encodeURIComponent(name)
    .replace(/%2F/g, "/")
    .replace(/[!'()*~]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);

/** The name `vaultPath` wrote, or null when it is none the hub may keep. */
export function vaultNameOf(path: string): string | null {
  try {
    const name = decodeURIComponent(path);
    return vaultNameOk(name) ? name : null;
  } catch {
    return null;
  }
}

/** What an entry is called, on one line, with nothing that would end its token early or open code around it. */
export const cleanVaultLabel = (label: string): string =>
  label
    .replace(/[\s\p{Cc}]+/gu, " ")
    .replace(/`/g, "'")
    .replace(/\[(?=\[)/g, "[ ")
    .replace(/\](?=\])/g, "] ")
    .trim();

/**
 * Every token in words, in one pass. A token ends at the first `]]` on its line, as the hub reads it
 * (`inline_chips`): a single `]` is part of a name or a path (`report[1].pdf`, `app/[id]/page.tsx`). Kinds and ids are
 * checked; anything else stays words.
 */
export const TOKEN = /\[\[pill:(ref|att|file|paste|vault):([^\n]*?)\]\]/g;

export interface ParsedRef {
  t: "ref";
  kind: EntityKind;
  id: string;
}
export interface ParsedAtt {
  t: "att";
  id: string;
  name: string;
}
export interface ParsedFile {
  t: "file";
  node: string;
  path: string;
}
export interface ParsedPaste {
  t: "paste";
  id: string;
}
/** An entry of the vault: the name it is asked for by, and what it is called. */
export interface ParsedVault {
  t: "vault";
  name: string;
  label: string;
}
export type ParsedToken = ParsedRef | ParsedAtt | ParsedFile | ParsedPaste | ParsedVault;

const ATT_ID = /^att_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;
/** A long paste's id (`smartPaste.ts` `pasteId`). */
export const PASTE_ID = /^sp_[a-z0-9]+$/i;

/** One token's insides (`ref`, `thread:thr_…`), or null when it is not one. */
export function readToken(type: string, body: string): ParsedToken | null {
  if (type === "paste") return PASTE_ID.test(body) ? { t: "paste", id: body } : null;
  const at = body.indexOf(":");
  if (type === "vault") {
    const name = vaultNameOf(at < 0 ? body : body.slice(0, at));
    return name ? { t: "vault", name, label: (at < 0 ? "" : cleanVaultLabel(body.slice(at + 1))) || name } : null;
  }
  if (at < 0) return null;
  const head = body.slice(0, at);
  const rest = body.slice(at + 1);
  if (type === "ref") {
    const kind = kindOfId(rest);
    return kind && kind === head ? { t: "ref", kind, id: rest } : null;
  }
  if (type === "att") return ATT_ID.test(head) && rest ? { t: "att", id: head, name: rest } : null;
  if (type === "file") return rest ? { t: "file", node: head, path: rest } : null;
  return null;
}

/** The tokens in words with where each stands, in order. */
export function tokensIn(text: string): Array<ParsedToken & Span> {
  const out: Array<ParsedToken & Span> = [];
  const re = new RegExp(TOKEN.source, "g");
  for (let m = re.exec(text); m; m = re.exec(text)) {
    const tok = readToken(m[1]!, m[2]!);
    if (tok) out.push({ ...tok, start: m.index, end: m.index + m[0].length });
  }
  return out;
}

/** What a chip is called before anything better is known. */
export const KIND_WORDS: Record<string, string> = {
  project: "Project",
  outcome: "Outcome",
  item: "Task",
  thread: "Thread",
  ask: "Ask",
  page: "Deliverable",
  wiki: "Wiki doc",
  routine: "Routine",
  board_post: "Board post",
  notice: "Notice",
  view: "View",
};

export function refChip(kind: string, id: string, title: string): Chip {
  return { type: "ref", value: id, label: cleanName(title) || KIND_WORDS[kind] || "Reference", data: { kind } };
}

export function attChip(id: string, name: string, mime = ""): Chip {
  return { type: "att", value: id, label: cleanName(name) || "Attachment", data: { mime } };
}

export function fileChip(node: string, path: string): Chip {
  return { type: "file", value: `${node}:${path}`, label: baseName(path), data: { node, path } };
}

/**
 * An entry of the vault put among the words: its name, what it is called and its kind (its mark). What it holds is not
 * known here, so nothing of it is ever in a draft, on the clipboard or in a message.
 */
export function vaultChip(name: string, label: string, kind?: string): Chip {
  return { type: "vault", value: name, label: cleanVaultLabel(label) || name, data: kind ? { kind } : {} };
}

/** A name or a label as a link's words hold it (the hub's `link_words`): what would end them early escaped. */
const linkWords = (s: string): string => s.replace(/`/g, "%60").replace(/[\\[\]()]/g, "\\$&");

/** An entry of the vault as a message carries it: `[vault: GitHub (GITHUB)](pill-vault://GITHUB)`. */
export function vaultLink(name: string, label: string): string {
  const called = cleanVaultLabel(label);
  return `[vault: ${called && called !== name ? `${linkWords(called)} (${linkWords(name)})` : linkWords(name)}](pill-vault://${vaultPath(name)})`;
}

/**
 * Words with each vault chip's token written as a link, as a message goes: an agent on any harness reads what the entry
 * is called and the name to ask for it by, with nothing asked of the hub. Every other token stays.
 */
export function vaultsAsLinks(text: string): string {
  if (!text.includes("[[pill:vault:")) return text;
  let out = "";
  let at = 0;
  for (const tok of tokensIn(text)) {
    if (tok.t !== "vault") continue;
    out += text.slice(at, tok.start) + vaultLink(tok.name, tok.label);
    at = tok.end;
  }
  return out + text.slice(at);
}

/** A vault chip in a message, as `vaultLink` writes it. */
const VAULT_LINK = /\[vault: (?:\\.|[^\]\\\n])*\]\(pill-vault:\/\/[^)\s]+\)/g;

/**
 * Words without the vault chips in them, for what looks for a secret typed there (`looksSecret`): an entry's name
 * (`npm_PUBLISH_TOKEN_1`) has a secret's shape and is none.
 */
export function withoutVaultChips(text: string): string {
  let out = "";
  let at = 0;
  for (const tok of tokensIn(text)) {
    if (tok.t !== "vault") continue;
    out += `${text.slice(at, tok.start)} `;
    at = tok.end;
  }
  return (out + text.slice(at)).replace(VAULT_LINK, " ");
}

/** Every backslash escape taken back, as the hub's `unescape_link_words` does (`\"`, `\[`, `\(`, `\\`). */
const unescape = (s: string) => s.replace(/\\(.)/g, "$1");

/**
 * What a chip shown as a link reads as, from the label the hub wrote (`chip_plain` in the hub's `attach.rs`): its words
 * up to the last ` (` (the id or the path it names), escapes taken back; an entity's title after `kind: `, its quotes
 * off; a file's name after `file: `, a vault entry's after `vault: `. A label written plainly (`[Payments](pill-ref://…)`) reads as it is.
 */
export function chipLabel(raw: string, scheme: "ref" | "att" | "file" | "vault"): string {
  const cut = raw.lastIndexOf(" (");
  const head = unescape(cut >= 0 && raw.endsWith(")") ? raw.slice(0, cut) : raw);
  if (scheme === "ref") {
    const at = head.indexOf(": ");
    const title = at >= 0 && /^[a-z_]+$/.test(head.slice(0, at)) ? head.slice(at + 2) : head;
    return title.replace(/^"(.*)"$/s, "$1");
  }
  if (scheme === "vault") return head.startsWith("vault: ") ? head.slice(7) : head;
  return head.startsWith("file: ") ? head.slice(6) : head;
}

/** A hub link to an entity, an upload or a file, or a vault chip's: `[label](pill-ref://…)`, `![label](pill-att://…)`. */
const LINK = /(!?)\[((?:\\.|[^\]\\\n])*)\]\((pill-(ref|att|file|vault):\/\/[^)\s]+)\)/g;

/** A node's id as the record writes it (`files/fileLinks.ts`). */
const NODE_ID = /^nod_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;

/** One hub link as the composer's own token, so it comes back as a chip; null when it is not one the composer makes. */
function tokenOf(label: string, href: string, scheme: string): string | null {
  if (scheme === "ref") {
    const m = /^pill-ref:\/\/([a-z_]+)\/([a-z]+_[0-7][0-9A-HJKMNP-TV-Z]{25})\/?$/.exec(href);
    return m && kindOfId(m[2]!) === m[1] ? formatChip(refChip(m[1]!, m[2]!, chipLabel(label, "ref"))) : null;
  }
  if (scheme === "att") {
    const m = /^pill-att:\/\/(att_[0-7][0-9A-HJKMNP-TV-Z]{25})\/?$/.exec(href);
    return m ? formatChip(attChip(m[1]!, chipLabel(label, "att"))) : null;
  }
  if (scheme === "vault") {
    const name = vaultNameOf(href.slice("pill-vault://".length));
    return name ? formatChip(vaultChip(name, chipLabel(label, "vault"))) : null;
  }
  // As `files/fileLinks.ts` reads one: the node empty (the thread's own machine) or a node's id, the path whole, decoded
  // and with no control character. Anything else is no file link the hub wrote: left as written.
  const m = /^pill-file:\/\/([^/]*)\/(.+)$/.exec(href);
  if (!m || (m[1] && !NODE_ID.test(m[1]))) return null;
  let path: string;
  try {
    path = decodeURIComponent(m[2]!);
  } catch {
    return null;
  }
  return path && !/[\u0000-\u001f\u007f]/.test(path) ? formatChip(fileChip(m[1]!, path)) : null;
}

/**
 * The hub's links written back as the composer's tokens, outside code (a link quoted in code stays as written) and outside
 * a long paste, whose words are its own.
 */
export function linksAsTokens(text: string): string {
  if (!text.includes("](pill-")) return text;
  const swap = (s: string) => s.replace(LINK, (all, bang: string, label: string, href: string, scheme: string) => {
      const token = tokenOf(label, href, scheme);
      // A `!` typed right before a vault chip is the sentence's own.
      return token === null ? all : scheme === "vault" ? bang + token : token;
    });
  let out = "";
  let at = 0;
  for (const span of [...codeSpans(hidePastes(text)), ...sentPastes(text)].sort((a, b) => a.start - b.start)) {
    out += swap(text.slice(at, span.start)) + text.slice(span.start, span.end);
    at = span.end;
  }
  return out + swap(text.slice(at));
}

/** A quote's words cut to about `most` characters, for a title or a label (never the excerpt itself). */
export function shortQuote(text: string, most = 80): string {
  const one = text.replace(/\s+/g, " ").trim();
  return one.length > most ? `${one.slice(0, most - 1).trimEnd()}\u2026` : one;
}

/** A quote as the field's own clipboard carries it: self-delimiting, so words beside it never change what it is. */
export const QUOTE_CLIP = /\[\[pill:quote:([A-Za-z0-9_-]+)\]\]/g;

const b64url = (text: string) => {
  let bin = "";
  for (const b of new TextEncoder().encode(text)) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
};
const unb64url = (code: string) => {
  const bin = atob(code.replace(/-/g, "+").replace(/_/g, "/"));
  return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
};

/** A quote chip as the field's clipboard token (`QUOTE_CLIP`). */
export function quoteClip(c: Pick<Chip, "label" | "data">): string {
  return `[[pill:quote:${b64url(JSON.stringify({ e: c.label, c: String(c.data?.comment ?? "") }))}]]`;
}

/** A clipboard token's quote, or null when it is not one. */
export function readQuoteClip(code: string): Chip | null {
  try {
    const v = JSON.parse(unb64url(code)) as { e?: unknown; c?: unknown };
    return typeof v.e === "string" && v.e.trim() ? quoteChip(v.e, typeof v.c === "string" ? v.c : "") : null;
  } catch {
    return null;
  }
}

/** A passage quoted where it is put among the words: one line of it, and what the member says of it. */
export function quoteChip(excerpt: string, comment = ""): Chip {
  return { type: "quote", value: citationId(), label: excerptOf(excerpt), data: { comment: comment.replace(/\s*\n\s*/g, " ").trim() } };
}

/** A long paste's chip, by its id: what it is called (`Log, 84 lines`). Its words stay with the draft (`smartPaste.ts`). */
export function pasteChip(id: string, label: string, data: Record<string, unknown> = {}): Chip {
  return { type: "paste", value: id, label: cleanName(label) || "Pasted text", data };
}

/** What a paste chip is called, when this device holds the paste (`smartPaste.ts` `pasteInfo`). */
export interface PasteChipInfo {
  label: string;
}

/**
 * The editor's codec: its tokens written as the wire's, and read back, an entity's title from `titleOf`. A paste's
 * token is a chip only where this device holds that paste (`pasteOf`); any other stays the words it is.
 */
export function makeCodec(titleOf: (kind: string, id: string) => string = () => "", pasteOf?: (id: string) => PasteChipInfo | null) {
  /** Words with their tokens made chips in place. */
  const words = (out: Value, text: string) => {
    let at = 0;
    for (const tok of tokensIn(text)) {
      if (tok.t === "paste") {
        const info = pasteOf?.(tok.id);
        // A paste this device does not hold: its token stays words, read with the words around it.
        if (!info) continue;
        if (tok.start > at) out.push(text.slice(at, tok.start));
        out.push(pasteChip(tok.id, info.label));
        at = tok.end;
        continue;
      }
      if (tok.start > at) out.push(text.slice(at, tok.start));
      out.push(tok.t === "vault" ? vaultChip(tok.name, tok.label) : tok.t === "ref" ? refChip(tok.kind, tok.id, titleOf(tok.kind, tok.id)) : tok.t === "att" ? attChip(tok.id, tok.name) : fileChip(tok.node, tok.path));
      at = tok.end;
    }
    if (at < text.length) out.push(text.slice(at));
  };
  /** Words with their quotes (standalone blocks, as `serialize` writes them) and tokens made chips in place. */
  const blocks = (out: Value, text: string) => {
    let at = 0;
    // Each quote a chip on its own line: of the blank line `serialize` sets either side of it, one line break stays.
    for (const b of citationBlocks(text)) {
      let seg = text.slice(at, b.start);
      if (at > 0) seg = seg.replace(/^\n\n?/, "\n");
      if (seg !== "\n") seg = seg.replace(/\n\n$/, "\n");
      words(out, seg);
      out.push(quoteChip(b.excerpt, b.comment));
      at = b.end;
    }
    words(out, at > 0 ? text.slice(at).replace(/^\n\n?/, "\n") : text);
  };
  return {
    // A quote copied or dragged inside the field goes as its clipboard token; every other chip as the wire's.
    format: (token: Chip) => (token.type === "quote" ? quoteClip(token) : formatChip(token)),
    parse: (text: string): Value => {
      const out: Value = [];
      let at = 0;
      for (const m of text.matchAll(QUOTE_CLIP)) {
        const chip = readQuoteClip(m[1]!);
        if (!chip) continue;
        blocks(out, text.slice(at, m.index));
        out.push(chip);
        at = m.index! + m[0].length;
      }
      blocks(out, text.slice(at));
      return out;
    },
  };
}

export interface Serialized {
  text: string;
  refs: Array<{ kind: string; id: string }>;
  attachments: string[];
  /** A file on a node; one with no node (where the thread runs) names none: the hub takes no empty node. */
  files: Array<{ node?: string; path: string; name: string }>;
  /** Whether a chip still loads (an upload): not to be sent yet. */
  pending: boolean;
}

/** The value as the message goes: words with each chip's token in place, and what the chips name, each once. */
export function serialize(value: Value): Serialized {
  const refs: Serialized["refs"] = [];
  const attachments: string[] = [];
  const files: Serialized["files"] = [];
  const seen = new Set<string>();
  let pending = false;
  let text = "";
  // Right after a quote: what follows it starts after a blank line, so the quote stands on its own.
  let afterQuote = false;
  for (const s of value) {
    if (!isChip(s)) {
      if (afterQuote && s) {
        text += `\n\n${s.replace(/^\n+/, "")}`;
        afterQuote = false;
      } else text += s;
      continue;
    }
    if (s.status === "pending") {
      pending = true;
      continue;
    }
    if (s.type === "quote") {
      if (!s.label.trim()) continue;
      // A blank line before it, after the words or the quote before it.
      text = afterQuote ? `${text}\n\n` : text ? `${text.replace(/\n+$/, "")}\n\n` : text;
      text += formatChip(s);
      afterQuote = true;
      continue;
    }
    if (afterQuote) {
      text += "\n\n";
      afterQuote = false;
    }
    text += formatChip(s);
    if (s.type === "ref") {
      const kind = String(s.data?.kind ?? kindOfId(s.value) ?? "");
      if (!seen.has(`r:${s.value}`)) (seen.add(`r:${s.value}`), refs.push({ kind, id: s.value }));
    } else if (s.type === "att") {
      if (!seen.has(`a:${s.value}`)) (seen.add(`a:${s.value}`), attachments.push(s.value));
    } else if (s.type === "file") {
      const node = String(s.data?.node ?? "");
      const path = String(s.data?.path ?? "");
      if (!seen.has(`f:${node}:${path}`)) (seen.add(`f:${node}:${path}`), files.push({ ...(node ? { node } : {}), path, name: baseName(path) }));
    }
  }
  return { text, refs, attachments, files, pending };
}

/** What a serialized message carries, read back from its words alone (a queued message, a draft). */
export function carried(text: string): Omit<Serialized, "text" | "pending"> {
  return serialize(makeCodec().parse(text));
}

/** The editor's own offsets: each chip one place (U+FFFC), as `@ui-sdk/core/token-input` counts. */
export const CHIP_CHAR = "\uFFFC";

export function flat(value: Value): string {
  return value.map((s) => (isChip(s) ? CHIP_CHAR : s)).join("");
}

/** Where `after` differs from `before`: the part of `after` that is new (a paste's), by common start and end. */
export function changedSpan(before: Value, after: Value): Span {
  const a = flat(before);
  const b = flat(after);
  let start = 0;
  const most = Math.min(a.length, b.length);
  while (start < most && a.charCodeAt(start) === b.charCodeAt(start)) start++;
  let tail = 0;
  while (tail < most - start && a.charCodeAt(a.length - 1 - tail) === b.charCodeAt(b.length - 1 - tail)) tail++;
  return { start, end: b.length - tail };
}

/** The ids a paste brought, outside code (read across the whole text, so a paste inside backticks stays words). */
export function pastedIds(value: Value, span: Span, cap = PASTE_CAP) {
  return findIds(flat(value), { only: span, cap });
}

/**
 * The value with each id in `span` that resolved made a chip in its place: at most `cap`, never one in code, never one
 * that did not resolve (it stays the words it was).
 */
export function chipsForPaste(value: Value, span: Span, resolved: ReadonlyMap<string, Entity>, cap = PASTE_CAP): { value: Value; made: number } {
  const text = flat(value);
  const hits = findIds(text, { only: span, cap }).filter((f) => resolved.has(f.id));
  if (!hits.length) return { value, made: 0 };
  // Walk the value by offsets: words are cut around each hit, chips pass through whole.
  const out: Value = [];
  let hit = 0;
  let at = 0;
  for (const s of value) {
    if (isChip(s)) {
      out.push(s);
      at += 1;
      continue;
    }
    let from = 0;
    while (hit < hits.length && hits[hit]!.start < at + s.length) {
      const h = hits[hit]!;
      const local = h.start - at;
      if (local < from) {
        hit++;
        continue;
      }
      if (local > from) out.push(s.slice(from, local));
      const e = resolved.get(h.id)!;
      // Marked as a paste's: Backspace right after it gives the id back as the words it was.
      const c = refChip(h.kind, h.id, e.title);
      out.push({ ...c, data: { ...c.data, pasted: true } });
      from = local + (h.end - h.start);
      hit++;
    }
    if (from < s.length) out.push(s.slice(from));
    at += s.length;
  }
  return { value: out, made: hits.length };
}

/**
 * Where a quote goes in the field's words (the editor's offsets, a chip one place), null for the end: the caret's end (a
 * selection is never typed over), unless that stands inside a fenced block. Then after it all, or, where the last block
 * is never closed (it runs to the end), at its start, so the quote goes on its own line just before the code.
 */
export function quoteOffset(words: string, sel: Span | null): number | null {
  if (sel && !inOpenFence(words.slice(0, sel.end))) return sel.end;
  if (!inOpenFence(words)) return null;
  const spans = codeSpans(words);
  return spans.length ? spans[spans.length - 1]!.start : null;
}

/** Whether a caret after `before` sits inside a fenced code block left open: Enter there is a new line. */
export function inOpenFence(before: string): boolean {
  const spans = codeSpans(before);
  const last = spans[spans.length - 1];
  if (!last || last.end < before.length) return false;
  // A block that runs to the end is open unless its own last line closed it.
  const block = before.slice(last.start);
  if (!/^\s{0,3}(```|~~~)/.test(block)) return false;
  const fence = /^\s{0,3}([`~]{3,})/.exec(block)![1]!;
  const lines = block.split("\n");
  if (lines.length < 2) return true;
  const end = lines[lines.length - 1]!.trim();
  return !(end.startsWith(fence) && /^[`~]+$/.test(end) && end[0] === fence[0]);
}

/** Every bare entity id in words, outside code: to resolve ahead (a sent message drawn with chips). */
export function bareIds(text: string, cap = 50): string[] {
  return [...new Set(findIds(text, { cap }).map((f) => f.id))];
}

export { isChip };

/** The part of a value between two of the editor's offsets (a chip is one), as `@ui-sdk/core` slices it. */
export function sliceValue(value: Value, start: number, end = Infinity): Value {
  const out: Value = [];
  let at = 0;
  for (const s of value) {
    const len = isChip(s) ? 1 : s.length;
    const from = Math.max(start - at, 0);
    const to = Math.min(end - at, len);
    if (from < to) out.push(isChip(s) ? s : s.slice(from, to));
    at += len;
    if (at >= end) break;
  }
  return out;
}

/**
 * What a paste becomes once its ids resolve: the range it took, and that part again with each resolved id a chip in
 * its place (one undo step in the editor, so Cmd+Z gives the raw ids back). Null when nothing changes.
 */
export function pasteReplacement(value: Value, span: Span, resolved: ReadonlyMap<string, Entity>, cap = PASTE_CAP): { range: Span; content: Value; made: number } | null {
  const hits = findIds(flat(value), { only: span, cap }).filter((f) => resolved.has(f.id));
  if (!hits.length) return null;
  const { value: next } = chipsForPaste(value, span, resolved, cap);
  const shrink = hits.reduce((n, h) => n + (h.end - h.start - 1), 0);
  return { range: span, content: sliceValue(next, span.start, span.end - shrink), made: hits.length };
}

/** The chip just before an offset, or null. */
export function chipBefore(value: Value, offset: number): Chip | null {
  const s = sliceValue(value, offset - 1, offset)[0];
  return s && isChip(s) ? s : null;
}

/**
 * Words put in at a place in the field (`at`, the end when null), spaced from what is around them as typed words are: a
 * space before when the word before runs up to it, one after when the next word does. Dictation never glues words.
 */
export function spacedAt(words: string, at: Span | null, insert: string): string {
  const start = at?.start ?? words.length;
  const end = at?.end ?? words.length;
  const before = words.slice(0, start);
  const after = words.slice(end);
  const pre = before && !/\s$/.test(before) ? " " : "";
  const post = after && !/^\s/.test(after) ? " " : "";
  return `${pre}${insert}${post}`;
}

/**
 * Words written down after their message was sent (`thread/uploadSend.ts`), put where the caret stood at Send: at `caret`
 * in the flat words (each chip one place, `flat`), else at the end, spaced from what is around them as `insertText`
 * spaces words put in at the caret (`spacedAt`). Chips stay whole and in place; nothing given is changed.
 */
export function spliceDictated(value: Value, caret: number | null, words: string): Value {
  const said = words.trim();
  if (!said) return value.slice();
  const all = flat(value);
  const at = caret === null || caret < 0 || caret > all.length ? all.length : caret;
  const put = spacedAt(all, { start: at, end: at }, said);
  const out: Value = [];
  let pos = 0;
  let placed = false;
  for (const seg of value) {
    const len = isChip(seg) ? 1 : seg.length;
    if (!placed && at <= pos + len && (isChip(seg) ? at === pos : true)) {
      if (isChip(seg)) {
        out.push(put, seg);
      } else {
        const cut = at - pos;
        const joined = seg.slice(0, cut) + put + seg.slice(cut);
        out.push(joined);
      }
      placed = true;
    } else out.push(seg);
    pos += len;
  }
  if (!placed) {
    const last = out[out.length - 1];
    if (typeof last === "string") out[out.length - 1] = last + put;
    else out.push(put);
  }
  return out;
}

/** What `afterComposing` reads of the field's editor (`@ui-sdk/core`'s `TextEditorAdapter`). */
export interface ComposingEditor {
  composing(): boolean;
  subscribe(listener: (change: { type: string }) => void): () => void;
}

/**
 * Settles as `work` does, but never while an input method is composing a word (Japanese, Chinese, Korean): a chip's
 * answer (its upload kept, or nothing made of a pasted picture) redraws the words, and a redraw then wipes the
 * composition from under the member. It waits for the composition to end, the composed word in the field first.
 */
export function afterComposing<T>(work: Promise<T>, editor: () => ComposingEditor | undefined): Promise<T> {
  const composed = () =>
    new Promise<void>((done) => {
      const ed = editor();
      if (!ed?.composing()) return done();
      const off = ed.subscribe((change) => {
        if (change.type !== "compositionend") return;
        off();
        done();
      });
    });
  return work.then(
    (v) => composed().then(() => v),
    (e: unknown) => composed().then(() => Promise.reject(e)),
  );
}
