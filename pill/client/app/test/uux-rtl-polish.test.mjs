// Right to left without a page (waves/active #28179, #32989): what a row or a select keeps at its end is placed by the
// words' own direction (logical properties), so a `dir` attribute and the page's CSS `direction` both turn it, and an
// icon never lands on the words. The same in a headless Chrome is uux-rtl-polish-live.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const flat = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ");
const css = (p) => flat(readFileSync(resolve(here, "../src", p), "utf8"));

/** Every rule (selector, body) whose selector matches `sel`. */
const rules = (text, sel) => [...text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, s, b]) => [s.trim(), b]).filter(([s]) => sel.test(s));
const PHYSICAL = /(?:^|;)\s*(?:right|left|padding-right|padding-left|margin-right|margin-left)\s*:/;

/** A value's top-level words: `calc(1px + 2px) 4px` is two. */
const words = (v) => {
  const out = [];
  let depth = 0, cur = "";
  for (const ch of v.trim()) {
    if (ch === "(") depth++;
    else if (ch === ")") depth--;
    if (/\s/.test(ch) && depth === 0) {
      if (cur) out.push(cur);
      cur = "";
    } else cur += ch;
  }
  if (cur) out.push(cur);
  return out;
};
/** Every declaration in `body` that names a physical side (#36738 m1): a longhand (`right`, `padding-left`, ...), an
 *  `inset` shorthand of more than one value (its second and fourth are right and left: say `inset-block`/`inset-inline`),
 *  or a four-value `padding`/`margin` whose right (second) and left (fourth) differ. */
const physical = (body) =>
  body
    .split(";")
    .map((d) => d.trim())
    .filter((d) => {
      if (PHYSICAL.test(d)) return true;
      const m = d.match(/^(inset|padding|margin)\s*:(.*)$/);
      if (!m) return false;
      const v = words(m[2].replace(/!important/, ""));
      return m[1] === "inset" ? v.length > 1 : v.length === 4 && v[1] !== v[3];
    });

test("the sidebar's thread and draft rows: their end zone (time, snooze, actions, Discard, a lone mark) by the words' direction", () => {
  const ux = css("design/sidebar-ux.css");
  const app = css("design/app.css");
  const settle = css("design/settle-touch.css");
  const END = /li\.(?:trw|ndr)[^,]*>(?:\.row(?:\.row)*|\.tr-at|\.wk|\.ra(?:\.ra)*|\.ndx|:is\(\.tr-at,\.wk\)|\.row>\.mk)$/;
  const found = [...rules(ux, END), ...rules(app, END), ...rules(settle, END)];
  assert.ok(found.length >= 15, `the end zone's rules: ${found.length}`);
  for (const [s, b] of found) assert.deepEqual(physical(b), [], `${s}: a physical side in ${b}`);
  // The values the one end edge holds (uux-wave1-nav.test.mjs), each on the row's end.
  for (const r of [
    ".bd .app .col li.trw>.tr-at{position:absolute;top:0;inset-inline-end:var(--side-in);",
    ".bd .app.r27:not(.phn)>.col li.trw:not(:has(>.wk))>.row{padding-inline-end:calc(var(--side-in) + var(--row-zone))}",
    ".bd .app.r27:not(.phn)>.col li.trw:not(:has(>.tr-at,>.wk))>.row>.mk{grid-column:5;margin-inline-end:calc(0px - var(--row-zone))}",
    ".bd .app.r27.phn>.col li.trw:not(:has(>:is(.tr-at,.wk)))>.row>.mk{grid-column:5;margin-inline-end:calc(-8px - var(--row-zone))}",
    ".bd .app.r27.phn>.col li.trw>:is(.tr-at,.wk){inset-inline-end:16px}",
  ])
    assert.ok(ux.includes(r), r);
  assert.ok(app.includes(".col li.trw>.ra{position:absolute;top:0;inset-inline-end:4px;display:none;align-items:center;height:calc(32px + var(--row-grow,0px));padding-inline-start:12px;"));
  assert.ok(app.includes(".col li.trw>.wk{position:absolute;top:0;bottom:0;inset-inline-end:12px;"));
  assert.ok(app.includes(".col li.trw:has(>.wk)>.row{padding-inline-end:72px}"));
  // The actions' fade comes from the words, whichever side they are on.
  assert.ok(app.includes(".col li.trw>.ra:is([dir=rtl],[dir=rtl] *){background:linear-gradient(270deg,transparent,var(--control-g) 12px)}"));
  // Draft keeps its 8px from the title on the title's side, and so ends on the times' edge right to left too.
  assert.ok(app.includes(":is(.col,.srl) li>.row>.dft{grid-column:2;grid-row:1;align-self:start;margin-inline-start:8px}"));
  // A draft's files mark keeps its 6px on the words' side.
  assert.match(app, /\.col li\.ndr \.nda\{[^}]*margin-inline-end:6px;/);
  // A count or a mark keeps its 8px from the title on the title's side.
  for (const f of ["design/board9a.css", "design/board9c.css"]) {
    const t = css(f);
    assert.ok(t.includes(":is(.col,.srl) li>.row>:is(.rc,.np,.mk){margin-inline-start:8px}"), f);
    assert.ok(!t.includes(":is(.col,.srl) li>.row>:is(.rc,.np,.mk){margin-left:8px}"), `${f}: no physical gap left`);
  }
  // A row's words start, and a count ends, by the words' direction: right to left a nav row's count stands at the row's
  // end, never against its name (Inbox, Routines, Wiki), in the base and every themed copy of `.row`.
  for (const f of ["design/board9a.css", "design/board9c.css", "design/screens.css", "design/ask.css"]) {
    const t = css(f);
    for (const [s, b] of rules(t, /^\.row(?::where\([^)]*\))?$/)) assert.doesNotMatch(b, /text-align:(?:left|right)/, `${f} ${s}`);
    for (const [s, b] of rules(t, /^:is\(\.col,\.srl\) li>\.row>\.rc(?::where\([^)]*\))?$/)) assert.match(b, /text-align:end/, `${f} ${s}`);
  }
  // A nav row's count, Show N more's token and Show less's count end on the one end edge, by the words' direction.
  assert.ok(ux.includes(".bd .app.r27:not(.phn)>.col li>.row{padding-inline:var(--side-in)}"));
  assert.ok(ux.includes(".bd .app.r27>.col .tfl-body li>.row{box-sizing:border-box;width:100%;margin-inline:0;padding-inline-start:var(--fold-in)}"));
});

test("the assistant's selects: their words' room and chevron by the words' direction, never a physical right (#28179)", () => {
  const a = css("design/assistant.css");
  for (const [sel, pad, at] of [
    [".apd .awir .sel.pd-sel.asel", "14px 32px", "auto 12px"],
    [".apd .acapl .sel.pd-sel.asel", "12px 32px", "auto 11px"],
  ]) {
    const [[, select]] = rules(a, new RegExp(`^${sel.replace(/\./g, "\\.")}>select$`));
    assert.match(select, /padding-block:0;padding-inline:/, `${sel}: logical padding`);
    assert.ok(select.includes(`padding-inline:${pad}`), `${sel}: ${pad}`);
    assert.deepEqual(physical(select), []);
    const [[, ic]] = rules(a, new RegExp(`^${sel.replace(/\./g, "\\.")}>\\.ic$`));
    assert.equal(ic.trim(), `inset-inline:${at}`, `${sel}: its chevron at the end`);
  }
});

test("every assistant select rule places its words' room and chevron logically, never a physical side (#33097 mn1)", () => {
  const a = css("design/assistant.css");
  const asel = rules(a, /\.asel\b/).filter(([s]) => /\.asel[^,]*(?:select|\.ic)\b/.test(s));
  assert.ok(asel.length >= 6, `found the .asel select and chevron rules (${asel.length})`);
  for (const [s, b] of asel) assert.deepEqual(physical(b), [], s);
  // The kit's base (r5c-polish.css, heavier) says these again; they keep its 32px so the sheet reads as drawn (m5).
  const [[, base]] = rules(a, /^\.asel select$/);
  assert.ok(base.includes("padding-block:0;padding-inline:12px 32px"), "the base select's room by direction");
  const [[, ic]] = rules(a, /^\.asel \.ic$/);
  assert.ok(ic.includes("inset-inline:auto 11px"), "the base chevron at the end by direction");
});

/** The text of the parenthesised group opening at `open` (`s[open] === "("`), and the index just past its `)`. */
const group = (s, open) => {
  let depth = 0;
  for (let i = open; i < s.length; i++) {
    if (s[i] === "(") depth++;
    else if (s[i] === ")" && --depth === 0) return [s.slice(open + 1, i), i + 1];
  }
  throw new Error(`unbalanced: ${s}`);
};
/** A selector list's top-level members: `.a:is(.b,.c),.d` is two. */
const members = (s) => {
  const out = [];
  let depth = 0, cur = "";
  for (const ch of s) {
    if (ch === "(") depth++;
    else if (ch === ")") depth--;
    if (ch === "," && depth === 0) {
      out.push(cur.trim());
      cur = "";
    } else cur += ch;
  }
  out.push(cur.trim());
  return out;
};
const add = (x, y) => x.map((n, i) => n + y[i]);
/** The single-colon spellings CSS 2 gave four pseudo-elements: each a type, as `::before` is, never a class. */
const LEGACY = "(?:before|after|first-line|first-letter)(?![\\w-])";
/** The most specific of a selector list's members. */
const most = (list) => members(list).map(spec).sort((x, y) => cmp(y, x))[0];
/** A selector's specificity as [ids, classes, types] (Selectors 4): `:where()` nothing, `:is()`/`:not()`/`:has()` their
 *  most specific argument, `:nth-child()`/`:nth-last-child()` one class and, with `of S`, S's most specific member, any
 *  other pseudo-class (its arguments aside) one class, a pseudo-element (`::x`, or a legacy `:before`) one type. */
const spec = (sel) => {
  let s = "", extra = [0, 0, 0];
  for (let i = 0; i < sel.length; ) {
    const fn = sel.slice(i).match(/^:(where|is|not|has)\(/);
    if (fn) {
      const [args, end] = group(sel, i + fn[0].length - 1);
      if (fn[1] !== "where") extra = add(extra, most(args));
      s += " ";
      i = end;
      continue;
    }
    const other = sel.slice(i).match(/^::?([\w-]+)\(/);
    if (other) {
      const [args, end] = group(sel, i + other[0].length - 1);
      const of = /^nth-(?:last-)?child$/.test(other[1]) && args.match(/\sof\s(.+)$/);
      if (of) extra = add(extra, most(of[1]));
      s += other[0].slice(0, -1);
      i = end;
      continue;
    }
    s += sel[i++];
  }
  const ids = (s.match(/#[\w-]+/g) ?? []).length;
  const cls = (s.match(new RegExp(`\\.[\\w-]+|\\[[^\\]]*\\]|(?<!:):(?!:)(?!${LEGACY})[\\w-]+`, "g")) ?? []).length;
  const pseudoEls = (s.match(new RegExp(`::[\\w-]+|(?<!:):${LEGACY}`, "g")) ?? []).length;
  const types = (s.replace(/\[[^\]]*\]|::?[\w-]+|[.#][\w-]+/g, " ").match(/(?:^|[\s>+~])[a-z][\w-]*/gi) ?? []).length + pseudoEls;
  return add([ids, cls, types], extra);
};
const cmp = (x, y) => x[0] - y[0] || x[1] - y[1] || x[2] - y[2];

test("the guard's own measures: specificity by Selectors 4 and every physical side, shorthands too (#36738 m1, m3)", () => {
  assert.deepEqual(spec(".sel.pd-sel.pd-sel:is([dir=rtl],[dir=rtl] *)>.ic"), [0, 5, 0]);
  assert.deepEqual(spec(".sel .ic:where(.th .ask, .th .ask *)"), [0, 2, 0], ":where() is nothing");
  assert.deepEqual(spec(":where(.a:is(#b))>.c"), [0, 1, 0], "nor anything inside it");
  assert.deepEqual(spec(":is(#a,.b) c"), [1, 0, 1]);
  assert.deepEqual(spec(".a:not(.b,.c .d)"), [0, 3, 0], ":not() by its most specific argument");
  assert.deepEqual(spec("li:has(>.wk)>.row"), [0, 2, 1]);
  assert.deepEqual(spec("li:nth-child(2n of .x)::before"), [0, 2, 2], "`:nth-child(of S)` one class and S's, a pseudo-element one type");
  assert.deepEqual(spec("li:nth-last-child(odd of #a, .b)"), [1, 1, 1], "`of S` by S's most specific member");
  assert.deepEqual(spec("li:nth-child(2n+1)"), [0, 1, 1]);
  assert.deepEqual(spec(".a:before"), [0, 1, 1], "a legacy `:before` is a pseudo-element, a type, never a class");
  assert.deepEqual(spec("p:first-line"), [0, 0, 2], "as is a legacy `:first-line`");
  assert.deepEqual(spec(".a:hover:after"), [0, 2, 1]);
  assert.deepEqual(spec('html[data-u-at="phone"] .plc2 .pdef .pdefs .sel.pd-sel.pd-sel.pd-sel>.ic'), [0, 9, 1]);
  for (const [body, bad] of [
    ["inset-inline:auto 11px", []],
    ["padding-block:0;padding-inline:12px 32px", []],
    ["inset:0", []],
    ["padding:0 32px 0 32px;margin:4px 8px", []],
    ["padding:0 12px 0 calc(1px + 2px)", ["padding:0 12px 0 calc(1px + 2px)"]],
    ["right:auto;left:11px", ["right:auto", "left:11px"]],
    ["inset:0 auto", ["inset:0 auto"]],
    ["position:absolute; inset: 0 10px 0 auto", ["inset: 0 10px 0 auto"]],
    ["padding:0 32px 0 12px", ["padding:0 32px 0 12px"]],
    ["margin:0 4px 0 0 !important", ["margin:0 4px 0 0 !important"]],
    ["padding-left:4px", ["padding-left:4px"]],
  ])
    assert.deepEqual(physical(body), bad, body);
});

/** Every stylesheet under src/, flattened, by its path from src/. */
const SHEETS = readdirSync(resolve(here, "../src"), { recursive: true })
  .filter((f) => f.endsWith(".css"))
  .map((f) => [relative(resolve(here, "../src"), resolve(here, "../src", f)), css(f)]);

/** A complex selector's last compound and what precedes it (outside brackets and parentheses): `.a .b>.c.d` is
 *  [".a .b>", ".c.d"]. */
const split = (sel) => {
  let depth = 0, at = 0;
  for (let i = 0; i < sel.length; i++) {
    const ch = sel[i];
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    else if (depth === 0 && /[\s>+~]/.test(ch)) at = i + 1;
  }
  return [sel.slice(0, at), sel.slice(at)];
};
/** A selector list's members, combinators unspaced. */
const tight = (list) => members(list).map((m) => m.replace(/\s*([>+~])\s*/g, "$1").trim());

test("a select's dir=rtl chevron fallback is extra safety only: every page's own chevron rule outranks it, and each is logical (#33097 mn2)", () => {
  const r5c = css("design/r5c-polish.css");
  const FALLBACK = ".sel.pd-sel.pd-sel:is([dir=rtl],[dir=rtl] *)>.ic";
  const [[fsel, fb]] = rules(r5c, /^\.sel\.pd-sel\.pd-sel:is\(\[dir=rtl\],\[dir=rtl\] \*\)>\.ic$/);
  assert.equal(fsel, FALLBACK);
  assert.deepEqual(spec(fsel), [0, 5, 0]);
  // It says the base's own end-side 11px again, physically, for a `dir` page.
  const [[, base]] = rules(r5c, /^\.sel\.pd-sel\.pd-sel>\.ic$/);
  assert.ok(base.includes("inset-inline:auto 11px") && fb.trim() === "right:auto;left:11px");
  // Every sheet's (#36738 m2), not three named ones: each member of a selector list on its own, combinators unspaced.
  const seen = [];
  assert.ok(SHEETS.length > 50, `read the app's sheets (${SHEETS.length})`);
  for (const [f, text] of SHEETS)
    for (const [list, b] of rules(text, /\.sel\.pd-sel/))
      for (const s of tight(list)) {
        // Any chevron under the kit's select (#36738 M2): its `.ic` in the last compound after any combinator
        // (`>.ic`, a descendant `.ic`, `>.ic.s`), never only an exact `>.ic`.
        const [head, last] = split(s);
        if (!/\.sel\.pd-sel/.test(head) || !/\.ic(?![\w-])/.test(last)) continue;
        if (!/inset|right|left/.test(b) && !physical(b).length) continue;
        if (f === "design/r5c-polish.css" && (s === FALLBACK || s === ".sel.pd-sel.pd-sel>.ic")) continue;
        seen.push(`${f}: ${s}`);
        assert.deepEqual(physical(b), [], `${f} ${s}: logical`);
        assert.ok(cmp(spec(s), spec(fsel)) > 0, `${f} ${s} (${spec(s)}) outranks the fallback (0,5,0)`);
      }
  for (const [f, part] of [["design/assistant.css", ".acapl"], ["design/assistant.css", ".awir"], ["design/roles.css", ".rl-at"], ["design/places2.css", ".pdefs"]])
    assert.ok(seen.some((s) => s.startsWith(`${f}: `) && s.includes(part)), `${f} ${part} among ${seen.join(" | ")}`);
});

test("a Settings or Models sheet's select, and every select rule that outranks the kit's base: its words' room by direction (#36738 P2-1)", () => {
  // The kit's base (r5c-polish.css) says a select's room logically: any rule on a select in a `.sel` heavier than it
  // decides the room, so it must say it logically too, or right to left the chevron sits over the words.
  const BASE = spec(".sel.pd-sel.pd-sel>select");
  assert.deepEqual(BASE, [0, 3, 1]);
  const seen = [];
  for (const [f, text] of SHEETS)
    for (const [list, b] of rules(text, /\bselect\b/))
      for (const s of tight(list)) {
        const [head, last] = split(s);
        if (!/^select(?![\w-])/.test(last) || !/\.sel(?![\w-])/.test(head) || cmp(spec(s), BASE) <= 0) continue;
        seen.push(`${f}: ${s}`);
        assert.deepEqual(physical(b), [], `${f} ${s} (${spec(s)}): its room by direction`);
      }
  for (const [f, part] of [["design/accounts.css", ".u-set-models .stf"], ["design/detail-pages.css", ":is(.sdp.dpg,.us-page) .stf"], ["design/r5b-accounts-usage.css", ".r5p-tz"]])
    assert.ok(seen.some((s) => s.startsWith(`${f}: `) && s.includes(part)), `${f} ${part} among the guarded`);
  // The Models sheet (accounts.css) and a Settings sheet (detail-pages.css, Reach's and every `.stf`'s): 12px for the
  // words, 32px for the chevron, each on its own side by direction.
  const a = css("design/accounts.css");
  const found = rules(a, /^\.u-set-models \.stf \.sel/);
  assert.ok(found.length >= 3, `the Models sheet's select rules (${found.length})`);
  for (const [s, b] of found) assert.deepEqual(physical(b), [], s);
  const [[, models]] = rules(a, /^\.u-set-models \.stf \.sel\.pd-sel\.pd-sel > select$/);
  assert.match(models, /padding-block: 0; padding-inline: 12px 32px;/);
  const [[, settings]] = rules(css("design/detail-pages.css"), /^:is\(\.sdp\.dpg,\.us-page\) \.stf \.sel select$/);
  assert.match(settings, /padding-block:0;padding-inline:12px 32px;/);
  const [[, tz]] = rules(css("design/r5b-accounts-usage.css"), /^\.db \.r5p-ed \.r5p-tz>\.sel select$/);
  assert.match(tz, /padding-inline-start:12px;/);
});

test("under a finger a select's drawn words (.sel-v) start where its words' direction starts, never the board's physical left (#36738, itm_01MAA59Z)", () => {
  // The board's `.scr` once said `text-align:left` (board9c.css) and reached every `.sel-v`; a native select resets its
  // own to `start` but this span did not, so right to left a pill wider than its words drew them flush left against the
  // chevron. The board now says `start` (itm_01MADMSY); the span keeps saying it itself.
  assert.match(css("design/board9c.css"), /\.scr\{[^}]*text-align:start/, "the board's words by their direction");
  const [[, v]] = rules(css("design/r5c-polish.css"), /^:root \.sel\.pd-sel\.pd-sel\.pd-sel>\.sel-v$/);
  assert.match(v, /(?:^|;)text-align:start;/, "the touch-screen words by their direction");
  // No other rule on a `.sel-v`, in any sheet, says a physical alignment.
  for (const [f, text] of SHEETS)
    for (const [s, b] of rules(text, /\.sel-v\b/)) assert.doesNotMatch(b, /text-align:\s*(?:left|right)/, `${f} ${s}`);
});

test("the phone's More keeps its one owner-approved Health dot and no other (design-system-and-ux, #14289)", () => {
  const dock = readFileSync(resolve(here, "../src/shell/Dock.tsx"), "utf8");
  assert.match(dock, /<Show when=\{t\.tab === "more" && !well\(\) && !moreN\(\)\}>\s*<span class="u-dock-dot" aria-hidden="true" \/>/, "only while Health is not well and nothing is counted");
  assert.equal((dock.match(/-dot\b/g) ?? []).length, 1, "no second dot");
});

test("the sidebar's rows, project name, Outcome ranks, grips, Later and Copy ID: by the words' direction (#37062 residuals)", () => {
  // A row's own room (12px before its words, 8px after) and the project's name: the base and its board9a twin.
  for (const f of ["design/board9a.css", "design/board9c.css"]) {
    const t = css(f);
    const [[, row]] = rules(t, /^\.row$/).filter(([, b]) => b.includes("height:32px"));
    assert.ok(row.includes("padding-block:0;padding-inline:12px 8px"), `${f}: .row's room by direction`);
    for (const [s, b] of rules(t, /^\.pj(?:,|$)/)) assert.doesNotMatch(b, PHYSICAL, `${f} ${s}`);
  }
  assert.ok(css("design/board9c.css").includes(":is(.col,.srl) li>.row>.np{margin-inline-end:0}"));
  // What the column holds aligns by the words' direction, the project's name, a paged fold's "Loading" and a rename's
  // error alike (itm_01MABWK50YHF71B67JRMC12ECK R4).
  assert.ok(css("design/sidebar-ux.css").includes(".bd .app.r27>.col{text-align:start}"), "the column's words on E in either direction");
  assert.ok(!css("design/sidebar-ux.css").includes(".bd .app.r27>.col>.pj{text-align:start}"), "one rule for the whole column, not the name's alone");
  // An Outcome's rank room, its grip and rank, Later and its Copy ID, on desktop, iPad and the phone; a head's grip.
  const ux = css("design/sidebar-ux.css"), ro = css("shell/sidebar-reorder.css");
  const SIDE = /(?:ol\.ord|\.ord)[^,]*li\.og[^,]*>(?:\.row|\.ogh|\.og-tag|\.cpr)$|\.tfl li\)\.cpw>\.cpr$|^\.ord \.ogh$|\.ord \.ogh\{?$|>\.col>\.pj$|>\.col \.row$|\.hh-e>\.hgr:last-child(?: \.ic)?$/;
  const found = [...rules(ux, SIDE), ...rules(ro, SIDE)];
  assert.ok(found.length >= 18, `the rank, grip, Later, copy and row rules: ${found.length}`);
  // Every physical side, shorthands too (#42462 M3): `padding:0 4px 0 2px` names a right and a left as surely as
  // `padding-left` does.
  for (const [s, b] of found) assert.deepEqual(physical(b), [], `${s}: a physical side in ${b}`);
  // A rank's number keeps to its box's end by the words' direction, never a physical right (#45697): no `:dir()`, which
  // the build lowers to a dead `:lang()` list, and no physical `text-align` on any rank, grip, Later or copy rule.
  const [[, num]] = rules(ro, /^\.ord \.og-n$/);
  assert.match(num, /(?:^|;)text-align:end(?:;|$)/, "the rank's number on its box's end");
  for (const [s, b] of [...found, ...rules(ro, /\.og-n$/)]) assert.doesNotMatch(b, /(?:^|;)\s*text-align\s*:\s*(?:left|right)\b/, `${s}: a physical text-align`);
  // Every offset at the list's end (the rank's box, Later, the copy) is a logical inset, its room named once on the list.
  assert.ok(ux.includes(".bd .app.r27:not(.phn)>.col ol.ord{--ogh-end:calc(var(--side-in) - 4px);--ogh-w:40px;--og-tag-w:40px;--ogh-touch-w:44px;--cpr-gap:4px;--rank:calc(var(--ogh-end) + var(--ogh-w) + var(--cpr-gap))}"));
  assert.ok(ro.includes(".ord .ogh{position:absolute;inset-inline-start:4px;top:calc(4px + var(--row-grow,0px)/2);z-index:1;display:inline-flex;align-items:center;gap:4px;height:24px;padding-block:0;padding-inline:2px 4px;"), "a rank's grip: 2px on its start, 4px on its end");
  // A disclosure chevron (a fold's head, a section's head) points the words' way while closed, and down open: by the
  // `dir` attribute, never `:dir()`, which the build lowers to a dead `:lang()` list (css-dir-lowering.test.mjs).
  for (const [f, sel] of [["design/app.css", ".fh"], ["shell/sidebar-reorder.css", ".cl-h .hf"]]) {
    const t = css(f);
    assert.ok(t.includes(`${sel}>.chv:is([dir=rtl],[dir=rtl] *){transform:rotate(0deg) scaleX(-1)}`), `${f}: closed, mirrored`);
    assert.ok(t.includes(`${sel}[aria-expanded=true]>.chv:is([dir=rtl],[dir=rtl] *){transform:rotate(-90deg) scaleX(-1)}`), `${f}: open, down`);
    const [[lsel]] = rules(t, new RegExp(`^${sel.replace(/\./g, "\\.").replace(/ /g, " ")}\\[aria-expanded=true\\]>\\.chv$`));
    const [[osel]] = rules(t, new RegExp(`^${sel.replace(/\./g, "\\.")}\\[aria-expanded=true\\]>\\.chv:is`));
    const [[csel]] = rules(t, new RegExp(`^${sel.replace(/\./g, "\\.")}>\\.chv:is`));
    assert.ok(cmp(spec(osel), spec(lsel)) > 0, `${f}: open right to left outranks the open turn`);
    assert.ok(cmp(spec(osel), spec(csel)) > 0, `${f}: open right to left outranks closed right to left`);
  }
  // The sidebar's own right-to-left rules say the attribute too (the notch's swap, the folded tab's chevron).
  for (const f of ["design/sidebar-ux.css", "design/app.css", "shell/sidebar-reorder.css"]) assert.doesNotMatch(css(f), /:dir\(/, `${f}: no :dir()`);
  // The phone's open-fold tray stands on the row's end by the words' direction (settle-touch.css), so its override takes
  // the outer, end padding in either direction (R2), and swipe-row.css only turns its slide right to left.
  assert.ok(ux.includes(".bd .app.r27.phn>.col .tfl-body li[data-sw]>.ra.ra.ra.ra.ra{padding-inline-end:0}"));
  const settle = css("design/settle-touch.css"), swipe = css("design/swipe-row.css");
  const [[, tray]] = rules(settle, /^\.bd \.app li\[data-sw\]>\.ra\.ra\.ra\.ra\.ra$/);
  assert.ok(tray.includes("inset-block:0;inset-inline:auto 0;") && tray.includes("padding-block:0;padding-inline:6px 8px;"), "the tray by the words' direction");
  assert.deepEqual(physical(tray), [], `the tray: ${tray}`);
  const [[, mirror]] = rules(swipe, /^\.bd \.app li\[data-sw\]:is\(\[dir=rtl\],\[dir=rtl\] \*\)>\.ra\.ra\.ra\.ra\.ra\.ra$/);
  assert.doesNotMatch(mirror, /(?:^|;)\s*(?:inset|padding)\s*:/, "right to left, no physical side or padding put back over it");
  assert.match(mirror, /transform:translateX\(min\(0px,calc\(-100% - var\(--sx,0px\)\)\)\);clip-path:inset\(0 0 0 max\(0px,calc\(100% \+ var\(--sx,0px\)\)\)\)/, "its slide and clip still mirrored");
  // A long swipe's main action and a hover tray's end, and a tray short of a tick's column, by direction too.
  assert.ok(settle.includes(".bd .app li[data-sw-full]>.ra .stl.ib,.bd .app li[data-sw-full]>.ra .rst.ib{flex:1;justify-content:flex-start;padding-inline-start:20px}"));
  assert.match(settle, /\.bd \.app li\.swr>\.ra\{position:absolute;top:50%;inset-inline-end:8px;/);
  assert.ok(swipe.includes(".bd .app li[data-sw-full]>.ra.ra:not(:has(.stl,.rst)) [data-slot=menu-trigger].ib.ib{display:flex;flex:1;justify-content:flex-start;padding-inline-start:20px}"));
  for (const [f, k] of [["design/sidebar-ux.css", "tk"], ["design/asks-dismiss.css", "akd-st"]]) {
    const t = css(f);
    assert.ok(t.includes(`.bd .app ul.al>li.${k}.swr>.ra{inset-inline-end:calc(var(--apr-w) + 8px)}`), `${f}: at rest, short of the tick`);
    assert.ok(t.includes(`.bd .app ul.al>li.${k}.swr[data-sw]>.ra.ra.ra.ra.ra{inset-inline-end:calc(var(--apr-w) + 4px)}`), `${f}: swiped, short of the tick, right to left too`);
  }
  // `--swf` from the face's start edge to the row's end, right to left from the face's right (kit/swipeRow.ts).
  const sw = readFileSync(resolve(here, "../src/kit/swipeRow.ts"), "utf8");
  assert.ok(sw.includes("return Math.round(rtl ? face.right - row.left : row.right - face.left);"), "the face's room, by direction");
  assert.ok(sw.includes('faceRoom(el.getBoundingClientRect(), face.getBoundingClientRect(), dirOf(el) === "rtl")'), "as the swipe begins");
});

test("the sidebar's frame right to left: head, column, foot, edge, strip and the pane's rule by the words' direction (itm_01MABWK50YHF71B67JRMC12ECK)", () => {
  const ux = css("design/sidebar-ux.css");
  // The notch's room: the screen's own sides, read by the frame's start and end.
  assert.ok(ux.includes(".bd .app.r27{--u-safe-start:var(--u-safe-l,0px);--u-safe-end:var(--u-safe-r,0px)}"));
  assert.ok(ux.includes(".bd .app.r27:is([dir=rtl],[dir=rtl] *){--u-safe-start:var(--u-safe-r,0px);--u-safe-end:var(--u-safe-l,0px)}"));
  for (const r of [
    ".bd .app.r27:not(.phn,.sb-off){padding-inline-start:var(--u-safe-start)}",
    "padding-top:var(--u-safe-t);padding-inline-end:var(--u-safe-end);padding-bottom:0}",
    "column-gap:0;min-width:0;padding-inline-start:calc(16px + var(--u-safe-start))}",
    ".bd .app.r27.sb-off{padding-inline-start:calc(44px + var(--u-safe-start))}",
    "height:calc(var(--u-bar) + 1px);padding-block:0;padding-inline:8px var(--side-end);",
    ".bd .app.r27:not(.phn)>.sh{padding-inline-end:max(var(--side-end),calc(20px - var(--sb-gap)))}",
    ".bd .app.r27:not(.phn)>:is(.col,.sft){padding-inline-end:var(--side-end)}",
    ".bd .app.r27:not(.phn)>:is(.sh,.col,.sft){padding-inline-end:max(0px,20px - var(--sb-gap))}",
    ".bd .app.r27:not(.phn)>.col{padding-inline-start:var(--side-start)}",
    ".bd .app.r27:not(.phn,.sb-off)>:is(.main,.th){border-inline-start:1px solid var(--u-rule)}",
    ".bd .app.r27:not(.phn)>:is(.main,.th){margin-inline-start:0}",
    "grid-column:2/3;grid-row:auto;inset-inline:auto -6px;",
    ".bd .app.r27>.sb-split::after{content:\"\";position:absolute;top:0;bottom:0;inset-inline-start:5px;",
    ".bd .app.r27.sb-off>.sb-split{grid-column:auto;inset-inline:var(--u-safe-start) auto}",
    ".bd .app.r27>.sb-split{inset-inline-end:calc(0px - var(--sb-gap));width:20px}",
    ".bd .app.r27>.sb-split::after{inset-inline-start:max(0px,18px - var(--sb-gap))}",
    ".bd .app.r27.sb-off>.sb-split::after{inset-inline-start:0}",
    "top:var(--u-safe-t);bottom:0;inset-inline:var(--u-safe-start) auto;z-index:3;",
    "top:50%;inset-inline-start:0;display:grid;place-items:center;box-sizing:border-box;width:12px;height:44px;border:1px solid var(--u-rule);border-inline-start:0;border-start-start-radius:0;border-end-start-radius:0;border-start-end-radius:8px;border-end-end-radius:8px;",
    ".bd .app.r27>.sb-pull>.sb-grip{width:26px;height:56px;border-start-end-radius:12px;border-end-end-radius:12px}",
    ".bd .app.r27.phn>.col{margin-inline:-12px;padding-inline:0}",
  ])
    assert.ok(ux.includes(r), r);
  // No physical side left on the frame, its head, column, foot, edge, strip or the pane's start, the notch's room
  // aside: a phone's own frame (`.phn`) keeps its symmetric gutters, which never turn.
  const FRAME = /^\.bd \.app\.r27(?:\.sb-off)?(?::not\(\.phn(?:,\.sb-off)?\))?(?:>(?::is\([^)]*\)|\.sh|\.col|\.sft|\.sb-split(?:::after)?|\.sb-pull(?:>\.sb-grip)?))?$/;
  const found = rules(ux, FRAME);
  assert.ok(found.length >= 20, `the frame's rules: ${found.length}`);
  for (const [s, b] of found) assert.deepEqual(physical(b), [], `${s}: a physical side in ${b}`);
  for (const [s, b] of rules(ux, FRAME)) assert.doesNotMatch(b, /border-(?:left|right)\s*:|border-radius\s*:\s*[^;\s]+ [^;\s]+/, `${s}: a physical border or corner in ${b}`);
  // The foot's own start inset, in its base and themed copies; an s10h page's pane inset the frame answers.
  for (const f of ["design/board9a.css", "design/board9c.css"]) {
    const t = css(f);
    assert.ok(t.includes(".sft{grid-area:ft;position:relative;display:flex;align-items:center;gap:4px;min-width:0;padding-block:12px 0;padding-inline:8px 0}"), `${f}: the foot`);
    for (const [s, b] of rules(t, /(?:^|\s)\.sft$/)) assert.deepEqual(physical(b), [], `${f} ${s}: ${b}`);
  }
  assert.ok(css("design/screens.css").includes(".app>.main:where(.s10h),.app>.th:where(.s10h){grid-area:main;margin-inline-start:20px}"));
  // An outcome head's +: its wider border and rounder corners on its start side, so its circle stays round the + (R3).
  const ro = css("shell/sidebar-reorder.css");
  const ADD = "border:solid transparent;border-block-width:6px;border-inline-width:8px 4px;border-start-start-radius:24px 22px;border-end-start-radius:24px 22px;border-start-end-radius:20px 22px;border-end-end-radius:20px 22px;background-clip:padding-box}";
  assert.ok(ro.includes(`.bd .app.r27.phn .hh-e>.add{box-sizing:border-box;${ADD}`), "the phone's +");
  assert.ok(ro.includes(`.bd .app.r27 .hh-e>.add{box-sizing:border-box;${ADD}`), "a finger's + on an iPad");
  assert.doesNotMatch(ro, /border-width:6px 4px 6px 8px|border-radius:24px 20px 20px 24px/, "no physical corner left");
});

test("Show less beside Showing all M: the token gives way first and whole, and WebKit draws the ellipsis (#37062 residuals)", () => {
  const ux = css("design/sidebar-ux.css");
  const [[, meta]] = rules(ux, /^\.bd \.app \.col li>\.row\.sb-more>\.sb-meta$/);
  assert.match(meta, /flex:1 1 0;min-width:0;/, "no width of its own to claim");
  assert.match(meta, /text-align:end/, "its words on the end edge");
  const [[, words]] = rules(ux, /^\.bd \.app \.col li>\.row\.sb-more:has\(>\.sb-meta\)>\.one$/);
  assert.equal(words.trim(), "flex:0 1 auto", "the words keep their width beside a token");
  const [[, one]] = rules(ux, /^\.bd \.app \.col li>\.row\.sb-more>\.one$/);
  assert.match(one, /^display:block;/, "a block, never the column's -webkit-box");
  assert.match(one, /white-space:nowrap/);
  // The comments too, so the guard reads the sheet as written, never stripped of them (#42462 M1).
  const raw = readFileSync(resolve(here, "../src/design/sidebar-ux.css"), "utf8");
  assert.ok(raw.includes("/*"), "the sheet as written, its comments in it");
  assert.doesNotMatch(raw, /physical, board9c\.css/, "no comment left saying a row's padding is physical");
  assert.doesNotMatch(raw, /The tray is physical|Physical, as the end inset is/, "nor that the tray or the frame is");
});

/** A selector's subject: its last compound, past its last top-level combinator (`li:has(> .wk) .ra:hover` is `.ra:hover`). */
const subject = (m) => {
  let depth = 0, at = 0;
  for (let i = 0; i < m.length; i++) {
    if ("([".includes(m[i])) depth++;
    else if (")]".includes(m[i])) depth--;
    else if (depth === 0 && /[\s>+~]/.test(m[i])) at = i + 1;
  }
  return m.slice(at);
};
/** Whether a selector's subject is a row's tray (`.ra`) itself, however it is reached (`li>.ra`, `li .ra`) or qualified
 *  (`.ra.ra`, `.ra:hover`, `.ra:is([dir=rtl] *)`, `:is(.ra,.wk)`): never something in it (`.ra .ib`, `.ra::after`) nor a
 *  row that has or lacks one (`li:has(.ra)`, `:not(.ra)`). */
const isTray = (m) => {
  let own = "";
  const sub = subject(m);
  if (/::|:(?:before|after)\b/.test(sub)) return false;
  for (let i = 0; i < sub.length; i++) {
    if (sub[i] === "[") i = sub.indexOf("]", i);
    else if (sub[i] === "(") {
      const [inside, end] = group(sub, i);
      if (/:(?:is|where)$/.test(own) && members(inside).some(isTray)) return true;
      i = end - 1;
    } else own += sub[i];
  }
  return /\.ra(?![\w-])/.test(own);
};

test("a tray is known as a rule's subject however it is reached or qualified, and never by what is in it", () => {
  for (const m of ["li>.ra", "li > .ra.ra", ".u-list li .ra", "li>.ra:hover", "li>.ra:is([dir=rtl],[dir=rtl] *)", "li>.ra[data-x='a b']", "li .ra.open:not(:empty)", "li>:is(.tr-at,.ra)", "li>:where(.wk, .x>.ra)"])
    assert.ok(isTray(m), m);
  for (const m of ["li>.ra .ib", "li>.ra>button", "li>.ra::after", "li .ra:before", "li:has(>.ra)", "li>:not(.ra)", "li>.ra+.x", "li>.rail", "li>.ra-x", "li>.x:is(.ra *)"])
    assert.ok(!isTray(m), m);
});

test("every swipe or hover tray (`.ra`) in the app's sheets rests on the row's end by the words' direction: no physical left or right, but the long swipe's mirrored pair (itm_01MABWK50YHF71B67JRMC12ECK P2-1)", () => {
  const SRC = resolve(here, "../src");
  const walk = (d) => readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(resolve(d, e.name)) : e.name.endsWith(".css") ? [resolve(d, e.name)] : []));
  // The long swipe: Settle takes the whole room, its left edge following the finger, and right to left its right edge.
  const LONG = new Set([
    "design/settle-touch.css .bd .app li[data-sw-full]>.ra.ra.ra.ra.ra",
    "design/swipe-row.css .bd .app li[data-sw-full]:is([dir=rtl],[dir=rtl] *)>.ra.ra.ra.ra.ra.ra",
  ]);
  let trays = 0;
  const bad = [];
  const long = new Set();
  for (const f of walk(SRC)) {
    const name = relative(SRC, f).split("\\").join("/");
    for (const [s, b] of rules(flat(readFileSync(f, "utf8")), /./)) {
      const hit = members(s).filter(isTray);
      if (!hit.length) continue;
      trays++;
      const found = physical(b);
      if (!found.length) continue;
      const keys = hit.map((m) => `${name} ${m}`);
      if (keys.every((k) => LONG.has(k))) keys.forEach((k) => long.add(k));
      else bad.push(`${name}: ${hit.join(", ")} { ${found.join("; ")} }`);
    }
  }
  assert.ok(trays >= 40, `the trays' rules found: ${trays}`);
  assert.deepEqual(bad, [], "a tray placed by a physical side: say inset-inline-end (or -start)");
  assert.deepEqual([...long].sort(), [...LONG].sort(), "the long swipe's pair still follows the finger by its physical edge, each direction its own");
  // The five that turned (P2-1): Needs you's phone rows and the mobile Inbox's, beside their tick or More.
  const focus = css("design/asks-focus.css");
  assert.equal(focus.match(/>\.ra\{display:flex;top:50%;inset-inline-end:calc\(var\(--u-tap\) \+ 8px\);/g)?.length, 2);
  const inbox = css("asks/mobile-inbox.css");
  assert.equal(inbox.match(/> \.ra\.ra\.ra \{[^}]*inset-inline-end: 46px;/g)?.length, 3);
});

test("a code block's head: the language's room and Wrap, Copy and Run's gap by the words' direction, never a physical side (#39198 n2)", () => {
  // A command's head (canvas.css) and a fenced block's (structured-content.css, the wiki's own), at every width and pointer:
  // the head, its controls' box however its combinator is spaced (`]>.u-code-ctl`, `] > .u-code-ctl`), and Wrap and Copy
  // themselves, alone or as `:is(button.u-wrap, button.u-copy)`, in every state (#46432 M1); and a command's own Wrap,
  // Copy and Run (`.cbhd .u-ib`, `.cbhd .cbp`, and a button's mark), at rest, hovered, pressed, focused, on a phone and
  // under a finger (#51214 m1).
  const HEAD =
    /(?:^|\s)\.cbhd$|\.cba(?:>\.u-ib\+\.cbp)?$|\.cbhd \.(?:u-ib|cbp)(?:\[[^\]]*\]|:[a-z-]+(?:\([^)]*\))?)*(?: \.u-ic)?$|\[data-markdown="?code-header"?\]$|\[data-markdown="?code-header"?\]\s*>\s*\.u-code-ctl$|\[data-markdown="?code-header"?\]\s+(?::is\(\s*button\.u-wrap\s*,\s*button\.u-copy\s*\)|button\.u-(?:wrap|copy))(?:\[[^\]]*\]|:[a-z-]+)*$/;
  const found = [];
  for (const f of ["design/canvas.css", "design/structured-content.css", "wiki/wiki.css"]) {
    const own = rules(css(f), HEAD);
    assert.ok(own.length >= 2, `${f}: its code head rules, ${own.length}`);
    for (const [s, b] of own) found.push([`${f} ${s}`, b]);
  }
  assert.ok(found.length >= 45, `the code head rules: ${found.length}`);
  // The spaced controls' box and the grouped buttons are read too, not passed over by their spelling.
  const named = found.map(([s]) => s);
  assert.ok(named.includes('design/structured-content.css .pz-w[data-markdown="root"] [data-markdown="code-header"] > .u-code-ctl'), "the spaced `] > .u-code-ctl`");
  assert.ok(named.includes('design/structured-content.css .pz-w[data-markdown="root"] [data-markdown="code-header"] :is(button.u-wrap, button.u-copy)'), "Wrap and Copy as one rule");
  assert.ok(named.includes("wiki/wiki.css .wk .wk-md.pz-w [data-markdown=code-header]>.u-code-ctl"), "the wiki's unspaced box");
  // A command's Wrap, Copy and Run, in every state, are read too: no rule that names them is passed over (#51214 m1).
  for (const s of [".cbhd .u-ib", ".cbhd .cbp", ".cbhd .u-ib .u-ic", ".cbhd .u-ib:focus-visible", '.cbhd .u-ib:is(:hover,:active,[aria-pressed="true"]):not(:disabled)', ".phn .cbhd .u-ib", ".phn .cbhd .cbp"])
    assert.ok(named.includes(`design/canvas.css ${s}`), `a command's control: ${s}`);
  const cmd = rules(css("design/canvas.css"), /\.cbhd \.(?:u-ib|cbp)/);
  assert.ok(cmd.length >= 11, `a command's control rules: ${cmd.length}`);
  assert.deepEqual(cmd.filter(([s]) => !HEAD.test(s)).map(([s]) => s), [], "every rule on a command's Wrap, Copy or Run is guarded");
  for (const [s, b] of found) assert.deepEqual(physical(b), [], `${s}: a physical side in ${b}`);
  const canvas = css("design/canvas.css");
  assert.ok(canvas.includes(".cbhd{display:flex;align-items:center;gap:6px;min-height:36px;padding-block:2px;padding-inline:12px 6px;"));
  assert.ok(canvas.includes(".cba>.u-ib+.cbp{margin-inline-start:4px}"), "Run's gap on the side the words come from");
  // The language fills the head (.cbl flex:1), so the controls need no auto margin of their own.
  assert.ok(canvas.includes(".cba{display:inline-flex;align-items:center;gap:2px;flex:none}"));
  const sc = css("design/structured-content.css");
  assert.equal((sc.match(/\[data-markdown="code-header"\] \{[^}]*padding-block: 0; padding-inline: 12px 4px;/g) ?? []).length, 3, "base, phone and coarse");
});

test("a Settings section's note and head action stand at its heading's end by the words' direction, and accounts.css names no physical side (itm_01MAFQ4TAN, #53126)", () => {
  const a = css("design/accounts.css");
  const [[, act]] = rules(a, /^\.u-set-col \.u-set-head-act$/);
  assert.match(act, /position: absolute;/);
  assert.match(act, /inset-inline-end: 0;/);
  const [[, note]] = rules(a, /^\.u-set-col > \.u-set-sec > \.u-set-note$/);
  assert.match(note, /position: absolute;/);
  assert.match(note, /inset-inline-end: 0;/);
  // Its words in their own order: "2 of 3 on" on a right-to-left page, never "of 3 on 2".
  assert.match(note, /unicode-bidi: plaintext;/);
  // Its 16px line on the middle of the name's, which is a control and 8 more high: (tap + 8) / 2 - 8.
  assert.match(rules(a, /^\.u-set-col > \.u-set-sec > h2$/)[0][1], /min-height: calc\(var\(--u-tap\) \+ 8px\);/);
  assert.match(note, /top: calc\(var\(--u-tap\) \/ 2 - 4px\);/);
  for (const [s, b] of [...rules(a, /\.u-set-(?:head-act|note)$/)]) assert.deepEqual(physical(b), [], `${s}: a physical side in ${b}`);
  // No rule in the sheet says a physical side at all (left/right, their margins and paddings, a two-sided inset).
  const all = rules(a, /./);
  assert.ok(all.length > 100, `accounts.css rules: ${all.length}`);
  for (const [s, b] of all) assert.deepEqual(physical(b), [], `accounts.css ${s}: a physical side in ${b}`);
  // A price's sum keeps to its row's end by direction, here and in the usage sheet.
  assert.match(rules(a, /^\.u-set-prices \.r5p-sum$/)[0][1], /margin-inline-start: 0;/);
  const usage = css("design/r5b-accounts-usage.css");
  assert.ok(usage.includes(".r5p-sum{flex:none;margin-inline-start:auto;"), "the sum at its row's end");
  assert.ok(usage.includes(".r5p-sum{margin-inline-start:0}"), "a narrow card's sum, under its name");
  for (const [s, b] of rules(usage, /\.r5p-sum$/)) assert.deepEqual(physical(b), [], `${s}: a physical side in ${b}`);
});

test("a Settings page: its words, its tables' cells and an update's bar by the words' direction (Release notes while updating)", () => {
  const set = css("design/settings2.css"), up = css("design/places2.css");
  // The board's `.scr{text-align:left}` reaches every line a page draws outside a row: an empty page's, a release's notes.
  const [[, col]] = rules(set, /^\.us-col$/);
  assert.match(col, /(?:^|;)\s*text-align:\s*start(?:;|$)/, "the column's words on its start edge in either direction");
  const [[, cell]] = rules(set, /^\.us-table :is\(th, td\)$/);
  assert.deepEqual(physical(cell), [], `a table's cells: a physical side in ${cell}`);
  const [[, fill]] = rules(up, /^:is\(\.upa,\.upr,\.upw\) \.pfm>span$/);
  assert.deepEqual(physical(fill), [], `the bar's fill: a physical side in ${fill}`);
  // Only where motion is wanted: never over the reduced-motion rule that stills the bar (`animation: none`).
  assert.ok(up.includes("@media (prefers-reduced-motion:no-preference){:is(.upa,.upr,.upw) .pfm.ind>span:is([dir=rtl],[dir=rtl] *){animation-name:pfm-sweep-rtl}}"), "a bar with no share yet sweeps the words' way, motion allowed");
  assert.doesNotMatch(up.replace(/@media \(prefers-reduced-motion:no-preference\)\{[^{}]*\{[^{}]*\}\}/g, ""), /pfm-sweep-rtl\}/, "the right-to-left sweep outside the motion query");
  // A page's one line and its one action read together, never a danger action's room taken (LDanger). The notes' own
  // page that drew a line under its facts is gone (What's new holds them), and its rule with it.
  assert.equal(set.split(".us-col > .us-none + .us-acts:not(.us-danger) {").length - 1, 2, "desktop and phone, LDanger left out");
  assert.doesNotMatch(set, /\.us-col > \.us-none \+ \.us-acts \{/, "a rule that reaches LDanger");
  assert.ok(!up.includes(".us-sec+.us-none"), "the retired notes page's rule");
  // What's new's changes keep their titles' order too.
  assert.ok(readFileSync(resolve(here, "../src/settings/Updates.tsx"), "utf8").includes('<span class="pfn-gt"><bdi>{s.title}</bdi></span>'));
  // A closed part of the notes points the words' way, and down once open (the open rule outweighs it).
  assert.ok(up.includes(":is(.upa,.upr,.upw) .pfn-cv:is([dir=rtl],[dir=rtl] *){transform:rotate(180deg)}"));
  // A row that leads on ends in a chevron that points the words' way too, beside those parts: the glyph is turned about
  // its own middle, so the rules that place it stand. Only a mark that turns (`data-turns`): the chevron, and the arrow of
  // a row that opens elsewhere; never a check (a list of ticks) or a choice's arrow. rtl-chevrons.css alone says it; settings2.css turns nothing.
  const turned = rules(css("design/rtl-chevrons.css"), /^:is\(\.us-row-e > \.ic, \.us-row-go > \.ic, \.nvr > \.nvv\).*> use/);
  assert.equal(turned.length, 1, "one rule turns every row's chevron");
  assert.match(turned[0][0], /^:is\(\.us-row-e > \.ic, \.us-row-go > \.ic, \.nvr > \.nvv\)\[data-turns\]:is\(\[dir=rtl\],\[dir=rtl\] \*\) > use$/);
  assert.equal(turned[0][1].trim(), "scale: -1 1; transform-origin: 50% 50%;");
  for (const [sel, body] of rules(set, /rtl/)) assert.doesNotMatch(body, /scale|rotate|matrix/, `${sel}: a second turn in settings2.css`);
  // Words written in their own language keep its order: a sentence never starts with its full stop.
  const tsx = readFileSync(resolve(here, "../src/settings/Updates.tsx"), "utf8");
  for (const part of ['<h3 class="pfn-t"><bdi>', '<h4 class="pfn-h"><bdi>', '<p class="pfn-p"><bdi>', "<b><bdi>{item.lead}", "<span><bdi>{item.text}", '<span class="pfn-gt"><bdi>']) assert.ok(tsx.includes(part), part);
});
