// Split panes and the floating mini activity pill (Wave N12): the state both share, the pure geometry they are drawn by,
// and the one public API every other surface calls (the thread's More, the sidebar's and ⌘K's menus later).
//
// Split panes: two threads side by side on a desktop or an iPad held sideways (never a phone, never a window under
// 960px). The primary pane is the route's thread, as ever; the secondary is held here (`sessionStorage`), so a window
// narrowed under 960px (an iPad turned upright) folds back to one pane and opens the split again when it is wide again.
// The ratio between them is kept on this device (`localStorage`), written only once a drag or a key press is over.
//
// The mini pill: one thread (its state, its newest line, the live screen it drives) floating over every screen, in a
// corner the member chooses by dragging it there or with the arrow keys. Held for the session; its corner and whether it
// is folded kept on this device.

import { createSignal, untrack } from "solid-js";
import "../i18n/catalogs/en/shell";
import { t, tIn } from "../i18n/t";
import type { Key } from "../i18n/types";
import { back, canGoBack, go, openThread, phone, place } from "../route";
import { isApplePlatform } from "./newShortcut";
import { isPopoutWindow } from "./popoutDesktop";

// ── Keys and numbers ─────────────────────────────────────────────────────────────────────────────────────────────────

export const SPLIT_KEY = "pill.split.v1";
export const RATIO_KEY = "pill.split.ratio.v1";
export const MINI_KEY = "pill.minipill.v1";
export const CORNER_KEY = "pill.minipill.corner.v1";
export const COLLAPSED_KEY = "pill.minipill.collapsed.v1";

/** The narrowest window two panes open in. */
export const SPLIT_MIN_VW = 960;
/** Neither pane is ever narrower than this. */
export const MIN_PANE_PX = 360;
export const DEFAULT_RATIO = 0.5;
/** An arrow key's step, and with Shift held. */
export const RATIO_STEP = 0.04;
export const RATIO_STEP_BIG = 0.1;
/** The pill keeps at least this much from every edge of the window. */
export const MINI_EDGE_PX = 12;

export type PaneRole = "primary" | "secondary";
export type Corner = "top-start" | "top-end" | "bottom-start" | "bottom-end";
export const CORNERS: readonly Corner[] = ["top-start", "top-end", "bottom-start", "bottom-end"];

export interface PaneThread {
  id: string;
  project: string | null;
}

export interface SplitState {
  /** The member asked for two panes. */
  open: boolean;
  /** The thread in the second pane; none while the picker stands in for it. */
  secondary: PaneThread | null;
}

/** What a thread pane is told when it is one of two (Thread.tsx `split`). */
export interface SplitPaneContext {
  role: PaneRole;
  /** This pane has the keyboard: ⌘F, the composer's keys and the focus cue are its own. */
  active: () => boolean;
  /** A press or the focus landed in this pane. */
  onFocus: () => void;
  /** The other pane's thread, if any. */
  sibling: () => string | null;
  /** The pane's own bar, drawn above its head. */
  bar: () => unknown;
  /** The two panes' share of the room, for the pane's own style: it is not inherited (design/split-pane.css). */
  share: () => { "--sp-r"?: string };
}

/** ⌘⇧\ on an Apple device, Ctrl+Shift+\ elsewhere: the split's own shortcut, as More shows it. */
export const splitKeyLabel = (): string => (isApplePlatform(typeof navigator === "undefined" ? null : navigator) ? "⌘⇧\\" : "Ctrl+Shift+\\");

/** The split's shortcut: ⌘⇧\ (Ctrl+Shift+\ off Apple devices), by the key's place so any layout's backslash key does. */
export function isSplitShortcut(e: Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">, apple: boolean): boolean {
  if (!e.shiftKey || e.altKey || (apple ? !e.metaKey || e.ctrlKey : !e.ctrlKey || e.metaKey)) return false;
  return e.code === "Backslash" || e.key === "\\" || e.key === "|";
}

/**
 * ⌘⌥[ / ⌘⌥] (Ctrl+Alt+[ / ] off Apple devices): the other pane takes the keyboard. Null for any other key, and for
 * AltGr, which Windows reports as Ctrl+Alt and which types the brackets themselves on Swiss and other layouts.
 */
export function paneFocusKey(e: Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey"> & { getModifierState?: (k: string) => boolean }, apple: boolean): "prev" | "next" | null {
  if (!e.altKey || e.shiftKey || (apple ? !e.metaKey || e.ctrlKey : !e.ctrlKey || e.metaKey)) return null;
  if (e.getModifierState?.("AltGraph")) return null;
  if (e.code === "BracketLeft") return "prev";
  if (e.code === "BracketRight") return "next";
  return null;
}

// ── Pure geometry and words ─────────────────────────────────────────────────────────────────────────────────────────

/**
 * Two panes fit: never on a phone, never in a window under 960px, and never in a main area (`host`, the width the
 * panes share, measured) under two 360px panes, as a wide sidebar or an ask read beside it leaves. A host not measured
 * yet (0) is the window's say alone.
 */
export function splitEligible(vw: number, isPhone: boolean, host = 0): boolean {
  return !isPhone && Number.isFinite(vw) && vw >= SPLIT_MIN_VW && (!(host > 0) || host >= MIN_PANE_PX * 2);
}

/**
 * The start pane's share of the host, held so both panes stay at least `minPanePx` wide. A host too narrow for two
 * (`2 * minPanePx`) splits evenly; a ratio that is not a number is the default.
 */
export function clampSplitRatio(ratio: number, hostWidth: number, minPanePx = MIN_PANE_PX): number {
  const r = Number.isFinite(ratio) ? ratio : DEFAULT_RATIO;
  if (!(hostWidth > 0)) return Math.min(0.9, Math.max(0.1, r));
  if (hostWidth < minPanePx * 2) return DEFAULT_RATIO;
  const lo = minPanePx / hostWidth;
  return Math.min(1 - lo, Math.max(lo, r));
}

/** The lowest and highest share the host allows, as whole percents (the divider's `aria-valuemin`/`max`). */
export function ratioBounds(hostWidth: number, minPanePx = MIN_PANE_PX): { min: number; max: number } {
  if (!(hostWidth >= minPanePx * 2)) return { min: 50, max: 50 };
  const lo = minPanePx / hostWidth;
  return { min: Math.ceil(lo * 100), max: Math.floor((1 - lo) * 100) };
}

/**
 * A key pressed on the divider: the new ratio, or null for a key it does not take. Left and right move the divider that
 * way on screen (so in a right-to-left page the start pane grows with Left); Shift takes a bigger step; Home and 0 even
 * the panes again.
 */
export function stepRatio(ratio: number, key: string, shift: boolean, rtl: boolean): number | null {
  if (key === "Home" || key === "0") return DEFAULT_RATIO;
  const step = shift ? RATIO_STEP_BIG : RATIO_STEP;
  if (key === "ArrowLeft") return ratio + (rtl ? step : -step);
  if (key === "ArrowRight") return ratio + (rtl ? -step : step);
  return null;
}

/** The start pane's share for a pointer at `x` across a host from `left` to `left + width`. */
export function ratioAt(x: number, left: number, width: number, rtl: boolean): number {
  if (!(width > 0)) return DEFAULT_RATIO;
  return rtl ? (left + width - x) / width : (x - left) / width;
}

/** A corner's two sides on screen: `start` is the left in a left-to-right page, the right in a right-to-left one. */
export function cornerSides(c: Corner, rtl: boolean): { top: boolean; left: boolean } {
  const start = c.endsWith("start");
  return { top: c.startsWith("top"), left: rtl ? !start : start };
}

/** The corner a box let go of snaps to: the one nearest its middle. */
export function nearestCorner(rect: { left: number; top: number; width: number; height: number }, viewport: { width: number; height: number }, rtl = false): Corner {
  const cx = rect.left + rect.width / 2;
  const cy = rect.top + rect.height / 2;
  const left = cx < viewport.width / 2;
  const top = cy < viewport.height / 2;
  const start = rtl ? !left : left;
  return `${top ? "top" : "bottom"}-${start ? "start" : "end"}` as Corner;
}

/** An arrow key on the pill's handle: the corner on that side, the other axis kept; null for any other key. */
export function cycleCorner(c: Corner, key: string, rtl = false): Corner | null {
  const s = cornerSides(c, rtl);
  let { top, left } = s;
  if (key === "ArrowUp") top = true;
  else if (key === "ArrowDown") top = false;
  else if (key === "ArrowLeft") left = true;
  else if (key === "ArrowRight") left = false;
  else return null;
  const start = rtl ? !left : left;
  return `${top ? "top" : "bottom"}-${start ? "start" : "end"}` as Corner;
}

export const isCorner = (v: unknown): v is Corner => typeof v === "string" && (CORNERS as readonly string[]).includes(v);

/** The pill's state token: one plain word, never a dot. */
export type MiniToken = "Live screen" | "Running" | "Waiting" | "Done" | "Failed" | "Paused";

const TOKEN_WORDS = { "Live screen": "shell.mini.live", Running: "common.running", Waiting: "common.waiting", Done: "shell.mini.done", Failed: "common.failed", Paused: "common.paused" } as const satisfies Record<MiniToken, Key>;
/** A state token as it is drawn, in the app's language. */
export const miniTokenSaid = (token: MiniToken): string => t(TOKEN_WORDS[token]);

export function miniToken(f: { cua: boolean; running: boolean; queued: boolean; stuck: boolean; snoozed: boolean; lastHow: string | null; waitingOnYou?: boolean }): MiniToken {
  if (f.cua) return "Live screen";
  if (f.running) return "Running";
  if (f.queued || f.waitingOnYou) return "Waiting";
  if (f.stuck || f.snoozed || f.lastHow === "interrupted") return "Paused";
  if (f.lastHow === "failed") return "Failed";
  return "Done";
}

/**
 * The picker's threads: those matching what was typed (every word in the title or the project's name), the ones opened
 * here most lately first, then by their newest activity. Never the threads already in a pane. A thread of Home's
 * (`projectId` null) is found by "home" in any language.
 */
export function rankThreads<T extends { id: string; title: string; project: string; projectId?: string | null; at: number }>(rows: readonly T[], query: string, recent: readonly string[], exclude: readonly (string | null)[]): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const out = rows.filter((r) => !exclude.includes(r.id) && words.every((w) => `${r.title} ${r.project}${r.projectId === null ? ` ${tIn("en", "common.home")}` : ""}`.toLowerCase().includes(w)));
  const mru = (id: string) => {
    const i = recent.indexOf(id);
    return i < 0 ? Infinity : i;
  };
  const prefix = (r: T) => (words.length && r.title.toLowerCase().startsWith(words[0]!) ? 0 : 1);
  return out.sort((a, b) => prefix(a) - prefix(b) || mru(a.id) - mru(b.id) || b.at - a.at);
}

// ── Storage ───────────────────────────────────────────────────────────────────────────────────────────────────────

type Store = "local" | "session";
function storeOf(s: Store): Storage | null {
  try {
    return typeof window === "undefined" ? null : s === "local" ? window.localStorage : window.sessionStorage;
  } catch {
    return null;
  }
}
function readJson<T>(s: Store, key: string): T | null {
  try {
    const raw = storeOf(s)?.getItem(key);
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}
function writeJson(s: Store, key: string, value: unknown): void {
  try {
    if (value === null || value === undefined) storeOf(s)?.removeItem(key);
    else storeOf(s)?.setItem(key, JSON.stringify(value));
  } catch {
    // A store that refuses: the choice holds for this page.
  }
}
const paneThread = (v: unknown): PaneThread | null => {
  const r = v as { id?: unknown; project?: unknown } | null;
  return r && typeof r.id === "string" && r.id ? { id: r.id, project: typeof r.project === "string" ? r.project : null } : null;
};

// ── State ────────────────────────────────────────────────────────────────────────────────────────────────────────

const loadedSplit = readJson<{ open?: unknown; secondary?: unknown }>("session", SPLIT_KEY);
const [split, setSplitRaw] = createSignal<SplitState>({ open: loadedSplit?.open === true, secondary: paneThread(loadedSplit?.secondary) }, { ownedWrite: true });
const savedRatio = Number(readJson<number>("local", RATIO_KEY));
const [ratio, setRatioRaw] = createSignal(Number.isFinite(savedRatio) && savedRatio > 0 && savedRatio < 1 ? savedRatio : DEFAULT_RATIO, { ownedWrite: true });
const [activePane, setActivePaneRaw] = createSignal<PaneRole>("primary", { ownedWrite: true });
const [pickerOpen, setPickerOpen] = createSignal(false, { ownedWrite: true });
const [vw, setVw] = createSignal(typeof window === "undefined" ? 0 : window.innerWidth, { ownedWrite: true });
/** The width the two panes share, as last measured (`.sp-ws`, drawn on every wide screen): 0 until it is. */
const [host, setHost] = createSignal(0, { ownedWrite: true });
const [mini, setMiniRaw] = createSignal<PaneThread | null>(paneThread(readJson("session", MINI_KEY)), { ownedWrite: true });
const savedCorner = readJson<unknown>("local", CORNER_KEY);
const [corner, setCornerRaw] = createSignal<Corner>(isCorner(savedCorner) ? savedCorner : "bottom-end", { ownedWrite: true });
const [collapsed, setCollapsedRaw] = createSignal(readJson<boolean>("local", COLLAPSED_KEY) === true, { ownedWrite: true });
/** The threads the primary pane showed, newest first: the picker's "recent". */
const [recent, setRecent] = createSignal<readonly string[]>([], { ownedWrite: true });
/**
 * Where the primary pane's thread comes from: the route's own screen, as the frame draws it (App.tsx binds it once).
 * Read through, never copied by an effect, so the panes and the frame change in the same moment as the route.
 */
let primarySource: () => PaneThread | null = () => null;
/** Moved on each bind, so what read the primary pane's thread before it was bound reads it again (never a signal of a function: Solid 2 would take it as derived). */
const [sourceRev, setSourceRev] = createSignal(0, { ownedWrite: true });
/** The newest thread the primary pane showed before now (the one a thread steps across into the second pane for). */
const [lastPrimary, setLastPrimary] = createSignal<PaneThread | null>(null, { ownedWrite: true });
/**
 * The thread whose file holds the one Deliverable Surface while two panes are up (Thread.tsx): a pane draws its file
 * beside it only while no other pane holds the surface.
 */
const [surfaceHolder, setSurfaceHolderRaw] = createSignal<{ thread: string; by: object } | null>(null, { ownedWrite: true });

if (typeof window !== "undefined") window.addEventListener("resize", () => setVw(window.innerWidth), { passive: true });

export { split, ratio, activePane, pickerOpen, mini, corner, collapsed, recent, host, surfaceHolder };

const setSplit = (next: SplitState) => {
  setSplitRaw(next);
  writeJson("session", SPLIT_KEY, next.open || next.secondary ? next : null);
};

/** The route's thread, the one the primary pane draws (null on any other screen). */
export const primary = (): PaneThread | null => (sourceRev(), primarySource());

/** Binds where the primary pane's thread comes from: the frame's own screen (App.tsx), once. */
export function bindSplitPrimary(source: () => PaneThread | null): void {
  if (primarySource === source) return;
  primarySource = source;
  setSourceRev((n) => n + 1);
}

/**
 * The second pane's thread as drawn: never the primary pane's. When the route moves onto the second pane's thread, the
 * one the primary pane showed before steps across at once, in the same moment (and is kept so by `notePrimary`).
 */
export const shownSecondary = (): PaneThread | null => {
  const sec = split().secondary;
  const p = primary();
  if (!sec || !p || sec.id !== p.id) return sec;
  const last = lastPrimary();
  return last && last.id !== p.id ? last : null;
};

export function setSplitHost(width: number): void {
  if (Math.abs(width - untrack(host)) >= 0.5) setHost(width);
}

/** Two panes fit now: the window, and the room it leaves for two. Never in a pop-out (Wave N3): it
 * shows its one target alone. */
export const canSplitPane = (): boolean => !isPopoutWindow() && splitEligible(vw(), phone(), host());

/** Two panes are on screen: asked for, room for both, and a thread in the primary pane. */
export const splitShown = (): boolean => split().open && canSplitPane() && !!primary();

/** The ratio drawn: the member's own, held to the host's floor, never written back (a narrow moment keeps theirs). */
export const effectiveRatio = (): number => clampSplitRatio(ratio(), host());

/**
 * The primary pane's thread moved on (App.tsx, an effect): kept among the recent ones, and the second pane's thread,
 * if the route moved onto it, written as the one it stepped across for, as `shownSecondary` already draws it.
 */
export function notePrimary(next: PaneThread | null): void {
  if (!next) return;
  const was = untrack(lastPrimary);
  setRecent((r) => [next.id, ...r.filter((x) => x !== next.id)].slice(0, 24));
  const s = untrack(split);
  if (s.secondary?.id === next.id) setSplit({ ...s, secondary: was && was.id !== next.id ? was : null });
  if (was?.id !== next.id || was?.project !== next.project) setLastPrimary(next);
}

/**
 * A pane draws its file beside it and so holds the surface. `by` is the pane itself (one mount of it): a thread moved
 * to the other pane (Swap) mounts there before or after its old pane goes, and only the mount that holds it lets go.
 */
export function holdSurface(thread: string, by: object): void {
  const h = untrack(surfaceHolder);
  if (h?.thread !== thread || h.by !== by) setSurfaceHolderRaw({ thread, by });
}

export function releaseSurface(by: object): void {
  if (untrack(surfaceHolder)?.by === by) setSurfaceHolderRaw(null);
}

export function setActiveSplitPane(role: PaneRole): void {
  if (untrack(activePane) !== role) setActivePaneRaw(role);
}

/**
 * Where the keyboard lands in a pane, first found first: the file or the lineage over it (the rest is inert then), its
 * composer's words, then the picker's search, then its title.
 */
const PANE_FOCUS = [":scope > .dlp[tabindex]", ':scope > .lnp[data-mode="over"] .lnp-t', '.cmp [contenteditable="true"]', ".cmp textarea", ".sp-pick-q", ".thh .th-title-btn"];

/** ⌘⌥[ / ⌘⌥]: the keyboard moves to the other pane, into what is over it, else its composer where it has one. */
export function focusOtherSplitPane(): void {
  if (!untrack(splitShown)) return;
  const next: PaneRole = untrack(activePane) === "primary" ? "secondary" : "primary";
  setActivePaneRaw(next);
  if (typeof document === "undefined") return;
  requestAnimationFrame(() => {
    const pane = document.querySelector<HTMLElement>(`.app.r27>.th.pane:not([data-parked])[data-split-role="${next}"], .app.r27>.sp-pick-slot[data-split-role="${next}"]`);
    if (!pane) return;
    for (const sel of PANE_FOCUS) {
      const to = pane.querySelector<HTMLElement>(sel);
      if (to && !to.closest("[inert]")) return void to.focus({ preventScroll: true });
    }
  });
}

/** The ratio while it is dragged: drawn, never kept. */
export function previewSplitRatio(r: number, hostWidth: number): void {
  setRatioRaw(clampSplitRatio(r, hostWidth));
}

/** The ratio a drag or a key press ended on: drawn and kept on this device. */
export function commitSplitRatio(r: number, hostWidth: number): void {
  const next = clampSplitRatio(r, hostWidth);
  setRatioRaw(next);
  writeJson("local", RATIO_KEY, Math.round(next * 1000) / 1000);
}

/**
 * Opens a thread in the second pane (the split opened if it was not). False, and nothing changed, without a thread in
 * the primary pane, without room for two, or for the primary pane's own thread with no other to show beside it.
 */
export function openInSplitPane(id: string, project: string | null = null): boolean {
  const p = untrack(primary);
  if (!p || !untrack(canSplitPane)) return false;
  if (p.id === id) {
    const sec = untrack(shownSecondary);
    if (!sec) return false;
    setSplit({ open: true, secondary: sec });
    return true;
  }
  setSplit({ open: true, secondary: { id, project } });
  setPickerOpen(false);
  setActivePaneRaw("secondary");
  return true;
}

/** Opens the split with the picker in its second pane (or over it, when a thread is already there): a thread's screen only. */
export function openSplitPicker(): boolean {
  if (!untrack(primary) || !untrack(canSplitPane)) return false;
  setSplit({ open: true, secondary: untrack(shownSecondary) });
  setPickerOpen(true);
  setActivePaneRaw("secondary");
  return true;
}

export function closeSplitPicker(): void {
  if (untrack(pickerOpen)) setPickerOpen(false);
}

/** Back to one pane: the second pane's thread is let go of, unless `keep` (it comes back with the next split). */
export function closeSplitPane(keep = false): void {
  setSplit({ open: false, secondary: keep ? untrack(shownSecondary) : null });
  setPickerOpen(false);
  setActivePaneRaw("primary");
}

/** ⌘⇧\ : two panes if one, one if two. False (the key left to others) off a thread's screen or without room. */
export function toggleSplitPane(): boolean {
  if (untrack(splitShown)) {
    closeSplitPane();
    return true;
  }
  return openSplitPicker();
}

/**
 * The two threads change places: the route moves to the second pane's thread, and the primary pane's steps across in
 * the same moment (`shownSecondary`), so neither is ever drawn twice and each keeps its file beside it.
 */
export function swapSplitPanes(): void {
  const sec = untrack(shownSecondary);
  const p = untrack(primary);
  if (!sec || !p) return;
  setActivePaneRaw("primary");
  openThread(sec.id, sec.project, { under: null });
}

/**
 * A thread taken out to the mini pill. Out of the second pane, the split closes; out of the primary pane, the second
 * pane's thread takes its place, or the app steps Back, so the pill is what is left of it on screen.
 */
export function detachMiniPill(id: string, project: string | null = null): void {
  setMiniRaw({ id, project });
  writeJson("session", MINI_KEY, { id, project });
  const sec = untrack(shownSecondary);
  const p = untrack(primary);
  const shown = untrack(splitShown);
  if (shown && sec?.id === id) return closeSplitPane();
  if (p?.id !== id) return;
  if (shown && sec) {
    closeSplitPane();
    return openThread(sec.id, sec.project, { under: null });
  }
  if (canGoBack()) return void back();
  go({ project: untrack(place).project, screen: { kind: "none" } });
}

export function dismissMiniPill(): void {
  setMiniRaw(null);
  writeJson("session", MINI_KEY, null);
}

export function toggleMiniPillCollapsed(on?: boolean): void {
  const next = on ?? !untrack(collapsed);
  setCollapsedRaw(next);
  writeJson("local", COLLAPSED_KEY, next || null);
}

export function snapMiniPillCorner(c: Corner): void {
  if (!isCorner(c)) return;
  setCornerRaw(c);
  writeJson("local", CORNER_KEY, c === "bottom-end" ? null : c);
}

// ── Test hooks ───────────────────────────────────────────────────────────────────────────────────────────────────

/** `__pill.split`: the state read and the API called, for the tests and the screenshots. Never in a shipped build. */
export function exposeSplitHooks(): void {
  if (!(import.meta.env.DEV || import.meta.env.MODE === "test" || (globalThis as { __PILL_TEST__?: unknown }).__PILL_TEST__ === true)) return;
  const hooks = {
    state: () => ({ ...untrack(split), secondary: untrack(shownSecondary), shown: untrack(splitShown), can: untrack(canSplitPane), ratio: untrack(effectiveRatio), saved: untrack(ratio), host: untrack(host), active: untrack(activePane), picker: untrack(pickerOpen), primary: untrack(primary), mini: untrack(mini), corner: untrack(corner), collapsed: untrack(collapsed), holder: untrack(surfaceHolder)?.thread ?? null }),
    open: openInSplitPane,
    picker: openSplitPicker,
    close: closeSplitPane,
    toggle: toggleSplitPane,
    swap: swapSplitPanes,
    focusOther: focusOtherSplitPane,
    ratio: (r: number) => commitSplitRatio(r, untrack(host)),
    detach: detachMiniPill,
    dismiss: dismissMiniPill,
    collapse: toggleMiniPillCollapsed,
    corner: snapMiniPillCorner,
    // A small text file put beside a thread (a file on this device, no hub needed), whether one is beside it, and away.
    beside: async (thread: string, name: string, text: string) => (await import("../thread/besideStore")).openBeside(thread, { target: { kind: "local", blob: new Blob([text], { type: "text/plain" }), name } }),
    besideOf: async (thread: string) => !!(await import("../thread/besideStore")).besideOf(thread),
    unbeside: async (thread: string) => (await import("../thread/besideStore")).closeBeside(thread),
    // Close steps that say stay (a save refused, the member said no) for the file beside a thread, or none again.
    blockLeave: async (thread: string, on: boolean) => (await import("../thread/besideStore")).setBesideCheck(thread, on ? async () => false : null),
  };
  setTimeout(() => {
    const w = window as unknown as { __pill?: Record<string, unknown> };
    if (w.__pill) w.__pill.split = hooks;
    else w.__pill = { split: hooks };
  }, 0);
}
