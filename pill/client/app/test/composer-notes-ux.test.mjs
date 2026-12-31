// Comments on what a message carries (waves/active #38259), with quotes in the words (Track 5): a quote's comment is
// changed in its popover and a file's note in place, both in the one note editor, with what it is on kept in view, its
// words wrapping in a growing field. Save keeps them, Cancel and Escape leave them; a press elsewhere keeps a changed
// comment as it closes the quote's popover; opening another, or sending, keeps what the open one holds, never from under
// a recording. The selection's cite box writes on several lines. Under a finger and on a phone every control there is a
// 44px target, a quote opened raises no keyboard, and nothing runs past the screen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { openApp } from "./browser.mjs";
import { CITE_BOX, CITE_DEVICES, FOOT_FADE, MID_DEVICES, OVER_RECORDER, SHORT_DEVICES, THREE_LINES, citeFaults, keysDown, keysUp, noteFaults, noteField, openCiteBox, openCiteFromSystem, openOn, recorderFaults, selectPassage, typeComment } from "./cite-popover-lib.mjs";
import { settle, stage } from "./dictation-inputs-lib.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { nativeApp } from "./selection-menu-lib.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SRC = (f) => readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src", f), "utf8");
const sm0 = () => SRC("thread/SelectionMenu.tsx");

const STUBS = {
  "solid-js": "const createEffect = () => {}; const onCleanup = () => {}; const onSettled = () => {}; const createSignal = (v) => [() => v, () => {}]; const untrack = (f) => f();",
  "../ui": "const Ic = () => null;",
  "../dictation/VoiceButton": "const VoiceButton = () => null;",
  "../dictation/record": "const insertAt = () => '';",
  "../dictation/voiceHost": "const VoiceBar = () => null; const VoiceNotice = () => null; const useVoiceHost = () => ({});",
  "./composerKeys": "const useTouchOnlyPointer = () => () => false;",
};

test("unit: what keeps the words — ⌘/Ctrl+Enter always, a plain Enter only for a citation with a mouse", async () => {
  const { savesOnKey } = await load("thread/NoteEditCard", STUBS);
  const k = (over = {}) => ({ key: "Enter", shiftKey: false, metaKey: false, ctrlKey: false, altKey: false, isComposing: false, ...over });
  assert.equal(savesOnKey(k(), true, false), true, "Enter on a citation, a mouse");
  assert.equal(savesOnKey(k(), true, true), false, "a finger taps Save");
  assert.equal(savesOnKey(k(), false, false), false, "a file's note: Enter is a new line");
  assert.equal(savesOnKey(k({ shiftKey: true }), true, false), false, "Shift+Enter is a new line");
  assert.equal(savesOnKey(k({ metaKey: true }), false, true), true, "⌘Enter always");
  assert.equal(savesOnKey(k({ ctrlKey: true }), false, false), true, "Ctrl+Enter always");
  assert.equal(savesOnKey(k({ isComposing: true }), true, false), false, "never under an IME");
  assert.equal(savesOnKey(k({ keyCode: 229 }), true, false), false, "a key the IME holds");
  assert.equal(savesOnKey(k({ altKey: true }), true, false), false);
  assert.equal(savesOnKey(k({ key: "a" }), true, false), false);
});

test("unit: the field grows to its words and scrolls past its cap; a draft with nothing open flushes nothing", async () => {
  const { growField, flushNoteEdits, NOTE_FIELD_MOST } = await load("thread/NoteEditCard", STUBS);
  assert.equal(NOTE_FIELD_MOST, 160);
  const el = (scrollHeight) => ({ style: {}, scrollHeight, offsetHeight: 0, clientHeight: 0 });
  const small = el(60);
  growField(small);
  assert.deepEqual(small.style, { height: "60px", overflowY: "hidden" });
  const big = el(400);
  growField(big);
  assert.deepEqual(big.style, { height: "160px", overflowY: "auto" });
  const cite = el(200);
  growField(cite, 120);
  assert.equal(cite.style.height, "120px");
  assert.doesNotThrow(() => flushNoteEdits("thr_nothing_open"));
});

test("unit: a draft with nothing open flushes (true) and persists nothing", async () => {
  const { flushNoteEdits, persistNoteEdits } = await load("thread/NoteEditCard", STUBS);
  assert.equal(flushNoteEdits("thr_none"), true);
  assert.doesNotThrow(() => persistNoteEdits("thr_none"));
});

test("source: no blur trap, one shared editor (a quote's popover and a file's note), the strips bounded with the composer", () => {
  const card = SRC("thread/NoteEditCard.tsx");
  assert.doesNotMatch(card, /onBlur/, "nothing saved or closed on blur");
  assert.match(card, /<textarea/);
  assert.match(card, /<VoiceButton[\s\S]{0,40}id=\{voice\.mic\}[\s\S]{0,20}quiet/);
  assert.match(card, /<VoiceBar host=\{voice\}/);
  assert.match(card, /if \(props\.autoFocus !== false\) \{\n\s*field\.focus/, "a finger's open raises no keyboard (Track 5 P2-4)");
  for (const f of ["thread/RichEditor.tsx", "attach/Chips.tsx"]) {
    const src = SRC(f);
    assert.match(src, /<NoteEditCard/, `${f} uses the shared editor`);
    assert.doesNotMatch(src, /class="fld (ctf|icq-f)"/, `${f}: the one-line field is gone`);
    assert.doesNotMatch(src, /onBlur=\{\(e\) => \(change(Cite|Note)/, `${f}: no blur save`);
  }
  assert.equal(existsSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/thread/CitesTray.tsx")), false, "the tray above the composer is gone: quotes are in the words (Track 5)");
  const re = SRC("thread/RichEditor.tsx");
  assert.match(re, /<NoteEditCard[\s\S]{0,400}enterSaves\n\s*allowEmpty\n\s*autoFocus=\{props\.autoFocus\}/, "a quote's comment: Enter keeps it with a mouse, an empty one is kept");
  assert.match(re, /if \(dictatingIn\(document\.querySelector\("\.icq-pop"\)\)\) return;/, "a recording holds the popover open");
  assert.match(re, /if \(details\?\.reason === "escape-key"\) return props\.onCancel\("user"\);/, "Escape lets the change go");
  assert.match(re, /\(open\.hadFocus && !props\.touchOnly\) \|\| open\.openedBy === "keyboard"/, "the caret back only where it was, or for a keyboard");
  const composer = SRC("thread/Composer.tsx");
  assert.match(composer, /if \(!take && dictatingIn\(field\?\.element\(\)\?\.closest\("\.cmp"\)\)\) return;/, "nothing sent while any mic in the composer records, but the send that takes the recording with it (waves/active #50045)");
  assert.match(composer, /if \(!editing\(\) && !flushNoteEdits\(draftKey\(\)\)\) return;\n\s*const typed = /, "an open comment is kept before the message is read, never from under a recording");
  assert.match(composer, /const flush = \(\) => \{\n[^\n]*\n\s*persistNoteEdits\(shownKey\);/, "an open comment is kept with the draft as the composer keeps its own");
  assert.match(composer, /draft=\{draftKey\(\)\}/, "the field's quotes keep their comments with the draft");
  assert.match(sm0(), /createEffect\(voice\.on, \(on\) => \{\n\s*if \(!on && field\) growField\(field, CITE_FIELD_MOST\);/, "the cite box grows back after dictation");
  const canvas = SRC("design/canvas.css");
  assert.doesNotMatch(canvas, /@media \(pointer:coarse\)\{\n\s*\.ach:not/, "the 44px chip rules are the composer strip's alone");
  assert.match(canvas, /\.acs:not\(\.sent\)>\.ach>\.ib\{width:44px;height:44px;margin-right:0\}/);
  const sm = SRC("thread/SelectionMenu.tsx");
  assert.match(sm, /<textarea/);
  assert.match(sm, /closest\("input, textarea"\)/, "a press in the field keeps its caret");
  assert.match(sm, /Math\.max\(EDGE, Math\.min\(p\.below \? p\.y : p\.foot \+ 8, window\.innerHeight - EDGE - CITE_TALLEST\)\)/, "the cite box below a tall selection is held whole on the screen (m1)");
  assert.match(SRC("thread/NoteEditCard.tsx"), /if \(closed\) return;\n\s*if \(words\(\) !== original && keepable\(words\(\)\)\) save\("flush"\);/, "a flush judges against what it opened with (P1-A, m4)");
  assert.match(sm, /queueMicrotask\(\(\) => \{\n\s*if \(!field\) return;\n\s*growField\(field, CITE_FIELD_MOST\);\n\s*field\.focus\(\);/, "the cite's comment is measured as it opens");
  assert.match(sm, /aria-label=\{t\("thread\.select\.cancel"\)\} title=\{t\("thread\.select\.cancel"\)\} disabled=\{voice\.on\(\)\} onClick=\{cancel\}/, "a way out for a finger, never from under a recording");
  const app = SRC("design/app.css");
  assert.match(app, /\.bd \.app\.r27>\.th>\.cmp>:is\(\.qs,\.acs\)\{flex:0 1 auto;min-height:32px;overflow-y:auto;/);
  const css = SRC("design/dictation.css");
  // Over board9c's scoped `.phn .fld{height:44px}`, which wins a tie; under the recording's `display:none` (0,4,0).
  assert.match(css, /\n\.slr>\.fld,\.bd \.slr>\.fld\{[^}]*height:auto;/, "the cite's field grows on a phone");
  // Never `left` from a variable not set (`auto`).
  assert.match(css, /html\[data-u-kb\] \.slm\.cit\[data-cite-slot\]\{left:var\(--cite-l\) !important;/, "the composer's place only once measured");
  assert.doesNotMatch(css, /\.slr[^{}]*\{[^}]*font-size:16px/, "no touch size of its own: the shell keeps iOS from zooming (viewport.ts guardFieldZoom)");
  assert.match(css, /html\[data-u-kb\] \.th\[data-citing\]>:is\(\.desk,\.th-foot,\.cmp:not\(:has\(\.comp-rec,\.vcb-rec\)\)\)\{visibility:hidden\}/, "the thread's foot never shows past the cite box over the keys, a recording composer kept");
  assert.match(css, /html\[data-u-kb\] \.th\[data-citing\]>\.desk::before\{visibility:visible\}/, "the fade over the Desk stays when the Desk steps aside");
  assert.match(css, /\n\.nec-t\{[^}]*padding:0;border:0;border-radius:0;background:transparent;/, "the note editor's field has no box of its own");
  assert.doesNotMatch(css, /\.cts[-{ .>:]/, "no rule of the tray is left");
  assert.doesNotMatch(css, /\.cte\{/, "a sent quote is drawn by inline-composer.css alone");
  assert.match(css, /@media \(pointer:coarse\)\{\n\s*\.nec-a>\.btn\{height:44px;min-width:44px;padding-inline:16px\}/, "the editor's actions 44px under a finger");
  const ic = SRC("design/inline-composer.css");
  assert.match(ic, /\.icq-pop,\.bd \.upop\.icq-pop\{[^}]*border:0;border-radius:16px;/, "the quote's popover flat, without the popover's hairline");
});

/** A real key through the browser's input, where the focus is. `modifiers`: 2 Ctrl, 4 Meta, 8 Shift. */
async function key(app, name, modifiers = 0) {
  const k = { Enter: { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" }, Escape: { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 } }[name];
  const { text, ...rest } = k;
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", modifiers, ...rest, ...(text && !(modifiers & 6) ? { text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", modifiers, ...rest });
}
/** A real press at a point of the page. */
async function pressAt(app, at) {
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
}
/** A real press on the field's `n`th quote (from 1). */
async function pressQuote(app, n) {
  const at = await app.until(`(() => { const e = document.querySelectorAll('#msg .ich[data-type=quote]')[${n - 1}]; if (!e) return false; const r = e.getBoundingClientRect(); return r.width ? { x: r.left + Math.min(40, r.width / 2), y: r.top + r.height / 2 } : false; })()`);
  await pressAt(app, at);
}
/** A real press at the middle of the first match of `sel`. */
async function press(app, sel) {
  const at = await app.until(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; const r = e.getBoundingClientRect(); return r.width ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : false; })()`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
}
const typeInto = (sel, value) => `(() => { const el = document.querySelector(${J(sel)}); const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set; set.call(el, ${J(value)}); el.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** Each quote in the field, in order: its comment as the words will carry it (`Comment: …`), or ''. */
const commentsIn = (text) => `[...(${text}).matchAll(/^> ".*"(?:\\nComment: (.*))?$/gm)].map((m) => m[1] ?? '')`;
const comments = commentsIn(`document.querySelector('#msg').value`);
const QUOTES = `document.querySelectorAll('#msg .ich[data-type=quote]')`;
/** The open quote's passage. */
const openQuote = `(document.querySelector('.icq-pop .nec .ctq')?.textContent ?? null)`;
const btnText = (scope, text) => `[...document.querySelectorAll(${J(`${scope} button`)})].find((b) => b.textContent.trim() === ${J(text)})`;

/** Every visible control in a quote's popover, an open editor and the attached strip under 44px on a side. */
const SMALL = `(() => [...document.querySelectorAll('.icq-pop button, .icq-pop textarea, .nec button, .acs .ach button')].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden').map((b) => { const r = b.getBoundingClientRect(); return { c: (b.className || b.tagName).toString().slice(0, 30), w: Math.round(r.width), h: Math.round(r.height) }; }).filter((r) => r.w < 43.5 || r.h < 43.5))()`;
const OVERFLOW = `document.documentElement.scrollWidth - innerWidth`;

test("browser: quotes in the words, a quote's comment in its popover, a file's note in place, the cite box", async (t) => {
  const app = await openApp({ width: 1440, height: 900, threads: 1, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const thread = app.world.threads[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!document.querySelector('#msg')`, 30_000);
    const cite = (excerpt, comment = "") => app.run(`__pill.drafts.cite(${J(thread)}, ${J(excerpt)}, ${J(comment)}).then(() => true)`);

    // Two quotes go into the words, each on its own line: no tray above the composer.
    await cite("Pop-out windows keep their place across restarts", "Check multi-monitor.");
    await cite("The shortcut is off by default", "Shortcut off by default, enabled in settings.");
    await app.until(`${QUOTES}.length === 2`);
    assert.equal(await app.run(`document.querySelectorAll('.cts-box, .cts').length`), 0, "no tray");
    assert.deepEqual(await app.run(comments), ["Check multi-monitor.", "Shortcut off by default, enabled in settings."]);

    // A quote pressed: its comment opens in the note editor, the quote above the words, the field focused (a mouse).
    await pressQuote(app, 2);
    await app.until(`document.activeElement?.matches('.icq-pop .nec textarea')`);
    const opened = await app.run(`(() => { const t = document.querySelector('.icq-pop .nec textarea'); return { v: t.value, at: t.selectionStart, quote: document.querySelector('.icq-pop .nec .ctq').textContent, shown: document.querySelector('.icq-pop .nec .ctq').getClientRects().length > 0, wraps: getComputedStyle(t).whiteSpace, over: t.scrollWidth - t.clientWidth }; })()`);
    assert.equal(opened.v, "Shortcut off by default, enabled in settings.");
    assert.equal(opened.at, opened.v.length, "the caret at the end");
    assert.equal(opened.quote, "The shortcut is off by default");
    assert.ok(opened.shown && opened.wraps === "pre-wrap" && opened.over <= 0, J(opened));
    for (const b of ["Remove", "Cancel", "Save"]) assert.ok(await app.run(`!!${btnText(".icq-pop .nec", b)}`), `${b} is there`);
    const rm = await app.run(`(() => { const b = document.querySelector('.icq-pop .nec .nec-rm'); const i = b.querySelector('svg, .ic').getBoundingClientRect(); const t = b.querySelector('span').getBoundingClientRect(); return { display: getComputedStyle(b).display, sameRow: Math.abs((i.top + i.bottom) / 2 - (t.top + t.bottom) / 2) < 4 }; })()`);
    assert.ok(rm.sameRow, `Remove's icon and word on one line: ${J(rm)}`);
    assert.ok(await app.run(`!!document.querySelector('.icq-pop .nec .vb')`), "the mic is there");
    const flat = await app.run(`(() => { const p = document.querySelector('.icq-pop'); const cs = getComputedStyle(p); return { border: cs.borderTopWidth, radius: cs.borderTopLeftRadius }; })()`);
    assert.deepEqual(flat, { border: "0px", radius: "16px" }, "flat, no hairline");
    assert.deepEqual(noteFaults(await app.run(noteField(".icq-pop"))), [], "the popover is the comment's one container");

    // Escape lets the words go.
    await app.run(typeInto(".icq-pop .nec textarea", "thrown away"));
    await key(app, "Escape");
    await app.until(`!document.querySelector('.icq-pop')`);
    assert.equal((await app.run(comments))[1], "Shortcut off by default, enabled in settings.", "Escape keeps nothing");

    // A press elsewhere (the transcript) keeps the changed words as it closes.
    await pressQuote(app, 2);
    await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "kept by a press elsewhere"));
    // A blank corner of the transcript, clear of anything it would press.
    await pressAt(app, await app.run(`(() => { const r = document.querySelector('.msgs').getBoundingClientRect(); return { x: r.left + 6, y: r.top + 6 }; })()`));
    await app.until(`!document.querySelector('.icq-pop')`);
    assert.equal((await app.run(comments))[1], "kept by a press elsewhere");

    // Cancel: nothing changes; Save keeps the words.
    await pressQuote(app, 2);
    await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "cancelled"));
    await app.run(`${btnText(".icq-pop .nec", "Cancel")}.click()`);
    await app.until(`!document.querySelector('.icq-pop')`);
    assert.equal((await app.run(comments))[1], "kept by a press elsewhere");
    await pressQuote(app, 2);
    await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "Saved by the button"));
    await app.run(`${btnText(".icq-pop .nec", "Save")}.click()`);
    await app.until(`!document.querySelector('.icq-pop') && (${comments})[1] === 'Saved by the button'`);

    // Enter keeps a quote's comment with a mouse; Shift+Enter is a new line.
    await pressQuote(app, 1);
    await app.until(`document.activeElement?.matches('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "By Enter"));
    await key(app, "Enter", 8);
    assert.ok(await app.run(`!!document.querySelector('.icq-pop .nec')`), "Shift+Enter keeps it open");
    await app.run(typeInto(".icq-pop .nec textarea", "By Enter"));
    await key(app, "Enter");
    await app.until(`!document.querySelector('.icq-pop') && (${comments})[0] === 'By Enter'`);

    // Another quote pressed while one is open: the open one keeps what it holds, the other opens.
    await pressQuote(app, 1);
    await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "Kept on the switch"));
    await pressQuote(app, 2);
    await app.until(`${openQuote} === 'The shortcut is off by default' && (${comments})[0] === 'Kept on the switch'`);
    await app.run(`${btnText(".icq-pop .nec", "Cancel")}.click()`);
    await app.until(`!document.querySelector('.icq-pop')`);

    // A third, taken off by the popover's Remove.
    await cite("A third passage, to be removed", "");
    await app.until(`${QUOTES}.length === 3`);
    await pressQuote(app, 3);
    await app.until(`!!document.querySelector('.icq-pop .nec')`);
    await app.run(`${btnText(".icq-pop .nec", "Remove")}.click()`);
    await app.until(`${QUOTES}.length === 2 && !document.querySelector('.icq-pop')`);

    // Sent with a comment still open: its words go with the message.
    await app.run(`(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push(JSON.stringify([n, a])); return o(n, a, x); }; return true; })()`);
    await pressQuote(app, 1);
    await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "Unsaved but sent"));
    await app.run(`document.querySelector('.cmp .sendc button.snd').click()`);
    await app.until(`window.__sent.some((s) => s.includes('Unsaved but sent'))`, 15_000);
    await app.until(`${QUOTES}.length === 0 && !document.querySelector('.icq-pop')`);

    // A file's note: opened full width in place, the file's place above its words; Save changes it.
    await app.run(`__pill.drafts.note(${J(thread)}, "Shortcut off by default, enabled in settings.", { path: "src/settings/Shortcuts.tsx", line: 42 }).then(() => true)`);
    await app.until(`!!document.querySelector('.acs .chn .acb')`);
    await press(app, ".acs .chn .acb");
    await app.until(`!!document.querySelector('.acs .chn.is-editing .nec textarea')`);
    const chip = await app.run(`(() => { const li = document.querySelector('.acs .chn.is-editing').getBoundingClientRect(); const s = document.querySelector('.acs').getBoundingClientRect(); return { li: li.width, strip: s.width, at: document.querySelector('.acs .nec-at').textContent, v: document.querySelector('.acs .nec textarea').value }; })()`);
    assert.ok(chip.li >= chip.strip - 24, `full width: ${J(chip)}`);
    assert.match(chip.at, /Shortcuts\.tsx/);
    assert.equal(chip.v, "Shortcut off by default, enabled in settings.");
    assert.deepEqual(noteFaults(await app.run(noteField(".acs .chn.is-editing"))), [], "the opened chip is the comment's one container");
    await key(app, "Enter");
    assert.ok(await app.run(`!!document.querySelector('.acs .nec')`), "Enter is a new line in a file's note");
    await app.run(typeInto(".acs .nec textarea", "Shortcut off by default.\nTurn it on in Settings."));
    await key(app, "Enter", 2);
    await app.until(`!document.querySelector('.acs .nec')`);
    assert.equal(await app.run(`(async () => (await __pill.canvas.notes(${J(thread)})).map((n) => n.text).join('|'))()`), "Shortcut off by default.\nTurn it on in Settings.");

    // The selection's cite box: several lines, wrapped, Enter puts the quote in the words.
    // The transcript can still be drawing its answers after the send above: wait for one, never skip the cite box.
    const longP = `[...document.querySelectorAll('.msgs .ag p')].map((p) => p.textContent).find((t) => t.length > 30)`;
    await app.until(`!!(${longP})`, 15_000).catch(() => {});
    const passage = await app.run(`(() => { const p = ${longP}; return p ? p.slice(0, 30) : ''; })()`);
    assert.ok(passage, `an answer's passage to cite: ${J(await app.run(`[...document.querySelectorAll('.msgs .ag')].length`))} answers drawn`);
    {
      // Selected as a drag would, again while the transcript redraws under it (the answers still landing after the send
      // above take a selection away), until the menu offers Cite.
      const select = `(() => { for (const p of document.querySelectorAll('.msgs .ag p')) { const w = document.createTreeWalker(p, NodeFilter.SHOW_TEXT); for (let n; (n = w.nextNode()); ) { const at = n.textContent.indexOf(${J(passage)}); if (at < 0) continue; p.scrollIntoView({ block: 'center' }); const r = document.createRange(); r.setStart(n, at); r.setEnd(n, at + ${passage.length}); getSelection().removeAllRanges(); getSelection().addRange(r); return true; } } return false; })()`;
      let offered = false;
      for (let i = 0; i < 6 && !offered; i++) {
        await app.run(select);
        offered = await app.until(`!!${btnText(".slm", "Cite")}`, 4_000).then(() => true, () => false);
      }
      assert.ok(offered, `Cite offered on the selection: ${J(await app.run(`({ sel: getSelection().toString().slice(0, 40), menu: document.querySelector('.slm')?.textContent ?? null })`))}`);
      await app.run(`${btnText(".slm", "Cite")}.click()`);
      await app.until(`document.activeElement?.matches('.slm .slc textarea')`);
      await app.run(typeInto(".slm .slc textarea", "A comment long enough to wrap onto a second line inside the cite box rather than run off its edge"));
      const box = await app.run(`(() => { const t = document.querySelector('.slm .slc textarea'); return { over: t.scrollWidth - t.clientWidth, h: t.getBoundingClientRect().height }; })()`);
      assert.ok(box.over <= 0 && box.h > 40, `wraps and grows: ${J(box)}`);
      await key(app, "Enter");
      await app.until(`!document.querySelector('.slm') && ${QUOTES}.length === 1`);
    }

    // Under a finger, on a tablet and a phone: a quote opened raises no keyboard; 44px targets, nothing past the screen.
    await app.run(`__pill.drafts.cite(${J(thread)}, "Another passage", "Another comment").then(() => __pill.drafts.cite(${J(thread)}, "And a third", "")).then(() => true)`);
    const three = await app.until(`${QUOTES}.length === 3`, 5_000).then(() => true, () => false);
    assert.ok(three, `three before the reload (passage ${J(passage)}): ${J(await app.run(`${QUOTES}.length`))}`);
    for (const d of [{ width: 1194, height: 834, mobile: false }, { width: 390, height: 844, mobile: true }]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Page.reload", {});
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('#msg') && ${QUOTES}.length === 3`, 30_000);
      assert.ok(await app.run(`matchMedia('(pointer: coarse)').matches`), "a coarse pointer");
      await app.run(`document.activeElement?.blur(); true`);
      await app.run(`${QUOTES}[0].click()`);
      await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
      await sleep(200);
      assert.equal(await app.run(`!!document.activeElement?.closest('#msg, .icq-pop textarea')`), false, "no field focused: no keyboard raised by a tap on a quote");
      assert.equal(await app.run(`getComputedStyle(document.querySelector('.icq-pop .nec textarea')).fontSize`), "15px", "the note's own reading type");
      assert.deepEqual(await app.run(SMALL), [], `quote's popover at ${d.width}`);
      assert.ok((await app.run(OVERFLOW)) <= 0, `nothing past the screen at ${d.width}`);
      await app.run(`${btnText(".icq-pop .nec", "Cancel")}.click()`);
      await app.until(`!document.querySelector('.icq-pop')`);
      assert.equal(await app.run(`!!document.activeElement?.closest('#msg')`), false, "closed, still no keyboard (the field never had the focus)");
    }
  } finally {
    await app.close();
  }
});

test("browser (fix round): the focus stays where it went, typed words survive a thread switch, a recording holds every flush", async (t) => {
  const app = await openApp({ width: 1440, height: 900, threads: 2, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const [one, two] = app.world.threads;
    assert.ok(one && two, "two threads to switch between");
    const go = (id) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
    await go(one);
    await app.until(`!!document.querySelector('#msg')`, 30_000);
    const cite = (thread, excerpt, comment = "") => app.run(`__pill.drafts.cite(${J(thread)}, ${J(excerpt)}, ${J(comment)}).then(() => true)`);
    await cite(one, "First passage", "first");
    await cite(one, "Second passage", "second");
    await app.until(`${QUOTES}.length === 2`);

    // P1-1: A open and changed, then B pressed: A kept, and the focus is B's field after the tick a refocus would take.
    await pressQuote(app, 1);
    await app.until(`document.activeElement?.matches('.icq-pop .nec textarea') && ${openQuote} === 'First passage'`);
    await app.run(typeInto(".icq-pop .nec textarea", "first, changed"));
    await pressQuote(app, 2);
    await app.until(`${openQuote} === 'Second passage'`);
    await sleep(150);
    assert.ok(await app.run(`document.activeElement?.matches('.icq-pop .nec textarea')`), "the focus stays in B's field");
    assert.equal((await app.run(comments))[0], "first, changed", "A kept as B opened");

    // P2-2: B recording: opening A and Send wait; nothing closes and nothing is sent.
    const micB = await app.run(`document.querySelector('.icq-pop .nec [data-mic]')?.dataset.mic ?? null`);
    assert.ok(micB, "B's mic");
    await app.run(`__pill.dictation.stage('recording', { who: ${J(micB)} }).then(() => true)`);
    await app.until(`!!document.querySelector('.icq-pop .nec .nec-f.vcb-rec')`);
    await app.run(`${QUOTES}[0].click()`);
    await sleep(150);
    assert.equal(await app.run(openQuote), "Second passage", "the switch waits for the recording");
    await app.run(`(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push(JSON.stringify([n, a])); return o(n, a, x); }; return true; })()`);
    await app.run(`window.__sent.length = 0; document.querySelector('.cmp .sendc button.snd')?.click(); true`);
    await sleep(300);
    assert.ok(await app.run(`!window.__sent.some((s) => s.includes('thread.send') || s.includes('Second passage'))`), "nothing sent from under the recording");
    assert.equal(await app.run(`${QUOTES}.length`), 2, "the quotes still there");
    await app.run(`__pill.dictation.stage(null).then(() => true)`);
    await app.until(`!document.querySelector('.icq-pop .nec .nec-f.vcb-rec')`);

    // P2-1: B changed and left open, another thread opened and this one opened again: the words were kept.
    await app.run(typeInto(".icq-pop .nec textarea", "second, typed then left"));
    await go(two);
    await app.until(`!document.querySelector('.icq-pop')`, 15_000);
    await go(one);
    await app.until(`(${comments})[1] === 'second, typed then left'`, 15_000);

    // The same for a file's note: kept across a switch, and A to B keeps the focus in B.
    await app.run(`__pill.drafts.note(${J(one)}, "Note A", { path: "a.ts", line: 1 }).then(() => __pill.drafts.note(${J(one)}, "Note B", { path: "b.ts", line: 2 })).then(() => true)`);
    await app.until(`document.querySelectorAll('.acs .chn').length === 2`);
    await press(app, ".acs .chn:nth-of-type(1) .acb");
    await app.until(`document.activeElement?.matches('.acs .chn.is-editing .nec textarea')`);
    await app.run(typeInto(".acs .chn.is-editing .nec textarea", "Note A, changed"));
    await press(app, `.acs .chn:not(.is-editing) .acb`);
    await app.until(`document.querySelectorAll('.acs .chn.is-editing').length === 1 && document.querySelector('.acs .chn.is-editing .nec textarea').value === 'Note B'`);
    await sleep(150);
    assert.ok(await app.run(`document.activeElement?.matches('.acs .chn.is-editing .nec textarea')`), "the focus stays in note B's field");
    assert.ok(await app.run(`(async () => (await __pill.canvas.notes(${J(one)})).some((n) => n.text === 'Note A, changed'))()`), "note A kept as B opened");
    // M2: an emptied file note cannot be saved (Remove is beside Save).
    await app.run(typeInto(".acs .chn.is-editing .nec textarea", "   "));
    assert.ok(await app.run(`document.querySelector('.acs .chn.is-editing .nec-ok').disabled`), "Save waits for words");
    await app.run(typeInto(".acs .chn.is-editing .nec textarea", "Note B, typed then left"));
    await go(two);
    await app.until(`!document.querySelector('.acs .chn.is-editing')`, 15_000);
    await go(one);
    await app.until(`(async () => (await __pill.canvas.notes(${J(one)})).some((n) => n.text === 'Note B, typed then left'))()`, 15_000);
  } finally {
    await app.close();
  }
});

test("browser (Step 4b): words kept by a pagehide while the editor stays open survive the next switch, Send and Save; Cancel still restores", async (t) => {
  const app = await openApp({ width: 1440, height: 900, threads: 1, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const thread = app.world.threads[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!document.querySelector('#msg')`, 30_000);
    // What the draft kept on the device says of each quote's comment.
    const stored = (i) => `(${commentsIn(`localStorage.getItem(${J(`pill:draft:${thread}`)}) ?? ''`)})[${i}]`;
    const pagehide = `(window.dispatchEvent(new Event('pagehide')), true)`;
    await app.run(`__pill.drafts.cite(${J(thread)}, "First passage", "first").then(() => __pill.drafts.cite(${J(thread)}, "Second passage", "second")).then(() => true)`);
    await app.until(`${QUOTES}.length === 2`);

    // (a) A typed, kept by a pagehide (the editor stays open, the draft now holds the words), then B opened: A keeps them.
    await pressQuote(app, 1);
    await app.until(`${openQuote} === 'First passage'`);
    await app.run(typeInto(".icq-pop .nec textarea", "first, typed"));
    await app.run(pagehide);
    await app.until(`${stored(0)} === 'first, typed'`, 5_000);
    assert.ok(await app.run(`!!document.querySelector('.icq-pop .nec')`), "the pagehide keeps the words and leaves the editor open");
    await pressQuote(app, 2);
    await app.until(`${openQuote} === 'Second passage'`);
    assert.equal(await app.run(stored(0)), "first, typed", "A's typed words survive opening B");
    assert.equal((await app.run(comments))[0], "first, typed");

    // (d) B typed, kept by a pagehide, then Cancel: the words B opened with come back.
    await app.run(typeInto(".icq-pop .nec textarea", "second, thrown away"));
    await app.run(pagehide);
    await app.until(`${stored(1)} === 'second, thrown away'`, 5_000);
    await app.run(`${btnText(".icq-pop .nec", "Cancel")}.click()`);
    await app.until(`!document.querySelector('.icq-pop')`);
    await app.until(`${stored(1)} === 'second'`, 5_000);
    assert.equal((await app.run(comments))[1], "second", "Cancel after a pagehide restores what it opened with");
    // Escape does the same.
    await pressQuote(app, 2);
    await app.until(`document.activeElement?.matches('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "second, escaped"));
    await app.run(pagehide);
    await app.until(`${stored(1)} === 'second, escaped'`, 5_000);
    await key(app, "Escape");
    await app.until(`!document.querySelector('.icq-pop')`);
    await app.until(`${stored(1)} === 'second'`, 5_000);

    // Save after a pagehide: enabled, keeps the words, closes.
    await pressQuote(app, 2);
    await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
    await app.run(typeInto(".icq-pop .nec textarea", "second, saved"));
    await app.run(pagehide);
    await app.until(`${stored(1)} === 'second, saved'`, 5_000);
    assert.equal(await app.run(`document.querySelector('.icq-pop .nec .nec-ok').disabled`), false, "Save stays enabled after a pagehide");
    await app.run(`${btnText(".icq-pop .nec", "Save")}.click()`);
    await app.until(`!document.querySelector('.icq-pop')`);
    assert.equal(await app.run(stored(1)), "second, saved");

    // (b) A typed, kept by a pagehide, then Send: the message carries the typed words.
    await app.run(`(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push(JSON.stringify([n, a])); return o(n, a, x); }; return true; })()`);
    await pressQuote(app, 1);
    await app.until(`${openQuote} === 'First passage'`);
    await app.run(typeInto(".icq-pop .nec textarea", "Typed, hidden, then sent"));
    await app.run(pagehide);
    await app.until(`${stored(0)} === 'Typed, hidden, then sent'`, 5_000);
    await app.run(`window.__sent.length = 0; document.querySelector('.cmp .sendc button.snd').click(); true`);
    await app.until(`window.__sent.some((s) => s.includes('Typed, hidden, then sent'))`, 15_000);
    assert.ok(await app.run(`window.__sent.some((s) => s.includes('second, saved'))`), "the other quote's comment goes too");
    await app.until(`${QUOTES}.length === 0`);

    // (c) A file's note typed, kept by a pagehide, then the other note opened: the typed words are kept.
    const notes = `(async () => (await __pill.canvas.notes(${J(thread)})).map((n) => n.text))()`;
    await app.run(`__pill.drafts.note(${J(thread)}, "Note A", { path: "a.ts", line: 1 }).then(() => __pill.drafts.note(${J(thread)}, "Note B", { path: "b.ts", line: 2 })).then(() => true)`);
    await app.until(`document.querySelectorAll('.acs .chn').length === 2`);
    await press(app, ".acs .chn:nth-of-type(1) .acb");
    await app.until(`!!document.querySelector('.acs .chn.is-editing .nec textarea')`);
    await app.run(typeInto(".acs .chn.is-editing .nec textarea", "Note A, typed then hidden"));
    await app.run(pagehide);
    await app.until(`${notes}.then((t) => t.includes('Note A, typed then hidden'))`, 5_000);
    assert.ok(await app.run(`!!document.querySelector('.acs .chn.is-editing .nec')`), "the file note's editor stays open");
    await press(app, `.acs .chn:not(.is-editing) .acb`);
    await app.until(`document.querySelectorAll('.acs .chn.is-editing').length === 1 && document.querySelector('.acs .chn.is-editing .nec textarea').value === 'Note B'`);
    await sleep(150);
    assert.ok((await app.run(notes)).includes("Note A, typed then hidden"), `note A keeps its typed words: ${J(await app.run(notes))}`);
    // And a file note's Cancel after a pagehide gives back what it opened with.
    await app.run(typeInto(".acs .chn.is-editing .nec textarea", "Note B, thrown away"));
    await app.run(pagehide);
    await app.until(`${notes}.then((t) => t.includes('Note B, thrown away'))`, 5_000);
    await app.run(`${btnText(".acs .chn.is-editing .nec", "Cancel")}.click()`);
    await app.until(`!document.querySelector('.acs .chn.is-editing')`);
    assert.deepEqual((await app.run(notes)).slice().sort(), ["Note A, typed then hidden", "Note B"]);
  } finally {
    await app.close();
  }
});

/** A press at a point: a finger's where the device has one, else the mouse's. */
async function tapAt(app, at, touch) {
  if (!touch) return pressAt(app, at);
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}
const middle = (expr) => `(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`;
/** A blank corner of the transcript, clear of the cite box and of anything a tap would press. */
const BLANK = `(() => { const r = document.querySelector('.msgs').getBoundingClientRect(); const b = document.querySelector('.slm').getBoundingClientRect(); for (let y = r.top + 6; y < Math.min(r.bottom, visualViewport.height) - 6; y += 12) for (const x of [r.left + 5, r.right - 24]) { if (x > b.left - 8 && x < b.right + 8 && y > b.top - 8 && y < b.bottom + 8) continue; const e = document.elementFromPoint(x, y); if (e?.closest('.msgs') && !e.closest('a, button, summary, p, li, input, textarea, [role=button]')) return { x, y }; } return null; })()`;
const CITE = `document.querySelector('.slm.cit')`;
/** The keys as the focus has them (up for a field, gone with none), and nothing still sliding for them (viewport.ts). */
const KEYS_AT_REST = `document.documentElement.hasAttribute('data-u-kb') === !!document.activeElement?.matches(':read-write') && !document.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')`;
/** Words on two lines or more that take another in a field `by` px narrower than it is now, short of where it scrolls. */
const wrapsNarrower = (by) => `(() => {
  const t = document.querySelector('.slm.cit textarea');
  const tall = (words, w) => { const c = t.cloneNode(); c.style.cssText = 'field-sizing:fixed;overflow:hidden;min-height:0;height:0;width:' + w + 'px'; t.parentElement.append(c); c.value = words; const h = c.scrollHeight; c.remove(); return h; };
  const w = t.getBoundingClientRect().width;
  let words = 'The';
  for (let i = 0; i < 40; i++) { words += ' gateway'; if (tall(words, w) > 60 && tall(words, w - ${by}) > tall(words, w) && tall(words, w - ${by}) <= 119) return words; }
  return '';
})()`;
/** What of the thread's foot is seen. */
const FOOT_SHOWN = `[...document.querySelectorAll('.th>:is(.desk,.th-foot,.cmp)')].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => e.classList[0])`;

/** The keys brought up, and what the cite box stands at in each frame the composer slides up with them. */
const slideUp = (h) => `new Promise((done) => {
  const seen = [];
  ${keysUp(h)};
  let n = 0;
  const frame = () => {
    const slides = document.querySelector('.th>.cmp').getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running');
    if (slides) seen.push(document.querySelector('.slm.cit').style.getPropertyValue('--slm-lift'));
    if (++n < 60 && seen.length < 6) requestAnimationFrame(frame);
    else done(seen);
  };
  requestAnimationFrame(frame);
})`;
/** Whether the cite box's own button is the one a press on its middle meets. */
const pressable = (name) => `(() => { const b = document.querySelector('.slm.cit [aria-label=${name}]'), r = b.getBoundingClientRect(); return b.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); })()`;

for (const device of CITE_DEVICES)
  test(`browser: the cite box holds a comment of several lines, whole on the screen, with a way out (${device.name})`, async (t) => {
    const app = await openApp({ width: device.width, height: device.height, threads: 1, hover: !device.touch, signal: t.signal });
    const { touch } = device;
    const holds = async (what, lines = true) => assert.deepEqual(citeFaults(await app.run(CITE_BOX), { touch, lines }), [], `${device.name}: ${what}`);
    try {
      await openOn(app, device);
      // One line as it opens, then three typed (one of them wrapping), then more than it grows to: it scrolls inside.
      for (const block of ["center", "start", "end"]) {
        await openCiteBox(app, block);
        await holds(`empty, the words at the ${block}`, false);
        await app.run(typeComment(THREE_LINES));
        await holds(`three lines, the words at the ${block}`);
        await app.run(typeComment(Array.from({ length: 12 }, (_, i) => `Line ${i + 1}`).join("\n")));
        await holds(`twelve lines, the words at the ${block}`);
        const full = await app.run(CITE_BOX);
        assert.ok(Math.abs(full.field.h - 120) <= 1 && full.more > 0, `grown to 120, then it scrolls: ${J(full.field)}`);

        if (touch) {
          // The keys up, then down again: the box on the keys, in the composer's place, whole both ways; Jump to latest
          // never past its corner. (A tablet's pane may hold the thread to its end: no jump there to look for.)
          const jump = `(() => { const d = document.querySelector('.th .desk-dn'); return d && getComputedStyle(d).visibility; })()`;
          if (device.mobile) assert.equal(await app.run(jump), "visible", "scrolled up, Jump to latest is there");
          await app.run(keysUp(device.height - device.keys));
          await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
          await sleep(500);
          await holds(`the keys up, the words at the ${block}`);
          assert.notEqual(await app.run(jump), "visible", "Jump to latest steps aside over the keys");
          assert.ok((await app.run(CITE_BOX)).slot, "it takes the composer's place");
          await app.run(typeComment(THREE_LINES));
          await holds(`three lines over the keys`);
          // One line: the box is shorter than the composer behind it, and nothing of the thread's foot shows over it.
          await app.run(typeComment(""));
          await holds(`one line over the keys`, false);
          assert.deepEqual(await app.run(FOOT_SHOWN), [], "nothing of the thread's foot shows past the box");
          assert.deepEqual(await app.run(FOOT_FADE), { desk: "hidden", fade: "visible", jump: "hidden" }, "but the fade the thread's words end in");
          await app.run(typeComment(THREE_LINES));
          await app.run(keysDown);
          await app.run(`(document.querySelector('.slm.cit textarea').blur(), true)`);
          await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
          await sleep(500);
          await holds(`the keys down again, the words at the ${block}`);
          if (device.mobile) assert.equal(await app.run(jump), "visible", "and is back with the keys away");
          else assert.ok(Math.abs((await app.run(CITE_BOX)).box.w - 400) <= 1, "its own width again");
          assert.ok((await app.run(FOOT_SHOWN)).includes("cmp"), "the composer too");
        }

        // Its × lets it go, citing nothing.
        await tapAt(app, await app.run(middle(`document.querySelector('.slm .slx')`)), touch);
        await app.until(`!${CITE}`, 5_000);
        assert.equal(await app.run(`document.querySelectorAll('#msg .ich[data-type=quote]').length`), 0, "Cancel cites nothing");
        assert.equal(await app.run(`document.querySelector('.th').hasAttribute('data-citing')`), false);
        await app.run(`(getSelection().removeAllRanges(), true)`);
        await app.until(`!document.querySelector('.slm')`, 5_000);
      }

      // The pane's first words: the box stays in the pane, never over the sidebar beside it.
      if (!device.mobile) {
        await openCiteBox(app, "center", 4);
        await holds("a word at the pane's edge", false);
        const edge = await app.run(`({ pane: document.querySelector('.msgs').getBoundingClientRect().left, box: ${CITE}.getBoundingClientRect().left, right: ${CITE}.getBoundingClientRect().right })`);
        assert.ok(edge.box >= edge.pane + 11 && edge.right <= device.width - 11, `clear of the sidebar: ${J(edge)}`);
        await app.run(`(document.querySelector('.slm .slx').click(), getSelection().removeAllRanges(), true)`);
        await app.until(`!document.querySelector('.slm')`, 5_000);
      }

      // The window turned under it: placed again, still whole.
      if (touch) {
        await openCiteBox(app, "end");
        await app.run(typeComment(THREE_LINES));
        await app.send("Emulation.setDeviceMetricsOverride", { width: device.height, height: device.width, deviceScaleFactor: 2, mobile: device.mobile });
        await app.until(`innerWidth === ${device.height}`, 5_000);
        await sleep(400);
        await holds("turned");
        if (device.mobile) {
          // On its side with the keys up, 190px left: shorter than the box's whole height, so it is held to what is seen,
          // Attach still there to press.
          await app.run(keysUp(190));
          await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
          await sleep(500);
          const low = await app.run(CITE_BOX);
          assert.ok(low.box.top >= 0 && low.box.bottom <= 190.5, `on its side over the keys: ${J(low.box)}`);
          assert.ok(await app.run(`(() => { const b = document.querySelector('.slm [aria-label=Attach]'), r = b.getBoundingClientRect(); return b.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); })()`), "Attach can be pressed");
          await app.run(keysDown);
          await app.run(`(document.querySelector('.slm.cit textarea').blur(), true)`);
          await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        }
        // Turned back: a phone's box is narrower upright, so its words take one more line, none of it cut off.
        const more = device.mobile ? await app.run(wrapsNarrower(30)) : THREE_LINES;
        assert.ok(more, "words that wrap in a narrower box");
        await app.run(typeComment(more));
        const wide = await app.run(CITE_BOX);
        await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
        await app.until(`innerWidth === ${device.width}`, 5_000);
        await sleep(400);
        await holds("turned back");
        if (device.mobile) assert.ok((await app.run(CITE_BOX)).field.h > wide.field.h, "one line taller for its narrower box");
        await app.run(`(document.querySelector('.slm .slx').click(), getSelection().removeAllRanges(), true)`);
        await app.until(`!document.querySelector('.slm')`, 5_000);
      }

      // An iPad's keys going away take the box from the composer's width to its own: the words wrap onto more lines, and
      // the field grows for them though no window resize is said and nothing is typed.
      if (touch && !device.mobile) {
        await openCiteBox(app);
        await app.run(keysUp(device.height - device.keys));
        await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(500);
        const sentence = await app.run(wrapsNarrower((await app.run(CITE_BOX)).box.w - 400));
        assert.ok(sentence, "words that take another line in the box's own width");
        await app.run(typeComment(sentence));
        await holds("a sentence over the keys");
        const wide = await app.run(CITE_BOX);
        await app.run(keysDown);
        await app.run(`(document.querySelector('.slm.cit textarea').blur(), true)`);
        await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(500);
        await holds("the same sentence with the keys away");
        const own = await app.run(CITE_BOX);
        assert.ok(own.box.w < wide.box.w && own.field.h > wide.field.h && own.field.h < 119, `narrower and taller, all of it shown: ${J({ wide: [wide.box.w, wide.field.h], own: [own.box.w, own.field.h] })}`);
        await app.run(`(document.querySelector('.slm .slx').click(), getSelection().removeAllRanges(), true)`);
        await app.until(`!document.querySelector('.slm')`, 5_000);
      }

      // A sidebar folded and brought back over the keys: on a wide pane the composer only moves, gliding, and the box goes
      // with it, never left where it was nor over the sidebar.
      if (device.name === "tablet-landscape") {
        await openCiteBox(app);
        await app.run(keysUp(device.height - device.keys));
        await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(500);
        await app.run(typeComment(THREE_LINES));
        await holds("before the sidebar folds");
        const was = await app.run(CITE_BOX);
        const off = `document.querySelector('.app.r27').classList.contains('sb-off')`;
        await app.run(`(document.querySelector('.sb-split').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })), true)`);
        await app.until(off, 5_000);
        await sleep(600);
        await holds("the sidebar folded");
        const folded = await app.run(CITE_BOX);
        assert.ok(folded.keys && folded.slot && was.comp.left - folded.comp.left > 50 && Math.abs(folded.comp.w - was.comp.w) <= 1, `the composer moved, its width kept: ${J([was.comp, folded.comp])}`);
        await app.run(`(document.querySelector('.sb-pull').click(), true)`);
        await app.until(`!${off}`, 5_000);
        await sleep(600);
        await holds("the sidebar back");
        assert.ok(Math.abs((await app.run(CITE_BOX)).box.left - was.box.left) <= 1, "back where it was");
        await app.run(keysDown);
        await app.run(`(document.querySelector('.slm .slx').click(), getSelection().removeAllRanges(), true)`);
        await app.until(`!document.querySelector('.slm') && !document.documentElement.hasAttribute('data-u-kb')`, 5_000);
      }

      // Under a recording a tap beside it takes nothing away and its × is not there.
      await openCiteBox(app);
      await app.run(typeComment("kept while it records"));
      await stage(app, `document.querySelector('.slm .slr')`, "recording");
      await app.until(`!!document.querySelector('.slm .slr .vcb')`, 5_000);
      assert.equal(await app.run(`getComputedStyle(document.querySelector('.slm .slx')).visibility`), "hidden", "one Cancel while it records: the bar's");
      assert.equal(await app.run(`document.querySelector('.slm .fld').getClientRects().length`), 0, "the field stands aside for the bar");
      const blank = await app.run(BLANK);
      assert.ok(blank, "a blank spot of the transcript to tap");
      await tapAt(app, blank, touch);
      await sleep(300);
      assert.equal(await app.run(`document.querySelector('.slm textarea')?.value`), "kept while it records", "a tap beside a recording takes nothing");
      await key(app, "Escape");
      await app.until(`!!${CITE} && !document.querySelector('.slm .vcb')`, 5_000);
      if (!touch) {
        // Words selected with a drag that ends outside the box: still open.
        const from = await app.run(middle(`document.querySelector('.slm textarea')`));
        await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...from, button: "left", clickCount: 1 });
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...blank, button: "left" });
        await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...blank, button: "left", clickCount: 1 });
        await sleep(200);
        assert.ok(await app.run(`!!${CITE}`), "a drag out of the field keeps it open");
      }
      const quotes = () => app.run(`document.querySelectorAll('#msg .ich[data-type=quote]').length`);
      const value = () => app.run(`document.querySelector('.slm.cit textarea')?.value ?? null`);
      // A comment begun is never lost to a tap beside it; Escape lets it go.
      await tapAt(app, blank, touch);
      await sleep(300);
      assert.equal(await value(), "kept while it records", "a tap beside a comment begun keeps it, and its words");
      await app.run(`(document.querySelector('.slm.cit textarea').focus(), true)`);
      await key(app, "Escape");
      await app.until(`!${CITE}`, 5_000);
      assert.equal(await quotes(), 0, "Escape cites nothing");

      // Empty, only a tap closes it.
      await openCiteBox(app);
      if (!touch) {
        const mouse = (type, at, button, more = {}) => app.send("Input.dispatchMouseEvent", { type, ...at, button, clickCount: 1, ...more });
        const far = await app.run(`(() => { const r = document.querySelector('.msgs').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.bottom - 40 }; })()`);
        await mouse("mousePressed", blank, "left");
        await mouse("mouseMoved", far, "left", { buttons: 1 });
        await mouse("mouseReleased", far, "left");
        await sleep(200);
        assert.equal(await value(), "", "words selected in the thread, to copy into it, keep it open");
        await mouse("mousePressed", blank, "left");
        await sleep(600);
        await mouse("mouseReleased", blank, "left");
        await sleep(200);
        assert.equal(await value(), "", "a press held keeps it open");
        await mouse("mousePressed", blank, "right");
        await mouse("mouseReleased", blank, "right");
        await sleep(200);
        assert.equal(await value(), "", "a right click keeps it open");
        // A menu the right click opened goes with the page.
        await openOn(app, device);
        await openCiteBox(app);
      }
      await tapAt(app, blank, touch);
      await app.until(`!${CITE}`, 5_000);
      assert.equal(await quotes(), 0, "a tap beside it cites nothing");

      if (touch) {
        const cmp = `getComputedStyle(document.querySelector('.th>.cmp')).visibility`;
        // The composer recording as a cite is written over the keys: it stays in sight, the box over it and level with its edges.
        await stage(app, `document.querySelector('.th>.cmp')`, "recording");
        await app.until(`!!document.querySelector('.th>.cmp .comp-rec')`, 5_000);
        await openCiteBox(app);
        const sliding = await settle(app, slideUp(device.height - device.keys));
        await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(500);
        assert.equal(await app.run(cmp), "visible", "a composer that records stays");
        await holds("over a composer that records", false);
        // Where it comes to rest from the first frames of the keys' slide, never on the recording's bar and then up.
        const rest = (await app.run(OVER_RECORDER)).lift;
        assert.ok(sliding.length > 2 && parseInt(rest) > 0, `the composer slid: ${J([sliding, rest])}`);
        assert.deepEqual([...new Set(sliding.slice(1))], [rest], "over the bar all the way up");
        const over = async (what, folds = false) => {
          const o = await app.run(OVER_RECORDER);
          assert.deepEqual(recorderFaults(o, { folds }), [], `${what}: ${J(o)}`);
          return o;
        };
        const stood = await over("over a composer that records");
        // Taller, and the thread's words and the message box as they were (the Desk gives it the room), so nothing but the
        // composer itself says it: the box goes up with it.
        const words = `document.querySelector('.th>.msgs').getBoundingClientRect().height`;
        const read = await app.run(words);
        await app.run(`(document.querySelector('.th>.cmp').style.paddingTop = '40px', document.querySelector('.th>.desk').style.marginBottom = '-32px', true)`);
        await sleep(300);
        assert.equal(await app.run(words), read, "the thread's words kept their height");
        const taller = await over("over a taller one");
        assert.ok(parseInt(taller.lift) > parseInt(stood.lift) && Math.abs(taller.gap - stood.gap) <= 1, `it follows the composer's height: ${J([stood, taller])}`);
        await app.run(`(document.querySelector('.th>.cmp').style.removeProperty('padding-top'), document.querySelector('.th>.desk').style.removeProperty('margin-bottom'), true)`);
        // Escape is the recording's: the composer steps aside, and the box takes its place.
        const stepsAside = async (gone, what) => {
          await key(app, "Escape");
          await app.until(`!document.querySelector(${J(gone)}) && document.querySelector('.slm.cit')?.style.getPropertyValue('--slm-lift') === '0px'`, 5_000);
          await sleep(200);
          assert.equal(await app.run(cmp), "hidden", what);
          await holds("down on the keys again, in the composer's place", false);
        };
        await stepsAside(".th>.cmp .comp-rec", "the composer steps aside once it no longer records");
        // One begun with the box open already lifts it as well, and lets it down.
        await stage(app, `document.querySelector('.th>.cmp')`, "recording");
        await app.until(`!!document.querySelector('.th>.cmp .comp-rec') && document.querySelector('.slm.cit').style.getPropertyValue('--slm-lift') !== '0px'`, 5_000);
        // Its bar takes the focus, and the keys are taken for gone a moment later: back in the comment, they are up.
        await app.run(`(document.querySelector('.slm.cit textarea').focus(), true)`);
        await app.until(`document.documentElement.hasAttribute('data-u-kb') && ${KEYS_AT_REST}`, 5_000);
        await sleep(300);
        await over("over a composer that begins to record under it");
        await stepsAside(".th>.cmp .comp-rec", "and steps aside again");

        // Attached over the keys: the quote lands in the words, the composer back in sight.
        // Its bar had the focus: gone with it, the keys are taken for gone a moment later, and the box slides down.
        await app.run(typeComment(THREE_LINES));
        await app.until(KEYS_AT_REST, 5_000);
        await holds("before it is attached");
        await tapAt(app, await app.run(middle(`document.querySelector('.slm [aria-label=Attach]')`)), touch);
        await app.until(`!document.querySelector('.slm') && document.querySelectorAll('#msg .ich[data-type=quote]').length === 1`, 5_000);
        assert.equal(await app.run(`document.querySelector('.th').hasAttribute('data-citing')`), false, "no longer citing");
        assert.equal(await app.run(cmp), "visible", "the composer is back");
        assert.match(await app.run(`document.querySelector('#msg').value`), /Comment: Is this still true\?/, "with its comment");

        // A file's comment being dictated over the composer's words: the composer stays for it as for its own.
        await app.run(keysDown);
        await app.run(`__pill.drafts.note(${J(app.world.threads[0])}, "Check this line", { path: "src/plan.ts", line: 12 }).then(() => true)`);
        await app.until(`!!document.querySelector('.acs .chn .acb')`, 5_000);
        await app.run(`(document.querySelector('.acs .chn .acb').click(), true)`);
        await app.until(`!!document.querySelector('.acs .chn.is-editing .nec textarea')`, 5_000);
        await stage(app, `document.querySelector('.acs .nec')`, "recording");
        await app.until(`!!document.querySelector('.th>.cmp .nec-f.vcb-rec')`, 5_000);
        await openCiteBox(app);
        await app.run(keysUp(device.height - device.keys));
        await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(500);
        assert.equal(await app.run(cmp), "visible", "a composer whose file comment records stays");
        await holds("over a file's comment that records", false);
        for (const name of ["Cancel", "Attach"]) assert.ok(await app.run(pressable(name)), `the box's ${name} can be pressed`);
        // A quote in the draft too: with the comment, more than an iPad on its side has room for.
        await over("over a file's comment that records", device.name === "tablet-landscape");
        await stepsAside(".th>.cmp .vcb-rec", "and steps aside once it no longer does");
      }
    } finally {
      await app.close();
    }
  });

/** The app on a hub told to offer `synced_drafts`, or not to: what it offers untold is its track's. */
const openSynced = (on, options) => withHubEnv({ ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}"), PILL_HUB_FEATURES: on ? "synced_drafts" : "-synced_drafts" }, () => openApp(options));

/** A file's comment open in the composer's strip and recording, and the cite box open over it. The line over the composer
 *  is the test's alone (`lineOver`): the demo's thread has work of its own, which starts and ends as the test runs. */
async function recordNote(app) {
  await app.run(`(document.head.insertAdjacentHTML('beforeend', '<style>.th>.th-foot>:not(#behind){display:none!important}</style>'), true)`);
  await app.run(`__pill.drafts.note(${J(app.world.threads[0])}, "Check this line", { path: "src/plan.ts", line: 12 }).then(() => true)`);
  await app.until(`!!document.querySelector('.acs .chn .acb')`, 5_000);
  await app.run(`(document.querySelector('.acs .chn .acb').click(), true)`);
  await app.until(`!!document.querySelector('.acs .chn.is-editing .nec textarea')`, 5_000);
  await stage(app, `document.querySelector('.acs .nec')`, "recording");
  await app.until(`!!document.querySelector('.th>.cmp .nec-f.vcb-rec')`, 5_000);
  await openCiteBox(app);
}
/** Work in the background: its line over the composer, `h` tall; and its end. */
const lineOver = (h) => `document.querySelector('.th>.th-foot').insertAdjacentHTML('beforeend', '<div id="behind" style="height:${h}px"></div>')`;
const LINE_GONE = `document.querySelector('#behind')?.remove()`;
const FOLDED = `document.querySelector('.th').hasAttribute('data-cite-fold')`;
/** How many times the message box folds or unfolds in the half second after `act`. */
const foldTurns = (app, act = "") => settle(app, `new Promise((done) => { let n = 0; const th = document.querySelector('.th'); const o = new MutationObserver((l) => (n += l.length)); o.observe(th, { attributes: true, attributeFilter: ['data-cite-fold'] }); ${act}; setTimeout(() => (o.disconnect(), done(n)), 500); })`);
/** The keys sent away, and in each frame the composer slides down how far the line over it stands off its top, and the
 *  Desk (its fade, Jump to latest) off the line's. */
const slideDown = `new Promise((done) => {
  const off = [];
  ${keysDown};
  let n = 0;
  const frame = () => {
    const cmp = document.querySelector('.th>.cmp');
    if (cmp.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')) {
      const line = document.querySelector('#behind').getBoundingClientRect();
      off.push([Math.round(cmp.getBoundingClientRect().top - line.bottom), Math.round(line.top - document.querySelector('.th>.desk').getBoundingClientRect().bottom)]);
    }
    if (++n < 60) requestAnimationFrame(frame);
    else done(off);
  };
  requestAnimationFrame(frame);
})`;

// With drafts synced and without, as a hub's track may have them.
for (const device of SHORT_DEVICES) for (const synced of [true, false])
  test(`browser: in a window the keys leave short, the recording's bar comes first, then the whole cite box (${device.name}, drafts ${synced ? "synced" : "not synced"})`, async (t) => {
    const app = await openSynced(synced, { width: device.width, height: device.height, threads: 1, signal: t.signal });
    const stands = async (what, folded) => {
      const o = await app.run(OVER_RECORDER);
      assert.deepEqual(recorderFaults(o, { short: true }), [], `${what}: ${J(o)}`);
      if (folded !== undefined) assert.equal(o.folded, folded, `${what}: the message box ${folded ? "folded away" : "there"}`);
      const b = await app.run(CITE_BOX);
      assert.deepEqual(citeFaults(b, { touch: true, lines: false }), [], `${what}: the box whole, none of it scrolled: ${J(o)}`);
      assert.ok(b.box.top >= (device.bar ?? 0), `${what}: clear of the status bar: ${J(b.box)}`);
      for (const name of ["Cancel", "Attach"]) assert.ok(await app.run(pressable(name)), `${what}: the box's ${name} can be pressed`);
    };
    const up = async () => {
      await app.run(keysUp(device.height - device.keys));
      await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
      await sleep(500);
    };
    const open = async () => {
      await openOn(app, device);
      if (device.bar) await app.run(`(document.documentElement.style.setProperty('--u-safe-t', '${device.bar}px'), true)`);
    };
    try {
      // The composer's own words recording under a draft: the box may stand over the draft, never the bar.
      await open();
      await app.until(`__pill.the().status.caughtUp === true`, 15_000);
      assert.equal(await app.run(`__pill.the().status.features.includes("feat:synced_drafts")`), synced, "the hub offers what it was told to");
      const draft = (words) => app.run(`(() => { const t = document.querySelector('#msg'); t.value = ${J(words)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await draft("Two lines of a draft\nabove the bar");
      await stage(app, `document.querySelector('.th>.cmp')`, "recording");
      await app.until(`!!document.querySelector('.th>.cmp .comp-rec')`, 5_000);
      await openCiteBox(app);
      await up();
      await stands("the composer's own words", false);
      await key(app, "Escape");
      await app.until(`!document.querySelector('.th>.cmp .comp-rec')`, 5_000);
      assert.equal(await app.run(`document.querySelector('#msg').value`), "Two lines of a draft\nabove the bar", "the draft as it was");
      assert.ok(await app.run(`document.querySelector('.th>.cmp .comp-w').getClientRects().length > 0`), "and its words have their room again");
      await draft("");

      // A file's comment recording: its bar is over the message box, which gives up its room where the box needs it.
      await open();
      await recordNote(app);
      await up();
      await stands("a file's comment", device.mobile ? true : undefined);
      // It stays put: no folding and unfolding in turn.
      const was = await app.run(FOLDED);
      assert.deepEqual([await foldTurns(app), await app.run(FOLDED)], [0, was], "at rest");
      // Work begun and ended in the background: its line over the composer (45px, unseen while a comment is written) takes
      // room the foot is short of already. The message box stays as it was, and folded the bar and the cite box where they stood.
      const at = async () => { const { gap, bar, top, lift } = await app.run(OVER_RECORDER); return { gap, bar, top, lift }; };
      const stood = await at();
      for (const [act, what] of [[lineOver(45), "a line over it"], [LINE_GONE, "the line gone"]]) {
        assert.deepEqual([await foldTurns(app, act), await app.run(FOLDED)], [0, was], `${what}: as it was, never folded and unfolded in turn`);
        await stands(`a file's comment, ${what}`, was);
        if (was) assert.deepEqual(await at(), stood, `${what}: nothing moved`);
      }
      // The keys going down lay the line out again: it comes down on the composer, never there already with the composer
      // sliding past it.
      const slides = async (what) => {
        const [line, composer] = await app.run(`['.th-foot', '.cmp'].map((s) => getComputedStyle(document.querySelector('.th>' + s)).backgroundColor)`);
        assert.ok(line === composer && line !== "rgba(0, 0, 0, 0)", `${what}: the thread's words never read through the line: ${J([line, composer])}`);
        const off = await settle(app, slideDown);
        assert.ok(off.length > 2 && off.flat().every((px) => Math.abs(px) <= 1), `${what}: the line on the composer and the Desk on the line all the way down: ${J(off)}`);
        await app.until(`!${FOLDED} && !document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        assert.equal(await app.run(`document.querySelector('#behind').getBoundingClientRect().height`), 45, `${what}: the line has its room with the keys down`);
      };
      await app.run(`(${lineOver(45)}, true)`);
      await sleep(300);
      assert.equal(await app.run(FOLDED), was, "as it was with the line back");
      await slides("the line come over the keys");
      // There before the keys are: the foot is short of that room from the first. On a phone it folds all the same; a wider
      // window may give the room up from the comment's own strip.
      await up();
      await stands("a file's comment, a line over it from the first", device.mobile ? true : undefined);
      const first = await app.run(FOLDED);
      assert.deepEqual([await foldTurns(app), await app.run(FOLDED)], [0, first], "at rest with it");
      await slides("the line there from the first");
      await app.run(`(${LINE_GONE}, true)`);
      await up();
      // The recording over, the message box is back as it was.
      await key(app, "Escape");
      await app.until(`!document.querySelector('.th>.cmp .vcb-rec') && !${FOLDED}`, 5_000);
      assert.ok(await app.run(`document.querySelector('.th>.cmp>.comp').getClientRects().length > 0`), "the message box has its room again");
    } finally {
      await app.close();
    }
  });

/** The file's comment that records, as drawn: whether its card has a tone of its own, and its Done's disc in what a finger hits. */
const NOTE_CARD = `(() => {
  const card = document.querySelector('.th>.cmp>.acs>.ach.is-editing'), done = card.querySelector('.vcb-done'), d = getComputedStyle(done);
  const hit = done.getBoundingClientRect().height;
  return { toned: getComputedStyle(card).backgroundColor !== 'rgba(0, 0, 0, 0)', drawn: hit - (d.backgroundClip === 'padding-box' ? 2 * parseFloat(d.borderTopWidth) : 0), hit };
})()`;

for (const device of MID_DEVICES)
  test(`browser: the recording's Cancel and Done stay in reach under a cite whatever room there is, a line in the background or none (${device.name})`, async (t) => {
    const app = await openApp({ width: device.width, height: device.height, threads: 1, hover: !device.touch, signal: t.signal });
    const holds = async (what) => {
      const o = await app.run(OVER_RECORDER);
      if (!device.touch) return assert.deepEqual([o.cancel, o.done], [true, true], `${what}: Cancel and Done can be pressed: ${J(o)}`);
      assert.deepEqual(recorderFaults(o, { short: true }), [], `${what}: ${J(o)}`);
      assert.deepEqual(citeFaults(await app.run(CITE_BOX), { touch: true, lines: false }), [], `${what}: the box whole: ${J(o)}`);
      assert.deepEqual(await app.run(NOTE_CARD), { toned: false, drawn: 36, hit: 44 }, `${what}: a row of the composer, never a card cut at its edge, its Done clear of it`);
    };
    try {
      if (device.touch) {
        await openOn(app, device);
        await recordNote(app);
      }
      for (const seen of device.seen) {
        // A desktop has no keys: its window is that short itself.
        if (!device.touch) {
          await openOn(app, { ...device, height: seen });
          await app.run(`(localStorage.removeItem(${J(`pill:notes:${app.world.threads[0]}`)}), true)`);
          await openOn(app, { ...device, height: seen });
          await recordNote(app);
        }
        for (const h of [0, 45, 120]) {
          const what = `${seen}px seen, ${h ? `a ${h}px line` : "no line"}`;
          if (h) await app.run(`(${lineOver(h)}, true)`);
          if (device.touch) {
            await app.run(keysUp(seen));
            await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
          }
          await sleep(500);
          await holds(`${what}, from the first`);
          assert.equal(await foldTurns(app), 0, `${what}: at rest`);
          if (h) {
            await app.run(`(${LINE_GONE}, true)`);
            await sleep(300);
            await holds(`${what}, gone`);
            await app.run(`(${lineOver(h)}, true)`);
            await sleep(300);
            await holds(`${what}, come as it records`);
            assert.equal(await foldTurns(app), 0, `${what}: at rest again`);
          }
          if (device.touch) {
            await app.run(keysDown);
            await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
            await sleep(350);
            assert.deepEqual(await app.run(NOTE_CARD), { toned: true, drawn: 44, hit: 44 }, `${what}: a card again, the keys gone`);
          }
          await app.run(`(${LINE_GONE}, true)`);
        }
      }
    } finally {
      await app.close();
    }
  });

/** Rows over the thread's words that the keys leave no room for beside a comment that records (a terminal in the thread, a
 *  notice): the room the fold makes for the bar must not undo the fold (waves/active #88110). `rows` in px. */
const TALL_ROWS = [
  { ...CITE_DEVICES.find((d) => d.name === "phone"), seen: 407, rows: [208, 224, 240] },
  { ...CITE_DEVICES.find((d) => d.name === "tablet-landscape"), seen: 400, rows: [208, 224, 240] },
];
for (const device of TALL_ROWS)
  test(`browser: folded for the recording's bar under tall rows and a line in the background, it stays folded (${device.name})`, async (t) => {
    const app = await openApp({ width: device.width, height: device.height, threads: 1, hover: false, signal: t.signal });
    try {
      await openOn(app, device);
      await recordNote(app);
      const bad = [];
      for (const h of device.rows) {
        await app.run(`(document.querySelector('.th>.msgs').insertAdjacentHTML('beforebegin', '<div id="rows" style="flex:none;height:${h}px"></div>'), ${lineOver(45)}, true)`);
        await app.run(keysUp(device.seen));
        await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(500);
        const turns = await foldTurns(app), folded = await app.run(FOLDED), o = await app.run(OVER_RECORDER);
        if (turns || !folded || !o.cancel || !o.done) bad.push(`${h}px of rows: ${J({ turns, folded, cancel: o.cancel, done: o.done, at: o.at })}`);
        // The rows gone, the message box has its room again, and keeps it.
        await app.run(`(document.querySelector('#rows').remove(), true)`);
        await sleep(300);
        if ((await app.run(FOLDED)) || (await foldTurns(app))) bad.push(`${h}px of rows, gone: still folded, or in turns`);
        await app.run(`(${LINE_GONE}, true)`);
        await app.run(keysDown);
        await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(350);
      }
      assert.deepEqual(bad, []);
    } finally {
      await app.close();
    }
  });

test("browser: a touch laptop's keys over its mouse: the recording's Done keeps its whole 32, no finger's room taken out of it", async (t) => {
  const device = CITE_DEVICES.find((d) => d.name === "desktop");
  const app = await openApp({ width: device.width, height: device.height, threads: 1, hover: true, signal: t.signal });
  try {
    await openOn(app, device);
    // A touchscreen beside the mouse: the shell reads the on-screen keys, the main pointer stays fine.
    await app.run(`(Object.defineProperty(navigator, 'maxTouchPoints', { configurable: true, get: () => 5 }), true)`);
    await recordNote(app);
    await app.run(keysUp(500));
    await app.until(`document.documentElement.hasAttribute('data-u-kb') && !!document.querySelector('.th[data-citing]')`, 5_000);
    await sleep(400);
    assert.ok(await app.run(`matchMedia('(pointer:fine)').matches && !document.querySelector('.app.phn')`), "a mouse, in a wide window");
    assert.deepEqual(await app.run(NOTE_CARD), { toned: false, drawn: 32, hit: 32 }, "Done as large as it is pressed");
  } finally {
    await app.close();
  }
});

test("browser: the note editor's actions fit on one row on a narrow phone, a quote's popover as far in as the composer", async (t) => {
  const app = await openApp({ width: 390, height: 844, threads: 1, signal: t.signal });
  try {
    const thread = app.world.threads[0];
    for (const width of [390, 375, 360]) {
      await openOn(app, { width, height: 780, touch: true, mobile: true });
      if (!(await app.run(`${QUOTES}.length`))) await app.run(`__pill.drafts.cite(${J(thread)}, "The shortcut is off by default, with a key recorder", "In settings.").then(() => true)`);
      await app.until(`${QUOTES}.length === 1`);
      await app.run(`(${QUOTES}[0].click(), true)`);
      await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
      await sleep(200);
      assert.deepEqual(noteFaults(await app.run(noteField(".icq-pop"))), [], `a quote's popover at ${width}`);
      const at = await app.run(`(() => { const p = document.querySelector('.icq-pop').getBoundingClientRect(), c = document.querySelector('.th>.cmp>.comp').getBoundingClientRect(); return [p.left, innerWidth - p.right, c.left, innerWidth - c.right].map(Math.round); })()`);
      assert.deepEqual(at, [16, 16, 16, 16], `16px in on both sides, as the composer is, at ${width}`);
      await app.run(`${btnText(".icq-pop .nec", "Cancel")}.click()`);
      await app.until(`!document.querySelector('.icq-pop')`);
      if (!(await app.run(`!!document.querySelector('.acs .chn .acb')`))) await app.run(`__pill.drafts.note(${J(thread)}, "Check this line", { path: "src/plan.ts", line: 12 }).then(() => true)`);
      await app.until(`!!document.querySelector('.acs .chn .acb')`);
      await press(app, ".acs .chn .acb");
      await app.until(`!!document.querySelector('.acs .chn.is-editing .nec textarea')`);
      assert.deepEqual(noteFaults(await app.run(noteField(".acs .chn.is-editing"))), [], `a file's note at ${width}`);
      await app.run(`${btnText(".acs .nec", "Cancel")}.click()`);
      await app.until(`!document.querySelector('.acs .nec')`);
    }
  } finally {
    await app.close();
  }
});

test("browser: Cite from the toolbar and from the system's own menu open the same box", async (t) => {
  const device = CITE_DEVICES.find((d) => d.name === "phone");
  const app = await openApp({ width: device.width, height: device.height, threads: 1, signal: t.signal });
  /** The box as it opens, before a word is typed (a typed one measures the field again), and with three lines in it: its
   *  parts' sizes and looks, wherever it stands. */
  const drawn = async (what) => {
    const out = [];
    for (const words of ["", THREE_LINES]) {
      if (words) await app.run(typeComment(words));
      const b = await app.run(CITE_BOX);
      assert.deepEqual(citeFaults(b, { touch: true, lines: !!words }), [], `${what}: ${words ? "three lines" : "as it opens"}`);
      out.push({ box: [b.box.w, b.box.h], field: [b.field.w, b.field.h], quote: b.quote.h, flat: b.flat, font: b.font, hint: b.hint, buttons: b.buttons.map((x) => [x.name, x.w, x.h]) });
    }
    return out;
  };
  try {
    await openOn(app, device);
    await openCiteBox(app);
    const toolbar = await drawn("the toolbar");
    for (const kind of ["ios", "android"]) {
      const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: nativeApp(kind) });
      await openOn(app, device);
      await openCiteFromSystem(app);
      assert.deepEqual(await drawn(`${kind}'s menu`), toolbar, `${kind}: the same box`);
      await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    }
  } finally {
    await app.close();
  }
});

test("browser: over a phone's composer at rest, one empty line, the cite box takes its place with nothing of it past the box", async (t) => {
  const device = CITE_DEVICES.find((d) => d.name === "phone");
  const app = await openApp({ width: device.width, height: device.height, threads: 1, signal: t.signal });
  const holds = async (what) => assert.deepEqual(citeFaults(await app.run(CITE_BOX), { touch: true, lines: false }), [], what);
  const REST = `(() => { const c = document.querySelector('.th>.cmp>.comp'); return { rests: c.classList.contains('comp-rest'), words: document.querySelector('#msg').value, writing: !!document.activeElement?.closest('#msg'), h: Math.round(c.getBoundingClientRect().height) }; })()`;
  try {
    await openOn(app, device);
    const rest = await app.run(REST);
    assert.ok(rest.rests && rest.words === "" && !rest.writing && rest.h < 64, `one line, empty, nobody writing in it: ${J(rest)}`);
    await openCiteBox(app);
    await holds("the keys down");
    assert.deepEqual(await app.run(REST), rest, "the composer rests on under it");
    assert.ok((await app.run(FOOT_SHOWN)).includes("cmp"), "in sight");
    await app.run(keysUp(device.height - device.keys));
    await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
    await sleep(500);
    await holds("the keys up");
    const box = await app.run(CITE_BOX);
    assert.ok(box.slot, "in the composer's place");
    assert.equal((await app.run(REST)).rests, true, "which rests still");
    assert.deepEqual(await app.run(FOOT_SHOWN), [], "nothing of the thread's foot shows past it");
    assert.deepEqual(await app.run(FOOT_FADE), { desk: "hidden", fade: "visible", jump: "hidden" }, "but the fade the thread's words end in");
    await app.run(keysDown);
    await app.run(`(document.querySelector('.slm.cit textarea').blur(), true)`);
    await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
    await sleep(300);
    assert.ok((await app.run(FOOT_SHOWN)).includes("cmp"), "back with the keys away");
  } finally {
    await app.close();
  }
});

test("browser: High Contrast keeps an edge on the floating toolbar, the note editor's two containers and its field", async (t) => {
  const device = CITE_DEVICES.find((d) => d.name === "desktop");
  const app = await openApp({ width: device.width, height: device.height, threads: 1, hover: true, signal: t.signal });
  const edge = (sel) => app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(sel)})); return ['Top', 'Right', 'Bottom', 'Left'].map((e) => s['border' + e + 'Width'] + ' ' + s['border' + e + 'Style']).join(', '); })()`);
  const ONE = "1px solid, 1px solid, 1px solid, 1px solid";
  const contrast = (on) => app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "forced-colors", value: "active" }] : [] });
  try {
    const thread = app.world.threads[0];
    await openOn(app, device);
    await selectPassage(app);
    assert.match(await edge(".slm>.slb"), /^0px/, "flat without it");
    await contrast(true);
    assert.equal(await app.run(`matchMedia('(forced-colors: active)').matches`), true);
    assert.equal(await edge(".slm>.slb"), ONE, "the toolbar");
    await app.run(`(getSelection().removeAllRanges(), true)`);
    await app.run(`__pill.drafts.cite(${J(thread)}, "The shortcut is off by default", "In settings.").then(() => true)`);
    await app.until(`${QUOTES}.length === 1`);
    await pressQuote(app, 1);
    await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
    assert.equal(await edge(".icq-pop"), ONE, "a quote's popover");
    assert.equal(await edge(".icq-pop .nec-t"), ONE, "its field");
    await app.run(`${btnText(".icq-pop .nec", "Cancel")}.click()`);
    await app.until(`!document.querySelector('.icq-pop')`);
    await app.run(`__pill.drafts.note(${J(thread)}, "Check this line", { path: "src/plan.ts", line: 12 }).then(() => true)`);
    await app.until(`!!document.querySelector('.acs .chn .acb')`);
    await press(app, ".acs .chn .acb");
    await app.until(`!!document.querySelector('.acs .chn.is-editing .nec textarea')`);
    assert.equal(await edge(".acs .chn.is-editing"), ONE, "an opened chip");
    assert.equal(await edge(".acs .nec-t"), ONE, "its field");
    await contrast(false);
    assert.match(await edge(".acs .chn.is-editing"), /^0px/, "and none without it");
  } finally {
    await app.close();
  }
});
