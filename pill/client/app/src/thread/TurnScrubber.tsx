// The Turn Scrubber: where the reader is in a long thread, and the way to anywhere else in it. One capsule at the end of
// the pane holds a mark between a press back and a press on: the reader's own turn, a small filled pill, between a thin
// line for the one before it and one for the one after. It rolls the way the thread goes, and the line past the first
// turn or the last dims, so it reads the same whether a thread has two landmarks or two hundred. No number is drawn
// (owner's choice): which of how many is the mark's name, read aloud, and the Outline's rows. A landmark is one of the
// member's prompts, an ask raised here or a deliverable made here (`turnScrubberModel.ts`); the walk to one is
// `Thread.tsx`'s (`jumpToLandmark`).
//
// The mark opens the Turn Outline, the landmarks in words, each with its number: a hover peeks at it, a press keeps it,
// and a drag from the mark runs through its rows, the thread going to the one let go on. Back and on never open it, for
// it would lie over the turn they go to: a hover on one lights the row it goes to where the Outline is open already, and a
// press puts a peek away. The reader's place in the Outline is one fill: it glides as they read, and goes with the hand
// that drags. While the thread has turns not read in, the Outline starts with Show earlier.
//
// Beside a wide pane the Outline floats at the capsule's inline start. A narrow pane has no gutter for the capsule: the
// Outline is opened from More and lies over the pane's end; on a phone it is a sheet from the foot, pulled down to close
// as every sheet is. A finger gets 44px throughout.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SheetGrab } from "../kit/Sheet";
import { hapticTick } from "../platform/haptics";
import { Ic } from "../ui";
import { KIND_WORD, RAIL_SIZE, dragEnd, filterLandmarks, hopTarget, outlineFilters, outlineMost, placeOf, rollOf, scrubFrom, scrubPull, scrubSlop, scrubStrayed, scrubTo } from "./turnScrubberModel";
import type { Landmark, LandmarkKind, OutlineFilter } from "./turnScrubberModel";
import "./thread-ergonomics.css";

// A prompt row is its words alone; an ask's and a deliverable's end in a mark, after what there is to say of it (an ask's
// state, a file's revision), so they read apart from it.
const KIND_ICON: Readonly<Record<Exclude<LandmarkKind, "prompt">, string>> = { ask: "i-ask", deliverable: "i-doc" };

/** A hover rests on the mark this long before the Outline peeks out, and is away this long before it goes. */
const PEEK_MS = 140;
const LEAVE_MS = 240;

export interface TurnScrubberProps {
  /** Its own id: the Outline's, which the mark and More control. */
  id: string;
  landmarks: Accessor<readonly Landmark[]>;
  active: Accessor<string | null>;
  /** The reader is at the active landmark's own top, not further into it: a press back then goes to the one before. */
  aligned: Accessor<boolean>;
  /** The thread has earlier turns not read in: the Outline heads its rows with Show earlier. The count is of what is here. */
  more: Accessor<boolean>;
  /** Earlier turns are being read in; `onEarlier` asks for them (the thread's own Show earlier). */
  busy: Accessor<boolean>;
  onEarlier: () => void;
  /** The capsule is drawn (a wide pane, not a phone, two landmarks or more). */
  rail: Accessor<boolean>;
  /** The messages' box in the pane (its top, its height) and the capsule's distance from the pane's inline end. */
  box: Accessor<{ top: number; height: number; end: number }>;
  coarse: Accessor<boolean>;
  open: Accessor<boolean>;
  /** Opened (`pinned`: by a press, kept until closed; else a hover's peek) or closed. */
  setOpen: (on: boolean, pinned?: boolean) => void;
  pinned: Accessor<boolean>;
  mode: Accessor<"pop" | "over" | "sheet">;
  filter: Accessor<OutlineFilter>;
  setFilter: (f: OutlineFilter) => void;
  mac: boolean;
  /** Bring a landmark into sight. */
  onJump: (l: Landmark) => void;
  /** The landmark before or after the reader's, as ⌘↑ and ⌘↓ go. */
  onStep: (dir: -1 | 1) => void;
  /** Where the focus goes back to as the Outline closes, when no capsule is drawn (More). */
  returnFocus?: () => HTMLElement | null | undefined;
}

export function TurnScrubber(props: TurnScrubberProps): JSX.Element {
  let trigger: HTMLButtonElement | undefined;
  let outline: HTMLDivElement | undefined;
  let listEl: HTMLOListElement | undefined;
  let railEl: HTMLDivElement | undefined;
  let scrim: HTMLDivElement | undefined;
  const size = () => (props.coarse() ? RAIL_SIZE.coarse : RAIL_SIZE.fine);
  const shown = createMemo(() => filterLandmarks(props.landmarks(), props.filter()));
  const pills = createMemo(() => outlineFilters(props.landmarks()));
  const numbers = createMemo(() => new Map(props.landmarks().map((l, i) => [l.id, i + 1] as const)));
  const keyHint = props.mac ? "⌘↑↓" : "Ctrl ↑↓";
  const keyOf = (dir: -1 | 1) => `${props.mac ? "Meta" : "Control"}+${dir < 0 ? "ArrowUp" : "ArrowDown"}`;

  /** The row a drag has come to, and the way a hovered step goes: each lights its row before anything moves. */
  const [scrubbed, setScrubbed] = createSignal<string | null>(null, { ownedWrite: true });
  const [toward, setToward] = createSignal<-1 | 0 | 1>(0, { ownedWrite: true });
  const back = createMemo(() => hopTarget(props.landmarks(), props.filter(), props.active(), -1, props.aligned()));
  const on = createMemo(() => hopTarget(props.landmarks(), props.filter(), props.active(), 1, props.aligned()));
  const lit = createMemo(() => scrubbed() ?? (toward() < 0 ? back()?.id : toward() > 0 ? on()?.id : null) ?? null);

  const place = createMemo(() => placeOf(props.landmarks(), scrubbed() ?? props.active()), { equals: (a, b) => a.at === b.at && a.of === b.of });
  /** Whose turn the mark stands for, and which way it came, so it rolls the way the thread went (never as it is counted anew). */
  const mark = createMemo<{ id: string | null; at: number; way: -1 | 0 | 1 }>((was) => {
    const id = scrubbed() ?? props.active();
    const at = place().at;
    if (was?.at === at && was.id === id) return was;
    return { id, at, way: rollOf(props.landmarks(), was, { id, at }) };
  });

  // A hover's peek: opened a moment after the pointer comes onto the mark, closed a moment after it leaves the capsule
  // and the Outline both. A press keeps it (`pinned`). Any pointer that hovers has it, a trackpad beside a finger too.
  let peekTimer: ReturnType<typeof setTimeout> | undefined;
  const clearPeek = () => {
    clearTimeout(peekTimer);
    peekTimer = undefined;
  };
  onCleanup(clearPeek);
  const hoverIn = (e: PointerEvent) => {
    if (e.pointerType === "touch" || props.mode() !== "pop") return;
    clearPeek();
    if (!props.open()) peekTimer = setTimeout(() => props.setOpen(true, false), PEEK_MS);
  };
  const hoverOut = (e: PointerEvent) => {
    if (e.pointerType === "touch" || drag || props.pinned() || props.mode() !== "pop") return;
    clearPeek();
    peekTimer = setTimeout(() => props.setOpen(false), LEAVE_MS);
  };

  const close = () => {
    clearPeek();
    const to = trigger?.isConnected && trigger.offsetParent !== null ? trigger : props.returnFocus?.();
    const had = !!outline?.contains(document.activeElement);
    props.setOpen(false);
    if (had) queueMicrotask(() => to?.focus({ preventScroll: true }));
  };
  const toggle = () => {
    clearPeek();
    if (props.open() && props.pinned()) return close();
    props.setOpen(true, true);
  };

  // ── A drag from the mark: through the rows with the hand, the thread left be until it lets go ──
  let drag: { pointer: number; y: number; slop: number; rows: readonly Landmark[]; from: number; at: number; moved: boolean; strayed: boolean; opened: boolean } | null = null;
  /** The last press was a drag, landed or given up: the click its release ends in, however late, is no press on the
   * mark. The next press clears it. A click of the keys' own (`detail` 0) is none of its. */
  let dropped = false;
  const clicked = (e: MouseEvent) => {
    if (e.detail === 0) return toggle();
    const spent = dropped;
    dropped = false;
    if (!spent) toggle();
  };
  const press = (e: PointerEvent) => {
    dropped = false;
    const rows = shown();
    if (e.button !== 0 || !e.isPrimary || !rows.length) return;
    drag = { pointer: e.pointerId, y: e.clientY, slop: scrubSlop(e.pointerType), rows, from: scrubFrom(props.landmarks(), rows, props.active()), at: -1, moved: false, strayed: false, opened: false };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  };
  const slide = (e: PointerEvent) => {
    const d = drag;
    if (!d || e.pointerId !== d.pointer) return;
    const dy = e.clientY - d.y;
    if (!d.moved) {
      if (Math.abs(dy) < d.slop) return;
      d.moved = true;
      d.opened = !props.open();
      clearPeek();
      if (d.opened) props.setOpen(true, false);
    }
    const pull = scrubPull(dy, d.slop);
    const at = scrubTo(d.from, pull, d.rows.length);
    // Told before a move on the same row is let go by: a wander may have come to that row first, the pull only after.
    if (scrubStrayed(d.from, at, pull)) d.strayed = true;
    if (at === d.at) return;
    if (d.at >= 0 && e.pointerType === "touch") hapticTick();
    d.at = at;
    setScrubbed(d.rows[at]?.id ?? null);
  };
  const letGo = (e: PointerEvent, land: boolean) => {
    const d = drag;
    if (!d || e.pointerId !== d.pointer) return;
    drag = null;
    if (!d.moved) return;
    dropped = true;
    setScrubbed(null);
    const end = dragEnd(d, land);
    // A tap whose finger wandered: the press it was meant as, and what it opened on the way is kept.
    if (end === "press") return toggle();
    if (end === "jump") props.onJump(d.rows[d.at]!);
    // What the drag opened goes with it, so the turn landed on is seen; a mouse still over the capsule keeps its peek.
    if (d.opened && (end === "stay" || e.pointerType === "touch")) props.setOpen(false);
  };
  const giveUp = () => {
    const d = drag;
    if (!d?.moved) return false;
    drag = null;
    dropped = true;
    setScrubbed(null);
    if (d.opened) props.setOpen(false);
    return true;
  };
  // The capsule gone from under the hand (a Tile come, a narrower pane, an iPad turned): its release and its leave are
  // never heard, so the drag and the hover end here; and a peek goes with it, never left as a cover over the pane.
  createEffect(
    () => props.rail(),
    (drawn) => {
      if (drawn) return;
      drag = null;
      dropped = false;
      setScrubbed(null);
      setToward(0);
      clearPeek();
      if (props.open() && !props.pinned()) props.setOpen(false);
    },
  );

  // ── The Outline's rows: the reader's place, and what is kept in sight ──
  /** Where the mark stands in the list: at the reader's row, at the one under the hand while it drags. It glides. */
  const [here, setHere] = createSignal<{ y: number; h: number } | null>(null, { equals: (a, b) => a?.y === b?.y && a?.h === b?.h });
  const hereRow = () => listEl?.querySelector<HTMLElement>('.te-row[aria-current="location"]') ?? null;
  const litRow = () => listEl?.querySelector<HTMLElement>(".te-row[data-lit]") ?? null;
  createEffect(
    () => [props.open(), scrubbed(), props.active(), shown(), props.coarse(), props.mode(), props.more()] as const,
    ([open, hand]) => {
      queueMicrotask(() => {
        const row = open ? (hand ? litRow() : hereRow()) : null;
        setHere(row ? { y: row.offsetTop, h: row.offsetHeight } : null);
      });
    },
  );
  /** Which ends of the list have more past them: those fade deeper, so a row cut there never reads as a sliced line. And
   * the room its scroll bar takes, given back from the list's own inset: the rows end on one line, scrolling or not. */
  const edges = () => {
    const b = listEl;
    if (!b) return;
    b.toggleAttribute("data-above", b.scrollTop > 1);
    b.toggleAttribute("data-below", b.scrollTop < b.scrollHeight - b.clientHeight - 1);
    // Written when it changes, never on every scroll.
    const bar = `${b.offsetWidth - b.clientWidth}px`;
    if (b.style.getPropertyValue("--_sb") !== bar) b.style.setProperty("--_sb", bar);
  };
  // Earlier turns read in come in above: the list is scrolled by the room they took, so the row that was first stays where
  // it was, and the mark stands on its row at once (it has not moved, its number has). Show earlier gone with the last of
  // them, a focus in it goes to that row.
  let first: { id: string; filter: OutlineFilter; y: number } | null = null;
  let earlierBtn: HTMLButtonElement | undefined;
  let earlierFocus = false;
  const leftEarlier = (e: FocusEvent) => {
    const el = e.currentTarget as HTMLElement;
    if (e.relatedTarget) earlierFocus = false;
    // No next focus: the row may be going with the focus in it, or the window lost it.
    else queueMicrotask(() => void (el.isConnected && document.activeElement !== el && (earlierFocus = false)));
  };
  const keepFirst = (rows: readonly Landmark[]) => {
    const box = listEl;
    const drawn = box && rows.length ? box.querySelectorAll<HTMLElement>(".te-row") : null;
    const filter = props.filter();
    if (!box || !drawn?.[0]) return void (first = null);
    const row = first?.filter === filter ? drawn[rows.findIndex((l) => l.id === first!.id)] : undefined;
    const by = row ? row.offsetTop - first!.y : 0;
    if (by) {
      box.dataset.still = "";
      box.scrollTop += by;
      requestAnimationFrame(() => requestAnimationFrame(() => delete box.dataset.still));
    }
    if (earlierFocus && !earlierBtn?.isConnected) {
      earlierFocus = false;
      (row ?? drawn[0]).focus({ preventScroll: true });
    }
    first = { id: rows[0]!.id, filter, y: drawn[0].offsetTop };
    edges();
  };
  createEffect(
    () => [props.open() ? shown() : [], props.more(), props.coarse(), props.mode()] as const,
    ([rows]) => queueMicrotask(() => keepFirst(rows)),
  );
  /** A row brought into sight in the list alone, a row's room left past it so what comes next is seen; or to its middle. */
  const reveal = (row: HTMLElement | null, middle: boolean) => {
    const box = listEl;
    if (!row || !box) return;
    const room = middle ? (box.clientHeight - row.offsetHeight) / 2 : row.offsetHeight + 8;
    // To the middle by whole rows, so none is cut at the list's head.
    const top = middle ? Math.round((row.offsetTop - room) / row.offsetHeight) * row.offsetHeight : row.offsetTop - room;
    const end = row.offsetTop + row.offsetHeight + room - box.clientHeight;
    if (middle || box.scrollTop > top) box.scrollTop = top;
    else if (box.scrollTop < end) box.scrollTop = end;
    edges();
  };
  // As it opens, the reader's row stands in the middle of a long list; after, it stays in sight as they read, and the lit
  // row as they drag.
  createEffect(
    () => ({ open: props.open(), lit: lit(), active: props.active() }),
    (v, was) => {
      if (!v.open) return;
      const fresh = !was?.open;
      queueMicrotask(() => {
        if (fresh) reveal(hereRow(), true);
        if (v.lit) reveal(litRow(), false);
        else if (!fresh) reveal(hereRow(), false);
      });
    },
  );
  // The rows, the filter or the pane's height changed with no scroll to say so: read again once they are laid out.
  createEffect(
    () => [props.open(), shown(), pills().length, props.more(), props.box(), props.coarse(), props.mode()] as const,
    ([open]) => void (open && queueMicrotask(edges)),
  );
  // Opened by a press or from More: the focus goes to the row the reader is at.
  createEffect(
    () => (props.open() && props.pinned() ? props.mode() : null),
    (m) => {
      if (!m) return;
      queueMicrotask(() => {
        const to = hereRow() ?? outline?.querySelector<HTMLElement>(".te-row") ?? outline?.querySelector<HTMLElement>(".te-t");
        to?.focus({ preventScroll: true });
      });
    },
  );

  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    if (e.key === "Escape" && giveUp()) return e.preventDefault();
    if (!props.open()) return;
    if (e.key === "Escape") {
      if (document.querySelector('[data-slot=menu-content]:popover-open:not([data-closed]), [role="dialog"][aria-modal="true"]:not([data-closed])')) return;
      e.preventDefault();
      close();
      return;
    }
    // Up, Down, Home and End move along the rows while the focus is in them, Show earlier the first of them.
    if (e.metaKey || e.ctrlKey || e.altKey || !outline?.contains(document.activeElement)) return;
    const rows = [...outline.querySelectorAll<HTMLElement>(".te-earlier, .te-row")];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    const to = e.key === "ArrowDown" ? at + 1 : e.key === "ArrowUp" ? at - 1 : e.key === "Home" ? 0 : e.key === "End" ? rows.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    const row = rows[Math.max(0, Math.min(rows.length - 1, to))]!;
    row.focus({ preventScroll: true });
    reveal(row, false);
  };
  // A press outside the capsule and the Outline closes a popover (an overlay has its scrim).
  const onDown = (e: PointerEvent) => {
    if (!props.open() || props.mode() !== "pop") return;
    const t = e.target as Node | null;
    if (t && (outline?.contains(t) || railEl?.contains(t))) return;
    if (t instanceof Element && t.closest("[data-slot=menu-content]")) return;
    clearPeek();
    props.setOpen(false);
  };
  if (typeof document !== "undefined") {
    document.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", onDown, true);
    onCleanup(() => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("pointerdown", onDown, true);
    });
  }

  const jump = (l: Landmark) => {
    props.onJump(l);
    // Over the pane or from the foot, the Outline goes so the turn is seen; beside the capsule it stays for the next.
    if (props.mode() !== "pop") close();
  };

  const railStyle = (): JSX.CSSProperties => {
    const b = props.box();
    const s = size();
    return { top: `${Math.round(b.top + (b.height - s.h) / 2)}px`, "inset-inline-end": `${b.end}px`, width: `${s.w}px`, height: `${s.h}px` };
  };
  const popStyle = (): JSX.CSSProperties | undefined => {
    if (props.mode() !== "pop") return undefined;
    const b = props.box();
    const s = size();
    // Centred on the capsule by its own margins (never half a pixel off), and never past the messages' box; 8px from the
    // capsule as drawn, which stands in from a finger's box.
    return { top: `${b.top}px`, bottom: `calc(100% - ${b.top + b.height}px)`, "max-height": `${outlineMost(b.height, props.coarse(), pills().length > 2)}px`, "inset-inline-end": `${b.end + s.w - s.side + 8}px` };
  };

  const step = (dir: -1 | 1): JSX.Element => {
    const to = () => (dir < 0 ? back() : on());
    return (
      <button
        type="button"
        class="te-step"
        data-dir={dir < 0 ? "back" : "on"}
        aria-label={dir < 0 ? "Previous turn" : "Next turn"}
        aria-keyshortcuts={keyOf(dir)}
        aria-disabled={to() ? undefined : "true"}
        onPointerEnter={(e) => {
          if (e.pointerType === "touch") return;
          if (!props.open()) clearPeek();
          setToward(dir);
        }}
        onPointerLeave={() => setToward(0)}
        onClick={() => {
          if (!to()) return;
          props.onStep(dir);
          // A peek goes, so the turn gone to is seen. One kept open stays, and one filtered: the steps go by its filter.
          if (!props.open() || props.pinned() || props.filter() !== "all") return;
          clearPeek();
          props.setOpen(false);
        }}
      >
        <Ic i="i-down" class="ic" />
      </button>
    );
  };

  return (
    <>
      <Show when={props.rail()}>
        <div
          class="te-rail"
          ref={(el: HTMLDivElement) => (railEl = el)}
          role="group"
          aria-label="Turns"
          data-coarse={props.coarse() ? "" : undefined}
          data-open={props.open() ? "" : undefined}
          data-scrub={scrubbed() ? "" : undefined}
          style={railStyle()}
          onPointerEnter={(e) => void (e.pointerType !== "touch" && props.open() && clearPeek())}
          onPointerLeave={hoverOut}
        >
          {step(-1)}
          <button
            type="button"
            class={props.open() && props.pinned() ? "te-trg on" : "te-trg"}
            ref={(el: HTMLButtonElement) => (trigger = el)}
            aria-label={place().at ? `Turn outline, ${place().at} of ${place().of}` : "Turn outline"}
            aria-expanded={props.open() ? "true" : "false"}
            aria-controls={props.open() ? props.id : undefined}
            onClick={clicked}
            onPointerEnter={hoverIn}
            onPointerDown={press}
            onPointerMove={slide}
            onPointerUp={(e) => letGo(e, true)}
            onPointerCancel={(e) => letGo(e, false)}
            onLostPointerCapture={(e) => letGo(e, false)}
          >
            {/* Drawn anew for each turn gone to, so its roll plays from the start. */}
            <For each={[mark()]}>
              {(m) => (
                <span
                  class="te-rows"
                  aria-hidden="true"
                  data-way={m.way || undefined}
                  data-none={m.at ? undefined : ""}
                  data-first={place().at <= 1 ? "" : undefined}
                  data-last={place().at >= place().of ? "" : undefined}
                >
                  <span class="te-now" />
                </span>
              )}
            </For>
          </button>
          {step(1)}
        </div>
      </Show>
      <Show when={props.open() && props.landmarks().length > 0}>
        <Show when={props.mode() !== "pop"}>
          <div class="te-ol-scrim" ref={(el: HTMLDivElement) => (scrim = el)} data-mode={props.mode()} aria-hidden="true" onClick={close} />
        </Show>
        <div
          class="te-ol"
          id={props.id}
          ref={(el: HTMLDivElement) => (outline = el)}
          data-mode={props.mode()}
          data-scrub={scrubbed() ? "" : undefined}
          role="dialog"
          aria-labelledby={`${props.id}-t`}
          style={popStyle()}
          onPointerEnter={hoverIn}
          onPointerLeave={hoverOut}
        >
          <Show when={props.mode() === "sheet"}>
            <SheetGrab onDismiss={close} scrim={() => scrim ?? null} />
          </Show>
          <div class="te-hd">
            <h2 class="te-t" id={`${props.id}-t`} tabindex="-1">
              Turn outline
            </h2>
            <Show when={!props.coarse() && props.mode() !== "sheet"}>
              <span class="te-kh num" dir="ltr" aria-hidden="true">
                {keyHint}
              </span>
            </Show>
            {/* Beside the capsule its mark closes it, and Escape, and a press anywhere else. A screen reader under a
                finger has none of those inside it: a Close it reads, never drawn and never a stop for Tab. */}
            <Show
              when={props.mode() !== "pop"}
              fallback={
                <button type="button" class="sr" tabindex="-1" onClick={close}>
                  Close turn outline
                </button>
              }
            >
              <button type="button" class="ib te-x" aria-label="Close turn outline" title="Close" onClick={close}>
                <Ic i="i-x" class="ic s" />
              </button>
            </Show>
          </div>
          <Show when={pills().length > 2}>
            <div class="te-fl" data-scroll-x="">
              <div class="te-seg" role="toolbar" aria-label="Show">
                <For each={pills()} keyed={(p) => p.id}>
                  {(p) => (
                    <button type="button" class="te-pill" aria-pressed={props.filter() === p().id ? "true" : "false"} onClick={() => props.setFilter(p().id)}>
                      <span>{p().label}</span>
                      <span class="te-pill-n num">{p().count}</span>
                    </button>
                  )}
                </For>
              </div>
            </div>
          </Show>
          <ol
            class="te-list te-ol-list"
            ref={(el: HTMLOListElement) => (listEl = el)}
            aria-label="Landmarks"
            style={{ "--_dg": `${Math.max(2, `${props.landmarks().length}`.length)}` }}
            onScroll={edges}
          >
            <Show when={props.more()}>
              <li class="te-li">
                <button
                  type="button"
                  class="te-earlier"
                  ref={(el: HTMLButtonElement) => (earlierBtn = el)}
                  aria-disabled={props.busy() ? "true" : undefined}
                  onFocusIn={() => (earlierFocus = true)}
                  onFocusOut={leftEarlier}
                  onClick={props.onEarlier}
                >
                  <Ic i="i-up" class="ic s te-ri" />
                  <span class="te-rn one">{props.busy() ? "Loading earlier…" : "Show earlier"}</span>
                </button>
              </li>
            </Show>
            <Show when={here()}>{(h) => <li class="te-here" role="presentation" aria-hidden="true" style={{ transform: `translateY(${h().y}px)`, "--_h": `${h().h}px` }} />}</Show>
            <For each={shown()} keyed={(l) => l.id}>
              {(l) => (
                <li class="te-li">
                  <button
                    type="button"
                    class="te-row"
                    data-kind={l().kind}
                    data-lit={lit() === l().id ? "" : undefined}
                    aria-current={props.active() === l().id ? "location" : undefined}
                    aria-label={`${KIND_WORD[l().kind]}, ${l().label}${l().meta ? `, ${l().meta}` : ""}`}
                    title={l().label}
                    onClick={() => jump(l())}
                  >
                    <span class="te-no num">{numbers().get(l().id)}</span>
                    <span class="te-rn one" dir="auto">
                      {l().label}
                    </span>
                    <Show when={l().kind !== "prompt"}>
                      <span class="te-mk">
                        {/* What it is, its mark says: only what there is to say of it is a word. */}
                        <Show when={l().meta && l().meta !== KIND_WORD[l().kind]}>
                          <span class="te-tk">{l().meta}</span>
                        </Show>
                        <Ic i={KIND_ICON[l().kind as Exclude<LandmarkKind, "prompt">]} class="ic s te-ri" />
                      </span>
                    </Show>
                  </button>
                </li>
              )}
            </For>
          </ol>
        </div>
      </Show>
    </>
  );
}
