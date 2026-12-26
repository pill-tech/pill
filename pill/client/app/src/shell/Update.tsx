import { createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hasFeature } from "../features";
import { status, useRow } from "../sync";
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

/** The update's card in the kit's stack: "Update ready" and "0.3.0 is available" change it in place. */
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
  const found = () => {
    if (!alerts()) return null;
    const f = updateFields(m.workspace());
    const v = f.available?.version ?? null;
    if (!v || v === waved() || v === viewed()) return null;
    if (live(f.rollout) && f.rollout.target_version === v) return null;
    return v;
  };
  // On the phone with the dock away, only a reload the app needs speaks; a flow's foot puts it away too (K20,
  // `kit/PhoneFoot`). A list only peeked at under a swipe back is not a dock up to stay: the notice waits for the swipe
  // to land, never put up under the finger and taken away as it lets go. The leaf `dockOn.ts`, not `Dock.tsx`: that
  // reaches the sidebar, which reaches this file.
  const quiet = () => phone() && !dockSettled();
  /** The offer to say now: `ready <version>`, `available <version>`, or null. */
  const offer = () => (visible() ? `ready ${ready()}` : found() && !quiet() ? `available ${found()}` : null);
  /** Settings' Updates or a page of it is open (What's new, an earlier release's). */
  const onUpdates = () => {
    const s = place().screen;
    return s.kind === "settings-page" && s.area === "updates";
  };
  /** The offer to draw: a release found is still said over Updates, never drawn over it. */
  const card = () => (onUpdates() && !visible() ? null : offer());
  // Pressed once per offer: the same release offered again (gone in between), or another one, is drawn again.
  createEffect(
    () => updateFields(m.workspace()).available?.version ?? null,
    (v) => {
      if (viewed() !== null && v !== viewed()) setViewed(null);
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
    announce(o.startsWith("ready") ? "Update ready" : availableText(o.slice(o.indexOf(" ") + 1)));
  });
  // Drawn once per offer too: the same offer on every round trip changes nothing, and one put away by its own action
  // (View update, `viewed`) stays away until the offer changes.
  let drawn: string | null = null;
  createEffect(card, (o) => {
    if (o === drawn) return;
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
        onDismiss: () => setWaved(v),
      });
    }
  });
  onCleanup(() => dismissToast(UPDATE_TOAST));
  return null;
}
