// The keyboard's and the mouse's Back and Forward, everywhere in the app: Cmd+[ and Cmd+] (a Mac, an iPad's keyboard), Alt
// with the left or right arrow (every keyboard), and a mouse's fourth and fifth buttons. Each runs the app's one Back (`back`, as the header's Back and an edge swipe
// do) or its Forward (`goForward`), never the browser's own on top of it. Never while words are being typed (a field,
// an editor: there Alt+Left moves by a word), while a sheet, dialog or menu is open over the screen (its own keys and
// Escape are its), nor for a key something nearer already took (`defaultPrevented`). Pure over what it is handed, so the
// tests read it with no page.

import { overlayOpen } from "./swipeBack";

export type NavKey = "back" | "forward";

/** What a key press asks of the app's history, if anything: Back, Forward, or nothing. */
export function navKeyOf(e: Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey" | "defaultPrevented"> & { isComposing?: boolean; keyCode?: number; repeat?: boolean }): NavKey | null {
  // Words being composed (an IME; Safari says so only by `keyCode` 229, as `inlineRename`'s `composing` reads it).
  if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || e.shiftKey) return null;
  // Cmd+[ / Cmd+]: by the key's place too, for a layout whose bracket sits elsewhere (`code`).
  if (e.metaKey && !e.ctrlKey && !e.altKey) {
    if (e.key === "[" || e.code === "BracketLeft") return "back";
    if (e.key === "]" || e.code === "BracketRight") return "forward";
    return null;
  }
  if (e.altKey && !e.metaKey && !e.ctrlKey) {
    if (e.key === "ArrowLeft") return "back";
    if (e.key === "ArrowRight") return "forward";
  }
  return null;
}

/** What a mouse button asks of the app's history: its fourth (`button` 3) Back, its fifth (4) Forward. With a key held, the browser's. */
export const navButtonOf = (e: Pick<MouseEvent, "button" | "defaultPrevented" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">): NavKey | null =>
  e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey ? null : e.button === 3 ? "back" : e.button === 4 ? "forward" : null;

/** Where words are typed: a field, an editor, a text box of a widget's own. */
const TYPING = 'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"]';

/** The element with the focus, through open shadow roots (a field inside a widget's own shadow root is the one typed in). */
export function deepActive(doc: { activeElement?: Element | null }): Element | null {
  let a = doc.activeElement ?? null;
  while (a?.shadowRoot?.activeElement) a = a.shadowRoot.activeElement;
  return a;
}

/**
 * Popovers that stay in the top layer without being over the screen to answer: the toast host (`kit/Toast.tsx`
 * `TOAST_HOST`, a manual popover opened once and never closed, so it would take the keys for good after the first toast),
 * the rail's tip (`Sidebar.tsx`), any tooltip, and anything hidden from a screen reader.
 */
export const PASSIVE_LAYERS = '.u-toasts, .rail-tip, [role="tooltip"], [aria-hidden="true"]';

/**
 * An open popover the member is in (`[popover]`, the top layer): a menu or a list over the screen as a sheet is. Drawn
 * (it has a box), not under a modal (`inert`), never a passive layer. False where the browser has none.
 */
function popoverOpen(doc: Pick<Document, "querySelectorAll">): boolean {
  try {
    return Array.from(doc.querySelectorAll("[popover]:popover-open")).some((el) => !el.matches?.(PASSIVE_LAYERS) && (el.getClientRects?.().length ?? 0) > 0 && !el.closest?.("[inert]"));
  } catch {
    return false;
  }
}

/**
 * Whether the key is someone else's: typing in a field (the event's own target, read through a shadow root, else the
 * focus), or a sheet, dialog, menu or popover over the screen.
 */
export function navKeyBlocked(target: EventTarget | null, doc: Pick<Document, "querySelectorAll"> & { activeElement?: Element | null }): boolean {
  const own = (target as Element | null)?.closest ? (target as Element) : null;
  for (const el of [own, deepActive(doc)]) {
    if (!el) continue;
    if (el.closest?.(TYPING) || (el as HTMLElement).isContentEditable === true) return true;
  }
  return overlayOpen(doc) !== null || popoverOpen(doc);
}

/**
 * Listens for the keys on `win` (bubbling, so a screen's own handler of the same key, nearer, takes it first and
 * `defaultPrevented` says so), and says how to stop. `paused`:
 * the app is covered (the first sync, the App lock) and takes no key.
 */
export function installNavKeys(win: Pick<Window, "addEventListener" | "removeEventListener">, doc: Pick<Document, "querySelectorAll"> & { activeElement?: Element | null }, act: { back: () => boolean; forward: () => boolean; canBack?: () => boolean; canForward?: () => boolean; paused?: () => boolean }): () => void {
  // The hold whose first press the app took: its repeats are the app's too, until the key is let go, even once the steps
  // reach the start (a browser tab's own Back would otherwise take the next repeat and leave the app).
  let held: NavKey | null = null;
  const onKey = (e: KeyboardEvent) => {
    const k = navKeyOf(e);
    // The deepest target: one retargeted out of a shadow root reads as its host.
    const target = e.composedPath?.()[0] ?? e.target;
    if (!k || act.paused?.() || navKeyBlocked(target, doc)) return;
    // A held key steps once. Its repeats: absorbed when the hold's first press was the app's; otherwise taken from the
    // browser only while the app has somewhere to go, so with nowhere (Home opened from another site) the browser's own
    // Back stays the member's.
    if (e.repeat) {
      if (held === k || (k === "back" ? act.canBack?.() : act.canForward?.()) !== false) e.preventDefault();
      return;
    }
    held = null;
    if (k === "back" ? act.back() : act.forward()) {
      held = k;
      e.preventDefault();
    }
  };
  const letGo = () => void (held = null);
  // A mouse's own Back and Forward: one step a press, taken as the button comes up, where a browser takes its own step; a
  // press it had nowhere to go for stays the browser's. In a field too (nothing is typed with them). Under a sheet, a
  // dialog or a menu it goes nowhere: neither the app nor the browser moves the screen behind it.
  let pressed: { button: number; taken: boolean } | null = null;
  const onButton = (e: MouseEvent) => {
    // `auxclick` follows the same press's `mouseup`, whoever took that one; where only the click comes, it is the press.
    if (e.type === "auxclick" && pressed?.button === e.button) {
      if (pressed.taken) e.preventDefault();
      pressed = null;
      return;
    }
    const k = navButtonOf(e);
    if (k && !act.paused?.() && (overlayOpen(doc) !== null || popoverOpen(doc) || (k === "back" ? act.back() : act.forward()))) e.preventDefault();
    if (e.type === "mouseup") pressed = { button: e.button, taken: e.defaultPrevented };
  };
  const onDown = () => void (pressed = null);
  win.addEventListener("mousedown", onDown);
  win.addEventListener("mouseup", onButton as EventListener);
  win.addEventListener("auxclick", onButton as EventListener);
  win.addEventListener("keydown", onKey as EventListener);
  win.addEventListener("keyup", letGo);
  win.addEventListener("blur", letGo);
  return () => {
    win.removeEventListener("keydown", onKey as EventListener);
    win.removeEventListener("mousedown", onDown);
    win.removeEventListener("mouseup", onButton as EventListener);
    win.removeEventListener("auxclick", onButton as EventListener);
    win.removeEventListener("keyup", letGo);
    win.removeEventListener("blur", letGo);
  };
}
