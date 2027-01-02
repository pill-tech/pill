// A file made to take for ever to draw never holds up the app (`src/deliverables/library/offstage.ts`, `still.ts`): the
// Library's own build of what draws an SVG file and a web page, on a page and a drawing frame served as a hub serves them
// (front.rs `APP_CSP`, `SANDBOX_FRAME_CSP`, `SANDBOX_DRAW_ISOLATION`), given files each of which once stopped a browser
// for seconds to minutes (Review 4 of the Library). Two hosts: one with the frame's page, and one from before it.
//
// Part of `npm test`'s browser lane, in Chromium, whose frames run apart. The app's own thread draws in the others:
// `PLAYWRIGHT_DIR=<folder with node_modules/playwright> BROWSER=webkit` (or firefox) runs it there.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const FRONT = readFileSync(resolve(HERE, "../../../crates/hub/src/front.rs"), "utf8");
const said = (re) => re.exec(FRONT)?.slice(1) ?? assert.fail(`${re} in front.rs`);
const [APP_CSP] = said(/pub const APP_CSP: &str = "([^"]+)";/);
const [FRAME_CSP] = said(/pub const SANDBOX_FRAME_CSP: &str = "([^"]+)";/);
const [ISOLATION, ISOLATED] = said(/pub const SANDBOX_DRAW_ISOLATION: \(&str, &str\) = \("([^"]+)", "([^"]+)"\);/);
const page = (name) => readFileSync(resolve(HERE, `../public/sandbox/${name}.html`), "utf8");

const times = (n, of) => Array.from({ length: n }, (_, i) => of(i)).join("");
const DOTS = "border:1px dotted #000;border-radius:9px";
/** The files of Review 4 (P2-2), each a page's styles and what is in it. */
const HARM = {
  "dots round boxes tall by what is in them": `<style>b,i{display:block}b{${DOTS}}i{height:900000px}</style>${"<b><i></i></b>".repeat(2_600)}`,
  "dots round boxes tall by where they end": `<style>b{position:absolute;top:0;bottom:-900000px;width:9px;${DOTS}}</style>${"<b></b>".repeat(2_600)}`,
  "dots round boxes tall by their letters": `<style>b{display:block;font-size:1000px;height:150em;${DOTS}}</style>${"<b></b>".repeat(2_600)}`,
  "dots round boxes wide by a rule of its own": `<style>b{display:block;height:9px;${DOTS}}b{min-width:900000px}</style>${"<b></b>".repeat(2_600)}`,
  "one rule that looks through all there is": `<style>*:has(~ .x0 ~ *){top:0}</style>${"<i></i>".repeat(5_900)}`,
  "a long quote, twenty-two times each": `<style>q{quotes:"${"W".repeat(244)}" "x"}q::before{content:${"open-quote ".repeat(22)}}</style>${"<q></q>".repeat(5_900)}`,
  "a long way to count, nineteen times each": `<style>@counter-style w{system:cyclic;symbols:"${"W".repeat(4_000)}"}b::before{content:${"counter(a,w) ".repeat(19)}}</style>${"<b></b>".repeat(5_900)}`,
  "a long hyphen at each of many breaks": `<style>p{width:1px;hyphenate-character:"${"W".repeat(250)}"}</style><p>${"a\u00ad".repeat(350_000)}</p>`,
  "a grid's line by a power": `<style>:root{--n:pow(10,6)}p{display:grid}b{grid-area:var(--n)/var(--n)}</style>${"<p><b></b></p>".repeat(1_350)}`,
  "a grid's line by a division": `<style>:root{--n:calc(1 / .000001)}p{display:grid}b{grid-area:var(--n)/var(--n)}</style>${"<p><b></b></p>".repeat(900)}`,
  "words that each break the line": `<style>p{width:1px;word-break:break-all}</style><p>${"a ".repeat(1_000_000)}</p>`,
  "as many tracks as there is room for, both ways": `<style>p{display:grid;width:3000px;height:3000px;grid-template:repeat(auto-fill,1px)/repeat(auto-fill,1px)}</style>${"<p>x</p>".repeat(2_900)}`,
};
/** What once held up one engine or another where the app draws it: a thing over a great many cells, and a drawing's words by its attributes alone. */
const SPREAD_OUT = {
  html: `<style>p{display:grid}b{grid-area:1/1/1500/1500}</style><p>${"<b></b>".repeat(105)}</p>`,
  svg: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 500">${times(1_500, (i) => `<text y="${i % 500}" font-size="20" letter-spacing="90000" text-decoration="underline wavy">${"x".repeat(20)}</text>`)}</svg>`,
};
const lined = (at, more = "") => `<style>${more}p{display:grid}b{${at}}</style>${"<p><b></b></p>".repeat(900)}`;
const own = (n) => "<p><b></b></p>".repeat(n);
const deep = (n, a = "(", z = ")") => a.repeat(n) + z.repeat(n);
const WORDS = "<p>Some words on it that go on for a dozen words or more</p>";
const layers = (n, one = "0 0 9em") => Array(n).fill(one).join();
const SHADED = "b{display:block;width:700px;height:400px;margin-top:-399px;";
/** A sheet's first words: `h` for a page's own names. */
const NS = '@namespace h "http://www.w3.org/1999/xhtml";';
const over = (at, grid = "", n = 105) => `<style>p{display:grid;${grid}}b{${at}}</style><p>${"<b></b>".repeat(n)}</p>`;
/** What Firefox takes for no selector: it drops the rule, and the page is rightly drawn. */
const CURLY = "p > :not(:is({)))}, b::before))";
/** Grids of a million lines, or of as many cells for each thing in them, by every way there is to say so: never drawn on the app's own thread. */
const VAST = {
  "max of a product": lined("grid-row:max(1000 * 1000)"),
  "min of a product": lined("grid-row:min(1000 * 1000)"),
  "clamp of a product": lined("grid-row:clamp(1,1000 * 1000,1000 * 1000)"),
  "max of a division": lined("grid-row:max(1 / 0.000001)"),
  "a product by a power of ten": lined("grid-row:max(1000 * 1e3,1e3 * 1000)"),
  "a length over a length": lined("grid-row:max(1000px / 0.001px)"),
  "tracks by a max": `<style>p{display:grid;grid-template-rows:repeat(max(1000 * 1000),1px)}</style>${"<p>x</p>".repeat(900)}`,
  infinity: lined("grid-row:calc(infinity)"),
  "pi, four times": lined("grid-row:calc(1000 * pi * pi * pi * pi)"),
  "e, five times": lined("grid-row:calc(1000 * e * e * e * e * e)"),
  "ones, added and multiplied": lined(`grid-row:calc(${Array(20).fill("(1 + 1)").join(" * ")})`),
  "a product in a variable": lined("grid-row:calc(var(--n))", ":root{--n:1000 * 1000}"),
  "a division in a variable": lined("grid-row:calc(var(--n))", ":root{--n:1 / .000001}"),
  "a division in two variables": lined("grid-row:calc(var(--a) var(--b))", ":root{--a:1 /;--b:.000001}"),
  "a product in a variable of a variable": lined("grid-row:max(var(--m),1)", ":root{--n:1000 * 1000;--m:var(--n)}"),
  "what a variable falls back on": lined("grid-row:calc(var(--none,1000 * 1000))"),
  "a length never used beside it": lined("grid-row:calc(var(--n,5px) * 1000 * 1000)", ":root{--n:1}"),
  "cells, by lines": over("grid-area:1/1/1500/1500"),
  "cells, by spans": over("grid-row:span 1400;grid-column:span 1400"),
  "cells, in two rules": over("grid-row:1/1400}b{grid-column:1/1400"),
  "cells, by a variable with slashes in it": over("--a:1/1/1400/1400;grid-area:var(--a)"),
  "cells, to the grid's end": over("grid-area:1/1/-1/-1", "grid-template:repeat(500,1px)/repeat(500,1px)", 200),
  "cells, by a name": over("grid-area:a", "grid-template:[a-start] repeat(500,1px) [a-end]/[a-start] repeat(499,1px) [a-end]", 200),
  "cells, all looked through for each": over("order:1", "grid-auto-flow:dense;grid-template:repeat(1450,1px)/repeat(160,1px)", 1_000).replace("<p>", '<p><i style="grid-area:1/1/1400/161"></i>'),
  "cells, in what has no box": `<style>p{display:grid;grid-template:repeat(500,1px)/repeat(500,1px)}i{display:contents}b{grid-area:1/1/-1/-1}</style><p>${"<i><b></b></i>".repeat(200)}</p>`,
  // What stands for something else, and holds slashes and tracks of its own.
  "cells, by what env falls back on": over("grid-area:env(none,1/1/1500/1500)", "", 95),
  "tracks, by what env falls back on": over("grid-area:1/1/-1/-1", "grid-template:env(none,repeat(1500,1px)/repeat(1500,1px))"),
  "tracks, by what env falls back on, four hundred times": over("grid-area:1/1/-1/-1", "grid-template:env(none,repeat(1500,1px)/repeat(1500,1px))", 400),
  "a product in what env falls back on": lined("grid-row:calc(env(none,1000) * 1000)"),
  // What is escaped is no slash, bracket, `;` or quote.
  "a line's name with a slash in it": over("grid-area:1/1/-1/-1", "grid-template:repeat(1500,1px) [a\\/b]/repeat(1500,1px)"),
  "a line's name with a slash in it, four hundred times": over("grid-area:1/1/-1/-1", "grid-template:repeat(1500,1px) [a\\/b]/repeat(1500,1px)", 400),
  "a line's name with a bracket in it": over("grid-area:1/1/-1/-1", "grid-template:[a\\(] repeat(1500,1px)/repeat(1500,1px)"),
  "a line's name with a bracket in it, by its number": over("grid-area:1/1/-1/-1", "grid-template:[a\\28 ] repeat(1500,1px)/repeat(1500,1px)"),
  "a bracket that does not end the sum": `<style>:root{--x:400}p{display:grid}b{grid-area:1/1/calc(var(--x,\\)) * 100)/calc(var(--x,\\)) * 100)}</style><p><b></b></p>`,
  "a semicolon that does not end the sum": `<style>:root{--x:1000}p{display:grid}b{grid-row:calc(var(--x,\\;) * 1000 * 1000)}</style>${"<p><b></b></p>".repeat(60)}`,
  "quotes that open no string": over('--y:\\";grid-area:1/1/1500/1500;--z:\\" ""'),
  "a quote that opens no string, and is never closed": over('--y:\\";grid-area:1/1/1500/1500'),
  "a quote of the other kind in a string": over(`--y:'"';grid-area:1/1/1500/1500;--z:'"'`),
  "quotes in the names of variables": over('--y\\":0;grid-area:1/1/1500/1500;--z\\":0'),
  "semicolons and colons in the name of a variable": `<style>:root{--n\\;\\:x:1000}p{display:grid}b{grid-row:calc(var(--n\\;\\:x) * 1000)}</style>${"<p><b></b></p>".repeat(900)}`,
  "a variable's name spelt two ways": `<style>p{display:grid}b{grid-row:calc(var(--é) * 1000)}</style>${'<p><b style="--\\e9 :1000"></b></p>'.repeat(900)}`,
  // Each asks for the other, which it is given by what it stands in: as much more again at each step in.
  "variables that ask for each other, on their way in": `<style>html{--a:1000}body{--b:calc(var(--a) * 1000)}p{display:grid;--a:var(--b)}b{grid-row:var(--a)}</style>${"<p><b></b></p>".repeat(60)}`,
  "variables that ask for each other, both ways": `<style>html{--a:400}body{--b:calc(var(--a) * 100)}p{display:grid;--a:var(--b)}b{grid-area:1/1/var(--a)/var(--a)}</style><p><b></b></p>`,
  "a variable that takes itself from what it stands in": lined("grid-row:var(--a)", "p{--a:1000}b{--a:calc(inherit(--a) * 1000)}"),
  // A `;` in brackets ends no declaration.
  ...Object.fromEntries(["(;)", "[;]", "{;}"].map((s) => [`a semicolon in brackets, ${s}`, `<style>:root{--x:1000}p{display:grid}b{grid-row:calc(var(--x,${s}) * 1000 * 1000)}</style>${own(60)}`])),
  "a semicolon in brackets, both ways": `<style>:root{--x:400}p{display:grid}b{grid-area:1/1/calc(var(--x,(;)) * 100)/calc(var(--x,(;)) * 100)}</style><p><b></b></p>`,
  // What is a space elsewhere is a letter of a name in CSS.
  ...Object.fromEntries(["\u00a0", "\u1680", "\u3000", "\ufeff"].map((c) => [`a variable with U+${c.charCodeAt(0).toString(16)} in its name`, `<style>:root{--a${c}b:1000}p{display:grid}b{grid-row:calc(var(--a${c}b) * 1000)}</style>${own(60)}`])),
  "a variable with U+1680 in its name, both ways": "<style>:root{--a\u1680b:40000}p{display:grid}b{grid-area:1/1/var(--a\u1680b)/var(--a\u1680b)}</style><p><b></b></p>",
  "a line named by a space that is none": `<style>p{display:grid;grid-template:[\u00a0-start] repeat(1400,1px) [\u00a0]/[\u00a0-start] repeat(1400,1px) [\u00a0]}b{grid-row:1/\u00a0;grid-column:1/\u00a0}</style><p>${"<b></b>".repeat(105)}</p>`,
  "a variable asked for by an escape": `<style>:root{--\u00e9:1000}p{display:grid}b{grid-row:calc(var(\\2d-\u00e9) * 1000)}</style>${own(60)}`,
  // A browser puts one that is important, or said again, after one whose bracket is never closed.
  "a bracket never closed, in a sheet": `<style>p{display:grid}b{grid-row:calc(1000 * 1000) !important;--x:(</style>${own(60)}`,
  "a bracket never closed, in a style": `<style>p{display:grid}</style>${'<p><b style="grid-row:calc(1000 * 1000) !important;--x:("></b></p>'.repeat(60)}`,
  "a bracket never closed, in one said before": `<style>p{display:grid}</style>${'<p><b style="--x:1;grid-row:calc(1000 * 1000);--x:["></b></p>'.repeat(60)}`,
  "a bracket never closed, and a backslash": `<style>p{display:grid}</style>${'<p><b style="--x:1;grid-row:calc(1000 * 1000);--x:[\\"></b></p>'.repeat(60)}`,
  // Of one that says several things, a browser writes nothing where a part of it is said again.
  "a line said again after both": lined("grid-row:env(nope,1000000);grid-row-end:1"),
  "a line said first, and important": lined("grid-row-end:1!important;grid-row:env(nope,1000000)"),
  "a place with a part of it said again, by a variable": `<style>:root{--n:1000000}p{display:grid}b{grid-area:var(--n);grid-column:1/2}</style>${own(60)}`,
  "a place with a part of it said again, in a style": `<style>p{display:grid}</style>${'<p><b style="grid-area:var(--n,1000000);grid-column-end:2"></b></p>'.repeat(60)}`,
  "both ways, each with a part of it said again": `<style>p{display:grid}b{grid-row:env(nope,40000);grid-column:env(nope,40000);grid-row-end:1;grid-column-end:1}</style><p><b></b></p>`,
  // A sheet that is seen has a `style` of its own.
  "a line with a part of it said again, in a sheet's own style": `<style>p{display:grid}</style>${'<p><style style="display:block;grid-row:env(nope,1000000);grid-row-end:1"></style></p>'.repeat(60)}`,
  "both ways, each with a part of it said again, in a sheet's own style": `<style>p{display:grid}</style><p><style style="display:block;grid-row:env(nope,40000);grid-column:env(nope,40000);grid-row-end:1;grid-column-end:1"></style></p>`,
  // What a scope starts from is no page's root, and is never less than all it may be.
  ...Object.fromEntries(
    Object.entries({
      "by its name": "@scope (p){:scope > b{grid-row:1000000}}",
      "by &": "@scope (p){& > b{grid-row:1000000}}",
      "by neither": "@scope (p){> b{grid-row:1000000}}",
      "of the sheet's parent": "@scope{:scope b{grid-row:1000000}}",
      "itself, in one": "@scope (p){@media all{@scope (:scope > b){:scope{grid-row:1000000}}}}",
      "in a rule": "p{@scope (& > b){&{grid-row:1000000}}}",
      "and a rule in its rule": "@scope (p){:scope{& > b{grid-row:1000000}}}",
      "by what is not in it": "@scope (b){:scope:not(:scope :scope){grid-row:1000000}}",
      "beside a name with & in it": '@scope (p){:scope > b:not([title="& :scope"],.\\&){grid-row:1000000}}',
    }).map(([name, css]) => [`a line in a scope, ${name}`, `<style>p{display:grid}${css}</style>${own(60)}`]),
  ),
  "both ways, in a scope": `<style>p{display:grid}@scope (p){:scope > b{grid-area:1/1/40000/40000}}</style>${own(1)}`,
  "a line in a rule in a rule, for what is called &": `<style>p{display:grid;b[title="&"]{grid-row:1000000}}</style>${'<p><b title="&amp;"></b></p>'.repeat(60)}`,
  "a line in a scope, for what is called & and :scope": `<style>p{display:grid}@scope (p){b[title="& :scope"].\\&{grid-row:1000000}}</style>${'<p><b class="&amp;" title="&amp; :scope"></b></p>'.repeat(60)}`,
  // What is written in a name is no part of a selector, whatever it looks like.
  "a line for what is called ::before": `<style>p{display:grid}b[title="::before"]{grid-row:1000000}</style>${'<p><b title="::before"></b></p>'.repeat(60)}`,
  "a line for a class called :before": `<style>p{display:grid}.\\:before{grid-row:1000000}</style>${'<p><b class=":before"></b></p>'.repeat(60)}`,
  "a line in a scope, of what is called ::before": `<style>p{display:grid}@scope (p[title="::before"]){:scope > b{grid-row:1000000}}</style>${'<p title="::before"><b></b></p>'.repeat(60)}`,
  // A page that is asked for a name by its prefix has none, or says so.
  ...Object.fromEntries(
    Object.entries({
      "in a scope": "@scope (h|p){:scope > b{AT}}",
      "in a scope, and &": "@scope (h|p){& > b{AT}}",
      "and a rule in its rule": "h|p{& > b{AT}}",
      "in an :is()": ":is(h|p) > b{AT}",
      "and what is not in it": "h|p{& > b:not(& &){AT}}",
    }).flatMap(([name, css]) => [["a line", "grid-row:1000000", 60], ["both ways", "grid-area:1/1/40000/40000", 1]].map(([what, at, n]) => [`${what} by a prefix, ${name}`, `<style>${NS}p{display:grid}${css.replace("AT", at)}</style>${own(n)}`])),
  ),
  "a line by a sheet's own namespace, for what is none of its names": `<style>@namespace "http://www.w3.org/2000/svg";*|p{display:grid}*|p > *|b:not(b){grid-row:1000000}</style>${own(60)}`,
  "a line by a sheet's own namespace, for the first that is one of its names": `<style>@namespace "http://www.w3.org/2000/svg";*|p{display:grid}*|p > *|b:nth-child(1 of i,*|b){grid-row:1000000}</style>${"<p><i></i><b></b></p>".repeat(60)}`,
  // What is made in an element is none itself: what is not that, is any.
  ...Object.fromEntries(
    Object.entries({
      "by &": "b::before{p > :not(&){AT}}",
      "by & in an :is()": "b::before{p > :not(:is(&)){AT}}",
      "by the first that is not &": "b::before{p > :nth-child(1 of :not(&)){AT}}",
      "by what is made in &": "b{p > :not(:is(&::before)){AT}}",
      "in no other rule": "p > :not(:is(b::before)){AT}",
      // A bracket of one kind ends none of another.
      "past a ) in []": "p > :not(:is([)))], b::before)){AT}",
      "past a ) in {}": `${CURLY}{AT}`,
      "by &, past a ) in []": "b::before{p > :not(:is([)))], &)){AT}}",
      "by where a scope starts, past a ) in []": "@scope (b,div){p > :not(:is([)))], :scope)){AT}}",
    }).flatMap(([name, css]) => [["a line", "grid-row:1000000", 60], ["both ways", "grid-area:1/1/40000/40000", 1]].map(([what, at, n]) => [`${what} for what is not made in an element, ${name}`, `<style>p{display:grid}${css.replace("AT", at)}</style><div>${own(n)}</div>`])),
  ),
  // A scope that says no start has its sheet's parent's, and all that is in it.
  "a line in a scope of the sheet's parent, for the parent": `<style>p{display:grid}</style>${"<p><b><style>@scope{:scope{grid-row:1000000}}</style></b></p>".repeat(60)}`,
  "a line in a scope of the sheet's parent, and one in it": `<section><style>p{display:grid}@scope{@scope (:scope > p){:scope > b{grid-row:1000000}}}</style>${own(60)}</section>`,
  "tracks with a part of them said again": `<style>p{display:grid;grid-template:env(nope,repeat(100000,1px) / repeat(100000,1px));grid-template-areas:none}</style>${own(60)}`,
};
/** Thousands of layers in what a variable, or `env`, falls back on, or that two variables make of each other: never drawn there either. */
const LAYERED = {
  "text shadows, on five lines": `<style>p{text-shadow:env(nope,${layers(8_000)})}</style>${WORDS.repeat(5)}`,
  "text shadows, on sixty lines": `<style>p{text-shadow:env(nope,${layers(8_000)})}</style>${WORDS.repeat(60)}`,
  "text shadows, by a variable": `<style>p{text-shadow:var(--nope,${layers(8_000)})}</style>${WORDS.repeat(5)}`,
  "box shadows, on five boxes": `<style>${SHADED}box-shadow:env(nope,${layers(8_000)})}</style>${"<b></b>".repeat(5)}`,
  "box shadows, on sixty boxes": `<style>${SHADED}box-shadow:env(nope,${layers(8_000)})}</style>${"<b></b>".repeat(60)}`,
  "gradients, with their ground said again": `<style>${SHADED}background:env(nope,${layers(1_600, "linear-gradient(#0001,#1000)")});background-color:red}</style>${"<b></b>".repeat(5)}`,
  "masks, with their size said again": `<style>${SHADED}background:red;mask:env(nope,${layers(1_600, "linear-gradient(#0001,#1000)")});mask-size:9px}</style>${"<b></b>".repeat(5)}`,
  gradients: `<style>${SHADED}background:env(nope,${layers(1_600, "linear-gradient(#0001,#1000)")})}</style>${"<b></b>".repeat(5)}`,
  "text shadows, in a scope": `<style>@scope (div){:scope > p{text-shadow:${layers(8_000)}}}</style><div>${WORDS.repeat(5)}</div>`,
  "gradients, with their ground said again, in a sheet's own style": `<style style="display:block;width:700px;height:400px;margin-top:-399px;background:env(nope,${layers(1_600, "linear-gradient(#0001,#1000)")});background-color:red"></style>`.repeat(5),
  "text shadows, for what is called ::before": `<style>p[title="::before"]{text-shadow:${layers(8_000)}}</style>${WORDS.replace("<p>", '<p title="::before">').repeat(5)}`,
  "text shadows by a prefix, in a scope": `<style>${NS}@scope (h|div){:scope > p{text-shadow:${layers(8_000)}}}</style><div>${WORDS.repeat(5)}</div>`,
  "text shadows by a prefix, in an :is()": `<style>${NS}:is(h|p){text-shadow:${layers(8_000)}}</style>${WORDS.repeat(5)}`,
  "variables that double each other on their way in": `<style>html{--a:0 0 9em}.o{--b:var(--a),var(--a)}.e{--a:var(--b),var(--b)}p{text-shadow:var(--a)}</style>${'<div class="o"><div class="e">'.repeat(6)}${WORDS.repeat(5)}`,
};
const htmlOf = (inside) => `<!doctype html><title>Made to harm</title><p>Some words on it</p>${inside}`;
/** What is little to draw, or is not drawn at all, and once took the count of it seconds to minutes, or for ever. */
const nestMin = (n) => {
  const v = `var(--x) ${"min(1/1*".repeat(900)}1${")".repeat(900)}`;
  return `<style>${times(n, (i) => `u${i}{grid-row:${v}}`)}</style>`;
};
const drawing = (inside, own = 'viewBox="0 0 760 500"') => `<svg xmlns="http://www.w3.org/2000/svg" ${own}><rect width="300" height="200" fill="#38c"/>${inside}</svg>`;
const nestBoxless = (deep, more) => drawing(`<style>g{display:contents;grid-row:2}</style>${"<g>".repeat(deep)}${"<g/>".repeat(more)}${"</g>".repeat(deep)}`);
const COUNTED = {
  // Past the brackets there may be, a word taken out of its styles came back.
  "dots by a function, in many brackets": ["html", htmlOf(`<style>${"@media all{".repeat(31)}b{position:absolute;top:0;bottom:-900000px;width:9px;border:1px dotted() #000;border-radius:9px}${"}".repeat(31)}</style>${"<b></b>".repeat(2_600)}`)],
  "dots by a function, in many variables": ["html", htmlOf(`<style>b{position:absolute;top:0;bottom:-900000px;width:9px;border-radius:9px;border:${"var(--n,".repeat(32)}1px dotted() #000${")".repeat(32)}}</style>${"<b></b>".repeat(2_600)}`)],
  "as many tracks as there is room for by a function, in many brackets": ["html", htmlOf(`<style>${"@media all{".repeat(30)}p{display:grid;width:3000px;height:3000px;grid-template:repeat(auto-fill(),1px)/repeat(auto-fill(),1px)}${"}".repeat(30)}</style>${"<p>x</p>".repeat(2_900)}`)],
  "a grid's line by a function of the page's own": ["html", htmlOf(`<style>@function --f(--x){result:calc(var(--x) * 1000)}:root{--n:--f(1000)}p{display:grid}b{grid-row:var(--n)}</style>${own(60)}`)],
  // What else a browser reads as CSS while it reads the file.
  ...Object.fromEntries(
    Object.entries({
      "what a sheet is for": (b) => `<style media="${b}">p{top:0}</style>`,
      "what a picture's source is for": (b) => `<picture><source media="${b}"><img alt=""></picture>`,
      "what a film's source is for": (b) => `<video><source media="${b}"></video>`,
      "a picture's sizes": (b) => `<img sizes="${b}" srcset="a 1w">`,
      "where words stand": (b) => `<p align="${b}">Words</p>`,
      "where a cell's words stand": (b) => `<table><tr><td valign="${b}">Words</table>`,
      "what a line is clear of": (b) => `<br clear="${b}">`,
    }).map(([name, of]) => [`brackets sixty thousand deep, in ${name}`, ["html", htmlOf(`${of(deep(60_000))}${WORDS}`)]]),
  ),
  "brackets two hundred and forty thousand deep, in where words stand": ["html", htmlOf(`<p align="${deep(240_000)}">Words</p>`)],
  "colours sixty thousand deep, in a page's own": ["html", htmlOf(`<meta name="theme-color" content="${deep(60_000, "color-mix(in srgb,")}">${WORDS}`)],
  "colours sixty thousand deep, in one to be picked": ["html", htmlOf(`<input type="color" value="${deep(60_000, "color-mix(in srgb,")}">${WORDS}`)],
  "colours sixty thousand deep, in one to be picked, with no quotes": ["html", htmlOf(`<input type=color value=${deep(60_000, "color-mix(in/**/srgb,")}>${WORDS}`)],
  ...Object.fromEntries(["width", "x", "rx"].flatMap((k) => [[`variables sixty thousand deep, in a shape's ${k}`, ["svg", drawing(`<rect ${k}="${deep(60_000, "var(--a,")}"/>`)]], [`variables sixty thousand deep, in the ${k} of a shape in a page`, ["html", htmlOf(`<svg width="9" height="9"><rect ${k}='${deep(60_000, "var(--a,")}'/></svg>${WORDS}`)]]])),
  "brackets sixty thousand deep, in what a drawing's sheet is for": ["svg", drawing(`<style media="${deep(60_000)}">a{top:0}</style>`)],
  ...Object.fromEntries(
    ["\u1680", "\ufeff"].flatMap((c) => [["rules twenty thousand deep", "a{".repeat(20_000)], ["brackets sixty thousand deep", `u{--x:${deep(30_000, "[(", ")]")}}`]].map(([what, css]) => [`${what}, in a sheet of a drawing named by U+${c.charCodeAt(0).toString(16)}`, ["svg", drawing(`<${c}:style xmlns:${c}="http://www.w3.org/2000/svg">${css}</${c}:style>`)]])),
  ),
  "words tried for ever by a pattern": ["html", htmlOf(`<input pattern="(a+)+b" value="${"a".repeat(44)}">${WORDS}`)],
  "words tried for ever by a pattern, and a rule for them": ["html", htmlOf(`<style>input:invalid{color:red}</style><input\nPATTERN\n=(a+)+b value=${"a".repeat(44)}>${WORDS}`)],
  // Read by a browser as it reads the file, before anything here has seen them: each once ended one, or held it up for seconds.
  "rules in rules, twenty thousand deep": ["html", htmlOf(`<style>${"a{".repeat(20_000)}</style>`)],
  "rules in rules, twenty thousand deep, in a drawing": ["svg", drawing(`<style>${"a{".repeat(20_000)}</style>`)],
  "brackets sixty thousand deep, in a sheet": ["html", htmlOf(`<style>u{--x:${"[(".repeat(30_000)}${")]".repeat(30_000)}}</style>`)],
  "brackets sixty thousand deep, in a style": ["html", htmlOf(`<p style="--x:${"[(".repeat(30_000)}${")]".repeat(30_000)}">Words</p>`)],
  "brackets sixty thousand deep, in a style by its number": ["html", htmlOf(`<p x='1'STYLE\n=\n"--x:${"&#40;".repeat(60_000)}">Words</p>`)],
  "brackets sixty thousand deep, in a drawing's sheet": ["svg", drawing(`<a:style xmlns:a="http://www.w3.org/2000/svg">u{--x:${"[(".repeat(30_000)}${")]".repeat(30_000)}}</a:style>`)],
  "brackets sixty thousand deep, in a drawing's style": ["svg", drawing(`<g style="--x:${"[(".repeat(30_000)}${")]".repeat(30_000)}"/>`)],
  "brackets sixty thousand deep, in what a drawing says a style is": ["svg", `<!DOCTYPE svg [<!ATTLIST g style CDATA "--x:${"[(".repeat(30_000)}${")]".repeat(30_000)}">]>${drawing("<g/>")}`],
  "nineteen thousand in each other": ["svg", drawing(`${"<g>".repeat(19_000)}${"</g>".repeat(19_000)}`)],
  "three megabytes of sheets": ["html", htmlOf("<style>".repeat(420_000))],
  "three megabytes of what might be styles, in a page's words": ["html", htmlOf(`<p title="${"<style".repeat(5_900)}">Words</p><!--${"<style x".repeat(300)}${" style=".repeat(400_000)}-->`)],
  "three megabytes of styles": ["html", htmlOf(`<p${" style=".repeat(400_000)}>Words</p>`)],
  "a megabyte and a half of styles, in a drawing's words": ["svg", drawing(`<text>${" style=".repeat(210_000)}</text>`)],
  "sums in sums, in twenty rules for nothing": ["html", htmlOf(nestMin(20))],
  "sums in sums, in two hundred rules for nothing": ["html", htmlOf(nestMin(200))],
  "sums in sums, in as many rules for nothing as are read": ["html", htmlOf(nestMin(120))],
  "sums in sums, for what is there": ["html", htmlOf(nestMin(20).replaceAll(/u\d+\{/g, "p{"))],
  "two thousand in each other, with no box": ["svg", nestBoxless(2_000, 15_000)],
  "four thousand five hundred in each other, with no box": ["svg", nestBoxless(4_500, 15_000)],
  "six hundred in each other, with no box": ["svg", nestBoxless(590, 15_000)],
  "brackets of every kind in each other, in as many rules for nothing as are read": ["html", htmlOf(`<style>${times(270, (i) => `u${i}{--x:${"[(".repeat(900)}${")]".repeat(900)}}`)}</style>`)],
  "brackets that seem to be closed": ["html", htmlOf(`<style>${times(200, (i) => `u${i}{--x:${"(]".repeat(900)}${")".repeat(900)}}`)}</style>`)],
  "a quote that opens no string, before many letters": ["html", htmlOf(`<style>p{--y:\\";--z:${"a".repeat(400)}}</style>`)],
  "an address that ends in no bracket": ["html", htmlOf(`<style>p{background:var(--a) x-url("${"a".repeat(400)}"b)}</style>`)],
  "numbers of eight thousand figures": ["html", htmlOf(`<style>${times(100, (i) => `u${i}{grid-row:var(--x) ${"1".repeat(8_000)}x}`)}</style>`)],
  "as many slashes as letters": ["html", htmlOf(`<style>${times(10, (i) => `u${i}{grid-row:var(--x) ${"/ 1".repeat(20_000)}}`)}</style>`)],
  "a filter of one long name": ["html", htmlOf(`<style>${times(5, (i) => `u${i}{filter:var(--x) ${"a".repeat(60_000)}}`)}</style>`)],
  "a turn that is never closed": ["svg", drawing(`<g transform="${"scale(".repeat(100_000)}"/>`)],
  "a drawing whose style is all spaces": ["svg", drawing("", `viewBox="0 0 760 500" style="color:red${" ".repeat(300_000)};top:0"`)],
  "a drawing whose class is all spaces": ["svg", drawing("", `viewBox="0 0 760 500" class="a${" ".repeat(300_000)}b"`)],
  "a picture whose address is all spaces": ["html", htmlOf(`<img src='data:image/svg+xml;charset=${" ".repeat(20_000)}x"y,<svg/>'>`)],
  // Read again for each shape: only that the count has a time of its own ends it.
  "a drawing as wide as a list of numbers": ["svg", drawing('<rect width="9" height="9"/>'.repeat(5_000), `width="${"1 ".repeat(200_000)}" height="9"`)],
};
/** What was refused with them before, or is like it, and draws in no time. */
const ORDINARY = {
  "sixty rules that ask what is in an element": `<style>${times(60, (i) => `.c${i}:has(> svg){padding:4px}`)}.c1{background:#def}</style>${'<div class="c1"><b>One</b><i>Two</i></div>'.repeat(300)}`,
  "a day in minutes": `<style>.d{display:grid;grid-template-rows:repeat(1440, 1px)}.d b{background:#38c}</style><div class="d">${times(12, (i) => `<b style="grid-row:${i * 30 + 1}/span 25">Call ${i}</b>`)}</div>`,
  "a side that goes all the way down": `<style>main{display:grid;grid-template-columns:200px 1fr}nav{grid-row:1 / span 999;background:#123;color:#fff}</style><main><nav>Menu</nav>${"<p>Some words on it</p>".repeat(40)}</main>`,
  "a side across as many columns": `<style>main{display:grid;grid-template-rows:auto 1fr}header{grid-column:1 / span 999;background:#123;color:#fff}</style><main><header>Menu</header>${"<p>Some words on it</p>".repeat(40)}</main>`,
  "a week in minutes": `<style>.d{display:grid;grid-template:repeat(1440,1px)/4rem repeat(7,minmax(0,1fr))}.d b{background:#38c}</style><div class="d">${times(60, (i) => `<b style="grid-area:${i * 20 + 1}/${(i % 7) + 2}/span 25/auto">Call ${i}</b>`)}</div>`,
  "a picture of points": `<style>.p{display:grid;grid-template:repeat(64,6px)/repeat(64,6px)}.p i{background:#38c}</style><div class="p">${times(4_096, (i) => `<i style="grid-area:${(i >> 6) + 1}/${(i & 63) + 1}"></i>`)}</div>`,
  "pictures put wherever there is room": `<style>.g{display:grid;grid-auto-flow:dense;grid-template-columns:repeat(12,1fr);grid-auto-rows:40px}.g b{background:#38c;grid-column:span 3}.g b:nth-child(5n){grid-area:span 4 / span 6}</style><div class="g">${"<b>Picture</b>".repeat(400)}</div>`,
  "a page laid out by its variables": `<style>:root{--side:240px;--gap:16px;--cols:12}main{display:grid;gap:var(--gap);grid-template-columns:var(--side) calc(100vw - var(--side) - 2 * var(--gap))}section{display:grid;grid-template-columns:[full-start] minmax(var(--gap),1fr) [main-start] minmax(0,calc(1200px - 2 * var(--gap))) [main-end] minmax(var(--gap),1fr) [full-end]}ul{display:grid;grid-template-columns:repeat(var(--cols),minmax(0,1fr))}li{grid-column:span calc(var(--cols) / 4)}.o{grid-area:1/1/-1/-1}</style><main><nav>Menu</nav><section><ul>${"<li>Card</li>".repeat(40)}</ul><div class="o">Over</div></section></main>`,
  "a bar along the bottom, clear of the screen's edge": `<style>main{display:grid;height:100%;grid-template-rows:auto minmax(0,1fr) calc(56px + env(safe-area-inset-bottom,0px));padding:env(safe-area-inset-top) 9px}nav{display:grid;grid-template-columns:repeat(4,1fr);grid-area:3/1/auto/-1}</style><main><header>Top</header><p>Some words</p><nav><b>One</b><b>Two</b><b>Three</b><b>Four</b></nav></main>`,
  "names a framework writes with escapes": `<style>.md\\:grid-cols-\\[1fr_2fr\\]{display:grid;grid-template-columns:1fr 2fr}.w-1\\/2{width:50%}.lg\\:col-span-2{grid-column:span 2 / span 2}</style><div class="md:grid-cols-[1fr_2fr]">${'<p class="w-1/2 lg:col-span-2">Some words</p>'.repeat(40)}</div>`,
  "a dashed line down four thousand points": `<style>.t{height:4000px;border-left:3px dashed #38c;padding:9px}</style><div class="t">${"<p>Some words on it</p>".repeat(20)}</div>`,
  "cards in as many columns as there is room for": `<style>.g{display:grid;gap:9px;grid-template-columns:repeat(auto-fill,minmax(220px,1fr))}.g b{background:#38c;height:90px}</style><div class="g">${"<b>Card</b>".repeat(30)}</div>`,
  "shadows as frameworks write them": `<style>p{box-shadow:var(--ro,0 0 #0000),var(--r,0 0 #0000),var(--s,0 1px 3px #0002,0 1px 2px #0002)}</style>${WORDS.repeat(20)}`,
  "shadows kept in variables": `<style>*{--in:0 0 #0000;--ring:0 0 #0000;--off:0 0 #0000;--sh:0 0 #0000}.s{--sh:0 1px 3px 0 var(--c,#0000001a),0 1px 2px -1px var(--c,#0000001a);box-shadow:var(--in),var(--off),var(--ring),var(--sh)}</style>${'<p class="s">Words on a card</p>'.repeat(20)}`,
  "grounds and lines by variables, with a part of them said again": `<style>:root{--g:linear-gradient(#fff,#eee);--at:2}main{display:grid}p{background:var(--g);background-size:cover;grid-row:var(--r,span 1);grid-row-end:auto;animation:var(--in,none);animation-delay:1s}</style><main>${WORDS.repeat(40)}</main>`,
  "a form, and sizes worked out": `<form><input type="color" value="#3388cc"><input value="A word (or two)"><input type="submit" value="Send (now)"></form><svg width="calc(9px + 9px)" height=18><rect width="calc(1px + 50%)" height='9' rx="calc(1px)"/></svg>${WORDS}`,
  "a variable that asks for itself": `<style>p{--c:var(--c);display:grid;grid-template-columns:repeat(var(--c),1fr)}</style>${WORDS.repeat(20)}`,
  "a rule for one old browser": `<style>@-moz-document url-prefix(){p{color:#123;display:grid;grid-template-columns:1fr 2fr}}</style>${WORDS.repeat(20)}`,
  "variables named in other letters": `<style>:root{--宽度:200px;--größe:2}main{display:grid;grid-template-columns:var(--宽度) repeat(var(--größe),1fr)}</style><main><p>One</p><p>Two</p></main>${WORDS}`,
  "cards in a scope of their own": `<style>@scope (.card) to (.body){:scope{display:grid;grid-template-columns:auto 1fr;gap:9px;box-shadow:0 1px 3px #0002;border-radius:9px}:scope > h2{grid-column:1 / -1}&:first-child{background:linear-gradient(#fff,#eee)}b:not(:scope p b){color:#38c}img{width:40px}}</style>${"<div>".repeat(10)}${'<div class="card"><h2>A card</h2><b>One</b><p>Some words on it</p><div class="body"><p>More of <b>them</b></p></div></div>'.repeat(60)}${"</div>".repeat(10)}`,
  "a part of a page with its own sheet in it": `<section><style>@scope{:scope{display:grid;grid-template-columns:auto 1fr;padding:9px;background:#def}h2{grid-column:1 / -1}> p{color:#123}}</style><h2>A part</h2>${WORDS.repeat(40)}</section>`,
  ...Object.fromEntries([12, 20].map((n) => [`a part of a page with its own sheet in it, ${n} deep`, `${"<div>".repeat(n)}<section><style>@scope{:scope{display:grid;grid-template-columns:auto 1fr}}</style><h2>A part</h2>${WORDS.repeat(9)}</section>${"</div>".repeat(n)}`])),
  "classes named by what they are for": `<style>.hover\\:before\\:opacity-50:hover::before{opacity:.5}.\\31 ::before{opacity:.5}</style><p class="hover:before:opacity-50">Some words on it</p>${WORDS.repeat(5)}`,
  "what is made in all links but some, in many boxes": `<style>a:not(.x)::before{content:"";display:grid;grid-template-columns:auto 1fr}</style>${"<div>".repeat(20)}<p><a href="#a">A link</a> and <a class="x" href="#b">another</a></p>${WORDS.repeat(5)}${"</div>".repeat(20)}`,
  "a grid by how its class begins, and by a title, in many boxes": `<style>[class|="grid"],[*|title]{display:grid;grid-template-columns:auto 1fr}</style>${"<div>".repeat(20)}<div class="grid-two" title="Two">${WORDS.repeat(9)}</div>${"</div>".repeat(20)}`,
  "a scope in a rule, and rules in it": `<style>main{@scope (& > article){:scope{display:grid;grid-template-columns:1fr 2fr;& > p{color:#123;&:hover{color:red}}}}}</style><main>${"<article><b>One</b><p>Some words on it</p></article>".repeat(60)}</main>`,
  "a field that says what may be in it": `<form><input pattern="[a-z ]+" value="some words"><input type="email" placeholder="you@example.com"></form>${WORDS}`,
  "a sheet for a screen, and pictures by its width": `<style media="screen and (min-width:100px)">p{color:#123}</style><picture><source media="(min-width:9px)" srcset="a.png"><img sizes="(max-width:9px) 1px, 2px" alt=""></picture>${WORDS.repeat(5)}`,
  "a sheet of two thousand plain rules": `<style>${times(2000, (i) => `.card-${i}{color:var(--ink-${i % 9},#123);padding:${i % 20}px 12px;margin:0 auto;border-radius:8px;font-size:14px;line-height:1.5;letter-spacing:.01em;text-align:start}`)}</style><p class="card-1">Some words on a card</p>`,
};
const svgOf = (inside) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 500"><rect width="300" height="200" fill="#38c"/><foreignObject width="760" height="500"><div xmlns="http://www.w3.org/1999/xhtml">${inside}</div></foreignObject></svg>`;
const ICON = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="" width="24" height="24"><path d="M4 4h16v16H4z" fill="#38c"/></svg>';
/** Billions of parts in a few lines: gigabytes, wherever it is drawn. */
const MANY = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><defs><g id="a0"><path d="M0 0h1v1z"/></g>${times(12, (i) => `<g id="a${i + 1}">${`<use href="#a${i}"/>`.repeat(10)}</g>`)}</defs><use href="#a12"/></svg>`;

/** The Library's build of what draws a file, as the app's own build makes it: its scripts and what they fetch, by address. */
async function built() {
  const entry = join(mkdtempSync(join(tmpdir(), "pill-offstage-")), "entry.ts");
  const src = (p) => JSON.stringify(resolve(HERE, "../src", p));
  writeFileSync(entry, `export { sitPicture, sitSite } from ${src("deliverables/library/darkroom.ts")};\nexport { offstage } from ${src("deliverables/library/offstage.ts")};\nexport { siteStill } from ${src("deliverables/library/still.ts")};\n`);
  const { build } = await import("vite");
  const out = await build({
    configFile: false,
    logLevel: "silent",
    root: resolve(HERE, ".."),
    publicDir: false,
    worker: { format: "es" },
    build: { write: false, minify: true, target: "es2022", modulePreload: false, rolldownOptions: { input: entry, preserveEntrySignatures: "strict", output: { entryFileNames: "bundle.js" } } },
  });
  return new Map((Array.isArray(out) ? out[0] : out).output.map((o) => [`/${o.fileName}`, o.type === "chunk" ? o.code : o.source]));
}

const HOST_JS = `
import * as b from "/bundle.js";
const beats = [];
setInterval(() => beats.push(performance.now()), 10);
/** The longest the app was held up since \`from\`. */
window.heldSince = (from) => { const b = [from, ...beats.filter((t) => t > from), performance.now()]; return Math.round(Math.max(...b.slice(1).map((t, i) => t - b[i]))); };
window.draw = async (kind, name, text, { abortAfter } = {}) => {
  const ctl = new AbortController();
  const bytes = new TextEncoder().encode(text);
  let late = false;
  const s = { name, ext: kind, mime: kind === "svg" ? "image/svg+xml" : "text/html", url: "", streams: false, size: bytes.length, signal: ctl.signal, bytes: async () => bytes, hold: (u) => u, timed: (run) => run(), late: () => (late = true) };
  if (abortAfter !== undefined) setTimeout(() => ctl.abort(), abortAfter);
  const from = performance.now();
  const got = await (kind === "svg" ? b.sitPicture(s) : b.sitSite(s)).catch((e) => ({ k: e.constructor.name === "DOMException" ? e.name : "refused", why: String(e) }));
  const took = Math.round(performance.now() - from);
  await new Promise((r) => setTimeout(r, 60));
  return { k: got.k, title: got.title ?? "", blurb: got.blurb ?? "", src: got.src ?? "", why: got.why ?? "", late, took, held: window.heldSince(from) };
};
/** Whether this browser draws a file apart from the app. */
window.apart = async () => (await b.offstage(new AbortController().signal, async () => true)) === true;
/** The app kept busy for \`ms\`, in tasks of \`each\`, no longer than a moment between them. */
window.busy = (ms, each) => new Promise((ok) => {
  const from = performance.now();
  const task = () => {
    const at = performance.now();
    while (performance.now() - at < each);
    performance.now() - from < ms ? setTimeout(task, 0) : ok();
  };
  task();
});
/** A View's frame: how long it takes to answer. */
window.view = () => new Promise((ok) => {
  const f = document.createElement("iframe");
  f.sandbox = "allow-scripts";
  const channel = "0123456789abcdef01234567";
  addEventListener("message", (e) => {
    if (e.source !== f.contentWindow || e.source === null) return;
    if (e.data.type === "pill-frame-ready") f.contentWindow.postMessage({ type: "pill-frame-doc", channel, html: "<script>onmessage = () => parent.postMessage({ pong: 1 }, '*'); parent.postMessage({ up: 1 }, '*')</" + "script>" }, "*");
    if (e.data.up) ok(() => new Promise((r) => { const at = performance.now(); addEventListener("message", function on(e) { if (e.data?.pong) (removeEventListener("message", on), r(Math.round(performance.now() - at))); }); f.contentWindow.postMessage(1, "*"); }));
  });
  f.src = "/sandbox/frame.html#" + channel;
  document.body.append(f);
});
/** A page as it is written out to be drawn on the app's own thread. */
window.still = (html) => b.siteStill(html, "here").svg;
window.up = true;
`;

/** The frame's script is put in its page as it was built: it must import and export nothing. */
const scriptOf = (files) => [...files].find(([path]) => /offstage\.frame/.test(path) && path.endsWith(".js"))?.[1].toString();

let browser;
const hosts = [];
/** Pages of the app on a host with the drawing frame's page, and on one from before it. */
let now;
let old;
/** A page of the app in `b`, on a host where the drawing frame's page and script are as `draws` says: `page` may be a status for that request, which it is told, `script` how long it is kept waiting. */
let serve;
/** What the app's own build makes (`built`). */
let files;
/** The app's page at an address, in `b`. */
const open = async (url, b = browser) => {
  const p = await b.newPage();
  p.on("pageerror", (e) => console.error(`page: ${e.message}`));
  await p.goto(url);
  await p.waitForFunction("window.up === true", undefined, { timeout: 30_000 });
  return p;
};
before(async () => {
  files = await built();
  assert.ok(scriptOf(files), `the frame's script, among ${[...files.keys()].filter((f) => f.endsWith(".js"))}`);
  assert.doesNotMatch(scriptOf(files), /(?:^|[;}\n])\s*(?:import|export)\s*[{"'*\w]|\bimport\(/);
  serve = async (draws, b = browser) => {
    const server = createServer((req, res) => {
      const path = new URL(req.url, "http://x").pathname;
      const html = (body, more) => res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", ...more }).end(body);
      if (path === "/") return html('<!doctype html><title>App</title><body><script type="module" src="/host.js"></script></body>', { "content-security-policy": APP_CSP });
      if (path === "/sandbox/frame.html") return html(page("frame"), { "content-security-policy": FRAME_CSP });
      const status = path === "/sandbox/draw.html" && draws?.page?.(req);
      if (status) return res.writeHead(status).end();
      if (path === "/sandbox/draw.html" && draws) return html(page("draw"), { "content-security-policy": FRAME_CSP, [ISOLATION]: ISOLATED });
      const body = path === "/host.js" ? HOST_JS : files.get(path);
      if (body === undefined) return res.writeHead(404).end();
      const wait = /offstage\.frame/.test(path) ? (draws?.script?.() ?? 0) : 0;
      if (wait) return void setTimeout(() => res.writeHead(200, { "content-type": "text/javascript" }).end(body), wait);
      res.writeHead(200, { "content-type": /\.m?js$/.test(path) ? "text/javascript" : path.endsWith(".wasm") ? "application/wasm" : "application/octet-stream" }).end(body);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    hosts.push(server);
    return open(`http://127.0.0.1:${server.address().port}/`, b);
  };
  // As every other browser test of the app's runs Chrome, and as Chrome itself runs on a computer.
  browser = await launchBrowser({ flags: ["--site-per-process"] });
  [now, old] = [await serve({}), await serve(null)];
});
after(async () => {
  await browser?.close();
  for (const h of hosts) h.closeAllConnections(), h.close();
});

const draw = (p, kind, name, text, opts) => p.evaluate(([k, n, t, o]) => window.draw(k, n, t, o), [kind, name, text, opts]);
/** The most the app may be held up: by what it does for a file drawn apart, and by drawing one itself. */
const [APART_MOST, HERE_MOST] = [250, 1_500];

test("the drawing frame's page is the sandbox host page, word for word, but for what it says of itself", () => {
  const script = (html) => /<script>([^]*)<\/script>/.exec(html)[1];
  assert.equal(script(page("draw")), script(page("frame")));
  const desktop = readFileSync(resolve(HERE, "../../../desktop/src/page_server.rs"), "utf8");
  assert.ok(desktop.includes(`("${ISOLATION}", "${ISOLATED}")`), "and the desktop app serves it as the hub does");
});

test("whose thread a frame is on is told by whether the app ran while it was busy, and by nothing else that kept it", async () => {
  const { threadOf } = await load("deliverables/library/offstage", { "./offstage.frame.ts?worker&url": 'const scriptUrl = "";' });
  assert.equal(threadOf([99, 100, 110, 118, 131], 100, 130), "apart");
  // On one thread nothing of the app's runs in between, however soon before or after.
  assert.equal(threadOf([98, 99, 100, 130, 131, 132], 100, 130), "together");
  assert.equal(threadOf([101, 102, 128, 129], 100, 130), "together", "a clock a little off between two processes");
  // The app stood still for longer than the frame was busy: it was busy itself.
  assert.equal(threadOf([60, 180], 100, 130), null);
  assert.equal(threadOf([99, 190], 100, 130), null);
  assert.equal(threadOf([99, 115, 131], 100, 130), null, "once in between is too little to go by");
  assert.equal(threadOf([], 100, 130), null);
  assert.equal(threadOf(Array.from({ length: 500_000 }, (_, i) => i / 1_000), 100, 130), "apart", "however often it ran");
});

test("which way a file is drawn: apart in Chrome, here in the others and on a host from before the frame", async () => {
  for (const [p, apart] of [[now, BROWSER === "chromium"], [old, false]]) {
    const [got, took] = await p.evaluate(async () => { const from = performance.now(); return [await window.apart(), performance.now() - from]; });
    assert.equal(got, apart);
    assert.ok(took < 4_000, `known in ${took} ms: the first drawing waits for it`);
  }
});

test("no file made to take for ever holds up the app, in a page or in a drawing, and what comes after it is drawn", { timeout: 600_000 }, async () => {
  const apart = await now.evaluate(() => window.apart());
  let stopped = 0;
  for (const [p, host, most] of [[now, "now", apart ? APART_MOST : HERE_MOST], [old, "before", HERE_MOST]]) {
    for (const [name, inside] of Object.entries(HARM))
      for (const [kind, text] of [["html", htmlOf(inside)], ["svg", svgOf(inside)]]) {
        const got = await draw(p, kind, name, text);
        console.log(`${BROWSER} ${host} ${kind} ${name}: held ${got.held} ms, ${got.took} ms in all, ${got.late ? "stopped" : got.src ? "drawn" : got.k}`);
        assert.ok(got.held < most, `${host}, ${kind}, ${name}: the app was held up ${got.held} ms`);
        assert.ok(got.took < 8_000, `${host}, ${kind}, ${name}: ${got.took} ms`);
        if (kind === "html") assert.deepEqual([got.k, got.title], ["site", "Made to harm"], `${name}: said in its words at the least`);
        if (got.late) stopped++;
      }
    const next = await draw(p, "svg", "After", svgOf("<p>Some words on it</p>"));
    assert.ok(next.src && next.took < 2_000, `${host}: the next is drawn, in ${next.took} ms`);
  }
  if (apart) assert.ok(stopped >= 4, `${stopped}: these are files that take for ever where nothing is taken out of them`);
});

test("one thing over a great many cells, and words set wide by a drawing's own attributes, hold up no engine", async () => {
  const most = (await now.evaluate(() => window.apart())) ? APART_MOST : HERE_MOST;
  for (const [p, host, limit] of [[now, "now", most], [old, "before", HERE_MOST]])
    for (const [kind, text] of [["html", htmlOf(SPREAD_OUT.html)], ["svg", SPREAD_OUT.svg]]) {
      const got = await draw(p, kind, "Spread out", text);
      console.log(`${BROWSER} ${host} ${kind} spread out: held ${got.held} ms, ${got.took} ms in all, ${got.late ? "stopped" : got.src ? "drawn" : got.k}`);
      assert.ok(got.held < limit && got.took < 8_000, `${host}, ${kind}: ${JSON.stringify({ ...got, src: !!got.src })}`);
      if (kind === "svg" && host === "before") assert.ok(got.src, "a drawing of words is drawn all the same");
    }
});

test("a grid of a million lines, or cells, is never drawn on the app's thread, however it is worked out", async () => {
  // One that is no number to this browser is passed over by it: nothing is worked out, and the page is drawn.
  const needs = { "a length over a length": "max(1000px / 0.001px)", "a variable that takes itself from what it stands in": "calc(inherit(--a) * 1000)" };
  const keeps = await old.evaluate((css) => { const s = new CSSStyleSheet(); s.replaceSync(css); return s.cssRules.length > 0; }, `${CURLY}{top:0}`);
  assert.equal(keeps, BROWSER !== "firefox", "a rule with a ) in {} is kept");
  const vast = Object.entries(VAST).filter(([name]) => keeps || !name.endsWith("in {}"));
  for (const [name, inside] of vast) {
    if (needs[name] && !(await old.evaluate((of) => CSS.supports("grid-row", of), needs[name]))) continue;
    const got = await soon(name, 20_000, draw(old, "html", name, htmlOf(inside)));
    console.log(`${BROWSER} before html ${name}: held ${got.held} ms`);
    assert.deepEqual([got.k, got.src, got.title], ["site", "", "Made to harm"], `${name}: said in its words`);
    assert.ok(got.held < 500, `${name}: ${got.held} ms`);
  }
  // The same in a drawing, whose page is in it: one that is no XML would be refused for that alone.
  const xml = (inside) => svgOf(inside.replace(/&(?!amp;)/g, "&amp;"));
  for (const [name, inside] of vast.filter(([n]) => /sheet's own (?:style|namespace)|in a scope|called|by a prefix|not made in/.test(n))) {
    const text = xml(inside);
    assert.ok(await old.evaluate((t) => !new DOMParser().parseFromString(t, "image/svg+xml").querySelector("parsererror"), text), `${name}: a drawing`);
    const got = await soon(name, 20_000, draw(old, "svg", name, text));
    assert.deepEqual([got.k, got.src, got.held < 500], ["refused", "", true], `${name}, in a drawing: ${got.held} ms`);
  }
});

test("thousands of layers are never drawn on the app's thread, however they are listed", async () => {
  for (const [name, inside] of Object.entries(LAYERED)) {
    const got = await soon(name, 20_000, draw(old, "html", name, htmlOf(inside)));
    console.log(`${BROWSER} before html ${name}: held ${got.held} ms`);
    assert.deepEqual([got.k, got.src, got.title], ["site", "", "Made to harm"], `${name}: said in its words`);
    assert.ok(got.held < 500, `${name}: ${got.held} ms`);
  }
});

test("what a page says of itself is read though it was put by, and a rule for one browser is counted as any other", async () => {
  const made = await old.evaluate(async () => (await window.draw("html", "Said", '<!doctype html><title>Said</title><meta name="description" content="What its content=one is, and style=two">')).blurb);
  assert.equal(made, "What its content=one is, and style=two");
  const shown = await old.evaluate((html) => window.still(html), htmlOf(`<input value="Send (now)"><input value='${"(".repeat(40)}'><svg><rect width="calc(1px + 9px)" height=7 /></svg>${WORDS}`));
  assert.match(shown, /value="Send \(now\)"/);
  assert.match(shown, /width="calc\(1px \+ 9px\)"/);
  assert.match(shown, /height="7"/);
  assert.doesNotMatch(shown, /\({33}|[\u0298\u01c0-\u01c2]/);
  const field = await old.evaluate((html) => window.still(html), htmlOf(`<input pattern="a+" value="aa"><svg width="9" height="9"><pattern id="p" width="9" height="9"><path d="M0 0h1"/></pattern></svg><p>A pattern = a+</p>`));
  assert.match(field, /<pattern id="p"[^]*A pattern = a\+/);
  assert.doesNotMatch(field, /<input[^>]*pattern|[\u0298\u01c0-\u01c2]/);
  const vast = await draw(old, "html", "Old", htmlOf(`<style>@-moz-document url-prefix(){p{display:grid}b{grid-row:calc(1000 * 1000)}}</style>${own(60)}`));
  assert.equal(!!vast.src, BROWSER !== "firefox", "only the one that reads it has anything to refuse");
});

test("what a file comes to is counted in no time, whatever it is written as", { timeout: 300_000 }, async () => {
  const long = [];
  for (const [name, [kind, text]] of Object.entries(COUNTED)) {
    const got = await soon(name, 20_000, draw(old, kind, name, text));
    console.log(`${BROWSER} before ${kind} ${name}: held ${got.held} ms, ${got.took} ms in all, ${got.src ? "drawn" : got.k}`);
    if (got.held >= HERE_MOST) long.push(`${name}: the app was held up ${got.held} ms`);
  }
  assert.deepEqual(long, []);
  const next = await draw(old, "svg", "After", PLAIN);
  assert.ok(next.src && next.took < 2_000, `the next is drawn, in ${next.took} ms`);
});

test("one that comes to billions of parts is refused at once, wherever it is drawn", async () => {
  for (const p of [now, old])
    for (const [kind, text] of [["svg", MANY], ["html", htmlOf(MANY)]]) {
      const got = await draw(p, kind, "Many", text);
      assert.deepEqual([got.src, got.late, got.took < 1_000], ["", false, true], `${kind}: ${got.took} ms`);
    }
});

test("what a person makes is drawn, though a rule for harm once refused it", async () => {
  for (const [p, host] of [[now, "now"], [old, "before"]]) {
    for (const [name, inside] of Object.entries(ORDINARY)) {
      const got = await draw(p, "html", name, `<!doctype html><title>Made with care</title><p>Some words on it</p>${inside}`);
      assert.ok(got.k === "site" && got.src && !got.late, `${host}, ${name}: ${JSON.stringify(got)}`);
      assert.ok(got.held < HERE_MOST, `${host}, ${name}: ${got.held} ms`);
    }
    const icon = await draw(p, "svg", "Icon", ICON);
    assert.ok(icon.k === "picture" && icon.src, `${host}: an icon whose box says nothing: ${JSON.stringify(icon)}`);
  }
});

test("a file whose tile has gone is stopped where it is, and a View on the screen is never held up with one", { skip: BROWSER !== "chromium" && "files are drawn on the app's own thread here" }, async () => {
  const slow = htmlOf(HARM["a long quote, twenty-two times each"]);
  await draw(now, "svg", "Warm", svgOf("<p>Some words on it</p>"));
  const gone = await draw(now, "html", "Gone", slow, { abortAfter: 600 });
  assert.deepEqual([gone.k, gone.late], ["AbortError", false], "not known as slow: it was not given its time");
  assert.ok(gone.took < 900 && gone.held < APART_MOST, JSON.stringify(gone));
  const next = await draw(now, "svg", "After", svgOf("<p>Some words on it</p>"));
  assert.ok(next.src && next.took < 1_500, `the next is drawn, in ${next.took} ms`);
  const [answers, got] = await now.evaluate(async (text) => {
    const ask = await window.view();
    const drawing = window.draw("html", "Beside", text);
    const answers = [];
    for (let i = 0; i < 6; i++) (await new Promise((r) => setTimeout(r, 400)), answers.push(await ask()));
    return [answers, await drawing];
  }, slow);
  assert.equal(got.late, true);
  assert.ok(Math.max(...answers) < 250, `a View beside it answers in ${answers} ms`);
});

const PLAIN = svgOf("<p>Some words on it</p>");
/** `wait`, or a failure that says what was waited for: a page that is held up answers nothing. */
const soon = (what, ms, wait) => {
  let timer;
  return Promise.race([wait, new Promise((_, no) => (timer = setTimeout(() => no(new Error(`${what}: no answer in ${ms} ms`)), ms)))]).finally(() => clearTimeout(timer));
};
const apartOnly = { skip: BROWSER !== "chromium" && "no frame runs apart here" };

test("with the graphics card drawing for the app, what is drawn apart still never holds it up", { ...apartOnly, timeout: 120_000 }, async (t) => {
  // The card, or what stands for one here, is one process for all the browser: a frame's work there outlives the frame.
  const flags = ["--site-per-process", "--ignore-gpu-blocklist", "--enable-gpu-rasterization", "--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"];
  const b = await launchBrowser({ whole: true, flags });
  t.after(() => soon("closing", 5_000, b.close()).catch(() => undefined));
  const p = await serve({}, b);
  await soon("the first", 10_000, draw(p, "svg", "Warm", PLAIN));
  const { gpu } = await (await b.newBrowserCDPSession()).send("SystemInfo.getInfo");
  assert.deepEqual([gpu.featureStatus["2d_canvas"], gpu.featureStatus.rasterization].map((s) => /^enabled/.test(s)), [true, true], `the card draws: ${JSON.stringify(gpu.featureStatus)}`);
  const svg = (inside) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 500">${inside}</svg>`;
  const rects = (n) => '<rect width="760" height="500" filter="url(#f)"/>'.repeat(n);
  const files = {
    "a blur on every box": ["html", htmlOf(`<style>b{position:absolute;inset:0;background:#38c1;filter:blur(40px)}</style>${"<b></b>".repeat(3_000)}`)],
    "dots round boxes tall by where they end": ["html", htmlOf(HARM["dots round boxes tall by where they end"])],
    "shapes spread by two hundred": ["svg", svg(`<filter id="f"><feMorphology operator="dilate" radius="200"/></filter>${rects(200)}`)],
    "noise on noise": ["svg", svg(`<filter id="f"><feTurbulence baseFrequency=".9" numOctaves="200"/></filter>${rects(300)}`)],
  };
  for (const [name, [kind, text]] of Object.entries(files)) {
    const got = await soon(name, 12_000, draw(p, kind, name, text));
    console.log(`card ${kind} ${name}: held ${got.held} ms, ${got.took} ms in all, ${got.late ? "stopped" : got.src ? "drawn" : got.k}`);
    assert.ok(got.held < APART_MOST && got.took < 8_000, `${name}: ${JSON.stringify({ ...got, src: !!got.src })}`);
    // The app's own canvas is the card's: this one waits for whatever is left there.
    const next = await soon(`after ${name}`, 5_000, draw(p, "svg", "After", PLAIN));
    assert.ok(next.src && next.took < 2_000 && next.held < APART_MOST, `after ${name}: ${next.took} ms, held ${next.held} ms`);
  }
});

test("a frame that dies before it is known where it runs holds up nothing that waits behind it", apartOnly, async () => {
  const p = await open(now.url());
  const died = [];
  await p.exposeFunction("kill", async () => {
    const frame = p.frames().find((f) => f.url().includes("/sandbox/draw"));
    const its = await p.context().newCDPSession(frame);
    // It never answers: its process is gone.
    its.send("Page.crash").catch(() => undefined);
    died.push(1);
  });
  await p.evaluate(() => {
    addEventListener("message", function on(e) {
      if (e.data?.type !== "pill-offstage") return;
      removeEventListener("message", on);
      window.kill();
      // Held here so that it is dead before it is asked anything.
      const from = performance.now();
      while (performance.now() - from < 1_500);
    });
  });
  const got = await soon("the first", 12_000, draw(p, "svg", "First", PLAIN));
  assert.equal(died.length, 1);
  assert.match(got.why ?? "", /did not answer/, JSON.stringify(got));
  assert.equal(got.late, false, "nothing is known of the file");
  const next = await soon("the next", 8_000, draw(p, "svg", "Next", PLAIN));
  assert.ok(next.src && next.took < 3_000, JSON.stringify({ ...next, src: !!next.src }));
  assert.equal(await p.evaluate(() => document.querySelectorAll(".dlv-offstage").length), 1, "the dead one was taken down");
  assert.equal(await p.evaluate(() => window.apart()), true);
  await p.close();
});

test("an app too busy to tell where a frame runs is asked again, and is never taken for one that has no thread to spare", apartOnly, async () => {
  const p = await open(now.url());
  const inBusy = (each) => p.evaluate(async ([each, text]) => (await Promise.all([window.busy(2_500, each), window.draw("svg", "Busy", text)]))[1], [each, PLAIN]);
  for (const each of [80, 120, 200]) {
    const got = await soon(`first, in tasks of ${each} ms`, 10_000, inBusy(each));
    assert.ok(got.src || /can't be told/.test(got.why), `drawn, or left for later: ${JSON.stringify({ ...got, src: !!got.src })}`);
  }
  assert.equal(await p.evaluate(() => window.apart()), true, "once the app is at rest");
  // Known now. The frame is let go of when it has been idle, and the next is asked for in an app as busy.
  for (const each of [120, 200]) {
    await p.waitForFunction(() => !document.querySelector(".dlv-offstage"), undefined, { timeout: 12_000 });
    const got = await soon(`again, in tasks of ${each} ms`, 10_000, inBusy(each));
    assert.ok(got.src || /can't be told/.test(got.why), JSON.stringify({ ...got, src: !!got.src }));
    assert.equal(await p.evaluate(() => window.apart()), true);
  }
  await p.close();
});

test("a host that is just starting, or slow, is asked again: only one with no page for the frame has none", apartOnly, async () => {
  let down = true;
  let waits = 2_000;
  const p = await serve({ page: () => down && 503, script: () => waits });
  const gone = await draw(p, "svg", "Gone", PLAIN, { abortAfter: 300 });
  assert.deepEqual([gone.k, gone.took < 900], ["AbortError", true], "its tile went while the script was on its way");
  waits = 0;
  const early = await soon("while it starts", 12_000, draw(p, "svg", "Early", PLAIN));
  assert.match(early.why ?? "", /did not start/, JSON.stringify({ ...early, src: !!early.src }));
  down = false;
  assert.equal(await p.evaluate(() => window.apart()), true);
  assert.ok((await draw(p, "svg", "After", PLAIN)).src);
  await p.close();
});

test("a host that has the frame's page but did not send it just then is asked again, and one that never does is not asked for ever", apartOnly, async () => {
  const told = (p) => soon("where its frames run", 12_000, p.evaluate(() => window.apart().catch((e) => String(e))));
  // Asked whether it has the page, it says yes; the frame alone is told to come back later.
  let once = true;
  const p = await serve({ page: (req) => req.headers["sec-fetch-dest"] === "iframe" && once && ((once = false), 503) });
  assert.equal(await told(p), true, "asked for again at once");
  assert.equal(once, false, "and it was refused the first time");
  await p.close();
  // The page itself cannot be had, whoever asks, though it is said to be there.
  let down = true;
  const q = await serve({ page: (req) => req.method === "GET" && down && 503 });
  for (let i = 0; i < 3; i++) assert.match(String(await told(q)), /did not start/);
  down = false;
  assert.equal(await told(q), true);
  await q.close();
  const never = await serve({ page: (req) => req.headers["sec-fetch-dest"] === "iframe" && 503 });
  const from = Date.now();
  assert.equal(await told(never), false, "it is drawn by the app");
  assert.ok(Date.now() - from < 5_000, `known in ${Date.now() - from} ms: the first file waits for it`);
  assert.ok((await draw(never, "svg", "After", PLAIN)).src);
  await never.close();
});

test("a tab put away settles nothing of where its frames run", async () => {
  const p = await open(now.url());
  const away = (yes) => p.evaluate((yes) => void Object.defineProperty(document, "hidden", { configurable: true, get: () => yes }), yes);
  const told = () => p.evaluate(() => window.apart().catch((e) => String(e)));
  await away(true);
  const first = await told();
  BROWSER === "chromium" ? assert.equal(first, true) : assert.match(String(first), /can't be told/);
  await away(false);
  assert.equal(await told(), BROWSER === "chromium");
  await p.close();
});

// The same script in the page the desktop app's shell gives it (`pill/desktop/src/offstage.rs`, `PAGE`), at the top of a
// page of its own: in WebKit, the one it is made for, and in the others. The shell here is a stand-in that passes on what is
// asked and what is said; the shell's own half, its walls and its stopping of a file, is tested in `pill/desktop`.
const SHELL_PAGE = /const PAGE: &str = r#"([^]*?)"#;/.exec(readFileSync(resolve(HERE, "../../../desktop/src/offstage.rs"), "utf8"))?.[1];
const TOKEN = "0123456789abcdef0123456789abcdef";

/** A hidden view on `code`: `ask` is answered as the script answers, `sent` is all it has sent the shell. */
async function shellView(code) {
  const p = await browser.newPage();
  const sent = [];
  const waiting = new Map();
  let ready;
  const up = new Promise((ok) => (ready = ok));
  await p.exposeFunction("toShell", (text) => {
    const told = JSON.parse(text);
    sent.push(told);
    if (told.t === "ready") ready();
    waiting.get(told.n)?.(told);
  });
  await p.evaluate(() => void Object.defineProperty(window, "webkit", { configurable: true, value: { messageHandlers: { pillOffstage: { postMessage: (text) => void window.toShell(text) } } } }));
  const words = { __NONCE__: "bm9uY2U", __TOKEN__: TOKEN, __CODE__: code };
  await p.setContent(SHELL_PAGE.replace(/__(?:NONCE|TOKEN|CODE)__/g, (w) => words[w]));
  await soon("the view's script", 10_000, up);
  let n = 0;
  const post = (token, asked) => p.evaluate(([t, a]) => window.pillOffstage(t, a), [token, asked]);
  return { p, sent, post, ask: (q) => soon(q.t, 10_000, new Promise((ok, no) => (waiting.set(++n, ok), post(TOKEN, { ...q, n }).catch(no)))) };
}

/** The app's page in a shell that has such a view: the desktop app's, or a phone's by its name. `asked`: what it was asked, by name. */
async function inShell(phone = null) {
  const p = await browser.newPage();
  p.on("pageerror", (e) => console.error(`page: ${e.message}`));
  const asked = [];
  let view = null;
  const failed = (told) => {
    if (told.t === "failed") throw new Error("failed");
    return told;
  };
  const does = {
    async open({ code, as, text, side }) {
      if (view?.code !== code) view = { code, ...(await shellView(code)) };
      const { drawn, title, blurb } = failed(await view.ask({ t: "open", as, text, side }));
      return { sessionId: "s1", drawn, title, blurb };
    },
    paint: async ({ across, down, x, y, w, h }) => ({ pngBase64: failed(await view.ask({ t: "paint", across, down, x, y, w, h })).png }),
    async close() {
      await view?.p.close();
      view = null;
    },
  };
  await p.exposeFunction("shell", async (name, q) => {
    asked.push({ name, ...q });
    return { got: await does[name](q).catch((e) => ({ refused: e.message })) };
  });
  await p.addInitScript((phone) => {
    const ask = (name) => async (q) => {
      const { got } = await window.shell(name, q);
      if (got?.refused) throw got.refused;
      return got;
    };
    if (phone) return void (window.Capacitor = { getPlatform: () => phone, Plugins: { PillNative: { offstageOpen: ask("open"), offstagePaint: ask("paint"), offstageClose: ask("close") } } });
    window.__PILL_DESKTOP__ = { offstage: Object.freeze({ version: 1, open: ask("open"), paint: ask("paint"), close: ask("close") }) };
  }, phone);
  await p.goto(now.url());
  await p.waitForFunction("window.up === true", undefined, { timeout: 30_000 });
  return { p, asked, view: () => view };
}

test("in a shell with a view for it, a file is drawn there and not in a frame, in every browser", { timeout: 120_000 }, async () => {
  const { p, asked, view } = await inShell();
  assert.equal(await p.evaluate(() => window.apart()), true);
  const svg = await draw(p, "svg", "Plain", PLAIN);
  assert.deepEqual([!!svg.src, svg.late], [true, false], JSON.stringify(svg).slice(0, 400));
  const site = await draw(p, "html", "Page", htmlOf("<p>More words</p>"));
  assert.deepEqual([site.k, site.title, !!site.src, site.late], ["site", "Made to harm", true, false], JSON.stringify(site).slice(0, 400));
  assert.equal(await p.evaluate(() => document.querySelectorAll(".dlv-offstage").length), 0, "no frame was made");
  assert.ok(asked.filter((a) => a.name === "paint" && a.across !== 8).length >= 2);
  assert.deepEqual(asked.slice(0, 2).map((a) => [a.name, a.as ?? a.across]), [["open", "drawing"], ["paint", 8]], "it painted before it had a file");
  assert.deepEqual([...new Set(asked.filter((a) => a.name === "open").map((a) => a.as))].sort(), ["drawing", "site"]);
  assert.ok(view().sent.every((m) => m.type === "pill-offstage-native" && m.token === TOKEN));
  await view().p.close();
  await p.close();
});

test("in a phone's app, a file is drawn in the view its shell keeps, and not in a frame", { timeout: 120_000 }, async () => {
  for (const phone of ["android", "ios"]) {
    const { p, asked, view } = await inShell(phone);
    assert.equal(await p.evaluate(() => window.apart()), true);
    for (const [kind, file] of [["svg", PLAIN], ["html", htmlOf("<p>More words</p>")]]) {
      const got = await draw(p, kind, kind, file);
      assert.ok(got.src && !got.late, `${phone}, ${kind}: ${JSON.stringify(got).slice(0, 400)}`);
    }
    assert.ok(asked.filter((a) => a.name === "paint" && a.across !== 8).length >= 2, "the view drew both");
    assert.equal(await p.evaluate(() => document.querySelectorAll(".dlv-offstage").length), 0, "no frame was made");
    await view().p.close();
    await p.close();
  }
});

test("the script in the shell's page hands over the points it drew, and hears the shell alone", { timeout: 120_000 }, async () => {
  const { p, view } = await inShell();
  assert.equal(await p.evaluate(() => window.apart()), true);
  const { code } = view();
  const v = await shellView(code);
  assert.deepEqual(v.sent.map((m) => [m.n, m.t]), [[0, "ready"]]);
  assert.deepEqual(await v.p.evaluate((token) => [typeof window.offstageToken, typeof window.offstageNative, document.scripts.length, document.documentElement.outerHTML.includes(token), String(window.pillOffstage).includes(token)].join(), TOKEN), "undefined,undefined,0,false,false", "the token is nowhere a file could reach");
  // Words and boxes in a <foreignObject> too: a browser that holds such points back would give none.
  const inside = '<div style="position:absolute;left:400px;top:0;width:360px;height:500px;background:rgb(200,40,40)"></div>';
  const page = '<!doctype html><title>T</title><body style="margin:0;background:rgb(200,40,40)"><p style="margin:0;height:2000px">Some words on it</p>';
  for (const [as, text] of [["drawing", svgOf(inside)], ["slide", svgOf(inside)], ["site", page]]) {
    const opened = await v.ask({ t: "open", as, text, side: 760 });
    assert.deepEqual([opened.t, opened.drawn], ["opened", true], as);
    const told = await v.ask({ t: "paint", across: 380, down: 250, x: 0, y: 0, w: 380, h: 250 });
    assert.equal(told.t, "painted", `${BROWSER}: the points of a ${as}`);
    const got = await p.evaluate(async (png) => {
      const i = new Image();
      await new Promise((ok, no) => ((i.onload = ok), (i.onerror = () => no(new Error("No picture"))), (i.src = `data:image/png;base64,${png}`)));
      const c = Object.assign(document.createElement("canvas"), { width: i.width, height: i.height }).getContext("2d");
      c.drawImage(i, 0, 0);
      return [i.width, i.height, ...c.getImageData(300, 100, 1, 1).data];
    }, told.png);
    assert.deepEqual(got.slice(0, 2), [380, 250]);
    assert.ok([200, 40, 40, 255].every((c, i) => Math.abs(got[i + 2] - c) < 12), `${BROWSER}, ${as}: ${got}`);
  }
  // An emoji where its title and its first words are cut: half of one is not read by the shell, and what it is in is lost.
  const long = `${"a".repeat(219)}\u{1F680} and more`;
  const cut = await v.ask({ t: "open", as: "site", text: `<!doctype html><title>${long}</title><p>${long}</p>`, side: 0 });
  assert.deepEqual([cut.title, cut.blurb], [`${"a".repeat(219)}\uFFFD`, `${"a".repeat(219)}\uFFFD`]);
  const before = v.sent.length;
  await v.post("another", { t: "open", as: "site", text: page, side: 0, n: 99 });
  assert.equal((await v.ask({ t: "spin", ms: 1 })).t, "failed", "it has no thread to be told of");
  assert.equal(v.sent.length, before + 1, "and who has not its token is not answered");
  assert.equal((await v.ask({ t: "open", as: "drawing", text: "no drawing", side: 760 })).drawn, false);
  assert.equal((await v.ask({ t: "paint", across: 9, down: 9, x: 0, y: 0, w: 9, h: 9 })).t, "failed");
  for (const q of [v.p, view().p, p]) await q.close();
});
