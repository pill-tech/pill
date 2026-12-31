// The native drawers' sheet (thread/actionUi/action-ui.css) held to its locked spec (wiki
// architecture/native-action-ui/design-spec): what moves a streaming thread or shrinks a change to nothing is never in
// it, and depth is a tone step alone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const DIR = resolve(dirname(fileURLToPath(import.meta.url)), "../src/thread/actionUi");
const css = readFileSync(join(DIR, "action-ui.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, on, says]) => ({ on: on.trim(), says }));

test("the pane's widths are its own marks, never a container query, and no selector looks inside a row", () => {
  assert.match(css, /\.th\[data-pw~="ge600"\]/);
  assert.doesNotMatch(css, /@container|container-(?:type|name)|container\s*:/, "WebKit restyles a container's subtree every frame");
  assert.doesNotMatch(css, /:has\(/, "nor asks a row what it holds as pieces stream in");
  assert.doesNotMatch(css, /@media[^{]*(?:min|max)-width/, "the window's width is not the pane's");
});

test("no box that holds a change aligns its blocks", () => {
  for (const { on, says } of rules.filter((r) => /\.na-(?:code|diff|sec|con)(?![\w-])/.test(r.on))) assert.doesNotMatch(says, /justify-items|place-items/, on);
});

test("depth is a tone step: no outline, ring, border line or shadow, and no status dot", () => {
  for (const { on, says } of rules) {
    assert.doesNotMatch(says, /box-shadow|outline\s*:|drop-shadow/, on);
    for (const [, v] of says.matchAll(/(?:^|;)border(?:-(?:block|inline|top|bottom|left|right)[\w-]*)?:([^;]*)/g)) assert.equal(v.trim(), "0", on);
  }
  assert.doesNotMatch(readdirSync(DIR, { recursive: true }).filter((f) => /\.tsx$/.test(f)).map((f) => readFileSync(join(DIR, f), "utf8")).join("\n"), /class="[^"]*\bdot\b/);
});

test("controls and chips are capsules, sides are logical, and a title keeps its own direction", () => {
  for (const cls of [".na-btn", ".na-chip>span"]) assert.match(rules.find((r) => r.on === `.th ${cls}`).says, /border-radius:var\(--u-r-pill,999px\)/, cls);
  for (const { on, says } of rules) assert.doesNotMatch(says, /(?:margin|padding|inset|border)-(?:left|right)|text-align:(?:left|right)|(?:^|;)(?:left|right):/, on);
  assert.match(css, /text-align:match-parent/);
  assert.match(css, /unicode-bidi:plaintext/);
});

test("on a narrow pane a cell with nothing in it takes its dot with it; a record's state has room for its longest word", () => {
  const gone = rules.find((r) => /\[data-none\]/.test(r.on));
  assert.match(gone.on, /^\.th:not\(\[data-pw~="ge600"\]\) /, "a wide pane keeps its columns");
  assert.equal(gone.says, "display:none");
  const table = readFileSync(join(DIR, "kit/sections.tsx"), "utf8");
  assert.match(table, /data-none=\{at\(\) > 0 && !c\.flag && !row\[at\(\)\] \? "" : undefined\}/, "never what names the row, nor a yes or no, which says its own");
  assert.match(css, /\.na-rec\{grid-template-columns:var\(--na-cols,20px 40px minmax\(0,1fr\) 60px 60px 44px\);/, "Cancelled, whole");
  assert.match(table, /wide\(rows\.map\(\(r\) => r\.state\), 60\)/, "and wider where one of its words is, as a language says it");
});

test("under a finger every control has 44px of press", () => {
  const coarse = css.slice(css.indexOf("@media (pointer:coarse)"));
  assert.match(css, /@media \(pointer:coarse\)/);
  for (const cls of [".na-btn::after", ".na-link::after", ".na-path::after", ".na-more::after", ".na-href::after", "tr[data-go]"]) assert.ok(coarse.includes(cls), cls);
  for (const cls of [".na-link", ".na-path", ".na-href"]) assert.match(rules.find((r) => r.on === `.th ${cls}`).says, /display:inline-block/, `${cls}: pressed by its whole line, not its letters alone`);
});
