// A machine's disk (Settings, Places, a machine's page), the parts that need no page: what it said its Pill folder holds
// (`Node.storage`) and how its cleanup is set (`Node.retention`), read whole whatever is left out; sizes and windows as
// a person reads them; each setting's choices and the arguments of `node.retention_configure` a choice sends; and when
// what a press asked for has come back. The bounds and the field names are the hub's (`pill/crates/proto/src/storage.rs`).

import { harnessName } from "../harnessNames";
import { awaySaid } from "./placesWords";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

type Json = Record<string, unknown>;
const obj = (v: unknown): Json => (v && typeof v === "object" && !Array.isArray(v) ? (v as Json) : {});
/** A count or a size: whole and never below nothing, 0 for what is no number. */
const count = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0);

// ---------------------------------------------------------------- what it holds

export interface HarnessUse {
  id: string;
  name: string;
  bytes: number;
  sessions: number;
  /** 0: no cap. */
  cap: number;
  over: number;
  /** Of `bytes`, what the threads here would go on from: no cleanup takes it, whatever the cap. null: not said. */
  pinned: number | null;
  /** Of `bytes`, what a cleanup now would take. null: not said, or not measured under the cap set since. */
  reclaimable: number | null;
}

export interface Sweep {
  at: number;
  dryRun: boolean;
  bytes: number;
}

export interface StorageReport {
  measuredAt: number;
  automatic: boolean;
  total: number;
  reclaimable: number;
  diskFree: number;
  /** 0: the machine cannot tell. */
  diskTotal: number;
  threads: number;
  folders: number;
  worktrees: number;
  engine: number;
  database: number;
  other: number;
  /** Those that hold anything, the largest first. */
  harnesses: HarnessUse[];
  sweep: Sweep | null;
  error: string;
  /** What each limit comes to where the member sets none, as the machine said: one it did not say is left out. */
  defaults: Retention;
}

/** A size the machine may not have said: null where it did not, which is not 0. */
const told = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? count(v) : null);

/** A harness as a person reads it; an id this client has no name for, its words apart and its first letter a capital. */
export function harnessLabel(id: string): string {
  const known = harnessName(id);
  if (known !== id) return known;
  const words = id.replace(/[-_.\s]+/g, " ").trim();
  return words ? words[0]!.toUpperCase() + words.slice(1) : t("settings.desktopIntegrationSection.unknown");
}

/** `Node.storage` as this page reads it; null until the machine has said anything. */
export function reportOf(storage: unknown): StorageReport | null {
  if (!storage || typeof storage !== "object") return null;
  const s = obj(storage);
  const sweep = s.last_sweep ? obj(s.last_sweep) : null;
  return {
    measuredAt: count(s.measured_at),
    automatic: s.automatic_enabled !== false,
    total: count(s.total_bytes),
    reclaimable: count(s.reclaimable_bytes),
    diskFree: count(s.disk_free_bytes),
    diskTotal: count(s.disk_total_bytes),
    threads: count(s.threads_bytes) + count(s.worktrees_bytes),
    folders: count(s.thread_dirs),
    worktrees: count(s.worktrees),
    engine: count(s.engine_bytes),
    database: count(s.database_bytes),
    other: count(s.other_bytes),
    harnesses: (Array.isArray(s.harnesses) ? s.harnesses : [])
      .map(obj)
      .map((h) => ({ id: String(h.harness ?? ""), name: harnessLabel(String(h.harness ?? "")), bytes: count(h.bytes), sessions: count(h.sessions), cap: count(h.cap_bytes), over: count(h.over_cap_bytes), pinned: told(h.pinned_bytes), reclaimable: told(h.reclaimable_bytes) }))
      .filter((h) => h.bytes > 0 || h.sessions > 0)
      .sort((a, b) => b.bytes - a.bytes || a.name.localeCompare(b.name)),
    sweep: sweep && count(sweep.at) ? { at: count(sweep.at), dryRun: sweep.dry_run === true, bytes: count(sweep.bytes_freed) } : null,
    error: typeof s.last_error === "string" ? s.last_error.trim() : "",
    defaults: retentionOf(s.defaults),
  };
}

export type PartId = "threads" | "harnesses" | "engine" | "other";
export interface Part {
  id: PartId;
  name: string;
  bytes: number;
  /** Of the parts' sum, 0 to 100: 0 for each while they hold nothing. */
  percent: number;
}

/** What the folder is made of, in the order its bar and its rows are drawn. */
export function partsOf(r: StorageReport): Part[] {
  const parts: Array<[PartId, string, number]> = [
    ["threads", t("settings.nodeStorageModel.threadsWorktrees"), r.threads],
    ["harnesses", t("settings.nodeStorageModel.harnessSessions"), r.harnesses.reduce((a, h) => a + h.bytes, 0)],
    ["engine", t("settings.nodeStorageModel.engineDatabase"), r.engine + r.database],
    ["other", t("settings.nodeStorageModel.other"), r.other],
  ];
  const sum = parts.reduce((a, [, , bytes]) => a + bytes, 0);
  return parts.map(([id, name, bytes]) => ({ id, name, bytes, percent: sum > 0 ? (bytes / sum) * 100 : 0 }));
}

/** The cap every harness that holds anything is held to (0: none), as a machine sets one for all; null where they differ. */
export const sharedCap = (harnesses: readonly HarnessUse[]): number | null => {
  const cap = harnesses[0]?.cap ?? 0;
  return harnesses.every((h) => h.cap === cap) ? cap : null;
};

/**
 * The harnesses as they stand by the cap that holds now (0: none), whatever their report was measured under: the one set
 * here (`retention.harness_max_mb`), else the machine's own as it said it (`defaults`). A machine takes a new cap, or
 * its own given back, at once and says its last report again unmeasured, so the report's own cap and over are the old
 * one's until its next measure, and what it could free then is not known. With neither said, the report's.
 */
export function effectiveHarnesses(harnesses: readonly HarnessUse[], retention: Retention, defaults: Retention = {}): HarnessUse[] {
  const mb = retention.harness_max_mb ?? defaults.harness_max_mb;
  if (mb === undefined) return [...harnesses];
  const cap = mb * 1024 * 1024;
  return harnesses.map((h) => ({ ...h, cap, over: cap > 0 ? Math.max(0, h.bytes - cap) : 0, reclaimable: h.cap === cap ? h.reclaimable : null }));
}

/** Why a harness past its cap stays there: what its threads go on from, and what a cleanup would take. Within its cap, or not told, nothing. */
export const heldFacts = (h: HarnessUse): string[] =>
  h.over <= 0 ? [] : [...(h.pinned === null ? [] : [t("settings.nodeStorageModel.use", { sizeSaid: sizeSaid(h.pinned) })]), ...(h.reclaimable === null ? [] : [t("settings.nodeStorageModel.reclaimable", { sizeSaid: sizeSaid(h.reclaimable) })])];

const UNITS = ["B", "KB", "MB", "GB", "TB"];
/** A size: `812 B`, `340 MB`, `5.2 GB`, `1.8 TB`. In steps of 1024, as the caps are set (a cap of 4096 MiB is `4 GB`). */
export function sizeSaid(bytes: number): string {
  let v = count(bytes);
  let i = 0;
  // The next unit from where this one would round to 1024 of itself.
  while (i < UNITS.length - 1 && Math.round(v) >= 1024) {
    v /= 1024;
    i++;
  }
  return `${i > 1 && v < 9.95 ? v.toFixed(1).replace(/\.0$/, "") : Math.round(v)} ${UNITS[i]}`;
}

/** What a sweep did, never a dry run said as a cleanup: `Cleaned 1.4 GB`, `Dry run 1.4 GB`, `Nothing to free`. */
export const sweepSaid = (s: Sweep): string => (s.bytes <= 0 ? t("settings.nodeStorageModel.nothingFree") : t(s.dryRun ? "settings.nodeStorageModel.dryRun.yes" : "settings.nodeStorageModel.dryRun.no", { sizeSaid: sizeSaid(s.bytes) }));

/** What a machine said went wrong, in the app's words: its own "node" (never a file's or a program's, `~/node/x`, `node.js`) is a machine, and its "next sweep" the next cleanup. */
export const machineWords = (said: string): string =>
  said.replace(/(?<![\w./~-])node(s?)(?![\w/-]|\.\w)/gi, (word, s: string) => `${word[0] === "N" ? "M" : "m"}achine${s}`).replace(/\bnext sweep\b/g, "next cleanup");

// ------------------------------------------------------------ what a press waits on

/** What is asked of a machine, whose answer is a later report of its own: the hub's answer says only that it was sent. */
export type Asked = "refresh" | "cleanup";
export const ASKS: Record<Asked, string> = { refresh: "node.storage_refresh", cleanup: "node.gc_run" };

/** Where a machine's report stood as something was asked of it, on the machine's own clock. */
export interface Mark {
  measuredAt: number;
  sweepAt: number;
}
export const markOf = (r: StorageReport | null): Mark => ({ measuredAt: r?.measuredAt ?? 0, sweepAt: r?.sweep?.at ?? 0 });

/** Whether the report `now` answers what was asked at `from`: a later measure, or for a cleanup a later sweep that was no dry run. */
export function answered(asked: Asked, from: Mark, now: StorageReport | null): boolean {
  const at = markOf(now);
  return asked === "refresh" ? at.measuredAt > from.measuredAt : !now?.sweep?.dryRun && at.sweepAt > from.sweepAt;
}

// ------------------------------------------------------------- how its cleanup is set

export type LimitField = "harness_max_mb" | "open_worktree_keep_hours" | "open_empty_dir_keep_hours" | "open_session_keep_hours" | "archived_session_keep_hours" | "thread_dir_keep_hours";
export type Retention = Partial<Record<LimitField, number>> & { enabled?: boolean };

const DAY = 24;
/** The limits that are read together: how large, how long idle, how long archived. */
export type LimitGroup = "size" | "idle" | "archived";
export interface Limit {
  field: LimitField;
  group: LimitGroup;
  name: string;
  /** What goes with it that its name does not say. */
  line?: string;
  /** What it comes to on a machine whose environment sets nothing (`Config::default`, `pill/crates/node/src/retention.rs`). */
  builtIn: number;
  /**
   * What it comes to on a machine that has not said its own, where that differs: only one from before it could say it has
   * not, and its built-in value then was this. Never the newer one, which would promise what that machine does not do.
   */
  before?: number;
  offered: readonly number[];
  /** What 0 is called. */
  zero: string;
}
/** Each limit a member sets, as its row is drawn. Files and folders by name: a thread itself is never what goes. */
export const LIMITS: readonly Limit[] = [
  { field: "harness_max_mb", group: "size", get name() { return t("settings.nodeStorageModel.capPerHarness"); }, builtIn: 4096, offered: [1, 2, 4, 8, 16, 32].map((gb) => gb * 1024), get zero() { return t("settings.nodeStorageModel.noCap"); } },
  { field: "open_worktree_keep_hours", group: "idle", get name() { return t("settings.nodeStorageModel.idleWorktrees"); }, builtIn: 7 * DAY, offered: [1, 3, 7, 14, 30].map((d) => d * DAY), get zero() { return t("settings.nodeStorageModel.alwaysKeep"); } },
  { field: "open_session_keep_hours", group: "idle", get name() { return t("settings.nodeStorageModel.idleSessionFiles"); }, builtIn: 30 * DAY, offered: [7, 14, 30, 90].map((d) => d * DAY), get zero() { return t("settings.nodeStorageModel.alwaysKeep"); } },
  { field: "open_empty_dir_keep_hours", group: "idle", get name() { return t("settings.nodeStorageModel.idleEmptyFolders"); }, builtIn: 14 * DAY, offered: [7, 14, 30, 90].map((d) => d * DAY), get zero() { return t("settings.nodeStorageModel.alwaysKeep"); } },
  { field: "thread_dir_keep_hours", group: "archived", get name() { return t("settings.nodeStorageModel.archivedThreadFolders"); }, get line() { return t("settings.nodeStorageModel.anyFilesLeftThem"); }, builtIn: 0, before: 7 * DAY, offered: [7, 14, 30, 90].map((d) => d * DAY), get zero() { return t("settings.nodeStorageModel.alwaysKeep"); } },
  { field: "archived_session_keep_hours", group: "archived", get name() { return t("settings.nodeStorageModel.archivedSessionFiles"); }, builtIn: 14 * DAY, offered: [7, 14, 30, 90].map((d) => d * DAY), get zero() { return t("settings.nodeStorageModel.alwaysKeep"); } },
];

/** `Node.retention`: what the member set, each left out where the machine goes by its own. */
export function retentionOf(retention: unknown): Retention {
  const r = obj(retention);
  const out: Retention = {};
  if (typeof r.enabled === "boolean") out.enabled = r.enabled;
  for (const { field } of LIMITS) {
    const v = r[field];
    if (typeof v === "number" && Number.isFinite(v) && v >= 0) out[field] = v;
  }
  return out;
}

/** The limits set over the machine's own. Automatic cleanup is no limit: its switch says it by itself. */
export const customOf = (r: Retention): LimitField[] => LIMITS.map((l) => l.field).filter((field) => r[field] !== undefined);

/** What a limit comes to with none set: as the machine said, else (one from before it said) what it was built with then. */
export const defaultOf = (limit: Limit, report: StorageReport | null): number => report?.defaults[limit.field] ?? limit.before ?? limit.builtIn;

/**
 * Whether the machine cleans up by itself. The member's setting wins over the machine's environment, as it does on the
 * machine; with none, what the machine said (its environment may have turned it off); on until it has said anything.
 */
export const automaticOn = (set: Retention, report: StorageReport | null): boolean => set.enabled ?? report?.automatic ?? true;

/** The choice that leaves a limit to the machine. */
export const OWN = "own";

const limitSaid = (field: LimitField, v: number): string => {
  if (field === "harness_max_mb") return v < 1024 ? `${v} MB` : `${Math.round((v / 1024) * 100) / 100} GB`;
  return v % DAY === 0 ? t(v / DAY === 1 ? "settings.nodeStorageModel.days.one" : "settings.nodeStorageModel.days.many", { n: v / DAY }) : t(v === 1 ? "settingsInline.nodeStorageModel.hours.one" : "settingsInline.nodeStorageModel.hours.many", { n: v });
};

/**
 * A limit's choices: the machine's own by what it comes to (`Default (4 GB)`), the offered values with a saved one of
 * another size kept among them, then none. The default's own value is not offered twice, unless it is what was saved.
 */
export function limitOptions(limit: Limit, saved: number | undefined, own: number): Array<{ value: string; name: string }> {
  const values = [...new Set([...limit.offered.filter((v) => v !== own), ...(saved ? [saved] : [])])].sort((a, b) => a - b);
  return [{ value: OWN, name: t("settings.nodeStorageModel.default", { limitSaid: own ? limitSaid(limit.field, own) : limit.zero.toLowerCase() }) }, ...values.map((v) => ({ value: String(v), name: limitSaid(limit.field, v) })), { value: "0", name: limit.zero }];
}

/** The choice a limit is at now. */
export const limitValue = (saved: number | undefined): string => (saved === undefined ? OWN : String(saved));

/** What `node.retention_configure` is sent for a choice, beside the machine: the value, or the field given back. */
export const limitArgs = (field: LimitField, choice: string): Record<string, unknown> => (choice === OWN ? { clear: [field] } : { [field]: Number(choice) });

/** What a limit comes to now: as set here, else the machine's own. */
const limitNow = (l: Limit, set: Retention, report: StorageReport | null): number => set[l.field] ?? defaultOf(l, report);

// ------------------------------------------------------------- does it delete my work

/** Words, with what stands out in them: a limit's own value (its own order kept, never broken), the answer, a rule's name. */
export type Said = string | { limit: string } | { strong: string };
/** A sentence of the catalog with a value in it drawn (`held`): as `draw` has each, in the order the language puts them. */
const drawn = (words: string, draw: (value: string) => Said): Said[] =>
  words.split(/(\u2068[^\u2069]*\u2069)/).filter(Boolean).map((part) => (part.startsWith("\u2068") ? draw(part.slice(1, -1)) : part));
const held = (value: string): string => `\u2068${value}\u2069`;
const strong = (value: string): Said => ({ strong: value });
export interface WorkRow {
  id: string;
  name: string;
  /** Where it is kept. */
  at?: string;
  body: Said[];
  /** The one thing of a person's own a cleanup takes. */
  caution?: true;
}
export interface WorkSaid {
  lead: Said[];
  /** Why the rules it goes by are not known here, and when those set here are sure to be. */
  note?: Said[];
  /** `icon`: its mark, what tells kept from cleaned up before a word is read. */
  sections: Array<{ name: string; icon: string; rows: WorkRow[] }>;
}
export const WORK_ASK = () => t("settings.nodeStorageModel.doesDeleteMyWork");
export const WORK_TITLE = () => t("settings.nodeStorageModel.doesDiskCleanupDeleteMy");

/** How a machine stands to its hub. `away`: why it is not online, as its State says it. `hub`: the hub runs on it. */
export interface Reach {
  online: boolean;
  away?: string;
  hubUp: boolean;
  hub: boolean;
}

/**
 * Why a machine is away, where the word stands by what is on it (its storage's figures, its drives, a folder of past
 * sessions, a harness): named the machine's for an update or a restart, or "Updating" there reads as those updating.
 */
export const machineAwayWord = (away: string): string =>
  away === "Updating" ? t("settings.nodeStorageModel.machineUpdating") : away === "Reconnecting" ? t("settings.nodeStorageModel.machineReconnecting") : awaySaid(away);

/** Each reason the rules a machine goes by are not known here: its note, and when what is set here is sure to hold. */
const UNSURE = {
  paused: { get note() { return drawn(t("settings.nodeStorageModel.pausedNote", { state: held(t("settings.nodeStorageModel.pausedState")) }), strong); }, get sure() { return t("settings.nodeStorageModel.onceHubRunning"); } },
  silent: { get note() { return drawn(t("settings.nodeStorageModel.silentNote", { state: held(t("settings.nodeStorageModel.silentState")) }), strong); }, get sure() { return t("settings.nodeStorageModel.onceMachineHasReported"); } },
} satisfies Record<string, { note: Said[]; sure: string }>;
/** A machine that is away, its note opening with why: "This machine is updating." */
const awayUnsure = (away?: string): { note: Said[]; sure: string } => {
  const state = t(away === "Updating" ? "settings.nodeStorageModel.updatingState" : away === "Reconnecting" ? "settings.nodeStorageModel.reconnectingState" : "settings.nodeStorageModel.offlineState");
  return { note: drawn(t("settings.nodeStorageModel.offlineNote", { state: held(state) }), strong), sure: t("settings.nodeStorageModel.onceMachineBackOnline") };
};

/**
 * What a cleanup never takes and what it does, as the limits stand on this machine: set here, else its own. An archived
 * thread's worktree goes whatever they are, after the machine's own `Config::worktree_keep`, which no limit here covers
 * and no report says: "a short grace period", never a time.
 *
 * What is set here is what the machine goes by only once it has it. One that is away sweeps on by its last copy, which
 * may be from before a limit was set or given back, and one that never reported may not know the limits at all: their
 * sheet names no time a cleanup takes anything after and never says "No." of files that may still go, whatever is set.
 */
export function workSaid(set: Retention, report: StorageReport | null, at: Reach): WorkSaid {
  const unsure = !at.online ? awayUnsure(at.away) : !at.hubUp ? UNSURE.paused : !report ? UNSURE.silent : null;
  const now = (field: LimitField) => limitNow(LIMITS.find((l) => l.field === field)!, set, report);
  /** A sentence's words with the limit it names, drawn as one. */
  const limited = (words: (value: string) => string, field: LimitField): Said[] => drawn(words(held(limitSaid(field, now(field)))), (value) => ({ limit: value }));
  const folders = !!unsure || now("thread_dir_keep_hours") > 0;
  const idleSessions = now("open_session_keep_hours") > 0;
  const sessions = idleSessions || now("archived_session_keep_hours") > 0;
  const worktrees = now("open_worktree_keep_hours") > 0;
  const empty = now("open_empty_dir_keep_hours") > 0;

  const kept: WorkRow[] = [
    { id: "hub", name: t("settings.nodeStorageModel.threadsTranscriptsMemory"), at: t("settings.updates.hub"), body: [t("settings.nodeStorageModel.storedHubDiskCleanupMachine")] },
    { id: "projects", name: t("settings.nodeStorageModel.projectFolders"), at: t("settings.places.machine2"), body: [t("settings.nodeStorageModel.repositoriesDirectoriesWorkNeverModified")] },
    { id: "uncommitted", name: t("settings.nodeStorageModel.uncommittedWork"), at: t("settings.places.machine2"), body: [t("settings.nodeStorageModel.anyTemporaryGitWorktreeUncommitted")] },
    {
      id: "active",
      name: t("settings.nodeStorageModel.activeSessions"),
      at: t("settings.places.machine2"),
      body: [unsure ? t("settings.nodeStorageModel.sessionsRunningThreadsOpenThreads") : idleSessions ? t("settings.nodeStorageModel.sessionsRunningThreadsOpenThreads2") : t("settings.nodeStorageModel.sessionsRunningOpenThreadsStay")],
    },
  ];
  if (!folders) kept.push({ id: "archived-files", name: t("settings.nodeStorageModel.filesArchivedThreadFolders"), at: t("settings.places.machine2"), body: [t("settings.nodeStorageModel.keptUnderCurrentRetentionRules")] });

  const caches = t(unsure ? "settings.nodeStorageModel.localHarnessCaches.yes" : "settings.nodeStorageModel.localHarnessCaches.no");
  const chosen = set.thread_dir_keep_hours;
  const keep = drawn(t("settings.nodeStorageModel.keepForever", { rule: held(t("settings.nodeStorageModel.archivedThreadFolders")), value: held(t("settings.nodeStorageModel.alwaysKeep")) }), strong);
  const goes: WorkRow[] = unsure ? [
    { id: "sessions", name: t("settings.nodeStorageModel.oldSessionFiles"), body: [t("settings.nodeStorageModel.oldestFirstWhenHarnessExceeds", { caches })] },
    { id: "worktrees", name: t("settings.nodeStorageModel.cleanIdleArchivedWorktrees"), body: [t("settings.nodeStorageModel.temporaryGitWorktreesNoUncommitted")] },
    { id: "empty", name: t("settings.nodeStorageModel.emptyThreadFolders"), body: [t("settings.nodeStorageModel.threadFoldersNoFilesYours")] },
  ] : [
    {
      id: "sessions",
      name: t("settings.nodeStorageModel.oldSessionFiles"),
      body: [
        !sessions
          ? t("settings.nodeStorageModel.onlyLeftoverLocalHarnessCaches")
          : now("harness_max_mb") > 0
            ? t("settings.nodeStorageModel.oldestFirstWhenHarnessExceeds2", { caches })
            : t("settings.nodeStorageModel.whenNoThreadUsesThem", { caches }),
      ],
    },
    worktrees
      ? {
          id: "worktrees",
          name: t("settings.nodeStorageModel.cleanIdleArchivedWorktrees"),
          body: limited((limit) => t("settings.nodeStorageModel.worktreesAfter", { limit }), "open_worktree_keep_hours"),
        }
      : { id: "worktrees", name: t("settings.nodeStorageModel.cleanArchivedWorktrees"), body: [t("settings.nodeStorageModel.temporaryGitWorktreesArchivedThreads")] },
    empty
      ? { id: "empty", name: t("settings.nodeStorageModel.emptyThreadFolders"), body: limited((limit) => t("settings.nodeStorageModel.emptyAfter", { limit }), "open_empty_dir_keep_hours") }
      : { id: "empty", name: t("settings.nodeStorageModel.emptyArchivedFolders"), body: [t("settings.nodeStorageModel.archivedThreadFoldersNoFiles")] },
  ];
  if (folders)
    goes.push({
      id: "archived-folders",
      name: t("settings.nodeStorageModel.archivedThreadFolders"),
      caution: true,
      body: !unsure
        ? [...limited((limit) => t("settings.nodeStorageModel.nonGitAfter", { limit }), "thread_dir_keep_hours"), " ", ...keep]
        : [
            t("settings.nodeStorageModel.nonGitUnsure"),
            " ",
            // Set already: when it is sure to hold, never to set it again.
            ...(chosen === 0
              ? drawn(t("settings.nodeStorageModel.keepSure", { value: held(t("settings.nodeStorageModel.alwaysKeep")), sure: unsure.sure }), strong)
              : chosen
                ? [...limited((limit) => t("settings.nodeStorageModel.limitSure", { limit, sure: unsure.sure }), "thread_dir_keep_hours"), " ", ...keep]
                : keep),
          ],
    });

  return {
    ...(unsure ? { note: unsure.note } : {}),
    lead: unsure
      ? drawn(t("settings.nodeStorageModel.leadUnsure", { never: held(t("settings.nodeStorageModel.neverDeletedMid")) }), strong)
      : folders
        ? drawn(t("settings.nodeStorageModel.leadFolders", { never: held(t("settings.nodeStorageModel.neverDeletedMid")), limit: held(limitSaid("thread_dir_keep_hours", now("thread_dir_keep_hours"))) }), (value) => (value === t("settings.nodeStorageModel.neverDeletedMid") ? strong(value) : { limit: value }))
        : drawn(t("settings.nodeStorageModel.leadNo", { no: held(t("settings.nodeStorageModel.no")) }), strong),
    sections: [
      { name: t("settings.nodeStorageModel.neverDeleted"), icon: "i-shield", rows: kept },
      { name: t("settings.nodeStorageModel.whatGetsCleanedUp"), icon: "i-trash", rows: goes },
      {
        name: t("settings.nodeStorageModel.goodKnow"),
        icon: "i-tip",
        rows: [
          {
            id: "continue",
            name: t("settings.nodeStorageModel.canIContinueThreadAfter"),
            body: [t("settings.nodeStorageModel.yesFullThreadTranscriptStay")],
          },
          {
            id: "same-device",
            name: t("settings.nodeStorageModel.whatIfMyHubMachine"),
            body: [
              at.hub
                ? t("settings.nodeStorageModel.deviceRunsBothHubMachine")
                : t("settings.nodeStorageModel.evenWhenHubMachineRun"),
            ],
          },
        ],
      },
    ],
  };
}

/**
 * The rules in a line: the cap, and how soon the first of what each group's limits cover may go (`Idle 7+ days`). The
 * archived ones cover a thread's folder and its session files, never its worktree ([`workSaid`]), so that fact names
 * files, not all that is archived.
 */
export function rulesSaid(set: Retention, report: StorageReport | null): string[] {
  const at = (l: Limit) => limitNow(l, set, report);
  const first = (group: LimitGroup, name: string) => {
    const on = LIMITS.filter((l) => l.group === group).map(at).filter((v) => v > 0);
    if (!on.length) return t("settings.nodeStorageModel.kept", { name });
    const least = Math.min(...on);
    return least % DAY === 0 ? t("settings.nodeStorageModel.daysOrMore", { name, n: least / DAY }) : t("settings.nodeStorageModel.hoursOrMore", { name, n: least });
  };
  const cap = at(LIMITS[0]!);
  return [cap ? t("settings.nodeStorageModel.cap", { limitSaid: limitSaid("harness_max_mb", cap) }) : t("settings.nodeStorageModel.noCap"), first("idle", t("settings.nodeStorageModel.idle")), first("archived", t("settings.nodeStorageModel.archivedFiles"))];
}
