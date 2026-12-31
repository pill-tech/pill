// A sentence with one part of it drawn its own way (a name in bold, a command in code): the whole is said first, so each
// language puts the part where it goes and spaces it as it does, and then it is cut round it.

import "../i18n/catalogs/en/deliverables";
import { t } from "../i18n/t";

/** Words closed as a sentence, with the language's own stop where they end in none: another sentence may follow them. */
export const closed = (words: string): string => {
  const w = words.trim();
  return !w || /[.!?。！？]$/.test(w) ? w : `${w}${t("deliverables.list.stop")}`;
};

/** Sentences one after another, with the space between them each language takes. */
export const sentences = (...said: readonly string[]): string => said.filter(Boolean).reduce((a, b) => (a ? t("deliverables.list.then", { a, b }) : b), "");

/** `whole` cut round the first `part` in it: what stands before it, and after. */
export function around(whole: string, part: string): { before: string; after: string } {
  const at = part ? whole.indexOf(part) : -1;
  return at < 0 ? { before: whole, after: "" } : { before: whole.slice(0, at), after: whole.slice(at + part.length) };
}
