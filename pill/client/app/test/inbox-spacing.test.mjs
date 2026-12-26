// The Inbox's spacing and vertical rhythm (board #12942): the two cards stand 12px apart, a card's groups are even
// inside it (8px at the card's edges, 12px each side of a group's rule), the desktop pane keeps 16px on both sides, no
// filter bar is styled (it is gone), and a group's heading sits on its rows' axes on the desktop. Every rule is
// checked in the source, and each is weighed against the board and app rules it refines: the boards are
// `@scope (.bd)`, so a fix has to outweigh them by specificity, never by order.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => readFileSync(resolve(SRC, p), "utf8");
const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

const focus = strip(read("design/asks-focus.css"));
const app = strip(read("design/app.css"));
const board = strip(read("design/board9c.css"));
const askCss = strip(read("design/ask.css"));

// Every style rule of a sheet, inside @scope, @container and @media too, as [selectors, declarations].
const parsed = new Map();
const rules = (css) => {
  if (parsed.has(css)) return parsed.get(css);
  const out = [];
  let depth = 0;
  let start = 0;
  let sel = "";
  for (let i = 0; i < css.length; i++) {
    const c = css[i];
    if (c === "{") {
      if (depth === 0) {
        sel = css.slice(start, i).trim();
        start = i + 1;
      }
      depth++;
    } else if (c === "}") {
      depth--;
      if (depth === 0) {
        const body = css.slice(start, i);
        if (sel.startsWith("@")) out.push(...rules(body));
        else out.push([sel, body]);
        start = i + 1;
      }
    }
  }
  parsed.set(css, out);
  return out;
};
const declsOf = (css, selector) => rules(css).filter(([s]) => splitList(s).includes(selector)).map(([, d]) => d);
const has = (css, selector, decl) => declsOf(css, selector).some((d) => d.split(";").map((x) => x.trim()).includes(decl));

// Selector specificity [ids, classes, elements]; :is/:not/:has take their heaviest argument, :where weighs nothing.
const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const cmp = (a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2];
const spec = (sel) => {
  let s = [0, 0, 0];
  let i = 0;
  while (i < sel.length) {
    const c = sel[i];
    if (c === "#") {
      s = add(s, [1, 0, 0]);
      i++;
      while (i < sel.length && /[\w-]/.test(sel[i])) i++;
    } else if (c === ".") {
      s = add(s, [0, 1, 0]);
      i++;
      while (i < sel.length && /[\w-]/.test(sel[i])) i++;
    } else if (c === "[") {
      s = add(s, [0, 1, 0]);
      i = sel.indexOf("]", i) + 1;
    } else if (c === ":") {
      const el = sel[i + 1] === ":";
      i += el ? 2 : 1;
      let name = "";
      while (i < sel.length && /[\w-]/.test(sel[i])) name += sel[i++];
      let arg = null;
      if (sel[i] === "(") {
        let depth = 0;
        const from = i + 1;
        for (; i < sel.length; i++) {
          if (sel[i] === "(") depth++;
          if (sel[i] === ")" && --depth === 0) break;
        }
        arg = sel.slice(from, i);
        i++;
      }
      if (el) s = add(s, [0, 0, 1]);
      else if (name === "where") continue;
      else if (["is", "not", "has"].includes(name)) s = add(s, splitList(arg).map(spec).sort(cmp).at(-1));
      else s = add(s, [0, 1, 0]);
    } else if (/[a-zA-Z]/.test(c)) {
      s = add(s, [0, 0, 1]);
      while (i < sel.length && /[\w-]/.test(sel[i])) i++;
    } else i++;
  }
  return s;
};
const outweighs = (mine, theirs, sheet, label) => {
  assert.ok(declsOf(sheet, theirs).length > 0, `${label}: ${theirs} is still where it was weighed`);
  assert.ok(cmp(spec(mine), spec(theirs)) > 0, `${label}: ${mine} ${spec(mine)} outweighs ${theirs} ${spec(theirs)}`);
};

test("the specificity counter weighs selectors as the cascade does", () => {
  assert.deepEqual(spec(".bd .akn .ng .gp:first-child"), [0, 5, 0]);
  assert.deepEqual(spec(".bd .app:not(.phn,.phn *) .akn .gp>h2>.fw"), [0, 6, 1]);
  assert.deepEqual(spec(".phn .sec:is(.ng,.rs,.rls,.gp)"), [0, 3, 0]);
  assert.deepEqual(spec(".ng .gp>h2"), [0, 2, 1]);
  assert.deepEqual(spec(".fw:where(.th .ask)"), [0, 1, 0]);
});

test("Fix 1: the asks card and the Snoozed and Settled card stand 12px apart", () => {
  const d = declsOf(focus, ".bd .akn .akn-l").join(";");
  for (const decl of ["container:um-needs/inline-size", "display:grid", "grid-template-columns:minmax(0,1fr)", "gap:12px", "align-content:start", "min-width:0"])
    assert.ok(d.split(";").includes(decl), decl);
});

test("Fix 2: a card's groups are even inside it, the same above and below each rule", () => {
  assert.ok(!/\.gp\+\.gp\{margin-top:16px\}/.test(focus), "the stacked 16px is gone");
  assert.ok(has(focus, ".bd .akn .akn-l>.ng", "padding-block:8px"));
  assert.ok(has(focus, ".bd .phn .akn .akn-l>.ng", "padding-block:4px") && has(focus, ".bd .app.phn .akn .akn-l>.ng", "padding-block:4px"), "the phone keeps 4px");
  assert.ok(has(focus, ".bd .akn .ng .gp", "padding:8px 0"));
  assert.ok(has(focus, ".bd .akn .ng .gp:first-child", "padding-top:0"));
  assert.ok(has(focus, ".bd .akn .ng .gp:last-child", "padding-bottom:0"));
  assert.ok(has(focus, ".bd .akn .ng .gp:only-child", "padding-block:0"));
  for (const decl of ["margin-top:0", "padding-top:12px", "border-top:1px solid var(--u-rule)"]) assert.ok(has(focus, ".bd .akn .gp+.gp", decl), decl);
  assert.ok(has(focus, ".bd .akn .ng .gp:has(+.gp)", "padding-bottom:12px"), "12px above the rule as below it");
  assert.ok(has(focus, ".bd .akn .ng .gp>:is(h2,h3,.akno-gh)", "margin-bottom:4px"));
  assert.ok(has(focus, ".bd .akn .ng .gp>:is(h2,h3,.akno-gh):last-child", "margin-bottom:0"), "a folded group keeps nothing under its heading");
  // Weighed against what they refine: app.css (unscoped) and 9c (scoped, so it wins every tie).
  outweighs(".bd .akn .ng .gp", ".ng .gp", app, "app.css");
  outweighs(".bd .akn .ng .gp:first-child", ".ng .gp:first-child", app, "app.css");
  outweighs(".bd .akn .ng .gp>:is(h2,h3,.akno-gh)", ".ng .gp>h2", app, "app.css");
  outweighs(".bd .akn .ng .gp", ".gp", board, "9c");
  outweighs(".bd .akn .gp+.gp", ".gp+.gp", board, "9c");
  outweighs(".bd .akn .akn-l>.ng", ".sec:is(.ng,.rs,.rls)", board, "9c");
  outweighs(".bd .akn .akn-l>.ng", ".ng", board, "9c");
  outweighs(".bd .phn .akn .akn-l>.ng", ".phn .sec:is(.ng,.rs,.rls,.gp)", board, "9c");
  // The desktop card rule must not outweigh the phone's: the phone's is heavier.
  assert.ok(cmp(spec(".bd .phn .akn .akn-l>.ng"), spec(".bd .akn .akn-l>.ng")) > 0);
  assert.ok(cmp(spec(".bd .app.phn .akn .akn-l>.ng"), spec(".bd .akn .akn-l>.ng")) > 0);
  // The rule's padding comes after the plain group's, which it ties.
  assert.ok(focus.indexOf(".bd .akn .gp+.gp{") > focus.indexOf(".bd .akn .ng .gp{"));
});

test("Fix 3: the desktop pane keeps 16px at its end as at its start, and the phone keeps its own", () => {
  assert.ok(has(focus, ".bd .app.r27:not(.phn)>.main.akn", "padding-inline-end:16px"));
  assert.ok(has(board, ".main", "padding-block:12px 0") && has(board, ".main", "padding-inline:16px 0"), "9c's pane starts 16px in and has no end padding, by the words' direction");
  assert.ok(declsOf(strip(read("design/sidebar-ux.css")), ".bd .app.r27:not(.phn)").some((d) => /padding-inline-end:var\(--u-safe-end\)/.test(d)), "the Compact frame's end padding is a phone's notch on its side alone, 0 on a desktop (#24805 N5), on its end by the words' direction");
  outweighs(".bd .app.r27:not(.phn)>.main.akn", ".main", board, "9c");
  // Nothing on the phone's pane, nor on the open ask's: but one rule, the pane's sideways clip (`overflow-x:hidden`
  // alone), which holds on every width, the phone's too (inbox-sr-overflow.test.mjs).
  const CLIP = ".bd .app.r27>.main.akn";
  let clip = 0;
  for (const [s, d] of rules(focus)) {
    if (!/\.main\.akn/.test(s)) continue;
    if (s === CLIP && d.split(";").map((x) => x.trim()).filter(Boolean).join(";") === "overflow-x:hidden") {
      clip++;
      continue;
    }
    assert.ok(!/\.akv/.test(s) && /:not\(\.phn\)/.test(s), s);
  }
  assert.equal(clip, 1, "the one sideways clip, and nothing else, on every width");
});

test("Fix 4: the filter bar is gone (owner, 15 Dec 2026), its rules with it; the pane's 12px gap stands between the rest", () => {
  // The bar (.nfr), its Blocking pick (.nbk) and its project pick and menu rows (.akpf, .akpm): no rule left for any.
  const dead = /\.(nfr|nbk|akpf|akpm)(?![\w-])/g;
  for (const [s] of [...rules(focus), ...rules(app), ...rules(board), ...rules(askCss)]) {
    assert.ok(!new RegExp(dead.source).test(s), `${s}: no filter bar to style`);
  }
  // `rules` walks into @-blocks only, so a rule nested in a style rule (`.akn{.nbk{}}`, `&.nbk`) lands in its parent's
  // body unseen: each whole sheet, comments stripped, is read for the selectors too.
  const deadIn = (css) => [...css.matchAll(dead)].map((m) => m[0]);
  for (const [name, css] of Object.entries({ "asks-focus.css": focus, "app.css": app, "board9c.css": board, "ask.css": askCss })) {
    assert.deepEqual(deadIn(css), [], `${name}: no filter bar to style, nested or not`);
  }
  // The guard catches what the rule walk alone misses: a nested rule, an `&` rule and one inside @scope.
  for (const nested of [".akn{.nbk{display:none}}", ".akn{&.nfr{gap:0}}", "@scope (.bd){.akn{.akpf>.ic{width:0}}}", ".akn{.x .akpm{}}"]) {
    assert.ok(rules(nested).every(([s]) => !new RegExp(dead.source).test(s)), `the rule walk alone misses ${nested}`);
    assert.ok(deadIn(strip(nested)).length > 0, `the sheet read catches ${nested}`);
  }
  // Comments are not rules: a note that names the bar never trips it, and a name that only starts the same never does.
  assert.deepEqual(deadIn(strip("/* .nbk was the Blocking pick */.akn{gap:0}")), []);
  assert.deepEqual(deadIn(strip(".nbkx{}.akpf-row{}")), []);
  assert.ok(has(board, ".main", "gap:12px"), "the pane's own 12px gap");
});

test("Fix 5: a group's heading sits on its rows' axes on the desktop, Notices and Clear all too", () => {
  const fw = ".bd .app:not(.phn,.phn *) .akn .gp>h2>.fw";
  for (const decl of ["box-sizing:border-box", "width:calc(100% + 16px)", "margin-inline:-8px", "padding-inline:8px", "column-gap:12px", "border-radius:var(--u-r-panel)"]) assert.ok(has(focus, fw, decl), decl);
  const ngh = ".bd .app:not(.phn,.phn *) .akn .akno-gh>h2>.fw";
  for (const decl of ["padding-inline:8px", "column-gap:12px", "border-radius:var(--u-r-panel)"]) assert.ok(has(focus, ngh, decl), decl);
  assert.ok(has(focus, ".bd .app:not(.phn,.phn *) .akn .gp>.akno-gh", "margin-inline:-8px"), "Notices hang their whole head");
  // Owner note 64: the chevron's left edge stands on the marks' left edge. 9c's `justify-self:start` holds, and no
  // rule here moves the chevron.
  assert.ok(has(board, ".fw>.ic", "justify-self:start"), "9c keeps the chevron at its track's start");
  for (const [s, d] of rules(focus)) assert.ok(!(/\.fw>\.ic|\.fw \.ic/.test(s) && /justify-self/.test(d)), `${s}: the chevron is 9c's`);
  // The axes the heading meets: a row hangs 8px (9c's `.al`) and pads 8px back; its mark is 20px, 12px before the title.
  assert.ok(has(board, ".al", "margin:0 -8px"), "9c's list hangs 8px");
  assert.match(focus, /li\.akr>\.ar\.akr\{[^}]*grid-template-columns:20px [^}]*column-gap:12px;[^}]*padding:8px 8px/);
  outweighs(fw, ".fw", board, "9c");
  outweighs(".bd .app:not(.phn,.phn *) .akn .gp>.akno-gh", ".bd .akn .akno-gh", focus, "asks-focus");
  // Clear all keeps its place beside the heading.
  assert.ok(has(focus, ".bd .akn .akno-gh", "display:flex") && has(focus, ".bd .akn .akno-ca", "flex:none"));
  // Every heading rule is the desktop's or the phone's, and only the desktop's hangs.
  for (const [s, d] of rules(focus)) {
    if (!/>\.fw\b/.test(s)) continue;
    const desk = s.includes(".app:not(.phn,.phn *)");
    assert.ok(desk || /\.phn \.akn|\.app\.phn \.akn/.test(s), s);
    if (!desk) assert.ok(!/margin|width/.test(d), `${s}: the phone's heading is not hung`);
  }
});

test("X1: a new ask's spoken \", new\" stays inside its clipped title, so the pane never scrolls sideways", () => {
  assert.ok(has(board, ".sr", "position:absolute") || /\.sr\{[^}]*position:absolute/.test(board), "9c's .sr is absolute");
  for (const s of [".bd .akr>.ar>.l1", ".bd .akno-w"]) assert.ok(has(focus, s, "position:relative"), s);
  assert.ok(has(focus, ".bd .akr>.ar>.l1", "overflow:hidden"), "the title clips what it holds");
});

test("X2: under 900px, who asked never starves the answer: its track is 240px at most and 38% of the row", () => {
  const row = ".bd .app ul.al.akrl>li.akr>.ar.akr";
  assert.ok(has(focus, row, "grid-template-columns:20px minmax(0,1fr) minmax(0,min(240px,38%)) auto"));
  assert.ok(has(focus, row, 'grid-template-areas:"pi t t bn" ". an who at"'), "the answer is the 1fr track, who the capped one");
  assert.ok(!declsOf(focus, row).some((d) => d.includes("minmax(0,240px) auto")), "the bare 240px cap is gone");
});

test("X3: on the phone, headings and rows share one axis: the 24px mark on the card's text edge, titles at 56px", () => {
  const rows = [".bd .phn .app ul.al.akrl>li.akr>.ar.akr", ".bd .app.phn ul.al.akrl>li.akr>.ar.akr"];
  const notes = [".bd .phn .app ul.al.akrl>li.akno>.ar.akno-face", ".bd .app.phn ul.al.akrl>li.akno>.ar.akno-face"];
  for (const s of [...rows, ...notes]) {
    assert.ok(has(focus, s, "padding:8px 0 8px 8px"), `${s}: pads back the 8px it hangs`);
    assert.ok(declsOf(focus, s).some((d) => d.includes("grid-template-columns:24px ")), `${s}: a 24px mark`);
  }
  assert.ok(!/padding:8px 0 8px 16px/.test(focus), "no 16px start pad left on the phone");
  const fw = [".bd .phn .akn :is(.gp>h2,.akno-gh>h2)>.fw", ".bd .app.phn .akn :is(.gp>h2,.akno-gh>h2)>.fw"];
  for (const s of fw) {
    for (const decl of ["grid-template-columns:24px minmax(0,1fr)", "column-gap:12px"]) assert.ok(has(focus, s, decl), `${s}: ${decl}`);
    outweighs(s, ".fw", board, "9c");
  }
  // The phone's 44px heading floor stays 9c's, unweighed here.
  assert.ok(rules(board).some(([s, d]) => s.startsWith(".phn :is(") && s.includes(".fw") && d.includes("min-height:44px")), "44px headings");
  // A notice's row on the phone's axes outweighs its desktop row, so its 24px mark holds.
  for (const s of notes) outweighs(s, ".bd .app ul.al.akrl>li.akno>.ar.akno-face", focus, "asks-focus");
});

test("guardrails: unified tokens only in the rhythm rules, no row moves, the shipped selectors stay", () => {
  const block = rules(focus).filter(([s]) => /\.akn\b|\.akn-l|\.akno-gh/.test(s) && !/\.akr\b|\.akno>/.test(s));
  assert.ok(block.length >= 15);
  for (const [s, d] of block) {
    // The ask's own gap (ask-view.css `--_akv-gap`), which the phone's foot spacer gives back (Notice Focus's too).
    for (const v of d.match(/var\(--[\w-]+\)/g) ?? []) assert.ok(v.startsWith("var(--u-") || v === "var(--_akv-gap)", `${s}: ${v}`);
    assert.ok(!/transition/.test(d), `${s}: no transition`);
  }
  assert.ok(!/li\.akr[^{]*\{[^}]*transition/.test(focus));
  for (const sel of [".akrl", ".apr", ".akr-no", ".akr-a1", ".akv-sp", ".akb", ".akno-gh", ".akno-ca"]) assert.ok(focus.includes(sel), sel);
});

// ---- The open ask's answer bar and the narrow pane's rows (board #13785; #13365, #13382 R1; Review 1 #14028) ----

// The text of the at-rule block whose prelude is `prelude`, braces balanced; null when absent.
const atBlock = (css, prelude) => {
  const at = css.indexOf(prelude);
  if (at < 0) return null;
  const open = css.indexOf("{", at);
  let depth = 0;
  for (let i = open; i < css.length; i++) {
    if (css[i] === "{") depth++;
    if (css[i] === "}" && --depth === 0) return { at, end: i + 1, body: css.slice(open + 1, i) };
  }
  return null;
};
// The declarations a selector gets outside any @container or @media (the top-level sheet only).
const topDecls = (css, selector) => {
  const out = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < css.length; i++) {
    if (css[i] === "{") {
      if (depth === 0) {
        const sel = css.slice(start, i).trim();
        const close = css.indexOf("}", i);
        if (!sel.startsWith("@") && splitList(sel).includes(selector)) out.push(css.slice(i + 1, close));
      }
      depth++;
    } else if (css[i] === "}") {
      depth--;
      if (depth === 0) start = i + 1;
    }
  }
  return out;
};
const declList = (d) => d.split(";").map((x) => x.trim()).filter(Boolean);

test("A1: a long action label wraps inside its button, read whole, never cut at either side", () => {
  const btn = ".bd .akb-acts>.btn";
  for (const decl of [
    "box-sizing:border-box",
    "flex:0 1 auto",
    "min-width:var(--u-tap)",
    "max-width:100%",
    "height:auto",
    "min-height:var(--u-tap)",
    "padding:6px 14px",
    "border-radius:22px",
    "line-height:1.35",
    "text-align:center",
    "white-space:normal",
    "overflow-wrap:anywhere",
    "overflow:visible",
  ])
    assert.ok(has(focus, btn, decl), `${btn}: ${decl}`);
  const all = declsOf(focus, btn).flatMap(declList);
  for (const bad of ["white-space:nowrap", "text-overflow:ellipsis", "overflow:hidden", "min-width:0"]) assert.ok(!all.includes(bad), `${btn}: no ${bad}`);
  // 9c's `.btn` is a centred inline grid, 32px tall, one line: the bar's rule outweighs every part of it. A one-glyph
  // label ("3") still keeps a target's width: --u-tap (32px, 44px under a finger), and 64px on the phone (A2).
  assert.ok(has(board, ".btn", "height:32px") && has(board, ".btn", "white-space:nowrap"), "9c's .btn is what is refined");
  outweighs(btn, ".btn", board, "9c");
  // The row of actions may shrink inside the bar.
  assert.ok(has(focus, ".bd .akb-acts", "min-width:0") && has(focus, ".bd .akb-acts", "flex-wrap:wrap"));
});

test("A2: on the phone the bar's buttons keep 9c's 64x44 floor and pad a wrapped label clear", () => {
  assert.ok(has(focus, ".bd .phn .akb-acts>:is(.btn,.lk)", "min-height:44px"), "44px touch floor");
  for (const decl of ["min-width:64px", "padding:10px 16px"]) assert.ok(has(focus, ".bd .phn .akb-acts>.btn", decl), decl);
  assert.ok(has(board, ".phn .btn", "min-width:64px"), "9c's phone width floor, kept in the bar");
  assert.ok(cmp(spec(".bd .phn .akb-acts>.btn"), spec(".bd .akb-acts>.btn")) > 0, "the phone's 64px outweighs --u-tap");
  assert.ok(cmp(spec(".bd .phn .akb-acts>.btn"), spec(".bd .akb-acts>.btn")) > 0, "the phone's padding outweighs the desktop's");
  assert.ok(cmp(spec(".bd .phn .akb-acts>:is(.btn,.lk)"), spec(".bd .akb-acts>.btn")) > 0, "the phone's 44px outweighs --u-tap");
  outweighs(".bd .phn .akb-acts>:is(.btn,.lk)", ".phn :is(.ib,.btn,.lk,.ln,.fold,.fw,.mi,.ck)", board, "9c");
});

test("A3: the comment has the bar's row and the buttons the middle of the next, at every width, so a long label never runs past the bar", () => {
  assert.ok(!focus.includes("@container akask (min-width:700px)"), "no width puts the buttons back beside the comment");
  assert.ok(topDecls(focus, ".bd .akb-row").some((x) => declList(x).includes("grid-template-columns:minmax(0,1fr)")));
  const acts = topDecls(focus, ".bd .akb-acts").map(declList).flat();
  for (const decl of ["flex-wrap:wrap", "justify-content:center", "min-width:0", "max-width:100%"]) assert.ok(acts.includes(decl), decl);
  // The notice's foot and a pinned file's answers, the same.
  const view = strip(read("asks/ask-view.css"));
  for (const sel of [".akn-actions", ".akp-answers"]) assert.ok(has(view, sel, "justify-content:center"), sel);
});

// Every at-rule block whose prelude is `prelude`, in source order.
const atBlocks = (css, prelude) => {
  const out = [];
  for (let from = 0; ; ) {
    const at = css.indexOf(prelude, from);
    if (at < 0) return out;
    const b = atBlock(css.slice(at), prelude);
    out.push({ at: at + b.at, end: at + b.end, body: b.body });
    from = at + b.end;
  }
};

test("N1: under 640px of pane, a row takes three lines and the answer the whole second, wrapped and never cut", () => {
  const row = ".bd .app ul.al.akrl>li.akr>.ar.akr";
  // Under 640px (639.98px and under), not 440px: an iPad's portrait pane (~477px) on two lines cut the answer to a
  // fragment ("Se…", "Words not w…", WebKit QA #15094), so it takes three there too.
  assert.ok(!focus.includes("um-needs (max-width:440px)") && !focus.includes("um-needs (max-width:560px)"), "one narrow bound, not 440 or 560");
  const narrow = atBlock(focus, "@container um-needs (max-width:639.98px)");
  assert.ok(narrow, "the 639.98px block");
  const r = rules(narrow.body);
  const rd = declList(r.find(([s]) => s === row)?.[1] ?? "");
  // Who asked on its own content's width (cut first), the time after it, 12px apart: paired on the third line, never
  // the time stranded at the row's far end. The title spans the rest of the first line, the answer all of the second.
  for (const decl of ["grid-template-columns:20px minmax(0,max-content) auto minmax(0,1fr)", 'grid-template-areas:"pi t t t" ". an an an" ". who at ."', "align-items:start", "padding-block:8px"])
    assert.ok(rd.includes(decl), `${row}: ${decl}`);
  // What waits on an ask stands beside its title, in the title's own line (`.akr-wt`): no row keeps a track for it.
  assert.ok(!r.some(([s]) => s === `${row}.wt`), `${row}.wt: no track of its own`);
  assert.ok(declList(r.find(([s]) => s === ".bd .akr>.ar>.akr-at")?.[1] ?? "").includes("justify-self:start"), "the time beside who asked");
  // The title wraps to two lines at most; the answer's pill pads as the phone's chip does.
  const l1 = declList(r.find(([s]) => s === ".bd .akr>.ar>.l1")?.[1] ?? "");
  for (const decl of ["display:-webkit-box", "-webkit-box-orient:vertical", "-webkit-line-clamp:2", "white-space:normal", "overflow-wrap:anywhere"]) assert.ok(l1.includes(decl), `.l1: ${decl}`);
  // While swiped, a title holds to one line, so the row's held height never jumps.
  const swl1 = declList(r.find(([s]) => s === ".bd .app ul.al.akrl>li.akr[data-sw]>.ar.akr>.l1")?.[1] ?? "");
  for (const decl of ["display:block", "-webkit-line-clamp:none", "white-space:nowrap", "text-overflow:ellipsis"]) assert.ok(swl1.includes(decl), `swiped .l1: ${decl}`);
  // Notices pair who and the time the same way, in a narrow block after their own base rule (which it must follow to win).
  const narrows = atBlocks(focus, "@container um-needs (max-width:639.98px)");
  assert.equal(narrows.length, 2, "the rows' narrow block and the notices'");
  const face = ".bd .app ul.al.akrl>li.akno>.ar.akno-face";
  const fd = declList(rules(narrows[1].body).find(([s]) => s === face)?.[1] ?? "");
  for (const decl of ["grid-template-columns:20px minmax(0,max-content) auto minmax(0,1fr)", 'grid-template-areas:"pi body body body" ". who at ."']) assert.ok(fd.includes(decl), `${face}: ${decl}`);
  const faceBase = focus.indexOf(face + "{");
  assert.ok(faceBase >= 0 && faceBase < narrows[1].at, "after the notices' base rule");
  assert.ok(!/\.akr>\.ar>\.bn|\.ar\.akr\.wt/.test(focus), "no rule left for what waits at the row's end");
  // The answer wraps on its line, its pill and the grey why read whole.
  const of = (sel) => declList(r.find(([s]) => s === sel)?.[1] ?? "");
  for (const [sel, decls] of [
    [".bd .akr .akr-an", ["flex-wrap:wrap", "overflow:visible"]],
    [".bd .akr .akr-a1", ["flex-wrap:wrap"]],
    [".bd .akr .akr-a1>.rt", ["height:auto", "padding:2px 10px", "white-space:normal", "overflow:visible", "overflow-wrap:anywhere", "text-overflow:clip"]],
    [".bd .akr .akr-no", ["white-space:normal", "overflow:visible", "overflow-wrap:anywhere", "text-overflow:clip"]],
  ])
    for (const d of decls) assert.ok(of(sel).includes(d), `${sel}: ${d}`);
  // It stands right after the rows' 900px block (the first of the two; the notices' comes later), and before every
  // phone row rule.
  const wide = atBlock(focus, "@container um-needs (min-width:900px)");
  assert.ok(wide && wide.end <= narrow.at, "after the 900px block");
  assert.ok(!focus.slice(wide.end, narrow.at).includes("{"), "immediately after it");
  const phones = [".bd .phn .app ul.al.akrl>li.akr>.ar.akr", ".bd .app.phn ul.al.akrl>li.akr>.ar.akr"];
  for (const p of phones) {
    const at = focus.indexOf(p + ",") >= 0 ? focus.indexOf(p + ",") : focus.indexOf(p + "{");
    assert.ok(at > narrow.end, `${p} comes after the narrow block`);
    // A phone's pane is always under 640px, so the narrow block applies there too: the phone's rows outweigh it and
    // set their own tracks, 24px mark and padding, whatever the order.
    assert.ok(cmp(spec(p), spec(row)) > 0, `${p} outweighs ${row}`);
    assert.ok(has(focus, p, "padding:8px 0 8px 8px") && declsOf(focus, p).some((d) => d.includes("grid-template-columns:24px minmax(0,1fr) auto")), `${p} keeps its own`);
  }
  // The narrow row sets its tracks, its alignment and its block padding only, never a mark size: the phone's heavier row
  // sets its own tracks, 24px mark and padding over it (above).
  assert.deepEqual(rd.map((d) => d.split(":")[0]).sort(), ["align-items", "grid-template-areas", "grid-template-columns", "padding-block"], `${row}: what the narrow row sets`);
  assert.ok(!/width:24px/.test(narrow.body), "no mark size");
  // The phone's title clamp and wrapped answer pill stand.
  assert.ok(has(focus, ".bd .phn .akr>.ar>.l1", "-webkit-line-clamp:2"));
  assert.ok(has(focus, ".bd .phn .akr .akr-a1>.rt", "white-space:normal"));
});

test("N2: the 640 to 899px row keeps its tracks and stands from its top; the 900px row is as it was", () => {
  const row = ".bd .app ul.al.akrl>li.akr>.ar.akr";
  const base = topDecls(focus, row).flatMap(declList);
  assert.ok(base.includes("grid-template-columns:20px minmax(0,1fr) minmax(0,min(240px,38%)) auto"), "two lines, who capped");
  assert.ok(base.includes('grid-template-areas:"pi t t bn" ". an who at"'));
  const wide = atBlock(focus, "@container um-needs (min-width:900px)");
  const wd = declList(rules(wide.body).find(([s]) => s === row)?.[1] ?? "");
  assert.ok(wd.includes("grid-template-columns:20px minmax(240px,1fr) 72px minmax(0,200px) minmax(0,240px) 76px"), "one line from 900px");
  assert.ok(wd.includes('grid-template-areas:"pi t bn an who at"'));
  // Under 900px a row stands from its top: its mark, its first title line, Snooze and the tick share one middle, 22px
  // down (the row button's 4px margin, its 8px padding, half the 20px line), at any --u-tap (32 or 44).
  const li = ".bd .app ul.al.akrl>li.akr";
  assert.ok(topDecls(focus, li).flatMap(declList).includes("align-items:start"), `${li}: from its top`);
  for (const decl of ["align-items:start", "margin-block:4px", "padding:8px 8px", "row-gap:4px"]) assert.ok(base.includes(decl), `${row}: ${decl}`);
  const acts = [".bd .app ul.al.akrl>li.akr:not(.akd-st,[data-sw])>.ra", ".bd .app ul.al.akrl>li.akr>:is(.apr,.akd-more)"];
  for (const a of acts) {
    const d = topDecls(focus, a).flatMap(declList);
    for (const decl of ["align-self:start", "margin-top:calc(22px - var(--u-tap) / 2)"]) assert.ok(d.includes(decl), `${a}: ${decl}`);
  }
  // Under a finger the tick and More draw a 44 box even where --u-tap is a mouse's 32 (no hover, a fine pointer), so
  // their middle comes from that box: flush with the row's top, still on the line.
  const finger = atBlocks(focus, "@media (any-hover:none),(pointer:coarse)").find((b) => rules(b.body).some(([s]) => s === acts[1] && /margin-top/.test(rules(b.body).find(([x]) => x === acts[1])[1])));
  assert.ok(finger && declList(rules(finger.body).find(([s]) => s === acts[1])[1]).includes("margin-top:calc(22px - max(var(--u-tap),44px) / 2)"), "a finger's 44 tick on the line");
  // A hairline parts two ask rows (never a notice, which draws its own) under 900px only.
  const rule = ".bd .app ul.al.akrl>li.akr:not(.akno)+li.akr:not(.akno)::before";
  const hd = topDecls(focus, rule).flatMap(declList);
  for (const decl of ['content:""', "position:absolute", "inset:0 8px auto", "border-top:1px solid var(--u-rule)", "pointer-events:none"]) assert.ok(hd.includes(decl), `${rule}: ${decl}`);
  // From 900px every one of those is put back: one line on the row's middle, unruled, as it was.
  const of = (sel) => declList(rules(wide.body).find(([s]) => s === sel)?.[1] ?? "");
  assert.ok(of(li).includes("align-items:center"), `900: ${li}`);
  for (const decl of ["align-items:center", "row-gap:2px", "margin-block:0", "padding-block:4px", "min-height:var(--u-row)"]) assert.ok(wd.includes(decl), `900: ${row}: ${decl}`);
  const wa = rules(wide.body).find(([s]) => splitList(s).includes(acts[0]) && splitList(s).includes(acts[1]));
  assert.ok(wa && declList(wa[1]).includes("align-self:center") && declList(wa[1]).includes("margin-top:0"), "900: Snooze and the tick on the row's middle");
  assert.ok(of(rule).includes("display:none"), "900: no hairline");
  // An answer's pill (and a notice's file) on the ground is the ground's control, lifted a step off the row's fill on a
  // picked, swept or hovered row (the project's letter tile with it).
  assert.ok(has(focus, ".bd .akr .akr-a1>.rt", "background:var(--u-control-g)"), "the pill at rest");
  // Never --u-control, in Paper the page's own colour, which looked like a hole in the row.
  // The hover lift follows the row button's own hover (its step fill), never the row's: a pointer on Snooze, the tick,
  // More or Dismiss paints no fill, so a lifted Paper pill would sink into the ground there.
  const LIT = "color-mix(in srgb,var(--u-text) 6%,var(--u-control-g))";
  for (const s of [".bd .akr:is(.cur,.swept)>.ar :is(.rt,.pic.ltr)", ".bd .akr>.ar:hover .rt"]) assert.ok(has(focus, s, `background:${LIT}`), s);
  assert.ok(has(focus, ".bd .akno-w>.akno-att", "background:var(--u-control-g)"), "the file at rest");
  assert.ok(has(focus, ".bd .akno>.ar:hover .akno-att", `background:${LIT}`), "the file lifts on the row button's hover");
  for (const s of [".bd .akr:hover>.ar .rt", ".bd .akno:hover>.ar .akno-att", ".bd .akno.cur>.ar .akno-att"]) assert.equal(declsOf(focus, s).length, 0, `${s}: no lift on the row's hover (or a notice's .cur, which it never gets)`);
  // An ask's who and time stand on the answer pill's middle (640 to 899px); a notice's keep the top of its words.
  assert.ok(topDecls(focus, ".bd .akr>.ar.akr>:is(.l2,.akr-at)").flatMap(declList).includes("align-self:center"), "who and the time on the answer's middle");
  assert.ok(!topDecls(focus, ".bd .akr>.ar>.l2").flatMap(declList).some((d) => d.startsWith("align-self")), "not a notice's");
  // A Settled row's tray floats on its first line under 900px, on the row's middle from 900px.
  const tray = ".bd .app ul.al.akrl>li.akr.akd-st.swr:not([data-sw])>.ra";
  assert.ok(topDecls(focus, tray).flatMap(declList).includes("top:22px"), `${tray}: on the first line`);
  assert.ok(of(tray).includes("top:50%"), `900: ${tray}: on the row's middle`);
  assert.ok(!/\.rt\{[^}]*background:var\(--u-panel\)|akno-att\{[^}]*background:var\(--u-panel\)/.test(focus), "no pill on the panel's fill");
  // The container ranges never overlap: every um-needs max-width stands under every min-width.
  const bounds = (kind) => [...focus.matchAll(new RegExp(`@container um-needs \\(${kind}-width:([\\d.]+)px\\)`, "g"))].map((m) => Number(m[1]));
  const maxes = bounds("max");
  const mins = bounds("min");
  assert.deepEqual([...new Set(maxes)], [639.98], "one narrow bound, 639.98px (under 640)");
  assert.deepEqual([...new Set(mins)], [900], "one wide bound, 900px");
  assert.ok(Math.max(...maxes) < Math.min(...mins), `${Math.max(...maxes)} < ${Math.min(...mins)}`);
  // On the desktop the title and the answer pill stay one line.
  assert.ok(has(focus, ".bd .akr>.ar>.l1", "white-space:nowrap"));
  assert.ok(has(focus, ".bd .akr .akr-a1>.rt", "white-space:nowrap"));
});

test("A4 guardrails: the answer bar and the rows use unified tokens only, and no row moves", () => {
  // Custom properties this sheet may read that are not the app's `--u-*`: its own measures (--lab, --mw), the board's
  // own step fill (--step: the selected row and a question's heading read 9c's; only inside the bar is it set, from
  // --u-panel), the phone's inline pad (--phx) and the ask's own gap (--_akv-gap, set once in ask-view.css), which the
  // phone's foot spacer gives back; and the two edges of the read-back's fade (--rail-s, --rail-e, sidebar-ux.css's
  // `rail-fade`, driven by the line's own scroll). Nothing else, legacy or new.
  const own = new Set(["var(--mw)", "var(--step)", "var(--phx,16px)", "var(--_akv-gap)", "var(--akv-tab-mb,0px)", "var(--rail-s)", "var(--rail-e)"]);
  for (const v of focus.match(/var\(--[^)]*\)/g) ?? []) assert.ok(v.startsWith("var(--u-") || own.has(v), v);
  // The rules this wave touched: unified tokens only.
  const touched = rules(focus).filter(([s]) => /\.akb-acts|\.akb-row|li\.akr>\.ar\.akr|\.akr>\.ar>\.bn/.test(s));
  assert.ok(touched.length >= 8, `${touched.length} touched rules`);
  for (const [s, d] of touched) {
    for (const v of d.match(/var\(--[\w-]+/g) ?? []) assert.ok(v.startsWith("var(--u-"), `${s}: ${v}`);
    assert.ok(!/transition|animation/.test(d), `${s}: never animated`);
  }
  for (const [s, d] of rules(focus)) if (/li\.akr/.test(s)) assert.ok(!/transition/.test(d), `${s}: no transition`);
  for (const sel of [".akb-acts", ".akb-row", ".akb-next", ".akb-rb", ".akr-an", ".akr-a1", ".akr-at", "um-needs", "akask"]) assert.ok(focus.includes(sel), sel);
});

test("comments: the rows' and headings' notes say what holds at any width", () => {
  const raw = read("design/asks-focus.css");
  assert.ok(/min\(240px,38%\)/.test(raw.slice(0, raw.indexOf(".bd .akn .akn-l{"))), "the rows' note names who's cap");
  const head = raw.slice(0, raw.indexOf(".bd .akn .akn-l{"));
  assert.ok(/640px/.test(head) && /639\.98px/.test(head) && !/440px|560px/.test(head), "and the narrow pane's three lines, under 640px (639.98px)");
  assert.ok(!raw.includes("16 to 1136px"), "no one viewport's numbers");
  assert.ok(!/board9c\.css:\d+/.test(raw), "no generated line numbers");
  assert.ok(raw.includes(".fw>.ic{justify-self:start}") && raw.includes("owner note 64"));
});

test("the comment is one borderless box: its words, Attach and the mic on one centre line, a finger's 44px each", () => {
  const note = strip(read("design/asks-note-attach.css"));
  const inBlock = (block, sel, decl) => rules(block.body).some(([s, d]) => s === sel && declList(d).includes(decl));
  // One line of field is 44px at least; no outline of its own, its box a tone.
  assert.ok(has(focus, ".bd .akf>textarea", "min-height:44px") && has(focus, ".bd .akf>textarea", "border:0") && has(focus, ".bd .akf>textarea", "background:transparent"));
  // The box and its tones are said once, in ask-view.css: the words, Attach and the mic inside it.
  const view = strip(read("asks/ask-view.css"));
  assert.ok(has(view, ".bd .akv .akf-r", "background:var(--u-control-g)") && has(view, ".bd .akv .akf-r", "border-radius:var(--u-r-window)"), "the box holds the words, Attach and the mic");
  assert.ok(!declsOf(note, ".bd .akf-r").some((d) => /background/.test(d)), "no second tone for it");
  // A mouse: Attach and the mic (32px) rise 6px to the field's centre line.
  assert.ok(has(note, ".bd .akf-r>:is(.akna-clip,.vb)", "margin-block-end:6px"), "Attach and the mic, 6px up together");
  assert.ok(!declsOf(note, ".bd .akf-r>.akna-clip").length, "never Attach alone");
  assert.ok(!/\.akb-row:has\(>\.akf-w\)>\.akb-acts/.test(focus), "the buttons stand under the field, never lifted to it");
  // A finger: every control 44px (the mic too), so nothing is lifted.
  const coarse = "@media (any-hover:none),(pointer:coarse)";
  const noteCoarse = atBlock(note, coarse);
  assert.ok(noteCoarse, "asks-note-attach.css: the any-hover:none / coarse block");
  for (const decl of ["width:44px", "height:44px", "min-width:44px", "min-height:44px"]) {
    assert.ok(inBlock(noteCoarse, ".bd :is(.akf-r,.anote)>.vb>.ib", decl), `a finger's mic: ${decl}`);
    assert.ok(has(note, ".bd .phn :is(.akf-r,.anote)>.vb>.ib", decl), `the phone's mic: ${decl}`);
  }
  assert.ok(inBlock(noteCoarse, ".bd :is(.akna-clip,.akna-o)", "min-height:44px"), "a finger's Attach");
  assert.ok(inBlock(noteCoarse, ".bd .akf-r>:is(.akna-clip,.vb)", "margin-block-end:0"), "a finger's Attach and mic, not lifted");
  assert.ok(has(note, ".bd .phn .akf-r>:is(.akna-clip,.vb)", "margin-block-end:0"), "the phone's, not lifted");
  const focusCoarse = atBlock(focus.slice(focus.lastIndexOf(coarse)), coarse);
  assert.ok(inBlock(focusCoarse, ".bd .akb-acts>:is(.btn,.lk)", "min-height:44px"), "the bar's 44px buttons");
  assert.ok(inBlock(focusCoarse, ".bd .akv-nav>:is(.akv-bk.akv-bk,.akv-x),.bd .akv-acts>:is(.btn,.ib)", "min-height:44px"), "Back, Close and the title's actions");
  // The mic's 44px outweighs 9c's 32px icon button and the phone's own.
  outweighs(".bd :is(.akf-r,.anote)>.vb>.ib", ".ib", board, "9c");
  outweighs(".bd :is(.akf-r,.anote)>.vb>.ib", ".phn .ib", board, "9c");
});
