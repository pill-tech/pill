// A wiki page's rich words (Spec Wiki S3), without a page: links between pages (`[[slug]]`, labels, headings,
// relative links against the page's folder, dot-bearing slugs, links in code left alone, broken ones) and what links
// to a page; callouts and the wiki's own blocks cut from its words (no Play there); a brand guide's palette (with WCAG
// contrast), type scale (every CSS value checked) and gallery (only the wiki's own pictures); and the wiki's pictures
// (`pill-wiki-asset://was_…`): read only with their project, told by their bytes, an SVG only from a `.svg` and drawn
// from a `data:` address, anything remote refused.

import { test } from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import { load } from "./ts.mjs";

const L = await load("wiki/wikiLinks");
const S = await load("md/split");
const B = await load("wiki/brand");
const R = await load("md/imageRef");
const D = await load("wiki/diagram");
const C = await load("md/codeRanges");
const F = await load("wiki/diagramFrame");
const SF = await load("shell/sandboxFrame");

const WAS = "was_01J8ZZZZZZZZZZZZZZZZZZZZZZ";
const WAS2 = "was_01J9AAAAAAAAAAAAAAAAAAAAAA";
const PNG = new Uint8Array(Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64"));
const SVG = new TextEncoder().encode('<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>');

const links = (body, from = "spec/api") => L.wikiLinks(body, from).map((l) => [l.slug, l.heading, l.label, l.form]);

// ------------------------------------------------------------------ links

test("wiki links: absolute, labelled, with a heading, and Markdown links to a page", () => {
  assert.deepEqual(links("See [[architecture]]."), [["architecture", null, null, "wikilink"]]);
  assert.deepEqual(links("[[architecture|How it fits]]"), [["architecture", null, "How it fits", "wikilink"]]);
  assert.deepEqual(links("[[architecture#Data flow]]"), [["architecture", "Data flow", null, "wikilink"]]);
  assert.deepEqual(links("[[architecture#Data flow|The flow]]"), [["architecture", "Data flow", "The flow", "wikilink"]]);
  // In a table's cell, the bar escaped.
  assert.deepEqual(links("| [[architecture\\|Arch]] | x |"), [["architecture", null, "Arch", "wikilink"]]);
  assert.deepEqual(links("[the flow](architecture#data-flow) and [rules](wiki:rules)"), [
    ["architecture", "data-flow", "the flow", "markdown"],
    ["rules", null, "rules", "markdown"],
  ]);
  // A heading on the page itself.
  assert.deepEqual(links("[up](#overview)", "spec/api"), [["spec/api", "overview", "up", "markdown"]]);
  // Not pages: the web, mail, a picture, a path with capitals or spaces, a file with a folder from the root.
  assert.deepEqual(links("[a](https://example.com/x) [b](mailto:a@b.c) ![p](logo.png) [c](Not A Slug) [d](/etc/hosts) [[Bad Slug]]"), []);
});

test("wiki links: relative to the page's folder, deep and dot-bearing", () => {
  const from = "foo.bar/spec/api";
  assert.deepEqual(links("[[./auth]] [[../design/tokens#Colour]] [up](../index)", from), [
    ["foo.bar/spec/auth", null, null, "wikilink"],
    ["foo.bar/design/tokens", "Colour", null, "wikilink"],
    ["foo.bar/index", null, "up", "markdown"],
  ]);
  assert.equal(L.resolveRelative("a/b/c/d/e/page", "./f"), "a/b/c/d/e/f");
  assert.equal(L.resolveRelative("a/b/c/d/e/page", "../../x.y/z"), "a/b/c/x.y/z");
  // Six parts is the deepest a slug goes; seven is no page.
  assert.equal(L.resolveRelative("a/b/c/d/e/page", "./f/g"), null);
  // Above the wiki's top is no page.
  assert.equal(L.resolveRelative("top", "../x"), null);
  assert.equal(L.resolveRelative("pill.link/spec/relay", "../../v1.2/notes"), "v1.2/notes");
  assert.deepEqual(L.wikiTarget("./sibling#Set up", "a/b"), { slug: "a/sibling", heading: "Set up" });
});

test("wiki links: never in code, fenced or inline, quoted or indented", () => {
  const body = [
    "Real [[one]].",
    "```",
    "[[not-a-link]] [x](two)",
    "```",
    "Inline `[[nor-this]]` and ``[x](nor-that)``.",
    "> ```md",
    "> [[quoted-fence]]",
    "> ```",
    "~~~",
    "[[tilde]]",
    "~~~",
    "Then [[three|Three]].",
  ].join("\n");
  assert.deepEqual(
    L.wikiLinks(body, "x").map((l) => l.slug),
    ["one", "three"],
  );
  // A fence never closed runs to the end.
  assert.deepEqual(
    L.wikiLinks("[[a]]\n```\n[[b]]", "x").map((l) => l.slug),
    ["a"],
  );
});

test("wiki links: a Markdown link's words may hold code, as the record's relinker reads them; code is still never a target", () => {
  // S3b #4819 Minor 10: the label is code, the target a page relative to this one.
  assert.deepEqual(links("Moves go through [`wiki_move`](./spec/api).", "product/overview"), [["product/spec/api", null, "`wiki_move`", "markdown"]]);
  assert.deepEqual(links("[the `index` page](spec/api#Paths) and [``a ` b``](rules)"), [
    ["spec/api", "Paths", "the `index` page", "markdown"],
    ["rules", null, "``a ` b``", "markdown"],
  ]);
  const at = L.wikiLinks("x [`wiki_move`](./api) y", "spec/a")[0];
  assert.equal("x [`wiki_move`](./api) y".slice(at.start, at.end), "[`wiki_move`](./api)", "the whole link, its code and all");
  // Brackets inside code are code: they neither open nor close a link's words.
  assert.deepEqual(links("[a `]` b](rules)"), [["rules", null, "a `]` b", "markdown"]]);
  // Code is never a link nor a link's target, nor a `[[…]]`'s.
  assert.deepEqual(links("`[x](rules)` [y](`rules`) [[`rules`]] [z](ru`les`)"), []);
  // Drawn as a link, the code kept in its words.
  const out = L.linkify("See [`wiki_move`](./api).", "spec/a", "prj_1", (slug) => (slug === "spec/api" ? "API" : null));
  assert.match(out, /^See \[`wiki_move`\]\([^)]*\)\.$/);
  assert.notEqual(out, "See [`wiki_move`](./api).");
});

test("linkify: live pages open in the app, a heading on this page scrolls, a missing page is offered", () => {
  const titles = new Map([
    ["architecture", "Architecture"],
    ["spec/auth", "Auth"],
  ]);
  const out = L.linkify("[[architecture]], [[./auth#Tokens|tokens]], [[#Setup]], [[nowhere/new-page]], `[[code]]`", "spec/api", "prj_X", (s) => titles.get(s) ?? null);
  assert.equal(
    out,
    "[Architecture](#/p/prj_X/wiki/architecture), [tokens](#/p/prj_X/wiki/spec%2Fauth/%23tokens), [Setup](#pill-wiki-at:setup), [nowhere/new-page](#pill-wiki-new:nowhere%2Fnew-page), `[[code]]`",
  );
  assert.deepEqual(L.hrefTarget("#/p/prj_X/wiki/spec%2Fauth/%23tokens"), { kind: "page", scope: { kind: "project", project: "prj_X" }, slug: "spec/auth", heading: "tokens" });
  assert.deepEqual(L.hrefTarget("#/p/prj_X/wiki/spec%2Fauth"), { kind: "page", scope: { kind: "project", project: "prj_X" }, slug: "spec/auth", heading: null });
  // A heading part is always marked, so the app's own screens (`/new`) are never one.
  assert.equal(L.pageHref("prj_X", "a", "New"), "#/p/prj_X/wiki/a/%23new");
  assert.equal(L.hrefTarget("#/p/prj_X/wiki/a/new"), null);
  assert.deepEqual(L.hrefTarget("#pill-wiki-new:nowhere%2Fnew-page"), { kind: "missing", slug: "nowhere/new-page" });
  assert.deepEqual(L.hrefTarget("#pill-wiki-at:setup"), { kind: "anchor", heading: "setup" });
  // A missing target that is no slug is never offered.
  assert.equal(L.hrefTarget("#pill-wiki-new:Bad%20Slug"), null);
  assert.equal(L.hrefTarget("#/p/prj_X/board"), null);
  // Brackets in a label can't end the link early.
  assert.equal(L.linkify("[[a|x]y[z]]", "p", "P", () => "A"), "[[a|x]y[z]]");
  assert.equal(L.linkify("[[a|x ] y]]", "p", "P", () => "A"), "[x \\] y](#/p/P/wiki/a)");
});

test("headings: one anchor however written, repeats numbered", () => {
  assert.equal(L.headingId("Getting Started!"), "getting-started");
  assert.equal(L.headingId("  API — v1.2 "), "api-v12");
  assert.equal(L.headingId("Überblick"), "überblick");
  assert.deepEqual(L.headingIds(["Setup", "Usage", "Setup", "setup", "!!!"]), ["setup", "usage", "setup-1", "setup-2", "section"]);
  // Never an anchor already given: a heading whose own words are a repeat's number is numbered again.
  assert.deepEqual(L.headingIds(["Setup", "Setup", "Setup 1"]), ["setup", "setup-1", "setup-1-1"]);
  assert.deepEqual(L.headingIds(["Setup 1", "Setup", "Setup"]), ["setup-1", "setup", "setup-2"]);
  const many = L.headingIds(["A", "A", "A 1", "A 1", "A-1", "a 2", "A", "A"]);
  assert.equal(new Set(many).size, many.length, JSON.stringify(many));
  // A link's `#heading` names the same anchor.
  assert.equal(L.headingId("getting-started"), L.headingId("Getting started"));
});

test("backlinks: live pages that link here, by any form, never archived ones or itself", () => {
  const pages = [
    { slug: "spec/api", title: "API", body: "Self [[spec/api]]" },
    { slug: "spec/auth", title: "Auth", body: "Calls [[./api#Errors]]" },
    { slug: "overview", title: "Overview", body: "See [the API](spec/api)." },
    { slug: "old", title: "Old", body: "[[spec/api]]", archived: true },
    { slug: "code", title: "Code", body: "```\n[[spec/api]]\n```\nand `[[spec/api]]`" },
    { slug: "other", title: "Other", body: "[[spec/apis]]" },
  ];
  const memo = new Map();
  assert.deepEqual(
    L.backlinks(pages, "spec/api", memo).map((p) => p.slug),
    ["spec/auth", "overview"],
  );
  // Read again, from what was kept: one entry a page, by its project and slug.
  assert.equal(memo.size, 4);
  assert.ok([...memo.keys()].every((k) => k.startsWith("\u0000")), "keyed by project and slug");
  assert.deepEqual(
    L.backlinks(pages, "spec/api", memo).map((p) => p.title),
    ["Auth", "Overview"],
  );
});

test("backlinks memo: one entry a page, replaced as it is edited, let go once archived or gone", () => {
  const memo = new Map();
  const base = { slug: "spec/auth", title: "Auth" };
  // A page edited a thousand times while it is open: one entry, never one copy of its words an edit.
  for (let i = 0; i < 1000; i++) {
    const body = `Edit ${i}: ${"x".repeat(1000)} ${i % 2 ? "[[spec/api]]" : ""}`;
    const got = L.backlinks([{ ...base, body }, { slug: "spec/api", body: "" }], "spec/api", memo, "prj_A");
    assert.equal(got.length, i % 2, `edit ${i}`);
  }
  assert.equal(memo.size, 1);
  assert.match(memo.get("prj_A\u0000spec/auth").body, /^Edit 999:/);
  // Another project's pages are kept apart, under their own keys.
  L.backlinks([{ slug: "spec/auth", body: "[[spec/api]]" }], "spec/api", memo, "prj_B");
  assert.equal(memo.size, 2);
  // Archived: let go. Gone from the project: let go. The other project's stays.
  L.backlinks([{ ...base, body: "[[spec/api]]", archived: true }], "spec/api", memo, "prj_A");
  assert.deepEqual([...memo.keys()], ["prj_B\u0000spec/auth"]);
  L.backlinks([], "spec/api", memo, "prj_B");
  assert.equal(memo.size, 0);
});

test("linkify: URLs, pictures, embeds, tables and nested links are never corrupted", () => {
  const known = (s) => ({ a: "Alpha", "notes-": "Old notes" })[s] ?? null;
  // A wiki link inside a web address or a picture's source is part of it, never a link of its own.
  assert.equal(L.linkify("[x](https://h/[[a]])", "p", "P", known), "[x](https://h/[[a]])");
  assert.equal(L.linkify("![pic](pill-wiki-asset://x/[[a]])", "p", "P", known), "![pic](pill-wiki-asset://x/[[a]])");
  assert.equal(L.linkify("![see [[a]]](logo.png)", "p", "P", known), "![see [[a]]](logo.png)");
  // A link's words holding a wiki link: one link, never one inside another.
  assert.equal(L.linkify("[see [[a]]](https://x)", "p", "P", known), "[see [[a]]](https://x)");
  assert.equal(L.linkify("[see [[a]]](a)", "p", "P", known), "[see [[a]]](#/p/P/wiki/a)");
  // `![[a]]`, an embed as other wikis write it: a link, never a broken picture.
  assert.equal(L.linkify("Embed ![[a]] here", "p", "P", known), "Embed [Alpha](#/p/P/wiki/a) here");
  assert.equal(L.linkify("Not \\![[a]]", "p", "P", known), "Not \\![Alpha](#/p/P/wiki/a)");
  // In a table: `\|` bars in the words stay escaped, so the cell is never split.
  const row = L.linkify("| [[a\\|b\\|c]] | two |", "p", "P", known);
  assert.equal(row, "| [b\\|c](#/p/P/wiki/a) | two |");
  assert.equal(row.split(/(?<!\\)\|/).length, 4, "three bars, two cells");
  assert.deepEqual(links("| [[a\\|b\\|c]] |"), [["a", null, "b|c", "wikilink"]]);
  // A title with a bar is escaped too.
  assert.equal(L.linkify("[[x]]", "p", "P", () => "A | B"), "[A \\| B](#/p/P/wiki/x)");
  // A page made under the old rule, its name ending in a dash, is a link; a new page is never offered at such a slug.
  assert.equal(L.linkify("[[notes-]]", "p", "P", known), "[Old notes](#/p/P/wiki/notes-)");
  assert.deepEqual(L.wikiTarget("notes-#x", "p"), { slug: "notes-", heading: "x" });
  assert.deepEqual(L.hrefTarget("#/p/P/wiki/notes-"), { kind: "page", scope: { kind: "project", project: "P" }, slug: "notes-", heading: null });
  assert.equal(L.wikiTarget("-notes", "p"), null);
  assert.equal(L.wikiTarget("a..b", "p"), null);
});

// ------------------------------------------------------------------ hostile pages

/** How long a call takes, in milliseconds: the best of five, so warming up or one slow moment on a shared machine is not a fault. */
function timed(fn) {
  let best = Infinity;
  for (let k = 0; k < 5; k++) {
    const t = performance.now();
    fn();
    best = Math.min(best, performance.now() - t);
  }
  return best;
}

const KIB128 = 128 << 10;
const fill = (unit) => unit.repeat(Math.ceil(KIB128 / unit.length)).slice(0, KIB128);
/** Pages written to make a parser read the same text over and over: each 128 KiB. */
const HOSTILE = {
  brackets: fill("["),
  doubleBrackets: fill("[["),
  linkOpeners: fill("[a]("),
  wikiOpeners: fill("[[a|"),
  pictures: fill("!["),
  escapes: fill("\\["),
  backticks: (() => {
    let s = "";
    for (let n = 1; s.length < KIB128; n++) s += "`".repeat(n) + " x ";
    return s.slice(0, KIB128);
  })(),
  ticksAndBreaks: fill("` \n"),
  fences: fill("```\n"),
  quotedFences: fill("> ```\n"),
  crs: `${fill("\r")}x`,
  spaces: `${fill(" ")}x`,
  newlines: fill("\n"),
  callouts: fill("> [!NOTE]" + " ".repeat(64) + "x\n```\n"),
  calloutSpaces: `> [!NOTE]${fill(" ")}x`,
  keyLeading: `${fill(" ")}name: x`,
  keySpaces: `name${fill(" ")}x`,
  swatchLine: `Ink${fill(" ")}#fff x`,
  swatchColons: `Ink${fill(":")}x`,
  swatchRgb: fill("rgb(1 2 3 "),
  swatchHex: fill("#ffff "),
  accTitle: `accTitle${fill(" ")}`,
  frontMatter: `---\n${fill("---\n")}`,
  comments: fill("%%\n"),
  galleryLine: `![a](${fill("x")}`,
  galleryQuotes: `![a](x ${fill('"')}`,
  diagram: fill("img"),
  diagramSpaces: `img${fill(" ")}`,
  shapeData: fill("A@{ "),
  shapeBraces: `A@{${fill("{")}`,
  properties: fill("properties "),
  /** Callouts nested one inside the next, each a level deeper (`> [!NOTE]`, `> > [!NOTE]`, …), 350+ deep. */
  nestedCallouts: nested(),
};

/** `> [!NOTE] x`, `> > [!NOTE] x`, … until 128 KiB: a callout in a callout, as deep as the text allows. */
function nested() {
  let s = "";
  for (let k = 1; s.length < KIB128; k++) s += `${"> ".repeat(k)}[!NOTE] level ${k}\n`;
  return s.slice(0, KIB128);
}

/** A page's words walked as `Pieces` draws them: every callout's body cut again, one level deeper. How many pieces. */
const walk = (text, depth = 0) => {
  let n = 0;
  for (const p of S.split(text, { wiki: true, calloutDepth: depth })) {
    n++;
    if (p.kind === "callout") n += walk(p.body, depth + 1);
  }
  return n;
};

test("a page written to stall the app: every parser reads 128 KiB in under 100 ms", () => {
  const parsers = {
    linkify: (t) => L.linkify(t, "spec/api", "prj_X", () => "T"),
    backlinks: (t) => L.backlinks([{ slug: "a", body: t }], "spec/api"),
    codeRanges: (t) => C.codeRanges(t),
    split: (t) => S.split(t, { wiki: true }),
    pieces: (t) => walk(t),
    callouts: (t) => S.callouts(t),
    parsePalette: (t) => B.parsePalette(t),
    parseTypography: (t) => B.parseTypography(t),
    parseGallery: (t) => B.parseGallery(t),
    diagramTitle: (t) => D.diagramTitle(t),
    refusal: (t) => D.refusal(t),
  };
  const slow = [];
  for (const [name, parse] of Object.entries(parsers)) {
    for (const [kind, text] of Object.entries(HOSTILE)) {
      assert.ok(text.length >= KIB128 && text.length <= KIB128 + 64, `${kind}: ${text.length}`);
      const ms = timed(() => parse(text));
      if (ms >= 100) slow.push(`${name} on ${kind}: ${ms.toFixed(1)} ms`);
    }
  }
  assert.deepEqual(slow, []);
});

test("code spans: one pass finds exactly what the record's scan finds", () => {
  // The record's own scan (`pill_proto::wiki::code_spans`), as the app had it, to compare against.
  const blankAfter = (text, from) => {
    for (let i = from; i < text.length && text[i] !== "\n"; i++) if (!" \t\r".includes(text[i])) return false;
    return true;
  };
  const record = (text) => {
    const out = [];
    const run = (from) => {
      let n = 0;
      while (text[from + n] === "`") n++;
      return n;
    };
    let i = 0;
    while (i < text.length) {
      if (text[i] !== "`") {
        i++;
        continue;
      }
      const n = run(i);
      let j = i + n;
      let closed = -1;
      while (j < text.length) {
        if (text[j] === "`") {
          const m = run(j);
          if (m === n) {
            closed = j + m;
            break;
          }
          j += m;
        } else if (text[j] === "\n" && blankAfter(text, j + 1)) break;
        else j++;
      }
      if (closed >= 0) {
        out.push([i, closed]);
        i = closed;
      } else i += n;
    }
    return out;
  };
  let seed = 7;
  const rand = (n) => ((seed = (seed * 1103515245 + 12345) % 2147483648), seed % n);
  const bits = ["`", "``", "```", "a", " ", "\n", "\n\n", "\n \n", "\r"];
  for (let k = 0; k < 3000; k++) {
    let t = "";
    for (let n = rand(40); n > 0; n--) t += bits[rand(bits.length)];
    assert.deepEqual(C.codeSpans(t), record(t), JSON.stringify(t));
  }
  assert.deepEqual(C.codeSpans("a `b` ``c`` `d\n\ne`"), [[2, 5], [6, 11]]);
  // The wiki's links module still offers them, now from md/.
  assert.deepEqual(L.codeSpans("x `y` z"), C.codeSpans("x `y` z"));
  assert.deepEqual(L.fencedBlocks("```\na\n```\n"), [[0, 10]]);
});

/**
 * The guard's own sweep, just under the most a diagram may run to: at 128 KiB `refusal` says "too long" before any
 * pattern runs, so the sweep above never reaches them (Review 3, P1-1). Each must be read in full, and at once.
 */
test("refusal: diagrams written to stall the guard, just under the most a diagram may run to, each read in under 100 ms", () => {
  const N = D.DIAGRAM_MOST - 10;
  /** `head`, then `unit` over and over, to `n` characters. */
  const upTo = (unit, head = "", n = N) => head + unit.repeat(Math.ceil((n - head.length) / unit.length)).slice(0, n - head.length);
  const shapes = {
    propertiesSpaces: "properties" + " ".repeat(49_990),
    detailsTabs: "details" + "\t".repeat(49_990),
    semicolonProperties: "; properties" + " ".repeat(49_980),
    nbspProperties: "\u00a0properties" + "\u00a0".repeat(49_980),
    lineProperties: "participant a\n  properties" + " ".repeat(49_960),
    semicolons: ";".repeat(49_990),
    spaces: " ".repeat(49_990),
    tabs: "\t".repeat(49_990),
    crs: "\r".repeat(49_990),
    lineSeparators: "\u2028".repeat(49_990),
    crProperties: upTo("\rproperties x"),
    lineSeparatorProperties: upTo("\u2028properties x"),
    crSpaces: upTo("\r "),
    propertiesStatements: upTo("; properties "),
    propertiesLines: upTo("properties x\n"),
    detailsWords: upTo("details "),
    semicolonSpaces: upTo("; "),
    shapeData: upTo("A@{ "),
    shapeBraces: upTo("{", "A@{"),
    shapeOpeners: upTo("@{"),
    shapeCloses: upTo("@{}"),
    quotedBraces: upTo('"}', "A@{ "),
    openQuote: upTo("}", 'A@{ "'),
    quotes: upTo('"', "A@{ "),
    singleQuotes: upTo(": '", "A@{ "),
    singleQuoteBraces: upTo("'}", "A@{ x: "),
    apostrophes: upTo(" '", "A@{ "),
    apostropheAfterSpaces: "A@{ x" + " ".repeat(49_980) + "'",
    escapedQuotes: upTo('\\"', 'A@{ "'),
    splitLines: upTo("\n  ht", "A@{ label: |-"),
    blankLines: upTo("\n" + " ".repeat(40), "A@{ label: |-"),
    imgSpaces: "A@{ img" + " ".repeat(49_980),
    tagSpaces: "A@{ {" + " ".repeat(49_980),
    schemes: upTo("http:"),
    urls: upTo("url "),
    data: upTo("data:"),
    entities: upTo("&"),
    tags: upTo("<"),
    // #4622 Minor 1: the rule with no tail, its starts (`end`, `}`, `%`) over and over, each with whitespace after it.
    ends: upTo("end "),
    endNbsp: upTo("end\u00a0"),
    braces: upTo("} "),
    percents: upTo("%"),
    endProperties: upTo("end properties"),
    braceSpaces: "}" + " ".repeat(49_980),
    // Review 1 of S4, P2-2: the rule's tail (a participant and its colon), over and over and long, never closed.
    endDetailsWords: upTo("end details x "),
    braceDetailsLong: "} details " + "x".repeat(49_970),
    percentDetailsSpaces: "%details x" + " ".repeat(49_970),
    endPropertiesParticipants: upTo("end properties a}properties b%details c "),
    // Review 2 of S4, Minor 1: a participant of many words, over and over and long, never closed by a colon.
    endDetailsTwoWords: upTo("end details Web App "),
    braceDetailsSpaces: "} details" + " ".repeat(49_970),
    percentDetailsWords: "%details " + "x ".repeat(24_980),
    // #4622 Minor 2: a shape's data of many short lines, each joined to the next only once its break is gone.
    splitShapeLines: upTo("\n  rows:2 file: x ht", "A@{ label: |-"),
    // Every page written to stall a parser, cut to just under the limit.
    ...Object.fromEntries(Object.entries(HOSTILE).map(([k, v]) => [`hostile ${k}`, v.slice(0, N)])),
  };
  const slow = [];
  for (const [kind, text] of Object.entries(shapes)) {
    assert.ok(text.length <= D.DIAGRAM_MOST, `${kind}: ${text.length}`);
    // Read in full: never cut short as too long.
    assert.notEqual(D.refusal(text), "too long", kind);
    const ms = timed(() => D.refusal(text));
    if (ms >= 100) slow.push(`${kind}: ${ms.toFixed(1)} ms`);
  }
  assert.deepEqual(slow, []);
});

// ------------------------------------------------------------------ diagrams

test("diagrams: what plainly reaches elsewhere is refused before Mermaid sees it (defence in depth), everyday diagrams drawn", () => {
  const ok = {
    flowchart: "flowchart TD\n  A[Start] --> B{Ready?}\n  B -- yes --> C((Go))\n  B -. no .-> D>Wait]\n  C ==> E[(Store)]\n  %% a comment\n  click A callback\n  classDef hot fill:#f96,stroke:#333\n  class A hot\n  style B fill:#fff,stroke-width:2px",
    graph: "graph LR; A-->B; B---C",
    sequence: "sequenceDiagram\n  autonumber\n  Alice->>+Bob: Hello Bob<br>how are you?\n  Bob-->>-Alice: Fine\n  Note right of Bob: Thinks\n  loop Every minute\n    Bob-)Alice: ping\n  end",
    state: "stateDiagram-v2\n  [*] --> Still\n  Still --> Moving : push\n  Moving --> [*]\n  state Fork <<fork>>",
    class: "classDiagram\n  class Animal {\n    <<interface>>\n    +String name\n    +eat(food) bool\n  }\n  Animal <|-- Duck\n  Duck *-- Egg : lays\n  List~int~ o-- Duck",
    er: 'erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  ORDER ||--|{ LINE-ITEM : contains\n  CUSTOMER { string name "the name" }',
    gantt: "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section A\n  Task one :a1, 2026-01-01, 30d\n  Task two :after a1, 20d",
    mindmap: "mindmap\n  root((Topic))\n    One\n      Two\n    Three",
    timeline: "timeline\n  title History\n  2024 : Start\n  2025 : Growth : More",
    pie: 'pie title Pets\n  "Dogs" : 386\n  "Cats" : 85',
    shapes: 'flowchart LR\n  A@{ shape: rounded, label: "Round" }\n  B@{ shape: cyl }\n  e1@{ animate: true }\n  A e1@--> B',
    elk: "---\nconfig:\n  layout: elk\n---\nflowchart TD\n  A --> B",
    init: '%%{init: {"theme": "dark", "flowchart": {"htmlLabels": true}}}%%\nflowchart TD\n  A --> B',
    words: "flowchart TD\n  A[Upload the image] --> B[Images are fine] --> C[data is ok] --> D[a < b and c > d]",
    // Review 1 of S4, P2-2: `details` or `properties` after `end`, `}` or `%` in everyday words, with no participant
    // and colon after it as a statement has.
    frontEndDetails: "flowchart TD\n  A[Front-end details panel] --> B",
    endDetailsNote: "sequenceDiagram\n  participant A\n  Note over A: At the end details are sent",
    percentDetails: "flowchart TD\n  A[100% details shown] --> B",
    braceDetails: "classDiagram\n  Order : {id} details list",
    // Review 1 of S4, Minor 9: a multi-line label whose first line ends in `profile:` and whose next is a path.
    multiLineProfilePath: "flowchart TD\n  A@{\n    shape: rect\n    label: |-\n      user profile:\n      /settings/account\n  }",
    // Everyday engineering diagrams (Review 2, Minor 1): a protocol's name before a message's colon, a method ending in
    // `Url`, a member called `img`, `&` between nodes, everyday entities.
    subscribe: "sequenceDiagram\n  Client->>WS: subscribe\n  WS-->>Client: ack",
    getItems: "sequenceDiagram\n  Client->>HTTP: GET /items\n  HTTP-->>Client: 200 OK",
    classMembers: "classDiagram\n  class Avatar {\n    +img: Image\n    +getUrl() String\n  }",
    ampersand: "flowchart TD\nA-->B&C;",
    entities: "flowchart TD\n  A[a &lt; b &amp;&amp; c &gt; d] --> B[&quot;q&quot;]",
    tabs: "flowchart TD\n\tA --> B\n\tB --> C",
    // Words that only look like a participant's data, or a quote: not a statement's first word, an apostrophe.
    detailsInMessage: "sequenceDiagram\n  A->>B: details: see the notes\n  Note over A: properties of x: y",
    apostrophe: "flowchart TD\n  A@{ shape: rounded, label: Don't stop }\n  A-->B&C",
    quotedShape: 'flowchart TD\n  A@{ shape: rounded, label: "a } b" }\n  A-->B',
    multiLineShape: "flowchart TD\n  A@{\n    shape: rounded\n    label: Two words\n  }\n  A-->B",
    // #4622 Minor 2: a multi-line shape whose label holds a colon after a word that ends like a scheme, written whole on
    // its line: drawn, as the same label on one line is.
    multiLineConfigLabel: 'flowchart TD\n  A@{\n    shape: doc\n    label: "Config file: app.yml"\n  }\n  A-->B',
    multiLineRows: 'flowchart TD\n  A@{\n    shape: rect\n    label: "Rows:2"\n  }',
    multiLineProfile: 'flowchart TD\n  A@{\n    shape: rect\n    label: "User profile: settings"\n  }',
    multiLineCrlf: 'flowchart TD\r\n  A@{\r\n    shape: doc\r\n    label: "Config file: app.yml"\r\n  }',
    // A block's `end` and a later `details` that is no statement: words in a message, a backend's name.
    endThenWords: "sequenceDiagram\n  loop Every minute\n    A->>B: ping\n  end\n  A->>B: see details: below\n  Note over A: backend properties",
  };
  for (const [kind, src] of Object.entries(ok)) assert.equal(D.refusal(src), null, kind);
  const refused = {
    picture: 'flowchart TD\n  A@{ img: "https://example.invalid/p.png", label: "x", h: 40 }',
    pictureQuoted: "flowchart TD\n  A@{ \"img\" : \"/p.png\" }",
    pictureSingle: "flowchart TD\n  A@{ 'img':'/p.png' }",
    pictureCase: "flowchart TD\n  A@{ IMG : x.png }",
    themeCss: '%%{init: {"themeCSS": "@import url(https://example.invalid/a.css);"}}%%\nflowchart TD\n  A-->B',
    fontFace: '%%{init: {"themeCSS": "@font-face{font-family:x;src:local(x)}"}}%%\ngraph TD; A-->B',
    styleUrl: "flowchart TD\n  A-->B\n  style A fill:url(#x),background:url( /a.png )",
    imageSet: "flowchart TD\n  classDef x background:image-set('a.png' 1x)\n  A-->B",
    https: 'flowchart TD\n  click A "HTTPS://example.invalid"',
    httpNoSlashes: "flowchart TD\n  click A http:example.invalid",
    protocolRelative: "flowchart TD\n  A[//example.invalid/x]",
    backslashes: "flowchart TD\n  A[\\\\example.invalid\\x]",
    cssEscape: "flowchart TD\n  style A background:\\75 rl(x)",
    entity: "flowchart TD\n  A[&#104;ttps&colon;x]",
    namedEntity: "flowchart TD\n  A[a&sol;&sol;b]",
    dataUri: "flowchart TD\n  A[data:image/png;base64,AAAA]",
    imageTag: 'flowchart TD\n  A["<image href=x>"]',
    imgTag: "sequenceDiagram\n  A->>B: <img src=x>",
    foreignObject: "flowchart TD\n  A[<foreignObject>x</foreignObject>]",
    svgUse: "flowchart TD\n  A[<use href=x />]",
    xlink: "flowchart TD\n  A[xlink:href]",
    tooLong: `graph TD\n${"  A-->B\n".repeat(8000)}`,
    // Review 2's live bypasses: a participant's icon Mermaid decodes itself, and a YAML alias building an `img` key.
    participantIcon: 'sequenceDiagram\nparticipant A\nproperties A: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    participantIconEscaped: 'sequenceDiagram\nparticipant A\nproperties A: {"icon": "h%74tps:example.invalid/p.png"}',
    yamlAlias: 'flowchart TD\nA@{ label: &k img, *k : "ht\ttps:example.invalid/p.png" }',
    details: "sequenceDiagram\nparticipant A\ndetails A: x",
    yamlTag: "flowchart TD\nA@{ !!str img : x }",
    yamlComplexKey: "flowchart TD\nA@{ ? img\n : x }",
    nestedShape: 'flowchart TD\nA@{ label: {a: 1}, img: "/p.png" }',
    urlEntity: "flowchart TD\n  A[x&colon;y]",
    // Review 3, Minor 1: `;` is a line break to Mermaid, and any whitespace but a line break may come first.
    semicolonProperties: 'sequenceDiagram\nparticipant A;properties A: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    semicolonSpaceDetails: "sequenceDiagram\nparticipant A; \tdetails A: x",
    nbspProperties: 'sequenceDiagram\nparticipant A\n\u00a0properties A: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    nbspSemicolonDetails: "sequenceDiagram\nparticipant A;\u00a0\u2003details A: x",
    // A lone `\r` is a line break to Mermaid; U+2028 is whitespace it skips.
    crProperties: "sequenceDiagram\rparticipant A\rproperties A: x",
    crlfDetails: "sequenceDiagram\r\nparticipant A\r\n details A: x",
    lineSeparatorProperties: "sequenceDiagram\nparticipant A\n\u2028properties A: x",
    // A quoted `}` is data to Mermaid's lexer, not the shape's end: what follows it is still read.
    quotedBrace: 'flowchart TD\nA@{\n  label: "}"\n  img: |-\n    ht\n    tps:example.invalid/p.png\n}',
    singleQuotedBrace: "flowchart TD\nA@{ label: '}', img: x }",
    quotedBraceAnchor: 'flowchart TD\nA@{ label: "}", x: &k y }',
    // A scheme split by a line break, which the URL parser would join.
    splitScheme: "flowchart TD\nA@{\n  label: |-\n    ht\n    tps:example.invalid/p.png\n}",
    splitSchemeCrlf: "flowchart TD\r\nA@{\r\n  label: |-\r\n    htt\r\n    p:example.invalid/p.png\r\n}",
    // #4622 Minor 2: still refused, the break inside the scheme or just after its colon, and an indentation indicator.
    splitAfterColon: "flowchart TD\nA@{\n  label: |-\n    https:\n    example.invalid/p.png\n}",
    splitIndicator: "flowchart TD\nA@{ label: |1\n  ht\n  tps:example.invalid/p.png\n}",
    splitFile: "flowchart TD\nA@{\n  label: |-\n    fi\n    le:/etc/x\n}",
    splitFileIndicator: "flowchart TD\nA@{ label: |1\n  fi\n  le:/etc/x\n}",
    splitJavascript: "flowchart TD\nA@{\n  label: |-\n    java\n    script:x\n}",
    // #4622 Minor 1: a participant's properties after a block's `end`, `accDescr {…}`'s brace, or a `%%{…}%%` directive.
    endProperties: 'sequenceDiagram\nparticipant A\nloop x\nA->>A: hi\nend properties A: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    optEndDetails: "sequenceDiagram\nparticipant A\nopt x\nA->>A: hi\nend details A: x",
    boxEndProperties: "sequenceDiagram\nbox Aqua G\nparticipant A\nend properties A: x",
    endEndProperties: "sequenceDiagram\nparticipant A\nloop x\nrect rgb(0,0,0)\nA->>A: hi\nend end properties A: x",
    endNbspProperties: "sequenceDiagram\nparticipant A\ncritical x\nA->>A: hi\nend\u00a0properties A: x",
    endLineSeparatorDetails: "sequenceDiagram\nparticipant A\nbreak x\nA->>A: hi\nend\u2028details A: x",
    endUpperCase: "sequenceDiagram\nparticipant A\nPAR x\nA->>A: hi\nEND PROPERTIES A: x",
    accDescrProperties: 'sequenceDiagram\nparticipant A\naccDescr { d } properties A: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    accDescrTight: "sequenceDiagram\nparticipant A\naccDescr { d }properties A: x",
    directiveProperties: 'sequenceDiagram\nparticipant A\n%%{init: {}}%% properties A: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    directiveTight: "sequenceDiagram\nparticipant A\n%%{wrap}%%properties A: x",
    // Review 2 of S4, Minor 1: a participant whose name is two words.
    endTwoWords: 'sequenceDiagram\nparticipant Alice Smith\nloop x\nAlice Smith->>Alice Smith: hi\nend properties Alice Smith: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    accDescrTwoWords: 'sequenceDiagram\nparticipant Web App\naccDescr { d } properties Web App: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
    directiveTwoWords: "sequenceDiagram\nparticipant Web App\n%%{init: {}}%% details Web App: x",
    // Review 1 of S4c, P2-1: a one-word name longer than 80 characters (Mermaid's names have no cap).
    endLongWord: `end properties ${"n".repeat(81)}: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}`,
    accDescrLongWord: `accDescr { d } properties ${"n".repeat(81)}: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}`,
    directiveLongWord: `%%{init: {}}%% details ${"n".repeat(81)}: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}`,
  };
  for (const [kind, src] of Object.entries(refused)) assert.notEqual(D.refusal(src), null, kind);
  assert.equal(D.refusal(refused.participantIcon), "a participant's properties");
  assert.equal(D.refusal(refused.yamlAlias), "a YAML anchor");
  for (const k of ["semicolonProperties", "semicolonSpaceDetails", "nbspProperties", "nbspSemicolonDetails", "crProperties", "crlfDetails", "lineSeparatorProperties"]) assert.equal(D.refusal(refused[k]), "a participant's properties", k);
  assert.equal(D.refusal(refused.quotedBrace), "a picture");
  assert.equal(D.refusal(refused.singleQuotedBrace), "a picture");
  assert.equal(D.refusal(refused.quotedBraceAnchor), "a YAML anchor");
  assert.equal(D.refusal(refused.splitScheme), "an address");
  assert.equal(D.refusal(refused.splitSchemeCrlf), "an address");
  for (const k of ["splitAfterColon", "splitIndicator", "splitFile", "splitFileIndicator", "splitJavascript"]) assert.equal(D.refusal(refused[k]), "an address", k);
  for (const k of ["endProperties", "optEndDetails", "boxEndProperties", "endEndProperties", "endNbspProperties", "endLineSeparatorDetails", "endUpperCase", "accDescrProperties", "accDescrTight", "directiveProperties", "directiveTight", "endTwoWords", "accDescrTwoWords", "directiveTwoWords", "endLongWord", "accDescrLongWord", "directiveLongWord"])
    assert.equal(D.refusal(refused[k]), "a participant's properties", k);
  // Tabs are spaces as Mermaid is given a diagram: no address hides a tab the URL parser drops.
  assert.equal(D.plainSource("A\tB\t\tC"), "A B  C");
  assert.equal(D.plainSource("A\r\nB\rC\nD"), "A\nB\nC\nD");
  assert.doesNotMatch(D.plainSource(refused.yamlAlias), /\t/);
  // A scheme split by a tab (which the URL parser would drop) is split by a space instead: no longer a scheme at all.
  assert.equal(D.plainSource("click A ht\ttps:example.invalid"), "click A ht tps:example.invalid");
  // Every setting a diagram could use to bring back HTML labels or restyle itself is locked, Mermaid's own too.
  for (const k of ["secure", "securityLevel", "startOnLoad", "maxTextSize", "suppressErrorRendering", "maxEdges", "limits", "measurer", "deterministic", "idPrefix", "output", "linkSchemes", "imageLabels", "htmlLabels", "flowchart", "sequence", "class", "state", "er", "gantt", "journey", "themeCSS", "themeVariables", "fontFamily", "altFontFamily", "theme", "darkMode", "look", "layout", "groupTitlePosition"])
    assert.ok(D.SECURE.includes(k), k);
});

test("diagrams: a title for whoever cannot see it, read a line at a time", () => {
  assert.equal(D.diagramTitle("flowchart TD\n  accTitle: How a release goes out\n  A-->B"), "How a release goes out");
  assert.equal(D.diagramTitle("flowchart TD\n  accTitle :  Spaced  \n"), "Spaced");
  assert.equal(D.diagramTitle("graph TD; A-->B"), "Flowchart");
  assert.equal(D.diagramTitle("%% c\n\n---\ntitle: x\nconfig:\n  theme: dark\n---\nsequenceDiagram\n  A->>B: hi"), "Sequence diagram");
  assert.equal(D.diagramTitle("  stateDiagram-v2\n"), "State diagram");
  assert.equal(D.diagramTitle("erDiagram"), "Entity relationship diagram");
  assert.equal(D.diagramTitle("whatever"), "Diagram");
  assert.equal(D.diagramTitle(""), "Diagram");
  assert.equal(D.diagramTitle("constructor"), "Diagram");
  for (const [source, title] of Object.entries({ "radar-beta": "Radar chart", kanban: "Kanban board", "treeView-beta": "Tree view", packet: "Packet diagram", "packet-beta": "Packet diagram", "venn-beta": "Venn diagram", eventmodeling: "Event model", "cynefin-beta": "Cynefin diagram", "treemap-beta": "Treemap", "xychart-beta": "XY chart" }))
    assert.equal(D.diagramTitle(`${source}\n  x`), title);
  // Its kind, which its colours go by: past front matter, settings on one line or many, and comments.
  for (const [source, kind] of [
    ["radar-beta\n  axis a", "radar"],
    ["radar-beta:\n  axis a", "radar"],
    ["%%{init: {}}%%\nmindmap\n  root", "mindmap"],
    ["%%{init: {}}%% timeline\n  a : b", "timeline"],
    ["%%{\n  init: {\n    'theme': 'dark'\n  }\n}%%\n%% why\n\ntreemap-beta\n\"a\": 1", "treemap"],
    ["---\ntitle: mindmap\n---\n  Kanban\n", "kanban"],
    ["stateDiagram-v2", "statediagram-v2"],
    ["%%{init: {", ""],
    // A comment or a quote ends its first word, as a space does.
    ["radar-beta%% note\n  axis a", "radar"],
    ["mindmap%%{init: {}}%%\n  root", "mindmap"],
    ['treemap-beta"Work"\n  "a": 1', "treemap"],
    ["sequenceDiagram\r\n  A->>B: hi", "sequencediagram"],
    // Settings after settings on one line; ones never closed are a comment, but closed further down are still settings.
    ["%%{init: {}}%%%%{wrap}%% %%{init: {}}%% radar-beta\n  axis a", "radar"],
    ["%%{init: {\nmindmap\n  root", "mindmap"],
    ["%%{init: {}}%%\n%%{wrap\nradar-beta", "radar"],
    ["%%{init: {\nmindmap\n}}%%\nradar-beta", "radar"],
    // Front matter ends where it began, as far in: a `---` further in is its words. With none so far in, one with no indent.
    ["---\ntitle: |\n  a\n  ---\n  gantt\n---\nradar-beta", "radar"],
    ["  ---\n  title: x\n  ---\n  kanban", "kanban"],
    ["  ---\n  title: x\n---\nkanban", "kanban"],
    ["\ufeff---\r\ntitle: x\r\n---\r\npacket\r\n", "packet"],
    ["---\ntitle: x\nradar-beta", ""],
    ["", ""],
  ])
    assert.equal(D.diagramKind(source), kind, source);
  // Read once: the longest a diagram may be, of nothing but what is passed over.
  for (const unit of ["%%{init", "%%{init\n", "%%{a}%%", "%%{a}%%\n", "%%\n", "---\n", " ---\n", " \n", "a%"]) {
    const long = unit.repeat(Math.floor(D.DIAGRAM_MOST / unit.length));
    const at = performance.now();
    D.diagramKind(long);
    assert.ok(performance.now() - at < 100, `${JSON.stringify(unit)}: ${Math.round(performance.now() - at)} ms`);
  }
});

test("diagrams: stylesheet text cleaned of anything that loads, and held still under reduced motion", () => {
  const css = "@import url(https://x/a.css); @font-face{font-family:x;src:url(https://x/f.woff)} .a{fill:url(#grad);background:url( 'https://x/p.png' )} .e{animation:dash 50s linear infinite;stroke-dasharray:9,5} .b{background:\\75 rl(x)}";
  const clean = D.cleanCss(css, false);
  assert.doesNotMatch(clean, /@import|@font-face|https:|\\/i);
  assert.match(clean, /url\(#grad\)/, "a url to the drawing's own gradient stays");
  assert.match(clean, /animation:dash/, "motion stays when it is not asked to stop");
  const still = D.cleanCss(css, true);
  assert.doesNotMatch(still, /animation|transition/);
  assert.match(still, /stroke-dasharray:9,5/);
});

// ------------------------------------------------------------------ blocks and callouts

test("split for a wiki: its own blocks, charts as in a reply, and no Play", () => {
  const text = [
    "Intro",
    "```mermaid",
    "graph TD; A-->B",
    "```",
    "```palette",
    "Ink #121311",
    "```",
    "```type-scale",
    "Body",
    "size: 16px",
    "```",
    "```gallery",
    `pill-wiki-asset://${WAS}`,
    "```",
    "```sh",
    "rm -rf /",
    "```",
    '```chart\n{"type":"bar","series":[]}\n```',
  ].join("\n");
  const kinds = S.split(text, { wiki: true }).map((p) => p.kind);
  assert.deepEqual(kinds, ["md", "mermaid", "palette", "typography", "gallery", "md", "chart"]);
  // A reply is cut as it always was: its shell block gets Play, the wiki's blocks stay Markdown.
  assert.deepEqual(
    S.split(text).map((p) => p.kind),
    ["md", "run", "chart"],
  );
});

test("callouts: GitHub's five, a title, nested blocks, never in code", () => {
  const text = ["Before", "", "> [!NOTE]", "> Plain note.", "", "> [!warning] Mind the gap", "> Line one", "> ```sh", "> echo hi", "> ```", "", "> just a quote", "", "```", "> [!TIP]", "```", "After"].join("\n");
  const parts = S.split(text, { wiki: true });
  const c = parts.filter((p) => p.kind === "callout");
  assert.equal(c.length, 2);
  assert.deepEqual([c[0].tone, c[0].title, c[0].body], ["note", "Note", "Plain note."]);
  assert.deepEqual([c[1].tone, c[1].title], ["warning", "Mind the gap"]);
  assert.equal(c[1].body, "Line one\n```sh\necho hi\n```");
  // A plain quote and a callout written as code stay Markdown.
  const md = parts.filter((p) => p.kind === "md").map((p) => p.text).join("");
  assert.match(md, /> just a quote/);
  assert.match(md, /```\n> \[!TIP\]\n```/);
  for (const t of ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"]) {
    assert.equal(S.callouts(`> [!${t}]\n> x`)[0].tone, t.toLowerCase());
  }
  // A mark inside a quote already open is not a callout.
  assert.equal(S.callouts("> quote\n> [!NOTE]\n> x").filter((p) => p.kind === "callout").length, 0);
  // A title is kept as written, Markdown and all, for the page to draw (its links already made the app's).
  assert.equal(S.callouts("> [!TIP]   See [Alpha](#/p/P/wiki/a)  \n> body")[0].title, "See [Alpha](#/p/P/wiki/a)");
  assert.equal(S.callouts("> [!TIP]\t\n> body")[0].title, "Tip");
});

test("callouts nested hundreds deep: cut out only four deep, the rest a quote, the whole page walked in under 100 ms", () => {
  const text = HOSTILE.nestedCallouts;
  assert.ok(text.split("\n").length > 350, "350+ levels");
  const ms = timed(() => walk(text));
  assert.ok(ms < 100, `${ms.toFixed(1)} ms`);
  // Down the chain: a callout in each of the first four levels, then Markdown holding the rest.
  let body = text;
  for (let depth = 0; depth < S.CALLOUT_DEPTH_MOST; depth++) {
    const c = S.split(body, { wiki: true, calloutDepth: depth }).filter((p) => p.kind === "callout");
    assert.equal(c.length, 1, `depth ${depth}`);
    assert.equal(c[0].title, `level ${depth + 1}`);
    body = c[0].body;
  }
  const deepest = S.split(body, { wiki: true, calloutDepth: S.CALLOUT_DEPTH_MOST });
  assert.deepEqual(deepest.map((p) => p.kind), ["md"]);
  assert.match(deepest[0].text, /^> \[!NOTE\] level 5\n> > \[!NOTE\] level 6/);
  // A reply is never cut into callouts, and a shallow page is cut as before.
  assert.deepEqual(S.split("> [!NOTE]\n> > [!TIP]\n> > x").map((p) => p.kind), ["md"]);
  const two = S.split("> [!NOTE]\n> > [!TIP]\n> > x", { wiki: true });
  assert.equal(S.split(two[0].body, { wiki: true, calloutDepth: 1 })[0].tone, "tip");
});

// ------------------------------------------------------------------ the diagram frame

test("diagram frame: its own policy blocks every load and runs only its own nonced scripts, Mermaid inline with nothing to end it, only its own messages read", async () => {
  const nonce = F.frameToken();
  const policy = F.framePolicy(nonce);
  for (const d of ["default-src 'none'", `script-src 'nonce-${nonce}'`, "img-src data:", "font-src 'none'", "connect-src 'none'", "frame-src 'none'", "worker-src 'none'", "object-src 'none'", "base-uri 'none'", "form-action 'none'"])
    assert.ok(policy.split("; ").includes(d), d);
  assert.doesNotMatch(policy, /https?:|\*|'self'|blob:|unsafe-eval/);
  // No script runs but the two with the nonce: no `onerror=`, no `<script>` put in the page.
  assert.doesNotMatch(policy.split("; ").find((d) => d.startsWith("script-src")), /unsafe-inline|unsafe-hashes|strict-dynamic/);
  // A nonce is 128 bits as hex, or nothing: never text that could end the policy or the attribute.
  for (const bad of ["", "abc", `${nonce}'`, `${nonce}" onload="x`, nonce.toUpperCase()]) assert.throws(() => F.framePolicy(bad), bad);
  assert.throws(() => F.framePage("x", "t0k", "nope"));
  assert.match(F.FRAME_STYLE, /width:1200px;height:800px/);
  assert.match(F.FRAME_STYLE, /visibility:hidden/);

  // Nothing in a script ends its element early.
  assert.equal(F.inlineScript('a = "</script>"; b = /x<\\/SCRIPT/; // </Script'), 'a = "<\\/script>"; b = /x<\\/SCRIPT/; // <\\/Script');
  assert.throws(() => F.inlineScript("x = '<!--'; y = '<script>'"));

  // Mermaid's own bundle, as the frame is given it: its policy before any script, exactly two scripts (Mermaid, then
  // the bridge), and none of the bundle able to end its element or load a module.
  const { readFileSync } = await import("node:fs");
  const bundle = readFileSync(new URL("../node_modules/mermaid/dist/mermaid.min.js", import.meta.url), "utf8");
  assert.doesNotMatch(bundle, /\bimport\(|\beval\(|new Function|importScripts/);
  const page = F.framePage(bundle, "t0k", nonce);
  assert.ok(page.includes(`content="${policy}"`));
  assert.ok(page.indexOf('http-equiv="Content-Security-Policy"') < page.indexOf("<script"));
  // Exactly two scripts, each with the frame's nonce (Mermaid, then the bridge), and none without.
  assert.equal(page.match(/<script\b/gi).length, 2);
  assert.equal(page.split(`<script nonce="${nonce}">`).length - 1, 2);
  assert.equal(page.match(/<\/script>/gi).length, 2);
  assert.ok(page.indexOf(`<script nonce="${nonce}">`) < page.indexOf("globalThis"), "Mermaid's bundle first");
  // The bridge: diagrams in and drawings out over its own port, handed over with `ready`; `leave` said as it goes.
  const bridge = page.slice(page.lastIndexOf(`<script nonce="${nonce}">`));
  assert.match(bridge, /new MessageChannel\(\)/);
  assert.match(bridge, /say\(\{ token, t: "ready", ok: true \}, "\*", \[line\.port2\]\)/);
  assert.match(bridge, /addEventListener\("pagehide", leave\)/);
  assert.match(bridge, /addEventListener\("beforeunload", leave\)/);
  assert.doesNotMatch(bridge, /say\(\{ token, t: "drawn"/, "a drawing never goes back on the window");
  assert.notEqual(F.framePage(bundle, "t0k", F.frameToken()), page, "a nonce of each frame's own");
  // Mermaid's script, as the page holds it, sets the `mermaid` the bridge draws with.
  const realm = vm.createContext({ setTimeout, clearTimeout, TextEncoder, TextDecoder, URL, performance, queueMicrotask, structuredClone });
  const first = page.indexOf(`<script nonce="${nonce}">`) + `<script nonce="${nonce}">`.length;
  vm.runInContext(page.slice(first, page.indexOf("</script>", first)), realm);
  for (const f of ["initialize", "render"]) assert.equal(typeof realm.mermaid?.[f], "function", f);
  assert.doesNotMatch(page, /sourceMappingURL/);

  // Messages: only with the frame's token, of a known kind; an SVG too long is no drawing.
  assert.equal(F.readReply({ token: "x", t: "ready", ok: true }, "t0k"), null);
  assert.equal(F.readReply("ready", "t0k"), null);
  assert.deepEqual(F.readReply({ token: "t0k", t: "ready", ok: true }, "t0k"), { t: "ready", ok: true });
  assert.deepEqual(F.readReply({ token: "t0k", t: "leave" }, "t0k"), { t: "leave" });
  assert.equal(F.readReply({ token: "x", t: "leave" }, "t0k"), null);
  assert.deepEqual(F.readReply({ token: "t0k", t: "drawn", id: "a", ok: true, svg: "<svg/>", csp: ["img-src x", 3] }, "t0k"), { t: "drawn", id: "a", ok: true, svg: "<svg/>", csp: ["img-src x"] });
  assert.deepEqual(F.readReply({ token: "t0k", t: "drawn", id: "a", ok: true, svg: "x".repeat(F.SVG_MOST + 1) }, "t0k"), { t: "drawn", id: "a", ok: false, why: "", csp: [] });
  assert.equal(F.readReply({ token: "t0k", t: "drawn", ok: true, svg: "<svg/>" }, "t0k"), null);
  assert.match(F.frameToken(), /^[0-9a-f]{32}$/);
  assert.notEqual(F.frameToken(), F.frameToken());
});

test("sandbox host page: a frame loads it by address on a channel of its own and is handed its page once, only by that frame", async () => {
  const ch = "cd".repeat(16);
  assert.equal(SF.FRAME_PATH, "/sandbox/frame.html");
  assert.equal(SF.frameSrc(ch), `/sandbox/frame.html#${ch}`);
  assert.equal(SF.frameSrc("ab".repeat(12)), `/sandbox/frame.html#${"ab".repeat(12)}`, "an html-view's 96-bit token");
  // A channel is random bits as hex, or nothing: never text that could leave the fragment.
  for (const bad of ["", "ab", "AB".repeat(12), `${ch}'`, `${ch}?x`, "ab".repeat(33), "zz".repeat(12)]) assert.throws(() => SF.frameSrc(bad), bad);
  assert.equal(SF.readyOn({ type: "pill-frame-ready", channel: ch }, ch), true);
  for (const no of [null, "ready", { type: "pill-frame-ready" }, { type: "pill-frame-ready", channel: "ef".repeat(16) }, { type: "pill-frame-doc", channel: ch }]) assert.equal(SF.readyOn(no, ch), false, JSON.stringify(no));
  assert.deepEqual(SF.docMessage(ch, "<p>x</p>"), { type: "pill-frame-doc", channel: ch, html: "<p>x</p>" });

  // Handed only to its own frame's window, on its own channel, once; and never once stopped.
  const listeners = new Set();
  const ear = { addEventListener: (_, f) => listeners.add(f), removeEventListener: (_, f) => listeners.delete(f) };
  const sent = [];
  const win = { postMessage: (m, origin) => sent.push([m, origin]) };
  const el = { contentWindow: win };
  const fire = (source, data) => [...listeners].forEach((f) => f({ source, data }));
  let handed = 0;
  SF.handDoc(el, ch, "<p>page</p>", ear, () => handed++);
  fire({ postMessage() {} }, { type: "pill-frame-ready", channel: ch });
  fire(null, { type: "pill-frame-ready", channel: ch });
  fire(win, { type: "pill-frame-ready", channel: "ef".repeat(16) });
  fire(win, { type: "pill-frame-doc", channel: ch, html: "x" });
  assert.deepEqual(sent, [], "nothing handed to another window, another channel or another kind of message");
  assert.equal(handed, 0, "not started until its own frame says it is ready");
  fire(win, { type: "pill-frame-ready", channel: ch });
  assert.deepEqual(sent, [[{ type: "pill-frame-doc", channel: ch, html: "<p>page</p>" }, "*"]]);
  assert.equal(handed, 1, "the view is told its frame started (its start clock stops)");
  fire(win, { type: "pill-frame-ready", channel: ch });
  assert.equal(sent.length, 1, "handed once");
  assert.equal(handed, 1);
  assert.equal(listeners.size, 0, "nothing heard after");
  const stop = SF.handDoc(el, ch, "<p>late</p>", ear, () => handed++);
  stop();
  fire(win, { type: "pill-frame-ready", channel: ch });
  assert.equal(sent.length, 1, "a frame stopped before it was ready is handed nothing");
  assert.equal(handed, 1, "and never told it started");
  assert.equal(listeners.size, 0);
  // A page given as a function is asked for once, as its own frame says it is ready: what it says is of then.
  let theme = "old";
  let asked = 0;
  SF.handDoc(el, ch, () => (asked++, Promise.resolve(`<p>${theme}</p>`)), ear, () => handed++);
  fire(win, { type: "pill-frame-ready", channel: "ef".repeat(16) });
  assert.equal(asked, 0, "not asked for before the frame is ready");
  theme = "new";
  fire(win, { type: "pill-frame-ready", channel: ch });
  fire(win, { type: "pill-frame-ready", channel: ch });
  await Promise.resolve();
  assert.deepEqual([asked, handed, sent.length, sent.at(-1)[0].html], [1, 2, 2, "<p>new</p>"]);
  // Emptied to about:blank, never to a srcdoc page (which would take the app's policy).
  const attrs = new Map([["srcdoc", "<p>old</p>"]]);
  const frame = { removeAttribute: (n) => attrs.delete(n), src: "/sandbox/frame.html#x" };
  SF.emptyFrame(frame);
  assert.equal(frame.src, "about:blank");
  assert.equal(attrs.has("srcdoc"), false);

  // The host page: one inline script, nothing loaded; it reads its channel as the app writes it, answers only its own
  // parent on it, and writes the first document it is handed, its listener gone first; at the top level, nothing.
  const { readFileSync } = await import("node:fs");
  const host = readFileSync(new URL("../public/sandbox/frame.html", import.meta.url), "utf8");
  assert.equal(host.match(/<script\b/gi).length, 1);
  assert.match(host, /<script>\s*\(\(\) => \{/);
  // Its markup, its comment aside (which names what the page it is handed carries).
  const markup = host.replace(/<!--[\s\S]*?-->/g, "");
  assert.doesNotMatch(markup, /\b(src|href|action)=|<link|<meta http-equiv/);
  const script = host.slice(host.indexOf("<script>"), host.indexOf("</script>"));
  assert.doesNotMatch(script, /fetch\(|XMLHttpRequest|WebSocket|importScripts|innerHTML|eval\(|new Function|localStorage|cookie|opener/);
  assert.match(host, /if \(up === window \|\| !\/\^\[0-9a-f\]\{24,64\}\$\/\.test\(channel\)\) return;/);
  assert.match(host, /e\.source !== up \|\| !d \|\| typeof d !== "object" \|\| d\.type !== "pill-frame-doc" \|\| d\.channel !== channel \|\| typeof d\.html !== "string"\) return;/);
  assert.ok(host.indexOf('removeEventListener("message", take)') < host.indexOf("document.open()"), "its listener goes before anything is written");
  assert.ok(host.indexOf("document.open()") < host.indexOf("document.write(html)") && host.indexOf("document.write(html)") < host.indexOf("document.close()"));
  // Written from a task of its own (setTimeout, taken before anything was written), never inside the listener: the
  // page's first scripts would otherwise read the hand-off as `window.event`.
  assert.match(host, /const later = setTimeout\.bind\(window\);/);
  assert.ok(host.indexOf("later(() => {") > host.indexOf('removeEventListener("message", take)') && host.indexOf("later(() => {") < host.indexOf("document.open()"), "the write is deferred to a task");
  assert.match(host, /addEventListener\("load", \(\) => say\(\{ type: "pill-frame-ready", channel \}, "\*"\), \{ once: true \}\)/);
  assert.equal(host.split("document.write(").length - 1, 1);
});

// ------------------------------------------------------------------ brand blocks

test("palette: one-line, key-value and JSON swatches, with values, tokens and WCAG contrast", () => {
  const p = B.parsePalette(["Ink #121311 --brand-ink | Body text and icons", "", "name: Paper", "hex: #F7F5F0", "token: --brand-paper", "on: #121311", "usage: Backgrounds", "", "Signal: rgb(34, 137, 75)", "Nope: chartreuse-ish"].join("\n"));
  assert.deepEqual(
    p.swatches.map((s) => [s.name, s.hex, s.token, s.usage]),
    [
      ["Ink", "#121311", "--brand-ink", "Body text and icons"],
      ["Paper", "#F7F5F0", "--brand-paper", "Backgrounds"],
      ["Signal", "#22894B", "", ""],
    ],
  );
  assert.deepEqual(p.skipped, ["Nope: chartreuse-ish"]);
  const ink = p.swatches[0];
  assert.equal(ink.rgb, "rgb(18 19 17)");
  assert.equal(ink.hsl, "hsl(90 6% 7%)");
  assert.equal(ink.on.words, "White text");
  assert.ok(ink.on.ratio > 18 && ink.on.grade === "AAA");
  const paper = p.swatches[1];
  assert.equal(paper.on.hex, "#121311");
  assert.equal(paper.on.grade, "AAA");

  // The WCAG numbers themselves: graded from the ratio itself, shown cut (never rounded) to two places.
  const c = (a, b) => B.contrast(B.parseColor(a), B.parseColor(b));
  assert.equal(c("#000", "#fff"), 21);
  assert.equal(B.ratioWords(c("#000", "#fff")), "21.00");
  assert.ok(Math.abs(c("#777", "#fff") - 4.478) < 0.001);
  assert.equal(B.ratioWords(c("#777", "#fff")), "4.47");
  // Just short of AA is not AA, and never reads as 4.50.
  const teal = c("rgb(30, 132, 128)", "#ffffff");
  assert.ok(teal < 4.5 && teal > 4.49, String(teal));
  assert.equal(B.grade(teal), "AA Large");
  assert.equal(B.ratioWords(teal), "4.49");
  const tealSwatch = B.parsePalette("name: Teal\nrgb: rgb(30, 132, 128)\non: #ffffff").swatches[0];
  assert.deepEqual([tealSwatch.on.words, tealSwatch.on.grade, B.ratioWords(tealSwatch.on.ratio)], ["#FFFFFF text", "AA Large", "4.49"]);
  assert.equal(B.ratioWords(4.5), "4.50");
  assert.equal(B.ratioWords(7), "7.00");
  assert.equal(B.grade(4.48), "AA Large");
  assert.equal(B.grade(4.5), "AA");
  assert.equal(B.grade(7), "AAA");
  assert.equal(B.grade(2.9), "Fail");
  assert.deepEqual(B.parseColor("hsl(120 100% 25%)"), { r: 0, g: 128, b: 0, a: 1 });
  assert.deepEqual(B.parseColor("#0f08"), { r: 0, g: 255, b: 0, a: 0.533 });
  assert.equal(B.parseColor("url(x)"), null);
  assert.equal(B.parseColor("red; background:url(//x)"), null);

  const j = B.parsePalette(JSON.stringify({ colors: [{ name: "Brand", hex: "#3355ff", token: "--brand", usage: "Links" }, { name: "Bad", hex: "expression(alert(1))" }, { name: "Sneaky", hex: "#fff", token: "--x;background:url(//e)" }] }));
  assert.deepEqual(
    j.swatches.map((s) => [s.name, s.hex, s.token]),
    [
      ["Brand", "#3355FF", "--brand"],
      ["Sneaky", "#FFFFFF", ""],
    ],
  );
  assert.deepEqual(j.skipped, ["Bad"]);
  // One-line swatches: separators, a token, a dash inside a word that is no separator.
  const one = B.parsePalette(["- Sky blue: #3af --sky — Links", "Ink-dark #121311 - Body", "Night hsl(240 30% 10%) | Ground", "Two #fff #000 | Black"].join("\n"));
  assert.deepEqual(
    one.swatches.map((s) => [s.name, s.hex, s.token, s.usage]),
    [
      ["Sky blue", "#33AAFF", "--sky", "Links"],
      ["Ink-dark", "#121311", "", "Body"],
      ["Night", "#121221", "", "Ground"],
      ["Two #fff", "#000000", "", "Black"],
    ],
  );
  // Past the most shown: counted, so the page says it shows only some.
  const lots = B.parsePalette(Array.from({ length: 70 }, (_, i) => `C${i} #${String(i).padStart(6, "0")}`).join("\n"));
  assert.deepEqual([lots.swatches.length, lots.more], [64, 6]);
  assert.equal(B.parsePalette("Ink #121311").more, 0);
});

test("typography: specimens with every CSS value checked, nothing injected", () => {
  const t = B.parseTypography(
    [
      "Display",
      "family: Inter, 'Helvetica Neue', system-ui, sans-serif",
      "weight: 600",
      "size: 48/56",
      "tracking: -0.02em",
      "sample: The quick brown fox",
      "",
      "Body",
      "family: x; background: url(https://evil.example/a.png)",
      "weight: 400; color: red",
      "size: 16px",
      "line-height: 1.5",
      "tracking: calc(1px + 1em)",
      "transform: uppercase",
      "",
      "Huge",
      "size: 9000px",
    ].join("\n"),
  );
  assert.equal(t.more, 0);
  assert.deepEqual(
    t.styles.map((s) => s.role),
    ["Display", "Body", "Huge"],
  );
  assert.deepEqual(t.styles[0].css, { "font-family": "Inter, 'Helvetica Neue', system-ui, sans-serif", "font-weight": "600", "font-size": "48px", "line-height": "56px", "letter-spacing": "-0.02em" });
  assert.deepEqual(t.styles[0].specs, ["Inter", "600", "48px / 56px", "Tracking -0.02em"]);
  assert.equal(t.styles[0].sample, "The quick brown fox");
  assert.deepEqual(t.styles[1].css, { "font-size": "16px", "line-height": "1.5", "text-transform": "uppercase" });
  assert.deepEqual(t.styles[1].refused.sort(), ["font-family", "font-weight", "letter-spacing"]);
  assert.deepEqual(t.styles[2].css, {});
  assert.deepEqual(t.styles[2].refused, ["font-size"]);
  for (const bad of ["url(x)", "a;b", "a{b}", "var(--x)", "x /* y */", "'a\\'", "a@import"]) assert.equal(B.safeFamily(bad), null, bad);
  for (const bad of ["1e9px", "expression(1)", "10vw", "-4px", "12px;"]) assert.equal(B.safeSize(bad), null, bad);
  assert.equal(B.safeWeight("1001"), null);
  // As JSON too.
  assert.equal(B.parseTypography(JSON.stringify([{ role: "Caption", size: "12px", weight: "500" }])).styles[0].css["font-size"], "12px");
  // A vendor's family name, with its leading dash, is a family; a lone dash or one before a digit is not.
  assert.equal(B.safeFamily("-apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif"), "-apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif");
  assert.equal(B.safeFamily("-"), null);
  assert.equal(B.safeFamily("-1x"), null);
  assert.equal(B.parseTypography("Body\nfamily: -apple-system, sans-serif").styles[0].css["font-family"], "-apple-system, sans-serif");
  const many = B.parseTypography(Array.from({ length: 40 }, (_, i) => `S${i}\nsize: 16px`).join("\n\n"));
  assert.deepEqual([many.styles.length, many.more], [32, 8]);
});

test("gallery: only the wiki's own pictures, captions, Do and Don't, columns; anything remote refused", () => {
  const g = B.parseGallery(
    [
      "columns: 2",
      `![Logo on paper](pill-wiki-asset://${WAS} "Clear space kept") do`,
      `Don't: pill-wiki-asset://${WAS2} | Stretched logo`,
      `- ${WAS} | Bare id | do`,
      "![remote](https://example.com/logo.png) do",
      "//cdn.example.com/x.png | Protocol-relative",
      "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4= | Inline",
      "blob:https://app/x | Blob",
      "pill-wiki-asset://was_short | Not an id",
      "PILL-WIKI-ASSET://" + WAS + "/ | Any case",
    ].join("\n"),
  );
  assert.equal(g.columns, 2);
  assert.deepEqual(
    g.figures.map((f) => [f.src, f.alt, f.caption, f.verdict]),
    [
      [`pill-wiki-asset://${WAS}`, "Logo on paper", "Clear space kept", "do"],
      [`pill-wiki-asset://${WAS2}`, "", "Stretched logo", "dont"],
      [`pill-wiki-asset://${WAS}`, "", "Bare id", "do"],
      [`pill-wiki-asset://${WAS}`, "", "Any case", null],
    ],
  );
  assert.equal(g.refused, 5);
  const j = B.parseGallery(JSON.stringify({ items: [{ src: `pill-wiki-asset://${WAS}`, caption: "One", verdict: "don't" }, { src: "http://x/y.png" }] }));
  assert.deepEqual([j.columns, j.figures.length, j.figures[0].verdict, j.refused], [3, 1, "dont", 1]);
  assert.equal(g.more, 0);
  const lots = B.parseGallery(Array.from({ length: 50 }, () => `pill-wiki-asset://${WAS}`).join("\n"));
  assert.deepEqual([lots.figures.length, lots.more], [48, 2]);
});

// ------------------------------------------------------------------ the wiki's pictures

test("imageRef: a wiki's picture by its canonical address; nothing remote, nothing else", () => {
  assert.deepEqual(R.imageRef(`pill-wiki-asset://${WAS}`), { kind: "wikiAsset", asset: WAS });
  assert.deepEqual(R.imageRef(`PILL-WIKI-ASSET://${WAS}/`), { kind: "wikiAsset", asset: WAS });
  assert.deepEqual(R.imageRef(WAS), { kind: "wikiAsset", asset: WAS });
  for (const u of [
    "pill-wiki-asset://was_short",
    `pill-wiki-asset://${WAS}/x`,
    `pill-wiki-asset://${WAS}?a=1`,
    `pill-wiki-asset://${WAS.toLowerCase()}`,
    "pill-wiki-asset://",
    `https://example.com/${WAS}.png`,
    "http://example.com/a.png",
    "//example.com/a.png",
    "data:image/png;base64,iVBORw0KGgo=",
    "blob:https://app.example/1234",
    "javascript:alert(1)",
  ])
    assert.equal(R.imageRef(u), null, u);
  // On a wiki page only the wiki's pictures become a placeholder; a file or an attachment is dropped there.
  assert.match(R.imageSrc(`pill-wiki-asset://${WAS}`, true), /^#pill-img:/);
  // A wiki's picture only on a wiki page: in a reply it is dropped, never a box saying it is unavailable.
  assert.equal(R.imageSrc(`pill-wiki-asset://${WAS}`), null);
  assert.equal(R.imageSrc(WAS), null);
  assert.match(R.imageSrc("chart.png"), /^#pill-img:/);
  assert.equal(R.imageSrc("chart.png", true), null);
  assert.equal(R.imageSrc("att_01J8ZZZZZZZZZZZZZZZZZZZZZZ", true), null);
  assert.equal(R.imageSrc("https://example.com/a.png", true), null);
  // The placeholder's source is checked again when it is drawn.
  assert.equal(R.srcOfMarker(R.IMG_HASH + encodeURIComponent("https://example.com/a.png")), null);
  assert.equal(R.srcOfMarker(R.IMG_HASH + encodeURIComponent(`pill-wiki-asset://${WAS}`)), `pill-wiki-asset://${WAS}`);
});

test("pictureType: a wiki's picture told by its bytes; an SVG only from a .svg within 2 MiB, drawn from data:", () => {
  const ref = { kind: "wikiAsset", asset: WAS };
  assert.equal(R.pictureType(ref, PNG, "logo.png"), "image/png");
  // Its name never makes it something else: a PNG named .svg is a PNG.
  assert.equal(R.pictureType(ref, PNG, "logo.svg"), "image/png");
  assert.equal(R.pictureType(ref, SVG, "logo.svg"), "image/svg+xml");
  assert.equal(R.pictureType(ref, SVG, "LOGO.SVG"), "image/svg+xml");
  // An SVG under any other name, or none, is never drawn.
  assert.equal(R.pictureType(ref, SVG, "logo.png"), null);
  assert.equal(R.pictureType(ref, SVG, "logo.svg.png"), null);
  assert.equal(R.pictureType(ref, SVG, ""), null);
  // Past the wiki's own bounds.
  const bigSvg = new Uint8Array((2 << 20) + 1);
  bigSvg.set(SVG);
  bigSvg.fill(0x20, SVG.length);
  assert.equal(R.pictureType(ref, bigSvg, "big.svg"), null);
  const bigPng = new Uint8Array((8 << 20) + 1);
  bigPng.set(PNG);
  assert.equal(R.pictureType(ref, bigPng, "big.png"), null);
  // Not a picture at all.
  assert.equal(R.pictureType(ref, new TextEncoder().encode("<html><script>1</script>"), "x.svg"), null);
  // An SVG is drawn from a `data:` address, never a `blob:` one.
  const url = R.svgUrl(SVG);
  assert.match(url, /^data:image\/svg\+xml;base64,/);
  assert.equal(Buffer.from(url.slice(url.indexOf(",") + 1), "base64").toString(), new TextDecoder().decode(SVG));
  assert.match(R.fileUrl(SVG, "image/svg+xml"), /^data:image\/svg\+xml;base64,/);
});

test("readWikiAsset: always asks with the project, and refuses an answer for anything else", async () => {
  const asked = [];
  const answer = (over = {}) => async (name, args) => {
    asked.push([name, args]);
    return { id: WAS, uri: `pill-wiki-asset://${WAS}`, media_type: "image/svg+xml", size: PNG.length, filename: "logo.png", alt: " Logo ", caption: "Clear space", project: "prj_A", bytes_b64: Buffer.from(PNG).toString("base64"), immutable: true, ...over };
  };
  const got = await R.readWikiAsset(answer(), "prj_A", WAS);
  assert.deepEqual(asked, [["wiki.asset_read", { asset: WAS, project: "prj_A" }]]);
  assert.deepEqual([got.filename, got.alt, got.caption, got.bytes.length], ["logo.png", "Logo", "Clear space", PNG.length]);
  // The type it says is not taken: its bytes are a PNG.
  assert.equal(R.pictureType({ kind: "wikiAsset", asset: WAS }, got.bytes, got.filename), "image/png");
  // Never without a project, never for an id that is not one.
  await assert.rejects(R.readWikiAsset(answer(), "", WAS));
  await assert.rejects(R.readWikiAsset(answer(), "prj_A", "was_bad"));
  // An answer for another project or asset, without bytes, with too many, or with what is not base64.
  await assert.rejects(R.readWikiAsset(answer({ project: "prj_B" }), "prj_A", WAS));
  await assert.rejects(R.readWikiAsset(answer({ id: WAS2 }), "prj_A", WAS));
  // An answer that does not say which asset or project it is for is refused too.
  await assert.rejects(R.readWikiAsset(answer({ id: undefined }), "prj_A", WAS));
  await assert.rejects(R.readWikiAsset(answer({ project: undefined }), "prj_A", WAS));
  await assert.rejects(R.readWikiAsset(answer({ id: null, project: null }), "prj_A", WAS));
  await assert.rejects(R.readWikiAsset(answer({ bytes_b64: undefined }), "prj_A", WAS));
  await assert.rejects(R.readWikiAsset(answer({ bytes_b64: "A".repeat(Math.ceil((8 << 20) / 3) * 4 + 4) }), "prj_A", WAS));
  await assert.rejects(R.readWikiAsset(answer({ bytes_b64: "<svg onload=alert(1)>" }), "prj_A", WAS));
  assert.equal(asked.length, 9);
  assert.ok(asked.every(([, a]) => a.project === "prj_A"));
});

// ------------------------------------------------------------------ generality

test("no product, brand or personal names in the renderer's sources", async () => {
  const { readFileSync } = await import("node:fs");
  const { fileURLToPath } = await import("node:url");
  for (const f of ["wiki/WikiBody.tsx", "wiki/wikiLinks.ts", "wiki/brand.ts", "wiki/brandBlocks.tsx", "wiki/Mermaid.tsx", "wiki/diagram.ts", "wiki/diagramLook.ts", "wiki/diagramFrame.ts", "wiki/mermaidScript.ts", "md/codeRanges.ts"]) {
    const text = readFileSync(fileURLToPath(new URL(`../src/${f}`, import.meta.url)), "utf8");
    assert.doesNotMatch(text, /pill\.dev|abdullah|ardud/i, f);
  }
});
