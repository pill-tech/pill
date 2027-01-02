// Native context menus (Wave N9c): one menu for the whole app, opened at a point by a right click (or the ContextMenu
// key, or Shift+F10), or under a held finger with a lifted preview of what was held, where it stood. Drawn once, over
// everything, by `ContextMenuHost`; opened from anywhere with `openContextMenu`. Its rows are actions only: each does
// what it says at once, or opens a submenu (Snooze's times) beside it, or on a touch screen in its place.
//
// The keys: Up and Down walk the rows (round, past rules and dimmed rows), Home and End, Right and Left open and close
// a submenu (mirrored in RTL), Enter and Space press, a letter jumps to the row it starts, Escape closes the submenu
// first and then the menu, giving the focus back where it was. Tab closes it.

import { For, Show, createEffect, createSignal, onSettled, untrack } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { t } from "../i18n/t";
import { onAddressChange } from "./frame";
import { leave } from "./motion";
import { isRtl } from "./pageWay";
import { yieldToMenu } from "./Toast";
import { acrossKey, edge, placeAtPoint, placeStack, placeSubmenu, step, typeahead } from "./contextMenuModel";
import type { Box, CtxKind, KeyRow, StackSide } from "./contextMenuModel";

/**
 * One action. `sub`: the rows of its submenu (it runs nothing itself). `hint`: a quiet word at the row's end. `checked`:
 * a toggle (Don't auto settle), its tick at the row's end while on; left out, a plain action.
 */
export interface CtxItem {
  id: string;
  label: string;
  icon?: string;
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  checked?: boolean;
  sub?: CtxLine[];
  run?: () => void;
}

/** An action, or "-" for a rule between groups. */
export type CtxLine = CtxItem | "-";

/** What a held finger's preview shows: structured facts only, never a sentence. */
export interface CtxPreview {
  /** What it is: `Thread`, `Project`, `PDF`, `Task`. */
  kind: string;
  title: string;
  /** Chips after the kind: a project, a state, a revision. */
  chips?: string[];
  /** When, as a short time. */
  time?: string;
  /** Counts, each a number over its label. */
  counts?: Array<{ label: string; value: number }>;
  /** A few lines of a message's words. */
  excerpt?: string;
  /** A short id. */
  badge?: string;
}

export interface CtxOpenSpec {
  /** The menu's name for a screen reader: `Thread actions`. */
  label: string;
  lines: CtxLine[];
  /** Where it opens (a right click's point; the target's corner from the keyboard). */
  x: number;
  y: number;
  /** Under a finger: the scrim, the lifted preview beside the menu and the 44px rows. */
  touch?: boolean;
  /** Opened from the keyboard: the first row takes the focus at once. */
  keyboard?: boolean;
  /** The held thing's box (touch): the preview stands where it stood. */
  anchor?: Box;
  preview?: CtxPreview | null;
  /** What it is on, for the tests and the split opener. */
  target?: { kind: CtxKind; id: string };
}

interface CtxState extends CtxOpenSpec {
  seq: number;
  /** What had the focus as it opened: given back as it closes. */
  restore: Element | null;
  at: number;
}

const [menu, setMenu] = createSignal<CtxState | null>(null, { ownedWrite: true });
let seqs = 0;

/** The menu open now, or null. */
export const contextMenuState = (): CtxOpenSpec | null => menu();
export const isContextMenuOpen = (): boolean => menu() !== null;

/** The kit's popover menus (a row's More `.rmn`, Snooze's `.snz`, any `.upop` or ui-sdk menu): the one list of them. */
const POPOVER_PARTS = [".rmn", ".snz", ".upop", '[data-slot="menu-content"]'] as const;
/** A kit popover menu, open or not: one opening closes this one (ContextMenuHost's `onToggle`). */
export const POPOVER_MENU = POPOVER_PARTS.join(", ");
/** The kit's popover menus open now: never open under or beside this one. */
export const POPOVER_MENUS = POPOVER_PARTS.map((s) => `${s}:popover-open`).join(", ");

/**
 * Closes any popover menu open now (a row's More and its Snooze), as this one opens: one menu on screen at a time. A
 * kit menu (ui-sdk, `[data-slot]`) holds its own open state, so it is closed its own way, by the Escape a person would
 * press in it, sent to its root (a submenu, `[data-nested]`, closes with it); a plain popover is hidden. One closed
 * already and only seen leaving (`[data-closed]`, motion.css; a picture, `[data-u-leave]`) is let go: it would not take that Escape, which would go on
 * to whatever is under it.
 */
export function dismissPopoverMenus(): void {
  if (typeof document === "undefined") return;
  let open: Element[] = [];
  try {
    open = [...document.querySelectorAll(POPOVER_MENUS)];
  } catch {
    return; // A web view with no popovers knows no `:popover-open`: none is open.
  }
  for (const el of open.reverse()) {
    if (el.matches("[data-nested]")) continue;
    if (el.matches("[data-closed], [data-u-leave]")) continue;
    try {
      if (el.matches("[data-slot]")) el.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true, composed: true }));
      else (el as HTMLElement).hidePopover?.();
    } catch {}
  }
}

/** Opens the one context menu (a second open replaces the first). Returns its number, for `updateContextPreview`. */
export function openContextMenu(spec: CtxOpenSpec): number {
  dismissPopoverMenus();
  const was = menu();
  const restore = was ? was.restore : typeof document !== "undefined" ? document.activeElement : null;
  const seq = ++seqs;
  setMenu({ ...spec, seq, restore, at: Date.now() });
  return seq;
}

/** A preview filled in later (a project's counts once the hub answers): only the menu it was asked for. */
export function updateContextPreview(seq: number, preview: CtxPreview): void {
  const m = menu();
  if (m && m.seq === seq) setMenu({ ...m, preview });
}

/** Closes it. `refocus`: the focus goes back where it was (Escape, a pick); a press elsewhere keeps its own. */
export function closeContextMenu(refocus = true): void {
  const m = menu();
  if (!m) return;
  // Gone at once, as ever; what is seen fading is a picture of it, taken while it still stands.
  leave(document.querySelector<HTMLElement>(".cxm-layer:not([data-u-leave])"), "fade");
  setMenu(null);
  if (refocus && m.restore instanceof HTMLElement && m.restore.isConnected) {
    try {
      m.restore.focus({ preventScroll: true });
    } catch {}
  }
}

/** Where a thread or a file opens in a split (Wave N12): offered in the menu only while one is registered. */
export interface SplitTarget {
  kind: "thread" | "deliverable";
  id: string;
  project: string | null;
}
let splitOpener: ((t: SplitTarget) => void) | null = null;

/** Registers the split opener; its undo takes it away again (the row goes with it). */
export function registerSplitOpener(open: (t: SplitTarget) => void): () => void {
  splitOpener = open;
  return () => {
    if (splitOpener === open) splitOpener = null;
  };
}

/** The split opener registered now, or null: no row is drawn for one that is not there. */
export const splitOpenerNow = (): ((t: SplitTarget) => void) | null => splitOpener;

export { isRtl };
const asItem = (l: CtxLine | undefined): CtxItem | null => (l && l !== "-" ? l : null);
const keyRows = (lines: readonly CtxLine[]): KeyRow[] => lines.map((l) => (l === "-" ? { sep: true } : { label: l.label, disabled: l.disabled }));

/** The layer: the menu while one is open. Mounted once, by `ContextMenuHost`. */
export function ContextMenuLayer(): JSX.Element {
  onAddressChange(() => menu() && closeContextMenu(false));
  return (
    <Show when={menu()?.seq} keyed>
      {(seq) => (
        <Portal>
          <Layer seq={seq} />
        </Portal>
      )}
    </Show>
  );
}

/** Which rows a list shows: the menu's, or (a finger in a submenu) its Back row and the submenu's. */
const BACK = "__back";

function Layer(props: { seq: number }): JSX.Element {
  // This open's state, read once: only its preview may be filled in later (`updateContextPreview`).
  const m = untrack(menu)!;
  const preview = (): CtxPreview | null | undefined => {
    const now = menu();
    return now && now.seq === m.seq ? now.preview : m.preview;
  };
  const touch = !!m.touch;
  // Under a finger a submenu opens in the menu's place, a Back row above it; with a mouse or the keys, beside it.
  const [drill, setDrill] = createSignal<number | null>(null, { ownedWrite: true });
  const [hl, setHl] = createSignal(-1, { ownedWrite: true });
  const [sub, setSub] = createSignal<number | null>(null, { ownedWrite: true });
  const [subHl, setSubHl] = createSignal(-1, { ownedWrite: true });
  let root: HTMLDivElement | undefined;
  let subEl: HTMLDivElement | undefined;
  let previewEl: HTMLDivElement | undefined;
  let layer: HTMLDivElement | undefined;
  let hoverTimer: ReturnType<typeof setTimeout> | undefined;
  let typed = "";
  let typedAt = 0;
  // Under a finger: the side and the spot the column first took, kept as a submenu or a fuller preview comes, so what
  // was held never jumps (the side alone, once the window's height changed).
  let locked: { side: StackSide; previewTop?: number } | undefined;

  const shown = (): CtxLine[] => {
    const d = drill();
    if (d === null) return m.lines;
    const parent = asItem(m.lines[d]);
    return [{ id: BACK, label: parent?.label ?? t("common.back"), icon: "i-back" }, "-", ...(parent?.sub ?? [])];
  };
  const subLines = (): CtxLine[] => asItem(m.lines[sub() ?? -1])?.sub ?? [];

  // The box is the menu (its role, its focus, its place); the rows in it are what scrolls (context-menu.css).
  const rowsEl = (list: HTMLElement | undefined) => list?.querySelector<HTMLElement>(":scope > .cxm-rows") ?? null;
  const itemEl = (list: HTMLElement | undefined, i: number) => rowsEl(list)?.querySelector<HTMLElement>(`:scope > [data-i="${i}"]`) ?? null;
  const focusRow = (list: HTMLElement | undefined, i: number) => {
    const el = itemEl(list, i);
    if (el) el.focus({ preventScroll: false });
    else list?.focus({ preventScroll: true });
  };

  // Sizes are read unscaled (offset*, scrollHeight): the open animation's scale never makes a menu or a preview look
  // smaller than it lands, so neither comes closer than 8px to an edge, nor the preview onto the menu.
  const place = () => {
    if (!root) return;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    if (touch && m.anchor) {
      const pad = layer ? getComputedStyle(layer) : null;
      const safe = (k: "paddingTop" | "paddingBottom" | "paddingLeft" | "paddingRight") => (pad ? parseFloat(pad[k]) || 0 : 0);
      const width = Math.min(360, vw - 24);
      root.style.width = `${width}px`;
      // The height it wants, not the one an earlier placing allowed it.
      root.style.maxHeight = "";
      if (previewEl) previewEl.style.width = `${width}px`;
      const ph = previewEl?.offsetHeight ?? 0;
      const list = rowsEl(root);
      const mh = list ? list.scrollHeight + (root.offsetHeight - list.clientHeight) : root.offsetHeight;
      const s = placeStack({
        anchor: m.anchor,
        previewHeight: ph,
        menuHeight: mh,
        width,
        vw,
        vh,
        pointY: m.y,
        locked,
        safeTop: safe("paddingTop"),
        safeBottom: safe("paddingBottom"),
        safeLeft: safe("paddingLeft"),
        safeRight: safe("paddingRight"),
        rtl: isRtl(),
      });
      if (previewEl) Object.assign(previewEl.style, { left: `${s.left}px`, top: `${s.previewTop}px`, width: `${s.width}px` });
      Object.assign(root.style, { left: `${s.left}px`, top: `${s.menuTop}px`, width: `${s.width}px`, maxHeight: `${s.menuMax}px` });
      if (locked?.previewTop === undefined) locked = { side: s.side, previewTop: s.previewTop };
      // The column comes from where the held thing was, card and menu as one, the once. Placed again it leaves that be:
      // a lift still running reads it live, and would jump. Only a side let go of (the menu comes in again) clears it.
      const was = layer?.dataset.side;
      if (layer && was !== s.side) {
        layer.style.setProperty("--cxm-dy", `${was ? 0 : s.driftY}px`);
        layer.dataset.side = s.side;
      }
      // Too short a window for both: the menu over the card. Taken off again once there is room (the keyboard gone).
      if (layer) {
        if (s.overlaps) layer.dataset.overlap = "";
        else delete layer.dataset.overlap;
      }
      const ox = Math.min(s.width, Math.max(0, m.anchor.left + m.anchor.width / 2 - s.left));
      previewEl?.style.setProperty("--cxm-ox", `${Math.round(ox)}px`);
    } else {
      const p = placeAtPoint({ x: m.x, y: m.y, width: root.offsetWidth, height: root.offsetHeight, vw, vh, rtl: isRtl() });
      Object.assign(root.style, { left: `${p.left}px`, top: `${p.top}px` });
    }
    root.dataset.placed = "";
    if (previewEl) previewEl.dataset.placed = "";
  };

  const placeSub = () => {
    const i = sub();
    if (i === null || !subEl || !root) return;
    const row = itemEl(root, i);
    if (!row) return;
    // The menu's own box as placed (left and top as set, its unscaled size), the row's place inside it.
    const left = parseFloat(root.style.left) || 0;
    const top = (parseFloat(root.style.top) || 0) + root.clientTop + row.offsetTop - (rowsEl(root)?.scrollTop ?? 0);
    const p = placeSubmenu({ parent: { left, top, width: root.offsetWidth, height: row.offsetHeight }, width: subEl.offsetWidth, height: subEl.offsetHeight, vw: window.innerWidth, vh: window.innerHeight, rtl: isRtl() });
    Object.assign(subEl.style, { left: `${p.left}px`, top: `${p.top}px` });
    subEl.dataset.placed = "";
  };

  const openSub = (i: number, focusFirst: boolean) => {
    const it = asItem(m.lines[i]);
    if (!it?.sub || it.disabled) return;
    if (touch) {
      setDrill(i);
      setHl(-1);
      requestAnimationFrame(() => {
        place();
        if (focusFirst || m.keyboard) focusRow(root, edge(keyRows(shown())));
        else root?.focus({ preventScroll: true });
      });
      return;
    }
    setSub(i);
    const first = edge(keyRows(it.sub));
    setSubHl(focusFirst ? first : -1);
    requestAnimationFrame(() => {
      placeSub();
      if (focusFirst) focusRow(subEl, first);
    });
  };
  const closeSub = (refocus: boolean) => {
    const i = sub();
    if (i === null) return;
    setSub(null);
    setSubHl(-1);
    if (refocus) {
      setHl(i);
      focusRow(root, i);
    }
  };

  const activate = (line: CtxLine | undefined, index: number, inSub: boolean) => {
    const it = asItem(line);
    if (!it || it.disabled) return;
    if (it.id === BACK) {
      const d = drill();
      setDrill(null);
      requestAnimationFrame(() => {
        place();
        if (d !== null) {
          setHl(d);
          focusRow(root, d);
        }
      });
      return;
    }
    if (it.sub && !inSub) return openSub(index, true);
    closeContextMenu(true);
    // After the focus is back: an action that moves it (a sheet, the composer) has the last word.
    queueMicrotask(() => it.run?.());
  };

  const onKey = (e: KeyboardEvent, inSub: boolean) => {
    const lines = inSub ? subLines() : shown();
    const rows = keyRows(lines);
    const list = inSub ? subEl : root;
    const at = inSub ? subHl() : hl();
    const set = (i: number) => {
      if (i < 0) return;
      (inSub ? setSubHl : setHl)(i);
      focusRow(list, i);
    };
    const across = acrossKey(e.key, isRtl());
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      set(step(rows, at, e.key === "ArrowDown" ? 1 : -1));
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      set(edge(rows, e.key === "End"));
    } else if (across === "open") {
      e.preventDefault();
      if (!inSub && asItem(lines[at])?.sub) openSub(at, true);
    } else if (across === "close") {
      e.preventDefault();
      if (inSub) closeSub(true);
      else if (drill() !== null) activate(lines[0], 0, false);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      if (at >= 0) activate(lines[at], at, inSub);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (inSub) closeSub(true);
      else if (drill() !== null) activate(lines[0], 0, false);
      else closeContextMenu(true);
    } else if (e.key === "Tab") {
      e.preventDefault();
      closeContextMenu(true);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey && e.key !== " ") {
      const now = Date.now();
      typed = now - typedAt > 700 ? e.key : typed + e.key;
      typedAt = now;
      const i = typeahead(rows, typed.length > 1 ? at - 1 : at, typed);
      if (i >= 0) set(i);
    }
  };

  // A press anywhere else closes it (a right click elsewhere opens that one's menu, as the press goes on to it); so does
  // the wheel turned outside it, the window resized or left. A scroll the app makes (a thread following its foot as an
  // answer streams in) leaves it open where it stands, as a native menu stays.
  const onDownOutside = (e: PointerEvent) => {
    const t = e.target as Element | null;
    if (t?.closest?.(".cxm, .cxm-pv, .cxm-scrim")) return;
    closeContextMenu(false);
  };
  const onWheel = (e: WheelEvent) => {
    const t = e.target as Node | null;
    if (t && (root?.contains(t) || subEl?.contains(t))) return;
    closeContextMenu(false);
  };
  // Under a finger, a resize of the height alone is the keyboard going (the menu took the focus from a field): the
  // column is placed again on the side it took, its card free to go back toward its spot. A change of width (a
  // rotation, a split) closes it, as any resize does a mouse's menu.
  const openWidth = typeof window === "undefined" ? 0 : window.innerWidth;
  const onResize = () => {
    if (touch && window.innerWidth === openWidth) {
      locked = locked && { side: locked.side };
      return void requestAnimationFrame(place);
    }
    closeContextMenu(false);
  };
  const onBlur = () => closeContextMenu(false);

  // Drawn on the page with no popover, so no `toggle` says it opened: the toasts step aside for the menu, and for the
  // card of what is held, where either meets them (an Update ready over a Side Panel row), and come back as it closes
  // (kit/Toast.tsx, `yieldToMenu`).
  let aside: Array<() => void> = [];
  const stepAside = () => {
    for (const back of aside) back();
    aside = [root, previewEl].flatMap((el) => (el?.isConnected ? [yieldToMenu(el)] : []));
  };
  // Measured again once the column has come to rest: measured as it opens, it is still on its way from the held spot.
  const onRest = (e: AnimationEvent) => {
    if (e.animationName !== "cxm-in" && (e.target === root || e.target === previewEl)) stepAside();
  };

  // A preview filled in later is a taller card: the column is placed again.
  createEffect(
    preview,
    (_, was) =>
      void (
        was !== undefined &&
        requestAnimationFrame(() => {
          place();
          stepAside();
        })
      ),
  );

  // A submenu drawn beside the menu: the toasts step aside for it too, where it meets them, and come back as it goes.
  createEffect(
    () => !touch && sub() !== null,
    (open) => {
      if (!open || !subEl?.isConnected) return;
      return yieldToMenu(subEl);
    },
  );

  onSettled(() => {
    place();
    stepAside();
    layer?.addEventListener("animationend", onRest);
    if (m.keyboard) {
      const first = edge(keyRows(shown()));
      setHl(first);
      focusRow(root, first);
    } else root?.focus({ preventScroll: true });
    if (!touch) document.addEventListener("pointerdown", onDownOutside, true);
    if (!touch) document.addEventListener("wheel", onWheel, { capture: true, passive: true });
    window.addEventListener("resize", onResize);
    window.addEventListener("blur", onBlur);
    return () => {
      for (const back of aside) back();
      layer?.removeEventListener("animationend", onRest);
      clearTimeout(hoverTimer);
      document.removeEventListener("pointerdown", onDownOutside, true);
      document.removeEventListener("wheel", onWheel, { capture: true });
      window.removeEventListener("resize", onResize);
      window.removeEventListener("blur", onBlur);
    };
  });

  const Row = (p: { line: () => CtxItem; i: () => number; inSub: boolean; hl: () => number }) => {
    const it = p.line;
    const hasSub = () => !p.inSub && !!it().sub;
    return (
      <button
        type="button"
        role={it().checked !== undefined ? "menuitemcheckbox" : "menuitem"}
        aria-checked={it().checked !== undefined ? (it().checked ? "true" : "false") : undefined}
        tabindex="-1"
        draggable="false"
        class={["cxm-i", { danger: !!it().danger, "cxm-back": it().id === BACK }]}
        data-i={p.i()}
        data-id={it().id}
        data-hl={p.hl() === p.i() ? "" : undefined}
        disabled={it().disabled}
        aria-disabled={it().disabled ? "true" : undefined}
        aria-haspopup={hasSub() ? "menu" : undefined}
        aria-expanded={hasSub() ? (sub() === p.i() || drill() === p.i() ? "true" : "false") : undefined}
        onPointerEnter={(e: PointerEvent) => {
          if (e.pointerType === "touch" || it().disabled) return;
          (p.inSub ? setSubHl : setHl)(p.i());
          (e.currentTarget as HTMLElement).focus({ preventScroll: true });
          if (p.inSub || touch) return;
          clearTimeout(hoverTimer);
          const at = p.i();
          const opens = hasSub();
          hoverTimer = setTimeout(() => {
            if (opens) {
              if (sub() !== at) openSub(at, false);
            } else closeSub(false);
          }, 110);
        }}
        onClick={(e: MouseEvent) => {
          e.stopPropagation();
          activate(it(), p.i(), p.inSub);
        }}
      >
        <Show when={it().icon}>{(ic) => <Ic i={ic()} class="ic s cxm-ic" />}</Show>
        <span class="cxm-l">{it().label}</span>
        <Show when={it().hint}>
          <span class="cxm-h num">{it().hint}</span>
        </Show>
        <Show when={hasSub()}>
          <Ic i="i-chev" class="ic s cxm-c" />
        </Show>
        <Show when={it().checked}>
          <Ic i="i-check" class="ic s cxm-chk" />
        </Show>
      </button>
    );
  };

  const Rows = (p: { lines: () => CtxLine[]; inSub: boolean; hl: () => number }) => (
    <For each={p.lines()} keyed={false}>
      {(line, i) => (
        <Show when={line() !== "-"} fallback={<div class="cxm-r" role="separator" />}>
          <Row line={() => line() as CtxItem} i={() => i} inSub={p.inSub} hl={p.hl} />
        </Show>
      )}
    </For>
  );

  return (
    <div class={["cxm-layer", { "cxm-touch": touch }]} ref={(el: HTMLDivElement) => (layer = el)} data-seq={props.seq}>
      <Show when={touch}>
        <div
          class="cxm-scrim"
          aria-hidden="true"
          onClick={() => {
            // The lifting finger's own click (it came down on the row) is never a tap on the scrim.
            if (Date.now() - m.at > 350) closeContextMenu(false);
          }}
        />
      </Show>
      <Show when={touch && preview()}>
        {(pv) => (
          <div class="cxm-pv" ref={(el: HTMLDivElement) => (previewEl = el)} aria-hidden="true" data-kind={m.target?.kind}>
            <div class="cxm-pv-h">
              <span class="cxm-chip cxm-k">{pv().kind}</span>
              <For each={pv().chips ?? []} keyed={false}>
                {(c) => <span class="cxm-chip">{c()}</span>}
              </For>
              <Show when={pv().time}>
                <span class="cxm-chip cxm-t num">{pv().time}</span>
              </Show>
            </div>
            <p class="cxm-pv-t">{pv().title}</p>
            <Show when={pv().excerpt}>
              <p class="cxm-pv-x">{pv().excerpt}</p>
            </Show>
            <Show when={pv().counts?.length}>
              <ul class="cxm-pv-n num">
                <For each={pv().counts ?? []} keyed={false}>
                  {(c) => (
                    <li>
                      <b>{c().value.toLocaleString("en-US")}</b>
                      <span>{c().label}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show when={pv().badge}>
              <span class="cxm-chip cxm-id num">{pv().badge}</span>
            </Show>
          </div>
        )}
      </Show>
      <div
        class="cxm"
        role="menu"
        tabindex="-1"
        aria-label={m.label}
        aria-orientation="vertical"
        data-target={m.target?.kind}
        ref={(el: HTMLDivElement) => (root = el)}
        onKeyDown={(e: KeyboardEvent) => onKey(e, false)}
        onContextMenu={(e: MouseEvent) => e.preventDefault()}
        onPointerLeave={(e: PointerEvent) => {
          if (e.pointerType !== "touch" && sub() === null) setHl(-1);
        }}
      >
        <div class="cxm-rows">
          <Rows lines={shown} inSub={false} hl={hl} />
        </div>
      </div>
      <Show when={!touch && sub() !== null}>
        <div
          class="cxm cxm-sub"
          role="menu"
          tabindex="-1"
          aria-label={asItem(m.lines[sub() ?? -1])?.label ?? ""}
          aria-orientation="vertical"
          ref={(el: HTMLDivElement) => (subEl = el)}
          onKeyDown={(e: KeyboardEvent) => onKey(e, true)}
          onContextMenu={(e: MouseEvent) => e.preventDefault()}
          onPointerEnter={() => clearTimeout(hoverTimer)}
        >
          <div class="cxm-rows">
            <Rows lines={subLines} inSub hl={subHl} />
          </div>
        </div>
      </Show>
    </div>
  );
}
