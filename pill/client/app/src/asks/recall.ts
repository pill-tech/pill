// Whether an answer can be taken back once it is given, read off the part and what was said to it: the one rule for the
// toast's Undo (`askToast.ts`), how long a press waits on an ask that came by itself (`AskView.tsx`) and on a row
// (`NeedsYou.tsx`). It is the record's own (`reduce/ask.rs::take_back`): an answer that did something in the step it was
// given, or whose yes the hub acts on at once, is refused an Undo there, so none is offered here. Pure.

import type { Row } from "@pill/sync";
import { isCardApprovalPart } from "./cardApprovalKind";
import { isLinkSpendPart } from "./spendApproval";
import { vaultLockOn } from "./vaultLocked";

const str = (v: unknown): string => (typeof v === "string" ? v : "");
const o = (v: unknown): Row => (v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {});

/** What a proposed change makes in the step its yes is given, its answer then used. A rule's or a role's is the asker's to make. */
const MADE_AT_ONCE: ReadonlySet<string> = new Set(["routine", "setting", "memory", "outcome", "project_setup"]);

/**
 * Whether `value`, given to `part`, can be taken back. No value said: read as the yes it would be, the stricter answer.
 * `waits`: the ask's parts go together and one is still to be answered, so nothing a change proposes is made yet.
 */
export function canRecallAnswer(part: { id?: unknown; spec?: unknown }, value: { kind?: unknown; options?: unknown } | null | undefined, waits = false): boolean {
  const spec = o(part.spec);
  // Approved, denied or cancelled in Link itself: no answer to it is Inbox's to take back.
  if (isLinkSpendPart(part)) return false;
  const said = str(value?.kind) || "yes";
  if (isCardApprovalPart(part)) {
    const picked = Array.isArray(value?.options) ? value.options : ["allow_once"];
    // Allowed, the link is out.
    return said === "chosen" && !picked.includes("allow_once") && !picked.includes("always");
  }
  if (said !== "yes" && said !== "always" && said !== "given") return true;
  switch (str(spec.kind)) {
    case "outward_draft":
    case "secret_lease":
    case "vault_unlock":
    case "card_save":
    case "computer_use":
    case "connect":
      return false;
    case "preflight_approval":
      // One that names what goes outside (a payment, a signature) records it with the yes; another only tells its asker.
      return !str(spec.outward_kind).trim();
    case "spend":
      // Paid with the Vault password: the card is let out with it.
      return !(str(spec.card).trim() && vaultLockOn());
    case "draft":
      return spec.recallable === true;
    case "change":
      return waits || !MADE_AT_ONCE.has(str(o(spec.of).kind));
    default:
      return true;
  }
}

/** Whether every one of these answers to one ask can be taken back: one that cannot leaves nothing for an Undo of the ask. */
export const canRecallAll = (given: ReadonlyArray<{ part: Row; value?: { kind?: unknown; options?: unknown } | null }>, waits = false): boolean => given.every((g) => canRecallAnswer(g.part, g.value, waits));

/**
 * Whether a press that gives `value` to `part` waits as long as what nobody takes back (`pressSettled`). `final`: what it
 * does is done elsewhere at once, whatever the part says of itself: a pull request merged or reviewed at its forge, whose
 * ask need not name it (`outward_kind`).
 */
export const waitsLonger = (part: Parameters<typeof canRecallAnswer>[0], value: Parameters<typeof canRecallAnswer>[1], final = false): boolean => final || !canRecallAnswer(part, value);
