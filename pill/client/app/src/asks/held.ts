// What an answer holds while the hub decides, kept outside the card that gave it. The app draws an answer before the
// hub takes it (the part shown answered, or the ask gone from the list), and that unmounts the card; when the hub
// refuses, the draw is taken back and the card is drawn again, fresh. So the words typed, whether the field was open,
// the options picked, the note to go with the answer and why it was refused are kept here, by ask and part, and every
// card reads them back. Kept in memory only, never on the device: a private part's words never reach storage. Taken,
// an answer lets go of them; so does the hub's word that a part was answered, or its ask closed, by any other way.
// Files uploaded for a `file` part are held here too, by the ids the hub gave them (never their bytes), so stepping
// away from the ask and back never loses or uploads them again; a picture's preview is a `blob:` address of this page,
// let go of (revoked) the moment nothing holds it any more.
// The note an ask is dismissed with is held here too (`dismissNote.ts`), under keys that are no part's id.

import { createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import type { PendingRef } from "../attach/format";
import { the } from "../sync";

/** A file uploaded for a `file` part and held for its answer: the id the hub gave it, and what it is called. */
export type HeldFile = {
  id: string;
  name: string;
  media_type: string;
  size: number;
  /** A picture's preview, made on this page (`blob:`): revoked once it is no longer held. */
  thumbUrl?: string;
};

export type Held = {
  /** The words typed, as they were. */
  words?: string;
  /** Answer in words was open. */
  open?: boolean;
  /** The options picked, by id. */
  picked?: string[];
  /** Why the hub refused it, in plain words. */
  why?: string;
  /** A note to go with the answer, as typed; the field is open while it is set, even empty. */
  note?: string;
  /** The part was rewritten by its asker since it was drawn: said on it until it is edited, sent or dismissed. */
  changed?: boolean;
  /** The revision the part was read at before it was rewritten: what an answer goes with until it is looked at. */
  before?: number;
  /** Files uploaded for it, in the order they were added (`file` parts). */
  files?: HeldFile[];
  /** How many of its files are still on their way up: nothing is sent while any is. */
  uploading?: number;
  /**
   * Files attached to the comment beside the answer (or to Answer in words), in the order added: kept apart from
   * `files`, which answer a `file` part. Sent as the answer's `note_files`.
   */
  noteFiles?: HeldFile[];
  /** How many of the comment's files are still on their way up: nothing is sent while any is. */
  noteUploading?: number;
  /** References attached to the comment (a thread, a project, an outcome, a task…): sent as the answer's `note_refs`. */
  noteRefs?: PendingRef[];
  /** Its comment or its words were spoken (a mic put them in): the answer goes signed as dictated (`dictation/signature.ts`). */
  dictated?: boolean;
  /**
   * A `model` part's pick, as the unified picker holds it (`askEdits.ts`'s `ModelPick`): `null` is Use default, where
   * the part allows it. Left out, the asker's suggestion stands.
   */
  model?: { model: string | null; harness: string | null; effort: string | null; speed?: string | null } | null;
  /**
   * A proposal (a `change` part) as the member edited it in place, not sent yet (`askEdits.ts`): the draft goes as one
   * `ask.edit` before the yes (`askEditSend.ts`). Let go with everything else the part holds.
   */
  edit?: { draft: unknown };
};

/** Every preview a map holds. */
const thumbsOf = (m: Readonly<Record<string, Held>>): Set<string> => {
  const out = new Set<string>();
  for (const h of Object.values(m)) for (const f of [...(h.files ?? []), ...(h.noteFiles ?? [])]) if (f.thumbUrl) out.add(f.thumbUrl);
  return out;
};

/** Lets go of a preview: the page frees what its `blob:` address held. */
export function revokeThumb(url: string | undefined): void {
  if (url && typeof URL !== "undefined" && typeof URL.revokeObjectURL === "function") URL.revokeObjectURL(url);
}

/** Told of every part whose hold is let go of whole (answered, put away, its ask closed): `fileUploads.ts` stops its uploads. */
const letGoWatchers = new Set<(ask: string, part: string) => void>();
export function onLetGo(fn: (ask: string, part: string) => void): () => void {
  letGoWatchers.add(fn);
  return () => letGoWatchers.delete(fn);
}

const [held, setHeldSignal] = createSignal<Readonly<Record<string, Held>>>({}, { ownedWrite: true });
/** What is held as last written: a write to the signal shows only once it settles, and the watches below can't wait. */
let latest: Readonly<Record<string, Held>> = {};
const setHeld = (next: (was: Readonly<Record<string, Held>>) => Readonly<Record<string, Held>>): void => {
  const was = latest;
  const now = next(was);
  if (now === was) return;
  latest = now;
  setHeldSignal(() => now);
  // A preview nothing holds any more is let go of at once: no `blob:` address outlives its file.
  const kept = thumbsOf(now);
  for (const url of thumbsOf(was)) if (!kept.has(url)) revokeThumb(url);
  for (const k of Object.keys(was)) {
    if (k in now) continue;
    const at = k.indexOf(":");
    for (const fn of letGoWatchers) fn(k.slice(0, at), k.slice(at + 1));
  }
};
const holds = (ask: string) => Object.keys(latest).some((k) => k.startsWith(`${ask}:`));

const key = (ask: string, part: string) => `${ask}:${part}`;

/** What one part holds; nothing when it holds nothing. Read in a tracked scope, wakes it when that changes. */
export function heldOf(ask: string, part: string): Held {
  return held()[key(ask, part)] ?? {};
}

/**
 * What one part holds as last written, read untracked: for code that writes again at once (an upload landing, a count
 * of what is going), which can't wait for the signal to settle and must never write back a stale read.
 */
export function heldNow(ask: string, part: string): Held {
  return latest[key(ask, part)] ?? {};
}

/** A patch that is the member's own edit (words, picks, files, a note or what it carries): it settles a "changed" said on the part. */
const isEdit = (patch: Held) =>
  patch.changed === undefined && ("words" in patch || "picked" in patch || "note" in patch || "files" in patch || "noteFiles" in patch || "noteRefs" in patch || "model" in patch);

/**
 * What dropping a part's words (a Cancel that puts them away) leaves of its spoken mark: with no comment left beside
 * them, nothing of the part is spoken any more, so a comment typed after never goes signed as dictated. Words only
 * folded away and kept (Use the buttons) keep their mark: opened again and sent, they are still the spoken ones.
 */
export function wordsGone(ask: string, part: string): Held {
  return heldOf(ask, part).note?.trim() ? {} : { dictated: undefined };
}

/** Keeps more of what a part holds. Words, picks, files or a note changed again settle a "changed" said on it. */
export function hold(ask: string, part: string, patch: Held): void {
  holdFrom(ask, part, () => patch);
}

/**
 * Keeps more of what a part holds, the patch made from what it holds as last written (never a stale read). `edit`
 * false: the change is not the member's (an upload started earlier landing), so a "changed" said on the part, and the
 * revision it was read at before, stay as they are: an asker's rewrite made while a file was going up is still said,
 * and an answer still goes with the revision read before it (`expect.ts`).
 */
export function holdFrom(ask: string, part: string, make: (h: Held) => Held, edit = true): void {
  const k = key(ask, part);
  setHeld((was) => {
    const patch = make(was[k] ?? {});
    const edited = edit && isEdit(patch);
    return { ...was, [k]: { ...was[k], ...patch, ...(edited ? { changed: false } : {}) } };
  });
  watchAsk(ask);
}

/** The asks something is held for, each watched until it holds nothing: what ends the watch. */
const watching = new Map<string, () => void>();
/**
 * The asks this device's copy has shown open since their watch began. Until then no row is no word at all: the ask
 * may not have reached the copy yet (opened from a notification or a link while the copy catches up, drawn meanwhile
 * from the hub's answer), so it lets go of nothing.
 */
const seenOpen = new Set<string>();

/**
 * Watches an ask while one of its parts holds something, so what it holds goes once the hub says the part was
 * answered or the ask closed some other way (another device, Hive, a rule, a batch): never brought back stale if the
 * ask opens again. A row drawn ahead of the hub's answer (`pending`) decides nothing, since a refusal takes it back.
 */
function watchAsk(ask: string): void {
  if (watching.has(ask)) return;
  let stop: () => void;
  try {
    stop = the().watchRow("ask", ask, (row, pending) => {
      if (!pending) settled(ask, row);
    });
  } catch {
    return; // Before the engine has started: nothing to watch.
  }
  // The first value can come at once, and let go of all: then there is nothing left to watch.
  if (!holds(ask)) {
    stop();
    seenOpen.delete(ask);
  } else watching.set(ask, stop);
}

/**
 * The hub's word on an ask: a part it says is answered lets go of what it held, and an ask no longer open (answered,
 * withdrawn) lets go of all of them; so does one gone from the copy, once the copy has shown it open. Still open, an
 * unanswered part keeps its words, picks and refusal.
 */
export function settled(ask: string, row: Row | null): void {
  const open = row?.state === "open";
  if (open) seenOpen.add(ask);
  // Not in the copy yet: it says nothing of the ask.
  else if (row === null && !seenOpen.has(ask)) return;
  const answered = new Set(open ? ((row?.parts as Row[] | undefined) ?? []).filter((p) => p.answer).map((p) => String(p.id)) : []);
  const prefix = `${ask}:`;
  const gone = Object.keys(latest)
    .filter((k) => k.startsWith(prefix) && (!open || answered.has(k.slice(prefix.length))))
    .map((k) => k.slice(prefix.length));
  setHeld((was) => {
    if (!gone.length) return was;
    const next = { ...was };
    for (const part of gone) delete next[key(ask, part)];
    return next;
  });
  unwatchIfEmpty(ask);
}

function unwatchIfEmpty(ask: string): void {
  const stop = watching.get(ask);
  if (!stop || holds(ask)) return;
  watching.delete(ask);
  seenOpen.delete(ask);
  stop();
}

/**
 * Counts a part as read up to `rev` (`unseenSince`), or up to the part as this copy has it now when `rev` is left out:
 * a part never read before is left as it is.
 */
function markSeen(ask: string, part: string, rev?: number): void {
  const k = key(ask, part);
  const was = seen.get(k);
  if (was === undefined) return;
  let at = rev;
  if (at === undefined) {
    try {
      const p = ((the().row("ask", ask)?.parts as Row[] | undefined) ?? []).find((x) => String(x.id) === part);
      at = Number(p?.updated_rev ?? 0);
    } catch {
      return; // Before the engine has started: nothing newer to count as read.
    }
  }
  seen.set(k, Math.max(was, Number.isFinite(at) ? at : 0));
}

/**
 * The hub refused an answer on a part rewritten since it was read: that refusal, said on the part, is the look, so
 * the "changed" it said is settled and the next answer goes with the revision drawn now. `seen` advances to the part's
 * `updated_rev` in this device's copy: a refusal is never said twice for one rewrite. A refusal that comes ahead of the
 * copy's sync advances it only as far as the copy has it; the rewrite itself is marked as usual once it lands.
 */
export function refusedAsRewritten(ask: string, part: string, why: string): void {
  hold(ask, part, { why, changed: false, before: undefined });
  markSeen(ask, part);
}

/**
 * A rewrite said on a part was looked at (its Dismiss, the ask's Show changes): the "changed" is settled and the part
 * counts as read up to `rev`, the revision drawn (left out: the part as this copy has it), so the next answer goes
 * with it, whether or not a draw has marked the rewrite yet (`unseenSince`).
 */
export function dismissChanged(ask: string, part: string, rev?: number): void {
  const h = heldNow(ask, part);
  if (h.changed || h.before !== undefined) hold(ask, part, { changed: false, before: undefined });
  markSeen(ask, part, rev);
}

/** The revision each part was last seen rewritten at (`Part.updated_rev`), by ask and part. */
const seen = new Map<string, number>();

/** The ids a part offers to pick from now, or null when it offers none: what a pick of it is checked against. */
export function offersOf(part: Row): string[] | null {
  const s = (part.spec ?? {}) as Row;
  const k = String(s.kind ?? "");
  if (k === "choice") return ((s.options as Row[] | undefined) ?? []).map((o) => String(o.id ?? ""));
  if (k === "pick") return ((s.from as unknown[] | undefined) ?? []).map((o) => String(o ?? ""));
  return null;
}

/**
 * A part as it is drawn now: when its asker rewrote it since it was last drawn (`updated_rev` went up), it is marked
 * changed, whatever it holds, and what it holds is kept, with picks of options it no longer offers dropped
 * (`options`: the ids it offers now, or null when it offers none); an answer then goes with the revision it was read
 * at before (`expect.ts`), so one made before looking is refused. Drawn the first time, or not rewritten, it is left
 * as it is. `read` false: drawn where its words are not read (a row of Needs you), which marks a rewrite of a part read
 * before but never counts as the first read of one.
 */
export function seenRev(ask: string, part: string, rev: number, options: string[] | null, read = true): void {
  const k = key(ask, part);
  const was = seen.get(k);
  if (was === undefined && !read) return;
  seen.set(k, Math.max(was ?? 0, rev));
  if (was === undefined || rev <= was) return;
  const h = heldNow(ask, part);
  const picked = h.picked === undefined ? undefined : options === null ? [] : h.picked.filter((o) => options.includes(o));
  hold(ask, part, { ...(picked !== undefined ? { picked } : {}), changed: true, before: h.changed && h.before !== undefined ? h.before : was });
}

/**
 * The revision a part was last read at, when its asker has rewritten it since (its `updated_rev` now is past it);
 * else nothing. A rewrite that lands while the part is drawn nowhere is never marked by `seenRev`: this is what an
 * answer and a row's tick read, so neither goes with a revision the member has not seen.
 */
export function unseenSince(ask: string, part: string, rev: number): number | undefined {
  const was = seen.get(key(ask, part));
  return was !== undefined && rev > was ? was : undefined;
}

/**
 * What one part holds as a row of Needs you reads it (`updated_rev`: the part's own now), tracked as `heldOf`: a
 * rewrite not yet looked at is said as changed, with the revision read before, though no draw has marked it yet.
 */
export function heldAt(ask: string, part: string, rev: number): Held {
  const h = heldOf(ask, part);
  if (h.changed) return h;
  const was = unseenSince(ask, part, rev);
  return was === undefined ? h : { ...h, changed: true, before: was };
}

/**
 * An ask's row drawn (Needs you, the phone's Inbox): each open part read before and rewritten since is marked as its
 * own draw would (`seenRev`), so the row loses its tick and the part says it changed wherever it is drawn next.
 */
export function rowRewrites(ask: Row): void {
  const id = String(ask.id ?? "");
  for (const p of (ask.parts as Row[] | undefined) ?? []) {
    if (!p.answer) seenRev(id, String(p.id ?? ""), Number(p.updated_rev ?? 0), offersOf(p), false);
  }
}

/** Lets go of all a part holds: its answer was taken, or put away. */
export function release(ask: string, part: string): void {
  const k = key(ask, part);
  setHeld((was) => {
    if (!(k in was)) return was;
    const next = { ...was };
    delete next[k];
    return next;
  });
  unwatchIfEmpty(ask);
}
