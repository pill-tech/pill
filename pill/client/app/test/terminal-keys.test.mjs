// The Terminal under a finger, its pure parts, with no page (wiki
// architecture/standalone-terminal/wave-3-ux-v3/controls-deck-and-clipboard-ux; the page itself: terminal-v3-e2e.test.mjs):
// - every row of the spec's bytes table, plain, in application mode, and with each modifier alone and combined, against
//   xterm.js's own `Keyboard.ts` numbers;
// - the modifiers: next key, locked by a second tap within 300ms, held under a thumb, combined, spent and let go;
// - a key held: 350ms, then every 55ms, never while 4 inputs wait;
// - what the bar and the deck hold in each layout, every key once, and how tall the deck stands;
// - which terminals stay mounted; how a finger scrolls, glides and settles; what a held word is;
// - Get clipboard: each state's words, one ask at a time, the write asked for in the press, and never a word of what was
//   on the clipboard.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const [I, M, D, P, G, C, S] = await loadMany(["terminal/input", "terminal/mods", "terminal/deck", "terminal/panes", "terminal/glide", "terminal/getClipboard", "clipboard"]);
const ESC = "\x1b";
const mods = (s = "") => ({ ctrl: s.includes("c"), alt: s.includes("a"), meta: s.includes("m"), shift: s.includes("s") });

test("bytes: arrows, Home and End, plain, in application mode, and with modifiers", () => {
  const letters = { Up: "A", Down: "B", Right: "C", Left: "D", Home: "H", End: "F" };
  for (const [k, l] of Object.entries(letters)) {
    assert.equal(I.keyBytes(k, false), `${ESC}[${l}`, k);
    assert.equal(I.keyBytes(k, true), `${ESC}O${l}`, `${k}, application mode`);
    for (const [held, m] of [["s", 2], ["a", 3], ["as", 4], ["c", 5], ["cs", 6], ["ca", 7], ["cas", 8], ["m", 9], ["cam", 15], ["casm", 16]])
      for (const app of [false, true]) assert.equal(I.keyBytes(k, app, mods(held)), `${ESC}[1;${m}${l}`, `${k} with ${held}`);
  }
});

test("bytes: Insert to Page Down and F1 to F12", () => {
  const tilde = { Ins: 2, Del: 3, PgUp: 5, PgDn: 6, F5: 15, F6: 17, F7: 18, F8: 19, F9: 20, F10: 21, F11: 23, F12: 24 };
  for (const [k, n] of Object.entries(tilde)) {
    assert.equal(I.keyBytes(k, false), `${ESC}[${n}~`, k);
    assert.equal(I.keyBytes(k, true), `${ESC}[${n}~`, `${k}: no mode of its own`);
    for (const [held, m] of [["cs", 6], ["a", 3], ["m", 9]]) assert.equal(I.keyBytes(k, false, mods(held)), `${ESC}[${n};${m}~`, `${k} with ${held}`);
  }
  for (const [k, l] of Object.entries({ F1: "P", F2: "Q", F3: "R", F4: "S" })) {
    assert.equal(I.keyBytes(k, false), `${ESC}O${l}`, k);
    for (const [held, m] of [["cs", 6], ["a", 3], ["m", 9]]) assert.equal(I.keyBytes(k, false, mods(held)), `${ESC}[1;${m}${l}`, `${k} with ${held}`);
  }
});

test("bytes: Tab, Backspace, Enter and Escape", () => {
  const all = (k) => ["", "s", "c", "a", "m", "ca"].map((held) => I.keyBytes(k, false, mods(held)));
  assert.deepEqual(all("Tab"), ["\t", `${ESC}[Z`, "\t", `${ESC}\t`, `${ESC}\t`, `${ESC}\t`]);
  assert.deepEqual(all("Bksp"), ["\x7f", "\x7f", "\b", `${ESC}\x7f`, `${ESC}\x7f`, `${ESC}\b`]);
  assert.deepEqual(all("Enter"), ["\r", "\r", "\r", `${ESC}\r`, `${ESC}\r`, `${ESC}\r`]);
  assert.deepEqual(all("Esc"), [ESC, ESC, ESC, ESC + ESC, ESC + ESC, ESC + ESC]);
});

test("bytes: a letter or a sign: Ctrl folds, Alt or Meta leads with Escape, Shift uppercases; words whole are left alone", () => {
  const w = (k, held) => I.withModifiers(k, mods(held));
  assert.deepEqual([w("c", "c"), w("C", "c"), w("[", "c"), w("\\", "c"), w("]", "c"), w(" ", "c"), w("@", "c")], ["\x03", "\x03", ESC, "\x1c", "\x1d", "\0", "\0"]);
  assert.equal(w("/", "c"), "\x1f", "Ctrl+/ undoes in a shell and in emacs");
  assert.deepEqual([w("b", "a"), w("b", "m"), w("x", "ca"), w("b", "s"), w("b", "as")], [`${ESC}b`, `${ESC}b`, `${ESC}\x18`, "B", `${ESC}B`]);
  assert.deepEqual([w("|", ""), w("|", "a"), w("é", "a"), w("é", "s")], ["|", `${ESC}|`, `${ESC}é`, "É"]);
  assert.equal(w("ab", "ca"), "ab");
  assert.equal(w("\x03", "a"), `${ESC}\x03`, "the deck's ^C with Alt");
});

test("base64: the platform's own decoder and the loop give the same bytes", async () => {
  const bytes = Uint8Array.from({ length: 70_001 }, (_, i) => (i * 7) & 255);
  assert.deepEqual(I.fromBase64(I.toBase64(bytes)), bytes);
  assert.deepEqual(I.fromBase64(""), new Uint8Array(0));
});

/** Modifiers on a clock of the test's own. */
function held() {
  let at = 0;
  const seen = [];
  const k = new M.ModKeys((s) => seen.push(s), () => at);
  return { k, seen, wait: (ms) => (at += ms), on: () => Object.entries(k.get()).filter(([, s]) => s !== "off").map(([n, s]) => `${n} ${s}`).join(", ") };
}

test("a modifier tapped goes with the next key alone; tapped twice within 300ms it is locked till tapped again", () => {
  const { k, wait, on } = held();
  k.tap("alt");
  assert.equal(on(), "alt next");
  assert.deepEqual(k.take(), mods("a"));
  assert.equal(on(), "");
  assert.deepEqual(k.take(), mods());
  k.tap("ctrl");
  wait(300);
  k.tap("ctrl");
  assert.equal(on(), "ctrl locked");
  k.take();
  k.take();
  assert.equal(on(), "ctrl locked", "through any number of keys");
  wait(50);
  k.tap("ctrl");
  assert.equal(on(), "", "a tap on a locked one lets it go");
  k.tap("shift");
  wait(301);
  k.tap("shift");
  assert.equal(on(), "", "a later tap on one held for the next key lets it go");
  assert.deepEqual([M.modSaid("alt", "next"), M.modSaid("alt", "locked"), M.modSaid("alt", "off")], ["Alt, next key", "Alt, locked", "Alt"]);
});

test("modifiers combine; one under a thumb is held as on a keyboard and lets go with it; another terminal clears all", () => {
  const { k, wait, on } = held();
  k.tap("ctrl");
  k.tap("shift");
  assert.deepEqual(k.take(), mods("cs"));
  assert.equal(on(), "");
  k.down("ctrl");
  assert.deepEqual([k.take(), k.take()], [mods("c"), mods("c")]);
  k.up("ctrl");
  assert.equal(on(), "", "let go with the thumb");
  // Held with one key, then tapped soon after: held for the next key, never locked by the thumb's own press.
  wait(100);
  k.tap("ctrl");
  assert.equal(on(), "ctrl next");
  k.clear();
  // A thumb on a locked one: held still while it is there.
  k.tap("alt");
  k.tap("alt");
  wait(1000);
  k.down("alt");
  assert.deepEqual(k.take(), mods("a"));
  k.up("alt");
  assert.deepEqual(k.take(), mods());
  k.tap("meta");
  k.down("ctrl");
  k.clear();
  assert.deepEqual([on(), k.take()], ["", mods()]);
});

test("a key held goes again after 350ms, then every 55ms, and is passed over while 4 inputs wait", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "setInterval"] });
  const r = new M.Repeat();
  let sent = 1;
  let waiting = 0;
  let began = 0;
  r.start(() => sent++, () => waiting, () => began++);
  t.mock.timers.tick(349);
  assert.equal(sent, 1);
  for (let ms = 349; ms < 1000; ms++) t.mock.timers.tick(1);
  assert.ok(sent === 12 || sent === 13, `an arrow held a second went ${sent} times`);
  assert.equal(began, 1);
  waiting = 4;
  const then = sent;
  t.mock.timers.tick(550);
  assert.equal(sent, then, "a slow line is not run ahead of");
  waiting = 3;
  t.mock.timers.tick(55);
  assert.equal(sent, then + 1);
  r.stop();
  t.mock.timers.tick(5000);
  assert.equal(sent, then + 1, "nothing after it is let go");
  assert.equal(r.running, false);
});

test("a page stopped under a quick tap sends its key once: a first repeat that comes late lets the lift be heard", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "setInterval"] });
  let at = 0;
  let sent = 1;
  const r = new M.Repeat(() => at);
  /** `ms` go by; the page's timers run only at their end. */
  const stopped = (ms) => ((at += ms), t.mock.timers.tick(ms));
  const go = (ms) => { for (let i = 0; i < ms; i++) stopped(1); };
  const start = () => ((sent = 1), r.start(() => sent++, () => 0));

  start();
  // Stopped for 600ms from the press: the timer is run first, the lift just behind it.
  at = 600;
  t.mock.timers.tick(350);
  assert.deepEqual([sent, r.running], [1, true], "held back, not sent");
  r.stop();
  go(2_000);
  assert.equal(sent, 1);

  // Still held when the page is back: it goes again one turn later.
  start();
  at += 600;
  t.mock.timers.tick(350);
  go(54);
  assert.equal(sent, 1);
  go(1);
  assert.equal(sent, 2);
  go(110);
  assert.equal(sent, 4);
  r.stop();

  // A page late every time: held back 3 turns, then it repeats all the same.
  start();
  for (const ms of [350, 55, 55]) {
    at += 250;
    stopped(ms);
    assert.equal(sent, 1);
  }
  at += 250;
  stopped(55);
  assert.equal(sent, 2);
  r.stop();
});

test("the bar's tiers go by the pane's width, the deck's layouts by its width and the keyboard's height", () => {
  assert.deepEqual([320, 351, 352, 390, 494, 559, 560, 735, 736, 1194].map(D.tierOf), ["tiny", "tiny", "base", "base", "base", "base", "wide", "wide", "full", "full"]);
  assert.deepEqual([[390, 300], [390, 200], [844, 180], [640, 247], [639, 247], [834, 300], [720, 352], [719, 352], [1194, 400]].map(([w, u]) => D.layOf(w, u)), ["pages", "pages", "short", "short", "pages", "pages", "all", "pages", "all"]);
  const at = (o) => D.footprintOf({ width: 390, full: 844, sideways: false, safe: 34, kb: 0, ...o });
  assert.deepEqual(at({ kb: 336 }), { lay: "pages", k: 336 }, "the keyboard's own room");
  assert.deepEqual(at({}), { lay: "pages", k: 282 }, "none seen yet: its own height and the device's strip");
  assert.deepEqual(at({ kb: 260 }), { lay: "pages", k: 282 }, "a short keyboard: as tall as it needs");
  assert.deepEqual(at({ width: 844, full: 390, sideways: true, safe: 21 }), { lay: "short", k: 173 });
  assert.deepEqual(at({ width: 1194, full: 834, sideways: true, safe: 20 }), { lay: "all", k: 372 });
  assert.deepEqual(at({ width: 834, full: 1194, safe: 20 }), { lay: "pages", k: 268 });
});

test("the deck's sets: 3 rows (2 on a phone's side), every key once in each layout, no Esc, Tab, Ctrl or arrow, a name aloud for every sign", () => {
  const names = (set, lay, tiny) => D.rowsOf(set, lay, tiny).map((r) => r.map((k) => k.k));
  for (const set of ["keys", "ctrl", "symbols"]) {
    const pages = names(set, "pages");
    assert.equal(pages.length, 3, set);
    assert.ok(pages.every((r) => r.length === pages[0].length), `${set}: ${pages.map((r) => r.length)}`);
    const flat = pages.flat();
    assert.equal(new Set(flat).size, flat.length, `${set}: a key twice`);
    assert.deepEqual([...names(set, "short").flat()].sort(), [...flat].sort(), `${set}: the same keys on a phone's side`);
    assert.equal(names(set, "short").length, 2);
    for (const k of ["esc", "tab", "ctrl", "left", "up"]) assert.ok(!flat.includes(k), `${set} repeats ${k}`);
  }
  assert.deepEqual(D.rowsOf("keys", "pages").map((r) => r.map((k) => k.label)), [["Tab", "Home", "End", "PgUp", "PgDn", "Ins", "Del"], ["F1", "F2", "F3", "F4", "F5", "F6", "Bksp"], ["F7", "F8", "F9", "F10", "F11", "F12", "Enter"]]);
  assert.deepEqual(names("keys", "short").map((r) => r.length), [9, 12]);
  assert.deepEqual(names("symbols", "short").map((r) => r.length), [11, 10]);
  // The narrowest pane: its bar has no Left or Right, so they are here, and no key gives way to them.
  const every = (tiny) => ["keys", "ctrl", "symbols"].flatMap((set) => names(set, "pages", tiny).flat()).sort();
  assert.deepEqual(every(true), [...every(false), "left", "right"].sort());
  assert.ok(["shift-tab", "enter", "left", "right"].every((k) => names("keys", "pages", true).flat().includes(k)));
  assert.ok(["keys", "ctrl", "symbols"].every((set) => names(set, "pages", true).length === 3 && names(set, "pages", true).every((r) => r.length <= 7)), "7 keys of 44px at most in 320px");
  assert.deepEqual(D.rowsOf("ctrl", "pages").flat().map((k) => k.text.charCodeAt(0)), [3, 4, 26, 12, 18, 1, 5, 7, 23, 21, 11, 28]);
  assert.equal(D.rowsOf("ctrl", "pages")[0][0].said, "Control C, Interrupt");
  assert.equal(D.rowsOf("symbols", "pages").flat().map((k) => k.text).join(""), "/\\|~`-_{}[]<>=$&*^:'\"");
  assert.ok(D.rowsOf("symbols", "pages").flat().every((k) => /^[A-Z][a-z]/.test(k.said)));
});

test("the last six terminals shown stay mounted, those on screen among them, and only while they are open", () => {
  const open = () => true;
  let kept = [];
  for (const k of ["a", "b", "c", "d", "e", "f", "g"]) kept = P.keepPanes(kept, [k, ""], open);
  assert.deepEqual(kept, ["g", "f", "e", "d", "c", "b"], "the one longest unseen let go");
  assert.deepEqual(P.keepPanes(kept, ["b", "e"], open), ["b", "e", "g", "f", "d", "c"], "both of a split");
  assert.equal(P.keepPanes(kept, ["g", ""], open), kept, "nothing changed: the same list");
  assert.deepEqual(P.keepPanes(kept, ["f", ""], (k) => k !== "g"), ["f", "e", "d", "c", "b"], "one closed goes");
  assert.deepEqual(P.keepPanes(["a", "b"], ["", ""], open), ["a", "b"], "none on screen: they wait");
});

test("a finger's scroll: a line and the part of one, held at both ends; it glides by 0.998 a millisecond", () => {
  assert.deepEqual(G.atOf(47, 20, 100), { row: 2, part: 7 });
  assert.deepEqual(G.atOf(-5, 20, 100), { row: 0, part: 0 });
  assert.deepEqual(G.atOf(99_999, 20, 100), { row: 100, part: 0 });
  assert.deepEqual(G.atOf(40, 20, 100), { row: 2, part: 0 });
  const s = new G.Speed();
  for (let i = 0; i <= 10; i++) s.move(i * 10, i * 10);
  assert.ok(Math.abs(s.of(100) - 1) < 1e-9);
  assert.equal(s.of(300), 0, "a finger that stood still before it lifted");
  const one = G.glideBy(1, 1000);
  assert.ok(Math.abs(one.speed - 0.998 ** 1000) < 1e-12);
  // In sixty steps or in one, as far.
  let px = 0;
  let v = 1;
  for (let i = 0; i < 100; i++) ({ px: px, speed: v } = ((g) => ({ px: px + g.px, speed: g.speed }))(G.glideBy(v, 10)));
  assert.ok(Math.abs(px - one.px) < 1e-6 && one.px > 400 && one.px < 500, `${px} ${one.px}`);
});

test("a held word, and a selection dragged either way from it; what is selected in few words", () => {
  const cells = [..."cat ~/a-b.txt | wc"];
  assert.deepEqual(G.wordAt(cells, 6), { from: 4, to: 13 });
  assert.deepEqual(G.wordAt(cells, 0), { from: 0, to: 3 });
  assert.deepEqual(G.wordAt(cells, 3), { from: 3, to: 4 }, "a space alone");
  assert.deepEqual(G.wordAt([..."日", "", "本", ""], 1), { from: 0, to: 4 }, "a wide character's second cell is its own");
  assert.deepEqual([G.spanOf({ from: 4, to: 13 }, 40), G.spanOf({ from: 4, to: 13 }, 1), G.spanOf({ from: 4, to: 13 }, 7)], [{ from: 4, to: 41 }, { from: 1, to: 13 }, { from: 4, to: 13 }]);
  assert.deepEqual([G.selectedWords("a"), G.selectedWords("hello"), G.selectedWords("a\nb\nc\n"), G.selectedWords("x\n".repeat(1200))], ["1 char", "5 chars", "3 lines", "1,200 lines"]);
});

// ------------------------------------------------------------------ Get clipboard

const SECRET = "hunter2 correct horse\nbattery staple\n";
/** The flow, its machine and its device answering as the test says. */
function getting({ read = async () => SECRET, copied = true } = {}) {
  const log = { toasts: [], into: [], refused: [], asking: [], none: [], pasted: [], copies: [], here: true };
  const flow = C.createGetClipboard({
    read,
    name: () => "MacBook Pro",
    toast: (o, into) => (log.toasts.push(o), log.into.push(into)),
    refused: (node, reason) => log.refused.push([node, reason]),
    asking: (on) => log.asking.push(on),
    unavailable: (node) => log.none.push(node),
    copy: async (...args) => (log.copies.push(args), true),
    copyWhenReady: async (p) => (await p, copied),
  });
  return { ...log, log, get: () => flow.get("n1", { key: "n1/t1", here: () => log.here, paste: (t) => log.pasted.push(t) }) };
}
/** Every word a toast says or draws. */
const drawn = (o) => JSON.stringify([o.text, o.subtitle, o.heard, o.details, (o.actions ?? []).map((a) => a.label)]);

test("Get clipboard, copied: the machine and how much, never what; Paste pastes what was fetched", async () => {
  const g = getting();
  await g.get();
  const [t] = g.log.toasts;
  assert.deepEqual([t.id, t.text, t.subtitle, t.icon, t.actions.map((a) => a.label)], ["terminal-clipboard", "Copied from MacBook Pro", "2 lines · 37 B", "i-copy", ["Paste"]]);
  assert.deepEqual(g.log.into, ["n1/t1"]);
  t.actions[0].run();
  assert.deepEqual(g.log.pasted, [SECRET]);
  assert.ok(!/hunter2|horse|staple/.test(g.log.toasts.map(drawn).join()));
});

test("Get clipboard, the write refused by the device: Copy first, then Paste; Copy tries again in its own press", async () => {
  const g = getting({ copied: false });
  await g.get();
  const [t] = g.log.toasts;
  assert.deepEqual([t.text, t.actions.map((a) => [a.label, !!a.primary])], ["From MacBook Pro", [["Copy", true], ["Paste", false]]]);
  t.actions[0].run();
  await new Promise((r) => setTimeout(r));
  assert.deepEqual(g.log.copies, [[SECRET, false, true]], "as sensitive as the first write was");
  assert.equal(g.log.toasts.at(-1).text, "Copied from MacBook Pro");
  assert.ok(!/hunter2/.test(g.log.toasts.map(drawn).join()));
});

test("Get clipboard: Paste goes into the terminal asked from while that is the one in use, and nowhere else", async () => {
  // Left, or closed, while it was asked: copied all the same, and nothing to paste into.
  let answer;
  const late = getting({ read: () => new Promise((yes) => (answer = yes)) });
  const asked = late.get();
  late.log.here = false;
  answer(SECRET);
  await asked;
  assert.deepEqual([late.log.toasts[0].text, late.log.toasts[0].actions, late.log.into], ["Copied from MacBook Pro", undefined, [""]]);
  // Left once it was offered: the toast goes with it (the screen's part), and pressed all the same it does nothing.
  const g = getting({ copied: false });
  await g.get();
  g.log.here = false;
  g.log.toasts[0].actions[1].run();
  assert.deepEqual(g.log.pasted, []);
  // What the device refused can still be copied; the toast that says so offers no Paste by then.
  g.log.toasts[0].actions[0].run();
  await new Promise((r) => setTimeout(r));
  assert.deepEqual([g.log.toasts.at(-1).text, g.log.toasts.at(-1).actions, g.log.into], ["Copied from MacBook Pro", undefined, ["n1/t1", ""]]);
});

test("Get clipboard, refused: empty, none there (hidden from then on), too large; any other refusal as the screen says it", async () => {
  const fails = (why) => getting({ read: async () => Promise.reject(new Error(why)) });
  for (const [why, word, hidden] of [["This machine's clipboard is empty", "Clipboard empty", 0], ["This machine's clipboard is unavailable", "Clipboard unavailable", 1], ["This machine's clipboard holds more than 1 MB", "Clipboard over 1 MB", 0]]) {
    const g = fails(why);
    await g.get();
    assert.deepEqual([g.log.toasts.map((t) => [t.text, t.subtitle]), g.log.none.length, g.log.refused.length], [[["MacBook Pro", word]], hidden, 0], why);
    assert.equal(g.log.toasts[0].duration, hidden ? 7000 : undefined, "its button goes with it: long enough to read why");
  }
  for (const why of ["Remote commands are off on this machine", "Update this machine's Pill Node to get its clipboard", "This machine's clipboard did not answer in time"]) {
    const g = fails(why);
    await g.get();
    assert.deepEqual([g.log.toasts, g.log.refused], [[], [["n1", why]]]);
  }
});

test("Get clipboard: one ask at a time; nothing said of a quick one, and one that takes a while says so until it ends", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let asked = 0;
  let answer;
  const g = getting({ read: () => (asked++, new Promise((yes) => (answer = yes))) });
  const first = g.get();
  void g.get();
  assert.equal(asked, 1, "a second press is ignored");
  t.mock.timers.tick(149);
  assert.deepEqual(g.log.asking, []);
  t.mock.timers.tick(1);
  assert.deepEqual(g.log.asking, [true]);
  answer("x");
  await first;
  assert.deepEqual(g.log.asking, [true, false]);
  assert.equal(g.log.toasts[0].subtitle, "1 line · 1 B");
});

/** This device's clipboard as a browser has it, for as long as `fn` runs. */
async function device(clip, fn, item = class { constructor(parts) { this.parts = parts; } }) {
  const was = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  const wasItem = globalThis.ClipboardItem;
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { clipboard: clip } });
  globalThis.ClipboardItem = item;
  try {
    return await fn();
  } finally {
    Object.defineProperty(globalThis, "navigator", was);
    globalThis.ClipboardItem = wasItem;
  }
}

test("a write of what is still on its way is asked for in the press itself, the promise in it (WebKit)", async () => {
  let handed = null;
  let answer;
  const clip = { write: async ([i]) => ((handed = i), void (await i.parts["text/plain"])), writeText: async () => assert.fail("written after a wait") };
  await device(clip, async () => {
    const done = S.copyWhenReady(new Promise((yes) => (answer = yes)));
    assert.ok(handed, "asked for before anything was waited for");
    answer("later");
    assert.equal(await done, true);
    assert.equal(await (await handed.parts["text/plain"]).text(), "later");
  });
});

test("a write refused is tried once more as plain words, then said to be refused; what could not be fetched is the asker's to say", async () => {
  const refuse = async () => Promise.reject(new Error("NotAllowedError"));
  assert.equal(await device({ write: refuse, writeText: async () => {} }, () => S.copyWhenReady(Promise.resolve("a"))), true);
  assert.equal(await device({ write: refuse, writeText: refuse }, () => S.copyWhenReady(Promise.resolve("a"))), false);
  await assert.rejects(device({ write: async ([i]) => void (await i.parts["text/plain"]), writeText: async () => {} }, () => S.copyWhenReady(Promise.reject(new Error("offline")))), /offline/);
});

test("Paste: the words, or why there are none", async () => {
  assert.deepEqual(await device({ readText: async () => "hi" }, S.readClipboardText), { ok: true, text: "hi" });
  assert.deepEqual(await device({ readText: async () => "" }, S.readClipboardText), { ok: false, reason: "empty" });
  assert.deepEqual(await device({ readText: async () => Promise.reject(new Error("no")) }, S.readClipboardText), { ok: false, reason: "blocked" });
  assert.deepEqual(await device(undefined, S.readClipboardText), { ok: false, reason: "blocked" }, "plain http: not there at all");
});

test("the app's own clipboard: a program's copy is always sensitive, another's only when said; Paste says refused and empty apart", async () => {
  const wrote = [];
  let kept = { status: "ok", text: "hi" };
  const platform = await loadMany(["clipboard"], { "./platform/index": "const getPlatform = () => ({ clipboard: globalThis.__clip });" });
  globalThis.__clip = { write: async (...args) => (wrote.push(args), true), read: async () => kept };
  try {
    const [N] = platform;
    assert.equal(await N.copyText("typed"), true);
    assert.equal(await N.copyText("a program's", true), true);
    assert.equal(await N.copyText("fetched", false, true), true);
    assert.equal(await N.copyWhenReady(Promise.resolve("on its way")), true);
    assert.deepEqual(wrote, [["typed", false], ["a program's", true], ["fetched", true], ["on its way", true]]);
    assert.deepEqual(await N.readClipboardText(), { ok: true, text: "hi" });
    for (const status of ["empty", "blocked"]) {
      kept = { status };
      assert.deepEqual(await N.readClipboardText(), { ok: false, reason: status });
    }
    kept = { status: "ok", text: "" };
    assert.deepEqual(await N.readClipboardText(), { ok: false, reason: "empty" }, "an app from before it said how it went");
  } finally {
    delete globalThis.__clip;
  }
});
