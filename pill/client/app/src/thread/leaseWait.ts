// A running turn the hub holds until its harness's account is leased (`Thread.lease_wait`, said by `hub.lease_wait`):
// what its live end and the Desk band say in place of a silent Thinking. Pure: parsed, named and timed here, drawn by
// LeaseWait.tsx.

import { harnessName } from "../harnessNames";
import { routerWords } from "../settings/harnessAuth";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/composer";

export type LeaseWaitKind = "quota" | "broker" | "unavailable";

export interface LeaseWaitInfo {
  /** The harness whose account it waits for, as the hub names it (`antigravity`, `codex`); "" when it named none. */
  harness: string;
  kind: LeaseWaitKind;
  /** What the broker said, one short line the hub made safe to show; "" when it said nothing. */
  reason: string;
  /** When it began to wait for this turn (ms). */
  since: number;
  /** When the hub asks again (ms), when it said. */
  retryAt: number | null;
  /** When the broker said its accounts are free again (ms), when later than the hub asks again. */
  resetAt: number | null;
  /** How many times it was refused for this turn, from 1. */
  attempt: number;
}

const KINDS: readonly LeaseWaitKind[] = ["quota", "broker", "unavailable"];
/** The reason, cut to this many characters on screen (the hub keeps it to 160); the whole line in its title. */
export const LEASE_REASON_MOST = 160;

const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null);

/**
 * One line: control characters and runs of space collapsed, no raw JSON (cut at its first `{` or `[`, never at the
 * hub's own `[redacted]` for a credential it took out), at most `LEASE_REASON_MOST` characters. Any markup (a proxy's
 * HTML error page, from a hub before it cut there) drops the whole reason: never half a tag.
 */
function oneLine(v: unknown): string {
  if (typeof v !== "string" || /[<>]/.test(v)) return "";
  // eslint-disable-next-line no-control-regex
  let line = v.replace(/[\u0000-\u001f\u007f]+/g, " ").replace(/\s+/g, " ").trim();
  const json = line.search(/\{|\[(?!redacted\])/);
  if (json >= 0) line = line.slice(0, json).replace(/[\s:,]+$/, "");
  return line.length > LEASE_REASON_MOST ? `${line.slice(0, LEASE_REASON_MOST - 1).trimEnd()}…` : line;
}

/** The row's `lease_wait`, read and checked: null for none, or for one this client cannot read (no kind, no start). */
export function parseLeaseWait(raw: unknown): LeaseWaitInfo | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const r = raw as Record<string, unknown>;
  const kind = KINDS.find((k) => k === r.kind);
  const since = num(r.since);
  if (!kind || since === null) return null;
  const attempt = typeof r.attempt === "number" && Number.isFinite(r.attempt) ? Math.max(0, Math.floor(r.attempt)) : 0;
  return {
    harness: typeof r.harness === "string" ? r.harness.trim() : "",
    kind,
    reason: oneLine(r.reason),
    since,
    retryAt: num(r.retry_at),
    resetAt: num(r.reset_at),
    attempt,
  };
}

/** The harness as a person reads it (`antigravity` is Antigravity); one this client does not know, capitalised. */
function harnessLabel(harness: string): string {
  if (!harness) return "";
  const named = harnessName(harness);
  return named === harness ? harness.charAt(0).toUpperCase() + harness.slice(1) : named;
}

/**
 * The live end's first line and the Desk band's, in plain words with no `·`: `Antigravity quota limit`, `Codex broker
 * unreachable`, `Claude Code account busy` (`Account …` when it named no harness). "" for no wait.
 */
export function leaseWaitTitle(w: LeaseWaitInfo | null | undefined): string {
  if (!w) return "";
  const who = harnessLabel(w.harness);
  if (w.kind === "quota") return t("composer.wait.quota", { who: who || t("composer.wait.account") });
  if (w.kind === "broker") return t("composer.wait.broker", { who: who || t("composer.wait.account") });
  return who ? t("composer.wait.busyOf", { who }) : t("composer.wait.busy");
}

/** Hours, with the minutes past them. */
const hours = (h: number, m: number): string => (m ? t("composer.wait.hm", { h: String(h), m: String(m) }) : t("composer.wait.h", { h: String(h) }));

/** A span left, compact and tabular: `14s`, `1m 20s`, `2h 5m`. Never below one second. */
export function formatCountdown(ms: number): string {
  const total = Math.max(1, Math.ceil(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return hours(h, m);
  if (m > 0) return s ? t("composer.wait.ms", { m: String(m), s: String(s) }) : t("composer.wait.m", { m: String(m) });
  return t("composer.wait.s", { s: String(s) });
}

/** A span waited or to wait, in whole minutes: `3m`, `1h 5m`. */
function minutes(ms: number): string {
  const m = Math.max(1, Math.floor(ms / 60_000));
  if (m < 60) return t("composer.wait.m", { m: String(m) });
  return hours(Math.floor(m / 60), m % 60);
}

/** When it asks again, beside the title: `Retry in 14s`, `Retrying…` once that time is past; "" when it said no time. */
export function leaseCountdown(w: LeaseWaitInfo | null | undefined, now: number): string {
  if (!w || w.retryAt === null) return "";
  return w.retryAt > now ? t("composer.wait.retryIn", { time: formatCountdown(w.retryAt - now) }) : t("composer.wait.retrying");
}

/**
 * The hub's own status envelope around what the broker answered, which the title says already: `pill-router has no
 * Antigravity account it can lease (503): `, `pill-router failed a lease (502): `, `pill-router held the hub's key to
 * its rate limit (429)`. What follows one is the broker's own body, never a transport failure of the hub's.
 */
const ENVELOPES: readonly RegExp[] = [
  /^pill-router has no [^:()]*?account[^:()]*\((?:429|503)[^)]*\)(?::\s*|$)/i,
  /^pill-router failed a lease \(\d{3}\)(?::\s*|$)/i,
  /^pill-router held the hub's key to its rate limit \(429\)(?::\s*|$)/i,
];
/** The broker's address before a transport failure (`pill-router at <url>: `, from a hub before it left it out). */
const ADDRESS = /^pill-router(?: at \S+?)?:\s+/i;

/**
 * The broker's words as the screen says them: a status envelope taken off first, and what the broker answered under
 * it shown as it is (its words are never read as a transport failure: a body that says `refused` stays the broker's);
 * with no envelope, a transport, TLS or timeout failure in pill-router's plain words (its first sentence alone), else
 * the address taken off. Sentence-cased (`Every pooled account …`; `pill-router`, `TLS` as they are), and nothing at all
 * when what is left says no more than the title.
 */
function plainReason(reason: string, kind: LeaseWaitKind): string {
  if (!reason) return "";
  const enveloped = ENVELOPES.find((envelope) => envelope.test(reason));
  const router = enveloped ? "" : routerWords(reason);
  let line = enveloped ? reason.replace(enveloped, "") : router ? (router.split(". ")[0] ?? "") : reason.replace(ADDRESS, "");
  line = line.trim().replace(/^(?!pill-)[a-z]/, (c) => c.toUpperCase());
  return line && !redundant(line, kind) ? line : "";
}

/** Whether the reason says only what the title already says (a bare `429`, `rate limit`, `503`), so it is left off. */
function redundant(reason: string, kind: LeaseWaitKind): boolean {
  const bare = reason
    .toLowerCase()
    .replace(/[()\s.:,-]+/g, " ")
    .trim();
  if (!bare) return true;
  if (kind === "quota") return /^(?:429|503)?\s*(?:rate limit(?:ed)?|quota(?: limit)?(?: exceeded)?)?\s*(?:429|503)?$/.test(bare);
  if (kind === "broker") return /^(?:5\d\d)?\s*(?:(?:broker )?(?:unreachable)?|(?:pill router )?cannot be reached|nothing answered at pill router's address)$/.test(bare);
  return false;
}

/**
 * The facts under the title, each a token the screen sets in its own column (never joined with `·`), what to act on
 * first: `Reset in 14m` (the broker's reset, when later than the retry), `Waited 3m` (from a minute on), `Attempt 2`
 * (past the first), then the broker's own words when they add to the title (`leaseReasonShown`). Never a sentence of
 * the app's own.
 */
export function leaseWaitMeta(w: LeaseWaitInfo | null | undefined, now: number): string[] {
  if (!w) return [];
  const out: string[] = [];
  if (w.resetAt !== null && w.resetAt > now && (w.retryAt === null || w.resetAt > w.retryAt)) out.push(t("composer.wait.resetIn", { time: minutes(w.resetAt - now) }));
  if (now - w.since >= 60_000) out.push(t("composer.wait.waited", { time: minutes(now - w.since) }));
  if (w.attempt > 1) out.push(t("composer.wait.attempt", { n: String(w.attempt) }));
  const reason = leaseReasonShown(w);
  if (reason) out.push(reason);
  return out;
}

/** The broker's words as shown (the last of `leaseWaitMeta` when there), drawn on a row of their own; "" for none. */
export function leaseReasonShown(w: LeaseWaitInfo | null | undefined): string {
  return w ? plainReason(w.reason, w.kind) : "";
}
