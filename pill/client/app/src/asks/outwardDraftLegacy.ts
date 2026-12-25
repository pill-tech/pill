// The rules of an outward draft's card from before NI-W5 (`OutwardDraftPartLegacy.tsx`), where they are not the new
// card's (`outwardDraft.ts`): typed recipients parted at spaces too, any word taken for one, and a settled draft said by
// its answer alone, as the hub there sends nothing itself. Goes with that card.

import { MOST_BODY, MOST_RECIPIENT, MOST_RECIPIENTS, MOST_SUBJECT, chars } from "./outwardDraft";
import type { DraftEdit } from "./outwardDraft";
import { clean } from "./preflightApproval";

type Obj = Record<string, unknown>;
const s = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "");
const o = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});

/** Addresses typed into a field: split at commas, semicolons, spaces and line breaks, trimmed, each once. */
export function splitRecipients(text: string): string[] {
  const out: string[] = [];
  for (const r of text.split(/[,;\s]+/)) {
    const t = clean(r, MOST_RECIPIENT);
    if (t && !out.some((x) => x.toLowerCase() === t.toLowerCase())) out.push(t);
  }
  return out;
}

/** A list with typed addresses added, each once, at most `MOST_RECIPIENTS`. */
export function addRecipients(was: readonly string[], text: string): string[] {
  const out = [...was];
  for (const r of splitRecipients(text)) if (!out.some((x) => x.toLowerCase() === r.toLowerCase())) out.push(r);
  return out.slice(0, MOST_RECIPIENTS);
}

/** An edit with what is still typed in To and Cc taken in (Send and Save never leave a typed address behind). */
export const withTyped = (e: DraftEdit, typed: { to: string; cc: string }): DraftEdit => ({
  ...e,
  to: typed.to.trim() ? addRecipients(e.to, typed.to) : e.to,
  cc: typed.cc.trim() ? addRecipients(e.cc, typed.cc) : e.cc,
});

/** Why an edit cannot go yet, in a few words; "" when it can (the record's own bounds). */
export function editFault(e: DraftEdit): string {
  if (!e.to.length) return "Add a recipient";
  if (e.to.length > MOST_RECIPIENTS || e.cc.length > MOST_RECIPIENTS) return `At most ${MOST_RECIPIENTS} recipients`;
  if ([...e.to, ...e.cc].some((r) => chars(r) > MOST_RECIPIENT)) return "Recipient too long";
  const subject = e.subject.trim();
  if (!subject) return "Add a subject";
  if (chars(subject) > MOST_SUBJECT) return `Subject over ${MOST_SUBJECT} characters`;
  if (/[\u0000-\u001f\u007f]/.test(subject)) return "Subject on one line";
  if (!e.body.trim()) return "Add a message";
  if (chars(e.body.trim()) > MOST_BODY) return "Message too long";
  return "";
}

/**
 * What a settled one's answer says, as a chip: approved (the integration sends it; `Logged` beside it once its outward
 * action is kept), not sent, or answered in words.
 */
export function draftDone(part: unknown): { word: string; no: boolean } {
  const v = s(o(o(o(part).answer).value).kind);
  if (v === "yes" || v === "always") return { word: "Approved", no: false };
  if (v === "text") return { word: "Answered in words", no: true };
  return { word: "Not sent", no: true };
}
