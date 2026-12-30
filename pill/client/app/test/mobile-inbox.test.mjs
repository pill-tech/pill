// The Inbox on a phone (MobileInbox.tsx; 16 Dec 2026): two tabs, Asks and
// Notices, each with its exact count (Asks is the Dock's), the tab a look lands on and keeps, a notice's markdown as a
// plain title and preview (never louder than an ask's title), and the short time. The pure rules run here
// (`asks/mobileInbox`); what only the page shows is checked in its source and its stylesheet.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inTime } from "./in-time.mjs";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

const M = await load("asks/mobileInbox");
const J = JSON.stringify;

test("a notice's markdown is a plain title and a plain preview", () => {
  assert.deepEqual(M.noticePreviewParts("# Release notes are out\n\nThe **4.2** notes are [published](https://x.y) with `pill update`."), {
    title: "Release notes are out",
    preview: "The 4.2 notes are published with pill update.",
  });
  // Bold, italics, strikes, links (reference ones too), images and autolinks keep their words only.
  assert.equal(M.plainLine("## **Deploy** _done_ ~~late~~ [here][1] ![chart](c.png) <https://a.b>"), "Deploy done late here chart https://a.b");
  // List bullets, numbers, task boxes and quotes lose their marks.
  assert.equal(M.plainLine("- [x] Shipped it"), "Shipped it");
  assert.equal(M.plainLine("2. Second step"), "Second step");
  assert.equal(M.plainLine("> quoted words"), "quoted words");
  // Snake case and arithmetic are words, not emphasis.
  assert.equal(M.plainLine("set max_retry_count to 2 * 3 * 4"), "set max_retry_count to 2 * 3 * 4");
  // A heading's closing hashes and HTML tags go too.
  assert.equal(M.plainLine("### Done ###"), "Done");
  assert.equal(M.plainLine("Press <kbd>Enter</kbd><br>"), "Press Enter");
});

test("a notice's title is read as its toast and its push are: a target with parentheses, code and block tags (#41203 R1)", () => {
  const draft = "see [the draft](https://x.y/notes_(draft))";
  assert.equal(M.plainLine(draft), "see the draft");
  assert.deepEqual(M.noticePreviewParts(`## Notes **ready** — ${draft}\n\n![shot](a_(1).png) and ${draft}`), { title: "Notes ready — see the draft", preview: "shot and see the draft" });
  assert.deepEqual(M.noticeSheetParts(`${draft}\n\nMore.`), { title: "see the draft", titleMd: draft, body: "More." });
  // A picture's target too, in the head's own markdown and in a heading's later lines.
  assert.deepEqual(M.noticeSheetParts("![logo](l_(1).png) Ready: [#7](u_(v))"), { title: "logo Ready: #7", titleMd: "logo Ready: [#7](u_(v))", body: "" });
  assert.deepEqual(M.noticeSheetParts("Release\n![hero](h_(1).png)\n===\nBody"), { title: "Release", titleMd: "", body: "![hero](h_(1).png)\n\nBody" });
  // Code's words stay as written, a block's tag never joins two words, and a tag no message carries is words.
  assert.equal(M.plainLine("Glob `src/*.rs` and `tests/*.rs`"), "Glob src/*.rs and tests/*.rs");
  assert.equal(M.plainLine("<li>one</li><li>two</li>"), "one two");
  assert.equal(M.plainLine("Vec<String> or <name>"), "Vec<String> or <name>");
  // The head says a kept tag as the row does: escaped, never drawn as HTML.
  assert.deepEqual(M.noticeSheetParts("<section> Release [#1](u)"), { title: "<section> Release #1", titleMd: "\\<section> Release [#1](u)", body: "" });
  // Hashes that end a line which is no heading are words, in the row, the head and the body.
  assert.deepEqual(M.noticeSheetParts("Ported to C ##"), { title: "Ported to C ##", titleMd: "", body: "" });
  assert.equal(M.noticeSheetParts("Ported [it](u) to C ##").titleMd, "Ported [it](u) to C ##");
  // A long heading with closing hashes still splits at its cut, the hashes gone from both halves.
  const long = `Wrote the quarterly migration summary for every region and shard to [migration-summary.md](docs/s_(1).md) with the failures listed by machine overnight`;
  const s = M.noticeSheetParts(`## ${long} ##`);
  assert.equal(`${s.titleMd.slice(0, -1)} ${s.body.slice(1)}`, long, J(s));
});

test("a notice's sheet says its title once: a long first line goes on in the body, never twice", () => {
  // A heading line: the title, and the body without it.
  assert.deepEqual(M.noticeSheetParts("## Nightly build is green\n\nAll **412** tests passed."), { title: "Nightly build is green", titleMd: "", body: "All **412** tests passed." });
  // A first line past 120 characters: cut at a word with "…", and the rest of it opens the body; the line is never said
  // whole in the body as well.
  const long = `The migration of every nightly export to the new cold-storage bucket in the second region finished overnight without a single failure across all shards`;
  const s = M.noticeSheetParts(`${long}\n\nNothing else to do.`);
  assert.ok(s.title.length <= M.TITLE_MAX && s.title.endsWith("…"), s.title);
  assert.ok(!s.body.includes(long), "the long line is not in the body whole");
  assert.ok(s.body.startsWith("…") && s.body.endsWith("Nothing else to do."), s.body);
  assert.equal(`${s.title.slice(0, -1)} ${s.body.slice(1).split("\n")[0]}`.replace(/\s+/g, " "), long, "no word lost between the head and the body");
  // A leading rule or fence never stands as the title, nor stays over the body.
  assert.deepEqual(M.noticeSheetParts("---\n**Backups** finished\nAll 3 machines."), { title: "Backups finished", titleMd: "", body: "All 3 machines." });
  const fenced = M.noticeSheetParts("```sh\nnpm test\n```\nBuild green");
  assert.equal(fenced.title, "Build green", "the title comes from outside the code");
  assert.equal(fenced.body, "```sh\nnpm test\n```", "the code stays whole in the body");
  assert.equal(M.noticePreviewParts("```sh\nnpm test\n```\nBuild green").title, "Build green", "the row's title agrees");
  // Only code: its first line names it, and the body keeps the block whole.
  assert.deepEqual(M.noticeSheetParts("```\nexit 1\n```"), { title: "exit 1", titleMd: "", body: "```\nexit 1\n```" });
  assert.deepEqual(M.noticeSheetParts("Done."), { title: "Done.", titleMd: "", body: "" });
});

test("a title line with a link keeps it: the sheet's head is its markdown, or the body opens with it", () => {
  assert.equal(M.hasLink("PR ready: [#4821](https://x.y/pr/4821)"), true);
  assert.equal(M.hasLink("See <https://x.y>"), true);
  assert.equal(M.hasLink("Logs at https://x.y/run/9"), true);
  // A bare picture is not a link (its alt text is its words); one inside a link is.
  assert.equal(M.hasLink("![chart](c.png) attached"), false);
  assert.equal(M.hasLink("[![chart](c.png)](https://x.y/c)"), true);
  assert.deepEqual(M.noticeSheetParts("![chart](c.png) attached\n\nMore."), { title: "chart attached", titleMd: "", body: "More." });
  assert.equal(M.hasLink("**Backups** finished [today]"), false);
  // Short: the head is the line's markdown (its link opens there), plain words its title, the body without it.
  assert.deepEqual(M.noticeSheetParts("## PR ready: [#4821](https://x.y/pr/4821)\n\nReview it before noon."), { title: "PR ready: #4821", titleMd: "PR ready: [#4821](https://x.y/pr/4821)", body: "Review it before noon." });
  assert.deepEqual(M.noticeSheetParts("Wrote [report.md](docs/report.md)"), { title: "Wrote report.md", titleMd: "Wrote [report.md](docs/report.md)", body: "" });
  // The head is inline markdown only: a list bullet, task box, quote or code tick never draws a block in it.
  assert.deepEqual(M.noticeSheetParts("- Fixed [#12](https://x.y/12)\n\nMore."), { title: "Fixed #12", titleMd: "Fixed [#12](https://x.y/12)", body: "More." });
  assert.deepEqual(M.noticeSheetParts("1. [x] Shipped [it](u)"), { title: "Shipped it", titleMd: "Shipped [it](u)", body: "" });
  assert.deepEqual(M.noticeSheetParts("> See [doc](d.md) now"), { title: "See doc now", titleMd: "See [doc](d.md) now", body: "" });
  assert.deepEqual(M.noticeSheetParts("Built `pill_node` on [main](u)"), { title: "Built pill_node on main", titleMd: "Built pill\\_node on [main](u)", body: "" });
  assert.deepEqual(M.noticeSheetParts("## ![logo](l.png) Ready: [#7](u)"), { title: "logo Ready: #7", titleMd: "logo Ready: [#7](u)", body: "" });
  // Code at the head's start never opens a list: every punctuation mark in it is escaped.
  assert.deepEqual(M.noticeSheetParts("`1. step` done in [#5](u)"), { title: "1. step done in #5", titleMd: "1\\. step done in [#5](u)", body: "" });
  assert.deepEqual(M.noticeSheetParts("`- x` and [y](u)"), { title: "- x and y", titleMd: "\\- x and [y](u)", body: "" });
  assert.deepEqual(M.noticeSheetParts("`a+b (c)` in [z](u)"), { title: "a+b (c) in z", titleMd: "a\\+b \\(c\\) in [z](u)", body: "" });
});

test("a long title line with a link is said once: split at the cut, or whole in the body when the cut is in a link", () => {
  // Cut after the link: the head is the markdown before the cut (its link opens there), the body goes on from it.
  const after = `Wrote the quarterly migration summary for every region and shard to [migration-summary.md](docs/migration-summary.md) with the failures listed by machine overnight`;
  const a = M.noticeSheetParts(`${after}\n\nNothing else.`);
  assert.ok(a.title.endsWith("…") && !a.title.includes("machine overnight"), J(a));
  assert.equal(a.titleMd, `${after.slice(0, after.indexOf(" machine"))}…`, J(a));
  assert.equal(a.body, "…machine overnight\n\nNothing else.", J(a));
  // Cut before the link: the head is plain words, the body goes on from the cut with the link.
  const before = `The quarterly migration summary for every region and shard is written and checked, with the failures listed by machine in [summary.md](docs/s.md)`;
  const b = M.noticeSheetParts(before);
  assert.ok(b.title.endsWith("…") && b.titleMd === "", J(b));
  assert.ok(b.body.startsWith("…") && b.body.endsWith("[summary.md](docs/s.md)") && !b.body.includes("quarterly"), J(b));
  // Cut inside the link's words: the head is plain words and the whole line, links and all, opens the body.
  const inside = `Wrote the quarterly migration summary for every region and shard to [the migration summary with the failures listed by machine overnight](docs/m.md)`;
  const c = M.noticeSheetParts(`${inside}\n\nNothing else.`);
  assert.ok(c.title.endsWith("…") && c.titleMd === "", J(c));
  assert.equal(c.body, `${inside}\n\nNothing else.`, J(c));
  // A link just before the cut still splits there: its "…" sits outside the link.
  const linked = "Wrote the quarterly migration summary for every region and shard, checked twice, to [the migration summary page](docs/m.md) supercalifragilisticexpialidocious and more words";
  const l = M.noticeSheetParts(linked);
  assert.equal(l.titleMd, "Wrote the quarterly migration summary for every region and shard, checked twice, to [the migration summary page](docs/m.md)…", J(l));
  assert.equal(l.body, "…supercalifragilisticexpialidocious and more words", J(l));
  // A bare URL just before the cut is never split after: GFM would autolink the "…" into it, so the body opens with
  // the whole line and the URL opens from there.
  const bareUrl = `Notes at https://releases.example.com/notes/${"a".repeat(65)} supercalifragilisticexpialidocious and the checksums beside them`;
  const u = M.noticeSheetParts(`${bareUrl}\n\nMore.`);
  assert.ok(u.title.endsWith("…") && u.titleMd === "", J(u));
  assert.equal(u.body, `${bareUrl}\n\nMore.`, J(u));
  // The body keeps the line as written: code stays code and a picture stays a picture, split or whole.
  const rich = M.noticeSheetParts(`${after} in \`fail.log\` ![chart](c.png)`);
  assert.equal(rich.body, "…machine overnight in `fail.log` ![chart](c.png)", J(rich));
  const richWhole = `## \`migrate\` ${inside} ##`;
  const w = M.noticeSheetParts(richWhole);
  assert.ok(w.titleMd === "", J(w));
  assert.equal(w.body, `\`migrate\` ${inside}`, J(w));
  // Every word is said once in the sheet: the head's words and the body's (less the "…") are the line's.
  for (const s of [a, b]) {
    const plain = M.plainLine(s.body.split("\n\n")[0].slice(1));
    assert.equal(`${s.title.slice(0, -1)} ${plain}`.replace(/\s+/g, " "), M.plainLine(s === a ? after : before), J(s));
  }
});

test("a bare URL in any case is a link, and never takes the cut's \"…\" into it (Minor A)", () => {
  for (const url of ["HTTPS://releases.example.com", "Https://releases.example.com", "WWW.releases.example.com", "www.releases.example.com"]) {
    assert.equal(M.hasLink(`Logs at ${url}/run/9`), true, url);
    const line = `Notes at ${url}/notes/${"a".repeat(60)} supercalifragilisticexpialidocious and the checksums beside them`;
    const s = M.noticeSheetParts(`${line}\n\nMore.`);
    assert.ok(s.title.endsWith("…") && s.titleMd === "", `${url}: no head split after a bare URL: ${J(s)}`);
    assert.equal(s.body, `${line}\n\nMore.`, `${url}: the body opens with the whole line: ${J(s)}`);
  }
  // An autolink in brackets ends where it says, in any case.
  assert.equal(M.hasLink("See <HTTPS://x.y>"), true);
  assert.equal(M.plainLine("See <HTTPS://x.y>"), "See HTTPS://x.y");
  // "www." with nothing after it, or inside a word, is no link.
  assert.equal(M.hasLink("the www. prefix"), false);
  assert.equal(M.hasLink("see foo.www.bar"), false);
});

test("a line's marks go however they nest, list numbers of 1 to 9 digits as CommonMark has them (Minor B)", () => {
  const cases = [
    ["- Fixed", "Fixed"],
    ["> - item", "item"],
    ["> ## Release", "Release"],
    ["- ## Listed heading", "Listed heading"],
    ["2026. Year in review", "Year in review"],
    ["> > 1) - [x] Deep", "Deep"],
    ["123456789. Nine digits", "Nine digits"],
  ];
  for (const [line, words] of cases) {
    assert.equal(M.plainLine(line), words, line);
    // The head draws the same words, and its link: never a list, quote, task box or heading.
    const s = M.noticeSheetParts(`${line} [#1](u)`);
    assert.deepEqual(s, { title: `${words} #1`, titleMd: `${words} [#1](u)`, body: "" }, line);
  }
  // Ten digits is no list in CommonMark: the words stay as written.
  assert.equal(M.plainLine("1234567890. Ten digits"), "1234567890. Ten digits");
  // Numbers and marks inside a line are words.
  assert.equal(M.plainLine("Shipped 2026. Next"), "Shipped 2026. Next");
  assert.equal(M.plainLine("3.14 is pi"), "3.14 is pi");
});

test("a heading's words keep their numbers and marks: a year, a step, a bullet stay; the head escapes them, never a block (#28340)", () => {
  // [line, the row's and head's words, the head's markdown before its link]
  const cases = [
    ["## 2026. Year in review", "2026. Year in review", "2026\\. Year in review"],
    ["# 1. Overview", "1. Overview", "1\\. Overview"],
    ["### 3) Third", "3) Third", "3\\) Third"],
    ["## - Fixed", "- Fixed", "\\- Fixed"],
    ["## + Added", "+ Added", "\\+ Added"],
    ["## * Starred", "* Starred", "\\* Starred"],
    ["## > Note", "> Note", "\\> Note"],
    ["### - [ ] Ship", "- [ ] Ship", "\\- [ ] Ship"],
    ["> ## 2026. Quoted year", "2026. Quoted year", "2026\\. Quoted year"],
    ["- # 1. Listed heading", "1. Listed heading", "1\\. Listed heading"],
    ["## 2026. Year in review ##", "2026. Year in review", "2026\\. Year in review"],
  ];
  for (const [line, words, md] of cases) {
    assert.equal(M.plainLine(line), words, line);
    // The row and the sheet's head say the same words.
    assert.equal(M.noticePreviewParts(`${line}\n\nMore.`).title, words, line);
    const plain = M.noticeSheetParts(`${line}\n\nMore.`);
    assert.deepEqual(plain, { title: words, titleMd: "", body: "More." }, line);
    // With a link, the head is markdown: its leading mark escaped, so it opens no list, quote or heading.
    const s = M.noticeSheetParts(`${line.replace(/\s*#+$/, "")} [#1](u)`);
    assert.deepEqual(s, { title: `${words} #1`, titleMd: `${md} [#1](u)`, body: "" }, line);
  }
  // Marks inside a heading's words, past its start, are words as written.
  assert.equal(M.noticeSheetParts("## Ship 2026. Next [#1](u)").titleMd, "Ship 2026. Next [#1](u)");
  // A heading that opens with another heading's marks, or with spaced rule marks: escaped, never a heading or a list.
  assert.equal(M.noticeSheetParts("## - - - [#1](u)").titleMd, "\\- - - [#1](u)");
  assert.equal(M.noticeSheetParts("## # Hash [#1](u)").titleMd, "\\# Hash [#1](u)");
  // A heading that opens with a fence's tildes: escaped, never a code block (its words as written in the row).
  assert.deepEqual(M.noticeSheetParts("## ~~~ [#1](u)"), { title: "~~~ #1", titleMd: "\\~~~ [#1](u)", body: "" });
  // A heading of 10 digits is no list either way: as written.
  assert.equal(M.noticeSheetParts("## 1234567890. Ten [#1](u)").titleMd, "1234567890. Ten [#1](u)");
});

test("a heading's closing hashes go in linear time, however long the spaces before them (#28340 Note 5)", () => {
  assert.equal(M.plainLine("## Ready ##"), "Ready");
  assert.equal(M.plainLine("## Ready #   "), "Ready");
  assert.equal(M.plainLine("## Issue#"), "Issue#", "hashes joined to a word stay");
  assert.equal(M.plainLine("## C# and F#"), "C# and F#");
  assert.equal(M.noticeSheetParts("## Done ###\n\nMore.").title, "Done");
  // A long run of spaces with no closing hashes, and one before a word: each read once, never tried space by space.
  // A table row's bars and a divider's leading spaces too (each was quadratic on the same lines).
  const sp = " ".repeat(200_000);
  const runs = [`## a${sp}b`, `## a${sp}`, `${" \t".repeat(100_000)}x`, `## a${sp}#${sp}b`, `a${sp}|${sp}b`, `|${sp}x${sp}|`, `${sp}|${sp}---`];
  const readAll = () => {
    for (const line of runs) {
      M.plainLine(line);
      M.noticePreviewParts(`${line}\nMore.`);
      M.noticeSheetParts(`${line} [#1](u)\nMore.`);
    }
  };
  inTime(1_500, readAll, `${runs.length} lines of 200k spaces`);
  assert.equal(M.plainLine(`## a${sp}b`), "a b");
  assert.equal(M.plainLine(`## a${sp}##`), "a");
  // A table's row still reads as its cells' words.
  assert.equal(M.noticePreviewParts("Title\n|  a  |  b |\n| --- | --- |\n| 1|2 |").preview, "a b 1 2");
});

test("a cut never leaves the body opening \"…www.\", which GFM would not autolink (Minor C)", () => {
  const line = `Wrote the quarterly migration summary for every region and shard, see [the summary](u) and the mirror ${"x".repeat(12)} at www.example.com/mirror for more`;
  const s = M.noticeSheetParts(`${line}\n\nMore.`);
  assert.ok(s.title.endsWith("…") && s.titleMd === "", J(s));
  assert.equal(s.body, `${line}\n\nMore.`, `the body opens with the whole line, its www. link and all: ${J(s)}`);
  assert.ok(!/…www\./i.test(s.body), J(s));
  const upper = line.replace("www.", "WWW.");
  assert.equal(M.noticeSheetParts(upper).body, upper);
});

test("a head that would open an HTML block or a definition: its tags go as the row's do, the rest escaped, never drawn empty (#33975 Note 1)", () => {
  // [line, the row's and head's words, the head's markdown]
  const cases = [
    ["## <div> Release [#1](u)", "Release #1", "Release [#1](u)"],
    ["<p>Shipped [#1](u)", "Shipped #1", "Shipped [#1](u)"],
    ["## <details><summary>Notes</summary> [#1](u)", "Notes #1", "Notes</summary> [#1](u)"],
    ["## <div>2026. Year [#1](u)", "2026. Year #1", "2026\\. Year [#1](u)"],
    // A comment, or a block tag never closed, is a row's words as written: the head escapes it, so it stands so too.
    ["## <!-- c --> Release [#1](u)", "<!-- c --> Release #1", "\\<!-- c --> Release [#1](u)"],
    ['## <div class="x [#1](u)', '<div class="x #1', '\\<div class="x [#1](u)'],
    ["## <?php x ?> [#1](u)", "<?php x ?> #1", "\\<?php x ?> [#1](u)"],
    // A link reference or footnote definition would draw nothing: escaped, it draws as the row reads.
    ["## [PR 42]: https://x.y/pr/42", "[PR 42]: https://x.y/pr/42", "\\[PR 42]: https://x.y/pr/42"],
    ["[^1]: See https://x.y", "[^1]: See https://x.y", "\\[^1]: See https://x.y"],
    // Its label may hold an escaped bracket: still a definition, still escaped (#40610 N1).
    ["## [a\\]b]: https://x.y/pr/42", "[a]b]: https://x.y/pr/42", "\\[a\\]b]: https://x.y/pr/42"],
  ];
  for (const [line, words, md] of cases) {
    assert.equal(M.noticePreviewParts(line).title, words, line);
    assert.deepEqual(M.noticeSheetParts(line), { title: words, titleMd: md, body: "" }, line);
  }
  // An autolink, an inline tag and a link at the start open no block: never escaped.
  assert.equal(M.noticeSheetParts("## <https://x.y> ready").titleMd, "<https://x.y> ready");
  assert.equal(M.noticeSheetParts("<kbd>Enter</kbd> to open [doc](d)").titleMd, "<kbd>Enter</kbd> to open [doc](d)");
  assert.equal(M.noticeSheetParts("[PR 42](u) merged").titleMd, "[PR 42](u) merged");
  // Code that reads as a tag is escaped as code, never taken for one.
  assert.equal(M.noticeSheetParts("`<div>` in [x](u)").titleMd, "\\<div\\> in [x](u)");
});

test("a long heading whose cut falls in its link opens the body escaped, as the head would; other lines keep their marks (#33975 Note 2)", () => {
  const inside = "Wrote the quarterly migration summary for every region and shard to [the migration summary with the failures listed by machine overnight](docs/m.md)";
  // [heading's start, how the body opens]
  const cases = [
    ["## 2026.", "2026\\. Wrote"],
    ["## >", "\\> Wrote"],
    ["## ~~~", "\\~~~ Wrote"],
    ["## -", "\\- Wrote"],
    ["## 1)", "1\\) Wrote"],
    ["## <div>", "Wrote"],
    ["## [PR 42]:", "\\[PR 42]: Wrote"],
  ];
  for (const [start, opens] of cases) {
    const s = M.noticeSheetParts(`${start} ${inside} ##\n\nMore.`);
    assert.ok(s.title.endsWith("…") && s.titleMd === "", `${start}: ${J(s)}`);
    assert.equal(s.body, `${opens} ${inside.slice("Wrote ".length)}\n\nMore.`, start);
  }
  // A line that is no heading opened its block in the notice too: the body keeps it as written.
  for (const start of ["-", "1.", ">"]) assert.equal(M.noticeSheetParts(`${start} ${inside}`).body, `${start} ${inside}`, start);
});

test("crafted lines of 20k to 80k characters are read in linear time: a line is read to LINE_MAX, a notice to what its row needs (#33975 Note 3)", () => {
  const url = " https://x.y/pr/1";
  const crafted = (n) => [
    "![".repeat(n / 2),
    "[".repeat(n) + url,
    "**a ".repeat(n / 4),
    "<a".repeat(n / 2),
    "[ ".repeat(n / 2) + url,
    "![ ".repeat(n / 3) + url,
    "<http://".repeat(n / 8),
    "__a ".repeat(n / 4) + url,
  ];
  const t0 = performance.now();
  for (const n of [20_000, 80_000]) {
    for (const line of crafted(n)) {
      M.noticePreviewParts(`${line}\n\nMore.`);
      M.noticeSheetParts(`${line}\n\nMore.`);
      M.noticeSheetParts(`## ${line}\n\nMore.`);
    }
  }
  // Many such lines (each at the cap): only the lines a row or a sheet needs are read.
  for (const line of crafted(M.LINE_MAX)) {
    const many = Array(500).fill(line).join("\n");
    M.noticePreviewParts(many);
    M.noticeSheetParts(many);
  }
  const took = performance.now() - t0;
  // origin/main took 0.5–10s for one such line (some 80s for them all); each is now some milliseconds (well under 1s for
  // them all, on a slow runner too).
  assert.ok(took < 5_000, `linear: ${Math.round(took)}ms`);
  // A line past the cap: its title from its start, and the body opens with all of it (heading marks off, escaped), so
  // no word or link is lost.
  const big = `## 2026. Notes ${"word ".repeat(1_000)}[end](u) ##`;
  assert.ok(big.length > M.LINE_MAX);
  const s = M.noticeSheetParts(`${big}\n\nMore.`);
  assert.ok(s.title.startsWith("2026. Notes word") && s.title.endsWith("…") && s.titleMd === "", J(s.title));
  assert.equal(s.body, `2026\\. Notes ${"word ".repeat(1_000)}[end](u)\n\nMore.`);
  const plain = `${"word ".repeat(1_000)}end`;
  assert.equal(M.noticeSheetParts(plain).body, plain, "no link: the whole line too, never its first LINE_MAX characters alone");
  // A long line's link or picture with a long target (a signed URL, a `data:` image): the cut never falls inside one, so
  // no raw markdown or base64 reaches the row or the head; the body keeps every target (Step 3 P2-1).
  const longUrl = `https://x.y/s?${"a".repeat(4_300)}`;
  const b64 = `data:image/png;base64,${"QUJD".repeat(1_200)}`;
  for (const [line, words] of [
    [`## PR 42 merged [#42](${longUrl}) today`, "PR 42 merged #42 today"],
    [`Shot ![screen](${b64}) attached`, "Shot screen attached"],
    [`[PR 42](${longUrl})`, "PR 42"],
    [`See [a](${longUrl}) and ![b](${b64}) then [c](u)`, "See a and b then c"],
    // A title after the long target goes with it, in either quotes (#40780 Minor-A).
    [`Logs: [q](${longUrl} "Title") today`, "Logs: q today"],
    [`Logs: [q](${longUrl} 'Title') today`, "Logs: q today"],
    [`## Shot ![screen](${b64} "A shot") and [q](${longUrl}\t'T') attached`, "Shot screen and q attached"],
  ]) {
    assert.ok(line.length > M.LINE_MAX, line.slice(0, 40));
    assert.equal(M.noticePreviewParts(`${line}\n\nMore.`).title, words, line.slice(0, 40));
    const s = M.noticeSheetParts(`${line}\n\nMore.`);
    assert.deepEqual([s.title, s.titleMd], [words, ""], line.slice(0, 40));
    assert.ok(s.body.endsWith("\n\nMore.") && s.body.includes(line.includes(b64) ? b64 : longUrl), "the body keeps the whole target");
  }
  // Crafted 80k-character lines of `](`: still linear with the targets emptied first.
  const t1 = performance.now();
  for (const line of ["](".repeat(40_000), "](a".repeat(26_000), `[x](${"(".repeat(80_000)}`, `](${"a".repeat(80_000)})`, `[a](${"b".repeat(300)}`.repeat(250)]) {
    M.noticePreviewParts(line);
    M.noticeSheetParts(`## ${line}`);
  }
  assert.ok(performance.now() - t1 < 2_000, "linear on crafted `](` lines");
  // Crafted 80k-character lines against a long target's title: still linear. A title tried against the target's own
  // characters (`{256,}[^)\]]*\)`) took some 2.5s for each of the first and last here.
  const t2 = performance.now();
  for (const line of [
    `](${"a".repeat(80_000)}`,
    `](${"a".repeat(256)} ${"b ".repeat(40_000)}`,
    `](${"a".repeat(256)} "`.repeat(300),
    `[q](${"a".repeat(300)} "t")`.repeat(250),
    `](${"a ".repeat(40_000)}`,
    `](${"a".repeat(40_000)}${" (".repeat(20_000)}`,
  ]) {
    M.noticePreviewParts(line);
    M.noticeSheetParts(`## ${line}`);
  }
  assert.ok(performance.now() - t2 < 2_000, `linear on crafted titled targets: ${Math.round(performance.now() - t2)}ms`);
  // The row reads as far as it shows: a preview cut where it would be cut had every line been read.
  const lines = Array.from({ length: 400 }, (_, i) => `line ${i} says a few words`);
  const all = `Title\n${lines.join("\n")}`;
  const p = M.noticePreviewParts(all);
  assert.equal(p.title, "Title");
  assert.equal(p.preview, `${lines.join(" ").slice(0, M.PREVIEW_MAX - 1).trimEnd()}…`);
  // A preview just short of the cut, or just at it, is never cut by reading less.
  for (const len of [M.PREVIEW_MAX - 1, M.PREVIEW_MAX, M.PREVIEW_MAX + 1]) {
    const words = `${"x".repeat(len - 2)} y`;
    const q = M.noticePreviewParts(`Title\n${words.slice(0, 100)}\n${words.slice(101)}\nmore`);
    const joined = `${words.slice(0, 100)} ${words.slice(101)} more`;
    assert.equal(q.preview, joined.length > M.PREVIEW_MAX ? `${joined.slice(0, M.PREVIEW_MAX - 1).trimEnd()}…` : joined, String(len));
  }
});

test("a row's title is what the head draws: a bar outside a table and a bare run of marks stay as written (#33975 Note 4)", () => {
  // A bar outside a table is a word; a table's rows are their cells' words, its divider none.
  assert.deepEqual(M.noticeSheetParts("## Fix a || b [#1](u)"), { title: "Fix a || b #1", titleMd: "Fix a || b [#1](u)", body: "" });
  assert.equal(M.noticePreviewParts("Fix a || b\n\nMore.").title, "Fix a || b");
  assert.equal(M.noticePreviewParts("Title\n| a | b |\n|-|:-:|\n| 1 | 2 |\n\nx | y").preview, "a b 1 2 x | y");
  assert.equal(M.noticePreviewParts("Title\n| a | b |\nno divider | here").preview, "| a | b | no divider | here");
  assert.equal(M.noticePreviewParts("Title\n```\n| a |\n|---|\n```\n| a |").preview, "| a | |---| | a |", "in code: as written");
  // A table in a quote is a table: its quote marks off before its rows are read (Step 3 Minor-2).
  assert.equal(M.noticePreviewParts("Title\n> | a | b |\n> |---|---|\n> | 1 | 2 |").preview, "a b 1 2");
  assert.equal(M.noticePreviewParts("Title\n> > | a | b |\n> > | - | - |\n> > | 1 | 2 |\n>\n> x | y").preview, "a b 1 2 x | y", "a quote's blank line ends it");
  assert.equal(M.noticePreviewParts("Title\n> a | b\n> no divider").preview, "a | b no divider");
  // A row and its divider in different quotes open no table: as written, as markdown draws them (#40780).
  assert.equal(M.noticePreviewParts("Title\n| a | b |\n> |---|---|\n> | 1 | 2 |").preview, "| a | b | |---|---| | 1 | 2 |");
  assert.equal(M.noticePreviewParts("Title\n> | a | b |\n> > |---|---|").preview, "| a | b | |---|---|");
  assert.equal(M.noticePreviewParts("Title\n> > | a | b |\n> |---|---|").preview, "| a | b | |---|---|");
  // In the same quote, however its marks are spaced, it is a table.
  assert.equal(M.noticePreviewParts("Title\n> > | a | b |\n>>|---|---|\n> > | 1 | 2 |").preview, "a b 1 2");
  // A run of `*`, `_` or `~` with space on both sides opens no emphasis: as written, as the head draws it.
  for (const [line, words] of [
    ["## *** [#1](u)", "*** #1"],
    ["## ***** [#1](u)", "***** #1"],
    ["## ___ x [#1](u)", "___ x #1"],
    ["## ~~~~~ x [#1](u)", "~~~~~ x #1"],
    ["a ** b ** c [#1](u)", "a ** b ** c #1"],
  ]) {
    assert.equal(M.noticePreviewParts(line).title, words, line);
    assert.equal(M.noticeSheetParts(line).title, words, line);
  }
  // A run that mixes them is several delimiter runs, read as CommonMark reads them (`*_*` is `<em>_</em>`, `a _*x*_ b`
  // `a <em><em>x</em></em> b`). A lone `~` is a word (`~5 min`), never GFM's one-tilde strikethrough.
  for (const [line, words] of [
    ["*_*", "_"],
    ["_*_", "*"],
    ["q *_* w", "q _ w"],
    ["a _*x*_ b", "a x b"],
    ["~_~", "~_~"],
  ]) assert.equal(M.plainLine(line), words, line);
  // Emphasis still reads as its words.
  assert.equal(M.plainLine("***bold italic*** and **b** _c_ ~~d~~ *e*"), "bold italic and b c d e");
  assert.equal(M.plainLine("set 2 * 3 * 4 and max_retry_count"), "set 2 * 3 * 4 and max_retry_count");
  // Private-use characters are words like any other: as written.
  assert.equal(M.plainLine("\uE000 x \uE001 **b** \uE002"), "\uE000 x \uE001 b \uE002");
});

test("a one-line notice is all title, with no preview; blank lines, rules and fences never stand as a title", () => {
  assert.deepEqual(M.noticePreviewParts("Done."), { title: "Done.", preview: "" });
  assert.deepEqual(M.noticePreviewParts("\n\n---\n**Backups** finished\n"), { title: "Backups finished", preview: "" });
  assert.deepEqual(M.noticePreviewParts("Build green\n```sh\nnpm test\n```\n| a | b |\n|---|---|\n| 1 | 2 |"), { title: "Build green", preview: "npm test a b 1 2" });
  assert.deepEqual(M.noticePreviewParts(""), { title: "", preview: "" });
  // A long body is cut with an ellipsis, never left as a wall.
  const long = M.noticePreviewParts(`Title\n${"word ".repeat(200)}`);
  assert.equal(long.title, "Title");
  assert.ok(long.preview.length <= M.PREVIEW_MAX && long.preview.endsWith("…"), long.preview.length);
});

test("the tab a look lands on: Asks, or Notices when no ask waits and a notice does; a pick is kept per scope", () => {
  M.forgetTabs();
  assert.equal(M.landingTab(null, 3, 2), "asks");
  assert.equal(M.landingTab(null, 0, 0), "asks", "an empty Inbox stays on Asks");
  assert.equal(M.landingTab(null, 0, 4), "notices", "never an empty tab while notices wait");
  M.chooseTab(null, "notices");
  assert.equal(M.landingTab(null, 5, 1), "notices", "the member's pick holds at Home");
  assert.equal(M.landingTab("prj_a", 5, 1), "asks", "and only at Home");
  M.chooseTab("prj_a", "asks");
  assert.equal(M.landingTab("prj_a", 0, 9), "asks", "a pick of Asks holds even with no asks");
  assert.equal(M.tabScope(null), "__all");
  assert.equal(M.tabScope(undefined), "__all");
  assert.equal(M.tabScope("prj_a"), "prj_a");
  M.forgetTabs();
  assert.equal(M.pickedTab(null), null);
});

test("the notices are counted for the landing once in; an empty scope only once it has stayed empty a moment", () => {
  const at = (o) => M.noticesCounted({ listed: true, postersIn: true, inScope: 0, settled: false, ...o });
  assert.equal(at({ listed: false, inScope: 2, settled: true }), false, "never before the list and its first page");
  assert.equal(at({ postersIn: false, inScope: 2, settled: true }), false, "never before the threads that posted them");
  assert.equal(at({ inScope: 2 }), true, "some in scope count at once");
  // The copy says the list has loaded a beat before a notice posted just before the look comes in.
  assert.equal(at({}), false, "loaded with none in scope: not counted empty yet");
  assert.equal(at({ settled: true }), true, "counted empty once that has held");
  // The loaded-empty e2e waits 3s before posting: past a poster's 1.5s grace plus this settle, with margin.
  const POSTER_GRACE_MS = 1500;
  const E2E_EMPTY_WAIT_MS = 3000;
  assert.ok(M.EMPTY_SETTLE_MS > 0 && POSTER_GRACE_MS + M.EMPTY_SETTLE_MS < E2E_EMPTY_WAIT_MS, "poster grace + settle well under the 3s the loaded-empty e2e waits before posting");
  // NeedsYou gives the phone's landing this rule, its settle keyed on a memo (an effect keyed on the sync status would
  // start the timer over with every command sent or answered), from the first moment the list and posters are in,
  // latched (a poster's microtask dip under hub-wide notice churn would start it over), its timer cleared on cleanup.
  const needs = code(read("asks/NeedsYou.tsx"));
  assert.match(needs, /setTimeout\(\(\) => setPosterGrace\(true\), 1500\)/, "the poster grace the e2e wait is bounded against");
  assert.match(needs, /const firstIn = createMemo\(\(was\?: boolean\) => !!was \|\| \(listedIn\(\) && postersIn\(\)\)\)/);
  assert.match(needs, /const loadedEmpty = createMemo\(\(\) => firstIn\(\) && notices\(\)\.length === 0\)/);
  assert.match(needs, /createEffect\(loadedEmpty, \(empty\) => \{\s*if \(!empty\) return;\s*const t = setTimeout\(\(\) => setEmptySettled\(true\), EMPTY_SETTLE_MS\);\s*return \(\) => clearTimeout\(t\);\s*\}\)/);
  assert.match(needs, /const noticesReady = \(\) => noticesCounted\(\{ listed: listedIn\(\), postersIn: postersIn\(\), inScope: notices\(\)\.length, settled: emptySettled\(\) \}\)/);
  assert.match(needs, /noticesLoaded=\{noticesReady\(\)\}/);
});

test("All clear and a cleared queue's panel are seen as they come: the list, the phone's or the desktop's, is let go to its top, the desktop's down again by what shows them alone, and no row takes it down", () => {
  const needs = code(read("asks/NeedsYou.tsx"));
  assert.match(needs, /const saysClear = \(\) => clear\(\) \|\| !!cleared\(\);/, "either of them");
  assert.match(needs, /\(\) => \(!saysClear\(\) \? "none" : clearInView\(\) \? "seen" : "unseen"\),\s*\(clear\) => \{\s*if \(clear === "seen" && !clearSeen\) kept\.drop\(untrack\(phone\) \? undefined : \(list\) => list\.querySelector\("\.rq-done"\)\);\s*clearSeen = clear === "seen" \|\| \(clearSeen && clear === "unseen"\);/, "come back to with it said, or as it comes, once (`list-scroll.test.mjs` has what drop does)");
  assert.match(needs, /const clearInView = \(\) => !props\.away && \(!phone\(\) \|\| phoneTab\(\) === "asks"\);/, "only where it can be seen: never a list out of sight, nor the phone's Notices tab (`inbox-split`, `mobile-inbox-e2e`)");
  assert.match(needs, /onTab=\{setPhoneTab\}/);
  assert.match(code(read("asks/MobileInbox.tsx")), /createEffect\(tab, \(t\) => \{\s*props\.onTab\?\.\(t\);\s*\}\);/, "the phone says which tab it shows");
  assert.match(needs, /onSettled\(\(\) => backToRow\(untrack\(saysClear\) \|\| !kept\.back\(\)\)\);/, "the keyboard on the heading, never on a row that would be brought into view");
  assert.match(needs, /else if \(was\) backToRow\(untrack\(saysClear\)\);/, "an ask closed beside the list the same");
  assert.equal(needs.match(/setListEl\(el\), kept\(el\)/g)?.length, 2, "one place kept for both lists");
});

test("Asks counts what the Dock counts (open asks and access requests); Notices its notices; empty words", () => {
  assert.deepEqual(M.tabCounts({ asks: 9, requests: 2, notices: 11 }), { asks: 11, notices: 11 });
  assert.equal(M.tabLabel("asks", 11), "Asks, 11");
  assert.equal(M.emptyWords("asks", { asks: 0, notices: 0 }), "Nothing in your Inbox");
  assert.equal(M.emptyWords("asks", { asks: 0, notices: 3 }), "No open asks");
  assert.equal(M.emptyWords("notices", { asks: 2, notices: 0 }), "No notices");
  // The Dock's count is `inboxCounts`: the same asks (never from a channel) and the same open requests.
  const dock = read("shell/Sidebar.tsx");
  assert.match(dock, /inboxCounts\(m\.asks\(\), m\.askThreads\(\), m\.projectOf, integrations\.requests\(\)/);
  const needs = code(read("asks/NeedsYou.tsx"));
  assert.match(needs, /const all = createMemo\(\(\) => here\(listed\(m\.asks\(\)\)\)\)/);
  assert.match(needs, /groups=\{groups\(\)\}/, "the Asks tab counts the groups of `all`");
  assert.match(needs, /requests=\{requests\(\)\}/);
});

test("a row's meta joins with commas, never a mid-dot", () => {
  assert.equal(M.metaWords("Atlas", "", null, "Workhorse", false, "Until 9:00"), "Atlas, Workhorse, Until 9:00");
});

test("the phone mounts MobileInbox; the desktop and the tablet keep the list as it was", () => {
  const needs = code(read("asks/NeedsYou.tsx"));
  assert.match(needs, /<Show\s+when=\{!phone\(\)\}\s+fallback=\{\s*<MobileInbox/);
  // The desktop's list is untouched: its head, its flat list and its groups.
  assert.match(needs, /<div class="main akn"[^>]*>\s*<div class="mh">/);
  assert.ok(needs.includes('<div class="ng">') && needs.includes("<NoticeGroup") && needs.includes("<GroupList"));
  // The phone's old head (Back at Home, one combined count) is gone.
  assert.ok(!needs.includes('<header class="pgh">'), "no phone head in NeedsYou");
});

test("the phone's Inbox: a root bar with no Back, at Home and in a project, two tabs, and no card, combined count or file preview", () => {
  // Its plain notice's sheet is the shared one (`NoticeDetailSheet`), the desktop's and the tablet's too.
  const src = code(read("asks/MobileInbox.tsx")) + code(read("asks/NoticeDetailSheet.tsx"));
  assert.match(code(read("asks/MobileInbox.tsx")), /import \{ Mark, NoticeDetailSheet, useNoticeFrom, useNoticePins \} from "\.\/NoticeDetailSheet";/);
  // The kit's page, a root the dock opens (#62368): no Back of its own, never out to a drawer over a ghost address. A
  // project's says its project once, in the scope beside its name; a pop-out's stands under the screen it was opened on.
  assert.match(src, /<Page title="Inbox" titleEnd=[^\n]* trail=\{<Show when=\{isPopoutWindow\(\)\}><ScreenTrail \/><\/Show>\} /);
  assert.doesNotMatch(src, /\bback=|backLabel=/);
  assert.doesNotMatch(src, /goBack\(/);
  assert.doesNotMatch(src, /setDrawer/);
  assert.ok(!/class="np/.test(src), "no combined count beside the title");
  // Owner (20 Dec 2026): a request row that gives no reason says no word, never "In the background" nor "Waiting on you".
  assert.ok(!src.includes("In the background"), "never In the background");
  assert.match(src, /const quiet = \(\) => str\(r\(\)\.reason\)\.trim\(\)\.split\("\\n"\)\[0\];/);
  assert.doesNotMatch(read("asks/MobileInbox.tsx"), /"Waiting on you"/, "a request row never says Waiting on you");
  assert.match(src, /<Show when=\{quiet\(\)\}>\s*<span class="mbi-gist">/, "no reason, no line");
  // What its tick grants is said on the answer's chip, as an ask's is.
  assert.match(src, /const grant = \(\) => answerWord\("grant_to_project", place\(\)\);/);
  assert.match(src, /<span class="rt mbi-chip">\{grant\(\)\}<\/span>/);
  // A tab list, its tabs and its panel.
  assert.match(src, /role="tablist"/);
  assert.match(src, /role="tab"/);
  assert.match(src, /aria-selected=\{tab\(\) === x \? "true" : "false"\}/);
  assert.match(src, /role="tabpanel"/);
  // The bar holds History's clock alone; the picked tab's own action stands at the tabs' end, beside the tab list and
  // never in it (a tab list holds tabs alone).
  assert.match(src, /const tools = \(\) => <HistoryLink where=\{props\.where \?\? null\} class="mbi-hist" iconOnly \/>;/);
  const strip = src.slice(src.indexOf('<div class="mbi-tabs">'), src.indexOf('<div class="u-body mbi-scroll">'));
  const list = strip.slice(strip.indexOf('role="tablist"'), strip.indexOf("</For>"));
  assert.ok(list.length > 0 && !/Quick review|Clear all|<Btn/.test(list), "only tabs in the tab list");
  const after = strip.slice(strip.indexOf("</For>"));
  assert.match(after, /<\/div>\s*<Show when=\{tab\(\) === "asks" && queueAll\(\)\.length > 0\}>\s*<Btn kind="quiet" class="mbi-rq"/);
  assert.match(after, /<Show when=\{tab\(\) === "notices" && props\.notices\.length > 0\}>\s*<Btn kind="quiet" class="mbi-clear"/);
  for (const w of ['"Asks"', '"Notices"', "Clear all", "Open thread", "Dismiss", "Snoozed", "Settled", "Access requests", "{`Show ${fold().hidden} more`}"]) assert.ok(src.includes(w), w);
  // Flat rows: no legacy card, no file drawn in the list, nothing from the desktop's row grid.
  assert.ok(!/class="[^"]*\bsec\b/.test(src), "no .sec");
  assert.ok(!/\bng\b"/.test(src), "no .ng");
  assert.ok(!src.includes("dlc-crop") && !src.includes("<NoticeCard"), "no file preview in the list");
  assert.ok(!/class="[^"]*(?<![\w-])akr(?![\w-])/.test(src) && !/(?<![\w-])akr: /.test(src), "no .akr row (the desktop's grid)");
  // A plain notice opens the kit's sheet; one with a file opens Notice Focus.
  assert.match(src, /<Sheet[\s\S]*class=\{!body\(\) && links\(\)\.length === 0 && \(replies\(\) \|\| !\(comment\.open\(\) && from\.opens\(\)\)\) \? "mbi-sheet mbi-solo" : "mbi-sheet"\}/);
  assert.match(src, /const focus = \(\) => go\(inboxPlace\(isHomeScope\(props\.where\) \? props\.where : props\.project \|\| null, \{ notice: id\(\) \}\)\);/, "in the notice's own Inbox, or Home's own from there");
  assert.match(src, /noticePinModel\(\{ pin: pin\(\)! \}\)\.cardWord/, "Delivered, from the notice's own model");
  // Every tick, an ask's and an access request's, is the Inbox's one sweep's (`inboxSweep.ts`): the 400ms guard, the hold
  // and what is answered are the desktop's own, never a second copy here.
  assert.match(src, /onPointerDown=\{\(e\) => props\.sweep\.down\(key\(\), e\)\} onClick=\{\(e\) => props\.sweep\.tick\(key\(\), e\)\}/);
  assert.match(src, /onPointerDown=\{\(e\) => props\.onTickDown\(e\)\} onClick=\{\(e\) => props\.onTick\(e\)\}/);
  assert.ok(!src.includes("sweepRange") && !src.includes("pressCounts") && !src.includes("answerRows"), "no sweep, guard or send of its own");
  const guard = read("asks/inboxSweep.ts");
  assert.match(guard, /if \(!counts\(key, clickStart\(e\)\)\) return;/);
  assert.match(guard, /\(opts\.risky\(key\) \|\| opts\.final\?\.\(key\) \? pressSettled : pressCounts\)\(`row:\$\{keyId\(key\)\}`, at\)/, "what no Undo takes back waits longer");
  // Notices are dismissed with Undo (the shared batch), one or all.
  assert.match(src, /dropNotices\(\[id\], "dismissed", focusBack\)/);
  assert.match(src, /"cleared",/);
  // No mid-dot and no status dot anywhere in what it prints.
  assert.ok(!src.includes("·") && !src.includes("\\u00b7"), "no mid-dot");
});

test("the phone's stylesheet: tokens only, one 13px scale, 44px targets, no orange, no dots", () => {
  const css = read("asks/mobile-inbox.css");
  const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
  // Colours and type only from the tokens.
  assert.ok(!/#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i.test(rules), "no colour literal");
  assert.ok(!/orange/i.test(rules));
  for (const m of rules.matchAll(/\bfont:\s*([^;]+);/g)) assert.match(m[1], /^(var\(--u-t-(name|ui|small|head)\)|inherit)$/, m[1]);
  assert.ok(!/font-size:\s*(1[4-9]|[2-9]\d)px/.test(rules), "nothing louder than 13px in a row");
  // Titles and notice previews: two lines at most.
  assert.match(rules, /\.mbi-face > \.mbi-t \{[^}]*-webkit-line-clamp: 2;/);
  assert.match(rules, /\.mbi-face > \.mbi-pv \{[^}]*-webkit-line-clamp: 2;/);
  // Rows on the ground, a hairline between them; no card face.
  assert.match(rules, /\.mbi-r \+ \.mbi-r \{\s*border-top: 1px solid var\(--u-rule\);/);
  assert.ok(!/\.mbi-r \{[^}]*border-radius/.test(rules), "a row is no card");
  // Every finger target is 44px: tabs, folds, Show N more, tick, More, Dismiss, the file's line.
  for (const sel of [".mbi-tab {", ".mbi-tabs > .u-btn {", ".fw.mbi-fold {", ".lk.mbi-more {", ":is(.mbi-tick, .akd-more) {", ".mbi-r > .mbi-att {"]) {
    const at = rules.indexOf(sel);
    assert.ok(at >= 0, sel);
    const body = rules.slice(at, rules.indexOf("}", at));
    assert.match(body, /min-height: 44px/, sel);
  }
  // A notice's Dismiss draws 24px in line 1 and takes a finger's 44 by its ::before (10px each way).
  assert.match(rules, /\.mbi-m > \.mbi-dx \{[^}]*width: 24px;[^}]*height: 22px;[^}]*margin: -3px -4px -3px 0;/);
  assert.match(rules, /\.mbi-m > \.mbi-dx::before \{[^}]*inset: -11px -10px;/);
  // The whole row opens: the row's button spreads its press over it (::after), its controls standing over that.
  assert.match(rules, /\.mbi-r > \.mbi-face::after \{[^}]*position: absolute;[^}]*inset: 0;/);
  assert.match(rules, /\.mbi-r > :is\(\.mbi-tick, \.akd-more, \.mbi-att\) \{[^}]*z-index: 2;/);
  // Line 1 runs across every row, so every row's time ends on the same edge.
  assert.match(rules, /\.mbi-r > \.mbi-m \{[^}]*grid-column: 1 \/ -1;/);
  // The phone's pane takes no padding of its own (over app.css's 0,5,0), and no desktop group rule leaks in.
  assert.match(rules, /\.bd \.app\.r27\.phn > \.main\.mbi \{[^}]*padding: 0;/);
  assert.match(rules, /\.bd \.akn\.mbi \.gp \+ \.gp \{[^}]*border-top: 0;/);
  // A one-line notice's button is still a finger's 44 high.
  assert.match(rules, /\.mbi-r > \.mbi-face \{[^}]*min-height: 44px;/);
  // The tick stands in its own column: the row's button never runs under it (layout-lint overlapping-controls).
  assert.match(rules, /\.mbi-r:is\(\.tk, \.akd-st\) > \.mbi-face \{\s*grid-column: 1;/);
  // The page lays out its own body: the tabs stand still over the list's own scroller.
  assert.ok(!/position: sticky/.test(rules), "no sticky tabs over the rows");
  // The file's line is a panel on the ground, never a preview frame.
  assert.match(rules, /\.mbi-r > \.mbi-att \{[^}]*background: var\(--u-panel\);/);
  assert.match(rules, /\.rt\.mbi-chip \{[^}]*background: var\(--u-panel\);/);
});
