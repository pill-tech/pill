// Finished words' HTML kept (md/wordsCache.ts): the same words read the same way are given what was made of them before,
// with no markdown read and no code coloured again; words still arriving never are, nor words read another way; what is
// kept is bounded. The renderer draws only a new revision, so what is given from here and what is made after it run on
// in one count. And a reply's code blocks are all measured before any is marked (md/Words.tsx `foldCode`).

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const { EACH_MOST, KEEP_CHARS, KEEP_MOST, keptFormatter, resetWordsCache, wordsCacheState } = await load("md/wordsCache");

/** The renderer's own formatter, as far as it goes here: every render counted. */
function own() {
  const made = { formatters: 0, renders: [], disposed: 0 };
  const make = (options) => {
    made.formatters++;
    let revision = 0;
    let last = null;
    let opts = options;
    return {
      configure(next, reset) {
        opts = next;
        if (reset) last = null;
      },
      render(source, incomplete, active = false) {
        const id = `${source}|${incomplete}|${active}`;
        if (last?.id === id) return last.out;
        made.renders.push(source);
        const color = opts.plugins ? "[coloured]" : "";
        const out = { html: `<p>${source}${color}</p>\n<i>end</i>`, stable: `<p>${source}${color}</p>\n`, addition: "", pending: "<i>end</i>", code: active ? { key: 1 } : undefined, reset: !last, revision: ++revision };
        last = { id, out };
        return out;
      },
      dispose: () => void made.disposed++,
    };
  };
  return { made, make };
}

beforeEach(() => resetWordsCache());

test("the same finished words drawn again: the HTML made before, split as it was, no formatter made", () => {
  const a = own();
  const first = keptFormatter(() => "thread", { idPrefix: "t1-" }, a.make).render("Hello", false, false);
  const b = own();
  const again = keptFormatter(() => "thread", { idPrefix: "t1-" }, b.make);
  const got = again.render("Hello", false, false);
  assert.deepEqual([got.html, got.stable, got.pending, got.code], [first.html, first.stable, first.pending, undefined]);
  assert.ok(got.reset && got.revision > 0, "drawn: a first revision, from the start");
  assert.equal(b.made.formatters, 0);
  assert.equal(again.render("Hello", false, false).revision, got.revision, "asked again, nothing new to draw");
  again.dispose();
  assert.equal(b.made.disposed, 0, "none made, none to let go of");
});

test("words read another way are never given: which links and pictures pass, their ids, coloured or not", () => {
  const a = own();
  keptFormatter(() => "thread", {}, a.make).render("![x](chart.png)", false, false);
  for (const [kind, options] of [
    ["words", {}],
    ["hub", {}],
    ["hub+", {}],
    ["wiki", {}],
    ["thread", { idPrefix: "a-" }],
    ["thread", { plugins: { code: {} } }],
    ["thread", { components: { td: () => "" } }],
  ]) {
    const b = own();
    keptFormatter(() => kind, options, b.make).render("![x](chart.png)", false, false);
    assert.equal(b.made.renders.length, 1, `${kind} ${JSON.stringify(options)}: read for itself`);
  }
  assert.equal(wordsCacheState().texts, 8);
});

test("another palette chosen is another highlighter: words coloured by the one before are never given, and its own are", () => {
  const [ink, other] = [{ code: {} }, { code: {} }];
  const a = own();
  const f = keptFormatter(() => "thread", { plugins: ink }, a.make);
  f.render("```js\nx\n```", false, false);
  const b = own();
  keptFormatter(() => "thread", { plugins: other }, b.make).render("```js\nx\n```", false, false);
  assert.equal(b.made.renders.length, 1, "coloured anew");
  // Drawn already as it is chosen: told of the new one, it colours its words again, and so do any drawn after it.
  f.configure({ plugins: other }, true);
  f.render("```js\nx\n```", false, false);
  assert.equal(a.made.renders.length, 2, "drawn again");
  const c = own();
  keptFormatter(() => "thread", { plugins: other }, c.make).render("```js\nx\n```", false, false);
  assert.equal(c.made.formatters, 0, "the new one's words kept");
});

test("the page turned, its cells read by other hooks: words made for one way are never given for the other, and each way's own are", () => {
  const ltr = { components: { li: () => "" } };
  const rtl = { components: { li: () => "", td: () => "" } };
  const a = own();
  const f = keptFormatter(() => "thread", ltr, a.make);
  f.render("| a |", false, false);
  f.configure(rtl, true);
  f.render("| a |", false, false);
  assert.equal(a.made.renders.length, 2, "made anew as it turns");
  const b = own();
  const g = keptFormatter(() => "thread", ltr, b.make);
  const first = g.render("| a |", false, false);
  g.configure(rtl, true);
  const then = g.render("| a |", false, false);
  assert.equal(b.made.formatters, 0, "both ways' words kept");
  assert.ok(then.reset && then.revision > first.revision, "given for the other way, drawn whole");
});

test("words still arriving are neither given nor kept; once finished they are", () => {
  const a = own();
  const f = keptFormatter(() => "thread", {}, a.make);
  f.render("Hel", true, true);
  f.render("Hello", true, true);
  assert.equal(wordsCacheState().texts, 0);
  assert.equal(f.render("Hello", true, true).code.key, 1, "the live fence passes through");
  f.render("Hello", false, false);
  assert.equal(wordsCacheState().texts, 1);
  const b = own();
  const g = keptFormatter(() => "thread", {}, b.make);
  g.render("Hello", true, true);
  assert.equal(b.made.renders.length, 1, "the same words still arriving: read");
});

test("given first, then changed: the formatter made then draws whole, its revisions going on from what was given", () => {
  keptFormatter(() => "thread", {}, own().make).render("One", false, false);
  const b = own();
  const f = keptFormatter(() => "thread", {}, b.make);
  const one = f.render("One", false, false);
  const two = f.render("One two", true, true);
  assert.ok(two.revision > one.revision && two.reset, `${one.revision} -> ${two.revision}`);
  assert.equal(two.html, "<p>One two</p>\n<i>end</i>");
  assert.equal(f.render("One two", true, true).revision, two.revision);
  assert.ok(f.render("One two three", true, true).revision === two.revision + 1);
  f.dispose();
  assert.equal(b.made.disposed, 1);
});

test("the highlighter come after they were drawn from here: drawn again, coloured", () => {
  keptFormatter(() => "thread", {}, own().make).render("```js\na\n```", false, false);
  const b = own();
  const f = keptFormatter(() => "thread", {}, b.make);
  const plain = f.render("```js\na\n```", false, false);
  f.configure({ plugins: { code: {} } }, true);
  const coloured = f.render("```js\na\n```", false, false);
  assert.ok(coloured.revision > plain.revision && coloured.reset);
  assert.match(coloured.html, /coloured/);
});

test("bounded: so many texts, so many characters, the one shown longest ago let go of first; one too long never kept", () => {
  const f = (text, o = own()) => (keptFormatter(() => "thread", {}, o.make).render(text, false, false), o.made.renders.length);
  for (let i = 0; i < KEEP_MOST; i++) f(`t${i}`);
  assert.equal(wordsCacheState().texts, KEEP_MOST);
  assert.equal(f("t0"), 0, "shown again: now the last to go");
  f("one more");
  assert.equal(wordsCacheState().texts, KEEP_MOST);
  assert.equal(f("t0"), 0, "kept");
  assert.equal(f("t1"), 1, "the longest ago gone");
  resetWordsCache();
  f("x".repeat(EACH_MOST));
  assert.deepEqual(wordsCacheState(), { texts: 0, chars: 0 });
  for (let i = 0; i < 40; i++) f(`${i}${"y".repeat(100_000)}`);
  const { texts, chars } = wordsCacheState();
  assert.ok(chars <= KEEP_CHARS && texts > 5 && texts < 40, `${texts} texts, ${chars} characters`);
});

test("a reply's code blocks: each pass over them only reads the page or only writes to it", () => {
  // A read after a write lays the page out again: in one pass, once a block. (Counted as they run, over many blocks, in
  // thread-reading-units.test.mjs.)
  const READS = "scrollHeight|clientHeight|offsetHeight|offsetWidth|clientWidth|getClientRects|getComputedStyle|getBoundingClientRect";
  const WRITES = "(?:toggle|set|remove)Attribute|style\\.\\w+ = |\\.append\\(|\\.remove\\(\\)|textContent = ";
  const passesOf = (body) =>
    body
      .split(/\bfor \(|\.(?:forEach|map)\(/)
      .map((pass) => [...new Set([...pass.matchAll(new RegExp(`(${READS})|${WRITES}`, "g"))].map((m) => (m[1] ? "read" : "write")))].join("+"))
      .filter(Boolean);
  const src = readFileSync(new URL("../src/md/Words.tsx", import.meta.url), "utf8");
  const body = src.slice(src.indexOf("export function foldCode"), src.indexOf("// The code highlighter, once"));
  assert.deepEqual(passesOf(body), ["read", "write", "write", "read", "write"]);
  // Taking a mark off and holding a height are writes too.
  assert.deepEqual(passesOf('for (const b of blocks) { b.removeAttribute("data-whole"); b.scrollHeight; }'), ["write+read"]);
  assert.deepEqual(passesOf("for (const b of blocks) { b.style.minHeight = `${b.offsetHeight}px`; }"), ["write+read"]);
});
