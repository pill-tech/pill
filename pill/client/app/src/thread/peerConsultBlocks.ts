// A question between sessions (`peer_ask`, `peer_answer`) and a quick second opinion from another model (`consult`), as
// a thread's transcript entries carry them: read into the blocks PeerCard and ConsultCard draw. Pure: no page, no
// record, so the tests read them as they are. The wire is the record's (`pill-proto`, snake_case, tagged by `kind`);
// the camelCase names are read too, for an entry written by hand. Only names that are these entries' own: never a bare
// `id`, `thread` or `title`, which an entry or a row carries for something else (an entry's `thread` is its own).

import type { Row } from "@pill/sync";
import { t as say } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import { localeNow } from "../i18n/current";
import type { Key } from "../i18n/types";
import { dayClock } from "../times";

export type PeerAskState = "waiting" | "answered" | "timed_out" | "sent" | "ended";
export type PeerArrival = "late" | "async" | "woke";
export type ConsultState = "running" | "done" | "failed" | "timed_out" | "paused";

/** A question this thread asked another session (`outgoing`), or one another session asked it (`incoming`). */
export interface PeerAskBlock {
  kind: "peer_ask";
  key: string;
  at: number;
  askId: string;
  direction: "outgoing" | "incoming";
  peerThread: string;
  peerLabel: string;
  peerRole: string | null;
  question: string;
  blocking: boolean;
  waitMs: number | null;
  woke: boolean;
  state: PeerAskState;
  answer: string | null;
  answeredAt: number | null;
}

/** An answer that reached the asker after its question's card was drawn: late, at its next step, or by waking it. */
export interface PeerAnswerBlock {
  kind: "peer_answer";
  key: string;
  at: number;
  askId: string;
  peerThread: string;
  peerLabel: string;
  arrival: PeerArrival;
  answer: string;
}

/** A second opinion asked of another model: a fast question and its answer, no thread of its own to open. */
export interface ConsultBlock {
  kind: "consult";
  key: string;
  at: number;
  consultId: string;
  model: string;
  harness: string | null;
  effort: string | null;
  role: string | null;
  roleName: string | null;
  question: string;
  readOnly: boolean;
  blocking: boolean;
  state: ConsultState;
  answer: string | null;
  error: string | null;
  durationMs: number | null;
  /** Which turn of the consult this is: 1 for its first, N for its (N-1)th follow-up in its warm session. */
  turn: number;
  /** When it settled (done, paused, failed, timed out); null while it runs, or when nothing says. */
  settledAt: number | null;
  /** A later turn of the same consult follows it: its warm session is that turn's now. Set by the thread's read. */
  superseded?: boolean;
  /** The consult's earlier turns, oldest first, as they stand. Set by the thread's read on a follow-up's block. */
  history?: ConsultTurn[];
}

/** One earlier turn of a consult, as a follow-up's card shows it under its disclosure. */
export interface ConsultTurn {
  turn: number;
  at: number;
  end: number | null;
  question: string;
  state: ConsultState;
  answer: string | null;
  error: string | null;
  durationMs: number | null;
  blocking: boolean;
}

const PEER_STATES: readonly PeerAskState[] = ["waiting", "answered", "timed_out", "sent", "ended"];
const ARRIVALS: readonly PeerArrival[] = ["late", "async", "woke"];
const CONSULT_STATES: readonly ConsultState[] = ["running", "done", "failed", "timed_out", "paused"];

/** The record's ids (`thr_…`, `rol_…`, `cns_…`): never a name to show. */
const RAW_ID = /^[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,32}$/i;
export const isRawId = (v: string): boolean => RAW_ID.test(v.trim());

/** The first of `names` the entry holds. */
const field = (entry: Row, ...names: string[]): unknown => {
  for (const n of names) if (entry[n] !== undefined && entry[n] !== null) return entry[n];
  return undefined;
};
/** A string, trimmed; empty for anything else. */
const text = (v: unknown): string => (typeof v === "string" ? v.trim() : "");
/** Words to show, or null (blank, or an id). */
const words = (v: unknown): string | null => {
  const t = text(v);
  return t && !isRawId(t) ? t : null;
};
/** A finite number at or above zero, or null. */
const count = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null);
/** A moment (ms since the epoch), or null. */
const moment = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null);
/** A whole number at or above one (a consult's turn), else 1. */
const ordinal = (v: unknown): number => (typeof v === "number" && Number.isInteger(v) && v >= 1 ? v : 1);
const flag = (v: unknown, otherwise: boolean): boolean => (typeof v === "boolean" ? v : otherwise);
const oneOf = <T extends string>(v: unknown, all: readonly T[]): T | null => (typeof v === "string" && (all as readonly string[]).includes(v) ? (v as T) : null);

/** A `peer_ask` entry as its card draws it; null for any other entry, or one with no id or no question. */
export function parsePeerAsk(entry: Row, key: string, at: number): PeerAskBlock | null {
  if (!entry || entry.kind !== "peer_ask") return null;
  const askId = text(field(entry, "ask_id", "askId"));
  const question = text(field(entry, "question"));
  if (!askId || !question) return null;
  const answer = text(field(entry, "answer")) || null;
  const named = oneOf(field(entry, "state"), PEER_STATES);
  // A question the record says is waiting is one the asker waits on, when the entry does not say.
  const blocking = flag(field(entry, "blocking"), named === "waiting");
  const waitMs = count(field(entry, "wait_ms", "waitMs"));
  // A state the record names; else what the entry shows of it. An answered question carries its answer: one that
  // does not is still waiting (or was sent and left), never an answer card with nothing in it.
  let state = named ?? (answer ? "answered" : blocking ? "waiting" : "sent");
  if (state === "answered" && !answer) state = blocking ? "waiting" : "sent";
  return {
    kind: "peer_ask",
    key,
    // When it was asked: the record's own stamp, set once (a re-said entry's piece is stamped with when it was re-said).
    at: moment(field(entry, "asked_at", "askedAt")) ?? moment(field(entry, "at")) ?? at,
    askId,
    direction: field(entry, "direction") === "incoming" ? "incoming" : "outgoing",
    peerThread: text(field(entry, "peer_thread", "peerThread")),
    peerLabel: words(field(entry, "peer_label", "peerLabel")) ?? "",
    peerRole: words(field(entry, "peer_role", "peerRole")),
    question,
    blocking,
    waitMs,
    woke: flag(field(entry, "woke"), false),
    state,
    answer: state === "answered" ? answer : null,
    answeredAt: moment(field(entry, "answered_at", "answeredAt", "ended_at", "endedAt")),
  };
}

/** A `peer_answer` entry as its card draws it; null for any other entry, or one with no answer. */
export function parsePeerAnswer(entry: Row, key: string, at: number): PeerAnswerBlock | null {
  if (!entry || entry.kind !== "peer_answer") return null;
  const askId = text(field(entry, "ask_id", "askId"));
  const answer = text(field(entry, "answer"));
  if (!askId || !answer) return null;
  return {
    kind: "peer_answer",
    key,
    at: moment(field(entry, "at")) ?? at,
    askId,
    peerThread: text(field(entry, "peer_thread", "peerThread")),
    peerLabel: words(field(entry, "peer_label", "peerLabel")) ?? "",
    arrival: oneOf(field(entry, "arrival"), ARRIVALS) ?? "late",
    answer,
  };
}

/** A peer's answer that came back as a message (`peer_answer_text`), read apart from the framing the agent is told. */
export interface QueuedPeerAnswer {
  /** `answered`: the other thread answered; `returned`: the question came back without one (its own words say why). */
  kind: "answered" | "returned";
  /** The thread that answered; "" for one that came back. */
  by: string;
  questionId: string;
  body: string;
}

// The two framings the record puts on an answer that comes back as a message (`record::reduce::run::peer_answer_text`).
const ANSWERED = /^Thread (\S+) answered your question `([^`\n]+)`:\r?\n\r?\n([\s\S]*)$/;
const RETURNED = /^Your question `([^`\n]+)` came back: ([\s\S]*)$/;

/**
 * A queued message that is a peer's answer, read into who answered, the question's id and the words a person reads;
 * null for any other message (one a thread sent with `thread_send` is drawn as it was). A body with no words is not one.
 */
export function parseQueuedPeerAnswer(raw: string): QueuedPeerAnswer | null {
  const t = (raw ?? "").trim();
  const a = ANSWERED.exec(t);
  if (a) {
    const [, by = "", questionId = "", body = ""] = a;
    if (body.trim()) return { kind: "answered", by, questionId, body: body.trim() };
  }
  const r = RETURNED.exec(t);
  if (r) {
    const [, questionId = "", body = ""] = r;
    if (body.trim()) return { kind: "returned", by: "", questionId, body: body.trim() };
  }
  return null;
}

/** One message of several a turn took together: the thread that sent it, its title as the hub said it ("" for none), when, and its words. */
export interface BatchPart {
  thread: string;
  title: string;
  at: number;
  text: string;
}

// The rest of the line a part starts with, after "--- Update i/n · " (`record::reduce::run::coalesce_peers`): whose it
// is (`peer_label`), then when. The last id on it is the hub's own: a title that spells one stands before it.
const PART_HEAD = /^(.*)(thr_[0-7][0-9A-HJKMNP-TV-Z]{25})\)? · (\d{4}-\d\d-\d\d \d\d:\d\d:\d\d)Z ---$/;
// Words joined on since (`joined_since`), no sender's of the batch: a line of a sender's own that reads so is quoted.
const JOINED_SINCE = /^--- Update sent later · /m;

/**
 * The messages a queued row holds (`batch`), the oldest first, read apart from the lines the hub put around them for the
 * model; as `record::reduce::run::senders_words` reads them. Null, all or nothing, where a part is missing, is from no
 * thread in `from`, or more was joined on since: the row is then drawn as it was written, nothing in it hidden.
 *
 * Only for a row the queue itself says holds `n` messages of `from`: any agent can write such lines, so words alone
 * (a transcript's) are never read this way.
 */
export function batchParts(text: string, n: number, from: string[]): BatchPart[] | null {
  if (n < 2 || JOINED_SINCE.test(text)) return null;
  const parts: BatchPart[] = [];
  let rest = text;
  for (let i = 1; i <= n; i++) {
    const line = `\n\n--- Update ${i}/${n} · `;
    const at = rest.indexOf(line);
    const end = at < 0 ? -1 : rest.indexOf("\n", at + line.length);
    if (end < 0) return null;
    const last = parts.at(-1);
    if (last) last.text = rest.slice(0, at);
    const [, who = "", thread = "", when = ""] = PART_HEAD.exec(rest.slice(at + line.length, end)) ?? [];
    const sent = Date.parse(`${when.replace(" ", "T")}Z`);
    if (!from.includes(thread) || !Number.isFinite(sent)) return null;
    // A title is in quotes and holds none of its own (`pill_proto::untrusted`).
    parts.push({ thread, title: /^"([^"]*)"/.exec(who)?.[1] ?? "", at: sent, text: "" });
    rest = rest.slice(end + 1);
  }
  parts.at(-1)!.text = rest;
  return parts;
}

/** A `consult` entry as its card draws it; null for any other entry, or one with no id, model or question. */
export function parseConsult(entry: Row, key: string, at: number): ConsultBlock | null {
  if (!entry || entry.kind !== "consult") return null;
  const consultId = text(field(entry, "consult_id", "consultId"));
  const model = text(field(entry, "model"));
  const question = text(field(entry, "question"));
  if (!consultId || !model || !question) return null;
  const answer = text(field(entry, "answer")) || null;
  const error = text(field(entry, "error")) || null;
  let state = oneOf(field(entry, "state"), CONSULT_STATES) ?? (answer ? "done" : error ? "failed" : "running");
  // Done with nothing said is no answer at all: said as a failure, never an empty card. Paused with nothing said yet
  // is still paused (its session kept): never a failure.
  if (state === "done" && !answer) state = "failed";
  return {
    kind: "consult",
    key,
    // When it was asked: the record's own stamp, set once, so a re-said consult's clock never starts again.
    at: moment(field(entry, "started_at", "startedAt")) ?? moment(field(entry, "at")) ?? at,
    consultId,
    model,
    harness: text(field(entry, "harness")) || null,
    effort: words(field(entry, "effort")),
    role: text(field(entry, "role")) || null,
    roleName: words(field(entry, "role_name", "roleName")),
    question,
    readOnly: flag(field(entry, "read_only", "readOnly"), false),
    blocking: flag(field(entry, "blocking"), true),
    state,
    // A paused turn keeps what it had said so far.
    answer: state === "done" || state === "paused" ? answer : null,
    error: state === "failed" || state === "timed_out" ? error : null,
    durationMs: count(field(entry, "duration_ms", "durationMs")),
    turn: ordinal(field(entry, "turn")),
    // A settled entry's own stamp, when it holds one; the thread's read falls back to its start and length, or its piece.
    settledAt: state === "running" ? null : moment(field(entry, "settled_at", "settledAt", "at")),
  };
}

/** How long a node keeps a paused consult's session for a follow-up (`pill_node::ask::WARM_IDLE_TTL`, 20 min). */
export const WARM_IDLE_TTL_MS = 20 * 60 * 1000;

/**
 * What a paused turn had said so far, to show: null when it said nothing, or only the hub's own word for a pause that
 * said nothing ("Paused"), which the card's head says already.
 */
export function pausedPartial(b: Pick<ConsultBlock, "state" | "answer">): string | null {
  if (b.state !== "paused") return null;
  const a = text(b.answer);
  return a && a.toLowerCase() !== "paused" ? a : null;
}

/** When a settled turn's warm session started to idle: its own stamp, else its start and length, else its last word. */
export function settledBase(b: Pick<ConsultBlock, "settledAt" | "at" | "durationMs"> & { end?: number | null }): number {
  return b.settledAt ?? (b.durationMs != null ? b.at + b.durationMs : (b.end ?? b.at));
}

/** A paused turn's warm session, as its card says it: minutes left (`18 min left`, `<1 min left`), or expired. */
export function warmLeft(base: number, now: number): { expired: boolean; left: string; ms: number } {
  const ms = WARM_IDLE_TTL_MS - Math.max(0, now - base);
  if (ms <= 0) return { expired: true, left: "", ms: 0 };
  return { expired: false, left: ms < 60_000 ? say("thread.consult.warmUnderAMinute") : say("thread.consult.warmLeft", { n: String(Math.ceil(ms / 60_000)) }), ms };
}

const pad = (n: number) => String(n).padStart(2, "0");
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** The time of day something happened, as a thread shows it (`14:47`); with its day when that was not today (`8 Dec 14:47`). */
export function formatClock(at: number | null | undefined, now: number = Date.now()): string {
  if (!at || !Number.isFinite(at)) return "";
  if (localeNow() !== "en") return dayClock(at, now);
  const d = new Date(at);
  const t = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  const today = new Date(now);
  if (d.getFullYear() === today.getFullYear() && d.getMonth() === today.getMonth() && d.getDate() === today.getDate()) return t;
  const day = `${d.getDate()} ${MONTHS[d.getMonth()]}`;
  return d.getFullYear() === today.getFullYear() ? `${day} ${t}` : `${day} ${d.getFullYear()} ${t}`;
}

/** How long something took or has run, to the second: `12 s`, `1 min 12 s`, `5 min`, `1 h 4 min`. */
export function formatElapsed(ms: number | null | undefined): string {
  const total = Math.max(0, Math.floor((Number.isFinite(ms as number) ? (ms as number) : 0) / 1000));
  if (total < 60) return say("thread.note.length.s", { s: String(total) });
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h) return m ? say("thread.note.length.hm", { h: String(h), m: String(m) }) : say("thread.note.length.h", { h: String(h) });
  return s ? say("thread.note.length.ms", { m: String(m), s: String(s) }) : say("thread.note.length.m", { m: String(m) });
}

/** How long a question was given before the asker went on (`No answer in 5 min`): as `formatElapsed`, rounded to the second. */
export function formatWait(ms: number | null | undefined): string {
  return formatElapsed(Math.round(Number.isFinite(ms as number) ? (ms as number) : 0));
}

/** How long a quick answer took: a tenth of a second under ten (`2.4 s`), then to the nearest second (`10 s`, `2 min 5 s`). */
export function formatDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms < 0) return "";
  // 9.95 s and over would round to "10.0 s": said as whole seconds, as 10 s itself is.
  if (ms < 9_950) return say("thread.note.length.s", { s: (Math.round(ms / 100) / 10).toFixed(1) });
  return formatElapsed(Math.round(ms / 1000) * 1000);
}

/** A model's name as a person reads it, from what a harness calls it: `gpt-6.1-sol` is GPT-6.1 Sol, `claude-opus-5-5` Opus 5.5. */
export function modelLabel(raw: string | null | undefined): string {
  // A provider before it (`openai/`), Claude's own prefix, and a variant after it (`[1m]`, a long-context build) are not its name.
  const k = text(raw).replace(/^[a-z0-9-]+\//i, "").replace(/^claude-/i, "").replace(/\s*\[[^\]]*\]\s*$/, "");
  if (!k) return "";
  const parts = k.split(/[-_\s]+/).filter(Boolean);
  const out: string[] = [];
  for (const w of parts) {
    const prev = out[out.length - 1];
    // "5-5" reads as "5.5"
    if (prev && /^\d+$/.test(w) && /\d$/.test(prev) && !/\d\.\d/.test(prev.replace(/^\D+/, ""))) out[out.length - 1] = `${prev}.${w}`;
    // A GPT names its version with a hyphen: GPT-6.1.
    else if (prev === "GPT" && /^\d/.test(w)) out[out.length - 1] = `GPT-${w}`;
    else out.push(/^gpt$/i.test(w) ? "GPT" : /^\d/.test(w) ? w : w.charAt(0).toUpperCase() + w.slice(1));
  }
  return out.join(" ");
}

/** The causes a model gives for not answering that a person can act on, each in the app's own words. */
const KNOWN_CAUSES = [
  // The hub's words for a read-only consult it could not run (`consult.rs`): what to do lives in the agent's answer.
  // A hub or machine from before the harnesses were renamed says Claude Code and Codex.
  [/cannot use this machine's own (?:chatgpt|codex) sign-in/i, "thread.consult.why.codexSignIn"],
  [/folder cannot be read on its machine/i, "thread.consult.why.folder"],
  [/read-only workspace inspection is supported on claude(?: code)? and (?:chatgpt|codex) only/i, "thread.consult.why.harness"],
  [/rate.?limit|\b429\b|quota|usage limit|limit reached|too many requests/i, "thread.consult.why.limit"],
  [/overload|\b529\b|capacity|\bbusy\b|unavailable|\b503\b/i, "thread.consult.why.busy"],
  [/timed? ?out|timeout|deadline exceeded/i, "thread.consult.why.timedOut"],
] as const satisfies ReadonlyArray<readonly [RegExp, Key]>;

// The pause is on its way: the machine has not stopped the turn yet (`PAUSE_STILL_SETTLING`). Its press keeps resting.
const PAUSE_STILL_SETTLING_RE = /has not stopped its turn yet/i;

/**
 * Why the hub would not pause a consult (`consult.pause`'s refusals, `consult.rs`), each in the app's own words. Nothing
 * was paused or stopped by any of them: the consult keeps running.
 */
const PAUSE_REFUSALS = [
  [/not started on its machine yet/i, "thread.consult.refused.starting"],
  [/keeps no session/i, "thread.consult.refused.noSession"],
  [PAUSE_STILL_SETTLING_RE, "thread.consult.refused.settling"],
  [/machine is away/i, "thread.consult.refused.offline"],
  [/finished before its machine/i, "thread.consult.refused.finished"],
  [/another turn of it runs now/i, "thread.consult.refused.otherTurn"],
] as const satisfies ReadonlyArray<readonly [RegExp, Key]>;

/** A refused pause, said plainly: a known refusal in the app's words; else (an older hub, no reason, an error) `fallback`. */
export function pauseRefusal(reason: unknown, fallback = say("thread.consult.notPaused")): string {
  if (typeof reason !== "string" || !reason.trim()) return fallback;
  for (const [cause, said] of PAUSE_REFUSALS) if (cause.test(reason)) return say(said);
  return fallback;
}

/** A refused pause that is still on its way (`PAUSE_STILL_SETTLING`): its turn is stopping on its machine. */
export function isPauseStillSettling(reason: unknown): boolean {
  return typeof reason === "string" && PAUSE_STILL_SETTLING_RE.test(reason);
}

/** The machine's own words: urls, paths, ids, codes, stack lines, JSON and the like, which never reach the screen. */
const MACHINE = /:\/\/|[/\\]|[{}[\]<>`|]|::|\(os error|\bat \S+:\d+|\.(rs|ts|js|py|go|json)\b|\b[a-z]+Error\b|Error:|panicked|\w+_\w+|[\u00b7\u2219\u2022]|\b\d{3,}\b/i;
/** An error code in capitals (`ENOENT`, `ECONNREFUSED`): matched with its case, so a word is never taken for one. */
const CODE = /\b[A-Z][A-Z0-9]{3,}\b/;

/**
 * Why a consult failed, said plainly: a known cause in the app's words; else the error itself when it is a short
 * sentence a person reads; else null, and the card says only that the model could not answer.
 */
export function plainError(error: string | null | undefined): string | null {
  const t = text(error);
  if (!t) return null;
  for (const [cause, said] of KNOWN_CAUSES) if (cause.test(t)) return say(said);
  if (t.length > 120 || MACHINE.test(t) || CODE.test(t)) return null;
  const s = t.charAt(0).toUpperCase() + t.slice(1);
  return s.replace(/[.!]+$/, "");
}
