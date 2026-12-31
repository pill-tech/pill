// ⌘N / Ctrl+N, New thread (`shell/newShortcut.ts`): which key presses are it on an Apple device and elsewhere (Ctrl+N
// stays a text field's line down on a Mac), what holds it back (a dialog open, a held key, an input method), and the
// new discussion's words taking the focus.
//
//   node --test src/shell/newShortcut.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "../../test/ts.mjs";

const S = await load("shell/newShortcut");

/** A key press: N with nothing held, then what `over` says. */
const press = (over = {}) => ({ metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, key: "n", code: "KeyN", ...over });

// ------------------------------------------------------------------------------------------------- isApplePlatform

test("isApplePlatform: macOS, iPadOS (Macintosh), iPhone, iPad and iPod are Apple's", () => {
  assert.equal(S.isApplePlatform({ platform: "MacIntel" }), true);
  assert.equal(S.isApplePlatform({ platform: "", userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15" }), true);
  assert.equal(S.isApplePlatform({ platform: "iPhone" }), true);
  assert.equal(S.isApplePlatform({ platform: "iPad" }), true);
  assert.equal(S.isApplePlatform({ userAgent: "Mozilla/5.0 (iPod touch; CPU iPhone OS 15_0 like Mac OS X)" }), true);
});

test("isApplePlatform: Windows, Linux, Android and ChromeOS are not", () => {
  assert.equal(S.isApplePlatform({ platform: "Win32", userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)" }), false);
  assert.equal(S.isApplePlatform({ platform: "Linux x86_64", userAgent: "Mozilla/5.0 (X11; Linux x86_64)" }), false);
  assert.equal(S.isApplePlatform({ platform: "Linux armv8l", userAgent: "Mozilla/5.0 (Linux; Android 14; Pixel 8)" }), false);
  assert.equal(S.isApplePlatform({ platform: "", userAgent: "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0)" }), false);
});

test("isApplePlatform: nothing known, or no navigator at all (Node), is not Apple's and never throws", () => {
  assert.equal(S.isApplePlatform({}), false);
  assert.equal(S.isApplePlatform(null), false);
  // Node 21+ has a `navigator` with no `platform`; older has none. Either way, an answer.
  assert.equal(typeof S.isApplePlatform(), "boolean");
  const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  try {
    Object.defineProperty(globalThis, "navigator", { value: undefined, configurable: true, writable: true });
    assert.equal(S.isApplePlatform(), false);
    Object.defineProperty(globalThis, "navigator", { value: { platform: "MacIntel", userAgent: "" }, configurable: true, writable: true });
    assert.equal(S.isApplePlatform(), true);
  } finally {
    if (saved) Object.defineProperty(globalThis, "navigator", saved);
    else delete globalThis.navigator;
  }
});

// ------------------------------------------------------------------------------------------------- isNewThreadShortcut

test("Apple: ⌘N is New thread", () => {
  assert.equal(S.isNewThreadShortcut(press({ metaKey: true }), true), true);
});

test("Apple: Ctrl+N is not (a text field's line down, as in Emacs), nor ⌘Ctrl+N", () => {
  assert.equal(S.isNewThreadShortcut(press({ ctrlKey: true }), true), false);
  assert.equal(S.isNewThreadShortcut(press({ ctrlKey: true, metaKey: true }), true), false);
});

test("Windows and Linux: Ctrl+N is New thread, and ⌘ (the Windows key) alone too; never both", () => {
  assert.equal(S.isNewThreadShortcut(press({ ctrlKey: true }), false), true);
  assert.equal(S.isNewThreadShortcut(press({ metaKey: true }), false), true);
  assert.equal(S.isNewThreadShortcut(press({ ctrlKey: true, metaKey: true }), false), false);
});

test("N with no modifier, or another key with one, is not", () => {
  for (const apple of [true, false]) {
    assert.equal(S.isNewThreadShortcut(press(), apple), false);
    assert.equal(S.isNewThreadShortcut(press({ metaKey: true, ctrlKey: !apple, key: "m", code: "KeyM" }), apple), false);
    assert.equal(S.isNewThreadShortcut(press({ metaKey: apple, ctrlKey: !apple, key: "k", code: "KeyK" }), apple), false);
  }
});

test("⌘⇧N, ⌘⌥N (Ctrl+Shift+N, Ctrl+Alt+N) are other things'", () => {
  assert.equal(S.isNewThreadShortcut(press({ metaKey: true, shiftKey: true, key: "N" }), true), false);
  assert.equal(S.isNewThreadShortcut(press({ metaKey: true, altKey: true, key: "˜" }), true), false);
  assert.equal(S.isNewThreadShortcut(press({ ctrlKey: true, shiftKey: true, key: "N" }), false), false);
  assert.equal(S.isNewThreadShortcut(press({ ctrlKey: true, altKey: true }), false), false);
});

test("a held key's repeats, a press an input method composes with, and one already taken are not", () => {
  for (const [apple, mod] of [[true, { metaKey: true }], [false, { ctrlKey: true }]]) {
    assert.equal(S.isNewThreadShortcut(press({ ...mod, repeat: true }), apple), false);
    assert.equal(S.isNewThreadShortcut(press({ ...mod, isComposing: true }), apple), false);
    assert.equal(S.isNewThreadShortcut(press({ ...mod, defaultPrevented: true }), apple), false);
    // The same press, none of those: it is.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, repeat: false, isComposing: false, defaultPrevented: false }), apple), true);
  }
});

test("a Latin layout's character decides by itself: Dvorak's B, Colemak's K and bépo's ' at QWERTY's N are not, n anywhere is", () => {
  for (const [apple, mod] of [[true, { metaKey: true }], [false, { ctrlKey: true }]]) {
    // Dvorak: B sits where QWERTY's N is.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "b", code: "KeyN" }), apple), false);
    // Colemak: K sits there (⌘K / Ctrl+K is Search's): never New thread.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "k", code: "KeyN" }), apple), false);
    // Bépo: an apostrophe sits there, straight or curly.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "'", code: "KeyN" }), apple), false);
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "’", code: "KeyN" }), apple), false);
    // Dvorak's N is where QWERTY's L is: its letter decides.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "n", code: "KeyL" }), apple), true);
    // Caps Lock: N.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "N", code: "KeyN" }), apple), true);
  }
});

test("another script's letter (Cyrillic, Greek) goes by N's place; a dead or unnamed key there too", () => {
  for (const [apple, mod] of [[true, { metaKey: true }], [false, { ctrlKey: true }]]) {
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "т", code: "KeyN" }), apple), true);
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "ν", code: "KeyN" }), apple), true);
    // Thai's is a vowel sign, no letter.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "ื", code: "KeyN" }), apple), true);
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "Unidentified", code: "KeyN" }), apple), true);
    // Elsewhere, not.
    assert.equal(S.isNewThreadShortcut(press({ ...mod, key: "т", code: "KeyL" }), apple), false);
  }
});

test("no code given: the letter alone decides", () => {
  assert.equal(S.isNewThreadShortcut(press({ ctrlKey: true, key: "N", code: undefined }), false), true);
  assert.equal(S.isNewThreadShortcut({ metaKey: true, ctrlKey: false, altKey: false, shiftKey: false, key: "n" }, true), true);
  assert.equal(S.isNewThreadShortcut({ metaKey: true, ctrlKey: false, altKey: false, shiftKey: false, key: "т" }, true), false);
});

// ------------------------------------------------------------------------------------------------- hasBlockingDialog

/** A document whose `querySelector` answers `hit` for every selector it is asked (and says which). */
const docAnswering = (hit) => {
  const asked = [];
  return { asked, querySelector: (s) => (asked.push(s), hit) };
};

test("hasBlockingDialog: an open dialog, a dialog role or an alert dialog holds it back", () => {
  const d = docAnswering({ tagName: "DIALOG" });
  assert.equal(S.hasBlockingDialog(d), true);
  assert.equal(d.asked.length, 1);
  for (const part of ["dialog[open]", '[role="dialog"]', '[role="alertdialog"]']) assert.ok(d.asked[0].includes(part), `${part} in ${d.asked[0]}`);
});

test("hasBlockingDialog: none open, or no document, does not", () => {
  assert.equal(S.hasBlockingDialog(docAnswering(null)), false);
  assert.equal(S.hasBlockingDialog(null), false);
  assert.equal(S.hasBlockingDialog({}), false);
  // Node: no `document` at all.
  assert.equal(S.hasBlockingDialog(), false);
});

test("hasBlockingDialog: a closed <dialog> is not matched (only dialog[open])", () => {
  assert.ok(!S.BLOCKING_DIALOG.split(",").some((s) => s.trim() === "dialog"));
});

// ------------------------------------------------------------------------------------------------- focusFreshComposer

test("focusFreshComposer: the fresh pane's words take the focus, the page not scrolled", () => {
  const calls = [];
  const el = { focus: (opts) => calls.push(opts) };
  const d = docAnswering(el);
  assert.equal(S.focusFreshComposer(d), true);
  assert.deepEqual(calls, [{ preventScroll: true }]);
  // Only the fresh pane's composer, its editor or a plain field.
  assert.ok(d.asked[0].includes(".th.fresh"));
  assert.ok(d.asked[0].includes('[contenteditable="true"]'));
  assert.ok(d.asked[0].includes("textarea"));
  for (const part of d.asked[0].split(",")) assert.ok(part.trim().startsWith(".th.fresh"), `${part} is the fresh pane's`);
});

test("focusFreshComposer: not drawn yet, nothing to focus, or no document: says so, never throws", () => {
  assert.equal(S.focusFreshComposer(docAnswering(null)), false);
  assert.equal(S.focusFreshComposer(docAnswering({})), false);
  assert.equal(S.focusFreshComposer(null), false);
  assert.equal(S.focusFreshComposer({}), false);
  assert.equal(S.focusFreshComposer(), false);
});

// ------------------------------------------------------------------------------------------------- focusWhenDrawn

/**
 * A page for `focusWhenDrawn`: frames run by hand (`frame()`), the pane drawn after `mountAt` tries (`Infinity`: never),
 * the screen and the focus as a test sets them.
 */
const page = ({ mountAt = 0 } = {}) => {
  const p = { tries: 0, mountAt, isNew: true, body: true, focused: false, queued: new Map(), cancelled: [], nextId: 1 };
  p.opts = {
    isNew: () => p.isNew,
    isBodyFocused: () => p.body,
    focus: () => {
      const n = p.tries++;
      if (n < p.mountAt) return false;
      p.focused = true;
      p.body = false;
      return true;
    },
    raf: (cb) => {
      const id = p.nextId++;
      p.queued.set(id, cb);
      return id;
    },
    cancelRaf: (id) => {
      p.cancelled.push(id);
      p.queued.delete(id);
    },
  };
  /** Runs the frame waiting, if any; says whether there was one. */
  p.frame = () => {
    const [first] = p.queued;
    if (!first) return false;
    p.queued.delete(first[0]);
    first[1]();
    return true;
  };
  p.drain = (max = 1000) => {
    let n = 0;
    while (n < max && p.frame()) n++;
    return n;
  };
  return p;
};

test("focusWhenDrawn: the pane already drawn takes the focus at once, no frame asked", () => {
  const p = page();
  S.focusWhenDrawn(p.opts);
  assert.equal(p.focused, true);
  assert.equal(p.tries, 1);
  assert.equal(p.queued.size, 0);
});

test("focusWhenDrawn: the pane not drawn yet (the screen still settling) is tried each frame until it is", () => {
  const p = page({ mountAt: 3 });
  S.focusWhenDrawn(p.opts);
  assert.equal(p.focused, false);
  assert.equal(p.queued.size, 1, "one frame waits at a time");
  assert.equal(p.drain(), 3);
  assert.equal(p.focused, true);
  assert.equal(p.tries, 4);
  assert.equal(p.queued.size, 0);
});

test("focusWhenDrawn: stops once the member puts the focus elsewhere", () => {
  const p = page({ mountAt: Infinity });
  S.focusWhenDrawn(p.opts);
  p.frame();
  p.body = false; // a click in the sidebar's filter, say
  p.frame();
  assert.equal(p.queued.size, 0);
  const before = p.tries;
  assert.equal(p.drain(), 0);
  assert.equal(p.tries, before);
  assert.equal(p.focused, false);
});

test("focusWhenDrawn: stops once the screen is another", () => {
  const p = page({ mountAt: Infinity });
  S.focusWhenDrawn(p.opts);
  p.frame();
  p.isNew = false;
  p.frame();
  assert.equal(p.queued.size, 0);
  assert.equal(p.focused, false);
});

test("focusWhenDrawn: never tries with the focus already someone's, or off New thread", () => {
  const busy = page();
  busy.body = false;
  S.focusWhenDrawn(busy.opts);
  assert.equal(busy.tries, 0);
  assert.equal(busy.queued.size, 0);
  const away = page();
  away.isNew = false;
  S.focusWhenDrawn(away.opts);
  assert.equal(away.tries, 0);
  assert.equal(away.queued.size, 0);
});

test(`focusWhenDrawn: a pane never drawn is tried at once and on ${S.FOCUS_FRAMES} frames, then no more`, () => {
  assert.equal(S.FOCUS_FRAMES, 60);
  const p = page({ mountAt: Infinity });
  S.focusWhenDrawn(p.opts);
  assert.equal(p.drain(), S.FOCUS_FRAMES);
  assert.equal(p.tries, S.FOCUS_FRAMES + 1);
  assert.equal(p.queued.size, 0);
  assert.equal(p.focused, false);
});

test("focusWhenDrawn: called off (another ⌘N, the app going), its waiting frame is cancelled and nothing runs after", () => {
  const p = page({ mountAt: Infinity });
  const stop = S.focusWhenDrawn(p.opts);
  p.frame();
  p.frame();
  assert.equal(p.queued.size, 1);
  const [waiting] = p.queued.keys();
  stop();
  assert.deepEqual(p.cancelled, [waiting]);
  assert.equal(p.queued.size, 0);
  const before = p.tries;
  assert.equal(p.drain(), 0);
  assert.equal(p.tries, before);
  // Twice is harmless; after it ended by itself, nothing to cancel.
  stop();
  assert.deepEqual(p.cancelled, [waiting]);
  const done = page();
  S.focusWhenDrawn(done.opts)();
  assert.deepEqual(done.cancelled, []);
});

test("focusWhenDrawn: a frame that runs after being called off (cancel raced it) does nothing", () => {
  const p = page({ mountAt: Infinity });
  // A raf whose cancel never lands: the frame still comes.
  p.opts.cancelRaf = () => {};
  const stop = S.focusWhenDrawn(p.opts);
  stop();
  const before = p.tries;
  assert.equal(p.drain(), 1);
  assert.equal(p.tries, before);
  assert.equal(p.queued.size, 0);
});

// ------------------------------------------------------------------------------------------------- focusAfterNew

test("focusAfterNew: a mouse's or a trackpad's screen leaves the focus to the composer (which marks it), nothing tried", () => {
  const p = page();
  const stop = S.focusAfterNew(true, p.opts);
  assert.equal(stop, undefined, "nothing to call off");
  assert.equal(p.tries, 0, "the words are not focused inside the key press");
  assert.equal(p.focused, false);
  assert.equal(p.queued.size, 0, "no frame asked");
});

test("focusAfterNew: a touch screen's (an iPad with a keyboard) is focused at once, inside the key press", () => {
  const p = page();
  const stop = S.focusAfterNew(false, p.opts);
  assert.equal(typeof stop, "function");
  assert.equal(p.focused, true);
  assert.equal(p.tries, 1);
  assert.equal(p.queued.size, 0);
});

test("focusAfterNew: a touch screen's pane not drawn yet is tried each frame, and can be called off", () => {
  const p = page({ mountAt: Infinity });
  const stop = S.focusAfterNew(false, p.opts);
  assert.equal(p.queued.size, 1);
  const [waiting] = p.queued.keys();
  stop();
  assert.deepEqual(p.cancelled, [waiting]);
  assert.equal(p.queued.size, 0);
});

test("App.tsx: ⌘N leaves the focus to the composer where it takes it itself (mayAutoFocusPointer), never inside the key press", () => {
  const app = readFileSync(new URL("../App.tsx", import.meta.url), "utf8");
  assert.match(app, /import \{ Composer, SnippetModal, VaultPicker, mayAutoFocusPointer \} from "\.\/thread\/Composer";/);
  assert.match(app, /stopFocus = focusAfterNew\(mayAutoFocusPointer\(\), \{/);
  assert.doesNotMatch(app, /focusWhenDrawn\(/, "never focused ahead of the composer's own (marked) autofocus");
});
