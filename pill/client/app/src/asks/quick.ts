// A row's check in Needs you: every open part of an ask answered in one tap, or no check at all.

import type { Row } from "@pill/sync";
import { activePartIds } from "./when";
import { isLinkSpendPart } from "./spendApproval";
import { isCardApprovalPart } from "./cardApproval";
import { primaryLabel } from "./native";
import { isLockedSpendPart } from "./vaultLocked";
import { initialOf, modelAnswer, modelAnswerWords, setupTicks } from "./askEdits";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/**
 * An option's label without the "(Recommended)" an agent typed onto the option it also marked recommended: the tag
 * says it once.
 */
export function optionLabel(label: string, recommended: boolean): string {
  const l = label.trim();
  if (!recommended) return l;
  const cut = l.replace(/\s*[([]\s*recommended\s*[)\]]\s*$/i, "").replace(/\s*[-–—:]\s*recommended\s*$/i, "").trim();
  return cut || l;
}

/** The parts a yes answers: the A key and a row's check approve them. */
export const APPROVABLE = ["approve", "sign_off", "draft", "change", "spend"];

/**
 * The parts read and answered on their own ask, never in passing (NI-P3): an outward draft (it goes outside as
 * edited), a pre-flight approval (a signature, a payment, a deploy), and a secret lease (the vault unlocked on this
 * device first) or a vault item unlocked with the Vault password (VP-2). No row's tick, no sweep, no Take all, no A key ever answers one, nor does a recommendation stand for it.
 */
export const REVIEW_FIRST: readonly string[] = ["outward_draft", "preflight_approval", "secret_lease", "vault_unlock"];

/**
 * Whether a part is one of those, a purchase whose yes is the Vault password (`vaultLocked.ts`), or a share's approval: a
 * public link's terms, and its password, are read on its ask.
 */
export const reviewFirst = (p: Row): boolean => REVIEW_FIRST.includes(str((p.spec as Row | undefined)?.kind)) || isLockedSpendPart(p) || isCardApprovalPart(p);

const kindOf = (p: Row) => str((p.spec as Row | undefined)?.kind);

/** The parts asked now (`when.ts`) still to answer, in order: the only ones a row's tap or a batch answers. */
export function openAsked(ask: Row): Row[] {
  const parts = (ask.parts as Row[] | undefined) ?? [];
  const asked = activePartIds(parts);
  return parts.filter((p) => !p.answer && asked.has(str(p.id)));
}

/**
 * Whether answering these parts as planned leaves the same parts asked: no follow-up opened, none closed. When one
 * would, the tap or the batch does not answer it; the ask opens so the member sees what changes.
 */
export function branchesStay(ask: Row, planned: ReadonlyMap<string, Row>): boolean {
  const parts = (ask.parts as Row[] | undefined) ?? [];
  const before = activePartIds(parts);
  const after = activePartIds(parts.map((p) => (planned.has(str(p.id)) ? { ...p, answer: { value: planned.get(str(p.id)) } } : p)));
  return before.size === after.size && [...before].every((id) => after.has(id));
}

/** The answer that takes a part's recommendation, and how it reads; none when the asker recommended nothing. */
export function recommendationOf(p: Row): { value: Row; label: string } | null {
  // A model's suggestion and a text part's proposal (`initial`) stand where a recommendation would: never `recommended`.
  if (kindOf(p) === "model") {
    const v = modelAnswer(p, undefined);
    return v ? { value: v, label: modelAnswerWords(v) } : null;
  }
  if (kindOf(p) === "text" && initialOf(p).trim()) return { value: { kind: "text", text: initialOf(p).trim() }, label: initialOf(p).trim() };
  const rec = p.recommended;
  if (rec === undefined || rec === null) return null;
  const spec = (p.spec as Row | undefined) ?? {};
  const kind = str(spec.kind);
  // A private value or a sign-in is handed over, never answered yes or no; a file is uploaded by the member alone;
  // computer use is set up on its machine and answered by itself: nothing to recommend.
  if (kind === "private" || kind === "connect" || kind === "file" || kind === "secret" || kind === "computer_use") return null;
  // Nor is anything recommended for a part read on its own ask (`reviewFirst`).
  if (reviewFirst(p)) return null;
  const r = str(rec);
  const options = (spec.options as Row[] | undefined) ?? [];
  // A choice's answer is an option's id: shown by its label, never the id.
  if (kind === "choice" || kind === "pick") return { value: { kind: "chosen", options: [r] }, label: optionLabel(str(options.find((o) => o.id === r)?.label), true) || (kind === "pick" ? r : "Option") };
  if (kind === "text") return { value: { kind: "text", text: r }, label: r };
  // A yes or a no reads as its button does: "Approve", "Not now".
  const no = r === "no";
  return { value: { kind: no ? "no" : "yes" }, label: (no ? NO[kind] : YES[kind]) ?? (no ? "No" : "Yes") };
}

/** The part the A key approves: the first asked now and still to answer that a yes answers, unless that yes would
 * open or close a follow-up (the card opens instead). */
export function approvablePart(ask: Row): Row | null {
  // A spend approved in Link is approved there, never by a yes here (`spendApproval.ts`).
  const part = openAsked(ask).find((p) => APPROVABLE.includes(kindOf(p)) && !isLinkSpendPart(p) && !isLockedSpendPart(p));
  // A proposed project asked from a sealed side, or that an older hub makes more of, is read on its ask first.
  if (part && !setupTicks(part)) return null;
  return part && branchesStay(ask, new Map([[str(part.id), { kind: "yes" }]])) ? part : null;
}

/** One way a part can be answered, as a row to pick: an option, an entry of a list, or yes and no. */
export type Choice = { id: string; label: string; consequence: string; value: Row };

/** What a yes and a no read as, by the kind of part. */
const YES: Record<string, string> = { approve: "Approve", spend: "Approve", draft: "Send", sign_off: "Sign off", change: "Make it" };
const NO: Record<string, string> = { approve: "Decline", spend: "Not now", draft: "Not now", sign_off: "Not now", change: "Not now" };

/**
 * Every answer a part offers, each with the value it sends: a choice's options (with their consequence), a pick's
 * list, a yes and a no for a part that acts, or the asker's recommended words for a question in words. None for a
 * part only words, a value or a sign-in answers.
 */
export function choicesOf(p: Row): Choice[] {
  const spec = (p.spec as Row | undefined) ?? {};
  const kind = str(spec.kind);
  if (kind === "choice") {
    const rec = str(p.recommended);
    return ((spec.options as Row[] | undefined) ?? []).map((o) => ({
      id: str(o.id),
      label: optionLabel(str(o.label), !!rec && rec === str(o.id)) || "Option",
      consequence: str(o.consequence),
      value: { kind: "chosen", options: [str(o.id)] },
    }));
  }
  if (kind === "pick") return ((spec.from as string[] | undefined) ?? []).map((f) => ({ id: f, label: f, consequence: "", value: { kind: "chosen", options: [f] } }));
  if (YES[kind]) {
    return [
      // What the yes does ("Create role"), as the part's button and the bar's read-back say it.
      { id: "yes", label: primaryLabel(p, YES[kind]!), consequence: "", value: { kind: "yes" } },
      { id: "no", label: NO[kind]!, consequence: "", value: { kind: "no" } },
    ];
  }
  const rec = str(p.recommended);
  if (kind === "text" && rec) return [{ id: rec, label: rec, consequence: "", value: { kind: "text", text: rec } }];
  return [];
}

/** How one open part is answered: a draft goes as it reads now (his edit, if he made one); any other is answered. */
export type QuickStep = { part: Row; how: "draft" } | { part: Row; how: "answer"; value: Row };

/**
 * What a row's check does: every open part answered in one tap, each with what the asker recommended, else a yes
 * (a draft is sent). None when any open part needs words or a choice from him: the ask opens instead.
 */
export function quickPlan(ask: Row): { label: string; steps: QuickStep[] } | null {
  const open = openAsked(ask);
  if (!open.length) return null;
  const steps: QuickStep[] = [];
  let recommendedUsed = false;
  for (const part of open) {
    const kind = kindOf(part);
    // A file is uploaded on the ask, and computer use is set up on its machine: a check never answers one.
    if (kind === "file" || kind === "computer_use") return null;
    // Nor a spend approved in Link: it is approved in the Link app, and the hub answers it.
    if (isLinkSpendPart(part)) return null;
    // Nor an outward draft, a pre-flight approval or a secret lease: each is read and answered on its own ask.
    if (reviewFirst(part)) return null;
    // Nor a proposed project asked from a sealed side, or that an older hub makes more of: it is read on its ask first.
    if (!setupTicks(part)) return null;
    const rec = recommendationOf(part);
    if (rec) recommendedUsed = true;
    // A draft the asker recommends sending, or one he only approves: sent as it reads now.
    if (kind === "draft" && (!rec || rec.value.kind === "yes")) steps.push({ part, how: "draft" });
    else if (rec) steps.push({ part, how: "answer", value: rec.value });
    else if (APPROVABLE.includes(kind)) steps.push({ part, how: "answer", value: { kind: "yes" } });
    else return null;
  }
  const planned = new Map(steps.map((step) => [str(step.part.id), step.how === "draft" ? { kind: "yes" } : step.value] as const));
  if (!branchesStay(ask, planned)) return null;
  return { label: recommendedUsed ? "Take recommended" : "Approve", steps };
}

/**
 * Answers the steps in order, each once the one before was taken. False at the first one not taken (the rest are
 * left), so the ask can be opened for him to finish.
 */
export async function runQuick(steps: QuickStep[], io: { answer: (part: string, value: Row) => Promise<boolean>; draft: (part: Row) => Promise<boolean> }): Promise<boolean> {
  for (const step of steps) {
    const ok = step.how === "draft" ? await io.draft(step.part) : await io.answer(str(step.part.id), step.value);
    if (!ok) return false;
  }
  return true;
}

/** The words that start an approval that deletes something, as the record has them (`ask::DELETING`). */
export const DELETING = ["delete", "remove", "erase", "wipe", "drop", "destroy", "purge"];

/**
 * What answering many at once never takes, as the record decides it (`Ask::outside_or_deleting`): an ask for the
 * `outside` or `irreversible` gate (alone or among others), one with a draft that goes outside, computer use to set up
 * on a machine (answered by itself once the machine is ready), or an approval whose action starts with a deleting word.
 * The member answers each of these on its own: a drag across ticks passes over it ("One at a time").
 */
export function outsideOrDeleting(ask: Row): boolean {
  if (gatedOut(ask)) return true;
  return ((ask.parts as Row[] | undefined) ?? []).some((p) => {
    const spec = (p.spec as Row | undefined) ?? {};
    if (str(spec.kind) === "draft" || str(spec.kind) === "computer_use") return true;
    return reviewFirst(p) || deletes(p);
  });
}

/** Every gate an ask is for, each once: `gate` names only the first of several, and `gates` all of them (`Ask::all_gates`). */
export const gatesOf = (ask: Row): string[] => [...new Set([ask.gate, ...(Array.isArray(ask.gates) ? ask.gates : [])].map(str).filter(Boolean))];

/** An ask for something that goes outside or cannot be undone, by any of its gates. */
const gatedOut = (ask: Row): boolean => gatesOf(ask).some((gate) => gate === "outside" || gate === "irreversible");

/** An approval whose action starts with a deleting word. */
function deletes(part: Row): boolean {
  const spec = (part.spec as Row | undefined) ?? {};
  if (str(spec.kind) !== "approve") return false;
  return DELETING.includes((str(spec.action).trim().split(/\s+/)[0] ?? "").toLowerCase());
}

/**
 * Whether a yes to this part does something the member has to press for themselves: a message sent, a spend, an approval
 * or a change on an ask that goes outside or cannot be undone, or a deletion. Never sent along by another part's button.
 */
export function yesOnItsOwn(ask: Row, part: Row): boolean {
  const kind = str(((part.spec as Row | undefined) ?? {}).kind);
  return kind === "draft" || kind === "spend" || ((kind === "approve" || kind === "change") && gatedOut(ask)) || deletes(part);
}

/**
 * The part with a recommendation, and the answer that takes it: what a Recommended row shows. None when "Accept
 * all" could not answer the ask whole: the record would leave it (`outsideOrDeleting`), or an open required part has
 * no recommendation, so it is answered on its own instead.
 */
export function recommended(ask: Row): { part: string; value: Row; label: string } | null {
  if (outsideOrDeleting(ask)) return null;
  let first: { part: string; value: Row; label: string } | null = null;
  const planned = new Map<string, Row>();
  for (const p of openAsked(ask)) {
    const rec = recommendationOf(p);
    if (!rec) {
      if (p.required !== false) return null;
      continue;
    }
    first ??= { part: str(p.id), ...rec };
    planned.set(str(p.id), rec.value);
  }
  // Taking the recommendations would open a follow-up, or close a part: answered on the card instead.
  return first && branchesStay(ask, planned) ? first : null;
}

/** What a Recommended row answers for one part instead of its recommendation: another option, or words. */
export type Pick = { part: string; id: string; value: Row; label: string };

/** A Recommended row's picks, by part. */
export type Picks = Readonly<Record<string, Pick>>;

/** The id a row's words are picked under, apart from every option's. */
export const WORDS = "\u0000words";

/** Every open part a Recommended row answers: what it answers now, whether that was changed, and how many answers it offered. */
export function rowParts(ask: Row, picks: Picks | undefined): Array<{ part: Row; id: string; label: string; changed: boolean; empty: boolean; offered: number }> {
  if (!recommended(ask)) return [];
  const out: Array<{ part: Row; id: string; label: string; changed: boolean; empty: boolean; offered: number }> = [];
  for (const p of openAsked(ask)) {
    const rec = recommendationOf(p);
    if (!rec) continue;
    const id = str(p.id);
    const pick = picks?.[id];
    const empty = !!pick && pick.id === WORDS && !str(pick.value.text).trim();
    out.push({ part: p, id, label: pick ? pick.label : rec.label, changed: !!pick, empty, offered: choicesOf(p).length });
  }
  return out;
}

/**
 * Everything "Accept all" sends for one ask: every open recommended part, each with its recommendation, or with what
 * was picked for it in Quick view. None when the ask is not one Recommended takes, or words picked are still empty.
 */
export function batchAnswers(ask: Row, picks: Picks | undefined): Array<{ part: string; value: Row }> | null {
  const parts = rowParts(ask, picks);
  if (!parts.length || parts.some((p) => p.empty)) return null;
  const answers = parts.map((p) => ({ part: p.id, value: picks?.[p.id]?.value ?? recommendationOf(p.part)!.value }));
  // A pick that opens a follow-up, or closes a part: never sent unseen.
  return branchesStay(ask, new Map(answers.map((a) => [a.part, a.value] as const))) ? answers : null;
}
