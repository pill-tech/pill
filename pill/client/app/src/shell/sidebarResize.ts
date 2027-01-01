// The sidebar's width and whether it is folded away, on a desktop or tablet (a phone has its drawer): the pure part.
// The column is dragged wider or narrower by its edge; pushed in well past its narrowest it folds away, and is pulled
// out again from the window's left edge (past a phone's notch, on its side). Until the member sets a width it takes a fifth of the window (never under
// 232px nor over 480px), following the window as it is resized. The width the member chose is kept, folded or not,
// and each window draws it as wide as leaves the main pane room.

/** The rail of projects, left of the column. */
export const RAIL_W = 52;
/** The column's default on a narrow window or a tablet: the floor of the responsive default. */
export const DEFAULT_COL_W = 232;
/** Until the member sets a width, the column takes this share of the window. */
export const DEFAULT_COL_RATIO = 0.2;
/** The widest the default goes, on an ultrawide window; a drag can go wider, to `MAX_COL_W`. */
export const DEFAULT_COL_MAX = 480;
export const MIN_COL_W = 180;
export const MAX_COL_W = 560;
/** The main pane never narrower than this beside an open column. */
export const MIN_MAIN_W = 320;
/** A drag that would make the column narrower than this folds it away. */
export const COLLAPSE_COL_THRESHOLD = 110;
/** A pull from the left edge opens the column once the pointer is this far in. */
export const EXPAND_X_THRESHOLD = 140;
/** A press that moves no further than this is a click. */
export const CLICK_SLOP = 6;
/** A finger's press drifts further than a mouse's: one that moves no further than this is a tap. */
export const TOUCH_CLICK_SLOP = 14;
/** A finger's press held longer than this is no tap (a resting thumb, a long press): it never opens the column. */
export const TOUCH_TAP_MAX_MS = 500;
/** A finger's pull from the strip opens the column, at its kept width, once let go this far in. */
export const TOUCH_PULL_OPEN_DX = 56;
/** A finger's flick from the strip, this far in and at least `TOUCH_FLICK_SPEED` px/ms, opens it however short. */
export const TOUCH_FLICK_MIN_DX = 28;
export const TOUCH_FLICK_SPEED = 0.3;
/** A finger held still this long before it is lifted flicks nothing: the pull is read by its distance alone. */
export const TOUCH_FLICK_IDLE_MS = 100;
/** How far the strip's tab follows a pull before the column opens, the pull damped as it goes. */
export const PULL_NUDGE_MAX = 18;
/** The keyboard's step on the splitter, and with Shift. */
export const KEY_STEP = 16;
export const KEY_STEP_BIG = 48;

// The shell's grid around the column, as its stylesheets draw it (board 9c, app.css).
/**
 * Room kept at the frame's end. The wide frame itself ends on the window's edge (S2 Compact, padding 0), or before a
 * phone's notch on its side (`--u-safe-r`, counted in `sides`); this 16px stays in the budget, so the desktop's widest
 * column is where it always was.
 */
export const APP_PAD_RIGHT = 16;
/** The grid's gap between its columns on a tablet (768-1199px wide); none wider. */
export const TABLET_GAP = 20;

export const WIDTH_KEY = "pill.sidebar.width.v1";
export const COLLAPSED_KEY = "pill.sidebar.collapsed.v1";

/** The grid's gap between columns in a window `viewportWidth` wide. */
export function sidebarGap(viewportWidth: number): number {
  return viewportWidth >= 768 && viewportWidth <= 1199 ? TABLET_GAP : 0;
}

/**
 * What the window spends on all but the column and the main pane: the rail, the gaps between the grid's columns, the
 * room at the frame's end, and `sides`: what the frame keeps left and right of a phone's notch on its side
 * (`--u-safe-l` + `--u-safe-r`, 0 on a desktop and an iPad). The gaps follow the window's own width, as the
 * stylesheets' media queries do.
 */
export function reservedWidth(viewportWidth: number, sides = 0): number {
  const gaps = sidebarGap(viewportWidth) * 2;
  return RAIL_W + gaps + APP_PAD_RIGHT + Math.max(0, Number.isFinite(sides) ? sides : 0);
}

/** The widest the column may be in a window `viewportWidth` wide, so the main pane keeps `MIN_MAIN_W`. */
export function maxSidebarWidth(viewportWidth: number, sides = 0): number {
  return Math.max(MIN_COL_W, Math.min(MAX_COL_W, viewportWidth - reservedWidth(viewportWidth, sides) - MIN_MAIN_W));
}

/** A width the column may take in a window `viewportWidth` wide; a width that is no number takes the default. */
export function clampSidebarWidth(rawColW: number, viewportWidth: number, sides = 0): number {
  if (!Number.isFinite(rawColW)) return defaultSidebarWidth(viewportWidth, sides);
  return Math.min(maxSidebarWidth(viewportWidth, sides), Math.max(MIN_COL_W, Math.round(rawColW)));
}

/**
 * The column's width before the member sets one: a fifth of a window `viewportWidth` wide, never under
 * `DEFAULT_COL_W` nor over `DEFAULT_COL_MAX`, and as wide as leaves the main pane room.
 */
export function defaultSidebarWidth(viewportWidth: number, sides = 0): number {
  const vw = Number.isFinite(viewportWidth) ? viewportWidth : 1440;
  const raw = Math.max(DEFAULT_COL_W, Math.min(DEFAULT_COL_MAX, Math.round(vw * DEFAULT_COL_RATIO)));
  return clampSidebarWidth(raw, vw, sides);
}

/** What a column `colW` wide takes from the pane of a window `viewportWidth` wide: itself, the rail and the grid's gaps. */
export function columnTakes(viewportWidth: number, colW: number): number {
  return RAIL_W + sidebarGap(viewportWidth) * 2 + colW;
}

/** What a drag of the open column's edge shows now. */
export interface EdgeDrag {
  /** Pushed in far enough to fold away if let go here. */
  collapsed: boolean;
  /** Held at its narrowest, pushed past it: a little further folds it. */
  collapsing: boolean;
  /** The column's width while it is not folded. */
  width: number;
}

/**
 * The edge dragged to make the column `proposed` wide: the width it had when the drag began plus how far the
 * pointer has moved, so the first move never jumps.
 */
export function edgeDrag(proposed: number, viewportWidth: number, sides = 0): EdgeDrag {
  if (proposed < COLLAPSE_COL_THRESHOLD) return { collapsed: true, collapsing: false, width: MIN_COL_W };
  if (proposed < MIN_COL_W) return { collapsed: false, collapsing: true, width: MIN_COL_W };
  return { collapsed: false, collapsing: false, width: clampSidebarWidth(proposed, viewportWidth, sides) };
}

/**
 * What a pull from the folded column's edge shows now: open once far enough in, its inline-end (inward) edge under the
 * pointer (past the rail and the grid's gap after it), else still folded. `clientX` is measured inward from the strip's
 * own start edge (`pullX`).
 */
export function edgePull(clientX: number, viewportWidth: number, sides = 0): { open: boolean; width: number } {
  if (clientX >= EXPAND_X_THRESHOLD) return { open: true, width: clampSidebarWidth(clientX - RAIL_W - sidebarGap(viewportWidth), viewportWidth, sides) };
  return { open: false, width: MIN_COL_W };
}

/**
 * A pull let go: a click (moved `CLICK_SLOP` or less) opens the column at its kept width; a pull past
 * `EXPAND_X_THRESHOLD` opens it where it was let go; any other stays folded.
 */
export function pullRelease(startX: number, endX: number, viewportWidth: number, keptWidth: number, sides = 0): { collapsed: boolean; width: number } {
  if (Math.abs(endX - startX) <= CLICK_SLOP) return { collapsed: false, width: clampSidebarWidth(keptWidth, viewportWidth, sides) };
  const pull = edgePull(endX, viewportWidth, sides);
  return pull.open ? { collapsed: false, width: pull.width } : { collapsed: true, width: keptWidth };
}

/** How far a press on the strip moves before it is a pull, not a click: a finger's further than a mouse's or a pen's. */
export function pullSlop(pointerType?: string): number {
  return pointerType === "touch" ? TOUCH_CLICK_SLOP : CLICK_SLOP;
}

/**
 * A finger's press on the strip that never became a pull is a tap only if it wandered no further than
 * `TOUCH_CLICK_SLOP` any way (a vertical swipe is no tap) and was let go within `TOUCH_TAP_MAX_MS` (a long press is none).
 */
export function isTouchTap(maxDrift: number, durationMs: number): boolean {
  return Number.isFinite(maxDrift) && Number.isFinite(durationMs) && maxDrift <= TOUCH_CLICK_SLOP && durationMs >= 0 && durationMs <= TOUCH_TAP_MAX_MS;
}

/**
 * A finger's pull let go `dx` to the right of where it began, moving at `speed` px/ms: opens the column at its kept
 * width (a pull past `EXPAND_X_THRESHOLD` opens it where let go, as `pullRelease` says, for every pointer).
 */
export function touchPullOpens(dx: number, speed: number): boolean {
  if (!Number.isFinite(dx)) return false;
  return dx >= TOUCH_PULL_OPEN_DX || (dx >= TOUCH_FLICK_MIN_DX && Number.isFinite(speed) && speed >= TOUCH_FLICK_SPEED);
}

/**
 * A pull's speed in px/ms, smoothed over its moves: `dx` more in `dt` ms. A move with no time between keeps the last;
 * moves closer than a 240Hz screen's frame are taken a frame apart, so two in one burst never read as a flick.
 */
export function pullSpeed(prev: number, dx: number, dt: number): number {
  if (!(dt > 0) || !Number.isFinite(dx)) return prev;
  const base = Number.isFinite(prev) ? prev : 0;
  return base * 0.4 + (dx / Math.max(dt, 4)) * 0.6;
}

/**
 * How far the pointer has moved the open column's edge toward the column's end since `startX` (window x): right, left
 * to right; left, right to left (`rtl`), where the column grows leftward from the rail on the window's right.
 */
export function edgeDelta(x: number, startX: number, rtl = false): number {
  return rtl ? startX - x : x - startX;
}

/**
 * Where a pointer at window x `clientX` is on the folded column's strip, measured inward from the window's start edge
 * the strip stands on (`edgePull`'s `clientX`): from the strip's left, left to right; from its right, right to left
 * (`rtl`). `left`/`right` are the strip's box in the window; never measured from past the window's own edge.
 */
export function pullX(clientX: number, strip: { left: number; right: number }, viewportWidth: number, rtl = false): number {
  if (rtl) return Math.min(Number.isFinite(viewportWidth) ? viewportWidth : strip.right, strip.right) - clientX;
  return clientX - Math.max(0, strip.left);
}

/**
 * How far the strip's tab follows a pull `dx` inward (from the strip's start edge): damped, never past `PULL_NUDGE_MAX`,
 * never backward.
 */
export function pullNudge(dx: number): number {
  if (!(dx > 0)) return 0;
  return Math.round(PULL_NUDGE_MAX * (1 - Math.exp(-dx / 48)) * 10) / 10;
}

/**
 * What a key on the open column's splitter does: a new width, fold it away, or nothing. The arrow toward the column's
 * end widens it: right, left to right; left, right to left (`rtl`), where the column's end edge is on its left.
 */
export function splitterKey(key: string, shift: boolean, width: number, viewportWidth: number, sides = 0, rtl = false): { width: number } | { collapse: true } | null {
  const step = shift ? KEY_STEP_BIG : KEY_STEP;
  const wider = rtl ? "ArrowLeft" : "ArrowRight";
  const narrower = rtl ? "ArrowRight" : "ArrowLeft";
  if (key === narrower) return { width: clampSidebarWidth(width - step, viewportWidth, sides) };
  if (key === wider) return { width: clampSidebarWidth(width + step, viewportWidth, sides) };
  if (key === "Home" || key === "Enter" || key === " ") return { collapse: true };
  if (key === "End") return { width: maxSidebarWidth(viewportWidth, sides) };
  return null;
}

/**
 * The global shortcut that folds the column away or brings it back: Cmd or Ctrl with a backslash, not while typing.
 * The backslash key by its place too (`Backslash`), for layouts where the character needs Option or AltGr (so Alt is
 * never refused). Shift alone is refused: Cmd/Ctrl+Shift+\ is the split pane's, and where no split can open it does
 * nothing. Shift with Option or AltGr, where a layout needs both for its backslash, still folds it.
 */
export function isToggleShortcut(e: { metaKey: boolean; ctrlKey: boolean; shiftKey?: boolean; altKey?: boolean; key: string; code?: string }, typing: boolean): boolean {
  return !typing && (!e.shiftKey || !!e.altKey) && (e.metaKey || e.ctrlKey) && (e.key === "\\" || e.code === "Backslash");
}

/**
 * The kept width and folded state, from storage. `width` is null while the member has set none (or what is kept is
 * unreadable or out of bounds): the column then takes the window's default. Unreadable storage keeps the defaults.
 */
export function loadSidebar(storage: Pick<Storage, "getItem"> | null | undefined): { width: number | null; collapsed: boolean } {
  let width: number | null = null;
  let collapsed = false;
  try {
    const w = Number(storage?.getItem(WIDTH_KEY));
    if (Number.isFinite(w) && w >= MIN_COL_W && w <= MAX_COL_W) width = Math.round(w);
    collapsed = storage?.getItem(COLLAPSED_KEY) === "1";
  } catch {}
  return { width, collapsed };
}

/** Keeps the width the member chose; storage that refuses it is let be. */
export function saveSidebarWidth(storage: Pick<Storage, "setItem"> | null | undefined, width: number): void {
  try {
    storage?.setItem(WIDTH_KEY, String(Math.round(Math.min(MAX_COL_W, Math.max(MIN_COL_W, width)))));
  } catch {}
}

/** Forgets the width the member chose, so the column takes the window's default again. */
export function clearSidebarWidth(storage: Pick<Storage, "removeItem"> | null | undefined): void {
  try {
    storage?.removeItem(WIDTH_KEY);
  } catch {}
}

export function saveSidebarCollapsed(storage: Pick<Storage, "setItem" | "removeItem"> | null | undefined, collapsed: boolean): void {
  try {
    if (collapsed) storage?.setItem(COLLAPSED_KEY, "1");
    else storage?.removeItem(COLLAPSED_KEY);
  } catch {}
}
