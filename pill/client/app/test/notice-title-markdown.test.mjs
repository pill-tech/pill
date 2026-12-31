// A notice's title never shows its markdown (waves/active #38740, itm_01MAAJTCWARJQ0Q64MRP2PHK4V): Notice Focus's head
// (`NoticeView.tsx`), its dismissal toast and the brief and comment it starts (`noticeDismiss.ts` `noticeTitle`), and the
// name a notice is given where it must be named (`rowAnswer.ts` `noticeLead`, "Dismiss: …") read a notice's words as the
// Inbox's row and sheet do (`mobileInbox.ts`): `**Merged to main: …**` is the words alone, a title line with a link is
// drawn as its markdown so the link opens from the head, and the body is the text less that line, never the title twice.
// The pure rules run here; what only the page shows is held in its source and stylesheet, and drawn in the app by
// `notice-title-markdown-browser.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
/** The code alone: comments taken out, so a comment that names a thing is never read as doing it. */
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:\\])\/\/.*$/gm, "$1");
const J = JSON.stringify;

const M = await load("asks/mobileInbox");
const R = await load("asks/rowAnswer");

const MERGED = "**Merged to main: Wiki Page Horizontal Overflow & History Row Fix**";
const MERGED_WORDS = "Merged to main: Wiki Page Horizontal Overflow & History Row Fix";
const LINKED = "**PR ready:** [#4821](https://example.com/pr/4821) with `NoticeView`";
/** What no plain title, lead or toast may hold: a mark of markdown left standing. */
const RAW = /\*\*|__|~~|`|!\[|\]\(|^\s*(?:#|>|- )/;

test("the owner's notice: a bold first line is its title in words alone, the rest its body", () => {
  const text = `${MERGED}\n\nThe wiki page no longer scrolls sideways, and the history rows line up again.\n\n- Pinned: the release note`;
  const p = M.noticeSheetParts(text);
  assert.equal(p.title, MERGED_WORDS);
  assert.equal(p.titleMd, "", "no link: the head is plain words");
  assert.equal(p.body, "The wiki page no longer scrolls sideways, and the history rows line up again.\n\n- Pinned: the release note");
  assert.ok(!p.body.includes("Merged to main"), "the title is never said twice");
  // A notice of the bold line alone is all title.
  assert.deepEqual(M.noticeSheetParts(MERGED), { title: MERGED_WORDS, titleMd: "", body: "" });
});

test("every inline mark comes off a title: bold, italics, code, strikes, headings, quotes, bullets and pictures", () => {
  const cases = [
    ["**bold** title", "bold title"],
    ["***bold italic*** title", "bold italic title"],
    ["__under__ and _it_", "under and it"],
    ["_italic_ only", "italic only"],
    ["`code` first", "code first"],
    ["**`code`** in bold", "code in bold"],
    ["**a** **b** and **c _d_ e**", "a b and c d e"],
    ["~~strike~~ done", "strike done"],
    ["## Heading ##", "Heading"],
    ["> quoted words", "quoted words"],
    ["- bullet words", "bullet words"],
    ["![chart](c.png) attached", "chart attached"],
    [LINKED, "PR ready: #4821 with NoticeView"],
  ];
  for (const [md, words] of cases) {
    assert.equal(M.plainLine(md), words, md);
    assert.equal(M.noticeSheetParts(md).title, words, md);
    assert.doesNotMatch(M.noticeSheetParts(md).title, RAW, md);
  }
});

test("a leading rule never stands as the title, nor stays as a body of its own", () => {
  assert.deepEqual(M.noticeSheetParts("---\n> quote line"), { title: "quote line", titleMd: "", body: "" });
  assert.deepEqual(M.noticeSheetParts(`---\n${MERGED}`), { title: MERGED_WORDS, titleMd: "", body: "" });
  assert.deepEqual(M.noticeSheetParts("***\n\n## Title\n\n---\n\nBody"), { title: "Title", titleMd: "", body: "Body" });
  // A setext-looking underline under the title is no body either.
  assert.deepEqual(M.noticeSheetParts("Title\n---"), { title: "Title", titleMd: "", body: "" });
  // A rule further down is the body's own, kept.
  assert.deepEqual(M.noticeSheetParts("Title\n\nOne\n\n---\n\nTwo"), { title: "Title", titleMd: "", body: "One\n\n---\n\nTwo" });
  // A long run of marks is read once, never tried mark by mark (no quadratic wait).
  const t0 = Date.now();
  M.noticeSheetParts(`x\n${"- ".repeat(50_000)}y`);
  M.noticeSheetParts(`x\n${"---\n".repeat(20_000)}y`);
  assert.ok(Date.now() - t0 < 2_000, `${Date.now() - t0}ms`);
});

test("a title line with a link and code keeps its link for the head, its plain words for the title", () => {
  const p = M.noticeSheetParts(`${LINKED}\n\nReview 1 is next.`);
  assert.equal(p.title, "PR ready: #4821 with NoticeView");
  assert.equal(p.titleMd, "**PR ready:** [#4821](https://example.com/pr/4821) with NoticeView", "code ticks off, the link kept");
  assert.equal(p.body, "Review 1 is next.");
});

test("a notice's lead (\"Dismiss: …\") is plain words: no heading, strike, quote, picture or code marks", () => {
  const lead = (text) => R.noticeLead({ text });
  assert.equal(lead(MERGED), "Merged to main: Wiki Page Horizontal…");
  assert.equal(lead("## Deploy done ##\n\nAll green."), "Deploy done All green.");
  assert.equal(lead("~~old~~ new plan"), "old new plan");
  assert.equal(lead("> quoted words here"), "quoted words here");
  assert.equal(lead("![chart](c.png) attached"), "chart attached");
  assert.equal(lead(LINKED), "PR ready: #4821 with NoticeView");
  assert.equal(lead("```sh\nnpm test\n```\nBuild green"), "Build green npm test");
  assert.equal(lead("---\n**Backups** finished"), "Backups finished");
  for (const t of [MERGED, "## x ##", "~~a~~", "> q", "![a](b)", LINKED, "***bold italic***", "__u__ `c`"]) assert.doesNotMatch(lead(t), RAW, J(t));
  // As before: a notice's first six words, and the words alone.
  assert.equal(lead("**Changelog** for 4.2 is [published](https://x.y) now, with notes"), "Changelog for 4.2 is published now,…");
  assert.equal(lead("Done."), "Done.");
});

test("a notice with no words is \"Notice\" where it must be named, never an empty head or \"Dismiss: \" (M1)", () => {
  const lead = (text) => R.noticeLead({ text });
  for (const t of ["", "   ", "---", "![](x.png)", "---\n\n***", "```\n```"]) assert.equal(lead(t), "Notice", J(t));
  // Its sheet and its toast call it the same (`NoticeDetailSheet`, `noticeDismiss`), so the three never disagree.
  for (const t of ["---", "![](x.png)"]) assert.equal(M.noticeSheetParts(t).title, "", J(t));
});

test("a lead of words with no spaces between them is cut at a character, never left whole (M5)", () => {
  const lead = (text) => R.noticeLead({ text });
  const cjk = "合并到主分支：维基页面横向溢出与历史行修复已经完成并且通过了所有的检查和测试，可以发布到红药丸频道了".repeat(3);
  const l = lead(cjk);
  assert.ok(Array.from(l).length <= 64, `${Array.from(l).length}: ${l}`);
  assert.ok(l.endsWith("…") && cjk.startsWith(l.slice(0, -1)), l);
  // Cut between characters, never inside one (a surrogate pair stays whole).
  const emoji = lead("🚀".repeat(100));
  assert.equal(emoji, `${"🚀".repeat(63)}…`);
  assert.ok(!/[\uD800-\uDBFF](?![\uDC00-\uDFFF])/.test(emoji), "no lone surrogate");
  // A long URL is one word too.
  assert.ok(Array.from(lead(`https://example.com/${"a".repeat(500)}`)).length <= 64);
  // Six ordinary words stay as they were.
  assert.equal(lead("**Changelog** for 4.2 is [published](https://x.y) now, with notes"), "Changelog for 4.2 is published now,…");
});

test("a setext underline (`===`, `---`) under the title is no body nor preview of its own (M5)", () => {
  assert.deepEqual(M.noticeSheetParts("Title\n====="), { title: "Title", titleMd: "", body: "" });
  assert.deepEqual(M.noticeSheetParts("Title\n===\n\nBody"), { title: "Title", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("**Merged** to main\n  ===  \nBody"), { title: "Merged to main", titleMd: "", body: "Body" });
  // Under a title read after a picture with no words, the underline goes with the title, never left under the picture.
  assert.deepEqual(M.noticeSheetParts("![](x.png)\nTitle\n---\nBody"), { title: "Title", titleMd: "", body: "![](x.png)\nBody" });
  assert.deepEqual(M.noticePreviewParts("Title\n=====\n\nBody words"), { title: "Title", preview: "Body words" });
  assert.equal(R.noticeLead({ text: "Deploy\n===\nAll green" }), "Deploy All green");
  // A run of `=` after a blank line, or under a heading, a quote or a list item, is words as written.
  assert.deepEqual(M.noticePreviewParts("Title\n\n==="), { title: "Title", preview: "===" });
  assert.deepEqual(M.noticePreviewParts("# Title\n==="), { title: "Title", preview: "===" });
  assert.deepEqual(M.noticeSheetParts("# Title\n==="), { title: "Title", titleMd: "", body: "===" });
  assert.deepEqual(M.noticePreviewParts("- item\n==="), { title: "item", preview: "===" });
  // In code it is code.
  assert.deepEqual(M.noticePreviewParts("Title\n\n```\nx\n===\n```"), { title: "Title", preview: "x ===" });
});

test("a setext underline in a quote or a list item is the heading's, never the preview's nor the body's (#38740 m3)", () => {
  // In a quote: the underline stands in the same quote as its heading.
  assert.deepEqual(M.noticePreviewParts("> Title\n> ===\nBody"), { title: "Title", preview: "Body" });
  assert.deepEqual(M.noticeSheetParts("> Title\n> ===\nBody"), { title: "Title", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("> Title\n> ---\nBody"), { title: "Title", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("> Title\n> ===\n> more"), { title: "Title", titleMd: "", body: "> more" });
  // In a list item: the underline stands where the item's words do.
  assert.deepEqual(M.noticePreviewParts("- Title\n  ===\nBody"), { title: "Title", preview: "Body" });
  assert.deepEqual(M.noticeSheetParts("- Title\n  ===\nBody"), { title: "Title", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("1. Title\n   ---\nBody"), { title: "Title", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("> - Title\n>   ===\nBody"), { title: "Title", titleMd: "", body: "Body" });
  // Further down, the preview never says an underline either (the body is the notice's own markdown, kept).
  assert.deepEqual(M.noticePreviewParts("Title\n\n> Sub\n> ===\nBody"), { title: "Title", preview: "Sub Body" });
  assert.deepEqual(M.noticePreviewParts("Title\n\n- Sub\n  ===\nBody"), { title: "Title", preview: "Sub Body" });
  // A lazy line never underlines (CommonMark: it is the paragraph's words): `===` out of the quote or the item stays.
  assert.deepEqual(M.noticePreviewParts("> Title\n===\nBody"), { title: "Title", preview: "=== Body" });
  assert.deepEqual(M.noticePreviewParts("- item\n==="), { title: "item", preview: "===" });
});

test("a setext heading over several lines is one title, no line of it a heading in the body (#38740 m3)", () => {
  assert.deepEqual(M.noticePreviewParts("Title\ncontinued\n===\nBody"), { title: "Title continued", preview: "Body" });
  assert.deepEqual(M.noticeSheetParts("Title\ncontinued\n===\nBody"), { title: "Title continued", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("Title\ncontinued\n---\n\nBody"), { title: "Title continued", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("> Title\n> continued\n> ===\n> more"), { title: "Title continued", titleMd: "", body: "> more" });
  // Emphasis across its lines reads as one; a link in it opens from the head.
  assert.deepEqual(M.noticeSheetParts("**Bold\nstill bold**\n===\nBody"), { title: "Bold still bold", titleMd: "", body: "Body" });
  assert.deepEqual(M.noticeSheetParts("[PR](https://x.y) is\nready now\n===\nBody"), { title: "PR is ready now", titleMd: "[PR](https://x.y) is ready now", body: "Body" });
  assert.equal(R.noticeLead({ text: "Title\ncontinued\n===\nBody" }), "Title continued Body");
  // A paragraph with no underline is no heading: its first line is the title, as before.
  assert.deepEqual(M.noticeSheetParts("Title\nmore words"), { title: "Title", titleMd: "", body: "more words" });
  assert.deepEqual(M.noticeSheetParts("Title\nmore words\n\n==="), { title: "Title", titleMd: "", body: "more words\n\n===" });
  // The heading opens on the title's own line: a picture with no words above it stays the body's.
  assert.deepEqual(M.noticeSheetParts("![](x.png)\nTitle\ncontinued\n---\nBody"), { title: "Title continued", titleMd: "", body: "![](x.png)\nBody" });
});

test("a picture on a heading's later line opens the body as written, never lost nor drawn in a heading (#38740 P2-1)", () => {
  // No alt text: the usual delivered screenshot. Drawn in the body; no underline left to make it a heading.
  assert.deepEqual(M.noticeSheetParts("Release 4.2 is out\n![](https://x.y/hero.png)\n===\nDetails"), { title: "Release 4.2 is out", titleMd: "", body: "![](https://x.y/hero.png)\n\nDetails" });
  assert.deepEqual(M.noticePreviewParts("Release 4.2 is out\n![](https://x.y/hero.png)\n===\nDetails"), { title: "Release 4.2 is out", preview: "Details" });
  // Alt text: the picture in the body, its alt the preview's, never folded into the title.
  assert.deepEqual(M.noticeSheetParts("Release 4.2 is out\n![hero](https://x.y/hero.png)\n===\nDetails"), { title: "Release 4.2 is out", titleMd: "", body: "![hero](https://x.y/hero.png)\n\nDetails" });
  assert.deepEqual(M.noticePreviewParts("Release 4.2 is out\n![hero](https://x.y/hero.png)\n===\nDetails"), { title: "Release 4.2 is out", preview: "hero Details" });
  // Amid words, inside a link, under a linked title, in a quote.
  assert.deepEqual(M.noticeSheetParts("Release 4.2\nis ![hero](https://x.y/h.png) out\n===\nDetails"), { title: "Release 4.2 is out", titleMd: "", body: "![hero](https://x.y/h.png)\n\nDetails" });
  assert.deepEqual(M.noticeSheetParts("Release\n[![](https://x.y/h.png)](https://x.y)\n===\nBody"), { title: "Release", titleMd: "", body: "[![](https://x.y/h.png)](https://x.y)\n\nBody" });
  assert.deepEqual(M.noticeSheetParts("[PR](https://x.y) is\n![](https://x.y/h.png)\n===\nBody"), { title: "PR is", titleMd: "[PR](https://x.y) is", body: "![](https://x.y/h.png)\n\nBody" });
  assert.deepEqual(M.noticeSheetParts("> Release\n> ![](https://x.y/h.png)\n> ===\n> more"), { title: "Release", titleMd: "", body: "![](https://x.y/h.png)\n\n> more" });
  // A heading of pictures and words alone, nothing under it: the pictures are the whole body.
  assert.deepEqual(M.noticeSheetParts("Shipped\n![a](https://x.y/a.png) ![b](https://x.y/b.png)\n---"), { title: "Shipped", titleMd: "", body: "![a](https://x.y/a.png)\n\n![b](https://x.y/b.png)" });
  for (const t of ["Release 4.2 is out\n![](https://x.y/hero.png)\n===\nDetails", "Release 4.2 is out\n![hero](https://x.y/hero.png)\n===\nDetails"]) {
    assert.doesNotMatch(M.noticeSheetParts(t).body, /^\s*(?:={2,}|-{3,})\s*$/m, "no underline left in the body");
  }
  // Many unclosed picture openers in a heading's lines are read once each, bounded (`LINE_MAX`).
  const t0 = performance.now();
  M.noticeSheetParts(`T\n${"![a](".repeat(700)}\n===\nBody`);
  assert.ok(performance.now() - t0 < 1_000, `${(performance.now() - t0).toFixed(1)}ms`);
});

test("reading setext headings stays linear on crafted notices (#38740 m3)", () => {
  const crafted = (n) => [
    `${"> ".repeat(n)}x\n${"> ".repeat(n)}===`,
    `${"- ".repeat(n)}x\n${" ".repeat(2 * n)}===`,
    `${"1. ".repeat(n)}x\n${"   ".repeat(n)}---`,
    `${"x\n".repeat(n)}===`,
    `${"> x\n".repeat(n)}> ===`,
    `T\n${"=".repeat(n)}x`,
    `T\n${" ".repeat(n)}=\n${"- ".repeat(n)}`,
  ];
  const time = (n) => {
    const t0 = performance.now();
    for (const t of crafted(n)) {
      M.noticePreviewParts(t);
      M.noticeSheetParts(t);
      R.noticeLead({ text: t });
    }
    return performance.now() - t0;
  };
  time(5_000);
  const small = time(20_000);
  const big = time(80_000);
  // Four times the input: linear is some four times the wait, quadratic sixteen. Bounded too, for a quiet machine.
  assert.ok(big < Math.max(small * 10, 50), `linear: ${small.toFixed(1)}ms at 20k, ${big.toFixed(1)}ms at 80k`);
  assert.ok(big < 3_000, `${big.toFixed(1)}ms`);
});

test("a lead is cut at 64 graphemes, never inside a flag, a family, a skin tone, a mark or a conjunct (#38740 m2)", () => {
  const lead = (text) => R.noticeLead({ text });
  const seg = new Intl.Segmenter(undefined, { granularity: "grapheme" });
  const g = (t) => Array.from(seg.segment(t), (s) => s.segment);
  for (const [name, one] of [
    ["flag", "\u{1F1FA}\u{1F1F8}"],
    ["family (ZWJ)", "\u{1F468}\u200D\u{1F469}\u200D\u{1F467}\u200D\u{1F466}"],
    ["skin tone", "\u{1F44D}\u{1F3FD}"],
    ["combining mark", "e\u0301"],
  ]) {
    const out = lead(one.repeat(80));
    assert.equal(out, `${one.repeat(63)}…`, `${name}: 63 whole graphemes and the ellipsis`);
    assert.equal(g(out).length, 64, name);
  }
  // 30 conjuncts are 30 graphemes (fewer than 64): never cut, though 120 code points.
  assert.equal(lead("\u0915\u094D\u0937\u093F".repeat(30)), "\u0915\u094D\u0937\u093F".repeat(30));
  // A short lead is never segmented, nor changed; a long ASCII one is cut as before.
  assert.equal(lead("Deploy green"), "Deploy green");
  assert.equal(lead("a".repeat(100)), `${"a".repeat(63)}…`);
});

test("with no Intl.Segmenter, a lead is cut at code points, never inside a surrogate pair (#38740 m2)", async () => {
  const had = Object.getOwnPropertyDescriptor(Intl, "Segmenter");
  delete Intl.Segmenter;
  let Rb;
  try {
    Rb = await load("asks/rowAnswer");
  } finally {
    Object.defineProperty(Intl, "Segmenter", had);
  }
  assert.equal(Rb.noticeLead({ text: "\u{1F600}".repeat(80) }), `${"\u{1F600}".repeat(63)}…`);
  assert.equal(Rb.noticeLead({ text: "a".repeat(100) }), `${"a".repeat(63)}…`);
  assert.equal(Rb.noticeLead({ text: "---" }), "Notice");
});

test("the lead's cut is by grapheme, Intl.Segmenter first (source)", () => {
  const row = code(read("asks/rowAnswer.ts"));
  assert.match(row, /typeof Intl\.Segmenter === "function"/);
  assert.match(row, /new Intl\.Segmenter\(undefined, \{ granularity: "grapheme" \}\)/);
  assert.match(row, /: \(text: string\) => Array\.from\(text\);/, "Array.from where it is missing");
  assert.doesNotMatch(row, /const chars = Array\.from\(lead\)/);
});

test("Notice Focus, its toast, its brief and its comment read the notice as its sheet does (source)", () => {
  const dismiss = code(read("asks/noticeDismiss.ts"));
  // One title for the toast, the brief and the comment: the sheet's, in plain words.
  assert.match(dismiss, /import \{ noticeSheetParts \} from "\.\/mobileInbox";/);
  assert.match(dismiss, /export function noticeTitle\(text: string\): string \{\s*return noticeSheetParts\(text\)\.title;\s*\}/);
  assert.match(dismiss, /title: noticeTitle\(str\(n\.text\)\) \|\| "Notice",/, "the toast's title is noticeTitle's");
  // `mobileInbox` names no page: the Inbox's chunk boundary (App.tsx `later`) holds. It imports the reader of plain
  // words, which imports nothing itself, and what parts two facts in the language the app speaks (`i18n/join.ts`: no words).
  assert.deepEqual(code(read("asks/mobileInbox.ts")).match(/^import .*$/gm), ['import { BLOCK_TAGS as WORD_BLOCK_TAGS, plainMarkdownLine } from "../kit/plainMarkdown";', 'import { joinFacts } from "../i18n/join";']);
  assert.doesNotMatch(code(read("kit/plainMarkdown.ts")), /^import /m);

  const view = code(read("asks/NoticeView.tsx"));
  assert.match(view, /import \{ noticeSheetParts \} from "\.\/mobileInbox";/);
  assert.match(view, /export function noticeBody\(text: string\): string \{\s*return noticeSheetParts\(text\)\.body;\s*\}/);
  assert.match(view, /const parts = createMemo\(\(\) => noticeSheetParts\(str\(notice\(\)\?\.text\)\)\);/);
  assert.match(view, /const heading = \(\) => parts\(\)\.title \|\| \(notice\(\) \? noticeLead\(notice\(\)!\) : "Notice"\);/);
  const h1 = view.slice(view.indexOf("<h1"), view.indexOf("</h1>"));
  assert.match(h1, /<Show when=\{parts\(\)\.titleMd\} fallback=\{<bdi>\{heading\(\)\}<\/bdi>\}>\s*\{\(md\) => <Words text=\{md\(\)\} plain=\{parts\(\)\.title\} id=\{`akn-\$\{props\.id\}-t`\} class="akn-tw" \/>\}\s*<\/Show>/);
  assert.doesNotMatch(h1, /noticeTitle\(/, "the head never reads the raw first line");
  // M4: until the renderer is here, a linked head stands as its plain words, never its raw markdown (the sheet's too).
  const sheet = code(read("asks/NoticeDetailSheet.tsx"));
  assert.match(sheet, /<Show when=\{parts\(\)\.titleMd\} fallback=\{<bdi>\{parts\(\)\.title \|\| "Notice"\}<\/bdi>\}>\s*\{\(md\) => <Words text=\{md\(\)\} plain=\{parts\(\)\.title\} /);
  const words = code(read("md/Words.tsx"));
  assert.match(words, /plain\?: string;/);
  // Drawn with the element itself, then again on each paint until the renderer is here.
  assert.match(words, /const first = told\.plain \?\? told\.text;/, "the first plain words stand as `plain`");
  assert.match(words, />\s*\{first\}\s*<\/div>/, "and are the element's own");
  assert.deepEqual(words.match(/textContent = (?:told|props|first)\b[^;]*;/g), ["textContent = told.plain ?? told.text;"], "a plain paint stands as `plain`");
  assert.match(view, /<Show when=\{parts\(\)\.body\}>\s*\{\(body\) => \(\s*<div class="akn-words">\s*<Words text=\{body\(\)\} id=\{`akn-\$\{props\.id\}-w`\} class="akm" hubImages project=\{str\(n\(\)\.project\) \|\| undefined\}(?:\s[^>]*)?\/>/);
  // The brief a new thread opens with and the comment's title: the plain title.
  // (Read once as `title()` since a notice delivers several files: each file's brief names the same plain title.)
  assert.match(view, /const title = \(\) => noticeTitle\(str\(notice\(\)\?\.text\)\) \|\| null;/);
  assert.match(view, /notice: \{ id: props\.id, title: (?:noticeTitle\(str\(notice\(\)\?\.text\)\) \|\| null|title\(\)) \}/);
  assert.doesNotMatch(view, /notice: \{ id: props\.id, title: (?!noticeTitle\(str\(notice\(\)\?\.text\)\) \|\| null \}|title\(\) \})/);
  assert.match(view, /title=\{(?:noticeTitle\(str\(notice\(\)\?\.text\)\)|title\(\)) \|\| \(notice\(\) \? noticeLead\(notice\(\)!\) : ""\)\}/);

  const row = code(read("asks/rowAnswer.ts"));
  assert.match(row, /import \{ noticePreviewParts \} from "\.\/mobileInbox";/);
  assert.match(row, /const \{ title, preview \} = noticePreviewParts\(text\);/);
});

test("a head drawn from its markdown keeps the head's own type and its one line, cut with an ellipsis (stylesheet)", () => {
  const css = code(read("asks/ask-view.css"));
  assert.match(css, /\.akv-t \.akn-tw,\.akv-t \.akn-tw :is\(p,h1,h2,h3\)\{display:inline;margin:0;font:inherit;color:inherit;text-wrap:inherit\}/, "a title drawn as markdown is the title's own line, in its type");
  // An ask's title and a notice's, by one rule: a block (a flex box draws no ellipsis), one line, whole once pressed.
  assert.match(css, /\.bd \.akv \.akv-t\{display:block\}/);
  assert.match(css, /\.bd \.akv \.akv-t:not\(\[data-whole\]\)\{overflow:hidden;text-overflow:ellipsis;white-space:nowrap\}/);
  assert.match(css, /\.bd \.akv \.akv-t\[data-whole\]\{white-space:normal;/);
  assert.match(css, /\.akn-ways\{display:inline-flex;flex:none;align-items:center\}/);
});
