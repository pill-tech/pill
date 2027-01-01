// Review queue (Wave N11, Inbox focus triage): a calm, keyboard-first session over the asks that wait, one at a time,
// on top of the open ask (`AskView.tsx`) and the list's own order (`focusQueue.ts`). Nothing here answers anything: a
// key only picks an option, focuses a field, opens Snooze, or presses the ask's own filled button, so every gate the
// ask keeps (the press guard, an update not yet looked at, a secret, a pinned file's Compare) holds as it does by hand.
//
// What lives here: the session (where it started, what was answered, snoozed or dismissed in it, and whether it is
// cleared), the queue's ids for the Inbox and for the command bar (`startReviewQueue` from any screen), the
// counter's arithmetic, the next ask after one leaves, and the pure reading of a key (`classifyReviewQueueKey`).

import { createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { fromChannel, groupsOf, nextOpen, queueIds } from "./focusQueue";
import { inboxScopeOf, isHomeScope, matchesInboxScope, type InboxScopeId } from "./inboxScope";
import { onAskOpenedFromList, openAsk } from "./openAsk";
import { collapseExpandedAsk } from "./askExpand";
import { place } from "../route";
import { requestOpen, requestProject } from "../shell/inbox";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

export type QueueAction = "answered" | "snoozed" | "dismissed";

export type ReviewQueue = {
  /** Which session this is: a new one each start, kept through the whole session (an answer that lands after a step credits only the session it was sent in). */
  id: number;
  /** The Inbox it runs over: a project's, Home's own (`HOME_SCOPE`), or every place's (null). */
  project: InboxScopeId;
  status: "active" | "completed";
  answered: readonly string[];
  snoozed: readonly string[];
  dismissed: readonly string[];
  /** Completed by an ask that left with no move of the member's (its asker took it back): nothing was cleared by hand. */
  remote?: true;
  /** Answers counted here that never landed (refused, or undone on their way): opened again, the session runs on from one. */
  unlanded: readonly string[];
};

const [session, setSession] = createSignal<ReviewQueue | null>(null, { ownedWrite: true });
let nextSessionId = 1;

/** The session, while one runs or its cleared panel shows; else null. */
export const reviewQueue = session;
export const isReviewQueueActive = (): boolean => session()?.status === "active";
export const isReviewQueueCompleted = (): boolean => session()?.status === "completed";

/** Every ask the session has acted on (answered, snoozed, dismissed). */
function actedOn(q: ReviewQueue | null): Set<string> {
  return new Set(q ? [...q.answered, ...q.snoozed, ...q.dismissed] : []);
}

// ---- The queue's asks ------------------------------------------------------------------------------------------------

/**
 * The asks that wait, in the Inbox's order: never a channel thread's (ruling 7, `fromChannel`), only `project`'s when
 * one is given (Home's own: `HOME_SCOPE`), Blocking then Non-blocking (`groupsOf`), each group newest first. The open
 * integration access requests (`requests`, as the device lists them) come first, as the Inbox lists them.
 */
export function waitingQueueIds(asks: readonly Row[], askThreads: ReadonlyMap<string, Row>, projectOf: (a: Row) => string | null | undefined, project?: string | null, requests: readonly Row[] = []): string[] {
  const listed = asks.filter((a) => !fromChannel(askThreads.get(str(a.thread))));
  const scoped = project ? listed.filter((a) => matchesInboxScope(projectOf(a), project)) : listed;
  return [...requests.filter((r) => requestOpen(r) && matchesInboxScope(requestProject(r), project)).map((r) => str(r.id)), ...queueIds(groupsOf(scoped))];
}

/** Where `startReviewQueue` reads the waiting asks when it is given none: the Inbox drawn now registers its own. */
let source: ((project?: string | null) => string[]) | null = null;
export function registerReviewQueueSource(fn: (project?: string | null) => string[]): () => void {
  source = fn;
  return () => {
    if (source === fn) source = null;
  };
}

/**
 * Starts a session over `ids` (else the registered source's asks for `project`) and opens the first, as one opened from
 * the list. False, and nothing started, when no ask waits. From the command bar on any screen, pass the project and its
 * ids less those just acted on (`quickReviewTarget`): the ask opens in that place's Inbox.
 */
export function startReviewQueue(project?: string | null, ids?: readonly string[]): boolean {
  // The Inbox it runs over, decided once: the one named, else the place shown now. Its source, its session and the
  // ask it opens all name the same one, so Queue cleared shows in that Inbox and never leaks into another.
  const at = project !== undefined ? project : inboxScopeOf(place());
  const list = [...(ids ?? source?.(at) ?? [])].filter(Boolean);
  if (!list.length) return false;
  // An ask expanded on its own is the queue's now, should it be the one it opens.
  collapseExpandedAsk();
  setSession({ id: nextSessionId++, project: at, status: "active", answered: [], snoozed: [], dismissed: [], unlanded: [] });
  openAsk(list[0]!, { fromList: true, ...(isHomeScope(at) ? { project: null, home: true } : { project: at }) });
  return true;
}

/** An ask the session answered, snoozed or dismissed: counted once, under the last thing done to it. */
export function recordQueueAction(kind: QueueAction, askId: string): void {
  if (!askId) return;
  setSession((q) => {
    if (!q || q.status !== "active") return q;
    const without = (l: readonly string[]) => l.filter((x) => x !== askId);
    const next: ReviewQueue = { ...q, answered: without(q.answered), snoozed: without(q.snoozed), dismissed: without(q.dismissed), unlanded: without(q.unlanded) };
    next[kind] = [...next[kind], askId];
    return next;
  });
}

/** An ask the session acted on (answered, snoozed or dismissed): `←` and `→` step over it while it is still listed. */
export function isQueueActedOn(askId: string): boolean {
  return actedOn(session()).has(askId);
}

/**
 * An answer counted in the session that never landed (refused by the hub, or taken back by Undo before it went): it is
 * no longer counted. A session cleared by it stays so until that ask is opened again (`resumeReviewQueueOnReopen`): the
 * member may be on the list by now, or on another ask, neither of which it may take over. True when it was counted.
 */
export function unrecordQueueAction(askId: string): boolean {
  const q = session();
  if (!q || !q.answered.includes(askId)) return false;
  setSession({ ...q, answered: q.answered.filter((x) => x !== askId), unlanded: [...q.unlanded, askId] });
  return true;
}

/** The last waiting ask has left: the Inbox shows the cleared panel. `remote`: by no move of the member's. */
export function completeReviewQueue(how: { remote?: boolean } = {}): void {
  setSession((q) => (q ? { ...reopened(q), status: "completed", ...(how.remote ? { remote: true as const } : {}) } : q));
}
/** The session with no word of how it once ended: it runs again, or ends anew. */
function reopened({ remote: _, ...q }: ReviewQueue): ReviewQueue {
  return q;
}

/** Leaves the session (Escape, Back, the list shown again): nothing more is counted. */
export function exitReviewQueue(): void {
  setSession(null);
}

/** Done on the cleared panel: the session is forgotten. */
export function clearReviewQueue(): void {
  setSession(null);
}

/**
 * An ask the session acted on opens again (Undo, or an answer the hub refused): it is no longer counted, and a cleared
 * session runs again on it. True when it did.
 */
export function resumeReviewQueueOnReopen(askId: string): boolean {
  const q = session();
  if (!q || (!actedOn(q).has(askId) && !q.unlanded.includes(askId))) return false;
  const without = (l: readonly string[]) => l.filter((x) => x !== askId);
  setSession({ ...reopened(q), status: "active", answered: without(q.answered), snoozed: without(q.snoozed), dismissed: without(q.dismissed), unlanded: without(q.unlanded) });
  return true;
}

// An ask opened again from the list (Undo, a refused answer): the queue runs on from it. Never a sibling stepped to in
// place (`replace`): stepping never takes back what was done to an ask. Registered here, so `openAsk.ts` imports nothing
// of the queue's.
onAskOpenedFromList((id) => {
  resumeReviewQueueOnReopen(id);
});

/**
 * A snoozed ask waits again (its snooze undone from the toast, or its thread woken) while the session runs: no longer
 * counted as snoozed, so it is back in the order, the counter and the next ask. Where the session stands is kept (a
 * cleared session shows no snooze that was undone). True when it was counted.
 */
export function rejoinSnoozedAsk(askId: string): boolean {
  const q = session();
  if (!q || !q.snoozed.includes(askId)) return false;
  setSession({ ...q, snoozed: q.snoozed.filter((x) => x !== askId) });
  return true;
}

/**
 * An answered or dismissed ask open again with no reopen from the list (Undo pressed on the next ask): no longer counted.
 * Only while the session runs: a cleared session keeps it for `resumeReviewQueueOnReopen` (Undo's Done), which runs the
 * session again on it.
 */
function rejoinActedAsk(askId: string): boolean {
  const q = session();
  if (!q || q.status !== "active" || (!q.answered.includes(askId) && !q.dismissed.includes(askId))) return false;
  const without = (l: readonly string[]) => l.filter((x) => x !== askId);
  setSession({ ...q, answered: without(q.answered), dismissed: without(q.dismissed) });
  return true;
}

/** The asks the session acted on that have since left the waiting asks: one that comes back waits again. */
const away = new Set<string>();

/**
 * Fed the ids of the asks that wait now (`Model.asks`, as they change, while the session has acted on any): an ask the
 * session acted on that is seen leaving and later back again (a snooze undone or woken, an answer or a dismissal taken
 * back) rejoins the session: a snooze through `rejoinSnoozedAsk`, an answer or a dismissal through `rejoinActedAsk`
 * (only while the session runs). One that never left (still listed for a moment) stays counted. Says which asks
 * actually rejoined.
 */
export function syncReviewQueueRejoin(liveAskIds: ReadonlySet<string>): string[] {
  const q = session();
  if (!q) {
    away.clear();
    return [];
  }
  const acted = actedOn(q);
  for (const id of [...away]) if (!acted.has(id)) away.delete(id);
  const back: string[] = [];
  for (const id of acted) {
    if (!liveAskIds.has(id)) away.add(id);
    else if (away.has(id)) back.push(id);
  }
  const rejoined: string[] = [];
  for (const id of back) {
    away.delete(id);
    if (rejoinSnoozedAsk(id) || rejoinActedAsk(id)) rejoined.push(id);
  }
  return rejoined;
}

/** Whether the session has acted on any ask: only then does `syncReviewQueueRejoin` need the asks that wait. */
export const reviewQueueHasActed = (): boolean => {
  const q = session();
  return !!q && q.answered.length + q.snoozed.length + q.dismissed.length > 0;
};

// ---- Where the session stands ----------------------------------------------------------------------------------------

export type QueuePosition = { current: number; total: number; done: number };

/**
 * The counter, `current / total`: monotonic across answers, snoozes and dismissals. `done` counts what the session acted
 * on; `total` is that plus the asks that wait now (an ask acted on and still listed for a moment is counted once). The
 * ask on screen counts though the list lacks it for a moment: Undo opens it as the hub takes the answer back, before
 * its row is in the copy again, and an answer going out takes the row before the session counts it.
 */
export function queuePosition(q: Pick<ReviewQueue, "answered" | "snoozed" | "dismissed"> | null, currentAskId: string, liveOrder: readonly string[]): QueuePosition {
  const acted = actedOn(q as ReviewQueue | null);
  const done = acted.size;
  const live = liveOrder.filter((id) => !acted.has(id));
  const unlisted = !!q && !!currentAskId && !acted.has(currentAskId) && !live.includes(currentAskId);
  const total = done + live.length + (unlisted ? 1 : 0);
  const livePos = live.indexOf(currentAskId);
  const current = livePos >= 0 ? Math.min(total, done + livePos + 1) : Math.min(total, done + 1);
  return { current: Math.max(0, current), total, done };
}

/** `queuePosition` for the session running now. */
export function reviewQueuePosition(currentAskId: string, liveOrder: readonly string[]): QueuePosition {
  return queuePosition(session(), currentAskId, liveOrder);
}

/**
 * The ask to open after `currentId` leaves the session: the next one after it in the order last seen that still waits,
 * else the first one still waiting that was stepped past; none when the queue is clear. `acted`: those already done.
 */
export function nextQueueAsk(lastOrder: readonly string[], currentId: string, liveOrder: readonly string[], acted: ReadonlySet<string> = new Set()): string | null {
  return nextOpen(lastOrder, currentId, liveOrder.filter((id) => !acted.has(id)));
}

/** `nextQueueAsk` for the session running now. */
export function nextReviewAsk(lastOrder: readonly string[], currentId: string, liveOrder: readonly string[]): string | null {
  return nextQueueAsk(lastOrder, currentId, liveOrder, actedOn(session()));
}

// ---- The keys --------------------------------------------------------------------------------------------------------

/** What a key press finds, as `AskView` reads it from the event and the page. */
export type ReviewQueueKeyInput = {
  key: string;
  repeat?: boolean;
  meta?: boolean;
  ctrl?: boolean;
  alt?: boolean;
  shift?: boolean;
  defaultPrevented?: boolean;
  /** Focus in a field: an input (never an ask's option, but for Answer in words), a textarea, a select, anything contenteditable. */
  editable?: boolean;
  /** Focus in a menu, a dialog, a listbox or a combobox. */
  popup?: boolean;
  /** Focus on a toast or the announcer (`KEEP_LIVE`): it has its own keys. */
  live?: boolean;
  /** A modal stands over the ask. */
  modal?: boolean;
  /** Focus on (or in) a control of its own: a button, a link, a summary, a tab, a menu item. */
  control?: boolean;
  /** Focus in a radio group, a slider or a tab list: the arrows are theirs. */
  arrows?: boolean;
  /** The page reads right to left: the arrows step the other way. */
  rtl?: boolean;
  /** The ask is open, the member's, and no answer is settling. */
  answerable: boolean;
  /** The ask has a thread to snooze. */
  snoozable: boolean;
  /** One ask expanded (`askExpand.ts`), no queue around it: nothing to step to, so the arrows, J and K are not taken. */
  single?: boolean;
};

export type ReviewQueueKey =
  | { do: "option"; n: number }
  | { do: "primary" }
  | { do: "snooze" }
  | { do: "note" }
  | { do: "step"; by: 1 | -1 }
  | { do: "exit" };

/** ARIA composite widgets and their parts: each has its own Enter and its own arrows (a grid's cells, a tree's rows). */
export const RQ_COMPOSITES = '[role="grid"], [role="gridcell"], [role="treegrid"], [role="tree"], [role="treeitem"], [role="listbox"], [role="option"], [role="checkbox"], [role="switch"], [role="radio"], [role="spinbutton"], [role="toolbar"], [role="menubar"], [role="application"]';
/**
 * The controls Enter is never taken from: their own Enter presses them. Anything focusable by Tab counts as one. Never an
 * ask's option (`Options.tsx`): its radio or checkbox has no Enter or digit of its own, and clicked it keeps the focus
 * (it covers the row), so the keys stay the ask's there. Any other radio or checkbox (a pinned file's) is its own.
 */
export const RQ_CONTROLS = `button, a[href], summary, input:not(.aop-o > input), textarea, select, [role="button"], [role="link"], [role="menuitem"], [role="tab"], ${RQ_COMPOSITES}, [tabindex]:not([tabindex="-1"])`;
/** Where the arrows are the browser's own, or a widget's. */
export const RQ_ARROWS = `[role="radiogroup"], [role="slider"], [role="tablist"], input[type="radio"], input[type="range"], ${RQ_COMPOSITES}, [tabindex]:not([tabindex="-1"])`;
/** An in-column pinned file (`AskPin`): every key pressed in it is the file's own, never the queue's. */
export const RQ_OWN_KEYS = ".akp-file";
/** Where no key of the queue's is taken. */
export const RQ_POPUPS = '[role="menu"], [role="dialog"], [role="listbox"], [role="combobox"]';

/**
 * What a key does in the queue, or null when it is not the queue's (the page, a field, a menu or the ask's own keys
 * have it). Never a send: `primary` presses the ask's own filled button, which keeps every gate.
 */
export function classifyReviewQueueKey(i: ReviewQueueKeyInput): ReviewQueueKey | null {
  if (i.meta || i.ctrl || i.alt || i.defaultPrevented) return null;
  if (i.editable || i.popup || i.live || i.modal) return null;
  const key = i.key;
  if (key === "Escape") return { do: "exit" };
  if (key === "ArrowLeft" || key === "ArrowRight") {
    if (i.single || i.arrows || i.shift) return null;
    const forward = key === "ArrowRight" ? 1 : -1;
    return { do: "step", by: (i.rtl ? -forward : forward) as 1 | -1 };
  }
  const k = key.length === 1 ? key.toLowerCase() : key;
  if (k === "j" || k === "k") return i.single ? null : { do: "step", by: k === "j" ? 1 : -1 };
  if (i.repeat) return null;
  // Never on a control of its own (a tab, a composite widget, anything Tab reaches): its digits are its own. A question's
  // heading (`tabindex="-1"`) is no control, so 1 to 9 pick on the question it heads.
  if (/^[1-9]$/.test(k)) return i.answerable && !i.control ? { do: "option", n: Number(k) } : null;
  if (k === "Enter") return i.answerable && !i.control && !i.shift ? { do: "primary" } : null;
  if (k === "s") return i.snoozable ? { do: "snooze" } : null;
  if (k === "n") return i.answerable ? { do: "note" } : null;
  return null;
}

/**
 * Whether the key was pressed in something matching `sel`, anywhere on its way: every node of `composedPath()`, through
 * any shadow root, else the target's own ancestors (`closest`) for an event no longer being dispatched.
 */
export function inPath(e: { composedPath?: () => EventTarget[]; target: EventTarget | null }, sel: string): boolean {
  const isEl = (n: unknown): n is Element => !!n && typeof (n as Element).matches === "function";
  const path = typeof e.composedPath === "function" ? e.composedPath() : [];
  if (path.length) return path.some((n) => isEl(n) && n.matches(sel));
  const t = e.target;
  return isEl(t) && typeof t.closest === "function" && !!t.closest(sel);
}

/** Where a change says nothing about the hints (`ReviewQueueKeys`): a pal's own drawing, the hints, a menu, a dialog, a modal. */
export const RQ_KEYS_IGNORED = '.pal-l1, .rq-kh, [aria-modal="true"], dialog[open], [role="menu"], [role="dialog"]';
/**
 * A change the hints read again for: one outside every `RQ_KEYS_IGNORED` within `root` (the ask). A match around the
 * ask itself (the ask drawn inside a dialog or a modal) ignores nothing, so the hints never freeze there.
 */
export function rqMatters(m: Pick<MutationRecord, "target">, root?: Node | null): boolean {
  const t = m.target as Node;
  const el = t.nodeType === 1 ? (t as Element) : t.parentElement;
  const hit = el?.closest(RQ_KEYS_IGNORED);
  return !hit || (root ? !root.contains(hit) : false);
}

/**
 * The ask's filled answer, the one Enter (and A) presses: never What changes?'s send while it is open (`.is-req`,
 * bugs/triage #41004), wherever it is drawn: the foot a pinned file's answers stand in (`.akb-slot`) says nothing of what is
 * open in it, so the answers in it say it themselves. The view's keys (`AskView.tsx`) and the queue's Enter hint (`ReviewQueueKeys`) read this one, so
 * the hint names the button Enter would press.
 */
export const RQ_PRIMARY = ":is(.akb:not(.is-req, .akb-slot), .akp-answers:not(.is-req)) .btn.pri";

/** The options 1 to 9 pick from in a question's `set`, in order: those drawn and not held. */
export function rqOptionInputs(set: ParentNode | null | undefined): HTMLInputElement[] {
  return [...(set?.querySelectorAll<HTMLInputElement>("label.aop-o > input") ?? [])].filter((i) => !i.disabled && (i.closest("label")?.getClientRects().length ?? 0) > 0);
}

/** What changes?, open in `root` and in view (drawn, never under `inert`): Enter puts the caret in it, never a send. */
export function openRequestField(root: ParentNode | null | undefined): HTMLTextAreaElement | null {
  return [...(root?.querySelectorAll<HTMLTextAreaElement>(".akp-req textarea, .akb.is-req textarea") ?? [])].find((el) => el.getClientRects().length > 0 && !el.closest("[inert]")) ?? null;
}

/**
 * What the queue's Enter hint says on `root`, read from the ask as drawn: nothing while What changes? is open (Enter
 * puts the caret there) or with no filled button Enter can press now (a held one, a file still going up), Compare while
 * a pinned file has changed, a bundle's own words while it approves every change ("Approve all 14"), else Answer. Not
 * every branch of the view's Enter (`pressPrimary`, `AskView.tsx`) is here: while its asker's update waits to be looked
 * at, the hint still names the filled button, though Enter then shows the changes and sends nothing.
 */
export function rqEnterHint(root: ParentNode): string | null {
  if (openRequestField(root)) return null;
  const pri = root.querySelector<HTMLButtonElement>(RQ_PRIMARY);
  if (!pri || pri.disabled) return null;
  const says = (pri.textContent ?? "").trim();
  // The buttons' own words, in the language they are drawn in.
  const n = /\d[\d,]*/.exec(says)?.[0];
  if (says.startsWith(t("inbox.queue.compare"))) return t("inbox.queue.compare");
  return n && says === t("inbox.queue.approveAll", { n }) ? says : t("inbox.answer");
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillReviewQueue?: unknown }).__pillReviewQueue = { reviewQueue, isReviewQueueActive, isReviewQueueCompleted, startReviewQueue, exitReviewQueue, clearReviewQueue, recordQueueAction, completeReviewQueue, resumeReviewQueueOnReopen, reviewQueuePosition, unrecordQueueAction, isQueueActedOn, rejoinSnoozedAsk, syncReviewQueueRejoin, rqMatters, RQ_PRIMARY, openRequestField, rqEnterHint };
}
