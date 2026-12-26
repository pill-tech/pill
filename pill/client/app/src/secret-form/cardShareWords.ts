// A card's share as its one-use form says it (PC-2 N3d; wiki `architecture/pill-link-cards/e2ee-channel-approval-n3d`):
// the link's terms as rows, what each answer does, and what came of it. Pure: a password is read here to be checked and
// never kept. Its kinds and its password's rule are the app's own too (`chat/cards.ts` takes them from here), as this
// bundle holds none of the app.

import type { CardApprovalSpec, CardShareChoice, SecretIntakeKept } from "@pill/sync/frames";

/** A card password's length, in characters, as the hub holds it (`pill_proto::cards::password_ok`): never the Vault's. */
export const CARD_PASSWORD_LEAST = 6;
export const CARD_PASSWORD_MOST = 256;

/** What is wrong with a card's password; "" for none typed, or one that can be sent. */
export function passwordTrouble(password: string): string {
  const n = [...password].length;
  if (n === 0) return "";
  if (!password.trim()) return "Not only spaces";
  if (n < CARD_PASSWORD_LEAST) return `At least ${CARD_PASSWORD_LEAST} characters`;
  if (n > CARD_PASSWORD_MOST) return `At most ${CARD_PASSWORD_MOST} characters`;
  return "";
}

export const PREVIEW_WORD: Readonly<Record<string, string>> = { website: "Website", video: "Video", image: "Image", accounting: "Report", deliverable: "Deliverable", data: "Data" };
export const TEMPLATE_WORD: Readonly<Record<string, string>> = { price: "Price", stat: "Stat", compare: "Compare", list: "List", timeline: "Timeline", breakdown: "Breakdown" };

/** A card's kind as its share says it (a template's or a preview's name, or `interactive_html`), in a word. */
export function shareKindWord(kind: string): string {
  if (kind === "interactive_html") return "Mini-app";
  const own = (words: Readonly<Record<string, string>>) => (Object.hasOwn(words, kind) ? words[kind] : undefined);
  return own(TEMPLATE_WORD) ?? own(PREVIEW_WORD) ?? "";
}

const CHOICES: readonly string[] = ["allow_once", "always", "in_app_only", "decline"];

/** The answers the hub says this share takes, in its order: only ones this page knows, each once. */
export function shareOptions(card: Pick<CardApprovalSpec, "options">): Array<{ id: CardShareChoice; label: string }> {
  const seen = new Set<string>();
  return (Array.isArray(card.options) ? card.options : []).filter((o): o is { id: CardShareChoice; label: string } => CHOICES.includes(o?.id) && !seen.has(o.id) && !!seen.add(o.id));
}

/** Whether an answer lets the link out: only these take a password. */
export const isYes = (choice: CardShareChoice): boolean => choice === "allow_once" || choice === "always";

function passwordWord(card: CardApprovalSpec, typed: boolean): string {
  if (typed || card.password === "member") return "Set by you";
  if (card.password === "agent") return card.replaces_yours ? "Set by the agent, in place of yours" : "Set by the agent";
  return card.replaces_yours ? "None, yours is taken off" : "None";
}

/** The link's terms as rows, with a password `typed` or not: a guarded link never names its card in a preview. */
export function shareRows(card: CardApprovalSpec, typed: boolean): Array<[string, string]> {
  return (
    [
      ["Status", card.already_public ? "Already public" : ""],
      ["Type", shareKindWord(card.kind)],
      // One line at a phone's width either way: a second one would move the field as it is typed in.
      ["Opens for", typed || card.password ? "Anyone with the password" : "Anyone with the link"],
      // Of the link, as the app's own approval says it; the band's chip is of this page alone.
      ["Encryption", "Not end-to-end"],
      ["Expires", card.expires_label],
      ["Password", passwordWord(card, typed)],
      ["Link preview", typed || card.preview_hidden ? "Hidden" : "Shown"],
    ] as Array<[string, string]>
  ).filter(([, v]) => !!v);
}

/** What an answer does past its button's words, as a token beside them; "" for the plain yes. */
export function optionNote(choice: CardShareChoice, alreadyPublic: boolean): string {
  if (choice === "always") return "Future public cards";
  if (choice === "in_app_only") return alreadyPublic ? "Takes down the link" : "No public link";
  if (choice === "decline") return alreadyPublic ? "Leaves the link public" : "Nothing is shared";
  return "";
}

/** What was answered, from what the hub kept. */
export function shareAnswered(kept: Pick<SecretIntakeKept, "meta" | "denied">): { choice: CardShareChoice; password: boolean } {
  const meta = (kept.meta && typeof kept.meta === "object" && !Array.isArray(kept.meta) ? kept.meta : {}) as { choice?: unknown; password_set?: unknown };
  const choice = typeof meta.choice === "string" && CHOICES.includes(meta.choice) ? (meta.choice as CardShareChoice) : kept.denied ? "decline" : "allow_once";
  return { choice, password: meta.password_set === true };
}

/** The done page's title: its button's words, as done, *Always* with the reach its button named (`Always in project`). */
export const shareDoneWord = (choice: CardShareChoice, button = ""): string => ({ allow_once: "Allowed once", always: button.startsWith("Always in ") ? `Always allowed in ${button.slice(10)}` : "Always allowed", in_app_only: "Kept in-app", decline: "Declined" })[choice];

/** What became of the link, as rows under it. */
export function shareDoneRows(choice: CardShareChoice, password: boolean, alreadyPublic: boolean): Array<[string, string]> {
  if (choice === "decline") return [["Link", alreadyPublic ? "Still public" : "Not shared"]];
  if (choice === "in_app_only") return [["Link", alreadyPublic ? "Taken down" : "None"]];
  return password ? [["Password", "Set by you"]] : [];
}

/** The share was answered, withdrawn or spent since its link was made (`secret_intake.rs`, `HANDLED`). */
export const shareHandled = (reason: string): boolean => /already been handled/i.test(reason);

/** Why the hub took no answer, its link still good: short, in the page's words. */
export function shareRefusal(reason: string): string {
  if (/at least \d+ characters/i.test(reason)) return `At least ${CARD_PASSWORD_LEAST} characters`;
  if (/at most \d+ characters/i.test(reason)) return `At most ${CARD_PASSWORD_MOST} characters`;
  if (/only spaces/i.test(reason)) return "Not only spaces";
  if (/updated while|does not take that answer/i.test(reason)) return "This request changed. Check it and answer again";
  return "Not sent. Try again";
}
