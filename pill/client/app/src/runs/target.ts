// Where a routine's runs go, and how often it runs, as the routine form reads
// and writes them. Pure, so the units test it without a page.

import type { Row } from "@pill/sync";

const s = (v: unknown): string => (typeof v === "string" ? v : "");

/** Where a turning routine's runs go (`RoutineTarget`). */
export type TargetKind = "new_thread" | "same_thread" | "thread" | "new_task" | "same_task" | "task";

export interface Target {
  kind: TargetKind;
  thread?: string;
  item?: string;
  outcome?: string;
}

const KINDS: readonly TargetKind[] = ["new_thread", "same_thread", "thread", "new_task", "same_task", "task"];

/** Where a routine's `does` sends its runs: `to`, or the thread it names the older way. Null for one that does not turn. */
export function targetOf(does: unknown): Target | null {
  const d = (does ?? {}) as Row;
  if (d.kind !== "turn") return null;
  const to = (d.to ?? null) as Row | null;
  const kind = KINDS.includes(s(to?.kind) as TargetKind) ? (s(to?.kind) as TargetKind) : "new_thread";
  if (kind === "new_thread" && s(d.thread)) return { kind: "thread", thread: s(d.thread) };
  const out: Target = { kind };
  if (s(to?.thread)) out.thread = s(to?.thread);
  if (s(to?.item)) out.item = s(to?.item);
  if (s(to?.outcome)) out.outcome = s(to?.outcome);
  return out;
}

/** A target as `routine.create` and `routine.update` send it in `does.to`. */
export function targetArgs(t: Target): Row {
  if (t.kind === "thread") return { kind: "thread", thread: t.thread ?? "" };
  if (t.kind === "task") return { kind: "task", item: t.item ?? "" };
  if (t.kind === "new_task" || t.kind === "same_task") return t.outcome ? { kind: t.kind, outcome: t.outcome } : { kind: t.kind };
  return { kind: t.kind };
}

/** Whether a target names everything it needs. */
export function targetReady(t: Target): boolean {
  if (t.kind === "thread") return !!t.thread;
  if (t.kind === "task") return !!t.item;
  return true;
}

/** Where its runs go, in words. `names` gives a row's title by its id. */
export function targetWords(t: Target | null, inProject: boolean, names: (id: string) => string): string {
  if (!t) return "";
  const named = (id: string | undefined, fallback: string) => (id && names(id)) || fallback;
  switch (t.kind) {
    case "new_thread":
      return inProject ? "A new discussion" : "A new thread";
    case "same_thread":
      return inProject ? "The same discussion" : "The same thread";
    case "thread":
      return named(t.thread, inProject ? "A discussion" : "A thread");
    case "new_task":
      return t.outcome ? `A new task in ${named(t.outcome, "an outcome")}` : "A new task";
    case "same_task":
      return t.outcome ? `The same task in ${named(t.outcome, "an outcome")}` : "The same task";
    case "task":
      return named(t.item, "A task");
  }
}

const MIN = 60_000;
export const WEEKDAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] as const;
export const WORKDAYS = WEEKDAYS.slice(0, 5);

/** How often, as the form offers it: by hand, every so long, or at a time of day. */
export const OFTEN: ReadonlyArray<{ key: string; words: string; every?: number; at?: "daily" | "weekdays" | "weekly" }> = [
  { key: "manual", words: "When I run it" },
  { key: "15m", words: "Every 15 minutes", every: 15 * MIN },
  { key: "1h", words: "Every hour", every: 60 * MIN },
  { key: "6h", words: "Every 6 hours", every: 6 * 60 * MIN },
  { key: "1d", words: "Every 24 hours", every: 24 * 60 * MIN },
  { key: "1w", words: "Every 7 days", every: 7 * 24 * 60 * MIN },
  { key: "daily", words: "Every day at", at: "daily" },
  { key: "weekdays", words: "Weekdays at", at: "weekdays" },
  { key: "weekly", words: "Every week on", at: "weekly" },
];

export interface Schedule {
  /** An `OFTEN` key, or `keep` for a schedule the form does not offer (left as it is). */
  often: string;
  /** Minutes after midnight, for a time of day. */
  time: number;
  /** The day, for once a week. */
  day: string;
}

/** The form's schedule for a routine's `when`. */
export function scheduleOf(when: unknown): Schedule {
  const w = (when ?? {}) as Row;
  const plain: Schedule = { often: "1d", time: 9 * 60, day: "mon" };
  if (!w.kind) return plain;
  if (w.kind === "manual") return { ...plain, often: "manual" };
  if (w.kind === "every") {
    const hit = OFTEN.find((o) => o.every === Number(w.interval));
    return { ...plain, often: hit ? hit.key : "keep" };
  }
  if (w.kind === "at") {
    const at = (w.at ?? {}) as Row;
    const times = ((at.times as number[] | undefined) ?? []).map(Number);
    const days = ((at.days as string[] | undefined) ?? []).map(String);
    if (times.length !== 1) return { ...plain, often: "keep" };
    const time = times[0]!;
    if (!days.length || days.length === 7) return { often: "daily", time, day: "mon" };
    if (days.length === 5 && WORKDAYS.every((d) => days.includes(d))) return { often: "weekdays", time, day: "mon" };
    if (days.length === 1) return { often: "weekly", time, day: days[0]! };
    return { ...plain, often: "keep" };
  }
  return { ...plain, often: "keep" };
}

/** The `when` a schedule sends; `keep` sends the routine's own. */
export function whenOf(sc: Schedule, kept: unknown): Row {
  const o = OFTEN.find((x) => x.key === sc.often);
  if (!o) return (kept ?? { kind: "manual" }) as Row;
  if (o.every) return { kind: "every", interval: o.every };
  if (o.at === "daily") return { kind: "at", at: { times: [sc.time], days: [] } };
  if (o.at === "weekdays") return { kind: "at", at: { times: [sc.time], days: [...WORKDAYS] } };
  if (o.at === "weekly") return { kind: "at", at: { times: [sc.time], days: [sc.day] } };
  return { kind: "manual" };
}

/**
 * When a routine runs, in words: the routines' page, the board and an entity's hover card all write it so (the hub's
 * `entity_detail::schedule` writes the same words).
 */
export function scheduleWords(when: unknown): string {
  const w = (when ?? {}) as Row;
  const MIN = 60_000;
  if (w.kind === "every") {
    const ms = Number(w.interval) || 0;
    if (ms > 0 && ms % (24 * 60 * MIN) === 0) return ms === 24 * 60 * MIN ? "Every day" : `Every ${ms / (24 * 60 * MIN)} days`;
    if (ms > 0 && ms % (60 * MIN) === 0) return ms === 60 * MIN ? "Every hour" : `Every ${ms / (60 * MIN)} h`;
    return `Every ${Math.round(ms / MIN)} min`;
  }
  if (w.kind === "at") {
    const at = (w.at ?? {}) as Row;
    const times = ((at.times as number[] | undefined) ?? []).map(clockText).join(", ");
    const days = (at.days as string[] | undefined) ?? [];
    return days.length ? `${days.map((d) => d.charAt(0).toUpperCase() + d.slice(1, 3)).join(", ")} at ${times}` : `Daily at ${times}`;
  }
  if (w.kind === "on") return `On ${typeof w.event === "string" ? w.event : ""}`;
  return "By hand";
}

/** `HH:MM` for minutes after midnight, and back (null for a time that is not one). */
export function clockText(m: number): string {
  return `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
}

export function minutesOf(text: string): number | null {
  const hit = /^(\d{1,2}):(\d{2})$/.exec(text.trim());
  if (!hit) return null;
  const [h, m] = [Number(hit[1]), Number(hit[2])];
  return h < 24 && m < 60 ? h * 60 + m : null;
}

/**
 * Whether the Routines screen lists a routine, for the place shown (`project`, or Home's null): every one but a
 * proposal; at Home, only the routines outside projects. The sidebar's count and the screen's title count both read
 * it, so the two always say the same number.
 */
export function listedRoutine(r: Row, project: string | null): boolean {
  if (r.state === "proposed") return false;
  if (project) return s((r.scope as Row | undefined)?.project) === project;
  const scope = (r.scope ?? {}) as Row;
  return !s(scope.project) && scope.kind !== "project";
}

// ------------------------------------------------------------------------------------------------------ the form
// Routines 7 (spec 7.11, "The form"; notes/spec/routines.md, "Refusals, each at its field"). The form's fields as one
// draft, the draft from a routine and back to the wire, and every refusal the wire would give, at its field, in the
// form's order. Pure, so the units test each refusal with no page. A limit is never printed in a hint: only in the
// refusal, once it is passed.

/** What an inline script may be run by, by its bare name (`ROUTINE_INTERPRETERS`). */
export const INTERPRETERS = ["bash", "sh", "zsh", "python3", "python", "node", "bun", "deno", "ruby", "perl"] as const;

/** The wire's limits (`routine_script.rs`), never printed in a hint. */
export const LIMITS = {
  scriptBytes: 65_536,
  programBytes: 1_024,
  args: 64,
  envKeys: 32,
  envKeyLen: 128,
  labels: 16,
  checkSeconds: 300,
  scriptSeconds: 570,
  programsSeconds: 570,
  waitSeconds: 3_600,
  everyMs: 60_000,
  perDay: 100_000,
  /** `ROUTINE_MAX_CONTEXT_MIN`. */
  contextTokens: 1_000,
} as const;

/** `ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT`: where a same-thread routine's thread rotates when it sets nothing, unless
 * its model's long-context price starts lower (then 80% of that point; only the hub knows each model's). */
export const CONTEXT_DEFAULT = 120_000;

/** Names a program is never given (`ROUTINE_ENV_DENIED`) and prefixes of them (`ROUTINE_ENV_DENIED_PREFIXES`). */
const ENV_DENIED = new Set([
  "PATH", "HOME", "SHELL", "USER", "LD_PRELOAD", "LD_LIBRARY_PATH", "LD_AUDIT", "BASH_ENV", "ENV", "IFS", "NODE_OPTIONS", "NODE_PATH",
  "PERLLIB", "ZDOTDIR", "GIT_SSH_COMMAND", "GIT_SSH", "GIT_EXEC_PATH", "SHELLOPTS", "BASHOPTS", "PS4", "PROMPT_COMMAND", "JAVA_TOOL_OPTIONS",
  "GIT_ASKPASS", "GIT_EXTERNAL_DIFF", "GIT_PROXY_COMMAND", "GIT_TEMPLATE_DIR", "SSH_ASKPASS", "SSH_ASKPASS_REQUIRE", "EDITOR", "VISUAL", "PAGER",
  "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS",
]);
const ENV_DENIED_PREFIXES = ["LD_", "DYLD_", "PYTHON", "RUBY", "PERL5", "GIT_CONFIG_"];

export type Starts = "schedule" | "event" | "watch";
export type RunsKind = "at" | "every" | "manual";
export type Slot = "watcher" | "check" | "script";

/** One program as the form edits it: the same editor serves the watcher, the check and the script. */
export interface ProgDraft {
  kind: "inline" | "argv";
  interpreter: string;
  content: string;
  program: string;
  /** One argument a line. */
  args: string;
  cwd: string;
  /** `default`, `node:<id>`, `kind:<node kind>` or `place:<id>` (`runsOnValue`). */
  runsOn: string;
  /** Names of secrets, split on spaces and commas. */
  canRead: string;
  /** Seconds, as typed; empty is the wire's own default. */
  stopAfter: string;
}

export interface Draft {
  name: string;
  starts: Starts;
  runs: RunsKind;
  /** "09:00, 13:30". */
  times: string;
  days: string[];
  /** "15 minutes", "6 hours". */
  every: string;
  event: string;
  labels: string;
  state: string;
  actor: string;
  channel: string;
  /** Seconds, as typed; empty is 5. */
  wait: string;
  /** Events that come while a run is going join it (else they are dropped). */
  join: boolean;
  watcher: ProgDraft;
  check: boolean;
  gate: ProgDraft;
  mode: "output" | "exit_code";
  script: boolean;
  prog: ProgDraft;
  wake: boolean;
  /** What the woken agent is told: a wake's text, or with a script the words it is woken with when the script fails. */
  says: string;
  /** Runs a day at most, as typed; empty is no limit. */
  perDay: string;
  /** A same-thread wake's `max_context_tokens`, as typed ("80K", "64,000"); empty is the hub's default. */
  maxContext: string;
}

const rowOf = (v: unknown): Row => (v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {});
const numOf = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** Where a program runs, as the form's picker holds it. */
export function runsOnValue(on: unknown): string {
  const o = rowOf(on);
  if (o.kind === "node" && s(o.node)) return `node:${s(o.node)}`;
  if (o.kind === "kind" && s(o.node_kind)) return `kind:${s(o.node_kind)}`;
  if (o.kind === "place" && s(o.place)) return `place:${s(o.place)}`;
  return "default";
}

/** The picker's value on the wire; null for the project's default (left out). */
export function runsOnOf(v: string): Row | null {
  const [k, ...rest] = v.split(":");
  const id = rest.join(":");
  if (!id) return null;
  if (k === "node") return { kind: "node", node: id };
  if (k === "kind") return { kind: "kind", node_kind: id };
  if (k === "place") return { kind: "place", place: id };
  return null;
}

/** A blank program: a bash script on the project's default machine. */
export const blankProg = (): ProgDraft => ({ kind: "inline", interpreter: "bash", content: "", program: "", args: "", cwd: "", runsOn: "default", canRead: "", stopAfter: "" });

/** A program on the wire (its script and what holds it: where it runs, what it reads, its limit) as the form's. */
export function progOf(script: unknown, holder: unknown): ProgDraft {
  const sc = rowOf(script);
  const h = rowOf(holder);
  const out = blankProg();
  if (sc.kind === "argv") {
    out.kind = "argv";
    out.program = s(sc.program);
    out.args = (Array.isArray(sc.args) ? sc.args : []).map((a) => (typeof a === "string" ? a : "")).join("\n");
    out.cwd = s(sc.cwd);
  } else if (sc.kind === "inline") {
    out.interpreter = s(sc.interpreter) || "bash";
    out.content = s(sc.content);
  }
  out.runsOn = runsOnValue(h.runs_on);
  out.canRead = (Array.isArray(h.env_keys) ? h.env_keys : []).filter((k): k is string => typeof k === "string").join(", ");
  const t = numOf(h.timeout_ms);
  out.stopAfter = t !== null ? String(Math.round(t / 1000)) : "";
  return out;
}

/** "15 minutes", "1 hour and 30 minutes": a length the form writes back into "Every". */
export function everyText(ms: number): string {
  let sec = Math.max(1, Math.round(ms / 1000));
  const parts: string[] = [];
  for (const [size, one] of [[86_400, "day"], [3_600, "hour"], [60, "minute"], [1, "second"]] as const) {
    const k = Math.floor(sec / size);
    if (k > 0) parts.push(`${k} ${one}${k === 1 ? "" : "s"}`);
    sec -= k * size;
  }
  return parts.length < 2 ? parts.join("") : `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`;
}

const UNIT: Record<string, number> = { s: 1000, sec: 1000, secs: 1000, second: 1000, seconds: 1000, m: MIN, min: MIN, mins: MIN, minute: MIN, minutes: MIN, h: 60 * MIN, hr: 60 * MIN, hrs: 60 * MIN, hour: 60 * MIN, hours: 60 * MIN, d: 24 * 60 * MIN, day: 24 * 60 * MIN, days: 24 * 60 * MIN };

/** "Every" as typed, in ms: "15 minutes", "6 h", "1 hour and 30 minutes", a bare number of minutes. Null when it is not a length. */
export function everyMs(text: string): number | null {
  const t = text.trim().toLowerCase().replace(/^every\s+/, "");
  if (!t) return null;
  if (/^\d+(?:\.\d+)?$/.test(t)) return Math.round(Number(t) * MIN);
  if (/^(?:an?\s+)?(hour|minute|day|second)$/.test(t)) return UNIT[t.replace(/^an?\s+/, "")]!;
  let total = 0;
  let rest = t.replace(/,|\band\b/g, " ");
  const part = /^\s*(\d+(?:\.\d+)?)\s*([a-z]+)\s*/;
  let m: RegExpExecArray | null;
  while ((m = part.exec(rest))) {
    const size = UNIT[m[2]!];
    if (!size) return null;
    total += Number(m[1]) * size;
    rest = rest.slice(m[0].length);
  }
  return rest.trim() || total <= 0 ? null : Math.round(total);
}

/** A time as a person types it, in minutes after midnight: "9", "9:30", "930", "09.30", "9pm", "9:30 pm". Null for none. */
export function typedTime(text: string): number | null {
  const m = /^(\d{1,2})(?:[:.h ]?(\d{2}))?\s*(am|pm|a|p)?$/i.exec(text.trim());
  if (!m) return null;
  let h = Number(m[1]);
  const min = Number(m[2] ?? 0);
  const half = m[3]?.[0]?.toLowerCase();
  if (half) {
    if (h < 1 || h > 12) return null;
    h = (h % 12) + (half === "p" ? 12 : 0);
  }
  return h < 24 && min < 60 ? h * 60 + min : null;
}

/**
 * "9:00, 13:30" as minutes after midnight, each once and in order. Null when any is not a time, or there is none. Each
 * is read as loosely as its field reads it once left ("9" is 09:00): on a phone Save may be pressed with the field still
 * in use.
 */
export function timesOf(text: string): number[] | null {
  const out = new Set<number>();
  for (const bit of text.split(/[,;]+|\band\b/).map((b) => b.trim()).filter(Boolean)) {
    // "9 pm" is one time, "9:00 13:30" two.
    const one = typedTime(bit);
    for (const m of one !== null ? [one] : bit.split(/\s+/).map(typedTime)) {
      if (m === null) return null;
      out.add(m);
    }
  }
  return out.size ? [...out].sort((a, b) => a - b) : null;
}

/** Lines of a text, blank ones dropped: the arguments, one a line. */
const linesOf = (text: string): string[] => text.split("\n").map((l) => l.replace(/\r$/, "")).filter((l) => l.trim() !== "");
/** Names of secrets, as typed: split on spaces and commas. */
export const namesOf = (text: string): string[] => text.split(/[\s,]+/).map((x) => x.trim()).filter(Boolean);
/** Labels, as typed: split on commas. */
export const labelsOf = (text: string): string[] => text.split(",").map((x) => x.trim()).filter(Boolean);

/** What sets a routine off that the form has fields for. */
const FORM_WHEN: readonly string[] = ["at", "every", "manual", "on", "watch"];

/**
 * Whether the form's draft holds all a routine is set to do, so that one made from it does the same. It has no place for
 * an integration's trigger (read as every day at 09:00), nor for a check's call to an integration or the secrets a
 * program is given under other names, which would be left out unsaid.
 */
export function formHolds(r: Row): boolean {
  const [when, gate, does] = [rowOf(r.when), rowOf(r.gate), rowOf(r.does)];
  const renamed = (holder: Row): boolean => Object.keys(rowOf(holder.env_secrets)).length > 0;
  return FORM_WHEN.includes(s(when.kind)) && !gate.integration_poll && ![when, gate, does].some(renamed);
}

/** The form's draft of a routine, or of a new one. */
export function draftOf(r?: Row | null): Draft {
  const d: Draft = {
    name: "",
    starts: "schedule",
    runs: "at",
    times: "09:00",
    days: [],
    every: "1 hour",
    event: "item.filed",
    labels: "",
    state: "",
    actor: "",
    channel: "",
    wait: "",
    join: true,
    watcher: blankProg(),
    check: false,
    gate: blankProg(),
    mode: "output",
    script: false,
    prog: blankProg(),
    wake: true,
    says: "",
    // A new routine says how far it goes by itself: the day's wakes a proposal is given (`ROUTINE_WAKES_A_DAY`).
    perDay: "24",
    maxContext: "",
  };
  if (!r) return d;
  d.name = s(r.name);
  const w = rowOf(r.when);
  const debounce = numOf(w.debounce_ms);
  if (w.kind === "at") {
    const at = rowOf(w.at);
    const times = (Array.isArray(at.times) ? at.times : []).filter((t): t is number => typeof t === "number");
    d.times = [...new Set(times)].sort((a, b) => a - b).map(clockText).join(", ");
    d.days = (Array.isArray(at.days) ? at.days : []).filter((x): x is string => typeof x === "string");
  } else if (w.kind === "every") {
    d.runs = "every";
    d.every = everyText(Number(w.interval) || 60 * MIN);
  } else if (w.kind === "manual") d.runs = "manual";
  else if (w.kind === "on") {
    d.starts = "event";
    d.event = s(w.event) || d.event;
    const f = rowOf(w.filter);
    d.labels = (Array.isArray(f.labels) ? f.labels : []).filter((x): x is string => typeof x === "string").join(", ");
    d.state = s(f.state);
    d.actor = s(f.actor_kind);
    d.channel = s(f.channel);
    d.join = w.coalesce !== false;
    d.wait = debounce !== null ? String(Math.round(debounce / 1000)) : "";
  } else if (w.kind === "watch") {
    d.starts = "watch";
    d.watcher = progOf(w.script, w);
    d.join = w.coalesce !== false;
    d.wait = debounce !== null ? String(Math.round(debounce / 1000)) : "";
  }
  if (r.gate) {
    const g = rowOf(r.gate);
    d.check = true;
    d.gate = progOf(g.script, g);
    d.mode = g.mode === "exit_code" ? "exit_code" : "output";
  }
  const does = rowOf(r.does);
  if (does.kind === "script") {
    d.script = true;
    d.prog = progOf(does.script, does);
    const e = does.on_error ? rowOf(does.on_error) : null;
    d.wake = !!e;
    d.says = s(e?.prompt);
  } else {
    d.wake = does.kind === "turn";
    d.says = s(does.text);
  }
  const limits = rowOf(rowOf(r.settings).limits);
  const perDay = numOf(limits.per_day);
  d.perDay = perDay !== null ? String(perDay) : "";
  const ceiling = numOf(rowOf(r.settings).max_context_tokens);
  d.maxContext = ceiling !== null && ceiling > 0 ? tokensText(ceiling) : "";
  return d;
}

/**
 * Tokens as typed: "80000", "80,000", "80_000", "80K", "16.1K", "1.5M", each with an optional "tokens" after it (as the
 * page says it: "64,000 tokens"). Commas group by threes only, so a decimal comma ("80,5K") is refused, never misread.
 * Parsed as digits, never multiplied, so "16.1K" is 16,100 exactly. Null for anything else, or for a part of a token.
 */
export function tokensOf(text: string): number | null {
  const m = /^(\d+(?:_\d+)*|\d{1,3}(?:,\d{3})+)(?:\.(\d+))?\s*([km]?)(?:\s*tokens?)?$/i.exec(text.trim());
  if (!m) return null;
  const unit = m[3]!.toLowerCase();
  const places = unit === "k" ? 3 : unit === "m" ? 6 : 0;
  const frac = (m[2] ?? "").replace(/0+$/, "");
  if (frac.length > places) return null;
  const n = Number(m[1]!.replace(/[,_]/g, "") + frac.padEnd(places, "0"));
  return Number.isSafeInteger(n) ? n : null;
}

/** Tokens as the field shows them again: "1M" or "1.5M" for tenths of a million, "80K" for whole thousands, else the digits ("80,500"). */
export function tokensText(n: number): string {
  if (n >= 1_000_000 && n % 100_000 === 0) return `${n / 1_000_000}M`;
  return n >= 1_000 && n % 1_000 === 0 ? `${n / 1_000}K` : n0(n);
}

/** Whether the draft's wake keeps one thread, so it has a context ceiling to set (`max_context_tokens`). */
export const rotates = (d: Draft, target: Target | null | undefined): boolean => d.wake && !d.script && target?.kind === "same_thread";

/** A same-thread wake's ceiling: past it, the next run clears the context in place. A discussion's, in a project. "at"
 * is held to the word before it (a no-break space), so a narrow label column never leaves it alone on a line. */
export const rotateLabel = (inProject: boolean): string => (inProject ? "Clear discussion context\u00a0at" : "Clear context\u00a0at");

/** The hint under `rotateLabel`: its unit, and the default it is left at (only the hub knows each model's limit). */
export const rotateHint = (_inProject: boolean): string => "Tokens. Empty is Automatic: up to 120K, or the model's limit if lower.";

/** The one line under "Check before each run": what a check is, and what it saves. */
export const CHECK_HINT = "A small program skips runs with nothing new, so they use no tokens.";

/** The programs a draft runs, in the order they run. */
export function draftSlots(d: Draft): Slot[] {
  const out: Slot[] = [];
  if (d.starts === "watch") out.push("watcher");
  if (d.check) out.push("check");
  if (d.script) out.push("script");
  return out;
}

export const progAt = (d: Draft, slot: Slot): ProgDraft => (slot === "watcher" ? d.watcher : slot === "check" ? d.gate : d.prog);

/** A refusal at a field: `field` is its key (`name`, `times`, `script.content`, `foot`), `text` what to do. */
export interface Refusal {
  field: string;
  text: string;
}

const bytes = (t: string): number => new TextEncoder().encode(t).length;
const n0 = (n: number) => n.toLocaleString("en-US");

/** Why a typed number of seconds is refused, or null: empty is the wire's default. */
function seconds(text: string, min: number, max: number): number | null | false {
  const t = text.trim();
  if (!t) return null;
  if (!/^\d+(?:\.\d+)?$/.test(t)) return false;
  const n = Number(t);
  return n >= min && n <= max ? n : false;
}

/** The first thing wrong with what a program can read, or null. */
function canReadRefusal(text: string): string | null {
  const names = namesOf(text);
  if (names.length > LIMITS.envKeys) return `A program can read ${LIMITS.envKeys} secrets at most`;
  for (let i = 0; i < names.length; i++) {
    const k = names[i]!;
    if (k.length > LIMITS.envKeyLen || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(k)) return `${k.slice(0, 40)} is not a name: use letters, digits and _, not starting with a digit. Name a secret, never give its value`;
    if (k.startsWith("PILL_")) return `${k}: names starting with PILL_ are set by pill.dev itself`;
    if (ENV_DENIED.has(k) || ENV_DENIED_PREFIXES.some((p) => k.startsWith(p))) return `${k} changes what a shell or loader runs, so a program is never given it`;
    if (names.slice(0, i).includes(k)) return `${k} is named twice`;
  }
  return null;
}

/** A full path: from the root, a home folder, or a drive. */
const fullPath = (p: string): boolean => /^(?:\/|~\/|[A-Za-z]:[\\/])/.test(p);

/** Every refusal of one program, in its editor's order. */
function progRefusals(slot: Slot, p: ProgDraft): Refusal[] {
  const out: Refusal[] = [];
  if (p.kind === "inline") {
    if (!p.content.trim()) out.push({ field: `${slot}.content`, text: `Write the ${slot}` });
    else if (bytes(p.content) > LIMITS.scriptBytes) out.push({ field: `${slot}.content`, text: `The ${slot} is ${n0(bytes(p.content) - LIMITS.scriptBytes)} bytes too long. ${n0(LIMITS.scriptBytes)} at most` });
  } else {
    const prog = p.program;
    if (!prog.trim() || prog.trim() !== prog || !fullPath(prog) || bytes(prog) > LIMITS.programBytes || /[\u0000-\u001f]/.test(prog))
      out.push({ field: `${slot}.program`, text: "Give the program’s full path, with no spaces around it" });
    if (linesOf(p.args).length > LIMITS.args) out.push({ field: `${slot}.args`, text: `A program takes ${LIMITS.args} arguments at most` });
  }
  const read = canReadRefusal(p.canRead);
  if (read) out.push({ field: `${slot}.canRead`, text: read });
  if (slot !== "watcher") {
    const max = slot === "check" ? LIMITS.checkSeconds : LIMITS.scriptSeconds;
    if (seconds(p.stopAfter, 1, max) === false) out.push({ field: `${slot}.stopAfter`, text: `Stop the ${slot} after 1 to ${max} seconds` });
  }
  return out;
}

/**
 * Every refusal of a draft, in the form's order, so the first is the first refused field. `target`: where a wake's runs
 * go, when the form sets it (a discussion or a task must be chosen); `inProject` names them so.
 */
export function refusals(d: Draft, ctx: { target?: Target | null; inProject?: boolean; creating?: boolean } = {}): Refusal[] {
  const out: Refusal[] = [];
  if (!d.name.trim()) out.push({ field: "name", text: "Give the routine a name" });
  if (d.starts === "schedule" && d.runs === "at" && timesOf(d.times) === null) out.push({ field: "times", text: "Write the times like 9:00 or 13:30" });
  if (d.starts === "schedule" && d.runs === "every") {
    const ms = everyMs(d.every);
    if (ms === null || ms < LIMITS.everyMs) out.push({ field: "every", text: "A routine runs once a minute at most. Write it like 15 minutes or 6 hours" });
  }
  if (d.starts === "event" && labelsOf(d.labels).length > LIMITS.labels) out.push({ field: "labels", text: `${LIMITS.labels} labels at most` });
  if (d.starts !== "schedule" && seconds(d.wait, 1, LIMITS.waitSeconds) === false) out.push({ field: "wait", text: "Wait from 1 second to 1 hour" });
  if (d.starts === "watch") out.push(...progRefusals("watcher", d.watcher));
  if (d.check) out.push(...progRefusals("check", d.gate));
  if (d.script) out.push(...progRefusals("script", d.prog));
  if (!d.script && !d.wake) out.push({ field: "does", text: "Choose what it does: a script, an agent, or both" });
  if (d.wake && !d.says.trim()) out.push({ field: "says", text: "Say what the agent should do" });
  if (d.wake && !d.script && ctx.target && !targetReady(ctx.target))
    out.push({ field: "target", text: ctx.target.kind === "task" ? "Choose a task" : ctx.inProject ? "Choose a discussion" : "Choose a thread" });
  // Under "Goes to" in Wakes, so before the day's limit in Limits.
  if (rotates(d, ctx.target) && d.maxContext.trim()) {
    const n = tokensOf(d.maxContext);
    if (n === null || n < LIMITS.contextTokens) out.push({ field: "maxContext", text: `Write it in tokens, like 80K. ${n0(LIMITS.contextTokens)} at least` });
  }
  // A new routine that runs programs says how often it may run: the approval card states that limit, and the hub gives
  // a member's routine none of its own.
  const perDay = d.perDay.trim();
  if (perDay ? !/^\d+$/.test(perDay) || Number(perDay) < 1 : !!ctx.creating && draftSlots(d).length > 0) out.push({ field: "perDay", text: "A limit is 1 at least" });
  else if (perDay && Number(perDay) > LIMITS.perDay) out.push({ field: "perDay", text: `A limit is ${n0(LIMITS.perDay)} at most` });
  if (d.check && d.script) {
    const c = seconds(d.gate.stopAfter, 1, LIMITS.checkSeconds);
    const sc = seconds(d.prog.stopAfter, 1, LIMITS.scriptSeconds);
    if (c !== false && sc !== false && (c ?? 30) + (sc ?? 60) > LIMITS.programsSeconds) out.push({ field: "foot", text: `The check and the script together may take ${LIMITS.programsSeconds} seconds at most` });
  }
  return out;
}

/** The foot's count of refusals: "1 thing to fix before this can be saved". */
export const toFix = (n: number): string => (n === 1 ? "1 thing to fix before this can be saved" : `${n0(n)} things to fix before this can be saved`);

/** The foot's saving button: "Review 3 programs" for a new routine with programs, else "Make routine" or "Save". */
export function saveLabel(d: Draft, changing: boolean): string {
  const n = draftSlots(d).length;
  if (changing) return "Save";
  if (!n) return "Make routine";
  return n === 1 ? "Review 1 program" : `Review ${n} programs`;
}

/** The sentence over the foot of a new routine with programs. */
export const REVIEW_NEXT = "This routine runs programs on your machines. Next you review and approve it before anything runs.";

/** The line under "Wake an agent" that says what the two switches come to together. */
export function doesLine(d: Draft): string {
  if (d.script && d.wake) return "With both on, the agent is woken only if the script fails.";
  if (d.script) return "Runs the script and wakes nobody.";
  if (d.wake) return "Wakes the agent on every run.";
  return "Turn on a script, an agent, or both.";
}

/**
 * The wake as the form's other parts set it, for `draftArgs`: where its runs go; outside a project, the model it runs
 * on and the role it wakes, as the routine had it (the form does not choose one: a project's routine always wakes its
 * Hive, which the hub sets).
 */
export function turnOf(target: Target, choice: { model?: string | null; harness?: string | null; effort?: string | null; speed?: string | null }, was: Row | null, inProject: boolean): Row {
  const turn: Row = { kind: "turn", text: "", to: targetArgs(target) };
  if (inProject) return turn;
  if (choice.model) {
    turn.model = choice.model;
    if (choice.harness) turn.harness = choice.harness;
    if (choice.effort) turn.effort = choice.effort;
    // Its speed only as the member picked it, with its model: left out, its threads run at Standard.
    if (choice.speed) turn.speed = choice.speed;
  }
  const role = s(rowOf(rowOf(was).does).role);
  if (role) turn.role = role;
  return turn;
}

/** One program on the wire: its script, and the fields of what holds it. */
function progArgs(p: ProgDraft, withStop: boolean): { script: Row; extra: Row } {
  const script: Row =
    p.kind === "argv"
      ? { kind: "argv", program: p.program, ...(linesOf(p.args).length ? { args: linesOf(p.args) } : {}), ...(p.cwd.trim() ? { cwd: p.cwd.trim() } : {}) }
      : { kind: "inline", interpreter: p.interpreter || "bash", content: p.content };
  const extra: Row = {};
  const on = runsOnOf(p.runsOn);
  if (on) extra.runs_on = on;
  const keys = namesOf(p.canRead);
  if (keys.length) extra.env_keys = keys;
  const stop = withStop ? seconds(p.stopAfter, 1, Number.MAX_SAFE_INTEGER) : null;
  if (typeof stop === "number") extra.timeout_ms = Math.round(stop * 1000);
  return { script, extra };
}

/**
 * The draft as `routine.create` and `routine.update` send it: `when`, `does`, `gate` (null to clear one on a change) and
 * the limits. `turn`: the wake as the form's other parts set it (where its runs go, its model), merged into `does`.
 * `settings`: the routine's settings as they were, which the limits are written into.
 */
export function draftArgs(d: Draft, turn: Row, settings: Row, was?: Row | null): { name: string; when: Row; does: Row; gate: Row | null; settings: Row } {
  let when: Row;
  const wait = seconds(d.wait, 1, LIMITS.waitSeconds);
  const debounce: Row = typeof wait === "number" ? { debounce_ms: Math.round(wait * 1000) } : {};
  if (d.starts === "event") {
    const filter: Row = {};
    const labels = labelsOf(d.labels);
    if (labels.length) filter.labels = labels;
    if (d.state.trim()) filter.state = d.state.trim();
    if (d.actor) filter.actor_kind = d.actor;
    if (d.channel.trim()) filter.channel = d.channel.trim();
    when = { kind: "on", event: d.event, ...(Object.keys(filter).length ? { filter } : {}), ...debounce, coalesce: d.join };
  } else if (d.starts === "watch") {
    const { script, extra } = progArgs(d.watcher, false);
    when = { kind: "watch", script, ...extra, ...debounce, coalesce: d.join };
  } else if (d.runs === "every") when = { kind: "every", interval: everyMs(d.every) ?? 60 * MIN };
  else if (d.runs === "manual") when = { kind: "manual" };
  else when = { kind: "at", at: { times: timesOf(d.times) ?? [], days: WEEKDAYS.filter((x) => d.days.includes(x)) } };
  let gate: Row | null = null;
  if (d.check) {
    const { script, extra } = progArgs(d.gate, true);
    gate = { script, ...extra, ...(d.mode === "exit_code" ? { mode: "exit_code" } : {}) };
  }
  let does: Row;
  if (d.script) {
    const { script, extra } = progArgs(d.prog, true);
    // The thread and the role a failed script wakes, as the routine had them: the form does not set them.
    const keptWake = rowOf(rowOf(rowOf(was).does).on_error);
    const wake: Row = { prompt: d.says.trim() };
    if (s(keptWake.thread)) wake.thread = s(keptWake.thread);
    if (s(keptWake.role)) wake.role = s(keptWake.role);
    does = { kind: "script", script, ...extra, ...(d.wake && d.says.trim() ? { on_error: wake } : {}) };
  } else does = { ...turn, kind: "turn", text: d.says.trim() };
  const limits: Row = { ...rowOf(settings.limits) };
  const perDay = d.perDay.trim();
  if (/^\d+$/.test(perDay) && Number(perDay) >= 1) limits.per_day = Number(perDay);
  else delete limits.per_day;
  const kept: Row = { ends: { kind: "never" }, ...settings };
  if (Object.keys(limits).length) kept.limits = limits;
  else delete kept.limits;
  // Only a wake that keeps one thread has a context ceiling to set here; empty is the hub's default. A wake that already
  // went to a thread it names keeps one set another way (by an agent, the hub's own tools): the editor offers no field
  // for it, and a save never drops it unseen. One moved there from keeping its own thread drops that thread's ceiling,
  // never carried onto the thread it names. Any other routine has none.
  const target = targetOf(turn);
  const ceiling = rotates(d, target) ? tokensOf(d.maxContext) : null;
  const wasNamed = targetOf(rowOf(rowOf(was).does))?.kind === "thread";
  const named = d.wake && !d.script && target?.kind === "thread" && wasNamed && (numOf(settings.max_context_tokens) ?? 0) > 0;
  if (ceiling !== null && ceiling >= LIMITS.contextTokens) kept.max_context_tokens = ceiling;
  else if (!named) delete kept.max_context_tokens;
  return { name: d.name.trim(), when, does, gate, settings: kept };
}

/**
 * What `routine.create` is sent for a draft's arguments. `note`: that of the routine it is made as; the form has no field
 * for it, so a copy takes it as it is.
 */
export function createArgs(a: ReturnType<typeof draftArgs>, scope: Row, note = ""): Row {
  return { scope, name: a.name, ...(note.trim() ? { note } : {}), when: a.when, does: a.does, settings: a.settings, ...(a.gate ? { gate: a.gate } : {}) };
}
