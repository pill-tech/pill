// A reply that waits on a note no longer there: its draft was discarded on another device (a discard made here drops the
// reply itself, `DeliverableSurface`). It has no card to be read or removed on, and the hub refuses a whole batch or
// answer for one reply that names no note, so it leaves the queue (`replyQueue.ts`), which every count and every sender
// reads: an ask's answer, a notice, Start thread and a file's own Send.
//
// Only on the hub's own word, asked for that one note: a list may be cut short, or read before the note was made. A read
// that fails, is late, or cannot say leaves the reply where it is, as does a note the hub has not named yet (`opt:dnt:…`).
//
// A note that is there but still a draft (its Send was refused) keeps its reply too, but the hub refuses a send that
// carries it: the same read says which those are, so an ask's answer and Start thread hold them back.

import { flush } from "solid-js";
import { listNotes, type NotesListResponse } from "./hubBridge";
import { isOptimisticNote } from "./notes/notesModel";
import { queueReply, queuedReplies } from "./replyQueue";

/** How long a send waits to hear whether the notes its replies are on are still there, before it goes on without. */
export const GONE_READ_MS = 5_000;

/**
 * Whether a read of one note (`listNotes` with `note`) says it is gone. A hub that predates `note` answers with its
 * list: the note is gone only if that list is all there is.
 */
export function saysGone(page: Pick<NotesListResponse, "notes" | "more"> | null | undefined, note: string): boolean {
  const notes = page?.notes;
  if (!Array.isArray(notes) || notes.some((n) => n.id === note)) return false;
  return notes.length === 0 || page!.more === false;
}

/** What the hub said of the notes asked about: those still drafts, and those it gave no answer for (failed, late, cannot say). */
export interface RepliesSaid {
  drafts: ReadonlySet<string>;
  unanswered: ReadonlySet<string>;
}

/**
 * Drops the replies waiting on `deliverable`'s notes that are gone. `here`: notes known to be there, not asked about.
 * Nothing waiting, nothing read. Never rejects, and never waits longer than `ms`. Says what was heard of the rest, so a
 * caller that already knew a note was a draft never takes silence for its having been sent.
 */
export async function askGoneReplies(deliverable: string, here?: ReadonlySet<string>, ms = GONE_READ_MS): Promise<RepliesSaid> {
  const drafts = new Set<string>();
  const asked = [...queuedReplies(deliverable).keys()].filter((note) => !isOptimisticNote(note) && !here?.has(note));
  const unanswered = new Set(asked);
  if (!asked.length) return { drafts, unanswered };
  const reads = Promise.all(
    asked.map(async (note) => {
      const page = await listNotes(deliverable, { note }).catch(() => null);
      const found = page?.notes?.find((n) => n.id === note);
      if (saysGone(page, note)) queueReply(deliverable, note, null);
      else if (!found) return;
      else if (found.batch_state === "draft") drafts.add(note);
      unanswered.delete(note);
    }),
  );
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<void>((done) => (timer = setTimeout(done, ms)));
  await Promise.race([reads, late]);
  clearTimeout(timer);
  // The queue as it is now, for a send that takes from it next: a signal read right after its write may give the one before.
  flush();
  return { drafts, unanswered };
}

/**
 * `askGoneReplies` for a send: which notes asked about are still drafts. Their replies stay queued, and the send keeps
 * them back (`ReservedReplies.keep`); one with no answer goes with it.
 */
export async function dropGoneReplies(deliverable: string, here?: ReadonlySet<string>, ms = GONE_READ_MS): Promise<ReadonlySet<string>> {
  return (await askGoneReplies(deliverable, here, ms)).drafts;
}
