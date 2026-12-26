// The words and numbers of Settings' Advanced rows (General's Workspace, a project's Hive check-in and Wiki review, a
// role's sheet): the presets each choice offers, the default a value left out reads as (the hub's own, in
// `crates/proto/src/rows.rs` and `wiki.rs`), and what the search of Settings finds there. A saved value no preset names
// is offered in its place by size, never replaced. Pure, so the units read it without a page.

import { mins } from "./projectPage";

/** A choice's option, as the kit's select takes it. */
export interface AdvancedOption {
  value: string;
  name: string;
}

/** Seconds, as the page says a time: "30 s", "3 min", "1 min 30 s", "1 h". */
export function secsWord(n: number): string {
  const m = Math.floor(n / 60);
  const s = n % 60;
  return [m ? mins(m) : "", s || !m ? `${s} s` : ""].filter(Boolean).join(" ");
}
/** Tokens, short: "40k", "1M"; one that is no whole thousand in full, so a saved number is never rounded. */
export const tokensWord = (n: number): string => (n && n % 1_000_000 === 0 ? `${n / 1_000_000}M` : n % 1000 === 0 ? `${n / 1000}k` : n.toLocaleString("en-US"));
/** Tokens with their unit, as a choice says them: "40k tokens". */
export const tokensSaid = (n: number): string => `${tokensWord(n)} tokens`;

/** A choice of numbers: its presets, how one is said, what 0 is called where it has a meaning, and where 0 stands. */
export interface Presets {
  list: readonly number[];
  word: (n: number) => string;
  zero?: string;
  zeroLast?: boolean;
}

/** The options of a choice of numbers, a saved value its presets lack put in its place by size. */
export function presetOptions(p: Presets, saved: number): AdvancedOption[] {
  const all = p.list.includes(saved) ? [...p.list] : [...p.list, saved];
  const rank = (n: number) => (n === 0 && p.zeroLast ? Infinity : n);
  return all.sort((a, b) => rank(a) - rank(b)).map((n) => ({ value: String(n), name: n === 0 && p.zero !== undefined ? p.zero : p.word(n) }));
}

const num = (v: unknown, or: number): number => (typeof v === "number" && Number.isFinite(v) ? v : or);

// ------------------------------------------------------------ General: Auto-compact idle threads

export const IDLE_MODES: readonly AdvancedOption[] = [
  { value: "off", name: "Off" },
  { value: "waiting", name: "Waiting only" },
  { value: "idle", name: "All" },
];
export const IDLE_LEAD: Presets = { list: [15_000, 30_000, 60_000, 120_000, 180_000], word: (ms) => (ms % 1000 ? `${ms / 1000} s` : secsWord(ms / 1000)) };
export const IDLE_LEAST: Presets = { list: [10_000, 30_000, 50_000, 80_000, 120_000], word: tokensSaid };
/** What each reads as while it is not set (`IdleCompact::DEFAULT_LEAD_MS`, `DEFAULT_MIN_TOKENS`). */
export const IDLE_LEAD_DEFAULT = 30_000;
export const IDLE_LEAST_DEFAULT = 30_000;

/** `Workspace.idle_compact`: its mode, and the other two only where they are set, so one that is not follows the hub's default. */
export interface IdleCompact {
  mode: string;
  lead_ms?: number;
  min_tokens?: number;
}
export function idleCompactOf(raw: unknown): IdleCompact {
  const o = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  return {
    mode: o.mode === "waiting" || o.mode === "idle" ? o.mode : "off",
    ...(typeof o.lead_ms === "number" ? { lead_ms: o.lead_ms } : {}),
    ...(typeof o.min_tokens === "number" ? { min_tokens: o.min_tokens } : {}),
  };
}

// ------------------------------------------------------------ a project: Hive check-in

export const COALESCE: Presets = { list: [30, 60, 180, 300, 600], word: secsWord };
export const EMPTY_BACKOFF: Presets = { list: [0, 5, 15, 30, 60], word: mins, zero: "Off" };
/** The hub's `StaleIdleWakeMode`, every one of it and nothing else: any other is refused. */
export const STALE_WAKES: readonly AdvancedOption[] = [
  { value: "overlap_only", name: "Their own work" },
  { value: "all", name: "Same topic too" },
];

/** `Project.check_in_policy`'s advanced fields; a window of 0 is the least the hub keeps, 30 seconds. */
export function checkInPolicyOf(raw: unknown) {
  const o = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  return {
    micro: o.micro_check_ins !== false,
    coalesce: num(o.event_coalesce_secs, 180) || 30,
    route: o.route_item_events_to_owner !== false,
    backoff: num(o.empty_micro_backoff_mins, 15),
    stale: o.stale_work_idle_wakes === "all" ? "all" : "overlap_only",
  };
}

// ------------------------------------------------------------ a project: Wiki review

export const DEBOUNCE: Presets = { list: [15, 30, 60, 120, 0], word: (n) => `After ${mins(n)}`, zero: "At next review", zeroLast: true };
export const WARM_OVER: Presets = { list: [20_000, 40_000, 60_000, 80_000, 120_000], word: tokensSaid };
/** 0: by its context, no limit; it still starts afresh after a number of reviews. */
export const ROTATE_REVIEW: Presets = { list: [80_000, 120_000, 160_000, 200_000, 0], word: tokensSaid, zero: "No limit", zeroLast: true };

/** The advanced fields of a project's `wiki_review_schedule` row (none yet: every default). */
export function reviewTuningOf(raw: unknown) {
  const o = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  return {
    debounce: num(o.incremental_debounce_mins, 30),
    warm: o.warm_compact !== false,
    warmOver: num(o.warm_compact_over, 40_000),
    rotate: num(o.max_context_tokens, 120_000),
  };
}

// ------------------------------------------------------------ a role, and a thread's own prompt cache

/** Claude Code's prompt cache lifetimes; "" is Claude Code's own choice, or for a thread its role's. */
export const CACHE_TTLS: readonly AdvancedOption[] = [
  { value: "", name: "Automatic" },
  { value: "1h", name: "1 hour" },
  { value: "5m", name: "5 minutes" },
];
/** 0 stands for none set: the hub keeps no number then. */
export const ROTATE_ROLE: Presets = { list: [0, 120_000, 150_000, 200_000, 300_000], word: tokensSaid, zero: "Never" };

/** What a role's Advanced says while it is shut: only what is not as every role has it ("Cache 1h · Fresh over 150k"). */
export const roleAdvancedSays = (ttl: string, rotate: number): string => [ttl && `Cache ${ttl}`, rotate ? `Fresh over ${tokensWord(rotate)}` : ""].filter(Boolean).join(" · ");

/** The change to a role's advanced fields: what is set, and what `clear` empties. Nothing for what stays. */
export function roleAdvancedChange(was: { prompt_cache_ttl?: unknown; auto_rotate_over?: unknown }, ttl: string, rotate: number): { set: Record<string, unknown>; clear: string[] } {
  const set: Record<string, unknown> = {};
  const clear: string[] = [];
  const wasTtl = typeof was.prompt_cache_ttl === "string" ? was.prompt_cache_ttl : "";
  const wasRotate = num(was.auto_rotate_over, 0);
  if (ttl !== wasTtl) ttl ? (set.prompt_cache_ttl = ttl) : clear.push("prompt_cache_ttl");
  if (rotate !== wasRotate) rotate ? (set.auto_rotate_over = rotate) : clear.push("auto_rotate_over");
  return { set, clear };
}

// ------------------------------------------------------------ the search of Settings

/** The Advanced parts a find can open, by their button's id. */
export const GENERAL_ADVANCED = "gen-adv";
export const CHECK_IN_ADVANCED = "pj-hc-adv";
export const REVIEW_ADVANCED = "pj-wr-adv";

/**
 * A row inside an Advanced part, as the search finds it: `adv` is the part to open, `or` the row to land on while this
 * one is not drawn (the switch or choice it waits on is off).
 */
export interface AdvancedFind {
  name: string;
  words: string;
  adv: string;
  or?: string;
}

// `words` keeps what each row was called and what the hub calls it, so either finds it.
const IDLE = "Auto-compact idle threads";
export const GENERAL_ADVANCED_FINDS: readonly AdvancedFind[] = [
  { name: IDLE, words: "advanced auto compact idle threads compaction context tokens prompt cache waiting background work", adv: GENERAL_ADVANCED },
  { name: "Time before cache expires", words: "advanced auto compact idle lead time prompt cache expiry", adv: GENERAL_ADVANCED, or: IDLE },
  { name: "Minimum context", words: "advanced auto compact idle tokens threshold", adv: GENERAL_ADVANCED, or: IDLE },
];
const EVENTS = "Check in on events";
export const CHECK_IN_ADVANCED_FINDS: readonly AdvancedFind[] = [
  { name: EVENTS, words: "advanced hive check-in event micro check-ins", adv: CHECK_IN_ADVANCED },
  { name: "Batch events for", words: "advanced hive check-in event coalescing window burst debounce", adv: CHECK_IN_ADVANCED, or: EVENTS },
  { name: "Reuse the task's Hive thread", words: "advanced hive check-in route item events to active coordinator owner", adv: CHECK_IN_ADVANCED, or: EVENTS },
  { name: "Pause after empty check-ins", words: "advanced hive empty check-in backoff quiet", adv: CHECK_IN_ADVANCED, or: EVENTS },
  { name: "Wake idle threads for", words: "advanced hive check-in stale-work stale work idle wakes overlap matches", adv: CHECK_IN_ADVANCED },
];
const WARM = "Compact after review";
export const REVIEW_ADVANCED_FINDS: readonly AdvancedFind[] = [
  { name: "Refresh outdated pages", words: "advanced wiki review watch-path watch path refresh debounce flagged early scheduled", adv: REVIEW_ADVANCED, or: WARM },
  { name: WARM, words: "advanced wiki review while warm compaction prompt cache", adv: REVIEW_ADVANCED },
  { name: "Compact when over", words: "advanced wiki review warm compaction threshold tokens context", adv: REVIEW_ADVANCED, or: WARM },
  { name: "Fresh discussion over", words: "advanced wiki rotate review thread over session tokens context", adv: REVIEW_ADVANCED },
];
