// What a thread's next turn runs on, as the composer and its queue show it (NH-4): the target each queued message
// carries (`execution_target`), where the line of queued messages switches harness, model or effort, and what a message
// sent now is stamped with; and the timeline's handoff seam, said in tokens. Pure, so the node tests read it with no page.

import type { Row } from "@pill/sync";
import { harnessId } from "../settings/harnessAuth";
import { harnessLabel } from "./modelHarnesses";
import { effortWord, harnessApplies, pickedSpeed, rowName, speedBolts, speedWord } from "../kit/modelPick";
import type { HandoffEndOf, HandoffTurn } from "./blocks";
import { canRunOn } from "./startOn";
import type { RunsBy } from "./startOn";

/** A harness, a model and an effort, each possibly unknown, and the speed (left out or none: Standard). */
export interface Target {
  harness: string | null;
  model: string | null;
  effort: string | null;
  speed?: string | null;
  /** The source, for a harness on several (OpenCode, Pi). The wire's `ExecutionTarget` has none: `sourceWaits`. */
  source?: string | null;
}

/** The wire's `ExecutionTarget`: each half left out where it says nothing. */
export interface ExecutionTarget {
  harness?: string;
  model?: string;
  effort?: string;
  speed?: string;
}

const str = (v: unknown) => (typeof v === "string" ? v.trim() : "");

/** Two harnesses are one by their id (`Claude Code` is `claude-code`); none is the same as none only. */
export function sameHarness(a: string | null | undefined, b: string | null | undefined): boolean {
  const x = str(a);
  const y = str(b);
  return !x || !y ? !x && !y : harnessId(x) === harnessId(y);
}

const sameWord = (a: string | null, b: string | null) => (a ?? "").toLowerCase() === (b ?? "").toLowerCase();

/** Whether two targets run the same harness, model, effort, speed (Standard by any name is none) and source. */
export function sameTarget(a: Target, b: Target): boolean {
  return (a.source || null) === (b.source || null) && sameHarness(a.harness, b.harness) && sameWord(a.model, b.model) && sameWord(a.effort, b.effort) && pickedSpeed(a.speed) === pickedSpeed(b.speed);
}

/** A queued message's `execution_target`, as the hub keeps it; null when it names nothing. */
export function targetOf(m: Row | null | undefined): ExecutionTarget | null {
  const t = (m?.execution_target ?? null) as Row | null;
  if (!t || typeof t !== "object") return null;
  const out: ExecutionTarget = {};
  if (str(t.harness)) out.harness = str(t.harness);
  if (str(t.model)) out.model = str(t.model);
  // An empty effort is said: it clears the thread's own.
  if (typeof t.effort === "string") out.effort = t.effort.trim();
  if (typeof t.speed === "string") out.speed = t.speed.trim();
  return out.harness || out.model || out.effort !== undefined || out.speed !== undefined ? out : null;
}

/**
 * Where a turn that takes a message with target `t` runs, after `prev`: what it names, the rest as `prev` (the thread
 * goes on where the last switch took it). A new model with no effort named leaves the effort to the hub (unknown here).
 */
export function applied(prev: Target, t: ExecutionTarget | null): Target {
  if (!t) return prev;
  const model = t.model ?? prev.model;
  const modelMoved = t.model !== undefined && !sameWord(t.model, prev.model);
  const effort = t.effort !== undefined ? t.effort || null : modelMoved ? null : prev.effort;
  // A speed goes with the model it was picked for: a new model with none named runs at Standard (as far as seen here).
  // The same model in another harness keeps it only where that harness can send it (the hub's `kept_speed`).
  const harnessMoved = t.harness !== undefined && !sameHarness(t.harness, prev.harness);
  const kept = modelMoved ? null : harnessMoved ? harnessApplies(t.harness, prev.speed) : pickedSpeed(prev.speed);
  const speed = t.speed !== undefined ? pickedSpeed(t.speed) : kept;
  const out: Target = { harness: t.harness ?? prev.harness, model, effort };
  if (speed) out.speed = speed;
  // As the hub's: a source goes with the model and harness it was picked for.
  if (prev.source && !modelMoved && sameHarness(out.harness, prev.harness)) out.source = prev.source;
  return out;
}

/**
 * For each queued message (in the order it runs), the target the line switches to at it, or null where it runs where
 * the message before it (the running turn, for the first) does.
 */
export function queueSwitches(start: Target, items: readonly Row[]): (Target | null)[] {
  let at = start;
  return items.map((m) => {
    const next = applied(at, targetOf(m));
    const moved = !sameTarget(next, at);
    at = next;
    return moved ? next : null;
  });
}

/** Where the last queued message leaves the thread: where a message queued now after them would run unless stamped. */
export function tailTarget(start: Target, items: readonly Row[]): Target {
  return items.reduce((at, m) => applied(at, targetOf(m)), start);
}

/** The wire form of `t`: each half it knows. */
export function wireTarget(t: Target): ExecutionTarget {
  const speed = pickedSpeed(t.speed);
  return { ...(t.harness ? { harness: t.harness } : {}), ...(t.model ? { model: t.model } : {}), ...(t.effort ? { effort: t.effort } : {}), ...(speed ? { speed } : {}) };
}

/**
 * What a message sent now is stamped with: the target staged in the composer, said whenever it differs from the running
 * turn's or from where the queue before it leaves the thread, so a line of messages for another harness stays explicit
 * whatever is moved around it. Nothing staged, or staged where both already run: none.
 */
export function stampOf(staged: Target | null, running: Target, tail: Target): ExecutionTarget | null {
  if (!staged) return null;
  if (sameTarget(staged, running) && sameTarget(staged, tail)) return null;
  const out = wireTarget(staged);
  // A pick of no effort where the line before it has one: said as none (`""` clears), never left to inherit it.
  if (!staged.effort && tail.effort) out.effort = "";
  // Standard picked where the line before it runs faster: said as `standard`, the member's own pick, never inherited.
  if (!pickedSpeed(staged.speed) && pickedSpeed(tail.speed)) out.speed = "standard";
  return out.harness || out.model || out.effort !== undefined || out.speed !== undefined ? out : null;
}

/**
 * Whether a pick staged under a running turn names a source a queued message cannot carry (`ExecutionTarget` has none):
 * it takes hold once the turn and its queue are done, and the composer says so.
 */
export const sourceWaits = (staged: Target | null, running: Target): boolean => !!staged?.source && (staged.source !== (running.source || null) || !sameWord(staged.model, running.model) || !sameHarness(staged.harness, running.harness));

/** Whether a message to `staged` may go into the turn running on `running` now (steered): only the same target. */
export function steersInto(staged: Target | null, running: Target): boolean {
  return !staged || sameTarget(staged, running);
}

/** What is pressed: Send (given to the running turn where it can be), or Queue (always a turn of its own). */
export type SendHow = "send" | "queue";

/**
 * Whether a message sent now has something to run on (`canRunOn`), by where it goes. Given to the turn that `running`
 * says runs: it does. Else its own turn runs on what is `staged` for it, or with nothing staged where the queue before it
 * leaves the thread (`tail`). Another model or harness than the thread's is one picked for it, and stands by itself; the
 * same one is judged as the thread's own, by its role and the Assistant's model it may follow (`by`).
 */
export function sendRuns(how: SendHow, o: { running: boolean; staged: Target | null; thread: Target; tail: Target; by: Omit<RunsBy, "own"> }): boolean {
  if (how === "send" && o.running && steersInto(o.staged, o.thread)) return true;
  const to = o.staged ?? o.tail;
  if (sameWord(to.model, o.thread.model) && sameHarness(to.harness, o.thread.harness)) return canRunOn({ ...o.by, own: o.thread });
  return canRunOn({ ...o.by, own: to, assistant: null });
}

/** `128K`, `1M`, `240K`: a token count as the seam says it. */
export function tokens(n: number): string {
  // 999.5K and over round to a thousand K: said as 1M.
  if (n >= 999_500) return `${+(n / 1e6).toFixed(n % 1e6 >= 1e5 && n >= 1e6 ? 1 : 0)}M`;
  if (n >= 1e3) return `${Math.round(n / 1e3)}K`;
  return String(Math.max(0, Math.round(n)));
}

/** A target's model as the composer's own chip names it: in words, never its id (`claude-opus-5-5` is Claude Opus 5.5). */
const modelName = (model: string | null): string => (model ? rowName({ harness: "", model }) : "");

/** `Pi · Opus 5.5 · High`: a target in the app's words, each part it knows. */
export function targetLabel(t: Target, withEffort = true): string {
  const effort = withEffort ? effortWord(t.effort) : "";
  return [t.harness ? harnessLabel(t.harness) : "", modelName(t.model), effort, speedWord(t.speed)].filter(Boolean).join(" · ");
}

/** The words of an effort cleared on the same harness and model: the switch's only change, back to the model's default. */
export const DEFAULT_EFFORT = "Default effort";

/** The words of a speed dropped back to Standard: a switch's only change. */
export const STANDARD_SPEED = "Standard";

/**
 * A switch's speed in words. A new model starts at Standard, which is not said, so any other speed always is, the one
 * before it too. On the same model (in another harness too), only a change: the new speed, or `Standard` where it drops
 * back to it.
 */
function speedSaid(prev: Target, next: Target): string {
  const to = pickedSpeed(next.speed);
  if (!sameWord(prev.model, next.model)) return speedWord(to);
  return to === pickedSpeed(prev.speed) ? "" : to ? speedWord(to) : STANDARD_SPEED;
}

/** Whether `next` only clears `prev`'s effort: the same harness and model, an effort before and none after. */
function effortCleared(prev: Target, next: Target): boolean {
  return sameHarness(prev.harness, next.harness) && sameWord(prev.model, next.model) && !!prev.effort && !next.effort;
}

/** A switch's change of effort in words: the new one, `Default effort` where it is cleared; none where it does not change. */
function effortSaid(prev: Target, next: Target): string {
  if (effortCleared(prev, next)) return DEFAULT_EFFORT;
  return sameWord(prev.effort, next.effort) ? "" : effortWord(next.effort);
}

/**
 * The words of a switch in the queue: `Switches to Pi · Opus 5.5`, the effort said only where it changes (cleared on the
 * same model, `Default effort`) and the speed where it changes or a new model runs at any but Standard (`speedSaid`).
 */
export function switchLabel(prev: Target, next: Target): string {
  return `Switches to ${[targetLabel({ harness: next.harness, model: next.model, effort: null }), effortSaid(prev, next), speedSaid(prev, next)].filter(Boolean).join(" · ")}`;
}

// ---------------------------------------------------------------------------------------------------------------
// The timeline's handoff seam (HandoffSeam.tsx): one line folded, one line opened, each in scannable tokens.

/** The seam's destination, as its folded line says it: the model it went on in (its harness where that changed), or the kind of move. */
export function seamTarget(t: Pick<HandoffTurn, "from" | "to">): string {
  if (t.from.kind === "place" || t.to.kind === "place") return "Place move";
  if (t.from.kind === "account" || t.to.kind === "account") return "Account switch";
  if (t.to.kind !== "model") return "Handoff";
  const to = t.to;
  const from = t.from.kind === "model" ? t.from : null;
  if (from && (!to.harness || sameHarness(from.harness, to.harness))) {
    // The same model: only its effort changed, or was cleared back to the model's own.
    if (sameWord(from.model, to.model)) return [to.model, effortWord(to.effort) || (from.effort ? DEFAULT_EFFORT : "")].filter(Boolean).join(" · ");
    return to.model;
  }
  return [to.harness ? harnessLabel(to.harness) : "", to.model].filter(Boolean).join(" ");
}

/** The seam's mode word: how the conversation was carried, or where the switch stands. Never a count. */
export function seamMode(t: Pick<HandoffTurn, "state" | "mode">): string {
  if (t.state === "running") return "Switching…";
  if (t.state === "failed") return "Failed";
  switch (t.mode) {
    case "compacted":
      return "Condensed";
    case "pruned":
      return "Pruned";
    case "verbatim":
      return "Full context";
    case "resumed_delta":
      return "Resumed";
    case "in_place":
      return "In place";
    case "recovery":
      return "Recovery";
    default:
      return "";
  }
}

/** The seam's folded line: where it went, then how (`Pi DeepSeek v4.1 · Condensed`). */
export function seamLine(t: Pick<HandoffTurn, "from" | "to" | "state" | "mode">): string {
  return [seamTarget(t), seamMode(t)].filter(Boolean).join(" · ");
}

type EndNames = { place?: string; account?: string };

/** One end in words with no middot inside it (`Codex GPT 6.3 Astra`, `Claude Code Opus 5.5 (High)`), so the line's ` · ` alone divides it. */
function endPlain(e: HandoffEndOf, names: EndNames = {}): string {
  if (e.kind === "model") {
    const name = [e.harness ? harnessLabel(e.harness) : "", e.model].filter(Boolean).join(" ");
    return e.effort ? `${name} (${effortWord(e.effort)})` : name;
  }
  if (e.kind === "place") return names.place || "Another place";
  if (e.kind === "account") return names.account || "Another account";
  return "Unknown";
}

/**
 * The opened seam's one line, as tokens in order, only those it knows: where it came from (and went, for a move of place
 * or account), the context carried against the new window, and `Full history kept` where it was condensed or pruned.
 */
export function seamDetail(t: HandoffTurn, names: { from?: EndNames; to?: EndNames } = {}): string[] {
  const move = t.from.kind === "place" || t.to.kind === "place" || t.from.kind === "account" || t.to.kind === "account";
  const out = [move ? `From ${endPlain(t.from, names.from)} → ${endPlain(t.to, names.to)}` : `From ${endPlain(t.from, names.from)}`];
  if (t.carriedTokens !== null || t.targetWindow !== null) out.push([t.carriedTokens !== null ? tokens(t.carriedTokens) : "", t.targetWindow !== null ? tokens(t.targetWindow) : ""].filter(Boolean).join(" / "));
  if (t.mode === "compacted" || t.mode === "pruned") out.push("Full history kept");
  return out;
}

/** Each queued message's place in the line: where the line runs before it, where it runs it, and whether it switches. */
export interface QueueStep {
  id: string;
  prev: Target;
  at: Target;
  switches: boolean;
}

/** The line of queued messages, in the order they run, from where the running turn runs (`start`). */
export function queuePlan(start: Target, items: readonly Row[]): QueueStep[] {
  let prev = start;
  return items.map((m) => {
    const at = applied(prev, targetOf(m));
    const step = { id: typeof m.id === "string" ? m.id : String(m.id ?? ""), prev, at, switches: !sameTarget(at, prev) };
    prev = at;
    return step;
  });
}

/**
 * What a queued message's "Run on" pick moves it to: the picker's target, only for a row the member may still move and
 * only where it does not already run there; else none. Read again as the menu's pick is chosen, so a hub update while
 * the menu was open leaves nothing to move to, never a pick of none that would clear the row's target.
 */
export function runOnPick(pick: Target | null | undefined, at: Target | null | undefined, movable: boolean): Target | null {
  return movable && pick && at && !sameTarget(pick, at) ? pick : null;
}

/** Whether a kept target says what `asked` asked (none for none): an older hub drops a retarget it cannot read. */
export function targetTook(kept: ExecutionTarget | null, asked: ExecutionTarget | null): boolean {
  if (!asked) return !kept;
  if (!kept) return false;
  return sameHarness(kept.harness ?? null, asked.harness ?? null) && sameWord(kept.model ?? null, asked.model ?? null) && sameWord(kept.effort ?? null, asked.effort ?? null) && (asked.speed === undefined || pickedSpeed(kept.speed) === pickedSpeed(asked.speed));
}

/** A switch as its row's chip draws it, in the order the composer's own model chip has: the harness's mark, what changes, the speed. */
export interface SwitchChip {
  /** The harness the message runs on, whose mark leads the chip; none where it is not known. */
  harness: string | null;
  /** What changes but the speed, in words; empty where only the speed does. */
  name: string;
  /** The speed, where it is said (`speedSaid`): never cut, since silence reads as Standard. */
  speed: string;
  /** The bolts the speed is drawn with: none for Standard. */
  bolts: 0 | 1 | 2;
}

/**
 * A switch as a chip says it: only what changes, the whole of it in the chip's label and title (`switchLabel`). The mark
 * names the harness, as it does on the composer's chip, so a new model is said alone (`Claude Opus 5.5` beside Claude
 * Code's mark); the harness is said in words where the model stays, being then the change itself (`OpenCode`).
 */
export function switchChip(prev: Target, next: Target): SwitchChip {
  const twin = sameWord(prev.model, next.model);
  const harness = twin && next.harness && !sameHarness(prev.harness, next.harness) ? harnessLabel(next.harness) : "";
  const speed = speedSaid(prev, next);
  const name = [harness, twin ? "" : modelName(next.model), effortSaid(prev, next)].filter(Boolean).join(" · ");
  return { harness: next.harness, name: name || (speed ? "" : targetLabel(next)), speed, bolts: speed ? speedBolts(next.speed) : 0 };
}
