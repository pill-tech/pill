// Unified UX Stage 3 wave U6-W2 (UNIFIED_SPEC 7.9; section 9 slices Wiki 4, 5, 6, 7 and 9; A5, A8, A19, B9, R16),
// read with no page:
//   Wiki 4  the bar on the body's edges and the 264px list; the "Changed" line leaves the bar under 840px of pane, the
//           list goes behind "Docs" under 720px;
//   Wiki 5  "On this doc" a 200px column in the margin from 1520px of pane, the reading column not moving; else a menu;
//   Wiki 6  the phone: the list a root, a page a pushed screen with its title in the bar alone, "Edit" first under
//           "More", "About this doc" at its end, Back one place at a time (ruling 51);
//   Wiki 7  sub-wikis: the tree, names and counts from the slugs, the list's order, nested ones closed unless on the
//           way, the 12px step for four levels, search over pages and sub-wikis, the trail, and the move picker;
//   Wiki 9  Hive Review: one control, choices sent as made with no Save, Start then "Started" and "Already running";
//   and U6-W1's residuals R1 (the zero-weight chip exclusion), N3 and N4.
// The pure parts (`wiki/words`, `wiki/wikiLinks`) are run; the rules are read from the stylesheet and the sources.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load } from "./ts.mjs";

// Node resolves solid-js to its server build, which runs no effects: the effect checks need the client's own build.
const require = createRequire(import.meta.url);
const solid = await import(pathToFileURL(join(dirname(require.resolve("solid-js/package.json")), "dist/solid.js")).href);

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const css = read("wiki/wiki.css");
const flat = css.replace(/\/\*[\s\S]*?\*\//g, "");
const wiki = read("wiki/Wiki.tsx");
const folderSrc = read("wiki/WikiFolder.tsx");
const moveSrc = read("wiki/WikiMove.tsx");
const reviewSrc = read("wiki/HiveReviewModal.tsx");
const bodySrc = read("wiki/WikiBody.tsx");

const W = await load("wiki/words");
const L = await load("wiki/wikiLinks");

/** The stylesheet with every at-rule's block taken out: its top-level rules alone. */
function topLevel(text) {
  let out = "";
  let i = 0;
  while (i < text.length) {
    const at = text.indexOf("@", i);
    if (at < 0) {
      out += text.slice(i);
      break;
    }
    out += text.slice(i, at);
    const open = text.indexOf("{", at);
    let depth = 0;
    let j = open;
    for (; j < text.length; j++) {
      if (text[j] === "{") depth++;
      else if (text[j] === "}" && --depth === 0) break;
    }
    i = j + 1;
    out += "}";
  }
  return out;
}
const top = topLevel(flat);

/** The declarations of the one rule whose selector list is exactly `selector`: a top-level rule, or one in `within`. */
function rule(selector, within = top) {
  const at = within.split("}").map((r) => r.split("{")).filter((p) => p.length >= 2 && p[p.length - 2].trim() === selector);
  assert.equal(at.length, 1, `one rule for ${selector}, found ${at.length}`);
  return at[0][at[0].length - 1];
}
/** The bodies of every at-rule block with this exact head (`@container wiki (max-width:839.98px)`), joined: a sheet may
 *  open the same `@media` more than once (wiki.css's one-line coarse block for the code header's buttons, then the last). */
function block(head) {
  const bodies = [];
  for (let i = flat.indexOf(head + "{"); i >= 0; i = flat.indexOf(head + "{", i + 1)) {
    let depth = 0, j = i + head.length;
    for (; j < flat.length; j++) {
      if (flat[j] === "{") depth++;
      else if (flat[j] === "}" && --depth === 0) break;
    }
    if (j >= flat.length) throw new Error(`unclosed ${head}`);
    bodies.push(flat.slice(i + head.length + 1, j));
  }
  assert.ok(bodies.length > 0, `a block ${head}`);
  return bodies.join("}");
}
const has = (decls, prop, value) => assert.match(decls, new RegExp(`(^|;)\\s*${prop}\\s*:\\s*${value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*(;|$)`), `${prop}: ${value} in "${decls}"`);

const page = (slug, extra = {}) => ({ id: `wk_${slug}`, slug, title: extra.title ?? slug.split("/").pop(), ...extra });
const DAY = 24 * 60 * 60 * 1000;
const NOW = 100 * DAY;
const fresh = { verified_at: NOW };
const PAGES = [
  page("rules", fresh),
  page("about", fresh),
  page("runbooks/index", { ...fresh, title: "Runbooks overview" }),
  page("runbooks/recovery/restore-a-backup", { ...fresh, title: "Restore a backup" }),
  page("runbooks/recovery/drills/fire", { ...fresh, title: "Fire drill" }),
  page("runbooks/deploy", { ...fresh, title: "Deploy" }),
  page("reports-and-findings/q3", { ...fresh, title: "Q3" }),
];

// ---- Wiki 4: the bar and the list -----------------------------------------------------------------------------------

test("Wiki 4: the bar stands on the body's edges: its first part as wide as the list, the page's part on the column's two edges", () => {
  has(rule(".wk .wk-bar"), "grid-template-columns", "var(--wk-nav) minmax(0,1fr)");
  has(rule(".wk .wk-bp"), "padding", "8px var(--wk-edge)");
  // The list's part ends where the list's rows end: the nav's own 8px end padding.
  has(rule(".wk .wk-barl"), "padding-block", "8px");
  has(rule(".wk .wk-barl"), "padding-inline", "16px 8px");
  has(rule(".wk .wk-nav"), "padding-block", "0 16px");
  has(rule(".wk .wk-nav"), "padding-inline", "16px 8px");
  has(rule(".wk .wk-app"), "grid-template-columns", "var(--wk-nav) minmax(0,1fr)");
  assert.match(flat, /\.wk\{--wk-nav:264px;/);
  // The page part: its name, "Changed … by …", "On this doc", "Edit" and "More".
  assert.match(wiki, /class="wk-bn"/);
  assert.match(wiki, /<p class="wk-bc">\s*Changed <span class="num">/);
  assert.match(wiki, /class="wk-btn sec wk-edit"[^\n]*onClick=\{\(\) => setMode\("edit"\)\}>\s*Edit\s*</);
  // Named for the bar's page, which holds the last page while the next one loads (contact-wikis locks barPage).
  assert.match(wiki, /label=\{`More for \$\{str\(barPage\(\)\?\.title\)\}`\}/);
});

test("Wiki 4: under 840px of pane the Changed line leaves the bar; under 720px the list goes behind Docs", () => {
  assert.equal(W.CHANGED_MIN, 840);
  assert.equal(W.LIST_MIN, 720);
  has(rule(".wk .wk-bc", block("@container wiki (max-width:839.98px)")), "display", "none");
  const narrow = block("@container wiki (max-width:719.98px)");
  has(rule(".wk>*", narrow), "--wk-nav", "0px");
  has(rule(".wk>.wk-app", narrow), "grid-template-columns", "minmax(0,1fr)");
  // Measured on the Wiki's own pane, not the window.
  assert.deepEqual(W.wikiLayout(841), { changed: true, list: true, tocColumn: false });
  assert.deepEqual(W.wikiLayout(839), { changed: false, list: true, tocColumn: false });
  assert.deepEqual(W.wikiLayout(720), { changed: false, list: true, tocColumn: false });
  assert.deepEqual(W.wikiLayout(719), { changed: false, list: false, tocColumn: false });
  assert.deepEqual(W.wikiLayout(0), { changed: true, list: true, tocColumn: true }, "not measured yet reads as wide");
  assert.match(wiki, /new ResizeObserver\(\(\[e\]\) => e && setPaneW\(/);
  assert.match(wiki, /const narrow = \(\) => !phone\(\) && !layout\(\)\.list;/);
  // "Docs": an icon button, the list in the kit's sheet, Hive Review at its foot.
  assert.match(wiki, /class="wk-ib wk-pages" aria-label="Docs"/);
  assert.match(wiki, /<Sheet open=\{narrow\(\) && pagesOpen\(\)\} title="Docs"/);
  assert.match(wiki, /<Show when=\{lp\.inSheet && loaded\(\) && !empty\(\) && hiveProject\(\)\}>\s*\{\(id\) => \(\s*<div class="wk-foot">\s*<HiveReviewButton/);
  // The old stacked column under 640px is gone: "Docs" replaces it.
  assert.doesNotMatch(flat, /\.wk \.wk-app\{grid-template-columns:minmax\(0,1fr\);grid-auto-rows:max-content/);
});

test("Wiki 4: a list row is one row high (32px, 44px under a finger) and ends in the pin and the freshness word; a fresh page shows none", () => {
  const row = rule(".wk .wk-row");
  has(row, "min-height", "var(--u-row)");
  assert.match(row, /padding-block:0;padding-inline:calc\(12px \+ var\(--wk-base, 0px\) \+ var\(--wk-step\) \* 12px\) 12px/);
  // M9: a pinned page that is not fresh shows both its pin and its word.
  assert.match(folderSrc, /<Show when=\{pinned\(\) && !props\.word\}>\s*<Ic i="i-pin" class="ic wk-pi" \/>[\s\S]{0,120}<\/Show>\s*<Show when=\{f\(\) !== "fresh"\}>/);
  assert.deepEqual(W.FRESHNESS_WORDS, { fresh: "Fresh", aging: "Aging", stale: "Stale", needs_review: "Needs review" });
});

// ---- Wiki 5: "On this doc" -----------------------------------------------------------------------------------------

test("Wiki 5: a 200px column in the margin from 1520px of the Wiki's pane, the reading column not moving; else a menu", () => {
  assert.equal(W.TOC_MIN, 1520);
  assert.equal(W.wikiLayout(1519).tocColumn, false);
  assert.equal(W.wikiLayout(1520).tocColumn, true);
  // At a 1440px window the pane is at most 1440 less the sidebar: the menu.
  assert.equal(W.wikiLayout(1440).tocColumn, false);
  // The column sits between two equal margins in both cases, so the margin's column coming or going moves nothing.
  has(rule(".wk .wk-read"), "grid-template-columns", "minmax(0,1fr) minmax(0,min(100%,var(--u-read-col))) minmax(0,1fr)");
  has(rule(".wk .wk-read>:not(.wk-toc)"), "grid-column", "2");
  has(rule(".wk .wk-toc"), "display", "none");
  const wide = rule(".wk .wk-toc", block("@container wiki (min-width:1520px)"));
  has(wide, "grid-column", "3");
  has(wide, "width", "200px");
  has(wide, "position", "sticky");
  assert.doesNotMatch(flat, /1256px/);
  assert.match(wiki, /<Show when=\{!tocColumn\(\)\}>\s*<TocMenu \/>/);
  assert.match(wiki, /<Menu\s+label="On this doc"/);
});

test("Wiki 5 (Review 1 P1-4, P2-2): On this doc is the page's drawn headings, by the very anchors they carry", () => {
  // What WikiBody drew, as `mark()` reads it: the rendered words of every heading, its level, and whether it sits in a
  // quote or a callout. The entries and the anchors come from one pass, so they always agree.
  const drawn = [
    { text: "WIKI_SLUG_MOST", level: 2, quoted: false },
    { text: "See deploy", level: 2, quoted: false }, // `## See [[runbooks/deploy]]`, as drawn
    { text: "Q&A", level: 2, quoted: false }, // `## Q&amp;A`, as drawn
    { text: "Setup", level: 2, quoted: true }, // `> ## Setup`
    { text: "Setup", level: 2, quoted: false },
    { text: "Keys and tokens", level: 3, quoted: false },
    { text: "deep", level: 4, quoted: false },
    { text: "Title", level: 1, quoted: false },
    { text: "  ", level: 2, quoted: false },
  ];
  const { ids, outline } = L.markHeadings(drawn);
  assert.deepEqual(ids.slice(0, 5), ["wiki_slug_most", "see-deploy", "qa", "setup", "setup-1"]);
  assert.deepEqual(outline, [
    { text: "WIKI_SLUG_MOST", id: "wiki_slug_most", level: 2 },
    { text: "See deploy", id: "see-deploy", level: 2 },
    { text: "Q&A", id: "qa", level: 2 },
    { text: "Setup", id: "setup-1", level: 2 },
    { text: "Keys and tokens", id: "keys-and-tokens", level: 3 },
    { text: "Title", id: "title", level: 2 },
  ]);
  // Every entry names an anchor that is drawn.
  for (const h of outline) assert.ok(ids.includes(h.id), h.id);
  assert.equal(L.sameOutline(outline, outline.map((h) => ({ ...h }))), true);
  assert.equal(L.sameOutline(outline, outline.slice(1)), false);
  // WikiBody publishes them from the headings it marks, quotes and callouts told apart; the Wiki reads that list.
  assert.match(bodySrc, /const \{ ids, outline \} = markHeadings\(/);
  assert.match(bodySrc, /quoted: !!h\.closest\("\.wk-co, blockquote, \[data-markdown=blockquote\]"\)/);
  assert.match(bodySrc, /props\.onHeadings\(outline\)/);
  assert.match(wiki, /onHeadings=\{setHeads\}/);
  assert.match(wiki, /const toc = \(\) => \(page\(\) && mode\(\) === "read" \? heads\(\) : \[\]\);/);
  // Nothing parses the page's Markdown for headings any more.
  assert.equal(typeof L.outline, "undefined");
  // M7: a level-3 entry in the menu steps in by an em space, which does not collapse.
  assert.match(wiki, /h\.level === 3 \? `\\u2003\$\{h\.text\}` : h\.text/);
});

test("Review 1 P1-4 and N2: a hostile heading or title line is read in linear time", () => {
  const hostile = "# " + "[[a|".repeat(32 << 10);
  let t = performance.now();
  assert.equal(W.withoutTitle(hostile, "x"), hostile);
  assert.ok(performance.now() - t < 100, `withoutTitle on a hostile heading took ${performance.now() - t} ms`);
  const hashes = "# a" + "#".repeat(64 << 10) + "x";
  t = performance.now();
  assert.equal(W.withoutTitle(hashes, "nope"), hashes);
  assert.ok(performance.now() - t < 100, `withoutTitle on a run of # took ${performance.now() - t} ms`);
  const spaces = "#" + " ".repeat(64 << 10) + "x";
  t = performance.now();
  W.withoutTitle(spaces, "x");
  assert.ok(performance.now() - t < 100, `withoutTitle on a run of spaces took ${performance.now() - t} ms`);
  // The same heading drawn and marked: one pass, no pattern over its words.
  t = performance.now();
  const r = L.markHeadings([{ text: "[[a|".repeat(32 << 10), level: 1, quoted: false }]);
  assert.equal(r.outline.length, 1);
  assert.ok(performance.now() - t < 200, `markHeadings took ${performance.now() - t} ms`);
  // withoutTitle still does what it did.
  assert.equal(W.withoutTitle("# Restore a backup\n\nBody", "restore a backup"), "Body");
  assert.equal(W.withoutTitle("\n  # Title ##  \r\n\n\nBody\nmore", "Title"), "Body\nmore");
  assert.equal(W.withoutTitle("# Title#x\nBody", "Title#x"), "Body");
  assert.equal(W.withoutTitle("# C#\nBody", "C"), "Body");
  assert.equal(W.withoutTitle("#Title\nBody", "Title"), "#Title\nBody", "no space after # is no heading");
  assert.equal(W.withoutTitle("# Other\nBody", "Title"), "# Other\nBody");
  assert.equal(W.withoutTitle("# Title", "Title"), "");
  assert.equal(W.withoutTitle("## Title\nBody", "Title"), "## Title\nBody", "only a first-level heading is the title");
});

// ---- Wiki 6: the phone ----------------------------------------------------------------------------------------------

test("Wiki 6: the list is a root, its name alone in the bar with Hive Review and New doc; no screen says its name twice", () => {
  // A project's wiki is pushed from the project's page (spec #31374): Back to where it was opened from, then its name
  // in the bar's voice, Hive Review and New doc.
  assert.match(wiki, /aria-label=\{rootBackLabel\(\)\} title=\{rootBackLabel\(\)\} onClick=\{rootBack\}>[\s\S]{0,200}<ContactBack icon \/>[\s\S]{0,300}<h1 class="wk-pushn">\{isProject\(\) \? "Wiki" : wikiTitle\(\)\}<\/h1>[\s\S]{0,200}<HiveReviewButton project=\{id\(\)\} class="wk-btn wk-hive wk-quiet" \/>[\s\S]{0,300}aria-label="New doc"/);
  has(rule(".wk.wk-ph .wk-rootn"), "font", "var(--u-t-title)");
  has(rule(".wk.wk-ph .wk-pushn"), "font", "var(--u-t-bar)");
  has(rule(".wk.wk-ph .wk-pushn"), "text-overflow", "ellipsis");
  // A page's body does not say its title again on the phone: the bar's name carries the title and its focus.
  assert.match(wiki, /<Show when=\{!props\.phone\}>\s*<Trail scope=\{props\.scope\} path=\{slug\(\)\} \/>\s*<h2 id="wk-dt"/);
  assert.match(wiki, /<h1 class="wk-pushn" id=\{making\(\) \? undefined : folder\(\) !== null \? "wk-ovt" : "wk-dt"\}/);
  assert.match(folderSrc, /<Show when=\{!props\.phone\}>\s*<header class="wk-dh">/);
  // The search field is 44px on the phone.
  assert.match(flat, /\.wk\.wk-ph \.wk-search input,[^{]*\{height:44px\}/);
});

test("Wiki 6: Edit is first under More on the phone, Show in the sub-wiki after the pin, About this doc at the end", () => {
  const more = wiki.slice(wiki.indexOf("const moreItems"), wiki.indexOf("const onMore"));
  const order = ['value: "edit"', 'value: "history"', 'value: "pin"', 'value: "show"', 'value: "move"', 'value: "verify"', 'value: "flag"', 'value: "archive"'].map((v) => more.indexOf(v));
  assert.ok(order.every((i) => i >= 0), "every item is there");
  assert.deepEqual([...order].sort((a, b) => a - b), order, "in the spec's order");
  assert.match(more, /if \(phone\(\) && !p\.archived\) items\.push\(\{ value: "edit", label: "Edit"/);
  assert.match(more, /label: "Move to", sub: fixed \? "Rules stays at the top" : undefined, disabled: off \|\| fixed/);
  assert.match(more, /if \(phone\(\) && folderOf\(s\)\) items\.push\(\{ value: "show", label: `Show in \$\{subName\(folderOf\(s\)\)\}`/);
  assert.match(wiki, /<h3 id="wk-abt">\{props\.title \?\? "About this doc"\}<\/h3>/);
  assert.match(wiki, /<Show when=\{props\.phone\}>\s*<About page=\{p\(\)\} rules=\{projectOnly\(props\.scope\)\} \/>/);
  for (const dt of ["Place", "Changed", "Pinned"]) assert.match(wiki, new RegExp(`<dt>${dt}</dt>`));
  assert.equal(W.placeWords("runbooks/recovery").shown, "Runbooks, Recovery");
});

test("Wiki 6: Back goes one step, and from a screen opened by its address to the sub-wiki it sits in, or the list", () => {
  assert.match(wiki, /goBack\(wikiPlace\(props\.scope, u \? \{ folder: u \} : \{\}\)\)/);
  assert.match(wiki, /if \(s\) return folderOf\(s\) \|\| null;/);
  assert.match(wiki, /return f \? folderOf\(f\) \|\| null : null;/);
  // Back stays an icon, named for where it goes ("Back to Runbooks"; K14's backLabel).
  // M1: named for where it really goes: the screen it was opened from, else the place it sits in.
  assert.match(wiki, /return backName\(up\(\) \? subName\(up\(\)!\) : "Wiki"\);/);
  assert.match(wiki, /class="wk-ib wk-back" aria-label=\{backLabel\(\)\} title=\{backLabel\(\)\}/);
  // The drawer's Back on the list is gone: the list is a root (the dock is under it).
  assert.doesNotMatch(wiki, /setDrawer/);
});

// ---- Wiki 7: sub-wikis ----------------------------------------------------------------------------------------------

test("Wiki 7: the tree, the names and the counts come from the slugs; the overview page is no row and is not counted", () => {
  const t = W.topicTree(PAGES);
  assert.deepEqual(t.folders.map((f) => [f.path, f.name]), [["playbooks", "Playbooks"], ["reports-and-findings", "Reports and findings"], ["runbooks", "Runbooks"]]);
  const facts = W.folderFacts(t, () => false);
  assert.deepEqual(facts.get("runbooks"), { pages: 3, folders: 1, look: false });
  assert.equal(W.holdsWords(facts.get("runbooks")), "3 docs, 1 sub-wiki");
  assert.equal(W.holdsWords(facts.get("runbooks/recovery")), "2 docs, 1 sub-wiki");
  assert.equal(W.holdsWords(facts.get("playbooks")), "No docs yet");
  assert.equal(W.isOverview("runbooks/index"), true);
  assert.equal(W.isOverview("index"), false, "a page called index at the top is a page");
  assert.deepEqual(W.listedPages(W.folderAt(t, "runbooks")).map((p) => p.slug), ["runbooks/deploy"]);
  // Empty sub-wikis are not stored: only Playbooks is drawn with nothing in it.
  assert.equal(W.topicTree([page("x/y", { archived: true })].filter((p) => !p.archived)).folders.length, 1);
});

test("Wiki 7: the list's order: top pages first (Rules first) under no heading, then sections, Playbooks first; inside, sub-wikis first", () => {
  const order = W.treeOrder(W.topicTree(PAGES)).map((p) => p.slug);
  assert.deepEqual(order, ["rules", "about", "reports-and-findings/q3", "runbooks/recovery/drills/fire", "runbooks/recovery/restore-a-backup", "runbooks/deploy"]);
  // A lone "Docs" heading for screen readers only (A19 point 22); a section heading is the link to its screen.
  assert.match(wiki, /<h2 class="sr">Docs<\/h2>/);
  assert.match(wiki, /<h2 class="wk-sh">\s*<FolderLink id=\{id\(\)\}/);
  assert.match(wiki, /fallback=\{<p id=\{listId\(\)\} class="wk-nil">No docs yet<\/p>\}/);
});

test("Wiki sidebar: every sub-wiki, a top-level section too, folds from its heading and starts closed off the way to what is on show", () => {
  const none = new Set();
  // Sections share the nested sub-wikis' rule and their kept opens and closes (`pill.wiki.open/shut.<scope>`).
  assert.equal(W.nestOpen("runbooks", "rules", none, none), false, "closed beside a top-level doc");
  assert.equal(W.nestOpen("runbooks", null, none, none), false, "closed on the phone's list");
  assert.equal(W.nestOpen("runbooks", "runbooks/recovery/restore-a-backup", none, none), true, "open on the way to a deep link");
  assert.equal(W.nestOpen("runbooks", "runbooks", none, none), true, "open on its own screen");
  const k = W.toggled("runbooks", false, none, none);
  assert.equal(W.nestOpen("runbooks", "runbooks/deploy", k.open, k.shut), false, "closed by the member, even on the way");
  const sec = wiki.slice(wiki.indexOf("function Section("), wiki.indexOf("// ------------------------------------------------------------------ the screen"));
  assert.match(sec, /const on = \(\) => props\.ctx\.isOpen\(path\(\)\);/);
  assert.match(sec, /<section class="wk-sec" aria-labelledby=\{id\(\)\} data-open=\{on\(\) \? "" : undefined\}>/);
  assert.match(sec, /<div class="wk-shr" data-holds=\{holds\(\) && !on\(\) \? "" : undefined\} data-current=\{here\(\) \? "" : undefined\}>/);
  assert.match(sec, /<button type="button" class="wk-nc" aria-expanded=\{on\(\) \? "true" : "false"\} aria-controls=\{on\(\) \? listId\(\) : undefined\}/);
  assert.match(sec, /onClick=\{\(\) => props\.ctx\.toggle\(path\(\), !on\(\)\)\}/);
  assert.match(sec, /<Show when=\{on\(\)\}>\s*<Show when=\{!empty\(\)\}/);
  // A section's rows sit 12px in from its heading by the list's base, so B9's four nested steps stay whole (Step 3 P2-3).
  assert.match(sec, /<Inside folder=\{props\.folder\} depth=\{0\} ctx=\{props\.ctx\} \/>/);
  has(rule(".wk .wk-sec>.wk-list"), "--wk-base", "12px");
  // The phone's heading name pushes its screen and leaves the list as it was: no open kept for it (Step 3 P2-2).
  assert.match(sec, /if \(!props\.ctx\.phone\) props\.ctx\.toggle\(path\(\), true\);\s*props\.ctx\.onFolder\(\);/);
  // The heading's focus ring keeps the row's rounding; the chevron's ring goes inside, clear of the list's edge.
  has(rule(".wk .wk-sh"), "border-radius", "inherit");
  has(rule(".wk .wk-nc:focus-visible"), "outline-offset", "-2px");
  // One disclosure control: no chevron inside the heading's link (the phone's once was).
  assert.doesNotMatch(sec.slice(sec.indexOf("<FolderLink"), sec.indexOf("</FolderLink>")), /i-chev/);
  // A tight rhythm for closed sections; the full row is the hover and current ground.
  has(rule(".wk .wk-sec"), "margin-top", "0");
  has(rule(".wk .wk-top+.wk-sec"), "margin-top", "12px");
  has(rule(".wk .wk-sec[data-open]+.wk-sec"), "margin-top", "10px");
  has(rule(".wk .wk-shr:hover"), "background", "var(--wk-hover)");
  has(rule(".wk .wk-shr[data-current]"), "background", "var(--wk-fill)");
  has(rule(".wk .wk-shl"), "flex", "1 1 auto");
  has(rule(".wk .wk-sec>.wk-nil"), "padding-inline", "24px 12px");
  has(rule(".wk.wk-ph .wk-sec>.wk-nil"), "padding-inline", "0");
  has(rule(".wk .wk-shr"), "min-height", "var(--u-row)");
  assert.doesNotMatch(rule(".wk .wk-shr"), /(min-)?height:(32|28|24)px/);
});

test("Wiki sidebar: the list never scrolls sideways; its grids hold their tracks to the nav's width", () => {
  for (const sel of [".wk .wk-nav", ".wk.wk-ph .wk-nav"]) has(rule(sel), "overflow-x", "hidden");
  // The Docs sheet's list clips without becoming a scroller: the sheet's body scrolls and the search sticks to it.
  has(rule(".wk-pagesheet .wk-insheet .wk-nav"), "overflow-x", "clip");
  has(rule(".wk-pagesheet .wk-insheet .wk-nav"), "min-width", "0");
  has(rule(".wk-pagesheet .wk-insheet .wk-tools"), "background", "var(--u-surf)");
  has(rule(".wk-pagesheet .wk-tools .wk-ib:focus-visible"), "outline-offset", "-2px");
  // Hive Review stands on the clipped list's start edge at the sheet's foot: its ring goes inside too (#33141 m1).
  has(rule(".wk-pagesheet .wk-foot .wk-btn:focus-visible"), "outline-offset", "-2px");
  has(rule(".wk .wk-nav"), "overflow-y", "auto");
  has(rule(".wk.wk-ph .wk-nav"), "overflow-y", "auto");
  has(rule(".wk-pagesheet .wk-insheet .wk-nav"), "overflow-y", "visible");
  has(rule(".wk-pagesheet .wk-insheet .wk-nav"), "max-width", "100%");
  for (const sel of [".wk .wk-list", ".wk .wk-sec", ".wk .wk-rt", ".wk .wk-ovs", ".wk .wk-srt"]) {
    has(rule(sel), "grid-template-columns", "minmax(0,1fr)");
    has(rule(sel), "min-width", "0");
  }
  has(rule(".wk .wk-list>li"), "min-width", "0");
  for (const sel of [".wk .wk-tools", ".wk .wk-sh", ".wk .wk-shr", ".wk .wk-nest"]) {
    has(rule(sel), "min-width", "0");
    has(rule(sel), "max-width", "100%");
  }
});

test("Wiki 7: nested sub-wikis start closed except on the way to what is on show; the member's opens and closes are kept", () => {
  const none = new Set();
  assert.equal(W.nestOpen("runbooks/recovery", "runbooks/recovery/restore-a-backup", none, none), true, "on the way");
  assert.equal(W.nestOpen("runbooks/recovery/drills", "runbooks/recovery/restore-a-backup", none, none), false, "closed at first");
  assert.equal(W.nestOpen("runbooks/recovery", "runbooks/recovery", none, none), true, "the sub-wiki on show is open");
  assert.equal(W.nestOpen("runbooks/rec", "runbooks/recovery/x", none, none), false, "a prefix is no sub-wiki");
  let k = W.toggled("runbooks/recovery/drills", true, none, none);
  assert.equal(W.nestOpen("runbooks/recovery/drills", "about", k.open, k.shut), true, "opened by the member, kept");
  k = W.toggled("runbooks/recovery", false, k.open, k.shut);
  assert.equal(W.nestOpen("runbooks/recovery", "runbooks/recovery/restore-a-backup", k.open, k.shut), false, "closed by the member, even on the way");
  assert.equal(W.openKey("prj_A"), "pill.wiki.open.prj_A");
  // Kept on the device for each project, as main keeps the closed ones.
  const m = new Map();
  const s = { getItem: (x) => m.get(x) ?? null, setItem: (x, v) => m.set(x, v), removeItem: (x) => m.delete(x) };
  W.writeKept(s, W.openKey("prj_A"), new Set(["a/b"]));
  assert.deepEqual([...W.readKept(s, W.openKey("prj_A"))], ["a/b"]);
  assert.deepEqual([...W.readKept(s, W.openKey("prj_B"))], []);
  // A closed one holding what is on show has its name in the name weight.
  assert.match(flat, /\.wk \.wk-nr:is\(\[data-holds\],\[data-current\]\) \.wk-nn\{font:var\(--t-name\)\}/);
});

test("Wiki 7: a nested name steps in 12px a level and stops after four, in a row box that stays on one edge (B9)", () => {
  assert.equal(W.STEP_MOST, 4);
  assert.deepEqual([0, 1, 2, 3, 4, 5].map(W.stepOf), [0, 1, 2, 3, 4, 4]);
  assert.match(rule(".wk .wk-nn"), /padding:0 4px 0 calc\(12px \+ var\(--wk-base, 0px\) \+ var\(--wk-step\) \* 12px\)/);
  // The row's box, ground and focus ring stay put: only the name's padding steps, never a margin or the row's width.
  assert.doesNotMatch(rule(".wk .wk-nr"), /margin|padding/);
  // Two controls: the name opens the screen; a chevron of the tap size opens or closes it in place and turns a quarter.
  has(rule(".wk .wk-nc"), "width", "var(--u-tap)");
  has(rule(".wk .wk-nc[aria-expanded=true] .wk-chv"), "transform", "rotate(90deg)");
  assert.match(wiki, /aria-label=\{`\$\{on\(\) \? "Close" : "Open"\} \$\{props\.folder\.name\}`\}/);
  // No folder icon, no count, no guide lines.
  assert.doesNotMatch(flat, /border-left:1px solid var\(--line\)/);
  assert.doesNotMatch(wiki, /i-folder/);
});

test("Wiki 7: search over pages and sub-wikis keeps the typed text and folds a place more than three deep", () => {
  const deep = [...PAGES, page("a/b/c/d/e/page", { ...fresh, title: "Deep page" }), page("a/b/c/d/e/other", { ...fresh, title: "Other" })];
  const r = W.searchWiki(deep, "re");
  assert.deepEqual(r.hits.filter((h) => h.kind === "folder").map((h) => h.path), ["runbooks/recovery", "reports-and-findings"], "sub-wikis first, by name");
  assert.equal(r.hits.findIndex((h) => h.kind === "page") > r.hits.findLastIndex((h) => h.kind === "folder"), true, "then pages");
  assert.equal(r.status, `${r.hits.filter((h) => h.kind === "page").length} docs, 2 sub-wikis`);
  assert.equal(r.hits.some((h) => h.kind === "page" && h.page.slug === "runbooks/index"), false, "the overview page is no hit");
  assert.deepEqual(W.placeWords("a/b/c/d/e"), { shown: "A, …, E", whole: "A, B, C, D, E" });
  assert.deepEqual(W.placeWords(""), { shown: "Top of the wiki", whole: "Top of the wiki" });
  assert.deepEqual(W.hitPlace("runbooks/recovery", true), { shown: "Sub-wiki in Runbooks", whole: "Sub-wiki in Runbooks" });
  assert.deepEqual(W.hitPlace("runbooks/recovery/restore-a-backup", false).shown, "Runbooks, Recovery");
  assert.equal(W.searchWiki(deep, "zzz").status, "No docs match.");
  assert.equal(W.searchWiki(deep, "drill").status, "1 doc, 1 sub-wiki");
  // The typed text is the list's own signal: opening a hit leaves it as typed.
  assert.doesNotMatch(wiki.slice(wiki.indexOf("const pick = "), wiki.indexOf("const toList")), /setQuery/);
});

test("Wiki 7: the trail: a link a sub-wiki from the top down, none for a top page, the middle folded past four parts", () => {
  assert.deepEqual(W.trailOf("about"), { head: [], folded: [], tail: [] });
  assert.deepEqual(W.trailOf("runbooks/recovery/restore-a-backup").head.map((p) => p.name), ["Runbooks", "Recovery"]);
  assert.deepEqual(W.trailOf("runbooks/recovery").head.map((p) => p.folder), ["runbooks"], "a sub-wiki's trail stops above it");
  const t = W.trailOf("a/b/c/d/e/page");
  assert.deepEqual([t.head, t.folded, t.tail].map((x) => x.map((p) => p.name)), [["A"], ["B", "C"], ["D", "E"]]);
  has(rule(".wk .wk-tl"), "height", "24px");
  assert.match(folderSrc, /<Menu\s+label=\{`\$\{t\(\)\.folded\.length\} more sub-wikis`\}/);
});

test("Wiki 7: the sub-wiki's screen: Sub-wikis and Pages rows of 48px, the overview under a rule; More holds Move folder and Write an overview", () => {
  has(rule(".wk .wk-sr"), "min-height", "48px");
  has(rule(".wk .wk-ovi"), "border-top", "1px solid var(--u-rule)");
  assert.match(folderSrc, /<h3 id="wk-ovf">Sub-wikis<\/h3>/);
  assert.match(folderSrc, /<h3 id="wk-ovp">Docs<\/h3>/);
  assert.match(folderSrc, /<p>No docs here yet<\/p>\s*<p class="wk-eh">Add a doc, or move one here\.<\/p>/);
  assert.match(folderSrc, /No sub-wiki at this address/);
  // "Move folder" leaves the screen's body for its "More" (A19 point 13), with "Write an overview".
  assert.doesNotMatch(folderSrc, /Move folder/);
  assert.deepEqual(W.subWikiMore({ folder: "runbooks", movable: true, overview: null, online: true, history: false, about: false }), [
    { value: "move", label: "Move folder", disabled: false },
    "-",
    { value: "overview", label: "Write an overview", disabled: false },
    "-",
    { value: "new", label: "New doc here", disabled: false },
  ]);
  assert.match(wiki, /openMove\(\{ scope: props\.scope, from: f, folder: true/);
  assert.equal(W.pickerTitle(true, 5), "Move 5 docs to");
  assert.equal(W.pickerTitle(false, 1), "Move to");
});

test("Wiki 7: the picker: a radio list of places in list order, Here now, no typed folder, a search past about 12", () => {
  const t = W.topicTree(PAGES);
  const places = W.placesOf(t);
  assert.deepEqual(places.map((p) => [p.path, p.depth]), [["", 0], ["playbooks", 1], ["reports-and-findings", 1], ["runbooks", 1], ["runbooks/recovery", 2], ["runbooks/recovery/drills", 3]]);
  assert.equal(W.placeLabel(places[5]), "Drills, in Runbooks, Recovery");
  assert.deepEqual(W.placesOf(t, "runbooks").map((p) => p.path), ["", "playbooks", "reports-and-findings"], "a sub-wiki never into itself");
  assert.equal(W.PLACES_SEARCH_FROM, 12);
  assert.match(moveSrc, /<legend class="sr">Place<\/legend>/);
  assert.match(moveSrc, /type="radio"/);
  assert.match(moveSrc, /"Here now"/);
  assert.match(moveSrc, /<Show when=\{places\(\)\.length > PLACES_SEARCH_FROM\}>/);
  assert.doesNotMatch(moveSrc, /<datalist/, "no place as typed text over the browser's own list");
});

test("Wiki 7: Name in the address keeps main's checks; left alone it renames nothing; Move is off while nothing would change or it collides", () => {
  const pages = [...PAGES, page("runbooks/restore-a-backup", fresh)];
  const from = "runbooks/recovery/restore-a-backup";
  assert.deepEqual(W.pickProblem(from, "runbooks/recovery", "restore-a-backup", pages), { off: true, why: "" }, "nothing would change");
  assert.deepEqual(W.pickProblem(from, "runbooks", "restore-a-backup", pages), { off: true, why: "This place already has a doc with this address. Move that one first, or pick another place." });
  assert.deepEqual(W.pickProblem(from, "", "restore-a-backup", pages), { off: false, why: "" }, "to the top, its name kept");
  assert.equal(W.pickProblem(from, "", "Bad Name", pages).off, true);
  assert.equal(W.pickProblem(from, "", "", pages).off, true);
  // The name field starts as the page's own last part: Move sends the chosen place and then that part.
  assert.match(moveSrc, /const \[name, setName\] = createSignal\(props\.m\.from\.slice\(here \? here\.length \+ 1 : 0\)/);
  assert.match(moveSrc, /<span class="wk-lb">Name in the address<\/span>/);
  assert.match(moveSrc, /send\("wiki\.move", \{ \.\.\.scopeArgs\(props\.m\.scope\), from: props\.m\.from, to, recursive: props\.m\.folder \}\)/);
});

test("Wiki 7: New sub-wiki: its checks in words, added first by Move with the same checks, made only when the page moves", () => {
  assert.equal(W.newSubProblem("", "runbooks"), "Give it a name.");
  assert.equal(W.newSubProblem("!!!", "runbooks"), "Use letters and numbers.");
  assert.equal(W.newSubProblem("Drills", "a/b/c/d/e"), "A sub-wiki can sit at most 5 deep. Pick a place higher up.");
  assert.equal(W.newSubProblem("Drills", "a/b/c/d"), "");
  assert.equal(W.newSubPath("Fire Drills", "runbooks"), "runbooks/fire-drills");
  assert.equal(W.NEW_NAME_MOST, 60);
  assert.equal(W.madeWords("Drills", false), "Drills is made when the doc moves in.");
  assert.equal(W.alreadyWords("Drills"), "Drills was already there.");
  assert.match(moveSrc, /const made = add\(\);\s*if \(made === null\) return;\s*dest = made;/);
  assert.match(moveSrc, /It goes in \{chosenName\(\)\}\./);
});

test("Wiki 7: Cancel and Close stay live while a move is on its way, Move reads Moving, a toast tells the outcome; Sent to Needs You is kept", () => {
  assert.doesNotMatch(moveSrc, /aria-disabled=\{stuck\(\)/, "main's hold on Cancel and Close is gone");
  assert.match(moveSrc, /<button type="button" class="wk-btn sec wkm-cancel" onClick=\{\(\) => props\.close\(\)\}>/);
  assert.match(moveSrc, /\{sending\(\) \? "Moving" : "Move"\}/);
  assert.match(moveSrc, /if \(gone\) return toast\(\{ text: moveToast\(false, to, props\.m\.folder\), tone: "fault" \}\);/);
  assert.equal(W.moveToast(true, "runbooks/recovery/restore-a-backup"), "Moved to Recovery");
  assert.equal(W.moveToast(true, "restore-a-backup"), "Moved to the top of the wiki");
  assert.equal(W.moveToast(false, "x"), "The doc did not move");
  // A refusal from the hub is said in the hub's words; the page stays open at its new address, focus on its title.
  assert.match(moveSrc, /a\.ok \? FAILED\(props\.m\.folder\) : plain\(a\.reason, FAILED\(props\.m\.folder\)\)/);
  assert.match(moveSrc, /land\(props\.m\.folder \? "wk-ovt" : "wk-dt"\)/);
  assert.match(moveSrc, /Sent to Inbox/);
  assert.match(moveSrc, /Open in Inbox/);
});

// ---- Wiki 9: Hive Review --------------------------------------------------------------------------------------------

test("Wiki 9: one control: a loop and how often in its title while scheduled; not shown until loaded; beside New doc on an empty wiki", () => {
  assert.equal(W.scheduleTitle("every_day"), "Scheduled every day");
  assert.equal(W.scheduleTitle("every_15m"), "Scheduled every 15 minutes");
  assert.equal(W.scheduleTitle("off"), "");
  assert.equal(W.scheduleTitle("nonsense"), "");
  assert.match(reviewSrc, /<Show when=\{cadence\(\) !== "off"\}>\s*<Ic i="i-loop"/);
  assert.doesNotMatch(wiki, /wk-sched|Scheduled: /, "no second Scheduled: button");
  assert.match(wiki, /<Show when=\{loaded\(\) && !empty\(\) && hiveProject\(\)\}>\{\(id\) => <HiveReviewButton project=\{id\(\)\} \/>\}<\/Show>/);
  assert.match(wiki, /New doc\s*<\/button>\s*<Show when=\{hiveProject\(\)\}>\{\(id\) => <HiveReviewButton project=\{id\(\)\} \/>\}<\/Show>/);
});

test("Wiki 9: choices under Run on schedule are sent as made, with no Save; a refusal goes back and says Not saved", () => {
  assert.doesNotMatch(reviewSrc, />\s*Save\s*</);
  assert.doesNotMatch(reviewSrc, /Schedule off|"Saved"/);
  // Refused, the select goes back to what stands then (the copy without the refused command), never to a value read
  // before it was sent, which would undo a later pick still on its way.
  assert.match(reviewSrc, /void set\(\{ cadence: v \}, \(\) => \(el\.value = cadence\(\)\)\)/);
  assert.doesNotMatch(reviewSrc, /const was = cadence\(\)|el\.value = was/);
  // How often's choices are made once, at the module's top: the select is never handed a new list while a pick is on
  // its way (a new list draws its options again, over the pick).
  assert.match(reviewSrc, /^const CADENCE_OPTIONS = CADENCES\.map\(\(\[value, name\]\) => \(\{ value, name \}\)\);$/m);
  assert.match(reviewSrc, /options=\{CADENCE_OPTIONS\}/);
  assert.doesNotMatch(reviewSrc, /options=\{CADENCES\.map/);
  // Select and the switch read the schedule's row, which the device draws at once from the command (`@pill/sync`'s
  // prediction): no local state of their own that could disagree with it.
  assert.match(reviewSrc, /const cadence = \(\) => cadenceOf\(schedule\(\)\?\.cadence\);/);
  assert.match(reviewSrc, /checked=\{onUnlessOff\(schedule\(\)\?\.skip_when_inactive\)\}/);
  assert.match(reviewSrc, /send\("wiki\.review_schedule_set", \{ project: props\.project, \.\.\.args \}\)/);
  assert.match(reviewSrc, /toast\(\{ text: "Not saved", tone: "fault" \}\)/);
  // The switch only while a schedule is on and the hub takes the field (G35), with the project page's own help words.
  assert.match(reviewSrc, /<Show when=\{skips\(\) && cadence\(\) !== "off"\}>/);
  assert.match(reviewSrc, /takes\(settings\(\) \?\? \[\], "wiki\.review_schedule_set", "skip_when_inactive"\)/);
  assert.match(reviewSrc, /\{WORDS\.reviewSkip\}/);
  assert.match(reviewSrc, /label="Disable Wiki review when inactive"/);
});

test("Wiki 9: Start pressed twice reads Started then Already running; a failure says so in the spec's words", () => {
  assert.deepEqual(W.startOutcome({ ok: true, output: { thread: "thr_1", started: true } }), { said: "started", thread: "thr_1", why: "" });
  assert.deepEqual(W.startOutcome({ ok: true, output: { thread: "thr_1", started: false } }), { said: "running", thread: "thr_1", why: "" });
  assert.equal(W.startOutcome({ ok: false, reason: "wiki.review_start: busy" }).why, "Hive Review did not start. Try again.");
  assert.equal(W.START_WORDS.started, "Started");
  assert.equal(W.START_WORDS.running, "Already running");
  assert.equal(W.START_WORDS.starting, "Starting");
  assert.equal(W.startToast("running"), "Hive Review is already running");
  // Held in name and dimmed while on its way, never switched off (ruling 48); the line keeps its room.
  assert.match(reviewSrc, /aria-disabled=\{said\(\) === "starting" \|\| !online\(\) \? "true" : undefined\}/);
  assert.doesNotMatch(reviewSrc, /disabled=\{starting\(\)\}/);
  has(rule(".wkr .wkr-said"), "min-height", "16px");
  has(rule(".wkr .wkr-said"), "margin-top", "4px");
  has(rule(".wkr .wkr-sch"), "margin-top", "12px");
  // The second button is there from the first, dimmed while no review has run.
  assert.match(reviewSrc, /aria-disabled=\{last\(\) \? undefined : "true"\}/);
  assert.match(reviewSrc, /\{thread\(\) \? "Open the review thread" : "Open the last review"\}/);
  for (const line of ["Reviews stale and flagged docs, and outcomes closed lately", "Merges duplicates and removes facts that no longer hold", "Archives docs nobody needs", "Checks what the docs say against Recall and current work"]) assert.match(reviewSrc, new RegExp(line));
});

// ---- U6-W1 residuals ------------------------------------------------------------------------------------------------

test("U6-W1 R1: the chip exclusion carries no weight, so a link to a page not written keeps its dash and a callout title's link its colour", () => {
  assert.match(flat, /\.wk \.wk-md a\.wk-lnk:where\(:not\(\.ech\)\),\.wk \.wk-md\.pz-w \[data-markdown=a\]:where\(:not\(\.ech\)\)\{/);
  assert.doesNotMatch(flat, /a\.wk-lnk:not\(\.ech\)/);
  // Specificity: `.wk .wk-md a.wk-lnk:where(...)` is (0,3,1); the missing-page rule (0,4,1) and the callout title's
  // link (0,4,1) come after it and outrank it.
  const spec = (sel) => {
    const s = sel.replace(/:where\([^)]*\([^)]*\)\)|:where\([^)]*\)/g, "");
    const ids = (s.match(/#[\w-]+/g) ?? []).length;
    const cls = (s.match(/\.[\w-]+|\[[^\]]+\]|:(?!:)[\w-]+/g) ?? []).length;
    const els = (s.match(/(^|[\s>+~])[a-z]+/g) ?? []).length;
    return ids * 10000 + cls * 100 + els;
  };
  assert.ok(spec(".wk .wk-md a.wk-lnk[data-missing]") > spec(".wk .wk-md a.wk-lnk:where(:not(.ech))"));
  assert.ok(spec(".wk .wk-cot .wk-cotw a.wk-lnk") > spec(".wk .wk-md a.wk-lnk:where(:not(.ech))"));
  has(rule(".wk .wk-md a.wk-lnk[data-missing]"), "text-decoration-style", "dashed");
  // N1: the doc comment no longer says Caution takes the fault colour.
  assert.doesNotMatch(bodySrc.split("\n").slice(20, 40).join("\n"), /fault col/i);
});

test("U6-W1 N3 and N4: a nested callout's diagram on its own step; on the phone a callout after another inside a callout meets it at -12px", () => {
  has(rule(".wk .wk-co .wk-mmd"), "--wk-dia-surf", "var(--u-step)");
  has(rule(".wk .wk-co .wk-co"), "--u-step", "var(--u-panel)");
  has(rule(".wk .wk-cob"), "gap", "12px");
  has(rule(".wk.wk-ph .wk-cob .wk-co+.wk-co"), "margin-top", "-12px");
  has(rule(".wk.wk-ph .wk-co+.wk-co"), "margin-top", "-16px");
});

// ---- Step 4 fix round (Review 1 #10679, Hive audit #10684) -------------------------------------------------------

test("Review 1 P1-2: Move with a typed, not added New sub-wiki name goes into that new place, never the old one", () => {
  const t = W.topicTree(PAGES);
  const places = W.placesOf(t);
  // The page at the top, Runbooks chosen, "Drills" typed and Move pressed straight away.
  let r = W.resolveAdd("Drills", "runbooks", places);
  assert.deepEqual([r.path, r.existing], ["runbooks/drills", null], "a new place inside the chosen one");
  let plan = W.planMove("about", r.path, "about", PAGES);
  assert.deepEqual(plan, { off: false, why: "", to: "runbooks/drills/about" }, "sent into the new place, not to runbooks/about");
  assert.equal(W.moveToast(true, plan.to), "Moved to Drills");
  // A page already in Runbooks: before the fix the move was off with nothing said; now it goes into the new place.
  plan = W.planMove("runbooks/deploy", W.resolveAdd("Drills", "runbooks", places).path, "deploy", PAGES);
  assert.deepEqual(plan, { off: false, why: "", to: "runbooks/drills/deploy" });
  // A name that is already there is chosen instead, and the move goes there.
  r = W.resolveAdd("Recovery", "runbooks", places);
  assert.deepEqual([r.path, r.existing?.path], ["runbooks/recovery", "runbooks/recovery"]);
  assert.equal(W.planMove("about", r.path, "about", PAGES).to, "runbooks/recovery/about");
  // A refused name holds the move.
  assert.deepEqual(W.resolveAdd("!!!", "runbooks", places), { path: null, existing: null, why: "Use letters and numbers." });
  // The component uses the path add() returns, read in the same step, never chosen() read back.
  const submit = moveSrc.slice(moveSrc.indexOf("const submit = async"), moveSrc.indexOf("const from = hashOf"));
  assert.match(submit, /let dest = untrack\(chosen\);/);
  assert.match(submit, /const plan = planMove\(props\.m\.from, dest, untrack\(name\), untrack\(pages\), props\.m\.folder, rules\);/);
  assert.match(submit, /const to = plan\.to;/);
  assert.doesNotMatch(submit, /chosen\(\)/);
  assert.match(moveSrc, /const add = \(\): string \| null => \{/);
});

test("Review 1 P1-2, on the runtime: a signal just written reads its old value until the flush, as the fix assumes", () => {
  const { createRoot, createSignal, flush } = solid;
  createRoot((dispose) => {
    const [x, setX] = createSignal("a");
    setX("b");
    // What the old submit() did: read the place straight after choosing it.
    const read = x();
    flush();
    assert.ok(read === "a" || read === "b");
    assert.equal(x(), "b");
    dispose();
  });
});

test("Review 1 P1-3: re-picking the page on show (a same-address go) never resets the editor", () => {
  const { createRoot, createSignal, createEffect, flush } = solid;
  let guarded = 0;
  let bare = 0;
  let setPlace;
  let dispose;
  createRoot((d) => {
    dispose = d;
    const [place, set] = createSignal({ slug: "runbooks/deploy", folder: null });
    setPlace = set;
    createEffect(
      () => [place().slug, place().folder],
      (v, was) => {
        if (!W.addressChanged(v, was)) return;
        guarded++;
      },
    );
    createEffect(
      () => [place().slug, place().folder],
      () => {
        bare++;
      },
    );
  });
  flush();
  assert.equal(guarded, 1);
  // go() hands over a new place object for the same address: an effect with no guard runs again.
  setPlace({ slug: "runbooks/deploy", folder: null });
  flush();
  assert.equal(guarded, 1, "the guarded effect does nothing for the same address");
  assert.ok(bare >= 1);
  setPlace({ slug: "about", folder: null });
  flush();
  assert.equal(guarded, 2, "another page resets it");
  setPlace({ slug: null, folder: "runbooks" });
  flush();
  assert.equal(guarded, 3, "a sub-wiki resets it");
  dispose();
  assert.equal(W.addressChanged(["a", null], undefined), true);
  assert.equal(W.addressChanged(["a", null], ["a", null]), false);
  assert.equal(W.addressChanged(["a", null], ["b", null]), true);
  assert.equal(W.addressChanged([null, ""], [null, null]), true);
  // The Wiki's effect is keyed on the page shown (the default page too) and guarded.
  assert.match(wiki, /\(\) => \[shownSlug\(\), folder\(\)\] as const,\s*\(v, was\) => \{\s*if \(!addressChanged\(v, was\)\) return;/);
  assert.match(wiki, /const shownSlug = \(\) => slug\(\) \?\? \(folder\(\) === null && !phone\(\) && open\(\) \? str\(open\(\)!\.slug\) : null\);/);
});

test("Review 1 P2-1: under a finger every list, picker and sheet control is the tap height, the trail a 44px press area", () => {
  has(rule(".wk .wk-row"), "min-height", "var(--u-row)");
  has(rule(".wk .wk-shl"), "min-height", "var(--u-row)");
  has(rule(".wk .wk-nr"), "min-height", "var(--u-row)");
  has(rule(".wk .wk-nn"), "min-height", "var(--u-row)");
  has(rule(".wk .wk-nc"), "height", "var(--u-tap)");
  has(rule(".wk .wk-tocl"), "min-height", "var(--u-row)");
  has(rule(".wkm .wkm-find input"), "height", "var(--u-tap)");
  has(rule(".wkm .wkm-pl"), "min-height", "var(--u-row)");
  has(rule(".wkm .wk-btn"), "height", "var(--u-tap)");
  has(rule(".wkr .wk-btn"), "height", "var(--u-tap)");
  const coarse = block("@media (pointer:coarse)");
  has(rule(".wk .wk-tl::before", coarse), "inset", "calc((24px - var(--u-tap)) / 2) -8px");
  has(rule(".wk .wk-tl", coarse), "min-width", "calc(var(--u-tap) - 16px)");
  // None of the rules this wave added writes a fixed 32px, 28px or 24px height.
  for (const sel of [".wk .wk-row", ".wk .wk-shl", ".wk .wk-nr", ".wk .wk-nn", ".wk .wk-nc", ".wk .wk-tocl", ".wkm .wkm-pl", ".wkm .wk-btn", ".wkr .wk-btn"]) {
    assert.doesNotMatch(rule(sel), /(min-)?height:(32|28|24)px/, sel);
  }
  // M4: a dimmed control is the token's dim (ruling 48), never .5.
  assert.doesNotMatch(flat, /opacity:\.5[;}]/);
  has(rule(".wkm .wk-btn[aria-disabled=true]"), "opacity", "var(--u-dim)");
  has(rule(".wkr .wk-btn[aria-disabled=true]"), "opacity", "var(--u-dim)");
});

test("Review 1 P2-3: no not-found state shows or is announced before the wiki's rows have loaded", () => {
  assert.match(wiki, /const settled = \(\) => loadedList\.loaded\(\);/);
  assert.match(wiki, /loaded=\{settled\}[\s\S]{0,200}onHeadings=\{setHeads\}/);
  assert.match(wiki, /pages=\{all\}\s*loaded=\{settled\}\s*phone=\{phone\(\)\}/);
  assert.match(folderSrc, /const known = \(\) =>\s*!!props\.folder \|\| \(projectOnly\(props\.scope\) && props\.path === PLAYBOOKS\) \|\| !props\.path \|\| !props\.loaded\(\) \|\| props\.pages\(\)\.some\(\(p\) => p\.slug === `\$\{props\.path\}\/\$\{FOLDER_INDEX\}`\);/, "an archived overview alone still makes a sub-wiki");
});

test("Review 1 P2-4: a sub-wiki's overview opens its screen and keeps every action of a page in the sub-wiki's More", () => {
  // Its address opens the sub-wiki's screen (UNIFIED_SPEC 7.9, Addresses).
  assert.match(wiki, /return s\.kind === "wiki" && s\.slug && !isOverview\(s\.slug\) \? s\.slug : null;/);
  assert.match(wiki, /if \(s\.slug\) return isOverview\(s\.slug\) \? folderOf\(s\.slug\) : null;/);
  const ov = { archived: false, version: 4 };
  const items = W.subWikiMore({ folder: "runbooks", movable: true, overview: ov, online: true, history: false, about: false }).filter((x) => x !== "-");
  assert.deepEqual(
    items.map((x) => x.value),
    ["move", "ov-edit", "ov-history", "ov-about", "ov-verify", "ov-flag", "ov-archive", "new"],
  );
  assert.equal(items.find((x) => x.value === "ov-edit").label, "Edit the overview");
  assert.equal(items.find((x) => x.value === "ov-history").sub, "Version 4");
  assert.equal(items.some((x) => x.value === "overview"), false, "no Write an overview once there is one");
  // An archived overview can be brought back and its history read.
  assert.deepEqual(
    W.subWikiMore({ folder: "runbooks", movable: false, overview: { archived: true, version: 2 }, online: true, history: true, about: false }).filter((x) => x !== "-").map((x) => [x.value, x.label]),
    [["ov-history", "Hide the overview's history"], ["ov-unarchive", "Unarchive the overview"], ["new", "New doc here"]],
  );
  // Offline, every action that sends is off.
  assert.ok(W.subWikiMore({ folder: "playbooks", movable: false, overview: ov, online: false, history: false, about: false }).filter((x) => x !== "-" && x.value !== "ov-history" && x.value !== "ov-about").every((x) => x.disabled));
  // The screen says the overview's freshness, and shows its editor, history, about and flag form from those items.
  assert.match(wiki, /<Notes page=\{ov\(\)\} of="The overview:" paths=\{isProject\(\)\} \/>/);
  assert.match(wiki, /fallback=\{<Editor scope=\{props\.scope\} page=\{overview\(\)\}/);
  assert.match(wiki, /<About page=\{ov\(\)\} title="About the overview" rules=\{isProject\(\)\} \/>/);
  assert.match(wiki, /<History scope=\{props\.scope\} slug=\{str\(ov\(\)\.slug\)\}/);
  assert.match(wiki, /<FlagForm scope=\{props\.scope\} slug=\{str\(ov\(\)\.slug\)\}/);
});

test("Review 1 minors: Back names where it goes, breakpoints floor, focus lands, dead code gone, picker words and places", () => {
  // M1: Back says the screen it returns to.
  assert.match(wiki, /const prev = shownPreviousPlace\(\);/);
  // M2: the pane's width is floored, as the CSS thresholds read it.
  assert.match(wiki, /setPaneW\(Math\.floor\(e\.contentRect\.width\)\)/);
  // M3: a sub-wiki opened lands on its name; the flag form gives the focus back.
  assert.match(folderSrc, /go\(wikiPlace\(props\.scope, \{ folder: props\.folder \}\)\);\s*\/\/[^\n]*\n\s*land\("wk-ovt"\);/);
  assert.match(wiki, /const close = \(\) => \{\s*props\.state\.setFlagging\(false\);\s*focusMore\(\);/);
  // M5: dead code gone.
  for (const name of ["crumbsOf", "movedWords", "allFolders", "folderPage"]) assert.equal(W[name], undefined, name);
  assert.doesNotMatch(wiki, /^\s*matches,$/m);
  assert.doesNotMatch(moveSrc, /onSending|_from/);
  assert.doesNotMatch(reviewSrc, /_from/);
  // M6: a search hit reads its row through the accessor.
  assert.match(wiki, /if \(untrack\(h\)\.kind === "folder"\)/);
  assert.match(wiki, /const pg = \(\): Row => \{/);
  // M8: places that only hold archived pages are not offered; too long and too deep are told apart.
  assert.match(moveSrc, /placesOf\(topicTree\(pages\(\)\.filter\(\(p\) => !p\.archived\), rules, rules\)/);
  const long = "x".repeat(155);
  assert.equal(W.pickProblem("about", "runbooks", long, PAGES).why, "That address would be too long. Use a shorter name or a place higher up.");
  assert.equal(W.pickProblem("about", "a/b/c/d/e/f", "about", PAGES).why, "That would sit too deep. Pick a place higher up.");
  assert.equal(W.pickProblem("runbooks", "a/b/c/d", "runbooks", [...PAGES, page("a/b/c/d/x", fresh)], true).why, "That would sit too deep. Pick a place higher up.");
});

test("Review 2 folds: an archived overview stays reachable, its state sits under the header, no empty flash, focus on its title, 44px controls under a finger", () => {
  // M-a: More and the note read the overview however it stands; its words read the live one.
  assert.match(wiki, /const overviewPage = createMemo<Row \| null>\(\(\) => \{\s*const f = folder\(\);\s*return f \? \(all\(\)\.find\(\(p\) => str\(p\.slug\) === `\$\{f\}\/index`\) \?\? null\) : null;/);
  assert.match(wiki, /subWikiMore\(\{ folder: f, movable: [^}]*overview: overviewPage\(\),/);
  assert.match(wiki, /const ov = overviewPage\(\);\s*const on = ov \?/);
  assert.match(wiki, /fallback=\{<Editor scope=\{props\.scope\} page=\{overview\(\)\}/, "only the live overview is edited");
  const more = W.subWikiMore({ folder: "runbooks", movable: false, overview: { archived: true, version: 3 }, online: true, history: false, about: false });
  assert.ok(more.some((l) => l !== "-" && l.label === "Unarchive the overview"));
  assert.ok(!more.some((l) => l !== "-" && l.label === "Write an overview"), "never a second overview over an archived one");
  // M-b: under the sub-wiki's header, before its lead, as a quiet line.
  assert.match(wiki, /status=\{\s*<Show when=\{overviewPage\(\)\}>\s*\{\(ov\) => \(\s*<div class="wk-ovst">/);
  assert.match(folderSrc, /<\/header>\s*<\/Show>\s*\{props\.status\}\s*<Show when=\{str\(index\(\)\?\.summary\)\}>/);
  assert.match(flat, /\.wk \.wk-ovst\{display:grid;grid-template-columns:minmax\(0,1fr\);gap:8px;min-width:0;margin:0 0 8px\}/);
  assert.match(flat, /\.wk \.wk-ovst>\.wk-note\{[^}]*background:none;color:var\(--u-text-2\)/);
  // M-c: the empty state waits for the copy.
  assert.match(folderSrc, /<Show when=\{props\.loaded\(\) && empty\(\) && props\.path\}>/);
  // M-d: saving an overview lands on the sub-wiki's title.
  assert.match(wiki, /land\(isOverview\(s\) \? "wk-ovt" : "wk-dt"\);/);
  // N-a: the shared controls take the tap measure (32px on a mouse, 44px on a phone or a finger on the desktop frame).
  for (const sel of [/\.wk \.wk-btn,\.wkr \.wk-btn\{[^}]*height:var\(--u-tap\)/, /\.wk \.wk-ib\{[^}]*width:var\(--u-tap\);height:var\(--u-tap\)/, /\.wk \.wk-search input\{[^}]*height:var\(--u-tap\)/, /\.wk \.wk-ff input\{[^}]*height:var\(--u-tap\)/]) assert.match(flat, sel);
  assert.doesNotMatch(flat, /\.wk \.wk-(btn|ib)[^{]*\{[^}]*height:32px/);
});
