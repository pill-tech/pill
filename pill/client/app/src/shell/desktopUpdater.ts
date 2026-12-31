// The desktop app's own update, as the page sees it (`pill/desktop/src/update.rs`): a typed bridge over
// `window.__PILL_DESKTOP__.updater`, unavailable on the web, a PWA, the phones and an older desktop shell; and the pure
// half of what Updates and the toast say of it: how far a download has come, and why one did not go, in fixed words per
// code (`update::Fault`), never the shell's own.
//
// No page imports: the unit tests (`desktopUpdater.test.mjs`) read it as it is.

import { percent, size } from "../fleet/progress";
import { plainVersion } from "../fleet/words";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import type { Key } from "../i18n/types";

/** Where the update stands (`update::Phase`). */
export type UpdaterPhase = "idle" | "checking" | "available" | "downloading" | "verifying" | "ready" | "restarting" | "error";
/** How this install takes one (`update::InstallMode`). */
export type InstallMode = "self_update" | "read_only" | "package_manager";
/** Why a look or a download did not go (`update::Fault`). */
export type UpdaterFault =
  | "offline"
  | "fetch_failed"
  | "verify_failed"
  | "no_space"
  | "no_desktop_build"
  | "read_only"
  | "package_manager"
  | "signature_invalid"
  | "expired"
  | "downgrade"
  | "cancelled"
  | "swap_failed";

/** What the shell says (`update::UpdaterState`). `published_at` and `checked_at` are Unix seconds. */
export interface UpdaterState {
  current_version: string;
  channel: string;
  /** The environment names the channel (`PILL_RELEASE_CHANNEL`): it cannot be changed here. */
  channel_pinned: boolean;
  install_mode: InstallMode;
  phase: UpdaterPhase;
  version: string | null;
  published_at: number | null;
  notes: string | null;
  bytes_done: number | null;
  bytes_total: number | null;
  checked_at: number | null;
  /** Why `phase` is `error`; beside another phase, why the last look asked for found nothing new to say. */
  error_code: UpdaterFault | null;
  /** When Pill restarts into it by itself, in ms by the computer's own clock; null while it only waits. */
  restart_at: number | null;
}

/** The shell's updater methods (`script.rs`, `updater`). Each answers the state it left, or rejects. */
export interface UpdaterApi {
  version: number;
  getState(): Promise<UpdaterState>;
  checkNow(req?: { channel?: string }): Promise<UpdaterState>;
  /** `autoRestart`: the person asked for it, so Pill restarts into it half a minute after it is ready. */
  download(req?: { autoRestart?: boolean }): Promise<UpdaterState>;
  cancel(): Promise<UpdaterState>;
  restartToUpdate(): Promise<UpdaterState>;
  /** Calls off the restart that comes by itself. None in a shell that never has one come. */
  cancelRestart?(): Promise<UpdaterState>;
  setChannel(channel: string): Promise<UpdaterState>;
  onState(cb: (s: UpdaterState) => void): () => void;
}

const METHODS = ["getState", "checkNow", "download", "cancel", "restartToUpdate", "setChannel", "onState"] as const;

/**
 * The updater when this page runs in a desktop shell that has one, else null. A test harness (`__PILL_TEST__`) may
 * stand one in as `__PILL_TEST_UPDATER__`; a shipped page never reads it.
 */
export function updaterApi(g: unknown = globalThis): UpdaterApi | null {
  const w = (g ?? {}) as { __PILL_DESKTOP__?: { updater?: unknown }; __PILL_TEST__?: unknown; __PILL_TEST_UPDATER__?: unknown };
  let u: unknown = null;
  try {
    u = w.__PILL_DESKTOP__?.updater ?? (w.__PILL_TEST__ === true ? w.__PILL_TEST_UPDATER__ : null);
  } catch {
    return null;
  }
  if (!u || typeof u !== "object") return null;
  const api = u as Record<string, unknown>;
  return METHODS.every((m) => typeof api[m] === "function") ? (u as UpdaterApi) : null;
}

const PHASES: ReadonlySet<string> = new Set(["idle", "checking", "available", "downloading", "verifying", "ready", "restarting", "error"]);
const MODES: ReadonlySet<string> = new Set(["self_update", "read_only", "package_manager"]);

/** What the shell said, when it reads as a state; one a newer shell shapes otherwise is none, never half of one. */
export function readUpdater(v: unknown): UpdaterState | null {
  if (!v || typeof v !== "object") return null;
  const s = v as Record<string, unknown>;
  if (!PHASES.has(String(s.phase)) || !MODES.has(String(s.install_mode))) return null;
  const word = (x: unknown): string | null => (typeof x === "string" && x ? x : null);
  const count = (x: unknown): number | null => (typeof x === "number" && Number.isFinite(x) && x >= 0 ? x : null);
  return {
    current_version: word(s.current_version) ?? "",
    channel: word(s.channel) ?? "stable",
    channel_pinned: s.channel_pinned === true,
    install_mode: s.install_mode as InstallMode,
    phase: s.phase as UpdaterPhase,
    version: word(s.version),
    published_at: count(s.published_at),
    notes: word(s.notes),
    bytes_done: count(s.bytes_done),
    bytes_total: count(s.bytes_total),
    checked_at: count(s.checked_at),
    error_code: word(s.error_code) as UpdaterFault | null,
    restart_at: count(s.restart_at),
  };
}

/** Where a build is had by hand. */
export const DOWNLOAD_PAGE = { href: "https://pill.dev/download", value: "pill.dev/download" } as const;

/** Each code in words, as the row "Reason" says it. */
export const FAULT_WORDS = {
  offline: "shell.update.fault.offline",
  fetch_failed: "shell.update.fault.fetch",
  verify_failed: "shell.update.fault.verify",
  no_space: "shell.update.fault.noSpace",
  no_desktop_build: "shell.update.fault.noDesktopBuild",
  read_only: "shell.update.fault.readOnly",
  package_manager: "shell.update.fault.packageManager",
  signature_invalid: "shell.update.fault.signature",
  expired: "shell.update.fault.expired",
  downgrade: "shell.update.fault.downgrade",
  cancelled: "shell.update.fault.cancelled",
  swap_failed: "shell.update.fault.swap",
} as const satisfies Record<UpdaterFault, Key>;
/** A code's words; one this app does not know is said as plainly as can be. */
export const faultWords = (code: unknown): string => t(typeof code === "string" && Object.hasOwn(FAULT_WORDS, code) ? FAULT_WORDS[code as UpdaterFault] : "shell.update.fault.other");

/** A download, a check of it or a restart that is under way. */
export const underWay = (s: UpdaterState | null | undefined): boolean => s?.phase === "downloading" || s?.phase === "verifying" || s?.phase === "restarting";

/** Whether the shell has something to show: an update to take, one under way, or why one did not go. */
export const actionable = (s: UpdaterState | null | undefined): boolean => !!s && (s.phase === "available" || s.phase === "ready" || s.phase === "error" || underWay(s));

/** The bar of an update under way: its word, and its whole percent (none while Pill restarts: the bar sweeps). */
export function updaterBar(s: UpdaterState): { label: string; pct: number | null } {
  if (s.phase === "restarting") return { label: t("shell.update.installing"), pct: null };
  if (s.phase === "verifying") return { label: t("shell.update.verifying"), pct: 100 };
  // 100 is the check's to say: a download's last bytes are 99.
  const pct = s.bytes_total ? Math.min(99, percent((s.bytes_done ?? 0) / s.bytes_total)) : null;
  return { label: t("shell.update.downloading"), pct };
}

/** `206 MB / 490 MB`; what has come alone while the whole is not known; nothing before either is. */
export function bytesWords(s: Pick<UpdaterState, "bytes_done" | "bytes_total">): string {
  if (s.bytes_done === null) return "";
  const done = s.bytes_done === 0 ? "0 MB" : size(s.bytes_done);
  return s.bytes_total ? `${done} / ${size(s.bytes_total)}` : done;
}

/**
 * What is done with a build had by hand, where the app cannot replace itself: the row "Install". None: the app does so
 * itself, or (Windows) the download is an installer that says it all.
 */
export function installWords(mode: InstallMode, on: "macos" | "linux" | "windows"): string {
  if (mode === "self_update" || on === "windows") return "";
  if (on === "macos") return t("shell.update.dragToApplications");
  return t(mode === "read_only" ? "shell.update.moveToHome" : "shell.update.packageManager");
}

/** Why a restart was refused, by what the shell said (`update::UNPROVEN`): the update is as ready as before. */
export const restartRefused = (code: string | null): string => t(code === "settling" ? "shell.update.stillFinishing" : "shell.update.notInstalled");

/**
 * What the update's section is called: "{v} available" while it waits to be taken, "Update to {v}" from then on, so the
 * name stands still while the update moves; with no version known (a look that failed), "Desktop app".
 */
export function updaterTitle(s: Pick<UpdaterState, "phase" | "version">): string {
  const version = plainVersion(s.version);
  if (!version) return t("shell.update.desktopApp");
  if (s.phase === "ready") return t("shell.update.versionReady", { version });
  return t(s.phase === "available" || s.phase === "idle" || s.phase === "checking" ? "shell.update.versionAvailable" : "shell.update.updateTo", { version });
}
