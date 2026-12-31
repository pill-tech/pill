// What the app's first screen takes of the secret form: why an unlock was refused (`settings/vaultLock.ts`), and a card's
// kinds and its password's rule (`chat/cards.ts`). Their words are a namespace of their own, `vault`, so the form's
// (`say.ts`) come with the form alone (`test/boot-budget.test.mjs`). Pure: a password is read here to be checked and
// never kept.

import { vault } from "../i18n/catalogs/en/vault";
import { spokenWords } from "../i18n/standalone";

type EarlyWord = Extract<keyof typeof vault, string>;

/** One of those words, in the language of the page it is said on: as `say` is, for these. */
export const sayVault = spokenWords("vault", vault);

/** A card password's length, in characters, as the hub holds it (`pill_proto::cards::password_ok`): never the Vault's. */
export const CARD_PASSWORD_LEAST = 6;
export const CARD_PASSWORD_MOST = 256;

/** What is wrong with a card's password; "" for none typed, or one that can be sent. */
export function passwordTrouble(password: string): string {
  const n = [...password].length;
  if (n === 0) return "";
  if (!password.trim()) return sayVault("problem.onlySpaces");
  if (n < CARD_PASSWORD_LEAST) return sayVault("problem.atLeast", { n: String(CARD_PASSWORD_LEAST) });
  if (n > CARD_PASSWORD_MOST) return sayVault("problem.atMost", { n: String(CARD_PASSWORD_MOST) });
  return "";
}

/** Words by a kind, each said as it is read. */
const read = (words: Readonly<Record<string, EarlyWord>>): Readonly<Record<string, string>> =>
  Object.defineProperties({}, Object.fromEntries(Object.entries(words).map(([kind, word]) => [kind, { enumerable: true, get: () => sayVault(word) }])));
export const PREVIEW_WORD = read({ website: "card.website", video: "card.video", image: "card.image", accounting: "card.report", deliverable: "card.deliverable", data: "card.data" });
export const TEMPLATE_WORD = read({ price: "card.price", stat: "card.stat", compare: "card.compare", list: "card.list", timeline: "card.timeline", breakdown: "card.breakdown" });

/**
 * Why an unlock was refused, from the hub's own words (`vault_unlock.rs`, `secret_intake.rs`; `feed.rs` for a line not served):
 * - `wrong`: not the password, or not the recovery key; another try may be right;
 * - `wait`: too many wrong ones, for the seconds said; or too many tries from here with links that are good no more, which
 *   says nothing of this one;
 * - `unread`: the hub could not read what it was asked about just then, had too many forms open to take one more, or did
 *   not have the form's first frame in time, and nothing was tried: a link is as good as it was, and the same again may be
 *   taken. Said in its place's own words;
 * - `spent`: a link's last try is used;
 * - `app`: the owner unlocks in the app alone;
 * - `changed`: what was asked was answered, withdrawn or rewritten since;
 * - `off`: no Vault password is on (turned off elsewhere);
 * - `other`: anything else.
 */
export type Refusal = { why: "wrong" | "wait" | "unread" | "spent" | "app" | "changed" | "off" | "other"; words: string };

export function vaultRefusal(reason: unknown): Refusal {
  const r = typeof reason === "string" ? reason : "";
  if (/link is used up/i.test(r)) return { why: "spent", words: sayVault("refusal.noTries") };
  if (/not the recovery key/i.test(r)) return { why: "wrong", words: sayVault("refusal.wrongKey") };
  if (/not the vault password/i.test(r)) return { why: "wrong", words: sayVault("refusal.wrongPassword") };
  const wait = /try again in (\d+) seconds?/i.exec(r);
  if (wait) return { why: "wait", words: sayVault("refusal.waitSeconds", { n: wait[1]! }) };
  if (/too many tries with links/i.test(r)) return { why: "wait", words: sayVault("refusal.waitMinute") };
  if (/could not read this request|too many secret forms|no hello came in time/i.test(r)) return { why: "unread", words: "" };
  if (/inbox alone/i.test(r)) return { why: "app", words: sayVault("refusal.inApp") };
  if (/no vault password is on/i.test(r)) return { why: "off", words: sayVault("refusal.off") };
  if (/changed since|no open (ask|part)|answered, withdrawn/i.test(r)) return { why: "changed", words: sayVault("refusal.changed") };
  return { why: "other", words: "" };
}
