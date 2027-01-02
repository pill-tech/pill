// Dismissing notices (section 7.4): the ones dismissed and not yet sent, the kit's one toast with their Undo, and
// the send once that toast is gone. Shared by the Inbox's list (NeedsYou.tsx) and a notice's own screen
// (NoticeView.tsx); a module of its own, so the Inbox stays a chunk of its own (App.tsx `later`) while a notice's
// screen, drawn from the boot chunk, dismisses the same way.

import { createEffect, createRoot, createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { send, status, the } from "../sync";
import { go, place } from "../route";
import { dismissToast, isToastOpen, toast } from "../kit/Toast";
import type { ToastAction, ToastDetailItem } from "../kit/Toast";
import { TOAST_ACTION_MS } from "../kit/say";
import { currentToast, dropToast } from "./focusQueue";
import { noticeSheetParts } from "./mobileInbox";
import { heldNoticeDevice, isKeyReplaced, sameMember } from "./newDevice";
import { forgetNotice, keptNotice } from "./noticeRow";
import { HOME_SCOPE, inboxPlace, inboxScopeOf, isHomeScope } from "./inboxScope";
import { andMore } from "../kit/andMore";
import { plainMarkdownTitle } from "../kit/plainMarkdown";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/**
 * The notice's first line that says something, as its title (a notice has none on the wire): in plain words, as its
 * sheet's head and the Inbox's row read it (`noticeSheetParts`), never its markdown (`**`, `#`, a link's target).
 */
export function noticeTitle(text: string): string {
  return noticeSheetParts(text).title;
}

/** What a notice's toast says about it (Option C, #19748): its title, the thread that posted it and where. */
export type NoticeAbout = { id: string; title: string; thread: string | null; project: string | null; threadTitle?: string; projectName?: string; /** Dismissed in Home's own Inbox, so View opens it there again. */ home?: boolean };

/** A notice's row read for its toast; the names as the Inbox on screen knows them. */
export function noticeAbout(n: Row, names: { project?: string | null; threadTitle?: string; projectName?: string } = {}): NoticeAbout {
  return {
    id: str(n.id),
    title: noticeTitle(str(n.text)) || t("inbox.notice"),
    thread: str((n.from as Row | undefined)?.thread) || str(n.thread) || null,
    project: names.project ?? (str(n.project) || null),
    // A thread's title in words alone, as the notice's own is (an agent may title a thread in markdown).
    threadTitle: plainMarkdownTitle(names.threadTitle ?? "") || undefined,
    projectName: names.projectName,
  };
}

/**
 * A notice's row read for its toast, with its thread's title and its project's name (its own screen). `threadRow`: the
 * notice's thread as its screen watches it; else, read once at the press, the copy's.
 */
export function noticeAboutNamed(n: Row, threadRow?: Row | null): NoticeAbout {
  const thread = str((n.from as Row | undefined)?.thread) || str(n.thread);
  const x = threadRow && str(threadRow.id) === thread ? threadRow : thread ? the().row("thread", thread) : null;
  const project = str(n.project) || str(x?.project) || null;
  return noticeAbout(n, { project, threadTitle: str(x?.title) || undefined, projectName: project ? str(the().row("project", project)?.name) || undefined : t("inbox.home") });
}

/** The Inbox on screen names its notices for their toast (`NeedsYou`): by id, as it lists them. */
let namesOf: (id: string) => NoticeAbout | undefined = () => undefined;
export function nameNoticesWith(fn: (id: string) => NoticeAbout | undefined): void {
  namesOf = fn;
}
/** What each notice dismissed here was, read as it was dismissed (its row may be gone from the list by then). */
const known = new Map<string, NoticeAbout>();
/**
 * What each says if the hub refuses it, worded as it was dismissed: a dismissal sent is drawn gone at once (`predict.ts`),
 * and the refusal comes before its row is back, so by then nothing here can say whose device it was about.
 */
const refusals = new Map<string, string>();

/** The notices dismissed here and not yet sent: gone from the list, and back with Undo while the toast stands. */
const [heldNotices, setHeldNotices] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
/** Counts the dismissals sent and answered (taken or refused): a list that reads the record (Inbox History) reads again. */
const [noticesSent, setNoticesSent] = createSignal(0, { ownedWrite: true });
type Batch = { ids: string[]; word: "dismissed" | "cleared"; timer?: ReturnType<typeof setTimeout> };
let batch: Batch | null = null;

/** Said when a dismissal did not reach the hub: the notice is back in the list. */
export const NOTICE_NOT_DISMISSED = (): string => t("inbox.notice.notDismissed");
/**
 * The hub refuses a member the dismissal of two notices alone, of a new device and of a device's key replaced: where it is
 * another member's device, or from that device, or from one not to be trusted with it while one that is, is signed in.
 */
export const NOTICE_REFUSED = (notice: Row | null | undefined): string => {
  const device = heldNoticeDevice(notice);
  const of = device ? the().row("device", device)?.member : null;
  if (!sameMember(of, status()?.member)) return t("inbox.notice.otherMember");
  return isKeyReplaced(notice) ? t("inbox.notice.anotherDevice") : t("inbox.notice.earlierDevice");
};

/** The notices' card in the kit's stack: dismissals in a row change it in place. */
const NOTICE_TOAST = "notice-dismiss";
const noticeToast = (b: Batch) => {
  const one = b.ids.length === 1 ? known.get(b.ids[0]!) : undefined;
  if (one) return t("inbox.dismissedWhat", { title: one.title });
  if (b.word === "cleared") return b.ids.length === 1 ? t("inbox.notice.cleared") : t("inbox.notice.clearedN", { n: b.ids.length });
  return b.ids.length === 1 ? t("inbox.notice.dismissed") : t("inbox.notice.dismissedN", { n: b.ids.length });
};

/** Where a notice lives, in words: `<Thread> in <Project>`, or what of it is known. */
const whereOf = (a: NoticeAbout | undefined): string | undefined => (a?.threadTitle && a.projectName ? t("inbox.whereIn", { thread: a.threadTitle, project: a.projectName }) : a?.threadTitle || a?.projectName || undefined);
const openThread = (a: NoticeAbout) => () => go({ project: a.project, screen: { kind: "thread", id: a.thread! } });
const openNotice = (a: NoticeAbout) => () => go(inboxPlace(a.home ? HOME_SCOPE : a.project, { notice: a.id }));

/** Under the title, and the explicit buttons (never a tap on the card): one notice's Open thread and View; several's Details. */
function noticeParts(b: Batch): { subtitle?: string; actions: ToastAction[]; items?: ToastDetailItem[] } {
  const all = b.ids.map((id) => known.get(id));
  if (b.ids.length === 1) {
    const a = all[0];
    if (!a) return { actions: [] };
    const s = place().screen;
    // In that thread already: no Open thread, and View takes the left slot.
    const inThread = !!a.thread && s.kind === "thread" && s.id === a.thread;
    const acts: ToastAction[] = [];
    if (a.thread && !inThread) acts.push({ label: t("inbox.w.openThread"), phoneLabel: t("inbox.w.thread"), primary: true, run: openThread(a) });
    // View, even from the notice's own screen: dismissing it there goes back to the Inbox.
    acts.push(acts.length ? { label: t("inbox.w.view"), quiet: true, run: openNotice(a) } : { label: t("inbox.viewNotice"), primary: true, run: openNotice(a) });
    return { subtitle: whereOf(a), actions: acts };
  }
  const first = all[0]?.title;
  return {
    subtitle: first ? andMore(first, b.ids.length - 1) : undefined,
    actions: [],
    items: all.flatMap((a) => (a ? [{ label: a.title, actions: [...(a.thread ? [{ label: t("inbox.w.thread"), primary: true, run: openThread(a) }] : []), { label: t("inbox.w.view"), run: openNotice(a) }] }] : [])),
  };
}

const backInList = (ids: readonly string[]) => setHeldNotices((h) => new Set([...h].filter((id) => !ids.includes(id))));

/** Sends what the toast held: the dismissal is final once its toast is gone. One the hub did not take comes back. */
function flushNotices(b: Batch | null = batch): void {
  if (!b) return;
  clearTimeout(b.timer);
  if (batch === b) batch = null;
  const words = new Map(b.ids.map((id) => [id, refusals.get(id)]));
  for (const id of b.ids) known.delete(id), refusals.delete(id);
  const failed: string[] = [];
  let refused: string | undefined;
  let left = b.ids.length;
  const done = (id: string, ok: boolean) => {
    if (!ok) failed.push(id);
    if (--left > 0) return;
    setNoticesSent((n) => n + 1);
    if (!failed.length) return;
    backInList(failed);
    // Said in the one toast, unless a later dismissal's Undo stands there: the notices are back in the list either way.
    if (batch) return;
    if (refused) toast({ text: refused, tone: "fault" });
    else toast({ text: NOTICE_NOT_DISMISSED(), tone: "fault" });
  };
  for (const id of b.ids) {
    try {
      send("notice.dismiss", { notice: id }).answer.then(
        (res) => {
          if (!res.ok && res.rejected?.why === "not_allowed") refused = words.get(id);
          done(id, !!res.ok);
        },
        () => done(id, false),
      );
    } catch {
      done(id, false);
    }
  }
}

/**
 * The toast with this batch's words is still up. While it is, its Undo is live, so nothing is sent: the kit holds it
 * while it is hovered or focused, and lets what is left of its time run on when they leave (`toastModel.ts`).
 */
const toastUp = (b: Batch) => batch === b && isToastOpen(NOTICE_TOAST);

function arm(b: Batch, ms: number): void {
  clearTimeout(b.timer);
  b.timer = setTimeout(() => {
    if (batch !== b) return;
    if (toastUp(b)) return arm(b, 500);
    flushNotices(b);
  }, ms);
}

// One toast (ruling 35): an answer's toast (`UndoToast`, ticks and the open ask) and a notice's never stand together.
// An answer's toast takes the place of a notice's: the notices it held are sent, as its Undo is gone. A notice's toast
// takes the place of an answer's (`dropNotices`).
if (typeof window !== "undefined")
  createRoot(() =>
    createEffect(
      () => currentToast(),
      (t) => {
        if (!t || !batch) return;
        flushNotices(batch);
        dismissToast(NOTICE_TOAST);
      },
    ),
  );

/**
 * Dismisses notices at once (they ask nothing first: a notice is not an ask). Dismissals in a row, Clear all among
 * them, share the kit's one toast (ruling 35) and its Undo, which brings all of them back in place.
 */
export function dropNotices(ids: string[], word: Batch["word"], focusBack: (first: string) => void, about: NoticeAbout[] = []): void {
  if (!ids.length) return;
  const home = isHomeScope(inboxScopeOf(place()));
  for (const id of ids) {
    // Its row on the device's copy, else the record's as it was read to be drawn (Inbox History, an old link).
    refusals.set(id, NOTICE_REFUSED(the().row("notice", id) ?? keptNotice(id, false)));
    // A copy of it read from the record before (Inbox History, an old link) says it is active: read it afresh next time.
    forgetNotice(id);
    const a = about.find((x) => x.id === id) ?? namesOf(id);
    if (a) known.set(id, { ...a, home });
  }
  const was = batch;
  const b: Batch = { ids: was ? [...was.ids, ...ids.filter((id) => !was.ids.includes(id))] : ids, word };
  if (was) clearTimeout(was.timer);
  batch = b;
  setHeldNotices((h) => new Set([...h, ...ids]));
  const { subtitle, actions, items } = noticeParts(b);
  dropToast();
  toast({
    id: NOTICE_TOAST,
    text: noticeToast(b),
    subtitle,
    icon: "i-check",
    actions: [
      ...actions,
      {
        label: b.ids.length === 1 ? t("inbox.w.undo") : t("inbox.undoAll"),
        undo: true,
        run: () => {
          if (batch !== b) return;
          clearTimeout(b.timer);
          batch = null;
          for (const id of b.ids) known.delete(id), refusals.delete(id);
          backInList(b.ids);
          focusBack(b.ids[0]!);
        },
      },
    ],
    details: items?.length ? { items } : undefined,
    // Taken down by hand: its Undo is gone, so the dismissal is final now.
    onDismiss: () => batch === b && flushNotices(b),
  });
  arm(b, TOAST_ACTION_MS);
}

/** Dismisses one notice from its own screen (Notice Focus, 11.5): the same toast and Undo as the list's. */
export function dismissNotice(id: string, about?: NoticeAbout): void {
  dropNotices([id], "dismissed", () => {}, about ? [about] : []);
}

// Leaving the page sends what is still held: a dismissal is never lost with the tab.
if (typeof window !== "undefined") window.addEventListener("pagehide", () => flushNotices());

/** The notices dismissed here and not yet sent: the list leaves them out. */
export { heldNotices, noticesSent };
