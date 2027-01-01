// Settling and snoozing threads: a settled thread is archived and leaves the
// list for Settled, where it can be brought back; a snoozed one leaves it until it wakes.
// The sidebar's rows, the thread's header and a row dragged onto Settle all come here. A row's own Settle and a Snooze
// menu say what they did in a toast with Undo (⌘Z), so a thread that leaves the list by a slip comes straight back.
// Settles made while a settle's toast is up join it (`Settled N threads`, Undo all, Details with Open and Restore), and
// a sweep over the rows (sweep.ts) settles many at once.

import { For, Show, createMemo, createSignal, useContext } from "solid-js";
import type { Accessor } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import type { ListSpec, Row } from "@pill/sync";
import { Menu, MenuCheckboxItem, MenuContent, MenuItem, MenuItemIndicator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger } from "@ui-sdk/solid/menu";
import type { createMenuController } from "@ui-sdk/solid/menu";
import { send, the, useListLoaded, usePicks } from "../sync";
import { openThread, place } from "../route";
import { dismissToast, isToastOpen, toast } from "../kit/Toast";
import { Ic, now, str } from "../ui";
import "../i18n/catalogs/en/shell";
import { localeNow } from "../i18n/current";
import { t } from "../i18n/t";
import { dayWords, timeWords } from "../i18n/timeWords";
import type { Key } from "../i18n/types";
import { copyEntityId } from "../clipboard";
import { Sheet } from "../kit/Sheet";
import { holdDrag } from "../CopyId";
import { ModelContext } from "../model";
import { sendSaid } from "./sendSaid";
import { closeSwiped } from "./swipe";
import { hapticDetent, hapticNotify } from "../platform/haptics";
import { plainWords } from "./refusals";
import { joinRun, planSettleToast, settleExclude, settledByHub, settledFromHub, settledTitle, stillSettled, withoutThread, type SettledThread } from "./settleToast";
import type { Sweep } from "./sweep";
import { groupThreads, snoozedUntil, splitWorking } from "./grouping";
import { wakeAt, wakeNow } from "./wake";
import { LISTED_BY, listedThread, type ListedRoles } from "../thread/messageable";
import { canSplitPane, openInSplitPane, primary } from "./splitPane";
import { canOpenNewWindow, openInNewWindow, threadPopoutTarget } from "./popout";

export { groupThreads, snoozedUntil, splitWorking };

const MINUTE = 60_000;
const HOUR = 3_600_000;
const DAY = 86_400_000;
const STORAGE_KEY = "pill.snooze.presets.v1";

export type SnoozePresetSpec =
  | { id: string; label: string; kind: "relative"; amount: number; unit: "minutes" | "hours" | "days" }
  | { id: string; label: string; kind: "today"; hour: number; minute: number }
  | { id: string; label: string; kind: "tomorrow"; hour: number; minute: number }
  | { id: string; label: string; kind: "weekday"; weekday: number; hour: number; minute: number };

export const DEFAULT_SNOOZE_PRESETS: SnoozePresetSpec[] = [
  { id: "hour", label: "1 hour", kind: "relative", amount: 1, unit: "hours" },
  { id: "today", label: "Later today", kind: "today", hour: 18, minute: 0 },
  { id: "tomorrow", label: "Tomorrow morning", kind: "tomorrow", hour: 9, minute: 0 },
  { id: "week", label: "Next week", kind: "weekday", weekday: 1, hour: 9, minute: 0 },
];

function validPreset(x: unknown): x is SnoozePresetSpec {
  if (!x || typeof x !== "object") return false;
  const o = x as Record<string, unknown>;
  if (typeof o.id !== "string" || !o.id || typeof o.label !== "string" || !o.label) return false;
  if (o.kind === "relative") {
    return typeof o.amount === "number" && o.amount > 0 && (o.unit === "minutes" || o.unit === "hours" || o.unit === "days");
  }
  if (o.kind === "today" || o.kind === "tomorrow") {
    return typeof o.hour === "number" && o.hour >= 0 && o.hour <= 23 && typeof o.minute === "number" && o.minute >= 0 && o.minute <= 59;
  }
  if (o.kind === "weekday") {
    return (
      typeof o.weekday === "number" &&
      o.weekday >= 0 &&
      o.weekday <= 6 &&
      typeof o.hour === "number" &&
      o.hour >= 0 &&
      o.hour <= 23 &&
      typeof o.minute === "number" &&
      o.minute >= 0 &&
      o.minute <= 59
    );
  }
  return false;
}

function loadPresets(): SnoozePresetSpec[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_SNOOZE_PRESETS;
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      const clean = parsed.filter(validPreset);
      if (clean.length > 0) return clean;
    }
  } catch {}
  return DEFAULT_SNOOZE_PRESETS;
}

const [snoozePresets, setSnoozePresetsRaw] = createSignal<SnoozePresetSpec[]>(loadPresets(), { ownedWrite: true });

export { snoozePresets };

export function setSnoozePresets(next: SnoozePresetSpec[]): void {
  const clean = next.filter(validPreset);
  const out = clean.length > 0 ? clean : DEFAULT_SNOOZE_PRESETS;
  setSnoozePresetsRaw(out);
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(out));
  } catch {}
}

export function resetSnoozePresets(): void {
  setSnoozePresetsRaw(DEFAULT_SNOOZE_PRESETS);
  try {
    localStorage.removeItem(STORAGE_KEY);
  } catch {}
}

export function computeSnoozeUntil(spec: SnoozePresetSpec, at: number): number | null {
  const d = new Date(at);
  const day = (add: number, hour: number, minute: number) =>
    new Date(d.getFullYear(), d.getMonth(), d.getDate() + add, hour, minute, 0, 0).getTime();
  if (spec.kind === "relative") {
    const mult = spec.unit === "minutes" ? MINUTE : spec.unit === "hours" ? HOUR : DAY;
    return at + Math.max(1, spec.amount) * mult;
  }
  if (spec.kind === "today") {
    const t = day(0, spec.hour, spec.minute);
    return t - at >= MINUTE ? t : null;
  }
  if (spec.kind === "tomorrow") {
    return day(1, spec.hour, spec.minute);
  }
  const diff = (spec.weekday - d.getDay() + 7) % 7 || 7;
  // On Sunday, "Next week" (Monday) is 8 days on if it's the built-in week preset so it never matches tomorrow.
  const add = spec.id === "week" && d.getDay() === 0 && spec.weekday === 1 ? 8 : diff;
  return day(add, spec.hour, spec.minute);
}

/** The words of the built-in presets, by id: English is what the device keeps, and what an untouched one is known by. */
const PRESET_WORDS: Readonly<Record<string, Key>> = { hour: "shell.settle.preset.hour", today: "shell.settle.preset.today", tomorrow: "shell.settle.preset.tomorrow", week: "shell.settle.preset.week" };

/** A preset by its name: the member's own words as written, a built-in one still named as it came in the app's language. */
export function presetLabel(spec: Pick<SnoozePresetSpec, "id" | "label">): string {
  const key = DEFAULT_SNOOZE_PRESETS.some((d) => d.id === spec.id && d.label === spec.label) ? PRESET_WORDS[spec.id] : undefined;
  return key ? t(key as "shell.settle.preset.hour") : spec.label;
}

/** When each configured preset wakes, from `at`. */
export function presets(at: number): Array<{ id: string; label: string; until: number }> {
  const out: Array<{ id: string; label: string; until: number }> = [];
  for (const spec of snoozePresets()) {
    const until = computeSnoozeUntil(spec, at);
    if (until !== null) out.push({ id: spec.id, label: presetLabel(spec), until });
  }
  return out;
}

/** A wake time, short: `18:00` today, `Tue 09:00` this week, `2 Dec` after. */
export function wakeLabel(until: number, at = Date.now()): string {
  const w = new Date(until);
  const n = new Date(at);
  const hm = w.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const days = Math.round((new Date(w.getFullYear(), w.getMonth(), w.getDate()).getTime() - new Date(n.getFullYear(), n.getMonth(), n.getDate()).getTime()) / 86_400_000);
  if (days <= 0) return hm;
  // As the app's language names a weekday and writes a date (`times.ts`).
  const say = timeWords(localeNow());
  if (say) return days < 7 ? `${say("weekdays").split(" ")[w.getDay()]} ${hm}` : dayWords(say, w, false);
  if (days < 7) return `${w.toLocaleDateString("en-GB", { weekday: "short" })} ${hm}`;
  return w.toLocaleDateString("en-GB", { day: "numeric", month: "short" });
}

export const settle = (thread: string) => send("thread.archive", { thread });
/** Brings a settled thread back. Every restore in the app comes here, so one restored any way leaves the open settle
 * toast's run (#20442): its Undo all and a later settle's count no longer include it. */
export const restore = (thread: string) => {
  forgetSettled(thread);
  return send("thread.unarchive", { thread });
};
export const snooze = (thread: string, until: number | null) => send("thread.snooze", { thread, until });
/** A thread's name for a toast, from the device's copy: where it is listed, its row is there. */
const titleOf = (thread: string) => str(the().row("thread", thread)?.title).trim() || t("common.untitledThread");
/** A thread's state on this device ("archived" while settled); undefined when its row is not here. */
const stateOf = (thread: string): string | undefined => {
  const row = the().row("thread", thread);
  return row ? str(row.state) : undefined;
};

/** Whether the hub took a command: its answer ok, never a throw. */
async function took(c: ReturnType<typeof send>): Promise<boolean> {
  try {
    return !!(await c.answer).ok;
  } catch {
    return false;
  }
}
/** "1 thread", "3 threads". */
const threadsWord = (n: number): string => (n === 1 ? t("shell.settle.threads.one") : t("shell.settle.threads.many", { n: String(n) }));
/** What an Undo that did not hold says: what still stands (`what`), or how many of those that moved. */
const notUndone = (taken: number, failed: number, what: string): string =>
  taken === 1 ? (what ? t("shell.settle.undo.what", { what }) : t("shell.settle.undo.one")) : t("shell.settle.undo.many", { n: String(failed), all: String(taken) });
/** Each run of several its own toast, so a second never takes the first one's Undo away (M6). */
let runs = 0;

/**
 * One settle or snooze said at once, ahead of the hub's answer (`@pill/sync` draws the rows moved already): each
 * thread's command and whether the hub took it, and whether the member has taken it back since (Undo, ⌘Z).
 */
interface Run {
  threads: string[];
  /** Each thread's answer: whether the hub took its command. */
  took: Promise<boolean>[];
  undone: boolean;
}

/**
 * Takes a run back as it was (`back` sends each), at once: sent behind the run's own commands, which the hub applies
 * first, and drawn over them, so the threads come straight back. Says so only when one the hub took could not be: one
 * it refused never moved, and its way back changes nothing.
 */
async function undoRun(run: Run, back: (id: string) => ReturnType<typeof send>, what: string): Promise<void> {
  run.undone = true;
  const undone = await Promise.all(run.threads.map((id) => took(back(id))));
  const moved = await Promise.all(run.took);
  const failed = run.threads.filter((_, i) => moved[i] && !undone[i]).length;
  if (!failed) return;
  // Counted among those that moved: one the hub refused had nothing to take back.
  const taken = moved.filter(Boolean).length;
  const text = notUndone(taken, failed, what);
  toast({ text, subtitle: t("shell.settle.again.list"), tone: "fault" });
}

/** A thread as its settle's toast tells it: its name (as the row shows it, when given) and its project, read now. */
function settledThread(thread: string, name?: string): SettledThread {
  return { id: thread, title: name || titleOf(thread), project: str(the().row("thread", thread)?.project) || null };
}

/**
/**
 * Says a run's refusals once the hub has answered: the same toast turned to a fault when it took none, and its count
 * put right when it took some. Nothing is said for a run taken back meanwhile.
 */
function sayRefused(run: Run, id: string, said: (took: number, missed: number) => void): void {
  void Promise.all(run.took).then((ok) => {
    if (run.undone) return;
    const done = ok.filter(Boolean).length;
    if (done < ok.length) said(done, ok.length - done);
  });
}

/**
 * The settles said in one toast (Option C, #20442): a sweep, a selection, and single settles made while its toast is
 * still up all join it, each thread once, so one Undo all takes back the whole run. Said at once, ahead of the hub's
 * answer (OPT-1): a thread the hub refuses leaves the run again, and a run left with none turns its toast to a fault.
 * Once its toast is down (its time ran out, it was dismissed, Undo all was pressed), the next settle starts a run of its
 * own.
 */
interface SettleRun {
  id: string;
  items: SettledThread[];
  batch: boolean;
  /** Threads seen settled on this device: one seen settled and then not was restored another way (`stillSettled`). */
  seen: Set<string>;
  /** Each thread's answer: whether the hub took its settle. */
  sent: Map<string, Promise<boolean>>;
  /** Taken back (Undo all): its refusals are said no more. */
  undone: boolean;
}
let run: SettleRun | null = null;

/** A thread restored outside the toast leaves the run whose toast is up; the toast says what is left. */
function forgetSettled(thread: string): void {
  const r = run;
  if (!r || !r.items.some((t) => t.id === thread)) return;
  r.items = withoutThread(r.items, thread);
  if (isToastOpen(r.id)) sayRun(r);
}

/** The run a settle joins: the one whose toast is up, else a new one. */
function runNow(): SettleRun {
  if (run && isToastOpen(run.id)) return run;
  const id = `settle:many:${++runs}`;
  return (run = { id, items: [], batch: false, seen: new Set(), sent: new Map(), undone: false });
}

/**
 * Undo all: the run's threads still settled back, at once (OPT-1's `undoRun` rule): its refusals are said no more, and
 * only a thread the hub took and could not bring back is said as a fault.
 */
async function undoSettled(r: SettleRun, threads: SettledThread[], what: string): Promise<void> {
  r.undone = true;
  const undone = await Promise.all(threads.map((t) => took(restore(t.id))));
  const moved = await Promise.all(threads.map((t) => r.sent.get(t.id) ?? Promise.resolve(true)));
  const failed = threads.filter((_, i) => moved[i] && !undone[i]).length;
  if (!failed) return;
  const taken = moved.filter(Boolean).length;
  const text = notUndone(taken, failed, what);
  toast({ text, subtitle: t("shell.settle.again.list"), tone: "fault" });
}

/** Says the run's threads in its toast, in place: one thread, Undo; several, Undo all and Details. */
function sayRun(r: SettleRun): void {
  const plan = planSettleToast(r.items, r.batch);
  if (!plan) {
    dismissToast(r.id);
    if (run === r) run = null;
    return;
  }
  const one = r.items.length === 1 ? r.items[0]! : null;
  toast({
    id: r.id,
    text: plan.text,
    subtitle: plan.subtitle,
    actions: [
      {
        label: plan.undo,
        undo: true,
        align: "right",
        // Every thread still in the run when it is pressed, not when the toast was drawn.
        run: () => {
          if (run === r) run = null;
          const back = stillSettled(r.items, stateOf, r.seen);
          if (!back.length) return;
          return undoSettled(r, back, one ? t("shell.settle.still.settled", { title: settledTitle(one.title) }) : "");
        },
      },
    ],
    details: plan.rows
      ? {
          items: plan.rows.map((it) => ({
            label: it.title,
            actions: [
              { label: t("common.open"), primary: true, run: () => openThread(it.id, it.project, { under: null }) },
              { label: t("common.restore"), keepOpen: true, run: () => restoreOne(r, it) },
            ],
          })),
        }
      : undefined,
  });
}

/**
 * Its row gone from Details under the press, the focus stays in the drawer (#20442 Minor 7): on the next row's Restore
 * (the one before, at the end), else on the drawer's toggle or the toast's close. Never dropped to the page.
 */
function keepDetailsFocus(id: string, at: number): void {
  requestAnimationFrame(() => {
    const el = document.querySelector<HTMLElement>(`.u-toast-item[data-toast="${CSS.escape(id)}"]:not([data-leaving])`);
    const now = document.activeElement;
    if (!el || (now && now !== document.body && !el.contains(now))) return;
    const rows = [...el.querySelectorAll<HTMLElement>(".u-toast-det-row:not(.u-toast-det-more)")];
    const row = rows[Math.min(Math.max(at, 0), rows.length - 1)];
    const links = row ? [...row.querySelectorAll<HTMLElement>(".u-toast-det-link")] : [];
    const to = links.at(-1) ?? el.querySelector<HTMLElement>(".u-toast-det-toggle") ?? el.querySelector<HTMLElement>(".u-toast-x");
    to?.focus({ preventScroll: true });
  });
}

/** Details' Restore: that thread back alone, out of the run's Undo all; the last one restored takes the toast down. */
function restoreOne(r: SettleRun, it: SettledThread): void {
  const at = r.items.findIndex((x) => x.id === it.id);
  r.items = withoutThread(r.items, it.id);
  sayRun(r);
  keepDetailsFocus(r.id, at);
  void took(restore(it.id)).then((ok) => {
    if (!ok) toast({ text: t("shell.settle.not.restored", { title: it.title }), subtitle: t("shell.settle.again.settled"), tone: "fault" });
  });
}

/**
 * Threads just sent to be settled, joined at once to the run whose toast is up (or a new one) and said, ahead of the
 * hub's answer (OPT-1: the list has moved them already). Once it answers, those it refused leave the run: a run left
 * with none says the fault in its own toast; one with others left says it beside them. Nothing for a run taken back.
 */
function joinSaid(about: SettledThread[], sent: Promise<boolean>[]): void {
  if (!about.length) return;
  const r = runNow();
  about.forEach((t, i) => r.sent.set(t.id, sent[i]!));
  // A thread of the run restored some other way since is out of it before the new ones join.
  r.items = joinRun(stillSettled(r.items, stateOf, r.seen), about);
  r.batch = r.batch || r.items.length > 1;
  sayRun(r);
  void Promise.all(sent).then((ok) => {
    if (r.undone) return;
    const refused = about.filter((_, i) => !ok[i]);
    if (!refused.length) return;
    // A settle that did not hold is felt as well as said.
    hapticNotify("warning");
    for (const t of refused) r.items = withoutThread(r.items, t.id);
    const what = refused.length === 1 ? t("shell.settle.not.settled", { title: settledTitle(refused[0]!.title) }) : t("shell.settle.not.settledMany", { threads: threadsWord(refused.length) });
    if (!r.items.length) {
      if (run === r) run = null;
      return void toast({ id: r.id, text: what, subtitle: t("shell.settle.again"), tone: "fault", actions: [], details: undefined });
    }
    sayRun(r);
    toast({ id: `settle:missed:${++runs}`, text: what, subtitle: t("shell.settle.again"), tone: "fault" });
  });
}

/**
 * Settles a thread and says so at once, with Undo bringing it back: the list has moved it already (`@pill/sync`).
 * Settled while another settle's toast is up, it joins that toast (`Settled N threads`). A refusal takes it out of the
 * toast again, as a fault. `name`: its name as the row shows it.
 */
export function settleSaid(thread: string, name?: string): void {
  joinSaid([settledThread(thread, name)], [took(settle(thread))]);
  // The settle lands under the finger: a light tap as the row leaves.
  hapticDetent();
}

/** Settles several threads at once (a range, a sweep, a selection) and says so at once, with one Undo all for those. */
export function settleManySaid(threads: string[]): void {
  if (threads.length <= 1) return threads[0] ? settleSaid(threads[0]) : undefined;
  // Many settled at once (a sweep, a selection): felt as one outcome.
  hapticNotify("success");
  joinSaid(
    threads.map((t) => settledThread(t)),
    threads.map((t) => took(settle(t))),
  );
}

/**
 * Settle idle threads (the palette's): the hub settles every idle thread of the place (`project`, null for Home) at once
 * and says which (`threads.settle_idle`), so what is settled is the hub's judgement, never a stale copy's; never one of
 * `exclude` (the thread shown now, those with a draft). Said once it answers, as one settle run: `Settled “Title”` or
 * `Settled N threads`, with Undo (Undo all and Details with Open and Restore for several). None idle says so; a refusal
 * is said as a fault.
 */
export async function settleIdleSaid(project: string | null, exclude: readonly string[]): Promise<void> {
  const fault = (reason?: unknown) => {
    hapticNotify("warning");
    toast({ text: t("shell.settle.not.idle"), subtitle: plainWords(reason, t("shell.settle.again")), tone: "fault" });
  };
  let answer: Awaited<ReturnType<typeof send>["answer"]>;
  try {
    answer = await send("threads.settle_idle", { project, exclude: settleExclude(exclude) }).answer;
  } catch (e) {
    return fault(e);
  }
  if (!answer.ok) return fault(answer.reason);
  const hub = settledByHub(answer.output);
  if (!hub.threads.length) return void toast(t("shell.settle.noIdle"));
  hapticNotify("success");
  // Taken already: each joins the run as settled, its Undo a Restore. Named and placed by the hub where this device
  // holds no row of it (outside its working set).
  const about = settledFromHub(hub, project, (id) => the().row("thread", id) ?? undefined);
  joinSaid(
    about,
    about.map(() => Promise.resolve(true)),
  );
}

/**
 * Snoozes threads until `until` and says so at once, with Undo putting each back to the wake it had (none, or an
 * earlier snooze). One thread snoozed from a list offers Open thread too; from inside it, there is nowhere to go. A
 * refusal turns the same toast to a fault as the thread comes back.
 */
export function snoozeSaid(threads: string[], until: number, name?: string): void {
  if (threads.length === 0) return;
  const had = threads.map((id) => {
    const row = the().row("thread", id);
    return { id, until: snoozedUntil(row, Date.now()), project: str(row?.project) || null };
  });
  const id = had.length > 1 ? `snooze:many:${++runs}` : `snooze:${had[0]!.id}`;
  const run: Run = { threads: had.map((h) => h.id), took: had.map((h) => took(snooze(h.id, until))), undone: false };
  const back = (tid: string) => snooze(tid, had.find((h) => h.id === tid)?.until ?? null);
  const undo = { label: t("common.undo"), undo: true, run: () => undoRun(run, back, t("shell.settle.still.snoozed")) };
  const fault = () => {
    hapticNotify("warning");
    toast({ id, text: had.length > 1 ? t("shell.settle.not.snoozedMany", { n: String(had.length) }) : t("shell.settle.not.snoozed", { title: settledTitle(name || titleOf(had[0]!.id)) }), subtitle: t("shell.settle.again"), tone: "fault", actions: [] });
  };
  if (had.length > 1) {
    toast({ id, text: t("shell.settle.snoozed.many", { threads: threadsWord(had.length), time: wakeLabel(until) }), actions: [undo] });
    sayRefused(run, id, (done, missed) => {
      if (!done) return fault();
      toast({ id, text: t("shell.settle.snoozed.many", { threads: threadsWord(done), time: wakeLabel(until) }), subtitle: t("shell.settle.snoozed.missed", { threads: threadsWord(missed) }), actions: [undo] });
    });
    return;
  }
  const one = had[0]!;
  const at = place().screen;
  const inside = at.kind === "thread" && at.id === one.id;
  toast({
    id,
    foot: true,
    text: t("shell.settle.snoozed.until", { time: wakeLabel(until) }),
    subtitle: settledTitle(name || titleOf(one.id)),
    actions: [...(inside ? [] : [{ label: t("shell.settle.openThread"), phoneLabel: t("common.thread"), run: () => openThread(one.id, one.project, { under: null }) }]), undo],
  });
  sayRefused(run, id, fault);
}

/**
 * What letting a sweep go does, while it is under way (sweep.ts): `Settle 4 threads`, a count and nothing more, pinned
 * over the top of the list it sweeps, clear of the finger. A finger held on one row picks it (`Select 1 thread`). With a
 * mouse, Escape lets it go (its key beside). Takes no press, and is no live region: the toast says what was done.
 */
export function SweepPill(props: { sweep: Sweep }): JSX.Element {
  return (
    <Show when={props.sweep.pill()}>
      {(p) => (
        <Portal>
          <div class="swp-bar" aria-hidden="true" style={{ top: `${p().at.top}px`, left: `${p().at.left}px`, width: `${p().at.width}px` }}>
            <span class="swp-pill" data-touch={p().touch ? "" : undefined}>
              <Ic i="i-check" class="u-ic s" />
              {/* One run of words, a word's space between them; the pill's own gap is its icon's and its key's. */}
              <span>
                <span class="swp-v">{t("common.settle")}</span> <span class="swp-n num">{p().count}</span> <span class="swp-w">{p().count === 1 ? t("shell.settle.sweep.one") : t("shell.settle.sweep.many")}</span>
              </span>
              <Show when={!p().touch}>
                <kbd class="swp-k">Esc</kbd>
              </Show>
            </span>
          </div>
        </Portal>
      )}
    </Show>
  );
}

/** Threads picked in a list (⌘-click, Shift+click, a finger held on one): how many, and Settle, Snooze or Clear for them all. */
export function BulkBar(props: { ids: string[]; onClear: () => void }): JSX.Element {
  return (
    <Show when={props.ids.length > 0}>
      <div class="bulk-bar" role="region" aria-label={t("shell.settle.bulk")}>
        <span class="bulk-n num">{t("shell.settle.selected", { n: String(props.ids.length) })}</span>
        <span class="bulk-acts">
          <button
            type="button"
            class="ib"
            aria-label={t("shell.settle.settleSelectedN", { n: String(props.ids.length) })}
            title={t("shell.settle.settleSelected")}
            onClick={() => {
              settleManySaid([...props.ids]);
              props.onClear();
            }}
          >
            <Ic i="i-check" class="ic s" />
          </button>
          <SnoozeMenu threads={props.ids} until={null} label={t("shell.settle.snoozeSelectedN", { n: String(props.ids.length) })} onDone={props.onClear} />
          <button type="button" class="ib" aria-label={t("shell.settle.clear")} title={t("shell.settle.clearKey")} onClick={props.onClear}>
            <Ic i="i-x" class="ic s" />
          </button>
        </span>
      </div>
    </Show>
  );
}

/** Pinned threads stay at the top of their list, in their own order. */
export const pin = (thread: string, on: boolean) => send("thread.pin", { thread, on });

/**
 * Pins or unpins a thread and says so at once (a row swiped right, its long swipe or its Pin), with Undo putting it back
 * as it was: the list has moved it already (`@pill/sync`). A refusal turns the same toast to a fault, felt as well.
 */
export function pinSaidToast(thread: string, on: boolean, name?: string): void {
  const id = `pin:${thread}`;
  const what = settledTitle(name || titleOf(thread));
  const run: Run = { threads: [thread], took: [took(pin(thread, on))], undone: false };
  const undo = { label: t("common.undo"), undo: true, run: () => undoRun(run, (id) => pin(id, !on), on ? t("shell.settle.still.pinned") : t("shell.settle.still.unpinned")) };
  hapticDetent();
  toast({ id, text: on ? t("shell.settle.pinned") : t("shell.settle.unpinned"), subtitle: what, actions: [undo] });
  sayRefused(run, id, () => {
    hapticNotify("warning");
    toast({ id, text: on ? t("shell.settle.not.pinned", { title: what }) : t("shell.settle.not.unpinned", { title: what }), subtitle: t("shell.settle.again"), tone: "fault", actions: [] });
  });
}

/** Whether the last thing the person did was a key, not a press: the sheet gives the row its focus back after a key. */
let keyed = false;
if (typeof document !== "undefined") {
  document.addEventListener("keydown", () => (keyed = true), true);
  document.addEventListener("pointerdown", () => (keyed = false), true);
}

/** A thread being dragged in the sidebar: Settle shows its drop target while one is. */
const [dragging, setDragging] = createSignal<string | null>(null, { ownedWrite: true });
export { dragging, setDragging };

/** The drag's own type, so a drop of anything else (a file, a link) settles nothing. */
export const DRAG_TYPE = "application/x-pill-thread";

/**
 * A list of threads, split three ways: those in play (in the list's order), those snoozed
 * (the soonest to wake first) and those settled; and which are pinned. Those in play are split again for the sidebar:
 * the rest, those working (a turn runs now, not pinned) and, with Waiting on, those waiting in the background (`splitWaiting`).
 * `leave` names keys shown elsewhere.
 * A routine's run and a helper are never listed, nor in a project a task thread (`listedThread`).
 *
 * Grouped from a snapshot of each thread's state, turn, snooze, pin, stuck mark and what it waits on alone (`GROUPED_BY`), so a list
 * of ten thousand costs one subscription: the rows themselves are watched only where drawn. The snapshot (`picked`)
 * comes with the groups, for a list that splits the working ones again by what only it knows (drafts, a rename).
 */
export function useThreadGroups(spec: () => ListSpec | null, leave?: Accessor<Set<string>>) {
  const picks = usePicks(spec, [...GROUPED_BY, ...LISTED_BY]);
  // The Hive roles and the workspace's: a project thread in any other role is a task, not a discussion. Until both
  // are read, no project thread is left out for its role (the list does not flash empty).
  const hiveRoles = useListLoaded(() => ({ kind: "role", where: { project_role: "hive" } }));
  const workspaceRoles = useListLoaded(() => ({ kind: "role", where: { "scope.kind": "workspace" } }));
  const roles = createMemo((): ListedRoles | undefined => {
    const h = hiveRoles();
    const w = workspaceRoles();
    return h && w ? { hive: new Set(h), workspace: new Set(w) } : undefined;
  });
  const groups = createMemo(() => {
    const r = roles();
    // Grouped by the time it is now, at least: a snooze moved into the past brings its thread back at once, not on the
    // clock's next tick or wake.
    const { keys, picked } = picks();
    const pinned = new Set(keys.filter((k) => picked[k]?.pinned === true));
    const grouped = groupThreads(keys, picked, Math.max(wakeNow(), Date.now()), leave?.(), (t, k) => listedThread(t, r, k));
    const { rest, working } = splitWorking(grouped.active, picked);
    return { ...grouped, rest, working, pinned, picked };
  });
  // A snoozed thread is back in play the moment it wakes, not at the clock's next move.
  wakeAt(() => groups().snoozed[0]?.until);
  return groups;
}

/**
 * What the sidebar's groups are told apart by: `state` and `turn` tell a thread working (`runsNow`), `quiet.stuck_at`
 * one judged stuck, which stays in the list, and `holds_work`, `waits_on_helpers` and `helper_wait_indefinite` one
 * waiting in the background (`isWaiting`, the Waiting fold).
 */
export const GROUPED_BY = ["state", "turn", "snoozed_until", "pinned", "quiet.stuck_at", "holds_work", "waits_on_helpers", "helper_wait_indefinite"];

/**
 * Snooze's presets, with Unsnooze when it is snoozed: a menu on its own trigger (the header's
 * clock, a row's, or a bulk selection bar's).
 */
export function SnoozeMenu(props: {
  thread?: string;
  threads?: string[];
  until: number | null;
  class?: string;
  label?: string;
  /** The thread's name as its row shows it, for the toast that says it was snoozed. */
  name?: string;
  /** Its name under the icon, where it is a swiped row's action. */
  tile?: boolean;
  disabled?: boolean;
  onTriggerPointerDown?: (e: PointerEvent) => void;
  onDone?: () => void;
  /** Put to sleep (a time picked), never Unsnooze. */
  onSnoozed?: () => void;
  /** Opens it from elsewhere too (an open ask's S), the focus on its first time; `onOpen`: told as it opens and closes. */
  menu?: ReturnType<typeof createMenuController<string>>;
  onOpen?: (open: boolean) => void;
}): JSX.Element {
  const choices = createMemo(() => presets(now()));
  const targets = () => (props.threads && props.threads.length > 0 ? props.threads : props.thread ? [props.thread] : []);
  const name = () => (props.until ? t("shell.settle.snoozed.until", { time: wakeLabel(props.until) }) : (props.label ?? t("common.snooze")));
  const face = () => (
    <>
      <Ic i="i-clock" class="ic s" />
      <Show when={props.tile}>
        <span class="ral" aria-hidden="true">
          {t("common.snooze")}
        </span>
      </Show>
    </>
  );
  return (
    <Menu
      controller={props.menu}
      onOpenChange={(o: boolean) => props.onOpen?.(o)}
      onAction={(v: string) => {
        const ids = targets();
        if (v === "wake") {
          for (const id of ids) snooze(id, null);
        } else {
          const p = presets(Date.now()).find((c) => c.id === v);
          if (p) {
            snoozeSaid(ids, p.until, ids.length === 1 ? props.name : undefined);
            props.onSnoozed?.();
          }
        }
        props.onDone?.();
      }}
    >
      <MenuTrigger
        class={props.class ?? "ib"}
        disabled={props.disabled}
        aria-label={name()}
        title={props.until ? t("shell.settle.until", { time: wakeLabel(props.until) }) : t("common.snooze")}
        onPointerDown={(e: PointerEvent) => props.onTriggerPointerDown?.(e)}
      >
        {face()}
      </MenuTrigger>
      <MenuContent class="pop upop snz" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
        <Show when={props.until}>
          {(u) => (
            <MenuItem class="mi" value="wake">
              <span>{t("shell.settle.unsnooze")}</span>
              <span class="mt num">{wakeLabel(u())}</span>
            </MenuItem>
          )}
        </Show>
        <For each={choices()} keyed={(c) => c.id}>
          {(c, idx) => (
            <MenuItem class={props.until && idx() === 0 ? "mi sep" : "mi"} value={c().id}>
              <span>{c().label}</span>
              <span class="mt num">{wakeLabel(c().until)}</span>
            </MenuItem>
          )}
        </For>
      </MenuContent>
    </Menu>
  );
}

/** Don't auto settle (`thread.set_auto_settle`), or its undoing, said at once in a toast; a refusal says so in its place. */
export function setAutoSettleSaid(thread: string, autoSettle: boolean): void {
  const said = toast(autoSettle ? t("shell.settle.auto.on") : t("shell.settle.auto.off"));
  sendSaid("thread.set_auto_settle", { thread, auto_settle: autoSettle }, t("shell.settle.auto.refused"), said);
}

/**
 * A click as the list's Settle handlers read it (a selection's Shift, the row it came from by its target), for Settle
 * chosen in a row's menu: no keys held, from the row's own trigger, so the focus it held moves on as the row leaves.
 */
function clickFrom(from: HTMLElement | undefined): MouseEvent {
  const e = new MouseEvent("click");
  if (from) Object.defineProperty(e, "target", { value: from });
  return e;
}

/** Whether the workspace settles quiet threads (Settings, `auto_settle_after_ms`): Don't auto settle is offered only then. */
function useAutoSettleOn(): () => boolean {
  const m = useContext(ModelContext);
  return () => typeof m?.workspace()?.auto_settle_after_ms === "number";
}

/**
 * A thread's own actions where it is listed: on hover or focus a `···` (More) and, unsettled, Settle (✓) at the row's
 * end (a mouse's press on it drawn across rows sweeps them, sweep.ts). The menu holds Open in split pane (where it can),
 * Settle, Snooze, Pin (where its list keeps pins), Don't auto settle (while the workspace auto-settles, where its list
 * offers it), Rename, Select and Copy ID; Restore, Rename and Copy ID once settled, the `···` alone on the row. On a touch screen a swiped row (`swipeable`) shows two
 * pills instead, More (`···`) and Settle or Restore: More opens the row's sheet (`ThreadSheet`) with the rest, and the
 * row's title stays where it was, cut short at the pills (settle-touch.css).
 */
/** A thread a press can open beside the one on screen: two panes fit, a thread is on screen, and it is another. */
const splitHere = (id: string): boolean => canSplitPane() && !!primary() && primary()!.id !== id;
const openSplit = (id: string): boolean => openInSplitPane(id, str(the().row("thread", id)?.project) || null);

export function ThreadActions(props: {
  id: string;
  name: string;
  wake?: number | null;
  settled?: boolean;
  pinned?: boolean;
  /** Kept out of auto-settle (`no_auto_settle`), where its list offers Don't auto settle; left out where it does not (a routine's runs). */
  noAutoSettle?: boolean;
  snoozeTargets?: string[];
  onSnoozePointerDown?: (e: PointerEvent) => void;
  onSnoozeDone?: () => void;
  onSettlePointerDown?: (e: PointerEvent) => void;
  onSettleClick?: (e: MouseEvent) => void;
  /** Where the list renames in place (the column): Rename in the menu and the sheet. */
  onRename?: () => void;
  /** Where the list keeps a selection (the column, its folds, Home): Select in the menu and the sheet picks this row into it. */
  onSelect?: () => void;
  /** The thread's project, for Open in new window's route (none: Home's). */
  project?: string | null;
}): JSX.Element {
  const [sheet, setSheet] = createSignal(false, { ownedWrite: true });
  let ra: HTMLSpanElement | undefined;
  // Drawn once first opened, and kept: a list of a thousand rows mounts no dialog until one is asked for.
  const [made, setMade] = createSignal(false, { ownedWrite: true });
  const autoSettleOn = useAutoSettleOn();
  const offersNoAutoSettle = () => !props.settled && props.noAutoSettle !== undefined && autoSettleOn();
  return (
    <span class="ra sw-ta" ref={(el: HTMLSpanElement) => (ra = el)}>
      {/* The row's `···` on hover or focus: its menu (Open in split pane first, where it can). Never on a swiped row, whose
         tray has its own More. */}
      <RowMenu
        id={props.id}
        name={props.name}
        wake={props.wake ?? null}
        settled={!!props.settled}
        pinned={props.pinned}
        noAutoSettle={offersNoAutoSettle() ? !!props.noAutoSettle : undefined}
        snoozeTargets={props.snoozeTargets}
        onPointerDown={(e) => props.onSnoozePointerDown?.(e)}
        onSnoozeDone={() => props.onSnoozeDone?.()}
        onSettle={(from) => (props.onSettleClick ? props.onSettleClick(clickFrom(from)) : settleSaid(props.id, props.name))}
        onRename={props.onRename}
        onSelect={props.settled ? undefined : props.onSelect}
      />
      {/* A swiped row's More: the rest of the row's actions, in a sheet. Never drawn but on a swiped row. */}
      <button
        type="button"
        class="ib sw-more"
        aria-label={t("shell.settle.moreFor", { name: props.name })}
        title={t("common.more")}
        aria-haspopup="dialog"
        aria-expanded={sheet() ? "true" : "false"}
        onClick={(e) => {
          e.stopPropagation();
          setMade(true);
          setSheet(true);
        }}
      >
        <Ic i="i-more" class="ic s" />
      </button>
      {/* The row's main action: Settle beside the `···` on hover or focus (a mouse's press drawn across rows sweeps them,
         sweep.ts), and a swiped row's beside More. Restore is a swiped row's alone (settle-touch.css): a settled row shows
         its `···`, Restore first in it. */}
      <Show
        when={!props.settled}
        fallback={
          <button type="button" class="ib rst" aria-label={t("shell.settle.restoreNamed", { name: props.name })} title={t("common.restore")} onClick={() => restore(props.id)}>
            <Ic i="i-undo" class="ic s" />
            <span class="ral" aria-hidden="true">
              {t("common.restore")}
            </span>
          </button>
        }
      >
        <button
          type="button"
          class="ib stl"
          aria-label={t("shell.settle.settleNamed", { name: props.name })}
          title={t("common.settle")}
          onPointerDown={(e) => {
            // Never the start of the row's own drag (a mouse's drag here sweeps instead), as the `···`'s press.
            holdDrag(e);
            props.onSettlePointerDown?.(e);
          }}
          onClick={(e) => {
            e.stopPropagation();
            if (props.onSettleClick) props.onSettleClick(e);
            else settleSaid(props.id, props.name);
          }}
        >
          <Ic i="i-check" class="ic s" />
          <span class="ral" aria-hidden="true">
            {t("common.settle")}
          </span>
        </button>
      </Show>
      {/* On the page's body, not in the row: the row clips what it holds, and its tray moves under a finger. */}
      <Show when={made()}>
        <Portal>
          <ThreadSheet
            open={sheet()}
            id={props.id}
            name={props.name}
            wake={props.wake ?? null}
            settled={!!props.settled}
            pinned={props.pinned}
            noAutoSettle={offersNoAutoSettle() ? !!props.noAutoSettle : undefined}
            project={props.project ?? null}
            onRename={props.onRename}
            onSelect={
              props.settled || !props.onSelect
                ? undefined
                : () => {
                    props.onSelect!();
                    // A finger's Select: the focus the sheet gave back to More stays out of the row's actions, so its
                    // selection ring runs the row's whole width, as the bar does (#20442 Review 2 Minor 1).
                    if (keyed) return;
                    requestAnimationFrame(() =>
                      requestAnimationFrame(() => {
                        const at = document.activeElement;
                        if (at instanceof HTMLElement && ra?.contains(at)) at.blur();
                      }),
                    );
                  }
            }
            onClose={(focusRow = true) => {
              setSheet(false);
              closeSwiped();
              // Shut by a key (Escape, or a choice made with the keyboard), the focus goes back to the row itself, not to
              // More, which the closed row stops drawing: two frames on, past the kit's own return to what opened it. By a
              // finger it is left where the kit leaves it: a focused row would keep its time hidden (`:focus-within`,
              // sidebar-ux.css) on a touch screen that never blurs on a tap. Never taken back from somewhere the person
              // has gone since (a field on the next screen): only from the page, More or the sheet. Rename takes the focus
              // to its own field.
              if (focusRow && keyed) {
                const face = ra?.parentElement?.querySelector<HTMLElement>(":scope>:is(.row,.ar,.rtr,.htr)");
                const more = ra?.querySelector<HTMLElement>(".sw-more");
                requestAnimationFrame(() =>
                  requestAnimationFrame(() => {
                    const at = document.activeElement;
                    const ours = !at || at === document.body || at === more || !!at.closest?.(".sw-sheet");
                    if (ours && face?.isConnected) face.focus({ preventScroll: true });
                  }),
                );
              }
            }}
          />
        </Portal>
      </Show>
    </span>
  );
}

/**
 * A row's `···` menu (hover, focus, or open): Open in split pane (where two panes fit and another thread is on screen),
 * Settle, Snooze's presets in a submenu (Unsnooze first when snoozed), Pin
 * or Unpin, Don't auto settle, then Rename, Select and Copy ID; once settled, Restore, Rename and Copy ID. A press on the
 * trigger never opens the row nor starts its drag (`holdDrag`, as Copy ID's).
 */
function RowMenu(props: {
  id: string;
  name: string;
  wake: number | null;
  settled: boolean;
  pinned?: boolean;
  /** Left out: Don't auto settle is not offered (auto-settle off, settled, or a list that never auto-settles). */
  noAutoSettle?: boolean;
  snoozeTargets?: string[];
  onPointerDown?: (e: PointerEvent) => void;
  onSnoozeDone?: () => void;
  /** Settle, chosen: `from` is the trigger, in the row being settled. */
  onSettle: (from: HTMLElement | undefined) => void;
  onRename?: () => void;
  onSelect?: () => void;
}): JSX.Element {
  let trigger: HTMLElement | undefined;
  const targets = () => (props.snoozeTargets && props.snoozeTargets.length > 0 ? props.snoozeTargets : [props.id]);
  return (
    <Menu
      onAction={(v) => {
        if (v === "split") openSplit(props.id);
        else if (v === "settle") props.onSettle(trigger);
        else if (v === "restore") restore(props.id);
        else if (v === "pin") pin(props.id, !props.pinned);
        else if (v === "rename") requestAnimationFrame(() => requestAnimationFrame(() => props.onRename?.()));
        else if (v === "select") props.onSelect?.();
        else if (v === "copy") void copyEntityId("thread", props.id);
        else if (v === "wake") {
          for (const id of targets()) snooze(id, null);
          props.onSnoozeDone?.();
        } else if (v.startsWith("snooze:")) {
          const ids = targets();
          const p = presets(Date.now()).find((c) => `snooze:${c.id}` === v);
          if (p) snoozeSaid(ids, p.until, ids.length === 1 ? props.name : undefined);
          props.onSnoozeDone?.();
        }
      }}
    >
      <MenuTrigger
        class="ib row-more"
        ref={(el: HTMLElement) => (trigger = el)}
        aria-label={t("shell.settle.moreFor", { name: props.name })}
        title={t("common.more")}
        onPointerDown={(e: PointerEvent) => {
          holdDrag(e);
          props.onPointerDown?.(e);
        }}
        onClick={(e: MouseEvent) => e.stopPropagation()}
      >
        <Ic i="i-more" class="ic s" />
      </MenuTrigger>
      <MenuContent class="pop upop rmn" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
        <Show
          when={!props.settled}
          fallback={
            <MenuItem class="mi" value="restore">
              {t("common.restore")}
            </MenuItem>
          }
        >
          {/* Beside the thread on screen (Wave N12): first, where two panes fit and another thread is on screen. */}
          <Show when={splitHere(props.id)}>
            <MenuItem class="mi" value="split">
              {t("shell.settle.openSplit")}
            </MenuItem>
          </Show>
          <MenuItem class="mi" value="settle">
            {t("common.settle")}
          </MenuItem>
          <MenuSub>
            <MenuSubTrigger class="mi rmn-sub">
              <span>{t("common.snooze")}</span>
              <Show when={props.wake}>{(w) => <span class="mt num">{wakeLabel(w())}</span>}</Show>
              <Ic i="i-chev" class="ic s" />
            </MenuSubTrigger>
            <MenuSubContent class="pop upop snz" sideOffset={2} collisionPadding={8}>
              <Show when={props.wake}>
                {(w) => (
                  <MenuItem class="mi" value="wake">
                    <span>{t("shell.settle.unsnooze")}</span>
                    <span class="mt num">{wakeLabel(w())}</span>
                  </MenuItem>
                )}
              </Show>
              {/* Read only while the submenu is drawn, each with the time it wakes at; taken again at the press ("1 hour" from then). */}
              <For each={presets(now())} keyed={(c) => c.id}>
                {(c, idx) => (
                  <MenuItem class={props.wake && idx() === 0 ? "mi sep" : "mi"} value={`snooze:${c().id}`}>
                    <span>{c().label}</span>
                    <span class="mt num">{wakeLabel(c().until)}</span>
                  </MenuItem>
                )}
              </For>
            </MenuSubContent>
          </MenuSub>
          {/* Pin where a list keeps pins (the column, Home): a list that does not (a routine's runs) passes none. */}
          <Show when={props.pinned !== undefined}>
            <MenuItem class="mi" value="pin">
              {props.pinned ? t("common.unpin") : t("common.pin")}
            </MenuItem>
          </Show>
          <Show when={props.noAutoSettle !== undefined}>
            {/* A tick when it is kept out; toggled, a toast says which way. */}
            <MenuCheckboxItem class="mi chk" value="no-auto-settle" closeOnSelect checked={!!props.noAutoSettle} onCheckedChange={(on: boolean) => setAutoSettleSaid(props.id, !on)}>
              <span>{t("shell.settle.auto.keep")}</span>
              <MenuItemIndicator class="mt chk-i">
                <Ic i="i-check" class="ic s" />
              </MenuItemIndicator>
            </MenuCheckboxItem>
          </Show>
        </Show>
        <Show when={!!props.onRename}>
          <MenuItem class="mi sep" value="rename">
            {t("common.rename")}
          </MenuItem>
        </Show>
        <Show when={!!props.onSelect}>
          <MenuItem class={props.onRename ? "mi" : "mi sep"} value="select">
            {t("shell.settle.select")}
          </MenuItem>
        </Show>
        <MenuItem class={props.onRename || props.onSelect ? "mi" : "mi sep"} value="copy">
          {t("common.copyId")}
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}

/**
 * A swiped row's sheet (More, `···`): Pin or Unpin, Don't auto settle (while the workspace auto-settles), Snooze's presets inline (Unsnooze first when it is snoozed), Rename
 * where the list renames, and Copy ID. A choice closes the sheet and the swiped row with it; so does any way out
 * (Close, the scrim, Escape).
 */
function ThreadSheet(props: {
  open: boolean;
  id: string;
  name: string;
  wake: number | null;
  settled: boolean;
  pinned?: boolean;
  /** Left out: Don't auto settle is not offered (auto-settle off, settled, or a list that never auto-settles). */
  noAutoSettle?: boolean;
  project?: string | null;
  onRename?: () => void;
  /** Picks the row into its list's selection (a finger's way into the bulk bar, #20442 `reorder_on_hold`). */
  onSelect?: () => void;
  /** `focusRow`: false when Rename takes the focus to its own field. */
  onClose: (focusRow?: boolean) => void;
}): JSX.Element {
  const choices = createMemo(() => (props.open ? presets(now()) : []));
  const act = (run: () => void, focusRow = true) => () => {
    props.onClose(focusRow);
    run();
  };
  return (
    <Sheet
      open={props.open}
      onClose={() => props.onClose()}
      class="sw-sheet"
      label={t("shell.settle.actionsFor", { name: props.name })}
      initialFocus=".sw-sheet .u-menu-i"
      title={
        <span class="sws-h">
          <span class="sws-t">{props.name}</span>
          <Show when={props.wake}>
            {(w) => (
              <span class="sws-c num">
                <Ic i="i-clock" class="u-ic" />
                <span class="u-sr">{t("shell.settle.snoozed.sr")}</span>
                {wakeLabel(w(), now())}
              </span>
            )}
          </Show>
        </span>
      }
    >
      <div class="u-menu-rows sws-l">
        <Show when={!props.settled && splitHere(props.id)}>
          <button type="button" class="u-menu-i sws-split" onClick={act(() => openSplit(props.id))}>
            <Ic i="i-beside" class="u-ic" />
            <span class="u-menu-l">{t("shell.settle.openSplit")}</span>
          </button>
          <hr class="u-menu-r" />
        </Show>
        <Show when={!props.settled && (props.pinned !== undefined || props.noAutoSettle !== undefined)}>
          <Show when={props.pinned !== undefined}>
            <button type="button" class="u-menu-i sws-pin" onClick={act(() => pin(props.id, !props.pinned))}>
              <Ic i="i-pin" class="u-ic" />
              <span class="u-menu-l">{props.pinned ? t("common.unpin") : t("common.pin")}</span>
            </button>
          </Show>
          <Show when={props.noAutoSettle !== undefined}>
            <button
              type="button"
              aria-pressed={props.noAutoSettle ? "true" : "false"}
              class="u-menu-i sws-nas"
              onClick={act(() => setAutoSettleSaid(props.id, !!props.noAutoSettle))}
            >
              <Ic i="i-pause" class="u-ic" />
              <span class="u-menu-l">{t("shell.settle.auto.keep")}</span>
              <Show when={props.noAutoSettle}>
                <Ic i="i-check" class="u-ic sws-on" />
              </Show>
            </button>
          </Show>
          <hr class="u-menu-r" />
        </Show>
        <Show when={!props.settled}>
          <p class="u-menu-g sws-g" id={`sws-g-${props.id}`}>
            {t("common.snooze")}
          </p>
          <div role="group" aria-labelledby={`sws-g-${props.id}`} class="u-menu-rows">
            <Show when={props.wake}>
              {(w) => (
                <button type="button" class="u-menu-i sws-wake" onClick={act(() => snooze(props.id, null))}>
                  <Ic i="i-clock" class="u-ic" />
                  <span class="u-menu-l">{t("shell.settle.unsnooze")}</span>
                  <span class="u-menu-h num">{wakeLabel(w(), now())}</span>
                </button>
              )}
            </Show>
            <For each={choices()} keyed={(c) => c.id}>
              {(c) => (
                <button
                  type="button"
                  class="u-menu-i sws-snz"
                  data-preset={c().id}
                  onClick={act(() => {
                    // When the press lands, not when the sheet opened: "1 hour" is an hour from now.
                    const p = presets(Date.now()).find((x) => x.id === c().id);
                    // Said as Snooze's menu says it (`snoozeSaid`): a toast with Undo. Unsnooze above stays a plain wake.
                    if (p) snoozeSaid([props.id], p.until, props.name);
                  })}
                >
                  <Ic i="i-clock" class="u-ic" />
                  <span class="u-menu-l">{c().label}</span>
                  <span class="u-menu-h num">{wakeLabel(c().until, now())}</span>
                </button>
              )}
            </For>
          </div>
          <hr class="u-menu-r" />
        </Show>
        <Show when={!!props.onSelect}>
          {/* A finger's way into the bulk bar: a held row lifts to rearrange (#26877), so selecting is here. */}
          <button type="button" class="u-menu-i sws-sel" onClick={act(() => props.onSelect?.())}>
            <Ic i="i-list" class="u-ic" />
            <span class="u-menu-l">{t("shell.settle.select")}</span>
          </button>
        </Show>
        <Show when={!!props.onRename}>
          {/* Two frames on: the sheet has closed and given the focus back by then, so the rename field keeps it. */}
          <button type="button" class="u-menu-i sws-rn" onClick={act(() => requestAnimationFrame(() => requestAnimationFrame(() => props.onRename?.())), false)}>
            <Ic i="i-edit" class="u-ic" />
            <span class="u-menu-l">{t("common.rename")}</span>
          </button>
        </Show>
        {/* Its own window (Wave N3): a tablet's or a desktop's sheet; never a phone's. */}
        <Show when={canOpenNewWindow()}>
          <button type="button" class="u-menu-i sws-pop" onClick={act(() => void openInNewWindow(threadPopoutTarget(props.id, props.project ?? null, props.name)))}>
            <Ic i="i-open" class="u-ic" />
            <span class="u-menu-l">{t("shell.settle.openWindow")}</span>
          </button>
        </Show>
        <button type="button" class="u-menu-i sws-cp" onClick={act(() => void copyEntityId("thread", props.id))}>
          <Ic i="i-copy" class="u-ic" />
          <span class="u-menu-l">{t("common.copyId")}</span>
        </button>
      </div>
    </Sheet>
  );
}
