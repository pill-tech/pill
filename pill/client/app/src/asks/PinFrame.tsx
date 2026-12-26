// The box a pinned file stands in, in an ask or a notice (DELIVERABLES_UNIFIED_SPEC 11.4, 11.5): in the column, or,
// Expanded and in Compare, over the whole window. Over the window, what is behind it is inert (no tab stop, no press
// reaches it) and Escape goes back to the column: from Expanded at once, the file as it is; from Compare through the
// file's close steps first (an Office save, R-5). A menu or a dialog that is open takes Escape first. Its place in the
// column is kept meanwhile (`.akp-hold`, ask-view.css): the page behind is as long as it was, so Back finds it scrolled
// to where the reader left it (`#59658`).

import { Show, createEffect } from "solid-js";
import type { JSX } from "@solidjs/web";
import { TOAST_HOST } from "../kit/Toast";
import { composing } from "../shell/inlineRename";
import { pullAway } from "../kit/pullAway";

/**
 * What stays live beside a modal, as `Sheet` keeps it (`persistentElements`): the toasts, the app's announcer (with the
 * regions drawn as its, `[data-announcer]`), and ui-sdk's own regions on the page's body (an inserted chip said).
 */
export const KEEP_LIVE = `${TOAST_HOST}, [data-announcer], [data-ui-sdk-announcer]`;

/**
 * Makes everything but `el` and what holds it inert, up to the page's body; returns the undo. What stays live
 * (`KEEP_LIVE`) is never made inert: a sibling that holds one is gone into, and only the rest of it made inert.
 */
export function inertAround(el: HTMLElement): () => void {
  const set: Element[] = [];
  const shut = (sib: Element) => {
    if (sib.hasAttribute("inert") || sib.tagName === "SCRIPT" || sib.tagName === "STYLE" || sib.matches(KEEP_LIVE)) return;
    if (sib.querySelector(KEEP_LIVE)) {
      for (const child of sib.children) shut(child);
      return;
    }
    sib.setAttribute("inert", "");
    set.push(sib);
  };
  let node: HTMLElement | null = el;
  while (node && node !== document.body && node.parentElement) {
    for (const sib of node.parentElement.children) if (sib !== node) shut(sib);
    node = node.parentElement;
  }
  return () => {
    for (const s of set) s.removeAttribute("inert");
  };
}

/** What takes Escape before a file under it: a menu, a modal, a confirm, or a popover (never the toasts' own host). */
const OVER = '[role="menu"], [role="dialog"][aria-modal="true"], [role="alertdialog"], dialog[open], [data-slot="popover-content"][data-open]';

/**
 * Whether an Escape is someone else's than the file's in `box`, shown over what it was opened from: a toast's (or the
 * announcer's) beside it, or that of a menu, a popover or a dialog open over the file or inside it. The file's own dialog
 * (the overlay it stands in) and anything gone inert behind it do not count.
 */
export function escapeTaken(e: KeyboardEvent, box: Element | null | undefined): boolean {
  const at = e.target instanceof Element ? e.target : null;
  if (at?.closest(KEEP_LIVE)) return true;
  const frames = (el: Element) => el === box || el.contains(box ?? null);
  for (const el of document.querySelectorAll(OVER)) if (!el.closest("[inert]") && !frames(el)) return true;
  // One that closed on this very key (its own handler ran first) still holds the key's target.
  const from = at?.closest('[role="menu"], [role="dialog"][aria-modal="true"], [role="alertdialog"], dialog, [data-slot="popover-content"]');
  return !!from && !frames(from);
}

/**
 * `unsaved` and `steps`: the file's unsaved work and its close steps, for a file a finger pulls away (`onEscape` runs them
 * itself). None where leaving closes nothing: back in the column from Expanded, the file is the same mount (`#59658`).
 */
export function PinFrame(props: { placement: string; onEscape: () => void; unsaved?: () => boolean; steps?: () => Promise<boolean>; children: JSX.Element }): JSX.Element {
  let box: HTMLDivElement | undefined;
  const over = () => props.placement !== "panel" && props.placement !== "inline";
  createEffect(over, (on) => {
    if (!on || !box || typeof document === "undefined") return;
    const undo = inertAround(box);
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
      if (escapeTaken(e, box)) return;
      e.preventDefault();
      props.onEscape();
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      undo();
    };
  });
  // Over the window in place (a file an ask or a notice brings; the Deliverable Overlay has its own): a finger pulls it
  // away as Escape puts it back, the ask or the notice under it seen as it goes.
  createEffect(over, (on) => {
    const frame = box;
    if (!on || !frame || frame.closest(".dlo")) return;
    return pullAway(frame, {
      held: () => frame.querySelector<HTMLElement>("section.dlv"),
      unsaved: () => !!props.unsaved?.(),
      steps: async () => (await props.steps?.()) ?? true,
      leave: async () => {
        props.onEscape();
        // Gone once the frame is back in its column, or off the page: its close steps, run already, take no time again.
        const until = performance.now() + 100;
        while (performance.now() < until) {
          if (!frame.isConnected || !over()) return true;
          await new Promise((r) => setTimeout(r, 16));
        }
        return false;
      },
    });
  });
  return (
    <>
      <div class="akp-file" data-placement={props.placement} ref={(el) => (box = el)}>
        {props.children}
      </div>
      {/* After the file, never ahead of it: put in there, it would set off the sheets' sibling rules over the whole file (`.akp-cue-at`, AskPin.tsx). */}
      <Show when={over()}>
        <div class="akp-hold" aria-hidden="true" />
      </Show>
    </>
  );
}
