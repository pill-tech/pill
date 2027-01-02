// A composer that takes the focus on its own as it is drawn (a new discussion, a thread with nothing in it yet) never
// takes it from something that takes keys of its own: a field, a dialog, or a widget moved through with the arrow keys
// (`mayTakeFocus`, thread/Composer.tsx). Every widget the thread leaves its keys to (`OWN_KEYS`, thread/follow.ts) is
// one the composer leaves the focus in too.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src/thread");
const composer = readFileSync(resolve(SRC, "Composer.tsx"), "utf8");
const follow = readFileSync(resolve(SRC, "follow.ts"), "utf8");

// The guard and its selector, as the composer has them, run on their own.
const pick = (re, what) => {
  const m = re.exec(composer);
  assert.ok(m, `${what} in Composer.tsx`);
  return m[0];
};
const code = [
  pick(/export const TAKES_KEYS =[\s\S]*?;\n/, "TAKES_KEYS"),
  pick(/export function mayTakeFocus[\s\S]*?\n}\n/, "mayTakeFocus"),
  pick(/export function mayAutoFocusPointer[\s\S]*?\n}\n/, "mayAutoFocusPointer"),
  /export const MODIFIERS[\s\S]*?;\n/.exec(readFileSync(resolve(SRC, "keysTaken.ts"), "utf8"))[0],
  pick(/export function isAutoFocusClearingKey[\s\S]*?\n}\n/, "isAutoFocusClearingKey"),
].join("\n");
const js = ts.transpileModule(code, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
const body = { tag: "BODY" };
const root = { tag: "HTML" };
globalThis.document = { body, documentElement: root };
const { TAKES_KEYS, mayTakeFocus, mayAutoFocusPointer, isAutoFocusClearingKey } = await import(`data:text/javascript,${encodeURIComponent(js)}`);

/** Just enough of a selector for these: a tag name, `[role="x"]`, `[contenteditable]` with its `:not(="false")`. */
function matches(el, sel) {
  const role = /^\[role="([^"]+)"\]$/.exec(sel);
  if (role) return el.role === role[1];
  if (sel.startsWith("[contenteditable]")) return el.editable === true;
  return el.tag === sel.toUpperCase();
}
/** An element, inside `parent`: `closest` walks up as the DOM's does. */
function el(props, parent = null) {
  const e = { isConnected: true, parent, ...props };
  e.closest = (selector) => {
    const sels = selector.split(",").map((s) => s.trim());
    for (let n = e; n; n = n.parent) if (sels.some((s) => matches(n, s))) return n;
    return null;
  };
  return e;
}

test("the page, or a button just pressed (New discussion, a row): the composer may take the focus", () => {
  assert.equal(mayTakeFocus(null), true);
  assert.equal(mayTakeFocus(body), true);
  assert.equal(mayTakeFocus(root), true);
  assert.equal(mayTakeFocus(el({ tag: "BUTTON" })), true);
  assert.equal(mayTakeFocus(el({ tag: "A" }, el({ tag: "NAV" }))), true);
  assert.equal(mayTakeFocus(el({ tag: "INPUT", isConnected: false })), true, "a field gone from the page holds nothing");
});

test("a field, a dialog, or a widget with keys of its own keeps the focus", () => {
  for (const tag of ["INPUT", "TEXTAREA", "SELECT", "DIALOG"]) assert.equal(mayTakeFocus(el({ tag })), false, tag);
  assert.equal(mayTakeFocus(el({ tag: "DIV", editable: true })), false, "contenteditable");
  for (const role of ["dialog", "alertdialog", "menu", "menubar", "listbox", "combobox", "radiogroup", "tree", "slider", "spinbutton"]) {
    assert.equal(mayTakeFocus(el({ tag: "DIV", role })), false, `role=${role}`);
    assert.equal(mayTakeFocus(el({ tag: "BUTTON" }, el({ tag: "DIV", role }))), false, `a button inside role=${role}`);
  }
});

test("every widget the thread leaves its keys to, the composer leaves the focus in", () => {
  const own = /const OWN_KEYS =\s*([\s\S]*?);\n/.exec(follow);
  assert.ok(own, "OWN_KEYS in follow.ts");
  const roles = [...own[1].matchAll(/\[role="([^"]+)"\]/g)].map((m) => m[1]);
  assert.ok(roles.length >= 10, `roles read: ${roles}`);
  for (const r of roles) assert.ok(TAKES_KEYS.includes(`[role="${r}"]`), `role=${r} is in TAKES_KEYS`);
});

/** The screen's pointers, as `matchMedia` answers for them: `primary` is the main one (`fine`, `coarse` or `none`). */
function withPointer(primary, run) {
  const had = Object.getOwnPropertyDescriptor(globalThis, "matchMedia");
  if (primary === undefined) delete globalThis.matchMedia;
  else globalThis.matchMedia = (q) => ({ matches: q === `(pointer: ${primary})`, media: q });
  try {
    return run();
  } finally {
    if (had) Object.defineProperty(globalThis, "matchMedia", had);
    else delete globalThis.matchMedia;
  }
}

test("a mouse or trackpad, or a keyboard alone (no pointer, a headless browser): the composer may take the focus", () => {
  assert.equal(
    withPointer("fine", () => mayAutoFocusPointer()),
    true,
    "pointer: fine",
  );
  assert.equal(
    withPointer("none", () => mayAutoFocusPointer()),
    true,
    "pointer: none",
  );
  assert.equal(
    withPointer(undefined, () => mayAutoFocusPointer()),
    true,
    "no matchMedia",
  );
});

test("a touch screen (pointer: coarse): never, so no keyboard slides up over what was just opened", () => {
  assert.equal(
    withPointer("coarse", () => mayAutoFocusPointer()),
    false,
  );
});

test("the composer asks the pointer and the focus each time before it takes the focus, tried at once once drawn", () => {
  const body = /const autoFocus = \(tries: number\) => \{[\s\S]*?\n  \};\n/.exec(composer)?.[0];
  assert.ok(body, "autoFocus in Composer.tsx");
  assert.match(body, /if \(!mayAutoFocusPointer\(\) \|\| !mayTakeFocus\(pageFocus\(\)\)\) \{\s*settle\(\);\s*return;/, "never on a touch screen, never from a field");
  assert.match(body, /requestAnimationFrame\(\(\) => autoFocus\(tries \+ 1\)\)/, "tried again each frame while not drawn yet");
  // Done only once the focus is in it (M4): a page still inert, or an editor not attached yet, is tried again.
  assert.match(body, /field\.focus\(\);\s*if \(!box\.contains\(document\.activeElement\)\) return again\(\);\s*settle\(\);\s*markAutoFocused\(box\);/);
  // Behind a file over the pane it gives up for good, or it would take the focus from what opened the file as it closes.
  assert.match(body, /if \(box\.contains\(document\.activeElement\) \|\| underFile\(box\)\) \{\s*settle\(\);\s*return;/, "never kept for when a file over it goes");
  assert.match(composer, /queueMicrotask\(\(\) => autoFocus\(0\)\)/, "the first try is not put off to the next frame");
  assert.doesNotMatch(composer, /pointer: fine/, "no screen without a fine pointer is left out");
});

test("a field, a dialog or a menu the member went into since the composer was drawn, or the row or title an inline rename gave the focus back to: it never takes the focus after, however late its field", async () => {
  const { load } = await import("./ts.mjs");
  const { watchKeysTaken, giveFocusBack, focusGivenBack } = await load("thread/keysTaken");
  const doc = new EventTarget();
  const box = el({ tag: "FORM" });
  const own = (x) => x === box || x.parent === box;
  const focus = (target, on = doc) => {
    const e = new Event("focusin");
    Object.defineProperty(e, "target", { value: target });
    on.dispatchEvent(e);
  };
  const w = watchKeysTaken(doc, TAKES_KEYS, own);
  focus(el({ tag: "BUTTON" }));
  assert.equal(w.taken(), false, "a row pressed to get here (the thread's own)");
  focus(el({ editable: true, tag: "DIV" }, box));
  assert.equal(w.taken(), false, "its own words");
  const row = el({ tag: "BUTTON" });
  focus(el({ tag: "INPUT" }, el({ tag: "LI" })));
  focus(row);
  assert.equal(w.taken(), true, "the rename field in the sidebar, then its row given the focus back: the member's");
  const later = watchKeysTaken(doc, TAKES_KEYS, own);
  focus(el({ tag: "DIV", role: "dialog" }));
  assert.equal(later.taken(), true, "a dialog");
  const stopped = watchKeysTaken(doc, TAKES_KEYS, own);
  stopped.stop();
  focus(el({ tag: "INPUT" }));
  assert.equal(stopped.taken(), false, "gone with its composer");
  // What an inline rename gave the focus back to as it ended (begun before the composer was drawn: the double-click's
  // first click opened the thread): the member's while it holds it.
  const page = Object.assign(new EventTarget(), { activeElement: null });
  const button = () => {
    const b = { ownerDocument: page, focus: () => ((page.activeElement = b), focus(b, page)) };
    return b;
  };
  const renamed = button();
  giveFocusBack(renamed);
  assert.equal(focusGivenBack(renamed), true, "the renamed row, given the focus back");
  assert.equal(focusGivenBack(button()), false);
  button().focus();
  assert.equal(focusGivenBack(renamed), false, "forgotten once the focus moves on");
  giveFocusBack(renamed);
  page.dispatchEvent(new Event("pointerdown"));
  assert.equal(focusGivenBack(renamed), false, "forgotten at a press");
  // The focus coming back to it (the window again, the same row) keeps it; a key on it (Enter opens its thread, F2,
  // the arrows) forgets it; a modifier by itself, or a key elsewhere, does not.
  const keyOn = (target, key) => {
    const e = Object.assign(new Event("keydown"), { key });
    Object.defineProperty(e, "target", { value: target });
    page.dispatchEvent(e);
  };
  giveFocusBack(renamed);
  focus(renamed, page);
  assert.equal(focusGivenBack(renamed), true, "focused again: still the member's");
  keyOn(renamed, "Shift");
  keyOn(renamed, "Meta");
  keyOn(button(), "Enter");
  assert.equal(focusGivenBack(renamed), true, "a modifier alone, or a key on something else");
  keyOn(renamed, "Enter");
  assert.equal(focusGivenBack(renamed), false, "Enter on the row: its thread's composer may take the focus");
  giveFocusBack(renamed);
  keyOn(renamed, "ArrowDown");
  assert.equal(focusGivenBack(renamed), false, "an arrow on it");
  // The composer asks it before every try: before its field is there, and before the pointer and the focus.
  const body = /const autoFocus = \(tries: number\) => \{[\s\S]*?\n  \};\n/.exec(composer)?.[0];
  assert.match(body, /if \(autoFocused \|\| untrack\(parked\)\) return;\s*if \(keysTaken\?\.taken\(\) \|\| focusGivenBack\(pageFocus\(\)\)\) \{\s*settle\(\);\s*return;\s*\}\s*const again/);
  // Settled (taken or given up), it watches no more; not yet asked, it watches on (a thread read in after it was drawn).
  assert.match(composer, /const settle = \(\) => \{\s*autoFocused = true;\s*keysTaken\?\.stop\(\);\s*\};/);
  assert.doesNotMatch(body, /autoFocused = true/, "every end of a try goes through settle");
  const sidebar = readFileSync(resolve(SRC, "../shell/Sidebar.tsx"), "utf8");
  const thread = readFileSync(resolve(SRC, "Thread.tsx"), "utf8");
  assert.match(sidebar, /giveFocusBack\(li\?\.querySelector<HTMLElement>\(":scope>\.row"\)\);/, "the sidebar's rename gives its row the focus back so");
  assert.match(thread, /giveFocusBack\(titleH\?\.querySelector<HTMLElement>\("\.th-title-btn"\)\);/, "and the header's its title");
  assert.match(composer, /const watchKeys = \(\) => \(typeof document === "undefined" \? undefined : watchKeysTaken\(document, TAKES_KEYS, \(el\) => !!box\?\.contains\(el\)\)\);\s*let keysTaken = watchKeys\(\);\s*onCleanup\(\(\) => keysTaken\?\.stop\(\)\);/);
});

test("the composers a page lands on (Home, a project) take the focus as they are drawn", () => {
  const app = readFileSync(resolve(SRC, "../App.tsx"), "utf8");
  const project = readFileSync(resolve(SRC, "../project/Project.tsx"), "utf8");
  assert.match(app, /<Composer thread=\{null\} project=\{null\} name=\{assistant\(\)\} autoFocus \/>/);
  assert.match(project, /<Composer thread=\{null\} project=\{props\.id\} name="Hive" autoFocus \/>/);
});

test("a reload by itself and What's New never wait on a composer that took the focus on its own, until the member's hand is on it", () => {
  const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");
  // One reading of typing for the reload, What's New, the sidebar's Cmd/Ctrl+\, the toasts and the PDF's keys
  // (shell/typing.ts), none a copy of its own.
  const fn = /export function typingIn\(el: EventTarget \| null \| undefined, opts: TypingOptions = \{\}\): boolean \{[\s\S]*?\n\}\n/.exec(read("../shell/typing.ts"))?.[0];
  assert.ok(fn, "typingIn in shell/typing.ts");
  assert.match(fn, /if \(el\.closest\?\.\("\[data-autofocused\]"\)\) return false;/);
  assert.match(read("../shell/Update.tsx"), /editing: focus && isTypingActive\(document\),/);
  assert.match(read("../shell/whatsNewState.ts"), /if \(isTypingActive\(document\) \|\| document\.documentElement\.hasAttribute\("data-u-kb"\)\) return "typing";/);
  for (const f of ["../shell/Update.tsx", "../shell/WhatsNew.tsx", "../shell/whatsNewState.ts", "../shell/SidebarResize.tsx", "../kit/Toast.tsx", "../deliverables/adapters/PdfAdapter.tsx", "../deliverables/pdf/pdfEditController.ts"]) {
    assert.doesNotMatch(read(f), /function typing(?:In)?\(|const typingIn = |const TYPED = /, `${f} keeps no copy of its own`);
  }
  // The picture's, the player's and the sheet's keys ask it for any field (waves/active #61502), each as often as it did.
  for (const [f, calls] of [["adapters/ImageAdapter.tsx", 1], ["adapters/MediaAdapter.tsx", 1], ["office/SpreadsheetEditor.tsx", 2]]) {
    const src = read(`../deliverables/${f}`);
    assert.doesNotMatch(src, /\bisField\b|function typing(?:In)?\(|const typingIn = /, `${f} keeps no copy of its own`);
    assert.equal(src.match(/\btypingIn\((?:e\.target|focused), \{ anyField: true \}\)/g)?.length, calls, f);
  }
  const mark = /const markAutoFocused = [\s\S]*?\n  \};\n/.exec(composer)?.[0];
  assert.ok(mark, "markAutoFocused in Composer.tsx");
  for (const ev of ["keydown", "pointerdown", "paste", "compositionstart", "focusout"]) assert.match(mark, new RegExp(`addEventListener\\("${ev}"`), `cleared on ${ev}`);
  // The window losing the focus (another tab) leaves the focus in the words, and so does a window opened over the page
  // (What's New by itself), which gives it back on close: only a move elsewhere on the page clears it.
  assert.match(mark, /if \(!el\.contains\(now\) && !now\?\.closest\(MODAL\)\) unmark\?\.\(\);/);
  // A key clears it only through the chord guard (⌘\ and ⌘K leave the words untouched); anything that changes them
  // (an edit by a chord, Ctrl+X, ⌘⌫) clears it on its input, taken off with the rest.
  assert.match(mark, /if \(isAutoFocusClearingKey\(e\)\) clear\(\);/);
  assert.match(mark, /el\.addEventListener\("keydown", key, true\);/);
  assert.doesNotMatch(mark, /addEventListener\("keydown", clear, true\)/, "no bare key clears it");
  assert.match(mark, /el\.addEventListener\("input", clear, true\);/);
  assert.match(mark, /el\.removeEventListener\("keydown", key, true\);/);
  assert.match(mark, /el\.removeEventListener\("input", clear, true\);/);
  // The editor cancels `beforeinput` (⌘⌫, Ctrl+⌫), `cut` and `drop` to make the change itself, so no `input` follows:
  // each clears it in the capture phase, put on and taken off in pairs.
  for (const ev of ["beforeinput", "input", "cut", "drop", "pointerdown", "paste", "compositionstart"]) {
    assert.match(mark, new RegExp(`el\\.addEventListener\\("${ev}", clear, true\\);`), `${ev} put on, capture phase`);
    assert.match(mark, new RegExp(`el\\.removeEventListener\\("${ev}", clear, true\\);`), `${ev} taken off`);
  }
  const added = [...mark.matchAll(/el\.addEventListener\("(\w+)", (\w+), true\);/g)].map((m) => `${m[1]}:${m[2]}`).sort();
  const removed = [...mark.matchAll(/el\.removeEventListener\("(\w+)", (\w+), true\);/g)].map((m) => `${m[1]}:${m[2]}`).sort();
  assert.deepEqual(removed, added, "every listener put on is taken off");
  // Given the focus as a file over the pane goes, for want of an opener (`besideGone`, thread/besideFocus.ts), it is
  // marked the same way, so the same hand clears it.
  assert.match(composer, /marksUntouched\(el, \(\) => markAutoFocused\(el\)\);/);
  // Any change the editor makes and says (its own undo and redo, a chip taken off) clears it too; its own first load
  // of a kept draft says none, so the words stay no one's until edited (RichEditor.tsx).
  const change = /onChange=\{\(words\) => \{[\s\S]*?\n            \}\}/.exec(composer)?.[0];
  assert.ok(change, "the editor's onChange in Composer.tsx");
  assert.match(change, /^onChange=\{\(words\) => \{\s*(?:\/\/[^\n]*\n\s*)*unmark\?\.\(\);/);
  // One selector for a window over the page, shared with the reload's own check (shell/whatsNewState.ts).
  assert.match(composer, /import \{ MODAL \} from "\.\.\/shell\/whatsNewState";/);
  assert.match(read("../shell/Update.tsx"), /import \{ MODAL, stampReload \} from "\.\/whatsNewState";/);
  assert.doesNotMatch(read("../shell/Update.tsx"), /const MODAL =/);
});

test("a brief carried into a new discussion holds a reload by itself while it is there", () => {
  assert.match(composer, /createEffect\(\s*\(\) => !!carried\(\),\s*\(on\) => \(on \? holdReload\(\) : undefined\),\s*\);/);
});

/** A key press as the browser says it: `key`, and the modifiers held. */
const press = (key, mods = {}) => ({ key, metaKey: false, ctrlKey: false, altKey: false, ...mods });

test("a modifier by itself, or a Cmd or Ctrl chord (⌘\\, Ctrl+\\, ⌘⇧\\, ⌘K), leaves words that took the focus on their own untouched", () => {
  for (const key of ["Meta", "Control", "Alt", "Shift", "AltGraph"]) {
    assert.equal(isAutoFocusClearingKey(press(key)), false, `${key} by itself`);
  }
  assert.equal(isAutoFocusClearingKey(press("Meta", { metaKey: true })), false, "Meta down, as the browser says it");
  assert.equal(isAutoFocusClearingKey(press("Control", { ctrlKey: true })), false, "Control down, as the browser says it");
  assert.equal(isAutoFocusClearingKey(press("Shift", { metaKey: true })), false, "Shift added to a held Cmd");
  assert.equal(isAutoFocusClearingKey(press("\\", { metaKey: true })), false, "⌘\\");
  assert.equal(isAutoFocusClearingKey(press("\\", { ctrlKey: true })), false, "Ctrl+\\");
  assert.equal(isAutoFocusClearingKey(press("|", { metaKey: true, shiftKey: true })), false, "⌘⇧\\ (split)");
  assert.equal(isAutoFocusClearingKey(press("k", { metaKey: true })), false, "⌘K");
  assert.equal(isAutoFocusClearingKey(press("k", { ctrlKey: true })), false, "Ctrl+K");
});

test("a key that types (a letter, Shift, Option or AltGr with one, Enter, Backspace) makes the words the member's", () => {
  assert.equal(isAutoFocusClearingKey(press("a")), true, "a");
  assert.equal(isAutoFocusClearingKey(press("A", { shiftKey: true })), true, "Shift+A");
  assert.equal(isAutoFocusClearingKey(press("å", { altKey: true })), true, "Option+a (macOS)");
  assert.equal(isAutoFocusClearingKey(press("a", { altKey: true })), true, "Alt+a");
  assert.equal(isAutoFocusClearingKey(press("@", { ctrlKey: true, altKey: true })), true, "AltGr+q (Ctrl and Alt, Windows and Linux)");
  assert.equal(isAutoFocusClearingKey(press("€", { ctrlKey: true, altKey: true })), true, "AltGr+e");
  for (const key of ["Enter", "Backspace", " ", "ArrowLeft", "Escape"]) assert.equal(isAutoFocusClearingKey(press(key)), true, key);
});

test("SidebarResize.tsx's Cmd/Ctrl+\\ reads the focus through deepActive and takes untouched words that took it on their own as no one's typing", () => {
  const side = readFileSync(resolve(SRC, "../shell/SidebarResize.tsx"), "utf8");
  assert.match(side, /\nconst typing = \(\): boolean => isTypingActive\(document\);\n/);
  assert.match(side, /import \{ isTypingActive \} from "\.\/typing";/);
  const shared = readFileSync(resolve(SRC, "../shell/typing.ts"), "utf8");
  assert.match(shared, /import \{ deepActive \} from "\.\/navKeys";/);
  assert.match(shared, /return !!doc && typingIn\(deepActive\(doc\), opts\);/);
});
