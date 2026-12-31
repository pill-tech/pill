// Right to left, what the sources say (itm_01MAHZJ5EFKZC4WVTYHZ6K8HW4): the kit sheet's head, Queue, the phone Inbox's
// rows, a price's words, wrapped titles, and two that are not about direction: an opened
// notice's moment under a finger, and a date field that follows Pill's theme rather than the device's.
// The same in a headless Chrome is uux-rtl-polish-wave2-live.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const raw = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"), {}, p.startsWith("usage/") ? AS_MARKUP : {});
const flat = (p) => raw(p).replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ");
/** Every rule (selector, body) of a sheet whose selector matches `sel`. */
const rules = (p, sel) => [...flat(p).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, s, b]) => [s.trim(), b.trim()]).filter(([s]) => sel.test(s));
const PHYSICAL = /(?:^|[;\s])(?:left|right|(?:margin|padding)-(?:left|right))\s*:|text-align\s*:\s*(?:left|right)/;
/** A `padding` of four values whose right and left differ. */
const uneven = (b) => [...b.matchAll(/(?:^|;)\s*padding\s*:([^;]*)/g)].some(([, v]) => ((w) => w.length === 4 && w[1] !== w[3])(v.trim().split(/\s+/)));

test("the kit sheet's head keeps its room by the direction, once, for every sheet", () => {
  const heads = rules("design/unified.css", /(?:^|\s)\.u-sheet-h$/).filter(([, b]) => /padding/.test(b));
  for (const want of ["padding-inline: 20px 12px;", "padding-inline: 16px 4px;"]) assert.ok(heads.some(([, b]) => b.includes(want)), want);
  for (const f of ["design/unified.css", "design/assistant.css", "asks/notice-sheet.css"]) for (const [s, b] of rules(f, /\.u-sheet-h$/)) assert.ok(!uneven(b) && !PHYSICAL.test(b), `${f} ${s}: ${b}`);
  assert.deepEqual(rules("asks/notice-sheet.css", /\.u-sheet-h$/), [], "a notice's sheet says no head room of its own");
});

test("Queue names no physical side, and its switch is the kit's", () => {
  for (const [f, sel] of [
    ["design/screens.css", /^(?=[^]*:where\(\.s10h\))[^]*\.(?:qh|qhn|qn|qf|qw|qr|qa|qhd|qeb|qm|qo|mhs)(?![\w-])/],
    ["design/r5a-work.css", /\.s10h .*\.(?:qes|qhd|q-sec|q-sh)/],
    ["design/copy-id.css", /\.s10h .*\.(?:qh|qeb|rn)\b[^,]*$/],
  ]) {
    const found = rules(f, sel).filter(([s]) => !s.includes(".pgh>.mhs"));
    assert.ok(found.length >= 3, `${f}: ${found.length} rules`);
    for (const [s, b] of found) assert.doesNotMatch(b, PHYSICAL, `${f} ${s}`);
  }
  const queue = raw("queue/Queue.tsx");
  assert.match(queue, /<Switch class="u-switch" checked=\{everywhere\(\)\}[^>]*aria-labelledby="q-all-l"[^]*?<i \/>\s*<\/Switch>/);
  assert.doesNotMatch(queue, /class="sw"/);
});

test("Queue's counts and times, a price, and a notice row's token are each a <bdi>", () => {
  const queue = raw("queue/Queue.tsx").replace(/\s+/g, " ");
  for (const w of ["} slots`}</bdi>", "<bdi>{`${g().length} queued`}</bdi>", "<bdi>{ran(queued())}</bdi>", "<bdi>{ran(now() - Number(x().running_since))}</bdi>", "{iso(w()[1])}"]) assert.ok(queue.includes(w), w);
  assert.match(raw("usage/UsageSettings.tsx").replace(/\s+/g, " "), /<bdi> \{rowSummary\(r\(\)\)\} <Show when=\{r\(\)\.own\}>\{" "\}from \{r\(\)\.own!\.from\}<\/Show> <\/bdi>/);
  assert.match(raw("asks/MobileInbox.tsx").replace(/\s+/g, " "), /class="mbi-att-s"> <bdi>\{a\(\)\.meta\}<\/bdi>/);
  assert.match(raw("asks/NeedsYou.tsx").replace(/\s+/g, " "), /class="akno-att-s"> <bdi>\{a\(\)\.meta\}<\/bdi>/);
  assert.match(raw("usage/UsageSettings.tsx").replace(/\s+/g, " "), /<bdi> \{rateWords\(p\(\)\.usdIn\)\} in, \{rateWords\(p\(\)\.usdOut\)\} out <\/bdi>/, "a dated price");
  assert.match(raw("asks/NoticeDetailSheet.tsx"), /fallback=\{<bdi>\{parts\(\)\.title \|\| "Notice"\}<\/bdi>\}/, "the sheet's plain title");
  assert.match(raw("project/NewProject.tsx"), /class="np-role-h">\{iso\(props\.role\.help\)\}/);
  assert.match(raw("asks/ProjectSetupEditor.tsx"), /class="aki-role-h">\s*<bdi>\{str\(value\(\)\?\.why\) \|\| x\.help\}<\/bdi>/);
});

test("an ask's and a notice's title is cut at its own end right to left, and its lines start on the page's edge", () => {
  const own = rules("asks/ask-view.css", /\.akv-t(?::not\(\[data-whole\]\))?>bdi:is\(\[dir=rtl\],\[dir=rtl\] \*\)$/);
  assert.deepEqual(own.map(([, b]) => b), ["display:block;text-align:-webkit-match-parent;text-align:match-parent", "overflow:hidden;text-overflow:ellipsis"]);
  assert.match(own[1][0], /:not\(\[data-whole\]\)/, "whole once pressed");
});

test("a Settings note reads its own way right to left, and the price editor's closed fold points the words' way", () => {
  assert.deepEqual(rules("design/accounts.css", /^:is\(\.u-set-lead,\.u-set-none/), [[":is(.u-set-lead,.u-set-none,.u-set-lead>span,.u-set-none>span):is([dir=rtl],[dir=rtl] *)", "unicode-bidi:plaintext;text-align:right"]]);
  const css = flat("design/rtl-chevrons.css");
  // The fold's mark is the sprite's chevron: it turns as every one does, and no rule of the editor's own turns it again.
  assert.doesNotMatch(css, /r5p-more/);
  assert.equal(raw("usage/UsageSettings.tsx").match(/<details class="r5p-more"[^\n]*>\n\s*<summary>\s*<Ic i="i-chev" class="ic s" \/>/g)?.length, 3);
  assert.deepEqual(rules("design/r5b-accounts-usage.css", /^\.r5p-more(?:\[open\])?>summary>\.ic$/).map(([, b]) => b), ["flex:none;color:var(--text-2);transition:transform .18s cubic-bezier(.16,1,.3,1)", "transform:rotate(90deg)", "transition:none"]);
});

test("a line cut right to left is cut by its own words' box, at its own end: a price, a one-line Inbox preview; an ask's part keeps its mark", () => {
  const CUT = "display:block;overflow:hidden;text-overflow:ellipsis;text-align:-webkit-match-parent;text-align:match-parent";
  assert.deepEqual(rules("design/accounts.css", /\.r5p-sum > \.u-set-v > bdi/), [[".u-set-prices .r5p-sum > .u-set-v > bdi:is([dir=rtl],[dir=rtl] *)", CUT]]);
  // Only where the preview is one line: the container's step and its twin, never the two-line one's base rule.
  const focus = flat("design/asks-focus.css");
  const RTL = ":is([dir=rtl],[dir=rtl] *)", ONE = "{display:block;white-space:nowrap;text-overflow:ellipsis}";
  for (const at of ["", ':where(.app.r27:not(.phn)>.main.akn>.akn-l[data-pw~="ge900"] *)']) assert.ok(focus.includes(`.bd .akno-w>:is(.akno-t,.akno-pv)${at}${ONE} .bd .akno-w>.akno-pv>bdi${RTL}${at}{${CUT}}`), `right after the wide row's own rule ${at}`);
  assert.equal(focus.split(".akno-pv>bdi").length, 3, "and nowhere else");
  assert.deepEqual(rules("design/asks-focus.css", /\.akv-q:is\(\[dir=rtl\]/), [[".bd .akq>.akq-h>.akv-q:is([dir=rtl],[dir=rtl] *)", "unicode-bidi:plaintext;text-align:right"]]);
});

test("a phone Inbox row's sender starts by its mark", () => {
  const [[, who]] = rules("asks/mobile-inbox.css", /^\.bd \.mbi \.mbi-who$/);
  assert.match(who, /text-align: start;/);
});

test("a notice's and a wiki page's words are left to the one rule every Markdown surface has", () => {
  // structured-content.css says it, held by rtl-bidi-chevrons.test.mjs. A second rule here would put `plaintext` back on a
  // table's cells, where WebKit swaps their room on each line that reads left to right.
  for (const f of ["design/pierre.css", "wiki/wiki.css"]) assert.deepEqual(rules(f, /\[data-markdown|\.wk-md|-words/).filter(([, b]) => b.includes("unicode-bidi:plaintext")), [], f);
});

test("an opened notice says its moment under a finger, on its page as in its sheet", () => {
  const view = raw("asks/NoticeView.tsx"), sheet = raw("asks/NoticeDetailSheet.tsx");
  for (const [f, t] of [["page", view], ["sheet", sheet]]) assert.match(t.replace(/\{\/\*[^]*?\*\/\}/g, ""), /<bdi>\s*(?:<time [^>]*>\s*)?\{\(finger\(\) \? dayClock : ago\)\(at\(\)\)\}\s*(?:<\/time>\s*)?<\/bdi>/, f);
  assert.match(sheet, /import \{ finger, [^}]*\} from "\.\/NoticeView";/, "one reading of a finger");
});

test("a date or time field follows Pill's theme, never the device's scheme", () => {
  const css = flat("design/r5b-accounts-usage.css");
  assert.doesNotMatch(css, /color-scheme/, "it takes the page's own (app.css, by data-mode)");
  assert.match(flat("design/app.css"), /html,body\{[^}]*color-scheme:dark\}/);
  assert.match(flat("design/app.css"), /html\[data-mode=paper\] body\{[^}]*color-scheme:light\}/);
});

test("the rule between two permission rows starts under the name and ends with the list, whichever way the page reads (itm_01MASXMPZFF36A184NPGMARWX5)", () => {
  const RULE = /\.u-perm ?\+ ?\.u-perm::before$/;
  const kit = rules("design/unified.css", RULE), panel = rules("cua/cua-access.css", RULE);
  assert.equal(kit.length, 2, "wide, and stacked");
  assert.match(kit[0][1], /inset-inline: calc\(var\(--u-ic\) \+ 12px\) 0;/);
  assert.match(kit[1][1], /inset-inline-end: -16px;/, "stacked, to the panel's own edge");
  assert.deepEqual(panel.map(([, b]) => b), ["inset-inline-end:0", "inset-inline-end:0"], "in the computer use panel, never past it");
  for (const [s, b] of [...kit, ...panel]) assert.doesNotMatch(b, PHYSICAL, s);
});
