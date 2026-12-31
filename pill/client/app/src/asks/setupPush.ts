// A member's yes to a proposed project (`project.propose`) takes them into its Project setup discussion, where its Hive
// settles the rest with them: from the ask's card in a thread, its page in the Inbox, or its row's tick. The yes
// makes the project on the hub, so the screen waits for the hub to take it, reads what it made off the ask
// (`setupMade`), and waits a moment for this copy to hold it. Then it goes there, unless the member has moved since the
// press: gone to another screen, closed the second pane it was pressed in, answered another ask, or waited so long (the
// line down) that a jump would be a surprise.
// The answered ask says Open Project setup either way (`AskCard.tsx`'s `Decided`).

import type { Row } from "@pill/sync";
import { go, hashOf, place } from "../route";
import type { Place } from "../route";
import { shownSecondary, splitShown } from "../shell/splitPane";
import { status, the } from "../sync";
import { makesProject, readTeamAloneWith, setupMade } from "./askEdits";
import { fetchAsk } from "./askRow";
import { exitReviewQueue, isReviewQueueActive } from "./reviewQueue";
import { activePartIds } from "./when";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/** The welcome's word for a hub that makes a proposed project's team and nothing else (`@pill/sync` `PROJECT_PROPOSE_TEAM`). */
export const TEAM_ALONE_FEATURE = "project_propose_team";
readTeamAloneWith(() => status()?.features?.includes(TEAM_ALONE_FEATURE) === true);

/** How long after the press the member is still taken there. */
export const PUSH_MS = 15_000;
/** How long the made project and its discussion are waited for in this copy, once the hub has made them. */
export const HELD_MS = 3_000;

/** Where a made project is set up: its Project setup discussion; the project itself where no discussion is known. */
export function setupPlace(made: { project: string; thread: string | null }): Place {
  return made.thread ? { project: made.project, screen: { kind: "thread", id: made.thread } } : { project: made.project, screen: { kind: "none" } };
}

/**
 * The part whose yes makes a project now, of the answers about to be sent: a yes to a proposed project, with no required
 * part still open beside it (asks that go together are made once every one is answered). None otherwise.
 */
export function setupYes(ask: Row | null | undefined, sent: readonly { part: string; value: { kind?: unknown } | null | undefined }[]): string | null {
  const parts = (ask?.parts as Row[] | undefined) ?? [];
  const yes = sent.find((a) => a.value?.kind === "yes" && makesProject(parts.find((p) => str(p.id) === a.part)));
  if (!yes) return null;
  const going = new Set(sent.map((a) => a.part));
  const asked = activePartIds(parts);
  return parts.some((p) => asked.has(str(p.id)) && !p.answer && p.required !== false && !going.has(str(p.id))) ? null : yes.part;
}

export interface SetupPush {
  /**
   * The hub took the yes: into the made project's setup discussion, if the member is still where they pressed. Whether
   * it went there: when not (they moved on, nothing made could be read in time), the screen is the caller's to move.
   */
  land: () => Promise<boolean>;
}

/** The last answer pressed, and the ask it was to: only its own push may move the screen. */
let last = 0;
let lastAsk = "";

/**
 * Any other answer of the member's: a push still on its way moves nothing (ticking down a list, the next ask, words sent
 * to another). `ask`: the one answered; the armed ask's own answer going out is no other.
 */
export function otherAnswer(ask?: string): void {
  if (ask && ask === lastAsk) return;
  last++;
  lastAsk = "";
}

/** Resolves once this copy holds the row, or `ms` later. */
function held(kind: string, id: string, ms: number): Promise<void> {
  return new Promise((resolve) => {
    let stop: (() => void) | undefined;
    let over = false;
    const end = () => {
      if (over) return;
      over = true;
      clearTimeout(timer);
      // The copy may answer in the very call that watches it, before it says how to stop.
      queueMicrotask(() => stop?.());
      resolve();
    };
    const timer = setTimeout(end, ms);
    stop = the().watchRow(kind, id, (row) => row && end());
  });
}

/** The thread in the second pane, which the address never names; null while one pane is up. */
const beside = (): string | null => (splitShown() ? (shownSecondary()?.id ?? null) : null);

/**
 * Made as the answer is pressed, before it is sent: none unless it says yes to a proposed project. `land` once the hub
 * took it.
 */
export function armSetup(row: Row | null | undefined, sent: readonly { part: string; value: { kind?: unknown } | null | undefined }[]): SetupPush | null {
  const mine = ++last;
  lastAsk = str(row?.id);
  const part = setupYes(row, sent);
  if (!part) return null;
  const ask = str(row!.id);
  const from = hashOf(place());
  // Pressed on its card in the second pane: that pane closed, or on another thread, is the member gone from it.
  const thread = str(row!.thread) || str((the().row("ask", ask) as Row | null | undefined)?.thread);
  const pane = thread && thread === beside() ? thread : null;
  const until = Date.now() + PUSH_MS;
  const stays = () => mine === last && Date.now() < until && hashOf(place()) === from && (!pane || beside() === pane);
  return {
    land: async () => {
      if (!stays()) return false;
      // Never past the wait: a read the line dropped under may not end.
      const now = await Promise.race([fetchAsk(ask, "fresh").catch(() => null), new Promise<null>((r) => setTimeout(() => r(null), Math.max(0, until - Date.now())))]);
      const made = setupMade(((now?.parts as Row[] | undefined) ?? []).find((p) => str(p.id) === part));
      if (!made || !stays()) return false;
      await held("project", made.project, HELD_MS);
      // A hub that named no discussion on the ask may still have it on the project.
      const thread = made.thread ?? (str((the().row("project", made.project) as Row | null | undefined)?.setup_thread) || null);
      if (thread) await held("thread", thread, HELD_MS);
      if (!stays()) return false;
      if (isReviewQueueActive()) exitReviewQueue();
      const at = place().screen;
      // From the ask's own page the discussion takes its place, so Back returns to where the ask was opened from.
      go(setupPlace({ project: made.project, thread }), at.kind === "needs" && at.ask ? { replace: true } : { via: "jump" });
      return true;
    },
  };
}
