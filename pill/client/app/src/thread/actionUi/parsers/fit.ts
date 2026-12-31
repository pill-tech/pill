// Which of a table's columns keep each value on one line where the table has columns (`TableCol.fit`): the short ones, so
// a person's two names or a kind of machine is never broken for the long words beside it. Used by every reading that
// makes a table (`core.ts`, `records.ts`, `universal.ts`).

import { letters } from "../../../i18n/spacing";
import type { TableCol } from "../types";

/** The widest a column kept on one line is, in letters, and the most all of them take: the rest is what is long's. */
const FIT_MOST = 16;
const FIT_ALL = 48;

/** `cols` with each short one marked. What names a row has the room that is left, and is kept on one line only where something longer stands beside it to take that room (`From` beside `Message`). */
export function fitted(cols: readonly TableCol[], rows: readonly string[][]): TableCol[] {
  const wide = cols.map((c, at) => {
    // A time is drawn as how long ago it was, never as wide as it is written.
    const said = [c.label, ...(c.time ? [] : rows.map((r) => r[at]!))];
    // Its length first: a cell may be a page long, and only a short one is worth measuring.
    return said.some((s) => s.length > FIT_MOST) ? Infinity : Math.max(...said.map(letters));
  });
  const long = wide.some((w, at) => at > 0 && w > FIT_MOST);
  let room = FIT_ALL;
  return cols.map((c, at) => {
    if ((at === 0 && !long) || wide[at]! > Math.min(FIT_MOST, room)) return c;
    room -= wide[at]!;
    return { ...c, fit: true };
  });
}
