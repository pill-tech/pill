// What several screens read at once: the projects, the open asks that are
// the member's, and which project and thread each one needs him in.

import { createContext, createEffect, createMemo, onCleanup, useContext } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { warmPicture } from "./pictures";
import { status, useRow, useRows, useRowsIn, useRowsOf } from "./sync";
import { str } from "./ui";
import { vaultLockFrom } from "./settings/vaultLock";
import { snoozedUntil } from "./shell/grouping";
import { wakeAt, wakeNow } from "./shell/wake";
import { makeSeen } from "./seen";
import { terminalOwnerBy } from "./terminal/offered";
import type { Seen } from "./seen";
import { reviewQueueHasActed, syncReviewQueueRejoin } from "./asks/reviewQueue";
import { registerQuickReviewPaletteCommand } from "./asks/reviewQueuePalette";
import { isLeaving } from "./asks/leaving";
import { integrationRows } from "./settings/integrations/rows";

export interface Model {
  projects: Accessor<Row[]>;
  /** Open asks that are the member's to answer (an ask raised to a Hive thread is that thread's), but those of a thread he snoozed or settled. */
  asks: Accessor<Row[]>;
  /** Open asks of a thread he snoozed (till it wakes) or settled: out of Needs you's count, in its folds. */
  asksAway: Accessor<{ snoozed: Row[]; settled: Row[] }>;
  /** The thread each ask was raised in. */
  askThreads: Accessor<Map<string, Row>>;
  /** Open asks by project (`""` for outside any project). */
  needs: Accessor<Map<string, number>>;
  /** The project an ask is in (`""` outside any): the hub keeps it on the ask. */
  projectOf: (ask: Row) => string;
  /** Threads with an open ask of the member's. */
  needsThread: Accessor<Set<string>>;
  models: Accessor<Row[]>;
  /** Whether every model is in (`useRowsIn`): before that the list may be short. */
  modelsLoaded: Accessor<boolean>;
  places: Accessor<Row[]>;
  workspace: Accessor<Row | undefined>;
  /** Whether the workspace's row is in (`useRowsIn`). */
  workspaceLoaded: Accessor<boolean>;
  /** What the member has seen of Needs you. */
  seen: Seen;
}

/**
 * Whether an open ask is the member's to answer in Needs you: never one raised to Hive, or one held while its project
 * is paused or stopped (it asks nobody until it resumes). One an earlier hub asked on a channel (`on_channel`, a legacy
 * row) is his like any other: nothing answers it there any more.
 */
export function asksMember(a: Row): boolean {
  return !a.for_hive && !a.held;
}

export function makeModel(): Model {
  const projects = useRows("project", () => ({ kind: "project", order: [{ field: "rank" }, { field: "created_rev" }] }));
  createEffect(projects, (ps) => {
    for (const p of ps) {
      const icon = p.icon as { kind?: string; at?: string } | null | undefined;
      if (icon?.kind === "picture" && icon.at) warmPicture(icon.at);
    }
  });
  // Newest to reach the member first (`surfaced_at`: raised to them, passed on by Hive, released as its project
  // resumed, opened again), then by when it was raised (a row an older hub wrote has no `surfaced_at`).
  const raw = useRows("ask", () => ({ kind: "ask", where: { state: "open" }, order: [{ field: "surfaced_at", desc: true }, { field: "raised.at", desc: true }, { field: "created_rev", desc: true }] }));
  // Nor one whose answer the member just gave, still on its way to be sent (`asks/leaving.ts`).
  const open = createMemo(() => raw().filter((a) => asksMember(a) && !isLeaving(str(a.id))));
  const threadKeys = createMemo(() => [...new Set(open().map((a) => str(a.thread)).filter(Boolean))], { equals: (a, b) => a.length === b.length && a.every((k, i) => k === b[i]) });
  const threadRows = useRowsOf("thread", threadKeys);
  const askThreads = createMemo(() => new Map(threadRows().map((t) => [str(t.id), t])));
  const split = createMemo(() => {
    const at = wakeNow();
    const out = { asks: [] as Row[], snoozed: [] as Row[], settled: [] as Row[], soonest: 0 };
    for (const a of open()) {
      const t = askThreads().get(str(a.thread));
      const until = snoozedUntil(t, at);
      if (t?.state === "archived") out.settled.push(a);
      else if (until) {
        out.snoozed.push(a);
        if (!out.soonest || until < out.soonest) out.soonest = until;
      } else out.asks.push(a);
    }
    return out;
  });
  wakeAt(() => split().soonest);
  // The same asks as before are the same list: the clock moving on redraws nothing.
  const same = (a: Row[], b: Row[]) => a.length === b.length && a.every((r, i) => r === b[i]);
  const asks = createMemo(() => split().asks, { equals: same });
  const asksAway = createMemo(() => ({ snoozed: split().snoozed, settled: split().settled }), { equals: (a, b) => same(a.snoozed, b.snoozed) && same(a.settled, b.settled) });
  const projectOf = (a: Row) => str(a.project) || str(askThreads().get(str(a.thread))?.project);
  const needs = createMemo(() => {
    const by = new Map<string, number>();
    for (const a of asks()) {
      const p = projectOf(a);
      by.set(p, (by.get(p) ?? 0) + 1);
    }
    return by;
  });
  const needsThread = createMemo(() => new Set(asks().map((a) => str(a.thread))));
  const { rows: models, loaded: modelsLoaded } = useRowsIn("model", () => ({ kind: "model", order: [{ field: "name" }] }));
  const places = useRows("place", () => ({ kind: "place", order: [{ field: "name" }] }));
  const { rows: ws, loaded: workspaceLoaded } = useRowsIn("workspace", () => ({ kind: "workspace" }));
  // Whether a Vault password is on, for what answers an ask and for Settings' Vault.
  onCleanup(vaultLockFrom(() => ws()[0]));
  // Whether the member may have the Terminal: the owner alone, as the hub holds it. Not until their row is read.
  const me = useRow("member", () => status()?.member ?? null);
  onCleanup(
    terminalOwnerBy(() => {
      const m = me();
      return m?.role === "owner" && !m.revoked;
    }),
  );
  const seen = makeSeen();
  // Quick review in the ⌘K palette, from any screen: its count read from these asks as the palette draws.
  onCleanup(registerQuickReviewPaletteCommand({ asks, askThreads, projectOf, requests: () => integrationRows().requests() as unknown as Row[] }));
  // An ask a running Quick review acted on that waits again (a snooze undone or woken, an answer taken back): back in
  // the session's order and counter. The asks read only while the session has acted on any.
  createEffect(
    () => (reviewQueueHasActed() ? new Set([...asks().map((a) => str(a.id)), ...integrationRows().requests().map((r) => r.id)]) : null),
    (live) => {
      syncReviewQueueRejoin(live ?? new Set());
    },
  );
  return { projects, asks, asksAway, askThreads, needs, projectOf, needsThread, models, modelsLoaded, places, workspace: () => ws()[0], workspaceLoaded, seen };
}

/** How a thread's claim on a task ended (gap G20): the hub's `ClaimEndReason`. */
export type ClaimEndReason = "finished" | "stopped" | "timed_out" | "handed_back";

/** A thread that had a task and let it go: one entry of an item's `past_claims`, written by the hub as the claim ends. */
export interface PastClaim {
  thread: string;
  /** Its role's name when the claim ended: empty when the thread or its role is gone, or it has none. */
  role: string;
  ended_how: ClaimEndReason;
  ended_at: number;
  /** The item's round then, from 0: "Round 3" is `round + 1`. */
  round: number;
}

/** What an item row carries of its past threads; both are left out when none has ended. */
export interface ItemPast {
  /** Oldest first, as the hub keeps them (the newest 200 at most). */
  past_claims?: PastClaim[];
  /** How many claims on it have ended, those cut from `past_claims` included. */
  past_count?: number;
}

const ENDS: readonly ClaimEndReason[] = ["finished", "stopped", "timed_out", "handed_back"];

/**
 * An item's past threads, newest first by `ended_at`; two that ended at the same moment keep the hub's order, the one
 * it noted last first. A row from before the hub kept them has none.
 */
export function pastClaimsOf(item: Row | undefined): PastClaim[] {
  const raw = (item as ItemPast | undefined)?.past_claims;
  if (!Array.isArray(raw)) return [];
  return raw
    .map((p, at) => ({ p, at }))
    .filter((e): e is { p: PastClaim; at: number } => !!e.p && typeof e.p.thread === "string" && ENDS.includes(e.p.ended_how) && typeof e.p.ended_at === "number")
    .sort((a, b) => b.p.ended_at - a.p.ended_at || b.at - a.at)
    .map(({ p }) => ({ thread: p.thread, role: typeof p.role === "string" ? p.role : "", ended_how: p.ended_how, ended_at: p.ended_at, round: typeof p.round === "number" ? p.round : 0 }));
}

/** How many threads had an item and let it go: what a list row counts ("3 past threads"). */
export function pastCountOf(item: Row | undefined): number {
  const n = (item as ItemPast | undefined)?.past_count;
  return typeof n === "number" && n > 0 ? n : 0;
}

export const ModelContext = createContext<Model>();
export function useModel(): Model {
  const m = useContext(ModelContext);
  if (!m) throw new Error("no model");
  return m;
}
