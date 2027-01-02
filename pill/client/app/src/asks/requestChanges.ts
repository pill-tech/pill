// Request changes asks what to change before it goes (bugs/triage #41004). On a sign-off whose file is pinned (`AskPin`),
// on a page ask's answer bar (`AnswerBar`) and on its card (`AskCard`), a first tap on Request changes with nothing
// written yet opens a field, "What changes?", instead of sending an empty no; the second tap (or ⌘/Ctrl+Enter) sends
// it, with whatever was typed or spoken. Notes already waiting (Send notes) or a comment already held go in one tap, as
// before: there is something to act on.

/** What changes?'s field as a pinned file's answers draw it (`RequestComposer`, Questions.tsx; `AskPin` owns its state). */
export type RequestComposerProps = {
  /** In Expanded or Compare's foot: one line where there is room. */
  line: boolean;
  text: string;
  busy: boolean;
  why: string;
  thread?: string;
  project?: string;
  /** The field, handed out as it mounts (`on`) and goes: the one in view takes the caret. */
  area: (el: HTMLTextAreaElement, on: boolean) => void;
  onText: (v: string, spoken: boolean) => void;
  /** Its mic, by id, is in use: recording, writing down, or saying why no words came. False again after, and as it goes. */
  onVoice?: (mic: string, on: boolean) => void;
  onCancel: () => void;
  onSend: (e: MouseEvent) => void;
};

/** Whether a tap on Request changes opens the field first, rather than sending the no now. */
export function shouldPromptForChanges(i: { notes: number; hasComment: boolean; composerOpen: boolean }): boolean {
  return i.notes <= 0 && !i.hasComment && !i.composerOpen;
}

/**
 * What a change request sent from a pinned file's answers said, by ask and part: the answer taken lets go of the part's
 * held note (`held.ts`), so an Undo that opens the ask again would otherwise show an empty field. Kept until Cancel,
 * Approve or notes taking over forget it (`forgetRequest`), or it is too old; read as often as the ask is drawn again
 * (a refused send, an Undo, a step away and back). Only this brings What changes? back open: a comment written
 * elsewhere (a thread's card) never does. In memory only, never on the device.
 */
const asked = new Map<string, { note: string; dictated: boolean; at: number }>();
/** A request older than this is not brought back: an Undo comes within seconds. */
const KEPT_MS = 10 * 60_000;
const key = (ask: string, part: string) => `${ask}\0${part}`;

export function rememberRequest(ask: string, part: string, note: string, dictated: boolean): void {
  if (!note.trim()) return void asked.delete(key(ask, part));
  asked.set(key(ask, part), { note, dictated, at: Date.now() });
}

/** The change request remembered for this part, or none (never one, or too old: then it is let go). */
export function rememberedRequest(ask: string, part: string): { note: string; dictated: boolean } | null {
  const k = key(ask, part);
  const got = asked.get(k);
  if (!got) return null;
  if (Date.now() - got.at > KEPT_MS) {
    asked.delete(k);
    return null;
  }
  return { note: got.note, dictated: got.dictated };
}

/**
 * What a pinned file's answers do with this part's change request as they are drawn again (`AskPin`): open What
 * changes? again with its words (`reopen`), let go of words the part still holds from a request too old to open again
 * (`letGo`), or nothing. `held` is what the part holds now (`held.ts`).
 *
 * - Words the part holds that differ from the copy (edited on a thread's card since the Undo) are the request now: they
 *   open, never the copy sent before, and the copy follows them (kept from when the request was sent).
 * - Too old, the copy is let go; if the part still holds the words as sent, they go too, rather than ride unseen on the
 *   next Approve or one-tap Request changes. Words edited since stay: they are a comment the member wrote.
 */
export function recallRequest(
  ask: string,
  part: string,
  held: { note?: string; dictated?: boolean },
): { reopen: { note: string; dictated: boolean } } | { letGo: true } | null {
  const k = key(ask, part);
  const got = asked.get(k);
  if (!got) return null;
  const words = held.note ?? "";
  if (Date.now() - got.at > KEPT_MS) {
    asked.delete(k);
    return words === got.note ? { letGo: true } : null;
  }
  if (words.trim() && words !== got.note) {
    const dictated = !!held.dictated;
    asked.set(k, { note: words, dictated, at: got.at });
    return { reopen: { note: words, dictated } };
  }
  return { reopen: { note: got.note, dictated: got.dictated } };
}

export function forgetRequest(ask: string, part: string): void {
  asked.delete(key(ask, part));
}
