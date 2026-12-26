// The desktop app's own update, as the page sees it (`pill/desktop/src/update.rs`): a typed bridge over
// `window.__PILL_DESKTOP__.updater`, unavailable on the web, a PWA, the phones and an older desktop shell; and the pure
// half of what Updates and the toast say of it: how far a download has come, and why one did not go, in fixed words per
// code (`update::Fault`), never the shell's own.
//
// No page imports: the unit tests (`desktopUpdater.test.mjs`) read it as it is.

import { percent, size } from "../fleet/progress";
import { plainVersion } from "../fleet/words";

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
}

/** The shell's updater methods (`script.rs`, `updater`). Each answers the state it left, or rejects. */
export interface UpdaterApi {
  version: number;
  getState(): Promise<UpdaterState>;
  checkNow(req?: { channel?: string }): Promise<UpdaterState>;
  download(): Promise<UpdaterState>;
  cancel(): Promise<UpdaterState>;
  restartToUpdate(): Promise<UpdaterState>;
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
  };
}

/** Where a build is had by hand. */
export const DOWNLOAD_PAGE = { href: "https://pill.dev/download", value: "pill.dev/download" } as const;

/** Each code in words, as the row "Reason" says it. */
export const FAULT_WORDS: Readonly<Record<UpdaterFault, string>> = {
  offline: "No connection",
  fetch_failed: "Download failed",
  verify_failed: "Failed verification",
  no_space: "Not enough free disk space",
  no_desktop_build: "No desktop build yet",
  read_only: "Pill can't be replaced where it is",
  package_manager: "Updates with the package manager",
  signature_invalid: "Release not signed by Pill",
  expired: "Release expired",
  downgrade: "Older than this version",
  cancelled: "Cancelled",
  swap_failed: "Couldn't install",
};
/** A code's words; one this app does not know is said as plainly as can be. */
export const faultWords = (code: unknown): string => (typeof code === "string" && Object.hasOwn(FAULT_WORDS, code) ? FAULT_WORDS[code as UpdaterFault] : "Update failed");

/** A download, a check of it or a restart that is under way. */
export const underWay = (s: UpdaterState | null | undefined): boolean => s?.phase === "downloading" || s?.phase === "verifying" || s?.phase === "restarting";

/** Whether the shell has something to show: an update to take, one under way, or why one did not go. */
export const actionable = (s: UpdaterState | null | undefined): boolean => !!s && (s.phase === "available" || s.phase === "ready" || s.phase === "error" || underWay(s));

/** The bar of an update under way: its word, and its whole percent (none while Pill restarts: the bar sweeps). */
export function updaterBar(s: UpdaterState): { label: string; pct: number | null } {
  if (s.phase === "restarting") return { label: "Installing", pct: null };
  if (s.phase === "verifying") return { label: "Verifying", pct: 100 };
  // 100 is the check's to say: a download's last bytes are 99.
  const pct = s.bytes_total ? Math.min(99, percent((s.bytes_done ?? 0) / s.bytes_total)) : null;
  return { label: "Downloading", pct };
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
  if (on === "macos") return "Drag to Applications";
  return mode === "read_only" ? "Move Pill to your home folder" : "Package manager";
}

/** Why a restart was refused, by what the shell said (`update::UNPROVEN`): the update is as ready as before. */
export const restartRefused = (code: string | null): string => (code === "settling" ? "Last update still finishing" : "Update not installed");

/**
 * What the update's section is called: "{v} available" while it waits to be taken, "Update to {v}" from then on, so the
 * name stands still while the update moves; with no version known (a look that failed), "Desktop app".
 */
export function updaterTitle(s: Pick<UpdaterState, "phase" | "version">): string {
  const v = plainVersion(s.version);
  if (!v) return "Desktop app";
  if (s.phase === "ready") return `${v} ready`;
  return s.phase === "available" || s.phase === "idle" || s.phase === "checking" ? `${v} available` : `Update to ${v}`;
}
