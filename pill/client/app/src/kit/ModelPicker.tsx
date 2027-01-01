// The unified model picker (spec 5.4; ruling 41): one part wherever a model is chosen. It chooses three things in one
// place, the harness, the model and the effort, and applies every change at once: there is no button to confirm.
//
// Two makes of the same four parts. Desktop: the library's Popover from the control that opened it, 344 wide, 4 under
// the control (or above it, by the library's own collision rule), its start on the control's start. Phone: the same
// Popover presented as a sheet from the foot, titled "Model" with Close; the field does not take the focus there, or
// the keyboard would cover the list.
//
//   1. Search: "Search models", over the name only, across every harness. While there is text the strip is set aside.
//   2. The strip: Favourites (a star), one mark per harness, then a plus, the link "Add models".
//   3. The list: a row is one model under one harness. On the desktop a row under the pointer or the keys shows its
//      effort's name, one bar per effort, and its star; a press on a bar chooses the model with that effort and closes.
//      On the phone the chosen row says its effort in a chip, and every row ends in its star.
//   4. The dock: the chosen model's effort slider, and its harness switch where more than one harness runs it; under
//      the slider, where the model is offered at more than one speed, the speed control (Standard, Fast, Ultra Fast).
//      Standard is always first and the default: nothing here ever picks a faster speed on its own.
//
// The box is sized to the view it shows (a harness's rows, or Favourites), as it opens and on a change of view, and
// kept while a search narrows the list, so nothing jumps as one types. Favourites
// ride on the member's interface preferences (`Member.ui_prefs.favorite_models`, `member.set_ui_prefs`), so they are
// the same on every device; a screen may give its own store (`favs`). The view, the search and the scroll are not kept.
//
// Screens reach it through `thread/Picker.tsx`, which draws where a thread runs as a chip of its own beside it; the
// new project sheet mounts it directly. Either way the screen gives it the shared catalogue (`thread/pickerData.ts`,
// worked out once for every picker on the screen): its rows, their lookups (`index`), the stars and the pictures.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import { t } from "../i18n/t";
import { isImeComposing } from "./ime";
import type { JSX } from "@solidjs/web";
import { Popover, PopoverClose, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { favoriteModelKey, resolveMemberUiPrefs, toggleFavoriteModel } from "@pill/sync";
import type { FavoriteModel } from "@pill/sync";
import { hubSaidFeatures, status, the, useRow } from "../sync";
import { Ic, Pg, markOf as markIdOf } from "../ui";
import { hapticTick } from "../platform/haptics";
import { afterFonts } from "../md/codeStop";
import { onAddressChange, phone } from "./frame";
import { useLeaving } from "./leaving";
import { openRows } from "./openRows";
import {
  ADD_MODELS,
  DOCK_ROOM,
  FAVS,
  PICK_WORDS as W,
  SPEED_LABELS,
  barHeight,
  chipFaceOf,
  cycleKey,
  dockKind,
  effortFor,
  effortWord,
  emptyWords,
  favKey,
  fillShare,
  harnessName,
  harnessesOf,
  keptEffort,
  openChange,
  pressedSpeed,
  mostRows,
  openScroll,
  oneSource,
  openingView,
  pickKey,
  viewRows,
  readValue,
  rowLabel,
  rowIn,
  rowName,
  rowOf,
  rowSpeeds,
  sameValue,
  shownRows,
  speedBolts,
  speedFor,
  runsAt,
  speedOn,
  stateIsFault,
  stateSaid,
  stopIndex,
  stopKey,
  stopNamesShown,
  stopsOf,
  swapHarness,
  tabStopOf,
  twinsOf,
} from "./modelPick";
import type { DockKind, PickRow, PickValue, RowIndex } from "./modelPick";
import "./model-picker.css";

export type { PickRow, PickValue, RowIndex };

/** Where the stars are kept: `has` may be reactive; `toggle` turns one on or off. */
export interface Favs {
  has(key: string): boolean;
  toggle(key: string): void;
}

/**
 * The member's own stars (`Member.ui_prefs.favorite_models`), the same on every device. A star turns at once on this
 * screen and is sent with `member.set_ui_prefs`; the member row's answer takes its place when it comes.
 */
export function useMemberFavs(): Favs {
  const me = useRow("member", () => status()?.member ?? null);
  const [mine, setMine] = createSignal<FavoriteModel[] | null>(null);
  createEffect(me, () => {
    setMine(null);
  });
  const prefs = createMemo(() => {
    const p = resolveMemberUiPrefs(me() ?? null);
    const m = mine();
    return m ? { ...p, favoriteModels: m } : p;
  });
  // The stars as a set of keys, made once per change of them: every row of every open asks `has`, and a walk of the
  // member's list for each would be rows times stars.
  const stars = createMemo(() => favSet(prefs().favoriteModels));
  const split = (key: string): [string, string] => {
    const at = key.indexOf("\u0001");
    return at < 0 ? [key, ""] : [key.slice(0, at), key.slice(at + 1)];
  };
  return {
    has: (key) => stars().has(key),
    toggle: (key) => {
      const [harness, model] = split(key);
      const next = toggleFavoriteModel(prefs(), { harness, model });
      setMine(next);
      try {
        the().setMemberUiPrefs({ favorite_models: next });
      } catch {
        // No hub yet: the star holds on this screen only.
      }
    },
  };
}

/**
 * The member's stars as a set of `favKey`s, the same as `isFavoriteModel` answers one by one (the sync package's
 * `favoriteModelKey`: harness and model, as saved).
 */
export function favSet(list: readonly FavoriteModel[] | null | undefined): Set<string> {
  const out = new Set<string>();
  for (const f of list ?? []) if (f) out.add(favoriteModelKey(f));
  return out;
}

/** A harness's own picture (`harness.set_icon`) by its id, where it has one. */
export type IconOf = (harness: string | null | undefined) => string | null;

/**
 * A harness's mark, by its id or its name: its own picture where the screen gives one (`icon`), else the app's own
 * marks (`Pg`), the server for one it has none for.
 */
export function HarnessMark(props: { harness: string | null | undefined; icon?: string | null; small?: boolean }): JSX.Element {
  return (
    <span class={props.small ? "u-mp-mk s" : "u-mp-mk"} aria-hidden="true">
      <Pg harness={props.harness} icon={props.icon ?? null} />
    </span>
  );
}

/** The speed's mark: one bolt for Fast, two for Ultra Fast, so the tier reads where its word has no room.
 *  The pair is no `<span>`: a narrow line hides the chip's word by that (picker-rows.css). */
export function Bolts(props: { n: 1 | 2; class?: string }): JSX.Element {
  return (
    <Show when={props.n === 2} fallback={<Ic i="i-bolt" class={props.class ?? "u-ic"} />}>
      <i class={props.class ? `u-mp-2 ${props.class}` : "u-mp-2"} aria-hidden="true">
        <Ic i="i-bolt" class="u-ic" />
        <Ic i="i-bolt" class="u-ic" />
      </i>
    </Show>
  );
}

/** A row's mark: by its harness's name (the app's marks know both), with the picture its harness id has. */
const markOf = (r: PickRow, iconOf: IconOf | undefined, small?: boolean): JSX.Element => <HarnessMark harness={r.harnessName ?? r.harness} icon={iconOf?.(r.harness)} small={small} />;

export interface ModelPickerProps {
  /**
   * The catalogue: one entry a row. A function is read as the picker opens, watched while it is open with no rows, and
   * read once more if it opened before `settled`.
   */
  rows: readonly PickRow[] | (() => readonly PickRow[]);
  /** Whether `rows` is the whole catalogue: opened before it is, the picker has no rows until then. Left out, it is. */
  ready?: () => boolean;
  /**
   * Whether `rows` is what it will stay: opened before it is, the picker shows the rows there are, and takes them once
   * more when it is. Left out, once the hub has said what it offers (its first welcome).
   */
  settled?: () => boolean;
  value: Partial<PickValue> | null | undefined;
  /** Counts the picks refused: each new count puts an open picker back on `value`, which a refusal leaves as it was. */
  revert?: number;
  /** Called once for every settled change, with a new value. A press on the row already chosen calls it with an equal one. */
  onChange: (v: PickValue) => void;
  /** The chip's words with no model: "Choose a model", "Auto", "Default model", "Add". */
  none?: string;
  /** The words of a first row that picks no model ("Auto", "Default model"). Left out, there is no such row. */
  clear?: string;
  /** The word of a first stop that clears the effort. Left out, there is no such stop. */
  unset?: string;
  /** The box's name, and the chip's. A function of the value and its row on the chip. */
  label?: string | ((v: PickValue, row: PickRow | null) => string);
  favs?: Favs;
  /** Where the plus goes. Left out, Settings, Models. */
  add?: string;
  /** The screen is stopped until a model is chosen: with none, the chip's words are in the fault colour. */
  fault?: boolean;
  disabled?: boolean;
  /** Where it opens: under the control unless it sits low on the screen, as a composer's chip does ("top"). */
  side?: "top" | "bottom";
  /**
   * `away`: its chip had stepped out and nothing else took the focus, so the focus has no chip to go back to. `left`: the
   * address changed under it: nobody closed it. `to`: what was pressed, or took the focus, instead (`wentTo`): the focus is
   * that one's.
   */
  onClose?: (away: boolean, left?: boolean, to?: Element | null) => void;
  /**
   * Handed the picker's own open, for a caller that opens it without a press on its chip (the composer's `/model`).
   * `mine`: the caller moves the focus itself once it closes (`onClose`), so ui-sdk, which would give it back to what had
   * it before (the words, and a phone's keyboard with them), moves none.
   */
  opener?: (open: (mine?: boolean) => boolean) => void;
  /** What it stands on while its chip is not drawn (`useStand`). */
  stand?: () => HTMLElement | null | undefined;
  class?: string;
  /** A harness's own picture (`harness.set_icon`), by its id: on the chip, the strip, the rows and the dock. */
  iconOf?: IconOf;
  /**
   * The catalogue's lookups (`indexRows`), kept by the screen with its rows: a shut chip finds its row through them
   * and never reads the catalogue. Left out, a shut chip walks `rows`.
   */
  index?: () => RowIndex;
  /**
   * Whether a speed (service tier) may be picked here. Left out, yes: a model offered at more than one speed shows the
   * speed control, and the chip says a speed faster than Standard. False where the hub takes none (Dictation's and
   * Memory's cleanup, a project a thread proposes): no control, nothing on the chip, and the value names no speed.
   */
  allowSpeed?: boolean;
  /**
   * Whether the source may be picked, where a harness on several (OpenCode, Pi) runs one model on more than one. Only
   * where the screen's command takes it (a thread's, a role's); left out, one row a model, and the value names none.
   */
  allowSource?: boolean;
}

/** The source on the shut chip. Of two keys of one provider ("OpenRouter (Work)"), a narrow line cuts what they share. */
function ChipSource(props: { name: string }): JSX.Element {
  const at = () => (props.name.endsWith(")") ? props.name.lastIndexOf(" (") : -1);
  return (
    <span class="u-mp-src u-mp-chip-src">
      <span class="u-mp-src-h">{at() > 0 ? props.name.slice(0, at()) : props.name}</span>
      <Show when={at() > 0}>
        <span class="u-mp-src-t">{props.name.slice(at())}</span>
      </Show>
    </span>
  );
}

/** Whether a view chosen on the strip is still there: Favourites always is, a harness's while it has rows. */
const hasView = (rows: readonly PickRow[], view: string): boolean => view === FAVS || rows.some((r) => r.harness === view);

const drawn = (el: HTMLElement | null | undefined) => !!el?.getClientRects().length;

/**
 * What an open popover stands on when its chip is not drawn, as a narrow composer's is not while there is something to
 * send: `other()`, the composer itself. Undefined while the chip is drawn (it stands on that), and for a phone's sheet,
 * which stands on nothing. A chip that steps out under an open popover hands it over; it then stays there until it
 * closes, so it never moves back under the pointer. Only where what it stands on goes itself (the last queued message
 * sent, its strip with it) is `other()` asked again.
 */
export function useStand(open: () => boolean, chip: () => HTMLElement | null | undefined, other: () => HTMLElement | null | undefined): () => HTMLElement | undefined {
  const [gone, setGone] = createSignal<boolean | null>(null, { ownedWrite: true });
  const [lost, setLost] = createSignal(0, { ownedWrite: true });
  createEffect(open, (o) => {
    const el = o ? chip() : null;
    if (!el || typeof ResizeObserver === "undefined") return;
    let first = true;
    // Told once as it starts, the page laid out, then whenever the chip's box changes: one no longer drawn has none.
    const seen = new ResizeObserver(() => {
      if (first || !drawn(el)) setGone(!drawn(el));
      first = false;
    });
    seen.observe(el);
    return () => (seen.disconnect(), setGone(null));
  });
  // Kept while it goes: it leaves from where it stood.
  const stand = createMemo((was?: HTMLElement): HTMLElement | undefined => {
    if (!open()) return was;
    lost();
    return !phone() && (gone() ?? !drawn(chip())) ? (untrack(other) ?? undefined) : undefined;
  });
  createEffect(() => (open() ? stand() : undefined), (el) => {
    if (!el || typeof ResizeObserver === "undefined") return;
    // With nothing else to stand on it keeps what it had: the popover goes with its row (`useUnseen`).
    const seen = new ResizeObserver(() => void (!drawn(el) && untrack(other) && setLost((n) => n + 1)));
    seen.observe(el);
    return () => seen.disconnect();
  });
  return stand;
}

/**
 * Never wider than what it stands on, so it stays in its own pane, as wide as that is now: a window or a pane that narrows
 * or widens under it takes it along. On its chip, its own sheet's width. What it stands on gone from the page, or not
 * drawn, says no width: the last one is kept. Followed only while it is `open`; it leaves as wide as it was.
 */
export function useStandWidth(open: () => boolean, stand: () => HTMLElement | undefined): () => { "max-width": string | undefined } {
  const [resized, setResized] = createSignal(0, { ownedWrite: true });
  createEffect(() => (open() ? stand() : undefined), (el) => {
    if (!el || typeof ResizeObserver === "undefined") return;
    const seen = new ResizeObserver(() => setResized((n) => n + 1));
    seen.observe(el);
    return () => seen.disconnect();
  });
  const width = createMemo((was?: number): number | undefined => {
    const el = stand();
    // Read afresh as it opens: nothing followed it while it was shut.
    if (!open()) return was;
    resized();
    return el ? el.offsetWidth || was : undefined;
  });
  return () => ({ "max-width": width() ? `${width()}px` : undefined });
}

/**
 * Closes an open popover that was drawn and no longer is: the row it is drawn in put away under it, as dictation puts a
 * composer's. ui-sdk asks only after what it stands on, which may be drawn still; left open, it would take the next
 * Escape unseen and come back with its row.
 */
export function useUnseen(open: () => boolean, box: () => HTMLElement | null, close: () => void): void {
  createEffect(() => (open() ? box() : null), (el) => {
    if (!el || typeof ResizeObserver === "undefined") return;
    let was = false;
    const seen = new ResizeObserver(() => {
      if (drawn(el)) was = true;
      else if (was) close();
    });
    seen.observe(el);
    return () => seen.disconnect();
  });
}

/** Whether a popover that closes leaves the focus no chip to go back to: it stood on something else, and the focus did not go elsewhere. */
export const stoodAway = (stand: () => HTMLElement | undefined, why?: { reason: string }): boolean => !!untrack(stand) && why?.reason !== "outside-press" && why?.reason !== "focus-out";

/** Why ui-sdk asks a popover to close, and what a person did for it. */
export interface CloseWhy {
  reason: string;
  event?: Event;
  cancel?: () => void;
}

/** What takes the focus itself as it is pressed: a control, never a part of the page that only code may focus. */
const TAKES_FOCUS = "a[href],button,input,select,textarea,summary,[contenteditable]:not([contenteditable=false]),[tabindex]:not([tabindex='-1'])";

/**
 * The control a person went to instead, as they closed a popover: another one pressed, or the focus moved off to it. Null
 * where they only closed it (Escape, a pick, its Close, a press on the page or on a sheet's scrim).
 */
export function wentTo(why?: CloseWhy): Element | null {
  if (why?.reason === "focus-out") return document.activeElement ?? document.body;
  const at = why?.reason === "outside-press" ? why.event?.target : null;
  return at instanceof Element ? at.closest(TAKES_FOCUS) : null;
}

/**
 * Whether a popover asked to close stays up: ui-sdk closes one whose chip is no longer drawn, and one with something else
 * to stand on (`stand`: what `useStand` would hand it over to) moves onto that instead. A phone's sheet just stays.
 */
export function staysUp(o: boolean, why: CloseWhy | undefined, stand: (() => HTMLElement | null | undefined) | undefined): boolean {
  if (o || why?.reason !== "anchor-hidden" || !untrack(() => stand?.())) return false;
  why.cancel?.();
  return true;
}

/** The chip that opens the picker, and the picker. */
export function ModelPicker(props: ModelPickerProps): JSX.Element {
  const favs = props.favs ?? useMemberFavs();
  const [open, setOpen] = createSignal(false);
  // Said as it opens, not as it closes: a popover that goes with its chip is read for it no more.
  const [mine, setMine] = createSignal(false, { ownedWrite: true });
  const sources = () => props.allowSource === true;
  const rowsNow = () => {
    const all = (typeof props.rows === "function" ? props.rows() : props.rows) ?? [];
    return sources() ? all : oneSource(all);
  };
  // The catalogue as it was when the picker opened (or as it first came, opened before it): the box is sized to it, and
  // a row never moves under the pointer, but the once that the hub's first welcome changes what this device kept.
  const { rows, take } = openRows(
    open,
    rowsNow,
    () => props.ready?.() ?? true,
    () => (props.settled ? props.settled() : hubSaidFeatures()),
  );
  // Each read once, here: a screen may give one as a condition (`clear={allows() ? words() : undefined}`), a getter that
  // makes a memo each time it is read, and read from the box's ref (`size`) that halts a development build.
  const speeds = createMemo(() => props.allowSpeed !== false);
  const clear = createMemo(() => props.clear);
  const value = createMemo(() => {
    const v = readValue(props.value);
    if (!speeds()) delete v.speed;
    if (!sources()) delete v.source;
    return v;
  });
  // Shut, the chip reads only its own row: through the screen's lookups where it has them (a map read), else a walk.
  // Open, the row in what it offers; a saved model it does not offer (a narrower picker's) keeps the row the shut chip
  // showed, so the chip's mark does not change as it opens.
  const face = createMemo(() => {
    const v = value();
    const shared = () => (props.index ? rowIn(props.index(), v) : null);
    const row = open() ? (rowOf(rows(), v) ?? shared()) : props.index ? shared() : rowOf(rowsNow(), v);
    return chipFaceOf(row, v, props.none, props.label, speeds(), sources());
  });
  // The chip's mark, where there is one to draw: a model asked for by name alone has no harness, and keeps no room for one.
  const chipHarness = () => (face().row ? (face().row!.harnessName ?? face().row!.harness) : value().harness);
  const chipIcon = () => props.iconOf?.(face().row?.harness ?? value().harness) ?? null;
  const boxLabel = () => (typeof props.label === "string" ? props.label : props.label ? face().label : W.title);
  let box: HTMLElement | undefined;
  const [panel, setPanel] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  let chip: HTMLElement | undefined;
  const stand = useStand(open, () => chip, () => props.stand?.());
  const standWidth = useStandWidth(open, stand);
  // The view the panel shows: the one it opens on (PickPanel's own `openingView`), then each the strip picks. And
  // what its dock holds (the chosen model's efforts, speeds or second harness): the box holds the dock's room only then.
  let at: string | null = null;
  let docked: DockKind | null = null;
  // A search's results (across every harness), and the most rows the box has grown to for it: while there is text the
  // box grows to show them, up to the longest view, and never shrinks as the words narrow them; cleared, or another
  // view, it is the view's height again.
  let found: number | null = null;
  let grown = 0;
  const size = () => {
    if (!box) return;
    const rs = rows();
    const stars = rs.filter((r) => favs.has(favKey(r.harness, r.model))).length;
    const view = at !== null && hasView(rs, at) ? at : openingView(rs, untrack(value), (k) => favs.has(k));
    let n = viewRows(rs, view, stars, !!clear());
    if (found !== null) n = grown = Math.max(grown, n, Math.min(found, mostRows(rs, stars, !!clear())));
    box.style.setProperty("--u-mp-rows", String(n));
    // The dock takes room only while it shows: a chosen model with no effort, one speed and no second harness (or none
    // chosen) leaves no blank band under the rows. Choosing one with efforts keeps the picker open and brings the dock
    // in; the speed control adds its row only for a model offered at more than one speed (Standard-only: +0px).
    const room = DOCK_ROOM[docked ?? dockKind(rs, rowOf(rs, untrack(value)), speeds())];
    if (room === null) box.style.removeProperty("--u-mp-dock");
    else box.style.setProperty("--u-mp-dock", room);
  };
  // Its rows come after it opened: the room ui-sdk left it is the empty box's, on the side that one fitted, and held to
  // it a low chip's box would stay squeezed below. Held to the window alone (as before it was ever placed) until ui-sdk
  // has measured it whole and placed it, it takes the side and room it would have opened with. Only our own reading of
  // the room is lifted (app.css `--u-pop-room`), never ui-sdk's `--available-height`: it does not write again a value
  // it wrote before, so one taken away here could stay away. ui-sdk places it in the frame after its size changes, asked
  // for by an observer older than this one: ours, asked for next, runs after it in that same frame. Until it settles the
  // whole box may be drawn out of place for one or two frames: on the side the empty one had, then, where it fits whole
  // on neither side, at its full height past the window's edge, till ui-sdk places it again held to its room.
  const placeWhole = () => {
    const el = box;
    if (!el || phone() || typeof ResizeObserver === "undefined") return;
    el.style.setProperty("--u-pop-room", "initial");
    const seen = new ResizeObserver(() => {
      seen.disconnect();
      requestAnimationFrame(() => el.style.removeProperty("--u-pop-room"));
    });
    seen.observe(el);
  };
  const shut = (o: boolean, why?: CloseWhy, left = false) => {
    if (staysUp(o, why, () => props.stand?.())) return;
    const change = openChange(untrack(open), o);
    if (!change) return;
    if (change === "open") {
      setMine(false);
      at = null;
      docked = null;
      found = null;
      grown = 0;
      // Opened again while it is still going (the same box, its exit not done), the room its last placement left would
      // hold it as ui-sdk measures it afresh: a chip lower down would keep that squeezed box below it instead of
      // flipping it above. The placement writes the room again as it places it.
      box?.style.removeProperty("--available-height");
      box?.style.removeProperty("--available-width");
      take();
    }
    setOpen(o);
    if (change === "close") props.onClose?.(!left && stoodAway(stand, why), left, wentTo(why));
  };
  // Opened by its caller (`/model`): as a press on its chip would, never while it is turned off.
  untrack(() => props.opener)?.((own = false) => {
    if (props.disabled) return false;
    shut(true);
    setMine(own);
    return true;
  });
  // Sized to the rows it opened on, whenever they are set while it is open: the box may be made (`ref`) before the
  // rows it shows have come, and a sheet measures its box as it springs up.
  createEffect(
    () => (open() ? rows() : null),
    (rs, was) => {
      if (!rs) return;
      size();
      if (was && !was.length && rs.length) placeWhole();
    },
  );
  // K18: it closes when the address changes under it. Said as such: nobody closed it (thread/Picker.tsx `shutPlaces`).
  onAddressChange(() => untrack(open) && shut(false, undefined, true));
  useUnseen(open, panel, () => untrack(open) && shut(false));
  // Beside its chip, it is seen going back toward it (its rows go as it closes, so its picture does). The phone's sheet
  // is the library's, with its own way out.
  useLeaving(
    open,
    () => (phone() ? null : box),
    () => "pop",
  );
  return (
    // The phone's sheet is modal (the page behind inert and held still, behind the kit's scrim); the desktop's popover
    // keeps the focus inside it and leaves the page live (Review 1, M6).
    <Popover open={open()} onOpenChange={shut} modal={phone() ? true : "trap-focus"} presentation={phone() ? "sheet" : "popover"}>
      <PopoverTrigger
        class={["u-btn u-mp-chip", props.fault && !value().model ? "u-mp-fault" : "", props.class ?? ""].filter(Boolean).join(" ")}
        aria-label={face().label}
        aria-haspopup="dialog"
        disabled={props.disabled}
        ref={(el: HTMLElement) => (chip = el)}
      >
        <Show when={value().model && (markIdOf(chipHarness()) || chipIcon())}>
          <HarnessMark harness={chipHarness()} icon={chipIcon()} />
        </Show>
        {/* What it is called with no room for either a name or its mark (`data-short`, a composer's narrowest row). */}
        <span class="u-mp-chip-n" data-short={value().model ? undefined : W.title}>{face().name}</span>
        <Show when={face().source}>
          <ChipSource name={face().source} />
        </Show>
        <Show when={face().effort}>
          <span class="u-mp-chip-e">{face().effort}</span>
        </Show>
        {/* Standard adds nothing; Fast and Ultra Fast a bolt or two and the word (the word leaves on a narrow line). */}
        <Show when={face().bolts && face().speed}>
          <span class="u-mp-chip-s">
            <Bolts n={face().bolts as 1 | 2} class="u-mp-bolt" />
            <span>{face().speed}</span>
          </span>
        </Show>
        <Ic i="i-down" class="u-ic" />
      </PopoverTrigger>
      <PopoverContent
        class={phone() ? "u-mp u-mp-sheet u-on-float u-kit" : "u-mp u-on-float u-kit"}
        side={props.side ?? "bottom"}
        align="start"
        sideOffset={4}
        collisionPadding={8}
        anchor={stand()}
        style={standWidth()}
        initialFocus={phone() ? "content" : ".u-mp-q"}
        finalFocus={mine() ? "none" : "trigger"}
        aria-label={boxLabel()}
        ref={(el: HTMLElement) => {
          box = el;
          setPanel(el);
          size();
        }}
      >
        <Show when={phone()}>
          <div class="u-mp-sheet-h">
            <h2>{W.title}</h2>
            <PopoverClose class="u-ib" aria-label={W.close} title={W.close}>
              <Ic i="i-x" class="u-ic" />
            </PopoverClose>
          </div>
        </Show>
        <Show when={open()}>
          <PickPanel
            rows={rows()}
            value={value()}
            revert={props.revert}
            onChange={props.onChange}
            clear={clear()}
            unset={props.unset}
            speeds={speeds()}
            sources={sources()}
            favs={favs}
            add={props.add ?? ADD_MODELS}
            close={(left) => shut(false, undefined, left)}
            iconOf={props.iconOf}
            onView={(id) => {
              at = id;
              grown = 0;
              size();
            }}
            onHeld={(id) => {
              at = id;
              size();
            }}
            onFind={(n) => {
              if (n === found) return;
              if (n === null) grown = 0;
              found = n;
              size();
            }}
            onDock={(kind) => {
              if (kind === docked) return;
              docked = kind;
              size();
            }}
          />
        </Show>
      </PopoverContent>
    </Popover>
  );
}

interface PanelProps {
  rows: readonly PickRow[];
  value: PickValue;
  /** Counts the picks refused (`ModelPicker`'s `revert`). */
  revert?: number;
  onChange: (v: PickValue) => void;
  clear?: string;
  unset?: string;
  /** A speed may be picked (`ModelPicker`'s `allowSpeed`). Left out, yes. */
  speeds?: boolean;
  /** A source may be picked (`ModelPicker`'s `allowSource`). Left out, no. */
  sources?: boolean;
  favs: Favs;
  add: string;
  /** `left`: it goes with the page, to another address (`onClose`'s own `left`). */
  close: (left?: boolean) => void;
  iconOf?: IconOf;
  /** The strip chose a view: the box takes that view's height. */
  onView?: (view: string) => void;
  /** The view held as the rows were taken again: the box is its height, and keeps what a search has grown it to. */
  onHeld?: (view: string) => void;
  /** What the dock holds changed (the chosen model's efforts, speeds or second harness): the box takes its room. */
  onDock?: (kind: DockKind) => void;
  /** A search's results across every harness, or `null` with no text: the box grows to show them, never shrinks. */
  onFind?: (n: number | null) => void;
}

/** The four parts: search, the strip, the list, the dock. The same node on both frames. */
export function PickPanel(props: PanelProps): JSX.Element {
  const rows = () => props.rows;
  const [v, setV] = createSignal<PickValue>(untrack(() => props.value));
  // A value given from outside is drawn, and calls nothing. So is the same one again once a pick was refused.
  createEffect(
    () => ({ nv: props.value, refused: props.revert }),
    ({ nv }) => {
      if (!sameValue(nv, untrack(v))) setV(nv);
    },
  );
  const cur = createMemo(() => rowOf(rows(), v()));
  const [starred, setStarred] = createSignal(0);
  const isFav = (key: string) => (starred(), props.favs.has(key));
  const [q, setQ] = createSignal("");
  // Whether a person has done anything in it yet: from then on its view and its scroll are theirs.
  let touched = false;
  const touch = () => {
    touched = true;
  };
  // The view the strip chose; until it does, the one the rows open on, worked out again only as they come (opened
  // before the catalogue, there are none yet) and only while it is untouched: a star turned on, or a model chosen,
  // moves no one to another view as the rows are taken again.
  const [picked, setView] = createSignal<string | null>(null);
  const opening = createMemo<string | null>((was) => {
    const rs = rows();
    if (!rs.length) return null;
    return was && touched && hasView(rs, was) ? was : untrack(() => openingView(rs, v(), isFav));
  });
  // A harness's view goes with its last row (rows taken again may have none of it): the chosen model's harness shows
  // then, else the opening one. Read as the rows come, never as a model is chosen: that moves no one to another view.
  const view = createMemo(() => {
    const at = picked();
    const rs = rows();
    if (at !== null && hasView(rs, at)) return at;
    const c = untrack(v);
    const own = at !== null && c.model ? (rowOf(rs, c)?.harness ?? c.harness) : null;
    return own && hasView(rs, own) ? own : (opening() ?? FAVS);
  });
  // The list is drawn again on a change of view, typing, a choice, a change of effort or of harness: a star turned off
  // in Favourites stays until then, so a slip can be put right.
  const [drawn, setDrawn] = createSignal(0);
  const redraw = () => setDrawn((n) => n + 1);
  const shown = createMemo(() => {
    drawn();
    const text = q();
    const at = view();
    const rs = rows();
    return untrack(() => shownRows(rs, at, text, isFav));
  });
  // While there is text the search looks across every harness: the box hears how many it found (none while empty).
  createEffect(
    () => (q().trim() ? shown().length : null),
    (n) => {
      props.onFind?.(n);
    },
  );
  // The last thing done was a key: a row walked to shows what a pointed one does.
  const [kb, setKb] = createSignal<string | null>(null);
  const [stop, setStop] = createSignal<string | null>(null);
  let field: HTMLInputElement | undefined;
  let list: HTMLDivElement | undefined;
  let wrap: HTMLDivElement | undefined;
  let inn: HTMLDivElement | undefined;
  let foot: HTMLDivElement | undefined;
  const isPhone = () => phone();
  const speeds = () => props.speeds !== false;
  /**
   * The source a pick of `r` names: its own. On the row chosen already, the value's own as it stands (none, or one since
   * switched off, which the row only stands in for), so a press on it, or a change of its effort alone, changes nothing.
   */
  const sourceOf = (r: PickRow): string | null => (r === cur() ? (v().source ?? null) : (r.source ?? null));

  // It opens with the chosen row in sight. Until a person does anything in it, each size its placement gives the list
  // (the room above or below the chip, an iPad's keys coming up) places it again; from then on the scroll is theirs.
  // Only the list scrolls: never the panel, whose search stays in sight, nor the page (as `scrollIntoView` would).
  const place = () => {
    const c = untrack(cur);
    if (!c || !wrap || !list) return;
    const row = rowEls().find((el) => el.dataset.k === keyOf(c));
    if (row) wrap.scrollTop = openScroll(row.offsetTop - list.offsetTop, row.offsetHeight, wrap.clientHeight, wrap.scrollHeight - wrap.clientHeight);
  };
  const reveal = () => {
    if (!touched) place();
  };
  /**
   * Where the focus is, for a change of rows to put it back: a row and which of its controls, a harness on the strip or
   * in the dock's switch, or another of the dock's controls. None in the search, which no change of rows takes away.
   */
  const focused = () => {
    const el = document.activeElement as HTMLElement | null;
    if (!el || el === field || !inn?.contains(el)) return null;
    const row = el.closest<HTMLElement>(".u-mp-row");
    return { row: !!row, k: row?.dataset.k, c: el.dataset.c, j: row ? [...row.querySelectorAll(".u-mp-bar")].indexOf(el) : -1, view: el.dataset.view, h: el.dataset.h };
  };
  /** The strip's button for the view `id`, or the dock's for the harness `h`. */
  const stripBtn = (id: string) => inn?.querySelector<HTMLElement>(`.u-mp-view[data-view="${CSS.escape(id)}"]`);
  const switchBtn = (h: string) => foot?.querySelector<HTMLElement>(`.u-mp-h[data-h="${CSS.escape(h)}"]`);
  // Opened before the catalogue came, or before it settled: its rows bring the chosen one into sight as they come.
  // Opened with rows, the observer below does it, once the box is placed. The focus is read before the old rows are
  // taken off the page: were it in what goes, it would be lost with it, and the keys with it. From a row it goes to the
  // same one drawn anew, else to its model's under the same harness (now on a source: the chosen one's own), else to the
  // search. From the strip or the dock, to the same harness's button where it still has one, else to the strip's lit one.
  createEffect(
    () => ({ rs: rows(), on: focused() }),
    ({ rs, on }, was) => {
      if (!was || was.rs === rs) return;
      if (rs.length) reveal();
      // The view held is the box's too, whatever the rows would open on now.
      if (touched && rs.length) props.onHeld?.(untrack(view));
      if (!on || inn?.contains(document.activeElement)) return;
      const search = () => !isPhone() && field?.focus();
      if (!on.row) {
        const to = (on.view !== undefined && stripBtn(on.view)) || (on.h !== undefined && switchBtn(on.h)) || stripBtn(untrack(view));
        return void (to ? to.focus() : search());
      }
      const old = was.rs.find((r) => keyOf(r) === on.k);
      const like = old && [untrack(cur), ...rs].find((r) => r?.harness === old.harness && r.model === old.model);
      const all = rowEls();
      const to = all.find((el) => el.dataset.k === on.k) ?? (like && all.find((el) => el.dataset.k === keyOf(like)));
      // After this effect: nothing is flushed within one, and the row's controls must be shown to take the focus.
      if (to) queueMicrotask(() => to.isConnected && focusIn(to, on.c, on.j));
      else search();
    },
  );

  const emit = (nv: PickValue) => {
    // A model, a harness's twin, an effort or a speed chosen clicks under the finger, as a picker's wheel does.
    hapticTick();
    touch();
    // Standard is said by naming no speed (`readValue`); a screen that offers none never names one.
    const out = readValue(nv);
    if (!speeds()) delete out.speed;
    if (!props.sources) delete out.source;
    setV(out);
    props.onChange({ ...out });
  };
  const show = (id: string) => {
    setView(id);
    props.onView?.(id);
    touch();
    setQ("");
    if (field) field.value = "";
    redraw();
    if (wrap) wrap.scrollTop = 0;
  };
  /** The strip's own choice of view (a press, or an arrow key): it clicks under the finger, as a picker's wheel does. */
  const pickView = (id: string) => {
    if (id !== untrack(view)) hapticTick();
    show(id);
  };
  /**
   * The chosen speed as it runs on the chosen row (`runsAt`), never one saved that its model or harness no longer
   * takes: the segment lit, and what an effort or a harness changed carries. So a press on another segment is always a
   * change of speed, and one on the lit segment only where it clears a saved speed that is not run (`pressedSpeed`).
   */
  const speedNow = (): string | null => {
    const c = cur();
    return c ? runsAt(c, v().speed) : (v().speed ?? null);
  };
  /**
   * Chooses a row's model. `shut`: the press was on a bar, or Enter in the field: model, harness and effort in one. A
   * speed goes with the model it was picked for: another model starts at Standard (a bar's press closes the picker at
   * once, so nothing unseen is ever carried to it); the same model keeps it as far as this row offers it.
   */
  const choose = (r: PickRow, effort: string | null, shut: boolean) => {
    emit({ model: r.model, harness: r.harness, effort: effort ?? null, speed: r.model === v().model ? speedOn(r, speedNow(), speeds()) : null, source: sourceOf(r) });
    // A model with efforts or speeds keeps the picker open: the dock is then right for it.
    if (shut || !((r.efforts?.length ?? 0) || rowSpeeds(r, speeds()).length)) return props.close();
    redraw();
  };
  const swap = (r: PickRow) => {
    const c = cur();
    if (!c || r === c) return;
    // The list follows to the new harness when it was showing the old one's.
    const follow = !q().trim() && view() === c.harness;
    emit(swapHarness(r, v().effort, speedNow(), speeds()));
    if (follow) {
      setView(r.harness);
      // The box takes the new harness's height, as the strip's own change of view does.
      props.onView?.(r.harness);
    }
    redraw();
    // Another harness's list, the chosen row elsewhere in it: brought into sight, as on opening.
    if (follow) {
      flush();
      place();
    }
  };

  // ---- the strip -------------------------------------------------------------------------------------------------
  const harnesses = createMemo(() => harnessesOf(rows()));
  const views = () => [FAVS, ...harnesses().map((x) => x.id)];
  const stripKeys = (e: KeyboardEvent) => {
    const all = views();
    const to = cycleKey(e.key, all.indexOf(view()), all.length);
    if (to === null) return;
    e.preventDefault();
    pickView(all[to]!);
    (e.currentTarget as HTMLElement).querySelector<HTMLElement>(`[data-view="${CSS.escape(all[to]!)}"]`)?.focus();
  };

  // ---- the list: one tab stop, the arrows do the rest ------------------------------------------------------------
  const keyOf = pickKey;
  // The shown rows' keys, once per list; the stop, once per change of it. Every row reads the stop for its tabindex,
  // so it is a memo: read, it walks nothing (a plain function here was every row times every row, on each redraw).
  const shownKeys = createMemo(() => new Set(shown().map(keyOf)));
  const tabStop = createMemo(() => {
    const c = cur();
    const first = shown()[0];
    return tabStopOf(shownKeys(), first ? keyOf(first) : null, stop(), c ? keyOf(c) : null, !!props.clear && !q().trim());
  });
  const rowEls = () => [...(list?.querySelectorAll<HTMLElement>(":scope > .u-mp-row") ?? [])];
  const ctrls = (row: HTMLElement) => [...row.querySelectorAll<HTMLButtonElement>("button")];
  // On a desktop a row's bars and star are hidden, and take no focus, until the row is marked. On the page before the
  // focus moves: the row is between two of its controls for a moment, and unmarked would hide the one it goes to.
  const showCtrls = (row: HTMLElement) => {
    setKb(row.dataset.k ?? null);
    flush();
  };
  const focusIn = (row: HTMLElement, c = "pick", j = 0) => {
    const bars = [...row.querySelectorAll<HTMLButtonElement>(".u-mp-bar")];
    const to = c === "bar" && bars.length ? bars[Math.max(0, Math.min(bars.length - 1, j))] : c === "star" ? row.querySelector<HTMLElement>(".u-mp-star") : null;
    showCtrls(row);
    (to ?? row.querySelector<HTMLElement>(".u-mp-pick"))?.focus();
  };
  const listKeys = (e: KeyboardEvent) => {
    const b = (e.target as HTMLElement).closest("button");
    const row = b?.closest<HTMLElement>(".u-mp-row");
    if (!b || !row) return;
    const all = rowEls();
    const i = all.indexOf(row);
    if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End") {
      e.preventDefault();
      if (e.key === "ArrowUp" && i === 0) return field?.focus();
      const to = e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : Math.max(0, Math.min(all.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)));
      const bars = [...row.querySelectorAll(".u-mp-bar")];
      focusIn(all[to]!, b.dataset.c, bars.indexOf(b));
    } else if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
      const cs = ctrls(row);
      const to = cs[cs.indexOf(b) + (e.key === "ArrowRight" ? 1 : -1)];
      if (!to) return;
      e.preventDefault();
      showCtrls(row);
      to.focus();
    }
  };
  const fieldKeys = (e: KeyboardEvent) => {
    if (isImeComposing(e)) return;
    if (e.key === "Enter") {
      e.preventDefault();
      // Enter takes the first match once something is typed, and the picker is done.
      const first = shown()[0];
      if (q().trim() && first) choose(first, keptEffort(v().effort, first.efforts ?? []), true);
    } else if (e.key === "ArrowDown") {
      // With nothing typed, the row Tab goes to (the chosen one, which the list opened on); else the first match.
      const all = rowEls();
      const to = (!q().trim() && all.find((el) => el.dataset.k === tabStop())) || all[0];
      if (!to) return;
      e.preventDefault();
      focusIn(to);
    }
  };

  // ---- a row -----------------------------------------------------------------------------------------------------
  const Row = (rp: { r: PickRow }): JSX.Element => {
    const r = rp.r;
    const k = keyOf(r);
    const es = r.efforts ?? [];
    const on = () => cur() === r;
    const [lit, setLit] = createSignal<number | null>(null);
    // At rest the bars show the effort the row would get: the one chosen now, where this model offers it.
    const rest = () => {
      const e = keptEffort(v().effort, es);
      return e == null ? -1 : es.indexOf(e);
    };
    const upTo = () => lit() ?? rest();
    // A star is the model's under its harness, whichever of its sources the row is.
    const star = favKey(r.harness, r.model);
    const fav = () => isFav(star);
    return (
      <div class={{ "u-mp-row": true, "u-mp-kb": kb() === k }} role="listitem" data-k={k} onClick={() => choose(r, keptEffort(v().effort, es), false)}>
        <button
          type="button"
          class="u-mp-pick"
          data-c="pick"
          tabindex={tabStop() === k ? 0 : -1}
          aria-label={rowLabel(r, on())}
          aria-current={on() ? "true" : undefined}
          onFocus={() => setStop(k)}
          onClick={(e) => {
            e.stopPropagation();
            choose(r, keptEffort(v().effort, es), false);
          }}
        >
          {markOf(r, props.iconOf)}
          <span class="u-mp-n">{rowName(r)}</span>
          <Show when={on()}>
            <Ic i="i-check" class="u-ic s u-mp-ck" />
          </Show>
          <Show when={r.provider}>
            <span class={r.source ? "u-mp-p u-mp-src" : "u-mp-p"}>{r.provider}</span>
          </Show>
        </button>
        <span class="u-mp-end">
          <Show when={r.state}>
            <span class={stateIsFault(r.state) ? "u-mp-state" : "u-mp-state u-mp-quiet"}>{stateSaid(r.state!)}</span>
          </Show>
          <Show when={!isPhone() && es.length > 0}>
            <span class="u-mp-eff" aria-hidden="true">
              {upTo() < 0 ? "" : effortWord(es[upTo()])}
            </span>
            <span class="u-mp-bars" onPointerLeave={() => setLit(null)}>
              <For each={es}>
                {(e, i) => (
                  <button
                    type="button"
                    class={{ "u-mp-bar": true, "u-mp-lit": i() <= upTo() }}
                    data-c="bar"
                    tabindex={-1}
                    data-tip={effortWord(e)}
                    aria-label={t("common.kit.pair", { what: effortFor(rowName(r)), value: effortWord(e) })}
                    style={{ "--u-mp-bh": `${barHeight(i(), es.length)}px` }}
                    onPointerEnter={() => setLit(i())}
                    onFocus={() => setLit(i())}
                    onBlur={() => setLit(null)}
                    onClick={(ev) => {
                      ev.stopPropagation();
                      choose(r, e, true);
                    }}
                  />
                )}
              </For>
            </span>
          </Show>
          <Show when={isPhone() && on() && keptEffort(v().effort, es)}>
            {(e) => <span class="u-chip">{effortWord(e())}</span>}
          </Show>
          <button
            type="button"
            class="u-mp-star"
            data-c="star"
            tabindex={-1}
            aria-label={W.fav}
            title={W.fav}
            aria-pressed={fav() ? "true" : "false"}
            onClick={(ev) => {
              ev.stopPropagation();
              hapticTick();
              touch();
              props.favs.toggle(star);
              setStarred((n) => n + 1);
            }}
          >
            <Ic i="i-star" class={isPhone() ? "u-ic" : "u-ic s"} />
          </button>
        </span>
      </div>
    );
  };

  /** The first row of a screen that may have no model: it picks none, and closes. */
  const ClearRow = (): JSX.Element => {
    const on = () => !v().model;
    const pick = () => {
      emit({ model: null, harness: null, effort: null, speed: null });
      props.close();
    };
    return (
      <div class="u-mp-row" role="listitem" data-k="" onClick={pick}>
        <button
          type="button"
          class="u-mp-pick"
          data-c="pick"
          tabindex={tabStop() === "" ? 0 : -1}
          aria-label={on() ? `${props.clear}${t("common.kit.comma")}${W.chosen}` : props.clear}
          aria-current={on() ? "true" : undefined}
          onFocus={() => setStop("")}
          onClick={(e) => {
            e.stopPropagation();
            pick();
          }}
        >
          <span class="u-mp-gap" />
          <span class="u-mp-n">{props.clear}</span>
          <Show when={on()}>
            <Ic i="i-check" class="u-ic s u-mp-ck" />
          </Show>
        </button>
      </div>
    );
  };

  // ---- the dock --------------------------------------------------------------------------------------------------
  const twins = createMemo(() => (cur() ? twinsOf(rows(), cur()!.model, cur()) : []));
  const dock = createMemo(() => dockKind(rows(), cur(), speeds()));
  const dockOn = () => dock() !== "none";
  createEffect(dock, (kind) => {
    props.onDock?.(kind);
  });
  // A room too short for the list's two rows and the dock: the panel scrolls whole, and says so (`data-short`), so the
  // list gives up its own bar and hands the scroll on to the panel at its ends (model-picker.css). Looked at again as
  // the box, the list or the dock change size (a window resized, the keys coming up, the dock coming in).
  if (typeof ResizeObserver !== "undefined") {
    const ro = new ResizeObserver(() => {
      inn?.toggleAttribute("data-short", inn.scrollHeight > inn.clientHeight + 1);
      reveal();
    });
    queueMicrotask(() => [inn, wrap, foot].forEach((el) => el && ro.observe(el)));
    onCleanup(() => ro.disconnect());
  }

  return (
    <div
      class="u-mp-in"
      ref={(el) => {
        inn = el;
        // Only listened to: passive, so a wheel over the rows never waits on it.
        el.addEventListener("wheel", touch, { passive: true });
      }}
      onKeyDown={(e) => {
        touch();
        if (e.key !== "Tab") setKb(null);
      }}
      onPointerDown={() => {
        touch();
        setKb(null);
      }}
    >
      <label class="u-mp-find">
        <Ic i="i-search" class="u-ic s" />
        <input
          ref={(el) => (field = el)}
          class="u-mp-q"
          type="search"
          placeholder={W.find}
          aria-label={W.find}
          autocomplete="off"
          autocapitalize="off"
          autocorrect="off"
          spellcheck="false"
          enterkeyhint="go"
          onInput={(e) => {
            touch();
            setQ(e.currentTarget.value);
            setStop(null);
            if (wrap) wrap.scrollTop = 0;
          }}
          onKeyDown={fieldKeys}
        />
      </label>
      <div class={{ "u-mp-strip": true, "u-mp-aside": !!q().trim() }}>
        <div class="u-mp-views" role="radiogroup" aria-label={W.show} onKeyDown={stripKeys}>
          <button type="button" class="u-mp-view" role="radio" data-view={FAVS} aria-label={W.favs} title={W.favs} aria-checked={view() === FAVS ? "true" : "false"} tabindex={view() === FAVS ? 0 : -1} onClick={() => pickView(FAVS)}>
            <Ic i="i-star" class="u-ic u-mp-st" />
          </button>
          {/* By harness: rows taken again keep each one's button, and the focus on it. */}
          <For each={harnesses()} keyed={(x) => x.id}>
            {(x) => (
              <button type="button" class="u-mp-view" role="radio" data-view={x().id} aria-label={x().name} title={x().name} aria-checked={view() === x().id ? "true" : "false"} tabindex={view() === x().id ? 0 : -1} onClick={() => pickView(x().id)}>
                {markOf(x().row, props.iconOf)}
              </button>
            )}
          </For>
        </div>
        <a
          class="u-mp-add"
          href={props.add}
          aria-label={W.add}
          title={W.add}
          onClick={(e) => {
            // A modified press is the browser's: a tab of its own. A plain one closes the picker and goes: said as the address
            // changing is, so no words behind it are given the focus, nor a phone's keyboard brought up, on the way out.
            if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button) return;
            props.close(true);
          }}
        >
          <Ic i="i-plus" class="u-ic" />
        </a>
      </div>
      <div class="u-mp-list" ref={(el) => (wrap = el)}>
        <div
          class="u-mp-rows"
          role="list"
          aria-label={W.models}
          ref={(el) => (list = el)}
          onKeyDown={listKeys}
          onFocusOut={(e) => {
            const row = (e.target as HTMLElement).closest?.(".u-mp-row");
            if (row && !row.contains(e.relatedTarget as Node | null)) setKb(null);
          }}
        >
          <Show when={props.clear && !q().trim()}>
            <ClearRow />
          </Show>
          <For each={shown()}>{(r) => <Row r={r} />}</For>
        </div>
        <div class="u-mp-none" role="status">
          {shown().length ? "" : emptyWords(rows(), view(), q())}
        </div>
      </div>
      <div class="u-mp-dock" ref={(el) => (foot = el)} hidden={!dockOn()}>
        <Show when={dockOn() && cur()}>
          {(c) => (
            <>
              <div class="u-mp-dock-h">
                <span class="u-mp-dock-n">
                  {markOf(c(), props.iconOf, true)}
                  <span>{rowName(c())}</span>
                  <Show when={props.sources && c().source && c().provider}>
                    <span class="u-mp-src">{c().provider}</span>
                  </Show>
                </span>
                <Show when={twins().length > 1}>
                  <HarnessSwitch rows={twins()} cur={c()} onPick={swap} iconOf={props.iconOf} />
                </Show>
              </div>
              <Show when={(c().efforts?.length ?? 0) > 0}>
                <EffortSlider
                  row={c()}
                  effort={v().effort}
                  unset={props.unset}
                  onSet={(e) => {
                    // A saved speed its model or harness no longer offers is never sent again with the effort.
                    emit({ model: c().model, harness: c().harness, effort: e, speed: speedNow(), source: sourceOf(c()) });
                    redraw();
                  }}
                />
              </Show>
              <Show when={rowSpeeds(c(), speeds()).length > 0}>
                <SpeedStrip
                  row={c()}
                  speeds={rowSpeeds(c(), speeds())}
                  speed={speedNow()}
                  saved={v().speed ?? null}
                  onSet={(s) => {
                    emit({ model: c().model, harness: c().harness, effort: v().effort, speed: s, source: sourceOf(c()) });
                    redraw();
                  }}
                />
              </Show>
            </>
          )}
        </Show>
      </div>
    </div>
  );
}

/** One small mark for each harness that runs the chosen model, one on: a radio group named "Harness". */
function HarnessSwitch(props: { rows: readonly PickRow[]; cur: PickRow; onPick: (r: PickRow) => void; iconOf?: IconOf }): JSX.Element {
  let group: HTMLDivElement | undefined;
  return (
    <div
      class="u-mp-hs"
      role="radiogroup"
      aria-label={W.harness}
      ref={(el) => (group = el)}
      onKeyDown={(e) => {
        const i = props.rows.indexOf(props.cur);
        const to = cycleKey(e.key, i, props.rows.length);
        if (to === null) return;
        e.preventDefault();
        props.onPick(props.rows[to]!);
        requestAnimationFrame(() => group?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus());
      }}
    >
      <For each={props.rows} keyed={(r) => r.harness}>
        {(r) => (
          <button
            type="button"
            class="u-mp-h"
            role="radio"
            data-h={r().harness}
            aria-checked={r() === props.cur ? "true" : "false"}
            aria-label={harnessName(r())}
            title={harnessName(r())}
            tabindex={r() === props.cur ? 0 : -1}
            onClick={() => props.onPick(r())}
          >
            {markOf(r(), props.iconOf, true)}
          </button>
        )}
      </For>
    </div>
  );
}

/**
 * The speed control (Option A, owner sign-off): one segment per speed the model is offered at, Standard always first,
 * then Fast (a bolt) and Ultra Fast (two). A radio group named for the model: the arrows move the choice (the ends
 * wrap), Space and Enter choose the focused one. The chosen segment is the slider's own ink, so it reads the same on a
 * popover and a sheet.
 */
function SpeedStrip(props: { row: PickRow; speeds: readonly string[]; speed: string | null; saved: string | null; onSet: (speed: string | null) => void }): JSX.Element {
  let group: HTMLDivElement | undefined;
  // Standard is the pick of none; a speed the model is not offered (or `flex`, never shown) lights no segment.
  const on = () => props.speed ?? "standard";
  const focusable = () => (props.speeds.includes(on()) ? on() : props.speeds[0]);
  const set = (s: string) => {
    const next = pressedSpeed(s, props.speed, props.saved);
    if (next !== undefined) props.onSet(next);
  };
  return (
    <div
      class="u-mp-spd"
      role="radiogroup"
      aria-label={speedFor(rowName(props.row))}
      ref={(el) => (group = el)}
      onKeyDown={(e) => {
        const all = props.speeds;
        const to = cycleKey(e.key, Math.max(0, all.indexOf(on())), all.length);
        if (to === null) return;
        e.preventDefault();
        set(all[to]!);
        requestAnimationFrame(() => group?.querySelector<HTMLElement>(`[data-speed="${all[to]}"]`)?.focus());
      }}
    >
      <For each={props.speeds}>
        {(s) => (
          <button type="button" class="u-mp-spd-o" role="radio" data-speed={s} aria-checked={on() === s ? "true" : "false"} tabindex={focusable() === s ? 0 : -1} onClick={() => set(s)}>
            <Show when={speedBolts(s)}>{(n) => <Bolts n={n() as 1 | 2} />}</Show>
            <span>{SPEED_LABELS[s] ?? s}</span>
          </button>
        )}
      </For>
    </div>
  );
}

/**
 * The effort slider: only the stops the model offers, low to high; with `unset`, a first stop that clears the effort.
 * The track is filled up to the thumb in the text's colour, deeper with every stop; no hue. A drag follows the pointer
 * and settles on release as one change; a drag that is cancelled goes back. With no effort set there is no thumb.
 */
function EffortSlider(props: { row: PickRow; effort: string | null; unset?: string; onSet: (effort: string | null) => void }): JSX.Element {
  const es = () => props.row.efforts ?? [];
  const stops = () => stopsOf(es(), props.unset);
  const last = () => stops().length - 1;
  const now = () => stopIndex(stops(), es(), props.effort);
  const said = (s: string | null) => (s == null ? (props.unset ?? "") : effortWord(s));
  const [drag, setDrag] = createSignal<{ id: number; k: number; x: number } | null>(null);
  const at = () => drag()?.k ?? now();
  let track: HTMLDivElement | undefined;
  let names: HTMLDivElement | undefined;
  const setAt = (k: number) => {
    if (k === now()) return;
    props.onSet(stops()[k] ?? null);
  };
  const where = (x: number) => {
    const b = track!.getBoundingClientRect();
    // The first and last dots' inset: half the thumb and 2 (model-picker.css, --u-mp-pad).
    const pad = b.height / 2 + 6;
    const n = Math.max(1, last());
    const px = Math.max(pad, Math.min(b.width - pad, x - b.left));
    const k = Math.max(0, Math.min(last(), Math.round(((x - b.left - pad) / Math.max(1, b.width - 2 * pad)) * n)));
    return { x: px, k };
  };
  // A name is centred under its dot, and moved in only as far as the track's own ends. Where a ladder is crowded (seven
  // or eight stops, a phone) a name that would touch its neighbour yields (`stopNamesShown`): the chosen stop and the
  // two ends are named first. Measured again whenever the chosen stop changes (its name is bolder, so wider), the box
  // changes size, or the font comes.
  // Fitted once already (the ResizeObserver's first call, after layout): only then does a face coming in fit them again.
  let fitted = typeof ResizeObserver === "undefined";
  const fit = () => {
    if (!names) return;
    const g = names.getBoundingClientRect();
    if (!g.width) return;
    fitted = true;
    const els = [...(names.children as unknown as Iterable<HTMLElement>)];
    const widths: number[] = [];
    const centres: number[] = [];
    for (const el of els) {
      el.style.transform = "";
      el.classList.remove("u-mp-hide");
      const b = el.getBoundingClientRect();
      widths.push(b.width);
      centres.push(b.left + b.width / 2 - g.left);
    }
    const shown = stopNamesShown(widths, centres, g.width, at());
    els.forEach((el, k) => {
      const w = widths[k]!;
      const left = centres[k]! - w / 2;
      const by = left < 0 ? -left : left + w > g.width ? g.width - (left + w) : 0;
      if (by) el.style.transform = `translateX(calc(-50% + ${by}px))`;
      el.classList.toggle("u-mp-hide", !shown[k]);
    });
  };
  // Gone before its names were drawn: neither microtask below arms anything, as its cleanup has already run.
  let left = false;
  if (typeof ResizeObserver !== "undefined") {
    const ro = new ResizeObserver(fit);
    queueMicrotask(() => {
      if (left) return;
      if (names) ro.observe(names);
    });
    onCleanup(() => ro.disconnect());
  }
  // A web font that comes after the first fit changes the names' widths, not the box's: fitted again once the faces are
  // in, and as any face loads later (`ready` may have settled before the names' own face started, #51924 m1). Armed
  // once the names are drawn, and never before the first fit: a `ready` long settled forces no layout as it opens.
  let faces: (() => void) | undefined;
  queueMicrotask(() => {
    if (names && !left) faces = afterFonts(names, () => fitted && fit());
  });
  onCleanup(() => {
    left = true;
    faces?.();
  });
  // The chosen stop (or the one a drag is on) moved, or the ladder changed: the names are fitted again once drawn. Not
  // as it opens: the ResizeObserver's first call fits them then, after layout, never forcing one in the open's script.
  createEffect(
    () => `${at()}:${stops().length}`,
    (now, was) => {
      if (was !== undefined && now !== was) queueMicrotask(fit);
    },
  );
  const style = (): Record<string, string> => {
    const k = at();
    const d = drag();
    return {
      "--u-mp-n": String(Math.max(1, last())),
      "--u-mp-i": String(Math.max(0, k)),
      "--u-mp-sh": `${k < 0 ? 0 : fillShare(stops()[k] ?? null, es())}%`,
      ...(d ? { "--u-mp-x": `${d.x}px` } : {}),
    };
  };
  return (
    <>
      <div
        class={{ "u-mp-sl": true, "u-mp-off": at() < 0, "u-mp-drag": !!drag() }}
        role="slider"
        tabindex={0}
        aria-label={effortFor(rowName(props.row))}
        aria-orientation="horizontal"
        aria-valuemin={0}
        aria-valuemax={last()}
        aria-valuenow={Math.max(0, at())}
        aria-valuetext={at() < 0 ? W.notSet : said(stops()[at()] ?? null)}
        style={style()}
        onPointerDown={(e) => {
          if (e.button) return;
          e.currentTarget.setPointerCapture?.(e.pointerId);
          const w = where(e.clientX);
          setDrag({ id: e.pointerId, k: w.k, x: w.x });
        }}
        onPointerMove={(e) => {
          const d = drag();
          if (!d || e.pointerId !== d.id) return;
          const w = where(e.clientX);
          setDrag({ id: d.id, k: w.k, x: w.x });
        }}
        onPointerUp={(e) => {
          const d = drag();
          if (!d || e.pointerId !== d.id) return;
          setDrag(null);
          setAt(d.k);
        }}
        onPointerCancel={() => setDrag(null)}
        onKeyDown={(e) => {
          const to = stopKey(e.key, now(), last());
          if (to === null) return;
          e.preventDefault();
          setAt(to);
        }}
      >
        <div class="u-mp-track" ref={(el) => (track = el)}>
          <div class="u-mp-fill" />
          <For each={stops()}>{(_, k) => <span class="u-mp-dot" style={{ "--u-mp-k": String(k()) }} />}</For>
        </div>
        <div class="u-mp-thumb" />
      </div>
      <div class="u-mp-stops" aria-hidden="true" ref={(el) => (names = el)} style={{ "--u-mp-n": String(Math.max(1, last())) }}>
        <For each={stops()}>
          {(s, k) => (
            <span class={{ "u-mp-stop": true, "u-mp-on": k() === at() }} style={{ "--u-mp-k": String(k()) }} onClick={() => setAt(k())}>
              {said(s)}
            </span>
          )}
        </For>
      </div>
    </>
  );
}
