// The live picture of a desktop as something a person drives (`CuaPreview.tsx`, taken over in the enlarged view): the
// mouse, the keys, the paste and the fingers on it, each told to the machine as `cuaInput.ts` says it, at the point of the
// picture it was on. One element laid over the picture, hearing nothing but while it is driven.
//
// Built as a cloud sandbox's screen is (`vnc/screen.ts`): the same field takes the keys (a phone's keyboard types into it),
// the same reader of fingers (`vnc/touch.ts`), and every key pressed there is the machine's alone (`machineKeys.ts`). The way
// out by keyboard is Shift and Escape; Escape alone is the machine's.

import { createEffect, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { CuaHumanInput } from "@pill/sync";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import { containRect, normPoint } from "./cua";
import type { Frame } from "./cua";
import { FINGER_NOTCH, WHEEL_NOTCH, createHands, keyInput } from "./cuaInput";
import { toast } from "../kit/Toast";
import { dragStarted } from "./liveSession";
import { holdKeys } from "./machineKeys";
import { typedInto } from "./vnc/keys";
import { WHOLE, createTouch, heldIn, zoomAt } from "./vnc/touch";
import type { Finger, View } from "./vnc/touch";

export interface CuaScreenOptions {
  /** A person drives it here, in the enlarged view, over a picture that draws. */
  driving: Accessor<boolean>;
  frame: Accessor<Frame | null>;
  /** The picture as it is drawn now. */
  img: () => HTMLImageElement | null | undefined;
  /** The screen's name, for a reader. */
  label: Accessor<string>;
  /** The machine runs macOS. */
  toMac: Accessor<boolean>;
  /** This device's keyboard is a Mac's. */
  mac: boolean;
  send: (event: CuaHumanInput) => void;
  /** Shift and Escape were pressed. */
  leaves: () => void;
}

export interface CuaScreen {
  /** Laid over the picture. */
  host: HTMLElement;
  /** Gives the screen the keys. */
  focus: () => void;
  /** Gives it the keys, with a phone's keyboard raised or put away. */
  keyboard: (up: boolean) => void;
}

/** What a phone's keyboard finds in the field it types into, so its Backspace always has something to take. */
const FILL = "_".repeat(48);
/** Two taps this close, in time and in px, are a double one: a finger's `TouchEvent` counts none. */
const DOUBLE_TAP_MS = 350;
const DOUBLE_TAP_PX = 24;

export function createCuaScreen(o: CuaScreenOptions): CuaScreen {
  const host = document.createElement("div");
  host.className = "cua-drive";
  const field = document.createElement("textarea");
  field.className = "lsp-vnc-keys";
  for (const [k, v] of Object.entries({ autocapitalize: "off", autocomplete: "off", autocorrect: "off", spellcheck: "false", inputmode: "none", rows: "1" })) field.setAttribute(k, v);
  host.append(field);
  const driven = () => untrack(o.driving);
  const after = (ms: number, fn: () => void) => {
    const timer = setTimeout(fn, ms);
    return () => clearTimeout(timer);
  };
  const hands = createHands({ send: (event) => driven() && o.send(event), after, toMac: () => untrack(o.toMac) });

  // ── Where on the picture ──
  /** The point of the picture under (`x`, `y`) of the page: none off it, or where there is no picture to point at. */
  const pointAt = (x: number, y: number, held = false) => {
    const frame = untrack(o.frame);
    const img = o.img();
    return frame && img ? normPoint({ x, y }, containRect(img.getBoundingClientRect(), frame), held) : null;
  };

  // ── The view, zoomed by a finger ──
  let view: View = WHOLE;
  const box = () => host.getBoundingClientRect();
  /** The picture's own place on the stage, unzoomed: the stage is the larger. */
  const place = () => {
    const img = o.img();
    return img ? { x: img.offsetLeft - host.offsetLeft, y: img.offsetTop - host.offsetTop, width: img.offsetWidth, height: img.offsetHeight } : undefined;
  };
  const show = (next: View) => {
    view = next;
    const img = o.img();
    if (!img) return;
    img.style.transformOrigin = next.zoom === 1 ? "" : `${host.offsetLeft - img.offsetLeft}px ${host.offsetTop - img.offsetTop}px`;
    img.style.transform = next.zoom === 1 ? "" : `translate(${next.x}px,${next.y}px) scale(${next.zoom})`;
  };

  // ── The keys ──
  const keys = () => ({ mac: o.mac, toMac: untrack(o.toMac) });
  let was = FILL;
  const refill = () => {
    field.value = was = FILL;
    field.setSelectionRange(FILL.length, FILL.length);
  };
  const notice = (text: string) => void toast({ id: "cua-input", text, icon: "i-warn" });
  const type = (text: string) => void (hands.type(text) || notice(t("thread.cua.pasteTooLong")));
  const say = (event: CuaHumanInput) => (event.kind === "type_text" ? type(event.text) : hands.say(event));
  const hears = (e: KeyboardEvent) => {
    // A key a composition takes, and a phone's keyboard's, which names none: read from the field as they write (`input`).
    if (e.type !== "keydown" || e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape" && e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) {
      e.preventDefault();
      hands.flush();
      return o.leaves();
    }
    // Theirs to paste: the browser gives the clipboard to this press alone (`paste`).
    if (e.key.toLowerCase() === "v" && !e.altKey && !e.shiftKey && (o.mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) return;
    const event = keyInput({ key: e.key, code: e.code, metaKey: e.metaKey, altKey: e.altKey, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altGraph: e.getModifierState("AltGraph") }, keys());
    // A dead key, and what starts a composition, are the page's to make a character of.
    if (!event && (e.key === "Dead" || e.key === "Process" || e.key === "Unidentified")) return;
    e.preventDefault();
    if (event) say(event);
  };
  field.addEventListener("paste", (e) => {
    e.preventDefault();
    if (!driven()) return;
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (text) type(text);
    // Nothing of this device's to paste: the machine pastes its own.
    else say(keyInput({ key: "v", code: "KeyV", metaKey: o.mac, ctrlKey: !o.mac }, keys())!);
  });
  const wrote = () => {
    const { back, text } = typedInto(was, field.value);
    was = field.value;
    for (let i = 0; i < back; i++) hands.say({ kind: "press_key", key: "backspace" });
    // A phone's Return is a line's end here, and a key there.
    text.split("\n").forEach((line, i) => {
      if (i) hands.say({ kind: "press_key", key: "enter" });
      type(line);
    });
  };
  field.addEventListener("input", (e) => {
    if (!driven()) return refill();
    wrote();
    if (!(e as InputEvent).isComposing) refill();
  });
  field.addEventListener("compositionend", () => {
    if (driven()) wrote();
    refill();
  });
  field.addEventListener("blur", () => {
    hands.flush();
    field.setAttribute("inputmode", "none");
  });
  const focus = () => {
    if (host.isConnected) field.focus({ preventScroll: true });
  };

  // ── The mouse ──
  let pressed: { x: number; y: number; at: { x: number; y: number }; moved: boolean } | null = null;
  const heldKeys = (e: MouseEvent): string[] => {
    const { mac, toMac } = keys();
    const command = mac && !toMac ? "ctrl" : "cmd";
    return [...new Set([e.ctrlKey && "ctrl", e.metaKey && command, e.altKey && "alt", e.shiftKey && "shift"].filter((m): m is string => !!m))];
  };
  host.addEventListener("mousedown", (e) => {
    if (!driven()) return;
    e.preventDefault();
    focus();
    const at = pointAt(e.clientX, e.clientY);
    pressed = at && e.button === 0 ? { x: e.clientX, y: e.clientY, at, moved: false } : null;
    if (!at || e.button === 0) return;
    const modifiers = heldKeys(e);
    if (e.button === 1 || e.button === 2) hands.say({ kind: "click", ...at, button: e.button === 2 ? "right" : "middle", count: 1, ...(modifiers.length ? { modifiers } : {}) });
  });
  const move = (e: MouseEvent) => {
    if (pressed && dragStarted(e.clientX - pressed.x, e.clientY - pressed.y)) pressed.moved = true;
  };
  // On the window: a drag may end off the picture.
  const up = (e: MouseEvent) => {
    const from = pressed;
    if (!from || e.button !== 0) return;
    pressed = null;
    if (!driven()) return;
    if (!from.moved) return hands.click(from.at, Math.max(1, e.detail), heldKeys(e));
    const to = pointAt(e.clientX, e.clientY, true);
    if (to) hands.say({ kind: "drag", x1: from.at.x, y1: from.at.y, x2: to.x, y2: to.y });
  };
  host.addEventListener("contextmenu", (e) => void (driven() && e.preventDefault()));
  host.addEventListener(
    "wheel",
    (e) => {
      if (!driven()) return;
      e.preventDefault();
      const at = pointAt(e.clientX, e.clientY);
      if (!at) return;
      const notch = e.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? WHEEL_NOTCH : e.deltaMode === WheelEvent.DOM_DELTA_LINE ? 3 : 1;
      hands.scroll(at, e.deltaX / notch, e.deltaY / notch);
    },
    { passive: false },
  );

  // ── The fingers ──
  let tapped = { at: 0, x: 0, y: 0 };
  let scrolled = { x: 0, y: 0 };
  let dragged: { x: number; y: number } | null = null;
  const touch = createTouch({
    zoomed: () => view.zoom > 1,
    after,
    say(w) {
      if (w.kind === "pan") return show(heldIn({ ...view, x: view.x + w.dx, y: view.y + w.dy }, box(), place()));
      if (w.kind === "zoom") {
        const b = box();
        return show(zoomAt(view, w.by, { x: w.x - b.left, y: w.y - b.top }, w, b, place()));
      }
      const at = pointAt(w.x, w.y);
      if (w.kind === "tap") {
        const now = Date.now();
        const twice = now - tapped.at < DOUBLE_TAP_MS && Math.hypot(w.x - tapped.x, w.y - tapped.y) < DOUBLE_TAP_PX;
        tapped = { at: twice ? 0 : now, x: w.x, y: w.y };
        if (at) hands.click(at, twice ? 2 : 1);
      } else if (w.kind === "press") {
        if (at) hands.say({ kind: "click", ...at, button: "right", count: 1 });
      } else if (w.kind === "scroll") {
        if (w.phase === "start") scrolled = { x: 0, y: 0 };
        // What is under the fingers goes with them, as on the device's own screen.
        else if (at) hands.scroll(at, (scrolled.x - w.dx) / FINGER_NOTCH, (scrolled.y - w.dy) / FINGER_NOTCH);
        scrolled = { x: w.dx, y: w.dy };
      } else if (w.kind === "drag") {
        if (w.phase === "start") dragged = at;
        else if (w.phase === "end" && dragged) {
          const to = pointAt(w.x, w.y, true);
          if (to) hands.say({ kind: "drag", x1: dragged.x, y1: dragged.y, x2: to.x, y2: to.y });
          dragged = null;
        }
      }
    },
  });
  const fingers = (e: TouchEvent) => {
    if (!driven()) return;
    // Never the mouse a browser makes of a tap too.
    e.stopPropagation();
    if (e.cancelable) e.preventDefault();
    if (e.type === "touchcancel") return ((dragged = null), touch.cancel());
    if (e.type === "touchstart" && document.activeElement !== field) focus();
    touch.fingers([...e.touches].map((f): Finger => ({ id: f.identifier, x: f.clientX, y: f.clientY })));
  };
  for (const type of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) host.addEventListener(type, fingers, { passive: false });

  createEffect(o.driving, (on) => {
    if (!on) return;
    refill();
    const letGo = holdKeys(field, hears);
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    return () => {
      // Handed back, or the picture gone: what was not told yet is not wanted. Half a paste is said.
      if (hands.drop()) notice(t("thread.cua.inputFailed"));
      pressed = dragged = null;
      touch.cancel();
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      letGo();
      show(WHOLE);
    };
  });
  onCleanup(() => hands.drop());
  createEffect(o.label, (name) => {
    field.setAttribute("aria-label", name);
    field.setAttribute("aria-description", t("thread.cua.leaveKeys"));
  });

  return {
    host,
    focus,
    keyboard(up) {
      // Raised, or put away, by a focus given within the press: one that has it already gives it back first.
      if (document.activeElement === field) field.blur();
      field.setAttribute("inputmode", up ? "text" : "none");
      focus();
    },
  };
}
