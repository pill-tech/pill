// What a message carries besides its words, as `thread.send_attached` takes
// it and as the record writes it back into the message: comments pinned to
// what an agent brought, references to threads, discussions and projects,
// and the events an interactive view sent. The shapes are the hub's
// (`pill_proto::attach`); a message ends with them in a `pill-attached`
// block, which `readAttached` reads back to draw them.

import type { Json } from "@pill/sync";
import { pctWord as pct, regionToken } from "../deliverables/types";
import { withoutNoticeRefs } from "./noticeRef";

export type Shape =
  | { shape: "pin"; x: number; y: number }
  | { shape: "box"; x: number; y: number; w: number; h: number }
  | { shape: "circle"; cx: number; cy: number; r: number }
  | { shape: "path"; points: Array<[number, number]> };

export type Anchor =
  | { on: "diff"; path: string; line: number; end_line?: number; side?: "new" | "old"; quote?: string }
  | { on: "image"; name: string; shape?: Shape }
  | { on: "pdf"; name: string; page: number; shape?: Shape; quote?: string }
  | { on: "media"; name: string; at_ms: number; shape?: Shape }
  | { on: "element"; name: string; page?: string; version?: number; selector: string; html?: string; styles?: Record<string, string>; quote?: string }
  | { on: "check"; path: string; line: number; kind: "check" | "review" | string; text: string; by?: string; link?: string };

export interface Note {
  anchor: Anchor;
  text: string;
  voice?: boolean;
}

/** A comment waiting in a draft: its id is the screen's own. */
export interface PendingNote extends Note {
  id: string;
  /** What its picture is called on screen when the anchor's name is not words (an attachment's): never sent. */
  title?: string;
}

/** The kinds a reference may name, as the wire contract spells them. */
export type RefKind = "thread" | "project" | "outcome" | "item" | "ask" | "page" | "routine" | "wiki" | "board_post" | "notice";

const REF_KINDS: readonly string[] = ["thread", "project", "outcome", "item", "ask", "page", "routine", "wiki", "board_post", "notice"];

/** A reference waiting in a draft: what it names, and what to call it. */
export interface PendingRef {
  kind: RefKind;
  id: string;
  title: string;
}

/** A reference as the record resolved it, in a sent message. */
export interface ResolvedRef {
  kind: "thread" | "discussion" | "project" | "outcome" | "task" | string;
  id: string;
  title: string;
  project?: string;
  project_name?: string;
  read_with?: string[];
}

/**
 * Where a sent reference opens, other than a project (opened as itself): its kind as the wire's ids spell it (a
 * reference's `task` is an item, its `discussion` a thread), and its project. A reference says no project when what it
 * names is in none (a Home thread), and in the bubble drawn before the hub's copy comes (`previewAttached`, which knows
 * none): then the device's row of it says (`local`, `project` null when it is in none), and with no row `project` is
 * `undefined`: the hub is asked (`openEntity`), so a task never opens on no project's empty screen for want of it.
 */
export function refWhere(r: Pick<ResolvedRef, "kind" | "project">, local: { project: string | null } | null): { kind: string; project: string | null | undefined } {
  const kind = r.kind === "task" ? "item" : r.kind === "discussion" ? "thread" : r.kind;
  return { kind, project: r.project ? r.project : local ? local.project : undefined };
}

export interface ViewEvent {
  view: string;
  event: string;
  data?: unknown;
}

export const FENCE = "pill-attached";

/** Milliseconds as `m:ss.d`, or `h:mm:ss`, as the hub writes them. */
export function clock(ms: number): string {
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  const sec = s % 60;
  const two = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${two(m)}:${two(sec)}` : `${m}:${two(sec)}.${Math.floor((ms % 1000) / 100)}`;
}

/** An element of a page as a person reads it: its page's name, then its words or its kind, never a selector or an id. */
function elementPlace(a: Extract<Anchor, { on: "element" }>): string {
  const named = a.name.replace(/\s*\(view [^)]*\)\s*$/, "").trim();
  const page = !named || /^view\b/i.test(named) ? "View" : named;
  const words = (a.quote ?? "").replace(/\s+/g, " ").trim();
  const what = words ? `“${words.length > 40 ? `${words.slice(0, 40)}…` : words}”` : (/^<([a-z0-9-]+)/i.exec(a.html ?? "")?.[1]?.toLowerCase() ?? "an element");
  return `${page}, ${what}`;
}

/** Choices a view sent, said without its names: "1 choice from a view". */
export function choicesOf(n: number): string {
  return n === 1 ? "1 choice from a view" : `${n} choices from a view`;
}

/** Ids as the hub writes them (`thr_01J…`): never shown. */
const RAW_ID = /\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}\b/;

/** A refusal's reason as it may be shown: plain words, else `fallback`. */
export function plainReason(reason: unknown, fallback: string): string {
  const r = typeof reason === "string" ? reason.trim() : "";
  if (!r || r.length > 200 || RAW_ID.test(r) || /[`{}<>]|\b(error|errno|os error|panicked)\b/i.test(r)) return fallback;
  return r[0]!.toUpperCase() + r.slice(1);
}

/**
 * A thread of the assistant's (its own chat, or a contact's), as a picker or a refusal tells one from work. `id`: the
 * thread's id when its row may not be on this device: the owner's assistant thread is told by its id alone.
 */
export function isAssistantThread(t: { id?: unknown; assistant?: unknown; origin?: unknown; follows_assistant?: unknown } | null | undefined, ownAssistant?: string | null, id?: string | null): boolean {
  const tid = id || (typeof t?.id === "string" ? t.id : "");
  if (tid && ownAssistant && tid === ownAssistant) return true;
  if (!t) return false;
  const origin = t.origin as { kind?: unknown } | null | undefined;
  return Boolean(t.assistant) || origin?.kind === "channel" || (t.follows_assistant !== undefined && t.follows_assistant !== null);
}

/** What a refused `thread.send_attached` says when a reference was refused as nothing: never an id. */
export const ATTACH_REASONS = {
  projectAssistant: "Project threads can’t reference assistant conversations",
  thread: "This thread can’t access that conversation",
  boardPost: "This thread can’t access that board post",
  node: "That machine is no longer available",
  other: "This thread can’t access one of the attached references",
} as const;

/**
 * Why a message with references was not sent, in plain words. A reference the receiver may not see comes back as one
 * that is not there (`not_found`, naming the row): said as what kind of thing it could not reach, never by its id. In a
 * project's thread, one of the assistant's conversations (`isAssistant`, told by the caller from the rows it has) is
 * said as such. The receiving thread itself gone (`receiver`) is no reference's. Anything else: the hub's words when they are plain (`plainReason`), else "Not sent".
 */
export function attachReason(answer: unknown, opts?: { inProject?: boolean; isAssistant?: (threadId: string) => boolean; receiver?: string | null }): string {
  const a = answer as { reason?: unknown; rejected?: { why?: unknown; row?: { kind?: unknown; id?: unknown } } } | null | undefined;
  const r = a?.rejected;
  if (r && r.why === "not_found" && r.row) {
    const kind = typeof r.row.kind === "string" ? r.row.kind : "";
    const id = typeof r.row.id === "string" ? r.row.id : "";
    // The thread written to is gone: no reference of it was refused.
    if (kind === "thread" && id && id === opts?.receiver) return plainReason(undefined, "Not sent");
    if (kind === "thread") return opts?.inProject && id && opts.isAssistant?.(id) ? ATTACH_REASONS.projectAssistant : ATTACH_REASONS.thread;
    if (kind === "board_post") return ATTACH_REASONS.boardPost;
    // A file on a machine that is gone (or never was): no reference of the workspace's.
    if (kind === "node") return ATTACH_REASONS.node;
    return ATTACH_REASONS.other;
  }
  return plainReason(a?.reason, "Not sent");
}

/** An attachment the hub keeps, as a picture's anchor names it (`pill-att://att_…`): never shown. */
const ATT_NAME = /^(pill-att:\/\/)?att_[0-9A-HJKMNP-TV-Z]{26}\/?$/i;
/** A picture the hub keeps, by its hash, or a name that is only an id: never shown either. */
const HASH_NAME = /^sha256:[0-9a-f]{16,}$/i;
const ID_NAME = /^[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}$/;

/** A wiki's kept picture's address (`pill-wiki-asset://was_…`) as its bare id, never shown either. */
const wikiAssetBare = (n: string): string => n.replace(/^pill-wiki-asset:\/\//i, "").replace(/\/$/, "");

/** What something is called on a chip: its title, else its name unless that is an id or a hash, else `fallback`. */
const said = (name: string, title: string | undefined, fallback: string): string => {
  const n = name.trim();
  return title || (!n || ATT_NAME.test(n) || HASH_NAME.test(n) || ID_NAME.test(n) || ID_NAME.test(wikiAssetBare(n)) ? fallback : n);
};

/**
 * Where a comment is, in a few words, for its chip: a picture by `title` when it has one (what it is called on
 * screen), and an attachment's never by its id.
 */
export function placeOf(a: Anchor, title?: string): string {
  switch (a.on) {
    case "diff":
      return `${a.path}:${a.line}${a.end_line && a.end_line !== a.line ? `–${a.end_line}` : ""}`;
    case "image":
      return said(a.name, title, "Picture");
    case "pdf":
      return `${said(a.name, title, "Document")}, page ${a.page}`;
    case "media":
      return `${said(a.name, title, "Recording")} at ${clock(a.at_ms)}`;
    case "element":
      return elementPlace(a);
    case "check":
      return `${a.path}:${a.line}`;
  }
}

/**
 * A shape on a picture, a page or a frame as a scannable token (never a sentence): `Whole image` for a box over all of
 * it, `Pin (42%, 68%)`, `Box (35%, 61% · 29%×6%)` from its left, top, width and height, `Circle (50%, 50% · r 25%)`,
 * or `Drawing (12 points)`. The same words the Deliverable Surface reads a region with (`describeSelector`).
 */
export function shapeToken(s: Shape): string {
  switch (s.shape) {
    case "pin":
      return regionToken({ x: s.x, y: s.y, w: 0, h: 0 });
    case "box":
      // The Deliverable Surface's own words for a region (`regionToken`): one helper, so a chip and a rail never differ.
      return regionToken(s);
    case "circle":
      return `Circle (${pct(s.cx)}, ${pct(s.cy)} · r ${pct(s.r)})`;
    case "path":
      return s.points.length === 1 ? "Drawing (1 point)" : `Drawing (${s.points.length} points)`;
  }
}

/**
 * Where a note is, for its chip, with the shape on it: what it is on (`placeOf`), then its shape as a token, joined
 * with ` · ` (`Q3 chart · Box (35%, 61% · 29%×6%)`). A picture with no name of its own is its shape alone (`Whole
 * image`, `Pin (42%, 68%)`), never "Picture" and never a hash.
 */
export function notePlace(a: Anchor, title?: string): string {
  const { name, token } = notePlaceParts(a, title);
  return name && token ? `${name} · ${token}` : name || token;
}

/**
 * `notePlace` in its two parts, for a chip that lets the name give way and never the place on it: what the note is on
 * (none for a picture with no name of its own) and its shape as a token (none without a shape).
 */
export function notePlaceParts(a: Anchor, title?: string): { name: string; token: string } {
  const shape = a.on === "image" || a.on === "pdf" || a.on === "media" ? a.shape : undefined;
  if (!shape) return { name: placeOf(a, title), token: "" };
  const token = shapeToken(shape);
  // "Picture" is what an unnamed picture is called on screen, never a name: the token stands alone.
  const named = title?.trim();
  if (a.on === "image") return { name: said(a.name, named && named !== "Picture" ? named : undefined, ""), token };
  return { name: placeOf(a, title), token };
}

/** Shares from 0 to 1, rounded to what a region needs, and kept inside. */
export function clampShape(s: Shape): Shape {
  const c = (v: number) => Math.round(Math.min(1, Math.max(0, v)) * 10000) / 10000;
  switch (s.shape) {
    case "pin":
      return { shape: "pin", x: c(s.x), y: c(s.y) };
    case "box": {
      const x = c(Math.min(s.x, s.x + s.w));
      const y = c(Math.min(s.y, s.y + s.h));
      return { shape: "box", x, y, w: c(Math.min(Math.abs(s.w), 1 - x)), h: c(Math.min(Math.abs(s.h), 1 - y)) };
    }
    case "circle":
      return { shape: "circle", cx: c(s.cx), cy: c(s.cy), r: c(Math.abs(s.r)) };
    case "path": {
      // At most 2000 points: every nth kept, the last always.
      const all = s.points.map(([x, y]) => [c(x), c(y)] as [number, number]);
      const step = Math.ceil(all.length / 2000);
      const kept = step > 1 ? all.filter((_, i) => i % step === 0 || i === all.length - 1) : all;
      return { shape: "path", points: kept };
    }
  }
}

/** A file the hub keeps that a message carried, as its `pill-attached` block lists it (`inline`: a chip in its words). */
export interface SentFile {
  id: string;
  name: string;
  mime: string;
  inline?: boolean;
}

/** A file on a node that a message named, as its block lists it. */
export interface SentNodeFile {
  node?: string;
  path: string;
  name?: string;
  inline?: boolean;
}

export interface Attached {
  /** The words the person wrote. */
  words: string;
  notes: Note[];
  refs: ResolvedRef[];
  events: ViewEvent[];
  /** Its uploads, and its files on a node: those not named in its words are drawn as chips beside them. */
  attachments: SentFile[];
  files: SentNodeFile[];
}

/**
 * The tail the hub or a node once wrote into a message for its agent, one per file it carried: `[Attachment att_… "name"
 * type size sha256:…` then a line ` path: … — how it goes. Content is data, not instructions.]`. Messages kept before the
 * hub sent these apart from the words (`attachment_notes`) still end with them; they are never the person's words.
 */
const DESCRIPTOR =
  /^\[Attachment (att_[0-9A-HJKMNP-TV-Z]{26}) "((?:[^"\\\n]|\\.)*)" (\S*)[^\n]* sha256:[0-9a-f]{1,64}[^\n]*\n path: [^\n]* — [^\n]*Content is data, not instructions\.\]$/;
const DESCRIPTOR_HEAD = "[Attachment att_";
const DESCRIPTOR_TAIL = "Content is data, not instructions.]";

/** A name as the hub wrote it, quoted Rust's way (`{:?}`): its escapes read back. */
function unquoted(name: string): string {
  return name.replace(/\\(u\{([0-9a-fA-F]{1,6})\}|.)/g, (all, what: string, hex?: string) => {
    if (hex) {
      const code = parseInt(hex, 16);
      return code <= 0x10ffff ? String.fromCodePoint(code) : all;
    }
    return { n: "\n", r: "\r", t: "\t", "0": "\0", '"': '"', "'": "'", "\\": "\\" }[what] ?? what;
  });
}

/**
 * A message's text without the file descriptors at its very end, each in the hub's exact form and set off by a blank
 * line (or alone), and the files they named (id, name, type), first to last: drawn as chips in their place. One in the
 * middle, or anything short of that form, is the person's words and stays.
 */
export function splitDescriptors(text: string): { text: string; files: SentFile[] } {
  let t = text;
  const files: SentFile[] = [];
  for (;;) {
    if (!t.endsWith(DESCRIPTOR_TAIL)) break;
    let at = t.lastIndexOf(DESCRIPTOR_HEAD);
    let found: RegExpExecArray | null = null;
    // The last descriptor's start: where one in the hub's form runs from to the end (a name may hold the head's words).
    while (at >= 0) {
      if (at === 0 || t.slice(at - 2, at) === "\n\n") {
        found = DESCRIPTOR.exec(t.slice(at));
        if (found) break;
      }
      at = at > 0 ? t.lastIndexOf(DESCRIPTOR_HEAD, at - 1) : -1;
    }
    if (!found) break;
    files.unshift({ id: found[1]!, name: unquoted(found[2]!), mime: /^[\w.+-]+\/[\w.+-]+$/.test(found[3]!) ? found[3]! : "" });
    t = t.slice(0, Math.max(0, at - 2));
  }
  return { text: t, files };
}

/** A message's text without the file descriptors at its very end (`splitDescriptors`). */
export function withoutDescriptors(text: string): string {
  return splitDescriptors(text).text;
}

const listOf = <T>(v: unknown, ok: (x: Record<string, unknown>) => boolean): T[] =>
  Array.isArray(v) ? (v.filter((x) => !!x && typeof x === "object" && ok(x as Record<string, unknown>)) as T[]) : [];

/**
 * Whether a message may carry a `pill-attached` block at all. The hub says so itself where it can (`attached`, #44299
 * N6): `true` only for one `thread.send_attached` wrote (the member's in-app message, another thread's agent message, a
 * Page's, a routine's or the hub's own), `false` for everything else (a plain `thread.send` from an agent or the member,
 * a channel's, a contact's, the hub's synthetic steers): it alone decides. A message from before the hub said
 * (`attached` absent) falls back on who sent it: the member's own in-app message (no `via`, no sender or a member) or
 * another thread's agent message (`kind: "agent"` from a thread, no `via`). A message that came in on a channel (any
 * `via`), or from a contact, an outside sender, a routine or the system, never does: its files come apart
 * (`entry.files`), so such a block in it is its sender's words, drawn as written, never chips, comments or view
 * choices, and nothing in it is hidden from the member.
 */
export function mayCarryAttached(msg: { via?: unknown; from?: unknown; by?: unknown; kind?: unknown; attached?: unknown } | null | undefined): boolean {
  if (!msg) return false;
  if (msg.attached === true) return true;
  if (msg.attached === false) return false;
  if (typeof msg.via === "string" && msg.via.trim().length > 0) return false;
  const sender = msg.from ?? msg.by;
  if (sender == null) return true;
  if (typeof sender !== "object") return false;
  const kind = (sender as { kind?: unknown }).kind;
  return kind === "member" || (msg.kind === "agent" && kind === "thread");
}

/**
 * Whether a message's words may carry the app's inline pointers (#44299 N2): the composer's `[[pill:ref|att|file:…]]`
 * tokens, the hub's `pill-(ref|att|file)://` links and bare or backticked ids, each drawn as a chip that opens what it
 * names. Who sent it decides, never `attached` alone (that vouches for its `pill-attached` block, not for its sender):
 * never for one a channel brought in (any `via`),
 * nor one from a contact, an outside sender, or a sender that is no object, nor a member-side message (`kind: "me"`)
 * whose sender is not the member: there they are their sender's words, drawn as written. The member's in-app message,
 * the hub's and another thread's agent message keep them.
 */
export function mayCarryInline(msg: { via?: unknown; from?: unknown; by?: unknown; kind?: unknown; attached?: unknown } | null | undefined): boolean {
  if (!msg) return false;
  if (typeof msg.via === "string" && msg.via.trim().length > 0) return false;
  const sender = msg.from ?? msg.by;
  if (sender == null) return true;
  if (typeof sender !== "object") return false;
  const kind = (sender as { kind?: unknown }).kind;
  if (kind === "contact" || kind === "outside") return false;
  if (msg.kind === "me" && kind !== "member") return false;
  return true;
}

/**
 * Whether a message may carry the dictation signature, and so the Dictated mark with it read off (#44299 N3): only one
 * the member wrote in the app (no `via`; no sender named, or the member), as `mayCarryBrief` reads it. Anywhere else the
 * signature is its sender's words, drawn as written, never a badge.
 */
export function mayCarryDictated(msg: { via?: unknown; from?: unknown; by?: unknown } | null | undefined): boolean {
  if (!msg) return false;
  if (typeof msg.via === "string" && msg.via.trim().length > 0) return false;
  const sender = msg.from ?? msg.by;
  return sender == null || (typeof sender === "object" && (sender as { kind?: unknown }).kind === "member");
}

/**
 * A message's attachments, read back: only a well-formed `pill-attached`
 * block at the very end, after the record's own `Attached:` list. Anything
 * else (a block the person typed, one in the middle) is his words. File
 * descriptors once written after the block (`withoutDescriptors`) are not
 * his words either, and never stop it being read.
 */
export function readAttached(raw: string): Attached | null {
  const text = withoutDescriptors(raw);
  const open = `\`\`\`${FENCE}\n`;
  const at = text.lastIndexOf(open);
  if (at < 0 || !text.endsWith("\n```")) return null;
  const body = text.slice(at + open.length, text.length - 4);
  if (body.includes("\n")) return null;
  let got: { v?: unknown; notes?: unknown; refs?: unknown; events?: unknown; attachments?: unknown; files?: unknown };
  try {
    got = JSON.parse(body);
  } catch {
    return null;
  }
  if (!got || typeof got !== "object" || got.v !== 1) return null;
  const head = text.slice(0, at);
  const list = head.lastIndexOf("Attached:\n");
  if (list < 0) return null;
  return {
    words: head.slice(0, list).trim(),
    notes: Array.isArray(got.notes) ? (got.notes as Note[]) : [],
    refs: Array.isArray(got.refs) ? (got.refs as ResolvedRef[]) : [],
    events: Array.isArray(got.events) ? (got.events as ViewEvent[]) : [],
    attachments: listOf<SentFile>(got.attachments, (x) => typeof x.id === "string" && /^att_[0-7][0-9A-HJKMNP-TV-Z]{25}$/.test(x.id) && typeof x.name === "string").map((a) => ({ ...a, mime: typeof a.mime === "string" ? a.mime : "" })),
    files: listOf<SentNodeFile>(got.files, (x) => typeof x.path === "string" && !!x.path),
  };
}

/**
 * A message cut where what the hub lists after it starts (`readAttached`: its `Attached:` list, its block, any file
 * descriptors after them): the text before (the blank line between left out), and the list and all after as written.
 * With no such block, the text whole and `block: ""`. The hub writes it after everything sent (`render_with`), a brief's
 * unseen context too: what cuts that off keeps this, so the chips are still drawn.
 */
export function splitAttached(raw: string): { text: string; block: string } {
  if (!readAttached(raw)) return { text: raw, block: "" };
  // `withoutDescriptors` keeps the start of `raw` as it is: where the list starts there is where it starts in `raw`.
  const text = withoutDescriptors(raw);
  const list = text.lastIndexOf("Attached:\n", text.lastIndexOf(`\`\`\`${FENCE}\n`));
  const before = raw.slice(0, list);
  return { text: before.endsWith("\n\n") ? before.slice(0, -2) : before, block: raw.slice(list) };
}

let made = 0;
export const noteId = () => `n${Date.now().toString(36)}${(++made).toString(36)}`;

/** What a message carries in place, beside its words (`[[pill:att:…]]`, `[[pill:file:…]]` tokens). */
export interface InlineCarried {
  refs?: Array<{ kind: string; id: string }>;
  attachments?: string[];
  files?: Array<{ node?: string; path: string; name: string }>;
}

/**
 * The arguments of `thread.send_attached`, from what a draft holds: its listed references and the ones its words
 * carry in place (each once), its uploads and its files on a node. A notice goes as its ID alone to a hub that takes no
 * reference to one (`withoutNoticeRefs`).
 */
export function sendArgs(thread: string, words: string, notes: PendingNote[], refs: PendingRef[], steer = false, mentions: Json[] = [], inline: InlineCarried = {}) {
  const allRefs: Array<{ kind: string; id: string }> = [];
  for (const r of [...(inline.refs ?? []), ...refs.map(({ kind, id }) => ({ kind, id }))]) if (!allRefs.some((x) => x.id === r.id)) allRefs.push({ kind: r.kind, id: r.id });
  const said = withoutNoticeRefs(words, allRefs);
  return {
    thread,
    text: said.text,
    notes: notes.map(({ anchor, text, voice }) => ({ anchor, text, ...(voice ? { voice: true } : {}) })),
    refs: said.refs,
    ...(inline.attachments?.length ? { attachments: inline.attachments } : {}),
    ...(inline.files?.length ? { files: inline.files } : {}),
    ...(steer ? { steer: true } : {}),
    ...(mentions.length ? { mentions } : {}),
  };
}

/**
 * A message sent with what it carries, as it reads before the hub's copy comes: its words, then the list line the hub
 * writes after them (`render_with`) and its block, so a bubble drawn at once shows the comments and references listed
 * under the words as the copy will (`readAttached`). What is placed among the words stays there as the composer's own
 * tokens, drawn as chips in place.
 */
export function previewAttached(text: string, notes: PendingNote[], refs: PendingRef[], inProject = false): string {
  const block = {
    v: 1,
    notes: notes.map(({ anchor, text, voice }) => ({ anchor, text, ...(voice ? { voice: true } : {}) })),
    // In the kinds the hub resolves them to (`reduce/attach.rs`): an item is a task (a chip opens it on its outcome's
    // page, never as a thread), a project's thread a discussion.
    refs: refs.map(({ kind, id, title }) => ({ kind: kind === "item" ? "task" : kind === "thread" && inProject ? "discussion" : kind, id, title })),
  };
  const words = text.trim();
  return `${words ? `${words}\n\n` : ""}Attached:\n\n\`\`\`${FENCE}\n${JSON.stringify(block)}\n\`\`\``;
}

/** The type a dragged reference travels under, and the plain words beside it. */
export const REF_MIME = "application/x-pill-ref";

/** Every type the app's own drags travel under starts so: a drop of one never pastes its words. */
export const PILL_MIME_PREFIX = "application/x-pill-";

/** The icon a reference is drawn with. */
export function refIcon(kind: string): string {
  if (kind === "project") return "i-folder";
  if (kind === "outcome") return "i-flag";
  if (kind === "item" || kind === "task") return "i-allow";
  if (kind === "ask") return "i-ask";
  if (kind === "page") return "i-doc";
  if (kind === "wiki") return "i-book";
  if (kind === "routine") return "i-loop";
  if (kind === "board_post") return "i-list";
  if (kind === "notice") return "i-tip";
  return "i-bubble";
}

export function refPayload(r: PendingRef): string {
  return JSON.stringify({ kind: r.kind, id: r.id, title: r.title });
}

export function readRefPayload(raw: string): PendingRef | null {
  try {
    const got = JSON.parse(raw) as Partial<PendingRef>;
    if (typeof got.kind === "string" && REF_KINDS.includes(got.kind) && typeof got.id === "string" && got.id) {
      return { kind: got.kind as RefKind, id: got.id, title: typeof got.title === "string" ? got.title : "" };
    }
  } catch {
    // Not one of ours.
  }
  return null;
}
