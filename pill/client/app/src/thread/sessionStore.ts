// The metered sessions' store (NI-P4): the hub's `integration_session` rows, the frames heard since a thread opened (in
// memory only, the newest 40 a session, never on the device's disk), the live views' addresses and the stops on their
// way. No screen here: the chrome's pill (`shell/SessionChromePill.tsx`) reads it from the start, and the preview
// (`LiveSessionPreview.tsx`) comes with the thread. A test harness can put in a stand-in (`__pill.sessions`,
// `demo/sessionFixtures.ts`), never a shipped build.

import { createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import { caughtUps, link, onIntegrationLiveUrl, onIntegrationPip, readIntegrationSession, status, stopIntegrationSession, takeOverIntegrationSession, the, useRowsLoaded } from "../sync";
import { hasFeature } from "../features";
// Asks for the window's keys as the page loads, ahead of the app's own listeners.
import "./machineKeys";
import { isForeground, onForegroundEvent } from "../platform/foreground";
import { toast } from "../kit/Toast";
import { STRIP_MOST, calmAfterPip, type Calm, capFrames, addGap, embedParams, freshRead, gapCovered, nextRefresh, refusedProvider, runCloudEmbedParams, shortGap, gapLimit, gapReadWait, goneIds, hasSeqGap, inReturn, isSandboxScreen, lacksLiveView, liveRetryWait, staleEarly, EARLY_LIVE_MS, nextGapPace, nextLiveUrl, pageSignal, tailGap, readPlan, wakePlan, liveSessions, mergeFrames, nextPip, nextTick, pendingIds, safeLiveUrl, shownFrame } from "./liveSession";
import type { AwayState, EmbedOpts, FreshRead, Gap, GapPace, LiveProvider, PageSignal, PipFrame, RefreshTally, SessionRow, ShownFrame } from "./liveSession";
import type { VncSocket } from "./vnc/line";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/threadBoot";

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
  /** A stand-in for a cloud sandbox's screen by VNC (`demo/fakeScreen.ts`), by session: each call opens it anew. */
  screens?: Record<string, () => VncSocket>;
  /** What the stand-in answers a take over and a hand back with: done, refused, or taken with the row never moving. */
  takes?: Partial<Record<"human" | "agent", "yes" | "refused" | "silent">>;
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
 * browser's (`/__demo/live-browser`, Browser Use's switches), a Run Cloud simulator's (`/__demo/live-device`,
 * `embed=1` alone) or a cloud sandbox's (`/__demo/live-desktop`; `drive=1` stands for the address that takes input).
 */
const HARNESS_EMBED_PATH = "/__demo/live-browser";
const HARNESS_DEVICE_PATH = "/__demo/live-device";
const HARNESS_DESKTOP_PATH = "/__demo/live-desktop";
export function harnessEmbedUrl(raw: string | undefined, opts: EmbedOpts): string | null {
  if (!raw || typeof location === "undefined") return null;
  try {
    const u = new URL(raw, location.href);
    if (u.origin !== location.origin) return null;
    if (u.pathname === HARNESS_EMBED_PATH) return embedParams(u, opts);
    if (u.pathname === HARNESS_DEVICE_PATH) return runCloudEmbedParams(u);
    if (u.pathname === HARNESS_DESKTOP_PATH) {
      if (opts.interactive) u.searchParams.set("drive", "1");
      return u.href;
    }
    return null;
  } catch {
    return null;
  }
}

/** The sessions' rows, the hub's or the stand-in's. */
export function useSessionRows(): Accessor<SessionRow[]> {
  // From the app's start (the chrome's pill reads the rows), and again on an engine started anew: a live view comes once,
  // as its session starts, often before anything draws the session.
  hearFrames();
  createEffect(link, () => hearFrames());
  const { rows, loaded } = useRowsLoaded("integration_session", () => ({ kind: "integration_session" }));
  // A cloud sandbox's screen only where the hub offers them: from one that does not, its row says nothing here.
  const offered = createMemo(() => hasFeature("sandbox_screens"));
  const all = createMemo(() => fixture()?.rows ?? (offered() ? (rows() as unknown as SessionRow[]) : (rows() as unknown as SessionRow[]).filter((r) => !isSandboxScreen(r.kind))));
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

const couldNot = (kind: string) => toast(kind === "vault_unlock" ? t("threadBoot.note.live.vaultNotLocked") : t("threadBoot.note.live.sessionNotStopped"));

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

/**
 * Takes a cloud sandbox's screen over (`human`), or hands it back to its agent: whether the hub took it. The row says who
 * drives it then, up to a few seconds on, while the hub lets the agent's last input end.
 */
export async function giveScreen(session: string, to: "human" | "agent"): Promise<boolean> {
  const f = untrack(fixture);
  if (f) {
    f.sent.push(["integration_session.takeover", { session_id: session, mode: to }]);
    const answers = f.takes?.[to] ?? "yes";
    if (answers === "yes") setFixture((was) => (was ? { ...was, rows: was.rows.map((r) => (r.id === session ? { ...r, controller: to, agent_paused: to === "human" } : r)) } : was));
    return answers !== "refused";
  }
  try {
    return (await takeOverIntegrationSession(session, to).answer).ok;
  } catch {
    return false;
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
/** Of those, the ones heard before a row named their session, and when: let go if none does (`staleEarly`). */
const early = new Map<string, number>();
let earlySweep: ReturnType<typeof setTimeout> | undefined;
export const [liveMoved, setLiveMoved] = createSignal(0, { ownedWrite: true });
/** The stand-in's live views a session said ended (`ios-simulator:session-ended`): framed no more. */
export const deadFixtureViews = new Set<string>();
/** The asks for a fresh viewer by session (`ios-simulator:auth-error`), paced (`nextRefresh`). */
export const refreshed = new Map<string, RefreshTally>();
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

/** Lets go of the live views no row came for, and looks again when the next one is due. */
function sweepEarly(): void {
  clearTimeout(earlySweep);
  earlySweep = undefined;
  const now = Date.now();
  for (const id of staleEarly(early, now)) {
    early.delete(id);
    if (liveUrls.delete(id)) setLiveMoved((n) => n + 1);
  }
  const oldest = early.values().next().value;
  if (oldest !== undefined) earlySweep = setTimeout(sweepEarly, Math.max(0, oldest + EARLY_LIVE_MS - now));
}

function keepLiveUrl(session: string, seq: unknown, url: unknown, read = false): void {
  // A read that answers once its session is gone never brings it back. One the line brings may come before the row does.
  const unnamed = !named.has(session);
  if (read && namedLoaded && unnamed) return;
  // A read is what the hub holds now: it wins over a newer number heard before a restart of the hub's.
  // The very address its viewer said is over is never taken again; a new one is, and ends that.
  if (typeof url === "string" && deadUrls.get(session) === url) return;
  const next = nextLiveUrl(liveUrls.get(session), seq, url, read);
  if (!next || !safeLiveUrl(next.url)) return;
  deadUrls.delete(session);
  liveUrls.set(session, next);
  setLiveMoved((n) => n + 1);
  if (!unnamed) return;
  // The newest last.
  early.delete(session);
  early.set(session, Date.now());
  sweepEarly();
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
export const [framesRefused, setFramesRefused] = createSignal<ReadonlySet<LiveProvider>>(new Set(), { ownedWrite: true });
let refusalHeard = false;
export function hearRefusal(): void {
  if (refusalHeard || typeof document === "undefined") return;
  refusalHeard = true;
  document.addEventListener("securitypolicyviolation", (e) => {
    const refused = refusedProvider(e);
    if (refused && !untrack(framesRefused).has(refused)) setFramesRefused((was) => new Set([...was, refused]));
  });
}

function forgetGone(ids: readonly string[], loaded: boolean): void {
  // A live view heard before its session's row: the session's own from here, let go with it.
  for (const id of ids) early.delete(id);
  if (!loaded) {
    // Not all of them yet (a catch-up on its way): none is gone, but one drawn already is named, so what is read or
    // heard of it is kept.
    for (const id of ids) named.add(id);
    return;
  }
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
 * Hears the page and the app go and come back (`PageSignal`), until its owner goes. The app's word that it was put away is
 * a hide too, and a glance is its `resumed`: nothing is read for one with no hide seen before it (`pageSignal`).
 */
function onPageSignal(on: (signal: PageSignal) => void): void {
  if (typeof document === "undefined") return;
  onCleanup(onForegroundEvent((e) => on(e.kind === "background" ? "hidden" : e.kind === "glance" ? "resumed" : e.by)));
}

/**
 * Reads a session's frames again (`fresh`) for what the line missed. The strip's 40: at each catch-up after the first
 * this view saw (`caughtUps`: the line opened again and is ready; one while the app is in the back (`isForeground`), a
 * native shell's `pillsyncwake`, is owed to its return, whether the page or the app says it first), as the page is
 * restored from the back-forward cache, and as the page or the app comes back after it was away for a while
 * (`pageSignal`) to a strip not read in full. A gap's hole alone (`gapLimit`): as a live frame comes past it while the
 * app is in front (paced, `nextGapPace`: a slow line never spends itself re-reading; a gap the return's own drain
 * shows, within `RETURN_JOIN_MS`, once at once), and as the page is shown again or the app comes back with one open. A
 * return to a strip read in full reads the hub's newest frame alone first (a burst's tail the hub dropped shows no gap
 * by itself), then any hole at once. Nothing reads while the line is not caught up (its catch-up reads); the strip's 40
 * a moment after a read of as many on the same line reads nothing (`wakePlan`); a read already on its way is joined
 * (`readPlan`), never doubled; the engine started anew is heard again first. A preview tile's own (`limit` 1, its strip
 * closed): its catch-ups and returns read the hub's newest alone (a last frame the line dropped shows), never a gap's
 * hole, and never move the gaps' pace (the strip's alone).
 * `lacking`: the session has no live view and should (`useLiveViewRetry`): no read a moment before answers a wake then.
 */
export function useFramesOnWake(session: Accessor<string | null>, limit = STRIP_MOST, lacking?: Accessor<boolean>): void {
  let gone = false;
  /** The strip's 40: it reads gaps' holes. A tile's newest alone reads none (the strip reads its 40 as it opens). */
  const strip = limit >= STRIP_MOST;
  onCleanup(() => void (gone = true));
  const lastRead = (id: string) => (lacking && untrack(lacking) ? undefined : readAt.get(id));
  const again = (caughtUp: boolean) => {
    const id = untrack(session);
    if (!id || wakePlan(caughtUp, lastRead(id), limit, untrack(link), Date.now()) !== "read") return;
    hearFrames();
    void hydrateFrames(id, limit, true);
  };
  /** A catch-up heard while the app was in the back (`isForeground`): its read is owed to the return. */
  let owed = false;
  /** When the last return (`back`) was: a gap shown within `RETURN_JOIN_MS` of it skips its pace once (`fill`, `inReturn`). */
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
    const plan = wakePlan(lineCaughtUp(), lastRead(id), 1, untrack(link), Date.now());
    if (plan === "wait") return;
    if (plan === "skip") return fill(false);
    hearFrames();
    probing = id;
    void hydrateFrames(id, 1, true).then(() => {
      if (probing === id) probing = null;
      if (!gone && untrack(session) === id) fill(false);
    });
  };
  createEffect(caughtUps, (_, was) => {
    if (was === undefined) return;
    // A native shell's wake in the back (`pillsyncwake`) or a hidden tab's redial: read once the app is in front. With
    // the app's resume said and the web view's `shown` late, it is already.
    // With no session to read for (a tile whose strip is open), nothing is owed: the strip reads its own.
    if (!isForeground()) return void (untrack(session) && (owed = true));
    owed = false;
    again(true);
  });
  // A gap heard while the app is in front (a line that dropped frames, a web view's drain after a sleep): its hole, paced.
  createEffect(gapsMoved, () => void (isForeground() && fill(true)));
  if (typeof document === "undefined") return;
  let away: AwayState = { hiddenAt: isForeground() ? null : Date.now() };
  const on = (signal: PageSignal) => {
    const now = Date.now();
    const next = pageSignal(away, signal, now);
    away = next.state;
    // Put away again: the return's window closes (a gap shown after a glance keeps to its pace).
    if (signal === "hidden") returnAt = null;
    if (next.back) {
      returnAt = now;
      joined = false;
    }
    const id = untrack(session);
    // None to read for now: what was owed goes with it, never read later for a session that comes back.
    if (!id) return void (owed = false);
    // A catch-up heard in the back: its read, now the app is in front, as it or its page says (once the line is caught up).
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
  onPageSignal(on);
}

/**
 * Reads a session again while it runs with no live view here (`lacksLiveView`): its first read failed on a slow line, or
 * came before the hub had the view. `LIVE_RETRY_MS` apart, each wait from the last read's end, then no more; begun anew
 * at each catch-up, and over as the view comes, the session ends or another is shown, or the preview goes. Never in the
 * back: a hide ends the waits, a catch-up heard there begins none, and the page or the app coming back begins them anew,
 * after the wake's own read (`useFramesOnWake`). Whether the view is lacking now.
 */
export function useLiveViewRetry(session: Accessor<SessionRow | null>): Accessor<boolean> {
  const lacking = createMemo(() => {
    liveMoved();
    const s = session();
    return !fixture() && lacksLiveView(s, !!s && liveUrls.has(s.id), !!s && deadUrls.has(s.id));
  });
  // Keyed on the session and the line's catch-up alone: a heartbeat of its row never starts the waits anew.
  const key = createMemo(() => (lacking() ? `${caughtUps()}|${session()!.id}` : null));
  let run = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    run++;
    clearTimeout(timer);
  };
  /** Whether the waits may run: from the page or the app coming to the front to its next hide. */
  let front = isForeground();
  /** The session lacking its view now, if any. */
  let id: string | null = null;
  const begin = () => {
    stop();
    if (id === null || !front) return;
    const of = id;
    const mine = run;
    const arm = (tries: number) => {
      const wait = liveRetryWait(tries);
      if (mine !== run || wait === null) return;
      timer = setTimeout(() => {
        // The line down, or catching up: its catch-up reads, and begins the waits anew.
        if (!lineCaughtUp()) return;
        hearFrames();
        void hydrateFrames(of, 1, true).then(() => arm(tries + 1));
      }, wait);
    };
    // After the read the preview or the wake makes at this same moment. A task of its own, not a microtask: a browser
    // runs those between two listeners of one event, before the wake's has asked for its read.
    timer = setTimeout(() => void Promise.resolve(reading.get(of)?.run).then(() => arm(0)), 0);
  };
  createEffect(key, (k) => {
    id = k === null ? null : k.slice(k.indexOf("|") + 1);
    begin();
  });
  onPageSignal((signal) => {
    if (signal === "hidden") {
      front = false;
      return stop();
    }
    // Two signals of one return begin them once.
    if (front) return;
    front = true;
    begin();
  });
  onCleanup(stop);
  return lacking;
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
