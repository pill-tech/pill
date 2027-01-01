// The toasts' stack (Direction A, the stacked deck; top right): the model on its own clock with no page, and the parts
// drawn on a page read from their files. Many toasts at once, newest first; one shown again by its id changes in place;
// a held stack (pointer, focus, a drag, an open Details) holds every toast's time to the millisecond; a toast down
// offers nothing (P1-1); the member's dismissal alone runs `onDismiss`; Escape spares a toast that stays; ⌘Z presses an
// Undo that asks for it. No timer is drawn: no bar, no ring, no stripe, one 1px edge all round.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { splitList } from "./css-selectors.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
/** A source in English; `say` is the toast's name for `t`, which is its card there. */
const read = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"), { say: "" });
const css = read("design/unified.css");
const T = await load("kit/toastModel");
const { letterIs } = await load("shell/letterIs");

/** A clock the test turns by hand. */
function clock() {
  let now = 0;
  let next = 1;
  const timers = new Map();
  return {
    now: () => now,
    set: (fn, ms) => (timers.set(next, { fn, at: now + ms }), next++),
    clear: (id) => timers.delete(id),
    pending: () => timers.size,
    tick(ms) {
      const until = now + ms;
      for (;;) {
        const due = [...timers].filter(([, t]) => t.at <= until).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        timers.delete(due[0]);
        now = due[1].at;
        due[1].fn();
      }
      now = until;
    },
  };
}

function setup(exitMs = 220) {
  const c = clock();
  const seen = { items: [] };
  const m = T.createToastModel((s) => (seen.items = s), c, { exitMs });
  const up = () => seen.items.filter((t) => t.on);
  return { c, m, seen, up };
}

/** The declarations of every rule whose selector list holds exactly `sel`. */
function rules(sel) {
  const out = [];
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const m of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) if (m[1].split(",").map((s) => s.trim()).includes(sel)) out.push(m[2]);
  return out.join("\n");
}

test("durations: words alone TOAST_MS, an action TOAST_ACTION_MS, loading and 0 stay, a given one wins", () => {
  assert.equal(T.durationOf({}), 1800);
  assert.equal(T.durationOf({ action: { label: "Undo", run() {} } }), 7000);
  assert.equal(T.durationOf({ actions: [{ label: "Undo", run() {} }] }), 7000);
  assert.equal(T.durationOf({ loading: true }), 0);
  assert.equal(T.durationOf({ duration: 0, action: { label: "Reload", run() {} } }), 0);
  assert.equal(T.durationOf({ duration: 2000 }), 2000);
});

test("a stack: newest first, each with its own time; leaving cards stay until their exit, then go", () => {
  const { c, m, seen, up } = setup();
  const a = m.show({ text: "First" });
  c.tick(1000);
  const b = m.show({ text: "Second", duration: 5000 });
  assert.deepEqual(up().map((t) => t.id), [b, a], "newest in front");
  c.tick(800);
  assert.deepEqual(up().map((t) => t.id), [b], "the first's own 1.8 seconds");
  assert.equal(seen.items.length, 2, "the first still on the page as it leaves");
  c.tick(220);
  assert.equal(seen.items.length, 1, "pruned after its exit");
  c.tick(4200);
  assert.equal(up().length, 0);
  assert.equal(m.items().length, 0);
});

test("reduced motion (exit 0): a toast taken down is off the page at once", () => {
  const { m, seen } = setup(0);
  const id = m.show({ text: "Saved" });
  m.dismiss(id);
  assert.equal(seen.items.length, 0);
});

test("a toast shown again by its id changes in place: one card, new words, its time counted again", () => {
  const { c, m, up } = setup();
  m.show({ id: "copy-id", text: "Thread ID copied", duration: 2000 });
  const key = up()[0].key;
  const n = up()[0].n;
  c.tick(1500);
  m.show({ id: "copy-id", text: "Task ID copied", duration: 2000 });
  assert.equal(up().length, 1);
  assert.equal(up()[0].key, key, "the same card on the page");
  assert.ok(up()[0].n > n, "changed in place: counted, so the card can show it");
  assert.equal(up()[0].text, "Task ID copied");
  c.tick(1999);
  assert.equal(m.isOpen("copy-id"), true, "its time counted again from the change");
  c.tick(1);
  assert.equal(m.isOpen("copy-id"), false);
  // Shown again while the last one leaves: a new card, its own key.
  m.show({ id: "copy-id", text: "Outcome ID copied" });
  assert.notEqual(up()[0].key, key);
});

test("update: a loading toast becomes a done one; the bar alone moves with its time untouched", () => {
  const { c, m, up } = setup();
  m.show({ id: "up", text: "Uploading", loading: true, progress: 10 });
  assert.equal(up()[0].duration, 0, "loading stays");
  c.tick(60_000);
  assert.equal(m.isOpen("up"), true);
  m.update("up", { progress: 140, subtitle: "3 of 4" });
  assert.equal(up()[0].progress, 100, "kept to 0..100");
  assert.equal(up()[0].subtitle, "3 of 4");
  m.update("up", { loading: false, text: "Uploaded", progress: undefined });
  assert.equal(up()[0].loading, false);
  assert.equal(up()[0].duration, 1800, "the done state counts its own time");
  c.tick(1800);
  assert.equal(m.isOpen("up"), false);
  assert.equal(m.update("gone", { progress: 3 }), undefined, "nothing up, no words: nothing shown");
  assert.equal(m.update("fresh", { text: "Shown" }), "fresh", "nothing up, words given: shown");
});

test("held: pointer, focus, a drag or an open Details hold every toast's time; let go, what was left runs on", () => {
  const { c, m } = setup();
  const a = m.show({ text: "A", duration: 6000 });
  const b = m.show({ text: "B", duration: 3000, details: { summary: "Why" } });
  c.tick(1000);
  m.hold("hover");
  m.hold("focus");
  c.tick(60_000);
  assert.ok(m.isOpen(a) && m.isOpen(b), "held");
  m.release("hover");
  c.tick(60_000);
  assert.ok(m.isOpen(a) && m.isOpen(b), "the focus still holds them");
  m.release("focus");
  c.tick(1999);
  assert.equal(m.isOpen(b), true);
  c.tick(1);
  assert.equal(m.isOpen(b), false, "B's 2 seconds left");
  m.hold("drag");
  c.tick(10_000);
  assert.equal(m.isOpen(a), true, "a drag holds it");
  m.release("drag");
  const d = m.show({ text: "D", duration: 1000, details: { code: "E_FAIL" } });
  m.toggleDetails(d);
  assert.equal(m.paused(), true, "an open Details holds the stack");
  c.tick(30_000);
  assert.ok(m.isOpen(a) && m.isOpen(d));
  m.toggleDetails(d);
  assert.equal(m.paused(), false);
  c.tick(1000);
  assert.equal(m.isOpen(d), false);
  assert.equal(m.isOpen(a), true, "A had 3 seconds left when the drawer opened");
  c.tick(2000);
  assert.equal(m.isOpen(a), false);
});

test("persistent toasts (duration 0) never go by themselves, nor by Escape; Escape takes the newest that would", () => {
  const { c, m } = setup();
  let byMember = 0;
  m.show({ id: "app-update", text: "Update ready", duration: 0, onDismiss: () => byMember++ });
  const s = m.show({ text: "Saved" });
  assert.equal(m.escape(), true);
  assert.equal(m.isOpen(s), false);
  assert.equal(m.escape(), false, "nothing that goes by itself is left");
  c.tick(3_600_000);
  assert.equal(m.isOpen("app-update"), true);
  assert.equal(byMember, 0);
});

test("onDismiss runs only when the member takes it down: ×, a swipe, Escape, Clear all; never by time, the app or an action", () => {
  const { c, m } = setup();
  const said = [];
  const mk = (id, extra = {}) => m.show({ id, text: id, onDismiss: () => said.push(id), ...extra });
  mk("timed");
  c.tick(1800);
  mk("app");
  m.dismiss("app");
  mk("act", { action: { label: "View", run: () => said.push("ran") } });
  m.press("act");
  mk("x");
  m.dismiss("x", true);
  mk("esc");
  m.escape();
  mk("c1");
  mk("c2");
  m.dismissAll(true);
  assert.deepEqual(said, ["ran", "x", "esc", "c2", "c1"]);
});

test("P1-1: a pressed action takes the toast down before it runs; keepOpen stays; disabled and leaving run nothing", () => {
  const { m, up } = setup();
  let runs = 0;
  const id = m.show({ text: "Dismissed", actions: [{ label: "Undo", run: () => (runs++, assert.equal(m.isOpen(id), false, "down before it runs")) }] });
  m.press(id);
  m.press(id);
  assert.equal(runs, 1, "a double press runs once");
  const keep = m.show({ text: "Update ready", duration: 0, actions: [{ label: "Reload", keepOpen: true, run: () => runs++ }] });
  m.press(keep);
  m.press(keep);
  assert.equal(runs, 3);
  assert.equal(m.isOpen(keep), true);
  const off = m.show({ text: "Busy", actions: [{ label: "Undo", disabled: true, run: () => runs++ }] });
  m.press(off);
  assert.equal(runs, 3);
  m.dismiss(off);
  assert.deepEqual(T.liveActions(m.items().find((t) => t.id === off)), []);
  assert.deepEqual(T.liveActions(up()[0]).map((a) => a.label), ["Reload"]);
});

test("⌘Z presses the first action of the newest toast up that asks for it, and nothing else", () => {
  const { m } = setup();
  const runs = [];
  m.show({ text: "Plain", action: { label: "Undo", run: () => runs.push("plain") } });
  assert.equal(m.undo(), false, "no toast asked for the shortcut");
  m.show({ id: "older", text: "Older", undoShortcut: true, action: { label: "Undo", run: () => runs.push("older") } });
  m.show({ id: "newer", text: "Newer", undoShortcut: true, action: { label: "Undo", run: () => runs.push("newer") } });
  assert.equal(m.undo(), true);
  assert.deepEqual(runs, ["newer"]);
  assert.equal(m.isOpen("newer"), false);
  m.undo();
  assert.deepEqual(runs, ["newer", "older"]);
});

test("⌘Z passes over a toast that is not seen, and presses its Undo once it is", () => {
  const { m } = setup();
  const runs = [];
  const undo = (what) => [{ label: "Undo", undo: true, run: () => runs.push(what) }];
  m.show({ id: "grant", foot: true, text: "GitHub granted", actions: undo("grant") });
  m.show({ id: "denial", foot: true, text: "GitHub access denied" });
  // As `Toast.tsx` says it: the newest at the ask's foot is drawn there, any under it is not.
  const seen = (t) => m.items().find((x) => x.on && x.foot) === t;
  assert.equal(m.undo(seen), false, "the denial has none, and the grant's is under it");
  assert.deepEqual([runs, m.isOpen("grant")], [[], true]);
  m.dismiss("denial", true);
  assert.equal(m.undo(seen), true);
  assert.deepEqual(runs, ["grant"]);
});

test("Clear all takes the cards it is asked to, and runs onDismiss for those alone", () => {
  const { m, up } = setup();
  const said = [];
  const mk = (id, foot) => m.show({ id, foot, text: id, onDismiss: () => said.push(id) });
  mk("line", true);
  mk("one");
  mk("two");
  m.dismissAll(true, (t) => !t.foot);
  assert.deepEqual([said, up().map((t) => t.id)], [["two", "one"], ["line"]]);
  m.dismissAll();
  assert.deepEqual([said, up().length], [["two", "one"], 0]);
});

test("a press something else took is not the toast's, but for ⌘Z in words that took the focus on their own, untouched (#61502)", () => {
  // `onKey` and `inUntouched` as Toast.tsx has them, on a stand-in page.
  const src = read("kit/Toast.tsx");
  const code = ["inUntouched", "onKey"].map((n) => {
    const fn = new RegExp(`\nfunction ${n}\\(e: KeyboardEvent\\)[\\s\\S]*?\\n}\\n`).exec(src)?.[0];
    assert.ok(fn, `${n} in Toast.tsx`);
    return fn;
  }).join("");
  const js = ts.transpileModule(code, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const make = new Function("document", "host", "live", "model", "yielding", "isTypingActive", "letterIs", `${js}\nreturn onKey;`);

  const box = { marked: true };
  const words = { closest: (sel) => (assert.equal(sel, "[data-autofocused]"), box.marked ? box : null) };
  box.contains = (el) => el === words;
  const elsewhere = { closest: () => null };
  /** Whether the toast's Undo ran, and whether Escape took it down. */
  const press = ({ target = words, active = words, marked = true, typing = false, yielding = false, prevented = true, inToasts = false, ...key }) => {
    box.marked = marked;
    const did = { undo: 0, escape: 0 };
    const model = { undo: () => (did.undo++, true), escape: () => (did.escape++, true) };
    const onKey = make({ activeElement: active }, { contains: () => inToasts }, () => [{}], model, yielding, () => typing, letterIs);
    onKey({ key: "z", code: "KeyZ", metaKey: false, ctrlKey: true, shiftKey: false, altKey: false, repeat: false, isComposing: false, defaultPrevented: prevented, target, preventDefault() {}, ...key });
    return did;
  };
  const undone = { undo: 1, escape: 0 };
  const nothing = { undo: 0, escape: 0 };

  assert.deepEqual(press({}), undone, "Ctrl+Z the untouched words' editor took");
  assert.deepEqual(press({ ctrlKey: false, metaKey: true }), undone, "⌘Z too");
  assert.deepEqual(press({ prevented: false }), undone, "and one it left");
  assert.deepEqual(press({ target: elsewhere, active: elsewhere, prevented: false }), undone, "a press no one took, elsewhere");

  assert.deepEqual(press({ target: elsewhere, active: elsewhere }), nothing, "taken by another handler, the focus elsewhere");
  assert.deepEqual(press({ target: elsewhere }), nothing, "taken elsewhere, though the words have the focus");
  assert.deepEqual(press({ active: elsewhere }), nothing, "made in the words, the focus moved on");
  assert.deepEqual(press({ target: new EventTarget(), active: elsewhere }), nothing, "taken on the window: no element");
  assert.deepEqual(press({ target: null }), nothing);
  assert.deepEqual(press({ marked: false }), nothing, "taken in words the member has touched, or whose undo changed them");
  assert.deepEqual(press({ marked: false, prevented: false, typing: true }), nothing, "typed-in words, the press not taken");

  // What held before the exception holds in it: once per press, never unseen, that one chord alone.
  assert.deepEqual(press({ repeat: true }), nothing, "a held key");
  assert.deepEqual(press({ yielding: true }), nothing, "stepped aside for a menu");
  assert.deepEqual(press({ shiftKey: true }), nothing, "redo");
  assert.deepEqual(press({ altKey: true }), nothing);
  assert.deepEqual(press({ key: "k", code: "KeyK" }), nothing, "another chord");
  assert.deepEqual(press({ key: "y", code: "KeyZ", prevented: false }), nothing, "QWERTZ's Ctrl+Y, where QWERTY has Z");
  assert.deepEqual(press({ key: "z", code: "KeyY", prevented: false }), undone, "QWERTZ's Ctrl+Z");
  assert.deepEqual(press({ key: ";", code: "KeyZ", prevented: false }), nothing, "Dvorak's Ctrl+;, where QWERTY has Z");
  assert.deepEqual(press({ key: "à", code: "KeyZ", prevented: false }), nothing, "bépo's Ctrl+à, there too");
  const esc = { key: "Escape", code: "Escape", ctrlKey: false, inToasts: true };
  assert.deepEqual(press(esc), nothing, "an Escape something took, in the untouched words too");
  assert.deepEqual(press({ ...esc, prevented: false }), { undo: 0, escape: 1 });
});

test("the last toast down lets go of every hold, so the next toast's time runs", () => {
  const { c, m } = setup();
  const a = m.show({ text: "A" });
  m.hold("hover");
  m.dismiss(a, true);
  const b = m.show({ text: "B" });
  c.tick(1800);
  assert.equal(m.isOpen(b), false);
});

test("the drawn deck: top-right, transform-origin top, unscaled heights watched, 10px peek, 8px fan, Clear all (N)", () => {
  const src = read("kit/Toast.tsx");
  assert.match(src, /const PEEK = 10;/);
  assert.match(src, /const GAP = 8;/);
  assert.match(src, /const SHRINK = 0\.048;/);
  assert.match(src, /offsetHeight/, "unscaled heights");
  assert.match(src, /new ResizeObserver\(/, "a card that grows (Details, a morph) lays the deck out again");
  assert.match(src, /const rawTy = front - h \* scale \+ n \* PEEK;/, "each card's foot 10px under the one in front");
  assert.match(src, /\{`Clear all \(\$\{cards\(\)\.length\}\)`\}/, "the corner's cards alone, never the line at an ask's foot");
  assert.match(src, /role="region"\s+aria-label="Notifications"/);
  assert.match(src, /aria-label="Dismiss"/);
  assert.match(src, /if \(e\.key === "Escape" && !e\.isComposing\) \{\s*if \(!host\?\.contains\(document\.activeElement\)\) return;/, "Escape only from inside the toasts: the page keeps its own (P2-1)");
  assert.match(src, /if \(e\.repeat \|\| yielding \|\| isTypingActive\(document, \{ includeSelect: true \}\)\) return;/, "⌘Z once per press, left to a field being typed in (P2-2) or a select (M3; both held in typing.test.mjs), never a toast stepped aside unseen (M1)");
  assert.match(src, /const undoChord = \(e\.metaKey \|\| e\.ctrlKey\) && !e\.shiftKey && !e\.altKey && letterIs\(e, "z"\);/, "the letter Z, wherever the layout has it (`letterIs`, shell/letterIs.ts: the next test)");
  assert.match(rules(".u-toast-item"), /transform-origin: top center;/);
  assert.match(rules(".u-toast-item"), /transition:\s*transform 320ms var\(--u-toast-spring\)/);
  assert.match(rules(".u-toast-stack"), /width: 356px;/);
  assert.match(rules(".u-toast-item[data-compact]"), /min-width: 224px;/);
  assert.match(rules('html[data-u-at="phone"] .u-toast-stack'), /top: max\(12px, var\(--u-safe-t\)\);[\s\S]*right: calc\(12px \+ var\(--u-safe-r\)\);[\s\S]*left: calc\(12px \+ var\(--u-safe-l\)\);/, "the phone: full width at the top, 12px past a sideways notch");
});

test("the Undo's Z is the letter typed, and the key's place only for another script's letter or a key with no character", () => {
  const z = (key, code) => letterIs({ key, code }, "z");
  assert.equal(z("z", "KeyZ"), true, "QWERTY");
  assert.equal(z("Z", "KeyZ"), true, "Caps Lock");
  assert.equal(z("z", "KeyY"), true, "QWERTZ: Z where QWERTY has Y");
  assert.equal(z("y", "KeyZ"), false, "QWERTZ: Ctrl+Y (Redo) is not Undo");
  assert.equal(z("w", "KeyZ"), false, "AZERTY: Ctrl+W is not Undo");
  assert.equal(z("z", "KeyW"), true, "AZERTY");
  assert.equal(z(";", "KeyZ"), false, "Dvorak: Ctrl+; is not Undo");
  assert.equal(z("z", "Slash"), true, "Dvorak");
  assert.equal(z("à", "KeyZ"), false, "bépo: Ctrl+à is not Undo");
  assert.equal(z("À", "KeyZ"), false, "bépo, Caps Lock");
  assert.equal(z("z", "BracketLeft"), true, "bépo");
  assert.equal(z("я", "KeyZ"), true, "Cyrillic, by the key's place");
  assert.equal(z("ζ", "KeyZ"), true, "Greek");
  assert.equal(z("ז", "KeyZ"), true, "Hebrew");
  assert.equal(z("ئ", "KeyZ"), true, "Arabic");
  assert.equal(z("ॆ", "KeyZ"), true, "Hindi, a vowel sign");
  assert.equal(z("Unidentified", "KeyZ"), true, "a key with no character");
  assert.equal(z("н", "KeyY"), false, "Cyrillic, another key");
});

test("a card behind taller than the front one never rises over the stack's top: it stands at the top, cut to the deck", () => {
  const src = read("kit/Toast.tsx");
  const lay = src.slice(src.indexOf("function layout("), src.indexOf("let queued"));
  // Behind, at rest: its foot `PEEK` under the one in front, unless that would lift it above the stack's top.
  assert.match(lay, /\} else if \(i > 0\) \{[\s\S]*?const rawTy = front - h \* scale \+ n \* PEEK;\s*if \(rawTy < 0\) capH = Math\.floor\(\(front \+ n \* PEEK\) \/ scale\);\s*ty = rawTy < 0 \? 0 : rawTy;/);
  // Cut (`data-capped`, `--u-toast-cap`) only then; the front card and a fanned-out deck are never cut (eased back to
  // whole, then let go: the next test).
  assert.match(lay, /if \(capH > 0\) capCard\(t\.key, el, h, capH\);\s*else uncapCard\(t\.key, el, h\);/);
  assert.match(lay, /let capH = 0;\s*if \(fan\) \{/, "fanned out, nothing is cut");
  // Its whole height is measured from what is in it (`.u-toast-in`, never shrunk) plus the card's border, and watched
  // there: cutting the card never changes what it measures, so the deck is never laid out twice for it.
  assert.match(src, /const h = b\.inner\.offsetHeight \+ \(b\.card\.offsetHeight - b\.card\.clientHeight\);\s*return h > 0 \? h : el\.offsetHeight;/);
  assert.match(lay, /const h = el \? naturalHeight\(t\.key, el\) : 0;/);
  assert.match(src, /sizes\?\.observe\(inner\);/);
  assert.match(src, /sizes\?\.unobserve\(inner\);/);
  assert.doesNotMatch(src, /sizes\?\.observe\(el\)/, "never the card's own box");
  const card = src.slice(src.indexOf("function Card("), src.indexOf("function ToastHost("));
  assert.match(card, /<div ref=\{card\} class="u-toast-card" data-tone=\{t\(\)\.tone\}>\s*<div ref=\{inner\} class="u-toast-in">\s*<Show when=\{!line\(\)\} fallback=\{<Line t=\{t\} \/>\}>\s*<div class="u-toast-main">/);
  assert.ok(card.indexOf('class="u-toast-foot"') > card.indexOf('class="u-toast-in"'), "the footer in it too");
  assert.match(rules(".u-toast-in"), /display: flex;\s*flex: none;\s*flex-direction: column;\s*width: 100%;/);
  assert.match(rules(".u-toast-item[data-capped] .u-toast-card"), /justify-content: flex-end;\s*max-height: var\(--u-toast-cap\);\s*overflow: hidden;/, "cut from above: its foot shows");
  assert.match(rules(".u-toast-card"), /overflow: visible;/, "the front card and a fanned-out one stay whole");
  // The deck at rest still says its front card plus the peeks, cut or not, and never less than a toast that stays.
  assert.match(src, /const restHeight = \(front: number, up: number\): number => front \+ Math\.min\(Math\.max\(0, up - 1\), DECK - 1\) \* PEEK;/);
  assert.match(lay, /const deckH = restHeight\(front, up\.length\);/);
  assert.match(lay, /const restH = Math\.max\(deckH, stayH\);/);
});

test("#32068 N3: a card behind eases to its cut from its whole height and back, never snapping; reduced motion cuts at once", () => {
  const src = read("kit/Toast.tsx");
  const fn = (name) => src.slice(src.indexOf(`function ${name}(`), src.indexOf("\n}\n", src.indexOf(`function ${name}(`)) + 3);
  const cap = fn("capCard");
  const uncap = fn("uncapCard");
  assert.match(src, /const CAP_MS = 320;/, "the deck's own move");
  // Cut from whole: held at its whole height and drawn once, then eased down to the cut. Already cut (or easing back),
  // it eases from where it stands; under reduced motion it is cut at once.
  assert.match(cap, /clearTimeout\(uncapping\.get\(key\)\);\s*uncapping\.delete\(key\);/, "a card cut again stops easing back");
  assert.match(cap, /if \(el\.dataset\.capped === undefined && !reduced\(\)\) \{\s*el\.style\.setProperty\("--u-toast-cap", `\$\{Math\.ceil\(whole\)\}px`\);\s*el\.dataset\.capped = "1";\s*\/\/[^\n]*\n\s*void boxes\.get\(key\)\?\.card\.offsetHeight;\s*\} else if \(el\.dataset\.capped !== "1"\) el\.dataset\.capped = "1";\s*el\.style\.setProperty\("--u-toast-cap", `\$\{cap\}px`\);/);
  // Whole again: eased back to its whole height (`out`), then the cut taken off once the move is done; at once under
  // reduced motion. A card gone takes its timer with it.
  assert.match(uncap, /if \(el\.dataset\.capped === undefined\) return;/);
  // Easing back already and its whole height unchanged: left to finish. Grown meanwhile (Details opened, a morph): eased
  // on to the new height with the timer armed again, so its cut is never taken off mid-move (Review 1, M2).
  assert.match(uncap, /const next = `\$\{Math\.ceil\(whole\)\}px`;\s*if \(el\.dataset\.capped === "out" && el\.style\.getPropertyValue\("--u-toast-cap"\) === next\) return;\s*el\.style\.setProperty\("--u-toast-cap", next\);\s*el\.dataset\.capped = "out";\s*clearTimeout\(uncapping\.get\(key\)\);\s*if \(reduced\(\)\) done\(\);\s*else uncapping\.set\(key, setTimeout\(done, CAP_MS\)\);/);
  assert.match(uncap, /if \(el\.dataset\.capped !== "out"\) return;\s*delete el\.dataset\.capped;\s*el\.style\.removeProperty\("--u-toast-cap"\);/, "only a card still easing back is let go");
  const card = src.slice(src.indexOf("function Card("), src.indexOf("function ToastHost("));
  assert.match(card, /onCleanup\(\(\) => \{[\s\S]*?clearTimeout\(uncapping\.get\(key\)\);\s*uncapping\.delete\(key\);/);
  // The cut eases with the deck (320ms, its spring) and never under reduced motion; what is in the card keeps its own
  // height throughout (`.u-toast-in`, `flex: none`), so what is measured and watched never moves with the cut.
  assert.match(rules(".u-toast-item[data-capped] .u-toast-card"), /transition:\s*background-color 200ms ease,\s*max-height 320ms var\(--u-toast-spring\);/);
  const reduce = css.replace(/\/\*[\s\S]*?\*\//g, "").match(/@media \(prefers-reduced-motion: reduce\) \{\s*\.u-toast-item,[\s\S]*?\n\}/)?.[0] ?? "";
  assert.match(reduce, /\.u-toast-item\[data-capped\] \.u-toast-card \{\s*transition: background-color 200ms ease;\s*\}/, "no eased cut under reduced motion");
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /\.u-toast-in\s*\{[^}]*transition/, "the measured box never eases");
});

test("owner's amendment: small buttons on every screen, a finger's 44px invisible around each", () => {
  assert.match(rules(".u-toast-a"), /height: 28px;\s*padding: 0 11px;/);
  assert.match(rules(".u-toast-a"), /font: 600 12px\/16px var\(--u-sans\);/);
  assert.match(rules(".u-toast-x"), /width: 24px;\s*height: 24px;/);
  // No rule anywhere grows a toast button's own box for a finger.
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const [, sel, body] of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/\.u-toast-(a|x|det-toggle)\b(?!::)/.test(sel) || /::after/.test(sel)) continue;
    assert.ok(!/(min-)?height: (40|44)px|var\(--u-tap\)/.test(body), `inflated: ${sel.trim()}`);
  }
  const hit = rules(".u-toast-x::after");
  assert.match(hit, /min-width: 44px;\s*min-height: 44px;/);
  assert.match(hit, /transform: translate\(-50%, -50%\);/);
  assert.match(css, /html\[data-u-at="phone"\] :is\(\.u-toast-a, \.u-toast-x, \.u-toast-det-toggle, \.u-toast-details-copy\)::after \{[^}]*min-width: 44px;/);
  assert.match(rules(".u-toast-card"), /overflow: visible;/, "nothing cuts a finger's area");
  assert.match(rules(".u-toast-foot"), /gap: 12px;/, "a finger's areas never overlap");
});

test("owner's amendment: Details above the footer, full width, one recessed panel; the footer's toggle quiet at the right", () => {
  const src = read("kit/Toast.tsx");
  const card = src.slice(src.indexOf("function Card("));
  assert.ok(card.indexOf('class="u-toast-main"') < card.indexOf('class="u-toast-details"'), "message first");
  assert.ok(card.indexOf('class="u-toast-details"') < card.indexOf('class="u-toast-foot"'), "Details above the actions");
  assert.match(src, /\{t\(\)\.open \? "Hide details" : "Details"\}/);
  assert.match(src, /<Ic i="i-down" class="u-toast-chev" \/>/, "Details ⌄, and turned, Hide details ⌃");
  assert.match(src, /class="u-toast-details-clip" inert=\{!t\(\)\.open\} aria-hidden=\{t\(\)\.open \? undefined : "true"\}/, "closed: its Copy is not focusable, pressable or heard");
  assert.match(rules(".u-toast-details-box"), /margin: 0 12px 10px;\s*padding: 10px 12px;\s*border: 0;\s*border-radius: var\(--u-r-panel\);\s*background: var\(--u-step\);/, "a tone step, no edge");
  assert.match(rules(".u-toast-details-copy"), /border: 0;\s*border-radius: var\(--u-r-pill\);\s*background: var\(--u-toast-btn\);/, "Copy is a pill");
  assert.ok(!/48px/.test(rules(".u-toast-details-box") + rules(".u-toast-details-summary")), "no 48px indent");
  assert.match(rules(".u-toast-details-summary + .u-toast-details-code-wrap"), /border-top: 1px solid var\(--u-rule\);/);
  assert.match(rules(".u-toast-details-code"), /background: transparent;/, "no box in a box");
  assert.match(rules(".u-toast-details-code"), /max-height: 120px;/);
  assert.match(rules(".u-toast-foot"), /padding: 8px 12px;\s*border-top: 1px solid var\(--u-rule\);/);
  const toggle = rules(".u-toast-det-toggle");
  assert.match(toggle, /margin-left: auto;/);
  assert.match(toggle, /background: transparent;/);
  assert.match(toggle, /height: 26px;/);
  assert.match(toggle, /border-radius: var\(--u-r-pill\);/);
});

test("a held card is whole: opaque, over every other card, a deeper shadow; the phone's come from the top edge and go back over it", () => {
  assert.match(rules(".u-toast-item[data-dragging]"), /z-index: 60;\s*transition: none;\s*cursor: grabbing;/);
  assert.match(rules(".u-toast-item[data-dragging] .u-toast-card"), /box-shadow: var\(--u-toast-shadow-held\);/);
  // The line at an ask's foot is the one that fades as it goes (`low`, driven in toast-swipe.test.mjs): never a card.
  const fades = read("kit/toastSwipe.ts").split("\n").filter((l) => l.includes('setProperty("--u-toast-o"'));
  assert.deepEqual(fades.filter((l) => !/^\s*if \(out > 0\) /.test(l)), [], "a drag never fades it");
  // `rules` reads a selector list by its commas, so this one (with `:is(...)`) is read from the sheet itself.
  assert.match(css, /\.u-toast-stack\[data-expanded="0"\] \.u-toast-item:not\(\[data-index="0"\]\):not\(\[data-leaving\]\):not\(\[data-dragging\]\) :is\(\.u-toast-main, \.u-toast-details, \.u-toast-foot\) \{\s*opacity: 0;\s*\}/, "at rest a card behind is blank: a lifted front card never shows half its words");
  assert.match(rules('html[data-u-at="phone"] .u-toast-item[data-entering]'), /transform: translate3d\(0, calc\(var\(--u-toast-y, 0px\) - 32px\), 0\) scale\(0\.98\);/);
  assert.match(rules('html[data-u-at="phone"] .u-toast-item[data-leaving]'), /var\(--u-toast-exit-x, 0px\), calc\(var\(--u-toast-y, 0px\) \+ var\(--u-toast-exit-y, -48px\)\)/);
});

test("owner's cut: no timer drawn on any card, no bottom stripe; one uniform 1px edge all round", () => {
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const toastRules = [...plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => /\.u-toast/.test(m[1]));
  assert.ok(toastRules.length > 20);
  for (const [, sel, body] of toastRules) {
    assert.ok(!/hairline|countdown|[-_]ring\b|timer/.test(sel), `no timer part: ${sel.trim()}`);
    // One edge all round: the only one-sided lines are the hairlines inside the card (over the footer, over a trace).
    assert.ok(!/border-(bottom|left|right)\s*:/.test(body), `no edge of one side: ${sel.trim()}`);
    assert.ok(!/border-top\s*:/.test(body) || /^(\.u-toast-foot|\.u-toast-details-summary \+ \.u-toast-details-code-wrap)$/.test(sel.trim()), `no top edge: ${sel.trim()}`);
    assert.ok(!/(^|[^-])bottom\s*:/.test(body), `nothing pinned to a foot: ${sel.trim()}`);
  }
  assert.match(rules(".u-toast-card"), /border: 1px solid var\(--u-toast-edge\);/);
  assert.ok(!/@keyframes [a-z-]*(drain|countdown)/.test(plain));
  const src = read("kit/Toast.tsx");
  assert.ok(!/hairline|countdown|--tr-dur|tr-ring|u-toast-ring|u-toast-timer/i.test(src.replace(/\/\/.*$/gm, "")), "the view draws no timer");
});

test("zero orange and zero glass in the toasts", () => {
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const [, sel, body] of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/u-toast/.test(sel)) continue;
    assert.ok(!/#ff4019|backdrop-filter|blur\(/i.test(body), sel.trim());
  }
});

test("P2-4a: re-shown without Details, a toast's drawer is closed and the stack lets go", () => {
  const { c, m } = setup();
  m.show({ id: "x", text: "Failed", details: { summary: "why" }, duration: 1000 });
  m.toggleDetails("x");
  assert.equal(m.paused(), true);
  m.show({ id: "x", text: "Retried", duration: 1000 });
  assert.equal(m.items()[0].open, false);
  assert.equal(m.paused(), false, "nothing open, nothing held");
  c.tick(1000);
  assert.equal(m.isOpen("x"), false);
  // Re-shown with Details again, the drawer stays as the member left it.
  m.show({ id: "y", text: "A", details: { code: "1" } });
  m.toggleDetails("y");
  m.show({ id: "y", text: "B", details: { code: "2" } });
  assert.equal(m.items()[0].open, true);
});

test("M2: update with a new `action` replaces the last `actions` (and the other way round)", () => {
  const { m } = setup();
  m.show({ id: "a", text: "Saved", actions: [{ label: "Undo", run() {} }, { label: "View", run() {} }] });
  m.update("a", { action: { label: "Open", run() {} } });
  assert.deepEqual(m.items()[0].actions.map((x) => x.label), ["Open"]);
  m.update("a", { actions: [{ label: "Retry", run() {} }] });
  assert.deepEqual(m.items()[0].actions.map((x) => x.label), ["Retry"]);
});

test("a menu over the deck: boxes meet only where they share some of the screen", () => {
  const card = { left: 1068, top: 112, right: 1424, bottom: 190 };
  const rows = { left: 1010, top: 96, right: 1250, bottom: 330 };
  assert.equal(T.boxesMeet([card], [rows]), true, "Version history's rows under an Update ready card");
  assert.equal(T.boxesMeet([card], [{ left: 600, top: 96, right: 900, bottom: 330 }]), false, "a menu clear of the deck");
  assert.equal(T.boxesMeet([card], [{ left: 1068, top: 190, right: 1200, bottom: 260 }]), false, "only touching at an edge");
  assert.equal(T.boxesMeet([card], [{ left: 1100, top: 120, right: 1100, bottom: 120 }]), false, "a menu not placed yet");
  assert.equal(T.boxesMeet([], [rows]), false, "no card drawn");
  assert.equal(T.boxesMeet([{ left: 0, top: 0, right: 0, bottom: 0 }, card], [rows]), true, "any card of the deck");
});

test("the deck keeps 10px from a menu: as far as its strip under the cards still holds the pointer, never less", () => {
  const card = { left: 1068, top: 112, right: 1424, bottom: 190 };
  const below = (gap) => ({ left: 1068, top: 190 + gap, right: 1200, bottom: 400 });
  const beside = (gap) => ({ left: 800, top: 112, right: 1068 - gap, bottom: 400 });
  for (const at of [below, beside]) {
    assert.equal(T.boxesMeet([card], [at(9)], 10), true, "nearer than the room it keeps");
    assert.equal(T.boxesMeet([card], [at(10)], 10), false, "exactly that far");
  }
  assert.equal(T.boxesMeet([card], [{ left: 1068, top: 195, right: 1068, bottom: 195 }], 10), false, "a menu not placed yet still meets nothing");
  const src = read("kit/Toast.tsx");
  const clear = Number(/const CLEAR = (\d+);/.exec(src)?.[1]);
  const peek = Number(/const PEEK = (\d+);/.exec(src)?.[1]);
  assert.match(src, /boxesMeet\(cards, \[\.\.\.menus\.values\(\)\]\.map\(\(m\) => m\.getBoundingClientRect\(\)\), CLEAR\)/);
  /** How far the strip under a card reaches, by the head of its rule. */
  const strip = (head) => Number(/height: (\d+)px;/.exec(css.slice(css.indexOf(head), css.indexOf("}", css.indexOf(head))))?.[1]);
  const rest = strip('.u-toast-stack[data-expanded="0"][data-many="1"] .u-toast-item[data-index="0"]::after {');
  const fanned = strip('.u-toast-stack[data-expanded="1"] .u-toast-item:not([data-leaving], [data-tucked])::after {');
  // Two cards at rest: one peek is drawn over the strip. Fanned out, all of it is past the last card's foot.
  assert.ok(rest > 0 && rest - peek <= clear, `at rest: ${rest - peek}px past the foot`);
  assert.ok(fanned > 0 && fanned <= clear, `fanned out: ${fanned}px past the foot`);
});

test("given back by a menu, a toast is read again: for as long as words alone stay, never past its own time", () => {
  const { c, m } = setup();
  const a = m.show({ text: "Link copied" });
  const b = m.show({ text: "Dismissed", action: { label: "Undo", run() {} } });
  const short = m.show({ text: "Saved", duration: 900 });
  const stays = m.show({ text: "Update ready", duration: 0 });
  c.tick(800);
  m.hold("yield");
  c.tick(60_000);
  m.release("yield");
  c.tick(899);
  assert.ok(m.isOpen(short), "100ms were left: back for its own 900");
  c.tick(1);
  assert.equal(m.isOpen(short), false, "and no longer than that");
  c.tick(899);
  assert.ok(m.isOpen(a), "1000ms were left: back for 1800");
  c.tick(1);
  assert.equal(m.isOpen(a), false);
  assert.ok(m.isOpen(b), "one with more than that left keeps what it had");
  c.tick(6200 - 1800);
  assert.equal(m.isOpen(b), false);
  assert.ok(m.isOpen(stays), "one that stays, stays");
  // The pointer leaving gives nothing back: only a menu hid it.
  const d = m.show({ text: "Hovered" });
  c.tick(1700);
  m.hold("hover");
  c.tick(5000);
  m.release("hover");
  c.tick(T.MIN_LEFT_MS);
  assert.equal(m.isOpen(d), false, "hover keeps the time that was left, no more");
});

test("a menu over the deck holds every toast's time while it is stepped aside", () => {
  const { c, m } = setup();
  const a = m.show({ text: "Saved", duration: 3000 });
  m.hold("yield");
  c.tick(60_000);
  assert.ok(m.isOpen(a), "held while the deck is stepped aside");
  m.release("yield");
  c.tick(60_000);
  assert.equal(m.isOpen(a), false, "let go, its time runs out");
});

test("M2: a toast raised as the last one goes, the deck stepped aside: held again as it is measured, never run out unseen", () => {
  const { c, m } = setup();
  const a = m.show({ text: "Saved", duration: 3000 });
  m.hold("yield");
  // The last one down lets go of every hold, its "yield" with them; the next toast comes in the same frame.
  m.dismiss(a, true);
  const b = m.show({ text: "Update ready", duration: 3000 });
  // The deck measured still stepped aside (`setYielding(true)` while already yielding): held again, idempotently.
  m.hold("yield");
  m.hold("yield");
  c.tick(60_000);
  assert.ok(m.isOpen(b), "held behind the menu");
  m.release("yield");
  c.tick(60_000);
  assert.equal(m.isOpen(b), false, "one release lets go: holds are a set, never counted");
});

test("stepped aside: unseen, never pressed (its cards and Clear all), and eased back; reduced motion moves at once", () => {
  // What steps aside and why is pressed in a page (kit-toast-yield-browser.test.mjs): a modal dialog or sheet holding a
  // list keeps the deck, a popover menu or list and a drawn menu (the context menu) step it aside, ⌘Z is not its Undo.
  const y = rules('.u-toast-stack[data-yield="1"]');
  assert.match(y, /opacity: 0;/);
  assert.match(y, /visibility: hidden;/);
  assert.match(rules('.u-toast-stack[data-yield="1"] .u-toast-item'), /pointer-events: none;/);
  assert.match(rules('.u-toast-stack[data-yield="1"] .u-toast-clear'), /pointer-events: none;/, "M5: Clear all takes no press while stepped aside");
  // It leaves at once and arrives calmly, on the app's own two curves; opacity alone, so where its cards stand never moves.
  assert.match(y, /opacity var\(--u-fast\) var\(--u-ease-out\),\s*visibility 0s linear var\(--u-fast\);/, "leaving");
  assert.match(rules(".u-toast-stack"), /opacity var\(--u-move\) var\(--u-ease\) var\(--u-toast-wait\),\s*visibility 0s linear var\(--u-toast-wait\);/, "given back");
  assert.match(rules(".u-toast-stack"), /transition:\s*opacity 0s linear var\(--u-toast-wait\),\s*visibility 0s linear var\(--u-toast-wait\);/, "reduced motion: no fade, the same wait");
  assert.doesNotMatch(y, /transform|scale|translate/);
  // Coming back, it takes no press until it is seen: its wait and its fade, and no less.
  for (const part of [".u-toast-item", ".u-toast-clear"]) assert.match(rules(`.u-toast-stack[data-back="1"] ${part}`), /pointer-events: none;/);
  const ms = (name) => Number(new RegExp(`${name}: (\\d+)ms;`).exec(css)?.[1]);
  assert.ok(Number(/const BACK_MS = (\d+);/.exec(read("kit/Toast.tsx"))?.[1]) >= ms("--u-toast-wait") + ms("--u-move"), "BACK_MS covers the wait and the fade");
});

test("P1-3: the host is a persistent layer, never inert under a ui-sdk modal, and one hidden polite region speaks", () => {
  const src = read("kit/Toast.tsx");
  assert.match(src, /import \{ bindPersistentLayer \} from "@ui-sdk\/core";/);
  assert.match(src, /document\.body\.append\(host\);[\s\S]{0,200}bindPersistentLayer\(host\);/);
  assert.match(src, /<div class="u-sr" role="status" aria-live="polite" aria-atomic="true">\s*\{said\(\)\}/);
  assert.match(src, /if \(!o\.silent && o\.text !== before\) announce\(o\.heard \?\? o\.text\);/, "said when its words change, never for a silent toast");
  const card = src.slice(src.indexOf("function Card("), src.indexOf("function ToastHost("));
  assert.doesNotMatch(card, /role=|aria-live=/, "a card is no live region of its own: said once, by the region");
});

test("P1-4: while a toast that stays is up, the stack drops below the page's bar; words that go keep the corner", () => {
  const src = read("kit/Toast.tsx");
  assert.match(src, /if \(up\.some\(\(t\) => t\.duration === 0\)\) stack\.dataset\.persistent = "1";\s*else delete stack\.dataset\.persistent;/);
  // Below the bar, and below the offline bar's measured foot when it is up (#20476 Note 1, shell/InitialSync.tsx).
  assert.match(rules('.u-toast-stack[data-persistent="1"]'), /top: max\(\s*calc\(max\(14px, var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 14px\),\s*calc\(var\(--u-sy-off-foot, 0px\) \+ 14px\),\s*calc\(var\(--u-dlv-tools-foot, 0px\) \+ 14px\)\s*\);/);
  assert.match(rules('html[data-u-at="phone"] .u-toast-stack[data-persistent="1"]'), /top: max\(calc\(max\(12px, var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 8px\), calc\(var\(--u-sy-off-foot, 0px\) \+ 8px\)\);/);
  assert.match(rules(".u-toast-stack"), /top: calc\(14px \+ var\(--u-safe-t\)\);\s*right: calc\(16px \+ var\(--u-safe-r\)\);/, "the corner otherwise");
});

test("P2-4b/c, M1, M4: holds follow the drag and the focus; the morph pulse never sticks; cards behind are not reached", () => {
  const src = read("kit/Toast.tsx");
  // The card's own lost capture alone ends a drag (a child's bubbles up: Step 3 QA P2), in the swipe's own module.
  assert.match(read("kit/toastSwipe.ts"), /el\.addEventListener\("lostpointercapture", \(e\) => \{\s*if \(\(e\.target as unknown\) === el && mine\(e\)\) drop\(\);/);
  assert.match(src, /return wireSwipe\(el as unknown as SwipeEl, \{/);
  assert.match(src, /onCleanup\(\(\) => \{\s*stopDrag\(\);/, "a card gone mid-drag lets go of its hold");
  assert.match(src, /function syncFocus\(\): void \{\s*if \(!focused\(\) \|\| host\?\.contains\(document\.activeElement\)\) return;/);
  assert.match(src, /requestAnimationFrame\(syncFocus\)/);
  assert.match(src, /clearTimeout\(morphTimer\);\s*el\.dataset\.morph = "1";\s*morphTimer = setTimeout/);
  assert.match(src, /const behind = \(!fan && i > 0\) \|\| !shown;\s*el\.toggleAttribute\("inert", behind\);/);
});

test("P1-2: the toasts keep to the palette's roles: no colour of their own, no window width query", () => {
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const [, sel, body] of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/u-toast/.test(sel)) continue;
    assert.doesNotMatch(body, /#[0-9a-f]{3,8}\b|rgba?\(/i, sel.trim());
  }
  assert.match(rules(".u-toasts"), /--u-toast-bg: color-mix\(in srgb, var\(--u-panel\) 60%, var\(--u-float\) 40%\);/);
  assert.match(rules('html[data-ground="paper"] .u-toasts'), /--u-toast-bg: var\(--u-ground\);/);
  assert.match(rules(".u-toasts"), /--u-toast-ok: var\(--u-text\);/);
  assert.doesNotMatch(css, /@media[^{]*\b(max|min)-width/);
});

test("the sprite's icons are drawn in lines on a toast, as `.u-ic` draws them", () => {
  const ic = rules(".u-toast-ic");
  assert.match(ic, /fill: none;/);
  assert.match(ic, /stroke: currentColor;/);
});

test("the deck at rest: the cards behind are opaque and step in tone, on a dark ground and a light one, from the palette's roles alone", () => {
  const src = read("kit/Toast.tsx");
  assert.match(src, /shown = i < DECK;\s*\/\/[^\n]*\n\s*opacity = shown \? 1 : 0;/);
  assert.match(rules(".u-toasts"), /--u-toast-bg-1: var\(--u-panel\);/);
  assert.match(rules(".u-toasts"), /--u-toast-bg-2: color-mix\(in srgb, var\(--u-ground\) 45%, var\(--u-panel\) 55%\);/);
  const paper = rules('html[data-ground="paper"] .u-toasts');
  assert.match(paper, /--u-toast-bg-1: color-mix\(in srgb, var\(--u-ground\) 50%, var\(--u-panel\) 50%\);/);
  assert.match(paper, /--u-toast-bg-2: var\(--u-panel\);/);
  assert.match(paper, /--u-toast-edge: color-mix\(in srgb, var\(--u-text\) 16%, transparent\);/);
  assert.match(rules('.u-toast-stack[data-expanded="0"] .u-toast-item[data-index="1"] .u-toast-card'), /background: var\(--u-toast-bg-1\);/);
  assert.match(rules('.u-toast-stack[data-expanded="0"] .u-toast-item[data-index="2"] .u-toast-card'), /background: var\(--u-toast-bg-2\);/);
});

test("Review 2 P1-A: the Details chevron is drawn in lines, as every sprite icon on a toast", () => {
  const chev = rules(".u-toast-chev");
  assert.match(chev, /fill: none;/);
  assert.match(chev, /stroke: currentColor;/);
  assert.match(chev, /stroke-width: var\(--ic-w-s, 2\.25\);/);
  assert.match(chev, /width: 13px;\s*height: 13px;/);
  assert.match(rules(".u-toast-item[data-open] .u-toast-chev"), /transform: rotate\(180deg\);/);
});

test("Review 2 P2-A: cards past the five fanned out are inert too; the peeking strips at rest are held by the front card", () => {
  const src = read("kit/Toast.tsx");
  assert.match(src, /const behind = \(!fan && i > 0\) \|\| !shown;\s*el\.toggleAttribute\("inert", behind\);\s*if \(behind\) el\.setAttribute\("aria-hidden", "true"\);/);
  const bridge = rules('.u-toast-stack[data-expanded="0"][data-many="1"] .u-toast-item[data-index="0"]::after');
  assert.match(bridge, /content: "";/);
  assert.match(bridge, /top: 100%;/);
  assert.match(bridge, /height: 20px;/);
});

test("Review 2 N1: openDetails with no Details never opens a drawer that would hold the stack", () => {
  const { c, m } = setup();
  m.show({ id: "n1", text: "Saved", openDetails: true, duration: 1000 });
  assert.equal(m.items()[0].open, false);
  assert.equal(m.paused(), false);
  m.show({ id: "n1", text: "Saved again", openDetails: true, duration: 1000 });
  assert.equal(m.items()[0].open, false, "nor when it changes in place");
  c.tick(1000);
  assert.equal(m.isOpen("n1"), false);
  m.show({ id: "n1b", text: "Failed", details: { summary: "why" }, openDetails: true });
  assert.equal(m.items()[0].open, true, "with Details, it opens as asked");
});

test("Review 2 N2, N5: the Assistant keeps ⌘Z while its Undo is sent; a drag whose capture is lost goes back in place", () => {
  const parts = read("assistant/parts.tsx");
  assert.match(parts, /kitUpdateToast\(ASSISTANT_TOAST, \{ actions: \[undoAction\(entry\)\], undoShortcut: true, duration: 10_000 \}\);/);
  const src = read("kit/toastSwipe.ts");
  const drop = src.slice(src.indexOf("const drop = () => {"), src.indexOf('el.addEventListener("lostpointercapture", (e) => {'));
  assert.ok(drop.length > 40, "the drop is found");
  assert.match(drop, /--u-toast-dx", "0px"/);
  assert.match(drop, /--u-toast-dy", "0px"/);
  assert.match(drop, /layout\(\);/);
});

test("a toast that stays says so on the page's root, its deck's height at rest; the wizard's column starts under it", () => {
  const src = read("kit/Toast.tsx");
  // From its doc comment to the cap's constants after it.
  const sync = src.slice(src.lastIndexOf("/**", src.indexOf("function syncToastRoot(")), src.indexOf("const CAP_MS"));
  assert.match(sync, /if \(typeof document === "undefined"\) return;/);
  // Set, each write only when it changes (layout() runs on every hover, resize frame and drag end: Review 1, M6); and
  // cleared, only what is there. Two marks, one height: a toast that stays, and on the phone one with an action (#24074).
  assert.match(sync, /if \(persistent\) \{\s*if \(root\.dataset\.uToastPersistent !== "1"\) root\.dataset\.uToastPersistent = "1";\s*\} else if \(root\.dataset\.uToastPersistent !== undefined\) delete root\.dataset\.uToastPersistent;/);
  assert.match(sync, /if \(phoneAct\) \{\s*if \(root\.dataset\.uToastPhoneAct !== "1"\) root\.dataset\.uToastPhoneAct = "1";\s*\} else if \(root\.dataset\.uToastPhoneAct !== undefined\) delete root\.dataset\.uToastPhoneAct;/);
  assert.match(sync, /if \(persistent \|\| phoneAct\) \{\s*const next = `\$\{Math\.ceil\(height \?\? 52\)\}px`;\s*if \(root\.style\.getPropertyValue\("--u-toast-persistent-h"\) !== next\) root\.style\.setProperty\("--u-toast-persistent-h", next\);\s*\} else if \(root\.style\.getPropertyValue\("--u-toast-persistent-h"\) !== ""\) root\.style\.removeProperty\("--u-toast-persistent-h"\);/);
  // The doc says what the height is now: the deck at rest, never under the tallest that stays (#32068 M1).
  assert.match(sync, /the front card plus 10px for each one peeking behind it, never less than the tallest\s*\n\s*\* toast that stays among the cards drawn\./);
  // The deck at rest (front card plus up to two 10px peeks), never fanned out: a pointer over it never moves the page.
  const lay = src.slice(src.indexOf("function layout("), src.indexOf("let queued"));
  assert.match(lay, /const persistent = stack\.dataset\.persistent === "1";[\s\S]*?const deckH = restHeight\(front, up\.length\);/);
  // Never under the tallest toast that stays among the cards drawn: a short one raised in front of it (and cutting it)
  // moves no page (N1); one tucked past the deck holds no room (#32068 M2).
  assert.match(lay, /const stayH = up\.reduce\(\(m, t, i\) => \(i < DECK && t\.duration === 0 \? Math\.max\(m, heights\.get\(t\.key\) \?\? 0\) : m\), 0\);\s*const restH = Math\.max\(deckH, stayH\);\s*syncToastRoot\(persistent, phoneAct, restH\);/);
  assert.doesNotMatch(lay, /syncToastRoot\([^)]*\by\b/, "never the fanned-out height");
  // The host gone leaves nothing on <html>, and no relayout queued after it finds the stack to mark it again (M1).
  const hostFn = src.slice(src.indexOf("function ToastHost("), src.indexOf("export function mountToasts("));
  assert.match(hostFn, /onCleanup\(\(\) => \{\s*leaveFoot\(\);\s*stack = null;\s*syncToastRoot\(false, false\);\s*\}\);/);

  const setup = read("assistant/setup/setup.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const ruleOf = (text, sel) => [...text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => m[1].split(",").map((s) => s.trim()).includes(sel)).map((m) => m[2]).join("\n");
  const DESK = 'html[data-u-toast-persistent="1"] .uw-page > .u-body > .u-col';
  const PHONE = 'html[data-u-at="phone"][data-u-toast-persistent="1"] .uw-page > .u-body > .u-col';
  assert.match(ruleOf(setup, ".uw-page > .u-body > .u-col"), /transition: padding-top var\(--u-move\) var\(--u-ease\);/);
  // The pane decides, never the window (Review 2, P1-1): the page's body is a named container, and the desktop's room
  // is given only in a pane narrower than 1528px, where the centred 760px column can meet the 356px toast.
  assert.match(ruleOf(setup, ".uw-page > .u-body"), /container: uwb \/ inline-size;/);
  assert.doesNotMatch(setup, /@media[^{]*(?:max|min)-width/, "no window width query");
  const pane = setup.match(/@container uwb \(max-width: 1527\.98px\) \{((?:[^{}]*\{[^{}]*\})*)\s*\}/);
  assert.ok(pane, "the desktop clearance sits in @container uwb (max-width: 1527.98px)");
  assert.match(ruleOf(pane[1], DESK), /padding-top: calc\(max\(0px, 14px - var\(--u-safe-t\)\) \+ 14px \+ var\(--u-toast-persistent-h, 52px\) \+ 12px\);/);
  const outside = setup.replace(pane[0], "");
  assert.equal(ruleOf(outside, DESK), "", "no desktop clearance outside @container uwb");
  // The phone's bar holds the safe area already: only the toast's own gap below the bar is added, never the notch twice.
  assert.match(ruleOf(outside, PHONE), /padding-top: calc\(max\(0px, 12px - var\(--u-safe-t\)\) \+ 8px \+ var\(--u-toast-persistent-h, 52px\) \+ 12px\);/, "the phone's rule, outside @container uwb");
  // A toast with an action, on the phone, below the bar there too: the same rule clears it (#24074); never the desktop's.
  const PHONE_ACT = 'html[data-u-at="phone"][data-u-toast-phone-act="1"] .uw-page > .u-body > .u-col';
  assert.equal(ruleOf(outside, PHONE_ACT), ruleOf(outside, PHONE), "one rule for both on the phone");
  assert.doesNotMatch(pane[1], /u-toast-phone-act/, "the desktop's clearance never reads the phone's mark");
  // In-thread Find on the phone sits under either, as it sits under one that stays.
  const find = read("thread/search/search.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(find, /html\[data-u-at="phone"\]:is\(\[data-u-toast-persistent="1"\],\[data-u-toast-phone-act="1"\]\)\{--tf-top:calc\(20px \+ var\(--u-toast-persistent-h,52px\)\)\}/);
  assert.match(find, /html\[data-u-toast-persistent="1"\]\{--tf-top:calc\(40px \+ var\(--u-toast-persistent-h,52px\)\)\}/, "the desktop's, a toast that stays alone");
  // Never in unified.css: the pages under the deck move (the wizard's column, an open ask), and the stack keeps the
  // place the owner locked.
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /u-toast-persistent/, "unified.css never reads it");
});

test("an open ask under a toast that stays: the ask starts clear of the deck, the pane decides, the deck keeps its place", () => {
  const view = read("asks/ask-view.css").replace(/\/\*[\s\S]*?\*\//g, "");
  // A selector list split on its top-level commas only, never those inside `:is(…)`, an attribute or a string.
  const ruleOf = (text, sel) => [...text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => splitList(m[1]).includes(sel)).map((m) => m[2]).join("\n");
  // The ask, and its loading and not-found lines in its place (N2).
  const A = ".bd .main.akv[data-ask]>:is(.akv-a,.akv-ld,.akv-nf)";
  const DESK = `html[data-u-toast-persistent="1"] ${A}`;
  const PHONE = `html[data-u-at="phone"][data-u-toast-persistent="1"] ${A}`;
  assert.match(ruleOf(view, A), /transition:padding-top var\(--u-move\) var\(--u-ease\)/);
  assert.match(view, /@media \(prefers-reduced-motion:reduce\)\{\.bd \.main\.akv\[data-ask\]>:is\(\.akv-a,\.akv-ld,\.akv-nf\)\{transition:none\}\}/);
  assert.doesNotMatch(view, /\]>\.akv-a\{(?:transition|padding-top)/, "never the article alone");
  // The pane decides, never the window: no window width query holds the clearance (the sheet pin's own query aside), it
  // is given in `akv-pane` alone.
  for (const [q] of view.matchAll(/@media[^{]*(?:max|min)-width[^{]*\{(?:[^{}]*\{[^{}]*\})*\s*\}/g)) assert.doesNotMatch(q, /u-toast-persistent|akv-lead|\.akv-a\b/, `no window width query: ${q}`);
  assert.match(view, /\.bd \.main\.akv\{container:akv-pane\/inline-size\}/);
  // `akv-pane` measures the whole pane (the rows centre the 752px column and keep its 16px sides, never the pane's
  // padding): at 1520px the column clears the 356px toast's side by 12px.
  assert.match(ruleOf(view, ".bd .app.r27:not(.phn)>.main.akv:is([data-ask],[data-notice])"), /padding-inline:0/);
  assert.match(view, /\.bd \.app\.r27:not\(\.phn\)>\.main\.akv:is\(\[data-ask\],\[data-notice\]\)>:is\(\.akv-nav,\.sy-off,\.akv-ld,\.akv-nf\),[^{}]*>\.akv-a>:not\(:is\(\.akb,\.akn-foot\)\)\{box-sizing:border-box;width:calc\(100% - 32px\);max-width:752px;margin-inline:auto\}/);
  const pane = view.match(/@container akv-pane \(max-width:1519\.98px\)\{((?:[^{}]*\{[^{}]*\})*)\s*\}/);
  assert.ok(pane, "the desktop's clearance sits in @container akv-pane (max-width:1519.98px)");
  assert.match(ruleOf(pane[1], DESK), /padding-top:calc\(max\(0px, 14px - var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 14px \+ var\(--u-toast-persistent-h, 52px\) \+ 12px - var\(--akv-lead\)\)/);
  const outside = view.replace(pane[0], "");
  assert.equal(ruleOf(outside, DESK), "", "no desktop clearance outside @container akv-pane");
  // The phone: under its bar, 8px, as the stack stands there; outside the container, and the stronger rule.
  assert.match(ruleOf(outside, PHONE), /padding-top:calc\(max\(0px, 12px - var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 8px \+ var\(--u-toast-persistent-h, 52px\) \+ 12px - var\(--akv-lead\)\)/);
  // What stands over the ask: the pane's 12px, Back's row (32px, a finger's 44px) and 16px; the phone's head row and 16px.
  assert.match(ruleOf(view, ".bd .main.akv[data-ask]"), /--akv-lead:calc\(12px \+ 32px \+ 16px\)/);
  assert.match(view, /@media \(any-hover:none\),\(pointer:coarse\)\{\.bd \.main\.akv\[data-ask\]\{--akv-lead:calc\(12px \+ 44px \+ 16px\)\}\}/);
  assert.match(ruleOf(view, 'html[data-u-at="phone"] .bd .main.akv[data-ask]'), /--akv-lead:calc\(50px \+ 16px\)/);
  assert.match(view, /html\[data-u-at="phone"\] \.bd \.main\.akv\[data-ask\]>\.pgh\[data-trail=stacked\]~:is\(\.akv-a,\.akv-ld,\.akv-nf\)\{--akv-lead:calc\(78px \+ 16px\)\}/, "a phone's bar with a trail over its title: its own height");
  // No nav row over the ask on a desktop or an iPad (its own Back gone beside the sidebar's, #40091 P2-3): the pane's 12px.
  assert.match(view, /\.bd \.app\.r27:not\(\.phn,\.popout\)>\.main\.akv\[data-ask\]:not\(:has\([^)]*\.akv-end\),[^)]*\)\)\{--akv-lead:12px\}/);
  // The deck that stays keeps its place under the bar, with a dismissal's toast in front of it too: unified.css never
  // moves it for what is open under it.
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(plain, /\.u-toast-stack\[data-persistent="1"\]:has\(/, "no persistent deck stepping under the head row");
  assert.doesNotMatch(plain, /u-toast-persistent/, "unified.css never reads it");
  assert.match(rules('.u-toast-stack[data-persistent="1"]'), /top: max\(\s*calc\(max\(14px, var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 14px\),\s*calc\(var\(--u-sy-off-foot, 0px\) \+ 14px\),\s*calc\(var\(--u-dlv-tools-foot, 0px\) \+ 14px\)\s*\);/);
  // An Undo's toast on the phone never moves the ask under it (#24074).
  assert.doesNotMatch(read("asks/ask-view.css").replace(/\/\*[\s\S]*?\*\//g, ""), /u-toast-phone-act/, "ask-view.css reads a toast that stays alone");
});

test("a toast that goes stays top right on every page, an open ask's too: nothing drops it under the ask's head row", () => {
  // The owner's report (23 Dec 2026): on an iPad on its side, "Chose “Approve and merge”" stood over the ask's words.
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  // The corner: 14px from the top, from the foot of an iPad's status bar, as it is 16px in from the right.
  assert.match(rules(".u-toast-stack"), /position: fixed;\s*top: calc\(14px \+ var\(--u-safe-t\)\);\s*right: calc\(16px \+ var\(--u-safe-r\)\);/);
  // The phone: its top, or under its bar with an action, so Back and the stepper stay pressable.
  assert.match(rules('html[data-u-at="phone"] .u-toast-stack'), /top: max\(12px, var\(--u-safe-t\)\);/);
  assert.match(rules('html[data-u-at="phone"] .u-toast-stack[data-act="1"]'), /top: max\(calc\(max\(12px, var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 8px\), calc\(var\(--u-sy-off-foot, 0px\) \+ 8px\)\);/);
  // While a View is customized they stand over the View: under its bar, beside the panel, so neither its name and `×` nor
  // the View's own bar is ever under one (the Customize panel's spec, section 2; measured in view-customize-browser.test.mjs).
  assert.match(rules('html[data-u-toast-under-bar="1"] .u-toast-stack'), /right: calc\(16px \+ var\(--u-safe-r\) \+ var\(--u-toast-beside, 0px\)\);/);
  assert.match(read("views/ViewScreen.tsx"), /root\.dataset\.uToastUnderBar = "1";[\s\S]{0,120}return \(\) => \{\s*delete root\.dataset\.uToastUnderBar;/, "and only while it is open");
  // Every rule that says where the stack's top is: those places and no other, whatever page is open.
  const tops = [...plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)]
    .filter(([, sel, body]) => /\.u-toast-stack(?![-\w])[^\s>+~,]*\s*(,|$)/.test(sel.trim()) && /(^|[;\s])(top|inset|inset-block|inset-block-start|transform|translate|margin-top):/.test(body))
    .flatMap(([, sel]) => sel.split(",").map((s) => s.trim()));
  assert.deepEqual(tops.sort(), [
    ".u-toast-stack",
    '.u-toast-stack[data-persistent="1"]',
    'html[data-u-at="phone"] .u-toast-stack',
    'html[data-u-at="phone"] .u-toast-stack[data-act="1"]',
    'html[data-u-at="phone"] .u-toast-stack[data-persistent="1"]',
    'html[data-u-toast-under-bar="1"] .u-toast-stack',
    'html[data-u-at="phone"][data-u-toast-under-bar="1"] .u-toast-stack',
  ].sort());
  // Nothing in the app measures an ask's head row for the toasts, or says on the root that an ask is open for them.
  const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(new URL(`${e.name}/`, dir)) : /\.(css|tsx?)$/.test(e.name) ? [new URL(e.name, dir)] : []));
  const files = walk(new URL("../src/", import.meta.url));
  assert.ok(files.length > 100, `the app's sources read: ${files.length}`);
  for (const f of files) assert.doesNotMatch(readFileSync(f, "utf8"), /data-u-akv|uAkv|--u-akv-toast-top|holdAkvRoot|akvRoot/, f.pathname);
});

test("#24074: on the phone a toast with an action marks the root apart from one that stays; elsewhere it marks nothing", () => {
  const src = read("kit/Toast.tsx");
  const lay = src.slice(src.indexOf("function layout("), src.indexOf("let queued"));
  // The stack's `act` counts leaving cards until gone, never one at an ask's foot (toastFoot.ts), and the phone is read on every layout (a resize relayouts), so
  // the mark comes with the toast, stays while it leaves, and goes with it or with the phone frame.
  assert.match(lay, /if \(items\(\)\.some\(\(t\) => t\.actions\.length > 0 && !atFoot\(t\)\)\) stack\.dataset\.act = "1";\s*else delete stack\.dataset\.act;/);
  assert.match(lay, /const phoneAct = stack\.dataset\.act === "1" && document\.documentElement\.dataset\.uAt === "phone";/);
  assert.match(src, /window\.addEventListener\("resize", relayout\);/);
  // `data-u-toast-persistent` stays a toast that stays: never set for one with an action.
  assert.match(lay, /const persistent = stack\.dataset\.persistent === "1";/);
  assert.match(lay, /if \(up\.some\(\(t\) => t\.duration === 0\)\) stack\.dataset\.persistent = "1";/);
  assert.doesNotMatch(src, /uToastPersistent = [^"]|syncToastRoot\(persistent \|\| phoneAct/, "never one mark for both");
});

test("#24074 M1: the last card leaving keeps its own height on the page while it still holds the mark, never 52", () => {
  const src = read("kit/Toast.tsx");
  const lay = src.slice(src.indexOf("function layout("), src.indexOf("let queued"));
  assert.match(lay, /const lead = up\[0\] \?\? items\(\)\.find\(\(t\) => !t\.on && !atFoot\(t\) && heights\.has\(t\.key\)\);\s*const front = heights\.get\(lead\?\.key \?\? ""\) \?\? 52;/);
  assert.doesNotMatch(lay, /const front = heights\.get\(up\[0\]/, "never the live front alone");
  // A leaving card keeps its height until it is off the page: only its cleanup forgets it.
  const card = src.slice(src.indexOf("function Card("), src.indexOf("function ToastHost("));
  assert.match(card, /onCleanup\(\(\) => \{[\s\S]*?heights\.delete\(key\);/);
  assert.equal((src.match(/heights\.delete\(/g) ?? []).length, 1, "nothing else forgets a height");
  // The model: a card leaving stays in the items, `on: false`, until its exit is done; then it is gone.
  const { c, m, seen } = setup();
  m.show({ id: "removed", text: "Removed", action: { label: "Undo", run: () => {} } });
  m.dismiss("removed", true);
  const leaving = seen.items.find((t) => t.id === "removed");
  assert.ok(leaving && !leaving.on && leaving.actions.length > 0, "still drawn, leaving, its action counted for `act`");
  c.tick(220);
  assert.equal(seen.items.length, 0, "gone once its exit is done");
});

test("#32068 M2: a toast that stays tucked past the drawn deck holds no room on the page", () => {
  const src = read("kit/Toast.tsx");
  const lay = src.slice(src.indexOf("function layout("), src.indexOf("let queued"));
  assert.match(src, /const DECK = 3;/);
  assert.match(lay, /up\.reduce\(\(m, t, i\) => \(i < DECK && t\.duration === 0/);
  // The same cut as the cards drawn at rest: those past it are tucked (opacity 0, inert).
  assert.match(lay, /shown = i < DECK;/);
});

// ---- Option C (owner, 16 Dec 2026; #19748): explicit footer actions, a multi-part arc and checklist, batch rows ----

const rich = read("kit/toast-rich.css");
/** The declarations of every rule in toast-rich.css whose selector list holds exactly `sel`. */
function richRules(sel) {
  const out = [];
  const plain = rich.replace(/\/\*[\s\S]*?\*\//g, "");
  // Split on the commas between selectors only, never those inside `:is(…)`, an attribute or a string.
  for (const m of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) if (splitList(m[1]).includes(sel)) out.push(m[2]);
  return out.join("\n");
}

test("Option C: ⌘Z presses the action marked undo (any index), which asks for the shortcut by itself; else the first", () => {
  const { m } = setup();
  const runs = [];
  m.show({
    id: "c",
    text: "Approved “Deploy”",
    subtitle: "Release in Pill",
    actions: [
      { label: "Open thread", primary: true, phoneLabel: "Thread", run: () => runs.push("thread") },
      { label: "View", quiet: true, run: () => runs.push("view") },
      { label: "Undo", undo: true, run: () => runs.push("undo") },
    ],
  });
  assert.equal(m.items()[0].undoShortcut, true, "an undo action asks for ⌘Z");
  assert.equal(T.undoIndex(m.items()[0].actions), 2);
  assert.equal(m.undo(), true);
  assert.deepEqual(runs, ["undo"], "never Open thread, never View");
  // Back-compat: undoShortcut with no action marked presses the first.
  m.show({ id: "old", text: "Old", undoShortcut: true, action: { label: "Undo", run: () => runs.push("old") } });
  m.undo();
  assert.deepEqual(runs, ["undo", "old"]);
  assert.equal(T.undoIndex([{ label: "A" }, { label: "B" }]), 0);
});

test("Option C: Undo stands at the right unless it says otherwise, or a batch's Details hold the right", () => {
  assert.equal(T.alignOf({ label: "Undo", undo: true }, false), "right");
  assert.equal(T.alignOf({ label: "Undo all", undo: true }, true), "left", "Undo all | Details ⌄");
  assert.equal(T.alignOf({ label: "Undo", undo: true, align: "left" }, false), "left");
  assert.equal(T.alignOf({ label: "Open thread" }, false), "left");
  assert.equal(T.alignOf({ label: "Reload", align: "right" }, true), "right");
});

test("multi-part: the ring is kept whole, the parts listed four at most, and the same id morphs both in place", () => {
  const { m } = setup();
  assert.deepEqual(T.ringOf({ done: 5, total: 3 }), { done: 3, total: 3 });
  assert.deepEqual(T.ringOf({ done: -1, total: 3 }), { done: 0, total: 3 });
  assert.equal(T.ringOf({ done: 1, total: 0 }), undefined, "no parts, no ring");
  const parts = (n) => ["Window", "Owner", "Notes", "Rollback", "Comms", "Sign"].map((label, i) => ({ label, done: i < n }));
  m.show({ id: "asks-undo", text: "Release checklist", ring: { done: 1, total: 6 }, parts: parts(1), actions: [{ label: "Continue", primary: true, run() {} }, { label: "Undo", undo: true, run() {} }] });
  const first = m.items()[0];
  assert.deepEqual(first.ring, { done: 1, total: 6 });
  assert.equal(first.parts.length, 6);
  const shown = T.partsShown(first.parts);
  assert.equal(shown.shown.length, 4);
  assert.equal(shown.more, 2, "and 2 more");
  m.show({ id: "asks-undo", text: "Release checklist", ring: { done: 2, total: 6 }, parts: parts(2), actions: first.actions });
  const next = m.items().filter((t) => t.on);
  assert.equal(next.length, 1, "one card");
  assert.equal(next[0].key, first.key, "the same card on the page");
  assert.ok(next[0].n > first.n, "it says it changed");
  assert.deepEqual(next[0].ring, { done: 2, total: 6 });
  assert.deepEqual(next[0].parts.map((p) => p.done), [true, true, false, false, false, false]);
});

test("batch Details rows: a link takes the toast down first, then goes; a toast down runs nothing", () => {
  const { m } = setup();
  const went = [];
  m.show({
    id: "b",
    text: "Approved 3 asks",
    subtitle: "Deploy and 2 more",
    actions: [{ label: "Undo all", undo: true, run() {} }],
    details: { items: ["Deploy", "DNS", "Digest"].map((label) => ({ label, actions: [{ label: "Thread", primary: true, run: () => went.push(`${label}:thread`) }, { label: "View", run: () => went.push(`${label}:view`) }] })) },
  });
  m.toggleDetails("b", true);
  assert.equal(m.paused(), true, "an open drawer holds the stack");
  m.pressDetail("b", 1, 1);
  assert.deepEqual(went, ["DNS:view"]);
  assert.equal(m.isOpen("b"), false, "closed before it navigated");
  assert.equal(m.paused(), false);
  m.pressDetail("b", 0, 0);
  assert.deepEqual(went, ["DNS:view"], "gone: nothing runs");
});

test("Option C drawn: footer for rich cards (ring, parts too), left then right, quiet View, phone labels, the arc never a timer", () => {
  const src = read("kit/Toast.tsx");
  assert.match(src, /import "\.\/toast-rich\.css";/, "its own sheet, clear of unified.css (#19243)");
  assert.match(src, /const rich = \(\) => !!\(t\(\)\.subtitle \|\| t\(\)\.progress !== undefined \|\| t\(\)\.ring \|\| t\(\)\.parts \|\| t\(\)\.details \|\| acts\(\)\.length > 1\);/);
  assert.match(src, /\[\.\.\.all\.filter\(\(x\) => !x\.right\), \.\.\.all\.filter\(\(x\) => x\.right\)\]/, "the left cluster, then the right anchor");
  assert.match(src, /data-quiet=\{props\.a\.quiet && !props\.a\.primary \? "" : undefined\}/);
  assert.match(src, /data-undo=\{props\.a\.undo \? "" : undefined\}/);
  assert.match(src, /class="u-toast-a-full"[\s\S]*class="u-toast-a-short"/, "the phone's short label beside the full one");
  assert.match(src, /data-crowded=\{crowded\(\) \? "1" : undefined\}/);
  assert.match(src, /const crowded = \(\) => acts\(\)\.length \+ \(t\(\)\.details \? 1 : 0\) >= 3;/, "three items or more");
  assert.match(src, /props\.a\.kbd \?\? \(props\.a\.undo \? undoKey\(\) : undefined\)/, "Undo shows its key on the desktop");
  assert.match(src, /stroke-dashoffset=\{\(DIAL_LEN \* \(1 - props\.r\.done \/ props\.r\.total\)\)\.toFixed\(2\)\}/, "the arc is what is answered");
  assert.match(src, /aria-label=\{`\$\{props\.r\.done\} of \$\{props\.r\.total\} answered`\}/);
  assert.match(src, /model\.pressDetail\(props\.t\(\)\.id, r\(\), i\(\)\)/);
  // Never a timer: the arc moves only with `done`, and nothing in the sheet runs down.
  assert.doesNotMatch(rich, /@keyframes|animation:/, "nothing animates on its own");
  assert.match(richRules(".u-toast-dial-arc"), /transition: stroke-dashoffset 220ms var\(--u-toast-spring\);/);
});

test("Option C on a finger: 28px buttons, 14px apart, a 44px press (inset -8px -5px) with 0px overlap, ⌘Z hidden", () => {
  for (const scope of ['html[data-u-at="phone"] .u-toasts', ".u-toasts"]) {
    const foot = scope === ".u-toasts" ? rich.slice(rich.indexOf("@media (any-hover: none), (pointer: coarse)")) : rich;
    assert.ok(foot.includes(`${scope} .u-toast-foot {\n${scope === ".u-toasts" ? "    " : "  "}gap: 14px;`), `${scope}: 14px apart`);
  }
  const btn = richRules('html[data-u-at="phone"] .u-toasts .u-toast-foot :is(.u-toast-a, .u-toast-det-toggle)');
  assert.match(btn, /height: 28px;\s*min-width: 36px;/);
  const hit = richRules('html[data-u-at="phone"] .u-toasts .u-toast-foot :is(.u-toast-a, .u-toast-det-toggle)::after');
  assert.match(hit, /inset: -8px -5px;/);
  assert.match(hit, /min-width: 0;\s*min-height: 0;/, "the centred 44px box of unified.css is undone");
  assert.match(hit, /transform: none;/);
  // The geometry: 28 + 8 + 8 = 44 tall; neighbours' areas reach 5 + 5 = 10px into a 14px gap: 4px clear, never touching.
  const h = 28 + 2 * 8;
  const clear = 14 - 2 * 5;
  assert.equal(h, 44);
  assert.ok(clear > 0, "0px overlap");
  // A narrow quiet View (36px at least) still gets 44px across.
  assert.ok(36 + 2 * 5 >= 44);
  // Batch rows on a finger: a 28px link in a 44px row, its press the row's height.
  assert.match(richRules('html[data-u-at="phone"] .u-toasts .u-toast-det-row'), /padding: 8px 2px;/);
  assert.match(richRules('html[data-u-at="phone"] .u-toasts .u-toast-det-link::after'), /inset: -8px -6px;/);
  assert.match(richRules('html[data-u-at="phone"] .u-toasts .u-toast-foot[data-crowded] .u-toast-a-full'), /display: none;/);
  assert.match(css, /html\[data-u-at="phone"\] \.u-toast-k \{\s*display: none;/, "⌘Z hidden on the phone");
});

test("Option C sheet keeps the toasts' rules: Base 1 tokens, the one locked green, Dark and Light, no orange, no glass, no dot", () => {
  const plain = rich.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const [, sel, body] of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    assert.ok(!/#ff4019|backdrop-filter|blur\(/i.test(body), sel.trim());
    // A colour of its own only in the one token the owner locked for an answered part's tick (Dark and Light).
    const own = body.replace(/--u-toast-part-ok: #(2e9e5b|22894b);/g, "");
    assert.doesNotMatch(own, /#[0-9a-f]{3,8}\b|rgba?\(/i, sel.trim());
    assert.ok(!/border-(bottom|left|right)\s*:|border-top\s*:/.test(body), `no one-sided edge: ${sel.trim()}`);
  }
  assert.match(richRules(".u-toasts"), /--u-toast-part-ok: #2e9e5b;/);
  assert.match(richRules('html[data-mode="paper"] .u-toasts'), /--u-toast-part-ok: #22894b;/);
  assert.match(richRules(".u-toasts .u-toast-a[data-quiet]"), /background: transparent;\s*color: var\(--u-text-2\);/);
  assert.match(richRules(".u-toast-part[data-done] .u-toast-part-mark"), /color: var\(--u-toast-part-ok\);/);
  assert.doesNotMatch(rich, /@media[^{]*\b(max|min)-width/);
  for (const f of ["kit/Toast.tsx", "kit/toast-rich.css", "asks/askToast.ts", "asks/UndoToast.tsx", "asks/noticeDismiss.ts"]) assert.ok(!read(f).includes("·"), `no mid-dot: ${f}`);
});

test("P2-2: a batch's Details list five rows at most, then how many more; the links keep their rows' indices", () => {
  assert.equal(T.DETAILS_SHOWN, 5);
  const rows = Array.from({ length: 12 }, (_, i) => ({ label: `Ask ${i}` }));
  const v = T.detailsShown(rows);
  assert.equal(v.shown.length, 5);
  assert.equal(v.shown[0].label, "Ask 0");
  assert.equal(v.more, 7);
  assert.deepEqual(T.detailsShown(rows.slice(0, 3)), { shown: rows.slice(0, 3), more: 0 });
  const src = read("kit/Toast.tsx");
  assert.match(src, /<For each=\{view\(\)\.shown\}>[\s\S]*?<li class="u-toast-det-row u-toast-det-more">\{`and \$\{view\(\)\.more\} more`\}<\/li>/);
});

test("M14: past four parts, those still asked come first; four or fewer keep their order", () => {
  const p = (n, open) => Array.from({ length: n }, (_, i) => ({ label: `P${i}`, done: !open.includes(i) }));
  assert.deepEqual(T.partsShown(p(6, [4, 5])).shown.map((x) => x.label), ["P4", "P5", "P0", "P1"]);
  assert.equal(T.partsShown(p(6, [4, 5])).more, 2);
  assert.deepEqual(T.partsShown(p(4, [3])).shown.map((x) => x.label), ["P0", "P1", "P2", "P3"], "natural order");
});

test("V2/V3: titles wrap pretty; a batch row's View is 32px wide at least on a finger, 44px pressed, 12px clear", () => {
  assert.match(richRules(".u-toasts .u-toast-t"), /text-wrap: pretty;/);
  assert.match(richRules('html[data-u-at="phone"] .u-toasts .u-toast-det-link'), /justify-content: center;\s*min-width: 32px;\s*height: 28px;/);
  const coarse = rich.slice(rich.indexOf("@media (any-hover: none), (pointer: coarse)"));
  assert.match(coarse, /\.u-toasts \.u-toast-det-link \{[^}]*justify-content: center;\s*min-width: 32px;/);
  // 32 + 6 + 6 = 44 across; 24px apart less 6 + 6: 12px clear.
  assert.equal(32 + 2 * 6, 44);
  assert.equal(24 - 2 * 6, 12);
});

test("the host and its backdrop cover none of the page, open as they stay: a finger under them is read by what it is on", () => {
  const css = read("design/unified.css");
  const host = /\n\.u-toasts \{\n(  position: fixed;[\s\S]*?)\n\}/.exec(css)?.[1] ?? "";
  assert.match(host, /inset: 0 auto auto 0;\s*width: 0;\s*height: 0;/);
  assert.match(host, /overflow: visible;/, "its cards are still drawn");
  assert.match(css, /\n\.u-toasts::backdrop \{\s*display: none;\s*\}/);
});
