// The thread's host (UNIFIED_SPEC 7.2, "The lineage panel: closed until opened"; ruling 10; T6): the pane and, when it is
// open, the lineage panel (320px) beside it from 900px of host, or over the pane's end under that. The measure is the
// host, the pane and the panel together, never the window.
//
// The panel is closed in every thread until the member opens it. Opening it with room beside the pane is the member's
// own press, and that press saves the choice on this device (as the board keeps its layout): from then on the panel is
// open in every thread, in any tab, after a reload or a new session, until the member closes it with the control or
// "Hide lineage", which clears the choice. Only a person's own press saves or clears (`isTrusted`). Under 900px a saved
// choice waits, stepped aside; a press there opens the panel over the pane for that moment, with a scrim and the pane
// inert, and saves nothing. Escape, a press on the scrim and "Hide lineage" close it; the focus goes into the panel as it
// opens and back to its control as it closes; a sheet or a menu that is open takes Escape first. When the room goes
// while the panel is beside the pane it steps aside if nobody is in it, and stays, over the pane, with the focus in it.
// An address that ends in `/lineage` opens the panel for that visit and saves nothing.
//
// The pane stays the app's grid child (`section.th`): the panel is drawn inside it, at its end, and beside it the pane's
// column gives the panel its 320px.

import { Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { collapseGhost, expandFrom, type Rect } from "../shell/spatialTransition";
import { morphing } from "../shell/morph";
import { shieldHolder } from "../shell/dragShield";
import { escapeTaken } from "../asks/PinFrame";
import { BESIDE, PANEL_KEY, PANEL_WIDTH, panelMode, pressPanel } from "./lineage";
import type { PanelMode } from "./lineage";
import { composing } from "../shell/inlineRename";
import { typingIn } from "../shell/typing";
import { paneOwnsKey } from "./paneScope";
import { onPark, whileShown } from "./parked";
import { besideGone, coverPane, focusInto, keepOpener, openerNow } from "./besideFocus";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import "./thread-lineage.css";

const store = (): Storage | null => {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
};
const readSaved = () => store()?.getItem(PANEL_KEY) === "1";
const writeSaved = (on: boolean) => {
  try {
    if (on) store()?.setItem(PANEL_KEY, "1");
    else store()?.removeItem(PANEL_KEY);
  } catch {
    // A store that refuses (private mode, full): the choice holds for this page.
  }
};

/** The device's one saved choice, the same in every pane and tab. */
const [saved, setSaved] = createSignal(readSaved(), { ownedWrite: true });
if (typeof window !== "undefined") window.addEventListener("storage", (e) => e.key === PANEL_KEY && setSaved(readSaved()));

export interface ThreadLayout {
  mode: Accessor<PanelMode>;
  /** The lineage's own place under whatever else the side region shows (a file, Find's results, Deliverables and files). */
  under: Accessor<PanelMode>;
  /** The host's width, the pane and the panel together. */
  host: Accessor<number>;
  /** The Lineage control or "Hide lineage" pressed: a person's press (`isTrusted`) saves or clears. */
  press: (e: Event) => void;
  /** Escape, the scrim: closes the panel over the pane (nothing saved or cleared). */
  dismiss: () => void;
  /** The pane's own section, for measuring, and the control the focus goes back to. */
  bind: (section: HTMLElement) => void;
  /** The Lineage control: the thread's head's, or a run's (`run`), each its own; the focus goes back to the one shown. */
  control: (el: HTMLElement, run?: boolean) => void;
  /** The pane is kept out of sight (`parked.ts`): its frames hear no key. */
  parked: Accessor<boolean>;
}

/**
 * The host's state for one pane. `visitOpen`: the address ends in `/lineage` (open for that visit, nothing saved);
 * `onVisitClosed`: the panel was closed by hand while the address said so, so the ending comes off it.
 */
export function useThreadLayout(i: {
  phone: Accessor<boolean>;
  visitOpen: Accessor<boolean>;
  onVisitClosed: () => void;
  /** A file is beside the thread: the one side region shows it, and the lineage steps aside (11.2). */
  fileOpen?: Accessor<boolean>;
  /** Find's linked results are in the side region: the lineage steps aside, as for a file. */
  searchOpen?: Accessor<boolean>;
  /** The thread's Deliverables and files are in the side region (Wave N13): the lineage steps aside, as for Find's results. */
  assetsOpen?: Accessor<boolean>;
  /**
   * Takes the file away, so the lineage can be shown: once its close steps said go on (Office saves first, R-5).
   * Resolves false when they said stay, and the lineage is not opened.
   */
  closeFile?: () => boolean | Promise<boolean>;
  /** The pane is kept out of sight: it has no width to tell, and what was open for this visit alone goes with the visit. */
  parked?: Accessor<boolean>;
}): ThreadLayout {
  const parked = i.parked ?? (() => false);
  const [host, setHost] = createSignal(0, { ownedWrite: true });
  const [visit, setVisit] = createSignal(untrack(i.visitOpen), { ownedWrite: true });
  const [held, setHeld] = createSignal(false, { ownedWrite: true });
  let section: HTMLElement | undefined;
  const controls: { head?: HTMLElement; run?: HTMLElement } = {};
  createEffect(i.visitOpen, (on) => void (on && setVisit(true)));
  onPark(parked, () => (setVisit(false), setHeld(false)));
  const rawMode = () => panelMode({ phone: i.phone(), host: host(), saved: saved(), visit: visit(), held: held() });
  // One side region (DELIVERABLES_UNIFIED_SPEC 11.2): while a file is beside the thread, the lineage steps aside; it
  // comes back when the file closes, as it was.
  const mode = (): PanelMode => (i.assetsOpen?.() ? "closed" : sideShows({ fileOpen: !!i.fileOpen?.(), search: !!i.searchOpen?.(), lineage: rawMode() }) === "lineage" ? rawMode() : "closed");
  const focusIn = () => !!section?.querySelector(".lnp")?.contains(document.activeElement);
  // The room going while the panel is beside the pane: it stays, over the pane, with the focus in it. Read where the
  // width is measured, before it is written (P2-2): once written, the panel beside the pane is gone and the focus with it.
  const measured = (width: number) => {
    // Out of sight it may have none (thread-lineage.css): the width it had stands, so it is laid out as it was the
    // moment it is back.
    if (width <= 0 && untrack(parked)) return;
    if (width < BESIDE && untrack(mode) === "beside" && focusIn()) setHeld(true);
    setHost(width);
  };
  const besideNow = createMemo(() => mode() === "beside");
  createEffect(besideNow, (on) => void (on && setHeld(false)));
  // Let go with the pane, from the hook's own body: a ref callback may not register a cleanup (Solid 2.0 halts the
  // development build on it, CLEANUP_IN_FORBIDDEN_SCOPE, and the production one drops it, leaking the observer).
  let ro: ResizeObserver | undefined;
  onCleanup(() => ro?.disconnect());
  const bind = (el: HTMLElement) => {
    section = el;
    ro?.disconnect();
    ro = undefined;
    if (typeof ResizeObserver === "undefined") return setHost(el.clientWidth);
    ro = new ResizeObserver(() => measured(el.clientWidth));
    ro.observe(el);
    setHost(el.clientWidth);
  };
  const closed = () => {
    if (i.visitOpen()) i.onVisitClosed();
    setHeld(false);
    // Back to its control: the one on screen (the thread's head, or a run's), never one a screen took away (M2).
    queueMicrotask(() => {
      const el = [controls.run, controls.head].find((c) => c?.isConnected && c.offsetParent !== null);
      el?.focus({ preventScroll: true });
    });
  };
  const press = (e: Event) => {
    // Opening the lineage closes the file beside the thread, once its close steps said go on: the lineage under it
    // shows at once if it was open.
    if (i.fileOpen?.()) {
      const trusted = e.isTrusted;
      void Promise.resolve(i.closeFile?.() ?? true).then((ok) => {
        if (!ok) return;
        if (rawMode() !== "closed") return void queueMicrotask(() => section?.querySelector<HTMLElement>(".lnp .lnp-t")?.focus({ preventScroll: true }));
        pressed(trusted);
      });
      return;
    }
    pressed(e.isTrusted);
  };
  const pressed = (trusted: boolean) => {
    const m = rawMode();
    const next = pressPanel({ mode: m, host: host(), saved: saved(), trusted });
    if (next.saved !== saved()) {
      setSaved(next.saved);
      writeSaved(next.saved);
    }
    setVisit(next.visit);
    if (m !== "closed") closed();
    else queueMicrotask(() => section?.querySelector<HTMLElement>(".lnp .lnp-t")?.focus({ preventScroll: true }));
  };
  const dismiss = () => {
    if (mode() !== "over") return;
    setVisit(false);
    closed();
  };
  return { mode, under: rawMode, host, press, dismiss, bind, control: (el, run) => void (run ? (controls.run = el) : (controls.head = el)), parked };
}

/**
 * The panel's place in the pane: beside it, or over its end with a scrim and the rest of the pane inert. Escape closes
 * the panel over the pane unless a sheet or a menu that is open takes it first.
 */
export function LineageFrame(props: { layout: ThreadLayout; children: JSX.Element }): JSX.Element {
  let box: HTMLDivElement | undefined;
  // Over the pane: everything else in the pane is inert while the panel is up.
  // Keyed on a memo (M1): a resize that leaves the panel where it is changes nothing.
  const over = createMemo(() => props.layout.mode() === "over");
  createEffect(over, (over) => (over && box ? coverPane(box) : undefined));
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented || composing(e) || props.layout.mode() !== "over") return;
    // Two threads side by side (Wave N12): only the pane the Escape is meant for closes its panel.
    if (!paneOwnsKey(box, e)) return;
    // A sheet or a menu that is open takes Escape first.
    if (document.querySelector('[role="menu"]:not([data-closed]), [role="dialog"][aria-modal="true"]:not([data-closed]), dialog[open]')) return;
    e.preventDefault();
    props.layout.dismiss();
  };
  whileShown(props.layout.parked, () => {
    if (typeof document === "undefined") return;
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  });
  return (
    <Show when={props.layout.mode() !== "closed"}>
      <Show when={props.layout.mode() === "over"}>
        <div class="lnp-scrim" aria-hidden="true" onClick={() => props.layout.dismiss()} />
      </Show>
      <div class="lnp" ref={(el) => (box = el)} data-mode={props.layout.mode()} style={{ width: `${PANEL_WIDTH}px` }}>
        {props.children}
      </div>
    </Show>
  );
}

// ------------------------------------------------------------------------------------- a file beside the thread

export { sideShows, panelWidth, fileMode, searchMode, assetsMode, FILE_PANEL } from "./sidePanel";
import { sideShows, panelWidth, fileMode, searchMode, assetsMode, FILE_PANEL } from "./sidePanel";

const readWidth = (): number => {
  try {
    const v = Number(store()?.getItem(FILE_PANEL.key));
    return v > 0 ? v : FILE_PANEL.default;
  } catch {
    return FILE_PANEL.default;
  }
};
/** The panel's width, as the sidebar's is: it follows every move; kept on this device (`dl.panel`) on release or a key step. */
const [fileWidth, setFileWidthNow] = createSignal(readWidth(), { ownedWrite: true });
/**
 * The width the pane makes room for (`--dl-w`, the reading column beside the panel): the panel's, except mid-drag,
 * where it stays at the drag's start until the edge is let go. Moving the pane's padding every frame laid out the whole
 * pane, its turns and a sheet's grid each time, 300 ms and more a frame; the panel alone resizes in well under one
 * (itm_01MAAJN9XPYPKJ6D4Q9CAQK13V, waves/active #38683).
 */
const [fileWidthSettled, setFileWidthSettled] = createSignal(untrack(fileWidth), { ownedWrite: true });
/** Keeps the width for this device: once a drag is let go or a key steps it, never on every move. */
const saveFileWidth = (w: number) => {
  try {
    store()?.setItem(FILE_PANEL.key, String(w));
  } catch {
    // Kept for this page.
  }
};
const setFileWidth = (w: number) => {
  setFileWidthNow(w);
  setFileWidthSettled(w);
  saveFileWidth(w);
};
export { fileWidth, fileWidthSettled };

/**
 * The file beside the thread: the thread's one side region (11.2), placed at the pane's end. Its start edge is a
 * separator (`role="separator"`, its width as its value): dragged, or moved 16 at a time with the arrow keys. Under
 * 900px of host it lies over the pane's end with a scrim, and Escape closes it. Expanded in place, Escape goes back to
 * the Side Panel. Over the pane or Expanded, the rest of the pane is inert and the focus comes into the file; however it
 * is closed, the focus goes back to what opened it (`besideFocus.ts`).
 */
export function FileFrame(props: {
  host: Accessor<number>;
  phone: boolean;
  /** Closes the file once its close steps said go on (Office saves first, R-5); resolves false when they said stay. */
  onClose: () => boolean | Promise<boolean>;
  /** The file is Expanded (or in Compare) over the thread's pane, in place: no separator, the pane's whole width. */
  expanded?: boolean;
  /** Expanded in place goes back to the Side Panel (from Compare, once its close steps said go on). */
  onCollapse?: () => void | Promise<void>;
  /** The thread has nothing in it yet: closed over it with no known opener, the focus is its message box's. */
  empty: boolean;
  children: JSX.Element;
}): JSX.Element {
  const opener = typeof document !== "undefined" ? openerNow() : null;
  let box: HTMLDivElement | undefined;
  const width = () => panelWidth(fileWidth(), props.host());
  const m = () => (props.expanded ? "expanded" : fileMode(props.host(), props.phone));
  // A pane not measured yet (0) says "over" for a moment: on a desktop nothing is taken from the thread for it.
  const covers = createMemo(() => (m() === "beside" ? false : props.phone || !!props.expanded || props.host() > 0 ? true : null));
  const covering = () => covers() === true;
  // Whether it has stood beside the pane: from there on, covering it is a turn (a window narrowed, Expanded), no opening.
  let stood = false;
  createEffect(covers, (on) => {
    if (on === false) stood = true;
    if (!on || !box) return;
    focusInto(box, stood);
    return coverPane(box);
  });
  // As it last stood, for once the frame is gone.
  let overEmpty = false;
  createEffect(
    () => covering() && props.empty,
    (on) => void (overEmpty = on),
  );
  onSettled(() => {
    const pane = box?.parentElement;
    if (!pane) return;
    keepOpener(pane, opener);
    // Once what was inert is not, and the frame is off the page (or the next file's is on it).
    return () => queueMicrotask(() => besideGone(pane, overEmpty));
  });
  const close = () => props.onClose();
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented || composing(e) || m() === "beside") return;
    if (!paneOwnsKey(box, e)) return;
    // Expanded in place steps back to the Side Panel, as "Back to the thread" does; a field, a toast and anything open
    // over the file keep their own Escape.
    if (m() === "expanded") {
      if (typingIn(e.target, { anyField: true }) || escapeTaken(e, box)) return;
      e.preventDefault();
      return void props.onCollapse?.();
    }
    if (document.querySelector('[role="menu"]:not([data-closed]), [role="dialog"][aria-modal="true"]:not([data-closed]), dialog[open]')) return;
    e.preventDefault();
    void close();
  };
  if (typeof document !== "undefined") {
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  }
  // A drag of the start edge: drawn at most once a frame (only the last move before a paint is ever seen), kept once
  // let go. Once it moves, the shell's drag shield (dragShield.tsx) keeps the resize pointer and keeps the file's
  // own frame (an HTML view, a PDF, an Office file) from taking the pointer mid-drag.
  type Drag = { x: number; w: number; el: HTMLElement; id: number; moved: boolean };
  let drag: Drag | null = null;
  let lastX = 0;
  // This panel's own hold on the shield: hiding it never hides the sidebar's, should both be dragged at once.
  const shieldDrag = shieldHolder();
  // Mid-drag the file's surface keeps the width it had at the press (`--dl-hold`, thread-lineage.css): the panel's edge
  // follows the pointer, its contents are laid out again once, on release. A surface that resized every frame restyled
  // all of it each time in Safari's engine (a query container), 300 ms and more a frame beside a sheet (#38683).
  const [held, setHeld] = createSignal<number | null>(null, { ownedWrite: true });
  let raf = 0;
  // The start edge moves with the pointer: left widens.
  const at = (d: Drag, x: number) => panelWidth(d.w + (d.x - x), props.host());
  const drop = () => {
    if (raf) cancelAnimationFrame(raf);
    raf = 0;
  };
  const draw = () => {
    raf = 0;
    if (drag) setFileWidthNow(at(drag, lastX));
  };
  // Only the pointer that pressed the grip moves or ends its drag (a second finger on an iPad never does), heard on the
  // window before anything under it, as the sidebar's edge hears its own.
  const mine = (e: PointerEvent): boolean => !!drag && e.pointerId === drag.id;
  const onMove = (e: PointerEvent) => {
    if (!drag || !mine(e)) return;
    lastX = e.clientX;
    if (!drag.moved && Math.abs(lastX - drag.x) <= 1) return;
    if (!drag.moved) {
      shieldDrag(true);
      setHeld(drag.el.parentElement?.clientWidth ?? null);
    }
    drag.moved = true;
    if (!raf) raf = requestAnimationFrame(draw);
  };
  /** The drag over: let go (its last move drawn now, and kept), or cancelled or torn down (what is drawn is kept). */
  const stop = (letGo: boolean) => {
    const d = drag;
    drop();
    window.removeEventListener("pointermove", onMove, true);
    window.removeEventListener("pointerup", onUp, true);
    window.removeEventListener("pointercancel", onCancel, true);
    if (!d) return;
    drag = null;
    shieldDrag(false);
    setHeld(null);
    try {
      if (d.el.hasPointerCapture?.(d.id)) d.el.releasePointerCapture(d.id);
    } catch {
      // Already let go.
    }
    if (!d.moved) return;
    const w = letGo ? at(d, lastX) : untrack(fileWidth);
    if (letGo) setFileWidthNow(w);
    // The pane makes room for the panel once, now the drag is over (cancelled too: what is drawn is kept).
    setFileWidthSettled(w);
    saveFileWidth(w);
  };
  const onUp = (e: PointerEvent) => {
    if (mine(e)) stop(true);
  };
  const onCancel = (e: PointerEvent) => {
    if (mine(e)) stop(false);
  };
  onSettled(() => () => stop(false));
  // In place, the Side Panel going Expanded grows out of the box it stood in, and Expanded going back to the Side Panel
  // leaves a silhouette shrinking onto it (Wave N9b): the same surface, never re-claimed, so `SharedSurface` plays
  // nothing of its own here. Where the panel last stood is kept as it is laid out (read before a toggle's new layout is
  // observed): its own size, and what moves it without resizing it (the app's sidebar shown, hidden or dragged, a
  // banner above, the window), and each toggle's end; a resize drag never plays.
  let dlp: HTMLDivElement | undefined;
  let lastBox: Rect | null = null;
  /**
   * The panel's box as laid out: a move still playing on it (an expansion's nudge, `translate3d`) taken out, so a size
   * observed mid-move is never kept 24px off where the panel stands.
   */
  const laidOut = (el: HTMLElement): Rect => {
    const r = el.getBoundingClientRect();
    let dx = 0;
    let dy = 0;
    const t = getComputedStyle(el).transform;
    if (t && t !== "none") {
      try {
        const m = new DOMMatrixReadOnly(t);
        dx = m.m41;
        dy = m.m42;
      } catch {
        // An unreadable transform: the box as drawn.
      }
    }
    return { top: r.top - dy, left: r.left - dx, width: r.width, height: r.height };
  };
  onSettled(() => {
    if (!dlp) return;
    const el = dlp;
    const read = () => {
      const r = laidOut(el);
      if (r.width > 0 && r.height > 0) lastBox = r;
    };
    read();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(read);
    if (ro) {
      // The panel, the layout it sits in (the panel's own width is held while the thread beside it gives way), and the
      // app's frame (the sidebar's column changes its width, and so where the layout starts).
      const seen = new Set<Element>();
      for (const t of [el, el.parentElement, el.closest(".app") ?? document.documentElement]) {
        if (!t || seen.has(t)) continue;
        seen.add(t);
        ro.observe(t);
      }
    }
    window.addEventListener("resize", read, { passive: true });
    return () => {
      ro?.disconnect();
      window.removeEventListener("resize", read);
    };
  });
  createEffect(
    () => !!props.expanded,
    (expanded, was) => {
      // Never while the panel's width is held by a resize (#43650's drag hold): that is the drag's own motion.
      if (was === undefined || expanded === was || !dlp || drag || held() !== null) return;
      const from = lastBox;
      const to = laidOut(dlp);
      if (!(to.width > 0 && to.height > 0)) return;
      // Where it stands now is where the next toggle starts, whether or not an observer has seen it since.
      lastBox = to;
      // Carried there already, as one move with its picture (`shell/morph.ts`): never shown twice.
      if (!from || morphing()) return;
      if (expanded) expandFrom(dlp, from, { defer: false });
      else collapseGhost(from, to);
    },
  );
  return (
    <>
      <Show when={m() === "over"}>
        <div class="lnp-scrim dlp-scrim" aria-hidden="true" onClick={() => void close()} />
      </Show>
      <div
        class="dlp"
        ref={(el: HTMLDivElement) => ((box = el), (dlp = el))}
        tabindex={covering() ? -1 : undefined}
        data-mode={m()}
        data-dragging={held() !== null ? "" : undefined}
        style={{ width: m() === "expanded" ? "100%" : m() === "over" ? `min(100%, ${width()}px)` : `${width()}px`, "--dl-hold": held() !== null ? `${held()}px` : undefined }}
      >
        <Show when={m() === "beside"}>
          <div
            class="dlp-grip"
            role="separator"
            aria-orientation="vertical"
            aria-label={t("thread.assets.panelWidth")}
            aria-valuemin={FILE_PANEL.least}
            aria-valuemax={panelWidth(FILE_PANEL.most, props.host())}
            aria-valuenow={width()}
            tabindex={0}
            onPointerDown={(e) => {
              // A second pointer (another finger, a pen beside the mouse) never takes over a drag under way, as on the
              // sidebar's edge.
              if (e.button !== 0 || drag) return;
              const el = e.currentTarget as HTMLElement;
              drag = { x: e.clientX, w: width(), el, id: e.pointerId, moved: false };
              lastX = e.clientX;
              try {
                el.setPointerCapture(e.pointerId);
              } catch {
                // A synthetic press holds nothing: the window's listeners still follow it.
              }
              window.addEventListener("pointermove", onMove, true);
              window.addEventListener("pointerup", onUp, true);
              window.addEventListener("pointercancel", onCancel, true);
              e.preventDefault();
            }}
            onKeyDown={(e) => {
              const d = e.key === "ArrowLeft" ? FILE_PANEL.step : e.key === "ArrowRight" ? -FILE_PANEL.step : 0;
              if (!d) return;
              e.preventDefault();
              setFileWidth(panelWidth(width() + d, props.host()));
            }}
          />
        </Show>
        {props.children}
      </div>
    </>
  );
}

// ------------------------------------------------------------------------------------- Find's linked results

/**
 * Find's linked results in the thread's one side region (wiki engineering/in-thread-search §1.2): the lineage's 320px
 * panel beside the pane from 900px of host, over its end with a scrim under that, and a sheet from the foot on a
 * phone. Escape and the scrim close it unless a sheet or a menu that is open takes Escape first; the Find bar's own
 * Escape closes Find, and the panel with it.
 */
export function SearchFrame(props: { host: Accessor<number>; phone: boolean; onClose: () => void; children: JSX.Element }): JSX.Element {
  const m = () => searchMode(props.host(), props.phone);
  let box: HTMLDivElement | undefined;
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented || composing(e) || m() === "beside") return;
    if (!paneOwnsKey(box, e)) return;
    if (document.querySelector('[role="menu"]:not([data-closed]), [role="dialog"][aria-modal="true"]:not([data-closed]), dialog[open]')) return;
    if (e.target instanceof Element && e.target.closest(".tf-bar")) return;
    e.preventDefault();
    props.onClose();
  };
  if (typeof document !== "undefined") {
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  }
  return (
    <>
      <Show when={m() !== "beside"}>
        <div class="lnp-scrim tf-scrim" aria-hidden="true" onClick={() => props.onClose()} />
      </Show>
      <div class="lnp tf-frame" ref={(el) => (box = el)} data-mode={m()} role="complementary" aria-label={t("thread.assets.linkedResults")} style={m() === "sheet" ? undefined : { width: `${PANEL_WIDTH}px` }}>
        {props.children}
      </div>
    </>
  );
}

// ------------------------------------------------------------------------------------- Deliverables and files

/**
 * The thread's Deliverables and files (Wave N13, waves/active #38323 §3.B) in the one side region, as Find's linked
 * results stand: 320px beside the pane from 900px of host, over its end with a scrim under that, and a sheet from the
 * foot on a phone. Escape and the scrim close it over the pane unless a sheet or a menu that is open takes Escape
 * first; the focus goes back to what opened it.
 */
export function AssetsFrame(props: { host: Accessor<number>; phone: boolean; onClose: () => void; id?: string; children: JSX.Element }): JSX.Element {
  const m = () => assetsMode(props.host(), props.phone);
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
    if (document.querySelector('[role="menu"]:not([data-closed]), [role="dialog"][aria-modal="true"]:not([data-closed]), dialog[open]')) return;
    // Beside the pane Escape closes it only from inside it: elsewhere the key is the pane's own.
    if (m() === "beside" && !(e.target instanceof Element && e.target.closest(".te-assets"))) return;
    e.preventDefault();
    props.onClose();
  };
  if (typeof document !== "undefined") {
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  }
  return (
    <>
      <Show when={m() !== "beside"}>
        <div class="lnp-scrim te-scrim" aria-hidden="true" onClick={() => props.onClose()} />
      </Show>
      <div class="lnp te-assets" id={props.id} data-mode={m()} role="complementary" aria-label={t("thread.assets.title")} style={m() === "sheet" ? undefined : { width: `${PANEL_WIDTH}px` }}>
        {props.children}
      </div>
    </>
  );
}
