// A cloud sandbox's screen drawn by VNC, and driven where a person took it over (`LiveSessionPreview.tsx`). noVNC reads
// the stream and draws it, and says the mouse; the keys (`keys.ts`), the fingers (`touch.ts`) and the paste are Pill's
// own. One viewer a page: one element, moved to the form on screen, so opening the enlarged view never connects anew.
//
// The hub passes on whatever is sent, so what holds a watcher back is here: noVNC sends no key, press or paste while it is
// `viewOnly`, and it is so but while the row says a person drives, this device asked to, the enlarged view is open and the
// stream draws.

import { createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type RFB from "@novnc/novnc";
import { t } from "../../i18n/t";
import "../../i18n/catalogs/en/thread";
import { isForeground, onForegroundEvent } from "../../platform/foreground";
import { holdKeys } from "../machineKeys";
import { liveRetryWait } from "../liveSession";
import { SCREEN_WITHIN_MS, vncEnd } from "../sandboxScreen";
import type { ScreenPhase, VncEnd } from "../sandboxScreen";
import { BACKSPACE, createKeyboard, typedInto } from "./keys";
import { NoVnc, seat } from "./line";
import type { VncSocket } from "./line";
import { WHOLE, createTouch, heldIn, zoomAt } from "./touch";
import type { Finger, View } from "./touch";

export interface VncScreenOptions {
  /** The session whose screen is on this page now, or none: a bar and a closed fold draw no stream. */
  session: Accessor<string | null>;
  /** The machine runs macOS. */
  toMac: Accessor<boolean>;
  /** A person drives it here: the enlarged view of a session the row says is a person's, which this device asked to drive. */
  driving: Accessor<boolean>;
  /** The screen's name, for a reader. */
  label: Accessor<string>;
  /** The keyboard's way out was pressed. */
  leaves: () => void;
  /** Moves as the app's line opens again. */
  line: Accessor<number>;
  /** This device's keyboard is a Mac's. */
  mac: boolean;
  open: (session: string) => Promise<VncSocket>;
}

export interface VncScreen {
  /** What draws it: put where the screen is shown. */
  host: HTMLElement;
  phase: Accessor<ScreenPhase>;
  /** It drew once since this session was shown: its own last frame stands while it is asked again. */
  drew: Accessor<boolean>;
  /** Gives the screen the keys. */
  focus: () => void;
  /** Gives it the keys, with a phone's keyboard raised or put away. */
  keyboard: (up: boolean) => void;
}

/** What a phone's keyboard finds in the field it types into, so its Backspace always has something to take. */
const FILL = "_".repeat(48);
/** How long the person's own paste is waited for once its keys are pressed, before the keys alone go. */
const PASTE_WITHIN_MS = 400;

/** Whether anything is drawn on a canvas yet: nothing is until the first framebuffer update. */
function drawn(canvas: HTMLCanvasElement): boolean {
  if (!canvas.width || !canvas.height) return false;
  const one = document.createElement("canvas");
  one.width = one.height = 1;
  const c = one.getContext("2d");
  if (!c) return true;
  for (const [x, y] of [[0.5, 0.5], [0.1, 0.1], [0.9, 0.9]] as const) c.drawImage(canvas, Math.floor(canvas.width * x), Math.floor(canvas.height * y), 1, 1, 0, 0, 1, 1);
  return c.getImageData(0, 0, 1, 1).data[3]! > 0;
}

export function createVncScreen(o: VncScreenOptions): VncScreen {
  const [phase, setPhase] = createSignal<ScreenPhase>("connecting", { ownedWrite: true });
  const [drew, setDrew] = createSignal(false, { ownedWrite: true });
  const host = document.createElement("div");
  host.className = "lsp-vnc";
  const inner = document.createElement("div");
  inner.className = "lsp-vnc-in";
  const field = document.createElement("textarea");
  field.className = "lsp-vnc-keys";
  for (const [k, v] of Object.entries({ autocapitalize: "off", autocomplete: "off", autocorrect: "off", spellcheck: "false", inputmode: "none", rows: "1" })) field.setAttribute(k, v);
  host.append(inner, field);

  let rfb: RFB | null = null;
  /** It said itself that it ended: noVNC says an error where it is ended again. */
  let ended = false;
  let canvas: HTMLCanvasElement | null = null;
  const live = () => phase() === "live";

  /**
   * noVNC draws the pointer itself on a touch screen, over the whole page, where the last tap was, and takes it away only as
   * a mouse leaves the screen, which no finger does. So it is told that one did.
   */
  const hideCursor = () => void canvas?.dispatchEvent(new MouseEvent("mouseleave", { relatedTarget: null }));

  /**
   * Draws the screen at the size of what holds it, now. noVNC does so itself a frame or more late: moved to the enlarged
   * view, the screen stood at its card's size in the middle of the stage until then, and a press where it was about to be
   * landed elsewhere on the machine. Heard here in the same frame, before it is painted, so what is seen is what is pressed.
   */
  const fit = () => {
    if (rfb && inner.clientWidth && inner.clientHeight) rfb.scaleViewport = true;
  };
  const sized = new ResizeObserver(fit);
  sized.observe(inner);
  onCleanup(() => sized.disconnect());

  // ── The view, zoomed by a finger ──
  let view: View = WHOLE;
  const show = (next: View) => {
    if (next !== view) hideCursor();
    view = next;
    const whole = next.zoom === 1;
    inner.style.width = inner.style.height = whole ? "" : `${next.zoom * 100}%`;
    inner.style.transform = whole ? "" : `translate(${next.x}px,${next.y}px)`;
    fit();
  };
  const box = () => host.getBoundingClientRect();

  // ── The keys ──
  const keyboard = createKeyboard({
    mac: o.mac,
    toMac: () => untrack(o.toMac),
    send: (k) => rfb?.sendKey(k.keysym, k.code, k.down),
    leaves: () => o.leaves(),
  });
  let was = FILL;
  const refill = () => {
    field.value = was = FILL;
    field.setSelectionRange(FILL.length, FILL.length);
  };
  let pasting: { key: () => void; timer: ReturnType<typeof setTimeout> } | null = null;
  const pasted = (text: string) => {
    const p = pasting;
    pasting = null;
    if (p) clearTimeout(p.timer);
    if (text) rfb?.clipboardPasteFrom(text);
    p?.key();
  };
  const hears = (e: KeyboardEvent) => {
    // A key a composition takes, and a phone's keyboard's, which names none: read from the field as they write (`input`).
    if (e.type === "keypress" || e.isComposing || e.keyCode === 229) return;
    const k = { key: e.key, code: e.code, metaKey: e.metaKey, altKey: e.altKey, ctrlKey: e.ctrlKey, altGraph: e.getModifierState("AltGraph") };
    if (e.type === "keydown" && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "v" && (o.mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) {
      // Theirs to paste: the browser gives the clipboard to this press alone, and the machine then hears the keys.
      if (e.repeat || pasting) return;
      pasting = { key: () => keyboard.press(0x76, "KeyV"), timer: setTimeout(() => pasted(""), PASTE_WITHIN_MS) };
      return;
    }
    if (e.type === "keydown" ? keyboard.down(k) : keyboard.up(k)) e.preventDefault();
  };
  field.addEventListener("paste", (e) => {
    e.preventDefault();
    if (untrack(o.driving)) pasted(e.clipboardData?.getData("text/plain") ?? "");
  });
  const wrote = () => {
    const { back, text } = typedInto(was, field.value);
    was = field.value;
    for (let i = 0; i < back; i++) keyboard.press(BACKSPACE, "Backspace");
    keyboard.type(text);
  };
  field.addEventListener("input", (e) => {
    wrote();
    if (!(e as InputEvent).isComposing) refill();
  });
  field.addEventListener("compositionend", () => {
    wrote();
    refill();
  });
  field.addEventListener("blur", () => {
    keyboard.release();
    field.setAttribute("inputmode", "none");
  });
  const focus = () => {
    if (host.isConnected) field.focus({ preventScroll: true });
  };

  // ── The mouse is noVNC's; a press gives the keys to the screen. A finger is `touch.ts`'s. ──
  let at = { x: 0, y: 0 };
  const mouse = (e: MouseEvent) => {
    at = { x: e.clientX, y: e.clientY };
    if (e.type === "mousedown" && untrack(o.driving)) focus();
  };
  host.addEventListener("mousedown", mouse, true);
  host.addEventListener("mousemove", mouse, true);
  /** A gesture as noVNC's own reader of fingers says one, to the canvas that hears it. */
  const gesture = (phase: "start" | "move" | "end", type: string, x: number, y: number, dx = 0, dy = 0) =>
    canvas?.dispatchEvent(new CustomEvent(`gesture${phase}`, { detail: { type, clientX: x, clientY: y, magnitudeX: dx, magnitudeY: dy } }));
  const touch = createTouch({
    zoomed: () => view.zoom > 1,
    after: (ms, fn) => {
      const timer = setTimeout(fn, ms);
      return () => clearTimeout(timer);
    },
    say(w) {
      if (w.kind === "pan") return show(heldIn({ ...view, x: view.x + w.dx, y: view.y + w.dy }, box()));
      if (w.kind === "zoom") {
        const b = box();
        return show(zoomAt(view, w.by, { x: w.x - b.left, y: w.y - b.top }, w, b));
      }
      if (w.kind === "scroll") return void gesture(w.phase, "twodrag", w.x, w.y, w.dx, w.dy);
      if (w.kind === "drag") return void gesture(w.phase, "drag", w.x, w.y);
      const type = w.kind === "tap" ? "onetap" : "longpress";
      gesture("start", type, w.x, w.y);
      gesture("end", type, w.x, w.y);
    },
  });
  const fingers = (e: TouchEvent) => {
    if (!untrack(o.driving)) return;
    // Never noVNC's own reader of fingers (a pinch there turns the wheel), nor the mouse a browser makes of a tap.
    e.stopPropagation();
    if (e.cancelable) e.preventDefault();
    if (e.type === "touchcancel") return touch.cancel();
    if (e.type === "touchstart" && document.activeElement !== field) focus();
    touch.fingers([...e.touches].map((f): Finger => ({ id: f.identifier, x: f.clientX, y: f.clientY })));
  };
  for (const type of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) host.addEventListener(type, fingers, { capture: true, passive: false });

  /** Lets up everything a person held, while it may still be said. */
  const letUp = () => {
    keyboard.release();
    touch.cancel();
    if (pasting) clearTimeout(pasting.timer);
    pasting = null;
    // noVNC holds the page's mouse from a press to its end: ended here, as the press may outlast the hand back.
    if ((document as { captureElement?: Element | null }).captureElement) {
      window.dispatchEvent(new MouseEvent("mouseup", { clientX: at.x, clientY: at.y, buttons: 0 }));
      // It looks once more for the pointer after a press's end, a moment later.
      setTimeout(hideCursor, 0);
    }
    hideCursor();
  };
  createEffect(
    () => o.driving() && live(),
    (on) => {
      if (!rfb) return;
      if (!on) letUp();
      rfb.viewOnly = !on;
    },
  );
  createEffect(o.driving, (on) => {
    if (!on) return;
    refill();
    const letGo = holdKeys(field, hears);
    return () => {
      letUp();
      letGo();
      show(WHOLE);
    };
  });
  createEffect(o.label, (name) => {
    field.setAttribute("aria-label", name);
    field.setAttribute("aria-description", t("thread.live.leaveKeys"));
  });

  // ── The connection ──
  const start = (id: string) => {
    let over = false;
    /** The connection asked for now: whatever an older one says is not heard. */
    let n = 0;
    let tries = 0;
    let ticketAgain = false;
    let spent = false;
    let timers: Array<ReturnType<typeof setTimeout>> = [];
    let last: Element | null = null;
    const quiet = () => {
      for (const timer of timers) clearTimeout(timer);
      timers = [];
    };
    /** Takes the connection down; `keep`: its last frame stays drawn. */
    const down = (keep: boolean) => {
      const was = rfb;
      const drawnOn = canvas?.parentElement ?? null;
      rfb = null;
      canvas = null;
      try {
        if (!ended) was?.disconnect();
      } catch {
        // Ended by itself already.
      }
      if (!keep || !drawnOn) return;
      last?.remove();
      last = drawnOn;
      last.className = "lsp-vnc-last";
      inner.append(last);
    };
    const lost = (end: VncEnd) => {
      n++;
      quiet();
      down(untrack(drew));
      const wait = end === "retry" ? liveRetryWait(tries++) : end === "ticket" ? 0 : null;
      if (end === "ticket") ticketAgain = true;
      spent = wait === null;
      if (spent) {
        last?.remove();
        last = null;
        setDrew(false);
        setPhase("frames");
        return;
      }
      setPhase(untrack(drew) ? "reconnecting" : "connecting");
      timers.push(setTimeout(ask, wait!));
    };
    const ask = async () => {
      const mine = ++n;
      quiet();
      timers.push(setTimeout(() => lost("retry"), SCREEN_WITHIN_MS));
      try {
        // One after the other: the hub speaks first, and what a line says before noVNC listens to it is lost.
        const { default: Rfb } = await import("@novnc/novnc");
        if (over || mine !== n) return;
        const socket = await o.open(id);
        if (over || mine !== n) return void socket.close();
        const { line, viewer: next } = seat(socket, (channel) => new Rfb(inner, channel, { shared: true }));
        next.viewOnly = !(untrack(o.driving) && untrack(live));
        next.scaleViewport = true;
        next.focusOnClick = false;
        next.showDotCursor = true;
        next.background = "none";
        rfb = next;
        ended = false;
        canvas = inner.querySelector<HTMLCanvasElement>(":scope>div:not(.lsp-vnc-last) canvas");
        const mineStill = () => !over && mine === n;
        next.addEventListener("connect", () => {
          const look = () => {
            if (!mineStill()) return;
            if (!canvas || !drawn(canvas)) return void timers.push(setTimeout(look, 40));
            quiet();
            tries = 0;
            ticketAgain = false;
            last?.remove();
            last = null;
            setDrew(true);
            setPhase("live");
          };
          look();
        });
        next.addEventListener("disconnect", () => {
          if (rfb === next) ended = true;
          if (mineStill()) lost(vncEnd(line.code, line.opened, ticketAgain));
        });
        // A server that asks for a password, or for its key to be trusted: nobody here can answer it.
        for (const asks of ["credentialsrequired", "securityfailure", "serververification"]) next.addEventListener(asks, () => mineStill() && lost("frames"));
      } catch (e) {
        if (!over && mine === n) lost(e instanceof NoVnc ? "frames" : "retry");
      }
    };
    setDrew(false);
    setPhase("connecting");
    void ask();
    return {
      /** Asked again from the start: the page is back, or the app's line is. */
      again() {
        if (over || !(spent || timers.length) || untrack(live)) return;
        tries = 0;
        ticketAgain = false;
        if (!spent) return;
        spent = false;
        setPhase("connecting");
        void ask();
      },
      stop() {
        over = true;
        n++;
        quiet();
        letUp();
        down(false);
        last?.remove();
        show(WHOLE);
      },
    };
  };
  let run: ReturnType<typeof start> | null = null;
  createEffect(o.session, (id) => {
    if (!id) return;
    const mine = (run = start(id));
    return () => {
      mine.stop();
      if (run === mine) run = null;
    };
  });
  createEffect(o.line, (_, before) => void (before !== undefined && isForeground() && run?.again()));
  onCleanup(onForegroundEvent((e) => void (e.kind === "return" && run?.again())));

  return {
    host,
    phase,
    drew,
    focus,
    keyboard(up) {
      // Raised, or put away, by a focus given within the press: one that has it already gives it back first. Put away, the
      // field still has the keys of a keyboard of the device's own.
      if (document.activeElement === field) field.blur();
      field.setAttribute("inputmode", up ? "text" : "none");
      focus();
    },
  };
}
