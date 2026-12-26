// The composer's message history: Up in an empty composer (or with the caret at its very start) brings back the
// member's own last message in this thread, Up again the one before, Down the next, and Down past the newest (or
// Escape) gives back what was being written. Pure: what the history holds (`collectThreadHistory`), whether a key is
// the history's at all (`historyBlocked`) and what it does (`historyKey`), so the tests read them as they are.

import type { Row } from "@pill/sync";
import type { Turn } from "./blocks";
import type { Pending } from "./pending";
import { drawnAsSent, isInlineQueued } from "./pending";
import { CONTEXT_MARK, mayCarryBrief, splitBrief, stripBriefContext } from "./brief";
import { mayCarryAttached, mayCarryDictated, mayCarryInline, readAttached, splitDescriptors } from "../attach/format";
import { withoutCitations } from "../dictation/cite";
import { withoutDictationSignature } from "../dictation/signature";
import { chipLabel } from "../attach/userText";
import { codeSpans, kindOfId } from "../attach/entityIds";
import { hidePastes, sentPastes, sentPastesAsTokens } from "./sentPaste";
import type { PasteWords } from "./sentPaste";
import { attChip, fileChip, formatChip, refChip, vaultChip, vaultNameOf } from "./composerModel";

/** What the thread holds that the history is read from. */
export interface HistorySource {
  thread: string;
  /** The member on this device: only their own messages are recalled. */
  member: string | null | undefined;
  /** The transcript as loaded, oldest first. */
  turns: readonly Turn[];
  /** Sent from here and not in the transcript yet (`pendingFor`), oldest first. */
  sentAhead?: readonly Pending[];
  /** The thread's queue, as its row holds it. */
  queued?: readonly Row[];
  /** The queued message whose copy the transcript already has (`aheadOfQueue`): not counted twice. */
  ahead?: string | null;
  /** The key of the turn that carries a brief (`briefTurn`): only its words are recalled. */
  briefKey?: string | null;
  /** Takes the ask a thread was opened about out of a message's words (`stripAskContext`), when there is one. */
  stripAsk?: ((text: string) => string) | null;
  /**
   * The member's own messages the hub gave (`thread.member_messages`), in any order, raw as the hub keeps them: those
   * of a long thread the transcript window on screen does not reach. A loaded turn of the same `seq` is read instead.
   */
  remote?: readonly RemoteHistoryMessage[];
  /** The piece of the thread's first message when the thread's start is not loaded (`first_message_seq`): its brief is taken off as `briefKey`'s is. */
  remoteBriefSeq?: number | null;
  /** Only the transcript's messages numbered below this piece, and none sent from here or queued: an older page. */
  before?: number | null;
  /** What each long paste's id stands for in the pages read so far (`sentPastesAsTokens`): kept by the caller from one to the next. */
  named?: Map<string, string>;
}

/** One of the member's own messages as the hub gave it (`thread.member_messages`): its transcript piece and words. */
export interface RemoteHistoryMessage {
  seq: number;
  text: string;
  /** The channel it came in on, when the hub says (a member's own message sent from a channel): no brief, no block read. */
  via?: string;
  /** Whether `thread.send_attached` wrote it, when the hub says (#44299 N5): its block is read only then. */
  attached?: boolean;
}

/** The history, and the transcript piece of the oldest message in it (`null`: none of the transcript's). */
export interface HistoryPage {
  items: string[];
  oldestSeq: number | null;
  /** The long pastes the items' chips name (`[[pill:paste:<id>]]`): held by the composer as one is brought back. */
  pastes?: PasteWords[];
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

/**
 * A message as the member wrote it, ready to be written again: the ask it was opened about, its brief, the comments
 * and references listed after it, the dictation signature and the passages it quotes (wherever they stand) taken off, the hub's links made the composer's tokens.
 * `allowBrief` false (`mayCarryBrief`) and `allowAttached` false (`mayCarryAttached`): a message that came in on a
 * channel, whose brief mark or block (or file descriptors at its end) is its sender's words, recalled as written.
 * `allowInline` false (`mayCarryInline`): its `pill-*://` links stay as written, never made the composer's tokens.
 * `allowDictated` false (`mayCarryDictated`): a dictation signature in it is its sender's words, kept.
 * Each long paste comes back as its chip's token, where `allowInline`; `onPastes` is told those pastes, and `named` keeps
 * two of one id apart across messages (`sentPastesAsTokens`).
 */
export function recallable(
  raw: string,
  opts: { brief?: boolean; stripAsk?: ((text: string) => string) | null; allowBrief?: boolean; allowAttached?: boolean; allowInline?: boolean; allowDictated?: boolean; named?: Map<string, string>; onPastes?: (pastes: PasteWords[]) => void } = {},
): string {
  let words = opts.stripAsk ? opts.stripAsk(raw) : raw;
  // A message with what goes unseen with a brief (`CONTEXT_MARK`) is a briefed first message wherever it is (queued,
  // drawn as sent): its brief and all after it come off too, never into the field.
  if (opts.allowBrief !== false && (opts.brief || words.includes(`\n\n${CONTEXT_MARK}`))) {
    const b = splitBrief(words);
    words = b ? b.words : stripBriefContext(words).shown;
  }
  // Its words alone, as the transcript draws them (`blocks.ts`): file descriptors an older node wrote after them never
  // come back; in one that may carry no block they are its sender's words (#44299 N1).
  if (opts.allowAttached !== false) words = splitDescriptors(words).text;
  const att = opts.allowAttached !== false ? readAttached(words) : null;
  if (att) words = att.words;
  // A dictated message's signature is the agent's: recalled, the words come back as they were written.
  if (opts.allowDictated !== false) words = withoutDictationSignature(words);
  words = withoutCitations(words);
  if (opts.allowInline === false) return words.trim();
  const read = sentPastesAsTokens(words, opts.named);
  if (read.pastes.length) opts.onPastes?.(read.pastes);
  return linksAsTokens(read.text).trim();
}

/** Whether a queued message is the member's own. */
const ownQueued = (q: Row, me: string | null | undefined) => {
  const by = q.by as Row | null | undefined;
  return !!me && by?.kind === "member" && typeof by.member === "string" && by.member === me;
};

/**
 * Whether a message drawn as sent is the member's own: one this device sent has no `by`; one that stands for a queued
 * row (`handed`, `took`) is the member's only where that row says so, never a contact's or another member's.
 */
const ownPending = (p: Pending, me: string | null | undefined) => {
  const by = p.by;
  if (!by) return true;
  return !!me && by.kind === "member" && typeof by.member === "string" && by.member === me;
};

/** Whether a transcript turn is the member's own message (`ownMessage` in `blocks.ts`, kept here so this stays pure). */
const ownTurn = (from: Row | null | undefined, me: string | null | undefined) => !!me && from?.kind === "member" && typeof from.member === "string" && from.member === me;

/**
 * The member's own messages in the thread, oldest first: the transcript's, then those sent from here and not in it
 * yet, then those still queued. Never a system row, an agent's, or another person's. Empty ones (a photo alone) are
 * left out, and a message the same as the one before it counts once, so every step shows something new.
 */
export function collectThreadHistory(src: HistorySource): string[] {
  return collectThreadHistoryPage(src).items;
}

/**
 * `collectThreadHistory`, with the hub's pages of the member's messages (`remote`) merged in by transcript piece, and
 * the piece of the oldest message it holds (`oldestSeq`), from which an older page is asked for.
 */
export function collectThreadHistoryPage(src: HistorySource): HistoryPage {
  const out: string[] = [];
  const pastes: PasteWords[] = [];
  const named = src.named ?? new Map<string, string>();
  let oldestSeq: number | null = null;
  // Whether it may carry a brief and a block (`mayCarryBrief`, `mayCarryAttached`): never one that came in on a channel.
  // So too its inline links and its dictation signature (`mayCarryInline`, `mayCarryDictated`, #44299 N2/N3).
  type Carries = { allowBrief: boolean; allowAttached: boolean; allowInline: boolean; allowDictated: boolean };
  const carries = (m: { via?: unknown; from?: unknown; by?: unknown; kind?: unknown; attached?: unknown }): Carries => ({
    allowBrief: mayCarryBrief(m),
    allowAttached: mayCarryAttached(m),
    allowInline: mayCarryInline(m),
    allowDictated: mayCarryDictated(m),
  });
  const add = (raw: string, may: Carries, brief = false, seq: number | null = null) => {
    const words = recallable(raw, { brief, stripAsk: src.stripAsk, ...may, named, onPastes: (more) => void pastes.push(...more.filter((p) => !pastes.some((x) => x.id === p.id))) });
    if (!words.trim()) return;
    if (seq !== null && (oldestSeq === null || seq < oldestSeq)) oldestSeq = seq;
    if (out[out.length - 1] === words) return;
    out.push(words);
  };
  const before = src.before ?? null;
  const below = (seq: number) => before === null || (Number.isFinite(seq) && seq < before);
  const isBrief = (key: string, seq: number) => (!!src.briefKey && key === src.briefKey) || (src.remoteBriefSeq != null && seq === src.remoteBriefSeq);
  // The transcript's, by piece: a loaded turn stands for the hub's copy of the same message.
  const said = new Map<number, { raw: string; key: string; may: Carries }>();
  // A turn with no piece's number in its key (none the reader makes): kept after the rest, in its order.
  const loose: Array<{ raw: string; key: string; may: Carries }> = [];
  for (const m of src.remote ?? []) {
    const seq = Number(m.seq);
    if (!Number.isFinite(seq) || typeof m.text !== "string" || !below(seq)) continue;
    // As the hub keeps it: its file descriptors come off where it may carry a block (`recallable`), never else.
    said.set(seq, { raw: m.text, key: `m${seq}`, may: carries({ via: m.via, attached: m.attached }) });
  }
  for (const t of src.turns) {
    if (t.kind !== "me" || !ownTurn(t.from, src.member)) continue;
    const seq = /^m\d+$/.test(t.key) ? Number(t.key.slice(1)) : NaN;
    if (Number.isFinite(seq)) {
      if (below(seq)) said.set(seq, { raw: t.text, key: t.key, may: carries(t) });
    } else if (before === null) loose.push({ raw: t.text, key: t.key, may: carries(t) });
  }
  for (const [seq, m] of [...said.entries()].sort((a, b) => a[0] - b[0])) add(m.raw, m.may, isBrief(m.key, seq), seq);
  for (const m of loose) add(m.raw, m.may, isBrief(m.key, NaN));
  const page = (): HistoryPage => ({ items: out, oldestSeq, ...(pastes.length ? { pastes } : {}) });
  if (before !== null) return page();
  // Not in the transcript yet: those drawn as sent and those still queued, by when each was sent (a message waiting
  // in the queue may be older than one drawn as sent since). One with no time keeps its place after the rest.
  const drawn = src.sentAhead ?? [];
  // Drawn as sent: the member's own only, each read by where it came from (a handed channel message is its sender's words).
  const tail: Array<{ text: string; at: number; may: Carries }> = drawn
    .filter((p) => ownPending(p, src.member))
    .map((p) => ({ text: p.text, at: p.at, may: carries({ ...p, kind: "me" }) }));
  for (const q of src.queued ?? []) {
    if (!ownQueued(q, src.member) || drawnAsSent(drawn as Pending[], q) || String(q.id) === src.ahead || isInlineQueued(q, src.thread)) continue;
    tail.push({ text: typeof q.text === "string" ? q.text : "", at: Number(q.at), may: carries(q) });
  }
  const when = (at: number) => (Number.isFinite(at) ? at : Infinity);
  for (const m of tail.map((m, i) => ({ ...m, i })).sort((a, b) => when(a.at) - when(b.at) || a.i - b.i)) add(m.text, m.may);
  return page();
}

// ─────────────────────────────────────────────────────────────────────────────────────────────── the keys

/** Where the caret stands in the field (`EditorApi.caretPosition`). */
export interface Caret {
  /** No words selected, a caret only. */
  collapsed: boolean;
  /** Nothing in the field. */
  empty: boolean;
  /** The caret before everything. */
  atStart: boolean;
  /** On the field's first line as drawn (a wrapped line counts as more than one). */
  atFirstLine: boolean;
  /** On its last line as drawn. */
  atLastLine: boolean;
  /** A caret after everything, where a message brought back puts it. */
  atEnd: boolean;
}

/**
 * Where a caret at `caret` stands in `words` (the field's words, a chip one place). A line break before (after) it
 * says at once it is not on the first (last) line, nothing before (after) it that it is; between, the caret's drawn
 * box against the field's first and last drawn lines tells a wrapped line. With nothing drawn to measure (no layout),
 * a line with no break is taken as one line.
 */
export function caretAt(words: string, sel: { start: number; end: number } | null, measure: { caret: (offset: number) => { y: number; height: number } | null; bounds: () => { top: number; bottom: number } | null }): Caret {
  const empty = words.length === 0;
  if (!sel) return { collapsed: empty, empty, atStart: empty, atFirstLine: empty, atLastLine: empty, atEnd: empty };
  const collapsed = sel.start === sel.end;
  const at = Math.min(Math.max(sel.start, sel.end), words.length);
  const before = words.slice(0, at);
  const after = words.slice(at);
  let atFirstLine = !before.includes("\n");
  let atLastLine = !after.includes("\n");
  if ((atFirstLine && before) || (atLastLine && after)) {
    const r = measure.caret(at);
    const b = r && r.height ? measure.bounds() : null;
    if (r && b) {
      const half = r.height / 2;
      if (atFirstLine && before) atFirstLine = r.y - b.top < half;
      if (atLastLine && after) atLastLine = b.bottom - (r.y + r.height) < half;
    }
  }
  return { collapsed, empty, atStart: at === 0 && collapsed, atFirstLine, atLastLine, atEnd: collapsed && at === words.length };
}

/** What was being written when the history was entered: given back on the way out. */
export interface Stash {
  text: string;
  tagPicks: string[];
}

export interface HistoryState {
  /** The message shown, in `snapshot`; -1 while the field holds the member's own draft. */
  index: number;
  /** The history as it was entered: messages arriving meanwhile, or earlier ones loaded, never shift the step. */
  snapshot: readonly string[];
  stash: Stash | null;
  /**
   * A message was just brought back and its caret has not left its end since: Up and Down step at once, whatever its
   * lines. Any caret seen off the end (a line moved, a click, Ctrl+A) ends it, as a caret key or a press does.
   */
  justRecalled: boolean;
  /** The transcript piece of the oldest message in `snapshot`, from which an older page is asked for; `null`: none. */
  oldestSeq?: number | null;
}

export const IDLE: HistoryState = Object.freeze({ index: -1, snapshot: Object.freeze([]) as readonly string[], stash: null, justRecalled: false, oldestSeq: null });

export const browsing = (s: HistoryState) => s.index >= 0;

/** A key as the history reads it. */
export interface KeyLike {
  key: string;
  shiftKey?: boolean;
  ctrlKey?: boolean;
  metaKey?: boolean;
  altKey?: boolean;
  isComposing?: boolean;
  keyCode?: number;
  defaultPrevented?: boolean;
}

/** Whether a key is none of the history's business: held modifiers, a word being composed, the @ list open, a queued message edited, no thread. */
export function historyBlocked(e: KeyLike, ctx: { listing: boolean; editing: boolean; thread: boolean }): boolean {
  if (e.key !== "ArrowUp" && e.key !== "ArrowDown" && e.key !== "Escape") return true;
  if (e.defaultPrevented) return true;
  if (e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return true;
  if (e.isComposing || e.keyCode === 229) return true;
  return ctx.listing || ctx.editing || !ctx.thread;
}

/** Keys that move the caret without stepping through the history: once used, Up and Down move between lines again. */
const MOVES = new Set(["ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"]);
export const movesCaret = (key: string) => MOVES.has(key);

/** What a key did: the state after it, whether it was taken (`preventDefault`), and what the field now holds. */
export interface Step {
  state: HistoryState;
  handled: boolean;
  /** Words to put in the field, the caret at their end; `tagPicks` when it is the draft given back. */
  load?: { text: string; tagPicks: string[] | null };
}

const pass = (state: HistoryState): Step => ({ state, handled: false });

/** Whether Up may enter the history from where the caret is: an empty field, or a caret (no selection) at its start. */
export const mayEnter = (caret: Caret) => caret.collapsed && (caret.empty || caret.atStart);

/**
 * What the field holds once the secret guard moved the words shown into the secret ask: the draft stashed under a past
 * message when one was shown (it never was the draft), else nothing.
 */
export function draftAfterMove(state: HistoryState): { text: string; tagPicks: string[] } {
  return browsing(state) ? { text: state.stash?.text ?? "", tagPicks: [...(state.stash?.tagPicks ?? [])] } : { text: "", tagPicks: [] };
}

/**
 * Up, Down or Escape (`historyBlocked` already said it is the history's). `draft` and `tagPicks`: what the field
 * holds now, stashed as the history is entered.
 */
export function historyKey(state: HistoryState, key: string, caret: Caret, ctx: { history: readonly string[]; draft: string; tagPicks: readonly string[]; oldestSeq?: number | null }): Step {
  if (key === "Escape") {
    if (!browsing(state)) return pass(state);
    return { state: IDLE, handled: true, load: { text: state.stash?.text ?? "", tagPicks: [...(state.stash?.tagPicks ?? [])] } };
  }
  if (!browsing(state)) {
    if (key !== "ArrowUp" || !ctx.history.length || !mayEnter(caret)) return pass(state);
    const snapshot = [...ctx.history];
    const index = snapshot.length - 1;
    return { state: { index, snapshot, stash: { text: ctx.draft, tagPicks: [...ctx.tagPicks] }, justRecalled: true, oldestSeq: ctx.oldestSeq ?? null }, handled: true, load: { text: snapshot[index]!, tagPicks: [] } };
  }
  // A caret seen anywhere but the end of the words brought back has moved inside them: no longer just recalled.
  if (state.justRecalled && !caret.atEnd) state = { ...state, justRecalled: false };
  if (!caret.collapsed) return pass(state);
  if (key === "ArrowUp") {
    if (!state.justRecalled && !caret.atFirstLine) return pass(state);
    // The oldest: the key is taken, so neither the field nor the page jumps; where the caret stands is left as it was.
    if (state.index === 0) return { state, handled: true };
    const index = state.index - 1;
    return { state: { ...state, index, justRecalled: true }, handled: true, load: { text: state.snapshot[index]!, tagPicks: [] } };
  }
  if (key === "ArrowDown") {
    if (!state.justRecalled && !caret.atLastLine) return pass(state);
    if (state.index < state.snapshot.length - 1) {
      const index = state.index + 1;
      return { state: { ...state, index, justRecalled: true }, handled: true, load: { text: state.snapshot[index]!, tagPicks: [] } };
    }
    return { state: IDLE, handled: true, load: { text: state.stash?.text ?? "", tagPicks: [...(state.stash?.tagPicks ?? [])] } };
  }
  return pass(state);
}

/** The caret moved inside a recalled message (a key, a press): Up and Down go between its lines until its edge. */
export function historyMoved(state: HistoryState): HistoryState {
  return state.justRecalled ? { ...state, justRecalled: false } : state;
}

/** How many of `older`'s last messages are the same, in order, as `snapshot`'s first ones: the most that are. */
function seam(older: readonly string[], snapshot: readonly string[]): number {
  for (let k = Math.min(older.length, snapshot.length); k > 0; k--) {
    let same = true;
    for (let i = 0; i < k && same; i++) same = older[older.length - k + i] === snapshot[i];
    if (same) return k;
  }
  return 0;
}

/**
 * An older page of the member's messages (`older`, oldest first) put before the history entered, once Up at its oldest
 * asked for it: the step goes on to the newest of them, as if they had been there all along. None left, nothing moves.
 * - The history entered from the transcript (`oldestSeq` known): every one of `older` is an earlier message, so only one
 *   the same as the oldest there counts once (as any two in a row do). The same pair sent twice stays twice.
 * - Entered from what was sent from here or queued alone (no piece): those may be in the transcript since, so all that
 *   `older` ends with and the history starts with count once.
 */
export function prependOlder(state: HistoryState, older: readonly string[], olderOldestSeq: number | null): Step {
  const fromPieces = state.oldestSeq !== null && state.oldestSeq !== undefined;
  const drop = fromPieces ? (older.length && older[older.length - 1] === state.snapshot[0] ? 1 : 0) : seam(older, state.snapshot);
  const fresh = older.slice(0, older.length - drop);
  const oldestSeq = olderOldestSeq ?? state.oldestSeq ?? null;
  if (!fresh.length) return { state: { ...state, oldestSeq }, handled: true };
  const snapshot = [...fresh, ...state.snapshot];
  const index = fresh.length - 1;
  return { state: { ...state, snapshot, index, justRecalled: true, oldestSeq }, handled: true, load: { text: snapshot[index]!, tagPicks: [] } };
}
