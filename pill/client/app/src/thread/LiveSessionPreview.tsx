// A metered session's live preview (NI-P4): the screen of a cloud simulator or a cloud browser a thread holds open,
// drawn in the thread's slot row exactly as computer use's preview is (`CuaPreview.tsx`): the same `.cua` grammar, the
// same four forms chosen by the pane's width (`tile`, `wide`, `narrow`, `fold`), the same enlarged view, and the same
// drag on a fine pointer (`useTileDrag`). Fed by `integration_pip` frames alone: the newest is drawn, none is queued, an
// older `seq` is dropped. A device's screen is fitted whole (`object-fit: contain`), upright as the phone draws it.
//
// The sessions themselves, the frames heard and the stops on their way are the store's (`sessionStore.ts`).
//
// A session's live view is framed over the newest frame: a cloud browser's (Browser Use's 60fps viewer,
// `https://live.browser-use.com` alone) and a cloud simulator's (Run Cloud's live H.264 stream, its signed viewer on a
// fleet host, `https://ios-prod-20.run.cloud/?…&embed=1`). Watch-only and inert in the compact forms and an opened fold,
// taken over in the enlarged view by the member's own press. Its whole address (a bearer one) is held in memory alone, as
// the hub sends it (`integration_session_live_url`, a read's `live_url`): never a row, the disk or a log. A page whose
// policy refuses one provider's frame falls back to the picture and `Open live view` for that provider alone.
//
// Run Cloud's viewer speaks through `postMessage`, heard from its own frame and origin alone: its stream's state and
// orientation (`ios-simulator:status`), a signed token that ran out (`ios-simulator:auth-error`: a fresh viewer asked of
// the hub, paced), the session ended (`ios-simulator:session-ended`: the view let go, Take over ended), and its sound
// (`run-cloud:audio-status`), which the enlarged view's Sound pill drives (`run-cloud:audio-control`, to that origin alone).
//
// A cloud sandbox's screen (Linux, Windows, macOS, Android) is drawn by VNC through the hub (`vnc/screen.ts`), else in its
// provider's own viewer, else by its pictures, as its row says (`live_stream_mode`). Its Take over is the hub's: the agent
// is held back while a person drives, and the row alone says who does (`controller`), so what is said here is true on
// every device. What is done here reaches the machine only once this device asked for it too (`here`): a person who took
// over elsewhere, at the provider's own page even, never makes every open view of the screen a second pair of hands. Handed
// back as the view closes, another session or thread is shown, or the preview goes; never as the page is hidden, which a
// code fetched from another app does.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { link, status } from "../sync";
import { decideLowBandwidth } from "../lowBandwidth";
import { Ic } from "../ui";
import { FOLD_SLOT_PAD, TILE_ROOM_WAITING, fitBand, fits, formFor, switchH, tileEnd, usableGutter, viewportEndRoom } from "./cua";
import type { Band } from "./cua";
import { stepSaid, useTileDrag } from "./CuaPreview";
import { actionWord, failedWord, foldStep, liveEmbedOrigin, liveProviderOf, openableLiveUrl, osChip, providerOfKind, refreshSpent, runCloudMessage, isDevice, isRunCloud, isSandboxScreen, liveEmbedUrl, screenshotCount, isFailed, isPending, pendingWord, safeLiveUrl, sessionName, threadScreens } from "./liveSession";
import type { EmbedOpts, SessionRow, ShownFrame } from "./liveSession";
import { SCREEN_WITHIN_MS, TAKEOVER_WITHIN_MS, controlWord, humanDrives, sandboxShape, screenStatus } from "./sandboxScreen";
import type { ScreenPhase } from "./sandboxScreen";
import { openVnc } from "./vnc/line";
import { createVncScreen } from "./vnc/screen";
import { onPark, useParked } from "./parked";
import { onForegroundEvent } from "../platform/foreground";
import { onKeys } from "../shell/viewport";
import { isApplePlatform } from "../shell/newShortcut";
import { toast } from "../kit/Toast";
import { clearLiveUrl, deadFixtureViews, framesRefused, giveScreen, harnessEmbedUrl, hearRefusal, hydrateFrames, liveMoved, refreshed, refreshLiveUrl, sessionFixture as fixture, stopSession, useFramesOnWake, useLiveViewRetry, useLiveViewUrl, usePending, useReadFull, useSessionFrames, useSessionRows, viewerEnded } from "./sessionStore";
import { sizesDrawn } from "../appearance/active";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import "./cua-preview.css";

// ── The preview ───────────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * A device's own shape, its screen's width over its height: its newest picture's (a phone's, a tablet's or a foldable's
 * alike), turned the way up its viewer says it stands. With no picture yet, a tablet's or a phone's by its name; the
 * viewer fits its device whole in any box, so a guess is only ever a little small, never cut.
 */
export function deviceShape(f: Pick<ShownFrame, "width" | "height"> | null, up: "portrait" | "landscape" | null, name: string): number {
  const known = !!f && f.width > 0 && f.height > 0;
  const r = known ? f.width / f.height : /\b(ipad|tablet)\b/i.test(name) ? 0.7 : 0.4615;
  return (up === "portrait" && r > 1) || (up === "landscape" && r < 1) ? 1 / r : r;
}
/** The room an upright Tile takes over the kit's own: its picture 4:5, not 16:10, on the Tile's 192px. */
const TILE_UPRIGHT = 120;

/** What the live view's frame may do: run its viewer, keep its own origin's line, take keys; never navigate this page. */
const LIVE_SANDBOX = "allow-scripts allow-same-origin allow-forms allow-popups";
/** Watched, nothing in it can be pressed, so it has no window to open either. */
const WATCH_SANDBOX = "allow-scripts allow-same-origin allow-forms";

export interface LiveSessionPreviewProps {
  thread: string;
  /** The pane's width and the room between the header and the foot, in px; a coarse pointer; the phone. */
  pane: number;
  room: number;
  coarse: boolean;
  phone: boolean;
  gutter?: number;
  band?: Band;
  onBeforeExpand?: () => void;
  /** Computer use's own preview holds the slot row: this one draws as its bar under it. */
  underCua?: boolean;
  /** The thread's turn runs: what tells an agent that drives a screen from one whose turn is over. */
  working: boolean;
  /** The screenshot strip is open for this session. */
  shotsOpen: string | null;
  onShots: (session: string | null) => void;
}

/** A thread's live sessions with a screen, as the preview and the strip read them. */
export function useThreadScreens(thread: Accessor<string>): Accessor<SessionRow[]> {
  const rows = useSessionRows();
  return createMemo(() => threadScreens(rows(), thread()), { equals: (a, b) => a.length === b.length && a.every((r, i) => r === b[i]) });
}

export function LiveSessionPreview(props: LiveSessionPreviewProps): JSX.Element {
  const screens = useThreadScreens(() => props.thread);
  const [picked, setPicked] = createSignal<string | null>(null, { ownedWrite: true });
  // The one shown: the one picked while it is live, else the newest started.
  const current = createMemo(() => {
    const list = screens();
    return list.find((s) => s.id === picked()) ?? list[list.length - 1] ?? null;
  });
  const sessionId = createMemo(() => current()?.id ?? null);
  // The provider's own live view alone, never the page the agent visited. Declared before every rule that reads it
  // (`foldH`, `room`, `asBar`, the drag's switch): an effect or a memo reads them at once.
  const liveUrl = () => openableLiveUrl(safeLiveUrl(current()?.live_url));
  // Its whole live view while the hub holds one (memory alone): what `Open live view` opens, and the frame loads.
  const liveFull = useLiveViewUrl(sessionId);
  // A cloud sandbox's screen. Its address signs its viewer in, and one by VNC has none: no link opens either.
  const sandbox = () => isSandboxScreen(current()?.kind ?? "");
  const openUrl = () => (sandbox() ? null : safeLiveUrl(liveFull()) ?? liveUrl());
  hearRefusal();
  const all = useSessionFrames(sessionId);
  const frame = createMemo(() => all()[all().length - 1] ?? null);
  // The newest frame alone: the strip reads the rest when it opens.
  // Keyed on the session's id alone (a heartbeat never reads again); each view coming up reads the newest fresh.
  createEffect(sessionId, (id) => void (id && hydrateFrames(id, 1, true)));
  // Its strip closed: the tile's own catch-ups and returns read the hub's newest alone (a last frame the line dropped
  // shows); the strip open for it wakes for both.
  const tileWake = createMemo(() => (props.shotsOpen === sessionId() ? null : sessionId()));
  // No live view yet for one that streams: read again a few times, whichever of the two is open.
  const lacking = useLiveViewRetry(current);
  useFramesOnWake(tileWake, 1, lacking);
  const readFull = useReadFull(sessionId);
  const pending = usePending(screens);
  const [minimized, setMinimized] = createSignal(false, { ownedWrite: true });
  const [big, setBig] = createSignal(false, { ownedWrite: true });
  // The phone's fold: opened by hand (`foldOpen`), and stepped aside while its room is gone (`foldSuppressed`, `foldStep`).
  const [foldOpen, setFoldOpen] = createSignal(false, { ownedWrite: true });
  const [foldSuppressed, setFoldSuppressed] = createSignal(false, { ownedWrite: true });
  const foldShown = () => foldOpen() && !foldSuppressed();
  let foldRoom = 0;
  // A tap opens it whatever the room (and holds it open in the room there is), or closes the one shown.
  const tapFold = () => {
    const show = !foldShown();
    foldRoom = props.room;
    setFoldOpen(show);
    setFoldSuppressed(false);
  };
  // The member drives the cloud browser or simulator (the enlarged view alone): off by default, and off again as the
  // view closes, another session or thread is shown, or the session no longer runs.
  const [takeover, setTakeover] = createSignal(false, { ownedWrite: true });
  // A Run Cloud viewer's own word (`postMessage`): its stream drawing, the device's way up, its sound. Reset with the
  // session shown or the thread.
  const [streaming, setStreaming] = createSignal(false, { ownedWrite: true });
  const [orientation, setOrientation] = createSignal<"portrait" | "landscape" | null>(null, { ownedWrite: true });
  const [muted, setMuted] = createSignal(true, { ownedWrite: true });
  const resetDevice = () => {
    setStreaming(false);
    setOrientation(null);
    setMuted(true);
  };
  let bigEl: HTMLDivElement | undefined;
  // A cloud sandbox's screen, taken over or handed back: asked of the hub and not on the row yet, and the session this
  // preview took over (or asked to), which it hands back when it lets go of the view.
  const [asked, setAsked] = createSignal<{ id: string; to: "human" | "agent" } | null>(null, { ownedWrite: true });
  let askedFor: ReturnType<typeof setTimeout> | undefined;
  let mine: string | null = null;
  // The session this device drives while the row says a person does: by its own Take over, or by a press on the screen of
  // one taken over elsewhere. Never by the row alone.
  const [here, setHere] = createSignal<string | null>(null, { ownedWrite: true });
  const letHere = (id: string) => void (untrack(here) === id && setHere(null));
  const give = (id: string, to: "human" | "agent") => {
    const had = untrack(here) === id;
    clearTimeout(askedFor);
    const ask = { id, to };
    setAsked(ask);
    if (to === "human") (mine = id), setHere(id);
    else {
      if (mine === id) mine = null;
      letHere(id);
    }
    const still = () => humanDrives(untrack(screens).find((s) => s.id === id));
    const failed = (late: boolean) => {
      if (untrack(asked) !== ask) return;
      clearTimeout(askedFor);
      setAsked(null);
      // The agent's already, or gone: there was nothing left to hand back.
      if (to === "agent" && !still()) return;
      if (to === "human") {
        mine = null;
        letHere(id);
        // Said not to have happened, so it may not happen yet: a take over still on its way is given back.
        if (late) void giveScreen(id, "agent");
      } else if (untrack(big) && untrack(sessionId) === id) {
        mine = id;
        if (had) setHere(id);
      }
      toast(t(to === "human" ? "thread.note.live.notTakenOver" : "thread.note.live.notHandedBack"));
    };
    askedFor = setTimeout(() => failed(true), TAKEOVER_WITHIN_MS);
    void giveScreen(id, to).then((ok) => {
      // Handed back before the row ever said it was taken: it has nothing more to say.
      if (!ok || (to === "agent" && !still())) failed(false);
    });
  };
  /** Hands back what was taken over here: the view closed, another session or thread shown, or the preview gone. */
  const giveBack = () => {
    setHere(null);
    if (mine) give(mine, "agent");
  };
  onCleanup(giveBack);
  const parked = useParked();
  onPark(parked, giveBack);
  createEffect(
    () => props.thread,
    (_, was) => {
      if (was === undefined) return;
      giveBack();
      setPicked(null);
      setMinimized(false);
      setBig(false);
      setFoldOpen(false);
      setFoldSuppressed(false);
      setTakeover(false);
      resetDevice();
    },
  );
  const active = () => current()?.state === "active";
  // Taken over no more by itself (the session stopped, another shown) while the enlarged view stays: the focus the
  // frame held goes to its Close, never to the page's body.
  const endTakeover = () => {
    if (!untrack(takeover)) return;
    setTakeover(false);
    if (untrack(big)) queueMicrotask(() => bigEl?.querySelector<HTMLElement>(".cua-big-x")?.focus({ preventScroll: true }));
  };
  createEffect(sessionId, (_, was) => void (was !== undefined && (endTakeover(), resetDevice(), giveBack())));
  createEffect(active, (on) => void (!on && (endTakeover(), setHere(null), (mine = null))));
  // Who drives a sandbox's screen, as its row says it; `held`: a person does, and it is not on its way back.
  const human = () => humanDrives(current());
  const asking = () => (asked()?.id === sessionId() ? asked()!.to : null);
  const held = () => active() && human() && asking() !== "agent";
  const [toEnd, setToEnd] = createSignal<number | undefined>(undefined, { ownedWrite: true });
  const [slotLeft, setSlotLeft] = createSignal<number | undefined>(undefined, { ownedWrite: true });
  let rootEl: HTMLElement | undefined;
  let tileEl: HTMLDivElement | undefined;
  const measureEnd = () => {
    const slot = rootEl?.isConnected ? rootEl.parentElement : null;
    if (!slot || typeof document === "undefined") return;
    if (slot.offsetParent && slot.offsetLeft !== slotLeft()) setSlotLeft(slot.offsetLeft);
    const vw = document.documentElement.clientWidth || window.innerWidth;
    const next = viewportEndRoom(slot.getBoundingClientRect(), vw, getComputedStyle(slot).direction === "rtl");
    if (next !== undefined && next !== toEnd()) setToEnd(next);
  };
  createEffect(
    () => [props.pane, props.gutter, props.band?.left, sessionId()] as const,
    () => void queueMicrotask(measureEnd),
  );
  if (typeof window !== "undefined") {
    window.addEventListener("resize", measureEnd);
    onCleanup(() => window.removeEventListener("resize", measureEnd));
  }
  const gutter = () => usableGutter(props.gutter, toEnd());
  // The reading width decides it too (`formFor` reads `metrics()`).
  const form = createMemo(() => (sizesDrawn(), formFor({ pane: props.pane, coarse: props.coarse, phone: props.phone, gutter: gutter() })));
  const name = () => sessionName(current());
  const label = () => current()?.label?.trim() || "";
  const head = () => (label() ? label() : name());
  // A phone's screen, drawn upright. A Run Cloud simulator's viewer speaks `postMessage` too, and the enlarged view
  // carries its sound.
  const device = () => isDevice(current()?.kind ?? "");
  const runCloud = () => isRunCloud(current()?.kind ?? "");
  const desktop = () => current()?.kind === "sandbox_desktop";
  /** How the stylesheet knows what stands on a stage in its own shape: a phone (`""`), or a computer's screen. */
  const framed = () => (device() ? "" : desktop() ? "desktop" : undefined);
  // The shape its screen is framed in, picture and stream alike: said once to the stylesheet (`--lsp-ar`), with how round
  // its corners are for its short side (`--lsp-rr`: a phone's in its frame, a phone's bare screen, whose clock a rounder one
  // would cut, or a tablet's), so the two never stand apart by an edge.
  const shape = createMemo(() => (sandbox() ? sandboxShape(current()!, frame()) : device() ? deviceShape(frame(), orientation(), head()) : null));
  const shapeVars = (): Record<string, string> => {
    const r = shape();
    return r ? { "--lsp-ar": r.toFixed(4), "--lsp-rr": Math.min(r, 1 / r) >= 0.6 ? "0.04" : sandbox() ? "0.08" : "0.14" } : {};
  };
  // An upright device's compact stage stands upright too: the Wide strip's always (as tall as it was, half as wide), the
  // Tile's where the pane has the room.
  const upright = createMemo(() => device() && (shape() ?? 1) < 1 && (form() === "wide" || (form() === "tile" && props.room >= TILE_ROOM_WAITING + TILE_UPRIGHT)));
  // The live view a frame loads: Browser Use's viewer or a Run Cloud simulator's (the stand-in's own pages under a test
  // harness), while the session runs and the page's policy lets that provider's; none else, and the picture stands alone.
  // In low-bandwidth mode none is loaded: the newest picture stands, beside `Open live view`. Decided once for each session,
  // so a view someone watches or drives is never taken from under them as the line slows.
  const spares = decideLowBandwidth();
  let sparesOf: string | null = null;
  const spared = () => {
    const id = sessionId();
    if (id !== sparesOf) (sparesOf = id), spares.again();
    return spares() !== false;
  };
  /** How a sandbox's screen is watched here: as its row says, and by its pictures alone on a line that is spared. */
  const mode = (): "vnc" | "iframe" | "frames" => {
    const says = current()?.live_stream_mode;
    return !sandbox() || !active() || spared() || (says !== "vnc" && says !== "iframe") ? "frames" : says;
  };
  // Its provider's viewer says nothing but its `load`: one that has not said it in time gives way to the pictures, until
  // it has another address, or the page or the line comes back.
  const viewerKey = createMemo(() => (mode() === "iframe" ? `${sessionId()}|${liveFull() ?? ""}` : null));
  const [viewerOff, setViewerOff] = createSignal<string | null>(null, { ownedWrite: true });
  createEffect(
    () => (viewerKey() !== null && viewerKey() !== viewerOff() && !streaming() ? viewerKey() : null),
    (key) => {
      if (key === null) return;
      const off = setTimeout(() => setViewerOff(key), SCREEN_WITHIN_MS);
      return () => clearTimeout(off);
    },
  );
  createEffect(link, (_, was) => void (was !== undefined && setViewerOff(null)));
  onCleanup(onForegroundEvent((e) => void (e.kind === "return" && setViewerOff(null))));
  const embedSrc = (opts: EmbedOpts): string | null => {
    if (!active()) return null;
    if (spared()) return null;
    if (sandbox() && (mode() !== "iframe" || viewerOff() === viewerKey())) return null;
    liveMoved();
    const f = fixture();
    const id = sessionId();
    if (f) return id && !deadFixtureViews.has(id) ? harnessEmbedUrl(f.embedUrls?.[id], opts) : null;
    const whole = liveFull();
    const provider = liveProviderOf(whole);
    // Held to the session's own provider: a simulator frames Run Cloud's viewer alone, a browser Browser Use's.
    if (!provider || provider !== providerOfKind(current()?.kind ?? "") || framesRefused().has(provider)) return null;
    return liveEmbedUrl(whole, opts);
  };
  const embeddable = () => !!embedSrc({ interactive: false });
  // What the opened fold may enlarge: every sandbox's screen, its pictures too.
  const expandable = () => sandbox() || embeddable();
  // Computer use's fold, opened (`CuaPreview.tsx`), but its foot: the line alone (16px), or on one row with its actions
  // ("Open live view", "Expand", 44px tall) where there are any, 8px under the picture (the row the fold draws on the same
  // rule); and the switch between two or more live 8px over the picture (`.lsp-sw`, a tap tall).
  const foldH = () =>
    Math.round((Math.max(0, props.pane - 32) * 10) / 16) + 12 + FOLD_SLOT_PAD + (openUrl() || expandable() ? 52 : 24) + (screens().length > 1 ? switchH({ coarse: props.coarse, phone: props.phone }) : 0);
  // The preview's foot holds a row of actions more than computer use's: counted as a stop that waits is. The fold's
  // own height already counts its row (`foldH`).
  const room = () => fits({ form: form(), room: props.room, stopWaits: form() !== "fold", coarse: props.coarse, foldH: foldH() });
  // Fitted whole where the stage is small: a phone, a Tile, a fold. One viewer at a time: none under the enlarged view.
  const watchSrc = () => (big() ? null : embedSrc({ interactive: false, fit: props.phone || form() === "tile" || form() === "fold" }));
  // Driven by the member here, in the enlarged view alone: a sandbox's screen as its row says, any other as pressed.
  const driving = () => big() && (sandbox() ? held() && here() === sessionId() : takeover());
  // Taken over elsewhere: a press on the screen here drives it from here too. That press is not the machine's.
  const joins = () => big() && sandbox() && held() && !driving() && phase() === "live";
  const bigSrc = () => embedSrc({ interactive: driving(), fit: props.phone });
  // Computer use holds the slot row: its bar under computer use's preview, on the phone too (never two folds).
  const asBar = () => !!props.underCua || (form() !== "fold" && (minimized() || !room()));
  const drag = useTileDrag(
    () => form() === "tile" && !asBar() && !props.coarse,
    () => tileEl,
  );
  createEffect(sessionId, (_, was) => void (was !== undefined && drag.dock()));
  // Turned on its side, or back: the Tile's own size changes, so it docks rather than run past the pane's foot.
  createEffect(upright, (_, was) => void (was !== undefined && drag.dock()));
  // One viewer a page: none in a bar or a closed fold, nor in a thread kept out of sight.
  const drawnHere = () => !parked() && (big() || (!asBar() && (form() !== "fold" || foldShown())));
  const vnc = createVncScreen({
    session: createMemo(() => (mode() === "vnc" && drawnHere() ? sessionId() : null)),
    toMac: () => current()?.sandbox_os === "macos",
    driving: createMemo(() => driving() && mode() === "vnc"),
    label: createMemo(() => t("thread.live.screen", { name: name() })),
    leaves: () => bigEl?.querySelector<HTMLElement>(".lsp-takeover")?.focus({ preventScroll: true }),
    line: link,
    mac: isApplePlatform(),
    open: async (id) => {
      const f = untrack(fixture);
      return f ? f.screens![id]!() : openVnc(id);
    },
  });
  /** How a sandbox's screen stands. */
  const phase = createMemo((): ScreenPhase => (mode() === "vnc" ? vnc.phase() : mode() === "iframe" && embeddable() ? (streaming() ? "live" : "connecting") : mode() === "iframe" && viewerOff() !== viewerKey() && !framesRefused().has("sandbox") ? "connecting" : "frames"));
  const control = () => (asking() === "agent" ? "" : controlWord(current(), props.working));
  // Its one status: in the box itself while there is no picture to stand under it.
  const said = () => (!sandbox() || !active() || failed() || (phase() === "connecting" && !frame()) ? "" : screenStatus(phase(), control()));
  // Given over or back: the wait for it ends, and the keys go where they belong. The screen's as it is taken here, once it
  // draws; the button's as it goes back, if the screen had them (its frame may be gone with them by now).
  const turn = createMemo(() => `${sessionId()}|${human() ? "human" : "agent"}`);
  createEffect(turn, (now, was) => {
    const [id, by] = now.split("|") as [string, "human" | "agent"];
    const ask = untrack(asked);
    if (ask?.id === id && ask.to === by) {
      clearTimeout(askedFor);
      setAsked(null);
    }
    if (by === "human" || was !== `${id}|human`) return;
    if (mine === id) mine = null;
    letHere(id);
    const at = document.activeElement;
    if (!untrack(big) || (at && at !== document.body && !at.closest(".lsp-live-wrap"))) return;
    queueMicrotask(() => bigEl?.querySelector<HTMLElement>(".lsp-takeover")?.focus({ preventScroll: true }));
  });
  createEffect(
    () => driving() && mode() === "vnc" && phase() === "live",
    (on) => {
      if (!on) return;
      // Never from the composer: a line that comes back while the member writes there leaves them to it.
      const at = document.activeElement;
      if (!at || at === document.body || bigEl?.contains(at)) queueMicrotask(vnc.focus);
    },
  );
  const bigBox = () => fitBand(props.band, slotLeft() === undefined ? undefined : { slotLeft: slotLeft()!, pane: props.pane });
  // The line under a compact picture: the step, or in its place who drives a screen held from another device, or that it
  // is not drawn yet.
  const line = () => {
    if (held()) return control();
    if (sandbox() && active() && frame() && (phase() === "connecting" || phase() === "reconnecting")) return screenStatus(phase(), "");
    return stepSaid(frame()?.label || "");
  };
  /** A person's control is said in the text's own tone; a step is quiet. */
  const lineClass = () => (held() ? "cua-line one" : "cua-line one q");
  const stopping = () => {
    const s = current();
    return !!s && isPending(s, pending());
  };
  const failed = () => {
    const s = current();
    return !!s && isFailed(s) && !stopping();
  };
  // A fold opened by hand steps aside while the room goes (the keyboard up, the window shorter), never under the keys, and
  // comes back with it. The pane's own room alone moves it aside: never another session shown, or one more started.
  // Declared after everything `room` reads (`foldH` reads `openUrl` and `embeddable`), as an effect's first run reads it at once.
  createEffect(
    () => ({ open: foldOpen(), fits: room(), room: props.room }),
    (now) => {
      const next = foldStep({ suppressed: untrack(foldSuppressed), room: foldRoom }, now);
      foldRoom = next.room;
      setFoldSuppressed(next.suppressed);
    },
  );
  const failedEl = () => (
    <Show when={failed()}>
      <span class="cua-pill lsp-failed" role="status" title={current()?.error || undefined} aria-label={current()?.error ? t("thread.live.failedWhy", { why: current()!.error! }) : failedWord()}>
        {failedWord()}
      </span>
    </Show>
  );
  // The hub's count: the preview holds the newest frame alone.
  const count = () => screenshotCount(all().length, current()?.frame_count, readFull());
  let opener: HTMLElement | undefined;
  const openBig = (from: HTMLElement) => {
    opener = from;
    props.onBeforeExpand?.();
    measureEnd();
    setBig(true);
    queueMicrotask(() => bigEl?.querySelector<HTMLElement>(".cua-big-x")?.focus({ preventScroll: true }));
  };
  const closeBig = (byHand = true) => {
    setBig(false);
    setTakeover(false);
    giveBack();
    if (byHand) flush();
    queueMicrotask(() => opener?.isConnected && opener.focus({ preventScroll: true }));
  };
  createEffect(sessionId, (id) => void (!id && big() && closeBig(false)));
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
      aria-disabled={stopping() ? "true" : undefined}
      aria-busy={stopping() ? "true" : undefined}
      onClick={() => {
        const s = current();
        if (s && !stopping()) stopSession(s);
      }}
    >
      {stopping() ? pendingWord(current()?.kind ?? "") : actionWord(current()?.kind ?? "")}
    </button>
  );
  // None yet, none offered: it would open an empty strip.
  const shotsBtn = () => (
    <Show when={count() > 0 || props.shotsOpen === sessionId()}>
      <button
        type="button"
        class="btn lsp-shots"
        aria-pressed={props.shotsOpen === sessionId() ? "true" : "false"}
        aria-controls={sessionId() ? `ssp-${sessionId()}` : undefined}
        onClick={() => props.onShots(props.shotsOpen === sessionId() ? null : sessionId())}
      >
        <span class="lsp-shots-t">
          {t("thread.live.screenshots")} <span class="num">({count()})</span>
        </span>
      </button>
    </Show>
  );
  const liveLink = () => (
    <Show when={openUrl()}>
      {(u) => (
        <a class="btn lsp-live" href={u()} target="_blank" rel="noopener noreferrer">
          {t("thread.live.openView")}
        </a>
      )}
    </Show>
  );
  // One tab stop; the arrows move along it, as a radio group's do.
  const onSwitchKey = (e: KeyboardEvent) => {
    const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const list = screens();
    const at = list.findIndex((s) => s.id === sessionId());
    const next = list[(at + step + list.length) % list.length];
    if (!next) return;
    setPicked(next.id);
    const group = e.currentTarget as HTMLElement;
    queueMicrotask(() => group.querySelector<HTMLElement>('[aria-checked="true"]')?.focus());
  };
  // Two of one name are told apart by their own labels.
  const switchName = (s: SessionRow) => {
    const own = sessionName(s);
    return (screens().some((x) => x.id !== s.id && sessionName(x) === own) && s.label?.trim()) || own;
  };
  const switcher = () => (
    <Show when={screens().length > 1}>
      <div class="lsp-sw" role="radiogroup" aria-label={t("thread.live.sessions")} onKeyDown={onSwitchKey}>
        <For each={screens()} keyed={(s) => s.id}>
          {(s) => (
            <button
              type="button"
              role="radio"
              class="lsp-sw-b"
              aria-checked={s().id === sessionId() ? "true" : "false"}
              tabindex={s().id === sessionId() ? 0 : -1}
              title={s().label || undefined}
              onClick={() => setPicked(s().id)}
            >
              {switchName(s())}
            </button>
          )}
        </For>
      </div>
    </Show>
  );
  // The live view, watched: inert and passed through (a Tile's click still expands, its drag still moves it), over the
  // newest picture, which stands in until the viewer draws and wherever it may not.
  const watchFrame = () => (
    <>
      <Show when={!sandbox() && watchSrc()} keyed>
        {(src) => (
          <div class="lsp-live-wrap" inert data-device={device() ? "" : undefined} data-streaming={device() && streaming() ? "" : undefined}>
            <iframe ref={(el) => (liveFrame = el)} class="lsp-frame" src={src} title={t("thread.live.view", { name: head() })} tabindex="-1" sandbox={WATCH_SANDBOX} referrerpolicy="no-referrer" allow="autoplay" />
          </div>
        )}
      </Show>
      {screenView(false)}
    </>
  );
  // A sandbox's screen: noVNC's own canvas, moved here from the other form it was drawn in, or its provider's viewer, given
  // anew each way. It lies clear over its newest picture until it draws, and keeps its last frame while it is asked again.
  const screenView = (inBig: boolean) => (
    <>
      <Show when={mode() === "vnc" && phase() !== "frames" && big() === inBig}>
        <div class="lsp-live-wrap" ref={(el) => void el.append(vnc.host)} inert={inBig && driving() ? undefined : true} data-takeover={inBig && driving() ? "" : undefined} data-device={framed()} data-streaming={vnc.drew() ? "" : undefined} data-dim={phase() === "reconnecting" ? "" : undefined} />
      </Show>
      <Show when={sandbox() && big() === inBig ? (inBig ? bigSrc() : watchSrc()) : null} keyed>
        {(src) => (
          <Show
            when={inBig && driving()}
            fallback={
              <div class="lsp-live-wrap" inert data-device={framed()} data-streaming={streaming() ? "" : undefined}>
                <iframe class="lsp-frame" src={src} title={t("thread.live.view", { name: head() })} tabindex="-1" sandbox={WATCH_SANDBOX} referrerpolicy="no-referrer" onLoad={() => setStreaming(true)} />
              </div>
            }
          >
            <div class="lsp-live-wrap" data-takeover="" data-device={framed()} data-streaming={streaming() ? "" : undefined}>
              <iframe ref={(el) => (bigFrame = el)} class="lsp-frame" src={src} title={t("thread.live.viewTaken", { name: head() })} sandbox={LIVE_SANDBOX} referrerpolicy="no-referrer" allow="clipboard-read; clipboard-write" onLoad={() => setStreaming(true)} />
            </div>
          </Show>
        )}
      </Show>
      <Show when={inBig && joins()}>
        <button type="button" class="lsp-join" aria-label={t("thread.live.takeOver")} onClick={() => setHere(sessionId())} />
      </Show>
    </>
  );
  const picture = (cls: string, live?: () => JSX.Element) => (
    <div class={cls} data-device={framed()} data-orientation={runCloud() ? (orientation() ?? undefined) : undefined} style={shapeVars()}>
      <Show when={frame()} fallback={<span class={sandbox() ? "cua-none lsp-none q" : "cua-none q"}>{sandbox() && active() && phase() !== "frames" ? t("thread.live.connecting") : t("thread.cua.noPicture")}</span>}>
        {(f) => <img class="cua-img" src={f().src} width={f().width} height={f().height} alt={t("thread.live.screen", { name: name() })} draggable="false" />}
      </Show>
      {live?.()}
    </div>
  );
  // The frame drawn now (one viewer at a time): the one whose `postMessage` is heard, and told of the sound.
  let liveFrame: HTMLIFrameElement | undefined;
  const shownSrc = () => (big() ? bigSrc() : watchSrc());
  const liveOrigin = () => liveEmbedOrigin(shownSrc());
  // A Run Cloud viewer's word, from its own frame and origin alone, while it is drawn.
  // A viewer let go: Take over ended, and the focus it or the enlarged view's tools held goes to Close, never the body.
  const letGo = (id: string) => {
    const held = untrack(big) && !!bigEl && !!document.activeElement && bigEl.contains(document.activeElement);
    clearLiveUrl(id);
    endTakeover();
    resetDevice();
    if (held) queueMicrotask(() => bigEl?.querySelector<HTMLElement>(".cua-big-x")?.focus({ preventScroll: true }));
  };
  const onViewer = (e: MessageEvent) => {
    const el = liveFrame;
    if (!el?.isConnected || e.source !== el.contentWindow || !untrack(runCloud)) return;
    const origin = untrack(liveOrigin);
    if (!origin || e.origin !== origin) return;
    const said = runCloudMessage(e.data);
    const id = untrack(sessionId);
    if (!said || !id) return;
    if (said.type === "status") {
      setStreaming(said.streaming);
      if (said.orientation) setOrientation(said.orientation);
    } else if (said.type === "auth-error") {
      const src = untrack(shownSrc);
      // Asked again while it may be; an ask that brought nothing new, or every ask for this address spent: the picture
      // alone. Another session shown by the time it is known: the dead address alone let go, its own view left as it is.
      const noNew = () => (untrack(sessionId) === id ? letGo(id) : clearLiveUrl(id));
      if (src && !refreshLiveUrl(id, src, noNew) && refreshSpent(refreshed.get(id), src)) letGo(id);
    } else if (said.type === "ended") {
      // The viewer is over: let go (the picture shown), and the hub asked, so it ends the session or gives a new one.
      letGo(id);
      viewerEnded(id);
    } else setMuted(said.muted);
  };
  if (typeof window !== "undefined") {
    window.addEventListener("message", onViewer);
    onCleanup(() => window.removeEventListener("message", onViewer));
  }
  // The sound, on or off: told to the viewer's own origin alone, never `"*"`.
  const toggleSound = () => {
    const origin = liveOrigin();
    const to = liveFrame?.isConnected ? liveFrame.contentWindow : null;
    if (!origin || !to) return;
    const next = !muted();
    to.postMessage({ type: "run-cloud:audio-control", muted: next }, origin);
    setMuted(next);
  };
  // Each frame loaded anew (watched or taken over, compact or enlarged, a fresh viewer) starts silent and not yet drawing,
  // as its viewer does: never a pill that says sound the new frame does not play. A memo, so only a new frame says so: an
  // effect runs again whenever what it reads is read again (a heartbeat of the session's row, a pane resized), and the
  // same frame, still playing, would be called silent.
  const loaded = createMemo(() => `${big() ? 1 : 0}|${driving() ? 1 : 0}|${shownSrc() ?? ""}`);
  createEffect(loaded, (_, was) => void (was !== undefined && (setMuted(true), setStreaming(false))));
  // The enlarged view's live view: watched (inert) by default; taken over, the member's own pointer, keys and paste,
  // focused as it comes. A new frame each way (its switches and its permissions are its loading's), never top navigation:
  // switched as Take over is pressed even where its address stays the same (Run Cloud's viewer takes no switches).
  // Focused once a frame (a memo, as `loaded`): a heartbeat never takes the keys back from the composer.
  let bigFrame: HTMLIFrameElement | undefined;
  const driven = createMemo(() => (driving() ? bigSrc() : null));
  createEffect(driven, (src) => void (src && queueMicrotask(() => bigFrame?.isConnected && bigFrame.focus({ preventScroll: true }))));
  const bigLive = () => (
    <>
      <Show when={!sandbox() && bigSrc()} keyed>
        {(src) => (
          <>
            {takeover() ? (
              <div class="lsp-live-wrap" data-takeover="" data-device={device() ? "" : undefined} data-streaming={device() && streaming() ? "" : undefined}>
                <iframe ref={(el) => ((bigFrame = el), (liveFrame = el))} class="lsp-frame" src={src} title={t("thread.live.viewTaken", { name: head() })} sandbox={LIVE_SANDBOX} referrerpolicy="no-referrer" allow="autoplay; clipboard-read; clipboard-write" />
              </div>
            ) : (
              <div class="lsp-live-wrap" inert data-device={device() ? "" : undefined} data-streaming={device() && streaming() ? "" : undefined}>
                <iframe ref={(el) => (liveFrame = el)} class="lsp-frame" src={src} title={t("thread.live.view", { name: head() })} tabindex="-1" sandbox={WATCH_SANDBOX} referrerpolicy="no-referrer" allow="autoplay" />
              </div>
            )}
          </>
        )}
      </Show>
      {screenView(true)}
    </>
  );
  // One button, the same node either way: `Take over`, and `Hand back` once taken. A sandbox's is asked of the hub, so it
  // says it is on its way, and waits for a screen that draws; a hand back never does.
  const taken = () => (sandbox() ? human() : takeover());
  const cannotTake = () => sandbox() && (asking() !== null || (!human() && phase() !== "live"));
  const pressTake = () => {
    if (!sandbox()) return void setTakeover(!takeover());
    const id = sessionId();
    if (id && !cannotTake()) give(id, human() ? "agent" : "human");
  };
  const takeoverBtn = () => (
    <Show when={sandbox() ? active() && (human() || phase() !== "frames") : embeddable()}>
      <button type="button" class="btn lsp-takeover" data-taken={taken() ? "" : undefined} aria-disabled={cannotTake() ? "true" : undefined} aria-busy={asking() ? "true" : undefined} onClick={pressTake}>
        {t(asking() === "human" ? "thread.live.takingOver" : taken() ? "thread.live.handBack" : "thread.live.takeOver")}
      </button>
    </Show>
  );
  // Held from another device: handed back from any compact form too, where its screenshots are at rest.
  const handBackBtn = () => (
    <button type="button" class="btn lsp-takeover" data-taken="" onClick={() => give(sessionId()!, "agent")}>
      {t("thread.live.handBack")}
    </button>
  );
  const compactBtn = () => (
    <Show when={held()} fallback={shotsBtn()}>
      {handBackBtn()}
    </Show>
  );
  // A finger's: raises the keyboard over a screen it drives, and puts it away again, as a phone's may have no key that does.
  // Whether it is up is read as the press lands: the press itself may take the focus, and the keyboard with it.
  const keysShown = () => typeof document !== "undefined" && document.documentElement.hasAttribute("data-u-kb");
  const [keysUp, setKeysUp] = createSignal(keysShown(), { ownedWrite: true });
  onCleanup(onKeys((k) => setKeysUp(k.up)));
  let pressedOver: boolean | undefined;
  const pressKeys = () => {
    vnc.keyboard(!(pressedOver ?? keysShown()));
    pressedOver = undefined;
  };
  const keyboardBtn = () => (
    <Show when={props.coarse && driving() && mode() === "vnc"}>
      <button type="button" class="btn lsp-keys" aria-pressed={keysUp() ? "true" : "false"} onPointerDown={() => void (pressedOver = keysShown())} onClick={pressKeys}>
        {t("thread.live.keyboard")}
      </button>
    </Show>
  );
  const osEl = () => (
    <Show when={osChip(current())}>
      <span class="cua-pill lsp-os">{osChip(current())}</span>
    </Show>
  );
  // A simulator's sound (Run Cloud's viewer, the enlarged view alone): off until the member turns it on. One word, its
  // state in `aria-pressed` alone (pressed: sound on), as Take over says its own.
  const soundBtn = () => (
    <Show when={runCloud() && bigSrc()}>
      <button type="button" class="btn lsp-audio" aria-pressed={muted() ? "false" : "true"} onClick={toggleSound}>
        <Ic i={muted() ? "i-speak-off" : "i-speak"} class="ic s" />
        <span>{t("thread.live.sound")}</span>
      </button>
    </Show>
  );
  return (
    <Show when={current()}>
      <Show
        when={form() !== "fold" || props.underCua}
        fallback={
          // Closed until the member opens it: a tap opens it whatever the room (the fold rule decides nothing by itself).
          <div class="cua cua-fold lsp" ref={(el) => (rootEl = el)} data-open={foldShown() ? "" : undefined}>
            <div class="cua-fh">
              <button type="button" class="cua-fb" aria-expanded={foldShown() ? "true" : "false"} aria-label={t(foldShown() ? "thread.cua.foldHide" : "thread.cua.foldShow", { name: head() })} onClick={tapFold}>
                <Ic i="i-cloud" class="ic s" />
                <span class="cua-ft">
                  <span class="one">{name()}</span>
                  {/* Who drives it, said here only while closed: open, the line under the picture says it. */}
                  <Show when={held() && !foldShown() ? control() : label() !== name() && label()}>
                    <span class={held() && !foldShown() ? "one" : "one q"}>{held() && !foldShown() ? control() : label()}</span>
                  </Show>
                </span>
              </button>
              {failedEl()}
              {/* The screenshots are always in reach, the fold open or not. */}
              {compactBtn()}
              {stop()}
            </div>
            <Show when={foldShown()}>
              {switcher()}
              {picture("cua-pic cua-pic-f", watchFrame)}
              <div class="lsp-foot">
                <Show when={line()}>
                  <p class={lineClass()}>{line()}</p>
                </Show>
                <Show when={openUrl() || expandable()}>
                  <div class="lsp-acts">
                    {liveLink()}
                    <Show when={expandable()}>
                      <button type="button" class="btn lsp-expand" aria-haspopup="dialog" aria-expanded={big() ? "true" : "false"} onClick={(e) => openBig(e.currentTarget)}>
                        {t("thread.live.expand")}
                      </button>
                    </Show>
                  </div>
                </Show>
              </div>
            </Show>
          </div>
        }
      >
        <Show
          when={!asBar()}
          fallback={
            <div class="cua cua-bar lsp" role="group" aria-label={t("thread.live.sessionOf", { name: name() })} ref={(el) => (rootEl = el)}>
              <Ic i="i-cloud" class="ic s" />
              <span class="cua-h one">{head()}</span>
              {failedEl()}
              <Show when={minimized() && room() && !props.underCua}>
                <button type="button" class="ib cua-max" aria-label={t("thread.cua.showPreview")} title={t("thread.cua.showPreview")} onClick={() => setMinimized(false)}>
                  <Ic i="i-full" class="ic s" />
                </button>
              </Show>
              {compactBtn()}
              {stop()}
            </div>
          }
        >
          <div
            class="cua cua-pv lsp"
            data-form={form()}
            role="group"
            aria-label={t("thread.live.sessionOf", { name: name() })}
            inert={big() ? true : undefined}
            ref={(el) => ((rootEl = el), (tileEl = el))}
            style={form() === "tile" ? { "inset-inline-end": `${tileEnd(gutter() ?? 0)}px`, ...drag.style(), ...shapeVars() } : shapeVars()}
            data-upright={upright() ? "" : undefined}
            data-moved={drag.moved() ? "" : undefined}
            data-dragging={drag.dragging() ? "" : undefined}
          >
            <div class="cua-hd" data-grab={form() === "tile" && !props.coarse ? "" : undefined} onPointerDown={drag.onPointerDown} onDblClick={() => drag.dock()}>
              <span class="cua-h one" title={head()}>
                {head()}
              </span>
              {/* Never in the Tile, whose title it would cut to a letter. */}
              {form() === "tile" ? null : osEl()}
              {failedEl()}
              <span class="cua-tools">
                <Show when={drag.moved()}>
                  <button type="button" class="ib cua-dock" aria-label={t("thread.cua.dock")} title={t("thread.cua.dock")} onClick={() => drag.dock()}>
                    <Ic i="i-beside" class="ic s" />
                  </button>
                </Show>
                <button type="button" class="ib cua-min" aria-label={t("thread.cua.minimize")} title={t("thread.cua.minimize")} onClick={() => setMinimized(true)}>
                  <Ic i="i-small" class="ic s" />
                </button>
              </span>
            </div>
            {switcher()}
            <div class="lsp-stage" data-screen={desktop() ? "desktop" : sandbox() ? "phone" : undefined}>
              <button type="button" class="cua-open" aria-label={t("thread.live.expandScreen", { name: name() })} aria-haspopup="dialog" aria-expanded={big() ? "true" : "false"} onClick={(e) => openBig(e.currentTarget)}>
                {picture("cua-pic")}
              </button>
              {watchFrame()}
            </div>
            <div class="cua-ft2">
              <Show when={line()}>
                <span class={lineClass()} title={line()}>
                  {line()}
                </span>
              </Show>
              <div class="lsp-acts">
                {compactBtn()}
                {liveLink()}
                {stop()}
              </div>
            </div>
          </div>
        </Show>
      </Show>
      <Show when={big()}>
        <div
          class="cua-big lsp-big"
          data-screen={desktop() ? "desktop" : undefined}
          data-driving={driving() && mode() === "vnc" ? "" : undefined}
          role="dialog"
          aria-modal="false"
          aria-label={t("thread.live.screen", { name: name() })}
          ref={(el) => (bigEl = el)}
          style={bigBox() ? { left: `${bigBox()!.left}px`, width: `${bigBox()!.width}px`, height: `${bigBox()!.height}px` } : undefined}
        >
          <div class="cua-hd">
            <span class="cua-h one" title={head()}>
              {head()}
            </span>
            {osEl()}
            {failedEl()}
            <Show when={sandbox()}>
              <span class="lsp-said" role="status" data-held={held() && phase() === "live" ? "" : undefined}>
                {said()}
              </span>
            </Show>
            <span class="cua-tools">
              {soundBtn()}
              {takeoverBtn()}
              {keyboardBtn()}
              <Show when={sandbox() && phase() === "frames" && !human()}>{shotsBtn()}</Show>
              {liveLink()}
              {stop()}
              <button type="button" class="ib cua-big-x" aria-label={t("thread.cua.closeBig")} title={t("thread.cua.closeBig")} onClick={() => closeBig()}>
                <Ic i="i-x" class="ic s" />
              </button>
            </span>
          </div>
          {picture("cua-pic cua-pic-big", bigLive)}
        </div>
      </Show>
    </Show>
  );
}
