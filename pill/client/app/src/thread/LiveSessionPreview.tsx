// A metered session's live preview (NI-P4): the screen of a cloud simulator or a cloud browser a thread holds open,
// drawn in the thread's slot row exactly as computer use's preview is (`CuaPreview.tsx`): the same `.cua` grammar, the
// same four forms chosen by the pane's width (`tile`, `wide`, `narrow`, `fold`), the same enlarged view, and the same
// drag on a fine pointer (`useTileDrag`). Fed by `integration_pip` frames alone: the newest is drawn, none is queued, an
// older `seq` is dropped. A device's screen is fitted whole (`object-fit: contain`), upright as the phone draws it.
//
// The session store lives here too: the hub's `integration_session` rows, the frames heard since a thread opened (in
// memory only, the newest 40 a session, never on the device's disk), and the stops on their way. A test harness can put
// in a stand-in (`__pill.sessions`, `demo/sessionFixtures.ts`), never a shipped build.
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

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { caughtUps, link, onIntegrationLiveUrl, onIntegrationPip, readIntegrationSession, status, stopIntegrationSession, the, useRowsLoaded } from "../sync";
import { getPlatform } from "../platform";
import { Ic } from "../ui";
import { toast } from "../kit/Toast";
import { FOLD_SLOT_PAD, TILE_ROOM_WAITING, fitBand, fits, formFor, switchH, tileEnd, usableGutter, viewportEndRoom } from "./cua";
import type { Band } from "./cua";
import { useTileDrag } from "./CuaPreview";
import { FAILED_WORD, STRIP_MOST, actionWord, calmAfterPip, type Calm, capFrames, addGap, embedParams, foldStep, freshRead, gapCovered, liveEmbedOrigin, liveProviderOf, nextRefresh, openableLiveUrl, refreshSpent, refusedProvider, runCloudEmbedParams, runCloudMessage, shortGap, gapLimit, gapReadWait, goneIds, hasSeqGap, inReturn, isDevice, liveEmbedUrl, nextGapPace, nextLiveUrl, pageSignal, tailGap, readPlan, screenshotCount, wakePlan, isFailed, isPending, kindName, liveSessions, mergeFrames, nextPip, nextTick, pendingIds, pendingWord, safeLiveUrl, shownFrame, threadScreens } from "./liveSession";
import type { AwayState, EmbedOpts, FreshRead, Gap, GapPace, LiveProvider, PageSignal, PipFrame, RefreshTally, SessionRow, ShownFrame } from "./liveSession";
import { sizesDrawn } from "../appearance/active";
import "./cua-preview.css";

// ── The store ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/** A stand-in world for the tests and the screenshots: its rows and frames, and what was sent. */
export interface SessionFixture {
  rows: SessionRow[];
  frames: Record<string, ShownFrame[]>;
  sent: Array<[string, Record<string, unknown>]>;
  /**
   * A stand-in live view by session: the demo's own pages on this origin alone (`/__demo/live-browser` for a cloud
   * browser, `/__demo/live-device` for a Run Cloud simulator), framed as the provider's would be. Never through
   * `liveEmbedUrl`, which takes the providers' own viewers alone.
   */
  embedUrls?: Record<string, string>;
}
const [fixture, setFixture] = createSignal<SessionFixture | null>(null, { ownedWrite: true });

/** Puts a stand-in world in, or takes it out (`null`): only a test harness calls it (`__pill.sessions`). */
export function setSessionFixture(f: SessionFixture | null): void {
  deadFixtureViews.clear();
  deadUrls.clear();
  refreshed.clear();
  setFixture(f);
  setPressed(new Map<string, string>());
  setFramesMoved((n) => n + 1);
}
export const sessionFixture = fixture;

/**
 * The stand-in's live view: the demo's own pages on this origin alone, switched as the provider's viewer is: a cloud
 * browser's (`/__demo/live-browser`, Browser Use's switches) or a Run Cloud simulator's (`/__demo/live-device`,
 * `embed=1` alone).
 */
const HARNESS_EMBED_PATH = "/__demo/live-browser";
const HARNESS_DEVICE_PATH = "/__demo/live-device";
function harnessEmbedUrl(raw: string | undefined, opts: EmbedOpts): string | null {
  if (!raw || typeof location === "undefined") return null;
  try {
    const u = new URL(raw, location.href);
    if (u.origin !== location.origin) return null;
    if (u.pathname === HARNESS_EMBED_PATH) return embedParams(u, opts);
    if (u.pathname === HARNESS_DEVICE_PATH) return runCloudEmbedParams(u);
    return null;
  } catch {
    return null;
  }
}

/** The sessions' rows, the hub's or the stand-in's. */
export function useSessionRows(): Accessor<SessionRow[]> {
  const { rows, loaded } = useRowsLoaded("integration_session", () => ({ kind: "integration_session" }));
  const all = createMemo(() => fixture()?.rows ?? (rows() as unknown as SessionRow[]));
  // A session the hub let go (`Gone`) takes its frames with it: only once the rows have loaded, so a view of them
  // coming up (its first snapshot empty) never takes the frames another view shows.
  const ready = createMemo(() => !!fixture() || loaded());
  createEffect(
    () => `${ready() ? 1 : 0}|${all().map((r) => r.id).join("\u0000")}`,
    (key) => {
      const ids = key.slice(2);
      forgetGone(ids ? ids.split("\u0000") : [], key.startsWith("1"));
    },
  );
  return all;
}

/** The live sessions, oldest first (a failed stop among them: it may still bill). */
export function useLiveSessions(): Accessor<SessionRow[]> {
  const rows = useSessionRows();
  return createMemo(() => liveSessions(rows()));
}

/**
 * The time a pill's timers read, moved on at each minute's edge while it shows a session. Each pill keeps its own
 * wake, so one going (the sidebar folded away, its header pill taken down) never stops another's.
 */
export function useClock(live: Accessor<readonly SessionRow[]>): Accessor<number> {
  const [clock, setClock] = createSignal(Date.now(), { ownedWrite: true });
  const count = createMemo(() => live().length);
  let ticking: ReturnType<typeof setTimeout> | undefined;
  createEffect(count, (n) => {
    clearTimeout(ticking);
    if (!n) return;
    setClock(Date.now());
    const arm = () => {
      clearTimeout(ticking);
      const list = untrack(live);
      if (!list.length) return;
      const now = Date.now();
      const wait = Math.min(...list.map((s) => nextTick(s, now))) + 50;
      ticking = setTimeout(() => (setClock(Date.now()), arm()), wait);
    };
    arm();
    return () => clearTimeout(ticking);
  });
  onCleanup(() => clearTimeout(ticking));
  return clock;
}

/**
 * The stops pressed, by session, with the state each was pressed in: a press holds (`Stopping`, `Locking`) only
 * while its row stays in that state, so the row moving on (to `stopping`, or to `teardown_failed`) ends it at once.
 */
const [pressed, setPressed] = createSignal<ReadonlyMap<string, string>>(new Map(), { ownedWrite: true });
export const pressedStops = pressed;

/** The presses still on their way among `rows`. */
export function usePending(rows: Accessor<readonly SessionRow[]>): Accessor<ReadonlySet<string>> {
  return createMemo(() => pendingIds(rows(), pressed()));
}

const couldNot = (kind: string) => toast(kind === "vault_unlock" ? "Couldn't lock the vault" : "Couldn't stop the session");

/**
 * Stops a metered session (or locks a vault) at once: shown on its way, said if the hub refused it or the line
 * dropped before it answered. A failed stop (`teardown_failed`) may be pressed again.
 */
export function stopSession(row: Pick<SessionRow, "id" | "kind" | "state">): void {
  const { id, kind, state } = row;
  if (state === "stopping" || untrack(pressed).get(id) === state) return;
  setPressed((p) => new Map([...p, [id, state]]));
  const done = () =>
    setPressed((p) => {
      if (p.get(id) !== state) return p;
      const next = new Map(p);
      next.delete(id);
      return next;
    });
  const f = untrack(fixture);
  if (f) {
    // The stand-in keeps the press on its way, so a screenshot shows it.
    f.sent.push(["integration.session_stop", { session_id: id }]);
    return;
  }
  try {
    void stopIntegrationSession(id)
      .answer.then((a) => {
        if (!a.ok) {
          done();
          couldNot(kind);
        } else setTimeout(done, 15_000);
      })
      .catch(() => {
        done();
        couldNot(kind);
      });
  } catch {
    done();
    couldNot(kind);
  }
}

/** Stops every live session at once (the popover's `Stop all`). */
export function stopAll(live: readonly SessionRow[]): void {
  for (const s of live) stopSession(s);
}

// The frames heard since a thread opened, by session: in memory only, the newest `STRIP_MOST` of each and
// `FRAMES_BYTES_MOST` in all, let go with the session.
const heard = new Map<string, ShownFrame[]>();
/** How many frames were read for each session (`limit`), and the reads on their way: each read once. */
const read = new Map<string, number>();
const reading = new Map<string, { limit: number; run: Promise<void> }>();
/** When each session's last read ended, how many it read and on which line: a wake a moment after it reads nothing (`wakePlan`). */
const readAt = new Map<string, FreshRead>();
/**
 * The sessions whose strip read the hub's frames and then heard a live frame past the one after its newest (`hasSeqGap`):
 * the frames missing (`Gap`), until a read covers them (`gapCovered`). Only these, or a strip not read in full, read on
 * a return; a gap reads only its hole (`gapLimit`), never the whole strip.
 */
const gapped = new Map<string, Gap>();
/**
 * The live gap reads' pace, by session (`nextGapPace`): let go by a read of the strip's 40 that is not a gap's, or by a
 * clean recovery that lasted (`calming`).
 */
const paced = new Map<string, GapPace>();
/**
 * The sessions whose gap a hole read covered at its first try: how many live frames in order came since, and when it
 * covered (`calmAfterPip`). `CALM_PIPS` of them, `GAP_READ_MS` on, let the pace go; a gap ends the watch.
 */
const calming = new Map<string, Calm>();
/** Moves when a gap opens or closes, or a frame comes while one is open: a paced gap read looks again. */
const [gapsMoved, setGapsMoved] = createSignal(0, { ownedWrite: true });
/** The sessions whose strip has read the hub's own frames (the newest 40): their count is the frames here. */
const full = new Set<string>();
/** The sessions rows have named, once they have loaded (`namedLoaded`): one no longer named is gone. */
let named = new Set<string>();
let namedLoaded = false;
const [framesMoved, setFramesMoved] = createSignal(0, { ownedWrite: true });
let heardOn: unknown = null;
let heardOff: (() => void) | undefined;
/**
 * A session's whole live view by session, the newest `seq` of each (`integration_session_live_url`, a read's
 * `live_url`): a bearer address, in memory alone, let go with the session. Never written anywhere.
 */
const liveUrls = new Map<string, { seq: number; url: string }>();
const [liveMoved, setLiveMoved] = createSignal(0, { ownedWrite: true });
/** The stand-in's live views a session said ended (`ios-simulator:session-ended`): framed no more. */
const deadFixtureViews = new Set<string>();
/** The asks for a fresh viewer by session (`ios-simulator:auth-error`), paced (`nextRefresh`). */
const refreshed = new Map<string, RefreshTally>();
/**
 * The address each session's viewer said is over: never taken again (a read of the hub before it learns so would
 * bring it back), only a new one.
 */
const deadUrls = new Map<string, string>();

/** A live view its viewer said is over (its session ended, or it asked to start again): let go, the picture shown. */
export function clearLiveUrl(session: string): void {
  const was = liveUrls.get(session)?.url;
  if (was) deadUrls.set(session, was);
  liveUrls.delete(session);
  if (untrack(fixture)) deadFixtureViews.add(session);
  setLiveMoved((n) => n + 1);
}

/**
 * Asks the hub for a fresh viewer (it asks Run Cloud, paced on its side): it holds the new one, or, where Run Cloud
 * says the simulator ended, ends the session and lets go of the dead one. `onNoNew`: the ask is over and the address held
 * as it went is held still (none came, the same one, one never framed, or the read failed), so the viewer is dead; told by
 * the address held, never the frame's own `src` (it has `embed=1` added). The stand-in keeps the ask for the test.
 */
function askFreshViewer(session: string, why: "expired" | "ended", onNoNew?: () => void): void {
  const f = untrack(fixture);
  if (f) {
    f.sent.push(["integration_session_refresh_live_url", { session_id: session, why }]);
    return;
  }
  const failed = liveUrls.get(session)?.url;
  void readIntegrationSession(session, 0, { refreshLiveUrl: true })
    .then((answer) => {
      if (answer.live_url) keepLiveUrl(session, answer.live_url_seq, answer.live_url, true);
    })
    .catch(() => {
      // The line down, or an older hub: nothing new came.
    })
    .then(() => {
      if (failed && liveUrls.get(session)?.url === failed) onNoNew?.();
    });
}

/**
 * A viewer said its signed token ran out (`ios-simulator:auth-error`): a fresh one is asked of the hub, at most
 * `LIVE_REFRESH_MOST` times for one address, `LIVE_REFRESH_GAP_MS` apart. Whether it asked; `onNoNew` once an ask made
 * brought no new address.
 */
export function refreshLiveUrl(session: string, url: string, onNoNew?: () => void): boolean {
  const next = nextRefresh(refreshed.get(session), url, Date.now());
  if (!next) return false;
  refreshed.set(session, next);
  askFreshViewer(session, "expired", onNoNew);
  return true;
}

/** A viewer said its session is over (`ios-simulator:session-ended`, `…:session-restart-requested`): asked of the hub. */
export function viewerEnded(session: string): void {
  askFreshViewer(session, "ended");
}

function keepLiveUrl(session: string, seq: unknown, url: unknown, read = false): void {
  if (namedLoaded && !named.has(session)) return;
  // A read is what the hub holds now: it wins over a newer number heard before a restart of the hub's.
  // The very address its viewer said is over is never taken again; a new one is, and ends that.
  if (typeof url === "string" && deadUrls.get(session) === url) return;
  const next = nextLiveUrl(liveUrls.get(session), seq, url, read);
  if (!next || !safeLiveUrl(next.url)) return;
  deadUrls.delete(session);
  liveUrls.set(session, next);
  setLiveMoved((n) => n + 1);
}

/** A session's whole live view while the hub holds one, else none. */
export function useLiveViewUrl(session: Accessor<string | null>): Accessor<string | null> {
  return createMemo(() => {
    liveMoved();
    const id = session();
    return (id && liveUrls.get(id)?.url) || null;
  });
}

/**
 * The providers whose frame the page's policy refused once: their live views fall back to the picture from then on.
 * One provider's refusal never takes the other's down.
 */
const [framesRefused, setFramesRefused] = createSignal<ReadonlySet<LiveProvider>>(new Set(), { ownedWrite: true });
let refusalHeard = false;
function hearRefusal(): void {
  if (refusalHeard || typeof document === "undefined") return;
  refusalHeard = true;
  document.addEventListener("securitypolicyviolation", (e) => {
    const refused = refusedProvider(e);
    if (refused && !untrack(framesRefused).has(refused)) setFramesRefused((was) => new Set([...was, refused]));
  });
}

function forgetGone(ids: readonly string[], loaded: boolean): void {
  if (!loaded) return;
  let moved = false;
  for (const id of goneIds(named, ids, loaded)) {
    moved = heard.delete(id) || moved;
    read.delete(id);
    reading.delete(id);
    readAt.delete(id);
    if (gapped.delete(id)) setGapsMoved((n) => n + 1);
    paced.delete(id);
    calming.delete(id);
    refreshed.delete(id);
    deadUrls.delete(id);
    moved = full.delete(id) || moved;
    if (liveUrls.delete(id)) setLiveMoved((n) => n + 1);
  }
  named = new Set(ids);
  namedLoaded = true;
  if (moved) setFramesMoved((n) => n + 1);
}

function keep(session: string, list: ShownFrame[]): void {
  heard.set(session, list);
  capFrames(heard);
  setFramesMoved((n) => n + 1);
}

/** Hears `integration_pip` and `integration_session_live_url` on the running engine, once (again after the engine was started anew). */
function hearFrames(): void {
  let p: unknown;
  try {
    p = the();
  } catch {
    return;
  }
  if (p === heardOn) return;
  heardOff?.();
  heardOn = p;
  try {
    const offPip = onIntegrationPip((f) => {
      const list = heard.get(f.session_id) ?? [];
      const next = nextPip(list[list.length - 1] ?? null, f as PipFrame, f.session_id);
      if (!next) return;
      // A frame the line never brought before this one: the strip reads the hole from the hub (`useFramesOnWake`).
      const lastSeq = list[list.length - 1]?.seq ?? null;
      const opened = full.has(f.session_id) && hasSeqGap(lastSeq, next.seq);
      if (opened) gapped.set(f.session_id, addGap(gapped.get(f.session_id), lastSeq, next.seq));
      // A clean recovery watched: frames in order let the pace go; a gap ends the watch.
      const calm = calmAfterPip(calming.get(f.session_id), opened || gapped.has(f.session_id), Date.now());
      if (calm.calm === null) calming.delete(f.session_id);
      else calming.set(f.session_id, calm.calm);
      if (calm.relax) paced.delete(f.session_id);
      keep(f.session_id, [...list, next].slice(-STRIP_MOST));
      // A gap open (new, or waiting on its pace): looked at again with each frame.
      if (gapped.has(f.session_id)) setGapsMoved((n) => n + 1);
    });
    let offLive: (() => void) | undefined;
    try {
      offLive = onIntegrationLiveUrl((f) => keepLiveUrl(f.session_id, f.seq, f.live_url));
    } catch {
      // An older engine: the live frames alone.
    }
    heardOff = () => (offPip(), offLive?.());
  } catch {
    heardOn = null;
  }
}

/**
 * Frames read from the hub (`integration.session_frames`), merged into what was heard: the live preview reads the
 * newest alone (`limit` 1), the strip the newest 40. A view coming up reads `fresh` (the frames taken while the member
 * was away); one read on its way that reads as many is joined, never doubled (`readPlan`). `hole`: a gap's own read
 * (`useFramesOnWake`), which keeps the gap's pace and carries what it fell short by into the next.
 */
export function hydrateFrames(session: string, limit = STRIP_MOST, fresh = false, hole = false): Promise<void> {
  if (untrack(fixture)) return Promise.resolve();
  const going = reading.get(session) ?? null;
  const plan = readPlan(read.get(session) ?? 0, going?.limit ?? null, limit, fresh);
  if (plan === "skip") return Promise.resolve();
  if (plan === "join") return going!.run;
  if (plan === "after") return going!.run.then(() => hydrateFrames(session, limit, fresh, hole));
  // The entry first, its read after: the read's end lets go only of its own entry (a later read may stand in it).
  const entry: { limit: number; run: Promise<void> } = { limit, run: Promise.resolve() };
  entry.run = (async () => {
    // The line it goes on and the gap it answers, as it starts: a newer gap heard while it is out is kept.
    const lineId = untrack(link);
    const gapAtStart = gapped.get(session) ?? null;
    try {
      const answer = await readIntegrationSession(session, limit);
      const got = answer.frames;
      if (answer.live_url) keepLiveUrl(session, answer.live_url_seq, answer.live_url, true);
      const shown = got.map((f) => shownFrame(f as PipFrame)).filter((f): f is ShownFrame => !!f && f.session === session);
      // A session let go while the read was out (the last one too) keeps nothing of it.
      if (namedLoaded && !named.has(session)) return;
      read.set(session, Math.max(read.get(session) ?? 0, limit));
      readAt.set(session, freshRead(readAt.get(session), limit, lineId, Date.now()));
      if (limit >= STRIP_MOST) full.add(session);
      // The strip's 40 read for itself (not a gap's, however large its hole grew): the pace starts anew.
      if (!hole && limit >= STRIP_MOST) {
        paced.delete(session);
        calming.delete(session);
      }
      const seqs = shown.map((f) => f.seq);
      const minSeq = seqs.length ? Math.min(...seqs) : null;
      // A read of the hub's newest alone (a return's probe, a preview coming up) past the newest here: the frames between
      // were never heard (a burst's tail the hub dropped, with no later frame to show it). A gap, read as any other.
      const kept = heard.get(session);
      const tail = !hole && limit < STRIP_MOST && full.has(session) ? tailGap(kept?.[kept.length - 1]?.seq ?? null, minSeq) : null;
      if (tail) gapped.set(session, addGap(gapped.get(session), tail.lastSeq, tail.nextSeq));
      const gap = gapped.get(session);
      if (gap) {
        if (gapCovered(gapAtStart, gap, limit, minSeq, seqs.length ? Math.max(...seqs) : 0)) {
          gapped.delete(session);
          setGapsMoved((n) => n + 1);
          // Its hole read at the first try: the line may be well again, watched for frames in order (`calmAfterPip`).
          if (hole && !gap.short && paced.has(session)) calming.set(session, { count: 0, since: Date.now() });
        } else if (hole && minSeq !== null) gapped.set(session, shortGap(gap, minSeq));
      }
      keep(session, mergeFrames(heard.get(session) ?? [], shown));
    } catch {
      // An older hub, or the line down: the live frames alone.
    } finally {
      if (reading.get(session) === entry) reading.delete(session);
      // A gap still open (heard while this read was out, or one it could not cover): looked at again, at its pace.
      if (gapped.has(session)) setGapsMoved((n) => n + 1);
    }
  })();
  reading.set(session, entry);
  return entry.run;
}

/**
 * Whether the line is open and caught up now, as the engine says it: never the status the page holds, which a quick
 * redial keeps as it was for a moment after the app comes back (`RESUME_QUIET_MS`).
 */
function lineCaughtUp(): boolean {
  let s: { line?: string; caughtUp?: boolean } | null | undefined;
  try {
    s = the().status;
  } catch {
    s = untrack(status);
  }
  return s?.line === "open" && s.caughtUp === true;
}

/**
 * Reads a session's frames again (`fresh`) for what the line missed. The strip's 40: at each catch-up after the first
 * this view saw (`caughtUps`: the line opened again and is ready; one while the page is hidden, a native shell's
 * `pillsyncwake`, is read as the page is next shown or the app's return says it is, never in the back), as the page is
 * restored from the back-forward cache, and as the page or the app comes back after it was away for a while
 * (`pageSignal`) to a strip not read in full. A gap's hole alone (`gapLimit`): as a live frame comes past it while the page is shown (paced, `nextGapPace`: a
 * slow line never spends itself re-reading; a gap the return's own drain shows, within `RETURN_JOIN_MS`, once at once),
 * and as the page is shown again or comes back with one open. A return to a strip read in full reads the hub's newest
 * frame alone first (a burst's tail the hub dropped shows no gap by itself), then any hole at once. Nothing reads while
 * the line is not caught up (its catch-up reads); the strip's 40 a moment after a read of as many on the same line reads
 * nothing (`wakePlan`); a read already on its way is joined (`readPlan`), never doubled; the engine started anew is heard
 * again first. A preview tile's own (`limit` 1, its strip closed): its catch-ups and returns read the hub's newest alone
 * (a last frame the line dropped shows), never a gap's hole, and never move the gaps' pace (the strip's alone).
 */
export function useFramesOnWake(session: Accessor<string | null>, limit = STRIP_MOST): void {
  let gone = false;
  /** The strip's 40: it reads gaps' holes. A tile's newest alone reads none (the strip reads its 40 as it opens). */
  const strip = limit >= STRIP_MOST;
  onCleanup(() => void (gone = true));
  const again = (caughtUp: boolean) => {
    const id = untrack(session);
    if (!id || wakePlan(caughtUp, readAt.get(id), limit, untrack(link), Date.now()) !== "read") return;
    hearFrames();
    void hydrateFrames(id, limit, true);
  };
  /** A catch-up heard while the page was hidden: its read is owed to the page's next showing. */
  let owed = false;
  /** When the last return (`back`) was: a catch-up within `RETURN_JOIN_MS` reads as if shown (`inReturn`). */
  let returnAt: number | null = null;
  /** Whether that return's window skipped a gap's pace already: it does once, for the gap its drain shows. */
  let joined = false;
  /** The session a return's probe is out for: a tail it finds is that return's own, read at once (`probe`). */
  let probing: string | null = null;
  /**
   * Reads a gap's hole: once the line is caught up and no read is out (its end looks again). A live gap, or one met by a
   * glance (`live`), goes at its pace; the page or the app coming back reads it at once.
   */
  const fill = (live: boolean) => {
    const id = untrack(session);
    const gap = id ? gapped.get(id) : undefined;
    if (!strip || !id || !gap || reading.has(id) || !lineCaughtUp()) return;
    const now = Date.now();
    // A tail the return's probe found: the return's own read, at once, the pace left as it was.
    if (live && probing === id) live = false;
    if (live && gapReadWait(paced.get(id), now) > 0) {
      // The return's own drain: past its pace at once, once (the window kept until it skips one), the pace as it was.
      if (joined || !inReturn(returnAt, now)) return;
      joined = true;
    } else if (live) {
      // The return's own drain with no wait left: read, its pace left as it was (a stale long wait never armed again by
      // the drain; the next real gap paces anew from it), the window's one skip spent.
      if (!joined && inReturn(returnAt, now)) joined = true;
      else paced.set(id, nextGapPace(paced.get(id), now));
    }
    hearFrames();
    const list = heard.get(id);
    void hydrateFrames(id, gapLimit(gap, list?.[list.length - 1]?.seq ?? null), true, true);
  };
  /**
   * A return to a strip read in full: the hub's newest frame alone, so a tail the line never brought (`tailGap`) is a
   * gap, then any hole read at once. Not while the line is not caught up (its catch-up reads the 40); nothing more than
   * the hole when a read on this line ended a moment ago (`wakePlan`).
   */
  const probe = (id: string) => {
    const plan = wakePlan(lineCaughtUp(), readAt.get(id), 1, untrack(link), Date.now());
    if (plan === "wait") return;
    if (plan === "skip") return fill(false);
    hearFrames();
    probing = id;
    void hydrateFrames(id, 1, true).then(() => {
      if (probing === id) probing = null;
      if (!gone && untrack(session) === id) fill(false);
    });
  };
  const shownNow = () => typeof document === "undefined" || document.visibilityState !== "hidden";
  createEffect(caughtUps, (_, was) => {
    if (was === undefined) return;
    // A native shell's wake in the back (`pillsyncwake`) or a hidden tab's redial: read once the page is shown. Within a
    // return's window (the app's resume said first, the web view's `shown` late) the page is in front already.
    // With no session to read for (a tile whose strip is open), nothing is owed: the strip reads its own.
    if (!shownNow() && !inReturn(returnAt, Date.now())) return void (untrack(session) && (owed = true));
    owed = false;
    again(true);
  });
  // A gap heard while the page is shown (a line that dropped frames, a web view's drain after a sleep): its hole, paced.
  createEffect(gapsMoved, () => void (shownNow() && fill(true)));
  if (typeof document === "undefined") return;
  let away: AwayState = { hiddenAt: document.visibilityState === "hidden" ? Date.now() : null };
  const on = (signal: PageSignal) => {
    const now = Date.now();
    const next = pageSignal(away, signal, now);
    away = next.state;
    // Hidden again: the return's window closes (a catch-up in the back is owed again, a glance after keeps to the pace).
    if (signal === "hidden") returnAt = null;
    if (next.back) {
      returnAt = now;
      joined = false;
    }
    const id = untrack(session);
    // None to read for now: what was owed goes with it, never read later for a session that comes back.
    if (!id) return void (owed = false);
    // A catch-up heard while hidden: its read, now the page or the app is in front (once the line is caught up).
    if (owed && signal !== "hidden") {
      if (lineCaughtUp()) owed = false;
      again(lineCaughtUp());
    } else if (signal === "restored" || (next.back && (read.get(id) ?? 0) < limit)) again(lineCaughtUp());
    // A return with a gap open: its hole at once (a hole read reads the hub's newest too, so its tail with it).
    else if (next.back && strip && gapped.has(id)) fill(false);
    // A return to a strip read in full with none: the hub's newest alone (a tail the line never brought), any hole at once.
    else if (next.back) probe(id);
    // A gap heard while away, shown after a glance (a short hide): at its pace; within a return's window (the app's
    // resume said first, the page shown as its drain lands), at once (`fill`).
    else if (gapped.has(id) && signal === "shown") fill(true);
  };
  const look = () => on(document.visibilityState === "hidden" ? "hidden" : "shown");
  const hide = () => on("hidden");
  const shown = (e: PageTransitionEvent) => void (e.persisted && on("restored"));
  const focus = () => on("focus");
  document.addEventListener("visibilitychange", look);
  const win = typeof window === "undefined" ? null : window;
  win?.addEventListener("pagehide", hide);
  win?.addEventListener("pageshow", shown);
  win?.addEventListener("focus", focus);
  // The app's own return, on the iOS and Android apps alone: a browser's, a PWA's and the desktop app's is the page's
  // own `visibilitychange`, heard above.
  let offResume: (() => void) | undefined;
  try {
    const p = getPlatform();
    if (p.kind === "ios" || p.kind === "android") offResume = p.onResume(() => on("resumed"));
  } catch {
    // No bridge here: the page's own signals alone.
  }
  onCleanup(() => {
    document.removeEventListener("visibilitychange", look);
    win?.removeEventListener("pagehide", hide);
    win?.removeEventListener("pageshow", shown);
    win?.removeEventListener("focus", focus);
    offResume?.();
  });
}

/** Whether a session's strip has read the hub's own frames: kept current with the frames. */
export function useReadFull(session: Accessor<string | null>): Accessor<boolean> {
  return createMemo(() => {
    framesMoved();
    const id = session();
    return !!id && full.has(id);
  });
}

/** Every frame a session has here, oldest first. */
export function useSessionFrames(session: Accessor<string | null>): Accessor<ShownFrame[]> {
  hearFrames();
  return createMemo(() => {
    framesMoved();
    const id = session();
    if (!id) return [];
    return fixture()?.frames[id] ?? heard.get(id) ?? [];
  });
}

/** A session's newest frame. */
export function useLatestFrame(session: Accessor<string | null>): Accessor<ShownFrame | null> {
  const all = useSessionFrames(session);
  return createMemo(() => all()[all().length - 1] ?? null);
}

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
  const openUrl = () => safeLiveUrl(liveFull()) ?? liveUrl();
  hearRefusal();
  const all = useSessionFrames(sessionId);
  const frame = createMemo(() => all()[all().length - 1] ?? null);
  // The newest frame alone: the strip reads the rest when it opens.
  // Keyed on the session's id alone (a heartbeat never reads again); each view coming up reads the newest fresh.
  createEffect(sessionId, (id) => void (id && hydrateFrames(id, 1, true)));
  // Its strip closed: the tile's own catch-ups and returns read the hub's newest alone (a last frame the line dropped
  // shows); the strip open for it wakes for both.
  const tileWake = createMemo(() => (props.shotsOpen === sessionId() ? null : sessionId()));
  useFramesOnWake(tileWake, 1);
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
  createEffect(
    () => props.thread,
    (_, was) => {
      if (was === undefined) return;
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
  createEffect(sessionId, (_, was) => void (was !== undefined && (endTakeover(), resetDevice())));
  createEffect(active, (on) => void (!on && endTakeover()));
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
  const name = () => kindName(current()?.kind ?? "");
  const label = () => current()?.label?.trim() || "";
  const head = () => (label() ? label() : name());
  // A Run Cloud simulator's live view: its viewer speaks `postMessage`, and the enlarged view carries its sound.
  const device = () => isDevice(current()?.kind ?? "");
  // The shape its screen is framed in, picture and stream alike: said once to the stylesheet (`--lsp-ar`), with how round
  // its corners are for its short side (`--lsp-rr`: a phone's, or a tablet's), so the two never stand apart by an edge.
  const shape = createMemo(() => (device() ? deviceShape(frame(), orientation(), head()) : null));
  const shapeVars = (): Record<string, string> => {
    const r = shape();
    return r ? { "--lsp-ar": r.toFixed(4), "--lsp-rr": Math.min(r, 1 / r) < 0.6 ? "0.14" : "0.04" } : {};
  };
  // An upright device's compact stage stands upright too: the Wide strip's always (as tall as it was, half as wide), the
  // Tile's where the pane has the room.
  const upright = createMemo(() => (shape() ?? 1) < 1 && (form() === "wide" || (form() === "tile" && props.room >= TILE_ROOM_WAITING + TILE_UPRIGHT)));
  // The live view a frame loads: Browser Use's viewer or a Run Cloud simulator's (the stand-in's own pages under a test
  // harness), while the session runs and the page's policy lets that provider's; none else, and the picture stands alone.
  const embedSrc = (opts: EmbedOpts): string | null => {
    if (!active()) return null;
    liveMoved();
    const f = fixture();
    const id = sessionId();
    if (f) return id && !deadFixtureViews.has(id) ? harnessEmbedUrl(f.embedUrls?.[id], opts) : null;
    const whole = liveFull();
    const provider = liveProviderOf(whole);
    // Held to the session's own provider: a simulator frames Run Cloud's viewer alone, a browser Browser Use's.
    if (!provider || provider !== (device() ? "run_cloud" : "browser_use") || framesRefused().has(provider)) return null;
    return liveEmbedUrl(whole, opts);
  };
  const embeddable = () => !!embedSrc({ interactive: false });
  // Computer use's fold, opened (`CuaPreview.tsx`), but its foot: the line alone (16px), or on one row with its actions
  // ("Open live view", "Expand", 44px tall) where there are any, 8px under the picture (the row the fold draws on the same
  // rule); and the switch between two or more live 8px over the picture (`.lsp-sw`, a tap tall).
  const foldH = () =>
    Math.round((Math.max(0, props.pane - 32) * 10) / 16) + 12 + FOLD_SLOT_PAD + (openUrl() || embeddable() ? 52 : 24) + (screens().length > 1 ? switchH({ coarse: props.coarse, phone: props.phone }) : 0);
  // The preview's foot holds a row of actions more than computer use's: counted as a stop that waits is. The fold's
  // own height already counts its row (`foldH`).
  const room = () => fits({ form: form(), room: props.room, stopWaits: form() !== "fold", coarse: props.coarse, foldH: foldH() });
  // Fitted whole where the stage is small: a phone, a Tile, a fold. One viewer at a time: none under the enlarged view.
  const watchSrc = () => (big() ? null : embedSrc({ interactive: false, fit: props.phone || form() === "tile" || form() === "fold" }));
  const bigSrc = () => embedSrc({ interactive: takeover(), fit: props.phone });
  // Computer use holds the slot row: its bar under computer use's preview, on the phone too (never two folds).
  const asBar = () => !!props.underCua || (form() !== "fold" && (minimized() || !room()));
  const drag = useTileDrag(
    () => form() === "tile" && !asBar() && !props.coarse,
    () => tileEl,
  );
  createEffect(sessionId, (_, was) => void (was !== undefined && drag.dock()));
  // Turned on its side, or back: the Tile's own size changes, so it docks rather than run past the pane's foot.
  createEffect(upright, (_, was) => void (was !== undefined && drag.dock()));
  const bigBox = () => fitBand(props.band, slotLeft() === undefined ? undefined : { slotLeft: slotLeft()!, pane: props.pane });
  const line = () => frame()?.label || "";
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
      <span class="cua-pill lsp-failed" role="status" title={current()?.error || undefined} aria-label={current()?.error ? `${FAILED_WORD}: ${current()!.error}` : FAILED_WORD}>
        {FAILED_WORD}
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
  const shotsBtn = () => (
    <button
      type="button"
      class="btn lsp-shots"
      aria-pressed={props.shotsOpen === sessionId() ? "true" : "false"}
      aria-controls={sessionId() ? `ssp-${sessionId()}` : undefined}
      onClick={() => props.onShots(props.shotsOpen === sessionId() ? null : sessionId())}
    >
      <span class="lsp-shots-t">
        Screenshots <span class="num">({count()})</span>
      </span>
    </button>
  );
  const liveLink = () => (
    <Show when={openUrl()}>
      {(u) => (
        <a class="btn lsp-live" href={u()} target="_blank" rel="noopener noreferrer">
          Open live view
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
  const switcher = () => (
    <Show when={screens().length > 1}>
      <div class="lsp-sw" role="radiogroup" aria-label="Live sessions" onKeyDown={onSwitchKey}>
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
              {kindName(s().kind)}
            </button>
          )}
        </For>
      </div>
    </Show>
  );
  // The live view, watched: inert and passed through (a Tile's click still expands, its drag still moves it), over the
  // newest picture, which stands in until the viewer draws and wherever it may not.
  const watchFrame = () => (
    <Show when={watchSrc()} keyed>
      {(src) => (
        <div class="lsp-live-wrap" inert data-device={device() ? "" : undefined} data-streaming={device() && streaming() ? "" : undefined}>
          <iframe ref={(el) => (liveFrame = el)} class="lsp-frame" src={src} title={`${head()} live view`} tabindex="-1" sandbox={LIVE_SANDBOX} referrerpolicy="no-referrer" allow="autoplay" />
        </div>
      )}
    </Show>
  );
  const picture = (cls: string, live?: () => JSX.Element) => (
    <div class={cls} data-device={device() ? "" : undefined} data-orientation={device() ? (orientation() ?? undefined) : undefined} style={shapeVars()}>
      <Show when={frame()} fallback={<span class="cua-none q">No picture yet</span>}>
        {(f) => <img class="cua-img" src={f().src} width={f().width} height={f().height} alt={`${name()} screen`} draggable="false" />}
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
    if (!el?.isConnected || e.source !== el.contentWindow || !untrack(device)) return;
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
  const loaded = createMemo(() => `${big() ? 1 : 0}|${takeover() ? 1 : 0}|${shownSrc() ?? ""}`);
  createEffect(loaded, (_, was) => void (was !== undefined && (setMuted(true), setStreaming(false))));
  // The enlarged view's live view: watched (inert) by default; taken over, the member's own pointer, keys and paste,
  // focused as it comes. A new frame each way (its switches and its permissions are its loading's), never top navigation:
  // switched as Take over is pressed even where its address stays the same (Run Cloud's viewer takes no switches).
  // Focused once a frame (a memo, as `loaded`): a heartbeat never takes the keys back from the composer.
  let bigFrame: HTMLIFrameElement | undefined;
  const driven = createMemo(() => (big() && takeover() ? bigSrc() : null));
  createEffect(driven, (src) => void (src && queueMicrotask(() => bigFrame?.isConnected && bigFrame.focus({ preventScroll: true }))));
  const bigLive = () => (
    <Show when={bigSrc()} keyed>
      {(src) => (
        <>
          {takeover() ? (
            <div class="lsp-live-wrap" data-takeover="" data-device={device() ? "" : undefined} data-streaming={device() && streaming() ? "" : undefined}>
              <iframe ref={(el) => ((bigFrame = el), (liveFrame = el))} class="lsp-frame" src={src} title={`${head()} live view, taken over`} sandbox={LIVE_SANDBOX} referrerpolicy="no-referrer" allow="autoplay; clipboard-read; clipboard-write" />
            </div>
          ) : (
            <div class="lsp-live-wrap" inert data-device={device() ? "" : undefined} data-streaming={device() && streaming() ? "" : undefined}>
              <iframe ref={(el) => (liveFrame = el)} class="lsp-frame" src={src} title={`${head()} live view`} tabindex="-1" sandbox={LIVE_SANDBOX} referrerpolicy="no-referrer" allow="autoplay" />
            </div>
          )}
        </>
      )}
    </Show>
  );
  const takeoverBtn = () => (
    <Show when={embeddable()}>
      <button type="button" class="btn lsp-takeover" aria-pressed={takeover() ? "true" : "false"} onClick={() => setTakeover(!takeover())}>
        Take over
      </button>
    </Show>
  );
  // A simulator's sound (Run Cloud's viewer, the enlarged view alone): off until the member turns it on. One word, its
  // state in `aria-pressed` alone (pressed: sound on), as Take over says its own.
  const soundBtn = () => (
    <Show when={device() && bigSrc()}>
      <button type="button" class="btn lsp-audio" aria-pressed={muted() ? "false" : "true"} onClick={toggleSound}>
        <Ic i={muted() ? "i-speak-off" : "i-speak"} class="ic s" />
        <span>Sound</span>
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
              <button type="button" class="cua-fb" aria-expanded={foldShown() ? "true" : "false"} aria-label={`${head()}. ${foldShown() ? "Hide preview" : "Show preview"}`} onClick={tapFold}>
                <Ic i="i-cloud" class="ic s" />
                <span class="cua-ft">
                  <span class="one">{name()}</span>
                  <Show when={label() && label() !== name()}>
                    <span class="one q">{label()}</span>
                  </Show>
                </span>
              </button>
              {failedEl()}
              {/* The screenshots are always in reach, the fold open or not. */}
              {shotsBtn()}
              {stop()}
            </div>
            <Show when={foldShown()}>
              {switcher()}
              {picture("cua-pic cua-pic-f", watchFrame)}
              <div class="lsp-foot">
                <Show when={line()}>
                  <p class="cua-line one q">{line()}</p>
                </Show>
                <Show when={openUrl() || embeddable()}>
                  <div class="lsp-acts">
                    {liveLink()}
                    <Show when={embeddable()}>
                      <button type="button" class="btn lsp-expand" aria-haspopup="dialog" aria-expanded={big() ? "true" : "false"} onClick={(e) => openBig(e.currentTarget)}>
                        Expand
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
            <div class="cua cua-bar lsp" role="group" aria-label={`${name()} live session`} ref={(el) => (rootEl = el)}>
              <Ic i="i-cloud" class="ic s" />
              <span class="cua-h one">{head()}</span>
              {failedEl()}
              <Show when={minimized() && room() && !props.underCua}>
                <button type="button" class="ib cua-max" aria-label="Show preview" title="Show preview" onClick={() => setMinimized(false)}>
                  <Ic i="i-full" class="ic s" />
                </button>
              </Show>
              {shotsBtn()}
              {stop()}
            </div>
          }
        >
          <div
            class="cua cua-pv lsp"
            data-form={form()}
            role="group"
            aria-label={`${name()} live session`}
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
              {failedEl()}
              <span class="cua-tools">
                <Show when={drag.moved()}>
                  <button type="button" class="ib cua-dock" aria-label="Dock preview" title="Dock preview" onClick={() => drag.dock()}>
                    <Ic i="i-beside" class="ic s" />
                  </button>
                </Show>
                <button type="button" class="ib cua-min" aria-label="Minimize preview" title="Minimize preview" onClick={() => setMinimized(true)}>
                  <Ic i="i-small" class="ic s" />
                </button>
              </span>
            </div>
            {switcher()}
            <div class="lsp-stage">
              <button type="button" class="cua-open" aria-label={`Expand ${name()} screen`} aria-haspopup="dialog" aria-expanded={big() ? "true" : "false"} onClick={(e) => openBig(e.currentTarget)}>
                {picture("cua-pic")}
              </button>
              {watchFrame()}
            </div>
            <div class="cua-ft2">
              <Show when={line()}>
                <span class="cua-line one q" title={line()}>
                  {line()}
                </span>
              </Show>
              <div class="lsp-acts">
                {shotsBtn()}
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
          role="dialog"
          aria-modal="false"
          aria-label={`${name()} screen`}
          ref={(el) => (bigEl = el)}
          style={bigBox() ? { left: `${bigBox()!.left}px`, width: `${bigBox()!.width}px`, height: `${bigBox()!.height}px` } : undefined}
        >
          <div class="cua-hd">
            <span class="cua-h one" title={head()}>
              {head()}
            </span>
            {failedEl()}
            <span class="cua-tools">
              {soundBtn()}
              {takeoverBtn()}
              {liveLink()}
              {stop()}
              <button type="button" class="ib cua-big-x" aria-label="Close expanded view" title="Close expanded view" onClick={() => closeBig()}>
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
