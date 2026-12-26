// Right to left by the `dir` attribute, never by `:dir()` (#33968 N3, job_01MA8DKFGAEGH9FRF8E8SE8F3S).
//
// The build's CSS target (vite.config.ts, `build.target: "es2022"`, Chrome 94 and up) is older than `:dir()` (Chrome
// 120), so Lightning CSS lowers `.x:dir(rtl)` to `.x:lang(ae, ar, arc, …)`: a list of right-to-left languages that a
// `dir="rtl"` page in any other language never matches. Every such rule was dead in the built app. A right-to-left rule
// says `:is([dir=rtl],[dir=rtl] *)` on the same compound instead: the same specificity as `:dir(rtl)` (one attribute),
// the element or anything under a `dir="rtl"` one, and passed through by the build untouched.
//
// The Views' kit alone may say it: the app takes it as text (`?raw`) and hands it to a View's frame as written, so no
// build lowers it. The test below holds it to that.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { extname, join } from "node:path";
import { transform } from "lightningcss";

const APP = join(import.meta.dirname, "..");
const SRC = join(APP, "src");
const DIST = join(APP, "dist", "assets");
/** The one stylesheet the build never reads as one. */
const RAW = join("src", "sidebar-pages", "kit.css");
const RTL = ":is([dir=rtl],[dir=rtl] *)";
/** What Lightning CSS writes for a lowered `:dir()`: a `:lang()` list of right-to-left languages. */
const LOWERED = /:lang\((?:ae|ar|arc|he|fa)\b/;
const noComments = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "");

function files(dir, out = []) {
  for (const n of readdirSync(dir)) {
    if (n === "node_modules" || n.startsWith(".")) continue;
    const p = join(dir, n);
    if (statSync(p).isDirectory()) files(p, out);
    else if ([".css", ".ts", ".tsx"].includes(extname(n))) out.push(p);
  }
  return out;
}

test("no stylesheet or inline style in the app says :dir(): the build would lower it to a dead :lang() list", () => {
  const found = [];
  for (const p of files(SRC)) {
    if (p === join(APP, RAW)) continue;
    const text = extname(p) === ".css" ? noComments(readFileSync(p, "utf8")) : readFileSync(p, "utf8");
    for (const m of text.matchAll(/[^\n{};]*:dir\([^)]*\)[^\n{;]*/g)) found.push(`${p.slice(APP.length + 1)}: ${m[0].trim()}`);
  }
  assert.deepEqual(found, []);
});

test("the kit, which may say :dir(), is only ever taken as text", () => {
  const taken = files(SRC).filter((p) => extname(p) !== ".css").flatMap((p) => [...readFileSync(p, "utf8").matchAll(/(?:from|import)\s*\(?\s*["']([^"']*\/kit\.css[^"']*)["']/g)].map((m) => `${p.slice(APP.length + 1)}: ${m[1]}`));
  assert.deepEqual(taken, [`${join("src", "sidebar-pages", "index.ts")}: ./kit.css?raw`]);
  for (const p of files(SRC).filter((p) => p.endsWith(".css"))) assert.doesNotMatch(noComments(readFileSync(p, "utf8")), /@import[^;]*kit\.css/, p);
});

test("the right-to-left rules say the dir attribute, on the compound :dir(rtl) stood on", () => {
  const rtl = files(SRC).filter((p) => p.endsWith(".css")).flatMap((p) => [...noComments(readFileSync(p, "utf8")).matchAll(/[^{}]*:is\(\[dir=rtl\],\[dir=rtl\] \*\)[^{}]*\{/g)].map((m) => m[0]));
  assert.ok(rtl.length >= 19, `the right-to-left rules: ${rtl.length}`);
});

test("Lightning CSS at the build's floor: :dir(rtl) is lowered to a language list, the attribute form is kept as written", () => {
  // es2022 as Vite hands it to Lightning CSS: Chrome 94, Edge 94, Firefox 93, Safari 16 (version << 16).
  const targets = { chrome: 94 << 16, edge: 94 << 16, firefox: 93 << 16, safari: 16 << 16 };
  const out = (css) => transform({ filename: "x.css", code: Buffer.from(css), minify: true, targets }).code.toString();
  assert.match(out(".a:dir(rtl)>.b{left:0}"), LOWERED, "why the app never says :dir()");
  assert.equal(out(`.a${RTL}>.b{left:0}`), `.a${RTL}>.b{left:0}`);
  assert.equal(out(`html[data-u-at=phone] .a${RTL}>.b{left:0}`), `html[data-u-at=phone] .a${RTL}>.b{left:0}`);
});

test("the build: no :dir() and no lowered :lang() list in any built stylesheet, and the attribute rules are there", { skip: !existsSync(DIST) && "no build" }, () => {
  const css = readdirSync(DIST).filter((n) => n.endsWith(".css"));
  assert.ok(css.length > 0, "a built app");
  let kept = 0;
  for (const n of css) {
    const text = readFileSync(join(DIST, n), "utf8");
    assert.doesNotMatch(text, /:dir\(/, `${n}: a :dir()`);
    assert.doesNotMatch(text, LOWERED, `${n}: a lowered :dir()`);
    kept += text.split(RTL).length - 1;
  }
  assert.ok(kept >= 19, `the right-to-left rules in the build: ${kept}`);
});
