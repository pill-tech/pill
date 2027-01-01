// What a spend approved in Link says of its step-up, of a look at it and of a cancel tried again: words its card alone
// says (`SpendApprovalPart.tsx`), so apart from `spendApproval.ts`, which the first screen reads for the Inbox's rows. Pure.

import { CANCEL_UNCONFIRMED, PAID, settled, statusWord, type NextAction } from "./spendApproval";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

/** The chip of a held yes: as an outside result Pill could not confirm reads anywhere (`outwardDraft.ts`). */
export const HELD_WORD = (): string => t("inbox.notConfirmed");

/** What a check says it found, in passing. A step-up or a held yes is only "Checked": the hub's answer says the same status
 *  for both, and the card says which. So is an ending the ask did not take (`settled` false): it still waits. */
export const checkedWord = (status: string, done: boolean): string => (status && status !== "requires_action" && (done || !settled(status)) ? statusWord(status).word : t("inbox.spend.checked"));

/** Whether a check after a no (`done`: it is over at Link) came back with no word still that the request is cancelled: it is
 *  not said to be checked, then. */
export const stillUnconfirmed = (done: boolean, next: Pick<NextAction, "unconfirmed"> | null): boolean => !done && !!next?.unconfirmed;

/** What a cancel tried again after a no came to, in passing. Over (`done`): how it ended with no payment, in the word its card
 *  is about to show (`Cancelled`, `Expired`, `Denied`). Never a yes, which is only checked. Not over: what is known of it,
 *  and only checked where nothing is left of it (no `next`): its card moved on meanwhile. */
export const cancelledWord = (status: string, done: boolean, next: Pick<NextAction, "unconfirmed"> | null): string =>
  stillUnconfirmed(done, next) ? t("inbox.notConfirmedYet") : !done && next ? t("inbox.spend.notCancelled") : done && settled(status) && !PAID.has(status) ? statusWord(status).word : t("inbox.spend.checked");

/** What Link approved, where a step starts with that (`SpendLink::approved_sum`): the hub says it only where it is not what
 *  was asked for. */
const APPROVED_SAID = /^Link approved \d{1,20}(?:\.\d{1,20})? [A-Za-z]{3,5}\.(?= |$)/;

/** A step's message as its card says it. Of one not cancelled only what Link approved, where that is another sum: its heading
 *  and `Open in Link` say what to do already. */
export const stepMessage = (n: Pick<NextAction, "kind" | "message">): string => (n.kind === "not_cancelled" ? (APPROVED_SAID.exec(n.message)?.[0] ?? "") : n.message);

/** The step-ups Link names, in words a person reads. */
const ACTIONS: Record<string, string> = {
  get redirect_to_url() { return t("inbox.spend.browser"); },
  get ssn_verification() { return t("inbox.spend.identity"); },
  get identity_verification() { return t("inbox.spend.identity"); },
  get verify_with_microdeposits() { return t("inbox.spend.bank"); },
  get use_stripe_sdk() { return t("inbox.spend.cardCheck"); },
  get three_d_secure() { return t("inbox.spend.cardCheck"); },
  get "3ds"() { return t("inbox.spend.cardCheck"); },
  get currency_unreadable() { return t("inbox.spend.currencyUnread"); },
  get amount_unreadable() { return t("inbox.spend.amountUnread"); },
  get terms_changed() { return t("inbox.spend.changed"); },
  get not_cancelled() { return t("inbox.spend.notCancelled"); },
  get [CANCEL_UNCONFIRMED]() { return t("inbox.spend.unconfirmed"); },
};

/** Words that are acronyms, said as such in a step-up's name. */
const ACRONYMS: Record<string, string> = { url: "URL", ssn: "SSN", "3ds": "3DS", id: "ID", otp: "OTP", sdk: "SDK", pin: "PIN", kyc: "KYC" };

/** A step-up's kind in words: a known one by its name (`redirect_to_url` reads `Browser verification`), any other
 *  from its words with acronyms kept (`verify_3ds_url` reads `Verify 3DS URL`). */
export function actionWord(kind: string): string {
  const k = kind.trim().toLowerCase();
  if (!k) return t("inbox.spend.check");
  if (ACTIONS[k]) return ACTIONS[k];
  const words = k.split(/[_\s-]+/).filter(Boolean).map((w) => ACRONYMS[w] ?? w);
  const said = words.join(" ");
  return said.charAt(0).toUpperCase() + said.slice(1);
}

/** Why a held yes is none here, or what is not known of a denied one: that says more than why its yes was held. */
export const heldWord = (n: Pick<NextAction, "kind" | "unconfirmed">): string => actionWord(n.unconfirmed ? CANCEL_UNCONFIRMED : n.kind);

/** The chip of a step-up. */
export const resumesChip = (n: Pick<NextAction, "resumes">): string => (n.resumes ? t("inbox.spend.resumes") : t("inbox.spend.newRequest"));
