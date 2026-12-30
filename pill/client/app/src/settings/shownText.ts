// A plugin's own words as they are shown (its name, its version, its manifest's notes), with no page in it: what would
// turn the text round, hide some of it or break a line is written out, as the hub's own rule has it
// (`check_sandbox_provider_name`, `escape_unseen_line`). The hub writes most of them out before it serves them, and
// these change nothing then; a row from before names were checked, and an older hub, serve them as they were kept.

// What no provider's name may hold, and what shows on its own in one, as the hub's `check_sandbox_provider_name` has
// them: a joiner or a variation selector (`\p{VS}`) shapes an emoji or a word, and is no name alone.
const NAME_REFUSED = /[\p{Cc}\u2028\u2029\uFFF9-\uFFFB]|(?![\u200C\u200D\p{VS}])\p{Default_Ignorable_Code_Point}/u;
const NAME_SHOWS = /[^\s\u2800\u200C\u200D\p{VS}]/u;
const WHITE = /\p{White_Space}/u;

/** A character that no name may hold, written out. */
const written = (c: string): string => `\\u{${c.codePointAt(0)!.toString(16)}}`;

/** Whether a name can stand as it is: it shows something, and holds nothing no name may. */
export const plainName = (name: string): boolean => NAME_SHOWS.test(name) && !NAME_REFUSED.test(name);

/**
 * A plugin's own name (or version) as it is said in the list and once attached: what no name may hold is written out
 * (`\u{202e}`), so none turns the text around, hides or breaks a line, as the hub's checks say it (`shown_name`). Of one
 * that shows nothing, everything but its spaces is. Any other name is as it was.
 */
export function shownName(name: string): string {
  // Not `trim`: it takes U+FEFF off too, which the hub writes out. Nor `\p{White_Space}+$`: it reads each long run of
  // spaces inside again from every one of them.
  const every = Array.from(name);
  let from = 0;
  let to = every.length;
  while (from < to && WHITE.test(every[from]!)) from++;
  while (to > from && WHITE.test(every[to - 1]!)) to--;
  const all = every.slice(from, to);
  const blank = !all.some((c) => NAME_SHOWS.test(c) && !NAME_REFUSED.test(c));
  return all.map((c) => (c !== " " && (blank || NAME_REFUSED.test(c)) ? written(c) : c)).join("");
}

/**
 * A plugin's own words on one line (its `setup_note`): each run of white space with a line break or a tab in it is one
 * space, and the rest is said as `shownName` says a name. Any words that show something read as the hub's
 * `escape_unseen_line` puts them; of ones that show nothing (a joiner alone), which the hub leaves, all but the spaces is
 * written out too.
 */
export function shownLine(text: string): string {
  return shownName(text.replace(/\p{White_Space}+/gu, (gap) => (/[\r\n\t]/.test(gap) ? " " : gap)));
}

/** Words to copy, in the lines, tabs and spaces they have, anything else that would not be seen written out: what is copied is what is seen (the hub's `escape_unseen_copy`). */
export const shownCopy = (text: string): string =>
  text
    .split(/\r?\n/)
    .map((line) => Array.from(line, (c) => (c !== "\t" && NAME_REFUSED.test(c) ? written(c) : c)).join(""))
    .join("\n");
