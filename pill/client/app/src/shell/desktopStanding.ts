// Where the desktop app's own update stands, on every screen of the hub it runs: in the app itself its shell says it
// (`Update.tsx`, `desktopUpdate`); anywhere else (a phone, a tablet, a browser, another computer's Pill) the hub does,
// which hears it from the app (the workspace row's `desktop_update`, `crates/hub/src/desktop_control.rs`). One shape for
// both, and the few words every screen says of it, so no two of them disagree.
//
// No page imports: the unit tests (`desktopUpdater.test.mjs`) read it as it is.

import { plainVersion } from "../fleet/words";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { readUpdater, underWay, updaterBar } from "./desktopUpdater";
import type { UpdaterState } from "./desktopUpdater";

export interface DesktopStanding {
  /** Whose word it is, and so who is asked to restart: this window's own shell, or the hub. */
  at: "here" | "hub";
  state: UpdaterState;
  /** A restart now puts the update in. */
  canRestart: boolean;
  /** The version running is new and has not proved itself yet. */
  unproven: boolean;
  /** The app is being moved: one of the two at a time. */
  held: boolean;
  /** When it last moved, in ms by that computer's clock; null where that is not said. */
  movedAt: number | null;
}

/** What the hub says of it (`DesktopUpdateState`); null for nothing to say, or a phase this app does not know. */
export function readStanding(v: unknown): DesktopStanding | null {
  if (!v || typeof v !== "object") return null;
  const s = v as Record<string, unknown>;
  const state = readUpdater({
    current_version: s.running_version,
    install_mode: s.install_mode === "read_only" || s.install_mode === "package_manager" ? s.install_mode : "self_update",
    phase: s.phase,
    version: s.available_version,
    notes: s.release_notes,
    bytes_done: s.downloaded_bytes,
    bytes_total: s.total_bytes,
    error_code: s.fault,
    restart_at: s.restart_at,
  });
  if (!state || state.phase === "idle" || state.phase === "checking") return null;
  return { at: "hub", state, canRestart: s.can_restart === true && state.phase === "ready", unproven: s.unproven === true, held: s.held === true, movedAt: typeof s.updated_at_ms === "number" && s.updated_at_ms > 0 ? s.updated_at_ms : null };
}

/**
 * The one that holds on this screen. In the app that runs its own hub (`local`) its shell's word comes first: it is
 * there before the hub is, and its restart needs no hub. What the shell does not say (this version still settling) the
 * hub adds. Connected to another device's hub, the app is a screen of that hub as any other: its own update is apart.
 */
export function standingOf(shell: UpdaterState | null, local: boolean, hub: DesktopStanding | null): DesktopStanding | null {
  if (!local || !shell) return hub;
  if (shell.phase === "idle" || shell.phase === "checking") return null;
  const same = hub?.state.phase === shell.phase && plainVersion(hub.state.version) === plainVersion(shell.version) ? hub : null;
  const unproven = same?.unproven === true;
  const held = same?.held === true;
  return { at: "here", state: shell, canRestart: shell.phase === "ready" && shell.install_mode === "self_update" && !unproven && !held, unproven, held, movedAt: null };
}

/** Downloaded and checked: it goes in as the app restarts. */
export const pendingRestart = (s: DesktopStanding | null | undefined): boolean => s?.state.phase === "ready" && !!s.state.version;

/** The app has the release in hand: it is no longer one that is only available. */
export const inHand = (s: DesktopStanding | null | undefined): s is DesktopStanding => pendingRestart(s) || underWay(s?.state);

/** The app restarts into it by itself in a moment, unless that is called off: who asked for it asked for that too. */
export const countsDown = (s: DesktopStanding | null | undefined): boolean => pendingRestart(s) && s!.state.restart_at !== null;

/** How long the app leaves before it restarts by itself (`update::AUTO_RESTART_DELAY_MS`). */
export const COUNTDOWN_MS = 30_000;

/**
 * How long a screen has to have heard, on the line it has, that nothing counts down, to have seen one begin (`comesAt`).
 * Longer than a line may be gone before the page is told so (`RESUME_QUIET_MS`, @pill/sync), and than one that looked
 * well as the app came back takes to be found dead (`RETURN_CHECK_MS`).
 */
export const HEARD_FOR_MS = 8_000;
/** How often a screen that hears so notes that it does, and the longest between two before it was asleep meanwhile. */
export const HEARD_EVERY_MS = 2_000;
const ASLEEP_AFTER_MS = 5_000;

/**
 * Since when this screen has heard that nothing counts down, without a break: what may have hidden one that began starts
 * it afresh. All moments are this device's own. `hears`: it is so now, said every `HEARD_EVERY_MS` while it is; later
 * than that by much, the device slept, which no event of the page has to say. `again`: the page was put away or shown.
 * `lost`: the hub is not caught up with, or one counts down. `begins`: whether one first seen at `now` was seen to begin,
 * on the line opened at `lineOpenedAt`: what comes on a line just opened may be old, though the page was never told
 * that the one before went.
 */
export function quietWatch() {
  let since: number | null = null;
  let last = 0;
  const slept = (now: number) => now - last > ASLEEP_AFTER_MS;
  return {
    hears(now: number): void {
      if (since === null || slept(now)) since = now;
      last = now;
    },
    again(now: number): void {
      if (since !== null) since = last = now;
    },
    lost(): void {
      since = null;
    },
    begins: (now: number, lineOpenedAt: number): boolean => since !== null && !slept(now) && now - Math.max(since, lineOpenedAt) >= HEARD_FOR_MS,
  };
}

/**
 * When such a restart comes by this device's own clock, which may be ahead of that computer's or behind it. `seenAt`: now,
 * as the countdown is first seen here; `begins`: it was seen to begin, so all of it is still to come, whatever moment
 * was said. Else the moment said holds, but never further off than the countdown is long: a clock that is ahead cannot
 * be told from a screen that came late, so what is left is only a guess, and Restart now goes by the app's word and not
 * by it. In the desktop app itself the clock is the same one: the moment said is the moment.
 */
export function comesAt(s: DesktopStanding, seenAt: number, begins: boolean): number {
  const at = s.state.restart_at ?? seenAt;
  const said = s.movedAt === null ? COUNTDOWN_MS : at - s.movedAt;
  const lasts = said > 0 ? said : COUNTDOWN_MS;
  if (begins && s.at === "hub") return seenAt + lasts;
  return Math.min(at, seenAt + lasts);
}

/** How one in hand stands, in a word or two; empty for any other. */
export function standingWord(s: DesktopStanding | null | undefined): string {
  if (!inHand(s)) return "";
  if (s.state.phase === "ready") return t("shell.update.pendingRestart");
  if (s.state.phase === "restarting") return t("shell.update.restarting");
  const { label, pct } = updaterBar(s.state);
  return s.state.phase === "downloading" && pct !== null ? t("shell.update.downloadingShare", { pct }) : label;
}

/** "1.0.3 · Pending restart": what every list, card and mark says of one in hand; empty for any other. */
export function standingLine(s: DesktopStanding | null | undefined): string {
  const word = standingWord(s);
  return word && [plainVersion(s!.state.version), word].filter(Boolean).join(" · ");
}

/** Why a staged one cannot be put in now, in a few words; empty when it can. */
export function restartWaits(s: DesktopStanding): string {
  if (s.canRestart || s.state.phase !== "ready") return "";
  if (s.unproven) return t("shell.update.settling");
  if (s.held) return t("shell.update.appMoving");
  if (s.state.install_mode === "read_only") return t("shell.update.fault.readOnly");
  if (s.state.install_mode === "package_manager") return t("shell.update.packageManager");
  return t("shell.update.notReady");
}

/**
 * Why the hub did not restart or update the app, in the app's words, by the end of the hub's own (`desktop_control.rs`): one this
 * app does not know is said as plainly as can be.
 */
export function remoteRefusal(reason: unknown): string {
  const said = typeof reason === "string" ? reason : "";
  const known = REFUSALS.find(([end]) => said.endsWith(end));
  return t(known ? known[1] : "shell.update.notInstalled");
}
const REFUSALS = [
  // The app's own word, not the hub's: it never went, or its answer was lost with the line (`onlyNow`, @pill/sync).
  ["offline", "shell.update.fault.offline"],
  ["the line dropped", "shell.update.fault.offline"],
  ["still settling after the last update", "shell.update.stillFinishing"],
  ["an update is already under way", "shell.update.alreadyUnderWay"],
  ["the desktop app is being moved", "shell.update.appMoving"],
  ["no update is ready to install", "shell.update.notReady"],
  ["does not install its own updates", "shell.update.fault.packageManager"],
  ["the downloaded update could not be verified", "shell.update.fault.verify"],
  ["the desktop app did not answer", "shell.update.appSilent"],
  ["there is no update to download", "shell.update.nothingToDownload"],
  ["this update was called off", "shell.update.calledOff"],
] as const;
