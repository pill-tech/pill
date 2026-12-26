// The built stylesheets' right-to-left rules in a headless Chrome (#33968 N3): each one that once said `:dir(rtl)`,
// which the build lowered to a `:lang()` list no `dir="rtl"` page matches (css-dir-lowering.test.mjs), now turns its
// element when a `dir="rtl"` is on the page's root or on any element above it, and leaves it as it was left to right.
//
// Transitions and animations are held still, so each value read is the one the rule sets, not a first frame, and
// the one colour a probed rule draws with (`--control-g`) is given, as the app's theme gives it. A Select's chevron is
// not probed: its `inset-inline` already turns it, so its right-to-left rule (r5c-polish.css) changes nothing to see.
//
// It needs a headless Chrome (CHROME) and a build (dist/), so CI's browser-free run leaves it to `npm test`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { chromeAt } from "./browser.mjs";

const DIST = join(import.meta.dirname, "../dist/assets");
const skip = (!process.env.CHROME && "CHROME is not set") || (!existsSync(DIST) && "no build");

const MIRROR = "matrix(-1, 0, 0, 1, 0, 0)";
/** Each probe: its markup (one element marked `data-p`), the property read on it, and what right to left says. */
const PROBES = [
  { name: "thread seam chevron", html: `<div class="th"><button class="hseam-btn"><span class="chv" data-p></span></button></div>`, prop: "transform", rtl: (v) => v === MIRROR },
  { name: "deliverable back chevron", html: `<div class="dlv-rev-back"><span class="ic" data-p></span></div>`, prop: "transform", rtl: (v) => v === MIRROR },
  { name: "settings More dots", html: `<button class="us-more u-ib"><span class="u-ic" data-p></span></button>`, prop: "translate", rtl: (v) => v === "-4px" },
  { name: "settings row chevron", html: `<div class="us-row-go"><svg class="ic"><use data-p></use></svg></div>`, prop: "translate", rtl: (v) => v === "-8px" },
  { name: "settings row chevron's way", html: `<div class="us-row-go"><svg class="ic" data-turns><use href="#i-chev" data-p></use></svg></div>`, prop: "scale", rtl: (v) => v === "-1 1" },
  { name: "settings row end chevron's way", html: `<span class="us-row-e"><svg class="ic" data-turns><use href="#i-chev" data-p></use></svg></span>`, prop: "scale", rtl: (v) => v === "-1 1" },
  { name: "nav row chevron's way", html: `<button class="nvr"><svg class="ic nvv" data-turns><use href="#i-chev" data-p></use></svg></button>`, prop: "scale", rtl: (v) => v === "-1 1" },
  { name: "a Settings row's arrow out", html: `<span class="us-row-e"><svg class="ic s" data-turns="all"><use href="#i-open" data-p></use></svg></span>`, prop: "scale", rtl: (v) => v === "-1 1" },
  { name: "a page's arrow out", html: `<svg class="ic s" data-turns="all" data-p></svg>`, prop: "scale", rtl: (v) => v === "-1 1" },
  // Slides' own pairs, inside a deliverable: Previous and Next point apart right to left too, never both one way.
  ...["i-arrow-l", "i-go"].flatMap((i) => [
    { name: `Slides, the show's ${i}`, html: `<div class="dlv-sp-show" data-open="true"><div class="dlv-sp-show-bar"><button class="dlv-sp-show-btn"><svg class="ic" data-turns="all" data-p><use href="#${i}"></use></svg></button></div></div>`, prop: "scale", rtl: (v) => v === "-1 1" },
    { name: `Slides, Move slide's ${i}`, html: `<div class="dlv dlv-deck dlv-office-deck"><button class="dlv-tool is-icon"><svg class="ic" data-turns="all" data-p><use href="#${i}"></use></svg></button></div>`, prop: "scale", rtl: (v) => v === "-1 1" },
  ]),
  { name: "outcome strip", html: `<div class="s10e"><div class="cnt oc-strip" data-p></div></div>`, prop: "background-position", rtl: (v) => /^0(?:px|%) 100%$/.test(v) },
  { name: "sidebar row actions fade", html: `<div class="col"><ul><li class="trw"><span class="ra" data-p></span></li></ul></div>`, prop: "background-image", rtl: (v) => v.startsWith("linear-gradient(270deg") },
  { name: "integration tabs end fade", html: `<div class="um-int-tabs" data-fade="end" data-p></div>`, prop: "mask-image", rtl: (v) => v.startsWith("linear-gradient(270deg") },
  // itm_01MADHKFXEHRZ2PM096W8CXVXA: the PDF bar's two rows mirror their end fades (pdf-editor.css). A gradient built
  // over a `var()` may keep its `to left` through the build, so either spelling of the turned direction is right.
  { name: "PDF bar tool row fade", html: `<div class="pdfe-groups" data-more data-scrolled data-p></div>`, prop: "mask-image", rtl: (v) => /^linear-gradient\((?:270deg|to left)/.test(v) },
  { name: "PDF bar sub row fade", html: `<div class="pdfe-sub" data-more data-p></div>`, prop: "mask-image", rtl: (v) => /^linear-gradient\((?:270deg|to left)/.test(v) },
  // itm_01MAF2R86PJ4FM09H0FE1HN61M: a run's "Asked by" from arrow (thread-lineage.css), as the provenance chips' is.
  { name: "run Asked by arrow", html: `<div class="th"><div class="sys act run-asked" data-open><div class="sys-h"><span class="sys-btn sys-still"><svg class="ic s act-i" data-p></svg></span></div></div></div>`, prop: "transform", rtl: (v) => v === MIRROR },
  { name: "provenance chip arrow", html: `<a class="hv-src"><svg class="ic s hv-ic" data-p></svg></a>`, prop: "transform", rtl: (v) => v === MIRROR },
];

/** What reads the same either way: never turned, right to left or not. */
const STILL = [
  { name: "a ticked row's check", html: `<ul class="us-rows us-checks"><li><button class="us-row"><span class="us-row-e"><svg class="ic"><use href="#i-check" data-p></use></svg></span></button></li></ul>`, prop: "scale" },
  { name: "a choice's arrow", html: `<span class="us-row-e"><svg class="ic us-pick-c"><use href="#i-down" data-p></use></svg></span>`, prop: "scale" },
  // Moves a shape to a side of the slide: laid left to right on any page, its arrows as they are drawn.
  ...["i-arrow-l", "i-go"].map((i) => ({ name: `Slides, Position's ${i}`, html: `<div class="dlv dlv-deck dlv-office-deck"><div class="dlv-od-seg" dir="ltr"><button class="dlv-tool is-icon"><svg class="ic" data-turns="all" data-p><use href="#${i}"></use></svg></button></div></div>`, prop: "scale" })),
];
const ALL = [...PROBES, ...STILL];

const page = (sheets) => `<!doctype html><html lang="en"><head><meta charset="utf-8">
${sheets.map((s) => `<link rel="stylesheet" href="${pathToFileURL(s)}">`).join("\n")}
<style>:root{--control-g:#808080}*,*::before,*::after{transition:none!important;animation:none!important}</style>
</head><body><div id="w">${ALL.map((p, i) => `<section data-i="${i}">${p.html}</section>`).join("")}</div>
<script>
const props = ${JSON.stringify(ALL.map((p) => p.prop))};
const read = () => props.map((prop, i) => {
  const cs = getComputedStyle(document.querySelector('section[data-i="' + i + '"] [data-p]'));
  return cs.getPropertyValue(prop) || cs.getPropertyValue("-webkit-" + prop);
});
const root = document.documentElement, w = document.getElementById("w");
const out = { ltr: read() };
root.dir = "rtl"; out.root = read(); root.removeAttribute("dir");
w.dir = "rtl"; out.above = read(); w.removeAttribute("dir");
out.sheets = [...document.styleSheets].filter((s) => s.href).length;
const pre = document.createElement("pre"); pre.id = "out"; pre.textContent = JSON.stringify(out); document.body.append(pre);
</script></body></html>`;

test("the built right-to-left rules turn their element under a dir=\"rtl\" root or ancestor, and only then", { skip }, () => {
  const chrome = chromeAt();
  const sheets = readdirSync(DIST).filter((n) => n.endsWith(".css")).map((n) => join(DIST, n));
  const dir = mkdtempSync(join(tmpdir(), "pill-dir-rtl-"));
  try {
    const at = join(dir, "probe.html");
    writeFileSync(at, page(sheets));
    const args = ["--headless", "--no-first-run", `--user-data-dir=${join(dir, "profile")}`, "--allow-file-access-from-files", "--virtual-time-budget=10000", "--dump-dom", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), pathToFileURL(at).href];
    const dom = execFileSync(chrome, args, { encoding: "utf8", timeout: 60_000, stdio: ["ignore", "pipe", "ignore"] });
    const m = /<pre id="out">([^<]*)<\/pre>/.exec(dom);
    assert.ok(m, "the probe page ran");
    const out = JSON.parse(m[1].replace(/&quot;/g, '"').replace(/&amp;/g, "&"));
    assert.equal(out.sheets, sheets.length, "every built stylesheet loaded");
    // Every probe said first, then held: one failing never hides what the others read.
    PROBES.forEach((p, i) => console.log(`${p.name}: ${p.prop} ltr=${out.ltr[i]} | rtl root=${out.root[i]} | rtl above=${out.above[i]}`));
    PROBES.forEach((p, i) => {
      assert.ok(!p.rtl(out.ltr[i]), `${p.name}: left to right untouched (${out.ltr[i]})`);
      assert.ok(p.rtl(out.root[i]), `${p.name}: dir=rtl on the root (${out.root[i]})`);
      assert.ok(p.rtl(out.above[i]), `${p.name}: dir=rtl on an element above (${out.above[i]})`);
    });
    STILL.forEach((p, k) => {
      const i = PROBES.length + k;
      assert.deepEqual([out.ltr[i], out.root[i], out.above[i]], ["none", "none", "none"], `${p.name}: turned`);
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
