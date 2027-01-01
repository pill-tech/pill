// The floating mini activity pill (Wave N12): one thread taken out of its pane, kept in sight on every screen. Folded,
// it is a pill (its state and its title); open, a small card: the project and how long ago, the live screen the thread
// drives with its app and Stop, the newest line, and Expand (back to the thread) and Open in split.
//
// It sits in one of four corners, 12px from the window's edges and past the safe areas, above the phone's dock and
// above a composer it would cover; dragged by its head it follows the pointer and snaps to the nearest corner when let
// go (at once under reduced motion), and the arrow keys on its head move it corner to corner. It steps aside while the
// keyboard is up, and while its own thread is on screen in a pane.

import { Show, createEffect, createMemo, createSignal, flush, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import "../i18n/catalogs/en/panels";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { openThread, place } from "../route";
import { send, status, takeOverCua, takesCuaTakeover, useRow, useRows, useThread } from "../sync";
import { hasFeature } from "../features";
import { useModel } from "../model";
import { Ic, now, str } from "../ui";
import { runsNow } from "./grouping";
import { shortAgo } from "./threadOrder";
import { useFrames } from "../thread/CuaPreview";
import { leaseFromNode, stopCuaWord } from "../thread/cua";
import { toast } from "../kit";
import { plainWords } from "./refusals";
import {
  canSplitPane,
  collapsed,
  corner,
  cycleCorner,
  dismissMiniPill,
  mini,
  miniToken, miniTokenSaid,
  nearestCorner,
  openInSplitPane,
  primary,
  snapMiniPillCorner,
  shownSecondary,
  splitShown,
  toggleMiniPillCollapsed,
} from "./splitPane";
import type { Corner } from "./splitPane";
import { lessMotion } from "../appearance/motion";

const isRtl = (el: Element | null | undefined): boolean => !!el && typeof getComputedStyle !== "undefined" && getComputedStyle(el).direction === "rtl";
const reducedMotion = (): boolean => lessMotion();
/** Where the keyboard goes when the pill is dismissed from it: the active pane's composer, any composer, then the main region. */
const DISMISS_FOCUS = [
  '.app.r27>.th.pane:not([data-parked])[data-split-active] .cmp [contenteditable="true"]',
  ".app.r27>.th.pane:not([data-parked])[data-split-active] .cmp textarea",
  '.app.r27>.th.pane:not([data-parked]) .cmp [contenteditable="true"]',
  ".app.r27>.th.pane:not([data-parked]) .cmp textarea",
  '.app.r27>.main:not([data-parked]) .cmp [contenteditable="true"]',
  ".app.r27>.main:not([data-parked]) .cmp textarea",
  ".app.r27>.main:not([hidden], [data-parked])",
];
/**
 * What a bottom corner keeps clear of: a thread's composer and the desk over it, the desk's band (laid over the thread's
 * foot while the reader is scrolled away, outside the desk's own box, which may then be no height at all), and the
 * phone's dock.
 */
const FOOTS = ".app.r27>.th:not([data-parked])>.cmp, .app.r27>.th:not([data-parked])>.desk, .app.r27>.th:not([data-parked])>.desk>.desk-band, .app.r27>.main:not([data-parked])>.cmp, .app.r27>.sft, .u-dock";
/** The desks whose band comes and goes as the reader scrolls away and back: watched for it, not only for their size. */
const DESKS = ".app.r27>.th:not([data-parked])>.desk";

export function MiniActivityPill(): JSX.Element {
  const m = useModel();
  const id = () => mini()?.id ?? null;
  const row = useRow("thread", id);
  const nodes = useRows("node", () => (id() ? { kind: "node" } : null));
  // The machine whose screen this thread holds now, if any (its lease on the node's row).
  const cuaNode = createMemo<Row | null>(() => {
    const t = id();
    if (!t) return null;
    return nodes().find((n) => leaseFromNode(n.computer_use, t)?.state === "active") ?? null;
  });
  const cua = createMemo(() => !!cuaNode());
  const title = () => str(row()?.title) || t("common.untitledThread");
  const project = () => {
    const p = str(row()?.project) || mini()?.project || null;
    return p ? str(m.projects().find((x) => x.id === p)?.name) || t("common.project") : t("common.home");
  };
  const token = () => {
    const r = row();
    const last = (r?.last_turn ?? null) as Row | null;
    return miniToken({
      cua: cua(),
      running: !!r && runsNow(r),
      queued: str(r?.state) === "queued",
      stuck: !!((r?.quiet ?? null) as Row | null)?.stuck_at,
      snoozed: false,
      lastHow: str(last?.how) || null,
    });
  };
  const snippet = () => (cua() && frame()?.label ? frame()!.label : str(row()?.last_line));
  const at = () => Number(row()?.last_at) || 0;
  // Its own thread on screen in a pane: the pill steps aside (and comes back as the pane goes).
  const onScreen = () => {
    const t = id();
    return !!t && (primary()?.id === t || (splitShown() && shownSecondary()?.id === t));
  };
  const shown = () => !!id() && !onScreen();
  const canOpenSplit = () => canSplitPane() && !!primary() && primary()!.id !== id();
  // The hub sends a screen's live frames only for a thread this device has open: held open (a short window) while the
  // pill shows a live screen and its pane does not.
  useThread(() => (cua() && !onScreen() ? id() : null), 1);
  const frame = useFrames(() => id() ?? "", cua);

  // A person drives it in place of the thread's agent, from here or another device.
  const human = () => {
    const [t, n] = [id(), cuaNode()];
    const lease = t && n ? leaseFromNode(n.computer_use, t) : null;
    return lease?.state === "active" && lease.controller === "human";
  };
  /** Handed back by the owner alone, where the hub offers it: anyone else reads that it is taken over. */
  const member = useRow("member", () => status()?.member ?? null);
  const handsBack = () => human() && hasFeature("cua_takeover") && takesCuaTakeover() && member()?.role === "owner" && !member()?.revoked;
  const [handing, setHanding] = createSignal(false, { ownedWrite: true });
  createEffect(human, (on) => void (!on && setHanding(false)));
  const handBack = () => {
    const thread = id();
    const n = cuaNode();
    if (!thread || !n || handing()) return;
    setHanding(true);
    const refused = () => {
      setHanding(false);
      toast({ text: t("panels.mini.notHandedBack"), icon: "i-warn" });
    };
    void Promise.resolve(takeOverCua(thread, "agent", str(n.id) !== str(row()?.node) ? str(n.id) : null)?.answer).then((a) => void (a?.ok || refused()), refused);
  };

  // ── Stop the screen ──
  const [stopping, setStopping] = createSignal(false, { ownedWrite: true });
  createEffect(cua, (on) => void (!on && setStopping(false)));
  const stopCua = () => {
    const thread = id();
    const n = cuaNode();
    if (!thread || !n || stopping()) return;
    setStopping(true);
    const on = str(n.id) && str(n.id) !== str(row()?.node) ? str(n.id) : null;
    const answer = (on ? send("thread.cua_stop", { thread: thread, node: on }) : send("thread.cua_stop", { thread: thread }))?.answer;
    void answer?.then(
      (a) => {
        if (a.ok) return;
        setStopping(false);
        toast({ text: plainWords((a as { reason?: unknown }).reason, t("panels.mini.notStopped")), icon: "i-warn" });
      },
      () => setStopping(false),
    );
  };

  // Dismissed with the keyboard on it: the keyboard goes back to the screen's own composer (or its main region), never
  // to nothing.
  const dismiss = () => {
    const hadFocus = !!el?.contains(document.activeElement);
    dismissMiniPill();
    if (!hadFocus) return;
    requestAnimationFrame(() => {
      // First found first (a selector list would answer in document order, and a pane holds every composer in it). Never
      // a thread pane itself: focused, its section would take Space and Page Down from the messages it does not scroll.
      for (const sel of DISMISS_FOCUS) {
        const to = document.querySelector<HTMLElement>(sel);
        if (!to) continue;
        // The main region takes the keyboard for this moment only: its tabindex goes as the focus leaves it.
        if (!to.isContentEditable && to.matches(".app.r27>.main") && !to.hasAttribute("tabindex")) {
          to.setAttribute("tabindex", "-1");
          to.addEventListener("blur", () => to.removeAttribute("tabindex"), { once: true });
        }
        return void to.focus({ preventScroll: true });
      }
    });
  };
  const expand = () => {
    const t = mini();
    if (!t) return;
    dismissMiniPill();
    openThread(t.id, str(row()?.project) || t.project, { under: null });
  };
  const openSplit = () => {
    const t = mini();
    if (!t) return;
    if (openInSplitPane(t.id, str(row()?.project) || t.project)) dismissMiniPill();
  };

  // ── Where it sits: the corner, and the room a bottom corner keeps over a composer or the dock ──
  let el: HTMLElement | undefined;
  let ro: ResizeObserver | undefined;
  // A desk's band drawn or taken away (the reader scrolled away from the latest, or back): laid over the thread's foot,
  // it changes no box the resize watch is told of, so the desk is watched for what it holds too.
  let mo: MutationObserver | undefined;
  const watched = new Set<Element>();
  let desks = new WeakSet<Element>();
  const measure = () => {
    // Not drawn (the keyboard or a sheet up): measured as it shows again, never written down as no room meanwhile.
    if (!el || !el.isConnected || !el.getClientRects().length) return;
    if (corner().startsWith("top") || el.hasAttribute("data-dragging")) return void el.style.setProperty("--map-lift", "0px");
    const box = el.getBoundingClientRect();
    const vh = window.innerHeight;
    let lift = 0;
    // What a screen that went took with it is watched no more.
    for (const f of watched) if (!f.isConnected) (ro?.unobserve(f), watched.delete(f));
    if (mo) for (const d of document.querySelectorAll(DESKS)) if (!desks.has(d)) (mo.observe(d, { childList: true }), desks.add(d));
    for (const f of document.querySelectorAll<HTMLElement>(FOOTS)) {
      if (ro && !watched.has(f)) (ro.observe(f), watched.add(f));
      const b = f.getBoundingClientRect();
      if (!b.width || !b.height || b.bottom <= 0) continue;
      if (b.right > box.left && b.left < box.right) lift = Math.max(lift, vh - b.top);
    }
    el.style.setProperty("--map-lift", `${Math.max(0, Math.round(lift))}px`);
  };
  let frameId = 0;
  const soon = () => {
    if (frameId) return;
    frameId = requestAnimationFrame(() => {
      frameId = 0;
      measure();
    });
  };
  if (typeof window !== "undefined") {
    ro = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(soon);
    mo = typeof MutationObserver === "undefined" ? undefined : new MutationObserver(soon);
    window.addEventListener("resize", soon, { passive: true });
    onCleanup(() => {
      window.removeEventListener("resize", soon);
      ro?.disconnect();
      mo?.disconnect();
      if (frameId) cancelAnimationFrame(frameId);
    });
  }
  // Put away, it has no place to keep: the feet and the desks are let go of, and found again as it shows (`measure`).
  createEffect(shown, (on) => {
    if (on) return;
    ro?.disconnect();
    mo?.disconnect();
    watched.clear();
    desks = new WeakSet<Element>();
  });
  // A screen changing brings another composer (or none): measured as it is drawn, and once it has settled.
  createEffect(
    () => [place(), corner(), collapsed(), shown(), cua()] as const,
    () => {
      soon();
      const t = setTimeout(soon, 320);
      return () => clearTimeout(t);
    },
  );

  const tokenEl = () => (
    <span class="map-tok" data-tone={token() === "Failed" ? "bad" : token() === "Live screen" || token() === "Running" ? "live" : undefined}>
      {miniTokenSaid(token())}
    </span>
  );

  // ── Moving it: dragged by its head, or the arrow keys on it ──
  let drag: { id: number; x0: number; y0: number; moved: boolean } | null = null;
  let dragged = false;
  /** The corner changed with the pill gliding from where it stood (FLIP): at once under reduced motion. */
  const moveTo = (c: Corner) => {
    if (!el) return snapMiniPillCorner(c);
    const r0 = el.getBoundingClientRect();
    el.style.transition = "none";
    el.style.transform = "";
    snapMiniPillCorner(c);
    flush();
    measure();
    const r1 = el.getBoundingClientRect();
    const dx = r0.left - r1.left;
    const dy = r0.top - r1.top;
    if (reducedMotion() || (!dx && !dy)) return void (el.style.transition = "");
    el.style.transform = `translate3d(${dx}px, ${dy}px, 0)`;
    void el.offsetWidth;
    el.style.transition = "transform 220ms cubic-bezier(0.22, 1, 0.36, 1)";
    el.style.transform = "";
    const done = () => {
      if (el) el.style.transition = "";
      el?.removeEventListener("transitionend", done);
    };
    el.addEventListener("transitionend", done);
  };
  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0 || !el) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    drag = { id: e.pointerId, x0: e.clientX, y0: e.clientY, moved: false };
    dragged = false;
  };
  const onPointerMove = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.id || !el) return;
    const dx = e.clientX - drag.x0;
    const dy = e.clientY - drag.y0;
    if (!drag.moved && Math.hypot(dx, dy) < 4) return;
    if (!drag.moved) {
      drag.moved = true;
      el.setAttribute("data-dragging", "");
      el.style.transition = "none";
    }
    el.style.transform = `translate3d(${dx}px, ${dy}px, 0)`;
  };
  const onPointerEnd = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.id) return;
    const moved = drag.moved;
    drag = null;
    if (!el || !moved) return;
    dragged = true;
    el.removeAttribute("data-dragging");
    const c = nearestCorner(el.getBoundingClientRect(), { width: window.innerWidth, height: window.innerHeight }, isRtl(el));
    moveTo(c);
  };
  const onHeadKey = (e: KeyboardEvent) => {
    const c = cycleCorner(corner(), e.key, isRtl(el));
    if (!c) return;
    e.preventDefault();
    if (c !== corner()) moveTo(c);
  };

  return (
    <Show when={shown()}>
      <aside
        ref={(e: HTMLElement) => {
          el = e;
          soon();
        }}
        class="map"
        aria-label={t("panels.mini.named", { title: title() })}
        data-corner={corner()}
        data-collapsed={collapsed() ? "" : undefined}
        data-cua={cua() ? "" : undefined}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !collapsed() && !e.defaultPrevented) {
            e.preventDefault();
            toggleMiniPillCollapsed(true);
            el?.querySelector<HTMLElement>(".map-tog")?.focus({ preventScroll: true });
          }
        }}
      >
        <div class="map-head">
          <button
            type="button"
            class="map-tog"
            aria-expanded={collapsed() ? "false" : "true"}
            aria-label={[title(), miniTokenSaid(token())].join(t("common.kit.comma"))}
            aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight"
            title={title()}
            draggable="false"
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerEnd}
            onPointerCancel={onPointerEnd}
            onKeyDown={onHeadKey}
            onClick={() => {
              if (dragged) return void (dragged = false);
              toggleMiniPillCollapsed();
            }}
          >
            <Ic i={cua() ? "i-laptop" : "i-pulse"} class="ic s map-ic" />
            <span class="map-t one">{title()}</span>
            {/* Folded, the state rides in the head; open, it moves down to the meta line and the title has the width. */}
            <Show when={collapsed()}>{tokenEl()}</Show>
            <Ic i="i-down" class="ic s map-chev" />
          </button>
          <button type="button" class="ib map-ib" aria-label={t("panels.mini.dismiss")} title={t("common.dismiss")} onClick={dismiss}>
            <Ic i="i-x" class="ic s" />
          </button>
        </div>
        <Show when={!collapsed()}>
          <div class="map-body">
            <div class="map-meta">
              <span class="map-proj one">{project()}</span>
              {tokenEl()}
              <Show when={at()}>
                <span class="map-ago num">{shortAgo(at(), now())}</span>
              </Show>
            </div>
            <Show when={cua()}>
              <div class="map-cua">
                <div class="map-pic">
                  <Show when={frame()} fallback={<span class="map-none">{t("panels.mini.noPicture")}</span>}>
                    {(f) => <img src={f().src} width={f().width} height={f().height} alt={f().app || t("shell.mini.live")} draggable="false" />}
                  </Show>
                </div>
                {/* The app and its newest step, read as one caption under the picture. */}
                <div class="map-cap">
                  <span class="map-app one">{frame()?.app || str(cuaNode()?.name) || t("panels.mini.computerUse")}</span>
                  <Show when={human() ? t("panels.mini.takenOver") : snippet()}>{(said) => <p class={human() ? "map-snip map-held" : "map-snip"}>{said()}</p>}</Show>
                </div>
              </div>
            </Show>
            <Show when={!cua() && snippet()}>
              <p class="map-snip">{snippet()}</p>
            </Show>
            {/* Every action at the card's foot: Expand and Open in split side by side; Stop computer use a calm row of its
                own over them, or beside Expand where there is no split. */}
            <div class="map-acts" data-split={canOpenSplit() ? "" : undefined} data-cua={cua() ? "" : undefined} data-held={handsBack() ? "" : undefined}>
              <Show when={handsBack()}>
                <button type="button" class="btn map-btn map-hand" aria-busy={handing() ? "true" : undefined} aria-disabled={handing() ? "true" : undefined} onClick={handBack}>
                  <span>{t("panels.mini.handBack")}</span>
                </button>
              </Show>
              <Show when={cua()}>
                <button type="button" class="btn map-stop" aria-busy={stopping() ? "true" : undefined} aria-disabled={stopping() ? "true" : undefined} onClick={stopCua}>
                  <Ic i="i-stop" class="ic s" />
                  <span>{stopping() ? t("panels.mini.stopping") : stopCuaWord()}</span>
                </button>
              </Show>
              <button type="button" class="btn map-btn map-exp" onClick={expand}>
                <Ic i="i-full" class="ic s" />
                <span>{t("panels.mini.expand")}</span>
              </button>
              <Show when={canOpenSplit()}>
                <button type="button" class="btn map-btn" onClick={openSplit}>
                  <Ic i="i-beside" class="ic s" />
                  <span>{t("panels.mini.openSplit")}</span>
                </button>
              </Show>
            </div>
          </div>
        </Show>
      </aside>
    </Show>
  );
}
