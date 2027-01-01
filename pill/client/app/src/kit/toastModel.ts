// The toasts' state (K4; ruling 35), with no page: a stack, newest first, each with what it says, whether it is up,
// and the actions it offers while it is. Words alone stay `TOAST_MS`; with an action, `TOAST_ACTION_MS`; `duration: 0`
// (and a loading toast) stays until it is taken down. A pointer over the stack, the focus in it, a drag or an open
// Details holds every toast's time, kept to the millisecond, until they leave. Once a toast is down its actions are
// gone: nothing that cannot be seen can be pressed or heard (Review 1, P1-1). A toast shown again by its `id` changes
// in place. `Toast.tsx` draws it; test/kit-toast.test.mjs drives it with its own clock.

import type { StreamProgress } from "../files/progress";
import { TOAST_ACTION_MS, TOAST_MS } from "./say";

export type ToastTone = "neutral" | "ok" | "fault";

export interface ToastAction {
  label: string;
  run: () => void | Promise<void>;
  /** The card's one main action: drawn filled. */
  primary?: boolean;
  /** A key hint drawn beside the label (`⌘Z`). */
  kbd?: string;
  /** Pressed, the toast stays (an Undo whose result replaces it, a Reload). */
  keepOpen?: boolean;
  disabled?: boolean;
  /** Option C: a muted text button (transparent, the second colour), for a secondary link such as View. */
  quiet?: boolean;
  /** Where it stands in the footer: `"right"` pushes it (and what follows) to the far right. */
  align?: "left" | "right";
  /** The action ⌘Z / Ctrl+Z presses: drawn with its key hint on the desktop, pushed right unless `align` says. */
  undo?: boolean;
  /** A shorter label on the phone when the footer is crowded (three items or more): `Thread` for `Open thread`. */
  phoneLabel?: string;
}

/**
 * A row of a batch's Details: what it was about, and where to go (each link closes the toast, then runs). A link marked
 * `keepOpen` acts on its row in place (a settled thread's Restore): the toast stays, and its caller changes it.
 */
export interface ToastDetailItem {
  label: string;
  actions: Array<{ label: string; primary?: boolean; keepOpen?: boolean; run: () => void }>;
}

export interface ToastDetails {
  summary?: string;
  code?: string;
  items?: ToastDetailItem[];
}

/** A multi-part ask's progress: how many parts are answered of how many. */
export interface ToastRing {
  done: number;
  total: number;
}

/** One part of a multi-part ask, in the toast's checklist. */
export interface ToastPart {
  label: string;
  done: boolean;
}

/** At most this many parts are listed; the rest are counted ("and N more"). */
export const PARTS_SHOWN = 4;

export interface ToastOptions {
  /** A stable id: shown again, the toast changes in place, never a second one. */
  id?: string;
  /** What happened, in a line or two. */
  text: string;
  subtitle?: string;
  tone?: ToastTone;
  /** A sprite icon (`i-check`, `i-copy`, `i-undo`, `i-fault`, `i-dl`). */
  icon?: string;
  /** A spinner in the icon's place; stays until changed or taken down. */
  loading?: boolean;
  /**
   * A bar in the card's body (never a timer): 0 to 100, or a file's bytes as they come in, which say how many of how many
   * (`4.2 MB / 13 MB`; `total` null while its size is not known).
   */
  progress?: number | StreamProgress;
  /** A multi-part ask's progress, drawn as an arc in the icon's place with `done/total` beside the title (never a timer). */
  ring?: ToastRing;
  /** A multi-part ask's parts, listed under the title: a tick for each answered, an open circle for each still asked. */
  parts?: ToastPart[];
  /** How long it stays, in ms; 0 stays until it is taken down. */
  duration?: number;
  action?: ToastAction;
  actions?: ToastAction[];
  details?: ToastDetails;
  openDetails?: boolean;
  /** The member took it down (×, a swipe, Escape, Clear all): never when the app takes it down or an action does. */
  onDismiss?: () => void;
  /** ⌘Z / Ctrl+Z presses its `undo` action (else its first) while it is up and the keys are not in a field. An action
   *  marked `undo` asks for the shortcut by itself. */
  undoShortcut?: boolean;
  /** `data-*` on the card (`{ update: "ready" }` → `data-update="ready"`). */
  data?: Record<string, string>;
  /** Its first action takes the focus once drawn. */
  focusAction?: boolean;
  /** What a screen reader is told in place of `text`: for a toast whose subtitle is news too (a ping's own words). */
  heard?: string;
  /** Not a live region: its caller says it already (`[data-announcer]`). */
  silent?: boolean;
  /** About an answer: one line at the open ask's foot while one is on screen, never over its head (`toastFoot.ts`). */
  foot?: boolean;
}

export interface ToastItem {
  id: string;
  /** This toast's own key on the page: one shown again with the id of one still leaving is a new card. */
  key: string;
  text: string;
  subtitle?: string;
  tone: ToastTone;
  icon?: string;
  loading: boolean;
  progress?: number | StreamProgress;
  ring?: ToastRing;
  parts?: ToastPart[];
  duration: number;
  actions: ToastAction[];
  details?: ToastDetails;
  onDismiss?: () => void;
  undoShortcut: boolean;
  data?: Record<string, string>;
  focusAction: boolean;
  silent: boolean;
  foot: boolean;
  /** Up: drawn, said, and its actions live. Down, it is leaving and is gone after `exitMs`. */
  on: boolean;
  /** Its Details drawer is open. */
  open: boolean;
  /** Counts the changes in place, so a card that morphs can show it. */
  n: number;
}

export interface Clock {
  set: (fn: () => void, ms: number) => unknown;
  clear: (t: unknown) => void;
  /** Now, in ms: what is left of a held toast's time is counted from it. */
  now?: () => number;
}

/** What holds every toast's time: the pointer over the stack, the focus in it, a drag, a menu it stepped aside for. */
export type HoldReason = "hover" | "focus" | "drag" | "yield";

/** A box on the screen, as `getBoundingClientRect` gives it. */
export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/**
 * Whether any card's box and any menu's box share some of the screen, or stand nearer than `clear` px: a box with no
 * area (a card not drawn yet, a menu not placed yet) meets nothing, and two boxes exactly `clear` apart do not meet.
 */
export function boxesMeet(cards: readonly Box[], menus: readonly Box[], clear = 0): boolean {
  const drawn = (b: Box) => b.right > b.left && b.bottom > b.top;
  return cards.some((c) => drawn(c) && menus.some((m) => drawn(m) && c.left < m.right + clear && m.left < c.right + clear && c.top < m.bottom + clear && m.top < c.bottom + clear));
}

/** The least time a held toast keeps, so one let go of never vanishes under the pointer leaving it. */
export const MIN_LEFT_MS = 250;
/** How long a toast taken down takes to leave. */
export const EXIT_MS = 220;

/** The actions a toast offers now: only while it is up. */
export const liveActions = (t: ToastItem | null | undefined): ToastAction[] => (t?.on ? t.actions : []);

/** A bar's place kept whole: a percent from 0 to 100, or bytes as given. */
export function progressOf(p: number | StreamProgress | undefined): number | StreamProgress | undefined {
  if (typeof p === "number") return Math.max(0, Math.min(100, p));
  return p && typeof p === "object" ? { loaded: Math.max(0, p.loaded), total: p.total } : undefined;
}

/** A ring kept whole: counts at least 0, done never past total. */
export function ringOf(r: ToastRing | undefined): ToastRing | undefined {
  if (!r || !Number.isFinite(r.total) || r.total <= 0) return undefined;
  const total = Math.round(r.total);
  return { total, done: Math.max(0, Math.min(total, Math.round(Number.isFinite(r.done) ? r.done : 0))) };
}

/** The index of the action ⌘Z presses: the one marked `undo`, else the first. */
export const undoIndex = (actions: readonly ToastAction[]): number => Math.max(0, actions.findIndex((a) => a.undo));

/** Where an action stands in the footer: as it says, else an Undo at the right (unless Details holds the right). */
export const alignOf = (a: ToastAction, hasDetails: boolean): "left" | "right" => a.align ?? (a.undo && !hasDetails ? "right" : "left");

/**
 * The parts listed (at most `PARTS_SHOWN`) and how many more there are. Four or fewer keep their order; past four, the
 * parts still asked come first (each group in its order), so what is left to answer is never what "and N more" hides.
 */
export function partsShown(parts: readonly ToastPart[] | undefined): { shown: ToastPart[]; more: number } {
  const all = parts ?? [];
  const order = all.length > PARTS_SHOWN ? [...all.filter((p) => !p.done), ...all.filter((p) => p.done)] : [...all];
  return { shown: order.slice(0, PARTS_SHOWN), more: Math.max(0, all.length - PARTS_SHOWN) };
}

/** At most this many rows of a batch's Details are listed; the rest are counted ("and N more"). */
export const DETAILS_SHOWN = 5;

/** The Details rows listed (at most `DETAILS_SHOWN`), in order, and how many more there are. */
export function detailsShown<T>(items: readonly T[] | undefined): { shown: T[]; more: number } {
  const all = items ?? [];
  return { shown: all.slice(0, DETAILS_SHOWN), more: Math.max(0, all.length - DETAILS_SHOWN) };
}

/** How long a toast stays when its caller does not say. */
export function durationOf(o: Pick<ToastOptions, "duration" | "loading" | "action" | "actions">): number {
  if (typeof o.duration === "number" && Number.isFinite(o.duration)) return Math.max(0, o.duration);
  if (o.loading) return 0;
  return o.action || o.actions?.length ? TOAST_ACTION_MS : TOAST_MS;
}

const realClock: Clock = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
  now: () => Date.now(),
};

interface Live {
  item: ToastItem;
  opts: ToastOptions;
  timer?: unknown;
  /** What is left of its time, in ms. */
  left: number;
  /** When its timer last started. */
  from: number;
  /** The timer that takes it off the page once it has left. */
  prune?: unknown;
}

export function createToastModel(
  onChange: (items: readonly ToastItem[]) => void,
  clock: Clock = realClock,
  { exitMs = EXIT_MS }: { exitMs?: number | (() => number) } = {},
) {
  let all: Live[] = [];
  let seq = 0;
  let morphs = 0;
  let keys = 0;
  const holds = new Set<HoldReason>();
  const now = () => (clock.now ? clock.now() : Date.now());
  const exit = () => Math.max(0, typeof exitMs === "function" ? exitMs() : exitMs);
  const emit = () => onChange(all.map((l) => l.item));
  const find = (id: string) => all.find((l) => l.item.id === id && l.item.on);
  const paused = () => holds.size > 0 || all.some((l) => l.item.on && l.item.open);

  const stop = (l: Live) => {
    if (l.timer === undefined) return;
    clock.clear(l.timer);
    l.timer = undefined;
    l.left = Math.max(MIN_LEFT_MS, l.left - (now() - l.from));
  };
  const run = (l: Live) => {
    if (!l.item.on || l.item.duration <= 0 || l.timer !== undefined || paused()) return;
    l.from = now();
    l.timer = clock.set(() => {
      l.timer = undefined;
      take(l, false);
    }, l.left);
  };
  /** Holds or lets go every toast's time, as the stack is held or not. */
  const settle = () => {
    for (const l of all) {
      if (paused()) stop(l);
      else run(l);
    }
  };

  const itemOf = (o: ToastOptions, id: string, open: boolean, key: string): ToastItem => {
    const actions = [...(o.actions ?? (o.action ? [o.action] : []))];
    return {
      id,
      key,
      text: o.text,
      subtitle: o.subtitle,
      tone: o.tone ?? "neutral",
      icon: o.icon,
      loading: !!o.loading,
      progress: progressOf(o.progress),
      ring: ringOf(o.ring),
      parts: o.parts?.length ? o.parts.map((p) => ({ label: p.label, done: !!p.done })) : undefined,
      duration: durationOf(o),
      actions,
      details: o.details,
      onDismiss: o.onDismiss,
      undoShortcut: !!o.undoShortcut || actions.some((a) => a.undo),
      data: o.data,
      focusAction: !!o.focusAction,
      silent: !!o.silent,
      foot: !!o.foot,
      on: true,
      open,
      n: ++morphs,
    };
  };

  /** Takes a toast down: its actions go at once, and it leaves the page after its exit. */
  function take(l: Live, byMember: boolean): void {
    if (!l.item.on) return;
    if (l.timer !== undefined) clock.clear(l.timer);
    l.timer = undefined;
    l.item = { ...l.item, on: false, open: false };
    const gone = () => {
      all = all.filter((x) => x !== l);
      emit();
    };
    // The last one down: nothing is left under the pointer or the focus to hold the next toast's time.
    if (!all.some((x) => x.item.on && x !== l)) holds.clear();
    const ms = exit();
    if (ms > 0) l.prune = clock.set(gone, ms);
    else all = all.filter((x) => x !== l);
    settle();
    emit();
    if (byMember) l.item.onDismiss?.();
  }

  /** Changes a live toast in place: new words, actions and time, counted again from now. */
  function morph(l: Live, o: ToastOptions): string {
    if (l.timer !== undefined) clock.clear(l.timer);
    l.timer = undefined;
    l.opts = o;
    // A drawer stays open only while there is still one to show (Review 1, P2-4a): never a held stack with nothing open.
    l.item = itemOf(o, l.item.id, !!o.details && (o.openDetails ?? l.item.open), l.item.key);
    l.left = l.item.duration;
    settle();
    emit();
    return l.item.id;
  }

  /** Shows a toast on top of the stack; one with the id of a live toast changes that one in place. */
  function show(o: ToastOptions): string {
    const id = o.id ?? `t${++seq}`;
    const was = find(id);
    if (was) return morph(was, o);
    // Open only with a drawer to show: `openDetails` alone would hold the stack with nothing open (Review 2, N1).
    const item = itemOf(o, id, !!o.details && !!o.openDetails, `k${++keys}`);
    const l: Live = { item, opts: o, left: item.duration, from: now() };
    all = [l, ...all];
    settle();
    emit();
    return id;
  }

  /** An action pressed. A toast that is down runs nothing; one not `keepOpen` is taken down first, so a second press finds nothing. */
  function press(id: string, index = 0): void {
    const l = find(id);
    const a = liveActions(l?.item)[index];
    if (!l || !a || a.disabled) return;
    if (!a.keepOpen) take(l, false);
    void a.run();
  }

  /** A link in a batch's Details: the toast is taken down first (it is a jump), then it runs; one `keepOpen` leaves it up. */
  function pressDetail(id: string, row: number, index: number): void {
    const l = find(id);
    const a = l?.item.details?.items?.[row]?.actions[index];
    if (!l || !a) return;
    if (!a.keepOpen) take(l, false);
    a.run();
  }

  return {
    items: (): readonly ToastItem[] => all.map((l) => l.item),
    /** Whether a toast with this id is up. */
    isOpen: (id: string) => !!find(id),
    /** Whether the stack's time is held. */
    paused,
    show,
    /** Changes a live toast with what is given, the rest kept; none up with that id and words given: shows it. */
    update(id: string, patch: Partial<ToastOptions>): string | undefined {
      const l = find(id);
      if (!l) return patch.text !== undefined ? show({ ...(patch as ToastOptions), id }) : undefined;
      // Only the bar moved: the same card, its time untouched.
      const changed = Object.keys(patch);
      if (changed.length && changed.every((k) => k === "progress" || k === "subtitle")) {
        l.item = { ...l.item, ...(patch.subtitle !== undefined ? { subtitle: patch.subtitle } : {}), ...(patch.progress !== undefined ? { progress: progressOf(patch.progress) } : {}) };
        emit();
        return id;
      }
      const merged: ToastOptions = { ...l.opts, ...patch, id };
      // A new state counts its own time: a duration the last state named holds only if this patch names none and
      // keeps what it was for (loading, actions).
      if (!("duration" in patch) && ("loading" in patch || "action" in patch || "actions" in patch)) delete merged.duration;
      // One way of naming the actions wins: a new `action` replaces the last `actions`, and the other way round (M2).
      if ("action" in patch && !("actions" in patch)) delete merged.actions;
      if ("actions" in patch && !("action" in patch)) delete merged.action;
      return morph(l, merged);
    },
    /**
     * Takes a toast down. `id` left out: the newest up. `byMember`: the member did (×, a swipe, Escape), so its
     * `onDismiss` runs.
     */
    dismiss(id?: string, byMember = false): void {
      const l = id === undefined ? all.find((x) => x.item.on) : find(id);
      if (l) take(l, byMember);
    },
    /** Takes every toast down, or each one `which` says: Clear all (`byMember`), or the app. */
    dismissAll(byMember = false, which: (t: ToastItem) => boolean = () => true): void {
      for (const l of all.filter((x) => which(x.item))) take(l, byMember);
    },
    /** Escape: the newest toast that is up and goes by itself is taken down. Says whether one was. */
    escape(): boolean {
      const l = all.find((x) => x.item.on && x.item.duration > 0);
      if (!l) return false;
      take(l, true);
      return true;
    },
    hold(why: HoldReason): void {
      holds.add(why);
      settle();
    },
    release(why: HoldReason): void {
      if (!holds.delete(why)) return;
      // Back from behind a menu, it is read again: for as long as words alone stay, never a blink of what was left.
      if (why === "yield") for (const l of all) if (l.item.on) l.left = Math.max(l.left, Math.min(l.item.duration, TOAST_MS));
      settle();
    },
    /** Opens or closes a toast's Details: open, every toast's time is held. */
    toggleDetails(id: string, open?: boolean): void {
      const l = find(id);
      if (!l || !l.item.details) return;
      l.item = { ...l.item, open: open ?? !l.item.open };
      settle();
      emit();
    },
    press,
    pressDetail,
    /**
     * ⌘Z: the newest toast up that takes it, of those that can be seen (`seen`), presses its `undo` action (else its
     * first). Says whether one did.
     */
    undo(seen: (t: ToastItem) => boolean = () => true): boolean {
      const l = all.find((x) => x.item.on && x.item.undoShortcut && liveActions(x.item).length > 0 && seen(x.item));
      if (!l) return false;
      press(l.item.id, undoIndex(l.item.actions));
      return true;
    },
  };
}

export type ToastModel = ReturnType<typeof createToastModel>;
