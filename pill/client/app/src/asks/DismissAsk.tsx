// Dismiss an ask (Needs you, `notes/spec/needs.md`): a member ends an open ask with no answer. A quiet action of the
// second rank, in "More" on the open ask, on its card in a thread and on a Settled row; never in the answer bar. It
// asks first, in a window (a sheet from the foot on a phone): what dismissing does for this ask, an optional note kept
// with it, "Keep ask" with the focus and "Dismiss ask" in the fault colour. The note is written as a comment beside an
// answer is (`Note.tsx`): typed or spoken, with files and references attached, pasted or dropped, their chips under it
// (`dismissNote.ts` holds it). It sends `ask.withdraw { ask, note, note_files, note_refs }` and nothing else: no answer
// is recorded. With a note (files or references alone are one), the hub sends it to the asking thread and wakes it; with
// none, nothing is written into the thread and no turn starts. Done, a toast says so with
// no Undo: it is final. Someone else answered or withdrew it meanwhile: a fault toast says which. No line to send it
// on: the window stays, the note kept, and says so under the field.
//
// The window is mounted once, in the app's frame (`DismissHost`): the copy lets a dismissed ask go at once
// (`predict.ts`), which takes its card, and the "More" that opened it, off the page while the answer is on its way.
// Nothing waits for the hub: with the line open, "Dismiss ask" closes the window, says "Ask dismissed" and moves the
// screen on in the same press, and a card kept in a thread repaints as dismissed. The hub refusing it (answered or
// withdrawn meanwhile, or not taken) brings the ask back (the copy drops what it drew) and a fault toast says why with
// View and Open thread; a note typed for a dismissal that did not go through is kept, and Dismiss on that ask opens
// with it again. With no line to the hub it sends nothing and says so at once: a command made offline waits for the
// line, and the window would wait with it.

import { Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { Dialog, DialogBackdrop, DialogContent, DialogDescription, DialogTitle } from "@ui-sdk/solid/dialog";
import { phone } from "../route";
import { status, the, useRow } from "../sync";
import { Ic, cap, now, str } from "../ui";
import { copyEntityId } from "../clipboard";
import { agoWords } from "../attach/entityMeta";
import { restore } from "../shell/settle";
import { askPopoutTarget, offersPopout, openInNewWindow, popoutShortcutLabel } from "../shell/popout";
import { isHiveWorker } from "../thread/hive-activity";
import { VoiceButton, askDictationSetup } from "../dictation/VoiceButton";
import { VoiceBar, VoiceNotice, useVoiceHost } from "../dictation/voiceHost";
import type { VoiceHost } from "../dictation/voiceHost";
import { DictatedNote } from "../dictation/DictatedBadge";
import { cancel as cancelVoice, insertAt } from "../dictation/record";
import { readDictationSignature, signedIf } from "../dictation/signature";
import { hasFeature } from "../features";
import { heldNow, heldOf, settled as letGo } from "./held";
import { clearNoteUploads } from "./fileUploads";
import { DISMISS_NOTE, carriedRow, closeNote, dropSent, openNote, sendNote, spokenNote, typedNote } from "./dismissNote";
import { NoteChips, NoteClip, NotePicker, SavedCarried, noteZone } from "./NoteAttach";
import { NOTE_UPLOADING, carriesNote, noteCarried, noteGoing, savedNoteFiles, savedRefs } from "./noteWords";
import { showToast } from "./focusQueue";
import { sayFault } from "./UndoToast";
import type { About } from "./askToast";
import { ALREADY_ANSWERED, ALREADY_WITHDRAWN, NOT_DISMISSED, dismissRefusal, faultKindOf } from "./refusal";
import { noteToSend, sendWithdraw } from "./withdrawAsk";
import "./dismiss.css";

export { ALREADY_ANSWERED, ALREADY_WITHDRAWN, dismissRefusal };
export const NOT_SENT = NOT_DISMISSED;
export const DONE = "Ask dismissed";
/** The note the hub keeps on an ask withdrawn because its thread was archived (`thread.archive`). */
const ARCHIVED = "its thread was archived";

/**
 * Who asked, as the ask shows it: its role's name, Hive in a project, else the assistant. An ask a View raised while the
 * member viewed it (`raised.by.kind == "page"`, Sidebar Pages S4) is the View's: no thread, no role.
 */
export function askerName(thread: Row | null | undefined, role: Row | null | undefined, ask?: Row | null): string {
  if (str((((ask?.raised ?? {}) as Row).by as Row | null | undefined)?.kind) === "page") return "The view";
  return cap(str(role?.name)) || (str(thread?.project) ? "Hive" : "The assistant");
}

/**
 * Raised for a running agent in the middle of its turn (a harness's permission or question): the hub raised it, in a
 * turn of the asking thread, and that thread is not settled. Dismissed, the agent is told at once that it closed with
 * no answer, and carries on.
 */
export function inTurn(ask: Row | null | undefined, thread: Row | null | undefined): boolean {
  const by = (((ask?.raised ?? {}) as Row).by ?? {}) as Row;
  return str(by.kind) === "hub" && !!str(ask?.turn) && !!str(ask?.thread) && str(thread?.state) !== "archived";
}

/**
 * Whether the asking thread is settled for Dismiss: archived (or shown on a Settled row, `settledRow`), and not a hidden
 * Hive worker. A worker archived since it asked keeps its asks, and a note dismissing one still reaches its scope's
 * check-in (`ask.withdraw`), so it is never settled, even on a Settled row.
 */
export function isSettledAskThread(thread: Row | null | undefined, settledRow = false): boolean {
  return (settledRow || str(thread?.state) === "archived") && !isHiveWorker(thread);
}

type DismissFacts = { asker: string; blocking: boolean; settled: boolean; midTurn?: boolean };

/** What dismissing does for this ask, said before it is done, then that it cannot be undone. What a note does is
 * the hint's to say (`dismissHint`), never this line's too. */
export function dismissLine(f: DismissFacts): string {
  const asker = f.asker || "The assistant";
  if (f.settled) return "Its thread was settled. If the thread is restored, this ask does not come back. This cannot be undone.";
  if (f.midTurn) return `${asker} is working and waiting on this. Dismissing lets it carry on with no answer: a permission counts as not given. This cannot be undone.`;
  if (f.blocking) return `${asker} is waiting on this. Dismissing ends the wait with no answer. This cannot be undone.`;
  return "It leaves your Inbox with no answer. This cannot be undone.";
}

/**
 * The hint under the note: what a note would do, or that it stays with the ask. `has`: there is one now (words, a file
 * or a reference), so what it does, and never that blank dismisses quietly.
 */
export function dismissHint(f: DismissFacts, has = false): string {
  const asker = f.asker || "The assistant";
  // Inside a sentence the assistant is not a name.
  const inLine = asker === "The assistant" || asker === "The view" ? asker.toLowerCase() : asker;
  if (f.settled) return "Kept with the ask.";
  if (has) return f.midTurn ? "Steers the running turn." : f.blocking ? "Wakes the thread with this note." : `Wakes ${inLine} with this note.`;
  if (f.midTurn) return "Add a note to steer the running turn, or leave blank to dismiss quietly.";
  if (f.blocking) return "Add a note to wake the thread with instructions, or leave blank to dismiss quietly.";
  return `Add a note to wake ${inLine}, or leave blank to dismiss quietly.`;
}

/**
 * Whether a withdrawal is a member's dismissal: by its own command (`explicit`, set by `ask.withdraw`), from a member,
 * with no rule. One the record made as a side effect (its thread settled or removed, an edit, a rule, a lapse), or the
 * asker's own, is not.
 */
export function isDismissal(withdrawn: Row | null | undefined): boolean {
  const w = (withdrawn ?? {}) as Row;
  return w.explicit === true && str(((w.by ?? {}) as Row).kind) === "member" && !w.rule;
}

/** The word for a closed ask's state: one state on the wire (`withdrawn`), two words on screen. */
export function stateWord(ask: Row | null | undefined): string {
  const s = str(ask?.state);
  if (s === "answered") return "Answered";
  if (s === "withdrawn") return isDismissal(ask?.withdrawn as Row | undefined) ? "Dismissed" : "Withdrawn";
  return "";
}

/**
 * How a closed ask's withdrawal reads: who dismissed it and when ("You dismissed this ask 2 min ago"), the note kept
 * with it, and the note's label ("Your note", "Sam’s note"). A withdrawal that is not a dismissal names nobody and
 * labels nothing.
 */
export function withdrawnWords(
  withdrawn: Row | null | undefined,
  me: string | null | undefined,
  name: (member: string) => string,
  now: number = Date.now(),
): { who: string; note: string; label: string } {
  const w = (withdrawn ?? {}) as Row;
  const by = (w.by ?? {}) as Row;
  const note = str(w.note).trim();
  // Withdrawn with its thread, whoever settled it: said in the app's words.
  if (w.explicit !== true && note === ARCHIVED) return { who: "", note: "Its thread was settled, so this ask was withdrawn.", label: "" };
  if (!isDismissal(w)) return { who: "", note, label: "" };
  const member = str(by.member);
  const mine = !!member && member === me;
  const named = mine ? "You" : name(member) || "A member";
  // "2 min ago", "just now"; past a week a bare date, said "on 9 Dec".
  const when = agoWords(Number(w.at) || null, now);
  const said = !when ? "" : when === "just now" || when.endsWith(" ago") ? ` ${when}` : ` on ${when}`;
  return { who: `${named} dismissed this ask${said}`, note, label: mine ? "Your note" : `${named}\u2019s note` };
}

// ---- The window, mounted once ----

export interface Dismissing {
  ask: string;
  asker: string;
  blocking: boolean;
  settled: boolean;
  /** Raised for a running agent in the middle of its turn. */
  midTurn?: boolean;
  /** The control the focus returns to when the ask is kept. */
  from: HTMLElement | null;
  /**
   * Where the focus lands when the window closes and `from` has gone with the dismissal (a card that repaints in place
   * as dismissed: its block that says so; a card whose ask was answered or withdrawn elsewhere meanwhile: the card
   * itself). Left out, or nothing there, the window sends it back as it would.
   */
  landing?: () => HTMLElement | null;
  /** Run once the ask is dismissed, on the screen it was dismissed from: where the screen goes next. */
  onDone?: () => void;
  /**
   * `onDone` places the focus itself (the next ask, a neighbouring row): the window leaves it alone. Otherwise the
   * focus goes back as the window would send it.
   */
  focuses?: () => boolean;
  /** The ask's title and where it lives: the toast says `Dismissed “<Title>”` with Open thread and View (`askToast.ts`). */
  about?: About;
}

/** What a dismissal's toast says about the ask, from its row and its thread's. */
export function dismissAbout(a: Row, thread: Row | null | undefined): About {
  // The ask's project, else its thread's (as the copy holds it), so Open thread never lands at Home by mistake.
  const threadId = str(a.thread) || null;
  const t = thread ?? (threadId ? the().row("thread", threadId) : null);
  const project = str(a.project) || str(t?.project) || null;
  return {
    title: str(a.title) || "Ask",
    approve: false,
    ask: str(a.id) || undefined,
    thread: threadId,
    threadTitle: str(t?.title) || undefined,
    project,
    projectName: project ? str(the().row("project", project)?.name) || undefined : "Home",
  };
}

const [dismissing, setDismissing] = createSignal<Dismissing | null>(null, { ownedWrite: true });
// What the window last showed: drawn while it animates closed, so it never empties on its way out.
const [last, setLast] = createSignal<Dismissing | null>(null, { ownedWrite: true });
const [why, setWhy] = createSignal("", { ownedWrite: true });
// Closed by a dismissal, on a screen that places the focus itself (the next ask, the next row): the focus is the
// screen's to place, not sent back to a "More" that has gone.
const [done, setDone] = createSignal(false, { ownedWrite: true });
// What was not attached, in a few words, under the note.
const [notTaken, setNotTaken] = createSignal("", { ownedWrite: true });
// The Attach window, over this one: drawn beside it, never inside.
const [picking, setPicking] = createSignal(false, { ownedWrite: true });
/** The note's mic, while the window is drawn. */
let voice: VoiceHost | null = null;
/** Whether the note's mic records or writes down: nothing is sent from under it, and what would close the window drops it. */
const speaking = () => !!voice?.on();

/**
 * The asks this device is dismissing, or has dismissed, with the note sent and when. Written before the send, in a
 * plain map, so a card kept by id reads it as the copy lets the ask go: it shows the ask as dismissed at once, until
 * its record is read (`AskCard.tsx`). A refusal takes it out.
 */
type Here = {
  note: string;
  at: number;
  done: boolean;
  /** What the note carried, as the hub keeps it (`note_files`, `note_stored`, `note_refs`): each left out when none. */
  carried: Row;
};
const here = new Map<string, Here>();
const [hereRev, setHereRev] = createSignal(0, { ownedWrite: true });
/** The dismissals on their way to the hub, by ask. */
const flying = new Set<string>();

/** This device's dismissal of `id`, on its way (`done: false`) or taken (`done: true`); null when there is none. */
export function dismissedHere(id: string): Here | null {
  hereRev();
  return here.get(id) ?? null;
}

/** The line to the hub is open: a command sent now is answered, not kept for later. */
const lineOpen = () => status()?.line === "open";

/** The ask whose dismissal is on its way, if any: its screen says so instead of "Sending your answer". */
export function isDismissingAsk(id: string): boolean {
  hereRev();
  return flying.has(id);
}

/**
 * Whether the question is open now, asked from a control inside `el` (a card's own Dismiss or More): the card holds its
 * ask while it is asked, so what opened it, or the card, is still there for the focus when it closes.
 */
export function dismissOpenIn(el: Element | null | undefined): boolean {
  const from = dismissing()?.from;
  return !!el && !!from && el.contains(from);
}

/** Asks before dismissing `ask`: a note a refused dismissal of it carried is there again, whole. */
export function openDismiss(d: Dismissing): void {
  openNote(d.ask);
  setWhy("");
  setNotTaken("");
  setPicking(false);
  pickerPress = false;
  setDone(false);
  setLast(d);
  setDismissing(d);
}

/**
 * Keeps the ask: the window closes, the focus back on what opened it. A recording is dropped and what is still going up
 * stops at once; the rest of the note goes once the window has (`tidy`), so it never empties on its way out.
 */
function keep(): void {
  const d = dismissing();
  if (speaking()) cancelVoice();
  if (d) clearNoteUploads(d.ask, DISMISS_NOTE);
  setDismissing(null);
}

/**
 * Speak with no model set to write speech down: Settings opens on it, and the window, which outlives the screen under it,
 * closes first, the focus left for Settings to place. Nothing was dismissed, so the note waits for the next Dismiss of
 * this ask, as a refused one does (`openNote`).
 */
function leaveToSetup(): void {
  const d = dismissing();
  if (d) sendNote(d.ask);
  setDone(true);
  const at = typeof document !== "undefined" ? document.activeElement : null;
  if (at instanceof HTMLElement && at.closest(".akd")) at.blur();
  keep();
  askDictationSetup();
}

/** The window is off the screen: what was written in it goes. A note on its way to the hub is kept apart (`sendNote`). */
function tidy(): void {
  const d = last();
  if (d && !dismissing()) closeNote(d.ask);
}

/**
 * The Attach window opened or closed. The press that closes it (Escape, a click beside it) is its own: until that press
 * is over, the question under it stays, whatever it hears.
 */
let pickerPress = false;
function pick(open: boolean): void {
  setPicking(open);
  pickerPress = true;
  if (!open) setTimeout(() => (pickerPress = picking()), 0);
}

/**
 * What asks the question to close (Escape, a click on its veil, Back): not while the Attach window is over it, nor while
 * the mic records or writes down, which that press drops instead, the words as they were.
 */
function closing(d: { cancel: () => void }): void {
  if (picking() || pickerPress) return d.cancel();
  if (speaking()) {
    d.cancel();
    cancelVoice();
    queueMicrotask(() => document.querySelector<HTMLElement>(".akd-n")?.focus({ preventScroll: true }));
    return;
  }
  keep();
}

/**
 * The toast a dismissal leaves: `Dismissed “<Title>”` with Open thread and View, never a fake Undo. Refused, a fault,
 * which comes after the screen moved on: it waits for a toast with a live Undo to go, never takes it away (`sayFault`).
 */
function said(text: string, about: About[]): void {
  if (text === DONE) showToast({ text, taken: [], asks: [], reopen: null, ticks: false, dismissed: true }, about);
  else sayFault({ text, taken: [], asks: [], reopen: null, ticks: false, tone: "fault", fault: faultKindOf(text) }, about);
}

/**
 * Dismisses the ask asked about, at once: the dismissal goes, the window closes, the toast says so and the screen moves
 * on, all in this press; the hub's answer only undoes it. Refused because the ask ended meanwhile (answered, withdrawn),
 * or not taken: the ask is back (the copy drops what it drew), and a fault toast says why (#19748, items 8 and 13),
 * with View and Open thread. Not taken while the ask is still open: the note, with what it carries, is kept for the next
 * Dismiss of it. Nothing goes while a file is still going up, nor from under a recording.
 */
function dismiss(): void {
  const d = dismissing();
  if (!d || speaking() || noteGoing(heldNow(d.ask, DISMISS_NOTE))) return;
  setWhy("");
  // No line: sent now it would wait, unanswered, for the line to come back. Nothing is sent; the note stays.
  if (!lineOpen()) {
    setWhy(NOT_SENT);
    // With a phone's keys up it is said under the pinned buttons: brought over them.
    requestAnimationFrame(() => document.querySelector(".akd-er")?.scrollIntoView({ block: "nearest" }));
    return;
  }
  const held = sendNote(d.ask);
  // Spoken words go signed, the signature their last paragraph.
  const words = signedIf(noteToSend(held.note ?? ""), held.dictated);
  // Written before the send: a card kept by id reads it as the copy lets the ask go, and repaints as dismissed.
  here.set(d.ask, { note: words, at: Date.now(), done: true, carried: carriedRow(held) });
  flying.add(d.ask);
  setHereRev((n) => n + 1);
  const pending = sendWithdraw(d.ask, words, noteCarried(held));
  const about = d.about ? [d.about] : [];
  const places = !!d.onDone && !!d.focuses?.();
  setDone(places);
  // The screen places the focus itself (the next ask's title): the window, still open in this same press, lets go of
  // it first, as a window long closed would have, so what opens next finds it free.
  const at = typeof document !== "undefined" ? document.activeElement : null;
  if (places && at instanceof HTMLElement && at.closest(".akd")) at.blur();
  setDismissing(null);
  said(DONE, about);
  d.onDone?.();
  void pending.then((res) => {
    flying.delete(d.ask);
    if (res.ok) {
      letGo(d.ask, { state: "withdrawn" });
      setHereRev((n) => n + 1);
      return;
    }
    here.delete(d.ask);
    // Still open (not sent, not taken): the note waits for the next Dismiss of it (`openNote`). Ended, it goes.
    if (res.closed) dropSent(d.ask);
    setHereRev((n) => n + 1);
    said(res.words, about);
  });
}

/**
 * The question Dismiss asks: mounted once, in the app's frame. What it leaves is said in the Inbox's one toast
 * (`UndoToast`), wherever it was asked.
 */
export function DismissHost(): JSX.Element {
  const back = () => {
    const d = dismissing() ?? last();
    const from = d?.from;
    if (from?.isConnected) return from;
    // Its control went with the dismissal: where the screen that stays says the focus lands (`landing`). With none
    // given, or nothing there, null: the window sends it back as it would (`Dismissing.landing`).
    const landing = d?.landing?.();
    return landing?.isConnected ? landing : null;
  };
  return (
    <>
      <Dialog open={!!dismissing()} onOpenChange={(o: boolean, d: { cancel: () => void }) => !o && closing(d)} onOpenChangeComplete={(o: boolean) => !o && tidy()}>
        <DialogBackdrop class="akd-veil" />
        <DialogContent class={{ akd: true, "akd-ph": phone() }} initialFocus=".akd-keep" finalFocus={done() ? "none" : back}>
          <Show when={dismissing() ?? last()}>{(d) => <Question d={d()} />}</Show>
        </DialogContent>
      </Dialog>
      {/* Beside the question, never inside it: its own Escape, its own press beside it, and the focus back on Attach. */}
      <Show when={dismissing()}>{(d) => <NotePicker ask={d().ask} part={DISMISS_NOTE} open={picking()} onOpenChange={pick} said={setNotTaken} />}</Show>
    </>
  );
}

/** Whether the browser sizes a field by its words on its own (`field-sizing`, asks-dismiss.css): else it is measured. */
const SIZES_ITSELF = typeof CSS !== "undefined" && !!CSS.supports?.("field-sizing", "content");

/**
 * What the window holds: what dismissing does, the note, and the two ways out. Files and references dropped or pasted
 * anywhere on it go on the note, where the hub keeps them (`ask_dismiss_attachments`).
 */
function Question(props: { d: Dismissing }): JSX.Element {
  let field: HTMLTextAreaElement | undefined;
  let row: HTMLDivElement | undefined;
  const id = () => props.d.ask;
  const held = () => heldOf(id(), DISMISS_NOTE);
  const ask = useRow("ask", id);
  const carries = () => hasFeature("ask_dismiss_attachments");
  const zone = noteZone({ ask: id, part: () => DISMISS_NOTE, disabled: () => !carries(), said: setNotTaken });
  // Spoken, the bar takes the note's row over: the field stays, hidden, with what was typed.
  const mic = useVoiceHost();
  voice = mic;
  onCleanup(() => {
    if (voice === mic) voice = null;
  });
  const going = () => noteGoing(held());
  // The note's height as a recording starts, read before the bar takes its row: kept while it goes, so the window never
  // jumps under a note of several lines.
  const tall = createMemo(() => (mic.on() ? (row?.offsetHeight ?? 0) : 0));
  const grow = () => {
    if (SIZES_ITSELF || !field) return;
    field.style.height = "auto";
    field.style.height = `${field.scrollHeight}px`;
  };
  // Its words set from what is held (a refused note back in it, another ask's), and measured once it is laid out.
  createEffect(
    () => [held().note ?? "", mic.on()] as const,
    ([note]) => {
      if (!field) return;
      if (field.value !== note) field.value = note;
      requestAnimationFrame(grow);
    },
  );
  return (
    <div class="akd-in" onDragEnter={zone.onDragEnter} onDragOver={zone.onDragOver} onDragLeave={zone.onDragLeave} onDrop={zone.onDrop} onPaste={zone.onPaste}>
      <DialogTitle class="akd-t">Dismiss this ask?</DialogTitle>
      <DialogDescription class="q akd-q">{dismissLine(props.d)}</DialogDescription>
      <div class="akd-f">
        <label class="akd-l" for="akd-n">
          Note (optional)
        </label>
        <div ref={(el) => (row = el)} class={{ "akd-r": true, "vcb-rec": mic.on() }} style={{ "min-height": tall() ? `${tall()}px` : undefined }} data-voice-phase={mic.on() ? mic.phase() : undefined} data-drag={carries() && zone.over() ? "" : undefined}>
          <textarea
            id="akd-n"
            class="akd-n"
            rows={2}
            aria-describedby="akd-h"
            ref={(el) => (field = el)}
            onInput={(e) => (typedNote(id(), e.currentTarget.value), mic.clearNotice(), grow())}
            onKeyDown={(e) => {
              // keyCode 229: an IME's key in WebKit, where `isComposing` is not always set.
              if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey) || e.isComposing || e.keyCode === 229) return;
              e.preventDefault();
              e.stopPropagation();
              dismiss();
            }}
          />
          <span class="akd-tl">
            <Show when={carries()}>
              <NoteClip ask={id()} part={DISMISS_NOTE} said={setNotTaken} onOpen={() => pick(true)} />
            </Show>
            <VoiceButton
              id={mic.mic}
              quiet
              onText={(w) => {
                if (!field) return;
                insertAt(field, w);
                spokenNote(id(), field.value);
                field.focus({ preventScroll: true });
              }}
              thread={str(ask()?.thread) || undefined}
              project={str(ask()?.project) || undefined}
              scoped
              onSetup={leaveToSetup}
            />
          </span>
          <VoiceBar host={mic} field={() => field} />
        </div>
        <VoiceNotice host={mic} />
        <NoteChips ask={id()} part={DISMISS_NOTE} said={notTaken()} back={() => field} class="akd-ch" label="Attached to your note" still />
      </div>
      <p class="q akd-h" id="akd-h">
        {dismissHint(props.d, !!held().note?.trim() || carriesNote(held()) || going())}
      </p>
      <Show when={why()}>
        <p class="akd-er" role="alert">
          {why()}
        </p>
      </Show>
      <div class="akd-b">
        <button type="button" class="btn akd-keep" onClick={() => keep()}>
          Keep ask
        </button>
        <button type="button" class="btn pri dng akd-go" disabled={going() || mic.on()} onClick={() => dismiss()}>
          {going() ? NOTE_UPLOADING : "Dismiss ask"}
        </button>
      </div>
    </div>
  );
}

// ---- "More" ----

/** What "More" on an open ask tells the window, as `AskMoreMenu` asks it; `from` is its trigger. */
export type MoreArgs = {
  ask: Row;
  thread?: Row | null;
  role?: Row | null;
  /** Its thread was settled (a Settled row, or its thread archived). */
  settled?: boolean;
  onDone?: () => void;
  /** `onDone` places the focus itself: see `Dismissing.focuses`. */
  focuses?: () => boolean;
  /** Where the focus lands if More has gone when the window closes: see `Dismissing.landing`. */
  landing?: () => HTMLElement | null;
};

/**
 * The question "More" asks, from its props: a Settled row's thread is settled for Dismiss unless it is a hidden Hive
 * worker's (`isSettledAskThread`), whose note still reaches its scope's check-in.
 */
export function dismissMenuArgs(p: MoreArgs, from: HTMLElement | null): Dismissing {
  const a = p.ask;
  return {
    ask: str(a.id),
    asker: askerName(p.thread, p.role, a),
    blocking: !!a.blocking,
    settled: isSettledAskThread(p.thread, !!p.settled),
    midTurn: inTurn(a, p.thread),
    from,
    landing: p.landing,
    onDone: p.onDone,
    focuses: p.focuses,
    about: dismissAbout(a, p.thread),
  };
}

/**
 * "More" on an open ask: its menu holds "Dismiss ask", drawn as an ordinary item (the fault colour is kept for the
 * button that really does it). On a Settled row "Restore thread" comes first, then a rule (`restore`). Shown only
 * while the ask is open.
 */
export function AskMoreMenu(props: MoreArgs & {
  /** The settled thread "Restore thread" brings back: a Settled row's menu only. */
  restore?: string;
  /** From a phone's bar (the ask's own page): a sheet from the foot, as the kit's menus are there, never under a toast. */
  sheet?: boolean;
  /** Its accessible name: "More" by default. */
  label?: string;
  class?: string;
  /** Called as the question opens, or Restore thread is pressed, before anything is sent (a list notes the rows around it). */
  onOpen?: () => void;
  /** Restore thread was sent: its answer, for a list to place the keyboard once the row has gone. */
  onRestore?: (answer: Promise<unknown>) => void;
}): JSX.Element {
  let trigger: HTMLElement | undefined;
  const open = () => {
    props.onOpen?.();
    openDismiss(dismissMenuArgs(props, trigger ?? null));
  };
  const sheet = () => !!props.sheet && phone();
  const line = () => (sheet() ? "u-menu-i" : "mi");
  return (
    <Show when={str(props.ask.state) === "open"}>
      <Menu
        presentation={sheet() ? "sheet" : "popover"}
        onAction={(v) => {
          if (v === "dismiss") requestAnimationFrame(open);
          else if (v === "copy") void copyEntityId("ask", str(props.ask.id));
          else if (v === "popout") void openInNewWindow(askPopoutTarget(str(props.ask.id), str(props.ask.project) || str(props.thread?.project) || null, str(props.ask.title)));
          else if (v === "restore" && props.restore) {
            props.onOpen?.();
            // Restored whether or not anyone listens for the answer: an optional call would skip its argument.
            const sent = restore(props.restore);
            props.onRestore?.(sent.answer);
          }
        }}
      >
        <MenuTrigger class={`ib akd-more ${props.class ?? ""}`.trim()} aria-label={props.label ?? "More"} title="More" ref={(el: HTMLElement) => (trigger = el)}>
          <Ic i="i-more" class="ic s" />
        </MenuTrigger>
        <MenuContent class={sheet() ? "u-menu u-menu-sheet u-on-float akd-menu" : "pop upop akd-menu"} side="bottom" align="end" sideOffset={4} collisionPadding={8}>
          <Show when={props.restore}>
            <MenuItem class={line()} value="restore">
              <span class="u-menu-l">Restore thread</span>
            </MenuItem>
          </Show>
          {/* Its own window (Wave N3): never on a phone, nor in its own pop-out. */}
          <Show when={offersPopout(`ask:${str(props.ask.id)}`)}>
            <MenuItem class={line()} value="popout">
              <Ic i="i-open-app" class="u-ic" />
              <span class="u-menu-l">Open in new window</span>
              <span class="mt num">{popoutShortcutLabel()}</span>
            </MenuItem>
          </Show>
          <MenuItem class={line()} value="copy">
            <Ic i="i-copy" class="u-ic" />
            <span class="u-menu-l">Copy ID</span>
          </MenuItem>
          <MenuItem class={`${line()} sep`} value="dismiss">
            <span class="u-menu-l">Dismiss ask</span>
          </MenuItem>
        </MenuContent>
      </Menu>
    </Show>
  );
}

/**
 * Who dismissed a closed ask and when, and the note kept with it under its label (its words, a mark when they were
 * dictated, the files and references it carried), as a block under its head; nothing when there is neither. A note named "Dismissed" that a script can focus (after a dismissal), drawn with no ring.
 */
export function Dismissed(props: { ask: Row | null | undefined; id?: string; class?: string; ref?: (el: HTMLElement) => void; children?: (note: string) => JSX.Element }): JSX.Element {
  const withdrawn = () => (props.ask?.withdrawn ?? undefined) as Row | undefined;
  const by = () => ((withdrawn() ?? {}).by ?? {}) as Row;
  const member = useRow("member", () => (str(by().kind) === "member" ? str(by().member) || null : null));
  // Read against the app's clock, so "just now" moves on.
  const words = () => withdrawnWords(withdrawn(), status()?.member, () => str(member()?.name), now());
  // A spoken note's signature is the agent's to read: shown, its words, and the dictated mark under them.
  const spoken = () => readDictationSignature(words().note);
  const note = () => spoken().text.trim();
  const carried = () => !!savedNoteFiles(withdrawn()) || savedRefs(withdrawn()).length > 0;
  return (
    <Show when={str(props.ask?.state) === "withdrawn" && (words().who || note() || carried())}>
      <div id={props.id} ref={(el: HTMLElement) => props.ref?.(el)} class={`${props.class ?? "akd-wd"} akd-blk`} role="note" aria-label={words().who ? "Dismissed" : undefined} tabindex="-1">
        <Show when={words().who}>
          <p class="akd-by">{words().who}</p>
        </Show>
        <Show when={words().label && (note() || carried())}>
          <p class="q akd-nl">{words().label}</p>
        </Show>
        <Show when={note()}>{props.children ? props.children(note()) : <p class="akd-nt">{note()}</p>}</Show>
        <DictatedNote when={spoken().dictated && !!note()} />
        <Show when={carried()}>
          <SavedCarried of={withdrawn()} id={`${props.id ?? "akd"}-a`} what="note" />
        </Show>
      </div>
    </Show>
  );
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillDismiss?: unknown }).__pillDismiss = { askerName, dismissLine, dismissHint, isSettledAskThread, dismissMenuArgs, dismissRefusal, withdrawnWords, stateWord, isDismissal, inTurn, noteToSend, dismissedHere, openDismiss, dismissing, isDismissingAsk, done };
}
