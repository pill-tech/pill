// A selection on the document's paper is the paper's own. The page is white in Dark and in Light, and the app's own
// selection grounds itself in the theme's text colour and inks in the theme's ground (`.scr ::selection`,
// design/board9c.css): near-white on white in Dark, and every word's own colour lost in both, so a link made a moment
// ago read as plain words until a click elsewhere. On the paper a selection is one soft blue, the same that marks the
// words a link is being made on, and the words keep their ink.
//
// This holds the rule to the letter in the source. It reads files only, so it runs with the unit tests; what a page
// really draws is measured in Chrome by `docs-paper-selection-browser.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { splitList } from "./css-selectors.mjs";

const read = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");

/** Every rule of a stylesheet, comments dropped: its selector, its declarations, and the at-rules it is under. */
function rules(css) {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const out = [];
  const under = [];
  for (let i = 0, from = 0; i < text.length; i++) {
    if (text[i] === "}") {
      under.pop();
      from = i + 1;
    } else if (text[i] === "{") {
      const head = text.slice(from, i).split(";").pop().trim();
      if (head.startsWith("@")) {
        under.push(head);
        from = i + 1;
      } else {
        const end = text.indexOf("}", i);
        out.push({ at: under.join(" "), sel: head, body: text.slice(i + 1, end).trim().replace(/;$/, "") });
        i = end;
        from = end + 1;
      }
    }
  }
  return out;
}
/** A custom property's value in a rule's declarations. */
const named = (body, name) => body.split(";").map((d) => d.trim()).find((d) => d.startsWith(`${name}:`))?.slice(name.length + 1) ?? null;
/** The classes a selector names (its weight in the cascade, with no id in it). */
const classes = (sel) => (sel.replace(/:where\([^)]*\)/g, "").match(/\.[\w-]+/g) ?? []).length;

const DOC = rules(read("deliverables/office/css/document.css"));
const BLUE = "rgba(17,85,204,0.22)";

test("the paper's selection: one soft blue, the words keeping their own ink", () => {
  const sel = DOC.filter((r) => r.sel.includes("::selection"));
  assert.equal(sel.length, 1, "one rule for a selection on the paper");
  assert.equal(sel[0].sel, ".dlv .dlv-office-doc ::selection", "every selection inside the page: its words, its box, a cell's box");
  assert.equal(sel[0].at, "", "at every width, under every pointer");
  assert.equal(sel[0].body, "background:var(--doc-select);color:currentColor", "a ground of the paper's own, and the ink left to the words");
});

test("the blue is named with the paper's colours, and is the one that marks the words a link is being made on", () => {
  const paper = DOC.filter((r) => r.sel === ".dlv-office-doc" && named(r.body, "--doc-cell-at"));
  assert.equal(paper.length, 1, "the paper names its colours once");
  assert.equal(named(paper[0].body, "--doc-select"), BLUE);
  const target = DOC.find((r) => r.sel === ":where(.dlv-office-doc *)::highlight(dlv-doclink-target)");
  assert.ok(target, "the words a link is being made on are painted");
  assert.equal(target.body, `background-color:${BLUE}`, "the same blue: those words read as selected while the address is typed, and after");
});

test("it outweighs the app's own selection by its weight, never by where its stylesheet lands", () => {
  const mine = classes(".dlv .dlv-office-doc ::selection");
  let found = 0;
  for (const sheet of ["design/board9a.css", "design/board9c.css", "design/screens.css", "design/unified.css"]) {
    for (const r of rules(read(sheet))) {
      if (!/(^|[\s)*])::selection$/.test(r.sel)) continue;
      // A rule for every selection under a part of the app the page can stand in.
      for (const s of splitList(r.sel)) {
        // `:is(a, b)` weighs as its heaviest part: one class here.
        const weight = classes(s.replace(/:is\(([^)]*)\)/g, (_, inner) => inner.split(",")[0]));
        assert.ok(weight < mine, `${sheet}: \`${s}\` weighs ${weight}, the paper's ${mine}`);
        found++;
      }
    }
  }
  assert.ok(found >= 2, "the app's own selection rules were found and weighed");
});
