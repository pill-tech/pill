import { createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hasFeature } from "../features";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { lineDown, neverWent, status, useRow, useRowsLoaded } from "../sync";
import { useModel } from "../model";
import { act, live, updateFields } from "../fleet/data";
import { prefsOf } from "../settings/notificationsModel";
import { plainVersion } from "../fleet/words";
import { go, phone, place, settingsAt } from "../route";
import { phase as dictation } from "../dictation/record";
import { dismissToast, isToastOpen, toast } from "../kit/Toast";
import { MODAL, stampReload } from "./whatsNewState";
import { releaseNotes } from "./releaseNotes";
import { dockSettled } from "./dockOn";
import { announce } from "./Announcer";
import { unsaved } from "./unsaved";
import { isTypingActive } from "./typing";
import { MIN_AWAY_MS, RESUME_MS, answers, autoReloadHold, freshReload, markAutoReload, ownHealthz, probeHub } from "./freshReload";
import type { ChunkOfferReason, Hold, Probe } from "./freshReload";
import { screensComeWithApp } from "../platform";
import { str } from "../ui";
import { readUpdater, restartRefused, underWay, updaterApi } from "./desktopUpdater";
import type { UpdaterApi, UpdaterState } from "./desktopUpdater";
import { countsDown, pendingRestart, readStanding, remoteRefusal, restartWaits, inHand as standingInHand, standingOf } from "./desktopStanding";
import type { DesktopStanding } from "./desktopStanding";
import { appImage, restartSoon } from "./appImage";
import { appImageMoving } from "./appImageMoving";
import { hubIsThisComputer } from "./link";
import { desktopMode } from "./workspace";

// ------------------------------------------------------------------ the desktop app's own update

/** Where the desktop app's own update stands, as its shell last said; null anywhere else. */
const [desktop, setDesktop] = createSignal<UpdaterState | null>(null, { ownedWrite: true });
export const desktopUpdate = (): UpdaterState | null => desktop();
let shell: UpdaterApi | null = null;
/** How many times the shell has said where it stands: an answer older than its last word is no news. */
let told = 0;

/** Follows the shell's updater from here on, once per page. Null where there is none: the web, a phone, an older shell. */
export function followUpdater(): UpdaterApi | null {
  if (shell) return shell;
  shell = updaterApi();
  if (!shell) return null;
  shell.onState((s) => {
    told++;
    const said = readUpdater(s);
    if (said) setDesktop(() => said);
  });
  void askUpdater((u) => u.getState());
  return shell;
}

/** Why the shell refused what it was last asked, in its own code; null when it did not. */
let refused: string | null = null;
export const updaterRefused = (): string | null => refused;

/** Asks the shell something: the state it answers with, or null when it refused (`updaterRefused`). */
export async function askUpdater(ask: (u: UpdaterApi) => Promise<UpdaterState>): Promise<UpdaterState | null> {
  if (!shell) return null;
  const at = told;
  refused = null;
  try {
    const said = readUpdater(await ask(shell));
    if (said && at === told) setDesktop(() => said);
    return said;
  } catch (e) {
    refused = typeof e === "string" ? e : "";
    return null;
  }
}

/** The version whose download the person began: one that fails once they have left Updates is said. */
let began: string | null = null;
export function takeDesktopUpdate(): Promise<UpdaterState | null> {
  began = desktop()?.version ?? null;
  stopped = null;
  return askUpdater((u) => u.download({ autoRestart: true }));
}

/** The version whose download the person stopped: Auto-update does not begin it again by itself. */
let stopped: string | null = null;
export function cancelDesktopUpdate(): Promise<UpdaterState | null> {
  stopped = desktop()?.version ?? null;
  return askUpdater((u) => u.cancel());
}

/**
 * Where the update of the desktop app that runs this hub stands, by the workspace's row `ws`: from its own shell in the
 * app itself, from the hub on any other screen of it (`desktopStanding.ts`). None from a hub that says nothing of it.
 */
export const desktopStanding = (ws: Row | undefined): DesktopStanding | null =>
  standingOf(desktop(), desktopMode() === "local", hasFeature("desktop_update_control") ? readStanding(updateFields(ws).desktop) : null);

/** Whether `me`, the member's own row, may restart it from here: in the app itself anyone at it, elsewhere the owner alone. */
export const mayRestart = (s: DesktopStanding | null, me: Row | null | undefined): boolean => !!s?.canRestart && maySteer(s, me);
/** Whether `me` may take its update from here, or call off the restart it counts down to. */
export const maySteer = (s: DesktopStanding | null, me: Row | null | undefined): boolean => !!s && (s.at === "here" || (me?.role === "owner" && !me.revoked));

/** The restart asked for and not decided yet, of each app: this window's own, and that of the hub it is a screen of. */
const restartingApp: Partial<Record<DesktopStanding["at"], Promise<boolean>>> = {};
/**
 * Restarts it into its update: whether it goes. What refused it is said, once: pressed again while the build is still
 * being checked, it is the same press.
 */
export function restartDesktop(at: DesktopStanding["at"]): Promise<boolean> {
  return (restartingApp[at] ??= restartOnce(at).finally(() => delete restartingApp[at]));
}

async function restartOnce(at: DesktopStanding["at"]): Promise<boolean> {
  if (at === "here") {
    const d = await askUpdater((u) => u.restartToUpdate());
    if (!d) toast({ text: restartRefused(updaterRefused()), tone: "fault" });
    return d?.phase === "restarting";
  }
  const out = await act("fleet.desktop_restart");
  // The line gone once it was asked may be the restart itself, and the app says that it updates (`Updating.tsx`). One
  // that never went is none.
  if (out.ok || status()?.updating || (lineDown(out.reason) && !neverWent(out.reason))) return true;
  toast({ text: remoteRefusal(out.reason), tone: "fault" });
  return false;
}

/** Updates it from another screen: it downloads, then restarts by itself. Whether it began; what refused it is said. */
export async function updateDesktopThere(): Promise<boolean> {
  const out = await act("fleet.desktop_update");
  if (!out.ok) toast({ text: remoteRefusal(out.reason), tone: "fault" });
  return out.ok;
}

/** Calls off the restart it counts down to: whether that went. The update stays ready; its toast is not put up for it here. */
export async function cancelDesktopRestart(s: DesktopStanding): Promise<boolean> {
  const was = putOff();
  setPutOff(`${s.at} ${s.state.version}`);
  if (await calledOff(s.at)) return true;
  setPutOff(was);
  toast({ text: t("shell.update.restartNotCancelled"), tone: "fault" });
  return false;
}

async function calledOff(at: DesktopStanding["at"]): Promise<boolean> {
  if (at === "hub") return (await act("fleet.desktop_cancel_restart")).ok;
  const d = await askUpdater((u) => u.cancelRestart?.() ?? u.getState());
  // Restarting, it counts down no more either: too late.
  return !!d && d.restart_at === null && d.phase !== "restarting";
}

/** "Restart" pressed away from Updates while threads run: Updates asks first, once it is open, and restarts whose it was. */
const [restartAsked, setRestartAsked] = createSignal<false | DesktopStanding["at"]>(false, { ownedWrite: true });
export { restartAsked, setRestartAsked };

/** "Restart", pressed on the toast or in Health: at once where no thread would be stopped, else Updates asks first. */
export async function pressRestart(at: DesktopStanding["at"], running: { loaded: () => boolean; rows: () => readonly unknown[] }): Promise<void> {
  if (!running.loaded() || running.rows().length > 0) {
    setRestartAsked(at);
    return go(settingsAt("updates"));
  }
  // It did not go: Updates says why.
  if (!(await restartDesktop(at))) go(settingsAt("updates"));
}

/** How long the hub has to begin the restart Auto-update asks for, before the update is said to wait for one. */
const COUNT_SOON_MS = 1_500;
/** The staged update the person put off (`stagedKey`): its toast stays away until a newer one is staged. */
const [putOff, setPutOff] = createSignal<string | null>(null, { ownedWrite: true });
/** The staged update whose "View update" was pressed, as it stood: said again once it can be put in. */
const [viewedStaged, setViewedStaged] = createSignal<string | null>(null, { ownedWrite: true });
/**
 * The desktop app's own newer version, on another device's hub, that the person waved away: apart from that hub's offer
 * (`waved`), which may be of the same version and go before this does.
 */
const [ownWaved, setOwnWaved] = createSignal<string | null>(null, { ownedWrite: true });

/** The update the person waved away: it stays away until a newer one comes. */
const [dismissed, setDismissed] = createSignal<string | null>(null, { ownedWrite: true });
/** An update's toast is up: Home's card for the AppImage waits for it to go (`AppImagePrompt.tsx`). */
const [updateCardUp, setUpdateCardUp] = createSignal(false, { ownedWrite: true });
export { updateCardUp };

/** An update put up by hand, for the tests and the layout lint (`__pill.showUpdate`). */
const [shown, setShown] = createSignal<string | null>(null, { ownedWrite: true });
/** The release the hub found that the person waved away: it stays away until a newer one is found. */
const [waved, setWaved] = createSignal<string | null>(null, { ownedWrite: true });
/** The release whose "View update" was pressed: seen, never waved away. It stays away until the offer goes or changes. */
const [viewed, setViewed] = createSignal<string | null>(null, { ownedWrite: true });

/**
 * A chunk this page asked for did not come (a newer build on a static host, a hub that stopped), and reloading by itself
 * would have lost something or landed nowhere (`main.tsx`): the reload offered. A failure after one waved away is a new
 * offer; while one stands, more of them (a hub down fails every screen fetched ahead) change nothing. Never in place of
 * the hub's own update, which comes first. One made only because nothing answered goes by itself once the line, seen
 * closed, is open again (`UpdateBanner`): the page is connected, and its screens are asked for again as they open.
 */
const [stale, setStale] = createSignal<string | null>(null, { ownedWrite: true });
let staleCount = 0;
/** Why the offer standing was made, and whether the line has been closed since (or was as it was made). */
let staleFor: ChunkOfferReason = "held";
let sawClosed = false;

export function showUpdate(version: string | null): void {
  setShown(version);
}

/** When the page last came back to the front, idle (`watchResume`); 0 before. */
let resumedAt = 0;
/** When the page last went to the back; 0 while it is in front. */
let hiddenAt = 0;
/** The least time away that counts as coming back idle: `MIN_AWAY_MS`, lowered by the tests (`__pill.update.minAway`). */
let minAway = MIN_AWAY_MS;
export function setMinAway(ms: number): void {
  minAway = ms;
}
/** The page's own address is being asked (`reloadIfIdle`): one ask at a time. */
let probing = false;
/** Versions the page's own address said it does not serve: never reloaded into by itself from this page. */
const otherApp = new Set<string>();

const tabStore = (): Storage | null => {
  try {
    return typeof sessionStorage === "undefined" ? null : sessionStorage;
  } catch {
    return null;
  }
};

const shownNow = (el: Element): boolean => (el instanceof HTMLElement ? (el.checkVisibility?.() ?? el.getClientRects().length > 0) : true);

/**
 * Why the page may not reload by itself into `target` now, or null (`autoReloadHold`), read from the page: unsaved
 * words and holds, a recording, a window open, the line and its commands; and, with `focus`, a field with the focus.
 * `guard: false` leaves the tab's loop guard out (the hub's own update, `Updating.tsx`). `network: false` asks for the
 * line alone, for what needs no network: a page whose hub is on this computer (`hubIsThisComputer`) never does, and
 * WebKitGTK says "offline" of such a computer while its hub answers.
 */
export function holdNow(target: string, { guard, focus, network = !hubIsThisComputer() }: { guard: boolean; focus: boolean; network?: boolean }): Hold | null {
  const s = status();
  return autoReloadHold(
    {
      target,
      now: Date.now(),
      loadedAt: typeof performance === "undefined" ? 0 : performance.timeOrigin,
      unsaved: unsaved(),
      recording: dictation() !== "idle",
      modal: [...document.querySelectorAll(MODAL)].some(shownNow),
      editing: focus && isTypingActive(document),
      waiting: s?.waiting ?? 0,
      reachable: s?.line === "open" && !(network && navigator.onLine === false),
    },
    tabStore(),
    { guard },
  );
}

const inFront = (): boolean => typeof document !== "undefined" && document.visibilityState !== "hidden";

/**
 * The hub serves a newer app than this page, met as the page comes back to the front idle: reloads into it when
 * nothing would be lost or interrupted and the guard allows (`holdNow`), once the page's own address answers with that
 * app (`probeHub`: the status the page holds may be from before it slept), the holds read again after the wait; and
 * says whether it does. Otherwise nothing: "Update ready" is up already and waits for the person.
 */
export async function reloadIfIdle(): Promise<boolean> {
  // The iOS / Android app's screens are bundled with the app (the desktop app's too, connected to another device): its
  // own address (`capacitor://localhost`) serves no hub,
  // and a reload loads the same bundle again. A newer app comes with an app update, never a reload.
  if (screensComeWithApp()) return false;
  const target = status()?.updateAvailable;
  if (!target || !inFront() || probing || otherApp.has(target)) return false;
  if (holdNow(target, { guard: true, focus: true })) return false;
  probing = true;
  const probe: Probe = await probeHub(ownHealthz(), target).finally(() => (probing = false));
  if (probe === "other-app") otherApp.add(target);
  if (probe !== "ok" || status()?.updateAvailable !== target || !inFront()) return false;
  if (holdNow(target, { guard: true, focus: true })) return false;
  if (!markAutoReload(target, Date.now(), tabStore())) return false;
  stampReload();
  void freshReload();
  return true;
}

/**
 * Watches for the page coming back to the front idle: a tab shown again after at least `minAway` at the back (a quick
 * return is the person mid-task: a picker, a code to copy), or a page restored from the back-forward cache (an iOS
 * home-screen app brought back). The update is taken then if the hub already said it; if the line is still coming
 * back, `UpdateBanner` takes it when the welcome comes, within `RESUME_MS`.
 */
export function watchResume(): void {
  if (typeof document === "undefined") return;
  const resumed = () => {
    resumedAt = Date.now();
    void reloadIfIdle();
  };
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") {
      hiddenAt ||= Date.now();
      return;
    }
    const away = hiddenAt ? Date.now() - hiddenAt : 0;
    hiddenAt = 0;
    if (away >= minAway) resumed();
  });
  window.addEventListener("pageshow", (e) => e.persisted && resumed());
}

export function offerChunkReload(reason: ChunkOfferReason = "held"): void {
  if (stale() !== null && stale() !== dismissed()) {
    // One that would lose something keeps the offer up, whatever the line does; never the other way.
    if (reason === "held") staleFor = "held";
    return;
  }
  staleFor = reason;
  sawClosed = status()?.line !== "open";
  setStale(`chunk-${++staleCount}`);
}

/** "Update ready"'s Reload is asking the page's own address, or on its way: one press at a time. */
let reloading = false;
/** "Update ready"'s Reload: once the page's own address answers, whichever app it serves; else the page and the offer stay. */
async function reloadAsked(): Promise<void> {
  if (reloading) return;
  reloading = true;
  try {
    if (!(await answers())) return;
    // A hub serving a newer app: the page that comes back knows which version it updated from (What's New).
    // A chunk-only reload (a static host's new build) is no update of the hub's.
    if (status()?.updateAvailable) stampReload();
    await freshReload();
  } finally {
    reloading = false;
  }
}

/** A release found, as its toast and the announcer say it: "0.3.0 is available". */
const availableText = (version: string): string => (plainVersion(version) ? t("shell.update.available", { version: plainVersion(version) }) : t("shell.update.anAvailable"));

/** The desktop app's own update staged, as its toast and the announcer say it. */
const installText = (version: string): string => t("shell.update.versionReady", { version: plainVersion(version) });

/** The desktop app's update that did not go, said once: its swap failed, or a download begun by the person did. */
export const FAILED_TOAST = "app-update-failed";

/** The update's card in the kit's stack: "Update ready", "0.3.0 ready" and "0.3.0 is available" change it in place. */
export const UPDATE_TOAST = "app-update";

/**
 * The hub came back serving a newer app. Offered, never forced: a reload
 * waits for the person, and the composer's draft, kept on the device, outlives it (`drafts.ts`). (Met as the page
 * comes back to the front with nothing to lose, the page takes it by itself: `reloadIfIdle`.)
 * Short of that, a newer release the hub found and verified, not yet rolled
 * out: "0.3.0 is available", the release's headline under it, whose "View update" opens `#/settings/updates`
 * (UNIFIED_SPEC 7.1, 7.12). "Update ready" says the version it reloads into under it (a chunk-only reload names none).
 * The release found is said only while the member's In-app alerts for updates are on (Settings, Notifications);
 * "Update ready" always is: the page runs behind its hub until it reloads.
 * Between the two, in the desktop app: its own update is staged, "0.3.0 ready", whose "Restart" puts it in
 * (Updates asks first while threads run on this computer). It follows the same In-app alerts, and stays until it is
 * pressed or put off: waved away, it is still said in Settings, Places and Health. Every other screen of the hub that
 * app runs says the same of it, from the hub, and its owner restarts it from there; where it cannot be put in now, or
 * by them, the button is "View update". One that failed is said too, whatever the alerts: "0.3.0 not installed", "0.3.0 not downloaded".
 * Connected to another device's hub, the app follows its own track and settings, never that hub's: its newer version is
 * offered as a release found is, whatever that hub runs.
 * Each offer is said once by the app's announcer as it appears; the toast holds no live region (`silent`).
 *
 * Where it stands: a toast in the app's one stack, top right (the phone's top), that stays until it is pressed or
 * dismissed (`kit/Toast.tsx`). On the phone with the dock away (a thread, an open ask, while words are typed) a release
 * that only waits says nothing; "Update ready", which the app must reload for, always shows. Over Settings' Updates and
 * its pages the release found is not drawn: they say it themselves, and the toast would lie over the very facts it leads
 * to. Left without pressing it, it is drawn again. Draws nothing of its own.
 */
export function UpdateBanner(): JSX.Element {
  const m = useModel();
  // Just back to the front, the line dials again and the hub's welcome says it serves another app: taken as on coming
  // back (`reloadIfIdle`). A welcome met with the page in front all along only offers it.
  createEffect(
    () => {
      const s = status();
      return s ? `${s.line} ${s.updateAvailable ?? ""} ${s.waiting}` : "";
    },
    (now) => {
      if (now && resumedAt && Date.now() - resumedAt < RESUME_MS) void reloadIfIdle();
    },
  );
  // A chunk's offer made only because nothing answered: gone once the line that closed is open again.
  createEffect(
    () => ({ chunk: stale(), open: status()?.line === "open" }),
    ({ chunk, open }) => {
      if (chunk === null || staleFor !== "unreachable") return;
      if (!open) sawClosed = true;
      else if (sawClosed) setStale(null);
    },
  );
  // Never "Update ready" in the iOS / Android app: a reload loads the same bundled screens again (`reloadIfIdle`).
  const ready = () => (screensComeWithApp() ? null : (shown() ?? status()?.updateAvailable ?? stale()));
  const visible = () => {
    const v = ready();
    return v !== null && v !== dismissed();
  };
  // The member's In-app alerts for updates, on unless turned off. Until the row has come, not known: nothing is said
  // yet, rather than put up for a moment and taken away.
  const me = useRow("member", () => status()?.member ?? null);
  const alerts = () => !hasFeature("update_controls_v2") || (me() !== undefined && prefsOf(me()).updatesInApp);
  // A release found, and no rollout of it under way: the fleet's update, offered once per version.
  const found = () => (alerts() ? (foundByHub() ?? foundByApp()) : null);
  const foundByHub = () => {
    const f = updateFields(m.workspace());
    const v = f.available?.version ?? null;
    if (!v || v === waved() || v === viewed()) return null;
    if (live(f.rollout) && f.rollout.target_version === v) return null;
    // The desktop app has it in hand: its own toast says when it is ready. So it does of any it has in hand, on every
    // screen of its hub: what is only available is never said over what is on its way in.
    if (inHand(v) || standingInHand(desktopStanding(m.workspace()))) return null;
    return v;
  };
  const offeredByHub = () => updateFields(m.workspace()).available?.version ?? null;
  // Another device's hub says nothing of this app: its shell does. One version is said once, the hub's offer first.
  const foundByApp = () => {
    const v = desktop()?.phase === "available" && !local() ? desktop()!.version : null;
    return v && plainVersion(v) !== plainVersion(offeredByHub()) && v !== ownWaved() && v !== viewed() ? v : null;
  };
  // ---------------------------------------------------------- the desktop app's own update
  const updater = followUpdater();
  /** The hub is this app's own: its workspace's track and settings are the app's too. */
  const local = () => desktopMode() === "local";
  const track = () => (str(m.workspace()?.release_channel) === "redpill" ? "redpill" : "stable");
  /**
   * Auto-update, or downloads ahead of it, takes what the shell found: in the background, and nothing restarts for it.
   * Whether Auto-update may restart into it is the hub's to say once it is ready (`crates/hub/src/desktop_control.rs`).
   */
  const takes = (d: UpdaterState): boolean => {
    const f = updateFields(m.workspace());
    // Not while the app's file is being moved into Applications: taken once that is done.
    return local() && !appImageMoving(appImage()) && !restartSoon() && d.phase === "available" && d.install_mode === "self_update" && d.channel === (d.channel_pinned ? d.channel : track()) && d.version !== stopped && (f.autoUpdate !== "off" || f.autoDownload);
  };
  /** What did not go of the app's own update, where a toast says so: its swap, or a download the person began. */
  const failed = (): "" | "install" | "download" => {
    const d = desktop();
    if (d?.phase !== "error" || !d.version) return "";
    return d.error_code === "swap_failed" ? "install" : d.version === began ? "download" : "";
  };
  /**
   * The desktop app downloads this version, holds it staged, or is about to: only where the hub is its own. One that
   * did not go is in its hand too: "is available" would stand over the toast that says so.
   */
  const inHand = (v: string): boolean => {
    const d = desktop();
    return !!d && local() && plainVersion(d.version) === plainVersion(v) && (underWay(d) || d.phase === "ready" || takes(d) || !!failed());
  };
  if (updater) {
    // The app follows the workspace's track, unless its environment names one: looked at there as soon as it differs.
    let moved = "";
    createEffect(
      () => {
        const d = desktop();
        return local() && d && m.workspace() && !d.channel_pinned && d.phase !== "restarting" && d.channel !== track() ? track() : "";
      },
      (channel) => {
        if (channel === moved) return;
        moved = channel;
        if (channel) void askUpdater((u) => u.checkNow({ channel }));
      },
    );
    // Once per look: a download that failed is tried again after the next one finds it still there.
    let tried = "";
    createEffect(
      () => {
        const d = desktop();
        return d && m.workspace() && takes(d) ? `${d.version}:${d.checked_at}` : "";
      },
      (key) => {
        if (!key || key === tried) return;
        tried = key;
        void askUpdater((u) => u.download());
      },
    );
  }
  /**
   * Staged, and not put off: this app's own first, else the one of the desktop app whose hub this is. `can`: it goes in
   * at a press here; else `waits` is why not, where there is more to say than that it waits.
   */
  const staged = (): { at: DesktopStanding["at"]; version: string; can: boolean; waits: string } | null => {
    if (!alerts()) return null;
    const s = desktopStanding(m.workspace());
    const d = desktop();
    // One that restarts by itself is said on its own (`DesktopCountdown.tsx`), and so is one that is about to.
    const own = d?.phase === "ready" && d.version && d.restart_at === null ? { at: "here" as const, version: d.version, can: s?.at !== "here" || s.canRestart, waits: s?.at === "here" ? restartWaits(s) : "" } : null;
    // Its hub gone to update is that restart: it may go before the word that it does.
    const theirs = s?.at === "hub" && !status()?.updating && pendingRestart(s) && !countsDown(s) ? { at: s.at, version: s.state.version!, can: mayRestart(s, me() as Row | null | undefined), waits: restartWaits(s) } : null;
    return [own, theirs].find((x) => x && !(mayCount() && (x.at === "hub" || local()) && rested() !== stagedKey(x)) && stagedKey(x) !== putOff() && `${stagedKey(x)} ${x.can}` !== viewedStaged()) ?? null;
  };
  const stagedKey = (x: { at: string; version: string }) => `${x.at} ${x.version}`;
  // Auto-update has a restart begin as the update is ready: the hub is given a moment to, so "0.3.0 ready" is never
  // put up only to be taken away.
  const mayCount = () => ["all", "non_interrupting"].includes(updateFields(m.workspace()).autoUpdate);
  const [rested, setRested] = createSignal("", { ownedWrite: true });
  createEffect(
    () => {
      const s = desktopStanding(m.workspace());
      return pendingRestart(s) ? `${s!.at} ${s!.state.version}` : "";
    },
    (key) => {
      if (!key || key === untrack(rested)) return;
      const soon = setTimeout(() => setRested(key), COUNT_SOON_MS);
      return () => clearTimeout(soon);
    },
  );
  // The threads a restart would stop: those of the hub that app runs. Another device's hub goes on without this one.
  const running = useRowsLoaded("thread", () => {
    const x = staged();
    return x && (x.at === "hub" || local()) ? { kind: "thread", where: { state: "running" } } : null;
  });
  /** The app's file is being moved into Applications: one of the two at a time. */
  const held = () => appImageMoving(appImage());
  const restart = (at: DesktopStanding["at"]) => {
    if (at === "here" && untrack(held)) return;
    void pressRestart(at, at === "here" && !local() ? { loaded: () => true, rows: () => [] } : running);
  };
  // On the phone with the dock away, only a reload the app needs speaks; a flow's foot puts it away too (K20,
  // `kit/PhoneFoot`). A list only peeked at under a swipe back is not a dock up to stay: the notice waits for the swipe
  // to land, never put up under the finger and taken away as it lets go. The leaf `dockOn.ts`, not `Dock.tsx`: that
  // reaches the sidebar, which reaches this file.
  const quiet = () => phone() && !dockSettled();
  /** The offer to say now: `ready <version>`, `install <here or hub> <version>`, `available <version>`, or null. */
  const offer = () => (visible() ? `ready ${ready()}` : quiet() ? null : staged() ? `install ${stagedKey(staged()!)}` : found() ? `available ${found()}` : null);
  /** Settings' Updates or a page of it is open (What's new, an earlier release's). */
  const onUpdates = () => {
    const s = place().screen;
    return s.kind === "settings-page" && s.area === "updates";
  };
  /** The offer to draw: a release found is still said over Updates, never drawn over it. */
  const card = () => (onUpdates() && !visible() ? null : offer());
  // What did not go, where Updates is not open to say it.
  let failedSaid: string | null = null;
  createEffect(
    () => {
      const what = failed();
      return { what, version: what ? plainVersion(desktop()!.version) : "", open: onUpdates() };
    },
    ({ what, version, open }) => {
      const said = what ? `${version} ${what}` : null;
      if (said === failedSaid && !open) return;
      failedSaid = said;
      if (!said || open) return dismissToast(FAILED_TOAST);
      toast({ id: FAILED_TOAST, text: t(what === "install" ? "shell.update.notInstalledVersion" : "shell.update.notDownloadedVersion", { version }), icon: "i-dl", tone: "fault", data: { update: "failed" }, action: { label: t("common.view.verb"), primary: true, run: () => go(settingsAt("updates")) } });
    },
  );
  // Pressed once per offer: the same release offered again (gone in between), or another one, is drawn again.
  // The app's own, which no hub offered as it was pressed, stays pressed.
  let pressed: { v: string | null; byHub: boolean } = { v: null, byHub: true };
  createEffect(
    () => ({ offered: offeredByHub(), seen: viewed() }),
    ({ offered, seen }) => {
      if (seen !== pressed.v) pressed = { v: seen, byHub: seen === offered };
      if (seen !== null && offered !== seen && pressed.byHub) setViewed(null);
    },
  );
  // Said once per offer (a newer version, or one offered again after another): the words drawn on the toast. A Solid
  // effect runs on every change its compute reads, equal or not (`status()` is new on every round trip to the hub), so
  // only a different offer than the last one said is said. The last one said is kept here, apart from whether the
  // toast is drawn now: on the phone, an offer hidden in a thread and drawn again back on a list is not said again
  // (P2-4).
  let lastSaid: string | null = null;
  createEffect(offer, (o) => {
    if (!o || o === lastSaid) return;
    lastSaid = o;
    const v = o.slice(o.lastIndexOf(" ") + 1);
    announce(o.startsWith("ready") ? t("shell.update.ready") : o.startsWith("install") ? installText(v) : availableText(v));
  });
  // Drawn once per offer too: the same offer on every round trip changes nothing, and one put away by its own action
  // (View update, `viewed`) stays away until the offer changes.
  let drawn: string | null = null;
  /**
   * What the staged update's toast was last drawn with: its Restart waits while Pill is added to Applications, and is
   * "View update" while a restart cannot put it in.
   */
  let drawnWith = "";
  const drawsWith = () => {
    const x = staged();
    return x ? `${x.at === "here" && held()} ${x.can} ${x.waits}` : "";
  };
  createEffect(() => ({ o: card(), how: drawsWith() }), ({ o, how }) => {
    // Drawn again only while it stands: one put away is not put up again for it.
    const redraw = how !== drawnWith && !!o?.startsWith("install") && isToastOpen(UPDATE_TOAST);
    drawnWith = how;
    if (o === drawn && !redraw) return;
    drawn = o;
    setUpdateCardUp(!!o);
    if (!o) return dismissToast(UPDATE_TOAST);
    const v = o.slice(o.indexOf(" ") + 1);
    if (o.startsWith("ready")) {
      // `offerChunkReload`'s `chunk-<n>` is no version: nothing under the title.
      const version = v.startsWith("chunk-") ? "" : plainVersion(v);
      toast({
        id: UPDATE_TOAST,
        text: t("shell.update.ready"),
        subtitle: version ? t("shell.update.version", { version }) : undefined,
        icon: "i-dl",
        duration: 0,
        silent: true,
        data: { update: "ready" },
        action: {
          label: t("common.reload"),
          primary: true,
          keepOpen: true,
          run: () => void reloadAsked(),
        },
        onDismiss: () => setDismissed(v),
      });
    } else if (o.startsWith("install")) {
      const x = untrack(staged);
      if (!x) return dismissToast(UPDATE_TOAST);
      toast({
        id: UPDATE_TOAST,
        text: installText(x.version),
        // On another screen, whose restart waits: this one's own app may have an update too.
        subtitle: x.waits || t(x.at === "hub" ? "shell.update.desktopPendingRestart" : "shell.update.pendingRestart"),
        icon: "i-dl",
        duration: 0,
        silent: true,
        data: { update: "install" },
        action: x.can
          ? // Kept open while the build is read once more: it goes as Pill quits, or as Updates opens.
            { label: t("shell.update.restart"), primary: true, keepOpen: true, disabled: x.at === "here" && untrack(held), run: () => restart(x.at) }
          : {
              label: t("shell.health.viewUpdate"),
              primary: true,
              run: () => {
                setViewedStaged(`${stagedKey(x)} ${x.can}`);
                go(settingsAt("updates"));
              },
            },
        onDismiss: () => setPutOff(stagedKey(x)),
      });
    } else {
      // The release's headline (the notes' `## …`), when its notes have one: read once, as the offer is drawn.
      const notes = untrack(() => updateFields(m.workspace()).available);
      const headline = notes?.version === v ? releaseNotes(notes.notes).find((b) => b.kind === "title") : undefined;
      toast({
        id: UPDATE_TOAST,
        text: availableText(v),
        subtitle: headline?.kind === "title" ? headline.text : undefined,
        icon: "i-dl",
        duration: 0,
        silent: true,
        data: { update: "available" },
        action: {
          label: t("shell.health.viewUpdate"),
          primary: true,
          run: () => {
            setViewed(v);
            go(settingsAt("updates"));
          },
        },
        onDismiss: () => (untrack(offeredByHub) === v ? setWaved(v) : setOwnWaved(v)),
      });
    }
  });
  onCleanup(() => (dismissToast(UPDATE_TOAST), dismissToast(FAILED_TOAST)));
  return null;
}
