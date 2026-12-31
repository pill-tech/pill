// The keys a person presses on a cloud sandbox's screen, as RFB says them (X11 keysyms). Pure: no page, no connection.
//
// The machine gets the keys its own people press: a Mac's Command is Control on Linux and Windows and Command on macOS,
// and a PC's Windows key is Command on macOS. What a key types is what this keyboard says it types, so a layout the
// machine does not have still writes its own characters: one that takes Option or AltGr to type (`@` on a German Mac) is
// sent as that character, with those keys let up around it.
//
// Every key is the machine's while it is driven, Escape and Tab among them. The way out by keyboard is left Control and
// left Alt pressed and let go with nothing else (`leaves`): left alone, as AltGr says it is Control and Alt.

/** A key as a `KeyboardEvent` says it: what of one is read here. */
export interface KeyIn {
  key: string;
  code: string;
  metaKey?: boolean;
  altKey?: boolean;
  ctrlKey?: boolean;
  /** `getModifierState("AltGraph")`. */
  altGraph?: boolean;
}

/** One key told to the machine: its keysym, the key it stands on (for a server that reads those), down or up. */
export interface KeyOut {
  keysym: number;
  code: string;
  down: boolean;
}

const CONTROL_L = 0xffe3;
const SUPER_L = 0xffeb;
const SUPER_R = 0xffec;
export const BACKSPACE = 0xff08;
export const RETURN = 0xff0d;

const NAMED: Readonly<Record<string, number>> = {
  Backspace: BACKSPACE, Tab: 0xff09, Enter: RETURN, Escape: 0xff1b, Delete: 0xffff, Insert: 0xff63, Pause: 0xff13, ScrollLock: 0xff14, PrintScreen: 0xff61,
  Home: 0xff50, ArrowLeft: 0xff51, ArrowUp: 0xff52, ArrowRight: 0xff53, ArrowDown: 0xff54, PageUp: 0xff55, PageDown: 0xff56, End: 0xff57,
  ContextMenu: 0xff67, NumLock: 0xff7f, CapsLock: 0xffe5, AltGraph: 0xfe03,
};
/** The keys there are two of, the left's and the right's. */
const SIDED: Readonly<Record<string, readonly [number, number]>> = { Shift: [0xffe1, 0xffe2], Control: [CONTROL_L, 0xffe4], Alt: [0xffe9, 0xffea] };

/** The keysym of one character: Latin-1 as it is, any other by its Unicode number. */
export function charKeysym(char: string): number {
  if (char === "\n" || char === "\r") return RETURN;
  if (char === "\t") return NAMED.Tab!;
  const at = char.codePointAt(0) ?? 0;
  return (at >= 0x20 && at <= 0x7e) || (at >= 0xa0 && at <= 0xff) ? at : at > 0xff ? 0x01000000 | at : 0;
}

/** Whether `key` is a character it types, and not a key's name. */
const types = (key: string): boolean => [...key].length === 1;

/** The character the key at `code` types with nothing held: a letter's and a digit's alone. */
const baseOf = (code: string): string => /^Key([A-Z])$/.exec(code)?.[1]?.toLowerCase() ?? /^Digit([0-9])$/.exec(code)?.[1] ?? "";

export interface KeyboardOptions {
  /** This device's keyboard is a Mac's. */
  mac: boolean;
  /** The machine runs macOS. */
  toMac: () => boolean;
  send: (key: KeyOut) => void;
  /** Left Control and left Alt pressed and let go alone. */
  leaves: () => void;
}

export interface Keyboard {
  /** A key went down: whether it was told to the machine (else it is the page's text to read: a composition, a phone's own keyboard). */
  down: (e: KeyIn) => boolean;
  up: (e: KeyIn) => boolean;
  /** Characters with no key of their own: a phone's keyboard, a composition's end. */
  type: (text: string) => void;
  /** A key pressed and let go. */
  press: (keysym: number, code?: string) => void;
  /** Every key still down let up: the focus gone, or the screen handed back. */
  release: () => void;
}

export function createKeyboard(o: KeyboardOptions): Keyboard {
  /** The keys down now, by where they stand: let up as they were sent, whatever they would type by then. */
  const held = new Map<string, number>();
  /** Left Control and left Alt are down and nothing else was pressed since the first of them. */
  let alone = false;

  const tell = (keysym: number, code: string, down: boolean) => o.send({ keysym, code, down });
  const press = (keysym: number, code = "") => {
    if (!keysym) return;
    tell(keysym, code, true);
    tell(keysym, code, false);
  };
  /** A character typed as itself: the keys held to reach it here are let up around it, never Shift. */
  const plain = (keysym: number) => {
    const lifted = [...held].filter(([, k]) => k !== 0xffe1 && k !== 0xffe2);
    for (const [code, k] of lifted) tell(k, code, false);
    press(keysym);
    for (const [code, k] of lifted) tell(k, code, true);
  };
  /** The keysym of a key that types nothing, and where it stands for the machine. */
  const named = (e: KeyIn): { keysym: number; code: string } | null => {
    if (e.key === "Meta" || e.key === "OS") {
      const right = e.code === "MetaRight" || e.code === "OSRight";
      if (o.mac && !o.toMac()) return { keysym: right ? 0xffe4 : CONTROL_L, code: right ? "ControlRight" : "ControlLeft" };
      return { keysym: right ? SUPER_R : SUPER_L, code: right ? "MetaRight" : "MetaLeft" };
    }
    const sided = SIDED[e.key];
    if (sided) return { keysym: sided[e.code.endsWith("Right") ? 1 : 0], code: e.code };
    const f = /^F([1-9]|1\d|2[0-4])$/.exec(e.key);
    const keysym = f ? 0xffbd + Number(f[1]) : NAMED[e.key];
    return keysym ? { keysym, code: e.code } : null;
  };
  const release = () => {
    alone = false;
    for (const [code, keysym] of [...held].reverse()) tell(keysym, code, false);
    held.clear();
  };
  return {
    press,
    release,
    type(text) {
      for (const char of text) press(charKeysym(char));
    },
    down(e) {
      const escape = e.code === "ControlLeft" || e.code === "AltLeft";
      alone = escape && (alone || held.size === 0);
      if (types(e.key)) {
        const base = baseOf(e.code);
        const composed = e.altGraph === true || (o.mac && e.altKey === true && !e.metaKey && !e.ctrlKey);
        // Typed with AltGr, or with a Mac's Option where it makes a character of the plain set: that character itself.
        if (composed && (e.altGraph || (base !== "" && charKeysym(e.key) <= 0x7e && e.key.toLowerCase() !== base))) {
          plain(charKeysym(e.key));
          return true;
        }
        // Option held on a Mac for a shortcut: the key's own letter, as Alt with it means (never the sign it draws here).
        const keysym = charKeysym(composed && base ? base : e.key);
        if (!keysym) return false;
        // A Mac's browser never says a key is let up while Command is down: pressed and let go at once.
        if (o.mac && e.metaKey) press(keysym, e.code);
        else {
          held.set(e.code, keysym);
          tell(keysym, e.code, true);
        }
        return true;
      }
      const key = named(e);
      if (!key) return false;
      // A Mac says Caps Lock down as it goes on and up as it goes off, never both.
      if (e.key === "CapsLock" || (o.mac && e.metaKey && e.key !== "Meta")) {
        press(key.keysym, key.code);
        return true;
      }
      held.set(key.code, key.keysym);
      tell(key.keysym, key.code, true);
      return true;
    },
    up(e) {
      if (e.key === "CapsLock") {
        if (o.mac) press(NAMED.CapsLock!, e.code);
        return true;
      }
      const meta = e.key === "Meta" || e.key === "OS";
      const code = meta ? named(e)!.code : e.code;
      const keysym = held.get(code);
      const leaving = alone && held.has("ControlLeft") && held.has("AltLeft") && (code === "ControlLeft" || code === "AltLeft");
      if (leaving) {
        release();
        o.leaves();
        return true;
      }
      if (keysym === undefined) return types(e.key) || !!named(e);
      held.delete(code);
      tell(keysym, code, false);
      // Command let up: what a Mac kept down under it was never said to be let up.
      if (meta && o.mac) release();
      return true;
    },
  };
}

/** What a phone's keyboard did to a field that held `was` and holds `now`: how many characters it took off the end, and what it put there. */
export function typedInto(was: string, now: string): { back: number; text: string } {
  const a = [...was];
  const b = [...now];
  let same = 0;
  while (same < a.length && same < b.length && a[same] === b[same]) same++;
  return { back: a.length - same, text: b.slice(same).join("") };
}
