// Find in a doc, shared by every screen that finds in what it drew (a thread, a Wiki doc, a file): the platform's key
// (⌘F on a Mac, an iPad or an iPhone; Ctrl+F elsewhere), which of the screens shown takes it, and the count and step
// every Find bar reads alike. Pure but for the DOM it is handed, so it is tested with no page.

import { paneOwnsKey } from "../thread/paneScope";

type KeyLike = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">;

/** This device is a Mac (or an iPad or iPhone with a keyboard): its Find is ⌘F, and Ctrl+F stays the field's own key. */
export const onMac = (): boolean => typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.userAgent);

/** Whether a key press opens Find: ⌘F on a Mac, Ctrl+F elsewhere, with neither Option/Alt nor Shift held. */
export function isPlatformFindKey(e: KeyLike, mac = onMac()): boolean {
  if (e.key !== "f" && e.key !== "F") return false;
  if (e.altKey || e.shiftKey) return false;
  return mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}

/** The key Find answers to, as a menu or a tooltip says it. */
export const findKeyLabel = (mac = onMac()): string => (mac ? "⌘F" : "Ctrl+F");

/** The screens that find in what they drew mark their root so: `data-find-host`, and `data-find-active="false"` while they cannot. */
export const FIND_HOST = "[data-find-host]";
/** A file's frame beside or over its thread (ThreadLayout.tsx): in the thread's root, round the file's own. */
const FILE_FRAME = ".dlp";
/** What sits over everything else: a dialog, a modal, a file's overlay. */
const OVER = '[role="dialog"],[aria-modal="true"],.dlv-ov';

/** A screen that finds and is shown now: on the page, drawn, not switched off, and not under an inert or hidden part. */
export function isActiveFindHost(el: Element | null | undefined): el is HTMLElement {
  if (!el || !(el as HTMLElement).isConnected) return false;
  const h = el as HTMLElement;
  if (!h.hasAttribute("data-find-host")) return false;
  if (h.dataset?.findActive === "false") return false;
  // `offsetParent` is null for what is not drawn (`display: none` up the tree); a fixed element has none either, so
  // its own box is asked then.
  if (h.offsetParent === null && !(typeof getComputedStyle === "function" && getComputedStyle(h).position === "fixed" && h.getClientRects().length > 0)) return false;
  if (h.closest('[inert],[aria-hidden="true"]')) return false;
  return true;
}

/** The file over the thread at `host` (upright on a tablet, a phone, Expanded in place): the thread behind it is inert. */
const coveredBy = (host: Element): Element | null => [...host.children].find((e) => e.matches(FILE_FRAME) && ["over", "expanded"].includes((e as HTMLElement).dataset.mode ?? "")) ?? null;

/**
 * The screen ⌘F belongs to now: the one the focus is in, else the topmost over the rest, else the first shown in the
 * split pane the member is in (or in no pane), a file over its thread standing for it.
 */
export function findKeyOwner(target: EventTarget | null | undefined, doc: Document | null = typeof document !== "undefined" ? document : null): HTMLElement | null {
  if (!doc) return null;
  const t = typeof Element !== "undefined" && target instanceof Element ? target : null;
  // The focus in a screen that finds: the nearest such screen that can take it. On a file's frame, it is in that file: a
  // file over its thread has the focus there as it opens, and as its words are pressed.
  if (t && t !== doc.body && t !== doc.documentElement) {
    const near = `${FIND_HOST},${FILE_FRAME}`;
    for (let at: Element | null = t.closest(near); at; at = at.parentElement?.closest(near) ?? null) {
      const host = at.matches(FILE_FRAME) ? at.querySelector(FIND_HOST) : at;
      if (isActiveFindHost(host)) return host;
    }
  }
  const hosts = [...doc.querySelectorAll<HTMLElement>(FIND_HOST)].filter((h) => isActiveFindHost(h));
  if (!hosts.length) return null;
  // Nothing focused there: what stands over the rest (a dialog, a file's overlay) first, the last drawn on top.
  const over = hosts.filter((h) => !!h.closest(OVER));
  if (over.length) return over[over.length - 1]!;
  const first = hosts.find((h) => paneOwnsKey(h, { target: t }));
  const file = first && coveredBy(first);
  if (!file) return first ?? null;
  // A file that cannot be searched leaves the key to the browser: the thread's own bar would open behind it.
  const host = file.querySelector(FIND_HOST);
  return isActiveFindHost(host) ? host : null;
}

/**
 * Whether the screen at `root` takes this ⌘F: it can find now (`active`) and is the one `findKeyOwner` names for the
 * press's target. One screen answers each press, so the browser's own Find never opens beside a screen's.
 */
export function ownsFindKey(root: Element | null | undefined, target: EventTarget | null | undefined, active = true): boolean {
  if (!active || !root || !isActiveFindHost(root)) return false;
  return findKeyOwner(target, root.ownerDocument) === root;
}

/** The most matches counted: past it the count reads `1000+`. */
export const FIND_CAP = 1000;

/** The count every Find bar shows: `""` before anything is typed, `0 / 0` for none, `3 / 18`, `3 / 1000+` past the cap. */
export function formatFindCount(at: number, total: number, query: string, cap = FIND_CAP): string {
  if (!query.trim()) return "";
  if (total <= 0) return "0 / 0";
  const i = Math.min(Math.max(at, 0), total - 1) + 1;
  return `${i} / ${total >= cap ? `${cap}+` : total}`;
}

/** The next match's index (`dir` 1 down the doc, -1 up it), round the ends; 0 when there are none. */
export function stepFindIndex(at: number, total: number, dir: 1 | -1): number {
  if (total <= 0) return 0;
  return (((at + dir) % total) + total) % total;
}
