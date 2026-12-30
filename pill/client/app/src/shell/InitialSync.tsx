// A newly paired device starts with an empty copy: until what a first screen draws has come, the app is not shown
// half-drawn (an empty column, "Set up Pill" over a workspace that has threads). The first sync's screen covers it
// instead, in the sign-in page's frame (its lockup in the corner, a calm block in the middle), so pairing runs on
// into "Connecting", then "Syncing workspace", then the app, whole. The app and its worker run under it all the
// while. Every state can be put up by hand (`showSyncState`, `__pill.showSync`) for the tests and the lint.
//
// The rest of a sync goes on behind the app in the chrome it already has (waves/active #19262, `header_chrome`), said
// once on screen and floating over nothing:
// - one 2px hairline: along the window's top edge on a desktop or a tablet; on a phone along the foot of the screen's
//   own header (the drawer's, a kit page's bar, a thread's head), measured, so a header of any height is never cut;
// - calm words in a header's chrome, at its end (`Syncing 34%`, `Connecting`, `Reconnecting`): on a phone in the
//   screen's header, or the drawer's; on a desktop only with the sidebar put away, its health mark saying them else;
// - offline, one quiet bar right under the header with "Try again", in the page's flow.
// "Set up Pill" waits for the first whole catch-up (`home/GettingStarted.tsx`).

import { Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { drawer, phone, place } from "../route";
import { mode } from "../theme";
import { LOCKUP } from "../ui";
import { retryLine, showSyncState, useSync } from "./hub";
import type { SyncState } from "./hub";
import { lineNote, linkWordSaid, signInAgain, signsItselfIn, syncDetail, syncPercent, syncStage } from "./link";
import { getPlatform } from "../platform";
import { inTerminal } from "../kit/terminalRows";
import { DisconnectOther } from "./DisconnectOther";
import { otherKnown, otherNow } from "./OtherName";
import { desktopMode } from "./workspace";
import { calmPane } from "./calmPane";
import { sidebarOff } from "./SidebarResize";
import { hubUpdating } from "./Updating";
import "./sync.css";

export { showSyncState };

/**
 * The lockup in this screen's corner, its gradient ids its own: the app's header keeps its lockup under this screen
 * (hidden, still in the document), and an id twice in a document paints from whichever comes first.
 */
const GATE_LOCKUP = LOCKUP.replace(/(id="|url\(#)(lk[dl][a-z])\b/g, "$1isg-$2");
export type { SyncPreview } from "./hub";

/** A hairline track: how far, when the hub said how much there is; else a quiet sweep (still, with reduced motion). */
function Track(props: { pct: number | null; label: string; class: string; detail?: string }): JSX.Element {
  return (
    <div
      class={props.class}
      role="progressbar"
      aria-label={props.label}
      aria-valuemin={props.pct === null ? undefined : 0}
      aria-valuemax={props.pct === null ? undefined : 100}
      aria-valuenow={props.pct === null ? undefined : props.pct}
      aria-valuetext={props.detail || undefined}
    >
      <span class={{ sytf: true, ind: props.pct === null }} style={props.pct === null ? undefined : { width: `${props.pct}%` }} />
    </div>
  );
}

/**
 * Covers the app while a newly paired device takes its first screen: the app and its worker stay up under it. While
 * the hub says it is updating, it says so and offers nothing: the hub comes back by itself, and "Sign in again" would
 * forget a pairing that is fine.
 */
export function InitialSyncGate(props: { sync: Accessor<SyncState> }): JSX.Element {
  const stage = () => syncStage(props.sync().progress, props.sync().down, props.sync().updating, chooses() && otherKnown() ? otherNow() : "");
  const pct = () => (props.sync().updating ? null : syncPercent(props.sync().progress));
  const detail = () => (props.sync().updating ? "" : syncDetail(props.sync().progress, props.sync().slow));
  // The way out where the other device never answered: in the desktop app, to choosing which one, asked first (that
  // device may only be asleep, and the pairing still holds); elsewhere, to the sign-in page. None where the Pill is this computer's own.
  const chooses = () => desktopMode() === "connected";
  const [leaving, setLeaving] = createSignal(false);
  const web = () => !chooses() && (props.sync().asWeb || !signsItselfIn());
  return (
    <Show when={props.sync().gate}>
      <div
        class={{ scr: true, pd: true, gate: true, isg: true, phn: phone() }}
        data-mode={mode()}
        data-sync={props.sync().updating ? "updating" : props.sync().down ? "offline" : props.sync().progress.phase}
      >
        <header class="gth">
          <span class="wmk" role="img" aria-label="pill.dev" innerHTML={GATE_LOCKUP} />
        </header>
        <div class="gc gpr isgc">
          <div class="isgw" role="status" aria-live="polite">
            <h1>{stage()}</h1>
          </div>
          <Show
            when={!props.sync().down || props.sync().updating}
            fallback={
              <div class="isgb">
                <button type="button" class="btn pri" onClick={() => retryLine()}>
                  {t("common.tryAgain")}
                </button>
                <Show when={web()}>
                  <button type="button" class="btn" onClick={() => void signInAgain(undefined, undefined, getPlatform())}>
                    {t("shell.health.signInAgain")}
                  </button>
                </Show>
                <Show when={chooses()}>
                  <button type="button" class="btn" onClick={() => setLeaving(true)}>
                    {t("shell.sync.chooseAgain")}
                  </button>
                </Show>
              </div>
            }
          >
            <Track class="syt isgt" pct={pct()} label={stage()} detail={detail()} />
            <p class="isgd num">{detail()}</p>
          </Show>
        </div>
        <Show when={chooses()}>
          <DisconnectOther open={leaving()} onClose={() => setLeaving(false)} />
        </Show>
      </div>
    </Show>
  );
}

/** Where a sync word sits: the phone's drawer (Home, a project's column, under `.sh`) or a screen's own header. */
export type SyncChromeAt = "side" | "screen";

/**
 * What the app frame knows and this file must not import (a cycle): whether the phone's drawer is up (the column and
 * its `.sh`), whether a screen is laid over the frame (the phone's Search, `.srp`), and whether the sidebar's health
 * mark is saying the sync's words itself. `App.tsx` binds its own; left unbound, the route's reading of the drawer.
 */
interface ChromeFacts {
  side: () => boolean;
  overlay: () => boolean;
  footSays: () => boolean;
}
let facts: ChromeFacts = { side: () => phone() && (drawer() || place().screen.kind === "none"), overlay: () => false, footSays: () => false };
export function bindSyncChrome(given: Partial<ChromeFacts>): void {
  facts = { ...facts, ...given };
}

/** The sync in a few calm words for the chrome (`Syncing 34%`, `Connecting`, `Reconnecting`), or null: settled, gated, updating or offline. */
export function syncChromeNote(s: SyncState): string | null {
  if (s.gate || s.updating || s.down || hubUpdating()) return null;
  if (!s.background && !s.lingering) return null;
  return lineNote(s.word, s.progress);
}

/** The line is down and "Try again" is the member's to press: never over the first sync's screen or the hub's update. */
export function syncOfflineShown(s: SyncState): boolean {
  return s.down && !s.gate && !s.updating && !hubUpdating();
}

/** A screen laid over the frame (the phone's Search): its header is the active one while it is open. */
const overlaid = () => phone() && facts.overlay();
/** The drawer's header is the active one: a phone with the drawer up and nothing laid over it. */
const sideActive = () => phone() && facts.side() && !overlaid();

/**
 * The words go in this header now: the drawer's on a phone with the drawer up; a screen's on a phone otherwise (Search
 * laid over the drawer too); on a desktop or a tablet, a screen's whenever the sidebar's health mark is not saying them
 * (the sidebar put away, or the mark saying a fault instead).
 */
const wantsWords = (at: SyncChromeAt) => (at === "side" ? sideActive() : phone() ? !sideActive() : sidebarOff() || !facts.footSays());

// Every header that can carry the words or the offline bar puts its slot here; one of each is shown (`pickSlot`), so
// a desktop's list beside its detail, or a thread under a sub-agent's run, never says the sync twice.
type SlotKind = "st" | "off";
const slots = new Map<HTMLElement, { kind: SlotKind; at: SyncChromeAt }>();
const [slotsMoved, setSlotsMoved] = createSignal(0, { ownedWrite: true });
const [picked, setPicked] = createSignal<{ st: HTMLElement | null; off: HTMLElement | null }>({ st: null, off: null }, { ownedWrite: true });
/** Slots that were shown and still drew nothing (a stylesheet hides their parent's children): passed over until the screen changes. */
const dead = new Set<HTMLElement>();

function useSlot(kind: SlotKind, at: SyncChromeAt, el: () => HTMLElement | undefined): () => boolean {
  onSettled(() => {
    const e = el();
    if (!e) return;
    slots.set(e, { kind, at });
    setSlotsMoved((n) => n + 1);
  });
  onCleanup(() => {
    const e = el();
    if (e && slots.delete(e)) (dead.delete(e), setSlotsMoved((n) => n + 1));
  });
  return () => {
    const e = el();
    return !!e && picked()[kind] === e;
  };
}

/** Every top header a screen can have, the drawer's among them: what the hairline and a fixed offline bar are put under. */
const HEAD = ".sh, .u-bar, .thh, .pgh, .mh, .ab-bar, .amh, .akv-nav, .ccbar, .iac-h, .lns-bar, .dlv-bar";
const HEADS = HEAD.split(", ")
  .map((h) => `.scr.app ${h}`)
  .join(", ");

/**
 * The header a slot belongs to: the one it is in (the words), else the one just before it (the offline bar). In a new
 * discussion both stand at its pane's own top, so their anchor is the pane (`calmPane`).
 */
const anchorOf = (el: HTMLElement): Element | null => calmPane(el) ?? el.closest(HEAD) ?? el.previousElementSibling;

/**
 * Where `el` is drawn, when it is: on screen and in the window's upper half (a header, not a footer). A modal over it
 * (a palette's veil, a sheet's scrim) does not count as covering it: the page keeps its bar in its flow under the
 * modal. The one screen laid over another that takes the words is the phone's Search (`inTop`). An ask made ready stands
 * laid out in the very box of the one on screen, its opacity alone keeping it out of sight (`parkedAs`): never drawn.
 * `inert` alone says nothing here: a page under a modal, a panel or an Expanded file is inert too, and keeps its bar.
 */
function drawn(el: Element | null): DOMRect | null {
  if (!el || !el.isConnected || el.closest("[data-parked]")) return null;
  const r = el.getBoundingClientRect();
  if (r.width <= 0 || r.height <= 0 || r.bottom <= 0 || r.right <= 0 || r.left >= innerWidth || r.top >= innerHeight / 2) return null;
  const see = (el as HTMLElement).checkVisibility;
  if (see && !see.call(el, { visibilityProperty: true })) return null;
  return r;
}

/** The phone's Search, as it is laid over the frame (never the attach picker's own `.srp`). */
const SEARCH = ".app > .srw .srp";

/** Whether `el` is in the screen that is on top: Search while it is laid over the frame, else not in it. */
function inTop(el: Element): boolean {
  const over = overlaid() ? document.querySelector(SEARCH) : null;
  return over ? over.contains(el) : !el.closest(SEARCH);
}

/** The one slot of a kind shown: the drawer's on a phone with it up, else a screen's (the rightmost, then the topmost). */
function pickSlot(kind: SlotKind): HTMLElement | null {
  const at: SyncChromeAt = sideActive() ? "side" : "screen";
  const now = picked()[kind];
  let best: { el: HTMLElement; r: DOMRect } | null = null;
  for (const [el, s] of slots) {
    if (s.kind !== kind || s.at !== at || dead.has(el) || !inTop(el)) continue;
    // Shown and still drawing nothing: a stylesheet hides it (a sub-agent's run hides the thread's other parts).
    if (el === now && el.getClientRects().length === 0) {
      dead.add(el);
      continue;
    }
    const r = drawn(anchorOf(el));
    if (!r) continue;
    if (!best || r.right > best.r.right + 0.5 || (Math.abs(r.right - best.r.right) <= 0.5 && r.top < best.r.top)) best = { el, r };
  }
  return best?.el ?? null;
}

/** The active screen's top header: the topmost drawn (the tallest of those), the drawer's only while it is up. */
function activeHead(): DOMRect | null {
  const side = sideActive();
  let best: DOMRect | null = null;
  for (const h of document.querySelectorAll<HTMLElement>(HEADS)) {
    const isSide = h.classList.contains("sh");
    if (phone() ? isSide !== side : isSide) continue;
    if (!inTop(h)) continue;
    const r = drawn(h);
    if (!r) continue;
    if (!best || r.top < best.top - 0.5 || (Math.abs(r.top - best.top) <= 0.5 && (phone() ? r.bottom > best.bottom : r.right > best.right))) best = r;
  }
  return best;
}

/** The pane a screen draws in on a desktop or a tablet (never the sidebar): where a fixed offline bar is kept, with no header found. */
function activePane(): DOMRect | null {
  for (const p of document.querySelectorAll<HTMLElement>(".scr.app > :is(.main, .th):not([data-parked])")) {
    const r = p.getBoundingClientRect();
    if (r.width > 0 && r.height > 0 && p.checkVisibility()) return r;
  }
  return null;
}

/** A hairline track's fill: how far, when the hub said how much there is; else a quiet sweep. */
function Fill(props: { pct: number | null }): JSX.Element {
  return <span class={{ sytf: true, ind: props.pct === null }} style={props.pct === null ? undefined : { width: `${props.pct}%` }} />;
}

/**
 * Where the offline bar on screen ends, in the window, on the page's root (`--u-sy-off-foot`), or taken off with none:
 * a toast that stays stands under the bar's foot rather than over "Offline" and "Try again" (unified.css). Read from
 * what is drawn now, whatever header (one row or two) the bar sits under, and wherever it is (in a page's flow, the
 * drawer's last row, or fixed under a header). A new discussion's live sessions' pill stands under its bar
 * (new-start.css), in the corner such a toast comes to: the foot is the pill's then. In any other thread the pill is in
 * the header, over the bar, and moves nothing.
 */
function markOffFoot(on: boolean): void {
  if (typeof document === "undefined") return;
  let foot: number | null = null;
  if (on)
    for (const e of document.querySelectorAll<HTMLElement>(".sy-off:not([hidden])")) {
      if (!inTop(e)) continue;
      const r = drawn(e);
      if (r) foot = Math.max(foot ?? 0, Math.ceil(r.bottom));
      const pill = drawn(e.parentElement?.querySelector(":scope>.thh>.scp-at>.scp") ?? null);
      if (r && pill) foot = Math.max(foot ?? 0, Math.ceil(pill.bottom));
    }
  const root = document.documentElement;
  const next = foot === null ? "" : `${foot}px`;
  if (root.style.getPropertyValue("--u-sy-off-foot") === next) return;
  if (next) root.style.setProperty("--u-sy-off-foot", next);
  else root.style.removeProperty("--u-sy-off-foot");
}

type Fixed = { top: string; left: string; width: string };
const SAFE_TOP = "var(--u-safe-t, env(safe-area-inset-top, 0px))";

/**
 * The sync behind the app, once for the whole frame: the one 2px hairline (along the window's top edge on a desktop
 * or a tablet; on a phone along the foot of the screen's own header, measured, whatever its height), and the choice of
 * which header says the words and which carries the offline bar. A screen with no slot for the offline bar still gets
 * it, fixed under its header and kept to its pane (with no header at all, under the safe area).
 */
export function SyncChromeHost(props: { sync: Accessor<SyncState> }): JSX.Element {
  const pct = () => syncPercent(props.sync().progress);
  const bar = () => props.sync().background && !props.sync().gate;
  const words = () => syncChromeNote(props.sync());
  const off = () => syncOfflineShown(props.sync());
  const [barTop, setBarTop] = createSignal<number | null>(null, { ownedWrite: true });
  const [fixedOff, setFixedOff] = createSignal<Fixed | null>(null, { ownedWrite: true });
  // Where a fixed box's 0,0 falls: the frame, not the window, once it contains fixed boxes (a phone's frame is a size
  // container), and wherever the frame is moved to (a keyboard's pan on iOS).
  let probe: HTMLDivElement | undefined;
  const measure = () => {
    const o = probe?.getBoundingClientRect() ?? { top: 0, left: 0 };
    const head = activeHead();
    const top = phone() && head ? Math.max(0, Math.round(head.bottom - o.top) - 2) : null;
    if (barTop() !== top) setBarTop(top);
    const st = words() ? pickSlot("st") : null;
    const so = off() ? pickSlot("off") : null;
    const was = picked();
    const moved = was.off !== so;
    if (was.st !== st || moved) setPicked({ st, off: so });
    let fix: Fixed | null = null;
    if (off() && !so) {
      const pane = phone() ? null : activePane();
      if (head) fix = { top: `${Math.round(head.bottom - o.top)}px`, left: `${Math.round(head.left - o.left)}px`, width: `${Math.round(head.width)}px` };
      else if (pane) fix = { top: `${Math.round(pane.top - o.top)}px`, left: `${Math.round(pane.left - o.left)}px`, width: `${Math.round(pane.width)}px` };
      else fix = { top: SAFE_TOP, left: "0px", width: "100%" };
    }
    const refix = JSON.stringify(fixedOff()) !== JSON.stringify(fix);
    if (refix) setFixedOff(fix);
    // The bar as drawn now; a bar just picked or put under a header is drawn on the next frame, and read again then.
    markOffFoot(off());
    if (moved || refix) requestAnimationFrame(() => markOffFoot(off()));
  };
  // Keyed on a memo of words, never on the sync itself: a status comes many times a second, and an effect's apply runs
  // on every run of its source (Solid 2.0 effects never compare), a memo's only when it moves.
  const armed = createMemo(() =>
    bar() || !!words() || off()
      ? `${bar()}|${!!words()}|${off()}|${phone()}|${facts.side()}|${overlaid()}|${sidebarOff()}|${facts.footSays()}|${JSON.stringify(place().screen)}|${slotsMoved()}`
      : null,
  );
  createEffect(armed, (on) => {
    dead.clear();
    if (on === null) {
      setPicked({ st: null, off: null });
      setFixedOff(null);
      markOffFoot(false);
      return;
    }
    let frame = 0;
    /** The page has moved since its headers were last looked for: looked for once, on the frame, however often it moves. */
    let stirred = false;
    const soon = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        if (stirred) watch();
        stirred = false;
        measure();
      });
    };
    measure();
    soon();
    // A screen opened is put on screen once its window is in (`useShown`, at most 150 ms), and a screen's chunk may
    // come later still: measured again then, and whenever a header is added, resized or scrolled, or the view pans.
    const late = [setTimeout(measure, 250), setTimeout(measure, 800)];
    const seen = new Set<Element>();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(soon);
    const watch = () => {
      for (const h of document.querySelectorAll(HEADS)) if (!seen.has(h) && !h.closest("[data-parked]")) (seen.add(h), ro?.observe(h));
    };
    watch();
    const frameEl = document.querySelector(".scr.app");
    const mo = typeof MutationObserver === "undefined" || !frameEl ? null : new MutationObserver((records) => void (records.every(inTerminal) || ((stirred = true), soon())));
    if (frameEl) mo?.observe(frameEl, { childList: true, subtree: true });
    const vv = window.visualViewport;
    window.addEventListener("resize", soon);
    document.addEventListener("scroll", soon, { capture: true, passive: true });
    vv?.addEventListener("resize", soon);
    vv?.addEventListener("scroll", soon);
    return () => {
      cancelAnimationFrame(frame);
      for (const t of late) clearTimeout(t);
      ro?.disconnect();
      mo?.disconnect();
      window.removeEventListener("resize", soon);
      document.removeEventListener("scroll", soon, { capture: true });
      vv?.removeEventListener("resize", soon);
      vv?.removeEventListener("scroll", soon);
    };
  });
  // Never cleared between the effect's runs (it would ease the toast up and back down): when offline ends, or the host goes.
  onCleanup(() => markOffFoot(false));
  return (
    <>
      <div ref={(e: HTMLDivElement) => (probe = e)} class="sy-probe" aria-hidden="true" />
      {/* Search laid over the frame is drawn above it (the top layer): its own head draws the line (`SyncHeadLine`). */}
      <Show when={bar() && !overlaid()}>
        <div class="syb" aria-hidden="true" style={barTop() === null ? undefined : { top: `${barTop()}px` }}>
          <Fill pct={pct()} />
        </div>
      </Show>
      <Show when={fixedOff()}>
        {(at) => (
          <div class="sy-off sy-fix" style={{ top: at().top, left: at().left, width: at().width }}>
            <OfflineWords />
          </div>
        )}
      </Show>
    </>
  );
}

/**
 * The hairline drawn by a header of its own, along its foot: for a screen laid over the frame and drawn above it (the
 * phone's Search, a modal in the top layer), where the frame's fixed line could never show.
 */
export function SyncHeadLine(): JSX.Element {
  const sync = useSync();
  const pct = () => syncPercent(sync().progress);
  return (
    <Show when={overlaid() && sync().background && !sync().gate}>
      <div class="syb syb-in" aria-hidden="true">
        <Fill pct={pct()} />
      </div>
    </Show>
  );
}

function OfflineWords(): JSX.Element {
  return (
    <>
      <span class="sy-offw" role="status" aria-live="polite">
        {t("common.offline")}
      </span>
      <button type="button" class="btn sy-offb" onClick={() => retryLine()}>
        {t("common.tryAgain")}
      </button>
    </>
  );
}

function StatusSlot(props: { at: SyncChromeAt; sync: Accessor<SyncState> }): JSX.Element {
  let el: HTMLSpanElement | undefined;
  const mine = useSlot("st", props.at, () => el);
  const syncing = () => props.sync().word === "Syncing";
  const pct = () => (syncing() ? syncPercent(props.sync().progress) : null);
  return (
    <span ref={(e: HTMLSpanElement) => (el = e)} class="sy-st num" data-sync={props.sync().word.toLowerCase()} hidden={!mine()}>
      {/* Only the word is a live region: how far it is changes many times a second, and is read when asked. */}
      <span role="status" aria-live="polite">
        {linkWordSaid(props.sync().word)}
      </span>
      <Show when={pct() !== null}>{` ${pct()}%`}</Show>
    </span>
  );
}

/**
 * The sync's calm words in a header's own chrome, at its end before its tools: `Syncing 34%`, `Connecting`,
 * `Reconnecting`. Said once on screen: never beside the sidebar's health mark, which says them already.
 */
export function SyncChromeStatus(props: { at?: SyncChromeAt }): JSX.Element {
  const sync = useSync();
  const at = () => props.at ?? "screen";
  return (
    <Show when={syncChromeNote(sync()) !== null && wantsWords(at())}>
      <StatusSlot at={at()} sync={sync} />
    </Show>
  );
}

function OfflineSlot(props: { at: SyncChromeAt }): JSX.Element {
  let el: HTMLDivElement | undefined;
  const mine = useSlot("off", props.at, () => el);
  return (
    <div ref={(e: HTMLDivElement) => (el = e)} class="sy-off" hidden={!mine()}>
      <OfflineWords />
    </div>
  );
}

/**
 * Offline, with "Try again": one quiet bar right under the screen's header (put just after it), in the page's flow,
 * so it pushes the screen down rather than covering its first row. One on screen at a time.
 */
export function SyncOfflineBar(props: { at?: SyncChromeAt }): JSX.Element {
  const sync = useSync();
  return (
    <Show when={syncOfflineShown(sync())}>
      <OfflineSlot at={props.at ?? "screen"} />
    </Show>
  );
}
