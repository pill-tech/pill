// The computer use preview (UNIFIED_SPEC 7.3; C5 to C7): one small live picture of the screen this thread has, in the
// thread's slot row. The form is chosen by the pane's width, never the window's: the Tile on a fine pointer where the
// end gutter beside the reading column holds it (216px, 16px to the column, 16px to the edge: 248px), the Wide strip
// from 520px otherwise (and from 520px up on a coarse pointer), the Narrow strip under 520px, and on the phone a fold of
// its own. All share one top edge, 8px under the bar's rule. A pane too short for its form draws the form as its bar
// (the short-pane rule: 256px for a Tile, 310px while a stop waits, on any machine), and the member can minimize to the
// bar too.
//
// Fed by `CuaPipFrameEvent` alone, under the client's three rules for distance: the newest frame is drawn and none is
// queued, a frame whose `seq` is not higher than the last drawn is dropped, and no frame's age is worked out from the
// machine's clock. The same code path draws a screen on this computer and on another machine, in CU's own words: the app
// in the head (the machine only where no app is known) and "Offline" in the pill (Hive's A13). The machine is named
// where CU names it: in the picture's name, and in the line under a stop that waits.
//
// Two stops, never mixed: "Stop computer use" frees the screen and the turn goes on (`thread.cua_stop`); "Stop" at the
// live end ends the turn. The enlarged view is a plain element with `role="dialog"` and `aria-modal="false"`: it opens
// and closes by keyboard, and the focus returns to what opened it.
//
// The floating Tile can be moved on a fine pointer (NI-P4): its head drags it anywhere inside the pane, 8px kept from
// every edge; Dock (or a double-click on the head) puts it back. The same drag moves a metered session's live preview
// (`LiveSessionPreview.tsx`), so both floats behave as one.
//
// Where the hub and the machine take it (`takeover`), the enlarged view is where the owner takes the desktop over from its
// agent and drives it: the picture hears them (`cuaScreen.ts`), and the view is a cloud sandbox's screen's (`.lsp-big`), its
// status, buttons and stage. Any other form says who drives, and hands back. Without it every form is what it was.

import { Show, createEffect, createMemo, createSignal, flush, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { onCuaPip } from "../sync";
import { Ic } from "../ui";
import { FOLD_SLOT_PAD, fitBand, fits, foldSecond, formFor, headOf, liveBarH, nextFrame, screenName, stopCuaWord, stopWaitLine, tileEnd, usableGutter, viewportEndRoom } from "./cua";
import type { Band, Frame } from "./cua";
import { DRAG_EDGE, clampDrag, docked, dragStarted } from "./liveSession";
import type { Offset } from "./liveSession";
import { controlSaid } from "./cuaTakeover";
import type { CuaTakeover } from "./cuaTakeover";
import { createCuaScreen } from "./cuaScreen";
import { isApplePlatform } from "../shell/newShortcut";
import { onKeys } from "../shell/viewport";
import { detachMiniPill } from "../shell/splitPane";
import { sizesDrawn } from "../appearance/active";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import { saidStep } from "./actionLanguage";
import { actionsTranslated } from "./actionWords";
import "./cua-preview.css";

export interface CuaPreviewProps {
  thread: string;
  /** This thread holds the screen now: frames draw only while it does, and its lease's end takes the preview down. */
  active: boolean;
  /** The driven machine's name, and whether it is this computer (never on a phone). */
  machine: string;
  here: boolean;
  /** The machine lost the hub while this thread has its screen, or this device has no network. */
  offline: boolean;
  /** This app lost the hub: the picture stands at half strength. */
  reconnecting: boolean;
  /** "Stop computer use" pressed and on its way; `stopWaits`: kept by the hub for a machine that is away. */
  stopping: boolean;
  stopWaits: boolean;
  onStop: () => void;
  /** The pane's width and the room between the header and the foot, in px; a coarse pointer; the phone. */
  pane: number;
  room: number;
  coarse: boolean;
  phone: boolean;
  /** The step it is on, in words, while no frame has said one. */
  step?: string;
  /** The driven machine is not the one the thread runs on: the head names it beside the app. */
  elsewhere?: boolean;
  /** The end gutter beside the reading column, in px: the Tile stands in it, out of flow, and moves nothing. */
  gutter?: number;
  /** The band the enlarged view lies over, in the slot row's coordinates: from its top to the foot's, across the pane. */
  band?: Band;
  /** Measures the pane again, at once: called as the enlarged view opens, so its band is the live page's. */
  onBeforeExpand?: () => void;
  /** A metered session's bar stands under this preview in the slot row (`LiveSessionPreview`, `underCua`). */
  liveBar?: boolean;
  /** The desktop taken over from its agent and handed back (`cuaTakeover.ts`). */
  takeover?: CuaTakeover;
  /** The driven machine runs macOS. */
  toMac?: boolean;
}

/** A step's line under a picture as it is drawn: the machine keeps it in English, where it is shown as it came. */
export const stepSaid = (summary: string): string => (summary && actionsTranslated() ? saidStep(summary, "running", { category: "browser" }) : summary);

/** The newest frame of a thread, while it holds the screen: a newer `seq` replaces it, an older one is dropped. */
export function useFrames(thread: () => string, active: () => boolean): () => Frame | null {
  const [frame, setFrame] = createSignal<Frame | null>(null, { ownedWrite: true });
  let last: Frame | null = null;
  // Keyed on a memo (P1-1): an effect re-runs whenever what it reads is written, compared or not, and `active` moves
  // with every row and step of the thread. Only the thread or the hold changing subscribes again and clears the frame.
  const key = createMemo(() => (active() ? thread() : null));
  createEffect(
    key,
    (id) => {
      last = null;
      setFrame(null);
      if (!id) return;
      let off: (() => void) | undefined;
      try {
        off = onCuaPip((f) => {
          const next = nextFrame(last, f, id);
          if (!next) return;
          last = next;
          setFrame(next);
        });
      } catch {
        // Not started yet: no frames to hear.
      }
      return () => off?.();
    },
  );
  return frame;
}

/**
 * The floating Tile's drag, on a fine pointer only: pressed on its head and moved past a few px, it follows the pointer,
 * held inside its pane with `DRAG_EDGE` kept on every side (`clampDrag`); `dock` puts it back. Off (`enabled` false: a
 * strip, a fold, a bar, a finger) it is docked. The window resizing holds the Tile inside the pane again.
 */
export function useTileDrag(enabled: Accessor<boolean>, el: () => HTMLElement | undefined): {
  offset: Accessor<Offset>;
  dragging: Accessor<boolean>;
  moved: Accessor<boolean>;
  dock: () => void;
  onPointerDown: (e: PointerEvent) => void;
  style: () => Record<string, string>;
} {
  const [offset, setOffset] = createSignal<Offset>({ x: 0, y: 0 }, { ownedWrite: true });
  const [dragging, setDragging] = createSignal(false, { ownedWrite: true });
  const on = createMemo(() => enabled());
  createEffect(on, (yes) => void (!yes && setOffset({ x: 0, y: 0 })));
  /** The Tile's docked box and its pane's, as drawn now. */
  const boxes = () => {
    const tile = el();
    const pane = tile?.closest<HTMLElement>(".th.pane");
    if (!tile || !pane) return null;
    const r = tile.getBoundingClientRect();
    const o = offset();
    const p = pane.getBoundingClientRect();
    return { box: { left: r.left - o.x, top: r.top - o.y, width: r.width, height: r.height }, bounds: { left: p.left, top: p.top, width: p.width, height: p.height } };
  };
  const hold = (want: Offset) => {
    const b = boxes();
    if (!b) return;
    const next = clampDrag(want, b.box, b.bounds, DRAG_EDGE);
    const was = offset();
    if (next.x !== was.x || next.y !== was.y) setOffset(next);
  };
  // The drag on its way: its listeners go with it, and with the preview (an unmount mid-drag leaves none behind).
  let ending: (() => void) | null = null;
  const onPointerDown = (e: PointerEvent) => {
    if (!on() || e.button !== 0 || e.pointerType === "touch" || ending) return;
    if (e.target instanceof Element && e.target.closest("button, a, input, [role='radio'], [role='tab']")) return;
    const start = { x: e.clientX, y: e.clientY, from: offset() };
    const target = e.currentTarget as HTMLElement;
    const pointer = e.pointerId;
    let live = false;
    const move = (m: PointerEvent) => {
      if (m.pointerId !== pointer) return;
      // Turned off mid-drag (the form changed): the drag ends where it is, never written again.
      if (!on()) return up();
      const dx = m.clientX - start.x;
      const dy = m.clientY - start.y;
      if (!live && !dragStarted(dx, dy)) return;
      if (!live) {
        live = true;
        setDragging(true);
        try {
          target.setPointerCapture(pointer);
        } catch {
          // Released already: the window's events still follow it.
        }
      }
      m.preventDefault();
      hold({ x: start.from.x + dx, y: start.from.y + dy });
    };
    const end = (m: PointerEvent) => void (m.pointerId === pointer && up());
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      ending = null;
      if (live) setDragging(false);
    };
    ending = up;
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  };
  onCleanup(() => ending?.());
  const again = () => void (!docked(offset()) && hold(offset()));
  if (typeof window !== "undefined") {
    window.addEventListener("resize", again);
    onCleanup(() => window.removeEventListener("resize", again));
  }
  // The pane or the slot row moving without the window (the sidebar put away or back, a side panel opened): a moved
  // Tile is held inside the pane again.
  if (typeof ResizeObserver !== "undefined") {
    const ro = new ResizeObserver(() => again());
    createEffect(on, (yes) => {
      ro.disconnect();
      const tile = el();
      if (!yes || !tile) return;
      const pane = tile.closest<HTMLElement>(".th.pane");
      if (pane) ro.observe(pane);
      if (tile.parentElement) ro.observe(tile.parentElement);
    });
    onCleanup(() => ro.disconnect());
  }
  return {
    offset,
    dragging,
    moved: () => !docked(offset()),
    dock: () => setOffset({ x: 0, y: 0 }),
    onPointerDown,
    style: (): Record<string, string> => (docked(offset()) ? {} : { transform: `translate(${offset().x}px, ${offset().y}px)` }),
  };
}

export function CuaPreview(props: CuaPreviewProps): JSX.Element {
  const frame = useFrames(
    () => props.thread,
    () => props.active,
  );
  const [minimized, setMinimized] = createSignal(false, { ownedWrite: true });
  const [big, setBig] = createSignal(false, { ownedWrite: true });
  const [foldOpen, setFoldOpen] = createSignal(false, { ownedWrite: true });
  // Another thread opened in the pane: its own preview, docked.
  createEffect(
    () => props.thread,
    (_, was) => {
      if (was === undefined) return;
      setMinimized(false);
      setBig(false);
      setFoldOpen(false);
      drag.dock();
    },
  );
  // The room from the slot row's end edge to the viewport's: the gutter the thread measures is held to it, so a Tile
  // never stands under 16px from the window's edge whatever the pane's own box says.
  const [toEnd, setToEnd] = createSignal<number | undefined>(undefined, { ownedWrite: true });
  // The slot row's place in the pane as it is now (its offsetLeft), for the enlarged view's box.
  const [slotLeft, setSlotLeft] = createSignal<number | undefined>(undefined, { ownedWrite: true });
  let rootEl: HTMLElement | undefined;
  const measureEnd = () => {
    const slot = rootEl?.isConnected ? rootEl.parentElement : null;
    if (!slot || typeof document === "undefined") return;
    if (slot.offsetParent && slot.offsetLeft !== slotLeft()) setSlotLeft(slot.offsetLeft);
    const vw = document.documentElement.clientWidth || window.innerWidth;
    const next = viewportEndRoom(slot.getBoundingClientRect(), vw, getComputedStyle(slot).direction === "rtl");
    if (next !== undefined && next !== toEnd()) setToEnd(next);
  };
  createEffect(
    () => [props.pane, props.gutter, props.band?.left, props.active] as const,
    () => void queueMicrotask(measureEnd),
  );
  const bigBox = () => fitBand(props.band, slotLeft() === undefined ? undefined : { slotLeft: slotLeft()!, pane: props.pane });
  if (typeof window !== "undefined") {
    window.addEventListener("resize", measureEnd);
    onCleanup(() => window.removeEventListener("resize", measureEnd));
  }
  const gutter = () => usableGutter(props.gutter, toEnd());
  // The reading width decides it too (`formFor` reads `metrics()`).
  const form = createMemo(() => (sizesDrawn(), formFor({ pane: props.pane, coarse: props.coarse, phone: props.phone, gutter: gutter() })));
  // The phone's fold, opened (`.cua-fold`, `cua-preview.css`): its own 8px above its line, the picture 8px under it,
  // gutter to gutter at 16 to 10, then 8px and the step's one small line (16px), 12px and the rule. Past its line that is
  // the picture and 52px: 8 + 16 + 12 + FOLD_SLOT_PAD (the 8px above the line and the 8px above the picture).
  // With "Expand" beside the line, its foot is a tap tall (44px).
  const offered = () => props.takeover?.offered() === true;
  const held = () => props.takeover?.held() === true;
  /** The owner's alone to take over and hand back: anyone else reads who drives. */
  const may = () => props.takeover?.owner() === true;
  /** On the computer that is driven a compact form offers it too: its enlarged picture would be of the screen it is on. */
  const atHand = () => props.here && offered() && may() && !held();
  const foldH = () => Math.round((Math.max(0, props.pane - 32) * 10) / 16) + 8 + (offered() ? 44 : 16) + 12 + FOLD_SLOT_PAD;
  // A session's bar under it takes its height from the messages too (68px under the phone's fold): counted, so an
  // opened fold or a strip never leaves them under 240px. The Tile stands in the gutter beside it, never over it.
  const below = () => (props.liveBar && form() !== "tile" ? liveBarH({ coarse: props.coarse, phone: props.phone }) : 0);
  const room = () => fits({ form: form(), room: props.room - below(), stopWaits: props.stopWaits || (((held() && may()) || atHand()) && form() !== "fold"), coarse: props.coarse, foldH: foldH() });
  const asBar = () => form() !== "fold" && (minimized() || !room());
  // The Tile moves on a fine pointer; every other form stays where the slot row puts it.
  let tileEl: HTMLDivElement | undefined;
  const drag = useTileDrag(
    () => form() === "tile" && !asBar() && !props.coarse,
    () => tileEl,
  );
  // The phone's fold says the machine on a line of its own: its head names the app alone.
  const head = () => headOf(frame()?.app ?? "", props.machine, props.elsewhere === true && form() !== "fold");
  const name = () => screenName(props.machine, props.here);
  const second = () => foldSecond(head(), props.machine, props.here);
  // The line under a compact picture: the step, or in its place who drives.
  const line = () => (held() ? controlSaid(props.takeover!) : stepSaid(frame()?.label || props.step || ""));
  /** A person's control is said in the text's own tone; a step is quiet. */
  const lineClass = () => (held() ? "cua-line one" : "cua-line one q");
  const pill = () => (props.reconnecting ? t("thread.cua.reconnecting") : props.offline ? t("thread.cua.offline") : "");
  let opener: HTMLElement | undefined;
  let bigEl: HTMLDivElement | undefined;
  const openBig = (from: HTMLElement) => {
    opener = from;
    // Measured again from the page as it is, so the view never opens on a band an earlier layout left.
    props.onBeforeExpand?.();
    measureEnd();
    setBig(true);
    queueMicrotask(() => bigEl?.querySelector<HTMLElement>(".cua-big-x")?.focus({ preventScroll: true }));
  };
  // `byHand`: closed by the member's own X or Escape, a handler, where the preview under the view (inert while it is
  // open) is drawn again at once so the focus can go back to it. Never flushed from an effect (the lease's end).
  const closeBig = (byHand = true) => {
    setBig(false);
    if (byHand) flush();
    props.takeover?.letGo();
    queueMicrotask(() => opener?.isConnected && opener.focus({ preventScroll: true }));
  };
  // The enlarged view goes with the lease, and the focus with it back to the preview.
  const holding = createMemo(() => props.active);
  createEffect(holding, (on) => void (!on && big() && closeBig(false)));
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && big() && !e.defaultPrevented) {
      e.preventDefault();
      closeBig();
    }
  };
  if (typeof document !== "undefined") {
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  }
  const stop = () => (
    <button
      type="button"
      class="btn cua-stop"
      aria-disabled={props.stopping ? "true" : undefined}
      aria-busy={props.stopping ? "true" : undefined}
      onClick={() => !props.stopping && props.onStop()}
    >
      {props.stopping ? t("thread.cua.stopping") : stopCuaWord()}
    </button>
  );
  const waits = () => (
    <Show when={props.stopWaits}>
      <p class="cua-wait q" role="status">
        {stopWaitLine(props.machine)}
      </p>
    </Show>
  );
  // The live screen taken out to the floating mini pill (Wave N12): it keeps showing there on every screen.
  const detach = () => (
    <button type="button" class="ib cua-det" aria-label={t("thread.cua.detach")} title={t("thread.cua.detach")} onClick={() => detachMiniPill(props.thread)}>
      <Ic i="i-open" class="ic s" />
    </button>
  );
  const pillEl = () => (
    <Show when={pill()}>
      <span class="cua-pill" role="status">
        {pill()}
      </span>
    </Show>
  );
  // ── Taken over ──
  // Driven here, in the enlarged view, over a picture there is something to point at on: none of no size.
  const drawn = () => !!frame() && frame()!.width > 0 && frame()!.height > 0;
  const driving = createMemo(() => big() && drawn() && props.takeover?.mine() === true && !pill());
  const screen = createCuaScreen({
    driving,
    frame,
    img: () => bigEl?.querySelector<HTMLImageElement>(".cua-pic-big>img"),
    label: name,
    toMac: () => props.toMac === true,
    mac: isApplePlatform(),
    send: (event) => props.takeover?.input(event),
    leaves: () => bigEl?.querySelector<HTMLElement>(".lsp-takeover")?.focus({ preventScroll: true }),
  });
  // The screen has the keys as it is taken, never from a composer the member writes in; the button as it goes back.
  createEffect(driving, (on, was) => {
    const at = document.activeElement;
    if (on ? !at || at === document.body || bigEl?.contains(at) : was && big() && (!at || at === document.body || screen.host.contains(at))) {
      queueMicrotask(() => (on ? screen.focus() : bigEl?.querySelector<HTMLElement>(".lsp-takeover")?.focus({ preventScroll: true })));
    }
  });
  // One button, the same node either way. On its way it says so; it waits for a picture to take, and never to hand back.
  const cannotTake = () => props.takeover?.asking() != null || (!held() && (!drawn() || !!pill()));
  const takeoverBtn = () => (
    <Show when={offered() && may()}>
      <Show when={props.takeover!.elsewhere()}>
        <button type="button" class="btn cua-here" aria-disabled={!props.takeover!.can() ? "true" : undefined} onClick={() => props.takeover!.take()}>
          {t("thread.live.takeOver")}
        </button>
      </Show>
      <button type="button" class="btn lsp-takeover" data-taken={held() && !props.takeover!.elsewhere() ? "" : undefined} aria-disabled={cannotTake() ? "true" : undefined} aria-busy={props.takeover!.asking() ? "true" : undefined} onClick={() => !cannotTake() && (held() ? props.takeover!.handBack() : props.takeover!.take())}>
        {t(props.takeover!.asking() === "human" && !held() ? "thread.live.takingOver" : held() ? "thread.live.handBack" : "thread.live.takeOver")}
      </button>
    </Show>
  );
  // From any compact form too, at one tap; none while nobody holds it.
  const handBackBtn = () => (
    <Show when={(held() && may()) || atHand()}>
      <button type="button" class="btn lsp-takeover" data-taken={held() && !props.takeover!.elsewhere() ? "" : undefined} aria-disabled={props.takeover!.asking() ? "true" : undefined} aria-busy={props.takeover!.asking() ? "true" : undefined} onClick={() => (held() ? props.takeover!.handBack() : props.takeover!.take())}>
        {t(held() ? "thread.live.handBack" : props.takeover!.asking() === "human" ? "thread.live.takingOver" : "thread.live.takeOver")}
      </button>
    </Show>
  );
  // On the computer that is driven: its own window, brought to the front to work in.
  const frontBtn = () => (
    <Show when={props.here && props.takeover?.mine() && frame()?.target === "window"}>
      <button type="button" class="btn cua-front" onClick={() => props.takeover!.input({ kind: "focus_target" })}>
        {t("thread.cua.bringToFront")}
      </button>
    </Show>
  );
  // A finger's: raises the keyboard over the screen, and puts it away again (`LiveSessionPreview.tsx`).
  const keysShown = () => typeof document !== "undefined" && document.documentElement.hasAttribute("data-u-kb");
  const [keysUp, setKeysUp] = createSignal(keysShown(), { ownedWrite: true });
  onCleanup(onKeys((k) => setKeysUp(k.up)));
  let pressedOver: boolean | undefined;
  const keyboardBtn = () => (
    <Show when={props.coarse && driving()}>
      <button
        type="button"
        class="btn lsp-keys"
        aria-pressed={keysUp() ? "true" : "false"}
        onPointerDown={() => void (pressedOver = keysShown())}
        onClick={() => {
          screen.keyboard(!(pressedOver ?? keysShown()));
          pressedOver = undefined;
        }}
      >
        {t("thread.live.keyboard")}
      </button>
    </Show>
  );
  /** What lies over the enlarged picture: the screen as it is driven here, or the press that drives it from here too. */
  const over = () => (
    <>
      <Show when={driving()}>{screen.host}</Show>
      <Show when={may() && props.takeover!.elsewhere() && !cannotTake()}>
        <button type="button" class="lsp-join" tabindex="-1" aria-hidden="true" onClick={() => props.takeover!.take()} />
      </Show>
    </>
  );
  /** The enlarged stage in the picture's own shape (`--lsp-ar`), as a cloud sandbox's desktop stands. */
  const shape = () => (offered() && drawn() ? { "--lsp-ar": (frame()!.width / frame()!.height).toFixed(4) } : undefined);
  const picture = (cls: string, live?: () => JSX.Element) => (
    <div class={cls} data-dim={pill() ? "" : undefined} data-device={live && offered() ? "desktop" : undefined} style={live ? shape() : undefined}>
      <Show when={frame()} fallback={<span class="cua-none q">{t("thread.cua.noPicture")}</span>}>
        {(f) => <img src={f().src} width={f().width} height={f().height} alt={name()} draggable="false" />}
      </Show>
      {live?.()}
    </div>
  );
  return (
    <Show when={props.active}>
      <Show
        when={form() !== "fold"}
        fallback={
          // The phone: a fold like every other in the thread. Its line names the app, with the machine as its second
          // line where the screen is another machine's, and ends in "Stop computer use".
          <div class="cua cua-fold" ref={(el) => (rootEl = el)} data-open={foldOpen() && room() ? "" : undefined}>
            <div class="cua-fh">
              <button type="button" class="cua-fb" aria-expanded={foldOpen() && room() ? "true" : "false"} aria-label={t(foldOpen() ? "thread.cua.foldHide" : "thread.cua.foldShow", { name: second() ? t("thread.cua.headOn", { app: head(), machine: second() }) : head() })} onClick={() => room() && setFoldOpen(!foldOpen())}>
                <Ic i="i-laptop" class="ic s" />
                <span class="cua-ft">
                  <span class="one">{head()}</span>
                  {/* Who drives it, said here only while closed: open, the line under the picture says it. */}
                  <Show
                    when={held() && !(foldOpen() && room())}
                    fallback={
                      <Show when={second()}>
                        <span class="one q">{second()}</span>
                      </Show>
                    }
                  >
                    <span class="one">{t("thread.cua.takenOver")}</span>
                  </Show>
                </span>
                {pillEl()}
              </button>
              <Show when={held() && may()} fallback={detach()}>
                {handBackBtn()}
              </Show>
              {stop()}
            </div>
            {waits()}
            <Show when={foldOpen() && room()}>
              {picture("cua-pic cua-pic-f")}
              <Show
                when={offered()}
                fallback={
                  <Show when={line()}>
                    <p class="cua-line one q">{line()}</p>
                  </Show>
                }
              >
                <div class="cua-foot">
                  <p class={lineClass()}>{line()}</p>
                  <button type="button" class="btn lsp-expand" aria-haspopup="dialog" aria-expanded={big() ? "true" : "false"} onClick={(e) => openBig(e.currentTarget)}>
                    {t("thread.live.expand")}
                  </button>
                </div>
              </Show>
            </Show>
          </div>
        }
      >
        <Show
          when={!asBar()}
          fallback={
            <div class="cua cua-bar" role="group" aria-label={name()} ref={(el) => (rootEl = el)}>
              <Ic i="i-laptop" class="ic s" />
              <span class="cua-h one">{head()}</span>
              <Show when={held()}>
                <span class="cua-by one" role="status">
                  {line()}
                </span>
              </Show>
              {pillEl()}
              <Show when={minimized() && room()}>
                <button type="button" class="ib cua-max" aria-label={t("thread.cua.showPreview")} title={t("thread.cua.showPreview")} onClick={() => setMinimized(false)}>
                  <Ic i="i-full" class="ic s" />
                </button>
              </Show>
              {detach()}
              {handBackBtn()}
              {stop()}
              {waits()}
            </div>
          }
        >
          <div
            class="cua cua-pv" data-form={form()} role="group" aria-label={name()} inert={big() ? true : undefined}
            ref={(el) => ((rootEl = el), (tileEl = el))}
            style={form() === "tile" ? { "inset-inline-end": `${tileEnd(gutter() ?? 0)}px`, ...drag.style() } : undefined}
            data-moved={drag.moved() ? "" : undefined}
            data-dragging={drag.dragging() ? "" : undefined}
          >
            <div class="cua-hd" data-grab={form() === "tile" && !props.coarse ? "" : undefined} onPointerDown={drag.onPointerDown} onDblClick={() => drag.dock()}>
              <span class="cua-h one">{head()}</span>
              {pillEl()}
              <span class="cua-tools">
                <Show when={drag.moved()}>
                  <button type="button" class="ib cua-dock" aria-label={t("thread.cua.dock")} title={t("thread.cua.dock")} onClick={() => drag.dock()}>
                    <Ic i="i-beside" class="ic s" />
                  </button>
                </Show>
                {detach()}
                <button type="button" class="ib cua-min" aria-label={t("thread.cua.minimize")} title={t("thread.cua.minimize")} onClick={() => setMinimized(true)}>
                  <Ic i="i-small" class="ic s" />
                </button>
              </span>
            </div>
            <button type="button" class="cua-open" aria-label={t("thread.cua.expandNamed", { name: name() })} aria-haspopup="dialog" aria-expanded={big() ? "true" : "false"} onClick={(e) => openBig(e.currentTarget)}>
              {picture("cua-pic")}
            </button>
            <div class="cua-ft2">
              <Show when={line()}>
                <span class={lineClass()} title={line()}>
                  {line()}
                </span>
              </Show>
              {handBackBtn()}
              {stop()}
            </div>
            {waits()}
          </div>
        </Show>
      </Show>
      <Show when={big()}>
        <div
          class={offered() ? "cua-big lsp-big cua-take" : "cua-big"}
          data-screen={offered() ? "desktop" : undefined}
          data-driving={driving() ? "" : undefined}
          data-mine={props.takeover?.mine() ? "" : undefined}
          role="dialog"
          aria-modal="false"
          aria-label={name()}
          ref={(el) => (bigEl = el)}
          style={bigBox() ? { left: `${bigBox()!.left}px`, width: `${bigBox()!.width}px`, height: `${bigBox()!.height}px` } : undefined}
        >
          <div class="cua-hd">
            <span class="cua-h one" title={head()}>
              {head()}
            </span>
            {pillEl()}
            <Show when={offered()}>
              <span class="lsp-said" role="status" data-held={held() ? "" : undefined}>
                {pill() ? "" : controlSaid(props.takeover!)}
              </span>
            </Show>
            <span class="cua-tools">
              {takeoverBtn()}
              {frontBtn()}
              {keyboardBtn()}
              {stop()}
            </span>
            <button type="button" class="ib cua-big-x" aria-label={t("thread.cua.closeBig")} title={t("thread.cua.closeBig")} onClick={() => closeBig()}>
              <Ic i="i-x" class="ic s" />
            </button>
          </div>
          {waits()}
          {picture("cua-pic cua-pic-big", over)}
        </div>
      </Show>
    </Show>
  );
}
