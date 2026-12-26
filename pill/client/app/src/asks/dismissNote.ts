// What the note of a dismissal holds while its window is open, and after a refusal (`DismissAsk.tsx`): its words, whether
// they were spoken, and the files and references attached. Kept in `held.ts` beside what the ask's parts hold, so its
// uploads, chips and previews are the ones an answer's comment has, and all of it goes with the ask. Under keys no part
// answers to: the hub's part ids are words, never starting with a control character, and nothing walks what an ask
// holds but by its parts' own ids (`sendRow`, `rowAnswer`, `focusQueue`, the card, the ask's screen), so nothing here
// is ever read as an answer or sent with one.

import type { Row } from "@pill/sync";
import { carriesNote } from "./noteWords";
import { heldNow, hold, release } from "./held";
import type { Held } from "./held";

/** The note being written, while its window is open. */
export const DISMISS_NOTE = "\u0000dismiss";
/** The note as last sent: what Dismiss on that ask opens with again, if the hub did not take it. */
export const DISMISS_SENT = "\u0000dismiss-sent";

const holdsAny = (h: Held) => !!h.note?.trim() || carriesNote(h);

/** The window opens on `ask`: with what it was last dismissed with when that was not taken, else empty. */
export function openNote(ask: string): void {
  const kept = heldNow(ask, DISMISS_SENT);
  release(ask, DISMISS_NOTE);
  if (holdsAny(kept)) hold(ask, DISMISS_NOTE, { ...kept });
}

/** The note as typed; emptied, it is no longer a spoken one. */
export function typedNote(ask: string, note: string): void {
  hold(ask, DISMISS_NOTE, note.trim() ? { note } : { note, dictated: undefined });
}

/** The note with the words a mic put in it: it goes signed as dictated. */
export function spokenNote(ask: string, note: string): void {
  hold(ask, DISMISS_NOTE, { note, dictated: true });
}

/** The window has closed: the note goes, its previews let go of, and what is still going up stops. */
export function closeNote(ask: string): void {
  release(ask, DISMISS_NOTE);
}

/** The note goes to the hub: kept as sent until its answer, so one refused is never lost. What it held. */
export function sendNote(ask: string): Held {
  const h = heldNow(ask, DISMISS_NOTE);
  if (holdsAny(h)) hold(ask, DISMISS_SENT, { note: h.note, dictated: h.dictated, noteFiles: h.noteFiles, noteRefs: h.noteRefs });
  else release(ask, DISMISS_SENT);
  return h;
}

/** The ask ended some other way: what was sent has nowhere to go again. */
export function dropSent(ask: string): void {
  release(ask, DISMISS_SENT);
}

/** What a dismissal carries besides its words, as the hub will keep it on the ask (`Withdrawn`): drawn ahead of it. */
export function carriedRow(h: Held): Row {
  const files = h.noteFiles ?? [];
  const refs = h.noteRefs ?? [];
  return {
    ...(files.length ? { note_files: files.map((f) => f.id), note_stored: files.map((f) => ({ id: f.id, name: f.name, mime: f.media_type, size: f.size })) } : {}),
    ...(refs.length ? { note_refs: refs.map((r) => ({ kind: r.kind === "item" ? "task" : r.kind, id: r.id, title: r.title })) } : {}),
  };
}
