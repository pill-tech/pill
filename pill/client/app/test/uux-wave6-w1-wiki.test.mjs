// Unified UX wave U6-W1 (UNIFIED_SPEC 7.9; section 9 slices Wiki 1, Wiki 2 and Wiki 3), read with no page:
//   Wiki 1  one 760px reading column (--u-read), centred in what the 264px list leaves and filling it when narrower
//           (ruling 25 as of 13 December; BUILD_DELTAS_1213 section 5), the editor in the same column, the bar ending
//           on its edge; the title, the summary and the note line;
//   Wiki 2  code in the kit's frame with the kit's Copy (K1; rulings 24 and 31), a table that scrolls inside its own
//           frame, and the picture and diagram frames ("Open the diagram larger");
//   Wiki 3  the five named callouts, and chips for a task, a thread and the new kind `person`, 24px on both frames.
// The mounted checks (the Copy's lifecycle, the cascade, Solid's development runtime) are uux-wave6-w1-wiki-dom.
// The rules are read from the stylesheets and the parts' sources; the pure parts (`md/split`, `attach/entityMarks`) are
// run, `entityMarks` against a few lines of a stand-in document.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

const wikiCss = read("wiki/wiki.css");
const wikiBody = read("wiki/WikiBody.tsx");
const words = read("md/Words.tsx");
const mermaid = read("wiki/Mermaid.tsx");
const look = read("wiki/diagramLook.ts");
const kitCode = read("kit/Code.tsx");
const sprite = read("design/sprite.svg");

/** The declarations of the one rule whose selector list is exactly `selector`; `nth`, of the nth of several. */
function rule(css, selector, nth) {
  const flat = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const at = flat.split("}").map((r) => r.split("{")).filter(([sel, body]) => body !== undefined && sel.trim() === selector);
  if (nth !== undefined) {
    assert.ok(at.length > nth, `a rule ${nth} for ${selector}, found ${at.length}`);
    return at[nth][1];
  }
  assert.equal(at.length, 1, `one rule for ${selector}, found ${at.length}`);
  return at[0][1];
}

const has = (decls, prop, value) => assert.match(decls, new RegExp(`(^|;)\\s*${prop}\\s*:\\s*${value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*(;|$)`), `${prop}: ${value} in "${decls}"`);

// ---- Wiki 1: the reading column -------------------------------------------------------------------------------------

test("Wiki 1: one 760px column, centred in what the list leaves, filling it when narrower; Edit in the same column", () => {
  const both = rule(wikiCss, ".wk .wk-doc,.wk .wk-ed");
  has(both, "max-width", "var(--u-read-col)");
  has(both, "margin-inline", "auto");
  has(both, "width", "100%");
  has(both, "min-width", "0");
  assert.doesNotMatch(wikiCss, /max-width:720px/);
  // The edge: half of what the list and the column leave, never under the gutter, on the screen's own container.
  assert.match(wikiCss, /\n\.wk\{--wk-nav:264px;--wk-edge:max\(var\(--u-gutter\),calc\(\(100cqi - var\(--wk-nav\) - var\(--u-read-col\)\) \/ 2\)\)\}/);
  assert.match(wikiCss, /@supports \(width:round\(down,1px,1px\)\)\{\s*\.wk\{--wk-edge:max\(var\(--u-gutter\),round\(down,/);
  has(rule(wikiCss, ".wk .wk-app"), "grid-template-columns", "var(--wk-nav) minmax(0,1fr)");
  // The pane keeps the gutter and the column centres itself in what is left, a scrollbar never taken from it.
  has(rule(wikiCss, ".wk .wk-pane"), "padding", "28px var(--u-gutter) 64px");
  // The bar's page part stands on the column's two edges (slice Wiki 4, U6-W2): its tools end where the column ends.
  has(rule(wikiCss, ".wk .wk-bp"), "padding", "8px var(--wk-edge)");
  // Every edit mode, Split too, keeps the column (M2); the phone keeps its own padding.
  assert.doesNotMatch(wikiCss, /\.wk-ed:has\(/);
  has(rule(wikiCss, ".wk.wk-ph .wk-pane"), "padding", "0 16px 32px");
  const tokens = read("design/unified.css");
  assert.match(tokens, /--u-read: 760px;/);
  assert.match(read("appearance/appearance.css"), /:root \{[^}]*--u-read-col: var\(--u-read\);/, "the column is it until the member chooses another reading width");
  assert.match(tokens, /--u-gutter: 16px;/);
});

test("Wiki 1: the title is the page size, the summary the reading size under it, the note one quiet line", () => {
  has(rule(wikiCss, ".wk .wk-doc>.wk-dh h2"), "font", "var(--u-t-page)");
  assert.match(rule(wikiCss, ".wk .wk-dh h2"), /text-wrap:balance/);
  has(rule(wikiCss, ".wk .wk-dh"), "gap", "8px");
  const sum = rule(wikiCss, ".wk .wk-sum");
  has(sum, "font", "var(--u-t-read)");
  has(sum, "color", "var(--u-text-2)");
  const note = rule(wikiCss, ".wk .wk-doc>.wk-note");
  has(note, "background", "none");
  has(note, "padding", "0");
  has(note, "color", "var(--u-text-2)");
});

test("Wiki 1: headings, lists, the pull quote and links take the chapter's measures", () => {
  has(rule(wikiCss, ".wk .wk-md.pz-w"), "gap", "16px");
  const h2 = rule(wikiCss, ".wk .wk-md.pz-w>:is([data-markdown=h1],[data-markdown=h2])");
  has(h2, "font", "var(--u-t-title)");
  assert.match(h2, /margin:20px 0 0!important/);
  const h3 = rule(wikiCss, ".wk .wk-md.pz-w>:is([data-markdown=h3],[data-markdown=h4],[data-markdown=h5],[data-markdown=h6])");
  has(h3, "font-weight", "600");
  const lists = rule(wikiCss, ".wk .wk-md.pz-w :is([data-markdown=ul],[data-markdown=ol])");
  has(lists, "padding-inline-start", "24px");
  has(lists, "gap", "4px");
  has(rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=li]::marker"), "color", "var(--u-text-2)");
  const quote = rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=blockquote]");
  // A block, never a grid: quotes nest as deep as the words do, and nested grids are laid out once per level above.
  has(quote, "display", "block");
  has(quote, "border", "0");
  has(quote, "background", "none");
  has(quote, "font", "var(--u-t-title)");
  // A link, but never a chip made from one (a hub link's `<a>` stays the chip).
  // The chip is left out at no weight, so a page not written yet (0,4,1) and a callout title's link still win.
  const link = rule(wikiCss, ".wk .wk-md a.wk-lnk:where(:not(.ech)),.wk .wk-md.pz-w [data-markdown=a]:where(:not(.ech))");
  assert.doesNotMatch(wikiCss.replace(/:where\(:not\(\.ech\)\)/g, ""), /:not\(\.ech\)/);
  has(link, "text-decoration-color", "var(--u-text-2)");
  has(link, "text-underline-offset", "3px");
  has(rule(wikiCss, ".wk .wk-md a.wk-lnk[data-missing]"), "text-decoration-style", "dashed");
});

// ---- Wiki 2: frames ------------------------------------------------------------------------------------------------

test("Wiki 2: code is the kit's frame, a flat panel with a header and the kit's Copy at its end (K1)", () => {
  const block = rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-block]");
  has(block, "border", "0");
  has(block, "border-radius", "var(--u-r-panel)");
  has(block, "background", "var(--u-panel)");
  has(block, "overflow", "hidden");
  const head = rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-header]");
  has(head, "min-height", "calc(var(--u-tap) + 8px)");
  has(head, "padding-block", "0");
  has(head, "padding-inline", "16px 4px");
  has(head, "font", "var(--u-t-small)");
  const pre = rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-block] pre");
  has(pre, "overflow-x", "auto");
  has(pre, "tab-size", "2");
  has(pre, "padding", "0 16px 16px");
  has(rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-header] button.u-copy"), "width", "var(--u-tap)");
});

test("Wiki 2: the wiki's words draw no Copy of the renderer's; the kit's Copy code goes in each header, and the pre is a named stop", () => {
  const wiki = words.slice(words.indexOf("const WIKI: HtmlOptions"), words.indexOf("};", words.indexOf("const WIKI: HtmlOptions")));
  assert.match(wiki, /controls:\s*\{\s*code:\s*\{\s*copy:\s*false,\s*download:\s*false\s*\}\s*\}/);
  assert.match(words, /import \{ CopyButton, WrapButton \} from "\.\.\/kit\/Code";/);
  const mark = words.slice(words.indexOf("export function markCode"), words.indexOf("// The code highlighter"));
  // Each header's controls, the kit's Wrap and Copy code, drawn once under the words' owner.
  assert.match(mark, /runWithOwner\(owner, \(\) => render\(\(\) => <CodeControls block=\{block\} wraps=\{wraps\} at=\{n\} all=\{all\} say=\{say\} refold=\{refold\} \/>, host\)\)/);
  const controls = words.slice(words.indexOf("function CodeControls"), words.indexOf("export function markCode"));
  assert.match(controls, /<WrapButton wrapped=\{on\} onToggle=\{toggle\} \/>/);
  assert.match(controls, /<CopyButton text=\{[^}]*\} label="Copy code" say=\{props\.say\} \/>/);
  assert.match(read("i18n/catalogs/en/threadBoot.ts"), /"md\.copyCode": "Copy code"/);
  // Wrap is kept by the block's place, and said again on every paint.
  assert.match(mark, /block\.toggleAttribute\("data-wrap", wrapped\)/);
  assert.doesNotMatch(mark.replace(/runWithOwner\(owner, \(\) => render\(/, ""), /\brender\(/);
  // The pre is a tab stop while it scrolls sideways; wrapped, nothing scrolls, so it leaves the tab order (#39198 n1),
  // said on every paint and on each press of Wrap.
  assert.match(mark, /codeStop\(pre, wrapped\);/);
  // `codeStop` is its own plain module (#51214 m2), shared by a fenced block and a command's (`jobs/Play`).
  assert.match(words, /import \{ codeStop \} from "\.\/codeStop";/);
  const stopSrc = read("md/codeStop.ts");
  const stop = stopSrc.slice(stopSrc.indexOf("export function codeStop"), stopSrc.indexOf("export function commandStop"));
  assert.match(stop, /if \(wrapped\) pre\.removeAttribute\("tabindex"\);/);
  assert.match(stop, /else if \(pre\.getAttribute\("tabindex"\) !== "0"\) pre\.setAttribute\("tabindex", "0"\);/);
  assert.match(controls, /props\.block\.toggleAttribute\("data-wrap", next\);\s*codeStop\(props\.block\.querySelector<HTMLElement>\(":scope > pre"\), next\);/);
  // Every caller keeps its blocks' Wrap: `wraps` is required, never a fresh map that forgets it (#39198 nit).
  assert.match(mark, /owner: Owner \| null, wraps: Map<number, boolean>, say\?:/);
  // The header part the controls sit in is named for them on every surface, never the wiki's alone (#39198 nit).
  assert.match(mark, /host\.classList\.add\("u-code-ctl"\);/);
  assert.doesNotMatch(words, /wk-copy/);
  assert.match(mark, /`Code, \$\{lang\}`/);
  // Controls a repaint dropped are let go; ones still in place (Copy and Wrap both) are never made twice.
  assert.match(mark, /stop\(\);\s*mounted\.delete\(host\);/);
  assert.match(mark, /mounted\.has\(host\)\) continue;/);
  // Every surface's words (a thread's, a card's, a wiki page's), on each paint and once laid out; a wiki page's Copy
  // says "Copied" itself, elsewhere the app's announcer does (a thread's column holds no live region).
  assert.match(words, /if \(!gone && root\) markCode\(root, copies, owner, wraps, told\.wiki \? undefined : announce, wrapAll, fold\);/);
  const base = words.slice(words.indexOf("const BASE: HtmlOptions"), words.indexOf("};", words.indexOf("const BASE: HtmlOptions")));
  assert.match(base, /controls:\s*\{\s*code:\s*\{\s*copy:\s*false,\s*download:\s*false\s*\}\s*\}/, "never the renderer's own Copy");
  assert.equal((words.match(/\n\s+code\(\);/g) ?? []).length, 2);
});

test("Wiki 2: Copy answers in the button itself: a check, a polite \"Copied\", and a toast only when it fails (ruling 31)", async () => {
  const say = await load("kit/say");
  assert.equal(say.copiedWord(), "Copied");
  assert.equal(say.AFTER_MS, 2000);
  assert.equal(say.copyFailedWord(), "Copying did not work. Select it and copy by hand.");
  const copy = kitCode.slice(kitCode.indexOf("export function CopyButton"), kitCode.indexOf("export interface CodeProps"));
  // The one toast is the failure's, before the success path starts.
  assert.equal((copy.match(/toast\(/g) ?? []).length, 1);
  assert.ok(copy.indexOf("toast(copyFailedWord())") < copy.indexOf("setDone(true)"));
  assert.match(copy, /aria-live="polite"/);
  assert.match(copy, /done\(\) \? "i-check" : "i-copy"/);
  for (const id of ["i-copy", "i-check"]) assert.match(sprite, new RegExp(`<symbol id="${id}"`));
});

test("Wrap: a toggle beside Copy, pressed when on, its icon the sprite's; Copy can say \"Copied\" through the announcer", () => {
  const wrap = kitCode.slice(kitCode.indexOf("export function WrapButton"));
  assert.match(wrap, /class=\{props\.class \? `u-ib u-wrap \$\{props\.class\}` : "u-ib u-wrap"\}/);
  assert.match(wrap, /aria-pressed=\{props\.wrapped\(\) \? "true" : "false"\}/);
  assert.match(wrap, /<Ic i="i-wrap" class="u-ic" \/>/);
  assert.match(sprite, /<symbol id="i-wrap" viewBox="0 0 24 24">/);
  // The wiki keeps Wrap's box beside Copy, and wraps whole lines with the numbers stepped aside.
  has(rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-header] button.u-wrap"), "width", "var(--u-tap)");
  has(rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-block][data-wrap] [data-markdown=line-numbers]"), "display", "none");
  // Hovered by a mouse, the wiki's Wrap and Copy stand on the control step as Wrap on does (#39198 n3, #46133): a page's
  // code is the panel, and the root's --u-step is the panel's own colour, so a disc of it would not show. Said in the
  // wiki's own sheet (never by which sheet loads last), a colour alone; a callout's on its surface, a phone's callout
  // (no panel) on the control step again.
  const flatWiki = wikiCss.replace(/\/\*[\s\S]*?\*\//g, "");
  assert.ok(flatWiki.includes("@media (hover:hover){\n  .wk .wk-md.pz-w [data-markdown=code-header] :is(button.u-wrap,button.u-copy):hover{background-color:var(--control)}"), "the wiki's own hover disc");
  assert.ok(flatWiki.includes(".wk .wk-co .wk-md.pz-w [data-markdown=code-header] :is(button.u-wrap,button.u-copy):hover{background-color:var(--u-surf)}"));
  assert.ok(flatWiki.includes(".wk.wk-ph .wk-co .wk-md.pz-w [data-markdown=code-header] :is(button.u-wrap,button.u-copy):hover{background-color:var(--control)}"));
  has(rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-header] button.u-wrap[data-on]"), "background-color", "var(--control)");
  has(rule(wikiCss, ".wk.wk-ph .wk-co .wk-md.pz-w [data-markdown=code-header] button.u-wrap[data-on]"), "background-color", "var(--control)");
  for (const [, sel, body] of flatWiki.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (/button\.u-(?:wrap|copy)/.test(sel) && /:hover|\[data-on\]/.test(sel)) assert.doesNotMatch(body, /(^|;)\s*background\s*:/, `${sel.trim()}: a colour alone`);
  }
  has(rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=code-header]>.u-code-ctl"), "display", "inline-flex");
  // A Copy given \`say\` draws no live region of its own.
  const copy = kitCode.slice(kitCode.indexOf("export function CopyButton"), kitCode.indexOf("export interface CodeProps"));
  assert.match(copy, /if \(props\.say\) props\.say\(copiedWord\(\)\);\s*else setSaid\(copiedWord\(\)\);/);
  assert.match(copy, /<Show when=\{!props\.say\}>\s*<span class="u-sr" role="status" aria-live="polite">/);
});

test("Wiki 2: a wide table scrolls inside its own frame, never the page", () => {
  const box = rule(wikiCss, ".wk .wk-md.pz-w .pz-tw");
  has(box, "overflow-x", "auto");
  has(box, "max-width", "100%");
  has(box, "overscroll-behavior-x", "contain");
  const cells = rule(wikiCss, ".wk .wk-md.pz-w .pz-tw :is([data-markdown=th],[data-markdown=td])");
  has(cells, "padding-block", "8px");
  has(cells, "padding-inline", "0 20px");
  has(cells, "border-bottom", "1px solid var(--u-rule)");
  has(rule(wikiCss, ".wk .wk-md.pz-w .pz-tw [data-markdown=th]"), "color", "var(--u-text-2)");
  // The box takes the keyboard only once it is wider than the pane, named as a table (shared with replies).
  assert.match(words, /export function focusScroller\(box: HTMLElement, name = "Scrollable table"\)/);
  assert.match(read("i18n/catalogs/en/threadBoot.ts"), /"md\.scrollableTable": "Scrollable table"/);
});

test("Wiki 2: a picture and a diagram sit in the flat panel frame; a wide diagram scrolls inside it, and opens larger", () => {
  const pic = rule(wikiCss, ".wk .wk-md .limg-b");
  has(pic, "padding", "16px");
  has(pic, "background", "var(--u-panel)");
  has(pic, "border-radius", "var(--u-r-panel)");
  has(rule(wikiCss, ".wk .wk-md .limg-i"), "max-width", "100%");
  const frame = rule(wikiCss, ".wk .wk-mmd-x");
  has(frame, "padding", "16px");
  has(frame, "background", "var(--u-panel)");
  has(frame, "overflow-x", "auto");
  has(rule(wikiCss, ".wk .wk-mmd-i"), "max-width", "none");
  assert.match(mermaid, /aria-label="Open the diagram larger"/);
  assert.match(mermaid, /<figcaption class="wk-cap">/);
  assert.match(mermaid, /focusScroller\(scroller, `\$\{title\(\)\}\. Scrolls sideways\.`\)/);
  assert.match(mermaid, /openDeliverableOverlay\(\{ target: \{ kind: "local", blob, name: `\$\{title\(\) \|\| "Diagram"\}\.svg` \}/, "opens larger in the Deliverable Overlay");
  assert.match(sprite, /<symbol id="i-full"/);
  // Drawn in the frame's colours: its ground the frame's surface, a node one step up (a callout's frame says its own).
  assert.match(mermaid, /const surf = read\("--wk-dia-surf, var\(--u-panel, var\(--panel\)\)"/);
  assert.match(mermaid, /const fill = read\("--wk-dia-fill, var\(--u-control, var\(--control\)\)"/);
  for (const k of ["background", "clusterBkg", "edgeLabelBackground", "tertiaryColor"]) assert.match(look, new RegExp(`\\n\\s+${k}: surf,`), k);
  for (const k of ["mainBkg", "primaryColor", "noteBkgColor", "actorBkg"]) assert.match(look, new RegExp(`\\n\\s+${k}: fill,`), k);
  assert.match(rule(wikiCss, ".wk .wk-mmd"), /--wk-dia-surf:var\(--u-panel\);--wk-dia-fill:var\(--u-control\)/);
  // What the shipped tests read stays: the figure's state and the picture's name.
  assert.match(mermaid, /class="wk-blk wk-mmd" data-state=\{state\(\)\.s\}/);
  assert.match(mermaid, /<img class="wk-mmd-i" src=\{ok\(\)\.url\} alt=\{title\(\)\}/);
});

// ---- Wiki 3: callouts and chips --------------------------------------------------------------------------------------

test("Wiki 3: the five callouts are cut out with their names", async () => {
  const split = await load("md/split");
  const kinds = ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"];
  const text = kinds.map((k) => `> [!${k}]\n> Words for ${k.toLowerCase()}.`).join("\n\nBetween.\n\n");
  const callouts = split.split(text, { wiki: true }).filter((p) => p.kind === "callout");
  assert.deepEqual(
    callouts.map((c) => [c.tone, c.title]),
    [
      ["note", "Note"],
      ["tip", "Tip"],
      ["important", "Important"],
      ["warning", "Warning"],
      ["caution", "Caution"],
    ],
  );
  assert.deepEqual(Object.values(split.TONES), ["Note", "Tip", "Important", "Warning", "Caution"]);
});

test("Wiki 3: each callout has its own outline icon, the kind's name first, flat with no stripe or tint; every icon in the second colour, Caution's too (ruling 46)", () => {
  const m = /export const CALLOUT_ICON[^=]*=\s*(\{[^}]*\})/.exec(wikiBody);
  assert.ok(m, "CALLOUT_ICON");
  const icons = Function(`return (${m[1]})`)();
  assert.deepEqual(icons, { note: "i-note", tip: "i-tip", important: "i-flag", warning: "i-warn", caution: "i-fault" });
  for (const id of Object.values(icons)) assert.match(sprite, new RegExp(`<symbol id="${id}"`), id);
  assert.match(wikiBody, /<Ic i=\{CALLOUT_ICON\[c\(\)\.tone\]\} class="ic wk-coi" \/>/);
  assert.match(wikiBody, /role="note" aria-labelledby=\{`\$\{id\}-t`\}/);
  // A title of its own still says the kind first, to a screen reader.
  assert.match(wikiBody, /<span class="u-sr">\{labelled\(TONES\[c\(\)\.tone\], ""\)\}<\/span>/);
  const co = rule(wikiCss, ".wk .wk-co", 0);
  has(co, "grid-template-columns", "auto minmax(0,1fr)");
  has(co, "gap", "12px");
  has(co, "padding", "12px 16px");
  has(co, "background", "var(--u-panel)");
  assert.doesNotMatch(wikiCss, /--wk-tone/);
  assert.doesNotMatch(co, /(^|;)border(-(top|right|bottom|left|inline|block)(-(start|end))?)?(-(width|style|color))?\s*:/);
  has(rule(wikiCss, ".wk .wk-co>.wk-coi"), "color", "var(--u-text-2)");
  assert.doesNotMatch(wikiCss, /data-tone=caution/);
  assert.doesNotMatch(wikiCss.slice(wikiCss.indexOf("/* callouts (slice Wiki 3)"), wikiCss.indexOf("/* a block that reads as nothing")), /--u-fault|--wk-fault/);
  has(rule(wikiCss, ".wk .wk-cot"), "font", "var(--u-t-name)");
  // A title of its own keeps the name's voice: the words root under it is held above the column's own rules.
  has(rule(wikiCss, ".wk .wk-cot .wk-cotw.wk-md.pz-w"), "font", "inherit");
  // A callout is a panel: what rests on it takes the panel's step, frames inside it included.
  assert.match(wikiCss, /\n\.wk \.wk-co\{--u-surf:var\(--u-panel\);--u-step:var\(--u-control\);--u-hover:color-mix\(in srgb,var\(--u-text\) 4%,transparent\)\}/);
  // A picture's offline tile too (#42493).
  has(rule(wikiCss, ".wk .wk-co .wk-md.pz-w [data-markdown=code-block],.wk .wk-co .wk-md .limg-b,.wk .wk-co .wk-mmd-x,.wk .wk-co .wk-md .limg-err"), "background", "var(--u-step)");
  assert.match(rule(wikiCss, ".wk .wk-co .wk-co"), /--u-step:var\(--u-panel\);background:var\(--u-control\)/);
});

test("Wiki 3: chips are 24px pills at the reading size on both frames, the name cut before the state word, never underlined", () => {
  const chip = rule(wikiCss, ".wk .wk-md .ech");
  has(chip, "min-height", "24px");
  has(chip, "padding", "0 8px");
  has(chip, "--wk-ref-y", "-2px");
  has(chip, "margin-block", "var(--wk-ref-y)");
  has(chip, "background", "var(--u-step)");
  has(chip, "font", "var(--u-t-read)");
  has(chip, "max-width", "100%");
  has(chip, "position", "relative");
  has(chip, "text-decoration", "none");
  has(rule(wikiCss, ".wk .wk-md .ech .echt"), "text-overflow", "ellipsis");
  has(rule(wikiCss, ".wk .wk-md .ech .echs"), "flex", "none");
  // Ruling 37: a state's own colours (entity-hover.css) are never flattened here.
  for (const sel of [".wk .wk-md .ech .echs", ".wk .wk-md .ech .ic.s"]) assert.doesNotMatch(rule(wikiCss, sel), /(^|;)color:/, sel);
  // On a phone: still 24px, its press area the tap height, a link's chip as a button's.
  assert.doesNotMatch(wikiCss, /26px/);
  has(rule(wikiCss, ".wk.wk-ph .wk-md .ech"), "--wk-ref-y", "calc((var(--u-tap) - 24px) / 2)");
  has(rule(wikiCss, ".wk.wk-ph .wk-md :is(a,button).ech::before"), "inset", "calc(-1 * var(--wk-ref-y)) 0");
  // Hover underlines the name, only where a pointer hovers; another member's chip is no control.
  assert.match(wikiCss, /@media \(hover:hover\)\{\s*\.wk \.wk-md :is\(a,button\)\.ech:hover \.echt\{text-decoration:underline 1px;/);
  assert.doesNotMatch(wikiCss, /button\.ech:hover\{background/);
  has(rule(read("design/structured-content.css"), "span.ech.ech[data-person]"), "cursor", "default");
});

test("Wiki 2 and 3 on a phone: the lab's measures, and a callout with no panel, a rule over and under it", () => {
  has(rule(wikiCss, ".wk.wk-ph .wk-md.pz-w [data-markdown=code-header]"), "min-height", "var(--u-tap)");
  has(rule(wikiCss, ".wk.wk-ph .wk-md.pz-w [data-markdown=code-header]"), "padding-inline", "12px calc(12px - (var(--u-tap) - var(--u-ic)) / 2)");
  has(rule(wikiCss, ".wk.wk-ph .wk-md.pz-w [data-markdown=code-block] pre"), "padding", "0 12px 12px");
  has(rule(wikiCss, ".wk.wk-ph .wk-md .limg-b,.wk.wk-ph .wk-mmd-x"), "padding", "12px");
  const quote = rule(wikiCss, ".wk.wk-ph .wk-md.pz-w [data-markdown=blockquote]");
  has(quote, "padding", "12px");
  has(quote, "background", "var(--u-panel)");
  has(quote, "font", "var(--u-t-read)");
  const co = rule(wikiCss, ".wk.wk-ph .wk-co", 0);
  has(co, "padding", "12px 0");
  has(co, "border-block", "1px solid var(--u-rule)");
  has(co, "background", "none");
  has(rule(wikiCss, ".wk.wk-ph .wk-co+.wk-co"), "border-top", "0");
  has(rule(wikiCss, ".wk.wk-ph .wk-co>.wk-coi"), "width", "16px");
  const head = rule(wikiCss, ".wk.wk-ph .wk-cot");
  has(head, "font", "var(--u-t-head)");
  has(head, "color", "var(--u-text-2)");
  // With no panel, what rests in it is back on the page's step.
  assert.match(rule(wikiCss, ".wk.wk-ph .wk-co", 1), /--u-step:var\(--u-control-g\)/);
});

test("Wiki 3: a to-do item has its box and no marker", () => {
  has(rule(wikiCss, ".wk .wk-md.pz-w [data-markdown=li]:has(>input[type=checkbox]:first-child,>p:first-child>input[type=checkbox]:first-child)"), "list-style", "none");
});

// The chips' module, with what it reads from the app stood in.
const ME = "mem_01JD0000000000000000000003";
const OTHER = "mem_01JD0000000000000000000009";
const TASK = "itm_01JD0000000000000000000001";
const THREAD = "thr_01JD0000000000000000000002";
const marks = await load("attach/entityMarks", {
  "./entities": "const entityIcon = () => 'i-doc', entityOf = () => undefined, openEntity = async () => {}, remoteOf = () => undefined, resolveIds = async () => new Map();",
  "./entityMeta": "const chipLabel = (t, k, s) => (s ? `${t}, ${k}, ${s}` : `${t}, ${k}`), chipState = () => null;",
  "../sync": `const status = () => ({ member: ${JSON.stringify(ME)} }), the = () => ({ row: (kind, id) => (kind === "member" && id === ${JSON.stringify(ME)} ? { name: "Mara Lind" } : null) });`,
  "../thread/composerModel": "const KIND_WORDS = { item: 'Task', thread: 'Thread' };",
  "../route": "const go = (to) => (globalThis.__wentTo ??= []).push(to);",
  "../views/ViewIcon": "const onOwnIcons = () => {}, ownIconNode = () => null;",
});

test("Wiki 3: the kind person is read from a hub link (person or member, a member's id); tasks and threads as before", () => {
  assert.deepEqual(marks.refOfHref(`pill-ref://person/${OTHER}`), { kind: "person", id: OTHER });
  assert.deepEqual(marks.refOfHref(`pill-ref://member/${OTHER}`), { kind: "person", id: OTHER });
  assert.deepEqual(marks.refOfHref(`#pill-ref:person/${ME}/`), { kind: "person", id: ME });
  // A person is a member: any other id under the word is no person.
  assert.equal(marks.refOfHref(`pill-ref://person/${THREAD}`), null);
  assert.deepEqual(marks.refOfHref(`pill-ref://item/${TASK}`), { kind: "item", id: TASK });
  assert.deepEqual(marks.refOfHref(`pill-ref://thread/${THREAD}`), { kind: "thread", id: THREAD });
  assert.equal(marks.refOfHref(`pill-ref://thread/${TASK}`), null);
  assert.equal(marks.hashRefLinks(`See [Mara](pill-ref://person/${ME}).`), `See [Mara](#pill-ref:person/${ME}).`);
  assert.equal(marks.personLabel("Mara Lind"), "Person: Mara Lind");
  // A person link pressed before it is a chip (a streaming reply's live tail): only the reader's own place opens, and
  // nothing asks the hub to resolve a member or opens a thread by a member's id.
  const marksSrc = read("attach/entityMarks.ts");
  const fallback = marksSrc.slice(marksSrc.indexOf("// A link not yet made a chip is never followed"), marksSrc.indexOf('document.addEventListener("keydown"'));
  assert.ok(fallback.indexOf('if (ref?.kind === "person") return openPerson(ref.id);') > 0);
  assert.ok(fallback.indexOf('if (ref?.kind === "person")') < fallback.indexOf("openEntity(ref.kind, ref.id)"));
});

/** Just enough of a document for a chip to be made in. */
function standInDocument() {
  const el = (tag) => {
    const node = {
      tagName: tag.toUpperCase(),
      attrs: {},
      dataset: {},
      children: [],
      className: "",
      textContent: "",
      setAttribute(k, v) {
        this.attrs[k] = String(v);
      },
      getAttribute(k) {
        return this.attrs[k] ?? null;
      },
      append(...c) {
        this.children.push(...c);
      },
      prepend(...c) {
        this.children.unshift(...c);
      },
      replaceChildren(...c) {
        this.children = [...c];
      },
      text() {
        return this.textContent + this.children.map((c) => c.text()).join("");
      },
    };
    return node;
  };
  return { createElement: el, createElementNS: (_ns, tag) => el(tag) };
}

test("Wiki 3: a person's chip names them, opens the reader's own place, and is no entity a hover card would ask after", () => {
  const was = globalThis.document;
  globalThis.document = standInDocument();
  try {
    const mine = marks.personChip(ME, "Mara Lind", ME);
    assert.equal(mine.tagName, "BUTTON");
    assert.equal(mine.getAttribute("type"), "button");
    assert.equal(mine.className, "ech");
    assert.deepEqual({ ...mine.dataset }, { kind: "person", person: ME });
    assert.equal(mine.getAttribute("aria-label"), "Person: Mara Lind");
    assert.equal(mine.children[0].attrs.class, "ic s");
    assert.equal(mine.children[0].children[0].attrs.href, "#i-user");
    assert.equal(mine.children[1].className, "echt");
    assert.equal(mine.text(), "Mara Lind");
    assert.equal("entity" in mine.dataset, false);

    // Another member has no screen in the app yet: the name, read with its kind, and no control.
    const theirs = marks.personChip(OTHER, "Joe Park", ME);
    assert.equal(theirs.tagName, "SPAN");
    assert.equal(theirs.getAttribute("type"), null);
    assert.equal(theirs.children[0].className, "u-sr");
    assert.equal(theirs.text(), "Person: Joe Park");

    globalThis.__wentTo = [];
    marks.openPerson(ME);
    assert.deepEqual(globalThis.__wentTo, [{ project: null, screen: { kind: "settings" } }]);
    marks.openPerson(OTHER);
    assert.equal(globalThis.__wentTo.length, 1);
  } finally {
    globalThis.document = was;
  }
});
