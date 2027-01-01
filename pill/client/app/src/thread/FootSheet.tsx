// A foot line's rows in a sheet (QueuedNext.tsx, Tray.tsx), where the thread has no room for one whole row in its foot
// (footRoom.ts): titled with the line's own words, the same rows, nothing else. It stays while rows remain and closes with
// the last, the focus back on the line, or on the composer once the line is gone too. What a row opens never comes up under
// it, nor a second sheet over it: it closes first (kit/sheetAway.ts).

import { createEffect, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet } from "../kit/Sheet";
import { givesWay } from "../kit/sheetAway";
import { focusNow, focusQuietly } from "../shell/focusBack";

export function FootSheet(props: {
  open: boolean;
  title: string;
  /** Its rows' keys: a focused row that leaves hands the focus on inside the sheet. */
  keys: string[];
  onClose: () => void;
  /** Where the focus goes as it closes. */
  returnTo: () => HTMLElement | null;
  children: JSX.Element;
}): JSX.Element {
  let rows: HTMLDivElement | undefined;
  // Given way: the focus goes back only until what the row opens takes it, so it is handed over once and never held there.
  let leaving = false;
  const leave = async () => {
    const to = untrack(() => props.returnTo());
    leaving = true;
    props.onClose();
    await released(to);
    leaving = false;
    if (to && focusNow(to, false)) focusQuietly(to, () => to.focus({ preventScroll: true }));
  };
  createEffect(
    () => props.open,
    (open) => (open ? givesWay(leave) : undefined),
  );
  createEffect(
    () => [props.open, props.keys.join(" ")] as const,
    ([open, keys]) => {
      if (!open) return;
      if (!keys) return void props.onClose();
      queueMicrotask(() => {
        const at = document.activeElement;
        if (rows?.isConnected && (!at || at === document.body)) rows.closest(".u-sheet")?.querySelector<HTMLElement>(".u-sheet-x")?.focus({ preventScroll: true });
      });
    },
  );
  return (
    <Sheet open={props.open && props.keys.length > 0} title={props.title} onClose={() => props.onClose()} returnTo={() => (leaving ? null : props.returnTo())} class="foot-sheet">
      <div class="foot-sheet-l" ref={(el) => (rows = el)}>
        {props.children}
      </div>
    </Sheet>
  );
}

/** Once a sheet that closed has let go of the page, which is inert under it until then. `at`: something on that page. */
function released(at: HTMLElement | null): Promise<void> {
  return new Promise((done) => {
    let left = 90;
    const step = () => {
      if (at?.closest("[inert]") && left-- > 0) requestAnimationFrame(step);
      else done();
    };
    requestAnimationFrame(step);
  });
}
