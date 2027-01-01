// What the build does to the app's stylesheets (tools/postcss-appearance.mjs) and the type scale it reads
// (src/appearance/typeScale.ts): every size of type follows the member's text size, reading size or code size and is its
// own number at 100%; every reduced-motion block answers the member's choice as well as the device's, at the weight it
// had. Run over the real sheets, so a rule written tomorrow is held to the same.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import postcss from "postcss";
import { APP, SRC, load } from "./appearance-lib.mjs";

const { pillAppearance, FIXED, UNTRACKED, fixedBy, guarded, branches, scaledFont } = await import("../tools/postcss-appearance.mjs");
const T = await load("appearance/typeScale.ts");
const D = await load("appearance/device.ts");

const run = (css, file = "design/x.css") => postcss([pillAppearance()]).process(css, { from: join(SRC, file) }).css;
const SHEETS = readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".css")).map((f) => f.replaceAll("\\", "/"));
const built = new Map(SHEETS.map((f) => [f, run(readFileSync(join(SRC, f), "utf8"), f)]));

test("the size table of the spec, role by role, at every text size", () => {
  const TABLE = {
    "11/14": ["10/13", "10/13", "11/14", "12/15", "13/16", "14/18"],
    "12/16": ["10.5/14", "11/15", "12/16", "13/17", "14/19", "15/20"],
    "13/20": ["11/17", "12/18", "13/20", "14/22", "15/23", "16.5/25"],
    "15/24": ["13/20", "14/22", "15/24", "16/26", "17.5/28", "19/30"],
    "15/20": ["13/17", "14/18", "15/20", "16/22", "17.5/23", "19/25"],
    "18/26": ["15.5/22", "16.5/24", "18/26", "19.5/28", "21/30", "22.5/33"],
    "26/32": ["22/27", "24/29", "26/32", "28/35", "30/37", "32.5/40"],
  };
  for (const [role, row] of Object.entries(TABLE)) {
    const [size, line] = role.split("/").map(Number);
    assert.deepEqual(D.TEXT_STEPS.map((s) => `${T.fontPx(size, s / 100)}/${T.linePx(line, s / 100)}`), row, role);
  }
  assert.deepEqual(D.READING_STEPS.map((s) => `${T.fontPx(15, s / 100)}/${T.linePx(24, s / 100)}`), ["13.5/22", "14.5/23", "15/24", "16/25", "16.5/26", "18/29", "19.5/31"]);
  assert.deepEqual(D.CODE_STEPS.map((s) => `${T.fontPx(13, s / 100)}/${T.linePx(20, s / 100)}`), ["11/17", "12/18", "13/20", "14/22", "15/23", "16.5/25", "17.5/27"]);
});

test("at 100% every token is its own number, and the size of a field is never under 16px", () => {
  for (const n of T.SIZES) assert.equal(T.fontPx(n, 1), n);
  for (const n of T.LINES) assert.equal(T.linePx(n, 1), n);
  for (const s of [...D.TEXT_STEPS, ...D.READING_STEPS]) assert.ok(T.fontPx(16, s / 100) >= 16);
  const css = Object.fromEntries(T.typeScaleDecls("ui", true));
  assert.equal(css["--u-fs-13"], "max(11px, round(nearest, 13px * var(--u-scale), 0.5px))");
  assert.equal(css["--u-ls-20"], "round(nearest, 20px * var(--u-scale), 1px)");
  assert.match(css["--u-fs-16"], /^max\(16px, /);
});

test("a size of type becomes its token, its px the fallback; the text, what is read and code each their own", () => {
  assert.equal(run(".a{font:500 13px/20px var(--u-sans)}"), ".a{font:500 var(--u-fs-13,13px)/var(--u-ls-20,20px) var(--u-sans)}");
  assert.equal(run(".a{font:600 13px/1.25 var(--u-sans)}"), ".a{font:600 var(--u-fs-13,13px)/1.25 var(--u-sans)}");
  assert.equal(run(".a{font:400 12.5px/19px var(--pd-mono)}"), ".a{font:400 var(--u-fm-12_5,12.5px)/var(--u-lm-19,19px) var(--pd-mono)}");
  assert.equal(run(":root{--u-t-read:400 15px/24px var(--u-sans)}"), ":root{--u-t-read:400 var(--u-fr-15,15px)/var(--u-lr-24,24px) var(--u-read-font,var(--u-sans))}");
  assert.equal(run(".a{font-size:16px !important}"), ".a{font-size:var(--u-fs-16,16px) !important}");
  assert.equal(run(".a{font-size:7px;line-height:44px}"), ".a{font-size:max(7px,calc(7px * var(--u-scale,1)));line-height:calc(44px * var(--u-scale,1))}", "a size no token is made for still scales");
  assert.equal(run(".a{height:32px;line-height:32px}"), ".a{height:32px;line-height:32px}", "a line as tall as its box goes with the box");
  assert.equal(scaledFont("var(--u-t-ui,500 13px/20px var(--u-sans))", "ui"), "var(--u-t-ui,500 var(--u-fs-13,13px)/var(--u-ls-20,20px) var(--u-sans))");
  for (const same of [".a{font:inherit}", ".a{font-size:1em}", "@font-face{font-family:x;font-weight:100 900}", ".a{padding:13px 20px}"]) assert.equal(run(same), same);
});

test("a package's sheet is left as it is, one under a src/ of its own too", () => {
  const css = ".a{font-size:14px}@media (prefers-reduced-motion:reduce){.a{animation:none}}";
  const from = (path) => postcss([pillAppearance()]).process(css, { from: path }).css;
  assert.equal(from(join(APP, "node_modules/textglide/src/styles.css")), css);
  assert.notEqual(from(join(SRC, "design/styles.css")), css);
});

test("a sheet joined from several is read part by part, each as the file it came from: what never scales still does not", async () => {
  const { CASCADE } = await import("../chunks.ts");
  const pathOf = (s) => (existsSync(join(SRC, s)) ? join(SRC, s) : fileURLToPath(import.meta.resolve(s)));
  // What a node says, not how it is printed: a token the build writes in is spaced, and its block ended, as its file's first are.
  const said = (n) => (n.type === "decl" ? [n.prop, n.value, !!n.important] : n.type === "comment" ? n.text : [n.selector ?? `@${n.name} ${n.params}`, n.nodes?.map(said)]);
  let fixed = 0;
  for (const { name, sheets } of [...CASCADE.filter((r) => r.sheets !== "BASE"), { name: "every fixed sheet", sheets: [...new Set(FIXED.map(([f]) => f))] }]) {
    const files = sheets.map(pathOf);
    // As the build's own `@import` leaves it: one root under the joined file's name, each rule still saying its source.
    const root = postcss.parse("", { from: join(SRC, `${name}.cascade.css`) });
    for (const f of files) root.append(postcss.parse(readFileSync(f, "utf8"), { from: f }).nodes);
    const joined = postcss([pillAppearance()]).process(root, { from: join(SRC, `${name}.cascade.css`) }).root;
    const alone = files.flatMap((f) => postcss([pillAppearance()]).process(readFileSync(f, "utf8"), { from: f }).root.nodes.map(said));
    assert.deepEqual(joined.nodes.map(said), alone, name);
    fixed += sheets.filter((s) => FIXED.some(([f]) => f === s)).length;
  }
  assert.ok(fixed > FIXED.length / 2, "the sheets that hold fixed type are among them");
});

test("no sheet is left with a size of type that does not scale, but the ones listed with why", () => {
  const left = [];
  const used = new Set();
  for (const [f, css] of built) {
    if (f === "sidebar-pages/kit.css") continue; // read as text into a Page's own frame
    postcss.parse(css).walkDecls(/^(font|font-size)$|^--(u-)?t-|^--upn-/, (d) => {
      const rule = d.parent;
      if (rule.type !== "rule") return;
      const by = fixedBy(f, rule);
      by.forEach((i) => used.add(i));
      const bare = d.value.replace(/var\(--u-[fl][srm]-[\d_]+,\s*[\d.]+px\)/g, "").replace(/\b(?:max|clamp)\([^)]*(?:em|vw)[^)]*\)+/g, "");
      if (/\d+px/.test(bare) && !/calc\(/.test(bare) && !by.length && !/max\(16px/.test(d.value)) left.push(`${f}: ${rule.selector.slice(0, 80)} { ${d.prop}: ${d.value} }`);
    });
  }
  assert.deepEqual(left, []);
  assert.deepEqual(FIXED.filter((_, i) => !used.has(i)).map(([f, s]) => `${f} ${s}`), [], "every entry of FIXED still names a rule");
});

test("in a Library tile an archive's names keep the drawing's size, and a kind said in words follows the text size", () => {
  const css = postcss.parse(built.get("deliverables/library/showcase.css"));
  /** The type a rule of just this selector says, in every place it is said. */
  const type = (selector) => {
    const said = [];
    css.walkRules((r) => void (r.selectors.includes(selector) && r.walkDecls(/^(font|font-size|line-height)$/, (d) => said.push(`${d.prop}:${d.value}`))));
    return said;
  };
  assert.deepEqual(type(".sp-pack"), ["font:500 11px/16px var(--u-sans)"]);
  assert.deepEqual(type(".sp-format"), [], "it takes the tile's own");
  assert.deepEqual(type(".dlx-show"), ["font:500 var(--u-fs-11,11px)/var(--u-ls-16,16px) var(--u-sans)"]);
});

test("a Library tile's specimen layer is placed in its tile alone: .sp is also a spacer in Settings and an Outcome's split", () => {
  const said = [];
  postcss.parse(built.get("deliverables/library/showcase.css")).walkRules((r) => void said.push(...r.selectors.filter((s) => /\.sp(?![\w-])/.test(s))));
  assert.ok(said.length, "the layer is still placed");
  assert.deepEqual(said.filter((s) => !/^\.dlx-show[\s>]/.test(s)), []);
});

test("a helper's row is as tall as its name's line at every text size, so no g, y or p is cut above 100%", () => {
  const said = { height: [], name: [] };
  postcss.parse(built.get("thread/discussions.css")).walkRules((r) => {
    if (r.selectors.some((s) => /\.crw-w$/.test(s))) r.walkDecls(/^(?:(?:min-|max-)?(?:height|block-size))$/, (d) => said.height.push(`${d.prop}:${d.value}`));
    if (r.selectors.includes(".th .crw-n")) r.walkDecls("font", (d) => said.name.push(d.value));
  });
  assert.deepEqual(said.height, ["height:var(--u-ls-20,20px)"], "never a bare 20px: it clips what is past it");
  assert.deepEqual(said.name, ["var(--t-name)"]);
  assert.match(built.get("design/board9a.css"), /--t-name:600 var\(--u-fs-13,13px\)\/var\(--u-ls-20,20px\)/, "the name's line is the same token");
});

test("the scale's tokens are said once on the root, and again with round() where there is one", () => {
  const css = built.get("appearance/appearance.css");
  assert.doesNotMatch(css, /@pill-type-scale/);
  assert.equal(css.match(/--u-fs-13:/g).length, 2);
  assert.match(css, /@supports \(width: round\(nearest, 1px, 1px\)\) \{\s*:root \{/);
  const named = new Set();
  for (const c of built.values()) for (const m of c.matchAll(/var\((--u-[fl][srm]-[\d_]+)[,)]/g)) named.add(m[1]);
  for (const n of named) assert.ok(css.includes(`${n}:`), `${n} is read and never said`);
});

test("tracking is Latin's: each is its own number times --u-track, 1 where nothing says otherwise; none, inherited or a code's is left", () => {
  for (const [was, is] of [["-.01em", "calc(-.01em * var(--u-track,1))"], ["0.5px", "calc(0.5px * var(--u-track,1))"]]) assert.equal(run(`.a{letter-spacing:${was}}`), `.a{letter-spacing:${is}}`);
  assert.equal(run(".a{letter-spacing:.02em !important}"), ".a{letter-spacing:calc(.02em * var(--u-track,1)) !important}");
  for (const same of ["0", "0em", "0px", "normal", "inherit", "var(--x,.1em)"]) assert.equal(run(`.a{letter-spacing:${same}}`), `.a{letter-spacing:${same}}`);
  // Over the real sheets: every one of them, but the codes', and a sheet with the factor taken out is as it was written.
  const used = new Set();
  let tracked = 0;
  for (const [f, css] of built) {
    if (f === "sidebar-pages/kit.css") continue;
    postcss.parse(css).walkDecls("letter-spacing", (d) => {
      const i = UNTRACKED.findIndex(([sheet, sel]) => sheet === f && d.parent.selectors.some((s) => sel.test(s.replace(/\s+/g, " ").trim())));
      if (i >= 0) return void (used.add(i), assert.doesNotMatch(d.value, /--u-track/, f));
      if (/--u-track/.test(d.value)) return void tracked++;
      assert.match(d.value, /^(?:-?0(?:\.0+)?(?:em|px)?|normal|inherit)$/, `${f}: ${d.parent.selector} { letter-spacing: ${d.value} }`);
    });
  }
  assert.ok(tracked > 75, `${tracked}`);
  assert.equal(used.size, UNTRACKED.length, "every code left out still names a rule");
});

test("in Chinese no small size of the interface or of what is read goes under 11px, and English keeps its floors", () => {
  const css = postcss.parse(built.get("appearance/appearance.css"));
  const said = [];
  css.walkRules(":root:lang(zh)", (r) => r.walkDecls(/^--u-f[rsm]-/, (d) => said.push(`${d.parent.parent.type === "atrule" ? "round " : ""}${d.prop}: ${d.value}`)));
  const names = ["--u-fs-11", "--u-fs-11_5", "--u-fs-12", "--u-fs-12_5", "--u-fr-11", "--u-fr-11_5", "--u-fr-12", "--u-fr-12_5"];
  assert.deepEqual(said.filter((s) => s.startsWith("round ")).map((s) => /--[\w-]+/.exec(s)[0]), names);
  assert.deepEqual(said.filter((s) => !s.startsWith("round ")).map((s) => /--[\w-]+/.exec(s)[0]), names);
  for (const s of said) assert.match(s, /: max\(11px, /);
  for (const s of D.TEXT_STEPS) for (const n of [11, 11.5, 12, 12.5]) {
    assert.ok(T.fontPx(n, s / 100, true) >= 11, `${n} at ${s}`);
    assert.equal(T.fontPx(n, s / 100, true), Math.max(11, T.fontPx(n, s / 100)));
  }
  assert.equal(T.fontPx(10, 0.85, true), 10, "a count's figures keep their size");
  assert.equal(T.fontPx(12, 0.85), 10.5);
});

test("a rule for less motion is said for the member's choice too, on its own subject and at no more weight", () => {
  assert.equal(
    run("@media (prefers-reduced-motion:reduce){.a .b::after,.c>i{animation:none}}").replace(/\s+/g, " "),
    '@media (prefers-reduced-motion:reduce){.a .b:where(html:not([data-u-motion="full"]),html:not([data-u-motion="full"]) *)::after,.c>i:where(html:not([data-u-motion="full"]),html:not([data-u-motion="full"]) *){animation:none}}.a .b:where(html[data-u-motion="reduced"],html[data-u-motion="reduced"] *)::after,.c>i:where(html[data-u-motion="reduced"],html[data-u-motion="reduced"] *){animation:none}',
  );
  const moves = run("@media (prefers-reduced-motion: no-preference){.a{transition:x 1s}}");
  assert.match(moves, /\.a:where\(html:not\(\[data-u-motion="reduced"\]\)/);
  assert.match(moves, /\}\s*\.a:where\(html\[data-u-motion="full"\]/);
  const g = ":where(G)";
  for (const [from, to] of [
    ["a::before", "a:where(G)::before"],
    ["a:before", "a:where(G):before"],
    ["::view-transition-group(*)", ":where(G)::view-transition-group(*)"],
    ["a:is(b::x, c) > d", "a:is(b::x, c) > d:where(G)"],
    [".a\\:b", ".a\\:b:where(G)"],
    ['[x="::before"] i', '[x="::before"] i:where(G)'],
    [".s::-webkit-scrollbar-thumb:hover", ".s:where(G)::-webkit-scrollbar-thumb:hover"],
    ["*", "*:where(G)"],
  ]) assert.equal(guarded(from, g), to);
  assert.deepEqual(branches('a:is(b, c),d[x=","],e'), ["a:is(b, c)", 'd[x=","]', "e"]);
});

test("a motion block the pass could read wrong stops the build", () => {
  assert.throws(() => run("@media (prefers-reduced-motion:reduce) and (pointer:coarse){.a{color:red}}"), /say prefers-reduced-motion alone/);
  assert.throws(() => run("@media (prefers-reduced-motion:reduce){@keyframes k{to{opacity:1}}}"), /@keyframes/);
  assert.throws(() => run(".a{@media (prefers-reduced-motion:reduce){color:red}}"), /write the block round the rule/);
});

test("every motion block of the app answers the choice; no script asks the device by itself", () => {
  let blocks = 0;
  for (const [f, css] of built) {
    // Kits for pages in frames of their own, whose root is not the app's.
    if (f === "sidebar-pages/kit.css" || f === "cards2/kit/kit.css") continue;
    postcss.parse(css).walkAtRules("media", (m) => {
      if (!/prefers-reduced-motion/.test(m.params)) return;
      blocks++;
      m.walkRules((r) => {
        if (r.parent.type === "atrule" && /keyframes/.test(r.parent.name)) return;
        for (const s of branches(r.selector)) assert.match(s, /:where\(html:not\(\[data-u-motion=/, `${f}: ${s}`);
      });
    });
  }
  assert.ok(blocks > 100, `${blocks}`);
  // The Page kit's `tendSwitches` runs in a View's own frame, where the root is the View's.
  // `spatialTransition.ts` imports nothing (its units load it alone) and says the same answer itself.
  const MAY = new Set(["appearance/motion.ts", "sidebar-pages/switches.ts", "shell/spatialTransition.ts"]);
  assert.match(readFileSync(join(SRC, "shell/spatialTransition.ts"), "utf8"), /uMotion;\s*if \(choice === "reduced" \|\| choice === "full"\) return choice === "reduced";/);
  const asks = readdirSync(SRC, { recursive: true })
    .map((f) => f.replaceAll("\\", "/"))
    .filter((f) => /\.(ts|tsx|js|mjs)$/.test(f) && !/\.test\./.test(f) && !MAY.has(f))
    .filter((f) => /\(\s*prefers-reduced-motion/.test(readFileSync(join(SRC, f), "utf8")));
  assert.deepEqual(asks, []);
});

test("the build's config runs the pass, and the page's own boot styles answer the choice", () => {
  assert.match(readFileSync(join(APP, "vite.config.ts"), "utf8"), /css: \{ postcss: \{ plugins: \[pillAppearance\(\)\] \} \}/);
  const html = readFileSync(join(APP, "index.html"), "utf8");
  assert.match(html, /html:not\(\[data-u-motion=full\]\) \.boot i::after/);
  assert.match(html, /html\[data-u-motion=reduced\] \.boot i::after/);
  assert.equal(relative(APP, SRC), "src");
});
