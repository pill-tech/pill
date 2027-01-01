// What Enter does in a message field. Where the only pointer is a finger (a phone, or a tablet with no trackpad or
// mouse, an iPad with a plain Bluetooth keyboard among them) there is no Shift to hold, so Enter starts a new line,
// the Send button sends, and Cmd/Ctrl+Enter sends from a hardware keyboard. Everywhere else Enter sends and Shift+Enter
// starts a new line: a desktop or a laptop with a touchscreen (its first pointer is fine), and an iPad with a Magic
// Keyboard, trackpad or mouse, which iPadOS still answers `pointer: coarse` for but `any-hover: hover`.

import { createSignal, onCleanup } from "solid-js";

const COARSE = "(pointer: coarse)";
const ANY_HOVER = "(any-hover: hover)";

/** The keys of a key event that decide whether Enter sends. */
export type EnterKeys = Pick<KeyboardEvent, "key" | "shiftKey" | "ctrlKey" | "metaKey" | "altKey" | "isComposing" | "keyCode">;

/** Whether this key press sends the message (and not a new line, a composed character or another key). */
export function shouldSubmitOnEnter(event: EnterKeys, touchOnly: boolean): boolean {
  // 229: a key the IME holds (Safari ends composition before keydown but still sends it).
  if (event.key !== "Enter" || event.isComposing || event.keyCode === 229 || event.altKey) return false;
  if (touchOnly) return Boolean(event.metaKey || event.ctrlKey);
  return !event.shiftKey;
}

/** Whether this key press queues the message for the next turn (Cmd/Ctrl+Shift+Enter): never the Enter that ends a composed word. */
export function shouldQueueOnEnter(event: EnterKeys): boolean {
  return event.key === "Enter" && event.shiftKey && (event.metaKey || event.ctrlKey) && !event.altKey && !event.isComposing && event.keyCode !== 229;
}

type MatchMedia = (query: string) => { matches: boolean };

/** Whether the only pointer is a finger: coarse, and nothing that hovers. `false` where there is no `matchMedia`. */
export function isTouchOnlyPointer(mm: MatchMedia | undefined = globalThis.matchMedia): boolean {
  if (typeof mm !== "function") return false;
  return mm(COARSE).matches && !mm(ANY_HOVER).matches;
}

/** Whether the main pointer is a finger, whatever else is attached: a tablet, with or without a mouse, trackpad or keyboard. */
export function isTouchFirstPointer(mm: MatchMedia | undefined = globalThis.matchMedia): boolean {
  return typeof mm === "function" && mm(COARSE).matches;
}

/** Whether the only pointer is a finger, following it as it changes (a trackpad joined or taken off). */
export function useTouchOnlyPointer(): () => boolean {
  const [touchOnly, setTouchOnly] = createSignal(isTouchOnlyPointer(), { ownedWrite: true });
  if (typeof matchMedia === "function") {
    const lists = [matchMedia(COARSE), matchMedia(ANY_HOVER)];
    const changed = () => setTouchOnly(isTouchOnlyPointer());
    for (const l of lists) l.addEventListener("change", changed);
    onCleanup(() => {
      for (const l of lists) l.removeEventListener("change", changed);
    });
  }
  return touchOnly;
}
