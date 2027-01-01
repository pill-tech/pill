// Fleet updates as the screens read them: what the hub runs, the release it
// found (the workspace row's `update_available`), the rollout under way or
// the last one (`fleet`), and node by node how it stands (`fleet.status`,
// read on demand). Steering a rollout is a member command each
// (`fleet.update_start`, `_pause`, `_resume`, `_cancel`). A test harness can
// put in a stand-in (`__pill.fleet.fixture`, `fixture.ts`): its rows, its
// node list and the commands sent to it, so a screen can be walked without
// a hub that rolls anything out.

import { createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { read, send } from "../sync";
import { str } from "../ui";
import type { FailureCode } from "./words";
import "../i18n/catalogs/en/fleet";
import { t } from "../i18n/t";

export type { FailureCode } from "./words";

/** A release the hub found and verified (`pill_proto::fleet::UpdateAvailable`). */
export interface UpdateAvailable {
  version: string;
  manifest_seq: number;
  /** Unix seconds. */
  published_at: number;
  notes?: string;
  checked_at: number;
  /** Taking it restarts the machines' engines: running threads are interrupted, and resumed after. */
  interrupts_threads?: boolean;
  /** Connected machines are updated too; false: the hub's alone, threads keep running. */
  updates_nodes?: boolean;
  /**
   * The hub is updated too; false: the hub runs this release already, and it is offered to the machines still behind
   * the build it names, rolled out to them alone (`include_hub: false`). Absent, as from an older hub: true.
   */
  updates_hub?: boolean;
}

/** Auto-update (`pill_proto::fleet::AutoUpdate`): whether the hub rolls out verified releases on the track by itself. */
export type AutoUpdate = "off" | "non_interrupting" | "all";
/** The row's mode: none (off is left out of the row) or one this app does not know reads as off. */
export const autoUpdateOf = (v: unknown): AutoUpdate => (v === "all" || v === "non_interrupting" ? v : "off");

/** When in the day auto-update may start an update (`pill_proto::fleet::AutoUpdateTiming`). */
export type AutoUpdateTiming = "immediately" | "night" | "morning" | "evening" | "custom";
/** Auto-update's schedule (`AutoUpdateSchedule`): `custom` alone names its minutes; no zone, the workspace's. */
export interface AutoUpdateSchedule {
  timing: AutoUpdateTiming;
  start_minute?: number;
  end_minute?: number;
  timezone?: string;
}
/** The windows the hub gives each timing (`AutoUpdateSchedule::window`), minutes after midnight. */
export const TIMING_WINDOW: Readonly<Record<"night" | "morning" | "evening", readonly [number, number]>> = { night: [120, 300], morning: [300, 420], evening: [1200, 1380] };
const minuteOf = (v: unknown): number | undefined => (typeof v === "number" && Number.isInteger(v) && v >= 0 && v < 1440 ? v : undefined);
/** The row's schedule: none (the default is left out of the row), or one this app cannot read, is `immediately`. */
export function scheduleOf(v: unknown): AutoUpdateSchedule {
  const r = (v && typeof v === "object" ? v : {}) as Record<string, unknown>;
  const zone = typeof r.timezone === "string" && r.timezone ? { timezone: r.timezone } : {};
  if (r.timing === "night" || r.timing === "morning" || r.timing === "evening") return { timing: r.timing, ...zone };
  const [start, end] = [minuteOf(r.start_minute), minuteOf(r.end_minute)];
  if (r.timing === "custom" && start !== undefined && end !== undefined) return { timing: "custom", start_minute: start, end_minute: end, ...zone };
  return { timing: "immediately" };
}
/** The span a schedule opens, or null when it is open at any time. */
export const windowOf = (s: AutoUpdateSchedule): readonly [number, number] | null =>
  s.timing === "immediately" ? null : s.timing === "custom" ? [s.start_minute ?? 0, s.end_minute ?? 0] : TIMING_WINDOW[s.timing];

/** The release offered as the hub downloads it ahead of time (`pill_proto::fleet::UpdateDownload`). */
export interface UpdateDownload {
  version: string;
  state: "downloading" | "ready" | "failed" | "not_needed" | "unknown";
  ready: number;
  total: number;
  bytes_done?: number;
  bytes_total?: number;
  code?: FailureCode;
}

export type RolloutState = "rolling" | "paused" | "halted" | "cancelled" | "done";

export interface FleetCounts {
  nodes: number;
  done: number;
  updating: number;
  waiting: number;
  queued_offline: number;
  failed: number;
  rolled_back: number;
  skipped: number;
}

/** A rollout as the record keeps it (`pill_proto::fleet::FleetRollout`). */
export interface FleetRollout {
  target_version: string;
  channel: string;
  state: RolloutState;
  /** 0 the canary, 1 the first 10%, 2 the next 25%, 3 the rest, 4 the hub: the hub's to pace, never shown. */
  wave: number;
  include_hub: boolean;
  started_at: number;
  /** Why it halted, in the hub's words: never shown, `halted_code` is. */
  halted?: string;
  halted_code?: FailureCode;
  counts: FleetCounts;
  updated_at: number;
  /** When the member last resumed it. */
  resumed_at?: number;
}

/** `unknown` stands for any state a newer hub says that this app does not know (`nodeState`). */
export type NodeUpdateState = "current" | "waiting" | "queued_offline" | "staging" | "draining" | "swapping" | "done" | "failed" | "rolled_back" | "skipped" | "unknown";

/**
 * Where an update under way is, finer than its state (`pill_proto::fleet::UpdateStage`): said beside `staging`,
 * `draining` and `swapping` by a node or hub that says so. `unknown` stands for one a newer side says (`updateStage`).
 */
export type UpdateStage = "fetching_manifest" | "downloading" | "verifying" | "unpacking" | "draining" | "restarting" | "unknown";

/** How far an update under way has come (`pill_proto::fleet::UpdateProgress`): every field optional, as an older side says none. */
export interface UpdateProgress {
  stage?: UpdateStage;
  bytes_done?: number;
  bytes_total?: number;
  /** Turns still running, while it drains. */
  active_turns?: number;
}

export interface NodeUpdate {
  node: string;
  name: string;
  version: string;
  state: NodeUpdateState;
  wave: number;
  connected: boolean;
  /** Why it failed, rolled back or was skipped. */
  code?: FailureCode;
  at: number;
  /**
   * The release it is shown as running: the hub's, when the hub's release certifies the build it runs (its
   * `node_version`). `version` stays what its binary says. Absent: shown as `version`.
   */
  display_version?: string;
  /**
   * The catch-up offered to the machines alone (`updates_hub: false`) reaches it, as the hub tells (behind the build
   * the hub's release names, connected, able to take it, of the workspace's track). Absent: it does not.
   */
  update_available?: boolean;
  /** Where its update under way is, finer than `state`: only while it stages, drains or swaps, from a node that says so. */
  progress?: UpdateProgress;
  /**
   * Its latest failed or rolled-back update, kept across a cancel, a resume and a new rollout: cleared once an update
   * of it is done, or once it is seen connected at or past both a rollout's target and the version that failed.
   */
  last_error?: NodeLastError;
}

/** A machine's latest update that did not go (`pill_proto::fleet::NodeLastError`). */
export interface NodeLastError {
  code: FailureCode;
  /** `failed` or `rolled_back`. */
  state: NodeUpdateState;
  /** The version it was ordered to. */
  version: string;
  /** The start of the rollout it was in: with `version`, which rollout. */
  rollout_started_at: number;
  at: number;
  /** The state its update was in when it failed, when under way. */
  during?: NodeUpdateState;
  /** The last stage it said it reached. */
  stage?: UpdateStage;
}

export type HubUpdateState = NodeUpdateState;

/** The hub's own part in a rollout (`pill_hub::fleet::HubEntry`): `at` and `progress` absent from an older hub. */
export interface HubUpdate {
  state: HubUpdateState;
  code?: FailureCode;
  /** When its part last moved, Unix ms. */
  at?: number;
  progress?: UpdateProgress;
}

/** `fleet.status`. */
export interface FleetStatus {
  running: string;
  channel: string;
  available: UpdateAvailable | null;
  rollout: FleetRollout | null;
  hub: HubUpdate;
  nodes: NodeUpdate[];
  artifacts?: { fetches: Record<string, number> };
  /** When the hub last looked for a release, and why that look failed, as a code. */
  checked_at?: number | null;
  check_code?: FailureCode | null;
  /**
   * The hub offers the Redpill track (`PILL_HUB_REDPILL`). Absent, as from a hub from before it, the same as false:
   * the track switcher stays hidden unless the workspace is already on Redpill.
   */
  redpill_enabled?: boolean;
  /** The workspace's auto-update, as the hub read it. Absent, as from a hub from before it: off. */
  auto_update?: AutoUpdate;
  /** The offered release's download ahead of time: none while the workspace asks for none, or from an older hub. */
  download?: UpdateDownload | null;
  /** The desktop app updates this hub, never a rollout. Absent, as from a hub from before it: false. */
  desktop_managed?: boolean;
  /** Where that app's own update stands now, how far its download has come too. Absent or null: nothing to say of one. */
  desktop_update?: unknown;
  /** The hub swaps its own binaries. With neither, it is updated by hand. */
  hub_swaps_self?: boolean;
}

/** `fleet.check`: how the check stands once the hub looked now, or answered the look just made (`looked` false). */
export interface FleetCheck {
  running: string;
  channel: string;
  available: UpdateAvailable | null;
  checked_at?: number | null;
  check_code?: FailureCode | null;
  looked?: boolean;
}

/** How a node stands in a rollout, in words. */
export const NODE_STATE: Readonly<Record<NodeUpdateState, string>> = {
  get current() { return t("fleet.data.upDate"); },
  get waiting() { return t("fleet.progress.waiting"); },
  get queued_offline() { return t("fleet.data.updateQueuedOffline"); },
  get staging() { return t("fleet.progress.updating"); },
  get draining() { return t("fleet.data.waitingWorkFinish"); },
  get swapping() { return t("fleet.progress.updating"); },
  get done() { return t("fleet.progress.updated"); },
  get failed() { return t("fleet.progress.failed"); },
  get rolled_back() { return t("fleet.data.rolledBack"); },
  get skipped() { return t("fleet.progress.notUpdated"); },
  get unknown() { return t("fleet.progress.updating"); },
};

/** A state as this app knows it: one a newer hub says is `unknown`, under way as far as this app can tell. */
export const nodeState = (s: unknown): NodeUpdateState => (typeof s === "string" && Object.hasOwn(NODE_STATE, s) ? (s as NodeUpdateState) : "unknown");

const STAGES: ReadonlySet<string> = new Set(["fetching_manifest", "downloading", "verifying", "unpacking", "draining", "restarting"]);
/** A stage as this app knows it: one a newer side says is `unknown`; none said, none. */
export const updateStage = (s: unknown): UpdateStage | undefined => (s === undefined || s === null ? undefined : typeof s === "string" && STAGES.has(s) ? (s as UpdateStage) : "unknown");

/** A count the wire says, or none: never negative, never a string or NaN. */
const count = (n: unknown): number | undefined => (typeof n === "number" && Number.isFinite(n) && n >= 0 ? n : undefined);

/** Progress as this app reads it: a stage it knows (or `unknown`), and only counts that are counts. None: none said. */
export function readProgress(p: unknown): UpdateProgress | undefined {
  if (!p || typeof p !== "object") return undefined;
  const r = p as Record<string, unknown>;
  const out: UpdateProgress = {};
  const stage = updateStage(r.stage);
  if (stage) out.stage = stage;
  const done = count(r.bytes_done);
  const total = count(r.bytes_total);
  const turns = count(r.active_turns);
  if (done !== undefined) out.bytes_done = done;
  if (total !== undefined) out.bytes_total = total;
  if (turns !== undefined) out.active_turns = Math.floor(turns);
  return Object.keys(out).length ? out : undefined;
}

/** The order the node list puts them in: what needs a look first. */
export const NODE_ORDER: readonly NodeUpdateState[] = ["failed", "rolled_back", "staging", "swapping", "unknown", "draining", "queued_offline", "waiting", "done", "current", "skipped"];

/** The commands that steer a rollout, and those that take the desktop app's own update, restart into it or hold that restart back. */
export type FleetCommand = "fleet.update_start" | "fleet.update_pause" | "fleet.update_resume" | "fleet.update_cancel" | "fleet.desktop_restart" | "fleet.desktop_update" | "fleet.desktop_cancel_restart";

// ------------------------------------------------------------------ the stand-in

export interface Fixture {
  /** The workspace row's update fields, as the hub would sync them. */
  ws: { hub_version: string; update_available?: UpdateAvailable; fleet?: FleetRollout; auto_update?: AutoUpdate; auto_update_schedule?: AutoUpdateSchedule; auto_update_download?: boolean; desktop_update?: Record<string, unknown> };
  /** `fleet.status`, as the hub would answer it now; a promise when the stand-in holds its answers back. */
  status(): FleetStatus | Promise<FleetStatus>;
  /** A command applied to the stand-in: its answer. Left out, commands go to the hub as the app's own do. */
  act?(name: FleetCommand, args: Record<string, unknown>): { ok: true } | { ok: false; reason: string };
  /** `fleet.check` on the stand-in: what its look found. Throws as the hub refusing would. */
  check?(): Promise<FleetCheck>;
}

const [fixture, setFixtureSignal] = createSignal<Fixture | null>(null, { ownedWrite: true });
/** Bumped by the stand-in when its rows change, so what reads them reads again. */
const [tick, setTick] = createSignal(0, { ownedWrite: true });
/** What was sent to the stand-in (its commands and `fleet.check`), in order, and how many times `fleet.status` was read from it. */
export const sent: Array<{ name: string; args: Record<string, unknown> }> = [];
export const reads = { n: 0 };

export function setFixture(f: Fixture | null): void {
  sent.length = 0;
  reads.n = 0;
  setFixtureSignal(() => f);
}
/** The stand-in changed its rows. */
export function touched(): void {
  setTick((n) => n + 1);
}

// ------------------------------------------------------------------ reading

/** The workspace row as the update parts read it: the stand-in's fields over the hub's row when one is in. */
export function updateFields(ws: Row | undefined): { hubVersion: string; available: UpdateAvailable | null; rollout: FleetRollout | null; autoUpdate: AutoUpdate; schedule: AutoUpdateSchedule; autoDownload: boolean; desktop: unknown } {
  const f = fixture();
  tick();
  const from = (f ? f.ws : (ws ?? {})) as Row;
  const available = (from.update_available ?? null) as UpdateAvailable | null;
  const rollout = (from.fleet ?? null) as FleetRollout | null;
  return {
    hubVersion: str(from.hub_version),
    available: available && str(available.version) ? available : null,
    rollout: rollout && str(rollout.target_version) ? rollout : null,
    // The stand-in's own when it says one; else the hub's row, as the release track is read: a pick is taken by the hub.
    autoUpdate: autoUpdateOf(f && f.ws.auto_update !== undefined ? f.ws.auto_update : (ws ?? {}).auto_update),
    schedule: scheduleOf(f && f.ws.auto_update_schedule !== undefined ? f.ws.auto_update_schedule : (ws ?? {}).auto_update_schedule),
    // Where the desktop app that runs the hub says its own update stands (`shell/desktopStanding.ts` reads it).
    desktop: from.desktop_update ?? null,
    autoDownload: (f && f.ws.auto_update_download !== undefined ? f.ws.auto_update_download : (ws ?? {}).auto_update_download) === true,
  };
}

/** A rollout that is still the member's to steer: rolling, paused, or halted by the breaker. */
export const live = (r: FleetRollout | null | undefined): r is FleetRollout => !!r && (r.state === "rolling" || r.state === "paused" || r.state === "halted");

/** `fleet.status`: from the stand-in, else the hub. A state this app does not know reads as `unknown`. */
export async function readStatus(): Promise<FleetStatus> {
  const f = fixture();
  let s: FleetStatus;
  if (f) {
    reads.n++;
    s = JSON.parse(JSON.stringify(await f.status())) as FleetStatus;
  } else s = await read<FleetStatus>("fleet.status", {});
  const nodes = Array.isArray(s.nodes) ? s.nodes : [];
  const withProgress = <T extends { progress?: UpdateProgress }>(x: T): T => {
    const progress = readProgress(x.progress);
    const { progress: _said, ...rest } = x;
    return (progress ? { ...rest, progress } : rest) as T;
  };
  const hub = withProgress({ ...(s.hub ?? {}), state: nodeState(s.hub?.state) } as HubUpdate);
  return { ...s, nodes: nodes.map((n) => withProgress({ ...n, state: nodeState(n.state) })), hub };
}

/** `fleet.check`: the hub looks for a release now. From the stand-in, else the hub; throws with the hub's reason. */
export async function checkNow(): Promise<FleetCheck> {
  const f = fixture();
  if (!f) return read<FleetCheck>("fleet.check", {});
  sent.push({ name: "fleet.check", args: {} });
  const s = f.check ? await f.check() : { ...(await f.status()), looked: true };
  touched();
  return JSON.parse(JSON.stringify(s)) as FleetCheck;
}

/** A rollout command: to the stand-in, else the hub. Its refusal in the hub's words. */
export async function act(name: FleetCommand, args: Record<string, unknown> = {}): Promise<{ ok: true } | { ok: false; reason: string }> {
  const f = fixture();
  if (f?.act) {
    sent.push({ name, args: JSON.parse(JSON.stringify(args)) });
    const out = f.act(name, args);
    touched();
    return out;
  }
  try {
    const a = await send(name, args).answer;
    return a.ok ? { ok: true } : { ok: false, reason: str((a as { reason?: unknown }).reason) };
  } catch {
    return { ok: false, reason: "" };
  }
}
