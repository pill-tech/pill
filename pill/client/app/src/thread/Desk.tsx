// The Desk: a thread's owner pal lives at the composer, the place you talk to it (Pill Pals, Wave D).
//
// - A new thread: the owner stands centre stage above the composer, 124px with its halo, beside its role's
//   name and what it is for. After the first message it walks to its desk. A Home thread of the assistant whose
//   picture is set shows that picture there instead, an 80px circle (the pal still works at the desk after).
// - A wide pane: the owner stands 112px tall beside the composer, outside the reading column, turned
//   towards it, and stays there while the thread scrolls.
// - A narrow pane (a tablet's, a narrow desktop window): while it works (thinking, a tool, done, an error) it stands
//   56px tall on the composer's top edge, with Done beside it. What it is on shows there only once scrolled up (the
//   thread's own live end says it), and what stopped likewise when the thread's end says it too (its Stuck line, the
//   last turn's failure notice: `errorAtEnd`); a failure with no turn to say it always shows. At rest it steps into
//   the composer's left end (Composer's `pal`), so no row is spent on it.
// - A phone, upright or on its side: the owner never stands at the composer, so the composer keeps the screen's
//   width. The band comes only to say what is out of sight (the live end's line once scrolled up; what stopped once
//   scrolled up, or at the end too when the thread's end does not say it) or to give the way back to the latest. A
//   new thread's intro still stands it centre stage.
// - Needs you: it climbs onto the ask it waits on (Thread perches it on that card), 60px tall.
// - Helpers never stand here: the Desk holds the owner alone, so no crowd of pals follows the reader down the
//   screen. Each helper stands in its own card in the thread (Thread's Helper), and scrolls away with it.
// - Capsules on (`pals` false): there are no pals, so no pane keeps a place for one. The band comes only for its words
//   (Done, what stopped, what runs once scrolled up) or the way back to the latest, never as an empty row.
// - Scrolled up: the owner stays on tablet and desktop panes (on phones no owner stands at the composer); a control
//   at the band's right end goes back to the latest.

import { Show, createEffect, createSignal, onSettled, untrack } from "solid-js";
import { onUnpark, useParked } from "./parked";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { PalStage } from "../board/pillPal/Stage";
import { AssistantAvatar } from "../assistant/AssistantAvatar";
import type { PalClip } from "../board/pillPal/Stage";
import { widthFor } from "../board/pillPal/cut";
import { deskOver, deskPlace } from "./deskState";
import type { DeskState } from "./deskState";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";

export { deskBandStatus, deskCovers, deskOver, deskPlace, deskState, deskStatus, emptyThread, isMobileViewport, restsIn, threadErrorAtEnd } from "./deskState";
export type { DeskPlace, DeskPlaceFacts, DeskState, ErrorAtEndFacts } from "./deskState";

/** Heights, in CSS pixels, of the owner at each place it stands. */
export const DESK = { intro: 124, side: 112, edge: 56, perch: 60, rest: 48, picture: 80 } as const;
/** A wide pane: at least this wide, with room beside the composer for the owner and a gap either side. */
const WIDE_FROM = 860;
const SIDE_GAP = 10;

export interface OwnerPal {
  role: string;
  handle: string | null;
  hue: number | null;
  harness: string | null;
  /** A project's Hive: the project's id, so each project's Hive is its own. */
  seed?: string | null;
  glow: boolean;
}

/** The owner's pal at one height (its cut follows from it), facing the composer. It always stands on a UI edge (the
 *  composer, an ask), so its contact shadow is the tight one. */
export function DeskPal(props: { owner: OwnerPal; size: number; clip: PalClip; facing?: "front" | "left" | "right"; class?: string }): JSX.Element {
  return (
    <PalStage
      class={props.class}
      role={props.owner.role}
      handle={props.owner.handle}
      hue={props.owner.hue}
      harness={props.owner.harness}
      seed={props.owner.seed ?? null}
      glow={props.owner.glow}
      clip={props.clip}
      size={props.size}
      facing={props.facing}
      calm
      edge
    />
  );
}

export interface DeskProps {
  owner: OwnerPal;
  /** What the owner plays (the thread header's calm clip). */
  clip: PalClip;
  state: DeskState;
  /** The line beside the owner (deskStatus): the thought it is on, the action it runs, why it waits, Done, or what stopped it. */
  status: string;
  /** The role's name and what it is for (a new thread's intro). */
  name: string;
  purpose: string;
  /** A Home thread of the workspace's assistant: its intro shows the assistant's picture, where one is set. */
  assistant?: boolean;
  /** The thread can be messaged: the composer is under the Desk. */
  composer: boolean;
  /** The owner is perched on an ask card in the thread (Thread draws it there). */
  perched: boolean;
  /** The reader scrolled away from the latest. */
  away: boolean;
  onJump: () => void;
  /** A wide pane: the owner stands beside the composer. */
  onWide?: (wide: boolean) => void;
  wide: boolean;
  /** A phone, upright or on its side: the owner never stands at the composer. */
  mobile?: boolean;
  /** The thread's end already says what stopped (the live end's Stuck line, the last turn's failure notice). */
  errorAtEnd?: boolean;
  /** Pill Pals are drawn (left out: they are); false with capsules on. */
  pals?: boolean;
  /** How much of the messages there is to lay a band over (`msgsRoom` in Thread.tsx): 0, nothing; 1, Jump to latest alone;
   *  2 and up (left out: up), all of it. */
  room?: number;
}

export function Desk(props: DeskProps): JSX.Element {
  let box: HTMLDivElement | undefined;
  const [at, setAt] = createSignal<{ x: number; b: number }>({ x: 0, b: 16 }, { ownedWrite: true });
  const parked = useParked();
  let missed = false;
  onUnpark(parked, () => {
    if (missed) remeasure();
    missed = false;
  });

  // Where the composer sits in the pane: the side owner stands at its left, its feet level with its floor. A pane
  // is wide when it is at least 860px across and the space beside the composer holds the owner.
  onSettled(() => {
    const host = box?.parentElement;
    if (!host || typeof ResizeObserver === "undefined") return;
    const measure = () => {
      if (!box) return;
      // Its pane out of sight: where it stood stands, and it is read as the pane is back.
      if (untrack(parked)) return void (missed = true);
      // The side owner's real width: with no harness it has no halo, so it is cut in the wider Window A.
      const sideW = widthFor(DESK.side, !!props.owner.harness);
      const anchor = host.querySelector<HTMLElement>(":scope>.cmp .comp") ?? box;
      const hr = host.getBoundingClientRect();
      if (hr.width === 0) return;
      const dr = box.getBoundingClientRect();
      const ar = anchor.getBoundingClientRect();
      // From the Desk's own box (the side owner is placed in it): the composer's left, and its floor below the Desk.
      const x = Math.round(ar.left - dr.left);
      const b = Math.round(dr.bottom - ar.bottom);
      const prev = at();
      if (prev.x !== x || prev.b !== b) setAt({ x, b });
      props.onWide?.(hr.width >= WIDE_FROM && ar.left - hr.left >= sideW + SIDE_GAP * 2);
    };
    const ro = new ResizeObserver(measure);
    ro.observe(host);
    const cmp = host.querySelector<HTMLElement>(":scope>.cmp");
    if (cmp) ro.observe(cmp);
    remeasure = () => {
      requestAnimationFrame(measure);
    };
    measure();
    return () => {
      remeasure = () => {};
      ro.disconnect();
    };
  });
  // The composer can come and go (a thread that becomes messageable) and the band grows or shrinks with the state.
  let remeasure = (): void => {};
  createEffect(
    () => [props.state, props.composer, props.away, !!props.owner.harness, !!props.mobile] as const,
    () => {
      remeasure();
    },
  );

  // Where the owner stands and what the band says (deskPlace). In a narrow tablet or desktop pane the owner stands on
  // the band while it works or waits for a slot, when it waits on you with no card to stand on, or at rest when there
  // is no composer to step into; in a wide one beside the composer. On a phone it never stands at the composer.
  // While it works or waits for a slot, the thread's own live end (Live, or SlotWait for a queued turn) says the
  // thought, the action or the wait, in every pane: the band says it only when the reader is scrolled away from that
  // end, never a second copy under it. What stopped likewise when the thread's end says it (errorAtEnd), else always;
  // Done too, beside the owner, where it stands there.
  // Scrolled up, the way back to the latest sits at the band's right end, just over the composer.
  const facts = () => ({
    state: props.state,
    status: props.status,
    wide: props.wide,
    mobile: !!props.mobile,
    perched: props.perched,
    composer: props.composer,
    away: props.away,
    errorAtEnd: !!props.errorAtEnd,
    pals: props.pals,
  });
  const place = () => deskPlace(facts());
  // A band there only because the reader scrolled away (the way back to the latest, and on a phone what it is on) is
  // laid over the thread's foot, never a row of its own (`deskOver`): as a row it took 44px from the thread's pane the
  // moment the end was let go of, and gave them back as it was held again, so the pane resized on the very frame the
  // reader's first scroll up came (and again on Jump to latest). Both of the thread's follows read that resize (Thread's
  // `endNow`, the long list's `restore`): the end written back under the reader's scroll, the turn read nudged 44px. A
  // band shown at the end too (the owner working on a narrow pane, what stopped) stays in the flow: away, it only gains
  // its button.
  const over = () => deskOver(facts());
  // Over messages too short for it the band says nothing, its fade as tall as they are: the button alone, then nothing at
  // all where that would not fit either (a phone's keys, or a phone on its side). Beside a wide pane's composer the button
  // covers none of them.
  const short = () => over() && (props.room ?? 2) < 2;
  const onBand = () => place().onBand;
  const sideOwner = () => place().sideOwner;
  const status = () => (short() ? "" : place().status);
  const band = () => place().band && !(short() && !props.room && !props.wide);

  return (
    <div
      ref={(el) => (box = el)}
      class="desk"
      data-desk={props.state}
      data-wide={props.wide ? "" : undefined}
      data-short={(props.room ?? 2) >= 2 ? undefined : props.room ? "words" : "all"}
      data-jump={band() && props.away ? "" : undefined}
      style={{ "--desk-x": `${at().x}px`, "--desk-b": `${at().b}px` }}
    >
      <Show when={props.state === "new"}>
        <div class="desk-intro">
          {props.assistant ? (
            // The assistant's own picture beside its name, where one is set; else its pal, as before.
            <AssistantAvatar size={DESK.picture} fallback={<DeskPal owner={props.owner} size={DESK.intro} clip={props.clip} />} />
          ) : (
            <DeskPal owner={props.owner} size={DESK.intro} clip={props.clip} />
          )}
          <div class="desk-who">
            <p class="desk-name">{props.name}</p>
            <Show when={props.purpose}>
              <p class="desk-why">{props.purpose}</p>
            </Show>
          </div>
        </div>
      </Show>
      <Show when={band()}>
        <div class={`desk-band${props.state === "needs" && !props.mobile && props.pals !== false ? " up" : ""}${over() ? " over" : ""}`} data-says={onBand() || status() ? "" : undefined}>
          <Show when={onBand()}>
            <span class="desk-own" aria-hidden="true">
              <DeskPal owner={props.owner} size={props.state === "needs" ? DESK.perch : DESK.edge} clip={props.clip} facing="right" />
            </span>
          </Show>
          <Show when={status()}>
            <p class="desk-st one" title={status()}>
              {status()}
            </p>
          </Show>
          <Show when={props.away}>
            <button type="button" class="ib desk-dn" aria-label={t("thread.desk.toLatest")} title={t("thread.desk.toLatest")} onClick={() => props.onJump()}>
              <Ic i="i-down" />
            </button>
          </Show>
        </div>
      </Show>
      <Show when={sideOwner()}>
        <span class="desk-side" aria-hidden="true">
          <DeskPal owner={props.owner} size={DESK.side} clip={props.clip} facing="right" />
        </span>
      </Show>
    </div>
  );
}
