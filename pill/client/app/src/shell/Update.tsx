import { createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hasFeature } from "../features";
import { status, useRow, useRowsLoaded } from "../sync";
import { useModel } from "../model";
import { live, updateFields } from "../fleet/data";
import { prefsOf } from "../settings/notificationsModel";
import { plainVersion } from "../fleet/words";
import { go, phone, place, settingsAt } from "../route";
import { phase as dictation } from "../dictation/record";
import { dismissToast, toast } from "../kit/Toast";
import { MODAL, stampReload } from "./WhatsNew";
import { releaseNotes } from "./whatsNewLogic";
import { dockSettled } from "./dockOn";
import { announce } from "./Announcer";
import { unsaved } from "./unsaved";
import { isTypingActive } from "./typing";
import { MIN_AWAY_MS, RESUME_MS, autoReloadHold, freshReload, markAutoReload, probeHub } from "./freshReload";
import type { Hold, Probe } from "./freshReload";
import { screensComeWithApp } from "../platform";
import { str } from "../ui";
import { TOAST_ACTION_MS } from "../kit/say";
import { readUpdater, restartRefused, underWay, updaterApi } from "./desktopUpdater";
import type { UpdaterApi, UpdaterState } from "./desktopUpdater";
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
  return askUpdater((u) => u.download());
}

/** The version whose download the person stopped: Auto-update does not begin it again by itself. */
let stopped: string | null = null;
export function cancelDesktopUpdate(): Promise<UpdaterState | null> {
  stopped = desktop()?.version ?? null;
  return askUpdater((u) => u.cancel());
}

/** "Restart" pressed on the toast while threads run: Updates asks first, once it is open. */
const [restartAsked, setRestartAsked] = createSignal(false, { ownedWrite: true });
export { restartAsked, setRestartAsked };

/** The version of the desktop app's staged update the person put off: its toast stays away until a newer one is staged. */
const [putOff, setPutOff] = createSignal<string | null>(null, { ownedWrite: true });
/**
 * The desktop app's own newer version, on another device's hub, that the person waved away: apart from that hub's offer
 * (`waved`), which may be of the same version and go before this does.
 */
const [ownWaved, setOwnWaved] = createSignal<string | null>(null, { ownedWrite: true });
/** The staged version the person has seen: on Updates, or for as long as its toast stays. It is not put up again. */
let readySeen: string | null = null;

/** The update the person waved away: it stays away until a newer one comes. */
const [dismissed, setDismissed] = createSignal<string | null>(null, { ownedWrite: true });
/** An update put up by hand, for the tests and the layout lint (`__pill.showUpdate`). */
const [shown, setShown] = createSignal<string | null>(null, { ownedWrite: true });
/** The release the hub found that the person waved away: it stays away until a newer one is found. */
const [waved, setWaved] = createSignal<string | null>(null, { ownedWrite: true });
/** The release whose "View update" was pressed: seen, never waved away. It stays away until the offer goes or changes. */
const [viewed, setViewed] = createSignal<string | null>(null, { ownedWrite: true });

/**
 * A chunk this page asked for is gone (a newer build on a static host), and reloading by itself would have lost
 * something (`main.tsx`): the reload offered. Each failure a new offer, so one waved away does not hide the next; and
 * never in place of the hub's own update, which comes first.
 */
const [stale, setStale] = createSignal<string | null>(null, { ownedWrite: true });
let staleCount = 0;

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
 * `guard: false` leaves the tab's loop guard out (the hub's own update, `Updating.tsx`).
 */
export function holdNow(target: string, { guard, focus }: { guard: boolean; focus: boolean }): Hold | null {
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
      reachable: s?.line === "open" && navigator.onLine !== false,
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
  const probe: Probe = await probeHub(new URL("/healthz", location.origin).href, target).finally(() => (probing = false));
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

export function offerChunkReload(): void {
  setStale(`chunk-${++staleCount}`);
}

/** A release found, as its toast and the announcer say it: "0.3.0 is available". */
const availableText = (version: string): string => `${plainVersion(version) || "An update"} is available`;

/** The desktop app's own update staged, as its toast and the announcer say it. */
const installText = (version: string): string => `${plainVersion(version)} ready to install`;

/** The desktop app's update that did not go, said once: its swap failed, or a download begun by the person did. */
export const FAILED_TOAST = "app-update-failed";

/** The update's card in the kit's stack: "Update ready", "0.3.0 ready to install" and "0.3.0 is available" change it in place. */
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
 * Between the two, in the desktop app: its own update is staged, "0.3.0 ready to install", whose "Restart" puts it in
 * (Updates asks first while threads run on this computer). It follows the same In-app alerts, and leaves by itself as
 * any toast with an action does: the update goes in at the next quit all the same. Seen on Updates, it is not put up
 * after. One that failed is said too, whatever the alerts: "0.3.0 not installed", "0.3.0 not downloaded".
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
    // The desktop app has it in hand: its own toast says when it is ready.
    if (inHand(v)) return null;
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
  /** Auto-update, or downloads ahead of it, takes what the shell found: in the background, put in at the next quit. */
  const takes = (d: UpdaterState): boolean => {
    const f = updateFields(m.workspace());
    return local() && d.phase === "available" && d.install_mode === "self_update" && d.channel === (d.channel_pinned ? d.channel : track()) && d.version !== stopped && (f.autoUpdate !== "off" || f.autoDownload);
  };
  /** What did not go of the app's own update, where a toast says so: its swap, or a download the person began. */
  const failed = (): string => {
    const d = desktop();
    if (d?.phase !== "error" || !d.version) return "";
    return d.error_code === "swap_failed" ? "not installed" : d.version === began ? "not downloaded" : "";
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
  /** Staged, and not put off. */
  const staged = () => {
    const d = desktop();
    return alerts() && d?.phase === "ready" && d.version && d.version !== putOff() ? d.version : null;
  };
  // The threads a restart would stop: those of the hub this app runs. Another device's hub goes on without it.
  const running = useRowsLoaded("thread", () => (staged() && local() ? { kind: "thread", where: { state: "running" } } : null));
  let restarting = false;
  const restart = async () => {
    if (local() && (!running.loaded() || running.rows().length > 0)) {
      setRestartAsked(true);
      return go(settingsAt("updates"));
    }
    if (restarting) return;
    restarting = true;
    const d = await askUpdater((u) => u.restartToUpdate());
    restarting = false;
    if (!d) toast({ text: restartRefused(updaterRefused()), tone: "fault" });
    // It did not go: Updates says why.
    if (d?.phase !== "restarting") go(settingsAt("updates"));
  };
  // On the phone with the dock away, only a reload the app needs speaks; a flow's foot puts it away too (K20,
  // `kit/PhoneFoot`). A list only peeked at under a swipe back is not a dock up to stay: the notice waits for the swipe
  // to land, never put up under the finger and taken away as it lets go. The leaf `dockOn.ts`, not `Dock.tsx`: that
  // reaches the sidebar, which reaches this file.
  const quiet = () => phone() && !dockSettled();
  /** The offer to say now: `ready <version>`, `install <version>`, `available <version>`, or null. */
  const offer = () => (visible() ? `ready ${ready()}` : quiet() ? null : staged() ? `install ${staged()}` : found() ? `available ${found()}` : null);
  /** Settings' Updates or a page of it is open (What's new, an earlier release's). */
  const onUpdates = () => {
    const s = place().screen;
    return s.kind === "settings-page" && s.area === "updates";
  };
  /** The offer to draw: a release found is still said over Updates, never drawn over it. */
  const card = () => (onUpdates() && !visible() ? null : offer());
  // Ready while Updates is open: seen there, so not put up as the person leaves. It is still said (`offer`).
  createEffect(
    () => (onUpdates() ? staged() : null),
    (v) => void (v && (readySeen = v)),
  );
  // What did not go, where Updates is not open to say it.
  let failedSaid: string | null = null;
  createEffect(
    () => {
      const what = failed();
      return { said: what ? `${plainVersion(desktop()!.version)} ${what}` : null, open: onUpdates() };
    },
    ({ said, open }) => {
      if (said === failedSaid && !open) return;
      failedSaid = said;
      if (!said || open) return dismissToast(FAILED_TOAST);
      toast({ id: FAILED_TOAST, text: said, icon: "i-dl", tone: "fault", data: { update: "failed" }, action: { label: "View", primary: true, run: () => go(settingsAt("updates")) } });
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
    const v = o.slice(o.indexOf(" ") + 1);
    announce(o.startsWith("ready") ? "Update ready" : o.startsWith("install") ? installText(v) : availableText(v));
  });
  // Drawn once per offer too: the same offer on every round trip changes nothing, and one put away by its own action
  // (View update, `viewed`) stays away until the offer changes.
  let drawn: string | null = null;
  let since = 0;
  createEffect(card, (o) => {
    if (o === drawn) return;
    // It stood its time, and left by itself or with the page: seen.
    if (drawn?.startsWith("install") && Date.now() - since >= TOAST_ACTION_MS) readySeen = drawn.slice(drawn.indexOf(" ") + 1);
    drawn = o;
    if (!o) return dismissToast(UPDATE_TOAST);
    const v = o.slice(o.indexOf(" ") + 1);
    if (o.startsWith("ready")) {
      // `offerChunkReload`'s `chunk-<n>` is no version: nothing under the title.
      const version = v.startsWith("chunk-") ? "" : plainVersion(v);
      toast({
        id: UPDATE_TOAST,
        text: "Update ready",
        subtitle: version ? `Version ${version}` : undefined,
        icon: "i-dl",
        duration: 0,
        silent: true,
        data: { update: "ready" },
        action: {
          label: "Reload",
          primary: true,
          keepOpen: true,
          run: () => {
            // A hub serving a newer app: the page that comes back knows which version it updated from (What's New).
            // A chunk-only reload (a static host's new build) is no update of the hub's.
            if (status()?.updateAvailable) stampReload();
            void freshReload();
          },
        },
        onDismiss: () => setDismissed(v),
      });
    } else if (o.startsWith("install")) {
      if (v === readySeen) return dismissToast(UPDATE_TOAST);
      since = Date.now();
      toast({
        id: UPDATE_TOAST,
        text: installText(v),
        icon: "i-dl",
        silent: true,
        data: { update: "install" },
        // Kept open while the shell reads the build once more: it goes as Pill quits, or as Updates opens.
        action: { label: "Restart", primary: true, keepOpen: true, run: () => void restart() },
        onDismiss: () => setPutOff(v),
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
          label: "View update",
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
