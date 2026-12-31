// Where the two lists of a thread's foot open (QueuedNext.tsx, Tray.tsx): in the foot itself, where the thread has room
// for one whole row of them, or in a sheet, where it has not. Told by the room alone, never by the device or the keys.
//
// The room is the stylesheet's own sum (thread-unified.css `--foot-one`, `--foot-two`, `--foot-row`), read once the pane's
// marks are written, so what is drawn and what caps it never differ. A list left open where its room goes (the keys come
// up, a title takes a second line) is drawn folded, and is back as the room is; where there is room for one of two, the
// one opened last is drawn. A press there says what both are: opened, that one is the only one left open; folded, neither
// is, so the other never springs open in its place. No sheet opens by itself.

import { createMemo, createSignal, flush, onSettled } from "solid-js";
import { onPaneMarks } from "../shell/viewport";

export type FootLine = "queued" | "tray";

export interface FootRoom {
  /** Whether the line's list is drawn in the foot now. */
  drawn: (line: FootLine) => boolean;
  /** Whether a press on the line would open its list there: room for one whole row. */
  fits: () => boolean;
  /** The line pressed: its list left open (drawn as the room allows), or folded; the other one's folded too, where there
   *  is no room for two. */
  press: (line: FootLine, on: boolean) => void;
  /** Folded, not by a press (its thread left, its rows gone): the other one's list stays as it is. */
  fold: (line: FootLine) => void;
}

/** `pane`: the thread's pane. `has`: whether the line is there. */
export function createFootRoom(o: { pane: () => HTMLElement | undefined; has: (line: FootLine) => boolean }): FootRoom {
  const [room, setRoom] = createSignal({ one: true, two: true }, { ownedWrite: true, equals: (a, b) => a.one === b.one && a.two === b.two });
  // The lists left open, the last one first.
  const [left, setLeft] = createSignal<readonly FootLine[]>([], { ownedWrite: true });
  const shown = createMemo((): readonly FootLine[] => {
    const open = left().filter(o.has);
    const { one, two } = room();
    return open.length > 1 && two ? open : one ? open.slice(0, 1) : [];
  });
  let was = "";
  const read = (panes: readonly Element[]) => {
    const el = o.pane();
    if (!el || !panes.includes(el)) return;
    const foot = [...el.children].find((c) => c.classList.contains("th-foot"));
    // No line there: nothing to open.
    if (!foot?.firstElementChild) return;
    const s = getComputedStyle(foot);
    // A browser that does not know the registered lengths says their sums, not a number: there is room, as there was.
    const px = (name: string) => {
      const n = parseFloat(s.getPropertyValue(name));
      return Number.isFinite(n) ? n : Infinity;
    };
    const row = parseFloat(s.getPropertyValue("--foot-row")) || 0;
    const next = { one: px("--foot-one") >= row, two: px("--foot-two") >= row };
    const says = `${next.one} ${next.two}`;
    if (says === was) return;
    was = says;
    setRoom(next);
    // Drawn now: the pane's marks were just written, and what follows measures the foot (the keys' slide, the draft's cap).
    flush();
  };
  onSettled(() => onPaneMarks(read));
  return {
    drawn: (line) => shown().includes(line),
    fits: () => room().one,
    press: (line, on) => {
      const { two } = room();
      setLeft((now) => [...(on ? [line] : []), ...(two ? now.filter((l) => l !== line) : [])]);
    },
    fold: (line) => setLeft((now) => now.filter((l) => l !== line)),
  };
}
