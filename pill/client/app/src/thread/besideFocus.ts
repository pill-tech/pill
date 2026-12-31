// The focus of a file beside a thread (ThreadLayout.tsx's FileFrame), which every way of closing it shares: its `×` takes it
// out of the store and the frame goes with it, as with Escape, the scrim and the lineage. Over the pane, the rest of the
// pane is inert and the focus is in the file; once it goes, the focus is back on what opened the first of them, or on the
// foot line that stood for it. Beside the pane the thread is the reader's as much as the file is: nothing is taken there.

import { focusLost, focusSpot, giveFocusBack, type FocusSpot } from "../shell/focusBack";
import { pageFocus } from "./parked";

/** What a file was opened from. `line`: the foot's own line over it (Queued, the background group), should its row go. */
export interface Opener {
  spot: FocusSpot;
  line: string | null;
}

/** The foot's lines, whose rows come and go: the section, and its button. */
const LINES = [
  [".th-qnext", ".th-qnext-h"],
  [".tray", ".tray-h"],
] as const;
const WORDS = ".cmp [contenteditable='true'], .cmp textarea";

// By pane, not by frame: a second file in the first's place is a frame of its own, and a pane out of sight lets go of its
// frame and draws it again as it comes back. Both close onto what opened the first.
const openers = new WeakMap<Element, Opener>();

/** What has the focus now, as what a file opens from: none where nothing has, or where it is in the file before this one. */
export function openerNow(): Opener | null {
  const at = pageFocus() as HTMLElement | null;
  if (!at || at === document.body || at.closest(".dlp, [inert]")) return null;
  return { spot: focusSpot(at)!, line: LINES.find(([section]) => at.closest(section))?.[1] ?? null };
}

/** Keeps `at` for the file now in `pane`: the first one's stands, unless this one was pressed in the thread beside it. */
export function keepOpener(pane: Element, at: Opener | null): void {
  if (at && (!openers.has(pane) || pane.contains(at.spot.el))) openers.set(pane, at);
}

const usable = (el: HTMLElement | null): el is HTMLElement => !!el?.isConnected && el.getClientRects().length > 0 && !el.closest("[inert], [data-parked]");

/**
 * Once a file's frame has gone from `pane`: the focus back to its opener, if it went with the file. Never while another
 * file stands in its place or the pane is out of sight or gone, nor from where the reader has put it since, nor where it
 * would raise the software keyboard (`giveFocusBack`).
 */
export function besideGone(pane: Element): void {
  if (!pane.isConnected || pane.closest("[data-parked]") || pane.querySelector(":scope > .dlp")) return;
  const from = openers.get(pane);
  openers.delete(pane);
  // The shared surface may be parked with the focus still in it, inert: that is no one's.
  if (!from || !(focusLost() || document.activeElement!.closest("[inert]"))) return;
  if (usable(from.spot.el)) return giveFocusBack(from.spot);
  const line = from.line ? pane.querySelector<HTMLElement>(from.line) : null;
  if (usable(line)) return line.focus({ preventScroll: true });
  const words = pane.querySelector<HTMLElement>(WORDS);
  if (usable(words)) giveFocusBack({ el: words, caret: null, byKey: from.spot.byKey });
}

/**
 * The focus into `box` (a file over the pane), unless something in it has it already (a step's button, the file's name).
 * `stood`: it stood beside the pane until now (a window narrowed, Expanded): then only a focus that is lost or in the
 * pane it covers comes along, never one the reader has elsewhere (the other pane's words, the divider, the sidebar).
 */
export function focusInto(box: HTMLElement, stood = false): void {
  const at = document.activeElement;
  if (box.contains(at) || (stood && !focusLost() && !box.parentElement?.contains(at))) return;
  box.focus({ preventScroll: true });
}

// How many panels hold each part of a pane inert: one that steps aside as another comes up never frees what that one holds.
const holds = new WeakMap<Element, number>();

/** Makes everything in the pane but `box` and a scrim inert, what is drawn there meanwhile too; returns the undo. */
export function coverPane(box: HTMLElement): () => void {
  const pane = box.parentElement;
  if (!pane) return () => {};
  const mine = new Set<Element>();
  const cover = () => {
    for (const el of pane.children) {
      if (el === box || mine.has(el) || el.classList.contains("lnp-scrim") || (el.hasAttribute("inert") && !holds.has(el))) continue;
      mine.add(el);
      holds.set(el, (holds.get(el) ?? 0) + 1);
      el.setAttribute("inert", "");
    }
  };
  cover();
  const seen = typeof MutationObserver === "undefined" ? null : new MutationObserver(cover);
  seen?.observe(pane, { childList: true });
  return () => {
    seen?.disconnect();
    for (const el of mine) {
      const left = holds.get(el)! - 1;
      if (left > 0) holds.set(el, left);
      else {
        holds.delete(el);
        el.removeAttribute("inert");
      }
    }
  };
}
