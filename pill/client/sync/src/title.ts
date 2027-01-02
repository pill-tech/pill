// What a thread is named from its first message, as the hub names it the moment it takes that message (`title_from`,
// record/src/reduce/run.rs): drawn at Send, so the name on screen is the hub's when its row comes. One rule and one set
// of cases (crates/proto/fixtures/thread_titles.json), held by the hub's test and this one's.

/** The longest title kept whole, in characters as the hub counts them (code points). */
export const TITLE_MOST = 60;
/** A longer line is cut to this, `…` after it. */
const TITLE_CUT = 59;

const count = (s: string) => [...s].length;
/** The ends the hub trims (`str::trim`: Unicode White_Space, no more and no less). */
const trim = (s: string) => s.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");

/**
 * The first line of `words` that says anything: whole up to sixty characters, else cut at a word, `…` after it. Empty
 * when no line does. `words`: plain, every chip read as what it is called.
 */
export function titleFrom(words: string): string {
  const line = words.split("\n").map(trim).find((l) => l.length > 0) ?? "";
  if (count(line) <= TITLE_MOST) return line;
  let out = "";
  for (const word of line.split(/\p{White_Space}+/u)) {
    if (count(out) + count(word) + 1 > TITLE_CUT) break;
    out = out ? `${out} ${word}` : word;
  }
  return `${out || [...line].slice(0, TITLE_CUT).join("")}…`;
}

/**
 * The title of a message sent as its words alone; "" for one that holds a chip or a long paste, whose name takes reading
 * what each is called (the page's, `thread/firstTitle.ts`): never a token, a link or a mark in a title.
 */
export const titleOfPlain = (text: string): string => (text.includes("[[pill:") || text.includes("](pill-") || text.includes("<!-- pill:") ? "" : titleFrom(text));
