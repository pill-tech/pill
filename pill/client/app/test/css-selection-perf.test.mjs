// A selection's colours, and what they cost: the app's own is one bare rule (`design/selection.css`), never one
// that reaches every element by its ancestor (`.scr ::selection`). Chrome works out a selection style of its own for each
// element such a rule matches, every time it is styled: on a long thread that was more than half of opening it. A surface
// with its own colours keeps its `.x ::selection`, which outweighs the bare rule wherever its sheet lands.
//
// Source only; what a selection looks like, on every surface in Dark and in Light, is compared by style-parity.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const sheets = readdirSync(SRC, { recursive: true }).map(String).filter((f) => f.endsWith(".css")).map((f) => f.split("\\").join("/")).sort();
const css = (f) => readFileSync(resolve(SRC, f), "utf8");
/** Every selector of a sheet that ends in `::selection`, as written, the first in an `@media` too (no sheet nests one in a rule). */
const picks = sheets.flatMap((f) =>
  [...css(f).replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/(?<=^|[{};])([^{};]*)\{/g)]
    .flatMap((m) => splitList(m[1].trim()))
    .map((s) => s.trim().replace(/\s+/g, " "))
    .filter((s) => /::selection$/.test(s))
    .map((sel) => ({ f, sel })),
);

test("the app's own selection is one bare rule, before every sheet that says its own", () => {
  // Bare: `:where(.bd .scr) ::selection` weighs as little and cost twice as much to open a long thread.
  const own = css("design/selection.css").replace(/\/\*[\s\S]*?\*\//g, "").trim();
  // High Contrast's too, the system's own pair: as bare, and beside it a frame's fields alone, few on any screen.
  assert.equal(own.replace(/\n+/g, "\n"), "::selection{background:var(--text,Highlight);color:var(--ground,HighlightText)}\n@media (forced-colors: active){::selection,.scr :is(input,textarea)::selection{background:Highlight;color:HighlightText}}\n:is(.tpop,.alk) ::selection{background:Highlight;color:HighlightText}");
  const main = readFileSync(resolve(SRC, "main.tsx"), "utf8");
  assert.ok(main.includes('import "./design/selection.css";') && main.indexOf("selection.css") < main.indexOf("board9a.css"));
});

test("no other rule reaches every element's selection from the app's frame", () => {
  // The frame's names (App.tsx), alone before the descendant: each element of the app would match.
  const wide = picks.filter((p) => /^(?::root|html|body|\.bd|\.scr|\.app|\.r27|\.pd|\.th|\.msgs|[\s>])*\s*\*?::selection$/.test(p.sel));
  assert.deepEqual(wide.map((p) => `${p.f}  ${p.sel}`), ["design/selection.css  ::selection", "design/selection.css  ::selection", "sidebar-pages/kit.css  ::selection"], "kit.css is a View's own iframe's");
});

test("a selection of the weight the boards' scoped rule outweighed says it is for outside the frame", () => {
  // `.x ::selection` or `.x::selection` (one class): inside the frame these never showed, and would without a word.
  const one = picks.filter((p) => {
    if (/^design\/(?:screens|ask)\.css$/.test(p.f) || p.f === "design/selection.css" || p.f === "sidebar-pages/kit.css") return false;
    const bare = p.sel.replace(/:where\((?:[^()]|\([^()]*\))*\)/g, "").replace(/:is\(([^,()]*)[^()]*\)/g, "$1");
    return (bare.match(/\.[\w-]+|\[[^\]]*\]/g) ?? []).length <= 1 && !/#|^textarea/.test(bare);
  });
  // The Assistant's own says the frame's very colours: the same whichever wins.
  assert.match(css("design/assistant.css"), /\.asx ::selection,\.apd ::selection\{background:var\(--text\);color:var\(--ground\)\}/);
  const said = one.filter((p) => !/^\.(?:asx|apd) ::selection$/.test(p.sel));
  assert.equal(said.length, 7, JSON.stringify(said));
  for (const p of said) assert.ok(p.sel.includes(":where(:not(.scr *))"), `${p.f}  ${p.sel}`);
});
