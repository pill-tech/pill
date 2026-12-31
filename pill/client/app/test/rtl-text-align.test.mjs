// Words align by their own direction, never a physical side (itm_01MADMSY, #47534/#47682 residual): the board's
// `.scr{text-align:left}` (board9c.css) and every sibling `text-align:left|right` across the app pinned a right-to-left
// page's lines to the physical left edge, over the `start` a line inherits. Each now says `start` or `end`, which is
// the same as `left`/`right` left to right, and turns with `dir="rtl"`.
//
// The Deliverables surface (src/deliverables/) is its own track (itm_01MADA8BN7MW90Z5YV7A3CZ1EA): its physical rules
// are held to a budget here, never more, until that track says them logically too.
//
// The third test reads the built stylesheets in a headless Chrome (CHROME and dist/), so CI's browser-free run
// leaves it to `npm test`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join, relative, sep } from "node:path";
import { pathToFileURL } from "node:url";
import { chromeAt } from "./browser.mjs";

const SRC = join(import.meta.dirname, "../src");
const DIST = join(import.meta.dirname, "../dist/assets");
const noComments = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "");
/** A selector that asks what an element's inline style says (`[style*="text-align:left"]`, a sheet's cells) aligns nothing. */
const noStyleTests = (s) => s.replace(/\[style[*^$~|]?=(?:"[^"]*"|'[^']*')\]/g, "");
/** A physical alignment in any form the app writes one: a stylesheet's or a style string's `text-align:left`, a style
 *  object's `"text-align": "right"`, and an element's `style.textAlign = "left"` (or a `textAlign: "left"` style
 *  object). A canvas context's `textAlign` (`ctx.`, `c.`, `g.`, `context.`) is where a drawn label anchors, not the page's
 *  direction, and is left out. */
const PHYSICAL = new RegExp(
  [
    String.raw`text-align\s*:\s*(?:left|right)\b`,
    String.raw`["']text-align["']\s*:\s*["'](?:left|right)["']`,
    String.raw`(?<!\b(?:ctx|c|g|context)\.)\btextAlign\s*[:=]\s*["'](?:left|right)["']`,
  ].join("|"),
  "g",
);
/** The one physical side a rule may say outside Deliverables: `right` for a right-to-left page's words that read in
 *  their own order (`unicode-bidi:plaintext`, a role's description in roles.css). Under `plaintext`, `start` is each
 *  paragraph's own start, so an English one would leave the page's edge. All three must be in the one rule, spaced or
 *  broken over lines as PHYSICAL reads them. */
const PLAINTEXT_RTL = /\[dir=rtl\][^{}]*\{(?=[^{}]*unicode-bidi\s*:\s*plaintext\b)[^{}]*text-align\s*:\s*right\b[^{}]*\}/g;
/** The physical rules the Deliverables surface still has, never more: 10, with no room left. Two are on purpose (its
 *  own right-to-left track, itm_01MADA8BN7MW90Z5YV7A3CZ1EA): a note's body and a reply's words say `left`, with a
 *  `:is([dir=rtl],[dir=rtl] *)` twin saying `right`, for the reason above. */
const DELIVERABLES_BUDGET = 10;

const sources = () =>
  readdirSync(SRC, { recursive: true })
    .filter((f) => [".css", ".ts", ".tsx"].includes(extname(f)))
    .map((f) => [relative(SRC, join(SRC, f)), readFileSync(join(SRC, f), "utf8")]);
const isDeliverables = (f) => f.split(sep)[0] === "deliverables";

test("no stylesheet or inline style outside Deliverables aligns words to a physical side; Deliverables holds its budget", () => {
  const found = [];
  let deliverables = 0;
  for (const [f, text] of sources()) {
    const css = f.endsWith(".css");
    const rules = css ? noStyleTests(noComments(text)) : text;
    const body = css && !isDeliverables(f) ? rules.replace(PLAINTEXT_RTL, "") : rules;
    for (const line of body.split("\n")) {
      const n = (line.match(PHYSICAL) ?? []).length;
      if (!n) continue;
      if (isDeliverables(f)) deliverables += n;
      else found.push(`${f}: ${line.trim().slice(0, 160)}`);
    }
  }
  assert.deepEqual(found, [], "say text-align:start or end");
  assert.ok(deliverables <= DELIVERABLES_BUDGET, `Deliverables' physical text-align: ${deliverables} > ${DELIVERABLES_BUDGET}`);
});

test("the physical-alignment pattern catches each form the app could write, and never a canvas label's anchor", () => {
  const n = (t) => (t.match(PHYSICAL) ?? []).length;
  for (const t of [".a{text-align:left}", ".a{text-align: right !important}", 'style={{ "text-align": "right" }}', "el.style.textAlign = 'left'", 'c.style.textAlign = "left"', '{ textAlign: "right" }']) assert.equal(n(t), 1, t);
  for (const t of ['ctx.textAlign = "left"', 'g.textAlign = "right"', 'c.textAlign = "right"', 'context.textAlign="left"', 'ctx.textAlign = p.anchor === "end" ? "right" : "left"', ".a{text-align:start}", ".a{text-align:end}", 'textAlign: "center"']) assert.equal(n(t), 0, t);
  assert.equal(n(noStyleTests('td:is(.is-left,[style*="text-align:left"]){padding:0}')), 0, "a test of an inline style");
  assert.equal(n(noStyleTests('td[style*="text-align:left"]{text-align:right}')), 1, "the rule after one");
  const kept = (t) => n(t.replace(PLAINTEXT_RTL, ""));
  const RTL = ".d:is([dir=rtl], [dir=rtl] *)";
  for (const t of [
    ".d:is([dir=rtl],[dir=rtl] *){text-align:right;unicode-bidi:plaintext}",
    `${RTL} { text-align: right; unicode-bidi: plaintext; }`,
    `${RTL} { unicode-bidi: plaintext; text-align: right; }`,
    `${RTL} {\n  unicode-bidi : plaintext;\n  text-align : right;\n}`,
  ]) assert.equal(kept(t), 0, `plaintext words on a right-to-left page's edge: ${t}`);
  for (const t of [".d{text-align:right;unicode-bidi:plaintext}", ".d:is([dir=rtl],[dir=rtl] *){text-align:right}", ".d:is([dir=rtl],[dir=rtl] *){text-align:left;unicode-bidi:plaintext}", ".d { text-align: right; unicode-bidi: plaintext; }", `${RTL} { text-align: right; }`, `${RTL} { text-align: left; unicode-bidi: plaintext; }`, `${RTL} { unicode-bidi: plaintext; }\n.e { text-align: right; }`]) assert.equal(kept(t), 1, t);
});

test("the board's screen (.scr) starts its words by their direction", () => {
  const board = noComments(readFileSync(join(SRC, "design/board9c.css"), "utf8"));
  const [scr] = [...board.matchAll(/(?:^|\})\s*\.scr\{([^}]*)\}/g)].map((m) => m[1]);
  assert.ok(scr, "the .scr rule");
  assert.match(scr, /(?:^|;)text-align:start;/);
});

const skip = (!process.env.CHROME && "CHROME is not set") || (!existsSync(DIST) && "no build");

/** Each probe: markup in a 320px `.scr` (one element marked `data-p`), and the edge its words stand on. */
const PROBES = [
  { name: "board screen's line", html: `<p data-p style="margin:0">ab</p>`, side: "start" },
  { name: "board table cell", html: `<table class="tb" style="width:100%;table-layout:fixed"><tr><td data-p>ab</td></tr></table>`, side: "start" },
  { name: "places count", html: `<div class="plc"><table class="ptb" style="width:100%;table-layout:fixed"><tr><td>name</td><td class="nr" data-p>12</td></tr></table></div>`, side: "end" },
  { name: "canvas table number", html: `<table class="vtbl" style="width:100%;table-layout:fixed"><tr><td>name</td><td class="n" data-p>12</td></tr></table>`, side: "end" },
  // No rule of its own (a sheet's column letters): the browser would centre it under a parent that aligns `start` (app.css).
  { name: "plain table head", html: `<table style="width:100%;table-layout:fixed"><tr><th data-p>ab</th></tr></table>`, side: "start" },
  { name: "canvas table head", html: `<table class="vtbl" style="width:100%;table-layout:fixed"><tr><th data-p>ab</th></tr></table>`, side: "start" },
];

const page = (sheets) => `<!doctype html><html lang="en"><head><meta charset="utf-8">
${sheets.map((s) => `<link rel="stylesheet" href="${pathToFileURL(s)}">`).join("\n")}
<style>*,*::before,*::after{transition:none!important;animation:none!important}#w>section{width:320px;margin:8px}</style>
</head><body><div id="w">${PROBES.map((p, i) => `<section class="scr" data-i="${i}">${p.html}</section>`).join("")}</div>
<script>
const n = ${PROBES.length};
const read = () => Array.from({ length: n }, (_, i) => {
  const e = document.querySelector('section[data-i="' + i + '"] [data-p]'), cs = getComputedStyle(e), r = e.getBoundingClientRect();
  const g = document.createRange(); g.selectNodeContents(e); const t = g.getBoundingClientRect();
  const left = r.left + parseFloat(cs.borderLeftWidth) + parseFloat(cs.paddingLeft), right = r.right - parseFloat(cs.borderRightWidth) - parseFloat(cs.paddingRight);
  return { align: cs.textAlign, dir: cs.direction, atLeft: Math.abs(t.left - left) <= 1.5, atRight: Math.abs(t.right - right) <= 1.5, spare: Math.round(right - left - t.width) };
});
const root = document.documentElement, w = document.getElementById("w");
const out = { ltr: read() };
root.dir = "rtl"; out.root = read(); root.removeAttribute("dir");
w.dir = "rtl"; out.above = read(); w.removeAttribute("dir");
out.sheets = [...document.styleSheets].filter((s) => s.href).length;
const pre = document.createElement("pre"); pre.id = "out"; pre.textContent = JSON.stringify(out); document.body.append(pre);
</script></body></html>`;

test("in the built app's sheets the board's words stand on their start (or a count on its end) under dir=\"rtl\", as before left to right", { skip }, () => {
  const chrome = chromeAt();
  const sheets = readdirSync(DIST).filter((n) => n.endsWith(".css")).map((n) => join(DIST, n));
  const dir = mkdtempSync(join(tmpdir(), "pill-rtl-align-"));
  try {
    const at = join(dir, "probe.html");
    writeFileSync(at, page(sheets));
    const args = ["--headless", "--no-first-run", `--user-data-dir=${join(dir, "profile")}`, "--allow-file-access-from-files", "--virtual-time-budget=10000", "--dump-dom", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), pathToFileURL(at).href];
    const dom = execFileSync(chrome, args, { encoding: "utf8", timeout: 60_000, stdio: ["ignore", "pipe", "ignore"] });
    const m = /<pre id="out">([^<]*)<\/pre>/.exec(dom);
    assert.ok(m, "the probe page ran");
    const out = JSON.parse(m[1].replace(/&quot;/g, '"').replace(/&amp;/g, "&"));
    assert.equal(out.sheets, sheets.length, "every built stylesheet loaded");
    PROBES.forEach((p, i) => console.log(`${p.name}: ltr=${JSON.stringify(out.ltr[i])} | rtl root=${JSON.stringify(out.root[i])} | rtl above=${JSON.stringify(out.above[i])}`));
    PROBES.forEach((p, i) => {
      for (const [k, rtl] of [["ltr", false], ["root", true], ["above", true]]) {
        const o = out[k][i];
        assert.equal(o.align, p.side, `${p.name} (${k}): text-align`);
        assert.equal(o.dir, rtl ? "rtl" : "ltr", `${p.name} (${k}): direction`);
        assert.ok(o.spare >= 20, `${p.name} (${k}): room to show a wrong side (${o.spare}px)`);
        // Left to right, start is the left edge (as `left` was); right to left, the right edge.
        const onLeft = (p.side === "start") !== rtl;
        assert.ok(onLeft ? o.atLeft && !o.atRight : o.atRight && !o.atLeft, `${p.name} (${k}): words on the ${onLeft ? "left" : "right"} edge ${JSON.stringify(o)}`);
      }
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
