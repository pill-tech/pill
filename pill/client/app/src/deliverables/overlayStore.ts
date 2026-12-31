// What the Deliverable Overlay shows (`DeliverableOverlay.tsx`): one file at a time, over whatever screen opened it (an
// ask, a thread, a wiki page), in the same Deliverable Surface every other file opens in. Kept apart from the host so
// the openers (`files/threadFile.ts`, an ask's attachments, a page's pictures) need no page to be tested.

import { createSignal } from "solid-js";
import type { DeliverableTarget } from "./DeliverableView";
import type { DeliverableNoteSink } from "./noteSinkBridge";
import { sheetAway } from "../kit/sheetAway";
import { focusSpot, type FocusSpot } from "../shell/focusBack";
import { captureOrigin, collapseGhost, dropOrigin, peekOriginElement, shrinkTarget } from "../shell/spatialTransition";

/** Where a file is among several shown together (a gallery's), and how to open another of them in its place. */
export type OverlayNav = { at: number; of: number; go: (at: number) => void };

/** The surfaces the overlay opens over: what the file's More offers follows it. */
export type OverlayContext = "ask" | "thread" | "files" | "page";

export interface OverlayRequest {
  target: DeliverableTarget;
  /** Where notes on it go (an ask's answer, a thread's draft); none: it is only viewed. */
  noteSink?: DeliverableNoteSink | null;
  /** One of several: the bar steps through them. */
  nav?: OverlayNav | null;
  /** What it is called on screen, when its name is an address or a path. */
  title?: string | null;
  /** Its type, when its name has no ending that says (an untyped file whose asker said). */
  mime?: string | null;
  context?: OverlayContext;
  /** Run once it closes however (or another is opened in its place): its opener lets go of what it made for it. */
  onClosed?: () => void;
  /** Run by Done, after notes went on a draft that is not on screen (a new discussion's). */
  after?: () => void;
}

/** What is open now, numbered so a file opened in another's place is mounted anew. */
export interface OverlayOpen extends OverlayRequest {
  seq: number;
  /** What opened the first of them (a chip, a picture): focus goes back to it once the overlay closes, however many
   * were opened in its place since (a gallery's Next). */
  opener: HTMLElement | null;
  /** `opener` as it stood then: its caret, and whether a key opened it (`giveFocusBack`). */
  back: FocusSpot | null;
  /** What its silhouette shrinks back onto as it closes (the card it was opened from, else `opener`), held weakly and
   * this open's own: a file open in the Side Panel under it keeps its own (Wave N9b follow-up). */
  shrinkEl?: WeakRef<Element> | null;
}

const weakly = (el: Element | null | undefined): WeakRef<Element> | null => (el && typeof WeakRef !== "undefined" ? new WeakRef(el) : null);

const [shown, setShown] = createSignal<OverlayOpen | null>(null, { ownedWrite: true });
// What is open now, as set (a signal's write is seen by its readers only once flushed).
let current: OverlayOpen | null = null;
let seq = 0;

/** The overlay's box as it stands, read before it goes (it closes at once; its silhouette shrinks back in its place). */
function overlayBox(): DOMRect | null {
  if (typeof document === "undefined") return null;
  const el = document.querySelector(".dlo");
  return el ? el.getBoundingClientRect() : null;
}

function show(next: OverlayOpen | null, landed = false): void {
  const was = current;
  // Closed (not one opened in its place): a silhouette shrinks from where it stood back onto what opened it, as it is
  // taken off at once (Wave N9b). Nothing waits on it: focus goes back as it always did.
  if (was && !next && !landed) {
    try {
      // The opener stands under the closing overlay's own `inert` (its `PinFrame`) in this moment: drawn is enough.
      collapseGhost(overlayBox(), shrinkTarget(was.shrinkEl?.deref()) ?? shrinkTarget(was.opener));
    } catch {
      // A silhouette that could not be drawn never keeps the overlay open.
    }
  }
  current = next;
  setShown(next);
  if (was && was !== next) {
    try {
      was.onClosed?.();
    } catch {
      // An opener's own clean-up never keeps the next file from showing.
    }
  }
}

/** What has focus now, when it is outside the overlay (what is behind it is inert, so it never has focus there). */
function focusedOpener(): HTMLElement | null {
  if (typeof document === "undefined") return null;
  const a = document.activeElement;
  return typeof HTMLElement !== "undefined" && a instanceof HTMLElement && a !== document.body && !a.closest(".dlo") ? a : null;
}

/** Opens a file in the overlay, in place of any open now (keeping the first one's opener). Null when a sheet it was
 * opened from stands in its way: it opens once that has closed. */
export function openDeliverableOverlay(req: OverlayRequest): OverlayOpen | null {
  const away = sheetAway();
  if (away) {
    void away.then(() => openDeliverableOverlay(req));
    return null;
  }
  const opener = current ? current.opener : focusedOpener();
  const open: OverlayOpen = { ...req, seq: ++seq, opener, back: current ? current.back : focusSpot(opener) };
  // Opened afresh, it grows from what opened it (a card that said so first keeps its say), and shrinks back onto that
  // as it closes: noted on this open alone, the origin left for the overlay to take as it mounts. One opened in
  // another's place (a gallery's Previous or Next) is there at once, and closes onto the first one's.
  if (current) {
    dropOrigin();
    open.shrinkEl = current.shrinkEl ?? null;
  } else {
    captureOrigin(open.opener, { keep: true });
    open.shrinkEl = weakly(peekOriginElement() ?? open.opener);
  }
  show(open);
  return open;
}

/**
 * How many times the overlay has been opened so far: an opener that waits (a picture pressed while still read) opens
 * only if no other file was opened in the meantime, never in place of one the member is in.
 */
export const overlaysOpened = (): number => seq;

/**
 * Closes the overlay: the one named only while it is the one open (a slow close never closes a newer one). `landed`: a
 * finger has carried it back to what opened it already, or the screen that holds that is left, so no silhouette shows it
 * going there.
 */
export function closeDeliverableOverlay(which?: OverlayOpen | null, how: { landed?: boolean } = {}): void {
  if (which && current !== which) return;
  show(null, how.landed);
}

/** The file the overlay shows now. */
export const overlayShown = shown;

/** Whether the overlay shows anything now (read outside a reactive scope). */
export function overlayOpen(): boolean {
  return current !== null;
}

/**
 * A picture already drawn on this device by its `data:` address (a kept picture, an SVG, a diagram), as a file of its
 * own: its bytes decoded here, never fetched (`connect-src` takes no `data:` or `blob:` address).
 */
export function blobOfDataUrl(url: string): Blob | null {
  const m = /^data:([^;,]*)((?:;[^;,]*)*?)(;base64)?,(.*)$/s.exec(url);
  if (!m) return null;
  const type = (m[1] || "application/octet-stream").toLowerCase();
  try {
    if (m[3]) {
      const bin = atob(m[4]!.replace(/\s+/g, ""));
      const out = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
      return new Blob([out], { type });
    }
    return new Blob([decodeURIComponent(m[4]!)], { type });
  } catch {
    return null;
  }
}
