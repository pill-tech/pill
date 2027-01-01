// Right to left across the app (itm_01MADYCBPSW7G1PF692D8NJ60M, waves/active #48844), outside src/deliverables/:
//
//   A. Words that keep their own order: a label of Latin, numbers and punctuation ("8 s ago", "0 of 8 active",
//      "Cobalt, Hive", "+14155550100", "14 shards can't fit the runner budget") in an inline isolate (`<bdi>`, or a
//      `dir="auto"` part), never a block turned left to right, so the line keeps its page's start edge.
//   B. A directional mark (`i-chev`, `i-back`, `i-forward`, and the rest `turns.ts` names) points the way the page reads: a closed fold
//      and a row that opens a page point left, an open fold down, Back right; never turned twice; a row's chevron
//      drawn onto the column's end edge by its `<use>`'s translate stays on that edge.
//   C. Spacing by the words' direction (Review 1 N1, #48516), and code and changes left to right on any page.
//
// The static half reads the sources; the live half (CHROME and a built pill-hub) measures the real app in a headless
// Chrome, left to right and then right to left on the same page, each mark against itself.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const raw = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const flat = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ");
const css = (p) => flat(raw(p));
/** Every rule (selector, body) of a flattened sheet whose selector matches `sel`. */
const rules = (text, sel) => [...text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, s, b]) => [s.trim(), b.trim()]).filter(([s]) => sel.test(s));
const RTL = ":is([dir=rtl],[dir=rtl] *)";
/** The marks a deliverable's own sheets turn; the rest that turn do everywhere. */
const MARKS = ["i-chev", "i-back", "i-forward"];
const SHEETS = readdirSync(SRC, { recursive: true })
  .filter((f) => f.endsWith(".css") && !f.split(/[\\/]/).includes("deliverables"))
  .map((f) => [relative(SRC, resolve(SRC, f)).split("\\").join("/"), css(f)]);

// ------------------------------------------------------------------------------------------------- B, the sources

test("B: right to left, every sprite chevron, Back and Forward turns by `scale: -1 1`, deliverables aside, by the dir attribute", () => {
  const main = asEnglish(readFileSync(resolve(SRC, "main.tsx"), "utf8"));
  const at = main.indexOf('import "./design/rtl-chevrons.css";');
  assert.ok(at > 0 && at < main.indexOf('import "./design/no-focus-outline.css";'), "imported, after the component sheets");
  const t = css("design/rtl-chevrons.css");
  assert.doesNotMatch(t, /:dir\(/, "never :dir() (css-dir-lowering.test.mjs)");
  assert.doesNotMatch(t, /text-align\s*:\s*(?:left|right)/, "no physical alignment (wip/app-rtl-text-align)");
  const [[sel, body], [all, allBody]] = rules(t, /^html svg\[data-turns/);
  assert.ok(sel.includes(RTL), "by the dir attribute");
  assert.equal(sel, `html svg[data-turns]${RTL}`, "no class round the mark is asked: a class changed on a list would style all in it again");
  // Nothing under a deliverable: it says so itself, and what is inside it inherits that.
  assert.deepEqual(rules(t, /^\[class\^="dlv"\]/), [['[class^="dlv"], [class*=" dlv"]', "--mark-turn: none;"]]);
  assert.equal(body, "scale: var(--mark-turn, -1 1);", "the individual transform property: a rule's own `transform` (an open fold's turn) composes with it");
  // The rest that lie along the line of reading turn everywhere, a deliverable's tools too: the same weight, and later.
  assert.equal(all, `html svg[data-turns="all"]${RTL}`);
  assert.equal(allBody, "scale: -1 1;");
  // Which marks turn: the same wherever the app draws the sprite, said on the `<svg>`; no `:has()` asks an icon.
  assert.doesNotMatch(t, /:has\(/);
  const sets = (f) => [...raw(f).matchAll(/new Set\(\[([^\]]*)\]\)/g)].map((m) => [...m[1].matchAll(/"(i-[\w-]+)"/g)].map((x) => x[1])).filter((x) => x.length);
  const [few, rest] = sets("turns.ts");
  assert.deepEqual(few, MARKS);
  assert.ok(rest.length > 15 && new Set([...few, ...rest]).size === few.length + rest.length, "each mark named once");
  assert.deepEqual(sets("deliverables/adapters/shared.tsx"), [few, rest], "the deliverables' copy of the two sets");
  const sprite = raw("design/sprite.svg");
  for (const id of [...few, ...rest]) assert.ok(sprite.includes(`id="${id}"`), `${id} is in the sprite`);
  assert.match(raw("ui.tsx"), /data-turns=\{turns\(props\.i\)\} aria-hidden="true">\s*<use href=\{`#\$\{props\.i\}`\} \/>/);
  for (const f of ["attach/drag.ts", "attach/entityMarks.ts", "shell/swipeBack.ts"]) assert.match(raw(f), /if \(turn !== undefined\) svg\.setAttribute\("data-turns", turn\);/, f);
  // Every other `<use>` in the app names a mark that never turns (a brand's, Pause, a change's kind), or is the secret
  // form's own page (no right to left sheet).
  const drawn = readdirSync(SRC, { recursive: true }).map((f) => String(f).split("\\").join("/")).filter((f) => /\.tsx?$/.test(f) && /<use href|createElementNS\([^)]*"use"\)/.test(raw(f))).sort();
  assert.deepEqual(drawn, ["attach/drag.ts", "attach/entityMarks.ts", "chat/ChannelChat.tsx", "deliverables/adapters/shared.tsx", "secret-form/bits.tsx", "settings/integrations/SetupKinds.tsx", "shell/swipeBack.ts", "thread/Changes.tsx", "ui.tsx"], "a new place that draws the sprite: give it `data-turns`");
});

test("B: a pair that points apart left to right does right to left, on a page and in a deliverable; digits are never mirrored", async () => {
  const { turns } = await import("../src/turns.ts");
  // Where each stands: "" is held still in a deliverable, "all" turns there too. A pair split between the two would point one way.
  for (const [a, b] of [["i-arrow-l", "i-go"], ["i-back", "i-forward"], ["i-undo", "i-redo"], ["i-indent-less", "i-indent-more"]]) assert.ok(turns(a) !== undefined && turns(a) === turns(b), `${a} and ${b}: ${turns(a)}, ${turns(b)}`);
  assert.equal(turns("i-arrow-l"), "all");
  // A numbered list shows a 1 and a 2; a bulleted one no words at all.
  assert.deepEqual([turns("i-list"), turns("i-bullets")], [undefined, "all"]);
  // Slides' three pairs: Previous and Next in a show, Move slide left and right, and Position, which moves to a side of
  // the slide, so its rail is laid left to right on any page and its arrows are held as drawn.
  const deck = asEnglish(raw("deliverables/office/PresentationEditor.tsx"), { tr: "" });
  assert.match(deck, /aria-label="Previous slide"[^\n]*>\n\s*<Ic i="i-arrow-l" \/>[\s\S]{0,500}?aria-label="Next slide"[^\n]*>\n\s*<Ic i="i-go" \/>/);
  assert.match(deck, /icon: "i-arrow-l", label: "Move slide left" \} : \{ icon: "i-go", label: "Move slide right"/);
  assert.match(deck, /<div class="dlv-od-seg" dir="ltr" role="group" aria-label="Position">\s*<IconTool icon="i-arrow-l" label="Move shape left"[^\n]*\n\s*<IconTool icon="i-go" label="Move shape right"/);
  // A file's bar, over an ask: Previous and Next among its files, which the Overlay hands to the bar's own steps. Those
  // two are held still in a deliverable, and its sheet turns the pair together, once.
  assert.match(raw("deliverables/DeliverableOverlay.tsx"), /<DeliverableView\b[^<]*?\n\s*siblings=\{siblings\(\)\}/);
  assert.match(raw("deliverables/FileSteps.tsx"), /<span class="dlv-sibs"[^\n]*>\n\s*<button [^\n]*data-step="-1" aria-label="Previous file"[^\n]*>\n\s*<Ic i="i-back" \/>\n\s*<\/button>\n\s*<button [^\n]*data-step="1" aria-label="Next file"[^\n]*>\n\s*<Ic i="i-forward" \/>/);
  assert.deepEqual([turns("i-back"), turns("i-forward")], ["", ""]);
  assert.deepEqual(rules(css("deliverables/deliverables.css"), /^\.dlv-sibs \.ic/), [[`.dlv-sibs .ic${RTL}`, "transform:scaleX(-1)"]]);
  assert.deepEqual(rules(css("design/rtl-chevrons.css"), /^\.dlv-od-seg/), [[".dlv-od-seg[dir=ltr] svg[data-turns]", "scale: none;"]]);
});

test("B: a mark that already turns by its own scaleX(-1) right to left is never turned twice (every such rule, every sheet)", () => {
  const t = css("design/rtl-chevrons.css");
  const reset = rules(t, /^:is\(\.fh > \.chv/)[0];
  assert.ok(reset, "the reset rule");
  assert.equal(reset[1], "scale: none;");
  // One selector a mark: a list split at its own commas, a leading `:is(a, b)` said out (`.upa .x`, `.upr .x`), and a
  // turn on a `<use>` read as its `<svg>`'s, which is what the generic rule turns.
  const each = (list) =>
    list.split(/,(?![^()]*\))/).flatMap((s) => {
      const t = s.trim().replace(/\s*>\s*/g, ">").replace(/>use(?=$|[\[:]).*$/, "");
      const m = t.match(/^:is\(([^()]*)\)(.*)$/);
      return m ? m[1].split(",").map((x) => x.trim() + m[2]) : [t];
    });
  assert.deepEqual(each(":is(.a, .b > .c) .d, .e > use[href=\"#i-chev\"]"), [".a .d", ".b>.c .d", ".e"]);
  const covered = each(reset[0].slice(4, reset[0].lastIndexOf(`)${RTL}`)));
  const listed = [...covered];
  // And every other mark this sheet stands aside for (the rows whose `<use>` it turns instead).
  for (const [s, b] of rules(t, /\[dir=rtl\]/)) if (b === "scale: none;" && s !== reset[0]) covered.push(...each(s.replaceAll(RTL, "")));
  // The context menu's submenu chevron and its Back item (context-menu.css), mirrored there already.
  for (const s of [".cxm-i .cxm-c", ".cxm-back .cxm-ic"]) assert.ok(covered.includes(s), `${s} reset`);
  // Every right-to-left rule outside deliverables that mirrors a mark by its transform, found in the sheets.
  // However it says it: `transform: scaleX(-1)` or half a turn, or the individual `rotate` and `scale`, which compose with
  // the generic rule's `scale` (a `rotate:180deg` beside it points the mark back: Glance's `.gl-more`, #54825 P2-1).
  const MIRROR = /(?:^|;)\s*(?:transform\s*:[^;]*(?:scaleX\(\s*-1\s*\)|scale\(\s*-1\b|rotate[YZ]?\(\s*-?(?:180deg|0?\.5turn)\s*\))|rotate\s*:[^;]*-?(?:180deg|0?\.5turn)|scale\s*:\s*-1)/;
  for (const b of ["transform:scaleX(-1)", "color:red;transform:rotate(0deg) scaleX(-1)", "rotate:180deg", "rotate: -180deg", "scale:-1 1", "scale: -1", "transform:rotate(180deg)", "transform: rotate(.5turn)"]) assert.match(b, MIRROR, b);
  for (const b of ["transform:rotate(-135deg)", "transform:rotate(90deg)", "scale:none", "scale:1", "translate:-4px", "transform-origin:right"]) assert.doesNotMatch(b, MIRROR, b);
  const found = [];
  for (const [f, text] of SHEETS) {
    if (f === "design/rtl-chevrons.css") continue;
    for (const [s, b] of rules(text, /\[dir="?rtl"?\]/))
      if (MIRROR.test(b))
        for (const m of s.split(/,(?![^()]*\))/)) {
          const subj = m.trim().replace(/:is\([^()]*\[dir="?rtl"?\][^()]*\)/g, "").replace(/^\[dir="?rtl"?\]\s+/, "").replace(/\[aria-expanded=true\]/g, "");
          for (const one of each(subj)) found.push([f, one]);
        }
  }
  // Marks the generic rule never reaches, so nothing to reset: not the sprite's (a chat bubble's
  // tail). A first setup's track is no mark: an empty bar whose run is mirrored whole.
  const NOT_SPRITE = new Set([".s10k .rn[data-side=out] .cctail", ".u-setup-bar"]);
  const missing = found.filter(([, s]) => !NOT_SPRITE.has(s) && !covered.includes(s)).map(([f, s]) => `${f}: ${s}`);
  assert.deepEqual([...new Set(missing)], [], "a mirrored mark the reset misses: it would point back");
  // And the other way: a mark the list stands aside for that no longer turns itself would point as left to right does.
  const own = new Set(found.map(([, s]) => s));
  const stale = (list, turns) => list.filter((s) => !turns.has(s));
  assert.deepEqual(stale([".a>.x", ".b>.y"], new Set([".a>.x"])), [".b>.y"], "the guard's own measure");
  assert.deepEqual(stale(listed, own), [], "a mark the reset lists with no turn of its own left: take it off the list");
  // The marks this sheet turns itself, by their `<use>`: their reset has that turn beside it, and no other sheet turns
  // them again, by any property (`transform: scaleX(-1)` there would compose with this sheet's `scale` and undo it).
  const byUse = rules(t, /> use$/).flatMap(([s, b]) => (assert.match(b, /^scale: -1 1;/, s), each(s.replaceAll(RTL, "").replace("[data-turns]", ""))));
  assert.deepEqual([...byUse].sort(), covered.filter((s) => !listed.includes(s)).sort(), "each reset row's `<use>` turned, and no other's");
  const twice = (turns) => turns.filter(([, s]) => byUse.includes(s)).map(([f, s]) => `${f}: ${s}`);
  assert.deepEqual(twice([["x.css", ".us-row-e>.ic"], ["x.css", ".fh>.chv"]]), ["x.css: .us-row-e>.ic"], "the guard's own measure");
  assert.deepEqual(twice(found), [], "a row's chevron turned a second time in another sheet");
  for (const s of [".fh>.chv", ".cl-h .hf>.chv", ".th .wkh>.fold.wk>.chv", ".th .hseam-btn>.chv", ".ia-card>.ia-chev", ".bd .rq-step .ic", ".te-rj svg", ".upa .pfn-cv", ".upr .pfn-cv", ".upw .pfn-cv", ".nvr>.nvv"])
    assert.ok(covered.includes(s), `${s} reset`);
});

test("B: a row whose chevron's ink a <use> translate draws onto the end edge turns its <use>, never its <svg> (the translate stays the way it says)", () => {
  const t = css("design/rtl-chevrons.css");
  // A Settings row's pair and a Places phone row's pair, each its own rule (no `.plc2` rule on a Settings row's parts).
  for (const head of [/^:is\(\.us-row-e > \.ic, \.us-row-go > \.ic, \.nvr > \.nvv\)/, /^\.plc2 \.pls-nodes \.nds > li\.ndr-p \.an > \.cv/]) {
    const svgReset = rules(t, head).find(([s]) => !s.includes("> use"));
    const useTurn = rules(t, head).find(([s]) => s.includes("> use"));
    assert.ok(svgReset && useTurn, String(head));
    assert.equal(svgReset[1], "scale: none;");
    assert.equal(useTurn[1], "scale: -1 1; transform-origin: 50% 50%;");
    // Any mark that turns, the arrow of a row that opens elsewhere (`i-open`) too; never a tick or a choice's arrow.
    assert.ok(useTurn[0].includes(`[data-turns]${RTL} > use`), useTurn[0]);
  }
  // Every right-to-left `<use>` translate in the app is one of those rows' (a new one would need the same care).
  const seen = [];
  for (const [f, text] of SHEETS)
    for (const [s, b] of rules(text, /:is\(\[dir=rtl\],\[dir=rtl\] \*\)/)) if (/>\s*use$/.test(s) && /translate\s*:/.test(b)) seen.push(`${f}: ${s}`);
  assert.ok(seen.length >= 4, `the rows' translates: ${seen.join(" | ")}`);
  for (const s of seen) assert.ok(/\.us-row-e ?> ?\.ic|\.us-row-go|li\.ndr-p \.an/.test(s), `${s} is one of the rows`);
  // The translates themselves, as css-dir-rtl-live.test.mjs probes them.
  assert.ok(css("design/settings2.css").includes(".us-row-go:is([dir=rtl],[dir=rtl] *) > .ic > use { translate: calc(2.4px - var(--u-tap) / 2); }"));
  assert.ok(raw("design/places2.css").includes(".an:is([dir=rtl],[dir=rtl] *)>.cv>use{translate:-4.6px}"));
});

test("B: a kit fold's drawn mark points the words' way closed and down open, right to left", () => {
  const t = css("design/rtl-chevrons.css");
  assert.ok(t.includes(".u-fold > summary:is([dir=rtl],[dir=rtl] *)::before { transform: rotate(135deg); }"));
  assert.ok(t.includes(".u-fold[open] > summary:is([dir=rtl],[dir=rtl] *)::before { transform: rotate(45deg); }"));
  assert.ok(raw("sidebar-pages/kit.css").includes(".u-fold > summary::before { content: \"\"; width: 6px; height: 6px; border: solid currentColor; border-width: 0 1.5px 1.5px 0; transform: rotate(-45deg);"), "what it turns");
});

// ------------------------------------------------------------------------------------------------- C, the sources

const PHYSICAL = /(?:^|;)\s*(?:padding-left|padding-right|margin-left|margin-right|left|right)\s*:/;
const fourSides = (b) => /(?:^|;)\s*(?:padding|margin)\s*:\s*\S+\s+\S+\s+\S+\s+\S+/.test(b);

test("C: tables, a count's gap and the trees' depth indents by the words' direction (Review 1 N1, #48516)", () => {
  // The dictation picker's rows (.ctc, .ctb) are gone from dictation.css upstream (61e5fac): nothing left to turn there.
  const screens = css("design/screens.css"), app = css("design/app.css"), wiki = css("wiki/wiki.css");
  for (const [text, sel, want] of [
    [screens, /^:where\(\.s10h\) th:is\(\.tb :where\(th\)\),:where\(\.s10h\) td:is/, "padding-block:0;padding-inline:0 12px;"],
    [screens, /^:where\(\.s10h\) \.num:is\(\.tb :where\(\.num\)\),/, "padding-inline-end:0;"],
    [screens, /^:where\(\.s10h\) \.q:is\(\.col li>\.row>:where\(\.q\)\),/, "margin-inline-start:8px"],
    [app, /^\.s10m \.ab-li$/, "padding-block:0;padding-inline:calc(8px + var(--d,0) * 14px) 8px;"],
    [app, /^\.s10m \.ab-lt th$/, "padding-block:6px;padding-inline:0 6px;"],
    [app, /^\.s10m \.ab-lt td$/, "padding-block:8px;padding-inline:0 6px;"],
    [wiki, /^\.wk \.wk-row$/, "padding-block:0;padding-inline:calc(12px + var(--wk-base, 0px) + var(--wk-step) * 12px) 12px;"],
    [wiki, /^\.wkm \.wkm-pl$/, "padding-block:4px;padding-inline:calc(12px + var(--wk-step) * 12px) 12px;"],
    [wiki, /^\.wk \.wk-search \.ic$/, "inset-inline-start:11px;"],
    [wiki, /^\.wk \.wk-search input$/, "padding-block:0;padding-inline:32px 12px;"],
    [wiki, /^\.wkm \.wkm-find \.ic$/, "inset-inline-start:11px;"],
    [wiki, /^\.wkm \.wkm-find input$/, "padding-block:0;padding-inline:32px 12px;"],
  ]) {
    const found = rules(text, sel);
    assert.ok(found.some(([, b]) => b.includes(want)), `${sel}: ${want}`);
    for (const [s, b] of found) {
      assert.doesNotMatch(b, PHYSICAL, `${s}: a physical side in ${b}`);
      assert.ok(!fourSides(b), `${s}: a four-sided shorthand in ${b}`);
    }
  }
  // A line number's room before it, in every copy of the diffs' sheet.
  for (const f of ["design/board9a.css", "design/board9c.css", "design/ask.css"]) {
    const [[s, b]] = rules(css(f), /^(?::where\(\.th \.ask\) )?\.pz-d \[data-column-number\]$/);
    assert.ok(b.includes("padding-inline-start:2ch") && !b.includes("padding-left"), `${f} ${s}`);
  }
});

test("C: a page's pane keeps its side padding by the words' direction, and so does every rule that sets it again (#53591 P3)", () => {
  for (const [f, sel] of [["design/board9c.css", /^\.main$/], ["design/ask.css", /^:where\(\.th \.ask\) \.main,\.main:where\(\.th \.ask\)$/], ["design/screens.css", /^:where\(\.s10e\) \.main,\.main:where\(\.s10e\)$/]]) {
    const found = rules(css(f), sel).filter(([, b]) => /padding/.test(b));
    assert.equal(found.length, 1, `${f}: the pane's rule`);
    assert.ok(found[0][1].includes("padding-block:12px 0;padding-inline:16px 0;"), `${f}: ${found[0][1]}`);
  }
  // A physical side set over the logical start holds the wrong side right to left (the Inbox's end would lose its 16px).
  // The phone's older reset is beaten on both sides by `.bd .app.r27.phn>.main` (app.css).
  // Or a `padding` of four values whose right (second) and left (fourth) differ (#54825 Minor 2).
  const uneven = (b) =>
    [...b.matchAll(/(?:^|;)\s*padding\s*:([^;]*)/g)].some(([, v]) => {
      const w = [];
      let depth = 0, cur = "";
      for (const ch of `${v.replace(/!important/, "").trim()} `) {
        depth += ch === "(" ? 1 : ch === ")" ? -1 : 0;
        if (/\s/.test(ch) && depth === 0) cur && w.push(cur), (cur = "");
        else cur += ch;
      }
      return w.length === 4 && w[1] !== w[3];
    });
  assert.ok(uneven("gap:0;padding:12px 0 0 16px") && uneven("padding: 0 max(16px, calc((100% - 752px) / 2)) 0 0") && !uneven("padding:12px 16px 16px") && !uneven("padding:0 4px 0 4px"), "the guard's own measure");
  const bare = (x) => { let y; do { y = x; x = x.replace(/\([^()]*\)/g, ""); } while (x !== y); return x; };
  const found = [];
  for (const [f, text] of SHEETS)
    for (const [list, b] of rules(text, /\.main(?![\w-])/)) {
      if (!/(?:^|;)\s*padding-(?:left|right)\s*:/.test(b) && !uneven(b)) continue;
      for (const m of bare(list).split(",")) if (/\.main(?![\w-])[^\s>+~]*$/.test(m.trim())) found.push(`${f}: ${m.trim()}`);
    }
  assert.deepEqual(found, ["design/app.css: .app.r27.phn>.main"]);
});

test("C: code, changes and job output left to right on any page, an isolate; review notes take the page's direction back", () => {
  const t = css("design/structured-content.css");
  assert.ok(
    t.includes('.pz-d :is(pre, [data-code], [data-gutter]), .pz-w[data-markdown="root"] [data-markdown="code-block"] pre, .pz-w[data-markdown="root"] :not(pre) > [data-markdown="code"], .u-code-b, pre.ald-cmd, pre.ald-o, pre.tfail-o, pre.cbc, pre.jop, pre.wk-blk-src, .dla-long-scroll, pre.dla-plain, pre.dla-raw, pre.uw-raw, pre.um-int-why-raw, pre.u-toast-details-code, .onb-prompt > pre, .us-code > code { direction: ltr; unicode-bidi: isolate; }'),
    "the code, a loading change's pre, the fenced block's lines, an inline span, a kit code block, a tool call's command and output, a failure's detail, a command block and its output, a wiki block's source, a deliverable's large, plain and raw text, a channel's, an integration's and a toast's raw details, the setup prompt, a Settings code line",
  );
  assert.ok(t.includes(`pre.pgr-txt${RTL} { unicode-bidi: plaintext; }`), "a plain-text page's lines each by their own words, never forced left to right");
  // Slotted into diffs' shadow root, a review note is the page's own: it takes the page's direction back there.
  assert.ok(t.includes(":is(.chg .pzn, .dla-line-note):is([dir=rtl],[dir=rtl] *) { direction: rtl; unicode-bidi: isolate; }"), "a review note reads the page's way");
  assert.doesNotMatch(t, /\.pz-an\b/, "no rule on a class diffs never draws");
  // A kit code block turns at its scroller (Review 2 P2-A): a wide block opens at scroll 0 on its lines' starts, and
  // its header (`.u-code-h`, the scroller's sibling) keeps the page's direction.
  assert.doesNotMatch(t, /\.u-code-b pre/, "the scroller itself, never only its pre");
  assert.doesNotMatch(t, /\.u-code-h[^{]*\{[^}]*direction/, "the kit block's header keeps the page's");
  // Each of those is drawn as a box of its own, its head or status line outside it: never turned with it.
  for (const [f, m] of [["jobs/Play.tsx", '<pre class="cbc" '], ["jobs/Output.tsx", '<pre class="jop" '], ["wiki/Mermaid.tsx", '<pre class="wk-blk-src">'], ["wiki/brandBlocks.tsx", '<pre class="wk-blk-src">'], ["deliverables/adapters/CodeAndDocsAdapter.tsx", '<div class="dla-long-scroll" '], ["deliverables/adapters/CodeAndDocsAdapter.tsx", '<pre class="out dla-plain" '], ["deliverables/adapters/CodeAndDocsAdapter.tsx", '<pre class="out dla-raw">'], ["assistant/setup/ConnectStep.tsx", '<pre class="uw-raw">'], ["settings/integrations/parts.tsx", '<pre class="um-int-why-raw" '], ["kit/Toast.tsx", '<pre class="u-toast-details-code">'], ["onboarding/AgentStep.tsx", '<div class="onb-prompt">\n        <pre '], ["settings/Form.tsx", 'aria-label={props.label}>\n      <code>{props.text}</code>'], ["asks/PageReview.tsx", '<pre class="pgr-txt">'], ["review/Review.tsx", '<pre class="pgr-txt">']])
    assert.ok(raw(f).includes(m), `${f}: ${m}`);
  assert.doesNotMatch(t, /\.(?:cbk|cbhd|jo|jos|dla-more|dla-long)(?![\w-])[^{}]*\{[^}]*direction/, "the block's head, status and footer keep the page's");
  // The live probe mounts the kit's own markup: kept as kit/Code.tsx draws it.
  const kit = raw("kit/Code.tsx");
  assert.ok(kit.includes('<div class="u-code-b" tabindex={0} role="group"') && kit.includes('<span class="u-code-l">{l}</span>'), "kit/Code.tsx draws the probed markup");
  // Inside the shadow root, where the page's sheets never reach: adopted with the no-ring sheet on every diffs view.
  const pierre = raw("md/pierre.ts");
  assert.ok(pierre.includes('export const SHADOW_CODE_LTR = "pre,[data-code],[data-gutter]{direction:ltr;unicode-bidi:isolate}";'));
  assert.ok(pierre.includes("s.replaceSync(SHADOW_NO_RING + SHADOW_NATIVE_BARS + SHADOW_CODE_LTR);"), "adopted by noShadowRing");
  assert.doesNotMatch(t, /code-header[^{]*\{[^}]*direction/, "the fenced block's header keeps the page's");
});

// ------------------------------------------------------------------------------------------------- A, the sources

test("A: the shared parts isolate plain words: a setting's hint and value, a row's second line, a page's summary, every time", () => {
  const ui = raw("ui.tsx");
  assert.match(ui, /export function iso\(v: JSX\.Element\): JSX\.Element \{\s*return \(typeof v === "string" && v !== ""\) \|\| typeof v === "number" \? <bdi>\{v\}<\/bdi> : v;/);
  assert.ok(ui.includes("<bdi>{clock(props.at, now())}</bdi>"), "Stamp");
  assert.ok(ui.includes("<bdi>{clock(props.from, now())}</bdi>") && ui.includes("<bdi>{took()}</bdi>"), "Span");
  const form = raw("settings/Form.tsx");
  assert.ok(form.includes("{iso(props.line)}"), "LWords' line");
  assert.equal(form.match(/\{iso\(shown\(\)\)\}/g)?.length, 4, "every value LText and LChoice show");
  assert.ok(form.includes("{iso(words())}"), "LWords' many");
  const parts = raw("settings/DetailParts.tsx");
  assert.ok(parts.includes('<p class="dpd">{iso(summary())}</p>'), "a page's summary");
  assert.ok(parts.includes('"us-row-v fault" : "us-row-v"}>{iso(props.value)}</span>'), "LRow's value");
  assert.ok(raw("kit/Row.tsx").includes('<span class="u-row-s">{iso(props.second)}</span>'), "a kit row's second line");
});

test("A: Places, the Inbox, the Assistant and a change's counts isolate their mixed labels", () => {
  const places = raw("settings/Places.tsx");
  for (const s of ["<bdi>{shownName()}</bdi>", "<bdi>{osOf()}</bdi>", "<bdi>{nodeVersion(str(n().id))}</bdi>", "<bdi>{threadsCell()}</bdi>", "<bdi>{phoneBeat()}</bdi>", "<bdi>{seenLabel(beat(n()))}</bdi>"])
    assert.ok(places.includes(s), `Places: ${s}`);
  const needs = raw("asks/NeedsYou.tsx");
  assert.match(needs, /<span class="l2">\s*\{\/\*[\s\S]*?\*\/\}\s*<span class="akr-by" dir="auto">\s*<Show when=\{props\.showProject\}>\s*<ProjectTag/, "who asked: one isolate inside the line");
  for (const s of ["<bdi>{titleOf(a())}</bdi>", "<bdi>{gist()}</bdi>", "<bdi>+{r().says.length - 1}</bdi>", "<bdi>{when()}</bdi>", "<bdi>{from.who()}</bdi>"]) assert.ok(needs.includes(s), `NeedsYou: ${s}`);
  assert.doesNotMatch(needs, /class="l2" dir=/, "the line itself is never turned");
  const focus = css("design/asks-focus.css");
  assert.ok(focus.includes(".bd .akr>.ar>.l2>.akr-by{display:flex;flex:0 1 auto;align-items:center;gap:0;min-width:0;overflow:hidden}"));
  assert.ok(!/\.l2>\.akp|\.l2>\.akr-c/.test(focus), "the project and comma styled inside the isolate");
  const phone = raw("asks/MobileInbox.tsx");
  assert.equal(phone.match(/<bdi>\{meta\(\)\}<\/bdi>/g)?.length, 2, "who asked, on the phone");
  for (const s of ["<bdi>{titleOf(a())}</bdi>", "<bdi>{gist()}</bdi>", "<bdi>{title()}</bdi>", "<bdi>{from.who()}</bdi>", "<bdi>+{r().says.length - 1}</bdi>", "<bdi>{parts().title || noticeLead(n())}</bdi>"]) assert.ok(phone.includes(s), `MobileInbox: ${s}`);
  const approved = raw("assistant/Approved.tsx");
  for (const s of ['<span class="anm" dir="auto">{nameOf(c())}</span>', '<span class="al2" dir="auto">{last(str(ctx.owner()?.id))!.text}</span>', '<span class="al2" dir="auto">{tier === "blocked"', "<bdi>{shownFor(props.c, a())}</bdi>", "<bdi>{docsLine(docs())}</bdi>", "<bdi>{fromOf(props.c, ctx.label)}</bdi>", "<bdi>{props.handle}</bdi>"]) assert.ok(approved.includes(s), `Approved: ${s}`);
  for (const s of ['<span class="anm" dir="auto">{who(r())}</span>', '<span class="al2" dir="auto">{snippet(r())}</span>']) assert.ok(raw("assistant/Requests.tsx").includes(s), `Requests: ${s}`);
  assert.ok(raw("assistant/parts.tsx").includes("<bdi>{props.shown}</bdi>"), "a contact's name in place");
  // One isolate inside the span that is styled by its place (`.l1>.akr-wt`, `.sb-more>.sb-unread`), round all it says.
  assert.match(needs, /<span class="akr-wt num">\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<bdi>\s*<Show when=\{updated\(\)\}>[\s\S]*?\{`\$\{behind\(a\(\)\)\} behind`\}<\/Show>\s*<\/bdi>\s*<\/span>/, "Updated, 3 behind");
  assert.match(needs, /<span class="akr-g">\s*<bdi>/, "an ask's one-line summary");
  assert.match(phone, /<span class="mbi-gist">\s*<bdi>/, "and on the phone");
  assert.match(phone, /<span class="mbi-wt num">\s*<bdi>\s*<Show when=\{updated\(\)\}>[\s\S]*?\{`\$\{behind\(a\(\)\)\} behind`\}<\/Show>\s*<\/bdi>\s*<\/span>/, "and on the phone");
  // An ask's title and an access request's, in every head that draws one (the bar's, the phone's, the page's own).
  for (const f of ["asks/AskView.tsx", "settings/integrations/AccessRequestCard.tsx", "asks/NoticeView.tsx"]) {
    const heads = [...raw(f).matchAll(/<h1[^>]*\bakv-t\b[^>]*>([\s\S]*?)<\/h1>/g)].map((m) => m[1]);
    assert.ok(heads.length >= 1 && heads.every((h) => h.includes("<bdi>")), `${f}: a title with no isolate: ${heads.find((h) => !h.includes("<bdi>"))}`);
  }
  const side = raw("shell/Sidebar.tsx");
  assert.ok(side.includes("<bdi>{`${n()} unread`}</bdi>") && side.includes("<bdi>{m()}</bdi>"), "the sidebar's counts");
  assert.match(raw("asks/ReviewQueueBar.tsx"), /akv-pos">\s*<bdi>\s*\{`\$\{props\.at\} of \$\{props\.of\}`\}\s*<\/bdi>/, "1 of 27");
  for (const f of ["asks/FileUpload.tsx", "asks/NoteAttach.tsx"]) assert.match(raw(f), /akfu-s num">\s*<bdi>\s*\{`\$\{sizeWords\(u\(\)\.loaded\)\} of \$\{sizeWords\(u\(\)\.size\)\}`\}\s*<\/bdi>/, `${f}: 1 MB of 4 MB`);
  // A sentence of the Assistant's, and a wiki doc's one-line summary wherever it is drawn: its full stop at its end.
  assert.match(approved, /<bdi>Other agents ask yours [^<]*<\/bdi>/);
  for (const f of ["Approved", "Requests", "Lines", "parts"]) assert.doesNotMatch(raw(`assistant/${f}.tsx`), /<(?:p|li|span) class="(?:aempty|aq)">\s*[A-Z][^<{]*\.\s*<\//, `${f}: a bare sentence`);
  for (const [f, n] of [["wiki/Wiki.tsx", 3], ["wiki/WikiFolder.tsx", 2], ["wiki/WikiBody.tsx", 1]])
    assert.equal(raw(f).match(/class="wk-(?:sum|rs|srs|bls-s)">\s*<bdi>\{str\([^\n]*summary\)\}<\/bdi>/g)?.length, n, `${f}: the summary`);
  const changes = raw("thread/Changes.tsx");
  assert.ok(changes.includes("<bdi>-{props.file.deletions}</bdi>") && changes.includes("<bdi>+{props.file.additions}</bdi>"), "a file's counts");
  // The Assistant's page itself is another thread's (Assistant.tsx): its Back turns by the stylesheet alone.
  assert.doesNotMatch(raw("assistant/Assistant.tsx"), /<bdi>/);
});

test("A: words that may be cut are written their own way on the page's edge: Home's overview, Inbox History, a release (Wave 2)", () => {
  // An isolate in a clipped line is cut at its first letters right to left ("...bility & Incident Response, Hive"): the
  // box that clips takes its words' direction itself (`dir="auto"`), and stands on the page's edge by `match-parent`.
  const glance = raw("glance/Glance.tsx");
  for (const c of ["gl-t", "gl-s", "gl-e"]) {
    const all = glance.match(new RegExp(`<span class="${c}"[^>]*>`, "g")) ?? [];
    assert.ok(all.length >= 2 && all.every((s) => s.includes('dir="auto"')), `Glance .${c}: ${all.join(" ")}`);
  }
  assert.ok(glance.includes('<span class="one" dir="auto">{r().says[0]}</span>'), "what the answer's button sends");
  assert.match(glance, /<span class="gl-x num">\s*<bdi>\+\{r\(\)\.says\.length - 1\}<\/bdi>/, "+1, never 1+");
  assert.equal(glance.match(/<span class="gl-a num">\s*<bdi>\{shortAgo\(/g)?.length, 2, "how long ago");
  assert.ok(glance.includes("<bdi>{`${props.n} behind`}</bdi>"), "3 behind");
  assert.ok(css("glance/glance.css").includes(":is(.gl-t,.gl-s,.gl-e)[dir]{text-align:-webkit-match-parent;text-align:match-parent}"));
  const history = raw("asks/InboxHistory.tsx");
  for (const s of ['<span class="ih-title" dir="auto">{titleOf(e)}</span>', '<span class="ih-prw" dir="auto">', '<span class="ih-who" dir="auto">{metaWords(!where && placeWords(e), whoWord(e.who, e.project, e.who_own))}</span>', "<bdi>{when(e.at)}</bdi>", "<bdi>{kindWord(e)}</bdi>", "<bdi>{statusWord({ status: statusOf(e) })}</bdi>", "<bdi>{wordsOf(k)}</bdi>", "<bdi>{stale()}</bdi>", '<span class="ih-nl" dir="auto">', "<bdi>{more() ? LOADING_WORDS() : w()}</bdi>"])
    assert.ok(history.includes(s), `InboxHistory: ${s}`);
  assert.ok(css("asks/inbox-history.css").includes(":is(.ih .ih-title, .ih .ih-prw, .ih .ih-who, .ih .ih-nl) { text-align: -webkit-match-parent; text-align: match-parent; }"));
  // The box that draws a hairline before the words is the row's, never the words': turned with them it would jump to
  // their far side.
  for (const [f, box] of [["asks/InboxHistory.tsx", "ih-pre"], ["asks/InboxHistory.tsx", "ih-n num"], ["deliverables/release/AppBuildCard.tsx", "rlc-chip[^\"]*"]]) assert.doesNotMatch(raw(f), new RegExp(`class="${box}"[^>]*\\bdir=`), `${f}: .${box} turned with its words`);
  const card = raw("deliverables/release/AppBuildCard.tsx"), sheet = css("deliverables/release/release-card.css");
  for (const s of ['<p class="rlc-name" dir="auto">', '<span dir="auto">{r().label}</span>', '<span dir="ltr">{url()', "<bdi>{versionSummary(r())}</bdi>", "<bdi>{size()}</bdi>", "<bdi>{artifactLabel(r().artifact_type)}</bdi>", "<bdi>{w}</bdi>", "<bdi>{d.before}</bdi>", "<bdi>{d.after}</bdi>", "<bdi>{d.delta}</bdi>"]) assert.ok(card.includes(s), `AppBuildCard: ${s}`);
  assert.ok(sheet.includes(":is(.rlc-name,.rlc-chip.is-label>span,.rlc-url>span)[dir]{text-align:-webkit-match-parent;text-align:match-parent}"));
  assert.ok(sheet.includes(".rlc-sum>.rlc-chev:is([dir=rtl],[dir=rtl] *){scale:-1 1}"), "a folded part's mark points the words' way");
  for (const [s, b] of rules(sheet, /./)) assert.ok(!PHYSICAL.test(b) && !/text-align\s*:\s*(?:left|right)/.test(b), `release-card.css ${s}: a physical side in ${b}`);
});

test("A: Pre-approve, the board, Usage, a path, a page's lead and Agent Activity isolate their mixed labels (Wave 2)", () => {
  for (const [f, all] of [
    ["assistant/Preapprove.tsx", ['dir="ltr"', "<bdi>{`Anyone can say they're ${name().trim()}. Their first message waits for your OK.`}</bdi>", "<bdi>{why()}</bdi>", "<bdi>{o[1]}</bdi>", "<bdi>{ctx.label(l)}</bdi>"]],
    ["board/Tree.tsx", ['<span class="ab-nm" dir="auto">{it().name}</span>']],
    ["board/Board.tsx", ['<h1 id="ab-title" dir="auto">{title()}</h1>', '<p class="ab-topic" dir="auto">{topic()}</p>']],
    ["board/Inspector.tsx", ["<bdi>#{str(root().path)}</bdi>", '<bdi>{n() === 1 ? "1 reply" : `${n()} replies`}</bdi>']],
    ["usage/Usage.tsx", ["<Note>\n          <bdi>", "{iso(s.value)}", "{iso(s.second)}"]],
    ["usage/UsageRhythm.tsx", ["{iso(f.value)}</dd>", "{iso(f.second)}", "trail={iso(f.value)}"]],
    ["settings/DetailParts.tsx", ['<p class="us-lead">{iso(props.lead)}</p>']],
    ["agents/AgentDiscussions.tsx", ["<bdi>{when()}</bdi></time>", '<td class="ags-c ags-c1" dir={nameDir(title())}>', '<td class="ags-c ags-c2" dir={nameDir(by())}>{by()}</td>', "<bdi>{count()}</bdi>", '<span class="ags-t" dir={nameDir(title())}>{title()}</span>', '<span class="ags-l2" dir={nameDir(by())}>', '<span class="ags-by">{by()}</span>']],
  ])
    for (const s of all) assert.ok(raw(f).includes(s), `${f}: ${s}`);
  assert.match(raw("board/Inspector.tsx"), /<h3 class="ab-th">\s*<span dir="auto">[\s\S]*?<p class="ab-brief">\s*<span dir="auto">/, "a task's title and its brief");
  // What clips takes the words' direction itself, so an isolate inside it, which `dir="auto"` never reads, is a mistake.
  for (const [f, c] of [["board/Tree.tsx", "ab-nm"], ["board/Board.tsx", "ab-topic"], ["agents/AgentDiscussions.tsx", "ags-t"], ["asks/InboxHistory.tsx", "ih-nw"]]) assert.doesNotMatch(raw(f), new RegExp(`class="${c}"[^>]*>\\s*<bdi>`), `${f}: .${c}`);
  const PARENT = "text-align:-webkit-match-parent;text-align:match-parent";
  assert.ok(css("design/app.css").includes(`.s10m :is(.ab-nm,.ab-sh h1,.ab-topic)[dir]{${PARENT}}`), "the board's cut words on their line's start edge");
  assert.ok(css("agents/agents.css").includes(".ags :is(.ags-c1, .ags-c2, .ags-t)[dir] { text-align: -webkit-match-parent; text-align: match-parent; }"));
  // Two lines: who started it and when are one line of words, turned as a whole and put on the row's start edge.
  assert.match(css("agents/agents.css"), /\.ags \.ags-r2 \.ags-l2 \{ display: flex; justify-self: start; min-width: 0; max-width: 100%;/);
  // The comma is the words' own, so it is cut with them; a long swipe left, which hides the time, takes it off.
  assert.ok(css("agents/agents.css").includes('.ags .ags-r2 .ags-by:not(:last-child)::after { content: ","; }'));
  assert.ok(css("design/swipe-row.css").includes(".bd .app li.ags-r2[data-sw-dir=left][data-sw-full] .ags-by::after{content:none}"));
  assert.ok(css("design/assistant.css").includes(`.ait :is(.anm,.al2)[dir]{${PARENT}}`), "a contact's name and last words");
  assert.ok(css("design/assistant.css").includes(`.apd .ainp[dir]{${PARENT}}`) && !/match-parent/.test(raw("assistant/Preapprove.tsx")), "Pre-approve's field, in its sheet");
  const row = raw("board/Row.tsx");
  assert.equal(row.match(/<bdi>#\{str\(m\(\)\.path\)\}<\/bdi>/g)?.length, 2, "#dev/hub, a link and as words");
  assert.ok(row.includes('<span class={task() ? "ab-task-title" : undefined} dir="auto">'), "a message's words");
  assert.match(raw("board/Board.tsx"), /<bdi>\s*<b>\{num\(messages\(\)\)\}<\/b> \{messages\(\) === 1 \? "message" : "messages"\}\s*<\/bdi>[\s\S]*?<bdi>\s*<b>\{num\(agents\(\)\)\}<\/b>/, "38 messages, 10 agents");
  // The gap after a channel's name, a reply's mark and before a message's labels follows the words' direction.
  for (const [s, b] of rules(css("design/app.css"), /\.ab-(?:chn|rei|lbls|data)$/)) assert.doesNotMatch(b, /margin-(?:left|right)/, `${s}: a physical side in ${b}`);
  assert.match(raw("files/MidPath.tsx"), /dir="ltr"\s*style=\{WRAP\}/, "a path reads left to right on any page");
});

test("A: an integration's sentences and states each read their own way, on the edge their part puts them on (Wave 2 leftovers)", () => {
  // Every selector, those Telegram's live scenes never draw too: the "Use ... instead" card, a fault, a machine's refusal.
  assert.ok(
    css("design/integrations.css").includes(
      `:is(.um-int-lead, .um-int-say, .um-int-qr-lead, .um-int-qr-sub, .um-int-tg-sub, .um-int-tg-next, .um-int-row-s, .um-int-setup-guide-n, .um-int-instead-t, .um-int-instead-s, :is(.um-int-wait, .um-int-status, .um-int-foot-status, .um-int-qr-wait, .um-int-qr-loading, .um-int-stuck, .um-int-fault-b, .um-int-scopes > li, .um-int-why-t) > span, .um-int-steps > li > div > span:not([class]), :is(.um-int-acc-g, [data-acc-place]) .us-row-n, .um-int-sheet :is(.u-note > span, .u-field-h)):is([dir=rtl], [dir=rtl] *) { unicode-bidi: plaintext; text-align: -webkit-match-parent; text-align: match-parent; }`,
    ),
  );
});

test("A: Markdown's blocks take their words' own order, on the page's edge and never turned; figures and code keep theirs (#54803)", () => {
  const t = css("design/structured-content.css");
  const ROOT = '.pz-w[data-markdown="root"]';
  assert.ok(t.includes(`${ROOT} [data-markdown="code-block"] pre { text-align: start; }`), "a fenced block's lines from their own start, never an item's edge");
  assert.ok(t.includes(`${ROOT} :is(p, li, h1, h2, h3, h4, h5, h6):not(.md-todo)${RTL} {unicode-bidi:plaintext;text-align:right}`), "each block by its own first strong letter, on the page's edge, both in one rule");
  for (const [s, b] of rules(t, /data-markdown="root"/)) if (/(?<![\w-])direction\s*:/.test(b) && !/direction: inherit/.test(b)) assert.match(s, /code/, `${s}: a block of words turned`);
  // A block that holds a box or uneven room is never `plaintext` itself (WebKit swaps its sides): its words alone are, in
  // the isolate md/ownWay.ts puts round them, which does nothing left to right.
  for (const [s, b] of rules(t, /data-markdown="root"/)) if (/plaintext/.test(b)) assert.doesNotMatch(s.replaceAll(":not(.md-todo)", ""), /md-todo|\bt[dh]\b/, `${s}: a to-do or a cell written ${b}`);
  assert.ok(t.includes(`${ROOT} .md-own { direction: inherit; unicode-bidi: normal; font-variant-numeric: inherit; }`), "left to right the isolate does nothing");
  assert.ok(t.includes(`${ROOT} :not([data-fig]) > .md-own${RTL} { unicode-bidi: plaintext; }`), "right to left its words read their own way; a column of figures keeps the page's");
  assert.doesNotMatch(t, /float: inline-start/, "a to-do's box stays in its line");
  assert.match(raw("md/Words.tsx"), /const HOOKS = \{ table: tableHook, li: todoHook \};/);
  assert.match(raw("md/Words.tsx"), /const CELLS = \{ td: cellHook, th: cellHook \};/);
  assert.match(raw("md/Words.tsx"), /rtl \? \{ components: \{ \.\.\.options\.components, \.\.\.CELLS \} \}/, "a cell's isolate only while the page reads right to left");
  assert.equal(raw("md/Words.tsx").match(/components: (?:HOOKS|\{ img: imgHook, \.\.\.HOOKS \}),/g)?.length, 4, "every surface's words");
});

test("C: a sheet's head and a table's cells keep their uneven room by the words' direction (Wave 2 polish)", () => {
  for (const [f, sel, want] of [
    ["design/unified.css", /^\.u-sheet-h$/, ["padding-block: 12px 8px; padding-inline: 20px 12px;", "padding-block: 4px; padding-inline: 16px 4px;"]],
    ["design/assistant.css", /\.apd>\.u-sheet-h$/, ["padding-block:14px 12px;padding-inline:20px 12px;", "padding-block:4px 8px;padding-inline:16px 10px"]],
    ["design/pierre.css", /^\.pz-w :is\(\[data-markdown=th\],\[data-markdown=td\]\)$/, ["padding-block:6px;padding-inline:0 24px;"]],
    ["design/app.css", /^\.s10m \.ab-(?:bar|ih|chip|search input)$/, ["padding-block:0;padding-inline:8px 12px", "padding-block:0;padding-inline:32px 12px;", "padding-block:0;padding-inline:10px 6px;", "padding-block:8px 4px;padding-inline:12px 8px", "padding-block:0;padding-inline:14px 12px;"]],
    ["design/unified.css", /(?:^|\s)\.u-select$/, ["padding-block: 0; padding-inline: 12px 8px;", "padding-block: 0; padding-inline: 16px 10px;"]],
    ["wiki/wiki.css", /^\.wk \.wk-(?:barl|nav)$/, ["padding-block:8px;padding-inline:16px 8px", "padding-block:0 16px;padding-inline:16px 8px"]],
    ["wiki/wiki.css", /^\.wk\.wk-ph \.wk-bar$/, ["padding-block:4px;padding-inline:var(--u-gutter) 0"]],
    ["wiki/wiki.css", /^\.wk \.wk-md\.pz-w \.pz-tw :is\(\[data-markdown=th\],\[data-markdown=td\]\)$/, ["padding-block:8px;padding-inline:0 20px;"]],
  ]) {
    const found = rules(css(f), sel).filter(([, b]) => /padding/.test(b));
    assert.equal(found.length, want.length, `${f} ${sel}: ${found.map(([s]) => s).join(" | ")}`);
    want.forEach((w, i) => assert.ok(found[i][1].includes(w), `${f} ${found[i][0]}: ${found[i][1]}`));
    for (const [s, b] of found) assert.ok(!PHYSICAL.test(b) && !fourSides(b), `${f} ${s}: a physical side in ${b}`);
  }
  // The kit's head says it for every sheet: the picker's and a notice's say it no more.
  for (const f of ["design/in-app.css", "asks/notice-sheet.css"]) assert.deepEqual(rules(css(f), /\.u-sheet-h(?![\w-])/), [], `${f}: the kit's sheet head said again`);
  assert.ok(rules(css("design/app.css"), /^\.s10m \.ab-search \.ab-i$/)[0][1].includes("inset-inline-start:11px;"), "the board's search mark at the field's start");
  // The Assistant's bar: its name and tabs at its start, the model and Pre-approve at its end.
  const bar = rules(css("design/assistant.css"), /\.amh(?![\w-])/);
  assert.ok(bar.length >= 8);
  for (const [s, b] of bar) assert.doesNotMatch(b, PHYSICAL, `assistant.css ${s}: a physical side in ${b}`);
  // The chart's numbers are placed by x: its own direction is left to right, or a label's start is its right end.
  assert.match(rules(css("design/usage2.css"), /^\.uu-svg$/)[0][1], /^direction: ltr;/);
});

// ------------------------------------------------------------------------------------------------- the probe itself

test("the probe given up on says why, not what the stopped hub's CLI answers", async () => {
  const { settled } = await import("./rtl-bidi-probe.mjs");
  const app = { hub: resolve(here, "no-such-hub"), demoLog: () => "realistic: settled" };
  await assert.rejects(settled(app, "thr_x", { signal: AbortSignal.abort(new Error("the test was given up on")) }), /^Error: the test was given up on$/);
});

test("a changes card that never came is said first, however long its machine's answer", async () => {
  const { openChanges } = await import("./rtl-bidi-probe.mjs");
  const app = {
    run: async () => ({ asked: "x".repeat(1000) }),
    until: async (expression) => {
      throw new Error(`not in time: ${expression}`);
    },
  };
  // As runProbes says a failure: its first 240 characters.
  await assert.rejects(openChanges(app, "prj_x", "thr_x"), (e) => /^not in time: .*pz-d'\)\.length === 3; now \{"asked":"x+$/.test(e.message.slice(0, 240)));
});

// ------------------------------------------------------------------------------------------------- live

const HUB = resolve(here, "../../../target/release/pill-hub");
const skip = (!process.env.CHROME && "CHROME is not set") || (!existsSync(HUB) && "no pill-hub build") || (!existsSync(resolve(here, "../dist")) && "no build");

test("live: right to left every mark points the mirror of its left-to-right way, a row's chevron ink keeps the end edge, labels keep their order, code reads left to right", { skip, timeout: 600_000 }, async (t) => {
  const { runProbes } = await import("./rtl-bidi-probe.mjs");
  const failures = await runProbes({ signal: t.signal });
  assert.deepEqual(failures, [], failures.join("\n"));
});

// Telegram's sheet draws its way to the phone's setting and its way back only over a machine that can sign in: a real
// `pill-node` (integrations-telegram-live.mjs), so it is a test of its own, skipped where there is none.
const NODE = resolve(here, "../../../target/release/pill-node");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const noNode = skip || (![NODE, STAND_IN].every(existsSync) && "no release pill-node and stand-in node");

test("live: Telegram's sign-in sheet right to left: the steps' chevrons point on, the way back points back", { skip: noNode, timeout: 600_000 }, async (t) => {
  const { runProbes } = await import("./rtl-bidi-probe.mjs");
  const failures = await runProbes({ telegram: true, signal: t.signal });
  assert.deepEqual(failures, [], failures.join("\n"));
});
