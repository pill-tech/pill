// The parts of an ask answered by their own controls, never through the answer bar. Kept apart from the screens that
// draw them, so the ask's page (`AskView.tsx`), its questions (`Questions.tsx`) and its card (`AskCard.tsx`) read the
// same list.

import { isLinkSpendPart } from "./spendApproval";
import { isLockedSpendPart } from "./vaultLocked";

/**
 * The kinds answered by their own controls (a private value, a sign-in, a secret, computer use set up, an outward draft
 * sent as edited, a pre-flight approval, a secret lease, a vault item unlocked, a card saved on file), never through the bar.
 */
export const OWN: ReadonlySet<string> = new Set(["private", "connect", "secret", "computer_use", "outward_draft", "preflight_approval", "secret_lease", "vault_unlock", "card_save"]);

/** Whether a part is answered by its own controls: one of `OWN`, a spend approved in Link, or one on a vault card the Vault password locks. */
export function isOwnPart(part: { spec?: unknown } | null | undefined): boolean {
  const kind = (part?.spec as { kind?: unknown } | null | undefined)?.kind;
  return (typeof kind === "string" && OWN.has(kind)) || isLinkSpendPart(part) || isLockedSpendPart(part);
}

/**
 * Whether a part can still be answered on an ask that is answered already: one answered by its own controls, asked
 * under the answers given (`asked`, from those answers alone), with none of its own. The hub takes a late answer to it;
 * any other optional part left open there reads "Not answered".
 */
export function lateOwnPart(ask: { state?: unknown } | null | undefined, part: { id?: unknown; spec?: unknown; answer?: unknown }, asked: ReadonlySet<string>): boolean {
  return ask?.state === "answered" && !part.answer && asked.has(String(part.id)) && isOwnPart(part);
}

/**
 * Whether an answer given with a part's own controls may move the screen on as it is sent, before the hub has said it took
 * it: only one the device's copy draws ahead (`predict.ts`) and that does nothing outside by itself. A no is (a decline, a
 * Not now, a Deny), and so are words in its place and a pre-flight approval, which records a yes the asker then acts on. A
 * message going out, a link shared, a secret, a lease, a payment or a vault opened is done only once the hub says so.
 */
export function ownGoesAtOnce(part: { spec?: unknown }, value: { kind?: unknown }): boolean {
  const kind = (part.spec as { kind?: unknown } | null | undefined)?.kind;
  if (kind === "secret" || kind === "secret_lease" || kind === "vault_unlock" || kind === "card_save") return false;
  if (value.kind === "no" || value.kind === "text") return true;
  return kind === "preflight_approval" && value.kind === "yes";
}

/** Whether a part may be answered away from its controls here, by the hub itself: a sign-in, computer use set up, a payment approved in Link. */
export function isElsewherePart(part: { spec?: unknown }): boolean {
  const kind = (part.spec as { kind?: unknown } | null | undefined)?.kind;
  return kind === "connect" || kind === "computer_use" || isLinkSpendPart(part);
}
