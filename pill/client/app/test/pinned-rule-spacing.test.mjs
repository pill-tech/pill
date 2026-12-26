// The rule under the last pinned sidebar row: it sits centred in a margin below that row, with equal clear ground
// above and below, so neither row's pill touches it (no focus ring is drawn). The stylesheets and the sidebar are read as
// source, as the app's other unit tests read them. No page is opened.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { classify } from "../tools/list-unit-tests.mjs";

const HERE = fileURLToPath(import.meta.url);
const SRC = resolve(dirname(HERE), "../src");
const DESIGN = resolve(SRC, "design");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
// Every stylesheet the app can put on the page, wherever under src it sits.
const SHEETS = readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".css"));

const PIN_END = ".bd .app .col li.trw.pin-end";
const PIN_RULE = ".bd .app .col li.trw>.pin-rule";
const PHONE_PIN_RULE = ".bd .app.r27.phn>.col li.trw>.pin-rule";

/**
 * Every style rule in a stylesheet, flattened out of at-rules (`@scope` included) and out of nesting (`&` stands for
 * the parent, a nested rule without one sits under it): selector list, declarations, raw declarations.
 */
function rules(css) {
  const out = [];
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const nest = (parents, head) =>
    parents ? parents.flatMap((p) => splitTop(head, ",").map((c) => (c.includes("&") ? c.replaceAll("&", p) : `${p} ${c}`))).join(",") : head;
  const walk = (s, parents) => {
    let own = "";
    let i = 0;
    while (i < s.length) {
      const open = s.indexOf("{", i);
      if (open < 0) {
        own += s.slice(i);
        break;
      }
      // Declarations or an at-statement (`@import ...;`) before a block end at its last semicolon.
      let head = s.slice(i, open);
      const semi = head.lastIndexOf(";");
      if (semi >= 0) (own += head.slice(0, semi + 1)), (head = head.slice(semi + 1));
      head = head.trim();
      let depth = 1;
      let j = open + 1;
      while (j < s.length && depth) {
        if (s[j] === "{") depth++;
        else if (s[j] === "}") depth--;
        j++;
      }
      const body = s.slice(open + 1, j - 1);
      if (head.startsWith("@")) {
        if (/^@(media|supports|layer|container|scope)\b/.test(head)) walk(body, parents);
      } else if (head) walk(body, splitTop(nest(parents, head), ","));
      i = j;
    }
    if (!parents) return;
    const decls = {};
    for (const d of own.split(";")) {
      const k = d.indexOf(":");
      if (k > 0) decls[d.slice(0, k).trim().toLowerCase()] = d.slice(k + 1).trim();
    }
    if (Object.keys(decls).length) out.push({ selector: parents.join(","), selectors: parents, decls, body: own });
  };
  walk(text, null);
  return out;
}

/** Splits on `sep` outside parentheses and brackets. */
function splitTop(s, sep) {
  const parts = [];
  let depth = 0;
  let cur = "";
  for (const ch of s) {
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    if (ch === sep && depth === 0) {
      parts.push(cur.trim());
      cur = "";
    } else cur += ch;
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

/** The last compound of a selector: what it styles. */
function subject(sel) {
  let depth = 0;
  let cut = 0;
  for (let i = 0; i < sel.length; i++) {
    const ch = sel[i];
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    else if (depth === 0 && /[\s>+~]/.test(ch)) cut = i + 1;
  }
  return sel.slice(cut).trim();
}

/** Selector specificity as [ids, classes, types]. */
function specificity(sel) {
  let a = 0;
  let b = 0;
  let c = 0;
  let s = sel;
  // Pseudo-classes that take a selector list count as their most specific argument; :where counts nothing.
  const fn = /:(is|not|has|where|matches)\(/;
  let m;
  while ((m = fn.exec(s))) {
    let depth = 1;
    let j = m.index + m[0].length;
    while (j < s.length && depth) {
      if (s[j] === "(") depth++;
      else if (s[j] === ")") depth--;
      j++;
    }
    const inner = s.slice(m.index + m[0].length, j - 1);
    if (m[1] !== "where") {
      const best = splitTop(inner, ",").map(specificity).sort((x, y) => y[0] - x[0] || y[1] - x[1] || y[2] - x[2])[0];
      if (best) (a += best[0]), (b += best[1]), (c += best[2]);
    }
    s = s.slice(0, m.index) + " " + s.slice(j);
  }
  s = s.replace(/\[[^\]]*\]/g, () => ((b++), " "));
  s = s.replace(/::[\w-]+(\([^)]*\))?/g, () => ((c++), " "));
  s = s.replace(/:[\w-]+(\([^)]*\))?/g, () => ((b++), " "));
  s = s.replace(/#[\w-]+/g, () => ((a++), " "));
  s = s.replace(/\.[\w-]+/g, () => ((b++), " "));
  for (const t of s.split(/[\s>+~]+/)) if (/^[a-z][\w-]*$/i.test(t)) c++;
  return [a, b, c];
}

const cmp = (x, y) => x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
const px = (v) => {
  const m = /^(-?\d+(?:\.\d+)?)px$/.exec(String(v ?? "").trim());
  return m ? Number(m[1]) : NaN;
};

const sidebarCss = readFileSync(resolve(DESIGN, "sidebar-ux.css"), "utf8");
const sheetRules = new Map(SHEETS.map((f) => [f, rules(readFileSync(resolve(SRC, f), "utf8"))]));

/** How far past a row's box a focus ring reaches: nowhere. no-focus-outline.css, loaded last, takes every focus ring off
 *  with `!important` (the boards' `.scr :focus-visible` in board9c.css included), as a native app draws none. */
function focusReach() {
  const off = readFileSync(resolve(DESIGN, "no-focus-outline.css"), "utf8");
  assert.match(off, /:focus-visible,[^{]*\{outline:none !important\}/, "no-focus-outline.css takes every focus ring off");
  return 0;
}
const sidebarRules = rules(sidebarCss);
const only = (sel) => {
  const found = sidebarRules.filter((r) => r.selectors.length === 1 && r.selector === sel);
  assert.equal(found.length, 1, `sidebar-ux.css declares ${sel} once`);
  return found[0];
};

test("the last pinned row keeps a margin below it that holds the rule with equal ground either side", () => {
  const end = only(PIN_END);
  const rule = only(PIN_RULE);
  assert.equal(end.decls["margin-bottom"], "13px");
  const gap = px(end.decls["margin-bottom"]);
  const height = px(rule.decls.height);
  const bottom = px(rule.decls.bottom);
  // Ground between the row's box and the rule's top, and between the rule's bottom and the next row's box.
  const above = -bottom - height;
  const below = gap + bottom;
  assert.equal(above, below, "the rule is centred in the gap");
  assert.ok(above >= 6, "at least 6px clear on each side");
  assert.ok(above > focusReach(), "nothing drawn round a focused row reaches the rule");
});

test("the rule is a 1px hairline drawn inside the row's edges, ignored by the pointer and the taste lint", () => {
  const rule = only(PIN_RULE);
  assert.deepEqual(
    { position: rule.decls.position, bottom: rule.decls.bottom, height: rule.decls.height, left: rule.decls.left, right: rule.decls.right, pe: rule.decls["pointer-events"], bg: rule.decls.background },
    { position: "absolute", bottom: "-7px", height: "1px", left: "var(--side-in)", right: "var(--side-in)", pe: "none", bg: "var(--line)" },
  );
  const line = sidebarCss.split("\n").find((l) => l.includes(`${PIN_RULE}{`));
  assert.ok(line && /\/\*\s*taste-skill-ignore:/.test(line), "the taste-skill-ignore note stays on the rule's line");
});

test("on the phone the rule only moves its edges in to the text, and no other rule anywhere moves it", () => {
  const phone = only(PHONE_PIN_RULE);
  assert.deepEqual(phone.decls, { right: "16px", left: "16px" });
  const moves = ["bottom", "top", "height", "inset", "inset-block", "inset-block-end", "transform", "translate", "margin", "margin-top", "margin-bottom", "margin-block", "margin-block-start", "margin-block-end"];
  const offenders = [];
  for (const [f, list] of sheetRules) {
    for (const r of list) {
      for (const sel of r.selectors) {
        if (sel === PIN_RULE || !/\.pin-rule\b/.test(subject(sel))) continue;
        for (const k of moves) if (k in r.decls) offenders.push(`${f}: ${sel} { ${k}:${r.decls[k]} }`);
      }
    }
  }
  assert.deepEqual(offenders, [], "only the rule's own declaration places it");
});

test("the sidebar draws pin-end and the rule only for the last pinned row with unpinned rows after it", () => {
  const tsx = source("shell/Sidebar.tsx");
  assert.match(tsx, /"pin-end":\s*!!props\.pinEnd\b/);
  assert.match(tsx, /<Show when=\{props\.pinEnd\}>\s*<span class="pin-rule" aria-hidden="true" \/>\s*<\/Show>/);
  assert.equal(tsx.match(/pin-rule/g)?.length, 1, "the rule is drawn in one place");
  assert.equal(tsx.match(/"pin-end"/g)?.length, 1, "pin-end is set in one place");
  const memo = /const pinEnd = createMemo\(\(\) => \{([\s\S]*?)\n {2}\}\);/.exec(tsx);
  assert.ok(memo, "pinEnd is a memo");
  assert.match(memo[1], /return at >= 0 && at < ks\.length - 1 \? ks\[at\]! : null;/);
  assert.match(tsx, /pinEnd=\{pinEnd\(\) === key\}/);
});

// Classes the pinned row's li can carry, and classes on what holds it (the shell, the sidebar column).
const ROW_CLASSES = new Set(["trw", "pin-end", "drg", "swept", "dpa", "dpb"]);
const HOLDER_CLASSES = new Set(["bd", "scr", "pd", "app", "r27", "phn", "side", "dock", "sb-off", "sb-collapsing", "isync", "col"]);
// Ids on what holds the row: the threads list itself.
const HOLDER_IDS = new Set(["half-threads", "half-discussions"]);

/** Takes the selector-list pseudo-classes out of a compound, giving the rest and each group's alternatives. */
function groups(compound) {
  const out = { rest: "", any: [] };
  let s = compound;
  const fn = /:(is|where|matches|not|has)\(/;
  let m;
  while ((m = fn.exec(s))) {
    let depth = 1;
    let j = m.index + m[0].length;
    while (j < s.length && depth) {
      if (s[j] === "(") depth++;
      else if (s[j] === ")") depth--;
      j++;
    }
    if (m[1] === "is" || m[1] === "where" || m[1] === "matches") out.any.push(splitTop(s.slice(m.index + m[0].length, j - 1), ","));
    s = s.slice(0, m.index) + s.slice(j);
  }
  out.rest = s.replace(/\[[^\]]*\]/g, "").replace(/::?[\w-]+(\([^)]*\))?/g, "");
  return out;
}

/** Whether one compound can match an element of this tag carrying only classes from `allowed` and ids from `ids`. */
function fits(compound, allowed, tags, ids) {
  const g = groups(compound);
  for (const id of g.rest.match(/#[\w-]+/g) ?? []) if (!ids?.has(id.slice(1))) return false;
  const tag = /^[a-z][\w-]*/i.exec(g.rest)?.[0];
  if (tag && tag !== "*" && tags && !tags.includes(tag)) return false;
  for (const c of g.rest.match(/\.[\w-]+/g) ?? []) if (!allowed.has(c.slice(1))) return false;
  return g.any.every((alts) => alts.some((alt) => fits(subject(alt), allowed, tags, ids)));
}

/**
 * Whether a selector can land on the pinned row: its subject fits the li, and every ancestor above it fits the
 * sidebar. A compound before `+` or `~` is a sibling, not an ancestor, so it may be anything.
 */
function canHitPinnedRow(sel) {
  if (!fits(subject(sel), ROW_CLASSES, ["li"])) return false;
  const above = sel.slice(0, sel.length - subject(sel).length);
  const parts = splitTop(above.replace(/\s*([>+~])\s*/g, " $1 "), " ");
  return parts.every((c, i) => /^[>+~]$/.test(c) || /^[+~]$/.test(parts[i + 1] ?? "") || fits(c, HOLDER_CLASSES, null, HOLDER_IDS));
}

test("no stylesheet takes the margin back from the last pinned row", () => {
  const ours = specificity(PIN_END);
  assert.deepEqual(ours, [0, 5, 1]);
  const marginKeys = ["margin", "margin-bottom", "margin-block", "margin-block-end"];
  assert.ok(sheetRules.has("wiki/wiki.css") && sheetRules.has("shell/sidebar-reorder.css"), "every sheet under src is read");
  const offenders = [];
  for (const [f, list] of sheetRules) {
    for (const r of list) {
      const keys = marginKeys.filter((k) => k in r.decls);
      if (!keys.length) continue;
      for (const sel of r.selectors) {
        if (sel === PIN_END || !canHitPinnedRow(sel)) continue;
        const important = keys.some((k) => /!important/.test(r.decls[k]));
        if (important || cmp(specificity(sel), ours) >= 0) offenders.push(`${f}: ${sel} { ${keys.map((k) => `${k}:${r.decls[k]}`).join("; ")} }`);
      }
    }
  }
  assert.deepEqual(offenders, [], "nothing as specific resets the last pinned row's margin");
});

test("the specificity helper reads what this test relies on", () => {
  assert.deepEqual(specificity(".bd .app.r27.phn>.col li.trw>.pin-rule"), [0, 7, 1]);
  assert.deepEqual(specificity(":where(.a .b) li"), [0, 0, 1]);
  assert.deepEqual(specificity(".x li:not(.y,.z.w)"), [0, 3, 1]);
  assert.equal(subject(".bd .app .col li.trw>.pin-rule"), ".pin-rule");
  assert.equal(subject(":is(.col,.srl) li>.row"), ".row");
  // What can land on the pinned row, and what cannot.
  assert.ok(canHitPinnedRow(".bd .app .col li.trw.pin-end"));
  assert.ok(canHitPinnedRow(".bd .app.r27.phn>.col section>ul>li"));
  assert.ok(canHitPinnedRow(":is(.col,.srl) li:not(.x)"));
  assert.ok(canHitPinnedRow("*"));
  assert.ok(!canHitPinnedRow(".db .jl>li"));
  assert.ok(!canHitPinnedRow(".bd .app .col li.trw>.ra :is(button,[role=button])"));
  assert.ok(!canHitPinnedRow(".col li.og"));
  assert.ok(canHitPinnedRow("#half-threads>li.trw"), "the threads list's id");
  assert.ok(!canHitPinnedRow("#elsewhere>li"));
  assert.ok(canHitPinnedRow(".bd .app.r27.dock>.col li.trw"), "the app's own classes");
  assert.ok(canHitPinnedRow(".bd .app.r27>.sft~.col li.trw.pin-end"), "a sibling before ~ is not an ancestor");
  assert.ok(canHitPinnedRow(".bd .app.r27>.x+.col li.trw.pin-end"), "nor before +");
  // @scope, nesting and at-statements are read through.
  const scoped = rules("@import url(x.css);@scope (.bd) to (.th) {.app .col li.trw.pin-end:not(.x){margin-bottom:0}}");
  assert.deepEqual(scoped.map((r) => [r.selector, r.decls]), [[".app .col li.trw.pin-end:not(.x)", { "margin-bottom": "0" }]]);
  const nested = rules(".a{color:red;& .b,.c{margin:0}@media (x){&.d{top:0}}}");
  assert.deepEqual(nested.map((r) => r.selector).sort(), [".a", ".a .b,.a .c", ".a.d"]);
  assert.ok(sheetRules.get("design/board9c.css").length > 900, "the scoped base sheet is read whole");
});

test("the browser-free CI run keeps this file: its code needs no browser and no hub", () => {
  // ci.yml picks its browser-free tests with tools/list-unit-tests.mjs; this file must be one of them.
  const ci = readFileSync(resolve(dirname(HERE), "../../../../.github/workflows/ci.yml"), "utf8");
  assert.match(ci, /^ +run: npm --prefix pill\/client\/app run test:unit$/m, "ci.yml still picks them with list-unit-tests.mjs (tools/run-tests.mjs unit)");
  assert.ok(classify().unit.includes("test/pinned-rule-spacing.test.mjs"), "CI would leave this file out");
});
