// The answers an ask's row offers in place: the one question it asks now, when picking another answer to it needs
// nothing the row does not show. Picking one holds it, as a pick on the open ask does (`held.ts`): the row then prints
// it, and its tick sends it. Nothing is ever sent by the pick itself. Pure.
//
// What the row says is picked is what its tick would send, read from the same plan (`rowAnswer`): never "Choose" over a
// tick that approves, never an answer over notes waiting to go.
//
// Never for what is read on its own ask first: a draft, a spend (a part, or the `spends` gate), a secret, a deploy, a
// public link, whatever goes outside or cannot be undone (`outsideOrDeleting`), a routine that runs programs
// (`neverSwept`), several questions, several picks, an answer that brings a follow-up in or takes one out, or a question
// rewritten since it was read or being answered in words.

import type { Row } from "@pill/sync";
import { branchesStay, choicesOf, gatesOf, openAsked, outsideOrDeleting } from "./quick";
import { plain } from "./gist";
import { neverSwept } from "./sweepApprove";
import type { RowAnswer } from "./rowAnswer";

export type RowOption = { id: string; label: string; says: string; recommended: boolean; picked: boolean };
/** `says`: the answer the row's tick sends, in its own words; null while nothing is picked and there is no tick. */
export type RowChoices = { part: Row; says: string | null; options: RowOption[] };

/** The most a row's menu lists: longer lists are read on the ask. */
const MOST = 6;

const str = (v: unknown): string => (typeof v === "string" ? v : "");
const KINDS = new Set(["choice", "pick", "approve", "sign_off"]);
/** Why a row has no tick when all it lacks is a pick (`rowAnswer`): the only reasons its answers are offered under. */
const UNPICKED = new Set(["No recommendation", "Nothing picked"]);

/** What a yes does, in the asker's words; a no needs none. */
const yesSays = (part: Row, id: string): string => (id === "yes" ? str(((part.spec as Row | undefined) ?? {}).does) : "");

/** The id of the answer a value stands for: an option's, or a yes or a no; none for words or several. */
const idOf = (value: Row | undefined): string | null => {
  const kind = str(value?.kind);
  if (kind === "yes" || kind === "no") return kind;
  const options = (value?.options as string[] | undefined) ?? [];
  return kind === "chosen" && options.length === 1 ? options[0]! : null;
};

/** The answers `ask`'s row offers, or null when it is answered on its own page. `plan`: what its tick would send now. */
export function rowChoices(ask: Row, plan: RowAnswer): RowChoices | null {
  const open = openAsked(ask);
  if (open.length !== 1 || outsideOrDeleting(ask) || gatesOf(ask).includes("spends") || neverSwept(ask)) return null;
  const part = open[0]!;
  const spec = (part.spec as Row | undefined) ?? {};
  const kind = str(spec.kind);
  if (!KINDS.has(kind)) return null;
  if (kind === "choice" && spec.several) return null;
  if (kind === "pick" && spec.at_most !== 1) return null;
  const all = choicesOf(part);
  if (all.length < 2 || all.length > MOST) return null;
  if (!all.every((c) => branchesStay(ask, new Map([[str(part.id), c.value]])))) return null;
  let now: string | null = null;
  if (plan.ok) {
    const sent = plan.parts[0]!;
    now = sent.sendsNotes || sent.step.how !== "answer" ? null : idOf(sent.step.value as Row);
    if (now === null || !all.some((c) => c.id === now)) return null;
  } else if (!UNPICKED.has(plan.why)) return null;
  const rec = str(part.recommended);
  return { part, says: plan.ok ? plan.says[0]! : null, options: all.map((c) => ({ id: c.id, label: c.label, says: c.consequence || yesSays(part, c.id), recommended: !!rec && rec === c.id, picked: now === c.id })) };
}

/**
 * What an answer picked over the one the row offers does, for the line under the row's title: that line says what the
 * answer it stands beside does, never what the one passed over would have done. Empty when the pick has nothing to say
 * ("Decline"): the row then has no such line. Null when the row's own line (`gistOf`) still holds: nothing is picked, the
 * offered answer stands (the recommended one, else an approval's or a sign-off's yes: a choice's option that happens to
 * be called "yes" is offered by nobody), or a pick with nothing to say passed no offered one over.
 */
export const pickSays = (c: RowChoices | null): string | null => {
  const picked = c?.options.find((o) => o.picked);
  if (!c || !picked) return null;
  const ownYes = !["choice", "pick"].includes(str(((c.part.spec as Row | undefined) ?? {}).kind));
  const offered = c.options.find((o) => o.recommended) ?? (ownYes ? c.options.find((o) => o.id === "yes") : undefined);
  if (picked === offered) return null;
  return plain(picked.says) || (offered ? "" : null);
};

/** Who asked, as a list of many projects says it: the project alone where its Hive asked, which nearly every row's does. */
export const rowWho = (who: string, showProject: boolean): string => (showProject && who === "Hive" ? "" : who);
