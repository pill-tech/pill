// #13000: every Inbox row keeps its leading project (or Home) icon, in a project's own Inbox as in the whole Inbox.
// Only the project's name on the second line drops inside a project's own Inbox, where it would repeat the page.
// What only a page shows is checked in the source, as `uux-wave3-inbox.test.mjs` does.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const NEEDS = readFileSync(resolve(SRC, "asks/NeedsYou.tsx"), "utf8");

// A top-level function's source, from its `function` line to the next top-level declaration.
const fn = (name) => {
  const at = NEEDS.search(new RegExp(`^(export )?function ${name}\\(`, "m"));
  assert.ok(at >= 0, `${name} is in NeedsYou.tsx`);
  const rest = NEEDS.slice(at + 1);
  const end = rest.search(/^(export |\/\*\*|function |const |type |interface )/m);
  return end < 0 ? NEEDS.slice(at) : NEEDS.slice(at, at + 1 + end);
};

// The leading `.akr-pi` span of a row, up to its closing tag.
const mark = (src) => {
  const m = src.match(/<span class="akr-pi" aria-hidden="true">([\s\S]*?)\n\s*<\/span>/);
  assert.ok(m, "the row has its leading .akr-pi slot");
  return m[1];
};

const ICON = /^\s*<Show when=\{pid\(\)\} fallback=\{<Ic i="i-home" class="ic s" \/>\}>\s*<ProjectIcon name=\{str\(proj\(\)\?\.name\) \|\| "Project"\} icon=\{proj\(\)\?\.icon\} class="akp-i" \/>\s*<\/Show>\s*$/;

for (const row of ["AskRowItem", "NoticeRow"]) {
  test(`${row} always draws the project icon, Home when it has no project`, () => {
    const slot = mark(fn(row));
    assert.match(slot, ICON);
    assert.doesNotMatch(slot, /showProject/, "the mark is never gated on showProject");
  });
}

test("AskRowItem still names the project on its second line only outside a project's own Inbox", () => {
  const src = fn("AskRowItem");
  const l2 = src.slice(src.indexOf('<span class="l2">'));
  // Inside the one right-to-left isolate who asked reads in ("Cobalt, Hive", itm_01MADYCBPSW7G1PF692D8NJ60M).
  assert.match(l2, /^<span class="l2">\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<span class="akr-by" dir="auto">\s*<Show when=\{props\.showProject\}>\s*<ProjectTag project=\{pid\(\) \|\| null\} \/>/);
});

test("NoticeRow still names the project in who() only outside a project's own Inbox", () => {
  // Its sender is read as the phone's row and the sheet read it (`useNoticeFrom`), given its project and showProject.
  const src = fn("NoticeRow");
  assert.match(src, /const from = useNoticeFrom\(n, pid, \(\) => props\.showProject, true\);/);
  assert.match(src, /<span class="akr-who">\s*<bdi>\{from\.who\(\)\}<\/bdi>\s*<\/span>/);
  // There, the project (or Home) leads only when showProject is on: "{where}, {who}", else the sender alone. A row leaves
  // a project's Hive unsaid beside its project (`rowWho`); the open notice names it.
  const sheet = readFileSync(resolve(SRC, "asks/NoticeDetailSheet.tsx"), "utf8");
  assert.match(sheet, /const where = project\(\) \? str\(m\.projects\(\)\.find\(\(p\) => str\(p\.id\) === project\(\)\)\?\.name\) \|\| "Project" : "Home";/);
  assert.match(sheet, /return metaWords\(showProject\(\) && where, row \? rowWho\(r, showProject\(\) && !!project\(\)\) : r\);/);
});

test("NeedsYou passes showProject={!where} to the notices and every ask group", () => {
  const notices = NEEDS.match(/<NoticeGroup [^>]*\/>/g) ?? [];
  assert.equal(notices.length, 1);
  assert.match(notices[0], /showProject=\{!where\}/);
  const groups = NEEDS.match(/<GroupList [^>]*\/>/g) ?? [];
  assert.equal(groups.length, 3, "Blocking/Non-blocking, Snoozed and Settled");
  for (const g of groups) assert.match(g, /showProject=\{!where\}/);
  assert.ok(groups.some((g) => /k: "snoozed"/.test(g)));
  assert.ok(groups.some((g) => /k: "settled"/.test(g)));
});
