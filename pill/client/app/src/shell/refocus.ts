// The focus back on what opened a window over the page, or on what took its place. The settings' drawers and confirmations
// (settings/Overlay.tsx) and the kit's sheets (kit/Sheet.tsx) both hand it back here. A file of its own: the first screen
// has the kit's sheet, and Settings' own came with it for this alone.

import { focusNow, focusQuietly, holdUndo } from "./focusBack";

/** Settings' drawer and its confirmation: a control in one is never what opened it. */
export const OVER = ".pdr, .pcf";

/** The same control drawn again (what it said, where it was): the opener, when what the drawer did redrew it. */
function again(was: { section: string; words: string; label: string | null; tag: string }): HTMLElement | null {
  const within = was.section ? document.getElementById(was.section) : document.body;
  if (!within) return null;
  return (
    [...within.querySelectorAll<HTMLElement>(was.tag)].find((e) => !e.closest(OVER) && e.textContent?.trim() === was.words && e.getAttribute("aria-label") === was.label) ?? null
  );
}

/**
 * The cells, rows and cards around a control, nearest first: each as it is, and, when it names itself (an id, or a
 * data attribute such as `data-node="nod_…"`), how to find it again once it is drawn anew.
 */
function holdersOf(el: HTMLElement): Array<{ el: HTMLElement; sel: string | null }> {
  const out: Array<{ el: HTMLElement; sel: string | null }> = [];
  for (let at = el.parentElement; at; at = at.parentElement) {
    const name = at.getAttributeNames().find((n) => n.startsWith("data-") && n !== "data-mode" && n !== "data-slot" && n !== "data-state");
    out.push({ el: at, sel: name ? `[${name}="${CSS.escape(at.getAttribute(name) ?? "")}"]` : at.id ? `#${CSS.escape(at.id)}` : null });
    // No further than the section it is in.
    if (at.tagName === "SECTION") break;
  }
  return out;
}

/** A control to land on in the nearest cell, row or card still drawn: what a confirmed action redrew had its opener go. */
function near(holders: Array<{ el: HTMLElement; sel: string | null }>): HTMLElement | null {
  for (const h of holders) {
    const box = h.el.isConnected ? h.el : h.sel ? document.querySelector<HTMLElement>(h.sel) : null;
    if (!box || box.closest(OVER)) continue;
    const c = [...box.querySelectorAll<HTMLElement>("button:not([disabled]), a[href], [role=button]")].find((e) => !e.closest(OVER) && !e.closest("[hidden]") && e.getClientRects().length > 0);
    if (c) return c;
  }
  return null;
}

// Focus back on the opener once the page lets it: a modal keeps the page inert until its exit has played. An opener
// the action took away (Pause, once paused, is Resume) gives its place to the nearest control in its row or card.
// Tried first as soon as what closed it has run, before any key can come, so none falls on the page's body between; not
// where a focus given within the press would raise the software keyboard or open a select's menu (`focusNow`).
export function refocus(opener: HTMLElement | null, frames = 90): void {
  if (!opener) return;
  let to: HTMLElement = opener;
  const was = { section: opener.closest<HTMLElement>("[id]")?.id ?? "", words: opener.textContent?.trim() ?? "", label: opener.getAttribute("aria-label"), tag: opener.tagName.toLowerCase() };
  const holders = holdersOf(opener);
  const letGo = holdUndo(() => to);
  const tryIt = (left: number) => {
    const at = document.activeElement;
    // Redrawn while the drawer was open (a move started, then called off): the control as it is drawn now.
    if (!to.isConnected) {
      const now = again(was) ?? (frames - left > 6 || left === 0 ? near(holders) : null);
      if (now) to = now;
      else if (left > 0) return void requestAnimationFrame(() => tryIt(left - 1));
      else return letGo();
    }
    // Done, or the person has moved on to something else.
    if (at === to) return letGo(), void requestAnimationFrame(() => keep(120));
    if (at instanceof HTMLElement && at !== document.body && !at.closest(OVER)) return letGo();
    if (!to.closest("[inert]")) focusQuietly(to, () => to.focus());
    if (document.activeElement !== to && left > 0) return void requestAnimationFrame(() => tryIt(left - 1));
    letGo();
    if (document.activeElement === to) requestAnimationFrame(() => keep(120));
  };
  // Landed before the action's answer redrew the row: when that takes the control away, focus moves on with it.
  const keep = (left: number) => {
    const at = document.activeElement;
    if (at && at !== document.body && at !== to) return;
    if (!to.isConnected) {
      const now = again(was) ?? near(holders);
      if (now) now.focus();
      return;
    }
    if (left > 0) requestAnimationFrame(() => keep(left - 1));
  };
  queueMicrotask(() => {
    if (focusNow(to)) to.focus();
    requestAnimationFrame(() => tryIt(frames));
  });
}
