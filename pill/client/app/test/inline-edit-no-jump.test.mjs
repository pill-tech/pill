// Fields keep their own type under a finger, and an inline editor never moves what it edits
// (itm_01MAJC7TCGEV6HH7WQBFRSDVWY: on an iPad, trackpad or not, a sheet's cell blew up to 16px and its column grew as it
// was typed in, then both snapped back). What the source must keep; what a page computes is
// test/webkit-qa/inline-edit-jump.mjs, in Chromium and WebKit.
//
//   - no sheet sets a field at 16px to stop iOS's focus zoom, whatever the pointer or the frame: the viewport does it;
//   - every page the app serves or frames says `maximum-scale=1`, and one that may be pinched (a file open over the app)
//     is held at its own size while a field is typed in;
//   - a cell's editor (a sheet's, a document table's) lies over its words, out of the flow.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = join(APP, "src");
const read = (p) => readFileSync(join(APP, p), "utf8");
const files = (dir, re) => readdirSync(dir, { recursive: true, withFileTypes: true }).filter((e) => e.isFile() && re.test(e.name)).map((e) => join(e.parentPath, e.name));
const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

/** Every rule in a sheet, its at-rules flattened: `{ sel, body }`. */
const rules = (css) => [...bare(css).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ sel: m[1].trim().replace(/\s+/g, " "), body: m[2] }));

/** Classes drawn on an `<input>`, a `<textarea>` or a `<select>` anywhere in the app, read off its JSX. */
const FIELD_CLASSES = new Set(
  files(SRC, /\.tsx$/).flatMap((f) =>
    [...readFileSync(f, "utf8").matchAll(/<(?:input|textarea|select)\b((?:[^>"'`{]|"[^"]*"|\{(?:[^{}]|\{[^{}]*\})*\})*)/g)].flatMap((m) => [...(/\bclass=(?:"([^"]*)"|\{([^}]*)\})/.exec(m[1])?.slice(1).filter(Boolean).join(" ") ?? "").matchAll(/[a-z][\w-]*/g)].map((c) => c[0])),
  ),
);
/** Whether a selector's own subject (its last compound) is a field. */
const isField = (sel) =>
  sel.split(/,(?![^()]*\))/).some((one) => {
    const last = one.trim().split(/[\s>+~]+(?![^()]*\))/).at(-1) ?? "";
    if (/::/.test(last)) return false;
    if (/(^|[(,\s])(input|textarea|select)\b/.test(last) && !/^\S*:not\([^)]*(input|textarea|select)/.test(last)) return true;
    return [...last.matchAll(/\.([\w-]+)/g)].some((m) => FIELD_CLASSES.has(m[1]) && /(^|-)(in|input|i|edit|field|q|t|b|area|typing|size|hex|body|title|add)$/.test(m[1]));
  });

/**
 * Fields drawn at 16px by a design of their own, whatever is typed: no floor for iOS. The password on a shared card's
 * approval page (at every width, with a mouse as with a finger), and Routines' form on a phone or under a finger (its task
 * and its times, their widths made for it). One that no longer is comes off the list.
 */
const AT_16 = ["design/card-share.css: .cs-pw .vpf-box > input.vpf-in", 'runs/runs2.css: html[data-u-at="phone"] .rt-comp > textarea', "runs/runs2.css: .rt-time > input"];

test("no sheet blows a field up to 16px: the page never scales, so iOS never zooms into one", () => {
  assert.ok(FIELD_CLASSES.has("dlv-cell-input") && FIELD_CLASSES.has("dla-grid-in"), "the fields' classes are read");
  assert.ok(isField(".dlv-cell-input") && isField(".tm-find .tm-find-i") && isField(".x .fld>input") && isField(".nip-od :is(.od-body, .od-add)") && !isField(".dlv-office-doc") && !isField(".dlv-drag-handle"), "a field is told from words and icons");
  const bad = [];
  for (const f of files(SRC, /\.css$/)) for (const r of rules(readFileSync(f, "utf8"))) if (/font(?:-size)?:[^;]*(?:\b16px(?![\/\w])|\b16px\/|max\(\s*16px)/.test(r.body.replace(/\/\s*16px/g, "")) && isField(r.sel)) bad.push(`${relative(SRC, f)}: ${r.sel}`);
  assert.deepEqual(bad, AT_16, "a field keeps the size it is read at (design/app.css)");
  assert.doesNotMatch(bare(read("src/design/app.css")), /font-size:\s*16px\s*!important/);
});

test("every page the app serves or frames is one iOS never zooms on focus", () => {
  const tag = /<meta name="viewport" content="([^"]*)"/;
  for (const p of ["index.html", "secrets/index.html", "src/sidebar-pages/sandbox.ts", "src/viz/view.ts"]) {
    const said = tag.exec(read(p))?.[1] ?? "";
    assert.match(said, /(^|,)\s*maximum-scale=1\s*(,|$)/, `${p}: ${said}`);
  }
});

// ------------------------------------------------------------------------------------ a file open that may be pinched

/** A page to run `allowZoom` on: a viewport tag, listeners, what has the focus, and how far it is pinched. */
function page() {
  const on = new Map();
  const meta = { content: "width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover" };
  const field = { matches: () => true, closest: () => field };
  const words = { matches: () => false, closest: () => null };
  const doc = {
    activeElement: null,
    querySelector: (s) => (s.includes("viewport") ? meta : null),
    documentElement: { dataset: {}, style: { setProperty() {}, removeProperty() {}, getPropertyValue: () => "" } },
    addEventListener: (t, f) => on.set(t, [...(on.get(t) ?? []), f]),
    removeEventListener: (t, f) => on.set(t, (on.get(t) ?? []).filter((x) => x !== f)),
  };
  const fire = (type, target) => (on.get(type) ?? []).forEach((f) => f({ type, target }));
  const listening = () => [...on.values()].flat().length;
  return { doc, meta, field, words, fire, listening };
}

test("a file open over the app may be pinched, but is held at its own size while a field in it is typed in", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const p = page();
  const view = { scale: 1 };
  const was = { document: globalThis.document, window: globalThis.window, requestAnimationFrame: globalThis.requestAnimationFrame };
  globalThis.document = p.doc;
  globalThis.window = { visualViewport: view };
  // Closing asks for the page to be measured in the next frame, which never comes here.
  globalThis.requestAnimationFrame = () => 1;
  try {
    const { allowZoom } = await load("shell/viewport", { "./dock": "const KEYBOARD_UP_PX = 80;", "../platform": "const getPlatform = () => ({ kind: \"web\" });" });
    const free = () => /maximum-scale=5, user-scalable=yes/.test(p.meta.content);
    allowZoom(true);
    assert.ok(free(), p.meta.content);
    // A press on a field: held before the focus lands, which is when iOS reads it.
    p.fire("pointerdown", p.field);
    assert.ok(!free() && /maximum-scale=1\b/.test(p.meta.content), "held from the press");
    p.doc.activeElement = p.field;
    t.mock.timers.tick(2_000);
    assert.ok(!free(), "for as long as it is typed in");
    p.doc.activeElement = null;
    p.fire("focusout", p.field);
    t.mock.timers.tick(2_000);
    assert.ok(free(), "and let go once it is left");
    // A cell tapped, or F2 on it: the editor opens after the tap or the key, never pressed itself.
    for (const type of ["pointerup", "keydown"]) {
      p.fire(type, p.words);
      assert.ok(!free(), `${type}: held for a field it may open`);
      t.mock.timers.tick(2_000);
      assert.ok(free(), `${type}: none opened`);
    }
    // Two fingers down on the page itself pinch it as ever; pinched, it is not thrown back by a tap.
    p.fire("pointerdown", p.words);
    assert.ok(free(), "a finger down on the page holds nothing");
    view.scale = 2;
    p.fire("pointerup", p.words);
    assert.ok(free(), "a page pinched closer stays there");
    allowZoom(false);
    assert.ok(!free());
    assert.equal(p.listening(), 0, "nothing listened for once the file is closed");
  } finally {
    Object.assign(globalThis, was);
  }
});

// ---------------------------------------------------------------------------------------------------- the editors

const ruleOf = (css, sel) => rules(css).filter((r) => r.sel === sel).map((r) => r.body).join(";");

test("a sheet's cell: its words stay in it while it is edited, the editor over them out of the flow", () => {
  const css = read("src/deliverables/office/css/sheet.css");
  const input = ruleOf(css, ".dlv-cell-input");
  for (const d of ["position:absolute", "min-width:0", "height:1lh", "font:inherit", "text-align:inherit"]) assert.ok(input.split(";").includes(d), `${d} in ${input}`);
  const on = ruleOf(css, ".dlv-grid td.is-editing");
  assert.doesNotMatch(on, /padding|width|height/, "the cell keeps its own size");
  assert.match(on, /background:#FFFFFF !important/, "white under the dark ink typed, over the cell's own fill (an inline style)");
  assert.equal(ruleOf(css, ".dlv-grid td.is-editing>.dlv-cell-v"), "visibility:hidden");
  const src = read("src/deliverables/office/SpreadsheetEditor.tsx");
  assert.match(src, /class="dlv-cell-input"\s*size=\{1\}/);
  // Nothing about the cell's room is taken away as it opens (the marker's and the list button's corners).
  assert.doesNotMatch(bare(read("src/deliverables/deliverables.css")), /\.dlv-grid[^{]*:not\(\.is-editing\)[^{]*\{[^}]*padding/);
  assert.match(src, /"has-list": marks\(\)\.l === c,/);
});

test("a rule that reads an inline style's value matches it as a browser writes it back, and as it was written", () => {
  // A cell's style is set as text (`cssText`): the browser keeps `vertical-align: top`, whatever was written.
  let seen = 0;
  for (const f of files(SRC, /\.css$/))
    for (const { sel } of rules(readFileSync(f, "utf8"))) {
      const said = [...sel.matchAll(/\[style\*="([\w-]+):( ?)([^"]+)"\]/g)].map(([, prop, gap, value]) => ({ gap, is: `${prop}:${value}` }));
      const spelt = (gap) => said.filter((s) => s.gap === gap).map((s) => s.is).sort();
      assert.deepEqual(spelt(" "), spelt(""), `${relative(APP, f)}: ${sel}`);
      seen += said.length;
    }
  assert.ok(seen > 0, "some are read");
  const css = read("src/deliverables/office/css/sheet.css");
  // An empty cell's editor: from the foot, the middle or the top. A noted cell's: its marker's room, unless centred.
  assert.equal(ruleOf(css, ".dlv-cell-input[data-blank]"), "margin-block-start:-1lh");
  const either = (d) => `[style*="${d}"],[style*="${d.replace(":", ": ")}"]`;
  assert.equal(ruleOf(css, `.dlv-grid td:is(${either("vertical-align:middle")})>.dlv-cell-input[data-blank]`), "margin-block-start:-.5lh");
  assert.equal(ruleOf(css, `.dlv-grid td:is(${either("vertical-align:top")})>.dlv-cell-input[data-blank]`), "margin-block-start:0");
  assert.equal(ruleOf(css, `.dlv-grid td.has-note:not(.is-num,${either("text-align:center")})>.dlv-cell-input`), "padding-inline-end:6px");
});

test("a sheet's cell a pause saves as it is typed in is drawn as it was opened, until it closes", async () => {
  const [S] = await loadMany(["deliverables/office/sheetModel"]);
  const number = [8, "1,204", 3, 1];
  const row = new Map([[7, [7, "North", 0, 2]], [8, number]]);
  assert.equal(S.keptIn(row, 8, number), row, "nothing saved yet: the row itself");
  // The words typed so far saved over it, made bold meanwhile: its own words and their kind, so its width and its side.
  const saved = new Map([[7, [7, "North", 0, 2]], [8, [8, "1204 and much longer words", 5, 2]]]);
  assert.deepEqual([...S.keptIn(saved, 8, number)], [[7, [7, "North", 0, 2]], [8, [8, "1,204", 5, 1]]]);
  assert.equal(S.standsRight(S.keptIn(saved, 8, number).get(8), {}), true, "a number's side, whatever is typed");
  assert.deepEqual(number, [8, "1,204", 3, 1], "never written over");
  // Emptied and saved: still held; empty as it was opened: still empty, in a row that had no cells too.
  assert.deepEqual(S.keptIn(new Map(), 8, number).get(8), number);
  assert.equal(S.keptIn(saved, 8, undefined).has(8), false);
  assert.equal(S.keptIn(undefined, 8, undefined), undefined);
  const src = read("src/deliverables/office/SpreadsheetEditor.tsx");
  assert.match(src, /const rowCells = createMemo\(\(\) => cellsOf\(r\), \{ equals: sameRowCells \}\);/, "what the grid draws");
  // Escape: what was saved meanwhile is never drawn; the cell is let go once what it held is.
  assert.match(src, /void commitAt\(at\.r, at\.c, at\.restore\)\.then\(\(ok\) => \{[\s\S]{0,240}keptDue = true;\s*letKeptGo\(\);/);
  // Let go by the rows themselves: a sheet's read gives way to a newer one, so the view opened is not yet its rows drawn.
  assert.match(src, /if \(!keptDue \|\| openedView\?\.view !== untrack\(props\.api\.view\)\.bytes \|\| rowsFrom !== openedView\.bytes\) return;/);
  assert.equal([...src.matchAll(/setRows\(block\.rows as unknown as EngineRow\[\]\);\s*rowsDrawn\(index\);\s*rowsLanded\(from, block\.complete\);/g)].length, 2, "every read of the rows says so");
});

test("after Escape the kept cell goes with the rows that hold what it held, never with the view alone", () => {
  const src = read("src/deliverables/office/SpreadsheetEditor.tsx");
  const at = src.indexOf("  let keptDue = false;");
  const { outputText } = ts.transpileModule(src.slice(at, src.indexOf("  /** A row's cells as they are drawn", at)), { compilerOptions: { target: ts.ScriptTarget.ES2022 } });
  const [first, saved, back, results] = ["first", "saved", "back", "results"].map((s) => new TextEncoder().encode(s));
  const editor = () => {
    const s = { kept: null, view: first };
    const made = new Function("untrack", "active", "kept", "setKept", "cellAt", "props", `${outputText}; return { keepDrawn, letKeptGo, viewOpened, rowsLanded, due: () => { keptDue = true; letKeptGo(); } };`);
    Object.assign(s, made((f) => f(), () => 0, () => s.kept, (k) => (s.kept = k), () => [8, "1,204", 0, 1], { api: { view: () => ({ bytes: s.view }) } }));
    s.viewOpened(first, first);
    s.rowsLanded(first, true);
    s.keepDrawn(8, 8);
    // A pause saves what is typed: drawn or not, the cell is kept.
    s.view = saved;
    s.viewOpened(saved, saved);
    s.rowsLanded(saved, true);
    assert.ok(s.kept, "kept while it is typed in");
    s.view = back;
    return s;
  };
  // The view opened, its rows overtaken by a newer read still on its way (`loadSheet` gives way): kept until they land.
  const a = editor();
  a.due();
  assert.ok(a.kept, "written back, not drawn yet");
  a.viewOpened(back, back);
  assert.ok(a.kept, "opened: its rows are still the saved ones");
  a.rowsLanded(back, false);
  assert.ok(a.kept, "read short: its row may not be in");
  a.rowsLanded(back, true);
  assert.equal(a.kept, null);
  // Drawn before the edit's own answer comes.
  const b = editor();
  b.rowsLanded(back, true);
  b.viewOpened(back, back);
  assert.ok(b.kept);
  b.due();
  assert.equal(b.kept, null);
  // Formulas worked out for it are opened after it: kept till those are the rows drawn.
  const c = editor();
  c.due();
  c.rowsLanded(back, true);
  c.rowsLanded(results, true);
  assert.ok(c.kept);
  c.viewOpened(back, results);
  assert.equal(c.kept, null);
});

test("a document's table cell the same, and a sheet's name in its own tab", () => {
  const css = read("src/deliverables/office/css/document.css");
  const box = ruleOf(css, ".dlv-office-cell-edit");
  for (const d of ["position:absolute", "min-width:0", "height:1lh", "font:inherit"]) assert.ok(box.split(";").includes(d), `${d} in ${box}`);
  // The words held are the ones drawn at rest, a figure's own direction (`<bdi>`) with them.
  const doc = read("src/deliverables/office/DocumentEditor.tsx");
  assert.match(doc, /const said = \(\) => \(\s*<Show when=\{inline\(\)\} fallback=\{cell\(\)\.text\}>/, "with its tracked changes marked, where they are");
  assert.match(doc, /const words = \(\) => \(\s*<Show when=\{look\(\)\.isolate\} fallback=\{said\(\)\}>\s*<bdi dir="ltr">\{said\(\)\}<\/bdi>\s*<\/Show>\s*\);/);
  assert.match(doc, /<Show when=\{on\(\)\} fallback=\{words\(\)\}>/);
  assert.match(doc, /<span class="dlv-office-cell-hold" aria-hidden="true">\s*\{words\(\)\}\s*<\/span>/);
  assert.match(read("src/deliverables/office/SpreadsheetEditor.tsx"), /<span class="dlv-tab dlv-tab-edit">\s*<span class="dlv-tab-sizer" aria-hidden="true">/);
});

test("a slide's text is typed in the size, face and side it is drawn in, at the slide's scale", async () => {
  const [D] = await loadMany(["deliverables/office/deckModel"]);
  const size = { w: 12192000, h: 6858000 };
  assert.equal(D.pxPerPt(960, size), 1, "a 13.33in slide is 960 points wide");
  assert.equal(D.pxPerPt(0, size), 0, "not measured yet");
  assert.deepEqual(D.editBoxLook({ size_pt: 24, bold: true, alignment: "center", font_family: "Calibri" }, 0.5), {
    "font-size": "12px",
    "line-height": "1.2",
    "--dlv-od-pad": "1.8px 3.6px",
    "font-weight": "700",
    "text-align": "center",
    "font-family": '"Calibri",sans-serif',
  });
  assert.equal(D.editBoxLook({ size_pt: 14 }, 0.38)["font-size"], `${D.EDIT_LEAST_PX}px`, "never under what can be read, on a phone");
  assert.deepEqual(D.editBoxLook({}, 1), {}, "a look the deck leaves to its theme is not made up");
  assert.deepEqual(D.editBoxLook({ size_pt: 24 }, 0), {}, "nor a size before the slide is measured");
  assert.equal(D.editBoxLook({ font_family: 'x";}body{' }, 1)["font-family"], undefined, "a face is a name or nothing");
  // As tall as its words, from the shape's height up: a line more is never typed out of sight.
  const deck = read("src/deliverables/office/css/deck.css");
  const box = rules(deck).find((r) => r.sel === ".dlv-od-edit").body;
  // Its frame is the picked shape's, in the same place, flat on the slide.
  const frame = (body) => ["outline", "outline-offset", "border-radius"].map((k) => new RegExp(`(?:^|;)${k}:([^;]+)`).exec(body)?.[1]);
  assert.deepEqual(frame(box), frame(ruleOf(deck, ".dlv-od-sel")), "picked, then typed in: one frame");
  assert.equal(ruleOf(deck, ".dlv .dlv-od-edit:is(:focus,:focus-visible)"), "outline-offset:1px", "over the screen's own focus offset");
  assert.match(box, /box-shadow:0 0 0 1px #FFFFFF$/, "no shadow under it");
  assert.match(box, /field-sizing:content/);
  assert.match(read("src/deliverables/office/PresentationEditor.tsx"), /class="dlv-od-edit"\s+dir="auto"\s+rows=\{1\}[\s\S]{0,200}"min-height": `\$\{h\(\)\.box\.height\}%`/);
});
