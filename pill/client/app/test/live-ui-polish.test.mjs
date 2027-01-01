// Live UI polish, held against coming back (waves/active #12932):
//
// 1. Routines' pane is a plain pane: `.main` never carries a class the boards style bare (board9c's `.rt` pill drew the
//    whole screen as one giant rounded pill, clipped).
// 2. Settings, Updates, What's new: Changes has no rule under its head, room below it and 8px between its cards
//    (the page itself is checked in whats-new.test.mjs).
// 3. The sidebar's two halves: Discussions' + stays flush right (the grip takes no room until hover or focus), and a
//    head's drag lifts only past 4px, follows the pointer, shows where it lands, puts it there on release and back on
//    Escape; the keys still move it.
// 4. An info tip opened by a mouse resting on it never moves focus into it (no ring round Outcomes' Learn more).
// 5. The composer draws no ring round its box while its field has the focus; its own buttons keep theirs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { appSheets } from "./app-sheets.mjs";
import { openApp } from "./browser.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { atRuleHolding } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const files = (dir, ext) => readdirSync(dir).flatMap((n) => { const p = join(dir, n); return statSync(p).isDirectory() ? files(p, ext) : p.endsWith(ext) ? [p] : []; });
const noComments = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
/** A selector list split at its top-level commas (not those inside `:is(a,b)`, `:where(…)`, `:has(…)`). */
const splitList = (list) => {
  const out = [];
  let depth = 0, at = 0;
  for (let i = 0; i < list.length; i++) {
    const c = list[i];
    if (c === "(") depth++;
    else if (c === ")") depth--;
    else if (c === "," && depth === 0) (out.push(list.slice(at, i).trim()), (at = i + 1));
  }
  out.push(list.slice(at).trim());
  return out.filter(Boolean);
};
/** Every rule of a sheet: its selectors one by one and its declarations (at-rule preludes left out). */
const rules = (css) => [...noComments(css).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ sels: splitList(m[1].trim()), body: m[2] })).filter((r) => !r.sels[0]?.startsWith("@"));
const selectors = (css) => [...noComments(css).matchAll(/([^{}]+)\{/g)].map((m) => m[1].trim()).filter((s) => !s.startsWith("@")).flatMap(splitList);
/** A sheet without its comments, and with the braces, parentheses, commas and semicolons inside a string (or after a `\`)
 *  written `_`, so those left are all structure. A comment's quote opens no string; a string's `/*` opens no comment. */
const structure = (css) =>
  css.replace(/\/\*[\s\S]*?\*\/|\\[\s\S]|(["'])(?:\\[\s\S]|(?!\1)[^\\\n])*\1/g, (t) => (t.startsWith("/*") ? "" : t.replace(/[{}(),;]/g, "_")));
/** The selectors of the rules that style what they match: one whose declarations are all custom properties (`--*`) draws
 *  nothing itself, so it is left out. A rule with another nested in it always counts (its own declarations may follow). */
const styled = (css) =>
  [...structure(css).matchAll(/([^{}]+)\{(?=([^{}]*)(\}?))/g)]
    .filter(([, , body, end]) => {
      const decls = body.split(";").map((d) => d.trim()).filter(Boolean);
      return !(end && decls.length > 0 && decls.every((d) => d.startsWith("--")));
    })
    .map((m) => m[1].trim())
    .filter((s) => !s.startsWith("@"))
    .flatMap(splitList);
/** Every sheet of the app's source: those main.tsx imports and those a screen imports itself. */
const SHEETS = files(SRC, ".css").map((f) => [f.slice(SRC.length + 1), readFileSync(f, "utf8")]);

// ------------------------------------------------------------------ 1. Routines

test("1: Routines' pane is `main rt-host`, never the boards' `.rt` pill", () => {
  const runs = source("runs/Runs.tsx");
  assert.match(runs, /<div class="main rt-host">/);
  assert.doesNotMatch(runs, /class="main rt"/);
  assert.ok(selectors(source("design/board9c.css")).includes(".rt"), "the pill this guards against is still bare in board9c");
});

test("1: no `.main` screen carries a class any of the app's sheets styles bare", () => {
  const hosts = new Set();
  for (const f of files(SRC, ".tsx")) {
    const t = readFileSync(f, "utf8");
    for (const m of t.matchAll(/class="main ([^"]+)"/g)) for (const c of m[1].split(/\s+/)) hosts.add(c);
    for (const m of t.matchAll(/class=\{\{\s*main: true,([^}]*)\}\}/g)) for (const k of m[1].matchAll(/(?:"([\w-]+)"|([\w-]+))\s*:/g)) hosts.add(k[1] ?? k[2]);
  }
  assert.ok(hosts.has("rt-host") && hosts.has("uu-host"), J([...hosts]));
  // Styled bare on purpose, each checked: a screen's own host (`.fx` Files, `.asx` the Assistant, `.s10m` the board, the
  // kit's `.u-kit`, `.dlv-page` a deliverable's pane, its grid shared with Files' full page), or a repeat of `.main`'s own
  // grid and gap (`.dk` dictation's settings box, `.akv` the assistant's ask rows). A bare rule that only sets custom
  // properties (`.wk`, `.s10e`, `.s10h`) needs no name here: `styled` leaves it out, and catches a box style added to it.
  const meant = new Set(["dk", "akv", "fx", "asx", "s10m", "u-kit", "dlv-page"]);
  const bare = [];
  for (const [sheet, css] of SHEETS) {
    const sels = new Set(styled(css));
    for (const c of hosts) if (!meant.has(c) && sels.has(`.${c}`)) bare.push(`${sheet}: .${c}`);
  }
  assert.ok(SHEETS.length > 50, `every sheet read: ${SHEETS.length}`);
  assert.deepEqual(bare, [], "a .main screen's class styled bare by a sheet");
});

test("1: a bare rule is let by only when every declaration in it is a custom property", () => {
  const bare = (css) => styled(css).includes(".x");
  for (const css of [
    ".x{--a:1px}",
    ".x{--a:var(--b);--c:color-mix(in srgb,var(--d) 6%,transparent);}",
    ".x{\n  /* border:1px solid; */\n  --a: 1px;\n  --b: 2px; /* background:red */\n}",
    "@media (pointer:coarse){.x{--a:44px}}",
    ".x .y{border:0}",
    '.x{--a:"}";--b:1px}',
    ".x{--a:'{;}';--b:\"\\\"}\"}",
    '.x{--a:"/*";--b:"*/"}',
    ".x{/* it's */--a:1px}.y{--b:'}'}",
    '.y[data-a="},.x,"]{border:0}',
  ]) assert.equal(bare(css), false, css);
  for (const css of [
    ".x{border-radius:8px}",
    ".x{--a:1px;border:1px solid var(--a)}",
    ".x{background:var(--a);--a:red}",
    ".x{\n  --a: 1px; /* its own */\n  /* and */ border-radius: var(--a);\n}",
    ".y,.x{--a:1px;background:red}",
    "@media (pointer:coarse){.x{--a:44px;border:0}}",
    ".x{--a:1px}.x{border:0}",
    ".x{--a:1px;&:hover{--a:2px}border:0}",
    ".x{-webkit-appearance:none}",
    '.x{--a:"}";border:0}',
    ".x{--a:'}';border:0}",
    '.x{--a:"\\"}";border:0}',
    ".x{--a:'\\'}';border:0}",
    ".x{--a:\"'}\";border:0}",
    '.x{--a:"/*";border:0;--b:"*/"}',
    ".x{/* it's */--a:'}';border:0}",
    ".x{--a:\\};border:0}",
    '.y[data-a="}"],.x{border:0}',
  ]) assert.equal(bare(css), true, css);
});

// ------------------------------------------------------------------ 2. What's new, Changes

test("2: Changes is marked apart; its head has no rule, its parts are rows, never boxes", () => {
  const up = source("settings/Updates.tsx");
  assert.match(up, /name="Changes"\s+class="upw upw-changes"/);
  const css = source("design/places2.css");
  assert.match(css, /\.us-sec\.upw-changes>\.us-sec-h\{border-bottom:0;padding-bottom:0\}/);
  assert.match(css, /html:not\(\[data-u-at="phone"\]\) \.us-sec\.upw-changes>\.us-sec-h\{min-height:32px\}/, "level with its 32px Expand all on the desktop");
  // The phone draws no rule either: each part is a soft panel there, as every list is (settings-surfaces.css).
  assert.doesNotMatch(noComments(css), /\.pfn-g\{[^}]*border-top/, "a part ruled off");
  assert.match(source("design/settings-surfaces.css"), /html\[data-u-at="phone"\] \.us-page \.pfn-g \{\s*padding: 0;\s*border: 0;/);
  assert.doesNotMatch(css, /\.upw-changes>\.us-row\.us-add/, "Expand all keeps the phone's own look");
  for (const [, body] of noComments(css).matchAll(/\.pfn-g\{([^}]*)\}/g)) assert.doesNotMatch(body, /(?:^|;)(?:border:|background|box-shadow)/, `a folded part drawn as a box: ${body}`);
  assert.match(css, /\.upw-cs\{display:grid;gap:8px;margin:10px 0 0;padding:0;list-style:none\}/);
  assert.doesNotMatch(noComments(css), /\.upw-c\{[^}]*border-bottom/);
});

// ------------------------------------------------------------------ 3. The halves

const sb = source("shell/Sidebar.tsx");
const reorder = source("shell/sidebar-reorder.css");

test("3: the grip comes before a head's tools, so Discussions' + ends the row", () => {
  const head = sb.slice(sb.indexOf("function HalfHead("), sb.indexOf("const OPEN_HALF"));
  const e = head.slice(head.indexOf('<span class="hh-e">'));
  assert.ok(e.indexOf('class="hgr"') > 0 && e.indexOf('class="hgr"') < e.indexOf("{props.tools}"), "grip, then tools");
  assert.match(reorder, /\.hgr\{[^}]*width:0;[^}]*opacity:0;pointer-events:none/, "no room at rest on the desktop");
  assert.match(reorder, /\.cl-h\.hh:hover \.hgr,\.cl-h\.hh:focus-within \.hgr,\.cl-h\.hh\.lift \.hgr\{width:24px;opacity:1;pointer-events:auto\}/);
  assert.match(reorder, /\.bd \.app\.r27\.phn \.hgr\{width:44px;height:44px;opacity:1;pointer-events:auto\}/);
  assert.match(reorder, /@media \(pointer:coarse\)\{\.hgr,\.cl-h\.hh \.hgr,\.cl-h\.hh:is\(:hover,:focus-within,\.lift\) \.hgr\{width:44px;height:44px;opacity:1;pointer-events:auto\}\}/, "a finger's grip outweighs the desktop's reveal: never 24px");
});

test("3: a drag starts past 4px, follows the pointer's travel from the lift, swaps at halfway either way, and Escape puts it back", () => {
  assert.match(sb, /const DRAG_START_PX = 4;/);
  const down = sb.slice(sb.indexOf("onGripDown: (e) =>"), sb.indexOf("const halfCtl ="));
  assert.match(down, /Math\.abs\(ev\.clientY - startY\) < DRAG_START_PX\) return;/, "no lift before the threshold");
  assert.ok(down.indexOf("setLifted(h)") > down.indexOf("DRAG_START_PX"), "lifted only once past it");
  assert.match(down, /setPointerCapture\(id\)/);
  // Folded, then measured: the places as they are while it moves; the pointer's travel from the lift drives it.
  assert.ok(down.indexOf("flush();") > down.indexOf("setLifted(h)") && down.indexOf("measure();") > down.indexOf("flush();"));
  assert.match(down, /travel = at\.sib\.getBoundingClientRect\(\)\.top - at\.head\.getBoundingClientRect\(\)\.top;/);
  assert.match(down, /const raw = ev\.clientY - liftY;/);
  assert.match(down, /const crossed = Math\.abs\(dy\) > Math\.abs\(travel\) \/ 2;/);
  assert.match(down, /setSibDy\(crossed \? -travel : 0\)/, "the other head slides into the place left");
  assert.match(down, /side: travel > 0 \? \(crossed \? "after" : "before"\) : crossed \? "before" : "after"/, "up and down alike");
  assert.match(down, /if \(!order\) return; \/\/ a press that never became a drag/);
  assert.match(down, /if \(ev\.key !== "Escape" \|\| !order\) return;/, "Escape before a lift is left alone");
  assert.match(down, /setPutting\(true\)/, "both heads put at once on a new order");
  assert.doesNotMatch(down, /setPreview\(moveHalf\(/, "no teleport while dragging");
  const col = sb.slice(sb.indexOf("export function Column("));
  assert.match(col, /onCleanup\(\(\) => activeEnd\?\.\(false\)\);/, "a drag ends with the column");
  assert.match(reorder, /\.cl-h\.hh\.lift\{z-index:4;transform:translateY\(var\(--hh-dy,0px\)\);[^}]*background:var\(--panel\);[^}]*cursor:grabbing/);
  assert.match(reorder, /\.cl-h\.hh\.hh-sh\{transform:translateY\(var\(--hh-sib-dy,0px\)\)\}/);
  assert.match(reorder, /\.cl-h\.hh\.dpb::before,\.cl-h\.hh\.dpa::after\{content:"";position:absolute;z-index:5;[^}]*height:2px;[^}]*background:var\(--text\)/, "the line over the lifted head");
  assert.match(reorder, /prefers-reduced-motion:reduce\)\{[^}]*\.cl-h\.hh,\.cl-h\.hh\.lift\{transition:none\}/);
});

// ------------------------------------------------------------------ 4. Help's focus

test("4: Help passes initialFocus none for a hover's open, auto otherwise", () => {
  const tip = source("settings/Tip.tsx");
  const help = tip.slice(tip.indexOf("export function Help("));
  assert.ok(help.startsWith("export function Help("), "Help is in settings/Tip.tsx");
  assert.match(help, /initialFocus=\{hovered\(\) \? "none" : "auto"\}/);
  assert.match(help, /setHovered\(true\);\s*setOpen\(true\);/, "hovered is said before it opens");
  assert.match(help, /onOpenChange=\{\(o: boolean\) => \(setHovered\(false\), stay\(\), setOpen\(o\)\)\}/, "a click or a key opens it as a popover");
});

// ------------------------------------------------------------------ 5. The composer's box

test("5: no ring round any composer's box (thread, ask note, task note) in any sheet but those the override outweighs", () => {
  const BOX = /(^|[\s>+~(])(form)?\.(comp|cmp)(?![\w-])[^\s>+~]*(:focus-within|:has\([^]*focus)/;
  // The box rings left in the boards' sheets, each outweighed by the override in mobile-composer-fixes.css (loaded
  // after them): any other is a new ring. And the one meant: High Contrast's, where a message box has a field's edge.
  const contrast = ':is(.comp,.iac-field):is(.comp,.iac-field):is(.comp,.iac-field):has(:is(textarea,input:not([type="file"]),.rte):focus-visible)';
  const known = new Set([
    `design/no-focus-outline.css: ${contrast}`,
    "design/app.css: .ask .nt .comp:has(:is(input,textarea):focus-visible)",
    // Held to a screen's root as tools/boards.py writes it: under the root, or the root itself.
    ...[["ask.css", ".th .ask", ".comp:has(textarea:focus-visible)"], ["screens.css", ".s10h", ".comp:focus-within"], ["screens.css", ".s10e", ".comp:has(textarea:focus-visible)"], ["screens.css", ".s10e", ".cmp:has(textarea:focus-visible)"]]
      .flatMap(([sheet, root, box]) => [`design/${sheet}: :where(${root}) ${box}`, `design/${sheet}: ${box}:where(${root})`]),
  ]);
  const rings = [];
  for (const [sheet, css] of SHEETS) {
    for (const r of rules(css)) {
      if (!/outline:\s*[1-9]/.test(r.body)) continue;
      for (const sel of r.sels) if (BOX.test(sel)) rings.push(`${sheet}: ${sel}`);
    }
  }
  assert.ok(rings.length > 0 && rings.every((r) => r.includes(".comp") || r.includes(".cmp")), `the scan finds the boards' rings: ${J(rings)}`);
  assert.deepEqual(rings.filter((r) => !known.has(r)), [], "a new ring round a composer's box");
  // High Contrast's is drawn there alone: one rule, in the system's own colour, inside its forced-colors block.
  assert.equal(rings.filter((r) => r.endsWith(`: ${contrast}`)).length, 1, "one High Contrast ring");
  atRuleHolding(noComments(source("design/no-focus-outline.css")), "@media (forced-colors: active)", `${contrast}{outline:2px solid Highlight !important;outline-offset:-2px !important}`);
  const fix = source("design/mobile-composer-fixes.css");
  assert.match(fix, /\.bd form\.comp:focus-within,\.bd \.cmp:focus-within,\.bd \.comp:is\(:focus-within,:has\(:is\(input,textarea,\.rte\):focus-visible\)\),\.bd \.ask \.nt \.comp:has\(:is\(input,textarea\):focus-visible\)\{outline:0\}/);
  const order = appSheets();
  for (const s of ["app.css", "ask.css", "screens.css", "board9c.css"]) assert.ok(order.includes(`design/${s}`) && order.indexOf(`design/${s}`) < order.indexOf("design/mobile-composer-fixes.css"), `the override stands after ${s}`);
  assert.doesNotMatch(noComments(source("design/board9c.css")), /\.comp:has\(textarea:focus-visible\)/, "board9c's duplicate ring gone");
  // No focus ring anywhere (no-focus-outline.css, loaded last): a chip's ring in inline-composer.css is outweighed too.
  assert.match(source("design/no-focus-outline.css"), /:focus-visible,[^{]*\{outline:none !important\}/, "no focus ring on the focused element");
  const main = source("main.tsx");
  assert.ok(main.lastIndexOf('import "./design/') === main.indexOf('import "./design/no-focus-outline.css"'), "no-focus-outline.css loads last");
});

// ------------------------------------------------------------------ in the page

test("in the page: Routines' pane square, Discussions' + flush right, a head's drag, Outcomes' tip on hover, no composer ring", async (t) => {
  const app = await openApp({ hover: true, width: 1440, height: 900, signal: t.signal });
  try {
    const project = app.world.projects[0];

    // 1. Routines.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs" } })`);
    await app.until(`!!document.querySelector('.main.rt-host')`, 15_000);
    const pane = await app.run(`(() => { const s = getComputedStyle(document.querySelector('.main.rt-host')); return { radius: s.borderTopLeftRadius, ws: s.whiteSpace, bg: s.backgroundColor }; })()`);
    assert.equal(pane.radius, "0px", J(pane));
    assert.notEqual(pane.ws, "nowrap", J(pane));
    assert.equal(await app.run(`!!document.querySelector('.main.rt')`), false);

    // 3. The halves.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const head = (h) => `document.querySelector('.col .hh[data-half="${h}"]')`;
    const grip = (h) => `${head(h)}.querySelector('.hgr')`;
    await app.until(`!!${grip("outcomes")} && !!${grip("discussions")}`, 15_000);
    const order = `[...document.querySelectorAll('.col .hh')].map((e) => e.dataset.half)`;
    const plus = `(() => { const h = ${head("discussions")}, a = h.querySelector('.add'), e = h.querySelector('.hh-e'); return { a: Math.round(a.getBoundingClientRect().right), e: Math.round(e.getBoundingClientRect().right), g: Math.round(h.querySelector('.hgr').getBoundingClientRect().width) }; })()`;
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1400, y: 880 });
    await sleep(250);
    const rest = await app.run(plus);
    assert.equal(rest.g, 0, `the grip takes no room at rest: ${J(rest)}`);
    assert.equal(rest.a, rest.e, `+ ends the row: ${J(rest)}`);
    const hb = await app.run(`(() => { const r = ${head("discussions")}.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: hb.x, y: hb.y });
    await sleep(250);
    const hovered = await app.run(plus);
    assert.equal(hovered.g, 24, `the grip opens to 24px on hover: ${J(hovered)}`);
    assert.equal(hovered.a, rest.a, `+ does not move on hover: ${J({ rest, hovered })}`);

    const before = await app.run(order);
    assert.equal(before.length, 2, J(before));
    const top = before[0], low = before[1];
    const at = async (h) => app.run(`(() => { const r = ${grip(h)}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    const press = async (h) => {
      const r = await app.run(`(() => { const r = ${head(h)}.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: r.x, y: r.y });
      await sleep(200);
      const g = await at(h);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: g.x, y: g.y });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: g.x, y: g.y, button: "left", buttons: 1, clickCount: 1 });
      return g;
    };
    const move = async (x, y) => (await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "left", buttons: 1 }), await sleep(40));
    const release = (x, y) => app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
    const dyOf = (h) => `parseFloat(${head(h)}.style.getPropertyValue('--hh-dy') || '0')`;
    /** Lifted and folded: the other head's place less this one's (both unshifted). */
    const travelOf = (h, o) => app.run(`${head(o)}.getBoundingClientRect().top - (${head(h)}.getBoundingClientRect().top - ${dyOf(h)})`);
    const state = (h, o) => app.run(`({ dy: ${dyOf(h)}, lift: ${head(h)}.classList.contains('lift'), dpb: ${head(o)}.classList.contains('dpb'), dpa: ${head(o)}.classList.contains('dpa'), sh: ${head(o)}.classList.contains('hh-sh'), sib: ${head(o)}.style.getPropertyValue('--hh-sib-dy') })`);

    // A press and a 2px wobble: nothing lifts.
    let g = await press(top);
    await move(g.x, g.y + 2);
    assert.equal(await app.run(`!!document.querySelector('.col .hh.lift')`), false, "no lift under 4px");
    await release(g.x, g.y + 2);
    assert.deepEqual(await app.run(order), before, "a click moves nothing");

    // Down: past 4px it lifts; it follows the pointer's travel from there; before halfway the line is above the other
    // head; past halfway the other head slides up into its place and the line is below it; let go, the new order.
    g = await press(top);
    const lift1 = g.y + 6;
    await move(g.x, lift1);
    await app.until(`${head(top)}.classList.contains('lift')`);
    const down = await travelOf(top, low);
    assert.ok(down > 0, `the lower head's place is below: ${down}`);
    await move(g.x, lift1 + 6);
    let st = await state(top, low);
    assert.ok(Math.abs(st.dy - 6) <= 1 && st.dpb && !st.dpa && !st.sh, `follows at once, the line above the other head: ${J(st)}`);
    await move(g.x, lift1 + down);
    st = await state(top, low);
    assert.ok(Math.abs(st.dy - down) <= 1 && st.dpa && !st.dpb && st.sh && Math.abs(parseFloat(st.sib) + down) <= 1, `past halfway: the line below, the other head in its place: ${J(st)}`);
    assert.deepEqual(await app.run(order), before, "no jump while dragging");
    await release(g.x, lift1 + down);
    await app.until(`${order}.join() === ${J([low, top].join())}`, 5_000);
    assert.equal(await app.run(`!!document.querySelector('.col .hh.lift, .col .hh.dpa, .col .hh.dpb, .col .hh.hh-sh')`), false, "the drag's marks gone");

    // Up, the lower head with the upper half's list open above it: it follows the pointer at once from the lift
    // (the fold leaves it no dead zone), the line below the other head until halfway, then above it; let go, back.
    await sleep(300);
    g = await press(top);
    const lift2 = g.y - 6;
    await move(g.x, lift2);
    await app.until(`${head(top)}.classList.contains('lift')`);
    const up = await travelOf(top, low);
    assert.ok(up < 0, `the upper head's place is above: ${up}`);
    await move(g.x, lift2 - 10);
    st = await state(top, low);
    assert.ok(Math.abs(st.dy + 10) <= 1 && st.dpa && !st.dpb, `follows at once after the fold, the line below the other head: ${J(st)}`);
    await move(g.x, lift2 + up);
    st = await state(top, low);
    assert.ok(Math.abs(st.dy - up) <= 1 && st.dpb && !st.dpa && st.sh, `past halfway up: the line above the other head, which slides down: ${J(st)}`);
    await release(g.x, lift2 + up);
    await app.until(`${order}.join() === ${J(before.join())}`, 5_000);

    // Escape puts a dragged head back (past halfway too), and nothing is saved.
    await sleep(300);
    g = await press(top);
    await move(g.x, g.y + 6);
    await app.until(`${head(top)}.classList.contains('lift')`);
    await move(g.x, g.y + 6 + (await travelOf(top, low)));
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.col .hh.lift, .col .hh.hh-sh')`);
    await release(g.x, g.y + 60);
    await sleep(100);
    assert.deepEqual(await app.run(order), before, "Escape keeps the order");

    // The keys still move it, and back.
    await app.run(`${grip(top)}.focus()`);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
    await app.until(`${order}.join() === ${J([low, top].join())}`, 5_000);
    await app.until(`document.activeElement === ${grip(top)}`, 2_000);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38 });
    await app.until(`${order}.join() === ${J(before.join())}`, 5_000);

    // 4. Outcomes' tip on hover: open, focus left where it was.
    const info = `document.querySelector(".col section[aria-label='Outcomes'] .cl-h .pri-i")`;
    await app.until(`!!${info}`);
    await app.run(`document.activeElement?.blur()`);
    // The halves are drawn open again after the moves above: read the button's place once they have settled, and
    // come onto it from outside so the pointer enters it.
    await app.run(`${info}.scrollIntoView({ block: 'center' })`);
    await sleep(400);
    const ib = await app.run(`(() => { const r = ${info}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1400, y: 880 });
    await sleep(100);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: ib.x, y: ib.y });
    const tipSeen = `(() => { const p = document.querySelector('.pri-pop'); return !!p && p.getBoundingClientRect().width > 0; })()`;
    await app.until(tipSeen, 5_000).catch(async (e) => {
      const why = await app.run(`(() => { const t = ${info}, hit = document.elementFromPoint(${ib.x}, ${ib.y}); return { at: ${J(ib)}, hit: hit && (hit.className?.baseVal ?? hit.className), onIt: !!hit && (hit === t || t.contains(hit)), expanded: t.getAttribute('aria-expanded'), open: t.hasAttribute('data-open'), pop: !!document.querySelector('.pri-pop'), hover: matchMedia('(any-hover: hover)').matches }; })()`);
      throw new Error(`${e.message}: ${J(why)}`);
    });
    await sleep(300);
    const focus = await app.run(`({ inPop: !!document.activeElement?.closest('.pri-pop'), learn: document.activeElement === document.querySelector('.pri-pop .lk'), ring: !!document.querySelector('.pri-pop :focus-visible') })`);
    assert.deepEqual(focus, { inPop: false, learn: false, ring: false }, "a hover never focuses Learn more");
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1400, y: 880 });
    await app.until(`!document.querySelector('.pri-pop')?.getBoundingClientRect().width`);

    // 5. The composer, by a keyboard's focus too: no ring round its box.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#msg')`, 15_000);
    await app.run(`(document.documentElement.dataset.kbd = '', document.querySelector('#msg').focus(), true)`);
    const ring = await app.run(`(() => { const f = document.querySelector('form.comp'), s = getComputedStyle(f), w = getComputedStyle(f.closest('.cmp') ?? f); return { s: s.outlineStyle, w: s.outlineWidth, ws: w.outlineStyle, ww: w.outlineWidth }; })()`);
    assert.ok((ring.s === "none" || ring.w === "0px") && (ring.ws === "none" || ring.ww === "0px"), J(ring));

    // An ask's note and a task's note, in the places they are drawn (an ask card on its own and in a thread; a task on
    // a board-drawn screen): no ring round the box with the field focused by a keyboard either.
    const boxes = await app.run(`(() => {
      const host = document.querySelector('.bd .app') ?? document.querySelector('.bd');
      const out = {};
      const cases = {
        askNote: '<article class="ask"><div class="nt"><div class="comp ml"><textarea></textarea></div></div></article>',
        askInThread: '<div class="th"><article class="ask"><div class="nt"><div class="comp sl"><textarea></textarea></div></div></article></div>',
        taskNote: '<div class="s10e"><form class="nf"><div class="comp"><div class="comp-t"><textarea></textarea></div></div></form></div>',
      };
      for (const [k, html] of Object.entries(cases)) {
        const d = document.createElement('div'); d.innerHTML = html; host.append(d);
        const t = d.querySelector('textarea');
        t.focus();
        const s = getComputedStyle(d.querySelector('.comp'));
        out[k] = { focused: document.activeElement === t, style: s.outlineStyle, width: s.outlineWidth };
        d.remove();
      }
      return out;
    })()`);
    for (const [k, b] of Object.entries(boxes)) assert.ok(b.focused && (b.style === "none" || b.width === "0px"), `${k}: ${J(b)}`);
  } finally {
    await app.close();
  }
});

test("in the page, a finger on a desktop-wide window: the grip is 44px at rest, focused and lifted, never 24px", async (t) => {
  const app = await openApp({ width: 1024, height: 768, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const grip = `document.querySelector('.col .hh[data-half="outcomes"] .hgr')`;
    await app.until(`!!${grip}`, 15_000);
    assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), true, "a coarse pointer");
    assert.equal(await app.run(`document.querySelector('.app').classList.contains('phn')`), false, "the desktop's layout");
    const size = () => app.run(`(() => { const r = ${grip}.getBoundingClientRect(), s = getComputedStyle(${grip}); return { w: Math.round(r.width), h: Math.round(r.height), o: s.opacity, pe: s.pointerEvents }; })()`);
    const want = { w: 44, h: 44, o: "1", pe: "auto" };
    await sleep(250);
    assert.deepEqual(await size(), want, "at rest");
    await app.run(`${grip}.focus()`);
    await sleep(250);
    assert.deepEqual(await size(), want, "focused (a finger's press focuses it)");
    await app.run(`${grip}.closest('.hh').classList.add('lift')`);
    await sleep(250);
    assert.deepEqual(await size(), want, "lifted");
    await app.run(`${grip}.closest('.hh').classList.remove('lift')`);
  } finally {
    await app.close();
  }
});
