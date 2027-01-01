// Iter 1.6 · Canvas-first real estate, native iPad and desktop focus, one-click proposal to edit
// (itm_01MA85H3RK9W9FXC4SFQ5Q1SHJ, waves/active #30840 · Step 0 spec #33823). Held here:
//   1. Expanded (`expandedFocus.ts`: at its own address, over its thread or in Files; never a phone, the Side Panel or a pinned View) folds the app's sidebar for focus:
//      ephemeral (never `pill.sidebar.collapsed.v1`), back as it was once the file is left; one toggle in the bar's
//      start, in step with Cmd/Ctrl+\ and the edge strip;
//   2. a document's outline starts put away at every width, its Outline tool in the strip at every width;
//   3. the Docs and Sheets menu bars fold into Menus under a finger and at 1024px of surface or less;
//   4. no "A proposal waits" banner: a pill beside `Rev N ▾` opens the proposal; a proposal in view is one compact
//      strip with Edit Rev H beside its decisions (stale ones keep Keep rev H and Ask again, never Accept); an older
//      revision has Edit Rev H in the bar;
//   5. the grid fills its scroller edge to edge (at least 18 columns and 40 rows, capped at 64 columns);
//   6. a slimmer foot: sheet tabs and the Docs status bar; no Steer foot (the owner's call, #38561): with nothing
//      waiting there is no foot at all, and the canvas reaches the surface's end (or a phone's bottom tools).
// The page half needs the demo hub (target/release/pill-hub) and a headless Chrome (CHROME), as the other browser suites.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { atRuleHolding } from "./css-selectors.mjs";
import { loadMany } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "..");
const SRC = resolve(APP, "src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"), { tr: "" });
const noComments = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
const J = JSON.stringify;

const sidebar = read("shell/SidebarResize.tsx");
const page = read("deliverables/DeliverablePage.tsx");
const focus = read("deliverables/expandedFocus.ts");
const surface = code(read("deliverables/DeliverableSurface.tsx"));
const banner = code(read("deliverables/notes/ProposalBanner.tsx"));
const docs = code(read("deliverables/office/DocumentEditor.tsx"));
const sheets = code(read("deliverables/office/SpreadsheetEditor.tsx"));
const css = noComments(read("deliverables/deliverables.css"));
const docsCss = noComments(read("deliverables/office/docs-parity.css"));
const docCss = noComments(read("deliverables/office/css/document.css"));
const sheetsCss = noComments(read("deliverables/office/sheets-parity.css"));
const iter16 = css.slice(css.indexOf(".dlv-bar .dlv-sb-toggle{"));

const [sheetModel, surfaceModel] = await loadMany(["deliverables/office/sheetModel", "deliverables/surfaceModel"]);

// ------------------------------------------------------------------------------------------------ 1. the sidebar

describe("1 · the app's sidebar folds for focus while a file is Expanded", () => {
  test("a hold, never kept: toggles under it only peek; the last release leaves the member's own fold", () => {
    assert.match(sidebar, /export function holdSidebarFocus\(on: \(\) => boolean = \(\) => true\): \(\) => void \{/);
    assert.match(sidebar, /const focusHolds = \(\): number => focusHolders\(\)\.filter\(\(on\) => on\(\)\)\.length;/, "read as the column is drawn");
    assert.match(sidebar, /const folded = \(\): boolean => \(focusHolds\(\) > 0 \? !focusPeek\(\) : collapsed\(\)\);/);
    assert.match(sidebar, /return dragKind\(\) \? dragOff\(\) : folded\(\);/, "sidebarOff draws the hold");
    // Under a hold fold and unfold set the peek, never the kept fold (`commitCollapsed` writes COLLAPSED_KEY).
    assert.match(sidebar, /function fold\(\): void \{[\s\S]*?if \(focusHolds\(\) > 0\) setFocusPeek\(false\);\s*else commitCollapsed\(true\);/);
    assert.match(sidebar, /function unfold\(\): void \{[\s\S]*?if \(focusHolds\(\) > 0\) setFocusPeek\(true\);\s*else commitCollapsed\(false\);/);
    assert.match(sidebar, /export function toggleSidebar\(\): void \{\s*if \(phone\(\)\) return;\s*if \(folded\(\)\) unfold\(\);\s*else fold\(\);\s*\}/);
    const hold = sidebar.slice(sidebar.indexOf("export function holdSidebarFocus"), sidebar.indexOf("export const sidebarFocusHeld"));
    assert.doesNotMatch(hold, /commitCollapsed|saveSidebarCollapsed|localStorage|store\(\)/, "the hold writes nothing");
    assert.match(hold, /if \(left === 0\) setFocusPeek\(false\);/, "the last release drops the peek");
    // The edge and the strip follow the fold as drawn.
    assert.match(sidebar, /<Show when=\{!folded\(\) \|\| dragKind\(\) === "edge"\}>\s*<Splitter \/>/);
    assert.match(sidebar, /<Show when=\{folded\(\) \|\| dragKind\(\) === "pull"\}>\s*<Pull \/>/);
  });

  test("one helper holds it for every Expanded and hands the bar its toggle; a pinned View and a notice never do", () => {
    // A window of its own (Wave N3, `pop`) counts as folded, so its bar has the paid sessions' pill; never a phone.
    assert.match(focus, /onCleanup\(holdSidebarFocus\(\(\) => !phone\(\) && on\(\)\)\);/);
    // It has no sidebar to bring out: no toggle, and nothing said of the edge.
    assert.match(focus, /const folds = \(\) => !pop && !phone\(\) && on\(\);/);
    assert.match(focus, /appSidebar: \(\) => \(folds\(\) \? \{ open: !sidebarOff\(\), onToggle: toggleSidebar \} : null\),/);
    // Its three hosts: the file at its own address, over its thread (never one of two panes, nor a thread's own window), and in Files.
    for (const [f, on] of [["deliverables/DeliverablePage.tsx", "useExpandedFocus();"], ["thread/Thread.tsx", "useExpandedFocus(() => !!beside()?.view && !props.split && !isPopoutWindow());"], ["files/Files.tsx", "useExpandedFocus(() => !!fileAt() && !!fileView());"]]) {
      const host = read(f);
      assert.ok(host.includes(`const focus = ${on}`), f);
      assert.ok(host.includes("onPhase={focus.onPhase}") && host.includes("appSidebar={focus.appSidebar()}"), `${f}: the phase and the toggle`);
      assert.doesNotMatch(host, /holdSidebarFocus|holdDlvEdge/, `${f}: by the helper alone`);
    }
    for (const f of ["views/PinnedDeliverableScreen.tsx", "asks/NoticeView.tsx"]) {
      const p = resolve(SRC, f);
      if (existsSync(p)) assert.doesNotMatch(asEnglish(readFileSync(p, "utf8"), { tr: "" }), /holdSidebarFocus|useExpandedFocus|appSidebar=/, `${f} never folds the sidebar`);
    }
    // The toggle: the bar's start, a disc with a pressed state, never on a phone, the Side Panel or a card.
    assert.match(surface, /<Show when=\{props\.appSidebar && props\.placement !== "mobile" && props\.placement !== "panel" && props\.placement !== "inline"\}>\s*<button\s+type="button"\s+class="dlv-icon-btn dlv-sb-toggle"\s+aria-label="Sidebar"/);
    assert.match(surface, /aria-pressed=\{props\.appSidebar!\.open \? "true" : "false"\}/);
    assert.match(surface, /<Ic i="i-sidebar" \/>/, "the sprite's icon");
    assert.match(readFileSync(resolve(SRC, "design/sprite.svg"), "utf8"), /<symbol id="i-sidebar" viewBox="0 0 24 24">/);
    assert.ok(surface.indexOf("dlv-sb-toggle") < surface.indexOf("<FileLead"), "first in the bar's start");
  });
});

test("1 · a tablet upright (its sidebar folded, ~818px) keeps the canvas: Notes opens by itself under a finger only from 1024px, with notes", () => {
  const { defaultNotesOpen } = surfaceModel;
  assert.equal(defaultNotesOpen(818, true, true), false);
  assert.equal(defaultNotesOpen(1164, true, true), true);
  assert.equal(defaultNotesOpen(1164, false, true), false, "never an empty rail under a finger");
  // A mouse keeps its own default.
  assert.equal(defaultNotesOpen(818, true), true);
  assert.equal(defaultNotesOpen(1100, false), true);
});

// ------------------------------------------------------------------------------------------------ 2. the outline

describe("2 · a document's outline starts put away at every width", () => {
  test("hidden by default; one state the Outline tool and View › Show outline both say", () => {
    assert.match(docs, /const \[outlineHidden, setOutlineHidden\] = createSignal\(true, \{ ownedWrite: true \}\);/);
    assert.match(docs, /const toggleOutline = \(\) => showOutline\(outlineHidden\(\)\);/);
    assert.match(docs, /<IconTool icon="i-outline" label="Outline" class="dlv-office-outline-toggle" expanded=\{!outlineHidden\(\)\} onClick=\{toggleOutline\} \/>/);
    assert.match(docs, /checked=\{!outlineHidden\(\) && !pagesOn\(\)\}/, "View › Show outline in step");
    // Beside the page a heading picked keeps it open; over the page it gives the page back.
    assert.match(docs, /if \(outlineOver\(\)\) showOutline\(false\);/);
    assert.match(docs, /const outlineOver = \(\) => !!wrap && wrap\.clientWidth < OUTLINE_BESIDE_MIN;/);
    assert.match(docs, /export const OUTLINE_BESIDE_MIN = 900;/);
  });

  test("the Outline tool stands in the strip at every width; 220px beside the page from 900px, a list over it under", () => {
    assert.doesNotMatch(docCss, /\.dlv-office-tools \.dlv-office-outline-toggle,\.dlv-office-tools \.dlv-office-outline-sep\{display:none\}/);
    assert.match(docCss, /\.dlv-office-outline\{position:sticky;top:64px;flex:none;width:220px;/);
    assert.match(docCss, /@container \(max-width: 899px\)\{[\s\S]*?\.dlv-office-outline\[data-open=true\]\{display:block\}/);
    assert.match(docsCss, /\.dlv-office-docwrap\[data-outline=off\] \.dlv-office-outline\{display:none\}/);
  });
});

// ------------------------------------------------------------------------------------------------ 3. the menu bars

describe("3 · the menu bars fold into Menus under a finger and at 1024px or less", () => {
  test("Docs and Sheets alike, the fold after the bar's own rule", () => {
    assert.match(docsCss, /@container \(max-width: 1024px\)\{\s*\.dlv-docs-menubar\{display:none\}\s*\.dlv-office-tools \.dlv-docs-menus\{display:inline-flex\}\s*\}/);
    assert.match(docsCss, /@media \(pointer:coarse\)\{\s*\.dlv-docs-menubar\{display:none\}\s*\.dlv-office-tools \.dlv-docs-menus\{display:inline-flex\}\s*\}/);
    assert.ok(docsCss.indexOf("@media (pointer:coarse){\n  .dlv-docs-menubar{display:none}") > docsCss.indexOf(".dlv-docs-menubar{display:flex"));
    assert.match(sheetsCss, /@container dlv \(max-width:1024px\)\{\s*\.dlv-sheet-menubar\{display:none\}\s*\.dlv-sheet-tools>\.dlv-mb-compact\{display:inline-flex\}\s*\}/);
    assert.match(sheetsCss, /@media \(pointer:coarse\)\{\s*\.dlv-sheet-menubar\{display:none\}\s*\.dlv-sheet-tools>\.dlv-mb-compact\{display:inline-flex\}\s*\}/);
    assert.ok(sheetsCss.indexOf("@container dlv (max-width:1024px)") > sheetsCss.indexOf(".dlv-sheet-menubar{display:flex"));
  });
});

// ------------------------------------------------------------------------------------------------ 4. proposals

describe("4 · one-click proposal to edit", () => {
  test("no banner for proposals waiting: the bar's pill, beside Rev N, opens the newest proposal", () => {
    assert.match(surface, /const proposalStrip = \(\) => banner\(\)\.show && !!banner\(\)\.revision;/);
    assert.match(surface, /const waitingPill = \(\) => banner\(\)\.show && !banner\(\)\.revision && props\.placement !== "compare" && props\.placement !== "inline";/);
    assert.match(surface, /if \(p && props\.onPickRevision\) return \(\) => props\.onPickRevision!\(p\);/, "the proposal itself, one press");
    assert.match(surface, /model=\{proposalStrip\(\) \? banner\(\) : \{ \.\.\.banner\(\), show: false \}\}/);
    assert.match(surface, /\(proposalStrip\(\) \|\| props\.deliverable\.archived \|\| refusal\(\) \|\| held\(\) \|\| props\.cue \|\| workingAsset\(\) \|\| shownAssets\(\)\.length > 0\)\}>/, "a proposal that only waits opens no row");
    const left = surface.slice(surface.indexOf('data-slot="left"'), surface.indexOf('data-slot="center"'));
    assert.ok(left.indexOf("dlv-rev-btn") < left.indexOf("dlv-proposal-pill") && left.indexOf("dlv-proposal-pill") < left.indexOf("dlv-save"), "beside Rev N, before the state word");
  });

  test("a proposal in view: one strip, Edit Rev H beside its decisions; a stale one never offers Accept", () => {
    assert.match(banner, /<Show when=\{props\.onEditHead && props\.headWords\}>\s*<button type="button" class="dlv-btn dlv-head-btn" onClick=\{\(\) => props\.onEditHead\?\.\(\)\}>/);
    assert.equal((banner.match(/>\s*Accept\s*</g) ?? []).length, 1);
    assert.match(banner, /<Show when=\{props\.model\.canAccept\}>\s*<button[\s\S]{0,200}?>\s*Accept\s*</);
    assert.match(banner, /when=\{stale\(\)\}[\s\S]*Ask again/);
    assert.doesNotMatch(banner, /disabled=\{[^}]*canAccept/);
    assert.match(surface, /const toHead = \(\) => pickRevision\(props\.deliverable\.head_revision\);/, "the head, as Back to latest: `?rev=` dropped");
    assert.match(surface, /return headEditable\(\) \? `Edit Rev \$\{h\.seq\}` : `Latest, Rev \$\{h\.seq\}`;/);
    assert.match(css, /\.dlv-banner\.dlv-proposal\{flex-wrap:nowrap;gap:8px;min-height:36px;/);
  });

  test("tokens, never a sentence, in the strip and the pill", () => {
    assert.doesNotMatch(banner, /A proposal waits|is proposed/);
    assert.match(banner, /\{props\.model\.revision \? "Proposal" : props\.model\.head\}/);
    assert.match(banner, /Stale<span class="u-sr">/);
    assert.match(surface, /Review\s*<span class="dlv-pill-word">\{` \$\{pillCount\(\) === 1 \? "proposal" : `\$\{pillCount\(\)\} proposals`\}`\}<\/span>/);
    assert.doesNotMatch(surface, /dlv-pill-dot|dlv-notes-dot/, "no dots");
    // Narrow (a phone, a Side Panel): the plate says Review alone, its whole words in its name.
    assert.match(css, /@container dlv \(max-width:599px\)\{\s*\.dlv-pill-word\{display:none\}/);
  });

  test("the pill: a 32px plate in a finger's 44px target, a pill like the bar's every control, never ringed (rul_01MACWFTBZBF11Q0BDW97AMY11)", () => {
    assert.match(iter16, /\.dlv-pill-plate\{[^}]*border-radius:var\(--u-r-pill\);background-color:var\(--u-step\);box-shadow:none;/);
    const { start, text: coarse } = atRuleHolding(css, "@media (pointer:coarse)", ".dlv-bar .dlv-btn{");
    assert.match(coarse, /\.dlv-proposal-pill\{min-height:44px\}\s*\.dlv-pill-plate\{height:32px\}/);
    assert.ok(start > css.indexOf(".dlv-pill-plate{"), "the finger's plate after the base rule");
    assert.doesNotMatch(iter16.slice(0, iter16.indexOf("@media (pointer:coarse){")), /inset 0 0 0 1px var\(--u-rule\)/, "the plate is never ringed");
  });
});

// ------------------------------------------------------------------------------------------------ 5. the grid

describe("5 · the grid fills its scroller edge to edge", () => {
  test("at least 18 columns and 40 rows, more where the scroller is larger, never past 64 columns", () => {
    const { gridExtent, gridFit, GRID_COLS_MOST, GRID_COLS_LEAST, GRID_ROWS_LEAST } = sheetModel;
    assert.equal(GRID_COLS_LEAST, 18);
    assert.equal(GRID_ROWS_LEAST, 40);
    const small = [{ r: 0, cells: [[0, "a", 0, 0], [3, "b", 0, 0]] }, { r: 4, cells: [[1, "c", 0, 0]] }];
    // A canvas (a fit given, measured or not yet): the floor. A card (no fit): the screenful it always drew.
    assert.deepEqual(gridExtent(small, 1000, { cols: 0, rows: 0 }), { rows: 40, cols: 18, colsCut: false });
    assert.deepEqual(gridExtent(small, 1000), { rows: 30, cols: 8, colsCut: false }, "a card draws no cells it never shows");
    // A 1440px canvas fits more than 18 default columns: they are drawn.
    const fit = gridFit(1400, 760);
    assert.ok(fit.cols >= 17 && fit.rows >= 31, J(fit));
    const ext = gridExtent(small, 1000, gridFit(2400, 1400));
    assert.ok(ext.cols * 72 + 40 >= 2400 && ext.rows * 24 + 24 >= 1400, J(ext));
    assert.equal(gridExtent(small, 1000, { cols: 500, rows: 5000 }).cols, GRID_COLS_MOST);
    assert.equal(gridExtent(small, 1000, { cols: 500, rows: 5000 }).rows, 1000);
    // Zoomed in, fewer fit; a finger's rows are taller.
    assert.ok(gridFit(1400, 760, 2).cols < fit.cols);
    assert.ok(gridFit(1400, 760, 1, true).rows < fit.rows);
    assert.deepEqual(gridFit(0, 0), { cols: 0, rows: 0 });
    // Data past the floor still decides.
    assert.equal(gridExtent([{ r: 99, cells: [[30, "x", 0, 0]] }], 1000, {}).cols, 31);
    assert.equal(gridExtent([{ r: 99, cells: [[30, "x", 0, 0]] }], 1000, {}).rows, 100);
  });

  test("the editor measures its scroller at the zoom in force; a card keeps its screenful", () => {
    assert.match(sheets, /const extent = createMemo\(\(\) => gridExtent\(rows\(\), rowsMost\(\), props\.compact \? undefined : fit\(\)\), \{/);
    // Kept while its size is the same, so a resize that changes nothing redraws no rows (#38683).
    assert.match(sheets, /equals: \(a, b\) => a\.rows === b\.rows && a\.cols === b\.cols && a\.colsCut === b\.colsCut,/);
    assert.match(sheets, /return gridFit\(wrapW\(\), wrapH\(\), z, fingers\);/);
    // Measured as in view (clipped to the window), never its content: no feedback from the grid's own growth.
    assert.match(sheets, /setWrapW\(Math\.round\(Math\.min\(wrap\.clientWidth, Math\.max\(0, Math\.min\(r\.right, innerWidth\) - Math\.max\(r\.left, 0\)\)\)\)\);/);
    assert.match(sheets, /const z = Math\.max\(0\.25, zoom\(\) \/ 100\);/);
    assert.match(sheetsCss, /\.dlv-office-sheet \.dlv-grid-wrap\.dlv-paper\{background:var\(--dlv-paper,var\(--u-panel\)\)\}/);
  });
});

// ------------------------------------------------------------------------------------------------ 6. the foot

describe("6 · a slimmer foot", () => {
  test("sheet tabs 34px (44px under a finger, 32px plates); the Docs status 26px (28px under a finger)", () => {
    assert.match(sheetsCss, /\.dlv-sheet-foot\{min-height:34px;padding:2px 8px;row-gap:0\}/);
    assert.match(sheetsCss, /\.dlv-sheet-foot \.dlv-tabs\{min-height:0\}/, "the tab row's own floor never props the foot up");
    assert.match(sheetsCss, /\.dlv-sheet-foot \.dlv-tab,\.dlv-sheet-foot \.dlv-tab-add,\.dlv-sheet-foot \.dlv-sheet-stat-pick\{min-height:28px\}/);
    assert.match(sheetsCss, /@media \(pointer:coarse\)\{\s*\.dlv-sheet-foot\{min-height:44px;padding-block:0\}/);
    assert.match(docsCss, /\.dlv-docs-status\{position:sticky;bottom:0;z-index:3;display:flex;flex:none;align-items:center;gap:8px;min-height:26px;/);
    assert.match(docsCss, /\.dlv-docs-status\{min-height:28px\}/);
  });

  test("no Steer foot (the owner's call, #38561): no field and no fold; while nothing waits the canvas has the height", () => {
    assert.ok(!existsSync(resolve(SRC, "deliverables/SteerBar.tsx")), "SteerBar is gone");
    assert.doesNotMatch(css, /\.dlv-steer/, "no Steer rule left");
    assert.doesNotMatch(surface, /SteerBar|steerFolds|compactW|STEER_FOLD_MAX/, "nothing folds a foot by width or pointer");
    assert.equal(surfaceModel.STEER_FOLD_MAX, undefined, "no fold width");
    // The foot is the host's own, Compare's decision, or the tray while something waits: nothing else, so with nothing
    // waiting no row stands under the canvas.
    assert.match(surface, /return \(\s*<Show when=\{summary\(\)\}>\s*<div class="dlv-foot">\{tray\(\)\}<\/div>\s*<\/Show>\s*\);\s*\};/);
  });
});

// ------------------------------------------------------------------------------------------------ the craft floor

test("craft: no boolean draggable or spellcheck; rings only on :focus-visible; hover only where there is one", () => {
  for (const [name, src] of [["DeliverableSurface", surface], ["ProposalBanner", banner], ["DeliverablePage", page], ["SidebarResize", sidebar]]) {
    assert.doesNotMatch(src, /draggable=\{|spellcheck=\{/, name);
  }
  // Every :hover in Iter 1.6's rules stands inside `@media (hover:hover){…}`: with those blocks taken out, none is left.
  const bare = iter16.replace(/@media \(hover:hover\)\{[^{}]*\{[^{}]*\}\}/g, "");
  assert.doesNotMatch(bare, /:hover\b/, "a :hover outside (hover:hover)");
  // In forced colours alone a 2px outline also marks the page in view (`[data-current]`), which a shadow says elsewhere.
  const FORCED = /@media \(forced-colors:active\)\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}/g;
  const rings = (rules) => [...rules.matchAll(/([^{}]+)\{([^{}]*outline:2px[^{}]*)\}/g)].map((m) => m[1].trim());
  for (const on of rings(iter16.replace(FORCED, ""))) assert.match(on, /:focus-visible/, `a ring outside :focus-visible: ${on}`);
  for (const on of rings((iter16.match(FORCED) ?? []).join(""))) assert.match(on, /:focus-visible|\[data-current\]/, `a ring in forced colours on neither the focus nor the page in view: ${on}`);
});

// ------------------------------------------------------------------------------------------------ rendered (SSR)

describe("rendered on the server", () => {
  let out;
  let src;
  let render;
  const ME = { kind: "member", id: "mem_1" };
  const AGENT = { kind: "thread", id: "thr_agent" };
  const rev = (o = {}) => ({ id: "rev_2", deliverable: "del_1", seq: 2, state: "committed", parents: ["rev_1"], actor: AGENT, summary: "Second", created_at: 2, ...o });
  const file = (o = {}) => ({ id: "del_1", name: "Q4 budget.xlsx", media_type: "application/x-probe", source: { kind: "hub" }, head_revision: "rev_2", revision_count: 3, thread: "thr_agent", archived: false, ...o });
  const REVS = [rev({ id: "rev_1", seq: 1, parents: [], summary: "First" }), rev(), rev({ id: "rev_3", seq: 3, state: "proposed", parents: ["rev_2"], summary: "Downside case" })];

  before(async () => {
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    src = mkdtempSync(join(HERE, ".cf16-ssr-src-"));
    out = mkdtempSync(join(APP, "node_modules", ".cf16-ssr-"));
    writeFileSync(
      join(src, "entry.tsx"),
      `import { renderToString } from "@solidjs/web";
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
const Probe = (p: any) => <div data-probe={p.placement} />;
export const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: true, outline: false, compare: true, selectors: ["whole"] }), Component: Probe };
export function render(props: any) {
  return renderToString(() => <DeliverableSurface {...props} />, { manifest: {} as any });
}
`,
    );
    await build({
      configFile: false,
      root: src,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: J("") },
      resolve: { alias: SYNC_ALIAS },
      ssr: { noExternal: [/^@ui-sdk\//] },
      build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false },
    });
    writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
    const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
    const mod = await import(pathToFileURL(entry).href);
    render = (over) => mod.render({ adapter: mod.probe, deliverable: file(), revision: rev(), fileUrl: "/files/stream/tkt_1", theme: "dark", me: ME, notes: [], revisions: REVS, latestSeq: 2, onPickRevision() {}, onPlacementChange() {}, canCompare: true, sendCommand: async () => ({}), ...over });
  });

  after(() => {
    for (const dir of [out, src]) if (dir && existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  });

  test("the head with a proposal waiting: the pill in the bar's start, no banner, Compare still in the bar", () => {
    const html = render({ placement: "fullpage", proposedCount: 1 });
    assert.doesNotMatch(html, /class="dlv-banner/);
    assert.doesNotMatch(html, /A proposal waits/);
    const left = html.slice(html.indexOf('data-slot="left"'), html.indexOf('data-slot="center"'));
    assert.match(left, /class="dlv-proposal-pill" aria-label="Review proposal"/);
    assert.match(html, /class="dlv-btn dlv-compare-btn"/);
    assert.doesNotMatch(html, /dlv-head-btn/, "the head needs no way to itself");
    const two = render({ placement: "panel", proposedCount: 2 });
    assert.match(two, /aria-label="Review 2 proposals"/);
    assert.match(two, /Review\s*(?:<!--.*?-->)?<span class="dlv-pill-word"> 2 proposals<\/span>/);
  });

  test("a fresh proposal in view: one strip, Edit Rev 2, Compare, Reject, Accept; no pill", () => {
    const html = render({ placement: "fullpage", revision: REVS[2], proposedCount: 1 });
    const strip = html.slice(html.indexOf('class="dlv-banner dlv-proposal'), html.indexOf('class="dlv-body"'));
    assert.match(strip, /class="dlv-proposal-head">Proposal</);
    const buttons = [...strip.matchAll(/<button[^>]*>([^<]*)</g)].map((m) => m[1].trim());
    assert.deepEqual(buttons.slice(0, 4), ["Edit Rev 2", "Compare", "Reject", "Accept"]);
    assert.doesNotMatch(html, /class="dlv-proposal-pill"/);
    assert.doesNotMatch(html.slice(0, html.indexOf('class="dlv-banner')), /dlv-head-btn/, "Edit Rev 2 is said once, in the strip");
  });

  test("a stale proposal: Edit Rev 3, Reject, Keep rev 3, Ask again; never Accept", () => {
    const stale = REVS[2];
    const revs = [...REVS.slice(0, 2), rev({ id: "rev_4", seq: 3 }), { ...stale, id: "rev_5", seq: 4 }];
    const html = render({ placement: "fullpage", deliverable: file({ head_revision: "rev_4" }), revisions: revs, revision: { ...stale, id: "rev_5", seq: 4 }, latestSeq: 3, proposedCount: 1 });
    assert.match(html, />Edit Rev 3</);
    assert.match(html, />Keep rev 3</);
    assert.match(html, />Ask again</);
    assert.doesNotMatch(html, />Accept</);
    assert.match(html, /class="dlv-proposal-stale"[^>]*>Stale<span class="u-sr">/);
  });

  test("an older revision: Edit Rev 2 in the bar; Latest, Rev 2 where the file is only read", () => {
    const html = render({ placement: "fullpage", revision: REVS[0] });
    const left = html.slice(html.indexOf('data-slot="left"'), html.indexOf('data-slot="center"'));
    assert.match(left, /class="dlv-btn dlv-head-btn" aria-label="Edit Rev 2"/);
    assert.match(render({ placement: "fullpage", revision: REVS[0], readOnly: true }), /aria-label="Latest, Rev 2"/);
    assert.doesNotMatch(render({ placement: "compare", revision: REVS[0] }), /dlv-head-btn/, "Compare picks its sides itself");
  });

  test("the sidebar toggle: Expanded only, pressed while the sidebar is out", () => {
    const toggle = () => undefined;
    assert.match(render({ placement: "fullpage", appSidebar: { open: false, onToggle: toggle } }), /class="dlv-icon-btn dlv-sb-toggle" aria-label="Sidebar" title="Sidebar" aria-pressed="false"/);
    assert.match(render({ placement: "fullpage", appSidebar: { open: true, onToggle: toggle } }), /dlv-sb-toggle"[^>]*aria-pressed="true"/);
    assert.doesNotMatch(render({ placement: "fullpage" }), /dlv-sb-toggle/);
    assert.doesNotMatch(render({ placement: "panel", appSidebar: { open: false, onToggle: toggle } }), /dlv-sb-toggle/);
    assert.doesNotMatch(render({ placement: "mobile", appSidebar: { open: false, onToggle: toggle } }), /dlv-sb-toggle/);
  });

  test("nothing waiting: no foot on Expanded or the phone, with a thread to steer or none (no Steer field, no pill)", () => {
    for (const placement of ["fullpage", "mobile"]) {
      for (const over of [{ onSteer: () => undefined }, { standalone: true, deliverable: file({ thread: null }) }]) {
        const html = render({ placement, ...over });
        assert.doesNotMatch(html, /dlv-steer|Steer the agent/, `${placement}: no Steer`);
        assert.doesNotMatch(html, /class="dlv-foot[ "]/, `${placement}: no foot row while nothing waits`);
        assert.doesNotMatch(html, /dlv-tray-foot/, `${placement}: no tray while nothing waits`);
      }
    }
  });
});

// ------------------------------------------------------------------------------------------------ in a page

const HUB = resolve(HERE, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;

test("measured on a desktop, an iPad on its side and upright, and a phone: sidebar, outline, menus, proposals, grid, foot", { skip: !ready && "needs target/release/pill-hub and CHROME", timeout: 1_200_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const P = await import("./canvas-focus-probe.mjs");
  const { device } = await import("./minimal-chrome-probe.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    await sleep(600);
    for (const d of P.DEVICES) {
      await device(app, d);
      const at = (what) => `${d.name} ${what}`;
      await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
      await sleep(500);
      const before = await app.run(`({ off: document.querySelector(".app.r27")?.classList.contains("sb-off") ?? false, kept: localStorage.getItem(${J(P.COLLAPSED_KEY)}) })`);

      // 4 · The workbook's head (Rev 2) with Rev 3 waiting: the pill, no banner; the grid edge to edge; the foot.
      await P.openFile(app, w, "xlsx");
      let m = await app.run(P.PROBE16);
      console.log(`  ${at("xlsx head")}: ${J(m)}`);
      // 1 · Folded for focus (never on a phone), nothing kept.
      if (!d.mobile) {
        assert.equal(m.sidebar.off, true, at("the sidebar folds while the file is Expanded"));
        assert.ok(m.toggle?.shown && m.toggle.inLeft && m.toggle.pressed === "false", at(`the bar's toggle: ${J(m.toggle)}`));
      } else assert.equal(m.toggle, null, at("a phone keeps its drawer, no toggle"));
      assert.equal(m.sidebar.kept, before.kept, at("the kept fold is untouched"));
      // (A phone with files to step through has the proposal in `Rev N ▾` alone.)
      assert.ok(d.mobile ? !m.pill?.shown : m.pill?.shown && m.pill.inLeft, at(`the proposal pill beside Rev N: ${J(m.pill)}`));
      if (m.pill?.shown) assert.match(m.pill.text, m.narrow ? /^Review$/ : /^Review proposal$/, at(`a token, never a sentence: ${J(m.pill.text)}`));
      if (d.touch && !d.mobile) assert.ok(m.pill.target >= 44 && m.pill.plate <= 32.5, at(`a 44px target, a 32px plate: ${J(m.pill)}`));
      assert.deepEqual(m.banners, [], at("no banner over the canvas"));
      assert.ok(m.grid && m.grid.voidRight <= 1 && m.grid.gridW >= m.grid.wrapW - 1, at(`the paper meets the right edge: ${J(m.grid)}`));
      assert.ok(m.grid.gridH >= m.grid.wrapH - 1 && m.grid.cols >= 18 && m.grid.rows >= 40, at(`and the bottom: ${J(m.grid)}`));
      assert.equal(m.menubar, !d.touch && !d.mobile && m.vw > 1024, at("the sheet's menu bar only under a mouse over 1024px"));
      if (m.sheetFoot) {
        assert.ok(m.sheetFoot.h <= (d.touch ? 45.5 : 36.5), at(`a slim sheet foot: ${J(m.sheetFoot)}`));
        if (d.touch && m.sheetFoot.tab) assert.ok(m.sheetFoot.tab.h <= 32.5 && m.sheetFoot.tab.target >= 44, at(`a 32px plated tab: ${J(m.sheetFoot.tab)}`));
      }
      // 6 · Nothing waits: no foot under the canvas (no Steer, #38561; no tray), only a phone's bottom tools if any, and
      // the canvas reaches them or the surface's end.
      assert.ok(m.end && !m.end.steerFoot && !m.end.foot && !m.end.tray, at(`no foot while nothing waits: ${J(m.end)}`));
      assert.ok(m.end.under.every((c) => /\bdlv-bottom\b/.test(c)), at(`only the bottom tools under the canvas: ${J(m.end)}`));
      assert.ok(m.end.bodyBottom !== null && m.end.bodyBottom >= m.end.endAt - 1, at(`the canvas reaches the surface's foot: ${J(m.end)}`));
      assert.equal(m.overflowX, 0, at("the page never scrolls sideways"));

      // 1 · The bar's toggle peeks the sidebar out and back, still nothing kept.
      if (!d.mobile) {
        await app.run(`(document.querySelector(${J(`${P.MAIN} .dlv-sb-toggle`)}).click(), true)`);
        await sleep(400);
        m = await app.run(P.PROBE16);
        assert.ok(!m.sidebar.off && m.toggle.pressed === "true", at(`peeked out: ${J(m.sidebar)}`));
        await app.run(`(document.querySelector(${J(`${P.MAIN} .dlv-sb-toggle`)}).click(), true)`);
        await sleep(400);
        m = await app.run(P.PROBE16);
        assert.ok(m.sidebar.off && m.sidebar.kept === before.kept, at(`put away again, nothing kept: ${J(m.sidebar)}`));
      }

      // 4 · One press on the pill: the proposal, one compact strip with Edit Rev 2 beside its decisions.
      await P.openProposalByPill(app, w);
      m = await app.run(P.PROBE16);
      console.log(`  ${at("xlsx proposal")}: ${J(m)}`);
      assert.equal(m.readonly, true, at("the proposal is read only"));
      assert.ok(m.strip && m.strip.h <= (d.touch ? 45.5 : 37.5), at(`one compact strip: ${J(m.strip)}`));
      assert.ok(m.strip.buttons.includes("Edit Rev 2") === (d.name !== "phone") && m.strip.buttons.includes("Reject"), at(`Edit Rev 2 beside the decisions, but on a phone in the chip's list: ${J(m.strip.buttons)}`));
      assert.equal(m.banners.length, 1, at("one strip, nothing else"));
      // One press to the editable head.
      await app.run(`([...document.querySelectorAll(${J(`${P.MAIN} .dlv-proposal .dlv-head-btn`)})][0].click(), true)`);
      await app.until(`!document.querySelector(${J(`${P.MAIN} [data-readonly-chrome="true"]`)}) && !!document.querySelector(${J(`${P.MAIN} .dlv-grid td`)})`, 30_000);
      await sleep(600);
      m = await app.run(P.PROBE16);
      assert.ok(m.pill?.shown === !d.mobile && m.banners.length === 0 && !m.readonly, at(`back on the editable head: ${J(m)}`));

      // 4 · An older revision: Edit Rev 2 in the bar.
      await P.pickRevision(app, "Rev 1");
      m = await app.run(P.PROBE16);
      console.log(`  ${at("xlsx rev 1")}: ${J(m.head)}`);
      // (On a phone with files to step through, Version history has it.)
      if (d.mobile) assert.equal(m.head, null, at("one way back to the head, in Version history"));
      else assert.ok(m.head?.inBar && m.head.text === "Edit Rev 2", at(`Edit Rev 2 in the bar: ${J(m.head)}`));

      // 2 · 3 · The document: outline put away at every width, its tool in the strip; the menu bar folded under a finger.
      await P.openFile(app, w, "docx");
      m = await app.run(P.PROBE16);
      console.log(`  ${at("docx")}: ${J(m)}`);
      assert.ok(m.outline && !m.outline.shown && m.outline.toggle && m.outline.pressed === "false", at(`the outline put away, its tool shown: ${J(m.outline)}`));
      assert.equal(m.menubar, !d.touch && !d.mobile && m.vw > 1024, at("a document's menu bar only under a mouse over 1024px"));
      assert.equal(m.menus, d.touch || d.mobile || m.vw <= 1024, at("Menus where it folds"));
      if (!d.mobile) assert.ok(m.doc.centered && !m.doc.clipped, at(`the page centred in the room: ${J(m.doc)}`));
      if (m.status !== null) assert.ok(m.status <= (d.touch ? 28.5 : 26.5), at(`a slim status bar: ${m.status}`));
      await P.showOutline(app);
      m = await app.run(P.PROBE16);
      console.log(`  ${at("docx outline")}: ${J(m.outline)} ${J(m.doc)}`);
      assert.equal(m.outline.pressed, "true", at("Outline pressed"));
      const surfaceW = await app.run(`document.querySelector(${J(`${P.MAIN} .dlv-office-docwrap`)}).clientWidth`);
      if (surfaceW >= 900) assert.ok(m.outline.beside && m.outline.w === 220 && !m.doc.clipped, at(`220px beside the page, nothing cut: ${J(m.outline)} ${J(m.doc)}`));
      else assert.ok(m.outline.shown && !m.outline.beside, at(`a list over the page: ${J(m.outline)}`));

      // 1 · Left: the sidebar is as it was before the file, nothing kept.
      await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
      await sleep(700);
      const back = await app.run(`({ off: document.querySelector(".app.r27")?.classList.contains("sb-off") ?? false, kept: localStorage.getItem(${J(P.COLLAPSED_KEY)}) })`);
      assert.deepEqual(back, before, at("left: the sidebar as the member kept it"));
    }
  } finally {
    await app.close();
  }
});

// ---------------------------------------------------------------- R2 P1-1: the mic says when it records

// The Steer and its fold are gone (#38561); the mic's own word that it records stays, carried by the file's mic (Notes'
// fields: deliverables-voice-notes*.test.mjs hold it there).
test("the mic says when it records: VoiceButton's `onActive`, carried by the file's mic", () => {
  const vb = code(read("dictation/VoiceButton.tsx"));
  // Told inside a block: an effect's return is its cleanup, so the setter's value is never handed back to Solid.
  assert.match(vb, /const active = createMemo\(\(\) => on\(\) \|\| busy\(\)\);\s*createEffect\(active, \(a\) => \{\s*props\.onActive\?\.\(a\);\s*\}\);\s*onCleanup\(\(\) => \{\s*props\.onActive\?\.\(false\);/);
  assert.match(code(read("deliverables/mic.tsx")), /onActive=\{\(a\) => props\.onActive\?\.\(a\)\}/);
});
