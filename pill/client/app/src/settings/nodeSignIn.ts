// A harness's own account on each of the member's machines (Muse Code), as the hub says it stands
// (`harness_sign_in`): the words for each state, what each row offers, how a row read again takes its place, and
// the usage meters. Pure, so the tests read it with no page.

import type { NodeHarnessSignIn } from "@pill/sync";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { awaySaid } from "./placesWords";

/** How often a machine whose sign-in waits for its approval is read again. */
export const POLL_MS = 2000;

/** How long Copy code says Copied. */
export const COPIED_MS = 1500;

/**
 * The sign-in page a machine said, when it is one to open: `https://` with a host, nothing else (as `safeHref`); "" for
 * anything else (`javascript:`, `file:`, `http:`, empty, malformed).
 */
export function safeSignInHref(href: unknown): string {
  if (typeof href !== "string" || !href.trim()) return "";
  try {
    const u = new URL(href.trim());
    return u.protocol === "https:" && u.hostname ? u.href : "";
  } catch {
    return "";
  }
}

/** The command that signs a harness in on the machine itself. */
export const cliHint = (harness: string): string => `pill-node sign-in ${harness}`;

/** What a machine's row says of its account. `away`: why one that did not answer is away, as its State on Places says it ("Updating"). */
export function stateWords(row: Pick<NodeHarnessSignIn, "state" | "label">, away = awaySaid()): string {
  switch (row.state) {
    case "signed_in":
      // Muse's own word for a stored key is the key the hub granted, never a sign-in of the node's.
      return (row.label ?? "").trim().toLowerCase() === STORED_KEY_LABEL ? t("settings.nodeSignIn.hubsAccount") : row.label || t("settingsInline.devices.signed");
    case "signed_out":
      return t("settingsInline.harnesses.notSigned");
    case "waiting":
      return t("settingsInline.nodeSignIn.waitingApproval");
    case "not_installed":
      return t("settingsInline.harnesses.notInstalled");
    case "offline":
      return away;
    case "unsupported":
      return t("settings.nodeSignIn.needsPillUpdate");
    case "error":
      return t("settings.updates.couldntCheck");
    default:
      return t("settings.desktopIntegrationSection.unknown");
  }
}

/** Whether a row offers Sign in. */
export const canSignIn = (row: Pick<NodeHarnessSignIn, "state">): boolean => row.state === "signed_out";
/** Whether a row waits for the member to approve the sign-in in a browser. */
export const isWaiting = (row: Pick<NodeHarnessSignIn, "state">): boolean => row.state === "waiting";
/** Whether a row offers Sign out. */
export const canSignOut = (row: Pick<NodeHarnessSignIn, "state">): boolean => row.state === "signed_in";
/** Whether a row offers Retry. */
export const canRetry = (row: Pick<NodeHarnessSignIn, "state">): boolean => row.state === "error";
/** Whether a row points at the command on the machine instead: one away, or one from before in-app sign-in. */
export const showsCliHint = (row: Pick<NodeHarnessSignIn, "state">): boolean => row.state === "offline" || row.state === "unsupported";

/** The machines whose sign-in waits: read again every [`POLL_MS`] until it no longer does. */
export const waitingNodes = (rows: readonly NodeHarnessSignIn[] | null | undefined): string[] => (rows ?? []).filter(isWaiting).map((r) => r.node);

/**
 * The rows after some were read again: each takes the place of the one for its machine, a machine not shown yet
 * joins, and the list stays in the hub's order, by name.
 */
export function mergeRows(shown: readonly NodeHarnessSignIn[] | null | undefined, got: readonly NodeHarnessSignIn[]): NodeHarnessSignIn[] {
  const fresh = new Map(got.map((r) => [r.node, r]));
  const out = (shown ?? []).map((r) => fresh.get(r.node) ?? r);
  for (const r of got) if (!out.some((o) => o.node === r.node)) out.push(r);
  return out.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }) || a.node.localeCompare(b.node));
}

/** One usage meter: how full (0 to 100, pinned), the percent said (may pass 100), and when it resets. */
export interface Meter {
  label: string;
  fill: number;
  percent: number;
  over: boolean;
  resetsAt: number | null;
}

/** The subscription's meters, in the order the machine said them. */
export function usageMeters(usage: NodeHarnessSignIn["usage"]): Meter[] {
  return (usage?.windows ?? []).map((w) => {
    const used = Number.isFinite(w.used_percent) ? w.used_percent : 0;
    return {
      label: w.label,
      fill: Math.round(Math.min(100, Math.max(0, used))),
      percent: Math.round(Math.max(0, used)),
      over: used > 100,
      resetsAt: typeof w.resets_at_ms === "number" && w.resets_at_ms > 0 ? w.resets_at_ms : null,
    };
  });
}

/** A plan's name as Muse says it (`pro`), written as a name. */
export const tierWords = (tier: string | undefined): string => {
  const t = (tier ?? "").trim();
  return t ? t[0]!.toUpperCase() + t.slice(1) : "";
};

/** What Muse Code's own `account/read` calls a stored key: the one the hub grants a node, never a sign-in of its own. */
export const STORED_KEY_LABEL = "stored key";

/** Whether any node reports a sign-in of its own (a login made there), not the key the hub granted it. */
export const ownSignInOn = (rows: readonly NodeHarnessSignIn[] | null | undefined): boolean =>
  (rows ?? []).some((r) => r.state === "signed_in" && (r.label ?? "").trim().toLowerCase() !== STORED_KEY_LABEL);

/** How long a harness's rows, read with none waiting, stand before the list or its page reads them again. */
export const FRESH_MS = 5_000;

/**
 * What the Harnesses list says of a harness signed in on each node, from its rows: signed in on any node wins, then
 * one waiting for approval, then one signed out; an error, every node away or every node too old are said as such.
 * With no rows yet: Checking while they are read, Couldn't check when reading them failed.
 */
export function nodeSignInAuthWords(rows: readonly NodeHarnessSignIn[] | null | undefined, opts?: { reading?: boolean; failed?: boolean }): { words: string; bad: boolean } {
  if (rows == null) {
    if (opts?.failed) return { words: t("settings.updates.couldntCheck"), bad: true };
    if (opts?.reading) return { words: t("settingsInline.updates.checking"), bad: false };
    return { words: t("fleet.harnessAuth.notSetUp"), bad: false };
  }
  const any = (state: string) => rows.some((r) => r.state === state);
  if (any("signed_in")) return { words: t("settingsInline.devices.signed"), bad: false };
  if (any("waiting")) return { words: t("settingsInline.nodeSignIn.waitingApproval"), bad: false };
  if (any("signed_out")) return { words: t("fleet.harnessAuth.notSetUp"), bad: false };
  if (any("error")) return { words: t("settings.updates.couldntCheck"), bad: true };
  if (any("offline")) return { words: t("settings.deviceConnections.offline"), bad: false };
  if (any("unsupported")) return { words: t("settings.nodeSignIn.needsPillUpdate"), bad: false };
  return { words: t("fleet.harnessAuth.notSetUp"), bad: false };
}

/**
 * One harness's rows as this device last read them, shared by the Harnesses list and the harness's page. `link` is the
 * hub's line they were read on; `seq` counts what was asked (reads and actions alike), `appliedSeq` is the newest whose
 * answer is shown, and `activeReadSeq` the full read under way (its end alone clears `reading`).
 */
export interface NodeSignInEntry {
  rows: NodeHarnessSignIn[] | null;
  reading: boolean;
  failed: boolean;
  error: string;
  link: number;
  updatedAt: number;
  seq: number;
  appliedSeq: number;
  activeReadSeq: number;
}

/** Nothing read yet, on `link`; `seq` carries on from an entry before it so an answer to an older ask never passes. */
export const emptyNodeSignIn = (link: number, seq = 0): NodeSignInEntry => ({ rows: null, reading: false, failed: false, error: "", link, updatedAt: 0, seq, appliedSeq: 0, activeReadSeq: 0 });

/**
 * The entry as it stands on `link`: one read on another line (or none) starts over, never showing that line's rows. Its
 * count carries on, and nothing asked before it started over is taken (`appliedSeq` past it): so a harness removed and
 * installed again on the same line (`clearNodeSignIn`) never takes an answer asked before.
 */
export const nodeSignInOn = (entry: NodeSignInEntry | null | undefined, link: number): NodeSignInEntry => {
  if (!entry) return emptyNodeSignIn(link);
  return entry.link === link ? entry : { ...emptyNodeSignIn(link, entry.seq), appliedSeq: entry.seq + 1 };
};

/**
 * Whether to read a harness's rows now: never while a read is under way on this line; else always when `force`, and
 * otherwise unless what is shown was read well (no failure, none waiting) less than [`FRESH_MS`] ago.
 */
export function shouldFetchNodeSignIn(entry: NodeSignInEntry | null | undefined, link: number, now: number, force = false): boolean {
  const e = nodeSignInOn(entry, link);
  if (e.reading) return false;
  if (force) return true;
  return !(e.rows !== null && !e.failed && waitingNodes(e.rows).length === 0 && now - e.updatedAt < FRESH_MS);
}

/**
 * A full read asked on `link`: the rows shown stay until its answer, and `seq` is the one its answer carries. A failure
 * before it is no longer said: a read again after one says Checking, not the old reason.
 */
export function beginNodeSignInRead(entry: NodeSignInEntry | null | undefined, link: number): { entry: NodeSignInEntry; seq: number } {
  const e = nodeSignInOn(entry, link);
  const seq = e.seq + 1;
  return { entry: { ...e, seq, activeReadSeq: seq, reading: true, failed: false, error: "" }, seq };
}

/** Whether an answer to what was asked as `seq` on `reqLink` may be shown: same line now, and nothing newer shown. */
const applies = (e: NodeSignInEntry, curLink: number, reqLink: number, seq: number) => curLink === reqLink && e.link === reqLink && seq >= e.appliedSeq;

/** A full read's answer: its rows take the place of all shown, unless the line changed or a newer answer is shown. */
export function nodeSignInReadDone(entry: NodeSignInEntry, curLink: number, reqLink: number, seq: number, rows: readonly NodeHarnessSignIn[], now: number): NodeSignInEntry {
  if (!applies(entry, curLink, reqLink, seq)) return entry;
  return { ...entry, rows: [...rows], appliedSeq: seq, failed: false, error: "", updatedAt: now };
}

/** A full read that failed: said, and Couldn't check only when nothing was read before (rows read stay shown). */
export function nodeSignInReadFailed(entry: NodeSignInEntry, curLink: number, reqLink: number, seq: number, error: string): NodeSignInEntry {
  if (!applies(entry, curLink, reqLink, seq)) return entry;
  return { ...entry, error, failed: entry.rows === null ? true : entry.failed };
}

/** A full read over, answered or not: no longer reading, unless a newer read (or another line) has taken its place. */
export function nodeSignInReadSettled(entry: NodeSignInEntry, reqLink: number, seq: number): NodeSignInEntry {
  return entry.link === reqLink && entry.activeReadSeq === seq && entry.reading ? { ...entry, reading: false } : entry;
}

/** An action asked on `link` (sign in, call off, sign out, one node read again): `seq` is the one its answer carries. */
export function beginNodeSignInMutation(entry: NodeSignInEntry | null | undefined, link: number): { entry: NodeSignInEntry; seq: number } {
  const e = nodeSignInOn(entry, link);
  const seq = e.seq + 1;
  return { entry: { ...e, seq }, seq };
}

/** An action's answer: its nodes take their rows' places, so a slower read asked before it never undoes it. */
export function nodeSignInMutationDone(entry: NodeSignInEntry, curLink: number, reqLink: number, seq: number, got: readonly NodeHarnessSignIn[], now: number): NodeSignInEntry {
  if (!applies(entry, curLink, reqLink, seq)) return entry;
  return { ...entry, rows: mergeRows(entry.rows, got), appliedSeq: seq, failed: false, error: "", updatedAt: now };
}

/**
 * The nodes whose sign-in waits, to read again now: none while a full read is under way (its answer, asked before,
 * would undo a fresher one) or while an action is (`busyCount`), and none for rows of another line.
 */
export function pollableWaitingNodes(entry: NodeSignInEntry | null | undefined, link: number, busyCount = 0): string[] {
  const e = nodeSignInOn(entry, link);
  if (e.reading || busyCount > 0) return [];
  return waitingNodes(e.rows);
}

/** What a read again of the waiting nodes was asked on: nothing counted, so the nodes read together never outdate each other. */
export const nodeSignInPollMark = (entry: NodeSignInEntry | null | undefined, link: number): { seq: number; link: number } => ({ seq: nodeSignInOn(entry, link).seq, link });

/** A waiting node read again: taken only when nothing (a read, Cancel, another action) was asked on this line since. */
export function nodeSignInPollDone(entry: NodeSignInEntry, curLink: number, mark: { seq: number; link: number }, got: readonly NodeHarnessSignIn[], now: number): NodeSignInEntry {
  if (curLink !== mark.link || entry.link !== mark.link || entry.seq !== mark.seq) return entry;
  return { ...entry, rows: mergeRows(entry.rows, got), updatedAt: now };
}
