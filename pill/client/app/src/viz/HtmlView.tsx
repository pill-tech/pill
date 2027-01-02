// An interactive view in a reply (`html-view`): the agent's small page in a
// sandboxed frame (scripts only: no network, no cookies, no reach into the
// app), its state kept on this device across reloads, and the events it
// sends held under it until the person sends them to the thread. The frame
// loads the app's sandbox host page and is handed the view's page over a
// channel of its own (`shell/sandboxFrame.ts`), so the page keeps its own
// policy and never takes the app's, which runs no inline script.
//
// The frame only ever shows the page the app made. If the page sends the
// frame anywhere else (a link, `location`, a form), the frame is closed
// with a plain notice and nothing it says is heard again: another page
// drawn where the app's view was could pass for the app. The page's bridge
// says it is leaving as it goes (on every browser, whether or not the next
// page ever loads); a load the app did not cause says so too. Everything
// after the bridge's one `hello` goes over its port (`linkView`), and the
// frame's second load counts only once the bridge vouches for it there: a
// page that wipes itself (`document.open()`, which takes its leave guard
// with it) is closed as its bridge sees the wipe, and a document it
// navigated to cannot answer at all. One that only stops answering may have
// gone or may just be stuck, and nothing tells which: it is closed too, but
// never said to have left, and the person's own words and choices stay.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import { send } from "../sync";
import { themeType } from "../md/pierre";
import { paletteKey } from "../appearance/active";
import { Words } from "../md/Words";
import { cleanPicked, isWholeDoc, linkView, loadState, readView, saveState, viewPage } from "./view";
import type { Picked, ViewLink, ViewMessage, ViewSpec } from "./view";
import { Ic } from "../ui";
import { addNote } from "../attach/batch";
import { CommentBox } from "../attach/CommentBox";
import { addAskNote } from "../asks/askNotes";
import { addPageNote, short } from "../asks/pageNotes";
import type { Sink } from "../review/Review";
import type { Anchor } from "../attach/format";
import { validThread } from "../dictation/context";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { endedSilent } from "../shell/frameGuard";
import { emptyFrame, frameSrc, handDoc, heldHeight } from "../shell/sandboxFrame";
import { frameMoves, type TouchMoves } from "../shell/touchMoves";
import { forwardWheel, frameWheels, normalizeDelta } from "../shell/scrollPassThrough";
import { announce } from "../shell/Announcer";
import { KEEP_LIVE, inertAround } from "../asks/PinFrame";
import { toast } from "../kit/Toast";
import { openAsk } from "../asks/openAsk";
import { onPark, onUnpark, useParked } from "../thread/parked";
import { middleOf, panTo, zoomFit } from "./zoomFit";
import { keepRefusedPageNote, refusedPageRev, takeRefusedPageNote } from "./refusedPageNotes";
import "../i18n/catalogs/en/viz";
import { t } from "../i18n/t";
import { htmlLang } from "./bodyLang";

/**
 * How long the frame's host page has to say it is ready before the view is shown as not loaded: it never does when the
 * host page is missing or served under the app's own policy (which runs no inline script), and the frame would
 * otherwise stay blank with nothing said. A test harness may set it shorter (`__pillViewStartMs`).
 */
const START_MOST_MS = 20_000;
const startMostMs = () => {
  const g = globalThis as { __PILL_TEST__?: boolean; __pillViewStartMs?: number };
  return g.__PILL_TEST__ && typeof g.__pillViewStartMs === "number" ? g.__pillViewStartMs : START_MOST_MS;
};

/** A phone's width and under, as the asks' own CSS reads it (asks-blocks.css): until its room is measured, a view starts at Mobile there. */
const PHONE_MAX = 700;
/**
 * A room this wide or narrower starts at Mobile, until the person picks a width: a phone's whole column, an iPad
 * upright's ask column (~430px), a Side Panel. A desktop's 1024px drawn into it would be under half its size; a phone's
 * 390px is drawn 1:1. A wider room (an ask on a desktop, a reply, full screen on an iPad) starts at Desktop.
 */
const NARROW_STAGE_MAX = 560;
/**
 * A room starts at Desktop again only once this wide: between the two it keeps what it had. A desktop's page drawn
 * smaller keeps a scrollbar's gutter that Mobile does not, so a room just over 560px would otherwise go to Desktop, lose
 * the gutter's width, go back to Mobile and on, a frame at a time (24px: wider than any scrollbar).
 */
const WIDE_STAGE_MIN = 584;
/** Mobile: a phone's width, drawn at it when the room is wider, at the room's own width when it is not. */
const PHONE_W = 390;
/** Desktop: drawn at a desktop's width, its own; in a room narrower than that, made smaller to fit, never cut off. */
const DESKTOP_W = 1024;
/**
 * Mobile in a room with at least this much to spare on each side is a phone drawn on a stage: its own width, centred,
 * its edge and corners its own. With less to spare (a Side Panel, an iPad upright's ask column, a phone) the page takes
 * the room's whole width, edge to edge: never a phone with a sliver beside it.
 */
const STAGE_WING_MIN = 48;

/** A field being typed in: Escape there is the field's, never full screen's. */
const typing = (t: EventTarget | null): t is HTMLElement => t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));
/** What a field being typed in holds. */
const typed = (t: HTMLElement) => (t.isContentEditable ? (t.textContent ?? "") : ((t as HTMLInputElement).value ?? ""));

interface Held {
  event: string;
  data: unknown;
}


function token(): string {
  const bytes = new Uint8Array(12);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Dark or Light as the app is drawn now, followed as it changes. */
function useDark(): () => boolean {
  const [dark, setDark] = createSignal(themeType() === "dark");
  const watch = new MutationObserver(() => setDark(themeType() === "dark"));
  watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-mode"] });
  // Said in the body, not from `onSettled`, which never runs for an owner dropped before it settles.
  onCleanup(() => watch.disconnect());
  return dark;
}

/** At a phone's width or under, followed as the window changes. */
function usePhone(): () => boolean {
  const q = window.matchMedia(`(max-width: ${PHONE_MAX}px)`);
  const [on, setOn] = createSignal(q.matches);
  const watch = () => setOn(q.matches);
  q.addEventListener("change", watch);
  onCleanup(() => q.removeEventListener("change", watch));
  return on;
}

/** Where full screen is drawn: over the whole app, inside its frame so the app's colours and type still hold. */
const overMount = () => document.querySelector(".bd > .scr") ?? document.querySelector(".bd") ?? document.body;

/** How a view is drawn now: at Mobile, in Dark, closed, an element of it being picked for a note. */
export interface HtmlViewStatus {
  narrow: boolean;
  dark: boolean;
  gone: boolean;
  picking: boolean;
}

/** What a view hands the host that draws its tools: full screen, and picking an element of its page for a note. */
export interface HtmlViewApi {
  enterFull: () => void;
  pick: (on: boolean) => void;
  /**
   * The view is busy with a note of its own: an element being picked, or its note's box open. Read live (never the
   * status told a step later), so a host's own note box never opens beside one the view opens at the same moment
   * (#48259 N2).
   */
  busy: () => boolean;
  /**
   * The view is closed for good (it left its page or stopped answering, or its frame never started), read live: it takes
   * no note kept for its page again, so a host never waits on it to (#49944). Never the status told a step later
   * (`HtmlViewStatus.gone`), which a view drawn afresh has not yet said.
   */
  gone: () => boolean;
  /**
   * Its page is one it can draw, read live: an unreadable one (no html) is shown as words, and takes no note (#49944).
   */
  ok: () => boolean;
}

/** What a host drawing the view's tools in a bar of its own (`hideInlineBar`) is told, and may set. */
export interface HtmlViewHost {
  /** The width picked in the host's bar (none: the view's own, from its room). */
  width?: "desktop" | "mobile" | null;
  onWidthChange?: (w: "desktop" | "mobile") => void;
  /** The theme picked in the host's bar (none: the app's). */
  theme?: "light" | "dark" | null;
  onThemeChange?: (t: "light" | "dark") => void;
  /**
   * The host draws the view's tools in a bar of its own (`HtmlViewTracks`, its own Note and Full screen): inline the view
   * is its page alone, no bar and no foot of its own; full screen keeps its whole bar, the same width and theme.
   */
  hideInlineBar?: boolean;
  /** The page fills its room's height (a surface of its own), as full screen does, rather than its page's height. */
  fill?: boolean;
  /**
   * How much larger or smaller than it fits its room the page is drawn (1: as it fits; none: the same), in a view that
   * fills its room (`fill`). Its frame is never drawn afresh for it. Full screen is always as it fits.
   */
  zoom?: number;
  /** How the view is drawn now. */
  onStatus?: (s: HtmlViewStatus) => void;
  /** What the host's bar presses; `null` once the view is gone, with the one it handed out (`ended`). */
  onReady?: (api: HtmlViewApi | null, ended?: HtmlViewApi) => void;
  /** Full screen left with no bar of the view's own to give the keyboard back to: the host gives it to its own. */
  onLeaveFull?: () => void;
  /**
   * A note on the whole of what the view shows, which its host takes (a page's own note): offered beside the hint
   * while an element is being picked inline, as the other thing a note may be on.
   */
  onWholeNote?: () => void;
  /**
   * The host's own note box is open (a page's note on the whole deliverable): while it is, nothing is picked here and
   * no note kept for the page opens here, so the two boxes are never open at once (#48259 N2).
   */
  busy?: boolean;
}

/** One choice on a track: its value, the word that names it (its tip, and what is read out) and its glyph. */
export interface TrackChoice {
  value: string;
  label: string;
  icon: string;
}

/**
 * A track of a few choices, one always in force: each drawn as its glyph and named by its word (its tip, and what a
 * screen reader says), so a row of tracks is one line at any width. `words`: where the track's host has the room, the
 * words are drawn in place of the glyphs (its stylesheet folds them back to glyphs where it has not).
 */
export function ViewTrack(props: { label: string; value: string; choices: readonly TrackChoice[]; onPick: (value: string) => void; words?: boolean; disabled?: boolean }): JSX.Element {
  return (
    <SegmentedControl class={props.words ? "vsg vsg-w" : "vsg"} aria-label={props.label} value={props.value} onValueChange={(v: string | null) => v && props.onPick(v)}>
      <For each={props.choices}>
        {(c) => (
          <SegmentedControlItem value={c.value} title={c.label} disabled={props.disabled}>
            <Ic i={c.icon} />
            <span class="vtw">{c.label}</span>
          </SegmentedControlItem>
        )}
      </For>
    </SegmentedControl>
  );
}

const WIDTHS: readonly TrackChoice[] = [
  { value: "desktop", get label() { return t("viz.view.desktop"); }, icon: "i-laptop" },
  { value: "mobile", get label() { return t("viz.view.mobile"); }, icon: "i-phone" },
];
const THEMES: readonly TrackChoice[] = [
  { value: "light", get label() { return t("viz.view.light"); }, icon: "i-sun" },
  { value: "dark", get label() { return t("viz.view.dark"); }, icon: "i-moon" },
];

/**
 * A view's two tracks, the same wherever its tools are drawn (its own head, full screen, a host's bar): Desktop or
 * Mobile, then Light or Dark.
 */
export function HtmlViewTracks(props: { narrow: boolean; dark: boolean; onWidth: (w: "desktop" | "mobile") => void; onTheme: (t: "light" | "dark") => void; disabled?: boolean }): JSX.Element {
  return (
    <>
      <ViewTrack label={t("viz.view.width")} value={props.narrow ? "mobile" : "desktop"} choices={WIDTHS} disabled={props.disabled} onPick={(v) => props.onWidth(v === "mobile" ? "mobile" : "desktop")} />
      <ViewTrack label={t("viz.view.theme")} value={props.dark ? "dark" : "light"} choices={THEMES} disabled={props.disabled} onPick={(v) => props.onTheme(v === "dark" ? "dark" : "light")} />
    </>
  );
}

/**
 * `messageable`: false on a thread that takes no messages, where no comment or choice is sent. `to`: where a note on an
 * element goes, when not the thread's draft: an ask's part (sent with its answer), or none (only viewed); a view in an
 * ask sends no events. `tools`: one bar over the page, to see it at a phone's width, in Light or Dark and full screen,
 * with its Note at the bar's end (a view with no bar keeps Comment at its foot). `inlineTitle`: false where the view's
 * host already names it just above (a page an ask brings): its title is then shown only full screen, and still names
 * the view, its frame and its notes. `persist`: false for a page that may be anyone's (a file): what it saves is neither
 * kept on this device nor read back. The rest (`HtmlViewHost`): a host with a bar of its own.
 */
export function HtmlView(props: { spec: unknown; raw?: string; thread: string; messageable?: boolean; fit?: boolean; to?: Sink | string | null; tools?: boolean; inlineTitle?: boolean; persist?: boolean } & HtmlViewHost): JSX.Element {
  const read = createMemo(() => readView(props.spec));
  const ok = () => typeof read() !== "string";
  const spec = () => read() as ViewSpec;
  const [height, setHeight] = createSignal(ok() ? spec().height : 320);
  const parked = useParked();
  const tall = heldHeight(height, setHeight);
  const [held, setHeld] = createSignal<Held[]>([]);
  const [sending, setSending] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const [picking, setPicking] = createSignal(false);
  const [picked, setPicked] = createSignal<Picked | null>(null);
  // The words of a note being written on the picked element, held here: inline and full screen are each a box of their
  // own, and the one drawn next starts with them. Dropped with the element picked (cancelled, added, a new pick, a new
  // page), never by going full screen or back.
  const EMPTY_DRAFT = { text: "", spoken: false };
  let draft = EMPTY_DRAFT;
  /** Counts the note boxes drawn: only the newest one's words are held. */
  let boxSeq = 0;
  const drop = () => {
    setPicked(null);
    draft = EMPTY_DRAFT;
    if (!sendsEvents()) setWhy("");
  };
  // Sent elsewhere: closed for good. `closed` is what the handlers check,
  // the same moment it is set; `gone` is what the screen draws.
  const [gone, setGone] = createSignal(false);
  // Closed because its frame never started (no host page to draw it in) or stopped answering, not because it left.
  const [stalled, setStalled] = createSignal(false);
  let closed = false;
  const appDark = useDark();
  // Seen at a phone's width or a desktop's, in the other theme, or full screen: the bar's (`tools`). Until the person
  // picks a width, a room `NARROW_STAGE_MAX` wide or narrower sees Mobile and a wider one Desktop (inline and full screen
  // each by their own room); before the room is measured, a phone's window sees Mobile. A width picked holds in both.
  const phone = usePhone();
  // Picked here or in the host's bar (`width`): the host's, when it has picked, wins; either is told to the other.
  const [ownWidth, setOwnWidth] = createSignal<"desktop" | "mobile" | null>(null);
  const chosen = () => props.width ?? ownWidth();
  const setChosen = (w: "desktop" | "mobile") => {
    setOwnWidth(w);
    props.onWidthChange?.(w);
  };
  const autoNarrow = () => roomNarrow() ?? phone();
  const narrow = () => !!props.tools && (chosen() ?? (autoNarrow() ? "mobile" : "desktop")) === "mobile";
  const [ownTheme, setOwnTheme] = createSignal<"light" | "dark" | null>(null);
  const theme = () => props.theme ?? ownTheme();
  const setTheme = (t: "light" | "dark") => {
    setOwnTheme(t);
    props.onThemeChange?.(t);
  };
  const [full, setFull] = createSignal(false);
  const dark = () => (theme() ? theme() === "dark" : appDark());
  // The room the page is drawn in (`.vpw`), its width measured: what decides the page's width and, at Desktop in a
  // narrow room, how much smaller it is drawn. Full screen and inline are each a stage of their own; the one shown is
  // watched.
  const [stageW, setStageW] = createSignal(0);
  // Measured, with its deadband (`WIDE_STAGE_MIN`); before the room is measured, the window's width says.
  const [roomNarrow, setRoomNarrow] = createSignal<boolean | null>(null);
  createEffect(stageW, (w) => {
    if (w <= 0) return;
    setRoomNarrow((was) => (w <= NARROW_STAGE_MAX ? true : w >= WIDE_STAGE_MIN ? false : (was ?? false)));
  });
  let stageWatch: ResizeObserver | undefined;
  let stageEl: HTMLDivElement | undefined;
  /** The room's width the page was last placed for (`putMiddle`), and the pan that left: its own scroll is never read back. */
  let steadyW = 0;
  let placedAt: number | null = null;
  const watchStage = (el: HTMLDivElement) => {
    stageWatch?.disconnect();
    // Measured at once (and again once it is in the page), not a frame later when the watch first reports: the view
    // drawn next is never shown for a frame at the other one's scale.
    const measure = () => {
      if (!el.isConnected || !el.clientWidth) return;
      setStageW(el.clientWidth);
    };
    measure();
    queueMicrotask(measure);
    stageEl = el;
    steadyW = 0;
    placedAt = null;
    stageWatch = new ResizeObserver(([e]) => {
      // Out of sight (its thread kept for coming back to) it has no width: the page stays laid out for the one it had.
      if (!e || e.contentRect.width <= 0) return;
      setStageW(Math.round(e.contentRect.width));
      putMiddle(el);
    });
    stageWatch.observe(el);
  };
  // The stage's ref (and a frame's, `mount`) runs as the view is drawn, before it settles: let go of from the body.
  onCleanup(() => stageWatch?.disconnect());
  // A whole document (a mockup of a page) is laid out for a desktop's width; a fragment flows to its room unless, drawn
  // at the room's own width, it says it runs past it (`spills`, the bridge's `width`).
  const whole = createMemo(() => ok() && isWholeDoc(spec().html));
  const [spills, setSpills] = createSignal(false);
  // Mobile: a phone's width, centred on the stage, when the room has that and a wing each side (`STAGE_WING_MIN`); the
  // room's own width when it has not. Desktop: the room's width when it is a desktop's, else (a whole document, or a
  // fragment wider than the room) a desktop's width drawn smaller (`scale`), so its layout is the one it has; a
  // fragment that fits its room is drawn at it, sharp.
  const fitTo = createMemo(() => {
    const w = stageW();
    if (!props.tools || !w) return { width: 0, scale: 1 };
    if (narrow()) return { width: w >= PHONE_W + 2 * STAGE_WING_MIN ? PHONE_W : 0, scale: 1 };
    if (w >= DESKTOP_W || !(whole() || spills())) return { width: 0, scale: 1 };
    return { width: DESKTOP_W, scale: w / DESKTOP_W };
  });
  const scaled = () => fitTo().scale < 1;
  /** A phone drawn on the stage, its wings beside it: the stage steps back and the page takes an edge of its own. */
  const staged = () => fitTo().width === PHONE_W;
  // Full screen, or a view that fills its room (`fill`): the frame is the stage's own height (CSS) and the page scrolls
  // in it, as a page does in a window. Drawn smaller it is the same: a frame that much taller than the stage before it
  // is drawn smaller, so drawn it is the stage's height exactly. The stage itself never scrolls, so it keeps no bar's
  // room beside the page, and the page's own ground runs to both of its edges.
  const filled = (inFull: boolean) => inFull || !!props.fill;
  /** Drawn larger or smaller than it fits, in place: null as it fits. */
  const zoomBy = () => (props.fill && props.tools ? (props.zoom ?? 1) : 1);
  const zoomed = createMemo(() => zoomFit(fitTo(), stageW(), zoomBy(), staged()));
  const zoomIn = (inFull: boolean) => (inFull ? null : zoomed());
  // Zoomed in place, the room may change under the page (Expand, Back, Notes opened): what stood in the middle of the
  // view stays there. Its share of the page is kept as the page is panned or zoomed, only while the room is the width it
  // was last seen at: a pan the browser cuts short as the room changes is never taken for the person's.
  let middle: number | null = null;
  const keepMiddle = () => {
    const el = stageEl;
    if (!el?.clientWidth || el.clientWidth !== steadyW || untrack(full)) return;
    placedAt = null;
    middle = untrack(zoomed) ? middleOf(el.scrollLeft, el.clientWidth, el.scrollWidth) : null;
  };
  const panned = () => {
    if (stageEl && stageEl.scrollLeft !== placedAt) keepMiddle();
  };
  const putMiddle = (el: HTMLDivElement) => {
    if (el.clientWidth === steadyW || untrack(full)) return;
    steadyW = el.clientWidth;
    if (!steadyW) return;
    if (middle === null) return keepMiddle();
    // Drawn for this room first, or the pan would be held to the last one's.
    flush();
    if (!untrack(zoomed)) return;
    el.scrollLeft = panTo(middle, el.clientWidth, el.scrollWidth);
    placedAt = el.scrollLeft;
  };
  createEffect(zoomBy, keepMiddle);
  const frameStyle = (inFull: boolean) => {
    const z = zoomIn(inFull);
    if (z) return { width: `${z.width}px`, height: `${100 / z.scale}%`, transform: `scale(${z.scale})` };
    const f = fitTo();
    if (f.scale < 1) return { width: `${DESKTOP_W}px`, height: filled(inFull) ? `${100 / f.scale}%` : `${height()}px`, transform: `scale(${f.scale})` };
    return { height: filled(inFull) ? undefined : `${height()}px`, width: f.width ? `${f.width}px` : undefined };
  };
  // What holds a page drawn smaller: the stage's height where the view fills it (CSS), else the page's own height
  // drawn smaller.
  // Its thread out of sight, the frame is gone and its place keeps the height it had.
  const holdStyle = (inFull: boolean) => (parked() && !scaled() && !filled(inFull) ? { height: `${height()}px` } : zoomIn(inFull) ? { width: zoomIn(inFull)!.hold } : scaled() && !filled(inFull) ? { height: `${Math.ceil(height() * fitTo().scale)}px` } : undefined);
  // Full screen is a modal: what is under it is inert (no tab stop, no press reaches it), and the keyboard goes to
  // Done; leaving frees it all again, then gives the keyboard back to Full screen. The page under it is not locked by
  // hand: the app's body never scrolls (app.css, `overflow: clip`).
  let fullButton: HTMLButtonElement | undefined;
  let doneButton: HTMLButtonElement | undefined;
  let figureEl: HTMLElement | undefined;
  let scrimEl: HTMLDivElement | undefined;
  let undoInert: (() => void) | undefined;
  const freeAround = () => {
    undoInert?.();
    undoInert = undefined;
  };
  const [spotH, setSpotH] = createSignal(0);
  const noteField = () => figureEl?.querySelector<HTMLTextAreaElement>(".cmb textarea") ?? undefined;
  const enterFull = () => {
    // Never on a page it cannot draw (`ok`), as `pick`: there is nothing to show full screen, and it would open unasked,
    // nothing made inert and the keyboard nowhere, once a version it can draw came in (#51506).
    if (!ok()) return;
    setSpotH(Math.round(figureEl?.getBoundingClientRect().height ?? 0));
    setFull(true);
    // With a note open, the keyboard stays in its words (no keyboard down and up again on a phone); else on Done.
    requestAnimationFrame(() => (picked() ? noteField() : doneButton)?.focus({ preventScroll: true }));
  };
  const leaveFull = () => {
    if (!full()) return;
    freeAround();
    setFull(false);
    requestAnimationFrame(() => {
      const back = picked() ? noteField() : fullButton;
      // No Full screen of the view's own (its host's bar has it), or the view no longer drawn (a page it cannot draw):
      // the host gives the keyboard back to its own.
      if (back?.isConnected) back.focus({ preventScroll: true });
      else props.onLeaveFull?.();
    });
  };
  // Its thread out of sight: full screen stands over the whole app, not in the pane, so it goes at once and what it made
  // inert is live again. The keyboard is the next thread's. The page itself is let go of (`rest`).
  onPark(parked, () => {
    rest();
    if (!untrack(full)) return;
    freeAround();
    setFull(false);
  });
  // Come back to, one that closed (its frame never started, or it left its page or stopped answering) is loaded again, as
  // a view drawn anew is.
  onUnpark(parked, () => {
    if (!closed) return;
    closed = false;
    setStalled(false);
    setGone(false);
  });
  // A host with a bar of its own is told how the view is drawn, and handed full screen and its Pick.
  createEffect(
    () => ({ narrow: narrow(), dark: dark(), gone: gone(), picking: picking() }),
    // Told, nothing returned: what an effect returns is its cleanup.
    (s) => {
      props.onStatus?.(s);
    },
  );
  onSettled(() => {
    const api: HtmlViewApi = { enterFull, pick, busy: () => picking() || !!picked(), gone, ok };
    props.onReady?.(api);
    // Gone (drawn afresh, Source shown): taken back, never a full screen of a view no longer there.
    return () => props.onReady?.(null, api);
  });
  createEffect(full, (on) => {
    if (!on || !scrimEl) return;
    freeAround();
    undoInert = inertAround(scrimEl);
    return freeAround;
  });
  onSettled(() => freeAround);
  // A note on an element: on the ask's part, a draft named here, or the thread's own; events only in a thread.
  const notable = () => (props.to !== undefined ? !!props.to : props.messageable !== false);
  const sendsEvents = () => props.to === undefined && props.messageable !== false;
  /** Where a note goes when it is kept on a page of the record (its version, the ask it is read for): none otherwise. */
  const pageSink = () => {
    const to = props.to;
    return to && typeof to === "object" && to.kind === "page" ? to : null;
  };
  /** Notes go on this page's version now. */
  const samePageSink = (page: string, version: number) => {
    const ps = pageSink();
    return !!ps && ps.page === page && ps.version === version;
  };
  let alive = true;
  onSettled(() => () => (alive = false));
  /**
   * A note on a page's element: drawn on the page and in its list at once, and the box closes (`asks/pageNotes.ts`), so
   * an answer that comes late never closes a box opened since. Refused, the note is taken off and its box opens again
   * with its words and why, where it was, if the view is still where notes go on that version and nothing else is
   * picked or being picked; otherwise its words are kept for the page's box (opened in turn, the first refused first)
   * and a toast says so, with View back to the ask it was read for.
   */
  const addOnPage = (to: Extract<Sink, { kind: "page" }>, p: Picked, anchor: Extract<Anchor, { on: "element" }>, text: string, voice: boolean): boolean => {
    const { page, version, ask } = to;
    setWhy("");
    const sent = addPageNote(page, version, { ...anchor, page, version }, text, voice);
    drop();
    void sent.then((refused) => {
      if (!refused) return void to.onChanged?.();
      if (alive && !parked() && !closed && ok() && !picked() && !picking() && !props.busy && samePageSink(page, version)) {
        draft = { text, spoken: voice };
        setWhy(refused);
        // A copy: a box of its own, even when refused before the last one was gone (`send` refusing at once).
        setPicked({ ...p });
        return;
      }
      keepRefusedPageNote(page, { picked: p, text, voice, why: refused, ask });
      // Said here only while no other note's box is open (it would read as that note's); the toast says it either way.
      if (alive && !closed && !picked() && !picking() && !props.busy && pageSink()?.page === page) setWhy(refused);
      toast({
        text: t("viz.view.noteNotAdded"),
        subtitle: t("viz.view.refusedNote", { note: short(text, 60), why: refused }),
        tone: "fault",
        actions: ask ? [{ label: t("viz.view.look"), run: () => openAsk(ask, { under: null }) }] : undefined,
      });
    });
    return true;
  };
  onSettled(() => {
    // Escape in full screen, before anything under it (the ask) hears it, one step at a time: words
    // being written stay (never lost to Escape); an empty note box closes itself, full screen
    // staying; a Pick is cancelled; only then does full screen go.
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !full()) return;
      // A recording of this view's own note has the first Escape (`VoiceComposerBar`): full screen and a Pick stay; the
      // next one is this one's. One running anywhere else never holds full screen.
      if (figureEl?.querySelector(".vcb") || (e.target instanceof Element && e.target.closest(".vcb"))) return;
      // A toast (or what the app says) is live beside full screen: Escape there is the toast's.
      if (e.target instanceof Element && e.target.closest(KEEP_LIVE)) return;
      if (typing(e.target)) {
        if (!typed(e.target).trim()) return;
        e.stopPropagation();
        e.preventDefault();
        return;
      }
      e.stopPropagation();
      e.preventDefault();
      if (picking()) pick(false);
      else leaveFull();
    };
    window.addEventListener("keydown", esc, true);
    return () => window.removeEventListener("keydown", esc, true);
  });
  let frame: HTMLIFrameElement | undefined;
  // The frame now shown, linked: its port, its loads (the sandbox host page, then the view's page written in its place,
  // vouched for by its bridge; any other load, or a wipe, is the page leaving).
  let link: ViewLink | undefined;
  let unhand: (() => void) | undefined;
  let moves: TouchMoves | undefined;
  let late: ReturnType<typeof setTimeout> | undefined;
  // Wheels from the page in place, handed on to the pane around it at most once a frame and none lost (`frameWheels`).
  const wheels = frameWheels((dy) => {
    if (frame && !closed && !untrack(full)) forwardWheel(frame, dy, 0);
  });
  // The page, with the state as it was kept, made again only when what it
  // is made from changes (Dark or Light, or the palette), never because the
  // reply around it is drawn again, and a save does not reload it. Each is
  // made with a token of its own and a frame channel of its own: what
  // the page it replaces says as it goes is not heard, and each is drawn in
  // a frame of its own. Full screen is a frame of its own too, made with the
  // state as it is kept by then. What the page is (`docBasis`) is apart from how it is drawn: a new frame (full screen,
  // Light or Dark, another palette) cancels a Pick, but only a new page drops the element picked and the words written on it.
  const docBasis = createMemo(() => (ok() ? JSON.stringify([spec().id, spec().html]) : ""));
  const basis = createMemo(() => (docBasis() ? JSON.stringify([docBasis(), dark(), full(), paletteKey()]) : ""));
  // `key` binds the page's one `hello` (`linkView`); `channel` is apart from it: the frame's address names it
  // (`location.hash`, which the page can read) and it is answered once, with the page.
  // Out of sight (`parked`) there is none, nor a frame; come back to, one is made, with the state as it was kept.
  const made = createMemo(() => {
    if (parked() || !basis()) return { key: "", channel: "", html: "" };
    const key = token();
    return { key, channel: token(), html: untrack(() => viewPage(spec(), props.persist === false ? null : loadState(props.thread, spec().id), key, dark(), !!props.fit, !full(), htmlLang(spec().html) || undefined)) };
  });
  let built = false;
  createEffect(made, () => {
    if (!built) return void (built = true);
    setPicking(false);
  });
  let based = false;
  // A refused note opened again on the page now drawn (`restoredOn`, its basis): never dropped as that page comes in,
  // whichever of the two is heard first.
  let restoredOn = "";
  createEffect(docBasis, (b) => {
    if (!based) return void (based = true);
    if (restoredOn !== b) drop();
    restoredOn = "";
    setSpills(false);
  });
  // A note on this page refused once its box had gone: opened again here with its words and why, where notes go on the
  // page now and no other box or Pick is open, the host's own note box too (`busy`, #48259 N2). The next one kept opens
  // once this one's box is done (added or cancelled).
  // As the view comes free (drawn, its box done, the newest version back) the first kept for its page opens, whichever
  // ask it was written for; while it stays free, one kept since (`refusedPageRev`) opens only if it was written for this
  // view's ask (`asks/PageReview.tsx` keeps its own the same way), so a view of the same page for another ask never
  // takes it, nor the focus. A page it cannot draw (`ok`) takes none: its box would never be drawn, the note lost in it
  // and the view busy for good (#49944); the note stays kept for a view that can. Nor does one out of sight (`parked`: an
  // ask drawn ahead of its turn, or just left), where no one would see the box: shown, it comes free.
  let was: { page: string; ask: string | undefined; rev: number } | null = null;
  createEffect(
    // Solid 2 effects never compare: the apply runs each time this does, so it tells what changed by what it last saw
    // (`was`), never by this value being equal or not.
    () => {
      const rev = refusedPageRev();
      const ps = pageSink();
      return !parked() && ps && ok() && !gone() && !picked() && !picking() && !props.busy ? { page: ps.page, ask: ps.ask, rev } : null;
    },
    (free) => {
      const before = was;
      was = free;
      if (!free || closed) return;
      const stayed = before !== null && before.page === free.page && before.ask === free.ask;
      if (stayed && before.rev === free.rev) return;
      const r = untrack(() => takeRefusedPageNote(free.page, stayed ? { ask: free.ask } : undefined));
      if (!r) return;
      restoredOn = untrack(docBasis);
      draft = { text: r.text, spoken: r.voice };
      setWhy(r.why);
      setPicked({ ...r.picked });
    },
  );
  const pick = (on: boolean) => {
    // Nothing picked while the host's own note box is open: its Note is barred then, and so is this. Nor on a page it
    // cannot draw (`ok`): there is nothing to pick on, and a Pick would hold the view busy for good (#49944).
    if (closed || (on && (props.busy || !ok()))) return;
    setPicking(on);
    if (on) drop();
    link?.pick(on);
  };
  const tagOf = (p: Picked) => /^<([a-z0-9-]+)/i.exec(p.html)?.[1]?.toLowerCase() ?? p.selector.split(/[ >]/).pop() ?? "element";
  // It went somewhere else: nothing of it is shown, heard or sent to again. `keep` for one that may only be stuck, or
  // never started: the note being written and the choices not sent yet, all made before, are still the person's to finish.
  const close = (keep = false) => {
    if (closed) return;
    closed = true;
    const left = frame;
    frame = undefined;
    setGone(true);
    setPicking(false);
    if (!keep) {
      drop();
      setHeld([]);
    }
    link?.stop();
    link = undefined;
    unhand?.();
    moves?.stop();
    clearTimeout(late);
    wheels.cancel();
    // Emptied now, before the screen catches up: whatever page it is on
    // goes at once.
    if (left) emptyFrame(left);
  };
  // A new frame for each page made: its page handed to it once its host
  // page says it is ready on the page's own channel.
  // `inFull`: the frame is full screen's. A frame of the view not shown (inline while full screen is coming, or the
  // other way) is never the one spoken to, whatever order the two are drawn in.
  const mount = (el: HTMLIFrameElement, m: { key: string; channel: string; html: string }, inFull: boolean) => {
    if (inFull !== untrack(full)) return;
    link?.stop();
    unhand?.();
    moves?.stop();
    clearTimeout(late);
    wheels.cancel();
    frame = el;
    // What a finger drags on the page keeps it once a toast has shown.
    moves = frameMoves(document, m.html);
    const again = rested !== "" && rested === untrack(docBasis);
    rested = "";
    // Linked before it loads, so neither its `hello` nor its first load is missed.
    link = linkView({
      frame: el,
      token: m.key,
      ear: window,
      onMessage: (msg) => {
        if (!closed && frame === el) heard(msg);
      },
      onEnd: (detail) => {
        if (frame !== el) return;
        const silent = endedSilent(detail);
        if (silent) setStalled(true);
        close(silent);
      },
    });
    const started = () => {
      clearTimeout(late);
      if (again) tall.hold();
    };
    unhand = handDoc(el, m.channel, m.html, window, started);
    late = setTimeout(() => {
      if (closed || frame !== el) return;
      setStalled(true);
      // This frame was never handed its page, so none of it ran: a note or a choice here was made in the frame before it
      // (Light or Dark, a palette, full screen or a thread come back to draws a new one).
      close(true);
    }, startMostMs());
  };
  const unlink = () => {
    link?.stop();
    link = undefined;
    unhand?.();
    unhand = undefined;
    moves?.stop();
    clearTimeout(late);
    wheels.cancel();
    tall.stop();
  };
  onCleanup(unlink);
  /** The page let go of as its thread went out of sight (`docBasis`): loaded again, it starts at the height it had. */
  let rested = "";
  // A page still running there could take the keyboard, send, play and count on, as none did once the thread was taken
  // down. Never the page leaving (`close`): the view is not closed for it, and a note being written on it stays.
  const rest = () => {
    if (closed) return;
    rested = untrack(docBasis);
    unlink();
    frame = undefined;
  };
  // A page it can no longer draw (a version with no html): its frame is let go of as a frame drawn afresh lets go of the
  // one before it, never heard leaving as it is taken out (its bridge says so on `pagehide`), so the view is never closed
  // for it and draws the next page it can, a note kept for it opening there (#49944).
  createEffect(ok, (can) => {
    if (can) return;
    link?.stop();
    link = undefined;
    unhand?.();
    unhand = undefined;
    moves?.stop();
    clearTimeout(late);
    wheels.cancel();
    frame = undefined;
    // Full screen, its scrim gone with the frame: left, and what is around it freed (never inert for good); a version
    // it can draw after opens inline, never full screen unasked (#51506).
    leaveFull();
  });
  // What the view's page says over its port (its leaving is `linkView`'s, which closes it).
  const heard = (m: Exclude<ViewMessage, { t: "leave" }>) => {
    if (m.t === "save" && props.persist !== false) saveState(props.thread, spec().id, m.state);
    // Its page's height, for the view inline. Full screen's page fills the window and says the window's height: never
    // the height it is given back inline.
    if (m.t === "resize" && !full()) tall.say(m.height);
    // A wheel the page in place could not use: the pane around the view scrolls on by it. Only the reader's own wheel
    // reaches here (the bridge sends a trusted one alone, over the port only its page holds), at most once a frame,
    // summed (`frameWheels`: no flood of jumps, no distance lost); lines and pages as pixels (a page by the window's
    // height). Full screen keeps its own. No hover decides it: the parent never sees the pointer over a frame drawn in a
    // process of its own, nor a view slid under a still pointer by the thread's own scroll.
    if (m.t === "wheel") {
      if (full()) return;
      wheels.push(normalizeDelta(m.dy, m.mode, window.innerHeight));
      return;
    }
    // Heard only while the frame is the room's own width (Desktop unscaled, or Mobile in a room a phone's width or
    // less), and that room is narrower than a desktop's: a phone's width in a wider room, a desktop's drawn smaller,
    // or a room a desktop's wide (full screen, where `spills` is never read) says nothing of the room inline. Nor does a
    // page zoomed out, laid out wider than the room; zoomed in, it is laid out as it was, and is never told again.
    if (m.t === "width" && props.tools && (zoomed()?.scale ?? 1) >= 1 && !scaled() && !fitTo().width && stageW() < DESKTOP_W) setSpills(m.spills);
    // Only an answer to the person's own Pick: a page cannot make one up.
    if (m.t === "picked") {
      if (!picking()) return;
      setPicking(false);
      drop();
      if (m.selector) setPicked({ ...m, html: cleanPicked(m.html) });
      return;
    }
    if (m.t === "send") {
      setWhy("");
      setHeld((h) => [...h.filter((x) => x.event !== m.event), { event: m.event, data: m.data }].slice(-8));
    }
  };
  const sendHeld = () => {
    const events = held().map((h) => ({ view: spec().id, event: h.event, data: h.data }));
    if (!events.length) return;
    setSending(true);
    setWhy("");
    const failed = () => {
      setWhy(t("viz.view.notSentTryAgain"));
      announce(t("viz.view.notSentTryAgain"), { urgent: true });
    };
    send("thread.send_attached", { thread: props.thread, events })
      .answer.then((a) => (a.ok ? setHeld([]) : failed()))
      .catch(failed)
      .finally(() => setSending(false));
  };
  const title = () => spec().title ?? t("viz.view.untitled");
  /** A bar of the view's own: full screen always; inline with `tools`, unless its host draws them (`hideInlineBar`). */
  const ownBar = (inFull: boolean) => inFull || (!!props.tools && !gone() && !props.hideInlineBar);
  /** Inline in a host that draws its tools: the view is its page alone, with no card, bar or foot of its own. */
  const bare = (inFull: boolean) => !inFull && !!props.tools && !!props.hideInlineBar;
  /** What a note on an element is called here: a Note on an ask or a page, a Comment on a thread's draft. */
  const noun = () => (props.to !== undefined ? t("viz.view.note") : t("viz.view.comment"));
  /**
   * Note (or Comment): pressed, the next element pressed in the page is picked. Among a bar's tools it keeps its word
   * (`swaps: false`), so nothing beside it moves as it is pressed: it is drawn pressed, and the page says what to pick
   * and how to leave. Alone at a view's foot it reads Cancel while pressed, as it always has.
   */
  const noteTool = (swaps: boolean) => (
    <button type="button" class={{ lk: true, on: picking() }} aria-pressed={picking() ? "true" : "false"} disabled={!picking() && !!props.busy} onClick={() => pick(!picking())}>
      <Ic i="i-pick" class="ic s" />
      {swaps && picking() ? t("viz.view.cancel") : noun()}
    </button>
  );
  let scrimDown = false;
  // The view, inline or full screen: only one is drawn at a time, so there is only ever one frame. `inFull` is which
  // one this is, read from here on rather than `full()`, which turns before the other one is drawn.
  const view = (inFull: boolean) => (
    <figure
      ref={(el: HTMLElement) => (figureEl = el)}
      class={{ viz: true, vhv: true, vfull: inFull, vbare: bare(inFull) }}
      role={inFull ? "dialog" : "group"}
      aria-modal={inFull ? "true" : undefined}
      aria-label={title()}
    >
      <Show
        when={ownBar(inFull)}
        fallback={
          <Show when={spec().title && props.inlineTitle !== false}>
            <figcaption class="vzt">{spec().title}</figcaption>
          </Show>
        }
      >
        {/* One bar: the view's name, then its tools at the bar's end (its width, its theme, Note, Full screen or Done). */}
        <div class="vh">
          <Show when={spec().title && (inFull || props.inlineTitle !== false)}>
            <span class="vzt">{spec().title}</span>
          </Show>
          <Show when={props.tools && !gone()}>
            <div class="vtb" role="toolbar" aria-label={t("viz.view.titleView", { title: title() })}>
              <HtmlViewTracks narrow={narrow()} dark={dark()} onWidth={setChosen} onTheme={setTheme} />
              <Show when={notable() || !inFull}>
                <span class="vta">
                  <Show when={notable()}>
                    <span class="vpk">{noteTool(false)}</span>
                  </Show>
                  <Show when={!inFull}>
                    <button type="button" class="ib" ref={(el: HTMLButtonElement) => (fullButton = el)} aria-label={t("viz.view.fullScreen")} title={t("viz.view.fullScreen")} onClick={enterFull}>
                      <Ic i="i-full" class="ic s" />
                    </button>
                  </Show>
                </span>
              </Show>
            </div>
          </Show>
          <Show when={inFull}>
            {/* Named by what it says (WCAG 2.5.3): "Done" is what a voice user asks for. */}
            <button type="button" class="btn vhv-close" ref={(el: HTMLButtonElement) => (doneButton = el)} title={t("viz.view.leaveFullScreen")} onClick={leaveFull}>
              <Ic i="i-x" class="ic s" />
              {t("viz.view.done")}
            </button>
          </Show>
        </div>
      </Show>
      <Show
        when={!gone()}
        fallback={
          <p class="vgo" role="status">
            {stalled() ? t("viz.view.thisViewCouldntBeLoaded") : t("viz.view.thisViewTriedToOpenAnother")}
          </p>
        }
      >
        <div class="vpw" data-staged={staged() ? "" : undefined} data-zoomed={zoomIn(inFull) ? "" : undefined} onScroll={panned} ref={(el: HTMLDivElement) => inFull === untrack(full) && watchStage(el)}>
          {/* While an element is being picked among a bar's tools: what to do, said over the page's top, where the eye
              already is; the other thing a note may be on (the whole deliverable), where the host takes one; and the
              way out. A view with no tools keeps its page clear: its Comment reads Cancel. */}
          <Show when={picking() && props.tools}>
            <div class="vph">
              <div class="vph-i" role="group" aria-label={noun()}>
                <span class="vph-w" role="status">
                  <Ic i="i-pick" class="ic s" />
                  {t("viz.view.pickAnElement")}
                </span>
                <Show when={!inFull && props.onWholeNote}>
                  <button
                    type="button"
                    class="vph-b"
                    onClick={() => {
                      pick(false);
                      props.onWholeNote?.();
                    }}
                  >
                    {t("viz.view.wholeDeliverable")}
                  </button>
                </Show>
                <button type="button" class="vph-x" aria-label={t("viz.view.cancel")} title={t("viz.view.cancel")} onClick={() => pick(false)}>
                  <Ic i="i-x" class="ic s" />
                </button>
              </div>
            </div>
          </Show>
          <div class={{ vps: true, sc: scaled() || !!zoomIn(inFull) }} style={holdStyle(inFull)}>
            <Show when={made().key ? made() : undefined} keyed>
              {(m) => (
                <iframe
                  ref={(el) => mount(el, m, inFull)}
                  class="vfr"
                  title={title()}
                  sandbox="allow-scripts"
                  referrerpolicy="no-referrer"
                  src={frameSrc(m.channel)}
                  style={frameStyle(inFull)}
                  data-narrow={narrow() ? "" : undefined}
                  data-scale={scaled() ? fitTo().scale.toFixed(3) : undefined}
                />
              )}
            </Show>
          </div>
        </div>
        {/* A view with no tools has no bar: its Comment stands at its foot, as it always has. */}
        <Show when={notable() && !(ownBar(inFull) && props.tools) && !bare(inFull)}>
          <div class="vpk">{noteTool(true)}</div>
        </Show>
      </Show>
      <Show when={notable() && picked()} keyed>
        {(p) => {
          // The box drawn last is the one whose words are held (`draft`): one gone since (added, cancelled, the other of
          // inline and full screen) never writes over the words of the box in its place.
          const box = ++boxSeq;
          return (
            <CommentBox
              thread={validThread(props.thread)}
              scoped={props.to !== undefined}
              noun={props.to !== undefined ? "Note" : "Comment"}
              where={p.quote ? `${tagOf(p)}, “${Array.from(p.quote).slice(0, 60).join("")}”` : tagOf(p)}
              initialText={draft.text}
              initialSpoken={draft.spoken}
              onDraftChange={(text, spoken) => {
                if (box === boxSeq) draft = { text, spoken };
              }}
              onCancel={drop}
              onAdd={(text, voice) => {
                const anchor = { on: "element" as const, name: spec().title ? `${spec().title} (view ${spec().id})` : `view ${spec().id}`, selector: p.selector, html: p.html, styles: p.styles, ...(p.quote ? { quote: p.quote } : {}) };
                const to = props.to;
                // Kept on the page at once (`note.add`); refused, its box opens again with its words and says why.
                if (to && typeof to === "object" && to.kind === "page") return addOnPage(to, p, anchor, text, voice);
                if (to && typeof to === "object" && to.kind === "ask") addAskNote(to.ask, to.part, anchor, text, voice, spec().title ?? undefined);
                else addNote(typeof to === "string" ? to : props.thread, anchor, text, voice);
                drop();
                return true;
              }}
            />
          );
        }}
      </Show>
      <Show when={!sendsEvents() && why()}>
        <p class="ask-err" role="alert">
          <Ic i="i-fault" class="ic s" />
          <span>{why()}</span>
        </p>
      </Show>
      {/* Kept under a view that stopped answering or never started; one closed any other way holds none (`close`). */}
      <Show when={sendsEvents() && held().length > 0}>
        {/* Only the count is a live region (Discard and Send, in one, would never be made inert behind a modal); a send
            refused is said by the app's announcer. */}
        <div class="vev">
          <span class="vec" role="status">{held().length === 1 ? t("viz.view.n1ChoiceToSend") : t("viz.view.nChoicesToSend", { n: String(held().length) })}</span>
          <Show when={why()}>
            <span class="vew">{why()}</span>
          </Show>
          <span class="vea">
            <button type="button" class="btn" onClick={() => (setHeld([]), setWhy(""))}>
              {t("viz.view.discard")}
            </button>
            <button type="button" class="btn pri" disabled={sending()} onClick={sendHeld}>
              {t("viz.view.send")}
            </button>
          </span>
        </div>
      </Show>
    </figure>
  );
  return (
    <Show when={ok()} fallback={<Words text={props.raw ?? ""} />}>
      <Show when={full()} fallback={view(false)}>
        {/* Its place in the reply, kept while it is full screen, so leaving puts the reading back where it was. */}
        <div class="vhv-spot" style={{ height: `${spotH()}px` }} aria-hidden="true" />
        <Portal mount={overMount()}>
          {/* A press on the backdrop leaves; a press that started inside (a selection dragged out) never does. */}
          <div
            class="vhv-scrim"
            ref={(el: HTMLDivElement) => (scrimEl = el)}
            onPointerDown={(e: PointerEvent) => (scrimDown = e.target === e.currentTarget)}
            onMouseDown={(e: MouseEvent) => (scrimDown = e.target === e.currentTarget)}
            onClick={(e: MouseEvent) => {
              const out = scrimDown && e.target === e.currentTarget;
              scrimDown = false;
              if (out) leaveFull();
            }}
          >
            {view(true)}
          </div>
        </Portal>
      </Show>
    </Show>
  );
}
