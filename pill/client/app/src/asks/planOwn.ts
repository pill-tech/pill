// What goes before a part answered by its own controls (`ownParts.ts`) when its button is pressed on the ask's page: the
// answers it waits on, and, where it would close the ask, whatever else the member put on the page. Worked out here from
// the ask and the page as they stand, with no page of its own, so every shape of ask can be tried (`asks-plan-own`).

import { activePartIds, closesWith, neededFor, prerequisitePartIds } from "./when";
import type { PartRow, Value } from "./when";

type Part = PartRow & { required?: unknown };

/** The page as it stands: the parts it shows, and how each question on it reads. */
export interface PlanPage<P extends Part, Q extends { part: P; value: Value | null }> {
  /** The parts shown now, by what is picked as well as by what is answered. */
  asked: ReadonlySet<string>;
  /** What a part not answered yet reads as on the page: what decides which parts it shows. */
  staged: (pid: string) => Value | null;
  qOf: (part: P) => Q;
  /** Whether another part's button may send it, as it stands. */
  sendable: (q: Q) => boolean;
  /** Whether the member put something of their own in it. */
  touched: (q: Q) => boolean;
  /** Whether a part is answered by its own controls. */
  own: (part: P) => boolean;
}

/** The answers to send first, in order (none: the part goes at once); or the question that holds them all back. */
export type OwnPlan<Q> = { go: Q[] } | { stuck: Q | null };

/** What a part given a value that is never read (a secret, a private value) reads as once it is answered. */
export const GIVEN: Value = { kind: "given" };

const idOf = (p: { id?: unknown }): string => (typeof p.id === "string" ? p.id : "");

/** The open parts `pid` waits on, as they stand on the page. */
export function waitsOn<P extends Part, Q extends { part: P; value: Value | null }>(parts: P[], pid: string, page: PlanPage<P, Q>): Q[] {
  return prerequisitePartIds(parts, pid).flatMap((id) => {
    const p = page.asked.has(id) ? parts.find((x) => idOf(x) === id) : undefined;
    return p ? [page.qOf(p)] : [];
  });
}

/**
 * Whether the member put something in a question that `pid`, answered now with `value`, would leave behind on an ask
 * said to stay open: all but what goes before it, which is what it still waits on (`planBefore`), and nothing once the
 * hub asks it, or where it goes `alone` (the card's, on an ask that stays open). Then a copy a moment behind the hub is
 * not enough to say that the ask does stay open (`partsHeard`). Never where the plan holds `pid` back: nothing goes.
 */
export function leavesBehind<P extends Part, Q extends { part: P; value: Value | null }>(parts: P[], pid: string, page: PlanPage<P, Q>, value: Value = GIVEN, alone = false): boolean {
  const plan: OwnPlan<Q> = alone || activePartIds(parts).has(pid) ? { go: [] } : planBefore(parts, pid, page, value);
  if ("stuck" in plan) return false;
  const goes = new Set(plan.go.map((q) => idOf(q.part)));
  return parts.some((p) => page.asked.has(idOf(p)) && !p.answer && !page.own(p) && !goes.has(idOf(p)) && page.touched(page.qOf(p)));
}

type Sent = { id: string; value: Value };

/**
 * One answer, as the hub takes it: only to a part it asks then, and one on a branch it closes is cleared
 * (`clear_unasked`). The parts after it; or the part whose answer is lost: its own, refused, or one of `kept`, cleared.
 */
function take(rows: Part[], { id, value }: Sent, kept: ReadonlySet<string>): { rows: Part[] } | { lost: string } {
  if (!activePartIds(rows).has(id)) return { lost: id };
  const now = rows.map((p) => (idOf(p) === id ? { ...p, answer: { value } } : p));
  const on = activePartIds(now);
  const lost = now.find((p) => p.answer && !on.has(idOf(p)) && kept.has(idOf(p)));
  if (lost) return { lost: idOf(lost) };
  return { rows: now.map((p) => (p.answer && !on.has(idOf(p)) ? { ...p, answer: null } : p)) };
}

/** What no answer may be lost from: those given already that the page shows, and those going. */
const keptOf = (parts: Part[], go: readonly Sent[], asked: ReadonlySet<string>) => new Set([...parts.filter((p) => p.answer && asked.has(idOf(p))).map(idOf), ...go.map((a) => a.id)]);

/** `go` sent in turn, then `press`: the first answer lost and the one that lost it; null when all hold. */
function lossOf(parts: Part[], go: readonly Sent[], press: Sent, asked: ReadonlySet<string>, stays: ReadonlySet<string>): { lost: string; by: string } | null {
  const kept = keptOf(parts, go, asked);
  let rows = parts;
  for (const a of [...go, press]) {
    // The press may close a question the page would close with it: that is no loss.
    const t = take(rows, a, a === press ? new Set([...kept].filter((id) => stays.has(id))) : kept);
    if ("lost" in t) return { lost: t.lost, by: a.id };
    rows = t.rows;
  }
  return null;
}

/**
 * Sends `go` one at a time, then `pid` with `value`. The first part whose answer would be refused or cleared, of those
 * sent and those answered already that the page shows; `pid` itself when it would not be asked after them; null when all
 * hold. `stays`: the parts the page still asks once `pid` is answered (left out, all of `asked`).
 */
export function lostIn(parts: Part[], go: readonly Sent[], pid: string, asked: ReadonlySet<string>, value: Value = GIVEN, stays: ReadonlySet<string> = asked): string | null {
  return lossOf(parts, go, { id: pid, value }, asked, stays)?.lost ?? null;
}

/** The most states tried for an order: every one of nine answers', and an end to it on an ask with more. */
const TRIES = 512;

/** `go`, then `press` if any, in an order that loses none of it, the nearest to the one given; null when there is none. */
function keepingOrder<S extends Sent>(parts: Part[], go: readonly S[], press: Sent | null, asked: ReadonlySet<string>, stays: ReadonlySet<string>): S[] | null {
  const kept = keptOf(parts, go, asked);
  // Where the same answers stand, what is left goes the same way, whatever order they came in: tried once.
  const tried = new Set<string>();
  const walk = (rows: Part[], left: readonly S[]): S[] | null => {
    if (!left.length) return press && lossOf(rows, [], press, asked, stays) ? null : [];
    const at = JSON.stringify([left.map((a) => a.id), rows.filter((p) => p.answer).map(idOf)]);
    if (tried.has(at) || tried.size >= TRIES) return null;
    tried.add(at);
    for (const a of left) {
      const t = take(rows, a, kept);
      const rest = "rows" in t ? walk(t.rows, left.filter((x) => x !== a)) : null;
      if (rest) return [a, ...rest];
    }
    return null;
  };
  return walk(parts, go);
}

/**
 * `answers` to one ask in the order to send them one at a time, for an ask the hub takes only part by part: the nearest to
 * the one given in which it takes every one and clears none of them, nor one given before that is still asked after them
 * all. As given when no order does: the hub then says which it does not take.
 */
export function inKeptOrder<A extends { part: string; value: unknown }>(parts: Part[], answers: readonly A[]): A[] {
  const go = answers.map((a) => ({ id: a.part, value: a.value as Value, a }));
  const sent = new Map(go.map((s) => [s.id, s.value]));
  const after = activePartIds(parts, (id) => sent.get(id) ?? null);
  const order = keepingOrder(parts, go, null, after, after) ?? keepingOrder(parts, go, null, new Set(), after) ?? go;
  return order.map((s) => s.a);
}

/**
 * What goes before `pid` is answered with `value`, in order; or the question that holds it back. The answers it waits on
 * (none once the hub asks it); and, where they and it would close the ask, whatever else the member put on the page, with
 * what that waits on, since a closed ask takes none of it later: never a question `value` itself closes. Those the hub
 * asks already go first, while the ask is open, unless another order is what keeps them all. Nothing goes unless all of
 * it would be taken and kept.
 */
export function planBefore<P extends Part, Q extends { part: P; value: Value | null }>(parts: P[], pid: string, page: PlanPage<P, Q>, value: Value = GIVEN): OwnPlan<Q> {
  const { qOf, sendable, touched, own } = page;
  const id = (q: Q) => idOf(q.part);
  const values = (qs: Q[]) => qs.map((q) => ({ id: id(q), value: q.value! }));
  const hub = activePartIds(parts);
  const press = { id: pid, value };
  /** The parts the page asks once `pid` is answered, everything else on it as it stands. */
  const after = activePartIds(parts, (x) => (x === pid ? value : page.staged(x)));

  /** The plan, in an order that keeps every answer in it; else the question whose answer would be lost. */
  const checked = (go: Q[]): OwnPlan<Q> => {
    const order = keepingOrder(parts, values(go), press, page.asked, after);
    if (order) return { go: order.map((a) => go.find((q) => id(q) === a.id)!) };
    const loss = lossOf(parts, values(go), press, page.asked, after);
    const going = (x: string | undefined) => go.find((q) => id(q) === x);
    // Not one of those going (the part pressed, or one answered already): what it rests on that is only picked here, else
    // the one going that would clear it.
    return { stuck: going(loss?.lost) ?? waitsOn(parts, loss?.lost ?? pid, page).find((q) => !!q.value && !going(id(q))) ?? going(loss?.by) ?? null };
  };

  let first: Q[] = [];
  if (!hub.has(pid)) {
    const before = waitsOn(parts, pid, page);
    const ready = before.filter(sendable);
    const need = neededFor(parts, pid, values(ready));
    if (!need) return { stuck: before.find((q) => !ready.includes(q)) ?? null };
    first = ready.filter((q) => need.includes(id(q)));
  }
  const given = new Map<string, Value>([...first.map((q) => [id(q), q.value!] as const), [pid, value]]);
  if (!closesWith(parts, given)) return checked(first);

  const put = parts
    .filter((p) => page.asked.has(idOf(p)) && !p.answer && !own(p) && !given.has(idOf(p)))
    .map(qOf)
    .filter(touched);
  // A question `value` closes is no longer the member's to answer: it neither goes nor holds the part back. One only the
  // page would close, by a pick that does not go, is still asked on the hub, and stays in.
  const sent = new Map([...given, ...put.filter(sendable).map((q) => [id(q), q.value!] as const)]);
  const hubAfter = activePartIds(parts, (x) => sent.get(x) ?? null);
  const rest = put.filter((q) => after.has(id(q)) || hubAfter.has(id(q)));
  const stuck = rest.find((q) => !sendable(q));
  if (stuck) return { stuck };
  // What each of those waits on itself, whoever answered it: a question left as recommended brings a follow-up in on the
  // page, and the hub takes the follow-up only once it has that answer too.
  const waits = new Map<string, Q[]>();
  for (const q of rest) {
    if (hub.has(id(q))) continue;
    const on = waitsOn(parts, id(q), page);
    const can = on.filter(sendable);
    const ids = neededFor(parts, id(q), values(can));
    if (!ids) return { stuck: on.find((x) => !can.includes(x)) ?? null };
    waits.set(id(q), can.filter((x) => ids.includes(id(x))));
  }
  const more = [...rest];
  for (const q of [...waits.values()].flat()) if (!given.has(id(q)) && !more.some((x) => id(x) === id(q))) more.push(q);
  const now = more.filter((q) => hub.has(id(q)));
  // The others each after what it waits on (`waitsOn` lists that first to last).
  const later: Q[] = [];
  const add = (q: Q) => {
    if (![...now, ...first, ...later].some((x) => id(x) === id(q))) later.push(q);
  };
  for (const q of rest) {
    waits.get(id(q))?.forEach(add);
    add(q);
  }
  return checked([...now, ...first, ...later]);
}
