// How a turn's blocks are laid out for reading: the helpers it started one after another stand in one card (a crew),
// each on a row named by its work; and, when the reader wants answers alone, the work folds to one line of counts (its
// receipt). Pure, so it is tested with no page; `CrewCard.tsx` and `Thread.tsx` draw it.

import { jobAlive } from "./blocks";
import type { Block } from "./blocks";
import type { CardState } from "./SubagentCard";

export type HelperBlock = Extract<Block, { kind: "helper" }>;

/** Helpers a turn started with nothing said between them: one card. Its key is its first helper's, so it stays put as more come. */
export interface CrewBlock {
  kind: "crew";
  key: string;
  members: HelperBlock[];
}

export type LaidBlock = Exclude<Block, HelperBlock> | CrewBlock;

/** A turn's blocks with each run of helpers as one crew, in the turn's order. */
export function layCrews(blocks: readonly Block[]): LaidBlock[] {
  const out: LaidBlock[] = [];
  for (const b of blocks) {
    if (b.kind !== "helper") {
      out.push(b);
      continue;
    }
    const last = out[out.length - 1];
    if (last?.kind === "crew") last.members.push(b);
    else out.push({ kind: "crew", key: b.key, members: [b] });
  }
  return out;
}

/** What a turn did rather than said: what may be folded while the reader wants answers only. */
const WORK_KINDS: ReadonlySet<string> = new Set(["work", "agent", "helper", "crew", "consult", "peer_ask", "peer_answer", "background", "changes"]);
export const isWorkBlock = (b: { kind: string }): boolean => WORK_KINDS.has(b.kind);

/** Where a helper's thread and a sub-agent's run stand now, as their cards say it. */
export interface Standing {
  helper: (h: HelperBlock) => CardState;
  agent: (a: Extract<Block, { kind: "agent" }>) => CardState;
}

/**
 * Whether a block of a finished turn rests folded while the reader wants answers only: work that is over and went well.
 * What still runs, waits for an answer or failed stays in sight, a crew whole when any of its helpers does. (A failed
 * step in a run is the run's own to tell once opened, as a folded run's line never says one.)
 */
export function restsFolded(b: LaidBlock, now: Standing): boolean {
  if (!isWorkBlock(b)) return false;
  switch (b.kind) {
    case "work":
      return !b.items.some((i) => i.kind === "action" && i.state === "running");
    case "crew":
      return b.members.every((h) => now.helper(h) === "done");
    case "agent":
      return !b.background && now.agent(b) === "done";
    case "consult":
      return b.state === "done";
    case "peer_ask":
      return b.state === "answered" || b.state === "ended";
    case "background":
      return !jobAlive(b.state) && b.state !== "failed";
    default:
      return true;
  }
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/**
 * Work as counts, each its own token ("5 steps", "3 helpers", "3 files"): what stands in for the blocks that rest
 * folded. Never a failure, as a folded run's line never says one (the action language's locked rule).
 * `visible`: how many of a run's items are worth counting (the harness's own plumbing is not).
 */
export function receiptOf(blocks: readonly LaidBlock[], visible: (items: Extract<Block, { kind: "work" }>["items"]) => number): string[] {
  let steps = 0;
  let helpers = 0;
  let agents = 0;
  let opinions = 0;
  let questions = 0;
  let late = 0;
  let files = 0;
  for (const b of blocks) {
    if (b.kind === "work") steps += visible(b.items);
    else if (b.kind === "crew") helpers += b.members.length;
    else if (b.kind === "agent") agents++;
    else if (b.kind === "consult") opinions++;
    else if (b.kind === "peer_ask") questions++;
    // Folded as the question's own card is, which holds an answer that came in time; counted apart, as its card stands.
    else if (b.kind === "peer_answer") late++;
    else if (b.kind === "changes") files += Number(/\d+/.exec(b.summary)?.[0] ?? 0);
  }
  return [
    steps ? count(steps, "step") : "",
    helpers ? count(helpers, "helper") : "",
    agents ? count(agents, "sub-agent") : "",
    opinions ? count(opinions, "second opinion") : "",
    questions ? count(questions, "question") : "",
    late ? count(late, "late answer") : "",
    files ? count(files, "file") : "",
  ].filter(Boolean);
}
