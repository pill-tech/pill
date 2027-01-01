// Replies the member wrote on a deliverable's notes that wait for Send (8.3, §18 gap 6), kept per deliverable for the
// app's whole life, never in one surface's state: moving the file between places (the Side Panel, Expanded, Files, an
// ask's pin) remounts the surface, and what was typed stays. An ask's answer and a notice's Start thread carry them too.
//
// A send takes the replies that wait (`takeBatchReplies`) and they ride in its one batch (`replies`); each leaves the
// queue only once the hub took it, so a send that fails half way never posts the ones already written a second time.
// A reply may carry files and references (`files`, `stored`, `refs`), kept beside its words the same way
// (`queuedAttached`): moving the file between places never loses them, and a reply that carries some may have no words.

import { createSignal } from "solid-js";
import { carriesAny, isOptimisticNote, type QueuedReplies, type ReopenReplies, type SpokenReplies } from "./notes/notesModel";
import { noteBodyError, type NoteBatchReplyArgs, type NoteRefArg, type NoteStoredFile } from "./types";
import { setReplyWrittenHook } from "./holdCompat";
import { withoutViewRefs } from "../attach/viewRef";

/** What a waiting reply carries besides its words: its files (ids, and what each is, to draw it) and its references. */
export interface ReplyAttached {
  files: string[];
  stored: NoteStoredFile[];
  refs: Array<NoteRefArg & { title: string }>;
}

/** The waiting replies' attachments, note id to what it carries (only those that carry any). */
export type QueuedAttached = ReadonlyMap<string, ReplyAttached>;

const [queues, setQueues] = createSignal<ReadonlyMap<string, QueuedReplies>>(new Map(), { ownedWrite: true });
// Which waiting replies were spoken, kept beside the words (not in them: the hub is told with `voice`, never a
// signature). A reply is in here only while it waits.
const [spokenSets, setSpokenSets] = createSignal<ReadonlyMap<string, SpokenReplies>>(new Map(), { ownedWrite: true });
// Which waiting replies reopen their resolved note (`Reply & reopen`): the note is opened again with the reply, in the
// same event. A reply is in here only while it waits.
const [reopenSets, setReopenSets] = createSignal<ReadonlyMap<string, ReopenReplies>>(new Map(), { ownedWrite: true });
// What each waiting reply carries besides its words. A reply is in here only while it waits and carries some.
const [attachedSets, setAttachedSets] = createSignal<ReadonlyMap<string, QueuedAttached>>(new Map(), { ownedWrite: true });
const EMPTY: QueuedReplies = new Map();
const NONE: SpokenReplies = new Set();
const NOTHING: QueuedAttached = new Map();

/** The attachments of the replies waiting on a deliverable's notes; read reactively. */
export function queuedAttached(deliverable: string): QueuedAttached {
  return attachedSets().get(deliverable) ?? NOTHING;
}

const carries = (a: ReplyAttached | undefined | null): a is ReplyAttached => !!a && (a.files.length > 0 || a.refs.length > 0);

function keepAttached(deliverable: string, note: string, a: ReplyAttached | null): void {
  setAttachedSets((all) => {
    const had = all.get(deliverable) ?? NOTHING;
    if (!a && !had.has(note)) return all;
    const next = new Map(all);
    const mine = new Map(had);
    if (a) mine.set(note, a);
    else mine.delete(note);
    if (mine.size) next.set(deliverable, mine);
    else next.delete(deliverable);
    return next;
  });
}

/** The replies waiting on a deliverable's notes, note id to words; read reactively. */
export function queuedReplies(deliverable: string): QueuedReplies {
  return queues().get(deliverable) ?? EMPTY;
}

/**
 * The notes whose waiting reply a send that carries `drafts` (the member's own on the file) takes, as far as is known
 * here; read reactively. One on a note still a draft waits until the note has gone: on one of `drafts`, or on one just
 * added that the hub has not named yet (`opt:dnt:…`).
 */
export function repliesGoing(deliverable: string, drafts: readonly string[]): string[] {
  return [...queuedReplies(deliverable).keys()].filter((note) => !isOptimisticNote(note) && !drafts.includes(note));
}

/** How many those are (`repliesGoing`), for a send's label or brief; read reactively. */
export function repliesToSend(deliverable: string, drafts: readonly string[]): number {
  return repliesGoing(deliverable, drafts).length;
}

/** The notes whose waiting reply was spoken; read reactively. */
export function spokenReplies(deliverable: string): SpokenReplies {
  return spokenSets().get(deliverable) ?? NONE;
}

/** The notes whose waiting reply reopens them; read reactively. */
export function reopenReplies(deliverable: string): ReopenReplies {
  return reopenSets().get(deliverable) ?? NONE;
}

function markIn(set: typeof setSpokenSets, deliverable: string, note: string, on: boolean): void {
  set((all) => {
    const had = all.get(deliverable) ?? NONE;
    if (had.has(note) === on) return all;
    const next = new Map(all);
    const mine = new Set(had);
    if (on) mine.add(note);
    else mine.delete(note);
    if (mine.size) next.set(deliverable, mine);
    else next.delete(deliverable);
    return next;
  });
}

/**
 * Queues (or, with null, drops: Remove) the reply to one note; queued again, its words are edited (Edit). `voice`: its
 * words were spoken (the app's mic). `reopen`: the note is resolved and the reply opens it again (`Reply & reopen`).
 * `attached`: the files and references it carries (none left out: it carries none).
 */
export function queueReply(deliverable: string, note: string, body: string | null, voice = false, reopen = false, attached?: ReplyAttached | null): void {
  keepAttached(deliverable, note, body !== null && carries(attached) ? { files: [...attached.files], stored: [...attached.stored], refs: attached.refs.map((r) => ({ ...r })) } : null);
  setQueues((all) => {
    const next = new Map(all);
    const mine = new Map(all.get(deliverable) ?? EMPTY);
    if (body === null) mine.delete(note);
    else mine.set(note, body);
    if (mine.size) next.set(deliverable, mine);
    else next.delete(deliverable);
    return next;
  });
  markIn(setSpokenSets, deliverable, note, body !== null && voice);
  markIn(setReopenSets, deliverable, note, body !== null && reopen);
}

/** The names the hub gave the stand-ins a reply waited on, stand-in to note id (`repliesNamedSince`). */
const names = new Map<string, string>();

/**
 * Call it before a send's reads: what it returns says, at the take, which replies then on a stand-in have been given their
 * note's id since. The reads never asked about those, and the note is a draft just added: the send keeps them back.
 */
export function repliesNamedSince(deliverable: string): () => string[] {
  const standIns = [...queuedReplies(deliverable).keys()].filter(isOptimisticNote);
  return () => standIns.flatMap((note) => names.get(note) ?? []);
}

/**
 * The hub named a note drawn ahead of it (Wave E2): the reply waiting on its stand-in (`from`, `opt:dnt:…`) waits on
 * the note's own id (`to`) from now, in its place, with its words, its marks and what it carries. A reply already
 * waiting on `to` is the newer one and stays as it is; the stand-in's goes.
 */
export function renameQueuedReply(deliverable: string, from: string, to: string): void {
  if (from === to) return;
  // Read inside the write: a signal read right after its write may still give the one before.
  let kept = false;
  setQueues((all) => {
    const had = all.get(deliverable);
    if (!had?.has(from)) return all;
    names.set(from, to);
    kept = !had.has(to);
    const next = new Map(all);
    next.set(deliverable, new Map([...had].flatMap(([note, body]) => (note !== from ? [[note, body] as const] : kept ? [[to, body] as const] : []))));
    return next;
  });
  for (const set of [setSpokenSets, setReopenSets]) {
    set((all) => {
      const had = all.get(deliverable);
      if (!had?.has(from)) return all;
      const mine = new Set(had);
      mine.delete(from);
      if (kept) mine.add(to);
      const next = new Map(all);
      if (mine.size) next.set(deliverable, mine);
      else next.delete(deliverable);
      return next;
    });
  }
  setAttachedSets((all) => {
    const had = all.get(deliverable);
    const carried = had?.get(from);
    if (!had || !carried) return all;
    const mine = new Map(had);
    mine.delete(from);
    if (kept) mine.set(to, carried);
    const next = new Map(all);
    if (mine.size) next.set(deliverable, mine);
    else next.delete(deliverable);
    return next;
  });
}

/** Drops every reply waiting on a deliverable. */
export function clearReplies(deliverable: string): void {
  setQueues((all) => {
    if (!all.has(deliverable)) return all;
    const next = new Map(all);
    next.delete(deliverable);
    return next;
  });
  for (const set of [setSpokenSets, setReopenSets]) {
    set((all) => {
      if (!all.has(deliverable)) return all;
      const next = new Map(all);
      next.delete(deliverable);
      return next;
    });
  }
  setAttachedSets((all) => {
    if (!all.has(deliverable)) return all;
    const next = new Map(all);
    next.delete(deliverable);
    return next;
  });
}

/** What a waiting reply carries of its attachments. */
const carriedOf = (a: ReplyAttached | undefined) => ({ files: a?.files ?? [], refs: (a?.refs ?? []).map((r) => ({ kind: r.kind, id: r.id })) });
/** A reply as it is queued (its words, and what it carries): told apart from the same reply written again since. */
const sig = (reply: string, a: ReplyAttached | undefined) => {
  const c = carriedOf(a);
  return c.files.length || c.refs.length ? `${reply}\u0000${JSON.stringify(c)}` : reply;
};
/** The reply waiting on `note` is still the one that went (`said`), not written again since. */
const stillQueued = (deliverable: string, note: string, said: string) => {
  const body = queuedReplies(deliverable).get(note);
  return body !== undefined && sig(body, queuedAttached(deliverable).get(note)) === said;
};

/** The replies on their way to the hub in a batch, by deliverable and note (`sendingKey`). */
const sending = new Set<string>();
const sendingKey = (deliverable: string, note: string) => `${deliverable}\u0000${note}`;

/**
 * The replies waiting on a deliverable as a batch would carry them (`replies` on `deliverable.note_send_batch` and
 * `deliverable.answer_review`), read only: each with its words, its spoken mark, its reopen and what it carries (files
 * and references, so a reply of attachments alone goes too). A reply the hub would refuse (blank) stays queued, never
 * sent. One already on its way in another batch is left to that send. One on a note the hub has not named yet
 * (`opt:dnt:…`) waits for its name (`renameQueuedReply`): no sender (the tray, an ask's answer, Start thread) ever
 * hands the hub a stand-in's id. A send takes them with `takeBatchReplies`, never this.
 */
export function batchReplies(deliverable: string): NoteBatchReplyArgs[] {
  const out: NoteBatchReplyArgs[] = [];
  const spoken = spokenReplies(deliverable);
  const reopen = reopenReplies(deliverable);
  const attached = queuedAttached(deliverable);
  for (const [note, words] of queuedReplies(deliverable)) {
    if (isOptimisticNote(note)) continue;
    const kept = carriedOf(attached.get(note));
    // A View queued while another hub was on the line: by its ID in the words, on one that takes no reference to it.
    const { text: body, refs } = withoutViewRefs(words, kept.refs);
    const carried = { files: kept.files, refs };
    if (noteBodyError(body, carriesAny(carried)) || sending.has(sendingKey(deliverable, note))) continue;
    out.push({
      note,
      body,
      ...(spoken.has(note) ? { voice: true } : {}),
      ...(reopen.has(note) ? { reopen: true } : {}),
      ...(carried.files.length ? { files: carried.files } : {}),
      ...(carried.refs.length ? { refs: carried.refs } : {}),
    });
  }
  return out;
}

/**
 * A batch's replies, taken for one send: each is on its way from now (`sending`), so a second send meanwhile (the
 * tray's Send, then the ask's answer; Start thread's carry) never carries it too. `done(true)`: the hub took the batch,
 * and each reply leaves the queue unless written again since. `done(false)`: it did not, and each waits for the next
 * send. Only the first `done` counts, so a sender says `done(sent)` in a `finally` and a throw anywhere after the take
 * never leaves a reply on its way for ever (#36396 m-B). `written(note)`: one was taken on its own already (an older
 * hub's way, `holdCompat.ts::sendRepliesAware`), and leaves the queue at once, so a later failure in the same send
 * never posts it twice. `keep(note)`: this one is not for this send after all; it leaves `replies` and waits for the
 * next.
 */
export interface ReservedReplies {
  deliverable: string;
  replies: NoteBatchReplyArgs[];
  written: (note: string) => void;
  keep?: (note: string) => void;
  done: (sent: boolean) => void;
}

export function reserveBatchReplies(deliverable: string): ReservedReplies {
  const replies = batchReplies(deliverable);
  /** The replies this send still holds, note id to the reply as it was queued. */
  const held = new Map<string, string>();
  const [words, attached] = [queuedReplies(deliverable), queuedAttached(deliverable)];
  for (const r of replies) {
    sending.add(sendingKey(deliverable, r.note));
    // As it is queued, not as it goes (a View may go by its ID in the words, `batchReplies`): told apart the same way later.
    held.set(r.note, sig(words.get(r.note) ?? r.body, attached.get(r.note)));
  }
  const finish = (note: string, ok: boolean) => {
    const said = held.get(note);
    if (said === undefined) return;
    held.delete(note);
    sending.delete(sendingKey(deliverable, note));
    if (ok && stillQueued(deliverable, note, said)) queueReply(deliverable, note, null);
  };
  return {
    deliverable,
    replies,
    written: (note) => finish(note, true),
    keep: (note) => {
      const at = replies.findIndex((r) => r.note === note);
      if (at >= 0) replies.splice(at, 1);
      finish(note, false);
    },
    done: (ok) => {
      for (const note of [...held.keys()]) finish(note, ok);
    },
  };
}

/** Every batch's replies on their way, for `replyWritten`: an older hub's fallback says each as the hub takes it. */
const reserved = new Set<ReservedReplies>();

/** Reserves as `reserveBatchReplies` does, and hears an older hub's one-by-one writes (`replyWritten`) for it. */
export function takeBatchReplies(deliverable: string): ReservedReplies {
  const r = reserveBatchReplies(deliverable);
  if (!r.replies.length) return r;
  reserved.add(r);
  const done = r.done;
  return { ...r, done: (ok) => (reserved.delete(r), done(ok)) };
}

/** An older hub took one reply of a batch on its own (`sendRepliesAware`'s fallback): it leaves its queue at once. */
export function replyWritten(note: string, body: string): void {
  for (const r of reserved) if (r.replies.some((x) => x.note === note && x.body === body)) r.written(note);
}

// An older hub's one-by-one fallback says each reply it wrote (`holdCompat.ts::sendRepliesAware`).
setReplyWrittenHook(replyWritten);
