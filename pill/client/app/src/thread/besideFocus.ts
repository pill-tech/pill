// The focus of a file beside a thread (ThreadLayout.tsx's FileFrame), which every way of closing it shares: its `×` takes it
// out of the store and the frame goes with it, as with Escape, the scrim and the lineage. Over the pane, the rest of the
// pane is inert and the focus is in the file; once it goes, the focus is back on what opened the first of them, or on the
// foot line that stood for it. Beside the pane the thread is the reader's as much as the file is: nothing is taken there.

import { HOST_SLOT, SHARED_BOX } from "../deliverables/sharedNames";
import { focusLost, focusSpot, giveFocusBack, raisesKeyboard, type FocusSpot } from "../shell/focusBack";
import { pageFocus } from "./parked";

/** What a file was opened from. `line`: the foot's own line over it (Queued, the background group), should its row go. */
export interface Opener {
  spot: FocusSpot;
  line: string | null;
  /** A control of the file itself, on its way in from Expanded: nothing in the thread is known to have opened it. */
  inFile: boolean;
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

// The button last pressed, should a press leave the focus elsewhere: Safari focuses no button it is pressed on (as
// settings/Overlay.tsx has it). Only while it is the last thing done: any other press or key lets go of it, but for one
// in a menu or a sheet, which that button opened, on the way to the file.
let pressed: HTMLElement | null = null;
const OPENED = '[role="menu"], [role="dialog"], [role="alertdialog"], dialog, [data-slot="popover-content"]';
if (typeof document !== "undefined" && typeof document.addEventListener === "function") {
  const on = (e: Event) => {
    const at = e.target instanceof Element ? e.target : null;
    if (at?.closest(OPENED)) return;
    const by = e.type === "click" ? at?.closest<HTMLElement>("button, [role=button], a[href]") : null;
    pressed = by && !by.closest(".dlp") ? by : null;
  };
  for (const type of ["pointerdown", "keydown", "click"]) document.addEventListener(type, on, true);
}

/**
 * What a file opens from: what has the focus, or the button just pressed where the press left the focus on nothing, on
 * a part round it, or in words it could not go back to without raising the software keyboard. None where there is
 * neither, or the focus is in the file before this one. Back from Expanded at its own address the focus is in the file's
 * shared surface, in no frame yet: said so (`inFile`).
 */
export function openerNow(): Opener | null {
  const on = pageFocus() as HTMLElement | null;
  const at = on && on !== document.body && !on.closest(".dlp, [inert]") ? on : null;
  const by = usable(pressed) && (!at || at.contains(pressed) || raisesKeyboard(at)) ? pressed : at;
  if (!by) return null;
  return { spot: focusSpot(by)!, line: LINES.find(([section]) => by.closest(section))?.[1] ?? null, inFile: !!by.closest(`.${SHARED_BOX}`) };
}

/**
 * Keeps `at` for the file now in `pane`: the first one's stands, unless this one was pressed in the thread beside it. A
 * control of the file itself stands for no opener: it takes no one's place, and any opener takes its.
 */
export function keepOpener(pane: Element, at: Opener | null): void {
  const kept = openers.get(pane);
  if (at && (!kept || (!at.inFile && (kept.inFile || pane.contains(at.spot.el))))) openers.set(pane, at);
}

/** Lets go of what was kept for `pane`: its file was closed while the pane was out of sight, so nothing goes back to it. */
export function dropOpener(pane: Element): void {
  openers.delete(pane);
}

const usable = (el: HTMLElement | null): el is HTMLElement => !!el?.isConnected && el.getClientRects().length > 0 && !el.closest("[inert], [data-parked]");

// Each message box's own way to say that it has the focus with no one's hand on it (`data-autofocused`), and to take that
// back at the first touch: the composer's (Composer.tsx's `markAutoFocused`), by its box.
const untouched = new WeakMap<Element, () => void>();
/** `mark` says of `box` (a composer's) that it was given the focus and is untouched: run as `besideGone` gives it. */
export function marksUntouched(box: Element, mark: () => void): void {
  untouched.set(box, mark);
}

/**
 * Once a file's frame has gone from `pane`: the focus back to its opener, if it went with the file. Never while another
 * file stands in its place or the pane is out of sight or gone, nor from where the reader has put it since, nor where it
 * would raise the software keyboard (`giveFocusBack`). Nothing known to have opened it, the focus stays on nothing, but
 * for `overEmpty`: it lay over a thread with nothing in it yet (drawn with its file already there), and the message box
 * has it. With a mouse for its first pointer that box would have taken it on its own, were it not for the file. A tablet
 * with a trackpad is a finger's first, so there it never does (`mayAutoFocusPointer`, Composer.tsx): it has the focus here
 * all the same, for the keys at hand, and quietly (`focusQuietly`), as any field given it back. A finger's screen with no
 * such pointer gives it none.
 *
 * The message box standing in for an opener (none known, one in the file, one gone) is no one's typing until touched, and
 * says so as one that took the focus on its own does (`marksUntouched`); the words a file was opened from are taken for
 * the member's, and say nothing.
 */
export function besideGone(pane: Element, overEmpty = false): void {
  if (!pane.isConnected || pane.closest("[data-parked]") || pane.querySelector(":scope > .dlp")) return;
  const from = openers.get(pane);
  openers.delete(pane);
  // The shared surface may be parked with the focus still in it, inert: that is no one's.
  if (!(from || overEmpty) || !(focusLost() || document.activeElement!.closest("[inert]"))) return;
  if (from && !from.inFile && usable(from.spot.el)) return giveFocusBack(from.spot);
  const line = from?.line ? pane.querySelector<HTMLElement>(from.line) : null;
  if (usable(line)) return line.focus({ preventScroll: true });
  const words = pane.querySelector<HTMLElement>(WORDS);
  if (!usable(words)) return;
  const box = words.closest("form.comp");
  giveFocusBack({ el: words, caret: null, byKey: !!from?.spot.byKey }, () => box && untouched.get(box)?.());
}

/**
 * The focus into `box` (a file over the pane), unless something in it has it already (a step's button, the file's name).
 * `stood`: it stood beside the pane until now (a window narrowed, Expanded): then only a focus that is lost or in the
 * pane it covers comes along, never one the reader has elsewhere (the other pane's words, the divider, the sidebar).
 */
export function focusInto(box: HTMLElement, stood = false): void {
  const take = () => {
    const at = document.activeElement;
    if (box.contains(at) || (stood && !focusLost() && !box.parentElement?.contains(at))) return;
    box.focus({ preventScroll: true });
  };
  // The file on its way in from Expanded (sharedSurface.tsx) with the focus in it: this frame's effect runs before its slot
  // claims the surface. Taken now, the box being typed in would hear a `blur`, keep its words and close. Looked at again
  // once the surface is in: a move that dropped the focus (no `moveBefore`), or another file's, leaves it to the frame.
  if (!box.contains(document.activeElement) && document.activeElement?.closest(`.${SHARED_BOX}`) && box.querySelector(`.${HOST_SLOT}`)) return queueMicrotask(() => void (box.isConnected && take()));
  take();
}

// How many panels hold each part of a pane inert: one that steps aside as another comes up never frees what that one holds.
const holds = new WeakMap<Element, number>();

/**
 * Whether `el` is in a part of a pane held inert under a file. The thread's words, still waiting to take the focus on
 * their own (Composer.tsx's `autoFocus`), give up there: once the file goes, `besideGone` says whose the focus is.
 */
export function underFile(el: Element): boolean {
  for (let n = el.closest("[inert]"); n; n = n.parentElement?.closest("[inert]") ?? null) if (holds.has(n)) return !!n.parentElement?.querySelector(":scope > .dlp");
  return false;
}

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
