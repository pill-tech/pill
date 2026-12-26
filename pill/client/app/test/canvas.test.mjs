// Slice F2's pure parts, with no page: a message's attachments written and
// read back, a reply cut into what the app draws (charts, tables, views,
// commands to run), the chart and table arithmetic, the sandboxed view's
// page and messages, terminal colours, a diff comment's quote, marks drawn
// on a picture, and what Play reads aloud.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const F = await load("attach/format");
const { quoteOf } = await load("attach/quote");
const { split, commandsOf } = await load("md/split");
const G = await load("viz/geometry");
const { readTable, sortRows, cellText, cellItems, cellSortText, ROWS_MOST } = await load("viz/rows");
const U = await load("attach/userText");
const V = await load("viz/view");
const { runs, bare } = await load("jobs/ansi");
const M = await load("review/marks");
const W = await load("voice/words");

// ------------------------------------------------------------ attachments

/** A message as the record writes it (crates/proto/src/attach.rs `render`). */
function rendered(words, notes, refs = [], events = []) {
  const block = JSON.stringify({ v: 1, notes, refs, events }).replaceAll("`", "\\u0060");
  const list = notes.map((n, i) => `${i + 1}. Comment on somewhere: ${n.text}`).join("\n");
  return `${words ? `${words}\n\n` : ""}Attached:\n${list}\n\n\`\`\`pill-attached\n${block}\n\`\`\``;
}

test("a message's attachments read back exactly, the words apart", () => {
  const notes = [
    { anchor: { on: "diff", path: "src/a.ts", line: 4, end_line: 9, quote: "let `x` = 1" }, text: "Use a const ``` here" },
    { anchor: { on: "image", name: "shot.png", shape: { shape: "box", x: 0.1, y: 0.2, w: 0.3, h: 0.4 } }, text: "Too tight", voice: true },
  ];
  const refs = [{ kind: "discussion", id: "th_1", title: "Launch", project: "pr_1", project_name: "Spring", read_with: ["recall_read"] }];
  const got = F.readAttached(rendered("Have a look", notes, refs));
  assert.equal(got.words, "Have a look");
  assert.deepEqual(got.notes, notes);
  assert.deepEqual(got.refs, refs);
  assert.deepEqual(got.events, []);
});

test("only a well-formed block at the very end counts", () => {
  assert.equal(F.readAttached("just words"), null);
  // A block the person typed in the middle is his words.
  assert.equal(F.readAttached("```pill-attached\n{\"v\":1}\n```\nand more"), null);
  // No list before it.
  assert.equal(F.readAttached("```pill-attached\n{\"v\":1,\"notes\":[]}\n```"), null);
  // Another version.
  assert.equal(F.readAttached("Attached:\n\n```pill-attached\n{\"v\":2}\n```"), null);
  // Broken JSON.
  assert.equal(F.readAttached("Attached:\n\n```pill-attached\n{nope\n```"), null);
});

test("what is sent is what the record takes, and nothing of the draft's own", () => {
  const args = F.sendArgs("th_1", "words", [{ id: "n1", anchor: { on: "pdf", name: "a.pdf", page: 2 }, text: "here", voice: false }], [{ kind: "thread", id: "th_2", title: "Other" }], true);
  assert.deepEqual(args, { thread: "th_1", text: "words", notes: [{ anchor: { on: "pdf", name: "a.pdf", page: 2 }, text: "here" }], refs: [{ kind: "thread", id: "th_2" }], steer: true });
});

test("a dragged reference travels and is read back, and nothing else is", () => {
  const r = { kind: "project", id: "pr_1", title: "Spring" };
  assert.deepEqual(F.readRefPayload(F.refPayload(r)), r);
  assert.equal(F.readRefPayload("{\"kind\":\"file\",\"id\":\"x\"}"), null);
  assert.equal(F.readRefPayload("not json"), null);
  assert.equal(F.readRefPayload("{\"kind\":\"thread\",\"id\":\"\"}"), null);
});

test("a place is said in a few words", () => {
  assert.equal(F.placeOf({ on: "diff", path: "a.ts", line: 3, end_line: 7 }), "a.ts:3–7");
  assert.equal(F.placeOf({ on: "diff", path: "a.ts", line: 3 }), "a.ts:3");
  assert.match(F.placeOf({ on: "media", name: "demo.mp4", at_ms: 75_000 }), /1:15/);
  assert.match(F.placeOf({ on: "pdf", name: "spec.pdf", page: 4 }), /4/);
  // An element by its page's name and what it is, never its view's id or its selector.
  assert.equal(F.placeOf({ on: "element", name: "Pick a tier (view tiers)", selector: "#solo", html: "", styles: {} }), "Pick a tier, an element");
  assert.equal(F.clock(0), "0:00.0");
  assert.equal(F.clock(61_500), "1:01.5");
  assert.equal(F.clock(3_723_000), "1:02:03");
});

test("a shape stays inside the picture", () => {
  assert.deepEqual(F.clampShape({ shape: "pin", x: 1.5, y: -2 }), { shape: "pin", x: 1, y: 0 });
  const b = F.clampShape({ shape: "box", x: 0.9, y: 0.1, w: 0.5, h: 0.2 });
  assert.ok(b.x + b.w <= 1.000001, JSON.stringify(b));
});

// ------------------------------------------------------------ a diff comment's quote

const PATCH = ["@@ -1,4 +1,5 @@", " one", "-two", "+TWO", "+two and a half", " three", " four"].join("\n");

test("a comment quotes the lines it is on, either side", () => {
  assert.equal(quoteOf(PATCH, 2, 3), "TWO\ntwo and a half");
  assert.equal(quoteOf(PATCH, 3, 2), "TWO\ntwo and a half");
  assert.equal(quoteOf(PATCH, 2, 2, "old"), "two");
  assert.equal(quoteOf(PATCH, 4, 4), "three");
  assert.equal(quoteOf(PATCH, 40, 41), "");
  assert.ok(quoteOf(`@@ -1 +1 @@\n+${"x".repeat(2000)}`, 1, 1).length <= 601);
});

// ------------------------------------------------------------ a reply's pieces

test("a reply is cut into words, charts, tables, views and commands", () => {
  const text = [
    "Here is the trend.",
    "```chart",
    JSON.stringify({ kind: "line", labels: ["a", "b"], series: [{ name: "x", values: [1, 2] }] }),
    "```",
    "And the rows:",
    "```table",
    JSON.stringify({ columns: [{ key: "n" }], rows: [{ n: 1 }] }),
    "```",
    "```html-view",
    JSON.stringify({ id: "v1", html: "<b>hi</b>" }),
    "```",
    "```sh",
    "$ npm test",
    "ok",
    "```",
  ].join("\n");
  const kinds = split(text).map((p) => p.kind);
  assert.deepEqual(kinds, ["md", "chart", "md", "table", "view", "run"]);
  const run = split(text).at(-1);
  assert.deepEqual(run.commands, ["npm test"]);
});

test("a block still streaming stays words, and other languages stay code", () => {
  assert.deepEqual(split("Wait\n```chart\n{\"kind\":").map((p) => p.kind), ["md"]);
  assert.deepEqual(split("```python\nprint(1)\n```").map((p) => p.kind), ["md"]);
});

test("a shell block's commands: prompts, comments, run-on lines", () => {
  assert.deepEqual(commandsOf("# build it\nnpm ci\n\nnpm test"), ["npm ci", "npm test"]);
  assert.deepEqual(commandsOf("$ ls\nfile.txt\n$ pwd"), ["ls", "pwd"]);
  // A run-on line stays one command, its backslash kept so the shell joins it.
  assert.deepEqual(commandsOf("docker run \\\n  -it ubuntu"), ["docker run \\\n  -it ubuntu"]);
  assert.deepEqual(commandsOf("$ docker run \\\n$   -it ubuntu\n$ ls"), ["docker run \\\n  -it ubuntu", "ls"]);
  // Under a `$ ` prompt, the lines a run-on line runs into carry no prompt
  // (or the shell's `> `): they are the command's still, never output.
  assert.deepEqual(commandsOf("$ docker run \\\n  -it ubuntu\nhello from ubuntu\n$ ls"), ["docker run \\\n  -it ubuntu", "ls"]);
  assert.deepEqual(commandsOf("$ echo a \\\n> b\na b"), ["echo a \\\nb"]);
  // A run-on line's last line ends the command; a trailing backslash alone is never left.
  assert.ok(commandsOf("$ docker run \\\n  -it ubuntu").every((c) => !c.trimEnd().endsWith("\\")));
});

// ------------------------------------------------------------ charts and tables

test("a chart's spec is read, folded past six series, and refused when wrong", () => {
  assert.equal(typeof G.readSpec({ kind: "pie" }), "string");
  assert.equal(typeof G.readSpec({ kind: "bar", labels: [], series: [] }), "string");
  const many = G.readSpec({ kind: "bar", labels: ["a", "b"], series: Array.from({ length: 9 }, (_, i) => ({ name: `s${i}`, values: [i, 1] })) });
  assert.equal(many.series.length, G.SERIES_MOST);
  assert.equal(many.series.at(-1).name, "Other");
  assert.deepEqual(many.series.at(-1).values, [5 + 6 + 7 + 8, 4]);
  const short = G.readSpec({ kind: "line", labels: ["a", "b", "c"], series: [{ name: "x", values: [1] }] });
  assert.deepEqual(short.series[0].values, [1, 0, 0]);
  assert.equal(G.readSpec({ kind: "stat", value: 42, delta: -3 }).value, 42);
});

test("ticks are round and cover the data; numbers are short", () => {
  const t = G.ticks(0, 87);
  assert.equal(t[0], 0);
  assert.ok(t.at(-1) >= 87);
  assert.ok(t.length <= 7);
  assert.equal(G.short(1500), "1500");
  assert.equal(G.short(15_000), "15k");
  assert.equal(G.short(42, "%"), "42%");
  assert.equal(G.short(2_000_000), "2M");
});

test("bars sit on the baseline and donut arcs make a whole", () => {
  const spec = G.readSpec({ kind: "bar", labels: ["a", "b"], series: [{ name: "x", values: [10, 20] }] });
  const f = G.frame(390, 220);
  const t = G.ticks(0, 20);
  const bs = G.bars(spec, f, t);
  assert.equal(bs.length, 2);
  const base = G.yScale(f, t)(0);
  for (const b of bs) assert.ok(Math.abs(b.y + b.h - base) < 0.5, JSON.stringify(b));
  assert.ok(bs[1].h > bs[0].h);
  const arcs = G.arcs([1, 1, 2], 80, 80, 70, 46);
  assert.equal(arcs.length, 3);
  assert.equal(G.nearest([0, 10, 20], 14), 1);
});

test("a table reads its columns, finds its numbers, and sorts", () => {
  assert.equal(typeof readTable({ rows: [] }), "string");
  const t = readTable({ columns: [{ key: "name" }, { key: "n" }], rows: [{ name: "b", n: 2 }, { name: "a", n: 10 }, { name: "c", n: 1 }] });
  assert.equal(t.columns[1].kind, "number");
  assert.deepEqual(sortRows(t, { key: "n", desc: false }).map((r) => r.n), [1, 2, 10]);
  assert.deepEqual(sortRows(t, { key: "name", desc: true }).map((r) => r.name), ["c", "b", "a"]);
  const big = readTable({ columns: [{ key: "i" }], rows: Array.from({ length: ROWS_MOST + 50 }, (_, i) => ({ i })) });
  assert.equal(big.rows.length, ROWS_MOST);
});

test("a table's cells naming entities: read by their titles, and a column of them sorted by title, not by id", () => {
  const A = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  const B = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAW";
  const C = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAX";
  const titles = { [A]: "Zebra crossing", [B]: "Apple pie", [C]: "Middle thread" };
  const title = (id) => titles[id] ?? "";
  // Every way a cell names one: bare, backticked, a link of the hub's, the composer's own token.
  for (const words of [`See ${A}`, `See \`${A}\``, `See [Zebra](pill-ref://item/${A})`, `See [[pill:ref:item:${A}]]`]) {
    assert.ok(U.namesEntity(U.piecesOf(words)), words);
    assert.equal(U.readAs(words, title), "See Zebra crossing", words);
  }
  assert.equal(U.namesEntity(U.piecesOf("plain words, `code` and itm_short")), false);
  // Unknown: the link's words, else the id as written.
  assert.equal(U.readAs(`[Old name](pill-ref://item/${A})`, () => ""), "Old name");
  assert.equal(U.readAs(`${A} done`, () => ""), `${A} done`);

  // A list reads as its plain items; an object inside is never shown as data.
  assert.deepEqual(cellItems([A, 3, null, { x: 1 }, "w"]), [A, "3", "", "w"]);
  assert.equal(cellText([A, B]), `${A}, ${B}`);
  assert.equal(cellText(1234.567), (1234.567).toLocaleString(undefined, { maximumFractionDigits: 2 }));
  assert.equal(cellText({ x: 1 }), "");

  const t = readTable({ columns: [{ key: "task" }, { key: "n" }], rows: [{ task: A, n: 1 }, { task: `\`${B}\``, n: 2 }, { task: [C], n: 3 }, { task: null, n: 4 }] });
  const by = (desc) => sortRows(t, { key: "task", desc }, (v) => cellSortText(v, title)).map((r) => r.n);
  assert.deepEqual(by(false), [2, 3, 1, 4], "Apple, Middle, Zebra; empty last");
  assert.deepEqual(by(true), [1, 3, 2, 4], "Zebra, Middle, Apple; empty still last");
  // With no titles known, by the ids as written (the old order), and a table with no reader sorts as before.
  assert.deepEqual(sortRows(t, { key: "task", desc: false }, (v) => cellSortText(v, () => "")).map((r) => r.n), [1, 2, 3, 4]);
  assert.deepEqual(sortRows(t, { key: "n", desc: true }, () => "ignored").map((r) => r.n), [4, 3, 2, 1], "numbers by value");

  // Every way a cell names one, alone and in a list, sorts by the title; a list's empty items are left out.
  const ways = readTable({
    columns: [{ key: "c" }, { key: "n" }],
    rows: [
      { c: `[Old](pill-ref://item/${A})`, n: "zebra-ref" },
      { c: `[[pill:ref:item:${B}]]`, n: "apple-token" },
      { c: [null, C, ""], n: "middle-list" },
      { c: `see \`${B}\``, n: "see-apple" },
    ],
  });
  assert.deepEqual(sortRows(ways, { key: "c", desc: false }, (v) => cellSortText(v, title)).map((r) => r.n), ["apple-token", "middle-list", "see-apple", "zebra-ref"]);
  assert.equal(cellSortText([null, C, "", "x"], title), "Middle thread, x");
});

test("a column naming no entity sorts exactly as it did with no reader: numbers mixed with words, backticks kept", () => {
  const sorted = (values) => {
    const t = readTable({ columns: [{ key: "v" }], rows: values.map((v) => ({ v })) });
    const by = { key: "v", desc: false };
    const mine = sortRows(t, by, (v) => cellSortText(v, () => "Never used")).map((r) => r.v);
    assert.deepEqual(mine, sortRows(t, by).map((r) => r.v), `as the base reads ${JSON.stringify(values)}`);
    return mine;
  };
  // A number is read as `String(v)`, never in the reader's digits ("12,000" would sort before "950").
  assert.deepEqual(sorted([12000, 950, "—", 3400, 80]), ["—", 80, 950, 3400, 12000]);
  assert.deepEqual(sorted([1234.5, 99, "n/a", 15000.25]), [99, 1234.5, 15000.25, "n/a"]);
  // Plain words keep their backticks, as the base kept them.
  sorted(["`b`", "a", "c", "`a`"]);
  sorted([true, "maybe", false, ["x", "y"], ["a"]]);
  assert.equal(cellSortText(12000, () => ""), "12000");
  assert.equal(cellSortText(["b", "a"], () => ""), "b,a");
  assert.equal(cellSortText("`b`", () => ""), "`b`");
});

// ------------------------------------------------------------ the sandboxed view

test("a view's page lets nothing out and its script cannot be ended early", () => {
  const spec = V.readView({ id: "tiers", html: "<button>Go</button>", height: 2000 });
  assert.equal(spec.height, 900);
  assert.equal(typeof V.readView({ id: "bad id", html: "x" }), "string");
  const page = V.viewPage(spec, { pick: "</script><script>alert(1)</script>" }, "tok123", true);
  assert.ok(page.includes("connect-src 'none'"));
  assert.ok(page.includes("default-src 'none'"));
  assert.ok(!page.includes("</script><script>alert(1)"), "state broke out of its script");
  assert.ok(page.includes('Object.defineProperty(window, "pill"'));
  assert.equal(V.inScript("a b<"), '"a\\u2028b\\u003c"');
  // The bridge's own patterns reach the frame whole: a lost backslash makes \s an "s".
  assert.ok(page.includes(".replace(/\\s+/g, \" \")") && !page.includes("/s+/g"), "the picker's whitespace pattern lost its backslash");
  assert.ok(page.includes("/^\\s*(javascript|data|vbscript):/i"));
});

test("a view's Pick ring is drawn in the words colour of its mode, never the signal orange", () => {
  const spec = V.readView({ id: "tiers", html: "<button>Go</button>" });
  for (const [dark, ink, halo, wash] of [[true, "#F4F4F1", "#121311", "rgb(244 244 241 / 0.08)"], [false, "#121311", "#F4F4F1", "rgb(18 19 17 / 0.08)"]]) {
    const page = V.viewPage(spec, null, "tok", dark);
    const ring = page.match(/ring\.setAttribute\("style", "([^"]*)"\)/)?.[1] ?? "";
    assert.ok(ring.includes(`border:2px solid ${ink}`), `the ring's border in ${dark ? "Dark" : "Light"}: ${ring}`);
    assert.ok(ring.includes(`box-shadow:0 0 0 1px ${halo}`), `a ground-coloured halo: ${ring}`);
    assert.ok(ring.includes(`background:${wash}`), `a wash of the words colour: ${ring}`);
    // Its border inside its box: left - 2 and width + 4 frame the element evenly on every side.
    assert.ok(ring.includes("box-sizing:border-box"), `the border counted in the ring's box: ${ring}`);
    assert.ok(!/FF4019|255,\s*64,\s*25/i.test(page), "no signal orange left in the page");
  }
});

test("a view's token is said once, in its hello; everything after comes over its port, in shape", () => {
  assert.equal(V.readHello({ pill: "other", t: "hello" }, "tok"), false);
  assert.equal(V.readHello({ pill: "tok", t: "save" }, "tok"), false);
  assert.equal(V.readHello(null, "tok"), false);
  assert.equal(V.readHello({ pill: "tok", t: "hello" }, "tok"), true);
  assert.deepEqual(V.readMessage({ t: "save", state: { a: 1 } }), { t: "save", state: { a: 1 } });
  assert.deepEqual(V.readMessage({ t: "send", event: "chose", data: 2 }), { t: "send", event: "chose", data: 2 });
  assert.equal(V.readMessage({ t: "send", event: "no spaces" }), null);
  assert.deepEqual(V.readMessage({ t: "resize", height: 5 }), { t: "resize", height: 80 });
  const picked = V.readMessage({ t: "picked", selector: "main > button", html: "<button>Go</button>", styles: { color: "red", "Bad Key": "x" }, quote: "Go" });
  assert.deepEqual(picked, { t: "picked", selector: "main > button", html: "<button>Go</button>", styles: { color: "red" }, quote: "Go" });
  assert.deepEqual(V.readMessage({ t: "loaded" }), { t: "loaded" });
  assert.deepEqual(V.readMessage({ t: "reset" }), { t: "reset" });
  assert.deepEqual(V.readMessage({ t: "leave" }), { t: "leave" });
  assert.equal(V.readMessage({ t: "hello" }), null, "a hello is never a port's");
  assert.equal(V.readMessage({ t: "unknown" }), null);
});

// ------------------------------------------------------------ terminal colours

test("a colour cut between two pieces of output still colours, and hidden marks never show", () => {
  const first = runs("ok \x1b[3", false);
  assert.equal(first.runs.map((r) => r.text).join(""), "ok ");
  const second = runs("2mgreen\x1b[0m done", false, first.pen);
  assert.deepEqual(second.runs.map((r) => [r.text, r.cls]), [["green", "f2"], [" done", ""]]);
  assert.ok(!second.runs.some((r) => r.text.includes("2m")), "half an escape printed");
  // A lone escape at the end waits too.
  const lone = runs("a\x1b", false);
  assert.equal(lone.runs.map((r) => r.text).join(""), "a");
  assert.equal(runs("[1mb", false, lone.pen).runs[0].cls, "bo");
  // Controls and direction marks are taken out; a line end and a tab stay.
  const shown = runs("evil\u202Etxt.exe\u200B\x07\x00\tend\n", false).runs.map((r) => r.text).join("");
  assert.equal(shown, "eviltxt.exe\tend\n");
  assert.equal(bare("a\u2066b\x7fc"), "abc");
});

test("a picked element's HTML is cleaned in the app too", () => {
  const dirty = '<button onclick="steal()" style="x" href="javascript:alert(1)" data-k=\'data:text/html,x\'>Go<script>alert(1)</script><iframe srcdoc="<b>"></iframe></button>';
  const clean = V.cleanPicked(dirty);
  assert.equal(clean, "<button>Go</button>");
  assert.ok(V.cleanPicked("x".repeat(5000)).length <= 3001);
});

test("what is on screen never holds an id, a selector or a raw reason", () => {
  assert.equal(F.placeOf({ on: "element", name: "Pick a tier (view tiers)", selector: "main > button:nth-of-type(2)", html: "<button>Solo</button>", quote: "Solo" }), "Pick a tier, \u201cSolo\u201d");
  assert.equal(F.placeOf({ on: "element", name: "view tiers", selector: "#solo", html: "<button id=\"solo\"></button>" }), "View, button");
  assert.equal(F.choicesOf(1), "1 choice from a view");
  assert.equal(F.choicesOf(3), "3 choices from a view");
  assert.equal(F.plainReason("a comment is at most 4000 characters", "Not sent"), "A comment is at most 4000 characters");
  assert.equal(F.plainReason("thread thr_01JD0000000000000000000001 does not exist", "Not sent"), "Not sent");
  assert.equal(F.plainReason("os error 2: {\"x\":1}", "Not sent"), "Not sent");
  assert.equal(F.plainReason(undefined, "Not sent"), "Not sent");
  const args = F.sendArgs("thr_1", "hi", [], [], false, [{ kind: "role", role: "rol_1" }]);
  assert.deepEqual(args.mentions, [{ kind: "role", role: "rol_1" }]);
  assert.ok(!("mentions" in F.sendArgs("thr_1", "hi", [], [])), "no tags, no field");
});

test("ANSI colours become classes and other escapes are dropped", () => {
  const { runs: r, pen } = runs("\x1b[1;31mfail\x1b[0m ok\x1b[2K\x1b]0;title\x07");
  assert.deepEqual(r.map((x) => [x.text, x.cls]), [["fail", "f1 bo"], [" ok", ""]]);
  assert.equal(pen.fg, null);
  // A colour left on carries to the next piece.
  const first = runs("\x1b[32mgreen");
  const next = runs(" still", false, first.pen);
  assert.equal(next.runs[0].cls, "f2");
  assert.equal(runs("x", true).runs[0].err, true);
  assert.equal(bare("\x1b[4munder\x1b[24m"), "under");
  assert.equal(runs("\x1b[4mu").runs[0].cls, "ul");
});

// ------------------------------------------------------------ marks on a picture

test("a drag becomes the shape its tool draws, in shares of the picture", () => {
  assert.deepEqual(M.shareOf(150, 50, { left: 100, top: 0, width: 100, height: 100 }), [0.5, 0.5]);
  assert.deepEqual(M.shareOf(-10, 500, { left: 0, top: 0, width: 100, height: 100 }), [0, 1]);
  assert.deepEqual(M.shapeFrom("pin", [[0.2, 0.3]]), { shape: "pin", x: 0.2, y: 0.3 });
  const box = M.shapeFrom("box", [[0.6, 0.6], [0.2, 0.1]]);
  assert.equal(box.shape, "box");
  assert.ok(Math.abs(box.x - 0.2) < 1e-9 && Math.abs(box.w - 0.4) < 1e-9, JSON.stringify(box));
  // A click with the box tool is a pin.
  assert.equal(M.shapeFrom("box", [[0.5, 0.5], [0.501, 0.5]]).shape, "pin");
  const ring = M.shapeFrom("circle", [[0.5, 0.5], [0.7, 0.5]], 2);
  assert.equal(ring.shape, "circle");
  assert.ok(Math.abs(ring.r - 0.2) < 1e-9);
  const line = M.shapeFrom("path", Array.from({ length: 5000 }, (_, i) => [i / 5000, 0.5]));
  assert.equal(line.shape, "path");
  assert.ok(line.points.length <= M.PATH_MOST && line.points.length >= 2);
  assert.equal(M.shapeFrom("box", []), null);
});

test("a shape is drawn where it is", () => {
  assert.equal(M.drawn({ shape: "box", x: 0.1, y: 0.2, w: 0.3, h: 0.4 }).d, "M10 20h30v40h-30Z");
  assert.deepEqual(M.drawn({ shape: "pin", x: 0.5, y: 0.25 }).at, [50, 25]);
  assert.match(M.drawn({ shape: "path", points: [[0, 0], [1, 1]] }).d, /^M0 0L100 100$/);
});

test("only the styles worth naming are kept", () => {
  const got = M.keyStyles((p) => ({ color: "rgb(255, 0, 0)", display: "block", margin: "0px", opacity: "1", "font-size": "16px" })[p] ?? "");
  assert.deepEqual(got, { display: "block", color: "rgb(255, 0, 0)", "font-size": "16px" });
});

// ------------------------------------------------------------ what Play reads

test("Play reads words, not code or marks, a piece at a time", () => {
  const said = W.sayable("## Done\n\nI fixed **two** bugs in `app.ts`. See [the PR](https://x).\n\n```ts\nconst a = 1;\n```\n- one\n- two");
  assert.ok(!said.includes("const a"), said);
  assert.ok(!said.includes("**") && !said.includes("#") && !said.includes("https"), said);
  assert.ok(said.includes("I fixed two bugs in app.ts."), said);
  const long = "One sentence here. ".repeat(40);
  const parts = W.pieces(long, 100);
  assert.ok(parts.every((p) => p.length <= 100), JSON.stringify(parts));
  assert.equal(parts.join(" ").replace(/\s+/g, " ").trim(), long.trim());
  assert.deepEqual(W.pieces(""), []);
});

test("an ask is read as its title, its question and its options", () => {
  const ask = { title: "Pick a database", parts: [{ id: "p1", spec: { kind: "choice", question: "Which one should we use", options: [{ label: "Postgres" }, { label: "SQLite" }, { label: "MySQL" }] } }, { id: "p2", answer: {}, spec: { kind: "choice", question: "Answered already" } }] };
  const said = W.askSpoken(ask);
  assert.equal(said, "Pick a database.\nWhich one should we use.\nPostgres, SQLite or MySQL.");
  assert.equal(W.askSpoken(undefined), "");
});
