// Whether a message may name a notice (`ntc_…`) as a reference: only on a hub that said `notice_ref` in its welcome. One
// from before it knows no such kind, and refuses the whole message that carries one, so there a notice's ID is the plain
// words it is: never made a chip, and one still in a draft (written while another hub was on the line) goes as its ID. A
// leaf that knows no engine: `features.ts`, which holds the hub's word, tells it here as it loads.

import { ULID_BODY } from "../ids";

let offered: () => boolean = () => false;

/** Says how to ask whether the hub takes a notice as a reference; until it is said, it does not. */
export function noticeRefOfferedBy(ask: () => boolean): void {
  offered = ask;
}

/** Whether a message to the hub this screen is on may name a notice. */
export const noticeRefOffered = (): boolean => offered();

// In either case, as the hub reads one: a chip written by hand may be in small letters.
const CHIP = new RegExp(`\\[\\[pill:ref:notice:ntc_(${ULID_BODY})\\]\\]`, "gi");

/** Words with each notice's chip in them as its ID alone (as the record writes it), where the hub reads no such chip. */
export const plainNoticeChips = (text: string): string => (noticeRefOffered() ? text : text.replace(CHIP, (_, ulid: string) => `ntc_${ulid.toUpperCase()}`));

/**
 * What a message carries, as the hub takes it: unchanged where it takes a notice; else no reference to one, each said by
 * its ID in the words (in place of its chip; one listed under the words, after them).
 */
export function withoutNoticeRefs<R extends { kind: string; id: string }>(text: string, refs: R[]): { text: string; refs: R[] } {
  if (noticeRefOffered()) return { text, refs };
  const words = plainNoticeChips(text);
  const said = refs.filter((r) => r.kind === "notice" && !words.includes(r.id)).map((r) => r.id);
  return { text: [words, ...said].filter(Boolean).join("\n"), refs: refs.filter((r) => r.kind !== "notice") };
}
