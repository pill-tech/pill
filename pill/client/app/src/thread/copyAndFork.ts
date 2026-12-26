// What Copy takes from a message or a finished reply, where a fork from one is cut (`thread.fork`), which threads may
// be forked, and a fork's line naming where it came from. Pure, so the tests read them with no page; drawn by
// `MessageActions.tsx`.

import type { Row } from "@pill/sync";
import { readAttached, withoutDescriptors } from "../attach/format";
import type { Block, Turn } from "./blocks";
import { stripBriefContext } from "./brief";
import { stripSentPasteMarkers } from "./sentPaste";

const s = (v: unknown): string => (typeof v === "string" ? v : "");

type Reply = Extract<Turn, { kind: "ag" }>;

/**
 * A message's own words, as Copy takes them: never the files block the app writes under them, nor what goes unseen
 * with a brief (`stripBriefContext`: ids, paths, a spec meant for the agent). `stripBrief: false` keeps everything
 * after the brief's mark: for words already cut where they may be (a member's in-app message, as drawn), or a message
 * that carries no brief (one a channel brought in), whose every word is drawn and so copied. `stripAttached: false`
 * keeps a `pill-attached` block as words: a message that may carry none (`mayCarryAttached`: one a channel brought in)
 * is copied whole, for a block in it is its sender's words, and so is all it would cut (a file descriptor at its end
 * too). A long paste's words stand in place, without the marks around them; `stripPastes: false` keeps the marks: a
 * message drawn with none read (`mayCarryInline`), or one whose reader wants them.
 */
export function messageWords(text: string, opts?: { stripBrief?: boolean; stripAttached?: boolean; stripPastes?: boolean }): string {
  const words = opts?.stripBrief !== false ? stripBriefContext(text).shown : text;
  const a = opts?.stripAttached !== false ? readAttached(words) : null;
  // A legacy file descriptor at its end is the hub's only where a block may be (#44299 N1): in one that may carry none
  // it is its sender's words, copied whole.
  const own = a?.words ?? (opts?.stripAttached !== false ? withoutDescriptors(words) : words);
  return (opts?.stripPastes !== false ? stripSentPasteMarkers(own) : own).trim();
}

/** A finished reply's words as Markdown: its text blocks in order, a blank line between; never its work or thinking. */
export function replyWords(turn: Pick<Reply, "blocks">): string {
  return turn.blocks
    .filter((b): b is Extract<Block, { kind: "text" }> => b.kind === "text")
    .map((b) => b.text.trim())
    .filter(Boolean)
    .join("\n\n");
}

/**
 * Where a fork from a reply is cut: the piece that ended its turn. None while it runs, nor for a part a steer cut off,
 * nor for a turn that failed (its error card is its end; fork from the message before it instead).
 */
export function replyForkPoint(turn: Pick<Reply, "live" | "ended"> & { how?: string | null }): number | null {
  if (turn.live || turn.how === "failed") return null;
  return typeof turn.ended === "number" && turn.ended > 0 ? turn.ended : null;
}

/** Whether a thread may be forked: one the record has, never a channel's conversation (the owner's on a line, a contact's). */
export function forkable(row: Row | null | undefined): boolean {
  const origin = (row?.origin ?? null) as Row | null;
  return !!row && !!s(row.id) && !row.assistant && s(origin?.kind) !== "channel";
}

/** The thread a thread was forked from, by its id; none for any other thread. */
export function forkedFrom(row: Row | null | undefined): string | null {
  const parent = (row?.parent ?? null) as Row | null;
  return parent && s(parent.as) === "fork" && s(parent.thread) ? s(parent.thread) : null;
}

/** The fork's line, by its parent's title; plainly when the parent is gone or has none. */
export function forkedFromWords(parentTitle: string | null | undefined): string {
  const title = (parentTitle ?? "").trim();
  return title ? `Forked from ${title}` : "Forked from a previous thread";
}

/** The thread a `thread.fork` made, from its answer's output (`{ kind: "created", row: { id } }`). */
export function forkMade(output: unknown): string | null {
  const row = ((output ?? {}) as Row).row as Row | undefined;
  const id = s(row?.id);
  return id.startsWith("thr_") ? id : null;
}

/** Where the device keeps "Never show this again" for the fork's confirm: "1" once ticked on a fork that was made. */
export const FORK_SKIP_CONFIRM_KEY = "pill.fork.skip_confirm";

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/** The device's storage, or none where it can't be read (a private window, a page with storage off). */
function storeOf(storage?: Store | null): Store | null {
  if (storage !== undefined) return storage;
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** Whether a fork goes ahead with no confirm: the member said never to show it again, on this device. */
export function skipForkConfirm(storage?: Store | null): boolean {
  try {
    return storeOf(storage)?.getItem(FORK_SKIP_CONFIRM_KEY) === "1";
  } catch {
    return false;
  }
}

/** Keeps "Never show this again" on this device (or forgets it); quietly nothing where storage can't be written. */
export function setSkipForkConfirm(skip: boolean, storage?: Store | null): void {
  try {
    const s = storeOf(storage);
    if (skip) s?.setItem(FORK_SKIP_CONFIRM_KEY, "1");
    else s?.removeItem(FORK_SKIP_CONFIRM_KEY);
  } catch {
    /* storage refused: the confirm shows again next time */
  }
}

/** The confirm's lead: from a message or a reply, the conversation up to it; from the thread's More, all of it. */
export function forkConfirmLead(upto?: number | null): string {
  return typeof upto === "number" && upto > 0 ? "Starts a new thread with the conversation up to this point." : "Starts a new thread with a copy of this conversation.";
}
