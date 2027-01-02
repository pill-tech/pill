// A row's tick sends what its row prints (`rowAnswer.ts`). Every planned answer goes in one `ask.answer_many`, all
// taken or none (the record decides the ask by its final state, so a part answered first never acts alone); only once
// that is taken does a draft go out, as it reads now. The member's comment and notes on what the ask brings go with
// each part's answer, as the ask's own button would send them (`joinNotes`). An ask the record answers only part by
// part (one that goes outside or deletes: never in a batch) is answered that way, each part as its button would.
// Refused, each part says why where it is answered, and the ask opens for the member to finish. A part rewritten since
// the member read it, and not looked at since, sends nothing at all: the row's plan was made from words they have not
// read (a tick drawn a moment before the rewrite reached it, a key pressed on a folded row), so the ask opens with the
// rewrite said on it instead (`held.ts`).

import type { Row } from "@pill/sync";
import { send, the } from "../sync";
import { answered, joinNotes } from "./answerSend";
import { noteGoing } from "./noteWords";
import { outsideOrDeleting } from "./quick";
import { sendDraft } from "./Draft";
import { expectRev } from "./expect";
import { confirms, flushEdits } from "./askEditSend";
import { heldNow, hold, refusedAsRewritten, release, rowRewrites, unseenSince } from "./held";
import { clearAskNotes } from "./askNotes";
import { isRewrittenRefusal, refusalWords, stoppedPart } from "./refusalWords";
import { stopAt, stopSeen } from "./stopped";
import { withOnce } from "./ShownOnce";
import { answering } from "./askRow";
import type { Planned } from "./rowAnswer";
import { inKeptOrder } from "./planOwn";
import { hapticNotify } from "../platform/haptics";
import { leave, stay } from "./leaving";
import { sentByHand } from "./byHand";
import { otherAnswer } from "./setupPush";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

type Taken = { ask: string; part: string };

/** A `secret` part (`SecretPart.tsx`): never drawn ahead of the hub (`predict.ts`), so never sent at once. */
const isSecretPart = (p: Row): boolean => str(((p.spec ?? {}) as Row).kind) === "secret";

/**
 * The ask as this copy has it now, when a part the plan answers was rewritten since the member read it and not looked
 * at since (said changed, or rewritten while drawn nowhere: `unseenSince`); else null. Read untracked, as last written.
 */
export function unseenRewriteOf(ask: string, list: Planned[]): Row | null {
  let row: Row | null | undefined;
  try {
    row = the().row("ask", ask);
  } catch {
    return null; // Before the engine has started: nothing to weigh the plan against.
  }
  if (!row) return null;
  const parts = (row.parts as Row[] | undefined) ?? [];
  for (const p of list) {
    const part = str(p.part.id);
    const now = parts.find((x) => str(x.id) === part);
    if (heldNow(ask, part).changed || unseenSince(ask, part, Number(now?.updated_rev ?? 0)) !== undefined) return row;
  }
  return null;
}

/** The ask's parts as this copy has them now, read untracked; none when it does not hold the ask. */
function partsOf(ask: string): Row[] {
  try {
    return (the().row("ask", ask)?.parts as Row[] | undefined) ?? [];
  } catch {
    return [];
  }
}

// ---- At once -----------------------------------------------------------------------------------------------------
//
// An answer the copy can draw ahead of the hub (`predict.ts` draws `ask.answer` and `ask.answer_many`) goes out in the
// same call that asked for it, and the screen moves on at once: the toast with Undo, the next ask. What the part held
// (its words, picks, comment, notes) is let go only once the hub took it, so a refusal finds it all still there: the
// copy brings the ask back (the hub's answer drops what it drew), why is said on each part, and the toast says so.
// What cannot go at once waits as before: a secret (never drawn ahead), a draft's yes (it sends outside first), a
// proposal the member edited (its edit goes first and may be refused), a comment's file still going up.

/** One part's answer, as a screen planned it: the value the part is answered with. */
export type PlannedAnswer = { part: string; value: Record<string, unknown> };

/**
 * How an answer sent at once ended: every part taken (`ok`), the parts taken, and why not when one was refused.
 * `undone`: Undo was pressed while it was on its way, and what had not gone yet was not sent (`markUndone`).
 */
export type Settled = { ok: boolean; taken: Taken[]; why: string; undone?: boolean };

/**
 * The answers sent at once, by the toast's own entry for each part (`Taken`), kept as long as that entry is: an Undo
 * pressed while one was on its way is answered after it (the hub answers in the order sent), and reads how that very
 * answer ended. Keyed by the entry, never by the ask: another answer to the same ask (its follow-up, an answer given
 * again) has entries of its own, so a take-back the hub refuses for it is said as refused.
 */
const inFlight = new WeakMap<Taken, Promise<Settled>>();

/** How the answer behind this toast entry ended, when it was sent at once; none for one the screen waited for. */
export function answerInFlight(entry: Taken): Promise<Settled> | undefined {
  return inFlight.get(entry);
}

/** Keeps `settle` as the answer behind each of `entries` (the toast's own): what Undo reads (`answerInFlight`). */
export function trackAnswer(entries: readonly Taken[], settle: Promise<Settled>): Promise<Settled> {
  for (const e of entries) inFlight.set(e, settle);
  return settle;
}

/**
 * One answer sent at once, from the press to its end. Undo cancels it for good (`undone`): whatever of it had not gone by
 * then never goes, however soon the ask is answered again. `over`: a newer answer to the same ask has begun since, and
 * what becomes of the ask is that one's to say.
 */
export interface AtOnce {
  undone: boolean;
  over: boolean;
}

/** Every answer sent at once and not ended, by its ask: one Undo cancelled may still be ending as the next begins. */
const live = new Map<string, Set<AtOnce>>();

function begin(ask: string): AtOnce {
  const mine: AtOnce = { undone: false, over: false };
  const all = live.get(ask) ?? new Set();
  for (const before of all) before.over = true;
  live.set(ask, all.add(mine));
  return mine;
}

function end(ask: string, one: AtOnce): void {
  const all = live.get(ask);
  if (all?.delete(one) && !all.size) live.delete(ask);
}

/**
 * Undo was pressed for `ask`: an answer to it still on its way sends nothing more (one waiting on its pinned files never
 * goes, and an ask the record answers only part by part stops before its next part), so a take-back never meets an answer
 * that was sent after it.
 */
export function markUndone(ask: string): void {
  for (const one of live.get(ask) ?? []) one.undone = true;
  // The ask is the member's to answer again at once: a press on it never waits on the answer Undo took back.
  atOnce.delete(ask);
  // One still waiting to be sent never will be: the ask waits again now.
  stay(ask);
}

/**
 * The asks an answer was sent to at once and the hub has not answered yet, each with its send's own token: a second
 * press in the moment before the copy draws the first sends nothing (the screen's own `busy` is never set on that path).
 * Undo lets the ask go at once (`markUndone`), and an earlier send ending after a newer one began never lets go of the
 * newer's (`endAtOnce`).
 */
const atOnce = new Map<string, AtOnce>();

/** Begins an answer sent at once to `ask`: its token, or null while one sent before is still on its way. */
export function beginAtOnce(ask: string): AtOnce | null {
  if (atOnce.has(ask)) return null;
  const token = begin(ask);
  atOnce.set(ask, token);
  return token;
}

/** The answer sent at once with `token` has ended: `ask` takes a press again, unless a newer send holds it now. */
export function endAtOnce(ask: string, token: AtOnce): void {
  end(ask, token);
  if (atOnce.get(ask) === token) atOnce.delete(ask);
}

/** Whether an answer sent at once to `ask` is still on its way (`beginAtOnce`). */
export function atOnceNow(ask: string): boolean {
  return atOnce.has(ask);
}

/** `ask` waits in no list while the answer sent at once to it is on its way (`leaving.ts`), if one is. */
export function leaveAtOnce(ask: string): void {
  const token = atOnce.get(ask);
  if (token) leave(ask, token);
}

/** An ask the record answers only part by part, never in a batch (`quick.ts`): its batch is never sent at once. */
function answeredPartByPart(ask: string): boolean {
  let row: Row | null | undefined;
  try {
    row = the().row("ask", ask);
  } catch {
    return true; // Not read: not taken for one that can go at once.
  }
  return !row || outsideOrDeleting(row);
}

/**
 * Whether a batch of answers to `ask` can go at once (`answerManyNow`): never for an ask the record answers only part by
 * part (one that goes outside, is irreversible or deletes). Its parts would go one by one only after the batch's answer,
 * so an Undo shown at once could reach the hub before them and be refused, the ask then answered anyway: it waits for
 * the hub, as before, and its toast comes once its answers are taken.
 */
export function batchGoesAtOnce(ask: string): boolean {
  return !answeredPartByPart(ask);
}

/**
 * Whether these answers can go at once: none is a secret's or a draft's yes, no part holds a proposal edit its yes
 * would send first, and no comment's file is still going up. Read untracked, as last written.
 */
export function goesAtOnce(ask: string, answers: readonly { part: Row; value: Record<string, unknown> | null | undefined; draftYes?: boolean }[]): boolean {
  if (!answers.length) return false;
  for (const a of answers) {
    if (a.draftYes || isSecretPart(a.part)) return false;
    const h = heldNow(ask, str(a.part.id));
    if (noteGoing(h)) return false;
    if (h.edit && confirms(a.value as { kind?: unknown })) return false;
  }
  return true;
}

/**
 * Sends `answers` for `ask` in one `ask.answer_many` now, in this call (the copy draws them at once), and returns what
 * the toast can take back (`taken`, every part sent) with how it ends (`settle`). Taken, each part lets go of what it
 * held; answered only part by part (`left_asks`), each goes as its own button sends it, stopping at the first refused;
 * refused, why is said on each part and what it held stays. Call it only when `goesAtOnce` says so. `by`: the send this is
 * (`beginAtOnce`); none: one of its own.
 */
export function answerManyNow(ask: string, answers: readonly PlannedAnswer[], opts?: { quiet?: boolean; by?: AtOnce }): { taken: Taken[]; settle: Promise<Settled> } {
  const sent = answers.map((p) => {
    // The comment's files and references go with each answer (`note_files`, `note_refs`), as its own button sends them.
    const { value, note, ...carried } = joinNotes(ask, p.part, p.value);
    return { ask, part: p.part, value, ...(note ? { note } : {}), ...carried, ...expectRev(ask, p.part) };
  });
  const taken = sent.map((a) => ({ ask, part: a.part }));
  // As the ask stands before the copy draws these on it.
  const oneByOne = inKeptOrder(partsOf(ask), answers);
  const by = opts?.by ?? begin(ask);
  /** One of its own ends here; the screen's, where the screen says so (`endAtOnce`). */
  const over = <T,>(settle: Promise<T>): Promise<T> => (opts?.by ? settle : settle.finally(() => end(ask, by)));
  stopSeen(ask);
  const refuse = (why: string, rewritten: boolean, got: Taken[] = [], stopped: string | null = null): Settled => {
    // One change stopped the rest: why is that one's alone.
    if (stopped && sent.some((a) => a.part === stopped)) {
      stopAt(ask, stopped);
      return { ok: false, taken: got, why };
    }
    for (const a of sent) {
      if (got.some((t) => t.part === a.part)) continue;
      if (rewritten) refusedAsRewritten(ask, a.part, why);
      else hold(ask, a.part, { why });
    }
    return { ok: false, taken: got, why };
  };
  let out: ReturnType<typeof send>;
  try {
    out = withOnce(answering([ask], send("ask.answer_many", { answers: sent, through: "web" })));
  } catch (e) {
    return { taken, settle: trackAnswer(taken, over(felt(Promise.resolve(refuse(refusalWords(e instanceof Error ? e.message : "connection"), false))))) };
  }
  // Sent: felt now, on the tap, as the copy draws it answered, never once the hub answers (`felt` warns if refused).
  // `quiet`: felt already, on the press it waited behind (`answerBehind`).
  if (!opts?.quiet) hapticNotify("success");
  const settle = out.answer.then(
    async (res): Promise<Settled> => {
      if (!res.ok) return refuse(refusalWords(res.reason), isRewrittenRefusal(res.reason), [], stoppedPart(res.rejected));
      const left = Array.isArray((res.output as Row | undefined)?.left_asks) && ((res.output as Row).left_asks as unknown[]).map(str).includes(ask);
      if (!left) {
        for (const a of sent) {
          release(ask, a.part);
          clearAskNotes(ask, a.part);
        }
        return { ok: true, taken, why: "" };
      }
      // Answered only part by part: each as its own button sends it, in an order that clears none of them
      // (`inKeptOrder`), stopping at the first not taken, and before any part at all once Undo was pressed meanwhile
      // (`markUndone`).
      const got: Taken[] = [];
      for (const p of oneByOne) {
        if (by.undone) return { ok: false, taken: got, why: "", undone: true };
        const why = await answered(ask, p.part, p.value, undefined, QUIET);
        if (why) return { ok: false, taken: got, why };
        got.push({ ask, part: p.part });
      }
      return { ok: true, taken: got, why: "" };
    },
    (e: unknown) => refuse(refusalWords(e instanceof Error ? e.message : "connection"), false),
  );
  return { taken, settle: trackAnswer(taken, over(felt(settle))) };
}

/**
 * What goes ahead of an answer: why it stops it, in plain words; null: the answer may go. `aborted`: Undo has taken the
 * answer back meanwhile, asked after every wait: nothing more is sent for it.
 */
export type Ahead = (aborted: () => boolean) => Promise<string | null>;

/**
 * An answer given now and sent once what goes ahead of it has gone (`ahead`: a pinned file checked against the hub, and
 * what the member wrote on one not drawn yet, `AskPin.tsx`): the screen moves on in the press that gave it, and the ask
 * waits in no list meanwhile (`leaving.ts`). The hub hears them in the order they would go one by one: `ahead` whole, then
 * the answer (`send`). Stopped, nothing is sent, and why is said on each part, as a refusal is; Undo pressed meanwhile
 * sends nothing either, and nothing `ahead` had not sent yet, even once the ask is answered again: `by` is this send's own
 * (`beginAtOnce`). Felt once, on the tap, and again only if it did not go.
 */
export function answerBehind(ask: string, by: AtOnce, taken: readonly Taken[], ahead: Ahead, send: () => Promise<Settled>): Promise<Settled> {
  leave(ask, by);
  otherAnswer(ask);
  hapticNotify("success");
  const settle = (async (): Promise<Settled> => {
    try {
      const why = await ahead(() => by.undone).catch((e: unknown) => refusalWords(e instanceof Error ? e.message : "connection"));
      if (by.undone) return { ok: false, taken: [], why: "", undone: true };
      if (why) {
        for (const t of taken) hold(ask, t.part, { why });
        hapticNotify("warning");
        return { ok: false, taken: [], why };
      }
      return await send();
    } finally {
      // Sent and taken, the copy has let the ask go by now; else it waits again.
      stay(ask, by);
    }
  })();
  // It leaves by the member's hand from the press on, not from the moment it is sent (`cleared.ts`).
  sentByHand("ask.answer", { ask }, settle);
  return settle;
}

/** A part answered on its own inside a batch: the batch is felt once, as a whole (`felt`, `sendRow`). */
const QUIET = { quiet: true } as const;

/**
 * An answer sent at once, felt again as it ends only if refused (`warning`): its `success` was felt on the tap that sent
 * it (`answerManyNow`), never twice; nothing for one taken back with Undo.
 */
function felt(settle: Promise<Settled>): Promise<Settled> {
  return settle.then((s) => {
    if (!s.ok && !s.undone) hapticNotify("warning");
    return s;
  });
}

/**
 * Sends a row's plan; resolves to the parts taken and whether every one was. Felt once under the finger: `success` as
 * the first of its answers goes out (in the call that sends it, never after the hub's round trip), and a `warning` as it
 * ends if one was refused or rewritten unseen.
 */
export async function sendRow(ask: string, list: Planned[]): Promise<{ ok: boolean; taken: Taken[] }> {
  let feltYes = false;
  const yes = (): void => {
    if (feltYes) return;
    feltYes = true;
    hapticNotify("success");
  };
  let out: { ok: boolean; taken: Taken[] };
  try {
    out = await sendRowPlan(ask, list, yes);
  } catch (e) {
    // Rejected on its way (an edit's send, an answer's or a draft's throwing): felt as one refused, as AskCard's is.
    hapticNotify("warning");
    throw e;
  }
  if (!out.ok) hapticNotify("warning");
  else yes(); // Taken with nothing sent along the way (an empty plan): still felt, once.
  return out;
}

/** `yes`: called as each answer goes out, in the call that sends it (`sendRow` feels the first). */
async function sendRowPlan(ask: string, list: Planned[], yes: () => void): Promise<{ ok: boolean; taken: Taken[] }> {
  const taken: Taken[] = [];
  // Rewritten under the plan and not looked at: nothing goes out. The rewrite is marked as the row's own draw would
  // (`rowRewrites`), so the ask opens with it said where the part is answered.
  const stale = unseenRewriteOf(ask, list);
  if (stale) {
    rowRewrites(stale);
    return { ok: false, taken };
  }
  const answers = list.filter((p) => p.step.how === "answer");
  if (answers.length) {
    const sent = answers.map((p) => {
      const part = str(p.part.id);
      // The comment's files and references go with each answer (`note_files`, `note_refs`), as its own button sends them.
      const { value, note, ...carried } = joinNotes(ask, part, (p.step as { value: Row }).value as Record<string, unknown>);
      return { ask, part, value, ...(note ? { note } : {}), ...carried, ...expectRev(ask, part) };
    });
    let why = "";
    let rewritten = false;
    let stopped: string | null = null;
    let left = false;
    // As the ask stands before the copy draws these on it.
    const oneByOne = inKeptOrder(
      partsOf(ask),
      answers.map((p) => ({ part: str(p.part.id), value: (p.step as { value: Row }).value as Record<string, unknown> })),
    );
    stopSeen(ask);
    // A proposal the member edited on the open ask goes as they left it: its edit first, then the batch.
    const edited = await flushEdits(ask, sent.filter((a) => confirms(a.value as { kind?: unknown })).map((a) => a.part));
    if (edited) return { ok: false, taken };
    try {
      const going = withOnce(answering([ask], send("ask.answer_many", { answers: sent, through: "web" }))).answer;
      yes();
      const res = await going;
      if (!res.ok) {
        why = refusalWords(res.reason);
        rewritten = isRewrittenRefusal(res.reason);
        stopped = stoppedPart(res.rejected);
      } else {
        const out = (res.output ?? {}) as Row;
        left = Array.isArray(out.left_asks) && (out.left_asks as unknown[]).map(str).includes(ask);
      }
    } catch (e) {
      why = refusalWords(e instanceof Error ? e.message : "connection");
    }
    if (why && stopped && sent.some((a) => a.part === stopped)) {
      stopAt(ask, stopped);
      return { ok: false, taken };
    }
    if (why) {
      // Said on each part, where the ask is answered once it opens.
      for (const a of sent) {
        if (rewritten) refusedAsRewritten(ask, a.part, why);
        else hold(ask, a.part, { why });
      }
      return { ok: false, taken };
    }
    if (left) {
      // Answered only part by part: each as its own button sends it, in an order that clears none of them
      // (`inKeptOrder`), stopping at the first not taken.
      for (const p of oneByOne) {
        const refused = await answered(ask, p.part, p.value, undefined, QUIET);
        if (refused) return { ok: false, taken };
        taken.push({ ask, part: p.part });
      }
    } else {
      for (const a of sent) {
        release(ask, a.part);
        clearAskNotes(ask, a.part);
        taken.push({ ask, part: a.part });
      }
    }
  }
  // A draft goes out only once every other answer was taken: a refused batch never leaves one sent.
  for (const p of list.filter((x) => x.step.how === "draft")) {
    if (!(await sendDraft(ask, p.part, { quiet: true, sent: yes }))) return { ok: false, taken };
    taken.push({ ask, part: str(p.part.id) });
  }
  return { ok: true, taken };
}

/**
 * A row's plan sent at once (`answerManyNow`), when it can be: nothing rewritten under it unseen, no draft in it, an ask
 * the record answers in a batch (`batchGoesAtOnce`), and nothing that must go first (`goesAtOnce`). Null when it cannot:
 * `sendRow` sends it, and the screen waits.
 */
export function sendRowNow(ask: string, list: Planned[]): { taken: Taken[]; settle: Promise<Settled> } | null {
  if (!list.length || list.some((p) => p.step.how !== "answer")) return null;
  if (unseenRewriteOf(ask, list)) return null;
  if (!batchGoesAtOnce(ask)) return null;
  const answers = list.map((p) => ({ part: p.part, value: (p.step as { value: Row }).value as Record<string, unknown> }));
  if (!goesAtOnce(ask, answers)) return null;
  return answerManyNow(
    ask,
    answers.map((a) => ({ part: str(a.part.id), value: a.value })),
  );
}
