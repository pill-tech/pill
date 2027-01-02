// The sidebar's edge and a file panel's edge drag smoothly (waves/active #30331): the widths they write (`--col-w` and
// `--pane-w` on the frame, `--dl-w` on a thread's pane) are registered as not inherited, so a drag restyles the element
// that holds them and not everything under it; the sidebar's edge is placed by the frame's grid on the column's own
// track, so it follows the column without reading `--col-w`; no rule restyles every element as a drag begins or ends,
// a clear shield over the window does that work once the drag has moved; moves are drawn once a frame, and a release
// keeps its last pixel; the file panel's width is kept once, on release, never on every move.
//
// The source half needs no browser. The page half needs the built app, `target/release/pill-hub`, the stand-in node and
// `CHROME` (as every browser test here does); `sidebar-resize-perf.mjs` measures the drag's frames.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, posix, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const src = (p) => readFileSync(resolve(here, "../src", p), "utf8");
/** Sheets pulled from the boards (tools/boards.py rewrites them whole): their first line says so. */
const GENERATED = /^\/\* Pulled from the boards by tools\/boards\.py\. Do not edit/;
/** Every sheet under src/, wherever it lives (design/, thread/, shell/…): its path from src/ and its text. */
const allSheets = () =>
  readdirSync(resolve(here, "../src"), { recursive: true })
    .map(String)
    .filter((f) => f.endsWith(".css"))
    .sort()
    .map((name) => ({ name: name.split("\\").join("/"), css: readFileSync(resolve(here, "../src", name), "utf8") }));
const J = JSON.stringify;
const stripCss = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
/** The body of the block whose `{` is at `open`. */
const cssBlock = (css, open) => {
  let d = 0;
  for (let i = open; i < css.length; i++) {
    if (css[i] === "{") d++;
    else if (css[i] === "}" && --d === 0) return css.slice(open + 1, i);
  }
  return "";
};
/** A selector list split at its top-level commas. */
const selItems = (sel) => {
  const out = [];
  let d = 0, at = 0;
  for (let i = 0; i < sel.length; i++) {
    if (sel[i] === "(") d++;
    else if (sel[i] === ")") d--;
    else if (sel[i] === "," && d === 0) (out.push(sel.slice(at, i).trim()), (at = i + 1));
  }
  return [...out, sel.slice(at).trim()].filter(Boolean);
};
/** The token a one-edge width query stands for (`(max-width:520px)` is `le520`), or null. */
const queryToken = (cond) => {
  const m = cond.match(/^\(\s*(?:(max|min)-width\s*:\s*(\d+(?:\.\d+)?)px|width\s*(<=|>=|<|>)\s*(\d+(?:\.\d+)?)px)\s*\)$/);
  if (!m) return null;
  if (m[1]) return (m[1] === "max" ? "le" : "ge") + m[2];
  return { "<": "lt", "<=": "le", ">": "gt", ">=": "ge" }[m[3]] + m[4];
};
/** A twin is its original's selector with the step put on the pane: `:where(… [data-pw~="le520"])` taken out, the two
 *  read the same (wherever it stands, before a pseudo-element too). */
const bareTwin = (sel) => {
  const at = sel.indexOf(":where(");
  if (at < 0) return sel;
  let d = 0, i = at + 6;
  for (; i < sel.length; i++) if (sel[i] === "(") d++; else if (sel[i] === ")" && --d === 0) break;
  const inner = sel.slice(at + 7, i);
  return inner.includes("data-pw") ? (sel.slice(0, at) + bareTwin(sel.slice(i + 1))).trim() : sel.slice(0, i + 1) + bareTwin(sel.slice(i + 1));
};
/**
 * A nested rule's selector written out against its parent's: `&.b` in `.a` is `.a.b`, `.b` or `& .b` is `.a .b`. In a
 * list each `&` stands for one parent at a time (`&:hover` in `.a,.b` is `.a:hover,.b:hover`), never `:is(.a,.b)`: the
 * ratchets read a list's selectors one by one, and one that is exempt must not exempt its neighbours.
 */
const nested = (parent, sel) =>
  selItems(sel)
    .map((it) => (it.includes("&") ? it : `&${/^[>+~]/.test(it) ? "" : " "}${it}`))
    .flatMap((it) => {
      const [head, ...rest] = it.split("&");
      return rest.reduce((done, tail) => done.flatMap((d) => selItems(parent).map((one) => `${d}${d === "" && !/^[\w-]/.test(tail) ? one : `:is(${one})`}${tail}`)), [head]);
    })
    .join(",");
/** Every style rule of a sheet that declares anything, with the at-rules around it, outermost first (`@scope …`,
 *  `@media …`, `@container …`, `@starting-style`). A rule nested in another follows it, its selector written out; any
 *  at-rule nested in one gives its own declarations under that rule's selector. */
const cssRules = (css, ctx = [], out = [], parent = null) => {
  const first = out.length;
  let i = 0, decl = "";
  while (i < css.length) {
    const open = css.indexOf("{", i);
    if (open < 0) break;
    const text = css.slice(i, open);
    const semi = text.lastIndexOf(";") + 1;
    decl += text.slice(0, semi);
    const pre = text.slice(semi).trim().replace(/\s+/g, " ");
    const body = cssBlock(css, open);
    if (/^@(media|supports|scope|container|layer|starting-style)\b/.test(pre) || (parent !== null && pre.startsWith("@"))) cssRules(body, [...ctx, pre], out, parent);
    else if (!pre.startsWith("@")) cssRules(body, ctx, out, parent === null ? pre : nested(parent, pre));
    i = open + body.length + 2;
  }
  decl += css.slice(i);
  if (parent !== null && decl.trim()) out.splice(first, 0, { sel: parent, decl, ctx });
  return out;
};
const declKey = (d) => d.split(";").map((x) => x.trim().replace(/\s*:\s*/, ":")).filter(Boolean).sort().join(";");
/** Every selector of a sheet whose rule reads the split's share (`--sp-r`). */
const shareReaders = (css) => cssRules(stripCss(css)).filter((r) => /var\(\s*--sp-r\s*[,)]/.test(r.decl)).flatMap((r) => selItems(r.sel));
/** Whether a selector's subject is a child of the frame that has the share: a thread pane, the picker's pane or the
 *  divider itself, never what is inside or beside one, nor its pseudo-element (the share is not inherited). */
const hasShare = (it) => {
  const child = it.replace(/\s*>\s*/g, ">").match(/^(?:\.bd )?\.app\.r27(?:\.[\w-]+)*>(.+)$/)?.[1];
  if (!child) return false;
  const bare = child.replace(/\((?:[^()]|\([^()]*\))*\)|\[[^\]]*\]/g, "");
  if (/[\s>+~]|::|:(?:before|after)\b/.test(bare)) return false;
  const named = child.match(/^:is\(([^()]*)\)/)?.[1] ?? child.match(/^(?:\.[\w-]+)+/)?.[0] ?? "";
  return named !== "" && selItems(named).every((n) => [".th.pane", ".sp-pick-slot", ".sp-div"].includes(n));
};
/** A selector for a phone alone (`.phn …`): Inbox's pane and list keep their containers there (a thread pane does not,
 *  `phone: true`). `:not(.phn)` is no phone's. */
const phoneOnly = (it) => /\.phn\b/.test(it.replace(/:not\((?:[^()]|\([^()]*\))*\)/g, ""));
/** Whether a query reads a container's width alone, the one size an `inline-size` container answers: no height, block
 *  size, orientation, ratio or style. */
const widthOnly = (cond) => {
  const words = (cond.match(/(?<![\w.-])-{0,2}[a-z][\w-]*/gi) ?? []).filter((w) => !/^(?:and|or|not|calc)$/.test(w));
  return words.length > 0 && words.every((w) => /^(?:(?:min|max)-)?(?:width|inline-size)$/.test(w));
};
/**
 * Every `@container` rule of the app's sheets (unnamed, or named one of `names`) whose selector reaches a pane's parts
 * (`parts`, less `skip`, and less `own` for an unnamed query of the width alone), and which of them has no token twin
 * in a hand-owned sheet: the same selector with the step on the pane, the same declarations, inside the same `@scope`
 * and `@media`. A pane beside a sidebar is no query container, so such a rule finds none there and never applies on a
 * desktop, an iPad or a PWA, while still working on a phone. A rule inside an `@scope` that stops at one of `shut`
 * reaches nothing in the pane; a named query in `inert` (`sheet @container name`) and a rule in `dead` (`sheet
 * selector`), each with its reason where it is named, are drawn in no state of the pane. `phone`: the pane is no query
 * container on a phone either, so a phone's own rules need twins too. `own`: what is inside an `inline-size` container
 * of its own, which answers such a query and no other: one by another's name, of a height or of an orientation asks
 * past it, for a container the pane is not. `home`: sheets (by path from src/) whose every rule is the pane's, whatever
 * its selector names. `files`: the sheets read (every one under src/ unless given; the ratchet's own test hands in
 * more).
 */
const unnamedQueries = ({ parts, skip, own = null, shut, names = [], inert = [], dead = [], phone = false, home = null, files = allSheets() }) => {
  const sheets = files.map((f) => ({ name: f.name, generated: GENERATED.test(f.css), rules: cssRules(stripCss(f.css)) }));
  const twins = sheets
    .filter((f) => !f.generated)
    .flatMap((f) => f.rules.flatMap((r) => selItems(r.sel).flatMap((it) => [...it.matchAll(/data-pw~="([^"]+)"/g)].map((t) => ({ t: t[1], sel: bareTwin(it), decl: declKey(r.decl), ctx: r.ctx.join(" | ") })))));
  const missing = [];
  const found = [];
  for (const f of sheets) {
    for (const r of f.rules) {
      const cq = r.ctx.findLast((a) => a.startsWith("@container"));
      if (!cq) continue;
      if (r.ctx.some((a) => { const m = a.match(/^@scope \([^)]*\) to \(([^)]*)\)/); return m && selItems(m[1]).some((x) => shut.includes(x)); })) continue;
      // `not` before the query is no container's name: `@container not (…)` is unnamed, `@container th not (…)` is th's.
      const m = cq.match(/^@container(?: (?!not )([a-z][\w-]*))? ?((?:not )?\(.*)$/i);
      if (!m) continue; // a style() query reads no size
      const [, name, cond] = m;
      if (name && (!names.includes(name) || inert.includes(`${f.name} @container ${name}`))) continue;
      const outer = r.ctx.filter((a) => a !== cq).join(" | ");
      const ownAnswers = !!own && !name && widthOnly(cond);
      for (const it of selItems(r.sel)) {
        if (!(parts.test(it) || home?.test(f.name)) || skip.test(it) || (ownAnswers && own.test(it)) || (!phone && phoneOnly(it))) continue;
        if (dead.includes(`${f.name} ${it}`)) continue;
        found.push(`${f.name} ${it}`);
        const t = queryToken(cond);
        if (!t || !twins.some((w) => w.t === t && w.sel === it && w.decl === declKey(r.decl) && w.ctx === outer)) missing.push(`${f.name} ${cq} ${it}{${declKey(r.decl)}}${outer ? ` in ${outer}` : ""}`);
      }
    }
  }
  return { found, missing, sheets: sheets.length };
};

// ---------------------------------------------------------------------------------------------------------- the source

test("the widths a drag writes are registered as not inherited, with no initial value (the fallbacks stand)", () => {
  const ux = src("design/sidebar-ux.css");
  const lineage = src("thread/thread-lineage.css");
  // The rail fades also register properties, with a required initial length.
  // Only the drag widths must fall back to their layout defaults when unset.
  const registered = (sheet) => [...sheet.matchAll(/@property\s+(--[\w-]+)\s*\{([^}]*)\}/g)].map((m) => ({ prop: m[1], body: m[2] }));
  const split = src("design/split-pane.css");
  for (const [prop, sheet] of [["--col-w", ux], ["--pane-w", ux], ["--dl-w", lineage], ["--sp-r", split]]) {
    const rules = registered(sheet).filter((r) => r.prop === prop);
    assert.equal(rules.length, 1, `${prop} registered once`);
    assert.match(rules[0].body, /syntax:\s*"\*"/, `${prop} takes any value`);
  }
  // Any untyped registration, now or later, must stay uninherited with no initial value; typed ones (the rail fades,
  // `<length>` with an initial length) are left alone.
  const untyped = [ux, lineage, split].flatMap(registered).filter((r) => /syntax:\s*"\*"/.test(r.body));
  assert.ok(untyped.length >= 4, "the three drag widths and the split's share are among the untyped registrations");
  for (const r of untyped) {
    assert.match(r.body, /inherits:\s*false\b/, `${r.prop} is not inherited`);
    assert.doesNotMatch(r.body, /initial-value/, `${r.prop} keeps its fallback when unset`);
  }
  // The split's share is read by three children of the frame and nothing else, in any sheet, and each is given it on its
  // own style: WebKit can leave `--sp-r:inherit` at the old value (split-pane.css; webkit-qa/split-seam-live.mjs moves
  // the share on a live page).
  const readers = allSheets().flatMap((f) => shareReaders(f.css));
  assert.ok(readers.length >= 4, `the share's readers: ${J(readers)}`);
  assert.deepEqual(readers.filter((it) => !hasShare(it)), [], "each reader is a thread pane, the picker's pane or the divider itself");
  const given = allSheets().flatMap((f) => cssRules(stripCss(f.css)).flatMap((r) => declKey(r.decl).split(";").filter((d) => d.startsWith("--sp-r:")).map((d) => [...r.ctx, `${r.sel}{${d}}`].join(" "))));
  assert.deepEqual(given, [], "no sheet sets the share, nor takes it from a parent");
  const workspace = src("shell/SplitWorkspace.tsx");
  assert.match(workspace, /\bshare: splitStyle,/, "both thread panes are handed the share");
  assert.match(src("thread/Thread.tsx"), /class="th pane"(?:(?!<Show)[\s\S])*?\sstyle=\{\{[^\n]*\.\.\.props\.split\?\.share\(\) \}\}/, "a thread pane has the share on its own style");
  for (const cls of ["sp-div", "sp-pick-slot"]) assert.match(workspace, new RegExp(`class="${cls}"\\s+style=\\{splitStyle\\(\\)\\}`), `.${cls} has the share on its own style`);
});

test("a reader of the split's share that has none is caught: inside a pane, a pseudo-element, a sibling, another child", () => {
  const caught = (sel) => shareReaders(`${sel}{width:calc(var(--sp-r,.5) * 100%)}`).filter((it) => !hasShare(it)).length;
  for (const sel of [
    ".app.r27>.th.pane>.msgs",
    ".app.r27>.th.pane .msgs",
    ".app.r27>.sp-div::before",
    ".app.r27>.sp-div:after",
    ".app.r27>.sp-div+.th",
    ".app.r27>.sp-div-x",
    ".app.r27>.sp-ws",
    ".app.r27>.main:not(.sp-div)",
    ".app.r27>:is(.th.pane,.sp-ws)",
    ".app.r27>:is(.th.pane,.sp-pick-slot)>.sp-bar",
    ".sp-pop .sp-div",
    ".app.r27",
  ])
    assert.equal(caught(sel), 1, `${sel} is caught`);
  assert.equal(caught(".app.r27>.sp-div,.app.r27>.sp-div::before"), 1, "one of a list is caught");
  for (const sel of [
    ".app.r27>.sp-div",
    ".app.r27 > .sp-div:hover",
    ".app.r27>.sp-div[data-dragging]",
    ".bd .app.r27.sp-on>.th.pane[data-split-role=\"primary\"]",
    ".bd .app.r27.sp-on>:is(.th.pane,.sp-pick-slot)[data-split-role=\"secondary\"]",
  ])
    assert.equal(caught(sel), 0, `${sel} is not`);
});

test("the sidebar's edge never reads `--col-w`: the grid places it on the column's track", () => {
  const ux = src("design/sidebar-ux.css");
  const rules = [...ux.matchAll(/([^{}]*\.sb-split[^{}]*)\{([^}]*)\}/g)].map((m) => ({ sel: m[1].trim(), body: m[2] }));
  assert.ok(rules.length > 0);
  for (const r of rules) assert.doesNotMatch(r.body, /--col-w/, `${r.sel} reads no --col-w`);
  // Both lines: for an absolutely placed box an `auto` end line is the frame's padding edge, not `span 1`.
  assert.ok(rules.some((r) => /grid-column:2\/3/.test(r.body) && /inset-inline:auto -6px/.test(r.body)), "a mouse's edge: column 2 (2/3), 6px past its end edge");
  for (const r of rules) assert.doesNotMatch(r.body, /grid-column:2(?!\/)/, `${r.sel}: column 2 is never named by its start line alone`);
  assert.ok(rules.some((r) => /inset-inline-end:calc\(0px - var\(--sb-gap\)\)/.test(r.body) && /width:20px/.test(r.body)), "a finger's edge: 20px ending at the gap's end");
  assert.ok(rules.some((r) => /\.sb-off>\.sb-split/.test(r.sel) && /grid-column:auto/.test(r.body) && /inset-inline:var\(--u-safe-start\) auto/.test(r.body)), "folding: on the frame's start edge, past a sideways phone's notch");
});

test("no rule restyles every element while a drag is under way: one shield instead", () => {
  const ux = src("design/sidebar-ux.css");
  assert.doesNotMatch(ux, /\[data-resizing=sidebar\]\s*\*/, "no universal rule under data-resizing");
  assert.doesNotMatch(ux, /\[data-resizing=sidebar\]\s+iframe/, "no rule over every frame under data-resizing");
  const shield = ux.match(/(?:^|\n)\.sb-shield\{([^}]*)\}/);
  assert.ok(shield, "a .sb-shield rule");
  for (const d of ["position:fixed", "inset:0", "display:none", "cursor:col-resize", "user-select:none", "-webkit-user-select:none", "touch-action:none"]) assert.ok(shield[1].includes(d), `.sb-shield has ${d}`);
  assert.match(ux, /\.sb-shield\[data-on\]\{display:block\}/, "shown by its own attribute");
  // Always in the frame and only shown: a child added beside the main pane mid-drag can restyle the whole pane.
  const ds = src("shell/dragShield.tsx");
  assert.match(ds, /class="sb-shield"/);
  assert.match(ds, /data-on=/);
  const tsx = src("shell/SidebarResize.tsx");
  assert.match(tsx, /<DragShield \/>/);
  assert.doesNotMatch(tsx, /<Show when=\{shield/, "never mounted per drag");
  assert.match(tsx, /dataset\.resizing = "sidebar"/, "the root still says a resize is under way (for the edge's own line and grip)");
  // The drag hears its pointer on the window, whatever is under it (the shield, a frame, a capture not given).
  for (const t of ["pointermove", "pointerup", "pointercancel"]) assert.match(tsx, new RegExp(`window\\.addEventListener\\("${t}"`));
});

test("mid-drag of the edge the turns hold their width: one track on the scroller, written once, cleared at the end", () => {
  const css = src("design/app.css");
  assert.match(css, /@property --th-hold\{syntax:"\*";inherits:false\}/, "the hold is the scroller's alone: nothing in a turn restyles when it is written");
  assert.ok(css.includes(":root[data-resizing=sidebar] .bd .app.r27:not(.phn)>.th>.msgs{grid-template-columns:var(--th-hold)}"), "only mid-drag, only the turns' scroller, never a phone's");
  const tsx = src("shell/SidebarResize.tsx");
  assert.match(tsx, /if \(!moved\) \{\s*shieldDrag\(true\);\s*holdTurns\(true\);\s*\}/, "written once, when the edge first moves (a click holds nothing)");
  assert.match(tsx, /function endDrag\(\): void \{[^}]*holdTurns\(false\)/, "cleared however the drag ends");
  assert.equal((tsx.match(/holdTurns\(true\)/g) ?? []).length, 1, "only the edge's drag holds them (a pull from the folded strip does not)");
});

test("moves are drawn once a frame, and the drag's state is plain values a width change alone never wakes the fold's readers with", () => {
  const tsx = src("shell/SidebarResize.tsx");
  assert.match(tsx, /requestAnimationFrame/);
  assert.match(tsx, /cancelAnimationFrame/);
  assert.doesNotMatch(tsx, /setDrag\(/, "no drag object written per move");
  // sidebarOff and sidebarCollapsing read only booleans and the kind, never the width.
  const off = tsx.match(/export const sidebarOff = [\s\S]*?\n\};/)[0];
  const collapsing = tsx.match(/export const sidebarCollapsing = .*$/m)[0];
  for (const f of [off, collapsing]) assert.doesNotMatch(f, /dragWidth/, f);
});

test("the pane's width is written only when its whole pixel changes", () => {
  const vp = src("shell/viewport.ts");
  const watch = vp.slice(vp.indexOf("export function watchPane"));
  assert.match(watch, /if \(w === prevW\) (return|continue);/);
  assert.ok(watch.indexOf("w === prevW") < watch.indexOf('setProperty("--pane-w"'));
});

test("the thread pane (a phone's too) and, beside a sidebar, the sidebar's head are not query containers: their steps are tokens watchPane writes", () => {
  // WebKit restyles a query container's whole subtree each time it resizes (Element::invalidateForQueryContainerSizeChange):
  // a pane that is one restyles every turn of a thread on every frame of a drag (waves/active #30331). And its two-pass
  // container query layout clamps the turns' scroller upward while a turn streams in, a phone's too: neither the pane
  // nor a phone's frame is a query container (itm_01MADGC702TKDTENNP4TVFYRE7).
  const app = src("design/app.css");
  const ux = src("design/sidebar-ux.css");
  assert.match(app, /\.bd \.app\.r27>\.th\{container:none;contain:size style\}/);
  assert.doesNotMatch(stripCss(app), /\.app\.r27(?::not\(\.phn\))?>\.th\{container-type:/, "the pane is no query container on any surface");
  assert.doesNotMatch(app, /\.bd \.app\.r27:not\(\.phn\)>\.th\{container:none/, "a phone's pane is none either");
  // Two sheets pulled whole from the boards make a phone's frame a query container, each at (0,1,0): board9a's
  // `.th,.phn{container-type:inline-size}` and board9c's `.phn{…;container-type:inline-size}`. The app's frame rule,
  // at (0,4,0), overrides both.
  assert.match(src("design/board9a.css"), /\.th,\.phn\{container-type:inline-size\}/, "board9a's rule this overrides");
  assert.match(stripCss(src("design/board9c.css")), /(?:^|[}\s])\.phn\{[^}]*container-type:inline-size[^}]*\}/, "board9c's rule this overrides");
  assert.match(app, /\.bd \.app\.r27\.phn\{container:none;contain:inline-size style\}/, "a phone's frame keeps its containment, no container");
  assert.match(ux, /\.bd \.app\.r27:not\(\.phn\)>\.sh\{contain:inline-size style\}/);
  assert.doesNotMatch(ux, /@container sh\b/, "no query reads the head");
  assert.doesNotMatch(ux, /container:sh\//, "the head names no container");
  assert.doesNotMatch(app, /100cqh - var\(--_cmp-x\)/, "the composer's words read --th-h first");
  // Every token a sheet names is one watchPane writes, and every one it writes is named by a hand-owned sheet: none
  // lives in a sheet pulled from the boards (tools/boards.py rewrites those whole: a step put there is lost on a pull).
  const vp = src("shell/viewport.ts");
  const list = JSON.parse(vp.match(/export const PANE_TOKENS = (\[[^\]]*\])/)[1]);
  const sheets = allSheets();
  assert.ok(sheets.some((f) => f.name.startsWith("thread/")), "the sheets outside design/ are read too");
  const generated = sheets.filter((f) => GENERATED.test(f.css));
  assert.ok(generated.some((f) => f.name === "design/board9a.css") && generated.some((f) => f.name === "design/screens.css"), "the boards' sheets are known");
  for (const f of generated) assert.doesNotMatch(f.css, /data-pw/, `${f.name} is pulled from the boards: no token rule in it`);
  const named = new Set(sheets.flatMap((f) => [...f.css.matchAll(/data-pw~="([^"]+)"/g)].map((m) => m[1])));
  for (const t of named) assert.ok(list.includes(t), `${t} is written by watchPane`);
  for (const t of list) assert.ok(named.has(t), `${t} is named by a hand-owned sheet (or not written)`);
  // Written only when they change: no attribute or height written for a move between two steps.
  const watch = vp.slice(vp.indexOf("export function watchPane"));
  // Every pane the frame draws, not the first only: a split (Wave N12) draws two `.th` side by side (Review 2, P1).
  assert.match(watch, /app\.querySelectorAll\(":scope > \.main:not\(\[hidden\], \[data-parked\]\), :scope > \.th:not\(\[data-parked\]\)"\)/, "watchPane finds every pane drawn");
  assert.doesNotMatch(watch, /app\.querySelector\(":scope > \.main, :scope > \.th"\)/, "not the first pane alone");
  assert.match(watch, /if \(el\.getAttribute\("data-pw"\) !== tokens\)/);
  assert.match(watch, /if \(el\.style\.getPropertyValue\("--th-h"\) !== h\)/);
  // A thread pane is read as it stands, never as WebKit saw it earlier in the step (pane-tokens-first-frame.mjs), and
  // one taken out of the page in the same task is not read at all: a `0px` width would stay.
  assert.match(watch, /new ResizeObserver\(\(entries\) => \{[^{}]*measure\(entries\.map\(\(e\) => e\.target\)\.filter\(isThread\)\);\s*for \(const e of entries\) \{\s*if \(isThread\(e\.target\)\) continue;/, "the observer reads a thread pane again");
  // Two panes are both read before either is written: a write between the reads costs the second one more style pass.
  assert.match(watch, /const measure = \(ps: Iterable<Element>\) => \{\s*const read = \[\.\.\.ps\]\.filter\(\(p\) => p\.isConnected\)\.map\(\(p\) => \(\{ p, box: contentBox\(p\) \}\)\);\s*for \(const \{ p, box \} of read\) \{\s*mark\(p, box\);/, "a pane out of the page is not measured, and every pane is read before one is marked");
  // A thread pane is marked on a phone too; the head and Inbox's are not.
  assert.match(watch, /if \(!wide && !el\.classList\.contains\("th"\)\) \{/, "a phone's thread pane is marked");
  // No twin of the pane's steps is a wide pane's alone: each reads the pane on every surface. But for the steps that stand
  // for no container query and are meant for a wide pane only (`WIDE_ONLY`), each named whole.
  const steps = sheets.flatMap((f) => rulesOf(f));
  assert.deepEqual(sheets.flatMap((f) => wideSteps(f)), WIDE_ONLY, "a pane's token rule for every surface, but for the wide pane's own");
  // The phone's own step for the same part, on every surface: without it a phone would never drop the time.
  assert.ok(steps.some((s) => s.rule === `design/exec-location.css .th[data-pw~="le359.98"] ${RUN_TIME}`), "a phone's turn time has its own step");
});

/** A selector that reads a pane's token beside a sidebar alone, never on a phone. */
const WIDE_STEP = /:not\(\.phn\)\s*>\s*\.th\[data-pw/;
/** Every rule of a sheet, a list's selectors one by one: `sheet @media … selector{declarations}`. */
const rulesOf = (f) => cssRules(stripCss(f.css)).flatMap((r) => selItems(r.sel).map((it) => ({ it, rule: `${[f.name, ...r.ctx, it].join(" ")}{${declKey(r.decl)}}` })));
/** Those of them that are a wide pane's token rule alone. */
const wideSteps = (f) => rulesOf(f).filter((s) => WIDE_STEP.test(s.it)).map((s) => s.rule);
/** A turn's time beside an Agent-Managed server's pill in the thread's header, stepping out (exec-location.css). */
const RUN_TIME = ".thh .th-q:has(>.exw>.exl-am)>.th-el{display:none}";
/**
 * The steps of the pane that are a wide pane's alone, by design. A wide head's pill says the integration's name and a
 * finger's has Find beside it, so the time steps out sooner there; a phone's head leaves the name out and keeps the time
 * down to 360px (exec-location-fit.test.mjs measures both). Nothing else goes here: a twin of a container query is for
 * every surface.
 */
const WIDE_ONLY = [
  `design/exec-location.css .app:not(.phn)>.th[data-pw~="le389.98"] ${RUN_TIME}`,
  `design/exec-location.css @media (max-width:1199.98px) .app:not(.phn)>.th[data-pw~="le460"] ${RUN_TIME}`,
  `design/exec-location.css @media (pointer:coarse) .app:not(.phn)>.th[data-pw~="le479.98"] ${RUN_TIME}`,
];

test("a wide pane's own token rule is found in any at-rule, a top-level `@starting-style` too", () => {
  const rule = '.app:not(.phn)>.th[data-pw~="le520"] .x{opacity:0}';
  for (const css of [rule, `@starting-style{${rule}}`, `@media (pointer:coarse){@starting-style{${rule}}}`, `@starting-style{@media (pointer:coarse){.y,${rule}}}`])
    assert.equal(wideSteps({ name: "design/zz-probe.css", css }).length, 1, `${css} is found`);
  for (const css of ['@starting-style{.th[data-pw~="le520"] .x{opacity:0}}', "@keyframes x{from{opacity:0}}"])
    assert.deepEqual(wideSteps({ name: "design/zz-probe.css", css }), [], `${css} is not`);
});

/**
 * What a thread's breakpoint ratchet counts as the pane's (below). The thread pane is no query container, on any
 * surface, a phone's included (app.css): a `@container` rule written for what is in a thread finds no container and
 * never applies, on a desktop, an iPad, a PWA or a phone (whose frame is none either: itm_01MADGC702TKDTENNP4TVFYRE7).
 */
const THREAD = {
  // The pane's parts, wherever in a compound they stand (`form.comp`, `.th .msgs`): the pane and its scroller, a turn
  // and a message, the composer and its pieces, the header and foot, the Desk, a helper's group, the find bar, the
  // system lines, the live strips and previews, the tool trays. Whole names, and families: each root bare (`.lsw`,
  // `.me-up`) or with any suffix (`.lsw-top`, `.me-up-row`).
  parts: new RegExp(
    String.raw`\.(?:th|thh|msgs|msg|turn|comp|cmp|cmpw|sendc|snd|ag|in|sys|tools|chips|desk|pane|tray)(?![\w-])` +
      String.raw`|\.(?:th|thh|comp|cmp|snd|ag|sys|desk|tf|te|lsw|lsp|lnp|lnr|lnl|lnb|lns|hb|hv|hseam|tray|ssp|tdiv|ald|mvt|mvr|nec|cns|dlc|dlp|dlmi|exl|slw|cua|tfail|me-up|me-ed)(?:-[\w-]+)?(?![\w-])`,
  ),
  // Every rule in a thread's own sheets is the pane's, whatever its selector names.
  home: /^(?:thread\/|design\/thread-)/,
  // The Work, Home and settings screens (`.s10*`) are drawn in no thread. Nor is what is inside the Assistant's screen
  // (`.asx`, its own `<main>`, held below): a channel's rows there are `.lns`, `.lnl` and `.lnr`, names the lineage has
  // too, and read the Assistant's own containers. Only its children and descendants: a sibling of `.asx`, or an `.asx`
  // in another's parentheses (`:not(.asx)>…`), exempts nothing.
  skip: new RegExp(
    String.raw`\.(?:s10h|s10e|s10g|s10m)(?![\w-])` +
      String.raw`|^(?:[^()[\]]|\[[^\]]*\]|\((?:[^()]|\([^()]*\))*\))*?\.asx(?![\w-])` + // in no parentheses or brackets
      String.raw`(?:[^\s>+~()[\]]|\[[^\]]*\]|\((?:[^()]|\([^()]*\))*\))*` + // the rest of its compound
      String.raw`(?:\s*>\s*|\s+)[^\s+~>]`, // then a child or a descendant, no sibling
  ),
  // An ask's and a deliverable's parts read their own containers (ask.css `.ask`, deliverables.css `.dlv`), not the
  // pane. (It also passes board9a's `.th .msgs>:is(.ask,.frm)`, which is dead: `.frm` is never drawn and `.ask` is a
  // limit of board9a's scope, Review 1 of #30331.)
  // So does what is inside an enlarged live session (cua-preview.css `.lsp-big{container-type:inline-size}`, held
  // below): its children and descendants alone. `.lsp-big` itself reads the pane (no element is its own container), and
  // so do its siblings; a `.lsp-big` inside another's parentheses (`:not(.lsp-big)>…`, `:has(.lsp-big …)`) exempts
  // nothing. Parentheses are read two deep; any deeper, the rule is caught. `.cua-take` (a picture that can be taken
  // over, CuaPreview.tsx) is only ever on an `.lsp-big`, held below (`takeStrays`), so it reads the same by that name.
  // All of it only where the query is unnamed and of the width alone (`unnamedQueries`): `@container th (…)`, a
  // `(max-height:…)` or an `(orientation:…)` never reads an unnamed `inline-size` container.
  // And so does what is inside a phone's fold, computer use's or a live session's (cua-preview.css `.cua-fold:not(.lsp)`
  // and `.cua-fold.lsp`, each `{container-type:inline-size}`, held below), by the fold's name, said which of the two, or
  // by its button's while that holds the pill: only computer use's does.
  own: new RegExp(
    String.raw`\.(?:ask|dlv)(?![\w-])` +
      String.raw`|^(?:\.cua-fold(?::not\(\.lsp\)|\.lsp)|\.cua-fb:has\(>\.cua-pill\))(?:\s*>\s*|\s+)[^\s+~>]` +
      String.raw`|^(?:[^()[\]]|\[[^\]]*\]|\((?:[^()]|\([^()]*\))*\))*?\.(?:lsp-big|cua-take)(?![\w-])` + // either name, in no parentheses or brackets
      String.raw`(?:[^\s>+~()[\]]|\[[^\]]*\]|\((?:[^()]|\([^()]*\))*\))*` + // the rest of its compound
      String.raw`(?:\s*>\s*|\s+)[^\s+~>]`, // then a child or a descendant, no sibling
  ),
  // A scope that stops at the pane (board9c's `@scope (.bd) to (.th, …)`) reaches nothing in a thread.
  shut: [".th"],
  // Named queries: only the names the pane and the head ever had. screens.css's `@container th` reads `.th:where(.s10h,
  // .s10h *)` (screens.css), a `.th` the thread pane never is (it never sits in `.s10h`): inert for the pane.
  names: ["th", "sh"],
  inert: ["design/screens.css @container th"],
  // board9a's (generated) step rules on the pane's parts that no state of a thread can tell from their absence, each
  // with why; each reason is held below, and an entry whose rule is gone is taken off. Nothing else goes here: a step
  // a thread would show needs its token twin.
  dead: [
    // `@container (max-width:520px){.ag>:not(.hd){margin-left:0}}`: board9a's later `.ag>:not(.hd){margin-left:0}` (owner
    // note 64), in the same scope and at the same specificity, holds at every width.
    "design/board9a.css .ag>:not(.hd)",
    // `@container (min-width:640px){.tools{display:inline-flex}}`: a thread draws `.tools` only in its composer's
    // `form.comp .comp-t` (Composer.tsx), shown at every width by mobile-composer-fixes.css (`.bd form.comp .comp-t>.tools`).
    "design/board9a.css .tools",
    // `@container (min-width:640px){.chips{display:flex}}`: no part of a thread is `.chips` (the app's one, settings'
    // Form.tsx, sits in a `.sheet` or `.main`, both limits of board9a's scope).
    "design/board9a.css .chips",
  ],
  phone: true,
};

/** Whether a `container` or `container-type` declaration makes a size container. */
const isSize = (d) => /^container-type:(?:inline-)?size\b/i.test(d) || /^container:[^/]*\/\s*(?:inline-)?size\b/i.test(d);
/** A rule's declarations that say whether it is a container: `container`, `container-type`, and `all`, which resets both. */
const containerDecls = (r) => declKey(r.decl).split(";").filter((d) => /^(?:container(?:-type)?|all):/i.test(d));
/** The simple selectors of a selector's subject, its last compound: `.a>.b:is(.c .d)[x]` gives `.b`, `:is(.c .d)`, `[x]`. */
const subject = (sel) => {
  let d = 0, parts = [""];
  for (const c of sel.trim()) {
    if (d === 0 && /[\s>+~]/.test(c)) {
      parts = [""];
      continue;
    }
    if (d === 0 && /[.#:[]/.test(c) && !/^:?$/.test(parts.at(-1))) parts.push("");
    if ("([".includes(c)) d++;
    else if (")]".includes(c)) d--;
    parts[parts.length - 1] += c;
  }
  return parts.filter(Boolean);
};
/** The list a `:is(…)`, `:where(…)` or `:not(…)` holds, when the simple selector is one of `names`. */
const listIn = (names, simple) => selItems(new RegExp(`^:(?:${names})\\((.*)\\)$`, "is").exec(simple)?.[1] ?? "");
/**
 * The classes of each `.lsp-big`, as LiveSessionPreview.tsx writes them and as CuaPreview.tsx does (a picture that can be
 * taken over): a `.cua-big` rule reaches both, a `.cua-take` one the second.
 */
const LSP_BIGS = ["cua-big lsp-big", "cua-big lsp-big cua-take"];
/** Every `cua-take` a source writes as a class outside the whole of `LSP_BIGS[1]`, with its line: one that may be on no
 *  `.lsp-big`, and so in no container. A selector's `.cua-take` is no class written. */
const takeStrays = (tsx) =>
  tsx.replaceAll(`"${LSP_BIGS[1]}"`, '""').split("\n").filter((l) => /(?<![\w.-])cua-take(?![\w-])/.test(l)).map((l) => l.trim());
/** The phone's folds', computer use's (CuaPreview.tsx) and a live session's: a `.cua` rule reaches both, a `.lsp` one the second. */
const FOLDS = ["cua cua-fold", "cua cua-fold lsp"];
/** Whether a simple selector picks the element of these classes by one: `.lsp-big`, `[class~="cua-big"]`, `[class*=lsp-]`. */
const byClass = (classes, simple) => {
  const names = classes.split(" ");
  if (simple.startsWith(".")) return names.includes(simple.slice(1));
  const m = /^\[\s*class\s*([~|^$*]?)=\s*(["']?)(.*?)\2\s*(?:\b([is])\s*)?\]$/i.exec(simple);
  if (!m?.[3]) return false;
  const v = /i/i.test(m[4] ?? "") ? m[3].toLowerCase() : m[3];
  return { "": classes === v, "~": names.includes(v), "|": classes === v || classes.startsWith(`${v}-`), "^": classes.startsWith(v), "$": classes.endsWith(v), "*": classes.includes(v) }[m[1]];
};
/** Whether a selector matches that element whatever its state or place: its classes alone, no ancestor or attribute. */
const always = (classes, sel) => {
  const parts = subject(sel);
  return parts.join("") === sel.trim() && parts.every((p) => byClass(classes, p) || listIn("is|where", p).some((it) => always(classes, it)));
};
/**
 * A selector whose subject is the element of these classes, picked by any of them (`.th .lsp-big[data-x]`,
 * `:is(.lsp-big, .a .b)`): not one that only names it, nor one of its pseudo-elements, nor one whose `:not()` always
 * leaves it out (`.cua-big:not(.lsp-big)`). A rule that reaches it by no class (`*`, `[role=dialog]`) is not seen.
 */
const onElement = (classes, sel) => {
  const parts = subject(sel);
  if (parts.some((p) => /^(?:::|:(?:before|after|first-line|first-letter)$)/i.test(p) || listIn("not", p).some((it) => always(classes, it)))) return false;
  return parts.some((p) => byClass(classes, p) || listIn("is|where", p).some((it) => onElement(classes, it)));
};
/** A selector whose subject is either `.lsp-big` (`.cua-big[data-x]`, `.th .cua-take`). */
const onLspBig = (sel) => LSP_BIGS.some((classes) => onElement(classes, sel));
/** Whether a selector's subject is a preview's card or bar (`.cua-pv.lsp`, `:is(.cua-pv, .cua-bar).lsp`), never a fold. */
const notFold = (sel) =>
  subject(sel).some((p) => {
    const list = listIn("is|where", p);
    return p === ".cua-pv" || p === ".cua-bar" || (list.length > 0 && list.every(notFold));
  });
/** A selector whose subject is either fold (`.th .cua[data-x]`, `:is(.cua-fold, .x)`, `.th .lsp[data-open]`). */
const onFold = (sel) => !notFold(sel) && FOLDS.some((classes) => onElement(classes, sel));
/** Every declaration of a sheet that says whether either fold is a container, with its at-rules and selector. */
const foldContainers = (css) =>
  cssRules(stripCss(css)).flatMap((r) => (selItems(r.sel).some(onFold) ? containerDecls(r).map((d) => `${[...r.ctx, r.sel].join(" ")}{${d}}`) : []));
/** Every declaration of a sheet that makes `.lsp-big` no size container (`none`, `normal`, a `container` shorthand that
 *  names no size, or `all`), with its selector. */
const lspBigResets = (css) =>
  cssRules(stripCss(css)).flatMap((r) => (selItems(r.sel).some(onLspBig) ? containerDecls(r).filter((d) => !isSize(d)).map((d) => `${r.sel}{${d}}`) : []));
/** The classes the Assistant's `<main>` can have and its open pane's, as Assistant.tsx writes them: a rule's subject with
 *  any other class (`.main.akn`) is another screen's. */
const ASSISTANT = ["main asx astk aphn adet asetup", "adp"];
const onAssistant = (sel) =>
  ASSISTANT.some((classes) => onElement(classes, sel) && subject(sel).every((p) => !p.startsWith(".") || classes.split(" ").includes(p.slice(1))));
/** Every declaration of a sheet that makes `.asx` or `.adp` no size container, with its selector. */
const assistantResets = (css) =>
  cssRules(stripCss(css)).flatMap((r) => (selItems(r.sel).some(onAssistant) ? containerDecls(r).filter((d) => !isSize(d)).map((d) => `${r.sel}{${d}}`) : []));

/** The modules a source loads, by `import`, `export … from` or `import("…")`: none that only its types need. */
const loads = (ts, name, text) => {
  const file = ts.createSourceFile(name, text, ts.ScriptTarget.Latest, false, name.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const out = [];
  const typesOnly = (names) => names?.elements?.length > 0 && names.elements.every((e) => e.isTypeOnly);
  for (const s of file.statements) {
    if (ts.isImportDeclaration(s)) {
      const c = s.importClause;
      if (!(c?.isTypeOnly || (c && !c.name && typesOnly(c.namedBindings)))) out.push(s.moduleSpecifier.text);
    } else if (ts.isExportDeclaration(s) && s.moduleSpecifier && !s.isTypeOnly && !typesOnly(s.exportClause)) out.push(s.moduleSpecifier.text);
  }
  const walk = (n) => {
    if (ts.isCallExpression(n) && n.expression.kind === ts.SyntaxKind.ImportKeyword && n.arguments[0] && ts.isStringLiteralLike(n.arguments[0])) out.push(n.arguments[0].text);
    ts.forEachChild(n, walk);
  };
  if (/\bimport\s*(?:\/\*[\s\S]*?\*\/\s*)?\(/.test(text)) walk(file);
  return out;
};
/**
 * Every source of the app that `from` loads, itself or through others, with the way there (`a.tsx > b.ts > c.tsx`, the
 * shortest). `files` is each source's text by its path from src/. Packages and `pill/client/sync` import nothing of the
 * app's, so are not followed. `lost` is each relative import that names no file: an edge the walk could not take.
 */
const loadedFrom = (ts, from, files) => {
  const way = new Map([[from, from]]);
  const lost = [];
  for (const name of way.keys())
    for (const spec of loads(ts, name, files.get(name))) {
      if (!spec.startsWith(".")) continue;
      const at = posix.join(posix.dirname(name), spec.replace(/\?.*$/, ""));
      if (at.startsWith("../")) continue;
      const bare = at.replace(/\.js$/, "");
      const to = [at, `${bare}.ts`, `${bare}.tsx`, `${at}/index.ts`, `${at}/index.tsx`].find((f) => files.has(f));
      if (!to) {
        if (!/\.\w+$/.test(at) || !existsSync(resolve(here, "../src", at))) lost.push(`${name} ${spec}`); // a sheet or a picture is there
      } else if (!way.has(to)) way.set(to, `${way.get(name)} > ${to}`);
    }
  return { way, lost };
};
/** The sources that draw a thread's pane or its lineage. */
const PANE_SOURCE = /^(?:thread\/(?:Thread|Lineage\w*)|shell\/SplitWorkspace)\.tsx?$/;
/** The way from `from` to each of those it loads. */
const waysToPane = (ts, from, files) => [...loadedFrom(ts, from, files).way].filter(([name]) => PANE_SOURCE.test(name)).map(([, way]) => way);

test("a thread's breakpoint is a token: no container query on the pane's parts goes without one", async () => {
  // Each such rule, in any sheet under src/, needs its twin read from the tokens (`[data-pw~="le520"]`, shell/viewport.ts
  // `watchPane`) in a hand-owned sheet: the same selector with the step on the pane, the same declarations, in the same
  // `@scope` and `@media`. How: wiki engineering/pane-breakpoint-tokens.
  const { found, missing, sheets } = unnamedQueries(THREAD);
  assert.ok(sheets > 100, `every sheet under src/ is read (${sheets})`);
  for (const s of ["design/board9a.css .in", "design/app.css .th .sys-h>.sys-ts", "design/thread-unified.css .th .sys.act .sys-ts", "design/thread-unified.css .th .lsw-top"])
    assert.ok(found.includes(s), `${s} is found: ${J(found)}`);
  assert.deepEqual(missing, [], "each has a token twin in a hand-owned sheet: same selector, declarations, @scope and @media");
  // What is inside `.lsp-big` is skipped because `.lsp-big` is a container at every width: cua-preview.css says so under
  // no at-rule, and no sheet takes it back (`lspBigResets`).
  assert.ok(
    cssRules(stripCss(src("thread/cua-preview.css"))).some((r) => r.ctx.length === 0 && selItems(r.sel).includes(".lsp-big") && containerDecls(r).some((d) => d.startsWith("container-type:") && isSize(d))),
    "cua-preview.css's `.lsp-big{container-type:inline-size}`, under no at-rule: without it THREAD.own's `.lsp-big` goes",
  );
  assert.deepEqual(allSheets().flatMap((f) => lspBigResets(f.css).map((r) => `${f.name} ${r}`)), [], "no rule makes `.lsp-big` no size container");
  // The folds' too, computer use's and a live session's: each always a container, never taken back, and a pill in a
  // `.cua-fb` is in computer use's alone.
  const folds = allSheets().flatMap((f) => foldContainers(f.css).map((r) => `${f.name} ${r}`));
  assert.deepEqual(
    folds,
    ["thread/cua-preview.css .cua-fold:not(.lsp){container-type:inline-size}", "thread/cua-preview.css .cua-fold.lsp{container-type:inline-size}"],
    "each fold's one container rule, under no at-rule",
  );
  const fb = (f) => src(`thread/${f}`).match(/<button type="button" class="cua-fb"[\s\S]*?<\/button>/g) ?? [];
  assert.deepEqual([fb("CuaPreview.tsx").length, fb("LiveSessionPreview.tsx").length], [1, 1], "each fold's button");
  assert.match(fb("CuaPreview.tsx")[0], /\{pillEl\(\)\}/);
  assert.doesNotMatch(fb("LiveSessionPreview.tsx")[0], /pill|failedEl/i, "a live session's fold (`.lsp`) keeps its pill out of its button");
  // What is inside `.asx` is skipped because that is the Assistant's `<main>` alone, which no thread draws and which
  // draws no thread's pane or lineage.
  const code = readdirSync(resolve(here, "../src"), { recursive: true }).map((f) => String(f).split("\\").join("/")).filter((f) => /(?<!\.test)\.tsx?$/.test(f)).map((name) => ({ name, text: src(name) }));
  assert.deepEqual(
    code.flatMap((f) => f.text.split("\n").filter((l) => /(?<![\w.-])asx(?![\w-])/.test(l)).map((l) => `${f.name} ${l.trim().match(/^<\w+/)?.[0] ?? l.trim()}`)),
    ["assistant/Assistant.tsx <main"],
    "`asx` is written once, on the Assistant's `<main>`",
  );
  for (const f of code) {
    if (f.name.startsWith("thread/")) assert.doesNotMatch(f.text, /assistant\/Assistant"/, `${f.name} draws no Assistant screen`);
    if (f.name.startsWith("assistant/")) assert.doesNotMatch(f.text, /thread\/(?:Thread|Lineage\w*)"/, `${f.name} draws no thread's pane or lineage`);
  }
  // Nor through anything it loads, however far (`assistant/Lines.tsx` > `shell/SplitWorkspace.tsx` > `thread/Thread.tsx`).
  const ts = (await import("typescript")).default;
  const files = new Map(code.map((f) => [f.name, f.text]));
  assert.deepEqual(loadedFrom(ts, "assistant/Assistant.tsx", files).lost, [], "every import on the way is followed");
  assert.deepEqual(waysToPane(ts, "assistant/Assistant.tsx", files), [], "the Assistant's screen loads no thread's pane or lineage, itself or through another");
  // The app does, by `import()`: the walk finds each one, under the names it is asked for.
  assert.deepEqual(
    waysToPane(ts, "App.tsx", files).map((w) => w.split(" > ").at(-1)).sort(),
    ["shell/SplitWorkspace.tsx", "thread/Lineage.tsx", "thread/LineageRow.tsx", "thread/LineageScreen.tsx", "thread/Thread.tsx"],
    "the sources that draw a thread's pane or its lineage",
  );
  // Its rows read its own containers, `.adp` in the open pane and `.asx` anywhere else: each is one at every width, under
  // no at-rule, and no sheet takes it back.
  const sheet = cssRules(stripCss(src("design/assistant.css")));
  for (const own of [".asx", ".adp"])
    assert.ok(
      sheet.some((r) => r.ctx.length === 0 && selItems(r.sel).includes(own) && containerDecls(r).some(isSize)),
      `assistant.css makes \`${own}\` an inline-size container, under no at-rule: without it THREAD.skip's \`.asx\` goes`,
    );
  assert.deepEqual(allSheets().flatMap((f) => assistantResets(f.css).map((r) => `${f.name} ${r}`)), [], "no rule makes `.asx` or `.adp` no size container");
  // Each dead entry still names a rule there is (one gone is taken off the list), and what makes it dead still holds.
  const all = unnamedQueries({ ...THREAD, dead: [] }).found;
  for (const d of THREAD.dead) assert.ok(all.includes(d), `${d} is still there`);
  // board9a's own `.ag>:not(.hd){margin-left:0}` at every width: after the step, in its @scope, under no @container or
  // @media (so it wins at the same specificity whatever the width).
  const b9 = cssRules(stripCss(src("design/board9a.css")));
  const agStep = b9.findIndex((r) => r.ctx.some((a) => a.startsWith("@container")) && selItems(r.sel).includes(".ag>:not(.hd)"));
  assert.ok(agStep >= 0, "board9a's `.ag>:not(.hd)` step");
  const agScope = b9[agStep].ctx.filter((a) => !a.startsWith("@container"));
  assert.ok(agScope.length === 1 && agScope[0].startsWith("@scope"), `the step sits in one @scope alone: ${J(b9[agStep].ctx)}`);
  const agAll = b9.findIndex((r, i) => i > agStep && J(r.ctx) === J(agScope) && selItems(r.sel).includes(".ag>:not(.hd)") && declKey(r.decl) === "margin-left:0");
  assert.ok(agAll > agStep, "board9a's `.ag>:not(.hd){margin-left:0}`, after the step, in its @scope, under no @container or @media");
  assert.match(stripCss(src("design/mobile-composer-fixes.css")), /\.bd form\.comp \.comp-t>\.tools\{display:inline-flex[;}]/, "the composer's tools at every width");
  const comp = src("thread/Composer.tsx");
  assert.match(comp, /<div class="comp-t comp-bar">\s*<span class="tools">/, "a thread's `.tools`: the composer's, right in `.comp-t`");
  for (const f of readdirSync(resolve(here, "../src/thread"), { recursive: true }).map(String).filter((f) => f.endsWith(".tsx"))) {
    const tsx = readFileSync(resolve(here, "../src/thread", f), "utf8");
    assert.doesNotMatch(tsx, /class(?:List)?=\{?["'`][^"'`]*(?<![\w-])chips(?![\w-])/, `thread/${f} draws no .chips`);
    if (f !== "Composer.tsx") assert.doesNotMatch(tsx, /class(?:List)?=\{?["'`][^"'`]*(?<![\w-])tools(?![\w-])/, `thread/${f} draws no .tools (the composer's alone)`);
  }
});

test("the thread ratchet catches a step on any of the pane's parts that has no twin, and passes it once it has one", () => {
  const sheets = allSheets();
  const probe = (name, css) => unnamedQueries({ ...THREAD, files: [...sheets, { name, css }] }).missing.filter((m) => m.startsWith(`${name} `));
  // Today's sheets: none missing (the test above), so whatever the probe adds is its own.
  for (const [name, css] of [
    ["design/zz-probe.css", "@container (max-width:500px){.msgs .msg{gap:0}}"],
    ["design/zz-probe.css", "@container (max-width:500px){.lsw{gap:0}}"],
    ["design/zz-probe.css", "@container (max-width:500px){.th .me-up>b{gap:0}}"],
    ["design/zz-probe.css", "@container (max-width:500px){.bd form.comp .rte{padding:0}}"],
    ["design/zz-probe.css", "@container (min-width:600px){.desk-st{display:none}}"],
    ["design/zz-probe.css", "@container (max-width:460px){.tf-bar>.tf-n{display:none}}"],
    ["design/zz-probe.css", "@container (max-width:520px){.thh .th-title-tx{font-size:14px}}"],
    ["design/zz-probe.css", "@container (max-width:520px){.phn .ag-tl{gap:0}}"],
    ["design/thread-zz.css", "@container (max-width:500px){.anything{gap:0}}"],
    ["thread/zz/probe.css", "@container (width < 500px){.whatever>b{gap:0}}"],
    ["design/zz-probe.css", "@container th (max-width:500px){.msgs{gap:0}}"],
    ["design/zz-probe.css", "@media (pointer:coarse){@container (max-width:500px){.cmp-up{gap:0}}}"],
    ["design/zz-probe.css", "@container not (max-width:500px){.msgs{gap:0}}"],
    ["design/zz-probe.css", "@container th not (max-width:500px){.msgs{gap:0}}"],
    ["design/zz-probe.css", ".msgs{@container (max-width:500px){gap:0}}"],
    ["design/zz-probe.css", "@container (max-width:500px){.bd{.msgs{gap:0}}}"],
    ["design/zz-probe.css", "@container (max-width:500px){.msgs{@starting-style{opacity:0}}}"],
    ["design/zz-probe.css", "@container(max-width:500px){.msgs{gap:0}}"],
    // Nested under a list, an exempt parent exempts itself alone, wherever the `&` stands.
    ...[".ask .msg,.msgs{&:hover{gap:0}}", ".s10h .msgs,.msgs{&:hover{gap:0}}", ".msgs,.ask .msg{&:hover{gap:0}}", ".ask .msg,.msgs{.q &{gap:0}}"].map((css) => ["design/zz-probe.css", `@container (max-width:500px){${css}}`]),
    // `.lsp-big` itself, its siblings, what is not in it, and another class: all read the pane.
    ...[
      ".lsp-big",
      ".lsp-big[data-foo]",
      ".lsp-big:not(.a .b)",
      ".lsp-big:not(:is(.a) .b)",
      ".lsp-big + .cua-hd",
      ".lsp-big ~ .cua-hd",
      ".lsp-big+.cua-hd>.cua-h",
      ".lsp-big  +  .cua-hd",
      ":not(.lsp-big)>.cua-hd",
      ":not(.lsp-big .cua-hd)>.cua-h",
      ".cua:has(.lsp-big>.cua-hd)",
      ".lsp-big-other>.cua-hd",
      // The same by its other name, `.cua-take`.
      ".cua-take",
      ".cua-take[data-driving]",
      ".cua-take + .cua-hd",
      ".cua-take ~ .cua-hd",
      ":not(.cua-take)>.cua-hd",
      ".cua:has(.cua-take>.cua-hd)",
      ".cua-take-other>.cua-hd",
      // Either fold itself (no element is its own container), its sibling, a fold not said which, and a button with no pill.
      ".cua-fold:not(.lsp)",
      ".cua-fold:not(.lsp)+.cua-hd",
      ".cua-fold.lsp",
      ".cua-fold.lsp+.cua-hd",
      ".cua-fold.lsp-other>.cua-fh",
      ".cua-fold>.cua-fh",
      ".cua-fb:has(>.cua-pill)",
      ".cua-fb>.ic",
      // Beside the Assistant's screen, or only naming it.
      ".asx+.th",
      ".asx ~ .th .lnr",
      ":not(.asx)>.lnr",
      ".bd:not(.asx .x) .lnr",
      ".asx-other .lnr",
      ".lnr",
    ].map((sel) => ["thread/zz/probe.css", `@container (max-width:520px){${sel}{padding:0}}`]),
  ])
    assert.equal(probe(name, css).length, 1, `${name}: ${css} is caught`);
  // A twin in a hand-owned sheet (same selector with the step on the pane, same declarations and @media) passes it.
  const twinned = "@container (max-width:500px){.msgs .msg{gap:0}}\n:where(.bd .app.r27>.th[data-pw~=\"le500\"]) .msgs .msg{gap:0}";
  assert.deepEqual(probe("design/zz-probe.css", twinned), [], "twinned");
  // Not the pane's: another screen's parts, an ask's, a scope that stops at the pane, a named query of another's.
  for (const css of [
    "@container (max-width:500px){.pri-mv{gap:0}}",
    "@container (max-width:500px){.msgs:where(.s10e, .s10e *){gap:0}}",
    "@container (max-width:500px){.ask .msg{gap:0}}",
    "@container (max-width:559px){.asx .lnr,.asx .lnr>.lnk,.bd .app.r27>.main.asx:not(.aphn) > .lns{gap:0}}",
    "@scope (.bd) to (.th){@container (max-width:500px){.msgs{gap:0}}}",
    "@container um-needs (max-width:500px){.msgs{gap:0}}",
    "@container um-needs not (max-width:500px){.msgs{gap:0}}",
    "@container not style(--x:1){.msgs{gap:0}}",
    "@container (max-width:500px){.lsp-big>.a,.x{&:hover{gap:0}}}",
    "@container (max-width:500px){.sys-thing-not-in-thread-x{gap:0}}".replace(".sys-", ".xsys-"),
  ])
    assert.deepEqual(probe("design/zz-probe.css", css), [], `${css} is not the pane's`);
  // Nor is what is inside an enlarged live session: it reads `.lsp-big`, its own container.
  for (const sel of [".lsp-big>.cua-hd", ".lsp-big .cua-hd", ".lsp-big[data-foo] > .cua-hd", ".th .lsp-big:not(.a, :is(.b))>.cua-hd", ".lsp-big>.cua-hd + .cua-pic"])
    assert.deepEqual(probe("thread/zz/probe.css", `@container (max-width:520px){${sel}{padding:0}}`), [], `${sel} reads .lsp-big`);
  for (const q of ["(max-width:520px)", "(max-width:340px)"])
    for (const sel of [".cua-take>.cua-hd", ".cua-take .cua-tools>.btn", ".cua-take[data-driving] > .cua-hd"])
      assert.deepEqual(probe("thread/zz/probe.css", `@container ${q}{${sel}{padding:0}}`), [], `${sel} reads .lsp-big, ${q}`);
  for (const sel of [".cua-fold:not(.lsp)>.cua-fh", ".cua-fold:not(.lsp) .cua-stop", ".cua-fold.lsp>.cua-fh>.cua-fb>.ic", ".cua-fold.lsp .cua-fh", ".cua-fb:has(>.cua-pill)>.ic"])
    assert.deepEqual(probe("thread/zz/probe.css", `@container (max-width:327px){${sel}{padding:0}}`), [], `${sel} reads the fold`);
  // That container answers an unnamed query of the width alone, however it is written. Asked another's name, or anything
  // but the width, what is inside it is caught as the pane's.
  const inside = (q) => probe("thread/zz/probe.css", `@container ${q}{.lsp-big>.cua-hd,.cua-take>.cua-hd,.th .ask .msg,.th .dlv .msg{padding:0}}`);
  for (const q of ["(max-width:520px)", "(width < 520px)", "(300px <= width < 520px)", "(min-width:300px) and (max-width:520px)", "(max-inline-size:32.5rem)", "(max-width:calc(10px + 2em))", "not (max-width:520px)"])
    assert.deepEqual(inside(q), [], `${q} reads their own container`);
  for (const q of ["th (max-width:520px)", "(max-height:400px)", "(height < 400px)", "(orientation:landscape)", "(min-aspect-ratio:1/1)", "(max-width:520px) and (max-height:400px)", "not (max-height:400px)", "th not (max-width:520px)"])
    assert.equal(inside(q).length, 4, `${q} never reads their own container`);
  // Another screen's parts are drawn in no thread, whatever the query.
  assert.deepEqual(probe("design/zz-probe.css", "@container th (max-height:400px){.th:where(.s10h) .msgs{gap:0}}"), [], "Home's, not a thread's");
  // In a list, each selector stands alone: the one that is `.lsp-big` itself is still caught.
  assert.equal(probe("thread/zz/probe.css", "@container (max-width:520px){.lsp-big>.cua-hd,.lsp-big{padding:0}}").length, 1, "a list exempts only what is inside");
});

test("the walk from the Assistant finds a thread's pane however far, by any import that loads it, and no type's", async () => {
  const ts = (await import("typescript")).default;
  const ways = (lines, more = {}) =>
    waysToPane(ts, "assistant/Assistant.tsx", new Map(Object.entries({ "assistant/Assistant.tsx": 'import { Lines } from "./Lines";', "assistant/Lines.tsx": lines, "shell/SplitWorkspace.tsx": "", "thread/Thread.tsx": "", "thread/LineageRow.tsx": "", ...more })));
  const split = ["assistant/Assistant.tsx > assistant/Lines.tsx > shell/SplitWorkspace.tsx"];
  for (const l of [
    'import { SplitWorkspace } from "../shell/SplitWorkspace";',
    'import {\n  type A,\n  SplitWorkspace,\n} from "../shell/SplitWorkspace";',
    'import Split, { type A } from "../shell/SplitWorkspace";',
    'import * as s from "../shell/SplitWorkspace";',
    'import "../shell/SplitWorkspace";',
    'export { SplitWorkspace } from "../shell/SplitWorkspace";',
    'export * from "../shell/SplitWorkspace.js";',
    'const S = later(() => import("../shell/SplitWorkspace"), "S");',
    "const S = () => <p>{import(/* later */ `../shell/SplitWorkspace`)}</p>;",
  ])
    assert.deepEqual(ways(l), split, `${l} is followed`);
  for (const l of [
    'import type { A } from "../shell/SplitWorkspace";',
    'import { type A, type B } from "../shell/SplitWorkspace";',
    'export type { A } from "../shell/SplitWorkspace";',
    'type A = import("../shell/SplitWorkspace").A;',
    '// import("../shell/SplitWorkspace")\nconst a = \'import "../shell/SplitWorkspace"\';',
    'import { a } from "../shell/SplitWorkspaceKeys";',
  ])
    assert.deepEqual(ways(l, { "shell/SplitWorkspaceKeys.ts": "" }), [], `${l} loads none`);
  // Through a folder's index, and round a loop.
  assert.deepEqual(
    ways('import "../kit";', { "kit/index.ts": 'export * from "./deep";', "kit/deep.ts": 'import "../assistant/Lines"; import("../thread/LineageRow");' }),
    ["assistant/Assistant.tsx > assistant/Lines.tsx > kit/index.ts > kit/deep.ts > thread/LineageRow.tsx"],
  );
  assert.deepEqual(loadedFrom(ts, "a.ts", new Map([["a.ts", 'import "./gone"; import "./gone.css"; import "./design/assistant.css"; import "solid-js";']])).lost, ["a.ts ./gone", "a.ts ./gone.css"], "an import that names no file is said");
});

test("a rule that makes the Assistant's `.asx` or `.adp` no size container is caught, and another screen's is not", () => {
  const tsx = src("assistant/Assistant.tsx");
  const main = tsx.match(/<main [^>]*?class=\{\{([^}]*)\}\}/)?.[1] ?? "";
  assert.equal([...main.matchAll(/(\w+):/g)].map((m) => m[1]).join(" "), ASSISTANT[0], "its `<main>`'s classes, as the check reads them");
  assert.ok(tsx.includes(`<section class="${ASSISTANT[1]}"`), "its open pane's, as the check reads them");
  for (const css of [".asx{container:none}", ".asx{container-type:normal}", ".bd .app.r27>.main.asx{container:pane}", ".asx.aphn{all:unset}", ".main{container:none}", ".x,.adp{container:none}", "@media (pointer:coarse){.asx .adp{container-type:normal}}", ".asx{.adp{all:unset}}"])
    assert.equal(assistantResets(css).length, 1, `${css} is caught`);
  for (const css of [".asx{container:asx/inline-size}", ".main.asx{container-name:pane mn main asx}", ".main.akn{container:none}", ".asx .alp{container:none}", ".adp>.adh{all:unset}", ".adp::before{all:unset}", ".main:not(.asx){container:none}"])
    assert.deepEqual(assistantResets(css), [], `${css} is not`);
});

test("a rule that makes `.lsp-big` no size container is caught by any of its classes, in a list, nested, and by `all`", () => {
  assert.ok(src("thread/LiveSessionPreview.tsx").includes(`class="${LSP_BIGS[0]}"`), "a live session's classes, as the check reads them");
  assert.ok(src("thread/CuaPreview.tsx").includes(`"${LSP_BIGS[1]}"`), "a picture's that can be taken over, as the check reads them");
  // `.cua-take` stands for `.lsp-big` in THREAD.own: no source writes it without, and one file alone writes it.
  const tsx = readdirSync(resolve(here, "../src"), { recursive: true }).map(String).filter((f) => f.endsWith(".tsx")).map((f) => ({ name: f.split("\\").join("/"), text: readFileSync(resolve(here, "../src", f), "utf8") }));
  assert.deepEqual(tsx.flatMap((f) => takeStrays(f.text).map((l) => `${f.name} ${l}`)), [], "no `cua-take` is written without `lsp-big`");
  assert.deepEqual(tsx.filter((f) => f.text.includes(`"${LSP_BIGS[1]}"`)).map((f) => f.name), ["thread/CuaPreview.tsx"], "the one file that writes it");
  for (const l of ['class="cua-take"', 'class="cua-big cua-take"', 'class={on() ? "cua-big lsp-big cua-take" : "cua-big cua-take"}', 'classList={{ "cua-take": on() }}', "class={`cua-big ${on() ? 'cua-take' : ''}`}"])
    assert.equal(takeStrays(`<div\n  ${l}\n>`).length, 1, `${l} is caught`);
  for (const l of ['class={on() ? "cua-big lsp-big cua-take" : "cua-big"}', 'el.closest(".cua-take")', 'class="cua-take-other"'])
    assert.deepEqual(takeStrays(l), [], `${l} is not`);
  for (const css of [
    ".lsp-big{container:none}",
    ".lsp-big{container-type:normal}",
    ".lsp-big{container:view}",
    ".th .lsp-big[data-x]{container-type:normal}",
    ":is(.lsp-big,.cua-big){container:none}",
    ":is(.lsp-big, .cua-big){container:none}",
    ":is(.lsp-big, .other){container:none}",
    ":is( .lsp-big , .other ){container:none}",
    ":where(.other,\n  .lsp-big){container:none}",
    ".cua-big{container:none}",
    ".cua-big:not([style]){container-type:normal}",
    ".lsp-big{all:unset}",
    ".cua-big{color:red;all:initial}",
    "@media (pointer:coarse){.x,.cua-big{container:none}}",
    ":is(.lsp-big,.a .b){container:none}",
    ":is(.a .b, .th .lsp-big)[data-x]{container:none}",
    ".cua-big:not(.th .lsp-big){container:none}",
    ".cua-big:not(.lsp-big[data-x]){container:none}",
    ".lsp-big:is(:hover,:focus-within){container:none}",
    ".lsp-big{ALL:unset}",
    ".lsp-big{Container-Type:normal}",
    "[class~=cua-big]{container:none}",
    '.th>[class~="lsp-big"]{all:unset}',
    "[class*='lsp-']{container:none}",
    '[class="CUA-BIG LSP-BIG" i]{container:none}',
    // A picture's that can be taken over, by `.cua-take`; and a live session's, by what leaves that one out.
    ".cua-take{container:none}",
    ".cua-take{all:unset}",
    "[class~=cua-take]{container-type:normal}",
    ".cua-big:not(.cua-take){container:none}",
    // Nested, with `&` or without, in a list, in an at-rule, two deep.
    ".th{.lsp-big{container:none}}",
    ".th{color:red;>.lsp-big{container:none}gap:0}",
    ".lsp-big{&[data-x]{container:none}}",
    ".lsp-big{.th &{container:none}}",
    ".lsp-big{&:hover{color:red}container:none}",
    ".lsp-big{@media (pointer:coarse){all:unset}}",
    ".x,.lsp-big{&:hover{container:none}}",
    ".bd{.th{&>.cua-big{container-type:normal}}}",
  ])
    assert.equal(lspBigResets(css).length, 1, `${css} is caught`);
  for (const css of [
    ".lsp-big{container-type:inline-size}",
    ".cua-big{container:view/inline-size}",
    ".lsp-big>.cua-hd{container:none}",
    ":is(.lsp-big, .cua-big) .cua-hd{all:unset}",
    ".cua-pic-big{container:none}",
    ".cua:not(.lsp-big, .cua-big){container:none}",
    ".cua:has(.lsp-big, .cua-big){container:none}",
    ".lsp-big{overflow:hidden}",
    ".lsp-big::before{all:unset}",
    ".lsp-big:after{all:unset}",
    ".lsp-big::part(x):hover{all:unset}",
    ".cua-big:not(.lsp-big){container:none}",
    ".cua-take>.cua-hd{container:none}",
    ".cua-big:not(.x, [class~=lsp-big]){container:none}",
    "[class=cua-big]{container:none}",
    "[class~=lsp-bigger]{container:none}",
    "[data-class~=lsp-big]{container:none}",
    ":is(.lsp-big .a,.b){container:none}",
    ".lsp-big{CONTAINER-TYPE:INLINE-SIZE}",
    ".lsp-big{.cua-hd{all:unset}}",
    ".lsp-big{&::before{all:unset}}",
    ".lsp-big{&>.cua-hd,& .cua-pic{container:none}}",
  ])
    assert.deepEqual(lspBigResets(css), [], `${css} is not`);
});

test("a rule that says whether a fold, computer use's or a live session's, is a container is caught by any of its classes", () => {
  for (const [i, f] of ["CuaPreview.tsx", "LiveSessionPreview.tsx"].entries()) assert.ok(src(`thread/${f}`).includes(`class="${FOLDS[i]}"`), `${f}: the fold's classes, as the check reads them`);
  for (const css of [
    ".cua-fold{container:none}",
    ".cua{container:none}",
    ".cua{color:red;all:unset}",
    ".th .cua[data-open]{container-type:normal}",
    ".cua:not(.cua-pv,.cua-bar){container-type:normal}",
    ":is(.cua, .x){container:none}",
    "@media (pointer:coarse){.x,.cua{container:none}}",
    // A live session's, by `.lsp` too.
    ".lsp{container:none}",
    ".bd .th .lsp{container:none}",
    ".th .lsp[data-open]{container-type:normal}",
    ".cua.lsp{all:unset}",
    ".lsp:not(.cua-pv,.cua-bar){container:none}",
    ":is(.lsp,.x)[data-open]{container:none}",
    ":is(.cua-pv,.cua-fold).lsp{container:none}",
    "[class~=lsp]{container:none}",
    ".th{.lsp{container:none}}",
    "@media (pointer:coarse){.x,.lsp{container:none}}",
    "@starting-style{.lsp{container:none}}",
  ])
    assert.equal(foldContainers(css).length, 1, `${css} is caught`);
  for (const css of [".cua-pv{container:none}", ".cua>.cua-hd{container:none}", ".cua-fold .cua-fh{all:unset}", ".cua-fh:not(.cua){container:none}", ".cua{overflow:hidden}",
    // The card and the bar of a live session, what is in it, and another class.
    ".cua-pv.lsp{container:none}", ".th .cua-bar.lsp{container-type:normal}", ":is(.cua-pv,.cua-bar).lsp{container:none}", ".cua.cua-pv.lsp[data-form]{all:unset}",
    ".lsp>.lsp-stage{container-type:inline-size}", ".lsp .cua-pic{container:none}", ".lsp-big{container:none}", ".lsp-stage{container:none}", ".lsp:not(.cua-fold){container:none}", ".lsp::before{all:unset}"])
    assert.deepEqual(foldContainers(css), [], `${css} is not`);
});

test("paneTokens reads a content box as the queries it stands for did", async () => {
  const { PANE_TOKENS } = { PANE_TOKENS: JSON.parse(src("shell/viewport.ts").match(/export const PANE_TOKENS = (\[[^\]]*\])/)[1]) };
  // The same rule as viewport.ts `paneTokens`, held to the queries' own edges.
  const holds = (t, w) => { const n = Number(t.slice(2)); const op = t.slice(0, 2); return op === "lt" ? w < n : op === "le" ? w <= n : op === "gt" ? w > n : w >= n; };
  const vp = src("shell/viewport.ts");
  const body = vp.match(/export function paneTokens\(w: number\): string \{([\s\S]*?)\n\}/)[1];
  assert.match(body, /op === "lt" \? w < n : op === "le" \? w <= n : op === "gt" \? w > n : w >= n/);
  assert.equal(holds("le520", 520), true);
  assert.equal(holds("le520", 520.02), false);
  assert.equal(holds("ge640", 639.98), false, "the rule's `ge` edge, for a step added later");
  assert.equal(holds("ge640", 640), true);
  assert.equal(holds("lt212", 211.98), true);
  assert.equal(holds("lt212", 212), false);
  // The thread pane's two (le460, le520) and the head's four (#45478 took the count's four, and Back at every width the two at 244).
  assert.ok(PANE_TOKENS.length >= 8);
});

test("beside a sidebar Inbox's pane and its list are no query containers: every step read from them has a token twin", () => {
  // Two nested containers (the pane, `pane mn main`, and its list, `um-needs`), each restyled whole by WebKit on every
  // frame of a drag: 21-33 ms a frame on Inbox against 8 without them (itm_01MABD430GWDPC81YJH8SYYW1D).
  const focus = src("design/asks-focus.css");
  const ints = src("design/integrations.css");
  const vp = src("shell/viewport.ts");
  const list = JSON.parse(vp.match(/export const PANE_TOKENS = (\[[^\]]*\])/)[1]);
  assert.match(focus, /\.bd \.app\.r27:not\(\.phn\)>\.main\.akn,\.bd \.app\.r27:not\(\.phn\)>\.main\.akn>\.akn-l\{container:none;contain:inline-size style\}/);
  // watchPane marks Inbox's pane and its list, and no other main pane.
  const watch = vp.slice(vp.indexOf("export function watchPane"));
  assert.match(watch, /if \(el\.classList\.contains\("main"\) && !el\.classList\.contains\("akn"\)\) return;/);
  assert.match(watch, /app\.querySelector\(":scope > \.main\.akn:not\(\[hidden\]\) > \.akn-l"\)/);
  // Each um-needs rule's every selector has a twin beside its block (right after it, or right before it where the block
  // must be followed at once by another), reading the list's token for that step, in any sheet of the app: a um-needs
  // block with no twin would be dead beside a sidebar (Review 1 of itm_01MABD430GWDPC81YJH8SYYW1D).
  const STEP = { "(min-width:900px)": ["ge900"], "(max-width:639.98px)": ["le639.98"], "(min-width: 640px) and (max-width: 899.98px)": ["ge640", "le899.98"] };
  const flat = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ").replace(/ ?([{}>,]) ?/g, "$1");
  // The step goes on the selector's subject, before any pseudo-element: `X::before:where(…)` is no selector at all
  // (Selectors 4, §3.6.3), so a twin written so would be dropped whole. The legacy one-colon forms (`:before`, `:after`,
  // `:first-line`, `:first-letter`) are pseudo-elements too, and the app's sheets still write them.
  const PSEUDO = /^(?:::|:(?:before|after|first-line|first-letter)(?![\w-]))/;
  const twinOf = (sel, pw) => {
    const where = `:where(.app.r27:not(.phn)>.main.akn>.akn-l${pw} *)`;
    let d = 0;
    for (let i = 0; i < sel.length; i++) {
      if ("([".includes(sel[i])) d++;
      else if (")]".includes(sel[i])) d--;
      else if (d === 0 && PSEUDO.test(sel.slice(i))) return sel.slice(0, i) + where + sel.slice(i);
    }
    return sel + where;
  };
  assert.equal(twinOf(".a+.b::before", ""), ".a+.b:where(.app.r27:not(.phn)>.main.akn>.akn-l *)::before");
  assert.equal(twinOf(".a:is(.b,.c)", ""), ".a:is(.b,.c):where(.app.r27:not(.phn)>.main.akn>.akn-l *)");
  assert.equal(twinOf(".a+.b:before", ""), ".a+.b:where(.app.r27:not(.phn)>.main.akn>.akn-l *):before");
  assert.equal(twinOf(".a:first-letter", ""), ".a:where(.app.r27:not(.phn)>.main.akn>.akn-l *):first-letter");
  assert.equal(twinOf(".a:not(:hover)", ""), ".a:not(:hover):where(.app.r27:not(.phn)>.main.akn>.akn-l *)");
  // A pseudo-element, two colons or one, followed later by `:where(`: the step after it, the form that is no selector.
  const AFTER_PSEUDO = /(?:::[\w-]+|:(?:before|after|first-line|first-letter)(?![\w-]))[^,]*:where\(/;
  const UM_NEEDS = /@container um-needs ?((?:not ?)?\([^{]*\))\{((?:[^{}]*\{[^}]*\})*)\}/g;
  // A negated step is read too, and is none the twins know: it fails below rather than pass unread.
  assert.deepEqual([...flat("@container um-needs not (max-width: 500px) { .a { gap: 0 } }").matchAll(UM_NEEDS)].map((m) => m[1]), ["not (max-width: 500px)"]);
  let blocks = 0, sels = 0;
  const where = new Set();
  for (const sheet of allSheets()) {
    const f = flat(sheet.css);
    for (const m of f.matchAll(UM_NEEDS)) {
      const cond = Object.keys(STEP).find((k) => flat(k) === flat(m[1]));
      assert.ok(cond, `${sheet.name}: a step the twins know: ${m[1]}`);
      assert.ok(!GENERATED.test(sheet.css), `${sheet.name}: a um-needs block in a hand-owned sheet, where its twin can stand`);
      const pw = STEP[cond].map((t) => `[data-pw~="${t}"]`).join("");
      for (const t of STEP[cond]) assert.ok(list.includes(t), `${t} is written by watchPane`);
      let twins = "";
      for (const r of m[2].matchAll(/([^{}]+)\{([^}]*)\}/g)) {
        const tw = selItems(r[1]).map((sel) => twinOf(sel, pw));
        for (const t of tw) assert.ok(!AFTER_PSEUDO.test(t), `${t}: the step before the pseudo-element`);
        twins += `${tw.join(",")}{${r[2]}}`;
        sels += tw.length;
      }
      assert.ok(f.includes(m[0] + twins) || f.includes(twins + m[0]), `${sheet.name} ${cond}: its twins, in its order, beside it:\n${twins}`);
      where.add(sheet.name);
      blocks++;
    }
  }
  assert.equal(blocks, 6, "the 6 um-needs blocks: the rows' and the notices' at 900 and 639.98px, a request row's 640-899px, and a finger's Dismiss on a wide notice row (900px, in its pointer's @media, #41263)");
  assert.equal(sels, 23, "and their 23 selectors, a right-to-left notice's preview <bdi> among them (what waits on an ask stands in its title: no step of its own)");
  assert.deepEqual([...where].sort(), ["design/asks-focus.css", "design/integrations.css"]);
  // No token rule of any sheet puts its step after a pseudo-element, where it would void the rule.
  for (const sheet of allSheets())
    for (const r of stripCss(sheet.css).matchAll(/([^{};]+)\{[^{}]*\}/g))
      for (const it of selItems(r[1])) if (it.includes("data-pw")) assert.ok(!AFTER_PSEUDO.test(it), `${sheet.name}: ${it}`);
  // The kit's unnamed 600px step for its rows (board9c.css, pulled whole) has its twin here, in board9c's own @scope:
  // read from the list's tokens inside the list, the pane's outside it.
  const b9 = flat(src("design/board9c.css"));
  const kit = [...b9.matchAll(/@container \(min-width:600px\)\{((?:[^{}]*\{[^}]*\})*)\}/g)].map((m) => m[1]).find((k) => k.startsWith(".ar{grid-template-columns"));
  const scoped = flat(focus).match(/@scope \(\.bd\) to \(\.th,\.s10h,\.s10e,\.s10g\) ?\{((?:[^{}]*\{[^}]*\})*)\}/)[1];
  let n = 0;
  for (const r of kit.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
    assert.ok(scoped.includes(`${r[1]}:where(.app.r27:not(.phn)>.main.akn>.akn-l[data-pw~="ge600"] *){${r[2]}}`), `${r[1]} in the list`);
    assert.ok(scoped.includes(`${r[1]}:where(.app.r27:not(.phn)>.main.akn[data-pw~="ge600"] *):not(:where(.akn-l,.akn-l *)){${r[2]}}`), `${r[1]} in the pane, outside the list`);
    n++;
  }
  assert.equal(n, 7, "the kit's 7 rules at 600px");
  assert.ok(list.includes("ge600"));
});

/** What Inbox's breakpoint ratchet counts as Inbox's (below). */
const INBOX = {
  // `.akn-*`, `.akr-*` and `.akno-*` are Inbox's too (`.akno-w`, `.akno-t`, `.akno-face`, `.akr-an`, `.akr-at`).
  parts: /(^|[\s>+~(])\.(?:(?:akn|akr|akno)(?:-[\w-]+)?|akrl|um-int-rq|ar|l2|bn)(?![\w-])/,
  // Rules qualified by another screen or an outcome's row: none is drawn in Inbox (the Work, Home and settings screens
  // are `.s10*`; a thread `.th`; outcomes' rows `.ot`).
  skip: /\.(s10e|s10h|s10g|s10m|th|ot)(?![\w-])/,
  // An ask's and a deliverable's parts read their own containers, which answer a query of the width alone, as in THREAD.
  own: /\.(?:ask|dlv)(?![\w-])/,
  // A scope that stops at the pane (board9a's `@scope (…) to (.main)`) reaches nothing in it.
  shut: [".main", ".akn", ".akn-l"],
  // Drawn in no state of Inbox (the census of Review 1): a pal's words in `.pal-l1` (Inbox's titles sit in `.l1.akr-t`),
  // and board9c's `.rr` row, which Inbox never draws.
  dead: ["design/r5d-pals-desk.css .ar .pal-l1>.pal-t", "design/board9c.css .rr .l2"],
};

test("Inbox's breakpoint beside a sidebar is a token: no unnamed container query on its parts goes without one", () => {
  // Beside a sidebar Inbox's pane (`.main.akn`) and its list (`.akn-l`) are no query containers (asks-focus.css): an
  // unnamed `@container` rule written for a row of Inbox finds no container there and never applies on a desktop, an
  // iPad or a PWA, while still working on a phone. Each needs its twin read from the tokens, in a hand-owned sheet
  // (Review 1 of itm_01MABD430GWDPC81YJH8SYYW1D, P2-1). How: wiki engineering/pane-breakpoint-tokens.
  const { found, missing } = unnamedQueries(INBOX);
  // board9c's kit rows at 600px (`.ar`, `.ar .l2`, `.ar .bn`), twinned in asks-focus.css's copy of its scope.
  for (const s of [".ar", ".ar .l2", ".ar .bn"]) assert.ok(found.includes(`design/board9c.css ${s}`), `${s} is found: ${J(found)}`);
  assert.deepEqual(missing, [], "each has a token twin in a hand-owned sheet: same selector, declarations, @scope and @media");
  // Each dead entry still names a rule there is: one gone is taken off the list.
  const all = unnamedQueries({ ...INBOX, dead: [] }).found;
  for (const d of INBOX.dead) assert.ok(all.includes(d), `${d} is still there`);
});

test("the Inbox ratchet passes an ask's and a deliverable's parts for a query of the width alone, and no other", () => {
  const sheets = allSheets();
  const probe = (css) => unnamedQueries({ ...INBOX, files: [...sheets, { name: "design/zz-probe.css", css }] }).missing.filter((m) => m.startsWith("design/zz-probe.css "));
  const row = (q) => probe(`@container ${q}{.ask .ar,.dlv .l2{gap:0}}`);
  for (const q of ["(max-width:500px)", "(300px <= width < 500px)", "not (max-width:500px)"]) assert.deepEqual(row(q), [], `${q} reads their own container`);
  for (const q of ["(max-height:400px)", "(orientation:landscape)", "not (max-height:400px)", "(max-width:500px) and (max-height:400px)"]) assert.equal(row(q).length, 2, `${q} never reads their own container`);
  for (const q of ["(max-width:500px)", "not (max-width:500px)"]) assert.equal(probe(`@container ${q}{.akn-l .ar{gap:0}}`).length, 1, `${q} on Inbox's own row is caught`);
  // Nested under a list, each parent is read by itself: one that is not Inbox's, or is exempt, hides no other.
  for (const css of [".x,.ar{&:hover{gap:0}}", ".ar,.x{&:hover{gap:0}}", ".th .ar,.akn-l .ar{&:hover{gap:0}}"]) assert.equal(probe(`@container (max-width:500px){${css}}`).length, 1, `${css} is caught`);
  // Another screen's, whatever the query.
  assert.deepEqual(probe("@container (max-height:400px){.th .ar,.ot .l2{gap:0}}"), []);
});

test("a file panel's drag keeps its width once, on release, drawn once a frame, with a shield", () => {
  const tl = src("thread/ThreadLayout.tsx");
  const frame = tl.slice(tl.indexOf("export function FileFrame"), tl.indexOf("export function SearchFrame"));
  const onMove = frame.match(/const onMove = \(e: PointerEvent\) => \{[\s\S]*?\n {2}\};/)[0];
  assert.doesNotMatch(onMove, /setItem|setFileWidth\(|saveFileWidth/, "nothing kept on a move");
  assert.match(onMove, /requestAnimationFrame/);
  assert.match(frame, /pointercancel/);
  assert.match(frame, /setPointerCapture/);
  assert.match(frame, /shieldDrag\(true\)/);
  assert.doesNotMatch(frame, /<Portal>|class="sb-shield/, "the shell's one shield, never one mounted per drag");
  // Only the pointer that pressed the grip moves or ends it, heard on the window before anything under it.
  assert.match(frame, /e\.pointerId === drag\.id/);
  for (const t of ["pointermove", "pointerup", "pointercancel"]) assert.match(frame, new RegExp(`window\\.addEventListener\\("${t}", \\w+, true\\)`), t);
  for (const t of ["pointermove", "pointerup", "pointercancel"]) assert.match(frame, new RegExp(`window\\.removeEventListener\\("${t}", \\w+, true\\)`), t);
  assert.match(frame, /const shieldDrag = shieldHolder\(\)/, "its own hold on the shield");
});

test("two drags at once: a second pointer never takes over, and one drag's end never hides another's shield", () => {
  const tsx = src("shell/SidebarResize.tsx");
  const splitter = tsx.slice(tsx.indexOf("function Splitter"), tsx.indexOf("function Pull"));
  const pull = tsx.slice(tsx.indexOf("function Pull"), tsx.indexOf("export function SidebarEdges"));
  assert.match(splitter.match(/const down = [\s\S]*?\n {2}\};/)[0], /if \(active\) return;/, "the edge's press");
  assert.match(pull.match(/const down = [\s\S]*?\n {2}\};/)[0], /if \(e\.button !== 0 \|\| active\) return;/, "the strip's press");
  assert.doesNotMatch(tsx, /flush/, "no frame flushed: a release works out its own last pixel");
  assert.doesNotMatch(tsx, /releasePointerCapture/, "capture only takes");
  // The insets probe is made once and left in the page: a press never adds and takes away an element.
  assert.doesNotMatch(tsx, /probe\.remove\(\)/);
  assert.match(tsx, /if \(!probe\.isConnected\) document\.body\.append\(probe\);/);
  const ds = src("shell/dragShield.tsx");
  assert.match(ds, /export function shieldHolder\(\)/);
  assert.match(ds, /if \(shown === mine\) return;/, "each holder counts once");
  assert.match(ds, /Math\.max\(0, n \+ \(shown \? 1 : -1\)\)/, "never below none");
  assert.match(ds, /data-on=\{held\(\) > 0/);
});

// ------------------------------------------------ the strip's pull-out tab and a finger's pull (waves/active #38638)

test("a finger's pull: a tap drifts up to 14px, a 56px pull or a 28px flick opens at the kept width; a mouse's stays as it was", async () => {
  const { load } = await import("./ts.mjs");
  const R = await load("shell/sidebarResize");
  // A mouse's and a pen's slop is the click's 6px; a finger's 14px.
  assert.equal(R.CLICK_SLOP, 6);
  assert.equal(R.pullSlop("mouse"), 6);
  assert.equal(R.pullSlop("pen"), 6);
  assert.equal(R.pullSlop(undefined), 6);
  assert.equal(R.pullSlop("touch"), 14);
  // A finger let go: 56px in opens; 28px in opens only flicked (0.3px/ms); left, or short and slow, stays folded.
  assert.equal(R.touchPullOpens(56, 0), true, "a 56px pull");
  assert.equal(R.touchPullOpens(55, 0.29), false, "55px, slow");
  assert.equal(R.touchPullOpens(28, 0.3), true, "a 28px flick");
  assert.equal(R.touchPullOpens(27, 5), false, "too short to flick");
  assert.equal(R.touchPullOpens(40, 0.1), false, "40px, slow");
  assert.equal(R.touchPullOpens(-80, 2), false, "leftward");
  assert.equal(R.touchPullOpens(Number.NaN, 2), false);
  assert.equal(R.touchPullOpens(40, Number.NaN), false);
  // A finger's press that was no pull is a tap only if it stayed within 14px any way and was let go within 500ms.
  assert.equal(R.TOUCH_TAP_MAX_MS, 500);
  assert.equal(R.isTouchTap(0, 80), true);
  assert.equal(R.isTouchTap(14, 500), true, "at the edges");
  assert.equal(R.isTouchTap(10, 120), true, "a 10px drift");
  assert.equal(R.isTouchTap(14.1, 80), false, "wandered too far");
  assert.equal(R.isTouchTap(220, 300), false, "a vertical swipe");
  assert.equal(R.isTouchTap(2, 501), false, "a long press");
  assert.equal(R.isTouchTap(2, 650), false);
  assert.equal(R.isTouchTap(2, -1), false);
  assert.equal(R.isTouchTap(Number.NaN, 50), false);
  assert.equal(R.isTouchTap(2, Number.NaN), false);
  // A mouse's release is unchanged: 6px a click, a short pull snaps back, a long one opens where let go.
  assert.deepEqual(R.pullRelease(4, 10, 1440, 300), { collapsed: false, width: 300 });
  assert.deepEqual(R.pullRelease(4, 64, 1440, 300), { collapsed: true, width: 300 }, "a mouse's 60px pull stays folded");
  assert.deepEqual(R.pullRelease(4, 120, 1440, 300), { collapsed: true, width: 300 });
  assert.deepEqual(R.pullRelease(4, 452, 1440, 300), { collapsed: false, width: 400 });
  // The pull's speed, smoothed; a move with no time between keeps the last.
  const about = (a, b, what) => assert.ok(Math.abs(a - b) < 1e-9, `${what}: ${a} vs ${b}`);
  about(R.pullSpeed(0, 30, 10), 1.8, "30px in 10ms");
  assert.equal(R.pullSpeed(1, 0, 0), 1);
  assert.equal(R.pullSpeed(1, 10, -4), 1);
  about(R.pullSpeed(0, 20, 0.01), 3, "a burst's moves taken a frame apart");
  about(R.pullSpeed(1, 5, 50), 0.46, "slowing");
  // The tab follows a pull, damped, at most 18px, never left.
  assert.equal(R.pullNudge(0), 0);
  assert.equal(R.pullNudge(-30), 0);
  assert.equal(R.pullNudge(Number.NaN), 0);
  assert.ok(R.pullNudge(1) > 0 && R.pullNudge(1) < 1, "from the first pixel");
  // Growing all the way to the 140px open, then held at its stop.
  let prev = 0;
  for (const dx of [10, 28, 56, 100, 140, 400, 4000]) {
    const n = R.pullNudge(dx);
    assert.ok((dx <= 140 ? n > prev : n >= prev) && n <= R.PULL_NUDGE_MAX, `${dx}px: ${n} after ${prev}`);
    prev = n;
  }
  assert.equal(R.pullNudge(4000), R.PULL_NUDGE_MAX, "at its stop");
  assert.equal(R.PULL_NUDGE_MAX, 18);
});

test("the strip and the edge keep a touch from the swipe back: data-no-swipe-back, held by swipeBack.mayStart", async () => {
  const tsx = src("shell/SidebarResize.tsx");
  const splitter = tsx.slice(tsx.indexOf("function Splitter"), tsx.indexOf("function Pull"));
  const pull = tsx.slice(tsx.indexOf("function Pull"), tsx.indexOf("export function SidebarEdges"));
  assert.match(splitter, /class="sb-split"[\s\S]*?data-no-swipe-back=""/, "the edge");
  assert.match(pull, /class="sb-pull"[\s\S]*?data-no-swipe-back=""/, "the strip");
  // The swipe back reads the mark through `closest`: a touch on the strip, its tab or its chevron, or on the edge.
  const { load } = await import("./ts.mjs");
  const SB = await load("shell/swipeBack");
  const doc = { querySelectorAll: () => [] };
  const view = { getComputedStyle: () => ({ overflowX: "visible" }) };
  /** An element: its attributes and parent, `closest` matching a selector list by `[attr]` and `.class` alone. */
  const el = (cls, attrs = {}, parent = null) => {
    const e = {
      cls,
      attrs,
      parentElement: parent,
      scrollLeft: 0,
      scrollWidth: 0,
      clientWidth: 0,
      matches: (sel) => sel.split(",").some((one) => {
        const s1 = one.trim();
        const a = s1.match(/^\[([\w-]+)\]$/);
        if (a) return a[1] in e.attrs;
        const c = s1.match(/^\.([\w-]+)$/);
        return !!c && e.cls === c[1];
      }),
      closest: (sel) => {
        for (let n = e; n; n = n.parentElement) if (n.matches(sel)) return n;
        return null;
      },
    };
    return e;
  };
  const frame = el("app");
  const strip = el("sb-pull", { "data-no-swipe-back": "" }, frame);
  const grip = el("sb-grip", { "aria-hidden": "true" }, strip);
  const chevron = el("svg", {}, grip);
  const split = el("sb-split", { "data-no-swipe-back": "" }, frame);
  for (const x of [0, 4, 12, 22, SB.EDGE_PX]) {
    for (const [name, t] of [["strip", strip], ["tab", grip], ["chevron", chevron], ["edge", split]]) assert.equal(SB.mayStart(x, t, doc, view), false, `${name} at ${x}px`);
  }
  // Anything else at the edge still swipes back: the mark is what keeps it.
  assert.equal(SB.mayStart(10, el("sb-pull", {}, frame), doc, view), true, "an unmarked strip would have been the swipe's");
  assert.equal(SB.mayStart(10, el("row", {}, frame), doc, view), true);
});

test("the strip's pointer: a finger's tap opens at its release and its click is taken back; a mouse's click opens as before; a lost capture finishes a pull", () => {
  const tsx = src("shell/SidebarResize.tsx");
  const pull = tsx.slice(tsx.indexOf("function Pull"), tsx.indexOf("export function SidebarEdges"));
  assert.match(pull, /slop = pullSlop\(e\.pointerType\);/, "its slop by its pointer");
  assert.match(pull, /touch = e\.pointerType === "touch";/);
  // A press that never moved past its slop opens at its release; its trailing click is the same tap; a key's click opens.
  const finish = pull.match(/const finish = [\s\S]*?\n {2}\};/)[0];
  // A finger's release takes back the click it makes, near where it was let go; only a finger's tap opens at its release.
  assert.match(finish, /if \(touch\) swallowClickNear\(atX, atY\);/);
  assert.ok(finish.indexOf("swallowClickNear(atX, atY)") < finish.indexOf("if (!pulled)"), "for any finger's release, pulled or not");
  assert.match(finish, /if \(!pulled\) \{\s*(\/\/[^\n]*\n\s*)*if \(touch && isTouchTap\(maxDrift, t - downT\)\) unfold\(\);\s*return;\s*\}/, "a mouse's or a pen's press is left to its click");
  assert.match(pull, /maxDrift = Math\.max\(maxDrift, Math\.hypot\(x - startX, e\.clientY - startY\)\);/, "drift both ways");
  // The release is measured too, before it finishes: a finger lifted with no move between is never a tap for it.
  const up = pull.match(/const up = [\s\S]*?\n {2}\};/)[0];
  assert.match(up, /if \(active\) \{\s*atX = e\.clientX;\s*atY = e\.clientY;\s*maxDrift = Math\.max\(maxDrift, Math\.hypot\(inward\(e\.clientX\) - startX, e\.clientY - startY\)\);\s*\}\s*finish\(inward\(e\.clientX\), e\.timeStamp\);/, "the release's own place");
  assert.doesNotMatch(pull, /A finger's click never gets here/, "a cancelled or lost touch's click does reach onClick");
  assert.doesNotMatch(tsx, /tappedAt|TAP_CLICK_MS/, "no element-local dedupe: the strip is gone before the click comes");
  // The swallow: the document's capture phase, 400ms, 24px of the release, never a key's click; kept off the strip.
  const sw = tsx.match(/function swallowClickNear[\s\S]*?\n\}/)[0];
  assert.match(sw, /document\.addEventListener\("click", stop, \{ capture: true \}\)/);
  assert.match(sw, /document\.removeEventListener\("click", stop, \{ capture: true \}\)/);
  assert.match(sw, /ev\.detail === 0 \|\| Math\.hypot\(ev\.clientX - x, ev\.clientY - y\) > SWALLOW_PX/);
  assert.match(sw, /ev\.stopPropagation\(\);\s*ev\.preventDefault\(\);/);
  assert.match(tsx, /const SWALLOW_MS = 400;/);
  assert.match(tsx, /const SWALLOW_PX = 24;/);
  assert.match(tsx.slice(tsx.indexOf("export function SidebarEdges")), /onCleanup\(\(\) => unswallow\?\.\(\)\)/, "let go with the edges, not the strip");
  assert.match(finish, /touchPullOpens\(x - startX, flick\)/, "a finger's short pull or flick");
  assert.match(finish, /if \(!short && \(chosen\(\) !== null \|\| Math\.abs\(x - startX\) > CLICK_SLOP\)\) commitWidth\(next\.width\);/, "never kept as if chosen");
  assert.match(pull, /onClick=\{\(e: MouseEvent\) => \{\s*(\/\/[^\n]*\n\s*)*if \(pulled && e\.detail !== 0\) return void \(pulled = false\);\s*unfold\(\);/, "the click opens, as on base");
  // A lost capture: a pull finishes where it was last; a press that never moved is put back, never blocking its click.
  assert.match(pull, /onLostPointerCapture=\{lost\}/);
  assert.doesNotMatch(pull, /onLostPointerCapture=\{cancel\}/);
  assert.match(pull, /const lost = [\s\S]*?if \(pulled\) finish\(lastX, e\.timeStamp\);\s*else cancel\(\);/);
  // The tab follows on the strip alone, never the frame; the device taps once, best-effort.
  assert.match(pull, /strip\.style\.setProperty\("--pull-dx"/);
  assert.doesNotMatch(pull, /APP|\.app\.r27|documentElement\.style/, "nothing written on the frame or the root per move");
  assert.match(tsx, /getPlatform\(\)\s*\.haptics\.impact\("light"\)\s*\.catch\(\(\) => \{\}\)/);
});

test("the strip's tab: docked on the edge mid-height, a finger's 26x56 and a mouse's 12x44 (15x52 under it), a hairline and no shadow, tokens only", () => {
  const ux = src("design/sidebar-ux.css");
  const grip = ux.match(/\n\.bd \.app\.r27>\.sb-pull>\.sb-grip\{([^}]*)\}/)[1];
  for (const d of ["top:50%", "inset-inline-start:0", "width:12px", "height:44px", "border:1px solid var(--u-rule)", "border-inline-start:0", "border-start-start-radius:0;border-end-start-radius:0;border-start-end-radius:8px;border-end-end-radius:8px", "background:var(--u-control-g)", "color:var(--text-2)", "translate:var(--pull-dx,0px) -50%"]) assert.ok(grip.includes(d), `the tab: ${d}`);
  // Nothing has a border and a shadow (unified.css): the tab keeps its hairline alone, in every state.
  for (const m of ux.matchAll(/([^{}]*\.sb-grip[^{}]*)\{([^}]*)\}/g)) assert.doesNotMatch(m[2], /box-shadow/, `${m[1].trim()}: no shadow`);
  // Under the pointer, the keyboard or a pull: a step further from the ground (--u-line), in Ink and Paper alike.
  assert.ok(ux.includes(".bd .app.r27>.sb-pull:is(:hover,:active,:focus-visible,[data-armed])>.sb-grip,:root[data-resizing=sidebar] .bd .app.r27>.sb-pull>.sb-grip{background:var(--u-line);color:var(--text)}"));
  assert.doesNotMatch(grip, /#[0-9a-f]{3,8}\b|rgb\(/i, "no raw colour");
  assert.match(ux, /@media not all and \(pointer:coarse\)\{\s*\.bd \.app\.r27>\.sb-pull:is\(:hover,:focus-visible\)>\.sb-grip,:root\[data-resizing=sidebar\] \.bd \.app\.r27>\.sb-pull>\.sb-grip\{width:15px;height:52px\}/, "1px short of the pane past the 16px strip");
  const coarse = ux.slice(ux.indexOf("@media (pointer:coarse){\n  .bd .app.r27>.sb-pull{width:44px}"));
  assert.ok(coarse.includes(".bd .app.r27>.sb-pull>.sb-grip{width:26px;height:56px;border-start-end-radius:12px;border-end-end-radius:12px}"), "a finger's tab, on the same --u-control-g");
  // Right to left its chevron, the sprite's own, points into the window by the rule every `i-chev` turns by.
  assert.doesNotMatch(ux, /\.sb-grip>svg:is\(\[dir=rtl\]/, "never turned twice");
  assert.ok(coarse.includes(".bd .app.r27>.sb-pull>.sb-grip>svg{width:14px;height:14px}"), "a finger's chevron");
  assert.ok(ux.includes(".bd .app.r27>.sb-pull>.sb-grip>svg{display:block;width:12px;height:12px;stroke-width:var(--ic-w-s,2.25);pointer-events:none}"), "a mouse's chevron");
  assert.ok(ux.includes(".bd .app.r27:not(.sb-off)>.sb-pull>.sb-grip{opacity:0}"), "previewed open, the tab is gone");
  assert.ok(ux.includes(":root[data-resizing=sidebar] .bd .app.r27>.sb-pull>.sb-grip{transition-property:width,height,background-color,color,opacity}"), "under a pull it follows at once");
  assert.ok(ux.includes(".bd .app.r27>.sb-pull:focus-visible>.sb-grip{outline:2px solid var(--text);outline-offset:-2px}"), "the focus ring inside the tab, never over the pane");
  assert.match(ux, /@media \(prefers-reduced-motion:reduce\)\{[^}]*\.sb-pull>\.sb-grip\{transition:none\}/);
});

// ------------------------------------------------------------------------------------------------------------ the page

const APP = `document.querySelector('.app.r27')`;
const SPLIT = `document.querySelector('.app.r27 > .sb-split')`;
const PULL = `document.querySelector('.app.r27 > .sb-pull')`;
const COL = `document.querySelector('.app.r27 > .col')`;
const RECT = (el) => `(() => { const r = (${el}).getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width }; })()`;
const near = (a, b, d = 0.6) => Math.abs(a - b) <= d;
const frames = (n = 2) => `new Promise((r) => { let i = ${n}; const f = () => (--i ? requestAnimationFrame(f) : r(true)); requestAnimationFrame(f); })`;

async function pointer(app, view) {
  if ((app.touch ?? false) !== view.finger) {
    await app.send("Emulation.setTouchEmulationEnabled", view.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    app.touch = view.finger;
  }
  const m = (hover, p) => [
    { name: "hover", value: hover },
    { name: "pointer", value: p },
    { name: "any-hover", value: hover },
    { name: "any-pointer", value: p },
  ];
  await app.send("Emulation.setEmulatedMedia", { features: view.finger ? m("none", "coarse") : m("hover", "fine") });
  await app.send("Emulation.setDeviceMetricsOverride", { width: view.width, height: view.height, deviceScaleFactor: 2, mobile: view.width <= 600 });
  await app.until(`innerWidth === ${view.width} && matchMedia('(pointer:${view.finger ? "coarse" : "fine"})').matches`, 5_000);
  await app.run(frames());
}

/** The edge against the column, the gap and the main pane, as each pointer and frame draws it. */
const GEOMETRY = `(() => {
  const app = ${APP}, s = ${SPLIT}, c = ${COL}, m = document.querySelector('.app.r27 > :is(.main,.th)');
  if (!s || !c) return null;
  const r = (e) => e.getBoundingClientRect();
  const gap = parseFloat(getComputedStyle(app).getPropertyValue('--sb-gap')) || 0;
  return { app: r(app).left, col: { left: r(c).left, right: r(c).right, w: r(c).width }, split: { left: r(s).left, right: r(s).right, w: r(s).width, top: r(s).top, bottom: r(s).bottom }, main: m ? r(m).left : null, appTop: r(app).top, appBottom: r(app).bottom, padTop: parseFloat(getComputedStyle(app).paddingTop) || 0, gap };
})()`;

function assertGeometry(g, finger, what) {
  assert.ok(g, `${what}: the edge is drawn`);
  if (finger) {
    assert.ok(near(g.split.w, 20), `${what}: a finger's edge is 20px: ${J(g)}`);
    assert.ok(near(g.split.right, g.col.right + g.gap), `${what}: it ends where the gap ends (${g.col.right} + ${g.gap}): ${J(g)}`);
    if (g.main !== null) assert.ok(g.split.right <= g.main + 0.6, `${what}: never over the main pane: ${J(g)}`);
  } else {
    assert.ok(near(g.split.w, 12), `${what}: a mouse's edge is 12px: ${J(g)}`);
    assert.ok(near(g.split.left, g.col.right - 6), `${what}: centred on the column's right edge: ${J(g)}`);
  }
  assert.ok(near(g.split.top, g.appTop + g.padTop) && near(g.split.bottom, g.appBottom), `${what}: top to bottom of the frame below its safe area: ${J(g)}`);
}

test("in the page: the edge follows the column in every frame and pointer, the widths are not inherited, a drag is shielded, coalesced and kept", { timeout: 300_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedDeliverables } = await import("./deliverables-seed.mjs");
  const { openDeliverableBeside } = await import("./sidebar-resize-panel.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`!!${SPLIT}`);

    // The edge's place under each pointer and frame. A mouse first: once touch emulation is on, headless Chrome may not
    // give the mouse back (browser.mjs `renew`), so the finger's frames come last, before the phone.
    const geometry = async (views) => {
      for (const view of views) {
        await pointer(app, view);
        const what = `${view.width}x${view.height} ${view.finger ? "coarse" : "fine"}`;
        const g = await app.until(GEOMETRY);
        assert.equal(g.gap, view.width < 1200 ? 20 : 0, `${what}: the tablet's gap`);
        assertGeometry(g, view.finger, what);
        // A width written straight on the frame (as sb-header-fit.test.mjs sweeps it): the edge follows at once.
        const keep = await app.run(`${APP}.style.getPropertyValue('--col-w')`);
        for (const w of [200, 333, 420]) {
          await app.run(`(${APP}.style.setProperty('--col-w', '${w}px'), true)`);
          const gw = await app.run(GEOMETRY);
          assert.ok(near(gw.col.w, w), `${what}: the column is ${w}: ${J(gw)}`);
          assertGeometry(gw, view.finger, `${what} at --col-w ${w}`);
        }
        await app.run(`(${APP}.style.setProperty('--col-w', ${J(keep)}), true)`);
      }
    };

    await t.test("a mouse: the edge sits on the column's track at 1440 and at 1194 (the tablet's 20px gap)", async () => {
      await geometry([
        { width: 1194, height: 834, finger: false },
        { width: 1440, height: 900, finger: false },
      ]);
    });

    await t.test("--col-w and --pane-w are the frame's alone, and unset the column takes the window's default again", async () => {
      await app.until(`${APP}.style.getPropertyValue('--pane-w') !== ''`, 5_000);
      const v = await app.run(`(() => {
        const app = ${APP}, kids = [...app.children], deep = app.querySelector('.col li, .col button, .main *, .th *');
        const val = (e, p) => getComputedStyle(e).getPropertyValue(p);
        return { appCol: val(app, '--col-w'), appPane: val(app, '--pane-w'), kidsCol: kids.map((k) => val(k, '--col-w')).filter(Boolean), kidsPane: kids.map((k) => val(k, '--pane-w')).filter(Boolean), deepCol: deep ? val(deep, '--col-w') : '', deepPane: deep ? val(deep, '--pane-w') : '' };
      })()`);
      assert.match(v.appCol, /^\d+px$/, J(v));
      assert.match(v.appPane, /^\d+px$/, J(v));
      assert.deepEqual([v.kidsCol, v.kidsPane, v.deepCol, v.deepPane], [[], [], "", ""], `no child of the frame inherits them: ${J(v)}`);
      const keep = await app.run(`${APP}.style.getPropertyValue('--col-w')`);
      await app.run(`(${APP}.style.removeProperty('--col-w'), true)`);
      const def = await app.run(`Math.round(${COL}.getBoundingClientRect().width)`);
      assert.equal(def, Math.max(232, Math.min(480, Math.round(1440 * 0.2))), "unset: clamp(232px, 20vw, 480px)");
      assertGeometry(await app.run(GEOMETRY), false, "with --col-w unset");
      await app.run(`(${APP}.style.setProperty('--col-w', ${J(keep)}), true)`);
    });

    // Synthetic pointer events in one task: what a 120Hz screen or a fast mouse sends between two paints.
    const PE = (type, x, extra = "") => `t.dispatchEvent(new PointerEvent('${type}', { bubbles: true, cancelable: true, composed: true, button: 0, buttons: ${type === "pointerup" ? 0 : 1}, pointerId: 7, pointerType: 'mouse', isPrimary: true, clientX: ${x}, clientY: 300${extra} }))`;

    await t.test("a press is not a drag: no shield until it moves; a move shields the window; a cancel puts everything back", async () => {
      const r = await app.run(RECT(SPLIT));
      const x = (r.left + r.right) / 2;
      const w0 = await app.run(`Math.round(${COL}.getBoundingClientRect().width)`);
      await app.run(`(() => { const t = ${SPLIT}; ${PE("pointerdown", x)}; return true; })()`);
      await app.run(frames());
      assert.equal(await app.run(`document.documentElement.dataset.resizing ?? null`), "sidebar");
      assert.equal(await app.run(`document.querySelectorAll('.sb-shield[data-on]').length`), 0, "pressed, not moved: no shield");
      await app.run(`(() => { const t = ${SPLIT}; ${PE("pointermove", x + 1)}; return true; })()`);
      await app.run(frames());
      assert.equal(await app.run(`document.querySelectorAll('.sb-shield[data-on]').length`), 0, "a pixel is not a move");
      await app.run(`(() => { const t = ${SPLIT}; ${PE("pointermove", x + 30)}; return true; })()`);
      await app.run(frames());
      const sh = await app.run(`(() => { const s = document.querySelector('.sb-shield[data-on]'); if (!s) return null; const r = s.getBoundingClientRect(); const cs = getComputedStyle(s); const hit = document.elementFromPoint(innerWidth - 40, innerHeight / 2); return { w: r.width, h: r.height, cursor: cs.cursor, sel: cs.userSelect, hit: hit === s, col: Math.round(${COL}.getBoundingClientRect().width) }; })()`);
      assert.ok(sh, "moved: the shield is up");
      assert.deepEqual([sh.w, sh.h, sh.cursor, sh.sel, sh.hit], [1440, 900, "col-resize", "none", true], J(sh));
      assert.equal(sh.col, w0 + 30, "the column follows the move");
      await app.run(`(() => { const t = ${SPLIT}; ${PE("pointercancel", x + 30)}; return true; })()`);
      await app.run(frames());
      const after = await app.run(`({ shield: document.querySelectorAll('.sb-shield[data-on]').length, resizing: document.documentElement.dataset.resizing ?? null, col: Math.round(${COL}.getBoundingClientRect().width) })`);
      assert.deepEqual(after, { shield: 0, resizing: null, col: w0 }, "cancelled: nothing changed and nothing is left");
    });

    await t.test("a burst of moves is drawn once, at its last; a flick let go before its frame keeps its last pixel, and its fold", async () => {
      const r = await app.run(RECT(SPLIT));
      const x = (r.left + r.right) / 2;
      const w0 = await app.run(`Math.round(${COL}.getBoundingClientRect().width)`);
      const burst = await app.run(`(async () => {
        const app = ${APP}, t = ${SPLIT}, x = ${x};
        const seen = [];
        const mo = new MutationObserver((rs) => { for (const r of rs) seen.push(r.oldValue ?? ''); });
        mo.observe(app, { attributes: true, attributeFilter: ['style'], attributeOldValue: true });
        const col = () => app.style.getPropertyValue('--col-w');
        const before = col();
        ${PE("pointerdown", "x")};
        for (let i = 1; i <= 20; i++) ${PE("pointermove", "x + i * 3")};
        await Promise.resolve();
        const sameTask = col();
        await ${frames()};
        mo.disconnect();
        const values = [...seen, app.getAttribute('style') ?? ''].map((s) => (s.match(/--col-w:\\s*([^;]+)/) ?? [])[1]?.trim() ?? '');
        let changes = 0;
        for (let i = 1; i < values.length; i++) if (values[i] !== values[i - 1]) changes++;
        const drawn = col();
        ${PE("pointerup", "x + 60")};
        await ${frames()};
        return { before, sameTask, drawn, changes, kept: localStorage.getItem('pill.sidebar.width.v1') };
      })()`);
      assert.equal(burst.sameTask, burst.before, `twenty moves in one task draw nothing until the frame: ${J(burst)}`);
      assert.equal(burst.drawn, `${w0 + 60}px`, `the frame draws the last of them: ${J(burst)}`);
      assert.equal(burst.changes, 1, `the column's width was written once for twenty moves: ${J(burst)}`);
      assert.equal(burst.kept, String(w0 + 60));

      // A flick: pressed, moved and let go in one task, before any frame: the release keeps where it ended.
      const r2 = await app.run(RECT(SPLIT));
      const x2 = (r2.left + r2.right) / 2;
      await app.run(`(() => { const t = ${SPLIT}; ${PE("pointerdown", x2)}; for (let i = 1; i <= 5; i++) ${PE("pointermove", `${x2} + i * 9`)}; ${PE("pointerup", x2 + 45)}; return true; })()`);
      await app.run(frames());
      assert.equal(await app.run(`Math.round(${COL}.getBoundingClientRect().width)`), w0 + 60 + 45, "the flick's last pixel is kept");
      assert.equal(await app.run(`localStorage.getItem('pill.sidebar.width.v1')`), String(w0 + 105));
      assert.equal(await app.run(`document.querySelectorAll('.sb-shield[data-on]').length`), 0);

      // A flick far in, let go before its frame: it folds, and the width it had is kept for when it comes back.
      const r3 = await app.run(RECT(SPLIT));
      const x3 = (r3.left + r3.right) / 2;
      await app.run(`(() => { const t = ${SPLIT}; ${PE("pointerdown", x3)}; for (let i = 1; i <= 4; i++) ${PE("pointermove", `${x3} - i * ${(x3 - 30) / 4}`)}; ${PE("pointerup", 30)}; return true; })()`);
      await app.until(`${APP}.classList.contains('sb-off') && !!${PULL}`, 5_000);
      assert.equal(await app.run(`localStorage.getItem('pill.sidebar.collapsed.v1')`), "1");
      assert.equal(await app.run(`localStorage.getItem('pill.sidebar.width.v1')`), String(w0 + 105));
      assert.equal(await app.run(`document.documentElement.dataset.resizing ?? null`), null);
    });

    await t.test("folded: a click on the strip opens it (no shield ever met it), a pull shields; a double-click on the edge still forgets the width", async () => {
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 400 });
      const p = await app.run(`(() => { const r = ${PULL}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      await app.run(`(window.__shieldSeen = false, window.__so = new MutationObserver(() => { if (document.querySelector('.sb-shield[data-on]')) window.__shieldSeen = true; }), window.__so.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['data-on'] }), true)`);
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: p[0], y: p[1], button: "left", buttons: 1, clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: p[0], y: p[1], button: "left", clickCount: 1 });
      await app.until(`!${APP}.classList.contains('sb-off') && !!${SPLIT}`, 5_000);
      assert.equal(await app.run(`(window.__so.disconnect(), window.__shieldSeen)`), false, "a click never mounts the shield");
      // The edge: a double-click forgets the chosen width; a fifth of the window again.
      const s = await app.run(`(() => { const r = ${SPLIT}.getBoundingClientRect(); return [r.left + r.width / 2, 300]; })()`);
      for (const clickCount of [1, 2]) {
        await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: s[0], y: s[1], button: "left", buttons: 1, clickCount });
        await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: s[0], y: s[1], button: "left", clickCount });
      }
      await app.until(`Math.round(${COL}.getBoundingClientRect().width) === 288`, 5_000);
      assert.equal(await app.run(`localStorage.getItem('pill.sidebar.width.v1')`), null);
      // A real mouse drag mid-way, from where the edge is now: the shield is up and takes the window; let go, it is gone.
      const [sx, sy] = await app.run(`(() => { const r = ${SPLIT}.getBoundingClientRect(); return [r.left + r.width / 2, 300]; })()`);
      s[0] = sx;
      s[1] = sy;
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: s[0], y: s[1], button: "left", buttons: 1, clickCount: 1 });
      for (let i = 1; i <= 6; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: s[0] + i * 5, y: s[1], button: "left", buttons: 1 });
      await app.until(`!!document.querySelector('.sb-shield[data-on]')`, 3_000);
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: s[0] + 30, y: s[1], button: "left", clickCount: 1 });
      await app.until(`!document.querySelector('.sb-shield[data-on]') && Math.round(${COL}.getBoundingClientRect().width) === 318`, 5_000);
      await app.run(`(${SPLIT}.focus(), ${SPLIT}.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true, cancelable: true })), true)`);
      await app.until(`Math.round(${COL}.getBoundingClientRect().width) === 288`, 5_000);
    });

    await t.test("a file beside its thread: --dl-w is the pane's alone; its edge drags under a shield and keeps its width once, on release", async () => {
      const w = seedDeliverables(app.hub);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "thread", id: ${J(w.thread)} } })`);
      // Waits for the measured desktop pane, then clicks the preview (never the action button, which can open Compare).
      await openDeliverableBeside(app, w.deliverable);
      const GRIP = `document.querySelector('.dlp[data-mode=beside] > .dlp-grip')`;
      // dlp-in slides the 8px grip by 16px, and a busy frame can hold it mid-slide.
      // Press where it stands once the entrance is over and two samples agree.
      const { x, y, width } = await app.until(`(async () => {
        const read = async () => {
          await new Promise(requestAnimationFrame);
          const grip = ${GRIP};
          if (!grip) return null;
          const panel = grip.parentElement, style = getComputedStyle(panel);
          const r = grip.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
          if (style.transform !== "none" || style.opacity !== "1" || !grip.contains(document.elementFromPoint(x, y))) return null;
          return { x, y, width: panel.getBoundingClientRect().width };
        };
        const a = await read(), b = a && (await read());
        return !!b && a.x === b.x && a.y === b.y && a.width === b.width && b;
      })()`, 20_000);
      const v = await app.run(`(() => { const th = document.querySelector('.app.r27 > .th.pane'); const kid = th.querySelector('.msgs, .dlp, :scope > *'); return { th: getComputedStyle(th).getPropertyValue('--dl-w'), kid: getComputedStyle(kid).getPropertyValue('--dl-w'), dl: th.dataset.dl }; })()`);
      assert.match(v.th, /^\d+px$/, J(v));
      assert.equal(v.kid, "", `what the pane holds does not inherit --dl-w: ${J(v)}`);
      assert.ok(await app.run(`${GRIP}.contains(document.elementFromPoint(${x}, ${y}))`), "the visible grip takes the press");
      const g = [x, y];
      const w0 = Math.round(width);
      await app.run(`(() => { window.__dlSaves = []; const set = Storage.prototype.setItem; Storage.prototype.setItem = function (k, val) { if (k === 'dl.panel') window.__dlSaves.push(val); return set.call(this, k, val); }; return true; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: g[0], y: g[1] });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: g[0], y: g[1], button: "left", buttons: 1, clickCount: 1 });
      for (let i = 1; i <= 10; i++) {
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: g[0] - i * 6, y: g[1], button: "left", buttons: 1 });
        if (i % 3 === 0) await app.run(frames(1));
      }
      await app.run(frames());
      const DLW = `getComputedStyle(document.querySelector('.app.r27 > .th.pane')).getPropertyValue('--dl-w')`;
      const mid = await app.run(`({ saves: window.__dlSaves.length, shield: !!document.querySelector('.sb-shield[data-on]'), hit: document.elementFromPoint(innerWidth - 100, ${g[1]})?.classList.contains('sb-shield') ?? false, w: Math.round(document.querySelector('.dlp').getBoundingClientRect().width), dl: ${DLW} })`);
      assert.deepEqual([mid.saves, mid.shield, mid.hit], [0, true, true], `mid-drag: nothing kept, the window shielded (the file's frame never takes the pointer): ${J(mid)}`);
      assert.equal(mid.w, w0 + 60, `the panel follows the pointer: ${J(mid)}`);
      // Only the panel moves mid-drag: the pane keeps the room it made at the press (itm_01MAAJN9XPYPKJ6D4Q9CAQK13V).
      assert.equal(mid.dl, v.th, `mid-drag the pane's room for the panel stays where the drag began: ${J(mid)}`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: g[0] - 60, y: g[1], button: "left", clickCount: 1 });
      await app.run(frames());
      const end = await app.run(`({ saves: window.__dlSaves, shield: !!document.querySelector('.sb-shield[data-on]'), w: Math.round(document.querySelector('.dlp').getBoundingClientRect().width) })`);
      assert.deepEqual(end, { saves: [String(w0 + 60)], shield: false, w: w0 + 60 }, "let go: kept once, at where it ended; the shield gone");
      assert.equal(await app.run(DLW), `${w0 + 60}px`, "let go: the pane makes room for the panel's new width, once");
      // The keyboard still steps it and keeps it.
      await app.run(`(${GRIP}.focus(), ${GRIP}.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true })), true)`);
      await app.until(`window.__dlSaves.length === 2`, 3_000);
      assert.equal(await app.run(`window.__dlSaves[1]`), String(w0 + 60 - 16));
      assert.equal(await app.run(DLW), `${w0 + 60 - 16}px`, "a key step moves the pane's room with the panel");
      // A drag beside the seeded sheet stays cheap: each move lays out the panel alone, never the pane, its turns and the
      // grid again (main: 240 ms and more a frame on a boat sandbox; waves/active #38683). Loose: a sandbox's CPU varies.
      // Mid-drag the panel is marked dragging, its surface keeps the width it had at the press and the pane its room.
      const DRAG_SYNTH = (end) => `(async () => {
        const grip = ${GRIP}, r = grip.getBoundingClientRect(), x0 = r.left + r.width / 2, y = r.top + r.height / 2;
        const fire = (type, x) => grip.dispatchEvent(new PointerEvent(type, { pointerId: 43, pointerType: 'mouse', isPrimary: true, button: type === 'pointermove' ? -1 : 0, buttons: type === 'pointermove' || type === 'pointerdown' ? 1 : 0, clientX: x, clientY: y, bubbles: true, cancelable: true }));
        const raf = () => new Promise((d) => requestAnimationFrame(d));
        const dlp = () => document.querySelector('.dlp'), surf = () => dlp().querySelector('.dlv, .dlv-state-shell');
        const w = (e) => Math.round(e.getBoundingClientRect().width);
        fire('pointerdown', x0);
        await raf();
        const surface0 = w(surf()), dl0 = ${DLW};
        const costs = [];
        for (let i = 1; i <= 20; i++) {
          fire('pointermove', x0 - i * 4);
          await raf();
          const t = performance.now();
          void document.body.offsetHeight;
          costs.push(performance.now() - t);
        }
        const mid = { dragging: dlp().hasAttribute('data-dragging'), surface: w(surf()), surface0, panel: w(dlp()), dl: ${DLW}, dl0 };
        fire(${J(end)}, x0 - 80);
        await raf();
        await raf();
        costs.sort((a, b) => a - b);
        // Nearest rank: the 19th of 20.
        return { p50: costs[9], p95: costs[Math.ceil(0.95 * costs.length) - 1], max: costs[costs.length - 1], mid, after: { dragging: dlp().hasAttribute('data-dragging'), panel: w(dlp()), surface: w(surf()), dl: ${DLW} } };
      })()`;
      const cost = await app.run(DRAG_SYNTH("pointerup"));
      console.log(`  file panel drag layout ${J(cost)}`);
      assert.ok(cost.p95 < 60, `a move beside a sheet lays out the panel alone: p95 ${cost.p95}ms (${J(cost)})`);
      assert.deepEqual([cost.mid.dragging, cost.mid.surface, cost.mid.dl], [true, cost.mid.surface0, cost.mid.dl0], `mid-drag the surface and the pane hold, the panel follows: ${J(cost.mid)}`);
      assert.ok(cost.mid.panel > cost.mid.surface0, `mid-drag the panel is wider than the held surface: ${J(cost.mid)}`);
      assert.deepEqual([cost.after.dragging, cost.after.dl], [false, `${cost.after.panel}px`], `let go: the hold ends, the pane makes room for the new width: ${J(cost.after)}`);
      // A cancelled drag (the system took the pointer) settles as a release does, where it was drawn.
      const cancel = await app.run(DRAG_SYNTH("pointercancel"));
      assert.ok(cancel.mid.panel > cancel.mid.surface0, `cancelled mid-drag: the panel is wider than the held surface: ${J(cancel.mid)}`);
      assert.equal(cancel.mid.dl, cancel.mid.dl0, `cancelled mid-drag: the pane holds its room: ${J(cancel.mid)}`);
      assert.deepEqual([cancel.after.dragging, cancel.after.dl], [false, `${cancel.after.panel}px`], `cancelled: the hold ends and the pane takes the panel's width: ${J(cancel.after)}`);
      assert.ok(Math.abs(cancel.after.surface - (cancel.after.panel - 1)) <= 1, `cancelled: the surface fills the panel again: ${J(cancel.after)}`);
    });

    await t.test("a thread beside the sidebar: its pane and the head are no query containers, and their tokens follow a drag", async () => {
      await app.run(`(() => { const r = document.querySelector('.col li.trw[data-thread-id] .row'); r && r.click(); return true; })()`);
      await app.until(`!!document.querySelector('.app.r27 > .th .msgs')`, 20_000);
      // What a container query read: the content box, at the queries' own steps.
      const READ = `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => {
        const box = (el) => { const r = el.getBoundingClientRect(), s = getComputedStyle(el); return r.width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight); };
        const th = document.querySelector('.app.r27 > .th'), sh = document.querySelector('.app.r27 > .sh');
        done({ th: { type: getComputedStyle(th).containerType, w: box(th), pw: th.dataset.pw ?? null, h: th.style.getPropertyValue('--th-h'), ch: th.getBoundingClientRect().height - parseFloat(getComputedStyle(th).paddingTop) - parseFloat(getComputedStyle(th).paddingBottom) },
              sh: { type: getComputedStyle(sh).containerType, w: box(sh), pw: sh.dataset.pw ?? null } });
      })))`;
      const LIST = JSON.parse(src("shell/viewport.ts").match(/export const PANE_TOKENS = (\[[^\]]*\])/)[1]);
      const tokens = (w) => LIST.filter((t) => { const n = Number(t.slice(2)), op = t.slice(0, 2); return op === "lt" ? w < n : op === "le" ? w <= n : op === "gt" ? w > n : w >= n; }).join(" ");
      const check = (v, what) => {
        assert.equal(v.th.type, "normal", `${what}: the thread pane is no query container: ${J(v)}`);
        assert.equal(v.sh.type, "normal", `${what}: the head is no query container: ${J(v)}`);
        assert.equal(v.th.pw, tokens(v.th.w), `${what}: the pane's tokens are its width's: ${J(v)}`);
        assert.equal(v.sh.pw, tokens(v.sh.w), `${what}: the head's tokens are its width's: ${J(v)}`);
        assert.ok(Math.abs(parseFloat(v.th.h) - v.th.ch) < 0.6, `${what}: --th-h is the pane's height: ${J(v)}`);
      };
      const rest = await app.run(READ);
      check(rest, "at rest");
      // Dragged to the narrowest, where the head's steps are crossed, and back.
      const [x, y] = await app.run(`(() => { const r = ${SPLIT}.getBoundingClientRect(); return [r.left + r.width / 2, 300]; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
      for (let i = 1; i <= 5; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x - i * 20, y, button: "left", buttons: 1 });
      const mid = await app.run(READ);
      check(mid, "mid-drag, narrow");
      // 100px narrower crosses a step between them (at 1440 the head is ~324 at rest, ~224 here): the tokens change.
      assert.notEqual(mid.sh.pw, rest.sh.pw, `the narrow head crossed a step: ${J({ rest, mid })}`);
      assert.doesNotMatch(rest.sh.pw, /lt236/, `at rest the head is wider than 236: ${J(rest)}`);
      assert.match(mid.sh.pw, /lt236/, `dragged narrow, it is under 236: ${J(mid)}`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "left", buttons: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
      check(await app.run(READ), "let go where it began");
    });

    await t.test("mid-drag of the sidebar's edge the turns keep their width; let go, they take the column's", async () => {
      // A reading column narrower than its 768 (as a file or the lineage beside the thread makes it): every move re-wrapped
      // every turn, 80-90 ms a frame in WebKit beside a sheet (itm_01MAC668J6VGQGAVWWRTXESM39).
      const TH = `document.querySelector('.app.r27 > .th')`, MSGS = `${TH}.querySelector(':scope > .msgs')`;
      await app.until(`!!${MSGS} && !!${MSGS}.querySelector(':scope > :not(.th-reach)')`, 20_000);
      await app.run(`(${TH}.style.setProperty('--th-pe', '600px'), true)`);
      await app.run(frames());
      const READ = `({ track: getComputedStyle(${MSGS}).gridTemplateColumns, hold: ${MSGS}.style.getPropertyValue('--th-hold'), first: Math.round(${MSGS}.firstElementChild.getBoundingClientRect().width), resizing: document.documentElement.dataset.resizing ?? null })`;
      const rest = await app.run(READ);
      assert.ok(parseFloat(rest.track) < 700 && rest.hold === "", `at rest the column is narrow and nothing is held: ${J(rest)}`);
      const [x, y] = await app.run(`(() => { const r = ${SPLIT}.getBoundingClientRect(); return [r.left + r.width / 2, 300]; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
      const pressed = await app.run(READ);
      assert.equal(pressed.hold, "", `a press alone holds nothing: ${J(pressed)}`);
      for (let i = 1; i <= 4; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x - i * 20, y, button: "left", buttons: 1 });
      await app.run(frames());
      const mid = await app.run(READ);
      assert.equal(mid.resizing, "sidebar", J(mid));
      assert.ok(Math.abs(parseFloat(mid.hold) - parseFloat(rest.track)) < 1, `the hold is the width the turns had: ${J({ rest, mid })}`);
      assert.deepEqual([mid.track, mid.first], [rest.track, rest.first], `mid-drag the turns keep their width though the pane is 80px wider: ${J({ rest, mid })}`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x - 80, y, button: "left", clickCount: 1 });
      await app.run(frames());
      const end = await app.run(READ);
      assert.deepEqual([end.hold, end.resizing], ["", null], `let go: nothing held: ${J(end)}`);
      assert.ok(parseFloat(end.track) >= parseFloat(rest.track) + 79, `let go: the turns take the wider column, once: ${J({ rest, end })}`);
      // Back where it began, and the pane as it was.
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x - 80, y });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: x - 80, y, button: "left", buttons: 1, clickCount: 1 });
      for (let i = 1; i <= 4; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x - 80 + i * 20, y, button: "left", buttons: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
      await app.run(`(${TH}.style.removeProperty('--th-pe'), true)`);
      await app.run(frames());
      const back = await app.run(READ);
      assert.deepEqual([back.hold, back.resizing], ["", null], J(back));
    });

    await t.test("two threads side by side (Wave N12): each pane is marked from its own box, its tokens and its height", async (st) => {
      // Put back whatever happens here: a column left at 420 is its widest, and the drags after this one move nothing;
      // a file left beside the thread is measured with it by the drag costs below (sidebar-resize-perf.mjs).
      let filed = null;
      st.after(async () => {
        await app.run(`(__pill.split.state().shown && __pill.split.close(), __pill.split.ratio(0.5), document.querySelector('.app.r27').style.removeProperty('--col-w'), true)`);
        if (filed) assert.equal(await app.run(`(async () => { const s = __pill.split; await s.unbeside(${J(filed)}); return s.besideOf(${J(filed)}); })()`), false, "no file left beside the thread");
      });
      // Split view draws both panes as the frame's own children (`.app.r27 > .th.pane`), neither a query container
      // beside a sidebar (app.css): each needs its own tokens and `--th-h` (Review 2 of #30331, P1).
      await app.until(`!!globalThis.__pill?.split && !!document.querySelector('.app.r27 > .th.pane .thh')`, 20_000);
      // A phone's width and back: the split's host is drawn anew, so its observer is told after watchPane's from here on
      // (before it, watchPane reads the panes once the share has moved, and the floor below proves nothing).
      await pointer(app, { width: 500, height: 900, finger: false });
      await app.until(`!document.querySelector('.app.r27 > .sp-ws')`, 10_000);
      await pointer(app, { width: 1440, height: 900, finger: false });
      await app.until(`!!document.querySelector('.app.r27 > .sp-ws') && !!document.querySelector('.app.r27 > .th.pane .thh')`, 20_000);
      const other = await app.run(`(() => { const on = location.hash; return (${J(app.world.threads)}).find((id) => !on.includes(id)) ?? null; })()`);
      assert.ok(other, "a second thread to open beside");
      // A file beside the first thread: over the pane while two share the room, beside it again once one has it all.
      filed = await app.run(`__pill.split.state().primary.id`);
      await app.run(`(async () => { const s = __pill.split, id = ${J(filed)}; if (!(await s.besideOf(id))) await s.beside(id, "notes.txt", "a line"); return true; })()`);
      // A wide column leaves each pane under 520 (1440 - 52 - 420 = 968, about 484 each): the breakpoints are crossed.
      await app.run(`(document.querySelector('.app.r27').style.setProperty('--col-w', '420px'), true)`);
      // Asked again until it opens: the split takes its primary once the first pane is bound (shell/splitPane.ts).
      await app.until(`document.querySelectorAll('.app.r27.sp-on > .th.pane').length === 2 || (__pill.split.open(${J(other)}), false)`, 30_000);
      const PANES = `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => {
        const box = (el) => { const r = el.getBoundingClientRect(), s = getComputedStyle(el); return { w: r.width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight), h: r.height - parseFloat(s.paddingTop) - parseFloat(s.paddingBottom) }; };
        done([...document.querySelectorAll('.app.r27 > .th.pane')].map((th) => {
          // A time of a system row put in the pane for the reading: it hides at 520 or under, as its container query did.
          const h = document.createElement('div'); h.className = 'sys-h'; const ts = document.createElement('span'); ts.className = 'sys-ts'; ts.textContent = '12:00'; h.append(ts); th.append(h);
          const shown = getComputedStyle(ts).display; h.remove();
          return { role: th.dataset.splitRole ?? null, type: getComputedStyle(th).containerType, ...box(th), pw: th.dataset.pw ?? null, th: th.style.getPropertyValue('--th-h'), ts: shown };
        }));
      })))`;
      const LIST = JSON.parse(src("shell/viewport.ts").match(/export const PANE_TOKENS = (\[[^\]]*\])/)[1]);
      const tokens = (w) => LIST.filter((t) => { const n = Number(t.slice(2)), op = t.slice(0, 2); return op === "lt" ? w < n : op === "le" ? w <= n : op === "gt" ? w > n : w >= n; }).join(" ");
      const panes = await app.run(PANES);
      assert.deepEqual(panes.map((p) => p.role), ["primary", "secondary"], `both panes: ${J(panes)}`);
      // The share is the panes' and the divider's own: nothing in a thread inherits it, so nothing in a thread restyles
      // as the divider moves.
      const share = await app.run(`(() => { const val = (e) => getComputedStyle(e).getPropertyValue('--sp-r'), all = (q) => [...document.querySelectorAll(q)].map(val); return { is: String(__pill.split.state().ratio), has: all('.app.r27 > .th.pane, .app.r27 > .sp-div'), inside: all('.app.r27 > .th.pane > *').filter(Boolean) }; })()`);
      assert.ok(Number(share.is) > 0, J(share));
      assert.deepEqual([share.has, share.inside], [[share.is, share.is, share.is], []], J(share));
      for (const p of panes) {
        assert.equal(p.type, "normal", `${p.role}: no query container: ${J(p)}`);
        assert.ok(p.w <= 520, `${p.role}: under 520 for this reading: ${J(p)}`);
        assert.equal(p.pw, tokens(p.w), `${p.role}: its tokens are its own width's: ${J(p)}`);
        assert.ok(Math.abs(parseFloat(p.th) - p.h) < 0.6, `${p.role}: --th-h is its own height: ${J(p)}`);
        assert.equal(p.ts, "none", `${p.role}: a system row's time hides at 520 or under: ${J(p)}`);
      }
      // Every pane as each of the 12 frames after `act` was drawn (a message sent from its animation frame comes after
      // its layout and its observers): none may be drawn with the tokens of the width before it.
      const drawn = async (act, what) => {
        const seen = await app.run(`new Promise((done) => {
          const out = [], ch = new MessageChannel(), next = () => requestAnimationFrame(() => ch.port2.postMessage(0));
          ch.port1.onmessage = () => {
            out.push([...document.querySelectorAll('.app.r27 > .th.pane')].map((th) => {
              const s = getComputedStyle(th);
              return { role: th.dataset.splitRole ?? null, w: th.getBoundingClientRect().width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight), pw: th.dataset.pw ?? null, dl: th.dataset.dl ?? null };
            }));
            out.length < 12 ? next() : done(out);
          };
          next();
          ${act};
        })`);
        for (const [i, f] of seen.entries()) for (const p of f) assert.equal(p.pw, tokens(p.w), `frame ${i} after ${what}, ${p.role ?? "one pane"}: its tokens are its width's: ${J(seen)}`);
        return seen;
      };
      // The first pane held at its 360px floor while the room both share changes: the share (`--sp-r`) moves from an
      // observer of that room, after the panes were laid out at the old one. Chosen at 1288px of room, so at 968 the
      // floor takes over (270px, then 360: over the 288 step) and back at 1288 lets go (479, then 360: under 460).
      const col = (px) => `document.querySelector('.app.r27').style.setProperty('--col-w', '${px}px')`;
      await drawn(col(100), "the room grew");
      await app.run(`(__pill.split.ratio(0.1), true)`);
      for (const [px, what] of [[420, "the room shrank to the first pane's floor"], [100, "the room grew off it"]]) {
        const was = await app.run(`__pill.split.state().ratio`);
        const end = (await drawn(col(px), what)).at(-1);
        const now = await app.run(`__pill.split.state()`);
        assert.ok(Math.abs(now.ratio - was) > 0.05, `${what}: the share moved: ${J({ was, now })}`);
        assert.ok(end.length === 2 && end[0].w > 340 && end[0].w <= 360, `${what}: the first pane at its floor: ${J(end)}`);
      }
      await drawn(`(__pill.split.ratio(0.5), ${col(420)})`, "the panes were evened");
      // Closed again, the one pane left is marked, and the frame's width is its: the file comes back beside the pane from
      // an observer of the pane's own size.
      const closed = await drawn("__pill.split.close()", "the split closed");
      assert.equal(closed.at(-1)[0].dl, "beside", `the file is beside the one pane again: ${J(closed)}`);
      await app.until(`document.querySelectorAll('.app.r27 > .th.pane').length === 1 && !document.querySelector('.app.r27').classList.contains('sp-on')`, 10_000);
      const one = await app.run(PANES);
      assert.equal(one[0].pw, tokens(one[0].w), `the one pane left: ${J(one)}`);
    });

    await t.test("Inbox beside the sidebar: its pane and its list are no query containers, their tokens follow a drag, and its rows take the steps they took", async () => {
      await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
      await app.until(`!!document.querySelector('.app.r27 > .main.akn > .akn-l li.akr > .ar.akr')`, 20_000);
      const PANE = JSON.parse(src("shell/viewport.ts").match(/export const PANE_TOKENS = (\[[^\]]*\])/)[1]);
      const tokens = (w) => PANE.filter((t) => { const n = Number(t.slice(2)), op = t.slice(0, 2); return op === "lt" ? w < n : op === "le" ? w <= n : op === "gt" ? w > n : w >= n; }).join(" ");
      const READ = `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => {
        const box = (el) => { const r = el.getBoundingClientRect(), s = getComputedStyle(el); return r.width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight); };
        const main = document.querySelector('.app.r27 > .main.akn'), l = main.querySelector(':scope > .akn-l');
        const row = l.querySelector('li.akr > .ar.akr');
        const next = l.querySelector('li.akr:not(.akno) + li.akr:not(.akno)');
        done({ main: { type: getComputedStyle(main).containerType, name: getComputedStyle(main).containerName, w: box(main), pw: main.dataset.pw ?? null },
               list: { type: getComputedStyle(l).containerType, w: box(l), pw: l.dataset.pw ?? null },
               areas: getComputedStyle(row).gridTemplateAreas,
               rule: next ? getComputedStyle(next, '::before').display : null });
      })))`;
      // The rows' steps as um-needs read them: one line from 900px of list, two under it, three under 640.
      // What its answer does (`g`, ask-gist.css) is a line of its own under the title; what waits on it stands in the title.
      // The answer (`an`, inbox-rows.css) is at the row's end, beside its tick; under 640 it closes the row.
      const areas = (w) => (w >= 900 ? /^"pi t who at an"( "pi g who at an")?$/ : w > 639.98 ? /^"pi t t an"( ". g g an")? ". who at an"$/ : /^"pi t t t"( ". g g g")? ". who at \." ". an an an"$/);
      const check = (v, what) => {
        assert.equal(v.main.type, "normal", `${what}: Inbox's pane is no query container: ${J(v)}`);
        assert.equal(v.list.type, "normal", `${what}: its list is no query container: ${J(v)}`);
        assert.equal(v.main.pw, tokens(v.main.w), `${what}: the pane's tokens are its width's: ${J(v)}`);
        assert.equal(v.list.pw, tokens(v.list.w), `${what}: the list's tokens are its width's: ${J(v)}`);
        assert.match(v.areas, areas(v.list.w), `${what}: the row takes the list's step: ${J(v)}`);
        // The hairline between two ask rows, under 900px only: its twin from 900px is a ::before rule, put away only if
        // its step stands before the pseudo-element (Review 1 of itm_01MABD430GWDPC81YJH8SYYW1D, P1).
        assert.ok(v.rule !== null, `${what}: two ask rows stand together: ${J(v)}`);
        assert.equal(v.rule === "none", v.list.w >= 900, `${what}: a hairline under 900px of list only: ${J(v)}`);
      };
      const rest = await app.run(READ);
      check(rest, "at rest");
      // Dragged wider, until the list is under 900px (two lines a row), and back.
      const [x, y] = await app.run(`(() => { const r = ${SPLIT}.getBoundingClientRect(); return [r.left + r.width / 2, 300]; })()`);
      const dx = Math.ceil(rest.list.w - 860);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
      for (let i = 1; i <= 4; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x + (i * dx) / 4, y, button: "left", buttons: 1 });
      const mid = await app.run(READ);
      check(mid, "mid-drag, wide column");
      assert.ok(mid.list.w < 900 && !/ge900/.test(mid.list.pw), `the list crossed its 900 step: ${J(mid)}`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "left", buttons: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
      check(await app.run(READ), "let go where it began");
    });

    await t.test("a drag's frames stay cheap: pressing and letting go restyle almost nothing, a move one frame's worth", async () => {
      const { measure } = await import("./sidebar-resize-perf.mjs");
      const m = await measure(app);
      console.log(`  drag cost ${J(m)}`);
      // Loose bounds (a sandbox's CPU varies): the press and release were 50-60ms on a busy live page with the universal
      // rule, and each move a full restyle of the tree.
      assert.deepEqual(Object.keys(m), ["home", "needs", "thread", "split"], "every screen measured, none skipped");
      const { split, ...edge } = m;
      for (const [name, s] of Object.entries(edge)) {
        assert.ok(s.downMs < 30 && s.upMs < 30, `${name}: press ${s.downMs}ms, release ${s.upMs}ms (${J(s)})`);
        assert.ok(s.p95 < 40, `${name}: a move's style and layout p95 ${s.p95}ms (${J(s)})`);
        assert.ok(s.colPeak - s.colStart >= 60, `${name}: the drag measured really widened the column (${J(s)})`);
      }
      // The divider between two threads: about 15ms a move, and 145ms or more while the share (`--sp-r`) was inherited
      // and every write of it restyled both. Its middle move, not its p95: two live threads' own turns land in the tail.
      assert.ok(split.p50 < 40, `split: a move's style and layout p50 ${split.p50}ms (${J(split)})`);
      assert.ok(split.colPeak - split.colStart >= 20, `split: the drag measured really widened the first pane (${J(split)})`);
      assert.deepEqual(split.steps, { primary: 0, secondary: 0 }, `split: a drag between two steps marks neither pane (${J(split)})`);
      // Over a step a pane is restyled whole, once: told above (`crossing`), not held to a budget here.
      for (const role of ["primary", "secondary"]) assert.ok(split.crossing.steps[role] >= 2, `split: the ${role} pane crossed a step out and back (${J(split.crossing)})`);
    });

    await t.test("a finger: the edge is 20px and ends where the gap does, at 1440, 1194 and 834 (the tablet's 20px gap)", async () => {
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await geometry([
        { width: 1440, height: 900, finger: true },
        { width: 1194, height: 834, finger: true },
        { width: 834, height: 1194, finger: true },
      ]);
    });

    await t.test("a finger on the strip (834x1194): a drifting tap opens, a 64px pull and a flick open at the default, a slow short pull and a mouse's stay folded, a lost capture finishes the pull", async () => {
      const OFF = `${APP}.classList.contains('sb-off')`;
      const KEPT = `localStorage.getItem('pill.sidebar.width.v1')`;
      const COLW = `Math.round(${COL}.getBoundingClientRect().width)`;
      const fold = async () => {
        await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', ctrlKey: true, bubbles: true }))`);
        await app.until(`${OFF} && !!${PULL} && !document.documentElement.dataset.resizing`, 5_000);
      };
      const opened = async (what, w = 232, kept = null) => {
        await app.until(`!${OFF} && !!${SPLIT} && ${COLW} === ${w}`, 5_000).catch(() => {});
        const got = await app.run(`({ off: ${OFF}, w: ${COLW}, kept: ${KEPT}, resizing: document.documentElement.dataset.resizing ?? null, shield: document.querySelectorAll('.sb-shield[data-on]').length })`);
        assert.deepEqual(got, { off: false, w, kept, resizing: null, shield: 0 }, `${what}: ${J(got)}`);
      };
      const stays = async (what) => {
        await app.run(frames(3));
        const got = await app.run(`({ off: ${OFF}, kept: ${KEPT}, resizing: document.documentElement.dataset.resizing ?? null, dx: ${PULL}?.style.getPropertyValue('--pull-dx') ?? null, armed: ${PULL}?.hasAttribute('data-armed') ?? null })`);
        assert.deepEqual(got, { off: true, kept: null, resizing: null, dx: "", armed: false }, `${what}: ${J(got)}`);
      };
      // One pointer's events in one task, a busy wait of `ms` before each (a timestamp a flick is read by).
      const PT = (steps, kind = "touch") => `(() => { const t = ${PULL}; const r = t.getBoundingClientRect(); const x0 = r.left + r.width / 2, y = r.top + r.height / 2;
        for (const [type, dx, ms] of ${J(steps)}) { const s = performance.now(); while (performance.now() - s < ms) {}
          t.dispatchEvent(type === 'lostpointercapture' ? new PointerEvent(type, { bubbles: true, pointerId: 9, pointerType: '${kind}' }) : new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, pointerId: 9, pointerType: '${kind}', isPrimary: true, clientX: x0 + dx, clientY: y })); }
        return x0; })()`;
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await app.until(`!!${SPLIT}`, 5_000);
      // No width chosen: the default at 834 is 232, and nothing is kept as if chosen by a finger's short pull.
      await app.run(`(${SPLIT}.focus(), ${SPLIT}.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true, cancelable: true })), ${SPLIT}.blur(), true)`);
      await app.until(`${COLW} === 232 && ${KEPT} === null`, 5_000);
      assert.equal(await app.run(`${SPLIT}.hasAttribute('data-no-swipe-back')`), true, "the edge keeps its touch");
      await fold();

      // The tab: docked on the strip's left, mid-height, a finger's 26x56 with its chevron, the strip marked.
      const tab = await app.run(`(() => { const p = ${PULL}, g = p.querySelector('.sb-grip'), pr = p.getBoundingClientRect(), gr = g.getBoundingClientRect(), gs = getComputedStyle(g);
        return { strip: Math.round(pr.width), left: Math.round(gr.left - pr.left), w: Math.round(gr.width), h: Math.round(gr.height), mid: Math.abs((gr.top + gr.bottom) / 2 - (pr.top + pr.bottom) / 2) < 1, svg: Math.round(g.querySelector('svg').getBoundingClientRect().width), radius: gs.borderRadius, opacity: gs.opacity, marked: p.hasAttribute('data-no-swipe-back'), clear: Math.round(document.querySelector('.app.r27 > :is(.main,.th)').getBoundingClientRect().left - gr.right) }; })()`);
      const { clear, ...shape } = tab;
      assert.deepEqual(shape, { strip: 44, left: 0, w: 26, h: 56, mid: true, svg: 14, radius: "0px 12px 12px 0px", opacity: "1", marked: true }, J(tab));
      assert.ok(clear >= 18, `18px clear before the pane: ${J(tab)}`);

      // A tap that drifts 10px opens it at its release, with no click (WebKit may drop it): the default, nothing kept.
      await app.run(PT([["pointerdown", 0, 0], ["pointermove", 6, 0], ["pointermove", 10, 0], ["pointerup", 10, 0]]));
      await opened("a 10px tap");
      // A mouse's 10px is a pull: short, it stays folded, as it always did.
      await fold();
      await app.run(PT([["pointerdown", 0, 0], ["pointermove", 10, 0], ["pointerup", 10, 0]], "mouse"));
      await stays("a mouse's 10px pull");
      // A finger lifted 20px on in the frame it swiped in, with no move between: measured at its release, no tap.
      await app.run(PT([["pointerdown", 0, 0], ["pointerup", 20, 0]]));
      await stays("a finger's one-frame 20px swipe");
      // A finger's slow 40px pull stays folded; held still before it is lifted, it flicks nothing.
      await app.run(PT([["pointerdown", 0, 0], ["pointermove", 16, 0], ["pointermove", 40, 150], ["pointerup", 40, 150]]));
      await stays("a slow 40px pull");
      // Mid-pull the tab follows (damped, at most 18px) and, past 56px, arms; a cancel puts it back.
      await app.run(PT([["pointerdown", 0, 0], ["pointermove", 30, 0], ["pointermove", 64, 0]]));
      await app.run(frames(2));
      const mid = await app.run(`({ dx: parseFloat(${PULL}.style.getPropertyValue('--pull-dx')), armed: ${PULL}.hasAttribute('data-armed'), off: ${OFF}, moved: Math.round(${PULL}.querySelector('.sb-grip').getBoundingClientRect().left - ${PULL}.getBoundingClientRect().left) })`);
      assert.ok(mid.dx > 10 && mid.dx <= 18 && mid.armed && mid.off && mid.moved === Math.round(mid.dx), `mid-pull: ${J(mid)}`);
      await app.run(PT([["pointercancel", 64, 0]]));
      await stays("cancelled");
      // A 64px pull let go opens at the default; nothing kept.
      await app.run(PT([["pointerdown", 0, 0], ["pointermove", 30, 0], ["pointermove", 64, 0], ["pointerup", 64, 0]]));
      await opened("a 64px pull");
      // A quick 40px flick opens at the default.
      await fold();
      await app.run(PT([["pointerdown", 0, 0], ["pointermove", 16, 0], ["pointermove", 40, 20], ["pointerup", 40, 0]]));
      await opened("a 40px flick");
      // Its capture lost mid-pull past 140px (iOS WebKit may let it go): finished where it was last, at that width, kept.
      await fold();
      const x0 = await app.run(PT([["pointerdown", 0, 0], ["pointermove", 120, 0], ["pointermove", 300, 0], ["lostpointercapture", 300, 0]]));
      const want = Math.round(x0 + 300) - 52 - 20;
      await opened("a lost capture mid-pull", want, String(want));
      // Lost before it moved: put back, and the click that follows still opens it.
      await app.run(`(${SPLIT}.focus(), ${SPLIT}.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true, cancelable: true })), ${SPLIT}.blur(), true)`);
      await app.until(`${KEPT} === null`, 5_000);
      await fold();
      await app.run(PT([["pointerdown", 0, 0], ["lostpointercapture", 0, 0]]));
      await stays("a capture lost before a move");
      await app.run(`(${PULL}.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 })), true)`);
      await opened("the click after a lost capture");
    });

    await t.test("a real finger (CDP touch, 834x1194) on the strip over the rail: a tap and a 10px-drift tap open with no click on the rail; a vertical swipe and a long press stay folded", async () => {
      const OFF = `${APP}.classList.contains('sb-off')`;
      const COLW = `Math.round(${COL}.getBoundingClientRect().width)`;
      const wait = (ms) => app.run(`new Promise((r) => setTimeout(() => r(true), ${ms}))`);
      const touch = (type, pts) => app.send("Input.dispatchTouchEvent", { type, touchPoints: pts.map(([x, y]) => ({ x, y })) });
      const fold = async () => {
        await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', ctrlKey: true, bubbles: true }))`);
        await app.until(`${OFF} && !!${PULL} && !document.documentElement.dataset.resizing`, 5_000);
        await wait(450);
      };
      await app.until(`!!${SPLIT} && !${OFF}`, 5_000);
      // Where the finger lands: a rail button, under it once the column opens (a project's, else Home's or Files').
      const target = await app.run(`(() => {
        const bs = [...document.querySelectorAll('.app.r27 > .rail button')].filter((b) => b.getClientRects().length);
        const pick = bs.find((b) => b.matches('[data-project]')) ?? bs[0];
        if (!pick) return null;
        const r = pick.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: Math.round(r.top + r.height / 2), project: pick.getAttribute('data-project') };
      })()`);
      assert.ok(target, "a rail button to land on");
      // Clicks that reach the rail, heard last (the window's bubble phase): one taken back never gets here.
      await app.run(`(window.__railClicks = 0, window.addEventListener('click', (e) => { if (e.target?.closest?.('.rail')) window.__railClicks++; }), true)`);
      // Every click a finger's tap makes, heard first (the window's capture phase, before the document's that takes it
      // back): a tap must make one, or "no click on the rail" would pass for a tap that never clicked at all.
      await app.run(`(window.__tapClicks = 0, window.addEventListener('click', (e) => { if (e.detail !== 0) window.__tapClicks++; }, { capture: true }), true)`);
      const tapped = () => app.run(`(window.__tapClicks = 0, true)`);
      const where = `location.href`;
      // `clicked`: the tap's own click was made (and heard first), so the rail's 0 is its swallow, never its absence.
      const checkOpen = async (what, clicked = true) => {
        await app.until(`!${OFF} && ${COLW} === 232`, 5_000).catch(() => {});
        await wait(500);
        const got = await app.run(`({ off: ${OFF}, w: ${COLW}, rail: window.__railClicks, at: ${where}, taps: window.__tapClicks })`);
        assert.deepEqual({ off: got.off, w: got.w, rail: got.rail, at: got.at }, { off: false, w: 232, rail: 0, at: here }, `${what}: ${J(got)}`);
        if (clicked) assert.ok(got.taps >= 1, `${what}: the tap made its click: ${J(got)}`);
      };
      const checkFolded = async (what) => {
        await wait(500);
        const got = await app.run(`({ off: ${OFF}, rail: window.__railClicks, at: ${where}, resizing: document.documentElement.dataset.resizing ?? null })`);
        assert.deepEqual(got, { off: true, rail: 0, at: here, resizing: null }, `${what}: ${J(got)}`);
      };
      const x = 22;
      await fold();
      const here = await app.run(where);
      // A tap at the strip's middle, over the rail button: open, and the button never hears the tap's click.
      await tapped();
      await touch("touchStart", [[x, target.y]]);
      await touch("touchEnd", []);
      await checkOpen("a tap");
      // A tap that drifts 10px before it is lifted: still a tap. Chromium's own gesture slop decides whether a drifted
      // touch makes a click at all, so only the rail's 0 is asserted for it.
      await fold();
      await tapped();
      await touch("touchStart", [[x, target.y]]);
      await touch("touchMove", [[x + 6, target.y + 2]]);
      await touch("touchMove", [[x + 10, target.y]]);
      await touch("touchEnd", []);
      await checkOpen("a tap with a 10px drift", false);
      // A vertical swipe down the strip (2px across, 220px down): no tap, no pull.
      await fold();
      for (let i = 0; i <= 11; i++) await touch(i ? "touchMove" : "touchStart", [[x + Math.min(2, i), 400 + i * 20]]);
      await touch("touchEnd", []);
      await checkFolded("a vertical swipe");
      // A long press (650ms) on the tab: no tap.
      const g = await app.run(`(() => { const r = ${PULL}.querySelector('.sb-grip').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      await touch("touchStart", [g]);
      await wait(650);
      await touch("touchEnd", []);
      await checkFolded("a long press");
      // And a plain tap on the tab's middle still opens it after both.
      await tapped();
      await touch("touchStart", [g]);
      await touch("touchEnd", []);
      await checkOpen("a tap on the tab");
    });

    await t.test("a phone keeps its drawer: no edge, no strip, no shield", async () => {
      await pointer(app, { width: 390, height: 844, finger: true });
      await app.until(`!!document.querySelector('.app.r27.phn') && document.querySelectorAll('.sb-split, .sb-pull, .sb-shield').length === 0`, 5_000);
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.sb-split, .sb-pull, .sb-shield')].length`), 0);
    });

    await t.test("a phone's thread pane and frame are no query containers: the pane's tokens and --th-h follow it upright, on its side and with the keys up", async () => {
      // WebKit's two-pass container query layout clamped a phone's turns upward while a turn streamed in, unpinning the
      // follow (itm_01MADGC702TKDTENNP4TVFYRE7): the pane (`container-type:size`) and the frame (board9a's `.phn`
      // inline-size) are no query containers on a phone either, and what read them reads watchPane's marks.
      await pointer(app, { width: 390, height: 844, finger: true });
      const id = app.world.threads[0];
      await app.run(`(() => { const t = __pill.the().row('thread', ${J(id)}); __pill.go({ project: t?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }); return true; })()`);
      await app.until(`!!document.querySelector('.app.r27.phn > .th .msgs') && !!document.querySelector('.app.r27.phn > .th .comp .rte')`, 20_000);
      const LIST = JSON.parse(src("shell/viewport.ts").match(/export const PANE_TOKENS = (\[[^\]]*\])/)[1]);
      const tokens = (w) => LIST.filter((t) => { const n = Number(t.slice(2)), op = t.slice(0, 2); return op === "lt" ? w < n : op === "le" ? w <= n : op === "gt" ? w > n : w >= n; }).join(" ");
      const READ = `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => {
        const app = document.querySelector('.app.r27'), th = app.querySelector(':scope > .th'), rte = th.querySelector('.comp .rte');
        const cs = getComputedStyle(th), px = (v) => parseFloat(v) || 0;
        const r = th.getBoundingClientRect();
        // A system row's time and a lease card's title row put in the pane for the reading (the 520 step; the card's own).
        const h = document.createElement('div'); h.className = 'sys-h'; const ts = document.createElement('span'); ts.className = 'sys-ts'; ts.textContent = '12:00'; h.append(ts);
        const l = document.createElement('div'); l.className = 'lsw-top'; th.append(h, l);
        const shown = { ts: getComputedStyle(ts).display, lsw: getComputedStyle(l).gridTemplateColumns.split(' ').length };
        h.remove(); l.remove();
        const v = (p) => px(cs.getPropertyValue(p));
        done({ phn: app.classList.contains('phn'), frame: getComputedStyle(app).containerType, type: cs.containerType, contain: cs.contain,
               w: r.width - px(cs.paddingLeft) - px(cs.paddingRight), h: r.height - px(cs.paddingTop) - px(cs.paddingBottom),
               pw: th.dataset.pw ?? null, thh: th.style.getPropertyValue('--th-h'),
               rte: px(getComputedStyle(rte).maxHeight), want: Math.min(240, Math.max(64, px(th.style.getPropertyValue('--th-h')) - v('--_cmp-x') - v('--_cmp-desk') - v('--_cmp-more') - px(getComputedStyle(app).getPropertyValue('--u-safe-b')))), ...shown });
      })))`;
      const check = (v, what) => {
        assert.equal(v.phn, true, `${what}: a phone's frame: ${J(v)}`);
        assert.equal(v.frame, "normal", `${what}: the frame is no query container: ${J(v)}`);
        assert.equal(v.type, "normal", `${what}: the pane is no query container: ${J(v)}`);
        assert.match(v.contain, /size/, `${what}: the pane keeps its size containment: ${J(v)}`);
        assert.equal(v.pw, tokens(v.w), `${what}: the pane's tokens are its width's: ${J(v)}`);
        assert.ok(Math.abs(parseFloat(v.thh) - v.h) < 0.6, `${what}: --th-h is the pane's height: ${J(v)}`);
        assert.ok(Math.abs(v.rte - v.want) < 0.6, `${what}: the composer's words are measured against --th-h: ${J(v)}`);
        assert.equal(v.ts === "none", v.w <= 520, `${what}: a system row's time hides at 520 or under only: ${J(v)}`);
        // (A phone puts a lease card's countdown under its title at every width, thread-unified.css `.phn .th .lsw-top`.)
        assert.equal(v.lsw, 2, `${what}: a lease card's countdown under its title: ${J(v)}`);
      };
      const up = await app.run(READ);
      check(up, "upright 390x844");
      // The keys up: the window shortened as the keyboard shortens it, the pane's height and the words' room with it.
      await pointer(app, { width: 390, height: 500, finger: true });
      const keys = await app.run(READ);
      check(keys, "keys up 390x500");
      assert.ok(keys.h < up.h - 300 && keys.rte < up.rte, `the pane and the words' room shrank with the keys: ${J({ up, keys })}`);
      // On its side (still a phone: a finger on a screen whose short side is a phone's): past the 460 and 520 steps.
      await pointer(app, { width: 844, height: 390, finger: true });
      // The screen a phone's on its side (route.ts `phoneNow`: a finger on a screen whose short side is 600 or under).
      await app.send("Emulation.setDeviceMetricsOverride", { width: 844, height: 390, deviceScaleFactor: 2, mobile: true, screenWidth: 844, screenHeight: 390 });
      await app.until(`innerWidth === 844 && !!document.querySelector('.app.r27.phn > .th .comp .rte')`, 5_000);
      const side = await app.run(READ);
      check(side, "on its side 844x390");
      assert.ok(side.w > 520, `on its side the pane is past 520: ${J(side)}`);
      await pointer(app, { width: 390, height: 844, finger: true });
      check(await app.run(READ), "upright again");
    });
  } finally {
    await app.close();
  }
});
