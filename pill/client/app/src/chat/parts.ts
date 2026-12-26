// What a channel conversation (chat/ChannelChat.tsx) draws: only what was said on the channel. The person's messages
// that came in on it, and what the assistant sent them there (`channel.send`, as the record kept it), in time order.
// Nothing of the thread's own work is drawn here (its words, steps, asks, or a message typed in the app): that is the
// full thread's, a tap away.
//
// Whose side each falls on is the reader's: on the owner's own conversation, what he sent is on the right and what was
// sent to him on the left, as on his phone; on anyone else's, theirs is on the left and the assistant's on the right.

import type { Row, SentOnChannel } from "@pill/sync";
import type { Turn } from "../thread/blocks";
import { str } from "../ui";
import { wordsAndFiles } from "./files";
import { sameHandle, senderKey } from "./group";
import { SOMEONE, isGroup, opaqueAddress } from "./names";
import type { ChannelAddress, SenderLabel } from "./group";

export type Side = "in" | "out";

export type Part =
  /**
   * A run of one speaker's words: `at` is its first message's (where it falls in time), `ats` each text's and
   * `fileAts` each file's (said on hover), `end` its last message's (said under the run, quietly).
   */
  | {
      kind: "msg";
      key: string;
      /**
       * Every message in the run, by key, its first's (`key`) among them: what was held by one of them (a name being
       * typed over it) is found again once an older message has joined the run and given it another key.
       */
      keys?: string[];
      who: "person" | "assistant";
      side: Side;
      texts: string[];
      ats: number[];
      files: string[];
      fileAts: number[];
      at: number;
      end: number;
      /**
       * Who sent it on the channel (a group's person), as its message says; with `sender`, the key that tells them
       * apart (`senderKey`) and `sender_name`, what the hub called them. Their name is resolved when it is drawn
       * (`senderLabel`), so naming them shows on every message of theirs at once.
       */
      via_from?: ChannelAddress;
      sender?: string;
      sender_name?: string;
      /** In a group: the handle the member wrote from (`via_from`'s address), as the group's people list it. */
      from?: string;
      /** In a group: the name the channel sent with the message (`sender_name`), where the hub keeps it. */
      sent?: string;
    }
  | { kind: "wk"; key: string; side: Side; at: number };

/**
 * The conversation a sheet draws: its channel, the person (by contact id), whether that person is the owner, and
 * whether it is a group (whose people's messages are each their own run, under who wrote them).
 */
export interface ChatOf {
  channel: string;
  contact: string;
  owner: boolean;
  /** A group chat (the contact's address on the channel is a `group_id`): each run is one member's, under who wrote it. */
  group?: boolean;
}

/** Which side each speaker is on, for the reader. */
export const sides = (owner: boolean): { person: Side; assistant: Side } => (owner ? { person: "out", assistant: "in" } : { person: "in", assistant: "out" });

/**
 * Whether a transcript message is one the person sent on this channel. A message typed in the app is never one, nor
 * one from another channel. One kept before where it came from was said (no `via`, not `in_app`) stays: the owner's
 * as his, a contact's where it names them.
 */
export function cameIn(t: Extract<Turn, { kind: "me" }>, chat: ChatOf): boolean {
  if (t.in_app) return false;
  if (t.via && t.via !== chat.channel) return false;
  const from = t.from as Row | null;
  const kind = str(from?.kind);
  if (chat.owner) return kind === "member";
  // Anyone else's: never the member steering their thread. One from this channel came from them (the hub hands a
  // contact's message to their thread as its own); one from before names them, or is not theirs.
  if (kind === "member") return false;
  if (kind === "contact") return !chat.contact || str(from?.contact) === chat.contact;
  return !!t.via;
}

/** Whether a send went to this conversation's person on its channel, with something in it. */
export function sentHere(s: SentOnChannel, chat: ChatOf): boolean {
  if (s.channel !== chat.channel) return false;
  if (s.messages.length === 0 && (s.attachments?.length ?? 0) === 0) return false;
  if (chat.owner) return s.member === true || !s.contact || s.contact === chat.contact;
  return !!s.contact && s.contact === chat.contact;
}

/** A file a send carried, as its bubble reads: its name, or, for one known only by id, that one was sent. */
export const fileLabel = (name: string): string => (!name.trim() || name.trim() === "Attachment" ? "Sent attachment" : name.trim());

/**
 * The sheet's parts for one thread: each of the person's messages on the channel (its words, and the names of the files
 * it came with, never the hub's descriptors of them) and each send to them, oldest first, one part each: `stitch` runs
 * them together once every thread's are in time. `running`: the thread's row says its turn runs, and the assistant is
 * drawn writing at the foot, on its side, when its transcript agrees (`writing`). `fetchedSentSeq`: the newest `seq` of
 * every send of the thread fetched, whatever its channel or person (`sent` may hold only some of them); by default the
 * newest of `sent`.
 */
export function partsOf(turns: Turn[], chat: ChatOf, sent: SentOnChannel[], running = false, fetchedSentSeq?: number, pieces?: readonly unknown[]): Part[] {
  const side = sides(chat.owner);
  // A session divider or a handoff is the thread's own (its context cleared or rotated, its harness switched): never
  // said on the channel, and never the last word the writing and replied checks read.
  turns = turns.filter((t) => t.kind !== "divider" && t.kind !== "handoff");
  // In a group, who wrote each message: read from the transcript's own pieces, by the turn's key (`m<seq>`).
  const who = chat.group ? sendersOf(pieces ?? []) : null;
  const said: Part[] = turns
    .filter((t): t is Extract<Turn, { kind: "me" }> => t.kind === "me" && cameIn(t, chat))
    .map((t) => ({ t, ...wordsAndFiles(t.files, t.text) }))
    .filter(({ words, files }) => !!words || files.length > 0)
    .map(({ t, words, files }): Part => {
      // Who in it wrote: only a group's. A person's own messages stay one run whatever handle each came from. The turn
      // says it (`via_from`, `sender_name`); a piece read the older way (a bare handle) still names its run.
      const by = who?.get(t.key);
      const via = chat.group ? (t.via_from ?? (by?.from ? { kind: by.kind ?? "", address: by.from } : undefined)) : undefined;
      const sender = senderKey(via);
      const sentName = chat.group ? (t.sender_name ?? by?.sent ?? "") : "";
      return {
        kind: "msg",
        key: t.key,
        keys: [t.key],
        who: "person",
        side: side.person,
        texts: words ? [words] : [],
        ats: words ? [t.at] : [],
        files,
        fileAts: files.map(() => t.at),
        at: t.at,
        end: t.at,
        ...(sender && via ? { via_from: via, sender, from: via.address } : {}),
        ...(sender && sentName ? { sender_name: sentName } : {}),
        ...(sentName ? { sent: sentName } : {}),
      };
    });
  const went: Part[] = sent
    .filter((s) => sentHere(s, chat))
    .sort((a, b) => a.seq - b.seq)
    .map((s) => ({ kind: "msg", key: `sent-${s.seq}`, keys: [`sent-${s.seq}`], who: "assistant", side: side.assistant, texts: [...s.messages], ats: s.messages.map(() => s.at), files: (s.attachments ?? []).map(fileLabel), fileAts: (s.attachments ?? []).map(() => s.at), at: s.at, end: s.at }));
  // Each in time; a send and a message at the same moment keep the order they were said in (the message first).
  const out = merge(said, went);
  const haveSentSeq = fetchedSentSeq ?? sent.reduce((m, s) => Math.max(m, s.seq), 0);
  if (writing(turns, running, repliedTo(turns, went, haveSentSeq))) out.push({ kind: "wk", key: "writing", side: side.assistant, at: latest(out) });
  return out;
}

/**
 * Whether the transcript's last turn has had its reply. Its end mark says the thread's newest send when it ended
 * (`sentSeq`): every send of the turn is in hand once the sends fetched (`haveSentSeq`, on any channel) reach it, so a
 * turn that sends twice writes on until its second send lands, and one that sent nothing stops at its end. With no
 * such word (an older hub, a page read back): a send on this channel from the message that brought it on (a steer, the
 * next turn's) or from the turn's own start, whichever came first. A send from before that (the turn before's, or one
 * sent before a steer) answered something else.
 */
function repliedTo(turns: Turn[], went: Part[], haveSentSeq: number): boolean {
  const last = turns[turns.length - 1];
  if (last?.kind !== "ag") return false;
  if (last.how !== null && typeof last.sentSeq === "number") return haveSentSeq >= last.sentSeq;
  const prev = turns[turns.length - 2];
  const since = prev?.kind === "me" ? Math.min(prev.at, last.at) : last.at;
  return went.some((p) => p.at >= since);
}

/**
 * Whether the assistant is drawn writing: the thread's row says its turn runs, and its transcript agrees. None before
 * the transcript has come (as its sends wait for it), so a lone "Writing" never stands under the header and jumps
 * once the messages land. A turn that ended short (interrupted, failed) draws none, whatever the row still says. One
 * that completed writes on until its reply is in (`replied`), so the end mark and the send never leave a blank beat
 * between them, and stops the moment it is, so no "Writing" stands under the finished reply while the row catches up.
 * A message after that end (the next turn's, or a steer) brings it back, as does a part a steer left with nothing
 * after it yet.
 */
export function writing(turns: Turn[], running: boolean, replied = false): boolean {
  if (!running) return false;
  const last = turns[turns.length - 1];
  if (!last) return false;
  if (last.kind === "ag" && last.how !== null) return last.how === "completed" && !replied;
  return true;
}

/**
 * Whether a thread's feed knows what it holds yet, so the sheet may say it holds nothing: not before its transcript
 * has come (a window still loading with no pieces), and, on an open line, not while it would draw nothing before its
 * first sends have come (a thread whose only words are the assistant's), nor while it reads back older pieces by
 * itself to find what was said on the channel (`autoPaging`). Paging in older pieces keeps what it holds.
 * `shown`: it was ready a moment ago, so its sends are not waited for again: a feed shown offline stays as it was
 * when the line opens, rather than blanking until its first sends come.
 */
export function feedReady(o: { window: { pieces: readonly unknown[]; loading?: boolean } | null | undefined; parts: number; lineOpen: boolean; sentSettled: boolean; shown?: boolean; autoPaging?: boolean }): boolean {
  if (!o.window) return false;
  if (o.window.loading && o.window.pieces.length === 0) return false;
  if (o.shown) return true;
  if (o.autoPaging) return false;
  return !(o.parts === 0 && o.lineOpen && !o.sentSettled);
}

/**
 * How many older pages a feed reads back by itself when its window holds nothing said on the channel: a long thread
 * (the owner's one assistant thread, across every line, its tool calls and wakes) can hold no message here in its
 * newest pieces. Past these, Show earlier reads on.
 */
export const MAX_AUTO_PAGES = 6;

/**
 * Whether a feed is reading back older pieces by itself: older pieces can be read, the line is open, and it holds fewer
 * messages said here than it reads back for (`targetMsgs`: one as it opens, one more than it held for a Show earlier
 * press); while a page is out (`loading`, or asked at the window's start and not come: `askedAt`), or another may
 * still be asked (`paged` under `limit`: `MAX_AUTO_PAGES` as it opens, that many more for each press).
 */
export function autoPaging(o: {
  window: { more?: boolean; loading?: boolean; failed?: string; after?: number; detached?: boolean } | null | undefined;
  msgs: number;
  lineOpen: boolean;
  paged: number;
  askedAt: number | null;
  targetMsgs?: number;
  limit?: number;
}): boolean {
  const w = o.window;
  if (!w || !w.more || w.failed || w.detached || !o.lineOpen || o.msgs >= (o.targetMsgs ?? 1)) return false;
  return !!w.loading || o.paged < (o.limit ?? MAX_AUTO_PAGES) || (o.askedAt !== null && o.askedAt === (w.after ?? 0));
}

/**
 * Whether a thread is one of a chat's conversations: never a routine's run, nor a thread a conversation began (a
 * helper, a handoff, or one whose parent went: `origin.kind` "thread"), nor a settled one. Those carry the
 * conversation's tag only to keep them apart from work. The owner's own assistant thread (`ownId`) always is, unless
 * settled.
 */
export function isConversationThread(t: Row, ownId?: string | null): boolean {
  const kind = str((t.origin as Row | undefined)?.kind);
  if (t.state === "archived" || kind === "routine") return false;
  if (ownId && str(t.id) === ownId) return true;
  return !t.parent && kind !== "thread";
}

/**
 * The newest `rev` among the threads a conversation began that the copy holds (its helpers, handoffs and ones whose
 * parent went, and theirs in turn), 0 with none: the hub reads their `channel.send`s as the conversation's
 * (`assistant::subthreads_of`), yet a helper's send to the member writes no row, not even its own; its row moves with its
 * progress (about once a second while it runs) and at its turn's end, so the conversation's feed asks for its sends
 * again when this moves, and a send made by a helper that then sits idle waits for the conversation's own next move. Read as the hub reads it: by each thread's starter (its parent, else `origin.thread`), in one
 * pass over the rows held, never the owner's own assistant thread (`ownId`), a project's thread, a routine's run or a
 * session with a contact's agent; a loop in what started what ends.
 */
export function startedRev(rows: readonly Row[], root: string, ownId?: string | null): number {
  const under = new Map<string, Row[]>();
  for (const t of rows) {
    const origin = t.origin as Row | undefined;
    const starter = str((t.parent as Row | undefined)?.thread) || (str(origin?.kind) === "thread" ? str(origin?.thread) : "");
    if (!starter || t.project || str(origin?.kind) === "routine" || (t.assistant as Row | undefined)?.agent === true) continue;
    if (ownId && str(t.id) === ownId) continue;
    const kids = under.get(starter);
    if (kids) kids.push(t);
    else under.set(starter, [t]);
  }
  let newest = 0;
  const seen = new Set([root]);
  const queue = [root];
  for (let at = 0; at < queue.length; at++) {
    for (const t of under.get(queue[at]!) ?? []) {
      const id = str(t.id);
      if (seen.has(id)) continue;
      seen.add(id);
      queue.push(id);
      newest = Math.max(newest, Number(t.rev ?? 0));
    }
  }
  return newest;
}

/**
 * Whether the thread counts as running for the writing at the foot: while its row says so, and, once it has stopped
 * after running here, until its sends have been asked for at the row's newest rev, so the reply the turn sent lands
 * before the writing goes. A thread opened idle never writes.
 */
export function effectiveRunning(o: { rowRunning: boolean; settlingAfterRun: boolean; lineOpen: boolean; sentPending: boolean; sentTriedRev: number; rowRev: number }): boolean {
  if (o.rowRunning) return true;
  return o.settlingAfterRun && o.lineOpen && (o.sentPending || o.sentTriedRev < o.rowRev);
}

const latest = (parts: Part[]): number => parts.reduce((n, p) => Math.max(n, p.at), 0);

/** Half an hour of quiet ends a run, and says when again. */
export const QUIET_MS = 30 * 60_000;

/** Whether a message at `next` starts a new run after one that ended at `last`: a new day, or half an hour of quiet. */
export function breaksRun(last: number, next: number): boolean {
  return next - last > QUIET_MS || new Date(last).toDateString() !== new Date(next).toDateString();
}

/** Whose run a message is: its sender's key, else (a part handed in without one) the handle it came from. */
const runKey = (p: Extract<Part, { kind: "msg" }>): string => p.sender ?? p.from ?? "";

/**
 * The person's messages back to back, with nothing between them, as one run, dated by its first and ending at its last.
 * A run is what one sender wrote without a break: it ends when the sender changes (in a group, another of its people,
 * told apart by `senderKey` however their handle is written), on a new day, or after half an hour of quiet. Each send
 * stays its own.
 */
function grouped(parts: Part[]): Part[] {
  const out: Part[] = [];
  for (const p of parts) {
    const last = out[out.length - 1];
    if (p.kind === "msg" && p.who === "person" && last?.kind === "msg" && last.who === "person" && runKey(last) === runKey(p) && !breaksRun(last.end, p.at))
      out[out.length - 1] = { ...last, keys: [...(last.keys ?? [last.key]), ...(p.keys ?? [p.key])], texts: [...last.texts, ...p.texts], ats: [...last.ats, ...p.ats], files: [...last.files, ...p.files], fileAts: [...last.fileAts, ...p.fileAts], end: p.end };
    else out.push(p);
  }
  return out;
}

/**
 * Who wrote each message of a group, by the key its turn has (`m<seq>`): the address the channel says it came from
 * (`via_from`, kept with a stored message), and the name the channel sent with it (`sender_name`, gap G44), when the hub
 * keeps one. A piece with neither is left out, and its run is drawn with no by-line. The address's kind (`via_from.kind`)
 * comes too where the piece says it: what tells a provider's own id for them apart (`opaqueAddress`).
 */
export function sendersOf(pieces: readonly unknown[]): Map<string, { from: string; sent: string; kind?: string }> {
  const out = new Map<string, { from: string; sent: string; kind?: string }>();
  for (const raw of pieces) {
    const p = raw as Row | null;
    const e = p?.entry as Row | undefined;
    if (!p || !e || e.kind !== "message") continue;
    const via = e.via_from as Row | string | undefined;
    const from = typeof via === "string" ? via : str(via?.address);
    const sent = str(e.sender_name).trim();
    const kind = typeof via === "string" ? "" : str(via?.kind);
    if (from || sent) out.set(`m${String(p.seq)}`, kind ? { from, sent, kind } : { from, sent });
  }
  return out;
}

// ------------------------------------------------------------------ names and groups (section 1.5, R5)
// The one home of these words and checks: the chat and the Assistant's lists, pages and Requests all read them here
// (`assistant/parts.tsx` passes them on), so a group reads the same everywhere and G44 is checked one way.

export { GROUP_CHAT, chatTitle, isGroup, nameShown } from "./names";
export { SOMEONE } from "./names";

/** "1 person", "4 people". */
export const peopleWords = (n: number): string => `${n} ${n === 1 ? "person" : "people"}`;

/**
 * A group's words, wherever it is listed, on its page, in Requests and in the chat's bar: "iMessage group, 4 people";
 * "Telegram group" while no count is known or none is known yet, never "0 people".
 */
export const groupLine = (channel: string, n?: number | null): string => (typeof n === "number" && n > 0 ? `${channel} group, ${peopleWords(n)}` : `${channel} group`);

/** One member of a group: the handle they write from, the name this group gives them, the name the channel sent. */
export interface Member {
  handle: string;
  name: string;
  sent: string;
  /** The line and kind of address the row keeps them by (`GroupMember`), where it lists them: what naming them sends. */
  channel?: string;
  kind?: string;
}

/**
 * The names a group gives its members, by handle: as the hub keeps them, each on its person in the row's `members`
 * (`GroupMember.name`, the name the owner gave them in this group), or, from a row read the older way, `member_names`
 * as a map of handle to name or a list of `{ handle | address, name }`. A hub without either gives none.
 */
export function memberNamesOf(contact: Row | null | undefined): Map<string, string> {
  const out = new Map<string, string>();
  if (Array.isArray(contact?.members)) {
    for (const m of contact!.members as unknown[]) {
      const at = m as Row | null;
      const h = str(at?.address) || str(at?.handle);
      const n = str(at?.name).trim();
      if (h && n) out.set(h, n);
    }
  }
  const raw = contact?.member_names as unknown;
  if (Array.isArray(raw)) {
    for (const m of raw as Row[]) {
      const h = str(m?.handle) || str(m?.address);
      const n = str(m?.name).trim();
      if (h && n) out.set(h, n);
    }
  } else if (raw && typeof raw === "object") {
    for (const [h, n] of Object.entries(raw as Row)) if (typeof n === "string" && n.trim()) out.set(h, n.trim());
  }
  return out;
}

/**
 * Whether the hub keeps names for a group's members (gap G44): only then is a member offered "Name" or "Rename". The
 * one G44 check, for the chat and the group's page alike.
 */
export const namesMembers = (contact: Row | null | undefined): boolean => !!contact && ((!!contact.member_names && typeof contact.member_names === "object") || Array.isArray(contact.members));

/**
 * Whether a message's sender is named from its own header: only one nothing names yet (Someone, or a bare handle), in a
 * group whose hub keeps names. A name given, a contact's, You, and one they gave the line are changed in People.
 */
export const namesSender = (contact: Row | null | undefined, who: SenderLabel | null | undefined): boolean => !!who && !who.is_owner && who.source === "address" && namesMembers(contact);

/**
 * A group's members as the hub's row lists them (gap G44: the contact's `members`, else a request's `participants`), each
 * a handle; empty on a hub that sends none, where a screen falls back to who wrote (`via_from`, `sendersOf`).
 */
export function listedMembers(row: Row | null | undefined): string[] {
  const raw = (Array.isArray(row?.members) ? row!.members : Array.isArray(row?.participants) ? row!.participants : []) as unknown[];
  return raw.map((m) => (typeof m === "string" ? m : str((m as Row | null)?.handle) || str((m as Row | null)?.address))).filter(Boolean);
}

/**
 * A group's members: as the contact's row lists them (`members`, gap G44), else everyone whose messages are on the
 * sheet, in the order they first wrote. The owner, when the owner wrote there, is among them.
 */
export function membersOf(contact: Row | null | undefined, parts: readonly Part[]): Member[] {
  const names = memberNamesOf(contact);
  const out: Member[] = [];
  const add = (handle: string, sent: string, where: Row | null = null) => {
    if (!handle) return;
    const at = out.find((m) => sameHandle(m.handle, handle));
    if (at) {
      if (!at.sent && sent) at.sent = sent;
      return;
    }
    const channel = str(where?.channel);
    const kind = str(where?.kind);
    out.push({ handle, name: names.get(handle) ?? "", sent, ...(channel ? { channel } : {}), ...(kind ? { kind } : {}) });
  };
  const listed = contact?.members;
  // The name the line last showed for them (`seen_name`), or one a message came with (`sender_name`).
  if (Array.isArray(listed)) for (const m of listed as Row[]) add(str(m?.handle) || str(m?.address), str(m?.sender_name).trim() || str(m?.seen_name).trim(), m);
  // Read from who wrote, each keeps the kind of address they wrote from, so a provider's id is still told apart.
  else for (const p of parts) if (p.kind === "msg" && p.from) add(p.from, p.sent ?? "", (p.via_from as Row | undefined) ?? null);
  return out;
}

/** What a group's chat knows to name a member by. */
export interface Naming {
  /** The names this group gives its members, by handle. */
  names: ReadonlyMap<string, string>;
  /** The owner's own addresses: a member writing from one is "You". */
  own: readonly string[];
  /** Every known contact that is not a group, to find a member by their address. */
  contacts: readonly Row[];
}

/**
 * Who a handle is, worked out as it is drawn, in this order: the name this group gives the member, the owner as "You",
 * a known contact's name, the name the channel sent with the message, then the handle itself. So a new name shows on
 * every past run of bubbles at once.
 */
export function whoIs(handle: string, n: Naming, sent = ""): string {
  // A handle is one person's however it is written (`sameHandle`, as the hub matches one).
  const given = n.names.get(handle) ?? [...n.names].find(([h]) => sameHandle(h, handle))?.[1];
  if (given) return given;
  if (handle && n.own.some((o) => sameHandle(o, handle))) return "You";
  const known = n.contacts.find((c) => !isGroup(c) && ((c.addresses as Row[] | undefined) ?? []).some((a) => sameHandle(str(a.address), handle)));
  const name = str(known?.name).trim();
  if (name) return name;
  return sent.trim() || handle;
}

/**
 * A group member as a People row shows them (the chat's and the group's page alike): by `whoIs`, and `known` when that
 * is more than their bare handle; `handle` is the one that may be shown under the name. A provider's own id for them
 * (Telegram's numeric `user_id`, WhatsApp's `user:…`) is never shown: not as the name while nothing names them (then
 * they are Someone), nor under it. `hold` is what the field that names them shows while empty: who they would be with
 * no name given here, never such an id.
 */
export function memberShown(handle: string, kind: string | null | undefined, n: Naming, sent = ""): { name: string; known: boolean; handle: string; hold: string } {
  const opaque = opaqueAddress({ kind, address: handle });
  const as = whoIs(handle, n, sent);
  const known = as !== handle;
  const unnamed = whoIs(handle, { ...n, names: new Map() }, sent);
  return { name: known || !opaque ? as : SOMEONE, known, handle: opaque ? "" : handle, hold: unnamed !== handle || !opaque ? unnamed : "" };
}

// ------------------------------------------------------------------ the chat's words

export const CHAT_WORDS = {
  readOnly: "Read only. Your assistant answers here.",
  fullThread: "Full thread",
  about: "About this contact",
  aboutGroup: "People in this group",
  aboutYou: "About this chat",
  rename: "Rename",
  cancel: "Cancel",
  noChat: "No chat to open",
  goApproved: "Go to Approved",
  failed: "This chat did not load. Check the connection and try again.",
  showing: "Showing",
  threads: "Threads",
  people: "People",
  peopleHint: "A name here only labels them in this group. It does not let them message your assistant one to one.",
  name: "Name",
  nameRefused: "The hub did not save this name. Try again.",
} as const;

/** The bar's second line: "On iMessage", or for a group "iMessage group, 4 people". */
export function chatSub(channel: string, group: boolean, members: number): string {
  return group ? groupLine(channel, members) : `On ${channel}`;
}

/** An empty chat is one line, where the first message will stand. */
export function emptyLine(o: { group: boolean; owner: boolean; name: string; channel: string }): string {
  if (o.group) return "Messages in this group will show here.";
  if (o.owner) return `Your messages with your assistant on ${o.channel} will show here.`;
  return `Messages with ${o.name} on ${o.channel} will show here.`;
}

/** Why there is no chat to open: a blocked contact, or nobody here. */
export function noChatText(name: string, blocked: boolean): string {
  return blocked ? `${name} is blocked. Unblock them to open a chat.` : "This person or channel is not in Approved.";
}

function merge(a: Part[], b: Part[]): Part[] {
  const out: Part[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (j >= b.length || (i < a.length && a[i]!.at <= b[j]!.at)) out.push(a[i++]!);
    else out.push(b[j++]!);
  }
  return out;
}

/**
 * Every thread's parts on one sheet, oldest thread first, each message in time: one conversation, with no seam where a
 * thread began, the person's messages back to back run together. The assistant writing (any thread running) is drawn
 * once, at the foot.
 */
export function stitch(threads: Part[][]): Part[] {
  const all = threads.flat();
  const wk = all.find((p) => p.kind === "wk");
  // Stable: two threads that overlap in time still read in time.
  const said = all
    .filter((p) => p.kind !== "wk")
    .map((p, i) => ({ p, i }))
    .sort((x, y) => x.p.at - y.p.at || x.i - y.i)
    .map((x) => x.p);
  const runs = grouped(said);
  if (!wk) return runs;
  return [...runs, { ...wk, at: said.length ? latest(said) : wk.at }];
}
