// How an answer goes to the hub, wherever it was given: the ask's card, its page, or a row's tick (`sendRow.ts`). What
// goes with it (the comment beside the part, the notes made in Review), what is kept when it is refused, and what is
// felt under the finger. No card here: the rows on Home send answers without fetching one.

import type { Row } from "@pill/sync";
import { send } from "../sync";
import { str } from "../ui";
import { hapticNotify } from "../platform/haptics";
import { withOnce } from "./ShownOnce";
import { answering } from "./askRow";
import { THIS_STOPPED, isRewrittenRefusal, refusalWords, stoppedPart } from "./refusalWords";
import { heldNow, hold, refusedAsRewritten, release } from "./held";
import { signAnswer } from "./dictatedAnswer";
import { NOTE_UPLOADING, noteCarried, noteGoing, noteSaid } from "./noteWords";
import { expectRev } from "./expect";
import { joinWords, noteWith } from "./lead";
import { LEFT_NOTES } from "./askReviewNotes";
import { askNotesFor, askNotesText, clearAskNotes } from "./askNotes";
import type { Value } from "./when";
import { confirms, flushEdits, markGoing } from "./askEditSend";
import { capsuleLeaves } from "./CapsuleHead";
import { otherAnswer } from "./setupPush";

/**
 * Answers a part; `note`: his words with it (part 9), kept on the answer; `carried`: the files and references his
 * comment carries (`note_files`, `note_refs`), left out when it carries none.
 */
export function answer(ask: string, part: string, value: Record<string, unknown>, note?: string, carried: NoteCarried = {}) {
  return withOnce(answering([ask], send("ask.answer", { ask, part, value, through: "web", ...(note ? { note } : {}), ...carried, ...expectRev(ask, part) })));
}

/** What a comment carries besides its words, as an answer sends it. */
export type NoteCarried = ReturnType<typeof noteCarried>;


/**
 * What goes with a part's answer besides its value: the comment typed beside it (or `note`, when given), and the notes
 * made in Review on what the ask brings (`askNotes.ts`), after the comment, or after the words when the answer is words.
 */
export function joinNotes(ask: string, part: string, value: Record<string, unknown>, note?: string): { value: Record<string, unknown>; note: string | undefined } & NoteCarried {
  // As last written: a comment put back a moment ago (`ensureActive`) is not in the signal yet.
  const kept = heldNow(ask, part);
  note = note ?? noteWith(value, kept.note);
  // A View attached to it that this hub takes no reference to: by its ID in the words that go, never dropped unsaid.
  if (value.kind === "text") value = { ...value, text: noteSaid(String(value.text ?? ""), kept) };
  else note = noteSaid(note, kept) || undefined;
  const bound = askNotesText(askNotesFor(ask, part));
  if (bound) {
    if (value.kind === "text") value = { ...value, text: joinWords(String(value.text ?? ""), bound) };
    else note = joinWords(note, bound);
  }
  // Spoken (a mic, or Play aloud's listen-after, put the comment or the words in): signed as dictated, last, after the
  // notes above, on every path an answer goes by (`dictatedAnswer.ts`).
  ({ value, note } = signAnswer(heldNow(ask, part).dictated, value, note));
  // A choice that sends only notes on a page or a pinned file (`askReviewNotes.ts`): said in words, never empty.
  if (value.kind === "text" && !String(value.text ?? "").trim()) value = { ...value, text: LEFT_NOTES };
  // The comment's files and references go with any answer, words too: never dropped for being beside words.
  return { value, note, ...noteCarried(heldNow(ask, part)) };
}

/**
 * Answers a part and waits for the hub: none when it took the answer, else why not, in plain words. Why is kept with
 * what the part holds (`held.ts`), outside the card: the answer is drawn before the hub takes it, which can unmount the
 * card, and a card drawn again after a refusal reads it back. Taken, the part lets go of all it held. A note typed
 * beside the part (Add a comment) goes with any answer but words; `note`, when given, is the comment instead. Notes
 * made in Review on what the ask brings (`askNotes.ts`) go too, after the comment, or after the words when the answer
 * is words; taken, they are let go, refused, they stay.
 */
export function answered(ask: string, part: string, value: Record<string, unknown>, note?: string, opts?: { quiet?: boolean }): Promise<string | null> {
  // Felt under the finger as `answerStart` says: on the tap that sends it, and again only if the hub refuses it.
  return answerStart(ask, part, value, note, opts).settle;
}

/**
 * Answers several parts of one ask in turn, each as `answered` does, felt as none of them: why the first one refused was,
 * the rest not sent; none when all were taken.
 */
export async function answerEach(ask: string, go: ReadonlyArray<{ part: Row; value: Value | null }>): Promise<string | null> {
  // The first answer can close the ask, which lets go of all its parts hold: each one's comment and files are kept here,
  // and put back before it goes.
  const list = go.map((q) => ({ part: str(q.part.id), value: q.value as Record<string, unknown>, held: heldNow(ask, str(q.part.id)) }));
  for (const a of list) {
    if (heldNow(ask, a.part) !== a.held && !Object.keys(heldNow(ask, a.part)).length) hold(ask, a.part, a.held);
    const why = await answered(ask, a.part, a.value, undefined, { quiet: true });
    if (why) return why;
  }
  return null;
}

/**
 * Answers a part as `answered` does, and says whether the answer went out at once (`sent`): the hub's command made in
 * this same call, so the copy draws it answered now (`predict.ts`) and a screen may move on without waiting for the
 * hub. Not sent at once: refused here before anything went (a comment's file still going up), or a
 * proposal the member edited goes first (`flushEdits`), which the yes waits on. `settle` is why the hub refused it,
 * or none when it took it, as `answered` says.
 *
 * Felt under the finger (`quiet` leaves it to a caller feeling a whole batch, as sendRow.ts does): success on the tap
 * that sends the answer, in this same call, as the copy draws it answered (never after the hub's round trip, which
 * lands long after the card has gone); a warning if it is refused, here or later by the hub. Never success twice.
 */
export function answerStart(ask: string, part: string, value: Record<string, unknown>, note?: string, opts?: { quiet?: boolean; behind?: boolean }): { sent: boolean; settle: Promise<string | null> } {
  const warn = (): void => {
    if (!opts?.quiet) hapticNotify("warning");
  };
  // An answer to another ask: a made project's setup discussion no longer takes the screen (`setupPush.ts`). One sent
  // behind something else (`behind`) said so as it was given: the member may have answered another ask since.
  if (!opts?.behind) otherAnswer(ask);
  // A file of the comment still on its way up: nothing is sent until it is (the buttons say Uploading…).
  if (noteGoing(heldNow(ask, part))) {
    hold(ask, part, { why: NOTE_UPLOADING() });
    warn();
    return { sent: false, settle: Promise.resolve(NOTE_UPLOADING()) };
  }
  let carried: NoteCarried;
  ({ value, note, ...carried } = joinNotes(ask, part, value, note));
  hold(ask, part, { why: "" });
  // Its fields held still while the answer, and the edit before it, are on their way.
  markGoing(ask, part, true);
  const finish = (why: string | null, rewritten: boolean): string | null => {
    markGoing(ask, part, false);
    if (why && rewritten) refusedAsRewritten(ask, part, why);
    else if (why) hold(ask, part, { why });
    else {
      release(ask, part);
      clearAskNotes(ask, part);
    }
    return why;
  };
  const go = (): Promise<string | null> => {
    let sent: ReturnType<typeof answer>;
    try {
      sent = answer(ask, part, value, note || undefined, carried);
    } catch (e) {
      warn();
      return Promise.resolve(finish(refusalWords(e instanceof Error ? e.message : "connection"), false));
    }
    // Sent: felt now, on the tap, not once the hub answers.
    if (!opts?.quiet && !opts?.behind) hapticNotify("success");
    const refused = (why: string | null): string | null => {
      if (why) warn();
      return why;
    };
    return sent.answer.then(
      // Itself what stopped its ask's others: said as that, never as one of the rest.
      (a) => refused(finish(a.ok ? null : stoppedPart(a.rejected) === part ? THIS_STOPPED() : refusalWords(a.reason), !a.ok && isRewrittenRefusal(a.reason))),
      (e: unknown) => refused(finish(refusalWords(e instanceof Error ? e.message : "connection"), false)),
    );
  };
  // A proposal the member edited in place goes as they left it: its edit first (`askEditSend.ts`), then the yes.
  // Refused, nothing is answered and the edit stays; the refusal is said where the part is answered. With no edit
  // held there is nothing to wait for: the answer goes now, in this call.
  // A proposed project's capsule leaves its card on the yes, and is back in it if the yes is refused (CapsuleHead.tsx).
  const told = confirms(value) ? capsuleLeaves(ask, part) : null;
  const settled = (settle: Promise<string | null>): Promise<string | null> =>
    told
      ? settle.then(
          (why) => (told(why), why),
          (e: unknown) => {
            told("refused");
            throw e;
          },
        )
      : settle;
  if (confirms(value) && heldNow(ask, part).edit) {
    const settle = flushEdits(ask, [part]).then(
      (edited) => {
        if (!edited) return go();
        markGoing(ask, part, false);
        warn();
        return edited;
      },
      (e: unknown) => {
        markGoing(ask, part, false);
        warn();
        throw e;
      },
    );
    return { sent: false, settle: settled(settle) };
  }
  return { sent: true, settle: settled(go()) };
}

/**
 * Play aloud's spoken answer: the part marked dictated for this answer (so it goes signed, after any notes), and the
 * mark put back as it was when the hub refuses it, so words typed there later are never signed as spoken.
 */
export function answerSpoken(ask: string, part: string, text: string): void {
  // A comment spoken with the mic before keeps its own mark: only what this answer set is put back.
  const had = heldNow(ask, part).dictated;
  hold(ask, part, { dictated: true });
  void answered(ask, part, { kind: "text", text }).then((why) => {
    if (why) hold(ask, part, { dictated: had });
  });
}
