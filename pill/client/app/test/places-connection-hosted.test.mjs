// Places' Connection (`#/settings/places/connection`), read as text (no page, so CI runs it): a drawer's body once
// (.pdr), a page of Places now (LPage under the Places root, `.plc2`, which holds no drawer), so its ways in (`.pcn`,
// `.pcnh`, `.pcnb`, `.pcna`, the relay's `.pcnr`) and a switch that cannot be turned are styled on `.plc2` itself, as
// Add machine and Move hub are. The page itself is measured and pictured by Places' Connection pictures script, beside
// this file (CI runs only files that never name a browser, so this one names none).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (p) => readFileSync(resolve(SRC, p), "utf8");
const noComments = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "");
/** Every top-level rule of a sheet: its selectors (one per comma) and its declarations, at-rules (and what they hold)
 *  left out. */
function rules(css) {
  const out = [];
  const top = noComments(css).replace(/@(media|container|supports|keyframes)[^{]*\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, "");
  for (const m of top.matchAll(/(?:^|(?<=}))\s*([^{}@]+)\{([^{}]*)\}/g)) {
    const decl = Object.fromEntries(m[2].split(";").map((d) => d.trim()).filter(Boolean).map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()]));
    out.push({ sels: splitList(m[1]).map((s) => s.replace(/\s+/g, " ")), decl });
  }
  return out;
}
const PLACES = source("design/places.css");
const RULES = rules(PLACES);
/** The one rule whose selector list holds exactly this selector. */
function rule(sel) {
  const found = RULES.filter((r) => r.sels.includes(sel));
  assert.equal(found.length, 1, `one rule for ${sel}: ${found.length}`);
  return found[0].decl;
}
const TSX = source("settings/Places.tsx");
const CONN = TSX.slice(TSX.indexOf("function Connection("), TSX.indexOf("// ------------------------------------------------------------ Move hub"));
const BLOCK = PLACES.slice(PLACES.indexOf("/* Connection: the ways in"), PLACES.indexOf("/* Move hub: the steps"));

test("Connection is a page of Places: in LPage under the .plc2 root, with no drawer round it", () => {
  assert.match(TSX, /<div class=\{props\.path\[0\] === "sandboxes" \? "u5s" : "plc plc2 s10g u5p"\}>/);
  assert.match(TSX, /if \(a === "connection"\)\s*return \(\s*<LPage>\s*<Connection host=\{hostName\(\)\} os=\{str\(host\(\)\.os\)\} \/>\s*<\/LPage>\s*\);/);
  assert.ok(CONN.length > 500, "Connection's markup");
  assert.doesNotMatch(CONN, /class="[^"]*\bpdr\b/, "no drawer drawn inside it either");
  // One body, as Add machine's: its intro, the ways in and a refusal a gap apart (`.plc2 .pdb`), never touching.
  assert.match(CONN, /return \(\s*<div class="pdb">\s*<p class="q">How your screens reach the hub\{props\.host === HUB_LABEL \? "" : ` on \$\{props\.host\}`\}\.<\/p>\s*<ul class="pcn">/);
  assert.match(CONN, /<Why why=\{why\(\)\} \/>\s*<\/div>\s*\);\s*\}/);
  const pdb = rule(".plc2 .pdb");
  assert.equal(pdb.display, "grid");
  assert.equal(pdb.gap, "14px", "intro, ways in and refusal 14px apart");
  assert.ok(RULES.some((r) => r.sels.includes(".plc2 .pdb>.q") && r.decl.margin === "0"), "the intro's own margin off");
  assert.ok(RULES.some((r) => r.sels.includes(".plc2 .pdb .why") && r.decl.margin === "0"), "a refusal's own margin off");
});

test("every part of Connection's markup has its own .plc2 rule, never only a .pdr one", () => {
  for (const cls of ["pcn", "pcnr", "pcnh", "pcnb", "pcna"]) {
    assert.match(CONN, new RegExp(`class="(?:[^"]* )?${cls}(?: [^"]*)?"`), `${cls} in Connection's markup`);
    assert.ok(RULES.some((r) => r.sels.some((s) => /(^|\s)\.plc2\s/.test(s) && new RegExp(`\\.${cls}(?![\\w-])`).test(s))), `.plc2 … .${cls}`);
  }
});

test("the block sits on the unified tokens and is held to .plc2: never bare .plc, never .pdr, no negative start margin", () => {
  assert.ok(BLOCK.length > 400, "the Connection block");
  for (const t of ["--u-panel", "--u-control", "--u-text-2", "--u-t-name", "--u-r-panel"]) assert.ok(BLOCK.includes(t), t);
  for (const r of rules(BLOCK))
    for (const s of r.sels) {
      assert.match(s, /\.plc2(?![\w-])/, s);
      assert.doesNotMatch(s, /(^|[\s(,])\.plc(?![\w-])/, s);
      assert.doesNotMatch(s, /\.pdr\b/, s);
    }
  assert.doesNotMatch(BLOCK, /margin(-inline-start|-left)\s*:\s*-/);
});

test("the cards, their contents and a switch that cannot be turned: one step off the ground, one further, dimmed", () => {
  const pcn = rule(".plc2 .pcn");
  assert.equal(pcn.display, "grid");
  assert.equal(pcn["list-style"], "none");
  assert.equal(pcn.padding, "0");
  const li = rule(".plc2 .pcn>li");
  assert.equal(li.background, "var(--u-panel,var(--ctl))", "a way in: a card on the panel step");
  assert.equal(li.display, "grid");
  assert.equal(rule(".plc2 .pcn>li.pcnr").padding, "8px 14px");
  const h = rule(".plc2 .pcnh");
  assert.equal(h["grid-template-columns"], "auto minmax(0,1fr) auto", "mark, words, what it ends with");
  assert.equal(rule(".plc2 .pcnh>span:nth-child(2)")["min-width"], "0", "long addresses give way, never push past the card");
  assert.equal(rule(".plc2 .pcn>li.is-off .pcnh b").color, "var(--u-text-2,var(--text-2))");
  assert.equal(rule(".plc2 .pcnb").display, "grid");
  assert.equal(rule(".plc2 .pcna")["flex-wrap"], "wrap");
  // Quiet buttons on a card (Copy link, Pair phone, the relay's Save): the control step, which outranks the page's own `.plc2 .btn.ton` (the step).
  assert.ok(RULES.some((r) => r.sels.includes(".plc2 .btn.ton")), "the page's quiet button");
  assert.equal(rule(".plc2 :is(.pcna,.pcnh,.rlyf) .btn.ton").background, "var(--u-control,var(--panel))");
  assert.equal(rule(".plc2 .pcnr .rlyf>.fld").background, "var(--u-control,var(--panel))");
  assert.match(rule(".plc2 .pcnh>.chip").background, /^var\(--u-control,var\(--panel\)\) padding-box$/);
  // Its switches are the kit's (Wave N9d-2): one that cannot be turned is dimmed, with no pointer, by the kit's own rule
  // (the library disables the button itself).
  assert.match(CONN, /<Toggle class="u-switch"/);
  assert.doesNotMatch(CONN, /class="sw"/, "no older switch beside them");
  assert.match(source("design/unified.css"), /\.u-switch:disabled \{\s*opacity: var\(--u-dim\);\s*cursor: default;/);
  // A pairing link waiting, or Tailscale's setup line, inside a card: flat on it, or one step further, never the ground.
  assert.equal(rule(".plc2 .pcn :is(.ppa,.pwt)").background, "var(--u-control,var(--control))");
  // A waiting screen's Deny, on that row: one step back off it (the panel), as a control on a float.
  assert.equal(rule(".plc2 .pcn .ppab .btn.ton").background, "var(--u-panel,var(--panel))");
  const ts = rule(".plc2 .pcn .ptsu");
  assert.equal(ts.background, "none");
  assert.equal(ts.padding, "0");
  // A finger's 44 on any coarse pointer, a tablet's too: Tailscale's folded setup line, and the relay's address field
  // (and its input) beside its 44px Save.
  assert.match(noComments(PLACES), /@media \(pointer:coarse\)\{\.plc2 \.pcn details\.ptsu>summary\{min-height:44px\}\.plc2 \.pcnr \.rlyf>\.fld,\.plc2 \.pcnr \.rlyf>\.fld>input\{height:44px\}\}/);
  // On a phone what a card opens starts on the card's edge.
  assert.equal(rule(":is(.phn,.phw) .plc2 .pcnb")["padding-inline-start"], "0");
});

test("the relay's address field covers autofill in its own fill on the page, as in the drawer", () => {
  const forms = noComments(source("design/forms.css")).replace(/\s+/g, " ");
  assert.match(forms, /\.bd \.plc2 \.pcnr \.rlyf > \.fld \{ --fld-fill: var\(--u-control, var\(--panel\)\); \}/);
  assert.match(forms, /\.bd \.pdr \.pcnr \.rlyf > \.fld \{ --fld-fill: var\(--panel\); \}/, "the drawer's is kept");
});

test("the drawer's own rules are kept for Channels and the rest that still open .pdr", () => {
  for (const sel of [".pdr .pcn", ".pdr .pcn>li", ".pdr .pcnh", ".pdr .pcnb", ".pdr .pcna"]) assert.ok(RULES.some((r) => r.sels.includes(sel)), sel);
});
