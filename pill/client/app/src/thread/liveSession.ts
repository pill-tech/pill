// Metered integration sessions (NI-P4): a cloud simulator, a cloud browser, a vault left unlocked. What the chrome pill,
// the live preview and the screenshot strip say of them, as data: pure, so it is tested with no page. The rows are the
// hub's (`integration_session`, the Open collection); the frames are `integration_pip`, never kept on the device.
//
// Words are data, never sentences: `iOS Sim` `6m`, `Cloud Browser` `4m`, `2 iOS Sims` `6m`, `3 Live` `6m`, and
// `Stopping` while a stop is on its way. A metered session counts up from its start; a vault counts down to the moment
// it locks itself. The chrome pill says the paid cloud sessions alone: a vault is never on it (it locks itself per its
// secret lease, dec_01MABF7QFWH76ANC4TTM7CNTP8).

import { t } from "../i18n/t";
import type { Key } from "../i18n/types";
import "../i18n/catalogs/en/threadBoot";

export type SessionKind = "run_cloud_ios" | "run_cloud_android" | "browser_use_cloud" | "vault_unlock" | "sandbox_desktop" | "sandbox_android";
export type SessionState = "active" | "stopping" | "stopped" | "reaped" | "teardown_failed";

/** The fields of an `integration_session` row these screens read. */
export interface SessionRow {
  id: string;
  kind: string;
  integration_id?: string;
  thread_id?: string | null;
  project_id?: string | null;
  label?: string;
  live_url?: string | null;
  state: string;
  started_at: number;
  /** Why a stop failed, scrubbed by the hub: said in a title, never on the face. */
  error?: string | null;
  last_activity_at?: number;
  idle_ttl_ms?: number;
  expires_at?: number | null;
  frame_count?: number;
  /** A cloud sandbox's screen alone: what it runs (`windows`, `macos`, `linux`, `android`). */
  sandbox_os?: string | null;
  /** How that screen is watched: `vnc`, the provider's own viewer (`iframe`), or its pictures (`frames`). */
  live_stream_mode?: string | null;
  /** The screen's size, in pixels. */
  width?: number | null;
  height?: number | null;
  /** Who drives it (`agent`, `human`), as the hub says it: the one truth of it, never a flag kept here. */
  controller?: string | null;
  /** Whether the agent is held back while a person drives it. */
  agent_paused?: boolean | null;
}

/** One live frame of a session's screen (`IntegrationPipFrameEvent`). */
export interface PipFrame {
  session_id: string;
  thread_id?: string;
  kind: string;
  seq: number;
  timestamp_ms: number;
  mime_type: string;
  width: number;
  height: number;
  data_base64: string;
  last_action_label?: string;
  url?: string;
}

/** A frame as drawn: its picture's address and what it says. */
export interface ShownFrame {
  session: string;
  seq: number;
  at: number;
  src: string;
  width: number;
  height: number;
  label: string;
  url: string;
}

/** The kind's short name, as the chrome says it. */
export const KIND_NAME: Readonly<Record<SessionKind, string>> = {
  // The chrome's short words (spec 3.1); the popover says each session's own label (the hub's `Android Emulator`).
  get run_cloud_ios() {
    return t("threadBoot.live.iosSim");
  },
  get run_cloud_android() {
    return t("threadBoot.live.androidSim");
  },
  get browser_use_cloud() {
    return t("threadBoot.live.cloudBrowser");
  },
  get vault_unlock() {
    return t("threadBoot.live.vault");
  },
  get sandbox_desktop() {
    return t("threadBoot.live.desktop");
  },
  get sandbox_android() {
    return t("threadBoot.live.androidSim");
  },
};

/** A kind a newer hub knows and this client does not: named plainly, never dropped. */
export const kindName = (kind: string): string => KIND_NAME[kind as SessionKind] ?? t("threadBoot.live.session");

/** A cloud sandbox's screen: its row says who drives it, and the hub takes it over and hands it back. */
export const isSandboxScreen = (kind: string): boolean => kind === "sandbox_desktop" || kind === "sandbox_android";

/** What a cloud sandbox's desktop runs, as a word (never a logo); "" where the hub does not say, or for any other kind. */
export function osWord(s: Pick<SessionRow, "kind" | "sandbox_os">): string {
  if (s.kind !== "sandbox_desktop") return "";
  return s.sandbox_os === "windows" ? "Windows" : s.sandbox_os === "macos" ? "macOS" : s.sandbox_os === "linux" ? "Linux" : "";
}

/** One session's name: its kind's, and a desktop's by what it runs (`Windows Desktop`; `Desktop` where that is not said). */
export function sessionName(s: Pick<SessionRow, "kind" | "sandbox_os"> | null | undefined): string {
  if (!s) return kindName("");
  switch (osWord(s)) {
    case "Windows":
      return t("threadBoot.live.windowsDesktop");
    case "macOS":
      return t("threadBoot.live.macosDesktop");
    case "Linux":
      return t("threadBoot.live.linuxDesktop");
    default:
      return kindName(s.kind);
  }
}

/**
 * The word of the OS chip in a preview's head: only where the session's own label stands there and does not say it
 * already (the name of a session with no label says it itself).
 */
export function osChip(s: Pick<SessionRow, "kind" | "sandbox_os" | "label"> | null | undefined): string {
  const os = s ? osWord(s) : "";
  const label = s?.label?.trim() ?? "";
  return os && label && !label.toLowerCase().includes(os.toLowerCase()) ? os : "";
}

/** The kinds that run in Run Cloud's viewer: it speaks `postMessage`, and has the device's sound and its way up. */
export const isRunCloud = (kind: string): boolean => kind === "run_cloud_ios" || kind === "run_cloud_android";

/** The kinds whose screen is a phone's: drawn upright, fitted whole (`object-fit: contain`). */
export const isDevice = (kind: string): boolean => isRunCloud(kind) || kind === "sandbox_android";

/** The kinds with a live screen at all: a vault has none. */
export const hasScreen = (kind: string): boolean => kind !== "vault_unlock";

/** A vault is locked, never stopped. */
export const isVault = (kind: string): boolean => kind === "vault_unlock";

/** What the chrome pill says: the paid cloud sessions (a simulator, a browser, a kind this client does not know), never a vault. */
export const isChromeSession = (s: Pick<SessionRow, "kind">): boolean => !isVault(s.kind);

/** The rows the chrome pill and its list say, in their order. */
export const chromeSessions = <T extends Pick<SessionRow, "kind">>(rows: readonly T[]): T[] => rows.filter(isChromeSession);

/** The one action, and its word while it is on its way. */
export const actionWord = (kind: string): string => (isVault(kind) ? t("threadBoot.live.lock") : t("threadBoot.live.stop"));
export const pendingWord = (kind: string): string => (isVault(kind) ? t("threadBoot.live.locking") : t("threadBoot.live.stopping"));

/**
 * Still holding something the member pays for or left open: shown. A stop that failed stays shown (the provider may
 * still bill), with its action enabled to stop it again; stopped and reaped are gone (the hub sends them `Gone`).
 */
export const isLive = (s: Pick<SessionRow, "state">): boolean => s.state === "active" || s.state === "stopping" || s.state === "teardown_failed";

/** A stop the provider did not take: the session may still run. */
export const isFailed = (s: Pick<SessionRow, "state">): boolean => s.state === "teardown_failed";

/** The token a failed session shows beside its timer. In English; `failedWord` is what is drawn. */
export const FAILED_WORD = "Failed";
export const failedWord = (): string => t("threadBoot.live.failed");

/**
 * The stops pressed and still on their way: a press holds only while the row is in the state it was pressed in. The
 * row moving on (to `stopping`, or back to `teardown_failed` after a try) ends it at once.
 */
export function pendingIds(rows: readonly SessionRow[], pressed: ReadonlyMap<string, string>): Set<string> {
  const out = new Set<string>();
  for (const r of rows) if (pressed.get(r.id) === r.state) out.add(r.id);
  return out;
}

/** Whether a session's action is on its way: pressed, or the hub stopping it (a failed one may be stopped again). */
export const isPending = (s: SessionRow, pending: ReadonlySet<string>): boolean => pending.has(s.id) || s.state === "stopping";

/** The live sessions, oldest first (the chrome's timer is the longest running), each once. */
export function liveSessions(rows: readonly SessionRow[]): SessionRow[] {
  const seen = new Set<string>();
  return rows
    .filter((r) => r && typeof r.id === "string" && isLive(r) && !seen.has(r.id) && (seen.add(r.id), true))
    .sort((a, b) => (a.started_at || 0) - (b.started_at || 0) || a.id.localeCompare(b.id));
}

/** A thread's live sessions with a screen, oldest first. */
export function threadScreens(rows: readonly SessionRow[], thread: string): SessionRow[] {
  return liveSessions(rows).filter((r) => r.thread_id === thread && hasScreen(r.kind));
}

/** A span as the chrome says it: `0m` to `59m`, then `1h 4m`; never negative. */
export function spanWords(ms: number): string {
  const m = Math.max(0, Math.floor((Number.isFinite(ms) ? ms : 0) / 60_000));
  if (m < 60) return t("threadBoot.media.spanM", { m: String(m) });
  const h = Math.floor(m / 60);
  const r = m % 60;
  return r ? t("threadBoot.media.spanHm", { h: String(h), m: String(r) }) : t("threadBoot.media.spanH", { h: String(h) });
}

/** A session's timer: a vault's time left until it locks itself, else how long it has run. */
export function timerOf(s: SessionRow, now: number): string {
  if (isVault(s.kind) && typeof s.expires_at === "number" && s.expires_at > 0) return spanWords(s.expires_at - now);
  return spanWords(now - (s.started_at || now));
}

/** The time the timer moves on next: a minute's edge, so a ticking clock wakes once a minute, never every second. */
export function nextTick(s: SessionRow, now: number): number {
  const from = isVault(s.kind) && typeof s.expires_at === "number" ? s.expires_at : s.started_at || now;
  const into = (((now - from) % 60_000) + 60_000) % 60_000;
  return 60_000 - into || 60_000;
}

/** The name of one session in the chrome, never counted (`iOS Sim`, `Windows Desktop`, `Vault`, `Session`). */
export function chromeName(s: Pick<SessionRow, "kind" | "sandbox_os">): string {
  return sessionName(s);
}

/** Each kind's plural, as a count of several of one kind says it. */
const KIND_PLURAL = {
  run_cloud_ios: "threadBoot.live.iosSims",
  run_cloud_android: "threadBoot.live.androidSims",
  browser_use_cloud: "threadBoot.live.browsers",
  vault_unlock: "threadBoot.live.vaults",
  sandbox_desktop: "threadBoot.live.desktops",
  sandbox_android: "threadBoot.live.androidSims",
} as const satisfies Record<SessionKind, Key>;

/**
 * What several sessions are called together: all of one plural by it (`2 iOS Sims`, `3 Browsers`, `2 Desktops` of any
 * OS, an Android phone of either provider's `2 Android Sims`), phones of both kinds as `2 Devices`, anything mixed (or a
 * kind this client does not know) as `3 Live`. One alone is its own name.
 */
export function summaryName(live: readonly Pick<SessionRow, "kind" | "sandbox_os">[]): string {
  const n = live.length;
  const many = String(n);
  if (n === 0) return "";
  if (n === 1) return chromeName(live[0]!);
  const plurals = new Set(live.map((s) => KIND_PLURAL[s.kind as SessionKind] as (typeof KIND_PLURAL)[SessionKind] | undefined));
  const [plural] = plurals;
  if (plurals.size === 1 && plural) return t(plural, { n: many });
  if (live.every((s) => isDevice(s.kind))) return t("threadBoot.live.devices", { n: many });
  return t("threadBoot.live.live", { n: many });
}

/** A kind's outline icon: a phone for a simulator, a globe for a browser, a lock for a vault, a cloud for any other. */
export function sessionKindIcon(kind: string): "i-phone" | "i-globe" | "i-lock" | "i-cloud" {
  if (isDevice(kind)) return "i-phone";
  if (kind === "browser_use_cloud") return "i-globe";
  if (isVault(kind)) return "i-lock";
  return "i-cloud";
}

/** The icon of several together: all phones a phone, all browsers a globe, all desktops a cloud, all vaults a lock, a mix the layers. */
export function summaryIcon(live: readonly Pick<SessionRow, "kind">[]): "i-phone" | "i-globe" | "i-lock" | "i-cloud" | "i-layers" {
  if (!live.length) return "i-cloud";
  if (live.length === 1) return sessionKindIcon(live[0]!.kind);
  if (live.every((s) => isDevice(s.kind))) return "i-phone";
  const kinds = new Set(live.map((s) => s.kind));
  if (kinds.size === 1) {
    const one = sessionKindIcon(live[0]!.kind);
    if (one !== "i-cloud" || live[0]!.kind === "sandbox_desktop") return one;
  }
  return "i-layers";
}

/** The list's one action for all of them, and its word on its way: `Lock all` when every one is a vault. */
export function bulkWords(live: readonly Pick<SessionRow, "kind">[]): { action: string; pending: string } {
  const vaults = live.length > 0 && live.every((s) => isVault(s.kind));
  return vaults ? { action: t("threadBoot.live.lockAll"), pending: t("threadBoot.live.locking") } : { action: t("threadBoot.live.stopAll"), pending: t("threadBoot.live.stopping") };
}

/** What the chrome pill says: one session by its name and its timer; more by what they are together. */
export interface ChromeSummary {
  count: number;
  name: string;
  timer: string;
  /** Its leading outline icon (`summaryIcon`). */
  icon: string;
  /** One session alone: its action (in its thread, never on the pill). Several: the list holds each one's. */
  action: string | null;
  /** The list's action for all of them (`Stop all`, `Lock all`) and its word while it is on its way. */
  bulk: string;
  bulkPending: string;
  pending: boolean;
  /** How many stops failed: one alone says `Failed`; several say it in the list. */
  failed: number;
  single: SessionRow | null;
}

export function chromeSummary(rows: readonly SessionRow[], now: number, pending: ReadonlySet<string> = new Set()): ChromeSummary | null {
  // A vault never counts, even from a hub that still sends one to the chrome.
  const live = chromeSessions(rows);
  if (!live.length) return null;
  const bulk = bulkWords(live);
  const name = summaryName(live);
  const icon = summaryIcon(live);
  if (live.length === 1) {
    const s = live[0]!;
    return { count: 1, name, timer: timerOf(s, now), icon, action: actionWord(s.kind), bulk: bulk.action, bulkPending: bulk.pending, pending: isPending(s, pending), failed: isFailed(s) ? 1 : 0, single: s };
  }
  const oldest = live.reduce((a, b) => ((b.started_at || 0) < (a.started_at || 0) ? b : a));
  const metered = live.filter((s) => !isVault(s.kind));
  return {
    count: live.length,
    name,
    timer: timerOf(metered.length ? metered.reduce((a, b) => ((b.started_at || 0) < (a.started_at || 0) ? b : a)) : oldest, now),
    icon,
    action: null,
    bulk: bulk.action,
    bulkPending: bulk.pending,
    pending: live.every((s) => isPending(s, pending)),
    failed: live.filter(isFailed).length,
    single: null,
  };
}

/** One row of the multi-session popover: its icon, its label over its kind and timer, its action; its body opens its thread. */
export interface PopRow {
  id: string;
  kind: string;
  /** The session's own label (`Expo app on iPhone 16 Pro`), else its kind's name. */
  name: string;
  /** Its kind's short name, the second line's token (`iOS Sim`, `Cloud Browser`). */
  kindWord: string;
  icon: string;
  timer: string;
  action: string;
  pending: boolean;
  failed: boolean;
  /** The scrubbed reason a stop failed, for a title alone. */
  error: string;
  thread: string | null;
  project: string | null;
}

export function popRows(live: readonly SessionRow[], now: number, pending: ReadonlySet<string> = new Set()): PopRow[] {
  return chromeSessions(live).map((s) => {
    return {
      id: s.id,
      kind: s.kind,
      name: (typeof s.label === "string" && s.label.trim()) || sessionName(s),
      kindWord: sessionName(s),
      icon: sessionKindIcon(s.kind),
      timer: timerOf(s, now),
      action: actionWord(s.kind),
      pending: isPending(s, pending),
      failed: isFailed(s),
      error: typeof s.error === "string" ? s.error.slice(0, 240) : "",
      thread: typeof s.thread_id === "string" && s.thread_id ? s.thread_id : null,
      project: typeof s.project_id === "string" && s.project_id ? s.project_id : null,
    };
  });
}

/**
 * An address the member may open in a new tab: `https://` alone, with a host, no credentials in it. Anything else
 * (`http:`, `javascript:`, `data:`, a `ws://` CDP line) is none, so no link is drawn.
 */
export function safeLiveUrl(raw: unknown): string | null {
  if (typeof raw !== "string" || raw.length > 2048) return null;
  const t = raw.trim();
  if (!/^https:\/\//i.test(t)) return null;
  try {
    const u = new URL(t);
    if (u.protocol !== "https:" || !u.hostname || u.username || u.password) return null;
    // A browser's control line is never a live view (as the hub refuses it): a `cdp…` host, DevTools, Browser Use's
    // connect host.
    const host = u.hostname.toLowerCase();
    const labels = host.split(".");
    if (labels.some((l) => l.startsWith("cdp") || l.includes("devtools"))) return null;
    if (labels[0] === "connect" && (host === "connect.browser-use.com" || host.endsWith(".browser-use.com"))) return null;
    if (/\/(devtools|cdp)(\/|$)/i.test(u.pathname)) return null;
    return u.href;
  } catch {
    return null;
  }
}

/** The picture types a frame may carry: anything else draws nothing. */
export const FRAME_TYPES: readonly string[] = ["image/png", "image/jpeg", "image/webp"];
const B64 = /^[A-Za-z0-9+/]+={0,2}$/;

/** A frame's picture as an address the page draws (a `data:` URL of an allowed type), or none. */
export function frameSrc(f: Pick<PipFrame, "mime_type" | "data_base64">): string | null {
  if (!FRAME_TYPES.includes(f.mime_type) || typeof f.data_base64 !== "string" || !f.data_base64 || !B64.test(f.data_base64)) return null;
  return `data:${f.mime_type};base64,${f.data_base64}`;
}

/** A frame as drawn, or none when its picture cannot be. */
export function shownFrame(f: PipFrame): ShownFrame | null {
  const src = frameSrc(f);
  if (!src || !f.session_id) return null;
  return {
    session: f.session_id,
    seq: Number(f.seq) || 0,
    at: Number(f.timestamp_ms) || 0,
    src,
    width: Math.max(1, Number(f.width) || 1),
    height: Math.max(1, Number(f.height) || 1),
    label: typeof f.last_action_label === "string" ? f.last_action_label.slice(0, 120) : "",
    url: safeLiveUrl(f.url) ?? "",
  };
}

/** The newest frame wins: a frame for another session, or not newer than the last drawn, is dropped. */
export function nextPip(last: ShownFrame | null, f: PipFrame, session: string): ShownFrame | null {
  if (f.session_id !== session) return null;
  if (last && Number(f.seq) <= last.seq) return null;
  return shownFrame(f);
}

/** The most frames a session's strip keeps in memory (the hub's own store keeps as many). */
export const STRIP_MOST = 40;

/**
 * How many screenshots a session has, as `Screenshots (N)` says it: the hub's count (`frame_count`, held to what the
 * strip keeps) or the frames here, whichever is more. The preview reads the newest alone, so the frames here undercount.
 */
export function screenshotCount(loaded: number, frameCount: number | null | undefined, full = false): number {
  // The strip has read the hub's own frames: what is here is the count (the hub's may say more than it still keeps, after
  // a restart or its byte cap).
  if (full) return Math.max(0, loaded);
  const hub = Math.min(Math.max(0, Math.floor(Number(frameCount) || 0)), STRIP_MOST);
  return Math.max(Math.max(0, loaded), hub);
}

/**
 * What a read of a session's frames does: `join` the read on its way when it reads as many or more, `skip` when as many
 * were read already and the view asks nothing fresh, `after` a smaller read on its way ends, else `read` now. A view
 * coming up asks fresh (`fresh`): frames taken while the member was away are read, never a stale screen.
 */
export function readPlan(done: number, going: number | null, limit: number, fresh: boolean): "join" | "skip" | "after" | "read" {
  if (going !== null && going >= limit) return "join";
  if (!fresh && done >= limit) return "skip";
  return going !== null ? "after" : "read";
}

/**
 * How long the page must have been hidden before its return reads an open strip's frames again: a glance at another
 * tab misses nothing (a desktop's line hears frames while hidden), a phone put away for longer may have.
 */
export const AWAY_READ_MS = 5_000;

/**
 * Whether an open strip reads its frames again as the page is shown: only after it was hidden (`hiddenAt`) for at
 * least `AWAY_READ_MS`. Never when it was not seen to go (`null`), nor on a clock that went back.
 */
export function readOnReturn(hiddenAt: number | null, now: number): boolean {
  return hiddenAt !== null && Number.isFinite(hiddenAt) && now - hiddenAt >= AWAY_READ_MS;
}

/**
 * How long a finished read of a session's frames answers a wake on the same line: a return and the catch-up a moment
 * after it (or two signals of one return) read the strip's frames once.
 */
export const WAKE_FRESH_MS = 3_000;

/** A finished read of a session's frames: when it ended, how many it read, and the line it went on (`link`). */
export interface FreshRead {
  at: number;
  limit: number;
  line: number;
}

/**
 * What a wake (a catch-up, or the page or the app coming back) does with an open strip's frames: `wait` while the line
 * is not caught up (its catch-up reads them, once), `skip` when a read of as many ended on this same line within
 * `WAKE_FRESH_MS`, else `read`. A read on a line that has since gone never answers the next one's catch-up; a clock
 * that went back never skips.
 */
export function wakePlan(caughtUp: boolean, last: FreshRead | null | undefined, limit: number, line: number, now: number): "read" | "skip" | "wait" {
  if (!caughtUp) return "wait";
  if (last && last.line === line && last.limit >= limit && Number.isFinite(last.at) && now >= last.at && now - last.at < WAKE_FRESH_MS) return "skip";
  return "read";
}

/**
 * The read a session keeps after one of `limit` frames ended `now` on `line`: a larger read on the same line a moment
 * before is kept as it was (never stamped anew by a smaller one, so its window never stretches).
 */
export function freshRead(was: FreshRead | null | undefined, limit: number, line: number, now: number): FreshRead {
  if (was && was.line === line && was.limit > limit && now >= was.at && now - was.at < WAKE_FRESH_MS) return was;
  return { at: now, limit, line };
}

/**
 * Whether a live frame came after one or more the line never brought: its `seq` past the one after the newest here
 * (none here: past the first). The strip reads the hub's frames again to fill the gap.
 */
export function hasSeqGap(lastSeq: number | null, nextSeq: number): boolean {
  return Number.isFinite(nextSeq) && nextSeq > (lastSeq ?? 0) + 1;
}

/**
 * The frames a strip is missing: from the first the line never brought to the newest it heard past them, and how far a
 * hole read fell short of the first (`short`: the hub had moved on while it was out), carried into the next one.
 */
export interface Gap {
  first: number;
  newest: number;
  short?: number;
}

/** A gap heard (`lastSeq` here, `nextSeq` come) joined to the one still open: its first missing kept, its newest moved on. */
export function addGap(was: Gap | null | undefined, lastSeq: number | null, nextSeq: number): Gap {
  const first = (lastSeq ?? 0) + 1;
  const gap: Gap = { first: was ? Math.min(was.first, first) : first, newest: was ? Math.max(was.newest, nextSeq) : nextSeq };
  return was?.short ? { ...gap, short: was.short } : gap;
}

/**
 * A gap after a hole read that fell short of its first missing frame (`minSeq` past it): the shortfall added to what the
 * next one reads, so a hub that keeps moving on while a read is out is caught in one more read, never by growing to 40.
 */
export function shortGap(gap: Gap, minSeq: number): Gap {
  const missed = Math.max(0, minSeq - gap.first);
  return missed ? { ...gap, short: (gap.short ?? 0) + missed } : gap;
}

/**
 * How many frames fill a gap: from its first missing to the newest heard here, with one more at each end (the hub's
 * newest may have moved on) and what the last hole read fell short by (`short`), never under 2 nor over the strip's 40.
 * Never the whole strip for a hole of a few frames.
 */
export function gapLimit(gap: Gap, newestHere: number | null): number {
  const newest = Math.max(gap.newest, newestHere ?? 0);
  return Math.min(STRIP_MOST, Math.max(2, newest - gap.first + 2 + (gap.short ?? 0)));
}

/**
 * Whether a read filled the gap open now: it reached back to the gap's first missing frame (or read the strip's 40,
 * all the hub keeps) and up to the newest the gap heard (as it was when the read went, or as far as the read came).
 */
export function gapCovered(atStart: Gap | null | undefined, now: Gap, limit: number, minSeq: number | null, maxSeq: number): boolean {
  const back = limit >= STRIP_MOST || (minSeq !== null && minSeq <= now.first);
  return back && now.newest <= Math.max(atStart?.newest ?? 0, maxSeq);
}

/**
 * The live gap reads' pace for a session: when the last one went and how long the next waits. The first goes at once;
 * while gaps keep coming (a line slower than the frames) each wait doubles, from `GAP_READ_MS` to `GAP_READ_MOST_MS`,
 * so a slow line never spends itself re-reading frames; a return or a catch-up reads as it always does. A read that is
 * not a gap's (the strip opening, a catch-up, a restore, a return to a strip not read in full) starts the pace anew, and
 * so does a clean recovery that has lasted (`calmAfterPip`): never sooner than `GAP_READ_MS` after the hole read.
 */
export interface GapPace {
  at: number;
  wait: number;
}
export const GAP_READ_MS = 30_000;
export const GAP_READ_MOST_MS = 5 * 60_000;

/** How long until a live gap read may go: 0 now. A clock that went back waits for nothing. */
export function gapReadWait(pace: GapPace | null | undefined, now: number): number {
  if (!pace || !Number.isFinite(pace.at) || now < pace.at) return 0;
  return Math.max(0, pace.at + pace.wait - now);
}

/** The pace after a live gap read goes `now`: doubled while gaps kept coming (within twice the last wait), else anew. */
export function nextGapPace(pace: GapPace | null | undefined, now: number): GapPace {
  const coming = !!pace && now >= pace.at && now - pace.at < pace.wait * 2;
  return { at: now, wait: coming ? Math.min(pace!.wait * 2, GAP_READ_MOST_MS) : GAP_READ_MS };
}

/**
 * How many live frames in order, each the one after the newest here, and for how long (`GAP_READ_MS`, counted from the
 * hole read that covered its gap at the first try, no shortfall carried) let a session's pace go: the line is well
 * again, so the next gap reads at once, never after a wait left over from a congested spell. Both, never frames alone:
 * a line a little slower than the frames loses one in a few, steadily, and its pace must keep doubling.
 */
export const CALM_PIPS = 3;

/** A clean recovery watched: the frames in order since its hole read covered (`count`), and when that was (`since`). */
export interface Calm {
  count: number;
  since: number;
}

/**
 * A live frame heard `now` while a clean recovery is watched (none: nothing watched). A gap, or one still open, ends the
 * watch; once `CALM_PIPS` frames came in order and `GAP_READ_MS` went by since the hole read, it ends and lets the pace
 * go, so a hole read never goes sooner than the pace's first wait. A clock that went back counts the calm from `now`.
 */
export function calmAfterPip(calm: Calm | null | undefined, gap: boolean, now: number): { calm: Calm | null; relax: boolean } {
  if (!calm || gap) return { calm: null, relax: false };
  const count = calm.count + 1;
  if (!Number.isFinite(calm.since) || now < calm.since) return { calm: { count, since: now }, relax: false };
  if (count >= CALM_PIPS && now - calm.since >= GAP_READ_MS) return { calm: null, relax: true };
  return { calm: { count, since: calm.since }, relax: false };
}

/**
 * How long after a return (a `back` page signal) a gap's live read is still that return's own, read at once once: a
 * phone's web view drains the frames it held after the app's `resumed` (or the page's `shown`) said it came back, so
 * the gap the drain shows is the return's, never a glance's.
 */
export const RETURN_JOIN_MS = 5_000;

/** Whether `now` is within `RETURN_JOIN_MS` of the return at `backAt` (none: no return). A clock that went back: no. */
export function inReturn(backAt: number | null | undefined, now: number): boolean {
  return typeof backAt === "number" && Number.isFinite(backAt) && now >= backAt && now - backAt < RETURN_JOIN_MS;
}

/**
 * The frames a read of the hub's newest (fewer than the strip's 40) shows were never heard: from the one after the
 * newest here (`newestHere`) to the oldest it read (`minRead`), when it is past that one. None when they meet, when
 * nothing is here, or nothing was read. A burst the hub dropped from a slow line, with no later frame to show its
 * gap, is found this way.
 */
export function tailGap(newestHere: number | null, minRead: number | null): { lastSeq: number; nextSeq: number } | null {
  if (newestHere === null || minRead === null || !Number.isFinite(newestHere) || !Number.isFinite(minRead)) return null;
  return hasSeqGap(newestHere, minRead) ? { lastSeq: newestHere, nextSeq: minRead } : null;
}

/**
 * What the page and the app say as they go and come back: `hidden` (the page hidden or put away, `pagehide`), `shown`
 * (shown again), `focus` (the window focused), `restored` (shown from the back-forward cache, `pageshow` with
 * `persisted`: frozen there, it heard nothing) and `resumed` (the iOS or Android app back to the front,
 * `platform.onResume`, which a phone's web view may say late or not at all with `visibilitychange`).
 */
export type PageSignal = "hidden" | "shown" | "focus" | "restored" | "resumed";

/** Since when the page was away, as seen here (`null`: not seen to go). */
export interface AwayState {
  hiddenAt: number | null;
}

/**
 * What a page signal does: the away state after it, and whether it is a return to read an open strip's frames for.
 * Only after a hide seen here, as long as `readOnReturn` says: `shown`, `focus` and `resumed` alike (a glance, a window
 * focused that was never hidden, or the app's own resume after a sheet over it — Control Center, Face ID, a permission
 * prompt — reads nothing). Only `restored` reads with no hide seen: frozen in the back-forward cache, it heard nothing.
 */
export function pageSignal(state: AwayState, signal: PageSignal, now: number): { state: AwayState; back: boolean } {
  if (signal === "hidden") return { state: { hiddenAt: state.hiddenAt ?? now }, back: false };
  if (signal === "restored") return { state: { hiddenAt: null }, back: true };
  if (state.hiddenAt === null) return { state, back: false };
  return { state: { hiddenAt: null }, back: readOnReturn(state.hiddenAt, now) };
}

/**
 * The sessions whose frames go: those named before and named no longer. Nothing while the rows have not loaded (a
 * list's first snapshot is empty), so a second view of the rows coming up never takes another's frames.
 */
export function goneIds(before: ReadonlySet<string>, now: readonly string[], loaded: boolean): string[] {
  if (!loaded) return [];
  const here = new Set(now);
  return [...before].filter((id) => !here.has(id));
}

/** A session's strip: the frames read and those that came since, by `seq`, each once, the newest `STRIP_MOST`. */
export function mergeFrames(kept: readonly ShownFrame[], more: readonly ShownFrame[]): ShownFrame[] {
  const by = new Map<number, ShownFrame>();
  for (const f of kept) by.set(f.seq, f);
  for (const f of more) by.set(f.seq, f);
  return [...by.values()].sort((a, b) => a.seq - b.seq).slice(-STRIP_MOST);
}

/** A frame's number, by its `seq` (so it never shifts as the strip's window rolls): `#01`, `#12`. */
export const frameNo = (seq: number): string => `#${String(Math.max(0, Math.floor(Number(seq) || 0))).padStart(2, "0")}`;

/** The most bytes of frames kept in memory across every session (the hub's own store keeps as much). */
export const FRAMES_BYTES_MOST = 32 * 1024 * 1024;

/**
 * Frames held to `most` bytes across sessions: the oldest frames go first, never a session's newest (its live
 * picture). Returns the sessions whose lists changed.
 */
export function capFrames(by: Map<string, ShownFrame[]>, most = FRAMES_BYTES_MOST): string[] {
  let total = 0;
  for (const list of by.values()) for (const f of list) total += f.src.length;
  const changed = new Set<string>();
  while (total > most) {
    let oldest: { session: string; at: number } | null = null;
    for (const [session, list] of by) {
      if (list.length < 2) continue;
      const f = list[0]!;
      if (!oldest || f.at < oldest.at) oldest = { session, at: f.at };
    }
    if (!oldest) break;
    const list = by.get(oldest.session)!;
    total -= list[0]!.src.length;
    by.set(oldest.session, list.slice(1));
    changed.add(oldest.session);
  }
  return [...changed];
}

/** A frame's time of day, `14:02:07`, in the page's own zone (the hub's timestamp, never its age). */
export function clockOf(ms: number, tz?: string): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  const d = new Date(ms);
  try {
    return new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false, ...(tz ? { timeZone: tz } : {}) }).format(d);
  } catch {
    return d.toISOString().slice(11, 19);
  }
}

/** The strip's selection after a key: Up is older, Down is newer, held to the strip's ends. */
export function stepSelection(at: number, count: number, key: string): number {
  if (count <= 0) return -1;
  const i = at < 0 ? count - 1 : at;
  if (key === "ArrowUp") return Math.max(0, i - 1);
  if (key === "ArrowDown") return Math.min(count - 1, i + 1);
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return i;
}

// ── The floating Tile's drag (shared by the computer use preview and the live session preview) ──────────────────────

/** The least room kept between a dragged Tile and its pane's edges. */
export const DRAG_EDGE = 8;

export interface Offset {
  x: number;
  y: number;
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/**
 * The offset a dragged Tile may take: its box moved by `want`, held inside `bounds` with `edge` px kept on every side.
 * `box` is where the Tile stands at no offset (its docked place). A pane smaller than the Tile keeps it at the start
 * edge (left and top), never past it.
 */
export function clampDrag(want: Offset, box: Box, bounds: Box, edge = DRAG_EDGE): Offset {
  const minX = bounds.left + edge - box.left;
  const maxX = bounds.left + bounds.width - edge - (box.left + box.width);
  const minY = bounds.top + edge - box.top;
  const maxY = bounds.top + bounds.height - edge - (box.top + box.height);
  const hold = (v: number, lo: number, hi: number) => (hi < lo ? lo : Math.min(hi, Math.max(lo, v)));
  const x = Math.round(hold(Number.isFinite(want.x) ? want.x : 0, minX, maxX));
  const y = Math.round(hold(Number.isFinite(want.y) ? want.y : 0, minY, maxY));
  return { x: Object.is(x, -0) ? 0 : x, y: Object.is(y, -0) ? 0 : y };
}

/** A move under this many px is a click, never a drag. */
export const DRAG_SLOP = 4;

/** Whether a pointer moved far enough from where it went down to start a drag. */
export const dragStarted = (dx: number, dy: number): boolean => Math.hypot(dx, dy) >= DRAG_SLOP;

/** The Tile is docked: no offset at all. */
export const docked = (o: Offset | null | undefined): boolean => !o || (o.x === 0 && o.y === 0);

// ── A session's live view, framed (Browser Use's 60fps viewer, a Run Cloud simulator's live H.264 stream) ──────────────

/** The one origin Browser Use's live view may be framed from: its own viewer. Exact, no other of its hosts. */
export const LIVE_BROWSER_ORIGIN = "https://live.browser-use.com";
const LIVE_BROWSER_HOST = "live.browser-use.com";

/**
 * Run Cloud's simulator viewers: one fleet host each, exactly one label under `run.cloud` (`ios-prod-20.run.cloud`,
 * `android-prod-3.run.cloud`) of lower-case letters, digits and dashes, ending with a letter or a digit. Never
 * `run.cloud`, `api.`, `mcp.`, `docs.`, `dl.`, a build host (`…-box`) or a label under another. As the hub's own
 * `pill_proto::run_cloud_viewer_host`.
 */
const RUN_CLOUD_VIEWER = /^(ios|android)-[a-z0-9-]*[a-z0-9]\.run\.cloud$/;

/** Whether a host is one of Run Cloud's simulator viewers. */
export function isRunCloudViewerHost(host: unknown): boolean {
  if (typeof host !== "string") return false;
  const h = host.toLowerCase();
  return RUN_CLOUD_VIEWER.test(h) && !h.slice(0, -".run.cloud".length).endsWith("-box");
}

/** The one host a cloud sandbox's own viewer may be framed from: instabox.sh's, exactly (`pill_proto::SANDBOX_VIEWER_HOST`). */
const SANDBOX_VIEWER_HOST = "dashboard.instabox.sh";
/**
 * The whole address of one, and nothing else: a sandbox's id, and what signs its viewer in as the fragment. A query, a
 * port, a sign-in, a path past the id or another switch is refused, never dropped (`pill_proto::sandbox_viewer_url`).
 */
const SANDBOX_VIEWER = /^https:\/\/dashboard\.instabox\.sh\/desktop\/[A-Za-z0-9_-]{1,160}#token=[A-Za-z0-9\-_.~+/=%]+$/;

/** Whose viewer an address is: Browser Use's, Run Cloud's, a cloud sandbox's, or none. */
export type LiveProvider = "browser_use" | "run_cloud" | "sandbox";

/** Whose viewer a kind of session is framed in; none for one that is never framed. */
export function providerOfKind(kind: string): LiveProvider | null {
  return isRunCloud(kind) ? "run_cloud" : isSandboxScreen(kind) ? "sandbox" : kind === "browser_use_cloud" ? "browser_use" : null;
}
export function liveProviderOf(url: unknown): LiveProvider | null {
  if (typeof url !== "string" || !url) return null;
  try {
    const host = new URL(url).hostname.toLowerCase();
    if (host === LIVE_BROWSER_HOST) return "browser_use";
    if (isRunCloudViewerHost(host)) return "run_cloud";
    if (host === SANDBOX_VIEWER_HOST) return "sandbox";
  } catch {
    // Not an address.
  }
  return null;
}

export interface EmbedOpts {
  /** Taken over: the member drives it (no `readOnly`, no `ui` set here). Watched: `readOnly=true&ui=false`. */
  interactive: boolean;
  /** Fitted whole to a small stage (`fit=1`): a phone, a Tile, a fold. */
  fit?: boolean;
}

/**
 * What connects Browser Use's viewer in its fragment (its v4 API's `#wss=…`), as written; empty where there is none, or
 * a second `#` follows. As the hub's own `pill_proto::live_embed_url`.
 */
function viewerFragment(hash: string): string {
  const f = hash.replace(/^#/, "");
  if (f.includes("#")) return "";
  const wss = f.split("&").find((p) => p.startsWith("wss=")) ?? "";
  return wss === "wss=" ? "" : wss;
}

/**
 * Browser Use's viewer's own switches on an address already held to its origin: watch-only or taken over, fitted or
 * not. Run Cloud's viewer is never given these (its stream is watched or taken over by the frame's own permissions).
 * Of its fragment, what connects it alone (`viewerFragment`): the viewer reads its switches there too, over these.
 */
export function embedParams(u: URL, opts: EmbedOpts): string {
  const q = u.searchParams;
  if (opts.interactive) {
    q.delete("readOnly");
    q.delete("ui");
  } else {
    q.set("readOnly", "true");
    q.set("ui", "false");
  }
  if (opts.fit) q.set("fit", "1");
  u.hash = viewerFragment(u.hash);
  return u.href;
}

/**
 * Run Cloud's embed switch (`embed=1`), its signed query kept byte for byte (never decoded and written again, so its
 * token reads exactly as Run Cloud signed it): `embed` set where it is, added at the end where it is not.
 */
export function runCloudEmbedParams(u: URL): string {
  const parts = u.search.replace(/^\?/, "").split("&").filter((p) => p !== "");
  const at = parts.findIndex((p) => p === "embed" || p.startsWith("embed="));
  if (at >= 0) parts[at] = "embed=1";
  else parts.push("embed=1");
  return `${u.origin}${u.pathname}?${parts.join("&")}`;
}

/**
 * A session's whole live view as a frame may load it, none for anything else (so nothing is framed): no sign-in, no
 * port, nothing past 2048 characters, never a DevTools or CDP path or a backslash, its fragment dropped but for what
 * connects it, on one of three kinds of host:
 *
 * - Browser Use's viewer, `https://live.browser-use.com` alone, what connects it kept (`#wss=…`, or `?wss=…` in its
 *   query) and its switches set (`embedParams`);
 * - a Run Cloud simulator's signed viewer (`isRunCloudViewerHost`), with its signed query (`?device=…&token=…`; one
 *   without connects to nothing, so it is none), `embed=1` added and nothing else (never `readOnly`, `ui` or `fit`);
 * - a cloud sandbox's own viewer, as given (`SANDBOX_VIEWER`): whether it takes input is the address's own, so it is
 *   given no switch.
 *
 * The address is a bearer one: held in memory alone (never a row, the disk or a log).
 */
export function liveEmbedUrl(raw: unknown, opts: EmbedOpts): string | null {
  if (typeof raw !== "string") return null;
  const t = raw.trim();
  if (!t || t.length > 2048 || /[\s\u0000-\u001f\u007f\\]/.test(t)) return null;
  if (SANDBOX_VIEWER.test(t)) return t;
  const m = /^https:\/\/([^/?#]*)/i.exec(t);
  // Read off the text itself: `URL` drops a default port (`:443`) and would hide it.
  if (!m || m[1]!.includes("@") || m[1]!.includes(":")) return null;
  try {
    const u = new URL(t);
    if (u.protocol !== "https:" || u.username || u.password || u.port) return null;
    const path = u.pathname.toLowerCase();
    if (path.includes("/devtools/") || path.includes("/cdp")) return null;
    const host = u.hostname.toLowerCase();
    if (host === LIVE_BROWSER_HOST) return embedParams(u, opts);
    if (isRunCloudViewerHost(host) && u.search.length > 1) return runCloudEmbedParams(u);
    return null;
  } catch {
    return null;
  }
}

/** The exact origin a framed live view's messages must come from, and are sent to (never `"*"`): none for no view. */
export function liveEmbedOrigin(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    return new URL(url).origin;
  } catch {
    return null;
  }
}

/** The provider whose live view a page's policy refused (`securitypolicyviolation`): its frame or child source. */
export function refusedProvider(e: { violatedDirective?: string; effectiveDirective?: string; blockedURI?: string } | null | undefined): LiveProvider | null {
  if (!e) return null;
  const directive = String(e.effectiveDirective || e.violatedDirective || "");
  if (!/^(frame|child)-src/.test(directive)) return null;
  return liveProviderOf(String(e.blockedURI || ""));
}

/**
 * Whether a page's policy refused the live view at `url`'s provider (`securitypolicyviolation`): its frame or child
 * source, a host of the same provider. One provider's refusal never takes the other's view down.
 */
export function refusesLiveFrame(e: Parameters<typeof refusedProvider>[0], url: string | null | undefined): boolean {
  const refused = refusedProvider(e);
  return refused !== null && refused === liveProviderOf(url);
}

/** A whole live view heard (`integration_session_live_url`, or a read's `live_url`): the newer `seq` wins, an older is dropped unless read. */
export function nextLiveUrl(last: { seq: number; url: string } | undefined, seq: unknown, url: unknown, read = false): { seq: number; url: string } | null {
  if (typeof url !== "string" || !url) return null;
  const n = Number(seq) || 0;
  // A read (`integration_session_frames`) is what the hub holds now, whatever number it has: a hub started anew counts
  // again from where its own clock says.
  if (last && n < last.seq && !read) return null;
  if (last && n === last.seq && last.url === url) return null;
  return { seq: n, url };
}

/**
 * How long a live view heard before its session's row is held for the row to come, and how many at most: the line hands
 * a view on as it comes, the row only once the device's copy has kept it.
 */
export const EARLY_LIVE_MS = 15_000;
export const EARLY_LIVE_MOST = 16;

/** Of the live views no row has named yet (when each was heard, oldest first), those let go now: too old, or too many. */
export function staleEarly(early: ReadonlyMap<string, number>, now: number): string[] {
  let over = early.size - EARLY_LIVE_MOST;
  // A clock that went back never holds one longer.
  return [...early].filter(([, at]) => over-- > 0 || now < at || now - at >= EARLY_LIVE_MS).map(([id]) => id);
}

/** The waits between reads for a live view the hub has not given yet: these alone, then no more until the line is back. */
export const LIVE_RETRY_MS: readonly number[] = [1_000, 2_000, 4_000, 8_000];

/** The wait before the next of them, `tries` made already; none once they are spent. */
export function liveRetryWait(tries: number): number | null {
  return LIVE_RETRY_MS[tries] ?? null;
}

/**
 * Whether a session should have a live view's address and has none here: it runs, its provider streams it (Run Cloud,
 * Browser Use, a cloud sandbox shown in its provider's viewer: one shown by VNC has no address), none is `held`, and its
 * viewer has not said it is over (`dead`: only a new address, which the hub sends, takes its place).
 */
export function lacksLiveView(s: Pick<SessionRow, "kind" | "state" | "live_stream_mode"> | null | undefined, held: boolean, dead: boolean): boolean {
  if (!s || s.state !== "active" || held || dead) return false;
  return isSandboxScreen(s.kind) ? s.live_stream_mode === "iframe" : providerOfKind(s.kind) !== null;
}

/**
 * A live view's address as `Open live view` may open it: Browser Use's viewer with nothing after its host, or a Run
 * Cloud simulator's viewer without its signed query (the row's, kept without it), connects to nothing, so it is none.
 * Any other provider's address as given.
 */
export function openableLiveUrl(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    const u = new URL(url);
    const host = u.hostname.toLowerCase();
    if (host === LIVE_BROWSER_HOST && !u.search && !u.hash && (u.pathname === "/" || u.pathname === "")) return null;
    if (isRunCloudViewerHost(host) && !u.search) return null;
  } catch {
    return null;
  }
  return url;
}

/** What a Run Cloud viewer says through `postMessage`, read strictly: anything else is none. */
export type RunCloudMessage =
  | { type: "status"; streaming: boolean; orientation: "portrait" | "landscape" | null }
  | { type: "auth-error" }
  | { type: "ended" }
  | { type: "audio"; muted: boolean; state: string };
export function runCloudMessage(data: unknown): RunCloudMessage | null {
  if (!data || typeof data !== "object") return null;
  const d = data as Record<string, unknown>;
  switch (d.type) {
    case "ios-simulator:status": {
      const o = typeof d.orientation === "string" ? d.orientation.toLowerCase() : "";
      return { type: "status", streaming: d.streaming === true, orientation: o.startsWith("landscape") ? "landscape" : o.startsWith("portrait") ? "portrait" : null };
    }
    case "ios-simulator:auth-error":
      return { type: "auth-error" };
    case "ios-simulator:session-ended":
    case "ios-simulator:session-restart-requested":
      return { type: "ended" };
    case "run-cloud:audio-status":
      return { type: "audio", muted: d.muted !== false, state: typeof d.state === "string" ? d.state.slice(0, 32) : "" };
    default:
      return null;
  }
}

/** The most times one viewer's expired token is asked for again, and the least time between two asks. */
export const LIVE_REFRESH_MOST = 3;
export const LIVE_REFRESH_GAP_MS = 15_000;

/** Asks for a fresh viewer, by the address that stopped answering: how many, and when the last went. */
export interface RefreshTally {
  url: string;
  asks: number;
  at: number;
}

/** Whether every ask for a fresh viewer in place of `url` is spent: `LIVE_REFRESH_MOST` made for that very address. */
export function refreshSpent(last: RefreshTally | undefined, url: string): boolean {
  return !!last && last.url === url && last.asks >= LIVE_REFRESH_MOST;
}

/**
 * Whether a viewer that said its token ran out (`ios-simulator:auth-error`) may be asked for again now: at most
 * `LIVE_REFRESH_MOST` times for one address, `LIVE_REFRESH_GAP_MS` apart; a new address starts its count anew. The
 * tally after it, or none when it may not.
 */
export function nextRefresh(last: RefreshTally | undefined, url: string, now: number): RefreshTally | null {
  if (!last || last.url !== url) return { url, asks: 1, at: now };
  if (last.asks >= LIVE_REFRESH_MOST || now - last.at < LIVE_REFRESH_GAP_MS) return null;
  return { url, asks: last.asks + 1, at: now };
}

// ── The phone's fold: aside while its room is gone ───────────────────────────────────────────────────────────────────

/** An opened fold's standing: stepped aside, and the pane's room it is held open in. */
export interface FoldStanding {
  suppressed: boolean;
  room: number;
}

/** The pane's room is two heights, each rounded, so opening or closing the fold alone may say it 1px off: never a dip. */
export const FOLD_ROOM_SLACK = 2;

/**
 * An opened fold's standing after the pane says its `room`, and whether the fold `fits` it. It steps aside only as the
 * room itself drops (the keyboard up, the window shorter) under what the fold needs; what the fold needs growing in the
 * same room (another session shown, one more started, an Open live view) leaves it open. It comes back once it fits, or
 * once the room it was open in is back: one tapped open where it never fits returns too. The room it is held to is never
 * raised while it does not fit: an open fold taller than its pane is counted in the pane's own room, so opening it there
 * says more room than there is.
 */
export function foldStep(was: FoldStanding, now: { open: boolean; fits: boolean; room: number }): FoldStanding {
  if (!now.open || now.fits) return { suppressed: false, room: now.room };
  if (now.room < was.room - FOLD_ROOM_SLACK) return { suppressed: true, room: was.room };
  if (now.room >= was.room - 1) return { suppressed: false, room: was.room };
  return was;
}
