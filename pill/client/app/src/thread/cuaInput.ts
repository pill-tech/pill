// What a person does on a desktop they took over, as the machine is told it (`CuaHumanInput`): the keys, the wheel, and
// what of it goes together. Pure: no page, no connection (`cuaScreen.ts` hears the page and draws).
//
// Unlike a cloud sandbox's VNC (`vnc/keys.ts`), a key is told whole, pressed and let go at once, and what types a
// character goes as that character: so a layout the machine does not have still writes its own, and nothing is ever left
// held down there.

import type { CuaHumanInput } from "@pill/sync";

/** The most characters one `type_text` carries (`HUMAN_TEXT_MOST`). */
export const TEXT_MOST = 4096;
/**
 * The most characters taken at once, by a paste or a phone's keyboard: eight pieces. The machine keeps 32 inputs that wait
 * for its driver and lets go of those past that, saying nothing (`QUEUE_MOST`), so more than this is refused here, whole.
 */
export const PASTE_MOST = 8 * TEXT_MOST;
/** How long after one piece of a long text the next goes: the machine types them one by one. */
export const PIECE_GAP_MS = 250;
/** How long typing is gathered before it goes: the machine types a word at a time, never a call a letter. */
export const TYPE_GATHER_MS = 40;
/** How long a click waits for a second that makes it a double one. */
export const DOUBLE_WAIT_MS = 220;
/** How often a wheel that goes on turning is told. */
export const SCROLL_GATHER_MS = 80;
/** One notch of a wheel, in px of the page's own scroll, and in px a finger goes. */
export const WHEEL_NOTCH = 100;
export const FINGER_NOTCH = 36;
/** The furthest one `scroll` goes (`HUMAN_SCROLL_MOST`). */
const SCROLL_MOST = 50;

const NAMED: Readonly<Record<string, string>> = {
  Enter: "enter", Tab: "tab", Escape: "escape", Backspace: "backspace", Delete: "delete", Insert: "insert", Home: "home", End: "end",
  PageUp: "pageup", PageDown: "pagedown", ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right",
};

/** A key as a `KeyboardEvent` says it: what of one is read here. */
export interface KeyIn {
  key: string;
  code: string;
  metaKey?: boolean;
  altKey?: boolean;
  ctrlKey?: boolean;
  shiftKey?: boolean;
  /** `getModifierState("AltGraph")`. */
  altGraph?: boolean;
}

/** The character the key at `code` types with nothing held: a letter's and a digit's alone. */
const baseOf = (code: string): string => /^Key([A-Z])$/.exec(code)?.[1]?.toLowerCase() ?? /^Digit([0-9])$/.exec(code)?.[1] ?? "";

const isAscii = (char: string) => /^[!-~]$/.test(char);

/**
 * What a key that goes down says to the machine: text it types, a key pressed with what is held, or `null` for one that
 * says nothing alone (Shift, Command) or that no machine is told. `mac`: this device's keyboard is a Mac's, whose Command
 * is Control on a machine that is none (`toMac`).
 */
export function keyInput(e: KeyIn, on: { mac: boolean; toMac: boolean }): CuaHumanInput | null {
  const char = [...e.key].length === 1;
  // AltGr says it is Control and Alt, and a Mac's Option makes characters: what they type is the character.
  const composes = char && (e.altGraph === true || (on.mac && e.altKey === true && !e.metaKey && !e.ctrlKey));
  const modifiers: string[] = [];
  if (!composes) {
    if (e.ctrlKey || (e.metaKey && on.mac && !on.toMac)) modifiers.push("ctrl");
    if (e.metaKey && !(on.mac && !on.toMac)) modifiers.push("cmd");
    if (e.altKey) modifiers.push("alt");
  }
  if (char && !modifiers.length) return { kind: "type_text", text: e.key };
  if (e.shiftKey) modifiers.push("shift");
  if (!char) {
    const key = NAMED[e.key] ?? (/^F([1-9]|1[0-2])$/.test(e.key) ? e.key.toLowerCase() : "");
    return key ? { kind: "press_key", key, ...(modifiers.length ? { modifiers } : {}) } : null;
  }
  // A shortcut goes by its key, whatever this layout or Shift makes of it.
  const key = e.key === " " ? "space" : baseOf(e.code) || e.key;
  return key === "space" || isAscii(key) ? { kind: "press_key", key, modifiers } : null;
}

/** `text` in pieces a machine takes, never cutting a character in two; a line's end as one key's. */
export function textInputs(text: string): CuaHumanInput[] {
  const chars = [...text.replace(/\r\n?/g, "\n")];
  const out: CuaHumanInput[] = [];
  for (let i = 0; i < chars.length; i += TEXT_MOST) out.push({ kind: "type_text", text: chars.slice(i, i + TEXT_MOST).join("") });
  return out;
}

export interface Hands {
  /** An input as it is made: what waited goes before it. */
  say: (event: CuaHumanInput) => void;
  /** Text typed or pasted, gathered for a moment. More than `PASTE_MOST` at once is not taken, none of it: false. */
  type: (text: string) => boolean;
  /** A left button's press and release in place, the `count`th in a row there. */
  click: (at: { x: number; y: number }, count: number, modifiers?: string[]) => void;
  /** The wheel turned, or fingers went, by so many notches (parts of one are kept). */
  scroll: (at: { x: number; y: number }, dx: number, dy: number) => void;
  /** Sends what still waits. */
  flush: () => void;
  /** Lets go of what still waits. True: of pieces of a long text begun, so the machine has a part of it alone. */
  drop: () => boolean;
}

/**
 * Puts what a person does in order: typing and the wheel gathered, a click held for the second that may make it a double one,
 * a long text in pieces a moment apart, and whatever is done meanwhile after the last of them.
 * A second that comes once the first was told is told alone where the machine counts clicks by their time (Windows,
 * Linux): told as a double one, it would hear three. macOS counts what a click says it is, so there it is said whole.
 */
export function createHands(o: { send: (event: CuaHumanInput) => void; after: (ms: number, fn: () => void) => () => void; toMac: () => boolean }): Hands {
  let text = "";
  let stopText: (() => void) | null = null;
  /** How many clicks of the press train going on the machine was told. */
  let told = 0;
  let single: { event: CuaHumanInput; stop: () => void } | null = null;
  let wheel: { x: number; y: number; dx: number; dy: number; stop: (() => void) | null } = { x: 0, y: 0, dx: 0, dy: 0, stop: null };
  /** What waits for a long text's pieces to go; `more`: another piece of the same text follows it. */
  let line: { event: CuaHumanInput; more: boolean }[] = [];
  let stopLine: (() => void) | null = null;
  const go = () => {
    stopLine = null;
    for (let next = line.shift(); next; next = line.shift()) {
      o.send(next.event);
      if (next.more) return void (stopLine = o.after(PIECE_GAP_MS, go));
    }
  };
  const put = (event: CuaHumanInput, more = false) => {
    line.push({ event, more });
    if (!stopLine) go();
  };
  const sendText = () => {
    stopText?.();
    stopText = null;
    const typed = text;
    text = "";
    textInputs(typed).forEach((event, i, all) => put(event, i < all.length - 1));
  };
  const sendSingle = () => {
    const was = single;
    single = null;
    if (!was) return;
    was.stop();
    told = 1;
    put(was.event);
  };
  const sendWheel = () => {
    wheel.stop?.();
    wheel.stop = null;
    const whole = (v: number) => Math.max(-SCROLL_MOST, Math.min(SCROLL_MOST, Math.trunc(v))) || 0;
    const [dx, dy] = [whole(wheel.dx), whole(wheel.dy)];
    if (!dx && !dy) return;
    wheel.dx -= dx;
    wheel.dy -= dy;
    put({ kind: "scroll", x: wheel.x, y: wheel.y, dx, dy });
  };
  const flush = () => {
    sendSingle();
    sendText();
    sendWheel();
  };
  return {
    flush,
    say(event) {
      flush();
      put(event);
    },
    type(more) {
      if (more.length > PASTE_MOST && [...more].length > PASTE_MOST) return false;
      if (!more) return true;
      sendSingle();
      sendWheel();
      text += more;
      stopText ??= o.after(TYPE_GATHER_MS, sendText);
      return true;
    },
    click(at, count, modifiers = []) {
      const event = (n: number): CuaHumanInput => ({ kind: "click", ...at, button: "left", count: n, ...(modifiers.length ? { modifiers } : {}) });
      // The second, or the third, of one press train: told as one, in place of the first where that still waits.
      if (count > 1) {
        const waited = !!single;
        single?.stop();
        single = null;
        flush();
        const whole = Math.min(3, count);
        const before = waited || o.toMac() ? 0 : Math.min(told, whole - 1);
        told = whole;
        put(event(whole - before));
        return;
      }
      flush();
      told = 0;
      single = { event: event(1), stop: o.after(DOUBLE_WAIT_MS, sendSingle) };
    },
    scroll(at, dx, dy) {
      sendSingle();
      sendText();
      wheel.x = at.x;
      wheel.y = at.y;
      wheel.dx += dx;
      wheel.dy += dy;
      wheel.stop ??= o.after(SCROLL_GATHER_MS, sendWheel);
    },
    drop() {
      stopText?.();
      single?.stop();
      wheel.stop?.();
      stopLine?.();
      const begun = !!stopLine;
      stopLine = null;
      line = [];
      text = "";
      stopText = null;
      single = null;
      wheel = { x: 0, y: 0, dx: 0, dy: 0, stop: null };
      return begun;
    },
  };
}
