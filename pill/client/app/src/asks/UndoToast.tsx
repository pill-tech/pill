// Every answer given from the Inbox says what happened, with Undo (Asks v2, slice 4), and a dismissal says it was
// dismissed, wherever it was given: one card in the kit's stack (`kit/Toast.tsx`, id `asks-undo`), kept in step with
// `currentToast()` (`focusQueue.ts`). Ticks that follow one another share it; Undo takes back every answer it holds,
// brings the rows back (each waits again before a press counts, since the toast uncovered what lay under it), and opens
// again the ask that was open when it was answered there. The last answered is taken back first, so a follow-up goes
// before what brought it. Taken down by the member (×, a swipe, Escape), it is dropped here too. Mounted once, in
// `App`; it draws nothing of its own.
//
// While an ask is open it is one line at that ask's foot, in the answer bar's own room, never over the head of the ask it
// brought (`askFoot.ts`, kit/toastFoot.ts); anywhere else it is a card in the stack's corner. A failure is always the
// card: it may be about an ask answered before the one open, whose bar is no place for it, and a line has no room to say
// which ask it means.
//
// What the card says and which buttons it offers is planned in `askToast.ts` (Option C, #19748): Open thread, a quiet
// View and Undo at the right for one ask; the arc and checklist of a multi-part ask answered in part, with Continue;
// Undo all and Details with each ask's Thread and View for several; a fault's own buttons for a failure. Where the
// member is when it is drawn (the thread on screen, the ask open) drops what would go nowhere new.

import { createEffect, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { send } from "../sync";
import { go, place } from "../route";
import { dismissToast, followToasts, isToastOpen, toast } from "../kit/Toast";
import type { ToastAction } from "../kit/Toast";
import { setToastFoot } from "../kit/toastFoot";
import { NO_CONNECTION, faultKindOf, takeBackWords } from "./refusalWords";
import { currentToast, dropToast, movedAll, showToast, toastText, watchToastHold } from "./focusQueue";
import type { Taken, Toast } from "./focusQueue";
import { planAskToast, recallableTaken } from "./askToast";
import type { About, Here, PlannedAct } from "./askToast";
import { openAsk } from "./openAsk";
import { ASK_FOOT } from "./askFoot";
import { handOff } from "../kit/handoff";
import { answerInFlight, markUndone } from "./sendRow";

/** The toast whose Undo is on its way now, if any: never drawn again as one that can still be undone. */
let busy: Toast | null = null;
/** Faults said while a toast with a live Undo was up: each shown once that toast has gone, never over it. */
const waitingFaults: Array<{ next: Omit<Toast, "until">; about: About[] }> = [];
/**
 * Whether the toast up now still offers an Undo the member may want: it holds answers Undo can take back
 * (`recallableTaken`: a toast whose answers none can be is drawn with no Undo), and none is being undone.
 */
const liveUndo = (t: Toast | null): boolean => !!t && recallableTaken(t.taken, t.about).length > 0 && t !== busy;

/**
 * Says a late fault (an answer or a dismissal the hub refused after the screen moved on) in the Inbox's toast. While a
 * toast with a live Undo is up (answers that did go, the member's to take back), it waits for that toast to go: an Undo
 * is never taken away by a fault about something else.
 */
export function sayFault(next: Omit<Toast, "until">, about: About[] = next.about ?? []): void {
  if (liveUndo(currentToast())) waitingFaults.push({ next, about });
  else showToast(next, about);
}

/**
 * Takes what was not taken out of the toast an answer sent at once showed (`taken` as it was shown, `kept` what the
 * hub took of it): the toast is drawn again with what still stands, and goes when nothing does. A toast that no longer
 * holds any of it (gone, or replaced by another) is left as it is, and so is one whose Undo is on its way: its own
 * take-backs say how each went (`answerInFlight`).
 */
export function unsay(taken: readonly Taken[], kept: readonly Taken[] = []): void {
  const cur = currentToast();
  if (cur && cur === busy) return;
  const gone = taken.filter((t) => !kept.some((k) => k.ask === t.ask && k.part === t.part));
  if (!cur || !gone.length || !gone.some((g) => cur.taken.includes(g))) return;
  const left = cur.taken.filter((t) => !gone.includes(t));
  dropToast(cur);
  if (!left.length) return;
  const stands = new Set(left.map((t) => t.ask));
  const about = (cur.about ?? []).filter((a) => !a.ask || stands.has(a.ask));
  const next: Omit<Toast, "until"> = { ...cur, taken: left, asks: cur.asks.filter((a) => stands.has(a)), reopen: cur.reopen && stands.has(cur.reopen) ? cur.reopen : null, text: toastText(about), about };
  showToast(next, about);
}

/** The card's id in the stack. */
export const ASKS_TOAST = "asks-undo";

/** Where the member is now: the thread on screen, the ask open in the Inbox. */
function hereNow(): Here {
  const s = place().screen;
  return { thread: s.kind === "thread" ? s.id : null, ask: s.kind === "needs" ? (s.ask ?? null) : null };
}

export function UndoToast(): JSX.Element {
  // The run's end waits while the card is up: held by the pointer or the focus, its Undo still stands (P2-5).
  watchToastHold(() => isToastOpen(ASKS_TOAST));
  onCleanup(setToastFoot(ASK_FOOT));
  // The next ask, or the list after the last: the toast stands where that has room for it.
  createEffect(
    () => place().screen,
    () => followToasts(),
  );
  /** A planned button, as the kit draws it: where it goes, or what it takes back. */
  const actionOf = (t: Toast, a: PlannedAct): ToastAction => {
    const base = { label: a.label, primary: a.primary, quiet: a.quiet, phoneLabel: a.phoneLabel };
    switch (a.kind) {
      case "thread":
        return { ...base, run: () => go({ project: a.project ?? null, screen: { kind: "thread", id: a.thread! } }, { under: null }) };
      case "view":
      case "continue":
      case "review":
        return { ...base, run: () => openAsk(a.ask!, { under: null }) };
      case "undo":
        return { ...base, undo: true, keepOpen: true, disabled: busy === t, run: () => undo(t, recallableTaken(t.taken, t.about)) };
      case "retry":
        return { ...base, keepOpen: true, disabled: busy === t, run: () => undo(t, t.retry ?? []) };
    }
  };
  const draw = (t: Toast) => {
    const plan = planAskToast({ text: t.text, about: t.about, taken: t.taken.length, tone: t.tone, fault: t.fault, dismissed: t.dismissed, retry: !!t.retry?.length }, hereNow());
    const rows = plan.rows?.map((r) => ({ label: r.label, actions: r.actions.map((a) => ({ label: a.label, primary: a.primary, run: actionOf(t, a).run as () => void })) }));
    toast({
      id: ASKS_TOAST,
      foot: t.tone !== "fault",
      text: plan.text,
      subtitle: plan.subtitle,
      tone: plan.tone,
      icon: plan.icon,
      ring: plan.ring,
      parts: plan.parts,
      // What is left of the run's time (`RUN_MS`): held, the card outlasts it, and the queue's clock waits for it.
      duration: Math.max(1, Math.round(t.until - performance.now())),
      actions: plan.actions.map((a) => actionOf(t, a)),
      details: rows?.length || plan.summary ? { ...(plan.summary ? { summary: plan.summary } : {}), ...(rows?.length ? { items: rows } : {}) } : undefined,
      onDismiss: () => dropToast(t),
    });
  };
  /** Takes back `which` of what `t` holds, the last answered first; what fails is said, with Retry when it may work. */
  const undo = async (t: Toast, which: Taken[]) => {
    if (busy || currentToast() !== t || !which.length) return;
    busy = t;
    draw(t);
    let refused = "";
    // The sends that never reached the hub (they threw): the only failures Retry can mend, and all it tries again.
    const unreached: Taken[] = [];
    let back = false;
    const failed: Taken[] = [];
    // The last answered first: a follow-up is taken back while the answer that brought it in still stands. Every
    // take-back goes now, one after another on the line, which the hub answers in the order sent: a press right after
    // the answer, still on its way, is taken back once it lands, with no round trip waited between.
    // An answer still on its way sends nothing more for these asks (one the record answers part by part stops before
    // its next part): every take-back below then meets only what had already gone.
    for (const a of which) markUndone(a.ask);
    const sent = [...which].reverse().map((a) => {
      try {
        return { a, answer: send("ask.take_back", a).answer };
      } catch (e) {
        return { a, answer: Promise.reject(e) };
      }
    });
    for (const { a, answer } of sent) {
      try {
        const res = await answer;
        if (res.ok) {
          if (a.ask === t.reopen) back = true;
          continue;
        }
        // Nothing to take back because the answer itself was refused (sent at once, still on its way when Undo was
        // pressed): the ask is open again, and its refusal says so (`sendRow.ts`), never a failed Undo on top.
        const flying = answerInFlight(a);
        if (flying && !(await flying).taken.some((x) => x.part === a.part)) {
          if (a.ask === t.reopen) back = true;
          continue;
        }
        refused ||= takeBackWords(res.reason);
        failed.unshift(a);
      } catch {
        unreached.unshift(a);
        failed.unshift(a);
      }
    }
    busy = null;
    // This toast's own: one shown while its answers were taken back keeps its place and its Undo.
    dropToast(t);
    movedAll();
    // Any send that never reached the hub: said as no connection, whatever else was refused, and Retry sends those alone.
    if (unreached.length) refused = NO_CONNECTION();
    if (refused) {
      // Offline by the path alone (nothing reached the hub); a refusal the hub gave is said as one, with no Retry.
      const fault = unreached.length || refused === NO_CONNECTION() ? "offline" : faultKindOf(refused);
      // The asks the failure is about, so View and Open thread know where to go.
      const about = (t.about ?? []).filter((a) => !a.ask || failed.some((f) => f.ask === a.ask));
      showToast({ text: refused, taken: [], asks: [], reopen: t.reopen, ticks: false, tone: "fault", fault, retry: fault === "offline" ? (unreached.length ? unreached : failed) : undefined, about: about.length === 1 ? about : [] }, about.length === 1 ? about : []);
    }
    // Open again, the ask that was answered where it was open comes back to the column.
    // Over the ask stepped to after it, in place, as a sibling: one Back still returns to the list.
    if (t.reopen && back) {
      const here = place().screen;
      // The film run backwards: the ask on screen goes back down, the one taken back comes down from where it went.
      handOff(document.querySelector<HTMLElement>(".main.akv[data-ask]:not([data-parked])"), "undone");
      openAsk(t.reopen, { replace: here.kind === "needs" && !!here.ask });
    }
  };
  createEffect(
    () => currentToast(),
    (t) => {
      if (t) draw(t);
      else {
        dismissToast(ASKS_TOAST);
        // The toast with a live Undo has gone: a fault that waited for it is said now.
        const w = waitingFaults.shift();
        if (w) queueMicrotask(() => showToast(w.next, w.about));
      }
    },
  );
  onCleanup(() => dismissToast(ASKS_TOAST));
  return null;
}
