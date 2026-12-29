// The app's hardware keyboard shortcuts (`shell/shortcuts.ts`): ⌘1–9 a project in the rail's order, ⌘, / ⌘⇧H / ⌘⇧I /
// ⌘⇧F, held keys stepping once, the iPad app's `pill:shortcut` bridge read against its fixed list and pressed as its
// chord (an editor that owns it first, then the app's own listener), one press seen by both the native key command and
// the page's keydown running once, and the native catalog (KeyCommands.swift) against the page's list.
//
//   node --test src/shell/shortcuts.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "../../test/ts.mjs";

const S = await load("shell/shortcuts");

/** A key press: nothing held, then what `over` says. */
const press = (over = {}) => ({ metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, key: "", code: "", ...over });

// ------------------------------------------------------------------------------------------------- shortcutOf

test("Apple: ⌘1–⌘9 are the 1st–9th project, by the digit or by its key's place", () => {
  for (let d = 1; d <= 9; d++) {
    assert.deepEqual(S.shortcutOf(press({ metaKey: true, key: String(d), code: `Digit${d}` }), true), { action: "project", index: d });
  }
  // AZERTY: the digits need Shift, the key says "&"; its place is Digit1 (Shift is then the layout's, not ours: still no).
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, key: "&", code: "Digit1" }), true), { action: "project", index: 1 });
});

test("Apple: Ctrl+1 is not (⌘ alone); ⌘0, ⌘⌥1, ⌘⇧1 and ⌘Ctrl+1 are not", () => {
  assert.equal(S.shortcutOf(press({ ctrlKey: true, key: "1", code: "Digit1" }), true), null);
  assert.equal(S.shortcutOf(press({ metaKey: true, key: "0", code: "Digit0" }), true), null);
  assert.equal(S.shortcutOf(press({ metaKey: true, altKey: true, key: "1", code: "Digit1" }), true), null);
  assert.equal(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "!", code: "Digit1" }), true), null);
  assert.equal(S.shortcutOf(press({ metaKey: true, ctrlKey: true, key: "1", code: "Digit1" }), true), null);
});

test("elsewhere: Ctrl+1–9 (Ctrl alone); the Windows key with a digit is the system's", () => {
  assert.deepEqual(S.shortcutOf(press({ ctrlKey: true, key: "3", code: "Digit3" }), false), { action: "project", index: 3 });
  assert.equal(S.shortcutOf(press({ metaKey: true, key: "3", code: "Digit3" }), false), null);
});

test("a held key's repeats, an input method's press, and one already taken are not", () => {
  const k = { metaKey: true, key: "2", code: "Digit2" };
  assert.equal(S.shortcutOf(press({ ...k, repeat: true }), true), null);
  assert.equal(S.shortcutOf(press({ ...k, isComposing: true }), true), null);
  assert.equal(S.shortcutOf(press({ ...k, keyCode: 229 }), true), null);
  assert.equal(S.shortcutOf(press({ ...k, defaultPrevented: true }), true), null);
});

test("⌘, Settings; ⌘⇧H Home, ⌘⇧I Inbox, ⌘⇧F Files (the letter, or another script's by its place)", () => {
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, key: ",", code: "Comma" }), true), { action: "settings" });
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "H", code: "KeyH" }), true), { action: "home" });
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "I", code: "KeyI" }), true), { action: "inbox" });
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "F", code: "KeyF" }), true), { action: "files" });
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "Р", code: "KeyH" }), true), { action: "home" });
  // Without Shift, H / I / F are other things' (⌘H hides the app, ⌘I italic, ⌘F Find).
  assert.equal(S.shortcutOf(press({ metaKey: true, key: "h", code: "KeyH" }), true), null);
  assert.equal(S.shortcutOf(press({ metaKey: true, key: "f", code: "KeyF" }), true), null);
  assert.equal(S.shortcutOf(press({ metaKey: true, key: "i", code: "KeyI" }), true), null);
  // Dvorak's H sits elsewhere: the letter decides. So does an accented Latin one.
  assert.equal(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "D", code: "KeyH" }), true), null);
  for (const code of ["KeyH", "KeyI", "KeyF"]) assert.equal(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "É", code }), true), null, code);
  // A Mac's Turkish Q types ı for ⌘⇧ and the key marked I, and i for the İ key: both are Inbox, and ı is no other letter.
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "ı", code: "KeyI" }), true), { action: "inbox" }, "Turkish Q's I");
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "i", code: "Quote" }), true), { action: "inbox" }, "Turkish Q's İ");
  assert.equal(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "ı", code: "KeyR" }), true), null, "ı on another key");
  // Another script's layout has vowel signs and marks over its letters: by the key's place still.
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "็", code: "KeyH" }), true), { action: "home" }, "Thai");
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "÷", code: "KeyI" }), true), { action: "inbox" }, "Arabic");
  assert.deepEqual(S.shortcutOf(press({ metaKey: true, shiftKey: true, key: "[", code: "KeyF" }), true), { action: "files" }, "Arabic");
});

// ------------------------------------------------------------------------------------------------- pressedAction

test("pressedAction: the other listeners' keys are named too (⌘[ ⌘] ⌘K ⌘N ⌘\\), so a native command for them is matched", () => {
  assert.deepEqual(S.pressedAction(press({ metaKey: true, key: "[", code: "BracketLeft" }), true), { action: "back" });
  assert.deepEqual(S.pressedAction(press({ metaKey: true, key: "]", code: "BracketRight" }), true), { action: "forward" });
  assert.deepEqual(S.pressedAction(press({ metaKey: true, key: "k", code: "KeyK" }), true), { action: "search" });
  assert.deepEqual(S.pressedAction(press({ metaKey: true, key: "n", code: "KeyN" }), true), { action: "new" });
  assert.deepEqual(S.pressedAction(press({ metaKey: true, key: "\\", code: "Backslash" }), true), { action: "sidebar" });
  assert.deepEqual(S.pressedAction(press({ metaKey: true, key: "4", code: "Digit4" }), true), { action: "project", index: 4 });
  assert.equal(S.pressedAction(press({ key: "k", code: "KeyK" }), true), null);
  assert.equal(S.pressedAction(press({ metaKey: true, key: "k", code: "KeyK", repeat: true }), true), null);
});

test("off Apple devices: Ctrl+Shift+I (developer tools), Ctrl+Shift+H and Ctrl+Shift+F are never the app's; Ctrl+, is Settings", () => {
  for (const k of ["I", "H", "F"]) assert.equal(S.shortcutOf(press({ ctrlKey: true, shiftKey: true, key: k, code: `Key${k}` }), false), null, `Ctrl+Shift+${k}`);
  assert.deepEqual(S.shortcutOf(press({ ctrlKey: true, key: ",", code: "Comma" }), false), { action: "settings" });
});

test("pressedAction reads a real KeyboardEvent's fields, getters on its prototype (no own properties)", () => {
  const proto = {};
  const fake = (over) => {
    const o = press(over);
    const p = Object.create(proto);
    const e = Object.create(p);
    for (const [k, v] of Object.entries({ isComposing: false, keyCode: 0, repeat: false, defaultPrevented: false, ...o })) Object.defineProperty(p, k, { get: () => v, enumerable: false });
    assert.equal(Object.keys(e).length, 0);
    return e;
  };
  const cases = [
    [{ metaKey: true, key: "[", code: "BracketLeft" }, { action: "back" }],
    [{ metaKey: true, key: "]", code: "BracketRight" }, { action: "forward" }],
    [{ metaKey: true, key: "1", code: "Digit1" }, { action: "project", index: 1 }],
    [{ metaKey: true, key: "k", code: "KeyK" }, { action: "search" }],
    [{ metaKey: true, key: "n", code: "KeyN" }, { action: "new" }],
    [{ metaKey: true, key: "\\", code: "Backslash" }, { action: "sidebar" }],
    [{ metaKey: true, key: ",", code: "Comma" }, { action: "settings" }],
    [{ metaKey: true, shiftKey: true, key: "H", code: "KeyH" }, { action: "home" }],
  ];
  for (const [over, want] of cases) assert.deepEqual(S.pressedAction(fake(over), true), want, JSON.stringify(over));
});

test("chordFor: each action's chord is the one its own listener reads (pressedAction names it back)", () => {
  for (const apple of [true, false]) {
    for (const s of [{ action: "project", index: 3 }, { action: "back" }, { action: "forward" }, { action: "search" }, { action: "new" }, { action: "sidebar" }, { action: "settings" }]) {
      const c = S.chordFor(s, apple);
      assert.equal(c.bubbles && c.cancelable && c.composed, true);
      // Back and Forward are ⌘ chords everywhere (navKeys reads ⌘ alone); the rest take the platform's modifier.
      const cmd = s.action === "back" || s.action === "forward" ? true : apple;
      assert.equal(c.metaKey, cmd, JSON.stringify(s));
      assert.equal(c.ctrlKey, !cmd, JSON.stringify(s));
      assert.deepEqual(S.pressedAction(c, apple), s, `${apple} ${JSON.stringify(s)}`);
    }
  }
  for (const action of ["home", "inbox", "files"]) {
    const c = S.chordFor({ action }, true);
    assert.equal(c.metaKey && c.shiftKey && !c.ctrlKey, true);
    assert.deepEqual(S.pressedAction(c, true), { action });
  }
});

// ------------------------------------------------------------------------------------------------- parseShortcut

test("parseShortcut: every listed action; a project's slot 1–9 alone", () => {
  for (const a of S.SHORTCUT_ACTIONS.filter((x) => x !== "project")) assert.deepEqual(S.parseShortcut({ action: a }), { action: a });
  assert.deepEqual(S.parseShortcut({ action: "project", index: 1 }), { action: "project", index: 1 });
  assert.deepEqual(S.parseShortcut({ action: "project", index: 9 }), { action: "project", index: 9 });
  // Extra keys are dropped, never read.
  assert.deepEqual(S.parseShortcut({ action: "home", index: 3, href: "javascript:alert(1)" }), { action: "home" });
});

test("parseShortcut: anything off the list is dropped", () => {
  for (const d of [null, undefined, "home", 7, [], {}, { action: "eval" }, { action: "__proto__" }, { action: "toString" }, { action: "HOME" }, { action: "project" }, { action: "project", index: 0 }, { action: "project", index: 10 }, { action: "project", index: 1.5 }, { action: "project", index: "1" }, { action: "project", index: Number.NaN }]) {
    assert.equal(S.parseShortcut(d), null, JSON.stringify(d));
  }
});

// ------------------------------------------------------------------------------------------------- projectAt

test("projectAt: the rail's order with archived projects left out; past the end, nothing", () => {
  const ps = [{ id: "a" }, { id: "x", state: "archived" }, { id: "b", state: "active" }, { id: "c" }];
  assert.equal(S.projectAt(ps, 1), "a");
  assert.equal(S.projectAt(ps, 2), "b");
  assert.equal(S.projectAt(ps, 3), "c");
  assert.equal(S.projectAt(ps, 4), null);
  assert.equal(S.projectAt(ps, 0), null);
  assert.equal(S.projectAt([], 1), null);
});

// ------------------------------------------------------------------------------------------------- createDedupe

test("createDedupe: the same action within 80ms is recent; later, or another slot, is not", () => {
  let t = 1000;
  const d = S.createDedupe(() => t);
  d.mark({ action: "project", index: 2 });
  assert.equal(d.recent({ action: "project", index: 2 }), true);
  assert.equal(d.recent({ action: "project", index: 3 }), false);
  assert.equal(d.recent({ action: "back" }), false);
  t += 79;
  assert.equal(d.recent({ action: "project", index: 2 }), true);
  t += 1;
  assert.equal(d.recent({ action: "project", index: 2 }), false);
  assert.equal(S.DEDUPE_MS, 80);
});

// ------------------------------------------------------------------------------------------------- installAppShortcuts

const N = await load("shell/navKeys");
const NS = await load("shell/newShortcut");
const R = await load("shell/sidebarResize");

/**
 * A page small enough to read: a window whose listeners run in their phases (the window's capture, then the target's
 * own handlers, then the window's bubbling ones), elements with handlers of their own, and the app's other listeners as
 * they read their keys (navKeys itself; Search's ⌘K and the sidebar's ⌘\ through `installHoldToggle`, as Search.tsx and
 * SidebarResize.tsx mount them; New thread's ⌘N as it tests it).
 */
function world({ apple = true, paused = false, overlay = false, dialog = false, typing = false, projects = [{ id: "p1" }, { id: "gone", state: "archived" }, { id: "p2" }], canBack = true } = {}) {
  const ls = [];
  const did = [];
  let t = 0;
  const event = (init, isTrusted) => ({
    type: "keydown",
    repeat: false,
    isComposing: false,
    keyCode: 0,
    ...init,
    isTrusted,
    defaultPrevented: false,
    stopped: false,
    halted: false,
    target: null,
    preventDefault() {
      if (this.cancelable !== false) this.defaultPrevented = true;
    },
    stopPropagation() {
      this.stopped = true;
    },
    stopImmediatePropagation() {
      this.stopped = this.halted = true;
    },
    composedPath() {
      return [this.target];
    },
  });
  const run = (e, list) => {
    for (const fn of list) {
      if (e.halted) return;
      fn(e);
    }
  };
  const dispatch = (e, target) => {
    e.target = target;
    run(e, ls.filter((l) => l.type === e.type && l.capture).map((l) => l.fn));
    if (!e.stopped && target !== win) run(e, target.handlers);
    if (!e.stopped) run(e, ls.filter((l) => l.type === e.type && !l.capture).map((l) => l.fn));
    return !e.defaultPrevented;
  };
  const win = {
    addEventListener: (type, fn, capture) => ls.push({ type, fn, capture: !!capture }),
    removeEventListener: (type, fn, capture) => {
      const i = ls.findIndex((l) => l.type === type && l.fn === fn && l.capture === !!capture);
      if (i >= 0) ls.splice(i, 1);
    },
    dispatchEvent: (e) => dispatch(e, win),
  };
  const element = (isField) => {
    const el = { handlers: [], isContentEditable: false, closest: (s) => (isField && s.includes("input") ? el : null), dispatchEvent: (e) => dispatch(e, el) };
    return el;
  };
  const body = element(false);
  const focus = typing ? element(true) : body;
  const box = { getClientRects: () => [1], matches: () => false, closest: () => null };
  const doc = {
    body,
    activeElement: focus,
    querySelectorAll: (sel) => (overlay && !sel.includes(":popover-open") ? [box] : []),
    querySelector: (sel) => (dialog && sel.includes("dialog") ? box : null),
  };
  const isPaused = () => paused;
  const stop = S.installAppShortcuts(win, doc, {
    apple,
    now: () => t,
    paused: isPaused,
    projects: () => projects,
    openProject: (id) => did.push(`project:${id}`),
    home: () => did.push("home"),
    inbox: () => did.push("inbox"),
    files: () => did.push("files"),
    settings: () => did.push("settings"),
    keyEvent: (init) => event(init, false),
  });
  // The app's other listeners, as App.tsx, Search.tsx and SidebarResize.tsx have them.
  const stopNav = N.installNavKeys(win, doc, { back: () => (did.push("back"), canBack), forward: () => (did.push("forward"), true), paused: isPaused });
  S.installHoldToggle(win, { match: S.isSearchShortcut, ready: () => !paused, toggle: () => did.push("search") });
  win.addEventListener("keydown", (e) => {
    if (NS.isNewThreadShortcut(e, apple) && !paused && !NS.hasBlockingDialog(doc)) (e.preventDefault(), did.push("new"));
  });
  S.installHoldToggle(win, { match: (e) => R.isToggleShortcut(e, !!doc.activeElement?.closest?.("input")), ready: () => !paused, toggle: () => did.push("sidebar") });
  return {
    win,
    doc,
    did,
    focus,
    element,
    count: () => ls.length,
    stop: () => (stop(), stopNav()),
    stopShortcuts: stop,
    tick: (ms) => (t += ms),
    /** The member's own key, on what has the focus. */
    key: (over, target = focus) => {
      const e = event(press(over), true);
      dispatch(e, target);
      return e;
    },
    up: () => run({ type: "keyup" }, ls.filter((l) => l.type === "keyup").map((l) => l.fn)),
    blur: () => run({ type: "blur" }, ls.filter((l) => l.type === "blur").map((l) => l.fn)),
    bridge: (detail) => run({ type: "pill:shortcut", detail }, ls.filter((l) => l.type === "pill:shortcut").map((l) => l.fn)),
  };
}

const CHORD = {
  project: { metaKey: true, key: "2", code: "Digit2" },
  back: { metaKey: true, key: "[", code: "BracketLeft" },
  forward: { metaKey: true, key: "]", code: "BracketRight" },
  search: { metaKey: true, key: "k", code: "KeyK" },
  new: { metaKey: true, key: "n", code: "KeyN" },
  sidebar: { metaKey: true, key: "\\", code: "Backslash" },
  home: { metaKey: true, shiftKey: true, key: "H", code: "KeyH" },
  inbox: { metaKey: true, shiftKey: true, key: "I", code: "KeyI" },
  files: { metaKey: true, shiftKey: true, key: "F", code: "KeyF" },
  settings: { metaKey: true, key: ",", code: "Comma" },
};

test("⌘2 opens the rail's 2nd open project and takes the key; ⌘9 past the rail's end is left alone", () => {
  const w = world();
  const e = w.key({ metaKey: true, key: "2", code: "Digit2" });
  assert.deepEqual(w.did, ["project:p2"]);
  assert.equal(e.defaultPrevented, true);
  const far = w.key({ metaKey: true, key: "9", code: "Digit9" });
  assert.deepEqual(w.did, ["project:p2"]);
  assert.equal(far.defaultPrevented, false);
});

test("⌘1, ⌘, and ⌘⇧H run with the focus in a composer; one an editor took first is left to it", () => {
  const w = world({ typing: true });
  w.key(CHORD.project);
  w.key({ metaKey: true, key: "1", code: "Digit1" });
  w.key(CHORD.settings);
  w.key(CHORD.home);
  w.focus.handlers.push((e) => e.shiftKey && e.preventDefault());
  w.key(CHORD.home);
  assert.deepEqual(w.did, ["project:p2", "project:p1", "settings", "home"]);
});

test("nothing runs while the app is covered, under a sheet or menu, or under a non-modal dialog (a PDF form field's)", () => {
  for (const o of [{ paused: true }, { overlay: true }, { dialog: true }]) {
    const w = world(o);
    const e = w.key({ metaKey: true, key: "1", code: "Digit1" });
    w.key(CHORD.settings);
    w.key(CHORD.inbox);
    w.bridge({ action: "project", index: 1 });
    w.bridge({ action: "files" });
    assert.deepEqual(w.did, [], JSON.stringify(o));
    assert.equal(e.defaultPrevented, false);
  }
});

test("⌘, / ⌘⇧H / ⌘⇧I / ⌘⇧F: Settings, Home, Inbox, Files", () => {
  const w = world();
  for (const a of ["settings", "home", "inbox", "files"]) w.key(CHORD[a]);
  assert.deepEqual(w.did, ["settings", "home", "inbox", "files"]);
});

test("off Apple devices: Ctrl+digits and Ctrl+, are the app's; Ctrl+Shift+I / H / F and the Windows key with a digit are not taken", () => {
  const w = world({ apple: false });
  w.key({ ctrlKey: true, key: "1", code: "Digit1" });
  w.key({ ctrlKey: true, key: ",", code: "Comma" });
  for (const k of ["I", "H", "F"]) assert.equal(w.key({ ctrlKey: true, shiftKey: true, key: k, code: `Key${k}` }).defaultPrevented, false, `Ctrl+Shift+${k}`);
  assert.equal(w.key({ metaKey: true, key: "2", code: "Digit2" }).defaultPrevented, false);
  assert.deepEqual(w.did, ["project:p1", "settings"]);
});

test("a held shortcut steps once: its repeats are absorbed, never run again, until the key is let go (keyup or blur)", () => {
  for (const [name, chord] of [["⌘⇧H", CHORD.home], ["⌘,", CHORD.settings], ["⌘2", CHORD.project]]) {
    const w = world();
    w.key(chord);
    const r1 = w.key({ ...chord, repeat: true });
    const r2 = w.key({ ...chord, repeat: true });
    assert.equal(w.did.length, 1, name);
    assert.equal(r1.defaultPrevented && r2.defaultPrevented, true, `${name}: repeats taken from the browser`);
    w.up();
    assert.equal(w.key({ ...chord, repeat: true }).defaultPrevented, false, `${name}: let go, a stray repeat is not held`);
    w.key(chord);
    w.blur();
    assert.equal(w.key({ ...chord, repeat: true }).defaultPrevented, false, `${name}: blur lets go`);
    assert.equal(w.did.length, 2, name);
  }
  // A press the app did not take (past the rail's end): its repeats are not held either.
  const w = world();
  w.key({ metaKey: true, key: "9", code: "Digit9" });
  assert.equal(w.key({ metaKey: true, key: "9", code: "Digit9", repeat: true }).defaultPrevented, false);
});

test("the bridge: every listed action runs through its own listener, and the member's key for it within 80ms is stopped", () => {
  for (const action of Object.keys(CHORD)) {
    const w = world();
    const detail = action === "project" ? { action, index: 2 } : { action };
    w.bridge(detail);
    const want = action === "project" ? "project:p2" : action;
    assert.deepEqual(w.did, [want], action);
    w.tick(10);
    const dup = w.key(CHORD[action]);
    assert.equal(dup.halted, true, `${action}: the real key stopped`);
    assert.deepEqual(w.did, [want], `${action}: run once`);
    w.tick(100);
    w.key(CHORD[action]);
    assert.equal(w.did.length, 2, `${action}: a later press runs`);
  }
});

test("the bridge: off the list, or a slot out of range, does nothing", () => {
  const w = world();
  for (const d of [{ action: "eval" }, { action: "project", index: 12 }, "home", { action: "project", index: "1" }, null]) w.bridge(d);
  assert.deepEqual(w.did, []);
});

test("the bridge: an Office editor with the focus that owns the chord (Sheets' ⌘\\, Slides' ⌘⇧H) takes it; the app does not run", () => {
  const w = world();
  const editor = w.element(false);
  const got = [];
  editor.handlers.push((e) => {
    if ((e.key === "\\" && e.metaKey) || (e.key === "H" && e.metaKey && e.shiftKey)) (got.push(e.key), e.preventDefault(), e.stopPropagation());
  });
  w.doc.activeElement = editor;
  w.bridge({ action: "sidebar" });
  w.bridge({ action: "home" });
  assert.deepEqual(got, ["\\", "H"]);
  assert.deepEqual(w.did, []);
  // Taken: the member's own key for the same press within 80ms is stopped, so the editor never runs it twice.
  w.tick(5);
  assert.equal(w.key(CHORD.sidebar, editor).halted, true);
  assert.deepEqual(got, ["\\", "H"]);
});

test("the bridge: a window capture listener that owns the chord (Docs' ⌘\\) takes it; the sidebar does not fold", () => {
  const w = world();
  const got = [];
  w.win.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "\\" && e.metaKey) (got.push("docs"), e.preventDefault(), e.stopImmediatePropagation());
    },
    true,
  );
  w.bridge({ action: "sidebar" });
  assert.deepEqual(got, ["docs"]);
  assert.deepEqual(w.did, []);
});

test("the bridge: a chord nothing took (⌘9 past the rail, ⌘[ in a field, Back with nowhere to go) leaves the member's key alone", () => {
  const far = world();
  far.bridge({ action: "project", index: 9 });
  assert.deepEqual(far.did, []);
  assert.equal(far.key({ metaKey: true, key: "9", code: "Digit9" }).halted, false);
  const typing = world({ typing: true });
  typing.bridge({ action: "back" });
  assert.deepEqual(typing.did, []);
  assert.equal(typing.key(CHORD.back).halted, false);
  const nowhere = world({ canBack: false });
  nowhere.bridge({ action: "back" });
  assert.equal(nowhere.key(CHORD.back).halted, false);
});

test("the bridge keeps each listener's guards: in a field, Back and the sidebar wait; a project, Search, New thread and Settings do not", () => {
  const w = world({ typing: true });
  w.bridge({ action: "back" });
  w.bridge({ action: "sidebar" });
  assert.deepEqual(w.did, []);
  for (const d of [{ action: "project", index: 1 }, { action: "search" }, { action: "new" }, { action: "settings" }]) w.bridge(d);
  assert.deepEqual(w.did, ["project:p1", "search", "new", "settings"]);
});

test("one press, the page's key first: the native command for it within 80ms is dropped; after, it runs", () => {
  const w = world();
  w.key({ metaKey: true, key: "1", code: "Digit1" });
  w.tick(10);
  w.bridge({ action: "project", index: 1 });
  w.key(CHORD.back);
  w.bridge({ action: "back" });
  assert.deepEqual(w.did, ["project:p1", "back"]);
  w.tick(100);
  w.bridge({ action: "project", index: 1 });
  assert.deepEqual(w.did, ["project:p1", "back", "project:p1"]);
});

test("stopping takes every listener off the window", () => {
  const w = world();
  w.stop();
  assert.equal(w.count(), 7, "only the other listeners are left: Search's and the sidebar's (keydown, keyup, blur each) and New thread's");
});

// ------------------------------------------------------------------------------------------------- the native catalog

test("KeyCommands.swift: every command's event detail is one the page accepts, and every action has a command", () => {
  const swift = readFileSync(new URL("../../../../mobile/ios/App/App/KeyCommands.swift", import.meta.url), "utf8");
  const script = swift.slice(swift.indexOf("var script: String"), swift.indexOf("func keyCommand("));
  const details = [...script.matchAll(/detail:(\{[^}]*\})/g)].map((m) => m[1]);
  assert.equal(details.length, 18);
  const seen = new Set();
  for (const d of details) {
    const parsed = S.parseShortcut(JSON.parse(d.replace(/(\w+):/g, '"$1":')));
    assert.ok(parsed, d);
    seen.add(parsed.action);
  }
  assert.deepEqual([...seen].sort(), [...S.SHORTCUT_ACTIONS].sort());
  // Projects 1–9, each once.
  assert.deepEqual(details.filter((d) => d.includes('"project"')).map((d) => Number(/index:(\d)/.exec(d)[1])), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
  // A held key steps once: iOS 26's SDK told not to repeat a command (behind the compiler and OS checks), older ones
  // dropping the repeats in MainViewController (the gate, reset on key-up and cancel).
  const builder = swift.slice(swift.indexOf("func keyCommand("), swift.indexOf("static func keyCommands("));
  assert.match(builder, /#if compiler\(>=6\.2\)\s*if #available\(iOS 26\.0, \*\) \{\s*command\.repeatBehavior = \.nonRepeatable\s*\}\s*#endif/);
  assert.match(swift, /struct PillKeyCommandRepeatGate \{[\s\S]*static let window: TimeInterval = 0\.55[\s\S]*mutating func shouldDrop\(id: String, now: TimeInterval\) -> Bool[\s\S]*mutating func reset\(\)/);
  const vc = readFileSync(new URL("../../../../mobile/ios/App/App/MainViewController.swift", import.meta.url), "utf8");
  assert.match(vc, /private var legacyRepeatGate = PillKeyCommandRepeatGate\(\)/);
  assert.match(vc, /legacyRepeatGate\.shouldDrop\(id: shortcut\.rawValue, now: ProcessInfo\.processInfo\.systemUptime\)\s*\{\s*return\s*\}\s*#endif\s*webView\.evaluateJavaScript/);
  for (const end of ["pressesEnded", "pressesCancelled"]) assert.match(vc, new RegExp(`override func ${end}\\([^)]*\\) \\{\\s*legacyRepeatGate\\.reset\\(\\)\\s*super\\.${end}\\(presses, with: event\\)`), end);
});

// ------------------------------------------------------------------------------------------------- the wiring

test("App.tsx mounts the shortcuts beside the nav keys, paused as they are; the bridge's chords reach their own listeners", () => {
  const app = readFileSync(new URL("../App.tsx", import.meta.url), "utf8");
  const nav = app.indexOf("stopNavKeys = installNavKeys(");
  const own = app.indexOf("stopShortcuts = installAppShortcuts(");
  assert.ok(nav > 0 && own > nav && own - nav < 600, "installAppShortcuts right after installNavKeys");
  assert.match(app, /paused: \(\) => untrack\(sync\)\.gate \|\| appLocked\(\),\n\s+projects: \(\) => untrack\(model\.projects\)/);
  assert.match(app, /onCleanup\(\(\) => stopShortcuts\?\.\(\)\)/);
  assert.match(app, /openProject: \(id\) => go\(\{ project: id, screen: \{ kind: "none" \} \}, \{ under: null \}\)/);
  const call = app.slice(own, app.indexOf("});", own));
  for (const gone of ["back", "forward:", "search:", "newThread:", "sidebar:"]) assert.ok(!new RegExp(`^\\s+${gone}`, "m").test(call), `no direct ${gone}`);
});

test("main.tsx loads the hover lift right after the coarse-pointer sheet", () => {
  const main = readFileSync(new URL("../main.tsx", import.meta.url), "utf8");
  const a = main.indexOf('import "./design/tablet-touch.css";');
  const b = main.indexOf('import "./design/pointer-hover.css";');
  assert.ok(a > 0 && b > a);
  // Nothing imported between them.
  assert.equal(main.slice(a, b).match(/^import /gm).length, 1);
});

/** The clear-edge buttons pointer-hover.css casts no shade from: the Inbox's 32px circles (Dismiss, Tick, More, Snooze), a
 *  code block's 32px Wrap and Copy (a markdown code header; Play's command block), a Settings count's 36px presses, and
 *  an outcome head's Copy ID and More, an open task's Find and a View's way to another (32px in a finger's 44px box,
 *  tablet-touch.css; icon-choice.css), and the sidebar head's Search and New (36px in a finger's 44px box, sidebar-ux.css; a mouse's take the shade from a rule of their own). */
const CLEAR_EDGE = [".akno-x", ".apr", ".akd-more", ".akr .ra button", '[data-markdown="code-header"] button.u-wrap', '[data-markdown="code-header"] button.u-copy', ".cbhd .u-ib", ".us-step > .u-ib", ".mh.omh > .omc", ".mh.omh > .omb", ".mh.omh > .omb > .ib", ".tkd > .ih > .tf-open", ".u-bar-end > .vw-switch", ".sh .ib"];

/** A selector list split at its top-level commas (never one inside `:is(…)`, `:not(…)` or `[…]`). */
const splitTop = (list) => {
  const out = [];
  let depth = 0, at = 0;
  for (let i = 0; i < list.length; i++) {
    const c = list[i];
    if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (c === "," && depth === 0) out.push(list.slice(at, i).trim()), (at = i + 1);
  }
  out.push(list.slice(at).trim());
  return out.filter(Boolean);
};

/** The two shade rules of pointer-hover.css (comments gone): each `.u-ib` rule's declaration and its last `:not(…)` list. */
const shadeExclusions = (css) =>
  [...css.matchAll(/([^{}]*\.u-ib, \.scp-b\):(?:hover|active)[^{}]*)\{\s*(box-shadow:[^;]*)/g)].map(([, sel, decl]) => {
    const head = splitTop(sel).find((s) => s.includes(".u-ib, .scp-b)"));
    const open = head.lastIndexOf(":not(");
    return { decl: decl.trim(), not: splitTop(head.slice(open + 5, head.lastIndexOf(")"))) };
  });

/** One `:is(…)` (or `:where(…)`) expanded into a selector per argument, until none is left; quotes and the spaces round
 *  a combinator dropped, so `[data-markdown=code-header] :is(button.u-wrap,button.u-copy)` reads as the exclusion does. */
const expand = (sel) => {
  const m = /:(?:is|where)\(/.exec(sel);
  if (!m) return [sel.replace(/["']/g, "").replace(/\s*([>+~])\s*/g, "$1").replace(/\s+/g, " ").trim()];
  let depth = 1, i = m.index + m[0].length;
  for (; i < sel.length && depth; i++) depth += sel[i] === "(" ? 1 : sel[i] === ")" ? -1 : 0;
  const args = splitTop(sel.slice(m.index + m[0].length, i - 1));
  return args.flatMap((a) => expand(sel.slice(0, m.index) + a + sel.slice(i)));
};

test("pointer-hover.css: a fine pointer alone; motion only without reduced motion; each target's own hover, press and edge kept", () => {
  const raw = readFileSync(new URL("../design/pointer-hover.css", import.meta.url), "utf8");
  const css = raw.replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(css, /@media \(hover: hover\) and \(pointer: fine\), \(any-hover: hover\) and \(any-pointer: fine\) \{/);
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/);
  // Movement by `translate` / `scale` only, never `transform` (an element's own transform kept).
  assert.doesNotMatch(css.replace(/transition:[^;]*;/g, ""), /transform\s*:/);
  // No colour of its own beyond shade: no orange, no hex; no surface cached on .bd (each element reads its own step).
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|orange/i);
  assert.doesNotMatch(css, /--_lift-surface/);
  assert.match(css, /:is\(html\[data-mode="paper"\] \.bd, \.pd\[data-mode="paper"\]\)/);
  // The surface step only on the fill-less ones: the rail's tiles and the dock's tabs.
  const fill = css.slice(0, css.indexOf("background-color: var(--u-step"));
  const fillRule = fill.slice(fill.lastIndexOf("}") + 1);
  assert.match(fillRule, /:is\(\.rail > button, \.u-dock-b:not\(\.u-dock-new\)\)/);
  assert.doesNotMatch(fillRule, /\.u-ib|\.scp-b|\.ib\b/);
  // The kit's icon buttons (an open task's Find among them) take their fill and their ink from the kit's own rule, under a
  // trackpad beside a finger as under a mouse, never under a finger alone: the colour alone (the shorthand would undo a
  // circle's clip), so Find needs no rule of its own here.
  assert.doesNotMatch(css, /\.tf-open:hover:not\([^{]*\{\s*background/);
  const kit = readFileSync(new URL("../design/unified.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(kit, /@media \(hover: hover\), \(any-hover: hover\) and \(any-pointer: fine\) \{\s*\.u-ib:hover:not\(:disabled\) \{\s*background-color: var\(--u-step\);\s*color: var\(--u-text\);\s*\}\s*\}/);
  assert.equal(kit.match(/\.u-ib:hover/g).length, 1, "the kit's one hover rule for an icon button");
  // Where that step is the surface's own tone (a code block, Play's, a session ID's pill), or no fill is wanted (History's
  // filters), a trackpad beside a finger takes what a mouse does there: colours alone, outside the motion's block.
  const beside = css.indexOf("@media (hover: none) {");
  assert.ok(beside > css.indexOf("background-color: var(--u-step") && beside < css.indexOf("@media (prefers-reduced-motion"), "the trackpad's own fills, outside the motion");
  const fills = css.slice(beside, css.indexOf("@media (prefers-reduced-motion"));
  assert.doesNotMatch(fills, /background:/);
  for (const sel of ['[data-markdown="code-header"] :is(button.u-wrap, button.u-copy)', ".cbhd .u-ib", ".um-int-session > .u-ib", ".ih .ih-find > .ih-fb"]) assert.ok(fills.includes(sel), sel);
  // The kit's button keeps its own transition; the dock and the kit's button never take the extra scale.
  assert.match(css, /\.bd \.u-btn\.u-btn \{\s*transition:\s*transform 80ms var\(--u-ease-out\),\s*opacity 80ms linear,/);
  const scale = css.slice(0, css.indexOf("scale: 0.98"));
  const scaleRule = scale.slice(scale.lastIndexOf("}") + 1);
  assert.doesNotMatch(scaleRule.replace(/:not\([^)]*\.u-btn\)/, ""), /\.u-btn|\.u-dock/);
  // The clear-edge ones (a circle painted inside a 44px box) never take the shade, under the hover or the press: one list,
  // the same on both rules.
  const lists = shadeExclusions(css);
  assert.deepEqual(lists.map((l) => l.decl), ["box-shadow: 0 1px 2px var(--_lift-shade)", "box-shadow: none"]);
  assert.deepEqual(lists[0].not, lists[1].not, "the hover's and the press's shade exclusions are the same list");
  for (const sel of CLEAR_EDGE) assert.ok(lists[0].not.includes(sel), `no shade on ${sel}`);
  assert.equal(lists[0].not.filter((s) => CLEAR_EDGE.includes(s)).length, CLEAR_EDGE.length);
  // The lift's exclusion weighs nothing (`:where`): the lift rule is the press rule's first selector with `:hover` for
  // `:active` and that clause added, so the two weigh the same and the press, later, sets every lifted control back
  // down (a heavier exclusion once outweighed it: itm_01MACFQEW07E53W0JFFKCV059B).
  const prelude = (decl) => {
    const at = css.indexOf(decl);
    assert.ok(at > 0, decl);
    return css.slice(css.lastIndexOf("}", at) + 1, css.lastIndexOf("{", at)).trim();
  };
  const INBOX = ':not(:where(.akno-x, .apr, .akd-more, .akr .ra :is(button, [role="button"])))';
  const lift = prelude("translate: 0 -1px;");
  assert.ok(lift.endsWith(INBOX), `the lift's Inbox exclusion, weightless: ${lift}`);
  const press = prelude("translate: 0 0;").split(/,\s*\n\s*/)[0];
  assert.equal(lift.slice(0, -INBOX.length).replace(":hover:not(", ":active:not("), press, "the lift weighs what the press does");
  for (const sel of [".rail > button", ":is(.thh, .mh, .pgh, .sh) .ib", ".u-dock-new > i", ".u-btn", ".u-ib", ".btn", ".chip", ".scp-b"]) assert.ok(css.includes(sel), sel);
  assert.match(css, /:not\(:disabled, \[aria-disabled="true"\], \.drg, \[data-dragging\]\)/);
});

/** Where a selector's subject compound (the element it styles) starts: just past its last combinator outside `(…)` and
 *  `[…]`. Read on `expand`'s output, where `>`, `+` and `~` stand with no spaces round them and a lone space is the
 *  descendant combinator. */
const subjectAt = (sel) => {
  let depth = 0, at = 0;
  for (let i = 0; i < sel.length; i++) {
    const c = sel[i];
    if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (depth === 0 && (c === " " || c === ">" || c === "+" || c === "~")) at = i + 1;
  }
  return at;
};

/** Whether `part` (an expanded selector) names what `sel` styles: a part of `sel` on whole classes or elements, outside any
 *  `:not(…)` or `[…]`, that ends in `sel`'s subject compound. `.cbhd .u-ib` names `.phn .cbhd .u-ib:hover`; an
 *  exclusion that only matches an ancestor or a sibling before a combinator (`[data-markdown=code-header]
 *  button.u-wrap+.u-ib`, whose subject is the `.u-ib`) names nothing. */
const names = (sel, part) => {
  const from = subjectAt(sel);
  for (let i = sel.indexOf(part); i >= 0; i = sel.indexOf(part, i + 1)) {
    const end = i + part.length;
    if (/[\w-]/.test(sel[end] ?? "")) continue;
    if (/[\w-]/.test(part[0]) && /[\w-]/.test(sel[i - 1] ?? "")) continue;
    if (end <= from) continue;
    let depth = 0;
    for (let k = 0; k < i; k++) depth += "([".includes(sel[k]) ? 1 : ")]".includes(sel[k]) ? -1 : 0;
    if (depth === 0) return true;
  }
  return false;
};

/** A declaration block that clips its fill inside the box: `background-clip`, or the `background` shorthand, with a
 *  padding or content box (a shorthand's lone box sets the clip as well as the origin). */
const CLIPS = /(?<![\w-])(?:-webkit-)?background(?:-clip)?\s*:[^;]*\b(?:padding|content)-box\b/;

/** The hover shade rule's targets (`.bd :is(…)`, expanded), and what a rule must style to be one: the subject of each
 *  target that ends on a class (`.u-ib`, `.scp-b`; a head's `.ib`, read wherever it is styled from), the whole target
 *  where its subject is a bare element (`.rail>button`), and a code header's Wrap and Copy (`button.u-wrap`,
 *  `button.u-copy`, the kit's icon buttons in its markup). */
const shadeTargets = (css) => {
  const [, head] = /([^{}]*\.u-ib, \.scp-b\):hover[^{}]*)\{\s*box-shadow:/.exec(css) ?? [];
  assert.ok(head, "pointer-hover.css: the hover shade rule");
  const open = head.indexOf(".bd :is(") + 4;
  let depth = 0, i = open;
  for (; i < head.length; i++) if (head[i] === "(") depth++; else if (head[i] === ")" && !--depth) break;
  const targets = expand(head.slice(open, i + 1));
  return [...new Set(targets.map((t) => (t[subjectAt(t)] === "." ? t.slice(subjectAt(t)) : t))), "button.u-wrap", "button.u-copy"];
};

/** The classes the app writes on a button beside `ib` or `u-ib` (`class="ib bk"`, `outcomeId("ib omc tac")`, a template's
 *  `${…  "ib"} cpi`), each as a selector: a sheet may style the button by one of these alone (`.mh.omh>:is(.omc,.omb)`),
 *  with no `.ib` for the scan to see. Read from every quoted string of `sources` that holds one of the two (`beside`). */
const ibMates = (sources, beside = ["ib", "u-ib"]) => {
  const mates = new Set();
  for (const src of sources) {
    for (const [, , said] of src.matchAll(/(["'`])((?:(?!\1)[^\n])*)\1/g)) {
      const words = said.replace(/[${}()"'`?:]/g, " ").split(/\s+/);
      if (!beside.some((b) => words.includes(b))) continue;
      for (const w of words) if (/^[a-z][\w-]*$/.test(w) && w !== "ib" && w !== "u-ib") mates.add(`.${w}`);
    }
  }
  return [...mates];
};

/** Every clipped rule on a shade target in `sheets` (`[file, css]`, comments gone), and those no exclusion of
 *  `spared` names. */
const clippedTargets = (sheets, targets, spared) => {
  const found = [], bare = [];
  for (const [file, css] of sheets) {
    for (const [, sel, body] of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!CLIPS.test(body)) continue;
      for (const one of splitTop(sel.trim()).flatMap(expand)) {
        if (!targets.some((t) => names(one, t))) continue;
        const at = `${file}: ${one}`;
        found.push(at);
        if (!spared.some((x) => names(one, x))) bare.push(at);
      }
    }
  }
  return { found, bare };
};

/** Clipped `.ib`s the broad `.ib` scan finds that are never a head's (`:is(.thh, .mh, .pgh, .sh) .ib`, what the shade rule
 *  lifts), so pointer-hover.css neither lifts nor shades them: each with why. Each must still be found by the scan, so a
 *  stale entry fails. */
const OFF_HEAD = {
  "design/canvas.css: .vhv .vta>.ib": "HtmlView's toolbar Full screen button (viz/HtmlView.tsx): drawn only in a reply, an ask, a Deliverable, a review or a Wiki doc's body, never under .thh, .mh, .pgh or .sh",
  "design/canvas.css: .cbk .jos .ib": "a command's output's Copy (jobs/Output.tsx) in a command's block (jobs/Play.tsx): in the output's own .jos, drawn only in a reply or a card's answer (md/Reply.tsx), never under .thh, .mh, .pgh or .sh",
  "design/canvas.css: .phn .cbk .jos .ib": "the same Copy in the phone frame",
  "design/canvas.css: .jos>.joa>.ib": "Copy at an output's foot (jobs/Output.tsx): in a reply's command block or the command sheet's body, never under .thh, .mh, .pgh or .sh",
  "design/roles.css: .rlp .rla>.ib": "the Roles page's More button at a role row's end (roles/Roles.tsx, RoleRow): in the list's .rlp-sec, the sibling of the page's .mh or .pgh head, never under it, .thh or .sh",
  "design/roles.css: .phn .rlp .rla>.ib": "the same More button in the phone frame",
  "design/roles.css: .phw .rlp .rla>.ib": "the same More button, by the rule's other phone wrapper (a phone layer's)",
  "design/roles-ux.css: .rlp .rxc>.rxa>.ib": "the redesigned Roles' More button at a row's end (roles/RolesLedger.tsx, RoleMenu): in the list's .rlp-sec, never under a head. On a role's own bar the same button is not clipped",
  "design/roles-ux.css: .phn .rlp .rxc>.rxa>.ib": "the same More button in the phone frame",
  "design/roles-ux.css: .phw .rlp .rxc>.rxa>.ib": "the same More button, by the rule's other phone wrapper (a phone layer's)",
  "design/tablet-touch.css: .bd .app.r27:not(.phn) .asx .amh>.ib": "the Assistant bar's Back and Pre-approve (assistant/Assistant.tsx): plain .ib buttons in its own header.amh, never under .thh, .mh, .pgh or .sh",
};

/** The same for the clipped rules found by a class written beside `ib` (`ibMates`), none a `.u-ib`. */
const OFF_HEAD_MATES = {
  "design/tablet-touch.css: .bd .app.r27:not(.phn) .s10e .tkbar>.xb": "Close task (outcome/Task.tsx): a plain .ib in the task's own .tkbar, never under .thh, .mh, .pgh or .sh",
  "design/tablet-touch.css: .bd .app.r27:not(.phn) .s10e .tkd>.ih>.cpi": "an open task's Copy ID (outcome/Task.tsx): a plain .ib in the task's own header.ih, never under .thh, .mh, .pgh or .sh",
  "design/thread-unified.css: .th>.desk:not([data-wide])>.desk-band>.desk-dn": "Jump to latest over the thread's foot (thread/Desk.tsx): a plain .ib in the Desk's own band, never under .thh, .mh, .pgh or .sh",
  "design/tablet-touch.css: .bd .app.r27:not(.phn) .asx .amh>.btn.apreb": "the Assistant bar's Pre-approve in words (assistant/Assistant.tsx): a .btn, which takes no shade, in its own header.amh",
  "asks/ask-stage.css: .nc-line .nc-go": "a notice's reply line's Send (asks/NoticeCommentBox.tsx): a plain .ib in the notice's foot, never under .thh, .mh, .pgh or .sh",
  "design/high-contrast-later.css: .nc-go.nc-go": "the same Send in Windows' High Contrast, pointed at or not",
};

/** A scan's bare rules less those `off` lists, and the entries of `off` the scan no longer finds. */
const offHead = (scan, off) => ({ bare: scan.bare.filter((at) => !(at in off)), stale: Object.keys(off).filter((at) => !scan.found.includes(at)) });

test("pointer-hover.css: every clipped-fill rule whose subject is a .u-ib, a .ib (bar the listed off-head ones), a .rail>button, a .scp-b or a code header's button.u-wrap / button.u-copy is named by both shade exclusions", () => {
  const css = readFileSync(new URL("../design/pointer-hover.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const targets = shadeTargets(css);
  assert.deepEqual(targets, [".rail>button", ".ib", ".u-ib", ".scp-b", "button.u-wrap", "button.u-copy"]);
  const lists = shadeExclusions(css).map((l) => l.not.flatMap(expand));
  assert.equal(lists.length, 2);
  const src = fileURLToPath(new URL("../", import.meta.url));
  const walk = (d, ext = ".css") => readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(d, e.name), ext) : e.name.endsWith(ext) ? [join(d, e.name)] : []));
  const sheets = walk(src).map((f) => [relative(src, f), readFileSync(f, "utf8").replace(/\/\*[\s\S]*?\*\//g, "")]);
  // The buttons styled by a class of their own, never by `.ib` (an outcome head's `.omc`).
  const mates = ibMates(walk(src, ".tsx").map((f) => readFileSync(f, "utf8")));
  for (const m of [".omc", ".omb", ".tf-open", ".cpi"]) assert.ok(mates.includes(m), `${m} read from the markup: ${mates.join(" ")}`);
  // Each off-head entry is a plain .ib's: its class never written beside a `u-ib`, which is shaded wherever it stands.
  const kit = ibMates(walk(src, ".tsx").map((f) => readFileSync(f, "utf8")), ["u-ib"]);
  assert.ok(kit.includes(".tf-open"), `a .u-ib's class is told apart: ${kit.join(" ")}`);
  for (const at of Object.keys(OFF_HEAD_MATES)) {
    const sel = at.slice(at.indexOf(": ") + 2);
    assert.ok(mates.some((m) => names(sel, m)) && !names(sel, ".u-ib") && !kit.some((m) => names(sel, m)), `OFF_HEAD_MATES ${at}: never a .u-ib`);
  }
  for (const [k, spared] of lists.entries()) {
    const { found, bare } = clippedTargets(sheets, targets, spared);
    const off = offHead({ found, bare }, OFF_HEAD);
    assert.deepEqual(off.bare, [], `${k ? "press" : "hover"}: clipped buttons pointer-hover.css still shades (add each to both shade exclusions)`);
    assert.deepEqual(off.stale, [], `${k ? "press" : "hover"}: OFF_HEAD lists rules the scan no longer finds (take them out)`);
    // The scan finds what it is for: the code headers' Wrap and Copy, Play's command block, Settings' count.
    for (const fam of ["code-header] button.u-wrap", "code-header] button.u-copy", ".cbhd .u-ib", ".us-step>.u-ib"]) assert.ok(found.some((f) => f.includes(fam)), `scan found ${fam}: ${found.join("; ")}`);
    const byMate = clippedTargets(sheets, mates, spared);
    const offMates = offHead(byMate, OFF_HEAD_MATES);
    assert.deepEqual(offMates.bare, [], `${k ? "press" : "hover"}: clipped buttons, styled by a class beside their ib, pointer-hover.css still shades (add each to both shade exclusions)`);
    assert.deepEqual(offMates.stale, [], `${k ? "press" : "hover"}: OFF_HEAD_MATES lists rules the scan no longer finds (take them out)`);
    for (const fam of [".mh.omh>.omc", ".tkd>.ih>.tf-open"]) assert.ok(byMate.found.some((f) => f.endsWith(fam)), `scan found ${fam}: ${byMate.found.join("; ")}`);
    // Not spared, each is caught: the scan sees what it once missed.
    const unspared = clippedTargets(sheets, mates, spared.filter((s) => !/\.(omc|tf-open)$/.test(s))).bare;
    for (const fam of [".mh.omh>.omc", ".tkd>.ih>.tf-open"]) assert.ok(unspared.some((f) => f.endsWith(fam)), `caught when nothing spares it: ${fam}`);
  }
});

test("the clear-edge scan: a background shorthand's clip is seen, and an exclusion on an ancestor or sibling covers nothing", () => {
  const targets = [".rail>button", ".ib", ".u-ib", ".scp-b", "button.u-wrap", "button.u-copy"];
  const spared = ['[data-markdown="code-header"] button.u-wrap', ".cbhd .u-ib", ".us-step > .u-ib"].flatMap(expand);
  const scan = (css) => clippedTargets([["probe.css", css]], targets, spared);
  // The shorthand clips as `background-clip` does: seen, and bare when nothing spares it.
  assert.deepEqual(scan(".x .u-ib{background:var(--step) padding-box}").bare, ["probe.css: .x .u-ib"]);
  assert.deepEqual(scan(".x .scp-b{background: none content-box;}").bare, ["probe.css: .x .scp-b"]);
  assert.deepEqual(scan(".x .u-ib{-webkit-background-clip:padding-box}").bare, ["probe.css: .x .u-ib"]);
  assert.deepEqual(scan(".x .u-ib{background-clip:border-box;background-origin:padding-box;--u-background:padding-box}").found, []);
  // An exclusion matched before a combinator names an ancestor or a sibling, not the button styled.
  assert.deepEqual(scan('[data-markdown="code-header"] button.u-wrap + .u-ib{background-clip:padding-box}').bare, ["probe.css: [data-markdown=code-header] button.u-wrap+.u-ib"]);
  assert.deepEqual(scan(".cbhd .u-ib .ib{background-clip:padding-box}").bare, ["probe.css: .cbhd .u-ib .ib"]);
  assert.deepEqual(scan(".us-step>.u-ib~.u-ib{background:var(--step) padding-box}").bare, ["probe.css: .us-step>.u-ib~.u-ib"]);
  // Inside a `:not(…)`, or on part of a class, it names nothing either.
  assert.deepEqual(scan(".u-ib:not(.cbhd .u-ib){background-clip:padding-box}").bare, ["probe.css: .u-ib:not(.cbhd .u-ib)"]);
  assert.deepEqual(scan(".cbhd .u-ib-x .u-ib{background-clip:padding-box}").bare, ["probe.css: .cbhd .u-ib-x .u-ib"]);
  // Named where it styles: an ancestor before, a state or another class after, each kind of shorthand alike.
  for (const sel of [".phn .cbhd .u-ib", ".cbhd .u-ib:is(:hover,:active):not(:disabled)", ":root .us-step > .u-ib.u-on", '.phn [data-markdown="code-header"] button.u-wrap[aria-pressed="true"]']) {
    const got = scan(`${sel}{background:var(--step) padding-box}`);
    assert.ok(got.found.length && !got.bare.length, `${sel}: ${JSON.stringify(got)}`);
  }
  // The off-head list: it takes out only what it names, and an entry the scan no longer finds is stale.
  const probe = scan(".vhv .vta>.ib{background-clip:padding-box}.x .ib{background-clip:padding-box}");
  assert.deepEqual(offHead(probe, { "probe.css: .vhv .vta>.ib": "" }), { bare: ["probe.css: .x .ib"], stale: [] });
  assert.deepEqual(offHead(scan(".x .ib{background-clip:padding-box}"), { "probe.css: .vhv .vta>.ib": "" }), { bare: ["probe.css: .x .ib"], stale: ["probe.css: .vhv .vta>.ib"] });
  // Each real entry is a clipped .ib alone: never a .u-ib, a rail tile, a .scp-b or a code header's button.
  for (const at of Object.keys(OFF_HEAD)) {
    const sel = at.slice(at.indexOf(": ") + 2);
    assert.ok(names(sel, ".ib") && !targets.filter((t) => t !== ".ib").some((t) => names(sel, t)), `OFF_HEAD ${at}: a .ib only`);
  }
  // A button styled by the class beside its `ib`: read from the markup in each way it is written, and nothing else is.
  assert.deepEqual(ibMates(['<button class="ib xm" />', 'outcomeId("ib omc tac")', '<b class={`${props.class ?? "ib"} cpi`} />', "<b class={`u-ib tf-open${props.class ? ` ${props.class}` : \"\"}`} />", '<i class="lib bib" /><p class="who wr" />']).sort(), [".cpi", ".omc", ".tac", ".tf-open", ".xm"]);
  const styled = ".x .mh.omh>:is(.xm,.omc){background-clip:padding-box}";
  assert.deepEqual(scan(styled).found, [], "by .ib alone it is not seen");
  assert.deepEqual(clippedTargets([["probe.css", styled]], [".xm", ".omc"], [".mh.omh>.xm"]).bare, ["probe.css: .x .mh.omh>.omc"]);
  // Not a shade target at all: not scanned.
  assert.deepEqual(scan(".cbhd .cbp{background-clip:padding-box}").found, []);
  assert.deepEqual(scan(".x>button{background-clip:padding-box}").found, []);
  assert.deepEqual(scan(".rail>button{background-clip:padding-box}").bare, ["probe.css: .rail>button"]);
});

// ------------------------------------------------------------------------------------------------- held toggles (⌘K, ⌘\)

/** A key event for the pure toggle: `preventDefault` noted. */
const ev = (over = {}) => {
  // The defaults first: what `over` says (a repeat, a press already taken) wins.
  const e = { repeat: false, defaultPrevented: false, ...press(over), preventDefault() { this.defaultPrevented = true; } };
  return e;
};

test("isSearchShortcut: ⌘K and Ctrl+K, by the letter or another script's by its place; never with Shift or Alt", () => {
  assert.equal(S.isSearchShortcut(press({ metaKey: true, key: "k", code: "KeyK" })), true);
  assert.equal(S.isSearchShortcut(press({ ctrlKey: true, key: "k", code: "KeyK" })), true);
  assert.equal(S.isSearchShortcut(press({ metaKey: true, key: "л", code: "KeyK" })), true, "Cyrillic: K's place");
  assert.equal(S.isSearchShortcut(press({ metaKey: true, key: "k" })), true, "a synthetic event with no code");
  assert.equal(S.isSearchShortcut(press({ metaKey: true, key: "า", code: "KeyK" })), true, "Thai: K's place");
  for (const key of ["t", "é", "ß", ";", "'", "’", "1"]) assert.equal(S.isSearchShortcut(press({ metaKey: true, key, code: "KeyK" })), false, `a Latin layout's ${key} at K's place`);
  assert.equal(S.isSearchShortcut(press({ metaKey: true, shiftKey: true, key: "K", code: "KeyK" })), false);
  assert.equal(S.isSearchShortcut(press({ metaKey: true, altKey: true, key: "˚", code: "KeyK" })), false);
  assert.equal(S.isSearchShortcut(press({ key: "k", code: "KeyK" })), false);
  assert.equal(S.isSearchShortcut(press({ metaKey: true, key: "j", code: "KeyJ" })), false);
});

test("holdToggle: a held key toggles once; its repeats are absorbed until a key up, then the next press toggles again", () => {
  let n = 0;
  const t = S.holdToggle({ match: S.isSearchShortcut, toggle: () => n++ });
  const first = ev({ metaKey: true, key: "k", code: "KeyK" });
  t.key(first);
  assert.equal(n, 1);
  assert.equal(first.defaultPrevented, true);
  assert.equal(t.held(), true);
  for (let i = 0; i < 5; i++) {
    const r = ev({ metaKey: true, key: "k", code: "KeyK", repeat: true });
    t.key(r);
    assert.equal(r.defaultPrevented, true, "a repeat is the app's: never the browser's Ctrl+K");
  }
  assert.equal(n, 1, "no flicker: the repeats never toggle again");
  t.letGo();
  assert.equal(t.held(), false);
  const again = ev({ metaKey: true, key: "k", code: "KeyK" });
  t.key(again);
  assert.equal(n, 2);
  assert.equal(again.defaultPrevented, true);
});

test("holdToggle: a repeat with no hold of the app's (its first press refused, or let go by a blur) is left to the browser", () => {
  let n = 0;
  let ready = false;
  const t = S.holdToggle({ match: S.isSearchShortcut, ready: () => ready, toggle: () => n++ });
  const covered = ev({ ctrlKey: true, key: "k", code: "KeyK" });
  t.key(covered);
  assert.equal(n, 0);
  assert.equal(covered.defaultPrevented, false, "under the first sync's screen the key is the browser's");
  const r = ev({ ctrlKey: true, key: "k", code: "KeyK", repeat: true });
  t.key(r);
  assert.equal(r.defaultPrevented, false);
  ready = true;
  t.key(ev({ ctrlKey: true, key: "k", code: "KeyK" }));
  assert.equal(n, 1);
  t.letGo(); // blur
  const after = ev({ ctrlKey: true, key: "k", code: "KeyK", repeat: true });
  t.key(after);
  assert.equal(after.defaultPrevented, false, "after a blur a stray repeat is not the app's");
  assert.equal(n, 1);
  // Covered mid-hold: the repeats are no longer taken.
  t.key(ev({ ctrlKey: true, key: "k", code: "KeyK" }));
  ready = false;
  const mid = ev({ ctrlKey: true, key: "k", code: "KeyK", repeat: true });
  t.key(mid);
  assert.equal(mid.defaultPrevented, false);
  assert.equal(n, 2);
});

test("holdToggle: a press something nearer took, one an input method is composing, or another key is left alone", () => {
  let n = 0;
  const t = S.holdToggle({ match: (e) => R.isToggleShortcut(e, false), toggle: () => n++ });
  const taken = ev({ metaKey: true, key: "\\", code: "Backslash" });
  taken.defaultPrevented = true;
  t.key(taken);
  assert.equal(n, 0);
  assert.equal(t.held(), false);
  t.key(ev({ metaKey: true, key: "\\", code: "Backslash", isComposing: true }));
  t.key(ev({ metaKey: true, key: "\\", code: "Backslash", keyCode: 229 }));
  t.key(ev({ metaKey: true, key: "j", code: "KeyJ" }));
  assert.equal(n, 0);
  t.key(ev({ metaKey: true, key: "\\", code: "Backslash" }));
  assert.equal(n, 1);
  // Its repeat, taken first by something nearer: left to it, never toggled.
  const r = ev({ metaKey: true, key: "\\", code: "Backslash", repeat: true });
  r.defaultPrevented = true;
  t.key(r);
  assert.equal(n, 1);
});

test("installHoldToggle: a key up or the window's blur lets the hold go; stopping takes its three listeners off", () => {
  const ls = new Map();
  const win = {
    addEventListener: (type, fn) => ls.set(type, [...(ls.get(type) ?? []), fn]),
    removeEventListener: (type, fn) => ls.set(type, (ls.get(type) ?? []).filter((f) => f !== fn)),
  };
  let n = 0;
  const stop = S.installHoldToggle(win, { match: S.isSearchShortcut, toggle: () => n++ });
  const fire = (type, e = {}) => (ls.get(type) ?? []).forEach((fn) => fn(e));
  const k = (repeat = false) => {
    const e = ev({ metaKey: true, key: "k", code: "KeyK", repeat });
    fire("keydown", e);
    return e;
  };
  k();
  assert.equal(k(true).defaultPrevented, true);
  assert.equal(n, 1);
  fire("keyup");
  k();
  assert.equal(n, 2);
  fire("blur");
  assert.equal(k(true).defaultPrevented, false);
  k();
  assert.equal(n, 3);
  stop();
  assert.equal([...ls.values()].flat().length, 0);
});

test("the page: a held ⌘K opens Search once and a held ⌘\\ folds the sidebar once; the next press after a key up toggles again", () => {
  const w = world();
  for (const chord of [CHORD.search, CHORD.sidebar]) {
    assert.equal(w.key(chord).defaultPrevented, true);
    for (let i = 0; i < 4; i++) assert.equal(w.key({ ...chord, repeat: true }).defaultPrevented, true);
    w.up();
    assert.equal(w.key(chord).defaultPrevented, true);
    w.blur();
  }
  assert.deepEqual(w.did, ["search", "search", "sidebar", "sidebar"]);
  // Covered (the first sync): the key and its repeats are the browser's.
  const c = world({ paused: true });
  assert.equal(c.key(CHORD.search).defaultPrevented, false);
  assert.equal(c.key({ ...CHORD.search, repeat: true }).defaultPrevented, false);
  assert.deepEqual(c.did, []);
});

test("the bridge's ⌘K and ⌘\\ toggle once each through the held-toggle listener; a held real key after it is absorbed", () => {
  const w = world();
  w.bridge({ action: "search" });
  w.bridge({ action: "sidebar" });
  assert.deepEqual(w.did, ["search", "sidebar"]);
  w.tick(100);
  w.key({ ...CHORD.search, repeat: true });
  assert.deepEqual(w.did, ["search", "sidebar"], "a repeat never toggles");
});

test("Search's ⌘K (App.tsx, heard before Search is in) and SidebarResize.tsx's ⌘\\ mount the held toggle; shortcuts.ts reads the focus through navKeys' deepActive", () => {
  const search = readFileSync(new URL("../search/Search.tsx", import.meta.url), "utf8");
  const app = readFileSync(new URL("../App.tsx", import.meta.url), "utf8");
  assert.match(app, /installHoldToggle\(window, \{ match: isSearchShortcut, ready: \(\) => !untrack\(sync\)\.gate, toggle: \(\) => setSearching\(!untrack\(searching\)\) \}\)/);
  assert.doesNotMatch(search, /isSearchShortcut/, "one listener");
  assert.doesNotMatch(search, /e\.key\.toLowerCase\(\) === "k"/);
  const side = readFileSync(new URL("./SidebarResize.tsx", import.meta.url), "utf8");
  assert.match(side, /onCleanup\(installHoldToggle\(window, \{ match: \(e\) => isToggleShortcut\(e, typing\(\)\), ready: \(\) => !phone\(\), toggle: toggleSidebar \}\)\)/);
  const own = readFileSync(new URL("./shortcuts.ts", import.meta.url), "utf8");
  assert.doesNotMatch(own, /function deepActive/);
  assert.match(own, /import \{ deepActive, navKeyBlocked, navKeyOf \} from "\.\/navKeys";/);
  const nav = readFileSync(new URL("./navKeys.ts", import.meta.url), "utf8");
  assert.match(nav, /export function deepActive\(/);
});

test("navKeys' deepActive: the focus through open shadow roots", async () => {
  const N2 = await load("shell/navKeys");
  const inner = { shadowRoot: null };
  const host = { shadowRoot: { activeElement: inner } };
  assert.equal(N2.deepActive({ activeElement: host }), inner);
  assert.equal(N2.deepActive({ activeElement: null }), null);
  assert.equal(N2.deepActive({}), null);
});

test("dock.css: the dock is a panel (its tabs' hover the panel's step), each tab's fill 44px inside its 56px", () => {
  const css = readFileSync(new URL("./dock.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const dock = css.slice(css.indexOf(".u-dock {"), css.indexOf("}", css.indexOf(".u-dock {")));
  assert.match(dock, /--u-surf: var\(--u-panel\);/);
  assert.match(dock, /--u-step: var\(--u-control\);/);
  assert.match(dock, /height: 56px;/);
  const tab = css.slice(css.indexOf(".u-dock-b {"), css.indexOf("}", css.indexOf(".u-dock-b {")));
  assert.match(tab, /box-sizing: border-box;/);
  assert.match(tab, /padding: 6px 0;/);
  assert.match(tab, /background-clip: content-box;/);
  assert.match(tab, /min-height: var\(--u-tap, 44px\);/);
});

test("dock.css: More's dot ring takes the fill's colour under exactly the hover pointer-hover.css fills a dock tab on", () => {
  const strip = (f) => readFileSync(new URL(f, import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  /** The `:hover:not(...)` list (parens matched) of the rule whose body holds `decl`, read after `.u-dock-b:not(.u-dock-new)`. */
  const hoverOf = (css, decl) => {
    const at = css.indexOf(decl);
    assert.ok(at > 0, decl);
    const rule = css.slice(css.lastIndexOf("}", at) + 1, at);
    const tab = rule.indexOf(".u-dock-b:not(.u-dock-new)");
    const from = rule.indexOf(":hover:not(", tab);
    assert.ok(tab >= 0 && from > tab, rule);
    let depth = 0;
    for (let i = from + ":hover:not".length; i < rule.length; i++) {
      if (rule[i] === "(") depth++;
      else if (rule[i] === ")" && --depth === 0) return rule.slice(from, i + 1);
    }
    assert.fail(`unbalanced: ${rule}`);
  };
  const fill = hoverOf(strip("../design/pointer-hover.css"), "background-color: var(--u-step");
  const dock = strip("./dock.css");
  const ring = hoverOf(dock, "border-color: var(--u-step)");
  assert.equal(ring, fill, "the dot's ring and the tab's fill: one hover predicate");
  assert.match(ring, /, \.drg, \[data-dragging\]\)$/);
  // Under the same fine-pointer media and drag guard as the fill.
  const at = dock.indexOf("border-color: var(--u-step)");
  const media = dock.slice(dock.lastIndexOf("@media", at), at);
  assert.match(media, /^@media \(hover: hover\) and \(pointer: fine\), \(any-hover: hover\) and \(any-pointer: fine\) \{\s*:root:not\(\[data-dragging\]\) \.bd \.u-dock-b:not\(\.u-dock-new\):hover/);
  assert.match(media, /> \.u-dock-dot \{\s*$/);
});
