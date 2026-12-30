// Needs you in Focus (Asks v2, slice 4): one thing fills the main column at a time, the list or one open ask. What the
// two share lives here, outside both, since only one of them is drawn at a time: the list's two groups (Blocking, then
// Non-blocking), the order the open ask's stepper and J and K go through, which ask was opened from the list (so Back
// returns to it, on the row that was open), the press guard that keeps an answer off what has only just come under the
// pointer, and the one toast with Undo that every answer from here shows.

import { createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { toastText } from "./askToast";
import type { About } from "./askToast";
import type { FaultKind } from "./refusalWords";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

export { toastText };
export type { About };

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/**
 * Raised in a thread that started on a channel (ruling 7; gap G13): such an ask is talked through with the person on
 * that channel, so Needs you never lists it, counts it, steps to it or sweeps it. No channel's name is said anywhere. The
 * hub refuses such an ask already; this is the client's second guard, for a row from before that rule. Pure, shared by
 * the list, the open ask and the Quick review (`AskOrigin.tsx` re-exports it).
 */
export function fromChannel(thread: Row | null | undefined): boolean {
  const origin = thread?.origin as Row | null | undefined;
  return !!origin && typeof origin === "object" && origin.kind === "channel";
}

/** A group shows this many rows, then "Show all". */
export const SHOWN = 5;

const behind = (a: Row) => Number(a.behind ?? 0);

/** An ask that holds up work, or says it blocks: in Blocking. */
export const blocks = (a: Row): boolean => behind(a) > 0 || !!a.blocking;

/** Each place's groups shown whole ("Show all"), and folded, by group. */
const [unfolded, setUnfolded] = createSignal<Readonly<Record<string, true>>>({}, { ownedWrite: true });
const [folded, setFolded] = createSignal<Readonly<Record<string, boolean>>>({}, { ownedWrite: true });
const gkey = (where: string | null, group: string) => `${where ?? ""}\u0001${group}`;

export const shownWhole = (where: string | null, group: string): boolean => !!unfolded()[gkey(where, group)];
export const showWhole = (where: string | null, group: string): void => {
  setUnfolded((was) => ({ ...was, [gkey(where, group)]: true }));
};
export const isFolded = (where: string | null, group: string, byDefault: boolean): boolean => folded()[gkey(where, group)] ?? byDefault;
export const setFold = (where: string | null, group: string, on: boolean): void => {
  setFolded((was) => ({ ...was, [gkey(where, group)]: on }));
};

export type Group = { k: "blocking" | "open"; title: string; asks: Row[] };

/**
 * The list's two groups: Blocking, then Non-blocking, each keeping the order it is given (the newest first): the newest
 * blocking ask is on top even when an older one holds up more work. No Recommended group and no batch (owner, 8 Dec
 * 2026): an ask with a recommended answer is a row like any other.
 */
export function groupsOf(asks: Row[]): Group[] {
  const blocking = asks.filter(blocks);
  const out: Group[] = [];
  if (blocking.length) out.push({ k: "blocking", title: t("inbox.blocking"), asks: blocking });
  const open = asks.filter((a) => !blocks(a));
  if (open.length) out.push({ k: "open", title: t("inbox.nonBlocking"), asks: open });
  return out;
}

/** Every ask of the groups, in the list's order: what the stepper counts and J and K step through. */
export const queueIds = (groups: Group[]): string[] => groups.flatMap((g) => g.asks.map((a) => str(a.id)));

/**
 * The ask to open after `current` is answered: the next one after it in the order last seen that is still asked;
 * after the last, none (the list). `live`: the asks the list holds now.
 */
export function nextAfter(order: readonly string[], current: string, live: ReadonlySet<string>): string | null {
  const i = order.indexOf(current);
  if (i < 0) return null;
  return order.slice(i + 1).find((id) => id !== current && live.has(id)) ?? null;
}

/**
 * The ask to open after `current` leaves by the member's hand: the next one after it in the order last seen that still
 * waits, else the first one still waiting (one stepped past, or listed above it); none only when nothing waits at all.
 * `live`: what waits now, in the list's order.
 */
export function nextOpen(order: readonly string[], current: string, live: readonly string[]): string | null {
  const waits = live.filter((id) => id !== current);
  return nextAfter(order, current, new Set(waits)) ?? waits[0] ?? null;
}

/** The list's order as last seen, by either screen: where an ask that has left it stood. */
let lastQueue: readonly string[] = [];
export function rememberQueue(ids: readonly string[]): void {
  if (ids.length) lastQueue = ids;
}

/**
 * The row nearest where `gone` stood in the order last seen, of those listed `now`: the next one after it, else the one
 * before; none when nothing is listed.
 */
export function nearestIn(gone: string, now: readonly string[], seen: readonly string[] = lastQueue): string | null {
  const live = new Set(now);
  const i = seen.indexOf(gone);
  if (i >= 0) {
    const after = seen.slice(i + 1).find((id) => live.has(id));
    if (after) return after;
    const before = [...seen.slice(0, i)].reverse().find((id) => live.has(id));
    if (before) return before;
  }
  return now[0] ?? null;
}

/**
 * The Inbox's notices as listed now (`NeedsYou`): what J and K step through on a notice open beside the list. A signal,
 * so the keys' hint there (`NoticeView`) comes and goes as notices do; the same ids again move nothing.
 */
const [lastNotices, setLastNotices] = createSignal<readonly string[]>([], {
  ownedWrite: true,
  equals: (a, b) => a.length === b.length && a.every((id, i) => id === b[i]),
});
export function rememberNotices(ids: readonly string[]): void {
  setLastNotices(ids);
}

/** The notice `by` rows on from `id` in the list; none past either end, nor from one the list does not hold. */
export function noticeBeside(id: string, by: 1 | -1): string | null {
  const ids = lastNotices();
  const i = ids.indexOf(id);
  return i < 0 ? null : (ids[i + by] ?? null);
}

/** Whether J or K leads anywhere from `id`: it is listed, and not alone. */
export const noticeSteps = (id: string): boolean => !!(noticeBeside(id, 1) ?? noticeBeside(id, -1));

/** The ask that fills the column now because it was opened from the list (its row, a step, the next after an answer). */
const [fromList, setFromList] = createSignal<string | null>(null, { ownedWrite: true });
/** The row the list puts the keyboard back on when it is shown again. */
const [lastRow, setLastRow] = createSignal<string | null>(null, { ownedWrite: true });

export const openedFromList = fromList;
export const rowToFocus = lastRow;
export function markOpened(id: string | null): void {
  setFromList(id);
  if (id) setLastRow(id);
}
export const forgetRow = (): void => {
  setLastRow(null);
};

// ---- The press guard ----------------------------------------------------------------------------------------------

/**
 * An answer never lands on what has only just come under the pointer by itself. A press counts for an ask, or a row's
 * tick, only when that ask or row had been in its place for a while when the press began: `HOLD` ms for what moved with
 * nothing the member did (an ask a refusal opened again, a row another device's answer moved, one back with Undo, its
 * group shown whole); `ADVANCE_HOLD` ms for what their own answer brought, long enough for the second press of a mouse
 * that bounces and no more, so Approve, Approve, Approve each land (owner, 30 Dec 2026). Timed from when the press began
 * (its pointer went down, its key went down), not from when it was handled, so a slow machine cannot let a late one
 * through.
 */
export const HOLD = 400;
export const ADVANCE_HOLD = 80;

/** When a press on each guarded thing first counts, on the page's clock: Infinity while it is drawn and not yet shown. */
const placed = new Map<string, number>();
/** When what the member's own answer brought came into its place (`advanced`). */
const came = new Map<string, number>();

/** The guarded things that moved by themselves: drawn on the next frames, and `HOLD` ms from then on counted. */
export function moved(keys: Iterable<string>, now: () => number = () => performance.now()): void {
  const these = [...keys];
  for (const k of these) placed.set(k, Infinity);
  const land = () => {
    const from = now() + HOLD;
    for (const k of these) if (placed.get(k) === Infinity) placed.set(k, from);
  };
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => requestAnimationFrame(land));
  else land();
}

/**
 * The guarded things the member's own answer, snooze, dismissal or step just brought under the hand: a press counts
 * `ADVANCE_HOLD` ms from now, and never before the frame that first shows them (a press made on what stood there before
 * is timed from before it).
 */
export function advanced(keys: Iterable<string>, now: () => number = () => performance.now()): void {
  const these = [...keys];
  const start = now();
  const from = start + ADVANCE_HOLD;
  for (const k of these) (placed.set(k, Infinity), came.set(k, start));
  const land = () => {
    const at = Math.max(from, now());
    for (const k of these) if (placed.get(k) === Infinity) placed.set(k, at);
  };
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(land);
  else land();
}

/** Calls `then` once a press that begins now counts for `key`, which has just `moved`; `off()`: it is needed no more. */
export function onceCounts(key: string, then: () => void, off: () => boolean): void {
  const look = () => {
    if (off()) return;
    if (pressCounts(key, performance.now())) then();
    else setTimeout(look, 50);
  };
  setTimeout(look, HOLD);
}

/**
 * Where `el` stands down the box `within` that holds it, in the page's pixels, as it is laid out: moved by what stands
 * over it there, never by a scroll, by the box itself moving, nor by how it is painted meanwhile (an ask that slides up
 * into its place, `kit/handoff.ts`, stands there from the start).
 */
export function standsAt(el: HTMLElement, within: HTMLElement): number {
  const down = (from: HTMLElement) => {
    let y = 0;
    for (let p: HTMLElement | null = from; p; p = p.offsetParent as HTMLElement | null) y += p.offsetTop;
    return y;
  };
  return down(el) - down(within);
}

/** A guarded thing gone from the page: nothing kept of where it stood. */
export const forgetPlace = (key: string): void => void (placed.delete(key), came.delete(key));

/** Everything guarded waits again (after Undo, whose toast uncovered what lay under it). */
export function movedAll(): void {
  moved([...placed.keys(), ALL]);
}

/** Stands for whatever is guarded and not yet known by name (a row drawn after `movedAll`). */
const ALL = "\u0000all";

/** When a press began: the event's own clock, when it is a real one; else now. */
export function pressTime(e: { isTrusted?: boolean; timeStamp?: number } | null | undefined, now: number = performance.now()): number {
  const t = e?.timeStamp ?? 0;
  return e?.isTrusted && t > 0 && t <= now ? t : now;
}

/**
 * The list changed and where its rows stand now is not yet measured: until it is, no row's press counts, since any
 * of them may have just moved under the pointer.
 */
let unmeasured = false;
export function rowsUnmeasured(on: boolean): void {
  unmeasured = on;
}

/** Whether a press that began at `at` counts for `key`: it had been in its place long enough by then (`moved`, `advanced`). */
export function pressCounts(key: string, at: number): boolean {
  if (unmeasured && key.startsWith("row:")) return false;
  for (const k of [key, ALL]) {
    const p = placed.get(k);
    if (p !== undefined && at < p) return false;
  }
  return true;
}

/**
 * `pressCounts` for an answer no Undo takes back (a message sent out, a credential leased, anything the ask says cannot be
 * undone): the short guard of what the member's own answer brought leans on Undo, so this one waits `HOLD` ms whatever
 * brought it, and a run of Approves never sends what came up under the last of them.
 */
export function pressSettled(key: string, at: number): boolean {
  const c = came.get(key);
  return pressCounts(key, at) && (c === undefined || at >= c + HOLD);
}

/** The pointer or key that started the press being handled now, so a click is timed from its start. */
let downAt = 0;
let downKey = 0;
/** The key's press is over: its click came as it went down (Enter) or comes as it lets go (Space), so right after. A
 *  click with no key of its own (a screen reader's) is then never timed from one pressed before it. */
const keyOver = () => {
  const was = downKey;
  setTimeout(() => {
    if (downKey === was) downKey = 0;
  });
};
if (typeof window !== "undefined") {
  window.addEventListener("keyup", (e) => (e.key === "Enter" || e.key === " ") && keyOver(), true);
  // Let go somewhere else: no keyup comes here.
  window.addEventListener("blur", (e) => e.target === window && keyOver());
  window.addEventListener("pointerdown", (e) => (downAt = pressTime(e)), true);
  window.addEventListener(
    "keydown",
    (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      // A held key answers once: its repeats never press a guarded control again.
      const t = e.target as HTMLElement | null;
      if (e.repeat && t?.closest?.("[data-hold]")) {
        e.preventDefault();
        return;
      }
      if (!e.repeat) downKey = pressTime(e);
    },
    true,
  );
}

/** When the press behind a click began: its pointer's down, or its key's, if it began that way; else the click. */
export function clickStart(e: MouseEvent): number {
  const at = pressTime(e);
  const from = e.detail > 0 ? downAt : downKey;
  return from > 0 && from <= at && at - from < 10_000 ? from : at;
}

// ---- The toast ----------------------------------------------------------------------------------------------------

/** One answer taken: what Undo gives back. */
export type Taken = { ask: string; part: string };

export type Toast = {
  /** What happened, in a few words. */
  text: string;
  /** What Undo takes back; none: nothing to undo. */
  taken: Taken[];
  /** The asks the toast is about, in the order they were answered. */
  asks: string[];
  /** When the toast goes, on the page's clock. */
  until: number;
  /** The ask that was open (answered there, the next opened): Undo opens it again. */
  reopen: string | null;
  /** Answered from the list's ticks: later ticks within the run join it. */
  ticks: boolean;
  /** What each ask was and where it lives (`askToast.ts`): the title, the subtitle and the explicit buttons. */
  about?: About[];
  /** A failure: drawn as one (its icon, never a tick), with what can be done about it. */
  tone?: "neutral" | "fault";
  fault?: FaultKind;
  /** The ask was dismissed: said, with Open thread and View, never a fake Undo. */
  dismissed?: boolean;
  /** A failed Undo: Retry takes these back again. */
  retry?: Taken[];
};

/** How long a toast with Undo stays, and how close ticks must follow one another to share it. */
export const RUN_MS = 7000;

const [toast, setToastSig] = createSignal<Toast | null>(null, { ownedWrite: true });
export const currentToast = toast;
let toastTimer: ReturnType<typeof setTimeout> | undefined;

/**
 * Shows the toast for an answer. Ticks on the list that follow one another within `RUN_MS` share one toast and one
 * Undo: the new answer joins the run while the toast for the last still shows. `about`: what each ask answered was.
 */
export function showToast(next: Omit<Toast, "until">, about: About[] = next.about ?? [], now: number = performance.now()): Toast {
  const was = toast();
  const join = !!was && next.ticks && was.ticks && now < was.until;
  const all = join ? [...(was!.about ?? []), ...about] : about;
  const t: Toast = join
    ? { ...next, taken: [...was!.taken, ...next.taken], asks: [...was!.asks, ...next.asks], until: now + RUN_MS, text: toastText(all), reopen: was!.reopen, about: all }
    : { ...next, until: now + RUN_MS, about: all };
  setToastSig(t);
  if (toastTimer) clearTimeout(toastTimer);
  // Its run over: gone, unless its card is still up (pointed at, focused): then it waits as long as the card does,
  // as a notice's Undo does (`NeedsYou.tsx`).
  const expire = () => {
    if (toast() === t && toastHeld?.()) {
      toastTimer = setTimeout(expire, 250);
      return;
    }
    setToastSig((cur) => (cur === t ? null : cur));
  };
  toastTimer = setTimeout(expire, RUN_MS);
  return t;
}

/** Whether the answer's card is still up in the kit's stack (`UndoToast` says how to tell). */
let toastHeld: (() => boolean) | null = null;
export function watchToastHold(held: () => boolean): void {
  toastHeld = held;
}

/** Takes the toast down; given one, only while it is still the one shown (a newer toast keeps its Undo). */
export function dropToast(only?: Toast): void {
  if (only && toast() !== only) return;
  if (toastTimer) clearTimeout(toastTimer);
  setToastSig(null);
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillFocus?: unknown }).__pillFocus = { HOLD, ADVANCE_HOLD, pressCounts, pressSettled, moved, advanced, movedAll, placed, currentToast, openedFromList, rowToFocus, showToast, dropToast };
}
