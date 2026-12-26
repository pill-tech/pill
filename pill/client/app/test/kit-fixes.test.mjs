// Wave U0 Base, Step 4 (Review 1 #10046; Hive's audit #10048): the toast whose action died with it (P1-1), the
// desktop's coarse two-line row (P2-1), the switch's whole row (P2-2), permission rows kept across a refresh (P2-3), a
// waiting control that keeps the focus and a width that lets go (P2-4, K21), the toast over a sheet (P2-5, K19), code
// copied by hand (P2-6), and the adopted minors (M1 in kit-words, M2, M4, M5, M6, M7, K15, K18, K20). The two models
// run on their own clock with no page; the parts drawn on a page are read from their files.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (path) => readFileSync(resolve(SRC, path), "utf8");
const css = read("design/unified.css");
const toastModel = await load("kit/toastModel");
const pressModel = await load("kit/pressModel");

/** A clock the test turns by hand. */
function clock() {
  let now = 0;
  let next = 1;
  const timers = new Map();
  return {
    now: () => now,
    set: (fn, ms) => (timers.set(next, { fn, at: now + ms }), next++),
    clear: (id) => timers.delete(id),
    tick(ms) {
      now += ms;
      for (const [id, t] of [...timers].sort((a, b) => a[1].at - b[1].at)) {
        if (t.at <= now && timers.has(id)) {
          timers.delete(id);
          t.fn();
        }
      }
    },
  };
}

/** The declarations of every rule whose selector list holds exactly `sel`. */
function rules(sel) {
  const out = [];
  const plain = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const m of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) if (m[1].split(",").map((s) => s.trim()).includes(sel)) out.push(m[2]);
  return out.join("\n");
}

test("P1-1: an action toast's Undo is live only while the toast is up, and runs nothing once it has faded", () => {
  const c = clock();
  let items = [];
  const m = toastModel.createToastModel((s) => (items = s), c, { exitMs: 220 });
  const front = () => items.find((t) => t.on) ?? null;
  let undone = 0;
  const id = m.show({ text: "Answered", action: { label: "Undo", run: () => undone++ } });
  assert.equal(toastModel.liveActions(front())[0]?.label, "Undo");
  c.tick(6999);
  assert.equal(m.isOpen(id), true, "an action keeps it up 7 seconds");
  c.tick(1);
  assert.equal(m.isOpen(id), false);
  const leaving = items.find((t) => t.id === id);
  assert.equal(leaving?.on, false, "still on the page while it leaves");
  assert.deepEqual(toastModel.liveActions(leaving), [], "gone with the toast: nothing to press or hear");
  m.press(id);
  assert.equal(undone, 0, "a press where the faded toast was runs nothing");
  c.tick(220);
  assert.equal(items.length, 0, "off the page once it has left");

  // Pressed while up: the toast goes first, then the action runs, once.
  const two = m.show({ text: "Dismissed", action: { label: "Undo", run: () => undone++ } });
  m.press(two);
  assert.equal(undone, 1);
  assert.equal(m.isOpen(two), false);
  m.press(two);
  assert.equal(undone, 1);

  // Words alone stay 1.8 seconds; a pointer over the stack holds it until it leaves.
  const copied = m.show({ text: "Copied" });
  c.tick(1799);
  assert.equal(m.isOpen(copied), true);
  m.hold("hover");
  c.tick(10_000);
  assert.equal(m.isOpen(copied), true, "held while the pointer is on it");
  m.release("hover");
  c.tick(250);
  assert.equal(m.isOpen(copied), false, "what was left of its time, never less than 250ms");

  // A toast shown again by its id changes in place, and its own time counts from then.
  m.show({ id: "one", text: "One", action: { label: "Undo", run: () => {} } });
  c.tick(5000);
  m.show({ id: "one", text: "Two" });
  assert.equal(items.filter((t) => t.on).length, 1, "the same card, no second one");
  c.tick(1800);
  assert.equal(m.isOpen("one"), false, "the second's 1.8 seconds, not what was left of the first's 7");
  assert.equal(items.find((t) => t.id === "one")?.text, "Two");
});

test("P1-1: the drawn toast renders its actions only while up, and takes presses only then", () => {
  const src = read("kit/Toast.tsx");
  assert.match(src, /const acts = \(\) => liveActions\(t\(\)\);/);
  assert.match(src, /inert=\{!t\(\)\.on\}/);
  assert.match(rules(".u-toast-item[data-leaving]"), /pointer-events: none;/, "a card leaving lets everything through");
  assert.match(rules(".u-toast-item"), /pointer-events: auto;/);
  assert.match(rules(".u-toast-stack"), /pointer-events: none;/, "the stack's empty room passes presses through");
});

test("P2-5 and K19: the toast stands over an open sheet, takes two lines before it is cut, and sits top right", () => {
  const toast = read("kit/Toast.tsx");
  assert.match(toast, /setAttribute\("popover", "manual"\)/, "the host is a popover");
  assert.match(toast, /showPopover\(\)/, "raised into the top layer each time it shows");
  const sheet = read("kit/Sheet.tsx");
  assert.equal((sheet.match(/persistentElements=\{KEEP\}/g) ?? []).length, 2, "Sheet and Confirm keep it out of their inert page");
  assert.match(sheet, /const KEEP = \[TOAST_HOST\];/);
  assert.match(rules(".u-toast-t"), /-webkit-line-clamp: 2;/);
  assert.match(rules(".u-toasts"), /pointer-events: none;/);
  assert.match(rules(".u-toast-stack"), /top: calc\(14px \+ var\(--u-safe-t\)\);\s*right: calc\(16px \+ var\(--u-safe-r\)\);/, "tucked in the top-right corner, under the shared inset (#19243)");
  assert.ok(!/\.u-toast[^{]*\{[^}]*bottom:/.test(css.replace(/\/\*[\s\S]*?\*\//g, "")), "no toast keeps to the foot any more");
});

test("P2-4 and K21: a waiting pill keeps the focus (aria-disabled), and its width is held only until its label returns", async () => {
  const c = clock();
  const m = pressModel.createPressModel(() => {}, c);
  // An after word: two seconds, width held, then the label and a free width.
  assert.equal(m.press(() => undefined, { after: "Opened" }), true);
  assert.deepEqual(m.state(), { word: "Opened", waiting: false, held: true });
  c.tick(2000);
  assert.deepEqual(m.state(), { word: null, waiting: false, held: false }, "the width lets go when the label returns");

  // A busy word while what it sent is out; a second press does nothing.
  let answer;
  let runs = 0;
  m.press(() => (runs++, new Promise((r) => (answer = r))), { busy: "Checking" });
  assert.deepEqual(m.state(), { word: "Checking", waiting: true, held: true });
  assert.equal(m.press(() => runs++, { busy: "Checking" }), false);
  assert.equal(runs, 1);
  answer();
  await Promise.resolve();
  await Promise.resolve();
  assert.deepEqual(m.state(), { word: null, waiting: false, held: false });

  // No answer in 15 seconds: it stops waiting; a late answer changes nothing.
  m.press(() => new Promise((r) => (answer = r)), { busy: "Checking", after: "Asked" });
  c.tick(15_000);
  assert.deepEqual(m.state(), { word: "Asked", waiting: false, held: true });
  c.tick(2000);
  assert.equal(m.state().word, null);
  answer();
  await Promise.resolve();
  assert.equal(m.state().word, null);

  const form = read("settings/Form.tsx");
  const pill = form.slice(form.indexOf("export function PressPill"));
  assert.match(pill, /aria-disabled=\{state\(\)\.waiting \? "true" : undefined\}/);
  assert.doesNotMatch(pill, /disabled=\{props\.disabled \|\| /, "waiting never uses the native disabled, which drops the focus");
  assert.match(pill, /\(held\) => void \(held \|\| setWidth\(null\)\)/, "the width is freed once the label returns");
  const sheet = read("kit/Sheet.tsx");
  assert.match(sheet, /aria-disabled=\{props\.busy \? "true" : undefined\}/, "Confirm's action waits with the focus kept");
  assert.doesNotMatch(sheet, /disabled=\{props\.busy\}/);
  assert.match(css, /--u-dim: 0\.45;/);
  assert.match(css, /:is\(\.u-btn, \.u-ib, \.u-menu-i, \.u-row, \.u-switch\)\[aria-disabled="true"\] \{\s*opacity: var\(--u-dim\);/);
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /opacity: 0\.45/, "every dimming reads the one token");
});

test("P2-2: the switch's whole row is its target", () => {
  const src = read("kit/Field.tsx");
  const toggle = src.slice(src.indexOf("export function Toggle"));
  assert.match(toggle, /<label class=\{props\.class \? `u-toggle \$\{props\.class\}` : "u-toggle"\}/);
  assert.doesNotMatch(toggle, /e\.target === e\.currentTarget/);
});

test("P2-3: a permission list keeps each row across a refresh: keyed by id", () => {
  assert.match(read("settings/PermissionRow.tsx"), /<For each=\{props\.items\} keyed=\{\(i: PermissionItem\) => i\.id\}>/);
});

test("P2-6 and M2: code copied by hand is the code: real newlines, no zero-width space, numbers that stay put", () => {
  const src = read("kit/Code.tsx");
  assert.doesNotMatch(src, /\u200b|\\u200b/);
  assert.match(src, /\{i\(\) < shownLines\(\)\.length - 1 \? "\\n" : ""\}/);
  assert.match(rules(".u-code-l"), /display: inline;/);
  const pre = rules(".u-code pre");
  assert.match(pre, /width: max-content;/);
  assert.match(pre, /min-width: 100%;/);
});

test("M4, M5, M6: a disabled link does nothing, a sheet finds its opener in Safari, the picker's phone sheet is modal", () => {
  const row = read("kit/Row.tsx");
  assert.match(row, /if \(props\.disabled\) \{\s*e\.preventDefault\(\);\s*return;\s*\}/);
  const sheet = read("kit/Sheet.tsx");
  assert.match(sheet, /function openerNow\(\)/);
  assert.match(sheet, /opener = openerNow\(\);/);
  const picker = read("kit/ModelPicker.tsx");
  assert.match(picker, /modal=\{phone\(\) \? true : "trap-focus"\}/);
  assert.match(read("kit/model-picker.css"), /--sheet-backdrop: var\(--u-scrim\);/);
});

test("a starred model's star is whole: its body takes the ink by --ic-body, which a fill on the svg never reaches", () => {
  const p = read("kit/model-picker.css");
  assert.match(p, /\.u-mp-star\[aria-pressed="true"\] \.u-ic \{\s*--ic-body: currentColor;\s*\}/);
  assert.match(p, /\.u-mp-view\[aria-checked="true"\] \.u-mp-st \{\s*--ic-body: currentColor;\s*\}/);
  assert.match(read("design/sprite.svg"), /<symbol id="i-star"[^>]*><path style="fill:var\(--ic-body,none\)"/);
});

test("M7: a finger on the desktop frame presses 44px on the toast's action, Clear search and a menu's item", () => {
  assert.match(rules(".u-menu-i"), /min-height: var\(--u-tap\);/);
  // The toast's buttons keep their size; a finger gets an invisible 44px around each (owner's amendment, #12974).
  assert.match(css, /@media \(pointer: coarse\) \{\s*\.u-toast-a::after,\s*\.u-toast-x::after,[\s\S]{0,200}?min-width: 44px;\s*min-height: 44px;/);
  assert.match(css, /html\[data-u-at="desk"\] \.u-search-x::after \{\s*content: "";\s*position: absolute;\s*inset: -4px 0;/);
});

test("K15, K18, K20: a menu choice's second line, what floats closes on an address change, the foot part", () => {
  const menu = read("kit/Menu.tsx");
  assert.match(menu, /<small class="u-menu-s">\{it\(\)\.sub\}<\/small>/);
  // Rows by position: items computed again keep each row (the focused one is never destroyed under the keyboard).
  assert.match(menu, /<For each=\{props\.items \?\? \[\]\} keyed=\{false\}>/);
  assert.match(menu, /<For each=\{props\.groups \?\? \[\]\} keyed=\{false\}>/);
  assert.match(menu, /<For each=\{g\(\)\.items\} keyed=\{false\}>/);
  assert.match(rules(".u-menu-s"), /font: var\(--u-t-small\);/);
  for (const file of ["kit/Sheet.tsx", "kit/Menu.tsx", "kit/ModelPicker.tsx"]) assert.match(read(file), /onAddressChange\(/, `${file} closes on an address change`);
  const frame = read("kit/frame.ts");
  assert.match(frame, /createEffect\(place,/);
  // Never on the history's own events: they land after the app's Back has put its screen up, and closed what was opened on it.
  assert.doesNotMatch(frame, /addEventListener/);
  // The foot is counted, and the dock (shell/Dock.tsx) is the one writer of `data-u-dock` (U1-Nav's Stage 3 note).
  assert.match(read("kit/PhoneFoot.tsx"), /export const footsUp = \(\): number => up\(\);/);
  assert.ok(!/dataset\.uDock/.test(read("kit/PhoneFoot.tsx")), "a foot never writes the page's root");
  assert.match(css, /html\[data-u-at="phone"\] \.u-phone-foot \{\s*position: sticky;/);
  const index = read("kit/index.ts");
  for (const name of ["Menu", "PhoneFoot", "onAddressChange", "TOAST_HOST"]) assert.match(index, new RegExp(`\\b${name}\\b`), name);
});

/** `text` split on `sep` where it stands outside parentheses, brackets and quotes (`:is(a, b)`, `url("a;b")`). */
function splitTop(text, sep) {
  const out = [];
  let depth = 0;
  let quote = "";
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      if (c === quote) quote = "";
    } else if (c === '"' || c === "'") quote = c;
    else if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (depth === 0 && sep.test(c)) {
      out.push(text.slice(start, i));
      start = i + 1;
    }
  }
  out.push(text.slice(start));
  return out.map((s) => s.trim()).filter(Boolean);
}

/** The compound a selector styles: what follows its last combinator (` `, `>`, `+`, `~`) outside `()` and `[]`. */
const subjectOf = (sel) => splitTop(sel, /[\s>+~]/).at(-1) ?? "";

/** The classes the library's own sheets wear: a `-sheet` class in a part that hands the library `presentation=`. */
const LIBRARY_SHEETS = (() => {
  const out = new Set();
  for (const file of readdirSync(SRC, { recursive: true })) {
    if (!String(file).endsWith(".tsx")) continue;
    const text = read(String(file));
    if (!/\bpresentation=/.test(text)) continue;
    for (const [, lit] of text.matchAll(/"([^"\n]*)"/g)) for (const t of lit.split(/\s+/)) if (/^[a-z][\w-]*-sheet$/.test(t)) out.add(t);
  }
  return [...out];
})();

/** A selector's subject is a library sheet (never the kit's `dialog.u-sheet`, a part inside a sheet, or its backdrop). */
function librarySheet(sel) {
  const s = subjectOf(sel);
  if (s.includes("::")) return false;
  return /\[data-presentation="sheet"\]/.test(s) || LIBRARY_SHEETS.some((c) => new RegExp(`\\.${c}(?![\\w-])`).test(s));
}

/** The properties that place a sheet: what the library sets itself (an inline `top`) under its scroll-snap driver. */
const PLACES = /^(inset(-block(-start|-end)?)?|top|bottom|transform|translate)$/;

/** From the quote at `i`, the index just past the quote that closes it (a `\` escapes the character after it). */
function pastQuote(s, i) {
  for (let j = i + 1; j < s.length; j++) {
    if (s[j] === "\\") j++;
    else if (s[j] === s[i]) return j + 1;
  }
  return s.length;
}

/**
 * What a compound wears at its top level, outside every `(...)` group and quoted string: each attribute selector
 * (`[...]`, whole) and the inside of each `:not(...)`. A quoted `)`, `]` or `[` never opens or closes anything.
 */
function topLevelParts(s) {
  const attrs = [];
  const nots = [];
  let depth = 0;
  let notFrom = -1;
  for (let i = 0; i < s.length; ) {
    const c = s[i];
    if (c === "\\") i += 2;
    else if (c === '"' || c === "'") i = pastQuote(s, i);
    else if (c === "[") {
      let j = i + 1;
      while (j < s.length && s[j] !== "]") j = s[j] === '"' || s[j] === "'" ? pastQuote(s, j) : j + (s[j] === "\\" ? 2 : 1);
      if (depth === 0) attrs.push(s.slice(i, j + 1));
      i = j + 1;
    } else {
      if (c === "(") {
        if (depth === 0) notFrom = /:not$/i.test(s.slice(0, i)) ? i + 1 : -1;
        depth++;
      } else if (c === ")" && depth > 0 && --depth === 0 && notFrom >= 0) {
        nots.push(s.slice(notFrom, i));
        notFrom = -1;
      }
      i++;
    }
  }
  return { attrs, nots };
}

/** The scroll-snap driver, any quoting: what a top-level `:not(...)` shuts out. */
const SCROLL_SNAP_DRIVER = /^\[\s*data-driver\s*=\s*(?:"scroll-snap"|'scroll-snap'|scroll-snap)\s*\]$/;

/** One driver named exactly (`=` only), its value plain: no CSS escape, no case flag. */
const EXACT_DRIVER = /^\[\s*data-driver\s*=\s*(?:"([^"\\]*)"|'([^'\\]*)'|(-?[A-Za-z_][\w-]*))\s*\]$/;

/**
 * A library sheet's subject is off the scroll-snap driver when it shuts that driver out at its top level
 * (`:not([data-driver="scroll-snap"])`, any quoting) or names another driver exactly there (`[data-driver=pointer]`;
 * `=` only, never `*=`/`^=`/`~=`/`|=`/`$=`, never inside `:not(...)`/`:is(...)`/`:has(...)` or another attribute's
 * quoted value, and never a value with a CSS escape).
 */
function offScrollSnap(subject) {
  const { attrs, nots } = topLevelParts(subject);
  if (nots.some((n) => SCROLL_SNAP_DRIVER.test(n.trim()))) return true;
  return attrs.some((a) => {
    const m = EXACT_DRIVER.exec(a);
    const driver = m && (m[1] ?? m[2] ?? m[3]);
    return !!driver && driver.toLowerCase() !== "scroll-snap";
  });
}

/** Every declaration in `text` that places a library sheet without stepping off the scroll-snap driver. */
function pinsUnderFinger(text) {
  const out = [];
  const plain = text.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const m of plain.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const list = m[1].slice(m[1].lastIndexOf(";") + 1);
    const placed = splitTop(m[2], /;/)
      .map((d) => [d.slice(0, d.indexOf(":")).trim().toLowerCase(), d])
      .filter(([prop]) => PLACES.test(prop));
    if (!placed.length) continue;
    for (const sel of splitTop(list, /,/)) {
      if (librarySheet(sel) && !offScrollSnap(subjectOf(sel))) for (const [, d] of placed) out.push(`${sel} { ${d} }`);
    }
  }
  return out;
}
test("a library sheet is placed only off the library's scroll-snap driver (a finger alone places it)", () => {
  // Under a finger alone the library places the sheet itself (an inline `top` in its scroll-snap viewport); an inset
  // with !important there pins it inside that taller viewport and the snap lifts it to the top of the screen.
  for (const sel of ['.u-menu[data-presentation="sheet"]:not([data-driver="scroll-snap"])', '.u-menu.u-menu-sheet:not([data-driver="scroll-snap"])']) {
    // On the keys when they are up (`--kb`, waves/active #26622), at the foot otherwise.
    assert.match(rules(sel), /inset: auto 0 var\(--kb, 0px\) 0 !important;/, sel);
  }
  for (const c of ["u-menu-sheet", "u-mp-sheet", "np-ik-sheet"]) assert.ok(LIBRARY_SHEETS.includes(c), `${c} is a library sheet`);
  // The guard reads declarations, not words, and only the box a selector styles.
  assert.deepEqual(
    pinsUnderFinger(`
      .u-menu.u-menu-sheet { top: 0 !important; }
      @media (pointer: coarse) {
        .u-mp-sheet,
        .np-ik-sheet { padding-top: 8px;
          bottom: 0 !important }
      }
      .x, .u-menu[data-presentation="sheet"] { inset-block-start: auto !important; }
      :is(.a, .b) > .np-ik-sheet { translate: 0 0 !important; transform: none; }
    `).length,
    6,
  );
  assert.deepEqual(
    pinsUnderFinger(`
      .u-menu.u-menu-sheet { padding-top: 8px; border-top-color: red; padding-bottom: env(safe-area-inset-bottom) !important; }
      dialog.u-sheet, .fx-where-sheet, .u-sheet-in { top: 0 !important; inset: auto 0 0 0 !important; }
      .u-mp-sheet-h, .u-mp-sheet .u-mp-sheet-h, .u-mp-sheet::backdrop { top: 0; transform: none; }
      .u-menu.u-menu-sheet:not([data-driver="scroll-snap"]), .np-ik-sheet:not([data-driver="scroll-snap"]) { inset: auto 0 0 0 !important; }
      .u-mp-sheet:not([data-driver='scroll-snap']), .np-ik-sheet:not([data-driver=scroll-snap]) { top: auto !important; }
      [popover]>.u-menu.u-menu-sheet[data-driver=pointer] { position: relative; inset: auto !important; }
      .u-mp-sheet[data-driver="pointer"] { inset: auto !important; }
      .np-ik-sheet[data-driver='pointer'] { bottom: 0 !important; }
    `),
    [],
  );
  // Another driver named only exactly, plainly and at the top level; the scroll-snap driver itself is never off it.
  for (const rule of [
    '.u-menu.u-menu-sheet:not([data-driver="pointer"]) { inset: auto !important; }',
    '.u-menu.u-menu-sheet[data-driver="scroll-snap"] { top: 0 !important; }',
    ".u-menu.u-menu-sheet[data-driver=scroll-snap] { top: 0 !important; }",
    ".u-menu.u-menu-sheet[data-driver*=pointer] { inset: auto !important; }",
    ".u-menu.u-menu-sheet[data-driver^=pointer] { inset: auto !important; }",
    ".u-menu.u-menu-sheet[data-driver~=pointer] { inset: auto !important; }",
    ".u-menu.u-menu-sheet[data-driver|=pointer] { inset: auto !important; }",
    ".u-menu.u-menu-sheet[data-driver$=pointer] { inset: auto !important; }",
    '.u-mp-sheet:is([data-driver="pointer"]) { inset: auto !important; }',
    '.u-mp-sheet:not(:not([data-driver="scroll-snap"])) { inset: auto !important; }',
    // Quoted strings and escapes (Review #29874 M1): a driver inside another attribute's value, an escaped value, and a
    // quoted `)` that would otherwise close `:is(` early all stay under the finger.
    '.u-mp-sheet[title="[data-driver=pointer]"] { inset: auto !important; }',
    '.u-mp-sheet[title=":not([data-driver=scroll-snap])"] { inset: auto !important; }',
    '.u-mp-sheet[data-driver="scroll\\-snap"] { inset: auto !important; }',
    '.u-mp-sheet:is([title=")"], [data-driver=pointer], .x) { inset: auto !important; }',
  ]) assert.equal(pinsUnderFinger(rule).length, 1, rule);
  // No stylesheet in the app places a library sheet unconditionally.
  for (const file of readdirSync(SRC, { recursive: true })) {
    if (String(file).endsWith(".css")) assert.deepEqual(pinsUnderFinger(read(String(file))), [], String(file));
  }
});

test("B1 (#17330, #17345, #17374): a bare block named for what it copies keeps a working Copy; a bare block with no name has none", () => {
  const src = read("kit/Code.tsx");
  // `data-copy` only when bare and named: the header's Copy stays the one on a block with a header.
  assert.match(src, /const bareCopy = \(\) => !!props\.bare && !!props\.copyLabel;/);
  assert.match(src, /data-copy=\{bareCopy\(\) \? "" : undefined\}/);
  // After the body (read and tabbed to after what it copies), named by `copyLabel` (its accessible name).
  assert.match(src, /<\/pre>\s*<\/div>[\s\S]*?<Show when=\{bareCopy\(\)\}>\s*<CopyButton text=\{\(\) => props\.code\} label=\{props\.copyLabel\} \/>\s*<\/Show>\s*<Show when=\{cut\(\)\.cut \|\| open\(\)\}>/);
  assert.equal((src.match(/<CopyButton /g) ?? []).length, 2, "the header's Copy and the bare block's");
  // Its own column at the top end; a --u-tap square (.u-ib), 4px in; the first line's centre on the button's.
  assert.match(rules(".u-code[data-copy]"), /grid-template-columns: minmax\(0, 1fr\) auto;/);
  assert.match(rules(".u-code[data-copy] > .u-copy"), /grid-column: 2;[\s\S]*align-self: start;[\s\S]*margin: 4px 4px 4px 0;/);
  assert.match(rules(".u-code[data-copy] > .u-code-b"), /padding-top: calc\(4px \+ \(var\(--u-tap\) - 20px\) \/ 2\);/);
  assert.match(css, /--u-t-code: 400 13px\/20px /, "the 20px the centring counts on is the code's line");
  assert.match(rules(".u-code[data-copy] > .u-code-more"), /grid-column: 1 \/ -1;/);
  assert.match(rules(".u-ib"), /width: var\(--u-tap\);\s*height: var\(--u-tap\);/);
  // Every bare block that names its Copy, and only those, draws one: none of the app's is left with a dead name. The
  // kit's block is found by every name a file imports it under (`Code`, or `Code as KitCode` in asks/ReviewBlocks.tsx),
  // and a tag is read to its own `>`: one inside a prop (`onX={() => y}`, `label="a > b"`) does not end it.
  const scan = (text) => {
    const names = new Set();
    for (const m of text.matchAll(/import\s*\{([^}]*)\}\s*from\s*["']([^"']+)["']/g)) {
      if (!/(^|\/)kit(\/Code)?$/.test(m[2])) continue;
      for (const part of m[1].split(",")) {
        const named = part.trim().match(/^Code(?:\s+as\s+(\w+))?$/);
        if (named) names.add(named[1] ?? "Code");
      }
    }
    const found = [];
    for (const name of names) {
      for (const m of text.matchAll(new RegExp(`<${name}(?![\\w.])`, "g"))) {
        // The tag's own words, with every `{...}` and quoted value blanked: what stands at its top level.
        let top = "";
        let depth = 0;
        let i = m.index + m[0].length;
        for (; i < text.length; i++) {
          const ch = text[i];
          if (ch === '"' || ch === "'" || (ch === "`" && depth > 0)) {
            const end = text.indexOf(ch, i + 1);
            if (end < 0) break;
            if (depth === 0) top += `${ch}${ch}`;
            i = end;
          } else if (ch === "{") depth++;
          else if (ch === "}") depth--;
          else if (depth === 0) {
            if (ch === ">") break;
            top += ch;
          }
        }
        found.push({ name, top });
      }
    }
    return found;
  };
  const probe = scan(`import { Code as KitCode } from "../kit/Code";\n<KitCode code={x} onCopy={() => y > 0} label="a > b" bare copyLabel="Copy x" />`);
  assert.deepEqual(probe.map((t) => [t.name, /\bbare\b/.test(t.top), /\bcopyLabel=/.test(t.top)]), [["KitCode", true, true]], "the scan reads an alias and past `=>`");
  const sites = [];
  const reached = new Set();
  for (const file of readdirSync(SRC, { recursive: true })) {
    if (!String(file).endsWith(".tsx")) continue;
    for (const t of scan(read(String(file)))) {
      if (!/\bcode=/.test(t.top)) continue;
      reached.add(`${String(file)}:${t.name}`);
      if (/\bbare\b/.test(t.top)) sites.push([String(file), /\bcopyLabel=/.test(t.top)]);
    }
  }
  assert.ok(reached.has("asks/ReviewBlocks.tsx:KitCode"), "the scan reaches the `KitCode` alias");
  assert.ok(reached.has("thread/JobSheet.tsx:Code"), "the scan reaches the kit's barrel (`../kit`)");
  const named = sites.filter(([, n]) => n).map(([f]) => f).sort();
  assert.deepEqual(named, ["settings/Devices.tsx", "settings/Devices.tsx", "settings/Harnesses.tsx"]);
  assert.deepEqual(sites.filter(([, n]) => !n).map(([f]) => f), ["thread/JobSheet.tsx"], "a job's command copies by hand");
});
