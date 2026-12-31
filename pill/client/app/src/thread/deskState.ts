// The Desk's pure parts (thread/Desk.tsx): where the owner stands, and the one line beside it. No page, no three.

import type { Row } from "@pill/sync";
import type { PalClip } from "../board/pillPal/state";
import type { Block, WorkItem } from "./blocks";
import { plainWords } from "../shell/refusals";
import { routerWords } from "../settings/harnessAuth";
import { leaseWaitTitle, parseLeaseWait } from "./leaseWait";
import { sandboxStatusTitle } from "./sandboxStatus";
import { factGapIn } from "../i18n/join";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/threadBoot";

export type DeskState = "new" | "rest" | "waiting" | "thinking" | "tool" | "needs" | "done" | "error";

/**
 * The Desk's state from the owner's clip (calm, as if its entrance had played), whether the thread is new, and whether
 * its turn waits in the queue for a slot (`waiting`: the owner rests, never thinks, until the turn starts).
 */
export function deskState(clip: PalClip, fresh: boolean, queued = false): DeskState {
  if (fresh) return "new";
  if (clip === "approval") return "needs";
  if (queued) return "waiting";
  if (clip === "thinking") return "thinking";
  if (clip === "tool") return "tool";
  if (clip === "merged") return "done";
  if (clip === "error") return "error";
  return "rest";
}

/** What the Desk reads to tell a thread with nothing in it yet. */
export interface EmptyFacts {
  /** The thread's row is here. */
  row: boolean;
  running: boolean;
  queued: boolean;
  turns: number;
  /** An ask the thread was opened from: its card stands in for the empty state. */
  ask: boolean;
  /** The thread's window, once there is one: still read in, failed, or with older pieces not read yet. */
  window: { loading?: boolean; failed?: unknown; more?: boolean } | undefined;
}

/**
 * Whether a thread is truly empty: nothing said, not running or waiting for a slot, and its window read in whole. It
 * is whether or not it takes messages: a thread made with no first message (a project's task thread, read here, not
 * messaged) shows its owner and role like any new thread, never a bare page that reads as still loading.
 */
export function emptyThread(f: EmptyFacts): boolean {
  const w = f.window;
  return f.row && !f.running && !f.queued && f.turns === 0 && !f.ask && !!w && !w.loading && !w.failed && !w.more;
}

/** The owner's latest turn, as far as the Desk reads it. */
export interface DeskTurn {
  live: boolean;
  blocks: Block[];
}

const rec = (v: unknown): Record<string, unknown> | null => (v && typeof v === "object" ? (v as Record<string, unknown>) : null);
const s = (v: unknown): string => (typeof v === "string" ? v : "");

/** One line as the band shows it: markdown marks off, dashes and dots as commas, its spaces collapsed. */
function plainLine(line: string): string {
  return line
    .replace(/^\s*(?:#{1,6}\s+|[-*+>]\s+|\d+[.)]\s+)+/, "")
    .replace(/\*\*|__|`/g, "")
    .replace(/\s*[\u2014\u2013\u00b7]+\s*/g, factGapIn(line))
    .replace(/\s+/g, " ")
    .replace(/^[,，\s]+|[,，\s]+$/g, "")
    .trim();
}

/**
 * The last run of work in the turn, when it is the turn's last block that says what it does: a quiet line after it (a
 * tool call's background line, a discussion's) is passed over, as `blocks.ts`'s `lastActive` does (read here by kind
 * alone, so this module stays free of the transcript reader's imports).
 */
function lastWork(turn: DeskTurn | null | undefined) {
  const blocks = turn?.blocks ?? [];
  let b: Block | undefined;
  for (let i = blocks.length - 1; i >= 0 && !b; i--) if (blocks[i]!.kind !== "background" && blocks[i]!.kind !== "discussion") b = blocks[i];
  return b?.kind === "work" ? b : undefined;
}

const reachWords = () => plainWords("hub unreachable", "");

/**
 * The hub quotes a name in its refusals in backticks (Claude Code's sign-in `work` is switched off): the name is
 * kept, its marks taken off, so the sentence reads as plain words. What a span holds is still read as the rest is: a
 * command, field or code in one keeps it from the band.
 */
const unquoted = (reason: string) => reason.replace(/`([^`\n]+)`/g, "$1");

const LEASE_FAILED = /^Antigravity's account could not be leased:\s*/i;
const AT_ROUTER = /^pill-router at \S+?:?(?:\s+|$)/i;
// The tries a held lease took, last; cut short where the record kept only the first 300 characters of the reason.
const ASKED = /\s*\(asked\b[^)]*\)?\s*$/i;

/**
 * pill-router's own cause, when a turn stopped as a lease could not be had from pill-router at its address
 * (`runner/dispatch.rs`, `grant_broker.rs`): `Antigravity's account could not be leased: pill-router at <url>: <cause>
 * (asked 3 times over 6s)`, or `… pill-router at <url> cannot be reached: …`, the envelope and the tries taken off.
 * "" for any other reason, a lease pill-router itself refused among them.
 */
function leaseCause(reason: string): string {
  const cause = reason.replace(LEASE_FAILED, "").replace(ASKED, "").trim();
  return AT_ROUTER.test(cause) ? cause : "";
}

/** An action's line as it is drawn (`actionLanguage.ts` `saidLabel`, which is not on the first screen's path as this is). */
export type SaidAction = (item: WorkItem) => string;

/** What stopped the owner's last turn, in plain words, or "" when nothing on the row or the turn says. */
function whatStopped(row: Row | null | undefined, turn: DeskTurn | null | undefined, said: SaidAction): string {
  const quiet = rec(row?.quiet);
  if ((row?.turn || row?.state === "running") && quiet?.stuck_at) return t("threadBoot.note.state.stuck");
  const last = rec(row?.last_turn);
  const reason = s(last?.reason).trim();
  if (reason) {
    // A lease pill-router could not be asked for: said as Settings says pill-router's words, never with its address.
    const lease = leaseCause(reason);
    const router = lease && routerWords(lease);
    if (router) return router;
    const words = plainWords(unquoted(reason), "") || (lease && plainWords(unquoted(lease.replace(AT_ROUTER, "")), ""));
    // The hub's reach words are about the hub: a turn that timed out on its own machine is not that.
    if (words && !(words === reachWords() && !/\bhub\b/i.test(reason))) return plainLine(words);
  }
  const items = lastWork(turn)?.items ?? [];
  const end = items[items.length - 1];
  if (end?.kind === "action" && end.state === "failed") {
    const label = plainLine(said(end));
    if (label && !/[{}[\]<>]/.test(label)) return t("threadBoot.desk.actionFailed", { action: label });
  }
  return "";
}

/**
 * The line beside the owner on the Desk: the thought it is on while it thinks (or the account lease the hub holds its
 * turn for, `Thread.lease_wait`, or its cloud sandbox being made ready, `Thread.sandbox_status`), the action it runs,
 * why it waits for a slot (`wait`, the slot-wait line's reason), Done, or what stopped it. Plain words only: never raw
 * JSON, ids or a stack. "" in the other states. `said`: how an action's line is drawn, the transcript's English else.
 */
export function deskStatus(state: DeskState, turn: DeskTurn | null | undefined, row?: Row | null, wait = "", said: SaidAction = (item) => item.text): string {
  if (state === "waiting") return wait || t("threadBoot.desk.slot");
  if (state === "thinking") {
    const items = turn?.live ? (lastWork(turn)?.items ?? []) : [];
    const end = items[items.length - 1];
    if (end?.kind === "thought") {
      const lines = end.text.split("\n").map(plainLine).filter(Boolean);
      const line = lines[lines.length - 1];
      if (line) return line;
    }
    // Held by the hub for its harness's account lease, or waiting on its cloud sandbox: the live end's own words, in its
    // order, never a silent Thinking.
    return leaseWaitTitle(parseLeaseWait(row?.lease_wait)) || sandboxStatusTitle(row?.sandbox_status) || t("threadBoot.note.thinking");
  }
  if (state === "tool") {
    const items = lastWork(turn)?.items ?? [];
    const end = items[items.length - 1];
    const label = end?.kind === "action" && end.state === "running" ? plainLine(said(end)) : "";
    return label || t("threadBoot.desk.working");
  }
  if (state === "done") return t("threadBoot.note.state.done");
  if (state === "error") return whatStopped(row, turn, said) || t("threadBoot.note.state.stopped");
  return "";
}

/**
 * What the Desk's band says beside the owner, from the line `deskStatus` gives. Done always shows. While it works or
 * waits for a slot, the thread's own live end (`Live`, or `SlotWait` for a queued turn) already says the thought, the
 * action or the wait, in a wide pane and a narrow one alike: the band says it only when the reader is scrolled away
 * from that end (`away`), never a second copy under it. What stopped is the same when the thread's end already says
 * it (`errorAtEnd`: the live end's Stuck line, or the last turn's failure notice); a failure with no turn to say it (a
 * machine offline, a sign-in switched off) always shows. "" in every other state.
 */
export function deskBandStatus(state: DeskState, status: string, away: boolean, errorAtEnd = false): string {
  if (state === "done") return status;
  if (state === "error") return !errorAtEnd || away ? status : "";
  if (state === "waiting" || state === "thinking" || state === "tool") return away ? status : "";
  return "";
}

/**
 * A phone, upright or on its side: the app's phone width (`phone`, `(max-width: 600px)`), or a finger on a screen
 * whose short side is a phone's. Read from the screen, never the window's height: on Android the keyboard shrinks the
 * window (`interactive-widget=resizes-content`), and a tablet's short side (an iPad mini's 744, a foldable's 673 and
 * over) is never a phone's. No screen to read (0 by 0) is not a phone.
 */
export function isMobileViewport(f: { phone: boolean; coarse: boolean; screenW: number; screenH: number }): boolean {
  if (f.phone) return true;
  if (!f.coarse) return false;
  const shortSide = Math.min(f.screenW, f.screenH);
  return shortSide > 0 && shortSide <= 600;
}

/** What the Desk reads to place the owner and its line. */
export interface DeskPlaceFacts {
  state: DeskState;
  /** The line `deskStatus` gives. */
  status: string;
  /** A wide pane: the owner stands beside the composer. */
  wide: boolean;
  /** A phone, upright or on its side (`isMobileViewport`: the phone width, or a finger on a screen whose short side is a phone's). */
  mobile: boolean;
  /** The owner is perched on an ask card in the thread. */
  perched: boolean;
  /** The thread can be messaged: the composer is under the Desk. */
  composer: boolean;
  /** The reader scrolled away from the latest. */
  away: boolean;
  /** The thread's end already says what stopped (the live end's Stuck line, the last turn's failure notice). */
  errorAtEnd?: boolean;
  /** Pill Pals are drawn (left out: they are). With capsules on there are none, so no place is kept for one. */
  pals?: boolean;
}

/** Where the owner stands at the composer, the line the band says, and whether the band is drawn at all. */
export interface DeskPlace {
  /** On the band, on the composer's top edge (a narrow pane). */
  onBand: boolean;
  /** Beside the composer (a wide pane). */
  sideOwner: boolean;
  status: string;
  band: boolean;
}

/**
 * Where the Desk puts the owner and what its band says. A new thread draws its intro alone. On a phone the owner never
 * stands at the composer (not on its edge, beside it or in it): the band is drawn only to say what is out of sight (the
 * live end's line once scrolled up; what stopped once scrolled up, or at the end too when the thread's end does not say
 * it) or to give the way back to the latest. In a tablet's or desktop's pane the owner stands on the composer's edge
 * (narrow) or beside it (wide), and the band says what `deskBandStatus` lets it: never a second copy of the live end or
 * of what stopped (`errorAtEnd`) while the reader is at the end. With no Pill Pals (`pals` false) no owner stands there
 * either: the band is drawn only for its words or the way back, never as an empty row.
 */
export function deskPlace(f: DeskPlaceFacts): DeskPlace {
  if (f.state === "new") return { onBand: false, sideOwner: false, status: "", band: false };
  const working = f.state === "waiting" || f.state === "thinking" || f.state === "tool";
  if (f.mobile) {
    const status = f.state === "error" ? (!f.errorAtEnd || f.away ? f.status : "") : working && f.away ? f.status : "";
    return { onBand: false, sideOwner: false, status, band: !!status || f.away };
  }
  const status = deskBandStatus(f.state, f.status, f.away, !!f.errorAtEnd);
  if (f.pals === false) return { onBand: false, sideOwner: false, status, band: !!status || f.away };
  const active = working || f.state === "done" || f.state === "error";
  const onBand = !f.wide && (active || (f.state === "needs" && !f.perched) || (f.state === "rest" && !f.composer));
  const sideOwner = f.wide && !(f.state === "needs" && f.perched);
  return { onBand, sideOwner, status, band: onBand || !!status || f.away };
}

/**
 * Whether the band is there only because the reader scrolled away (the way back to the latest, a phone's line of what
 * it is on): drawn now, and not drawn were the reader at the end. Such a band is laid over the thread's foot, never a row
 * of its own: as a row it took 44px from the thread's pane the moment the end was let go of and gave them back as it was
 * held again, and the thread's follows read that resize as the end moving. A band drawn at the end too keeps its row.
 */
export function deskOver(f: DeskPlaceFacts): boolean {
  return f.away && deskPlace(f).band && !deskPlace({ ...f, away: false }).band;
}

/**
 * Whether the band laid over (`deskOver`) covers the thread's foot, so the thread's scroll keeps clear of it (Thread's
 * `msgs-over`). Not on a wide pane when it holds Jump to latest alone: the button floats in the gutter beside the composer
 * then (thread-reading.css), over none of the thread, and a scroll padding would have a control in plain sight there read
 * as hidden (follow.ts `hiddenAtEnd`) and the end taken back from the reader.
 */
export function deskCovers(f: DeskPlaceFacts): boolean {
  return deskOver(f) && !(f.wide && !deskPlace(f).status);
}

/** What tells whether the thread's own end already says what stopped (`threadErrorAtEnd`). */
export interface ErrorAtEndFacts {
  /** The thread's live end says Stuck (Thread's `ownLine`). */
  stuck: boolean;
  /** How many of the reader's messages are drawn after the last turn, sent ahead of it (Thread's `sentAhead`). */
  ahead: number;
  /** The thread's last turn, as far as this reads it. */
  last: { kind: string; live?: boolean; how?: string | null; error?: string | null } | null | undefined;
  /** The thread's row: its `last_turn.reason` is what the Desk says stopped (`whatStopped`). */
  row: Row | null | undefined;
}

/** A row's field as text, as `ui.tsx`'s `str` reads it. */
const text = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/**
 * Whether the thread's end already says what stopped, so the Desk's band need not say it again while the reader is
 * there: the live end's Stuck line, or the last turn's failure notice (Thread's `.tfail`, drawn for a turn that ended
 * failed, `turnFailure`). Not when a message of the reader's is drawn after that turn, nor when a newer refusal with
 * other words came after it (the row's `last_turn.reason`, which only the Desk says). Read as `turnFailure` tells a
 * failed turn (ended, `how` "failed"), without parsing its error each time it is read.
 */
export function threadErrorAtEnd(f: ErrorAtEndFacts): boolean {
  if (f.stuck) return true;
  if (f.ahead > 0) return false;
  const last = f.last;
  if (last?.kind !== "ag" || last.live || last.how !== "failed") return false;
  const reason = text(rec(f.row?.last_turn)?.reason).trim();
  return !reason || reason === (last.error ?? "").trim();
}

/** At rest in a narrow tablet's or desktop's pane, the owner steps into the composer's left end; never on a phone. */
export function restsIn(f: { state: DeskState; wide: boolean; mobile: boolean; composer: boolean }): boolean {
  return !f.mobile && !f.wide && f.state === "rest" && f.composer;
}
