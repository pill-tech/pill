// A mini-app's page written for both Dark and Light is held to the one its frame is (`src/chat/frameScheme.ts`), a switch
// of its own still wins, and no other page is touched. What is painted: scripts/card-kit-frame-check.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { BRIDGE, POLICY, withKit } from "./cards-fixture.mjs";
import { load } from "./ts.mjs";

const { oneScheme } = await load("chat/frameScheme");
const START = `<!doctype html>${POLICY}`;
const script = /^<script>([\s\S]*?)<\/script>/.exec(oneScheme(START).slice(START.length))[1];

test("it goes right after the policy, never before it, and changes nothing else; a page not the hub's stays as it came", () => {
  for (const rest of [`${BRIDGE}<p>x</p>`, withKit("<p>x</p>").slice(START.length)]) assert.equal(oneScheme(START + rest), `${START}<script>${script}</script>${rest}`);
  for (const other of ["", "<p>x</p>", ` ${START}`, `<!doctype html><p>x</p>${POLICY}`]) assert.equal(oneScheme(other), other);
});

/** What a rule or an element says of itself, as the CSSOM has it. */
class Said extends Array {
  constructor(said = {}) {
    super();
    this.of = new Map(Object.entries(said).map(([k, v]) => [k, [v.replace(/ !important$/, ""), / !important$/.test(v) ? "important" : ""]]));
    this.push(...this.of.keys());
  }
  static get [Symbol.species]() { return Array; }
  getPropertyValue(k) { return this.of.get(k)?.[0] ?? ""; }
  getPropertyPriority(k) { return this.of.get(k)?.[1] ?? ""; }
  setProperty(k, v, important = "") { this.of.has(k) || this.push(k); this.of.set(k, [v, important]); }
  get said() { return Object.fromEntries([...this.of].map(([k, [v, i]]) => [k, i ? `${v} !important` : v])); }
}
const rule = (said) => ({ style: new Said(said) });
const media = (text, ...cssRules) => ({ media: { mediaText: text }, cssRules });
const HELD = "var(--pill-scheme)";

/** A page of `sheets` (each a list of rules), read. `on()` is the word it is given under its own: null where it was given none. */
function read({ sheets = [], meta = null, root = {} } = {}) {
  let ready, own = null;
  const seen = new Map();
  const el = { style: new Said(root), firstChild: "head", insertBefore: (n, at) => (assert.equal(at, "head", "ahead of the page's own"), (own = n), page.styleSheets.unshift({ ownerNode: n, get cssRules() { return n.sheet.cssRules; } })) };
  const page = {
    documentElement: el,
    head: {},
    styleSheets: sheets.map((s) => (Array.isArray(s) ? { cssRules: s } : s)),
    querySelector: () => (meta === null ? null : { content: meta }),
    addEventListener: (type, f) => (assert.equal(type, "DOMContentLoaded"), (ready = f)),
    createElement: (tag) => (assert.equal(tag, "style"), { sheet: { cssRules: [{}, media("(prefers-color-scheme:dark)"), { cssRules: [rule({ "color-scheme": "normal" })] }] } }),
  };
  class MutationObserver { constructor(f) { this.f = f; } observe(at) { seen.set(at, this.f); } }
  new Function("document", "MutationObserver", script)(page, MutationObserver);
  assert.equal(own, null, "nothing before the page is read");
  ready();
  return {
    root: el.style, page, sheet: () => own?.textContent ?? null,
    on: () => own && own.sheet.cssRules[2].cssRules[0].style.said["color-scheme"],
    heads: () => seen.get(page.head)(), styles: () => seen.get(el)(), says: (m) => (meta = m),
  };
}

test("both, wherever a page says it, is the one its frame is; that follows the app by the media query alone", () => {
  for (const both of ["light dark", "dark light", "light dark only", "only light dark", "light\n  dark"]) {
    const [plain, loud, deep, named] = [rule({ color: "red", "color-scheme": both }), rule({ "color-scheme": `${both} !important` }), rule({ "color-scheme": both }), rule({ "--both": ` ${both}`, "color-scheme": "var(--both)" })];
    const page = read({ sheets: [[plain, loud], [media("(min-width: 1px)", deep), named]] });
    assert.deepEqual(plain.style.said, { color: "red", "color-scheme": HELD });
    assert.deepEqual(loud.style.said, { "color-scheme": `${HELD} !important` });
    assert.deepEqual(deep.style.said, { "color-scheme": HELD });
    assert.deepEqual(named.style.said, { "--both": HELD, "color-scheme": "var(--both)" });
    assert.equal(page.sheet(), ":root{--pill-scheme:light}@media (prefers-color-scheme:dark){:root{--pill-scheme:dark}}@layer pill-scheme{:where(:root){color-scheme:normal}}");
    assert.equal(page.on(), "normal", "its own word is enough");
  }
  for (const meta of ["light dark", "Dark Light", "light, dark"]) assert.equal(read({ meta }).on(), HELD);
});

test("a page that names neither, with rules for one of them, is given its frame's, under all it says itself", () => {
  const dark = "(prefers-color-scheme: dark)";
  for (const sheets of [[[media(dark, rule({ color: "white" }))]], [[media("screen", media(dark))]], [{ media: { mediaText: dark }, cssRules: [] }]]) assert.equal(read({ sheets }).on(), HELD);
  // A sheet that cannot be read hides nothing of the others.
  assert.equal(read({ sheets: [{ get cssRules() { throw new Error("SecurityError"); } }, [media(dark)]] }).on(), HELD);
  // Its <meta> names one: it is that one.
  assert.equal(read({ meta: "light", sheets: [[media(dark)]] }).on(), null);
});

test("a page's own switch is left as it wrote it, both ways, and what it gives back is the frame's again", () => {
  const [both, light, dark] = [rule({ "color-scheme": "light dark" }), rule({ "color-scheme": "light" }), rule({ "color-scheme": "dark" })];
  const page = read({ sheets: [[both, light, dark]] });
  assert.deepEqual([both, light, dark].map((r) => r.style.said["color-scheme"]), [HELD, "light", "dark"]);
  // By its root's style: one is its own, both the frame's.
  for (const [to, is] of [["dark", "dark"], ["light dark", HELD], ["light", "light"], ["dark light", HELD]]) {
    page.root.setProperty("color-scheme", to);
    page.styles();
    assert.equal(page.root.said["color-scheme"], is);
  }
  assert.deepEqual(read({ root: { "color-scheme": "light dark" } }).root.said, { "color-scheme": HELD });
  // By its <meta>.
  const named = read({ meta: "light dark" });
  for (const [to, is] of [["dark", "normal"], ["light dark", HELD], ["light", "normal"]]) {
    named.says(to);
    named.heads();
    assert.equal(named.on(), is);
  }
});

test("a sheet its page adds later is read too, and its own is never taken for the page's", () => {
  const page = read({ meta: "light dark" });
  page.says(null);
  page.heads();
  assert.equal(page.on(), "normal", "the page has no rules by the mode: that is the sheet put there");
  const late = rule({ "color-scheme": "light dark" });
  page.page.styleSheets.push({ cssRules: [late, media("(prefers-color-scheme: dark)")] });
  page.heads();
  assert.equal(late.style.said["color-scheme"], HELD);
  assert.equal(page.on(), HELD);
});

test("a page that names one, or has no rules by the mode, keeps what it says", () => {
  for (const said of [{}, { "color-scheme": "light" }, { "color-scheme": "dark" }, { "color-scheme": "light only" }, { "color-scheme": "normal", "--names": "light, dark, sepia" }])
    for (const meta of [null, "light", "dark"]) {
      const own = rule(said);
      const page = read({ meta, sheets: [[own]], root: said });
      assert.equal(page.sheet(), null, JSON.stringify([said, meta]));
      assert.deepEqual([own.style.said, page.root.said], [said, said]);
    }
});

test("a colour or a list that has both words in it is not a page saying both: it stays as it was written", () => {
  for (const v of ["light-dark(#666, #999)", "light-dark(#111111, #333333)", "light-dark( #666 , #999 )", "light, dark", "dark,light", "light-dark", "light/dark", '"light dark"', "(light dark)"]) {
    const said = { "--own": v, "--loud": `${v} !important` };
    // On a page for Light alone, and on one that is held.
    for (const scheme of ["light", "light dark"]) {
      const own = rule({ "color-scheme": scheme, ...said });
      const page = read({ sheets: [[own]], root: said });
      assert.deepEqual([own.style.said, page.root.said], [{ "color-scheme": scheme === "light" ? "light" : HELD, ...said }, said], v);
    }
  }
});
