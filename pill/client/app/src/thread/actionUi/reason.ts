// Why an action failed, as its drawer says it (`kit/ActionView.tsx`): plain data, as the parsers are.

/** A failure's words: its first sentence, which says what went wrong, and what follows it. One sentence is all of it. */
export function reasonOf(text: string): { what: string; more: string } {
  const first = /^(.+?[.!?])\s+(?=\p{Lu})/u.exec(text);
  return first ? { what: first[1]!, more: text.slice(first[0].length) } : { what: text, more: "" };
}
