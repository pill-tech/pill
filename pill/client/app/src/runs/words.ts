// Routines, from the wire to words (spec 7.11; the chapter's tables 1 to 7, notes/spec/routines.md). Pure, so the
// units test every row with no page (test/routines-words.test.mjs). The screens (Runs.tsx) draw what this returns.
//
// Two rules hold for everything here:
// - A value that is not set is a word, or its row is left out. Nothing returns "undefined", "null", "NaN",
//   "[object …]" or a bare dash: every value goes through `put`, and a row through `fact`, which drops it when empty.
// - No wire name reaches the screen. Where the hub's own message says "the gate", the screen says "the check"
//   (`hubText`, A10 and gap G23).
//
// The wire is `crates/proto/src/rows.rs` (`Routine`, `Run`) and `crates/proto/src/routine_script.rs` (programs, the
// check, the watcher, outcomes). A watcher's health (`RoutineWatchStatus`) is one of `stopped`, `starting`, `running`,
// `backoff`, `crashed` and `waiting { node, reason }`. A node's report that it gave up on a watcher (`failed` with
// `parked`) is never a state the client sees: the record turns it into `crashed` at once. "Watcher failed" reads the
// watcher's own state (`backoff` or `crashed`) and never a run's error stage: no hub sets `error.stage` to `watch`
// (G23), so a run that carries it reads as a plain failure.

import type { Row } from "@pill/sync";
import { dur } from "../times";
import { CONTEXT_DEFAULT, clockText, rotateLabel } from "./target";

// ------------------------------------------------------------------------------------------------- safe values

/** A whole value that only says nothing: the words a template or the DOM prints for a missing value, or a bare dash. */
const JUNK = /^(?:undefined|null|nan|\[object(?: [^\]]*)?\]|[-\u2010-\u2015\u00b7\u2022]+)$/i;

/**
 * Any value as text that is safe to draw: a trimmed string, a finite number (`5,000`), else `fallback` (`""` when left
 * out). Never "undefined", "null", "NaN", "[object …]" or a bare dash.
 */
export function put(v: unknown, fallback = ""): string {
  if (typeof fallback !== "string" || JUNK.test(fallback.trim())) fallback = "";
  if (typeof v === "string") {
    const t = v.trim();
    return t && !JUNK.test(t) ? t : fallback;
  }
  if (typeof v === "number" && Number.isFinite(v)) return v.toLocaleString("en-US");
  if (typeof v === "bigint") return v.toLocaleString("en-US");
  return fallback;
}

/** Whether a value says something (`put` would draw it). */
export const has = (v: unknown): boolean => put(v) !== "";

/** One row of a section: its label, its value and an optional line of help under the value. */
export interface Fact {
  label: string;
  value: string;
  help?: string;
}

/** A row, or null when its value is not set (the row is left out). */
export function fact(label: string, value: unknown, help?: unknown): Fact | null {
  const v = put(value);
  if (!v) return null;
  const h = put(help);
  return h ? { label, value: v, help: h } : { label, value: v };
}

/** The rows that are set, in order. */
export function facts(...rows: Array<Fact | null | undefined | false>): Fact[] {
  return rows.filter((r): r is Fact => !!r && typeof r === "object" && typeof r.label === "string" && put(r.value) !== "");
}

const row = (v: unknown): Row => (v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {});
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const strs = (v: unknown): string[] => list(v).map((x) => put(x)).filter(Boolean);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const cap = (s: string): string => (s ? s.charAt(0).toUpperCase() + s.slice(1) : s);
/**
 * The first letter small, for a sentence that goes on after a colon or a comma. The first word is left as it is when it
 * is a name or a code: a possessive ("Sam's Mac"), one of ours ("Hive", "Pill", "Mac"), or a word with a capital, a dot
 * or a digit after its first letter ("GitHub", "API", "Gate.io", "B12").
 */
const low = (s: string): string => {
  const first = /^\S+/.exec(s)?.[0] ?? "";
  if (!/^[A-Z][a-z]/.test(first)) return s;
  if (/^[A-Z][a-z]*['’]s$/.test(first) || /^(?:Hive|Pill|Mac)\b/.test(first) || /[A-Z0-9.]/.test(first.slice(1).replace(/[.,:;!?]+$/, ""))) return s;
  return s.charAt(0).toLowerCase() + s.slice(1);
};

/** "a", "a and b", "a, b and c". */
export function and(xs: readonly string[]): string {
  const ys = strs(xs);
  if (ys.length < 2) return ys.join("");
  return `${ys.slice(0, -1).join(", ")} and ${ys[ys.length - 1]}`;
}

/** "1 run", "126 runs", "5,000 runs". */
export function count(n: number, one: string, many?: string): string {
  const word = put(one) || "thing";
  return `${put(n, "0")} ${n === 1 ? word : put(many) || `${word}s`}`;
}

// ---------------------------------------------------------------------------------------------------- times

const SEC = 1000;
const MIN = 60 * SEC;
const HOUR = 60 * MIN;
const DAY_MS = 24 * HOUR;

/**
 * A length a person set, in words (ruling 27: a limit or a schedule is written out, never abbreviated): "5 seconds",
 * "1 minute", "6 hours", "2 days", and a mixed one in its parts, "1 minute and 30 seconds", "1 hour, 30 minutes and
 * 30 seconds". Rounded to the second (anything under one is 1 second). "" when it is not a length.
 */
export function span(ms: unknown): string {
  const n = num(ms);
  if (n === null || n <= 0) return "";
  let s = Math.max(1, Math.round(n / SEC));
  const parts: string[] = [];
  for (const [size, one] of [[86_400, "day"], [3_600, "hour"], [60, "minute"], [1, "second"]] as const) {
    const k = Math.floor(s / size);
    if (k > 0) parts.push(count(k, one));
    s -= k * size;
  }
  return and(parts);
}

/**
 * How long something ran, measured (ruling 27): the app's `dur()` ("40 s", "2 min", "1 h"), and "under 1 s" for a time
 * under a second (A3). "" when the wire gives no time (a missing value, or the 0 the wire defaults to).
 */
export function took(ms: unknown): string {
  const n = num(ms);
  if (n === null || n <= 0) return "";
  return n < SEC ? "under 1 s" : dur(n);
}

/** A clock time with two digits for the hour (ruling 40): "09:00". "" for a minute that is not one of a day. */
export function clock(minutes: unknown): string {
  const n = num(minutes);
  if (n === null || n < 0 || n >= 24 * 60 || !Number.isInteger(n)) return "";
  return clockText(n);
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** The local time of a moment, "09:12" today and "7 Dec, 09:12" another day. "" when unknown. */
export function at(ms: unknown, now = Date.now()): string {
  const n = num(ms);
  if (n === null || n <= 0) return "";
  const d = new Date(n);
  const hm = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  if (d.toDateString() === new Date(now).toDateString()) return hm;
  const year = d.getFullYear() === new Date(now).getFullYear() ? "" : ` ${d.getFullYear()}`;
  return `${d.getDate()} ${MONTHS[d.getMonth()]}${year}, ${hm}`;
}

// ------------------------------------------------------------------------------------------------ names

/** How the screen names what the wire gives by id. Each returns nothing for a row that is gone. */
export interface Names {
  /** A project's name, by its id. */
  project?: (id: string) => string | undefined;
  /** A machine's name, by its node id. */
  machine?: (id: string) => string | undefined;
  /** A place's name, by its id. */
  place?: (id: string) => string | undefined;
  /** A role's name, by its id. */
  role?: (id: string) => string | undefined;
  /** Now, for "since" and "in 40 seconds". */
  now?: number;
}

const named = (f: ((id: string) => string | undefined) | undefined, id: unknown): string => {
  const key = put(id);
  return key && f ? put(f(key)) : "";
};

/** The project a routine belongs to, by name; "" for the workspace's own. "this project" when its name is not known. */
export function projectOf(r: Row, n: Names = {}): string {
  n = n ?? {};
  r = row(r);
  const scope = row(r.scope);
  const id = put(scope.project);
  if (!id && scope.kind !== "project") return "";
  return named(n.project, id) || "this project";
}

// ------------------------------------------------------------------------------------- 1. the trigger

export const DAYS: Readonly<Record<string, string>> = { mon: "Monday", tue: "Tuesday", wed: "Wednesday", thu: "Thursday", fri: "Friday", sat: "Saturday", sun: "Sunday" };
const WEEK = Object.keys(DAYS);

/** The days of a schedule: "Every day", "Every weekday", "Every weekend", "Every Monday and Thursday". */
export function days(ds: unknown): string {
  const picked = WEEK.filter((d) => strs(ds).includes(d));
  if (!picked.length || picked.length === 7) return "Every day";
  if (picked.join() === "mon,tue,wed,thu,fri") return "Every weekday";
  if (picked.join() === "sat,sun") return "Every weekend";
  return `Every ${and(picked.map((d) => DAYS[d]!))}`;
}

/** What follows "Every": "15 minutes", "hour", "6 hours", "1 minute and 30 seconds" (only a lone single unit drops its 1). */
function every(ms: unknown): string {
  return span(ms).replace(/^1 (second|minute|hour|day)$/, "$1");
}

/** The length of an interval on the wire, in ms; 0 for a schedule that has none. */
export const everyLength = (when: unknown): number => Math.max(0, num(row(when).interval) ?? 0);

/** Events a routine listens to: what happens, and what happened (the ledger). */
export const EVENTS: Readonly<Record<string, readonly [string, string]>> = {
  "item.filed": ["a task is filed", "A task was filed"],
  "item.closed": ["a task is closed", "A task was closed"],
  "thread.created": ["a thread is started", "A thread was started"],
  "page.written": ["a wiki doc is written", "A wiki doc was written"],
};

/** An event as it happens ("a task is filed"); one this list does not know is "something happens". */
export const eventWords = (name: unknown): string => EVENTS[put(name)]?.[0] ?? "something happens";
/** An event as it happened ("A task was filed"); one this list does not know is "Something happened". */
export const eventPast = (name: unknown): string => EVENTS[put(name)]?.[1] ?? "Something happened";

/** The trigger as one sentence: the list, the page's "Runs" and the approval card's "Starts". */
export function trigger(r: Row, n: Names = {}): string {
  n = n ?? {};
  r = row(r);
  const w = row(r.when);
  const proj = projectOf(r, n);
  switch (w.kind) {
    case "at": {
      const a = row(w.at);
      const minutes = [...new Set(list(a.times).filter((t): t is number => clock(t) !== ""))].sort((x, y) => x - y);
      const times = and(minutes.map(clock));
      return times ? `${days(a.days)} at ${times}` : days(a.days);
    }
    case "every": {
      const e = every(w.interval);
      return e ? `Every ${e}` : "Every so often";
    }
    case "manual":
      return "Only when you run it";
    case "on":
      return `When ${eventWords(w.event)}${proj ? ` in ${proj}` : ""}`;
    case "watch":
      return `Watching with a program on ${where(w.runs_on, r, n)}`;
    default:
      // A kind this client does not know: no sentence, rather than a guess.
      return "";
  }
}

/** The trigger's kind, as the page's "Kind" row says it. */
export function triggerKind(r: Row): string {
  r = row(r);
  const k = row(r.when).kind;
  if (k === "on") return "On an event";
  if (k === "watch") return "Watch";
  return "Schedule";
}

// ------------------------------------------------------------------------- 2. an event and its filter

export const ACTORS: Readonly<Record<string, string>> = { member: "A person in the workspace", thread: "An agent", hub: "Pill itself", outside: "Someone outside" };

/** "Done by": who did what set it off. No filter is "Anyone". */
export const doneBy = (kind: unknown): string => ACTORS[put(kind)] ?? "Anyone";

/**
 * How it waits for more after the first event (or, for a watcher, the first line): the fact, and the sentence for what
 * comes meanwhile. The wire's default is 5 seconds.
 */
export function waits(when: unknown): { value: string; help: string } {
  const w = row(when);
  const ms = num(w.debounce_ms) ?? 5000;
  const what = w.kind === "watch" ? "line" : "event";
  return {
    value: `${cap(span(ms) || "5 seconds")} after the first ${what}.`,
    help: w.coalesce === false ? "What arrives meanwhile is dropped." : "What arrives meanwhile joins the same run.",
  };
}

/** The event's filter as the page's rows: "With every label" (the chips), "In the state", "Done by", "From the channel". */
export function filterFacts(when: unknown): { labels: string[]; facts: Fact[] } {
  const f = row(row(when).filter);
  return {
    labels: strs(f.labels),
    facts: facts(fact("In the state", f.state), { label: "Done by", value: doneBy(f.actor_kind) }, fact("From the channel", f.channel)),
  };
}

// ---------------------------------------------------- 3. a program: the watcher, the check, the script

// As the hub reads a kind (`of_kind`, hub/src/connections.rs): `any` or nothing is every machine; `mac`, `macos`,
// `darwin` and `osx` are a Mac; anything else is a word of the system, the CPU or a machine's name.
const KINDS: Readonly<Record<string, string>> = { "": "any machine", any: "any machine", mac: "any Mac", macos: "any Mac", darwin: "any Mac", osx: "any Mac", linux: "any Linux machine", windows: "any Windows machine" };

/** Where a program runs, to follow "on": a machine by name, or which machines may take it. */
export function where(runsOn: unknown, r: Row, n: Names = {}): string {
  n = n ?? {};
  r = row(r);
  const on = row(runsOn);
  switch (on.kind) {
    case "node":
      return named(n.machine, on.node) || "a machine that is no longer here";
    case "kind": {
      const k = put(on.node_kind);
      return KINDS[k.toLowerCase()] ?? `any ${k} machine`;
    }
    case "place":
      return `any machine at ${named(n.place, on.place) || "a place that is no longer here"}`;
    default: {
      const proj = projectOf(r, n);
      return proj ? `any machine that serves ${proj}` : "any machine that serves the workspace";
    }
  }
}

/** The page's "Runs on" value. */
export const runsOn = (on: unknown, r: Row, n: Names = {}): string => cap(where(on, row(r), n ?? {}));

/** "Can read": the names of the secrets (never their values), or "No secrets". */
export function canRead(envKeys: unknown): { names: string[]; value: string } {
  const names = strs(envKeys);
  return names.length ? { names, value: "Names only, never values" } : { names, value: "No secrets" };
}

/** "Stops after": a check stops after 30 seconds and a script after 60 when the wire says nothing. */
export function stopsAfter(timeoutMs: unknown, of: "check" | "script"): string {
  return span(num(timeoutMs) ?? (of === "check" ? 30_000 : 60_000)) || (of === "check" ? "30 seconds" : "1 minute");
}

/** How the check's ending is read (`gate.mode`): the page's sentence and the form's choice. */
export function goesAhead(mode: unknown): { sentence: string; form: string } {
  return mode === "exit_code"
    ? { sentence: "Goes ahead when the check exits with 0. Skips when it exits with 1.", form: "It exits with 0" }
    : { sentence: "Goes ahead when the check prints something. Skips when it prints nothing.", form: "It prints something" };
}

/** "Skipped today": "9 runs, no tokens used", or "None". */
export function skippedToday(n: unknown): string {
  const k = num(n);
  return k && k > 0 ? `${count(k, "run")}, no tokens used` : "None";
}

const lines = (text: string): number => (text ? text.replace(/\n$/, "").split("\n").length : 0);

/** A program as the page shows it: its kind, its rows and its block's caption ("bash, 84 lines"). */
export interface Program {
  kind: "Script" | "Program";
  /** The rows above the block: "Written in", or "Program", "Arguments" and "Folder". */
  facts: Fact[];
  /** The text the block shows: the script, or the arguments one per line. */
  text: string;
  /** The caption over the block. `card` is the approval card's longer form. */
  caption: string;
  card: string;
}

/** A program (`RoutineScript`): an inline script, or a program with its arguments and no shell. */
export function program(script: unknown): Program {
  const s = row(script);
  if (s.kind === "argv") {
    const args = list(s.args).map((a) => (typeof a === "string" ? a : ""));
    const n = args.length;
    const shown = n === 0 ? "no arguments" : n === 1 ? "1 argument" : `${put(n)} arguments, one per line`;
    return {
      kind: "Program",
      facts: facts(fact("Program", s.program), { label: "Arguments", value: n ? count(n, "argument") : "None" }, { label: "Folder", value: put(s.cwd, "The routine's own folder") }),
      text: args.join("\n"),
      caption: `No shell, ${shown}`,
      card: `Program, no shell, ${shown}`,
    };
  }
  const text = typeof s.content === "string" ? s.content : "";
  const lang = put(s.interpreter).split(/[\\/]/).pop() || "";
  const ln = lines(text);
  const size = ln ? count(ln, "line") : "empty";
  return {
    kind: "Script",
    facts: facts(fact("Written in", lang)),
    text,
    caption: lang ? `${lang}, ${size}` : cap(size),
    card: lang ? `Script in ${lang}, ${size}` : `Script, ${size}`,
  };
}

// ------------------------------------------------------------------- 4. what it does, and where

export const GOES_TO: Readonly<Record<string, string>> = {
  new_thread: "A new thread each run",
  same_thread: "The same thread each run",
  thread: "One thread",
  new_task: "A new task each run",
  same_task: "The same task each run",
  task: "One task",
};

/** "Goes to": where each run of a wake goes (`to`, or the thread it names the older way). */
export function goesTo(does: unknown): string {
  const d = row(does);
  if (d.kind !== "turn") return "";
  const to = put(row(d.to).kind) || "new_thread";
  if (to === "new_thread" && put(d.thread)) return GOES_TO.thread!;
  return GOES_TO[to] ?? GOES_TO.new_thread!;
}

/**
 * Who a wake wakes, to follow "Wakes": the role it names, else a project's Hive, else the assistant. A role it names that
 * is gone is said so ("a role that is no longer here"), never taken for someone else. The page's "Who" row is `cap()` of it.
 */
export function who(r: Row, n: Names = {}): string {
  n = n ?? {};
  r = row(r);
  const d = row(r.does);
  if (put(d.role)) return named(n.role, d.role) || "a role that is no longer here";
  return projectOf(r, n) ? "Hive" : "the assistant";
}

const sameMachine = (a: unknown, b: unknown): boolean => {
  const x = row(a);
  const y = row(b);
  const kind = (v: Row) => put(v.kind) || "project_default";
  return kind(x) === kind(y) && put(x.node) === put(y.node) && put(x.node_kind) === put(y.node_kind) && put(x.place) === put(y.place);
};

/** What a routine does, one part each, a program always before an agent. */
export function doesParts(r: Row, n: Names = {}): string[] {
  n = n ?? {};
  r = row(r);
  const out: string[] = [];
  const g = r.gate ? row(r.gate) : null;
  const d = row(r.does);
  const proj = projectOf(r, n);
  if (g && d.kind === "script" && sameMachine(g.runs_on, d.runs_on)) out.push(`Runs a check, then a script, on ${where(d.runs_on, r, n)}`);
  else {
    if (g) out.push(`Runs a check on ${where(g.runs_on, r, n)}`);
    if (d.kind === "script") out.push(`Runs a script on ${where(d.runs_on, r, n)}`);
  }
  if (d.kind === "turn") out.push(`Wakes ${who(r, n)}${proj ? ` in ${proj}` : ""}`);
  if (d.kind === "file") out.push("Files tasks from what it reads");
  if (d.kind === "check") out.push(put(d.name) ? `Reports the check ${put(d.name)}` : "Reports a check");
  return out;
}

/** What a routine does, as the list's one sentence: "Runs a check on Build box, then wakes Hive in Atlas". */
export function does(r: Row, n: Names = {}): string {
  n = n ?? {};
  r = row(r);
  const parts = doesParts(r, n);
  return parts.map((s, i) => (i ? low(s) : s)).join(", then ");
}

/** "If it fails": whom a failed script wakes and with what words, or "Wakes nobody". */
export function ifItFails(does: unknown): { value: string; says: string } {
  const e = row(row(does).on_error);
  const says = put(e.prompt);
  if (!row(does).on_error || !says) return { value: "Wakes nobody", says: "" };
  return { value: put(e.thread) ? "Wakes its thread with these words:" : "Wakes a new thread with these words:", says };
}

/**
 * "Place": where the woken agent works, never a program's machine. `settings.target` when it is set; else the place the
 * routine is pinned to (`settings.place`, as the "Model and place" picker writes it); else the usual place.
 */
export function placeWords(r: Row, n: Names = {}): string {
  n = n ?? {};
  r = row(r);
  const s = row(r.settings);
  const t = put(s.target);
  const proj = projectOf(r, n);
  const usual = proj ? `The usual place for ${proj}` : "The usual place";
  if (t.startsWith("node:")) return named(n.machine, t.slice(5)) || "A machine that is no longer here";
  if (t.startsWith("sandbox:")) return "A cloud sandbox";
  if (t.startsWith("vm:")) return `A virtual machine on ${named(n.machine, t.slice(3)) || "a machine that is no longer here"}`;
  if (put(s.place)) return named(n.place, s.place) || "A place that is no longer here";
  return usual;
}

/** The Script section's empty line, or null when it has a script. */
export function noScript(r: Row): string | null {
  r = row(r);
  const k = row(r.does).kind;
  if (k === "script") return null;
  return k === "turn" ? "No script. This routine only wakes an agent." : "No script.";
}

/** The Wakes section's empty lines, or null when it wakes an agent on every run. */
export function noWake(r: Row): string[] | null {
  r = row(r);
  const d = row(r.does);
  if (d.kind === "turn") return null;
  if (d.kind === "script" && ifItFails(d).says) return ["Nobody, unless the script fails.", "Then an agent is woken with the words under \"If it fails\"."];
  return d.kind === "script" ? ["Nobody. This routine only runs its script."] : ["Nobody."];
}

/** The Check first section's empty line, or null when it has a check. */
export const noCheck = (r: Row): string | null => (row(r).gate ? null : "No check. Every trigger starts a run.");

/** The Limits section's rows: "Runs a day", "Runs in all" (left out with no cap), "Runs so far", "Ends". */
export function limits(r: Row, now = Date.now()): Fact[] {
  r = row(r);
  const s = row(r.settings);
  const l = row(s.limits);
  const perDay = num(l.per_day);
  const cap_ = num(l.cap);
  const runs = num(r.runs) ?? 0;
  return facts(
    { label: "Runs a day", value: perDay !== null ? `Up to ${put(perDay)}` : "No limit" },
    cap_ !== null ? { label: "Runs in all", value: `Up to ${put(cap_)}` } : null,
    { label: "Runs so far", value: runs > 0 ? put(runs) : "None yet" },
    fact("Ends", ends(s.ends, now)),
  );
}

/** "Ends": "Never" (as the shipped page says it), after N runs, or on a date. "" only when the wire gives nothing to read. */
export function ends(e: unknown, now = Date.now()): string {
  const x = row(e);
  if (x.kind === "never") return "Never";
  if (x.kind === "after") {
    const k = num(x.runs);
    return k && k > 0 ? `After ${count(k, "run")}` : "";
  }
  if (x.kind === "on") {
    const d = num(x.date);
    if (!d || d <= 0) return "";
    const day = new Date(d);
    const year = day.getFullYear() === new Date(now).getFullYear() ? "" : ` ${day.getFullYear()}`;
    return `On ${day.getDate()} ${MONTHS[day.getMonth()]}${year}`;
  }
  return "";
}

/** "Quiet hours": "22:00 to 07:00." and what happens to a run inside them. "" with none. */
export function quietHours(q: unknown): { value: string; help: string } | null {
  const x = row(q);
  const from = clock(x.from);
  const to = clock(x.to);
  if (!from || !to) return null;
  return { value: `${from} to ${to}`, help: "A run that falls inside waits for the end." };
}

/** "Looks back": how far back it reads again. "" with none. */
export const looksBack = (ms: unknown): string => span(ms);

/** The routine's own state beside its name: "Off", "Testing", or nothing when it is on. */
export function stateWord(r: Row): string {
  r = row(r);
  if (r.state === "off") return "Off";
  if (r.state === "test") return "Testing";
  return "";
}

// ------------------------------------------------------------------------------- 5. the watcher

export type HealthIcon = "stop" | "power" | "pulse" | "pause" | "loop" | "fault";

/** A watcher's health: a 16px icon, one word, a detail; retrying and crashed add a sentence and the last error. */
export interface Health {
  state: "stopped" | "starting" | "running" | "waiting" | "backoff" | "crashed";
  icon: HealthIcon;
  word: string;
  detail: string;
  /** The sentence on the page, for retrying and crashed. */
  long?: string;
  /** The watcher's own last error, shown word for word in a block. */
  error?: string;
  /** Crashed: the icon takes the fault colour, and the page offers "Turn off and on". */
  fault?: boolean;
  /** Retrying or crashed: the watcher failed. This, and never a run's stage, is what "Watcher failed" reads. */
  failed?: "Watcher failed";
}

/** The watcher's health (`Routine.watch.status`), or null for a routine with no watcher or a state the wire does not have. */
export function health(r: Row, n: Names = {}): Health | null {
  n = n ?? {};
  r = row(r);
  const w = r.watch ? row(r.watch) : null;
  if (!w && row(r.when).kind !== "watch") return null;
  const s = row(w?.status);
  const state = put(s.state) || "stopped";
  const now = n.now ?? Date.now();
  const machine = named(n.machine, s.node);
  switch (state) {
    case "stopped":
      return { state, icon: "stop", word: "Stopped", detail: r.state === "off" ? "The routine is off" : "" };
    case "starting":
      return { state, icon: "power", word: "Starting", detail: machine ? `on ${machine}` : "" };
    case "running": {
      const since = at(s.started_at, now);
      return { state, icon: "pulse", word: "Running", detail: since ? `since ${since}` : machine ? `on ${machine}` : "" };
    }
    case "waiting":
      return { state, icon: "pause", word: "Waiting", detail: hubText(s.reason) };
    case "backoff": {
      const k = num(s.attempt);
      const due = num(s.next_retry_at);
      const left = due !== null ? due - now : null;
      const when = left === null ? "" : left <= SEC ? "now" : `in ${span(Math.round(left / SEC) * SEC)}`;
      const tryN = k && k > 0 ? `try ${put(k)}` : "";
      return {
        state,
        icon: "loop",
        word: "Retrying",
        detail: [when, tryN].filter(Boolean).join(", "),
        long: "It stopped and will start again by itself. Each wait is twice the last, up to 5 minutes.",
        ...(put(s.last_error) ? { error: put(s.last_error) } : {}),
        failed: "Watcher failed",
      };
    }
    case "crashed": {
      const k = num(s.consecutive_failures) ?? num(w?.consecutive_failures) ?? 0;
      const times = k >= 2 ? `It failed ${put(k)} times in a row and stopped trying.` : "It failed and stopped trying.";
      return {
        state,
        icon: "fault",
        word: "Crashed",
        detail: "Fix the cause, then turn it off and on",
        long: `${times} Fix the cause, then turn the routine off and on to start it again.`,
        ...(put(s.last_error) ? { error: put(s.last_error) } : {}),
        fault: true,
        failed: "Watcher failed",
      };
    }
    default:
      return null;
  }
}

// -------------------------------------------------------------------------------- 6. a run's outcome

/** `now`, with the first letter large when `was` had it so. */
const like = (was: string, now: string): string => (/^[A-Z]/.test(was) ? cap(now) : now);

/**
 * The hub's own words with "gate" read as "check" (A10, G23), and only those. Each is one of the record's templates on
 * main (`record/src/reduce/routine.rs`, `proto/src/routine_script.rs`, `hub/src/routines.rs`), matched at the head of
 * the message. What follows a template is not the hub's (the program's own stderr or stdout after "the gate exited
 * with code 2: "; why a machine may not run it) and is kept word for word, "gate" and all.
 */
function hubSwap(t: string): string {
  let m: RegExpExecArray | null;
  // Prefixes the hub and the record put before more of their own words: what follows is itself one of these templates.
  // "its gate failed: " (`routine.rs`, the record's prefix to a check's error; `hub/src/routines.rs`, a run that ran
  // late); "cancelled: " (the hub's reason a run was cut short).
  if ((m = /^its gate failed: /i.exec(t))) return like(m[0], "its check failed: ") + hubSwap(t.slice(m[0].length));
  if ((m = /^cancelled: /i.exec(t))) return m[0] + hubSwap(t.slice(m[0].length));
  // A message that starts "its gate" or "the gate" is the hub's: how the check ended (`evaluate_gate_result`: timed
  // out, ended by a signal, exited with code N) and every line `fail()` builds from `what(stage)` (never ran, waited too
  // long to start, cannot run on that node, may not run there, may no longer run there, was not run, had nowhere to
  // run). Only the head words are the hub's to change: what follows (after ": ", the program's own text) stays.
  if ((m = /^(its|the) gate\b/i.exec(t))) return like(m[0], `${m[1]!.toLowerCase()} check`) + t.slice(m[0].length);
  if ((m = /^the hub restarted while its gate was running\b/i.exec(t))) return like(m[0], "the hub restarted while its check was running") + t.slice(m[0].length);
  if ((m = /^cut after (\d+) minutes waiting on its gate$/i.exec(t))) return like(m[0], `cut after ${m[1]} minutes waiting on its check`);
  if (/^the run was cut: it waited too long on its gate$/i.test(t)) return like(t, "the run was cut: it waited too long on its check");
  // `abandon`: why (the hub's own: turned off, its project paused or archived), then where it was.
  if ((m = /^(.+) while its gate ran: nothing more was done$/.exec(t))) return `${m[1]} while its check ran: nothing more was done`;
  if (/^skipped: its gate found nothing to do$/i.test(t)) return like(t, "skipped: its check found nothing to do");
  if ((m = /^a test run: it would have run its gate first(?=,|$)/i.exec(t))) return like(m[0], "a test run: it would have run its check first") + t.slice(m[0].length);
  if (/^it has no gate to run$/i.test(t)) return like(t, "it has no check to run");
  if (/^a routine set off by events runs at most once in its debounce$/i.test(t)) return like(t, "a routine set off by events runs at most once in the time it waits");
  return t;
}

/**
 * A message the hub wrote, for a person: its own templates say "check" where they say "gate" (`hubSwap`), and the first
 * letter is large. Never given what a program or a check printed by itself (a skip's reason, a payload, the check's output).
 */
export function hubText(msg: unknown): string {
  const t = put(msg);
  return t ? cap(hubSwap(t)) : "";
}

/** The first line of a message the hub wrote, for a person. */
export const firstLine = (msg: unknown): string => hubText(put(msg).split("\n").find((l) => l.trim()) ?? "");

/** The stage a run failed at, as the ledger says it, and what to do next. */
export const STAGES: Readonly<Record<string, { line: string; next: string }>> = {
  gate: { line: "Check failed", next: "The check went wrong, so nothing ran. Fix the check, then run the routine again." },
  script: { line: "Script failed", next: "The script stopped with an error. Fix it, then run the routine again." },
  dispatch: { line: "Could not start", next: "Nothing could take the run. Check that the machine is connected, then run the routine again." },
};

const TASK_TARGETS = new Set(["new_task", "same_task", "task"]);

export type OutcomeIcon = "running" | "done" | "skipped" | "missed" | "failed" | "tested";

/** One run in words. */
export interface Outcome {
  /** One word for the list and a row's end: "Went ahead", "Skipped", "Failed" and the like. */
  short: string;
  /** The ledger's line. */
  line: string;
  /** What it came to, small and quiet under the line; "" when there is nothing to add. */
  detail: string;
  /** What to do next (failed and missed runs only). */
  next?: string;
  fault?: boolean;
  icon: OutcomeIcon;
}

/** A run's outcome (`Run.outcome`, `Run.result`, `Run.ended`); `r` is its routine (for its running stage and whom it wakes). */
export function outcome(run: Row, r: Row, n: Names = {}): Outcome {
  n = n ?? {};
  run = row(run);
  r = row(r);
  if (!num(run.ended)) {
    const going = row(r.running);
    const stage = !put(going.run) || put(going.run) === put(run.id) ? going.stage : null;
    const line = stage === "gate" ? "Running the check" : stage === "script" ? "Running the script" : "Running now";
    return { short: "Running now", line, detail: "", icon: "running" };
  }
  const o = run.outcome ? row(run.outcome) : null;
  const summary = put(run.summary);
  // A test run's summary is the hub's note of what it would have run, with the program's hash: table 6 gives it no detail.
  if (run.result === "test") return { short: "Tested", line: "Test: nothing was run", detail: "", icon: "tested" };
  if (run.result === "missed") {
    // The reason is in `error` (a missed slot), in `summary` (a limit reached: `log_run`; turned off while it ran:
    // `abandon`) or in the outcome's message.
    const why = firstLine(run.error) || firstLine(run.summary) || firstLine(o?.message);
    // A routine that is off now (it reached a limit, or was turned off) has no next time to promise.
    const next = r.state === "off" ? {} : { next: "It runs again at its next time." };
    return { short: "Missed", line: why ? `Missed: ${low(why)}` : "Missed", detail: "", ...next, icon: "missed" };
  }
  if (o?.kind === "skipped" || (!o && run.result === "skipped")) {
    // The reason is the check's own words (its JSON `reason` or the first line it printed): shown as it wrote them.
    const why = put(o?.reason);
    return { short: "Skipped", line: why ? `Skipped: ${why}` : "Skipped: the check said no", detail: "No tokens used", icon: "skipped" };
  }
  if (o?.kind === "triggered") {
    const d = row(r.does);
    // A wake whose runs go to a task: the hub's summary says what it did with the task ("Filed …", "Reopened …", "…
    // is still open, so it was left as it is", "… has run as often as it may: …", "Added to …, which was already open").
    if (d.kind === "turn" && TASK_TARGETS.has(put(row(d.to).kind))) return { short: "Went ahead", line: summary || "Went ahead", detail: "", icon: "done" };
    const line = d.kind === "turn" ? `Woke ${who(r, n)}` : "Went ahead";
    return { short: "Went ahead", line, detail: summary, icon: "done" };
  }
  if (o?.kind === "script_ok") return { short: "Finished", line: "Script finished", detail: put(o.summary) || summary, icon: "done" };
  // Failed for its machine's sake (updating, away, restarted, not answering), never its own: no fault, and nothing to fix.
  // Its error is said under it; there is no next step to add.
  if (run.infra === true && (o?.kind === "error" || run.result === "failed")) {
    return { short: "Interrupted", line: "Interrupted", detail: firstLine(o?.message) || firstLine(run.error), fault: false, icon: "missed" };
  }
  if (o?.kind === "error") {
    const stage = STAGES[put(o.stage)];
    const detail = firstLine(o.message) || firstLine(run.error);
    // `watch` is defined on the wire and never sent (G23): such a run reads as a plain failure, never "Watcher failed".
    return { short: "Failed", line: stage?.line ?? "Failed", detail, ...(stage ? { next: stage.next } : {}), fault: true, icon: "failed" };
  }
  if (run.result === "failed") return { short: "Failed", line: "Failed", detail: firstLine(run.error), fault: true, icon: "failed" };
  return { short: "Finished", line: summary || "Finished", detail: "", icon: "done" };
}

/**
 * How many of its last runs failed, one after another, and since when, `runs` newest first. A run its machine failed
 * (`infra`) and a test run neither count nor break the row, and never give the time or the error: the newest counted failure's
 * error, the oldest's start. `most`: the newest so many alone, where the hub counts fewer (it was resumed since).
 */
export function failingRuns(runs: Row[], most = Infinity): { n: number; since: number; error: string } | null {
  let n = 0;
  let first: Row | null = null;
  let last: Row | null = null;
  for (const x of list(runs).map(row)) {
    // A test run says nothing of the real ones: trying a failing routine never makes it read as well.
    if (!x.ended || x.infra === true || x.result === "test") continue;
    if (x.result !== "failed" || n >= most) break;
    n++;
    first ??= x;
    last = x;
  }
  if (!n || !first || !last) return null;
  return { n, since: num(last.started) ?? 0, error: put(first.error) || put(first.summary) };
}

/** The list's last run: the word, how long ago it started, and whether it failed. `runs` are the routine's, newest first. */
export function lastRun(r: Row, runs: readonly Row[], n: Names = {}): { word: string; started: number | null; fault: boolean } {
  n = n ?? {};
  r = row(r);
  if (r.running) return { word: "Running now", started: num(row(r.running).started), fault: false };
  const run = list(runs).map(row).find((x) => num(x.ended));
  if (!run) return { word: "Not run yet", started: null, fault: false };
  const o = outcome(run, r, n);
  return { word: o.short, started: num(run.started), fault: !!o.fault };
}

// --------------------------------------------------------------------- 7. what set a run off

/** "Set off by": who or what started the run, and how many events or lines were folded into it. */
export function setOffBy(run: Row, r: Row): string {
  run = row(run);
  r = row(r);
  if (run.asked) return "You, with Run now";
  const t = run.trigger ? row(run.trigger) : null;
  const event = put(t?.event);
  const k = row(r.when).kind;
  if (!event) return k === "at" || k === "every" ? "The schedule" : "";
  const watch = event === "watch";
  const folded = 1 + (num(t?.coalesced) ?? 0);
  return `${watch ? "The watcher" : eventPast(event)}${folded > 1 ? `, ${put(folded)} ${watch ? "lines" : "events"} in one run` : ""}`;
}

/**
 * What set a run off, for its line in the ledger, only where it is not what the routine's own trigger says of every run:
 * "Run now", or how many events or lines were folded into it. "" for a run its schedule or one event set off.
 */
export function setOffShort(run: Row, r: Row): string {
  run = row(run);
  if (run.asked) return "Run now";
  const t = run.trigger ? row(run.trigger) : null;
  const folded = 1 + (num(t?.coalesced) ?? 0);
  if (!t || folded < 2) return "";
  return count(folded, put(t.event) === "watch" || row(row(r).when).kind === "watch" ? "line" : "event");
}

/**
 * What the run was given: "Watcher printed" or "Event carried", its block and its caption. The block is the payloads
 * word for word, as they came (nothing trimmed, no line dropped, whatever it says). Null when it carried nothing.
 */
export function carried(run: Row): { label: string; text: string; caption: string } | null {
  run = row(run);
  const t = run.trigger ? row(run.trigger) : null;
  const payloads = list(t?.payloads).filter((x): x is string => typeof x === "string");
  if (!t || !payloads.join("\n").trim()) return null;
  const watch = put(t.event) === "watch";
  const all = 1 + (num(t.coalesced) ?? 0);
  const dropped = num(t.dropped) ?? 0;
  const noun = watch ? (all === 1 ? "line" : "lines") : all === 1 ? "event" : "events";
  const parts = [`${put(all)} ${noun} in this run`];
  if (dropped > 0) parts.push(`${put(dropped)} not kept`);
  if (t.truncated) parts.push("cut to fit");
  return { label: watch ? "Watcher printed" : "Event carried", text: payloads.join("\n"), caption: parts.join(", ") };
}

/**
 * "Check output": what the check printed; "Nothing" with a check that printed nothing in a run that went ahead; else
 * null. A skipped run keeps no output on the wire (`skipped` drops it), so its row is left out: "Nothing" would claim
 * what the wire does not know.
 */
export function checkOutput(run: Row, r: Row): { text: string } | { value: "Nothing" } | null {
  run = row(run);
  r = row(r);
  const text = typeof run.gate_output === "string" ? run.gate_output.replace(/\n$/, "") : "";
  if (text.trim()) return { text };
  const o = row(run.outcome);
  if (o.kind === "skipped" || run.result === "skipped") return null;
  if (r.gate && num(run.ended) && o.kind && o.kind !== "error" && run.result !== "failed") return { value: "Nothing" };
  return null;
}

/** How long it took: "Check took", "Script took" or "Took", by what the wire measured. Null when nothing was measured. */
export function tookFact(run: Row): Fact | null {
  run = row(run);
  const o = row(run.outcome);
  if (o.kind === "skipped") return fact("Check took", took(o.gate_ms));
  if (o.kind === "script_ok") return fact("Script took", took(o.duration_ms));
  const a = num(run.started);
  const b = num(run.ended);
  return a !== null && b !== null && b > a ? fact("Took", took(b - a)) : null;
}

/** The rows of a run's detail, in order: Started, its time taken, Tokens (skipped runs only), Set off by. */
export function runFacts(run: Row, r: Row, now = Date.now()): Fact[] {
  run = row(run);
  r = row(r);
  const skipped = row(run.outcome).kind === "skipped" || run.result === "skipped";
  return facts(fact("Started", at(run.started, now)), tookFact(run), skipped ? { label: "Tokens", value: "None used" } : null, fact("Set off by", setOffBy(run, r)));
}

/** The error a failed run carries, for its "Error" block: the whole message, the hub's words for a person. */
export function runError(run: Row): string {
  run = row(run);
  const o = row(run.outcome);
  return hubText(o.kind === "error" ? put(o.message) || put(run.error) : run.result === "failed" || run.result === "missed" ? run.error : "");
}

/** The ledger's foot: "10 of 126 runs", or "Not run yet". */
export function ledgerCount(shown: number, total: number): string {
  const all = num(total) ?? 0;
  if (all <= 0) return "Not run yet";
  return `${put(Math.min(Math.max(0, num(shown) ?? 0), all))} of ${count(all, "run")}`;
}

// ------------------------------------------------------------------------- 8. the screens, as data
// Routines 3 to 5: the list's row, the page's sections and a run's detail, as plain data the screen draws (Runs.tsx).
// Every value goes through `put` or `fact`, so no section can hold "undefined", "null", "NaN", "[object …]" or a bare
// dash; `pageText` flattens what a page would say, for the test that fails on any of them (the owner's point F).

/** More names the page reads: a connection's (what a routine reads), the thread, task or outcome its runs go to. */
export interface PageNames extends Names {
  connection?: (id: string) => string | undefined;
  /** "Goes to" as the screen names it, with the titles of what it names (`targetWords`). */
  goesTo?: (r: Row) => string | undefined;
  /** The model a wake runs on, by its id. */
  model?: (id: string) => string | undefined;
  /** Whether the thread "Goes to" names is still there: a thread that is gone is said, never linked. */
  hasThread?: (id: string) => boolean;
  /** "Later" when the outcome "Goes to" names is put off for later (work filed there waits); "" otherwise. */
  goesToTag?: (r: Row) => string;
}

/** The one word at the end of a phone's row (and of a narrow pane's): the one that most needs saying. */
export function endWord(r: Row, runs: readonly Row[], n: Names = {}): { word: string; fault: boolean } {
  r = row(r);
  const state = stateWord(r);
  if (state) return { word: state, fault: false };
  const h = health(r, n ?? {});
  if (h?.fault) return { word: h.word, fault: true };
  const last = lastRun(r, runs, n ?? {});
  if (last.fault) return { word: last.word, fault: true };
  return h ? { word: h.word, fault: false } : { word: last.word, fault: false };
}

/** A row of the list: name, trigger, what it does, health and last run, in that order. */
export interface ListRow {
  name: string;
  /** "Off" or "Testing" beside the name; "" when it is on. */
  state: string;
  trigger: string;
  does: string;
  health: Health | null;
  last: { word: string; started: number | null; fault: boolean };
  end: { word: string; fault: boolean };
}

export function listRow(r: Row, runs: readonly Row[], n: Names = {}): ListRow {
  n = n ?? {};
  r = row(r);
  const h = health(r, n);
  const last = lastRun(r, runs, n);
  // One fault mark a row: the crashed watcher's icon, else the failed last run's word.
  return { name: put(r.name, "Untitled routine"), state: stateWord(r), trigger: trigger(r, n), does: does(r, n), health: h, last: { ...last, fault: last.fault && !h?.fault }, end: endWord(r, runs, n) };
}

/** A value of a page's row. */
export type PageValue =
  | { kind: "text"; text: string; icon?: "laptop" | "cloud"; fault?: boolean; open?: { thread: string }; tag?: string }
  | { kind: "keys"; names: string[]; text: string }
  | { kind: "chips"; items: string[] }
  | { kind: "code"; text: string; caption: string; copy: string; name: string }
  | { kind: "quote"; lead: string; text: string }
  | { kind: "health"; health: Health; crashed: boolean };

/** One row of a section: its name, its value and a line of help under it. `long`: a block (a program, a quote). */
export interface PageRow {
  label: string;
  value: PageValue;
  help?: string;
  long?: boolean;
}

export type SectionKey = "trigger" | "check" | "script" | "wakes" | "limits";

/** A section of the page, with its rows, or with the sentences it says when it has none. */
export interface PageSection {
  key: SectionKey;
  title: string;
  rows: PageRow[];
  none: string[];
}

const text = (label: string, v: unknown, help?: unknown, extra: Partial<Extract<PageValue, { kind: "text" }>> = {}): PageRow | null => {
  const t = put(v);
  if (!t) return null;
  const h = put(help);
  return h ? { label, value: { kind: "text", text: t, ...extra }, help: h } : { label, value: { kind: "text", text: t, ...extra } };
};
const rows = (...xs: Array<PageRow | null | undefined | false>): PageRow[] => xs.filter((x): x is PageRow => !!x);

/** A program's own row: "Written in" over "bash, 84 lines", or "Program" over its path and arguments. Never "Script". */
export function programRow(slot: "watcher" | "check" | "script", script: unknown): PageRow | null {
  const sc = row(script);
  if (sc.kind !== "inline" && sc.kind !== "argv") return null;
  const p = program(sc);
  const body = sc.kind === "argv" ? [put(sc.program), ...list(sc.args).map((a) => (typeof a === "string" ? a : ""))].join("\n") : p.text;
  const name = slot === "watcher" || slot === "check" ? slot : "script";
  return { label: sc.kind === "argv" ? "Program" : "Written in", value: { kind: "code", text: body, caption: p.caption, copy: `Copy the ${name}`, name: cap(name) }, long: true };
}

/** "Folder", for a program with no shell. */
const folderRow = (script: unknown): PageRow | null => (row(script).kind === "argv" ? text("Folder", put(row(script).cwd, "The routine’s own folder")) : null);

/** "Can read": the names as code and the words, or "No secrets". */
const readsRow = (keys: unknown): PageRow => {
  const c = canRead(keys);
  return { label: "Can read", value: c.names.length ? { kind: "keys", names: c.names, text: c.value } : { kind: "text", text: c.value } };
};

/** When it runs next, by the hub's `next_at`, else (every so often) its last start and its interval. "" when it is off. */
export function nextAt(r: Row, now = Date.now()): string {
  r = row(r);
  if (r.state !== "on") return "";
  const w = row(r.when);
  const due = num(r.next_at) ?? (w.kind === "every" && num(r.last_started) && num(w.interval) ? num(r.last_started)! + num(w.interval)! : null);
  if (due === null || due <= 0) return "";
  return due <= now ? "Now" : at(due, now);
}

/** The page's five sections, in order (Trigger, Check first, Script, Wakes, Limits). Every shipped fact kept. */
export function pageSections(r: Row, n: PageNames = {}): PageSection[] {
  n = n ?? {};
  r = row(r);
  const now = n.now ?? Date.now();
  const w = row(r.when);
  const settings = row(r.settings);
  const d = row(r.does);
  const proj = projectOf(r, n);
  const reads = r.reads ? row(r.reads) : null;
  const readsName = reads ? named(n.connection, reads.connection) || put(reads.what) : "";
  // Shipped facts placed by this document (spec 7.11): "Reads" and "Looks back" after "Kind".
  const head = rows(text("Kind", triggerKind(r)), text("Reads", readsName), text("Looks back", looksBack(settings.look_back) ? cap(looksBack(settings.look_back)) : ""));
  const q = quietHours(settings.quiet);
  const quiet = q ? text("Quiet hours", q.value, q.help) : null;
  let trig: PageRow[];
  if (w.kind === "on") {
    const f = filterFacts(w);
    const wt = waits(w);
    trig = rows(
      ...head,
      text("When", `${cap(eventWords(w.event))}${proj ? ` in ${proj}` : ""}`),
      f.labels.length ? { label: "With every label", value: { kind: "chips", items: f.labels } } : null,
      ...f.facts.map((x) => text(x.label, x.label === "In the state" ? cap(x.value) : x.value)),
      text("Waits", wt.value, wt.help),
      quiet,
    );
  } else if (w.kind === "watch") {
    const h = health(r, n);
    const wt = waits(w);
    const crashed = h?.state === "crashed";
    trig = rows(
      ...head,
      h ? { label: "Watcher", value: { kind: "health", health: h, crashed }, ...(h.long ? { help: h.long } : {}) } : null,
      h?.error ? { label: "Last error", value: { kind: "code", text: h.error, caption: count(h.error.split("\n").length, "line"), copy: "Copy the error", name: "Last error" }, long: true } : null,
      // G28: no field says what a watcher watches; until one does, the trigger's sentence.
      text("Watches", trigger(r, n)),
      text("Runs on", runsOn(w.runs_on, r, n), undefined, { icon: "laptop" }),
      readsRow(w.env_keys),
      text("Waits", wt.value, wt.help),
      quiet,
      folderRow(w.script),
      programRow("watcher", w.script),
    );
  } else {
    trig = rows(...head, text("Runs", trigger(r, n)), text("Next", nextAt(r, now)), quiet);
  }

  const g = r.gate ? row(r.gate) : null;
  const check = g
    ? rows(
        text("Goes ahead when", goesAhead(g.mode).form, g.mode === "exit_code" ? "Skips when it exits with 1" : "Skips when it prints nothing"),
        text("Runs on", runsOn(g.runs_on, r, n), undefined, { icon: "laptop" }),
        readsRow(g.env_keys),
        text("Stops after", cap(stopsAfter(g.timeout_ms, "check"))),
        text("Skipped today", skippedToday(r.skips_today)),
        folderRow(g.script),
        programRow("check", g.script),
      )
    : [];

  const fail = d.kind === "script" ? ifItFails(d) : null;
  const script =
    d.kind === "script"
      ? rows(
          text("Runs on", runsOn(d.runs_on, r, n), undefined, { icon: "laptop" }),
          readsRow(d.env_keys),
          text("Stops after", cap(stopsAfter(d.timeout_ms, "script"))),
          fail?.says ? { label: "If it fails", value: { kind: "quote", lead: fail.value, text: fail.says }, long: true } : text("If it fails", "Wakes nobody"),
          folderRow(d.script),
          programRow("script", d.script),
        )
      : [];

  const goes = d.kind === "turn" ? put(n.goesTo?.(r)) || goesTo(d) : "";
  const named0 = targetOfDoes(d);
  const goesTag = d.kind === "turn" ? put(n.goesToTag?.(r)) : "";
  const model = put(d.model) ? named(n.model, d.model) || put(d.model) : "";
  const wakes =
    d.kind === "turn"
      ? rows(
          text("Who", cap(who(r, n))),
          text("In", proj),
          text("Goes to", goes, undefined, named0 && (n.hasThread?.(named0) ?? true) ? { open: { thread: named0 } } : goesTag ? { tag: goesTag } : {}),
          rotateRow(d, settings, row(r.scope).kind === "project" || !!put(row(r.scope).project)),
          text("Place", placeWords(r, n), undefined, { icon: "cloud" }),
          // Shipped facts placed by this document: "Model" and "Effort" after "Place".
          text("Model", model),
          text("Effort", put(d.effort) ? cap(put(d.effort)) : ""),
          has(d.text) ? { label: "Says", value: { kind: "quote", lead: "", text: put(d.text) }, long: true } : null,
        )
      : [];

  return [
    { key: "trigger", title: "Trigger", rows: trig, none: [] },
    { key: "check", title: "Check first", rows: check, none: check.length ? [] : [noCheck(r) ?? ""].filter(Boolean) },
    { key: "script", title: "Script", rows: script, none: script.length ? [] : [noScript(r) ?? ""].filter(Boolean) },
    { key: "wakes", title: "Wakes", rows: wakes, none: wakes.length ? [] : noWake(r) ?? [] },
    { key: "limits", title: "Limits", rows: limits(r, now).map((f) => ({ label: f.label, value: { kind: "text", text: f.value } as PageValue, ...(f.help ? { help: f.help } : {}) })), none: [] },
  ];
}

/**
 * "Clear context at" ("Clear discussion context at" in a project): a wake that keeps one thread, or one on a thread it
 * names with a ceiling set, the context its thread may reach before its next run clears it in place, on the same
 * thread (`max_context_tokens`), or, unset on a kept thread, "Automatic":
 * the hub's default (never a bare "Default", the copy floor), and never a number here: a model with a lower
 * long-context limit lowers it, and only the hub knows each model's.
 */
export function rotateRow(does: unknown, settings: unknown, inProject = false): PageRow | null {
  const d = row(does);
  const to = row(d.to).kind;
  if (d.kind !== "turn" || (to !== "same_thread" && to !== "thread")) return null;
  const n = num(row(settings).max_context_tokens);
  // The label says what passing it does: the value is the number alone; Automatic adds its ceiling as one short line.
  // A thread it names has no ceiling unless one is set: said only then.
  if (to === "thread") return n !== null && n > 0 ? text(rotateLabel(inProject), `${put(n)} tokens`) : null;
  return n !== null && n > 0
    ? text(rotateLabel(inProject), `${put(n)} tokens`)
    : text(rotateLabel(inProject), "Automatic", `Up to ${put(CONTEXT_DEFAULT)} tokens, or the model's limit if lower`);
}

/** The one thread a wake always goes to, by id (`to: thread`, or the older `thread`): its "Goes to" opens it. */
function targetOfDoes(d: Row): string {
  if (d.kind !== "turn") return "";
  const to = row(d.to);
  if (to.kind === "thread") return put(to.thread);
  if ((!to.kind || to.kind === "new_thread") && put(d.thread)) return put(d.thread);
  return "";
}

/**
 * A value's words, cut before the last of them, which its tag ("Later") stays beside wherever the line wraps. The cut is
 * where a line may really break (after a space, or between two words written without one), so the last word keeps its
 * marks: "(tour)!" whole, never "!" alone, which WebKit will not wrap before and lets the tag run off the value. A
 * no-break space is no such place. Where `Intl.Segmenter` is missing, what follows the last space. One too long for a
 * narrow phone's line is not held to the tag: the two then wrap as they will.
 */
export function beforeLastWord(value: unknown): [before: string, last: string] {
  const text = put(value);
  let from = text.lastIndexOf(" ") + 1;
  if (typeof Intl !== "undefined" && typeof Intl.Segmenter === "function") {
    const segs = [...new Intl.Segmenter(undefined, { granularity: "word" }).segment(text)];
    const breaks = (i: number) => /^[^\S\u00a0\u2007\u202f\ufeff]+$/.test(segs[i - 1]?.segment ?? "") || (segs[i]?.isWordLike && segs[i - 1]?.isWordLike);
    let i = segs.length - 1;
    while (i > 0 && !breaks(i)) i--;
    from = segs[i]?.index ?? 0;
  }
  return text.length - from > 20 ? [text, ""] : [text.slice(0, from), text.slice(from)];
}

/** Everything a page's sections say, as one text: what the test reads for a value drawn as nothing. */
export function pageText(sections: readonly PageSection[]): string {
  const out: string[] = [];
  for (const s of list(sections).map(row) as unknown as PageSection[]) {
    out.push(put(s.title), ...strs(s.none));
    for (const r of list(s.rows).map(row) as unknown as PageRow[]) {
      out.push(put(r.label), put(r.help));
      const v = row(r.value) as unknown as PageValue;
      if (v.kind === "text") out.push(put(v.text), put(v.tag));
      else if (v.kind === "keys") out.push(...strs(v.names), put(v.text));
      else if (v.kind === "chips") out.push(...strs(v.items));
      else if (v.kind === "code") out.push(put(v.caption), put(v.copy), typeof v.text === "string" ? v.text : "");
      else if (v.kind === "quote") out.push(put(v.lead), put(v.text));
      else if (v.kind === "health") out.push(put(row(v.health).word), put(row(v.health).detail));
    }
  }
  return out.filter((x) => x !== "").join("\n");
}

/** How many runs the ledger shows at first, and how many more each "Show 10 more" adds. */
export const LEDGER_PAGE = 10;
export const SHOW_MORE = `Show ${LEDGER_PAGE} more`;

/** The ledger's total: the routine's own count, or the runs held when there are more of those (missed and test runs). */
export const ledgerTotal = (r: Row, held: number): number => Math.max(num(row(r).runs) ?? 0, num(held) ?? 0, 0);

/** A run's detail, in order: what to do next, the facts, then the blocks ("Check output", "Error", what set it off). */
export interface RunDetail {
  next: string;
  facts: Fact[];
  blocks: Array<{ label: string; text: string; caption: string; copy: string } | { label: string; value: string }>;
}

export function runDetail(run: Row, r: Row, n: Names = {}): RunDetail {
  n = n ?? {};
  run = row(run);
  r = row(r);
  const o = outcome(run, r, n);
  const blocks: RunDetail["blocks"] = [];
  const out = checkOutput(run, r);
  if (out && "text" in out) blocks.push({ label: "Check output", text: out.text, caption: count(out.text.split("\n").length, "line"), copy: "Copy the check output" });
  else if (out) blocks.push({ label: "Check output", value: out.value });
  const err = runError(run);
  if (err) blocks.push({ label: "Error", text: err, caption: count(err.split("\n").length, "line"), copy: "Copy the error" });
  const c = carried(run);
  if (c) blocks.push({ label: c.label, text: c.text, caption: c.caption, copy: "Copy what set it off" });
  return { next: put(o.next), facts: runFacts(run, r, n.now ?? Date.now()), blocks };
}
