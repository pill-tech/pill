// Nothing Pill opens is refused for its size, and every read of a file says how far it has got (itm_01MAN19P89T5XTHP4CXS61JARD):
// the one bar's words and throttle (`files/progress.ts`), the readers that say it (`fetchBounded`, a held range, a relay's
// blocks, a kept file's pieces), Cancel, a large table's first whole rows, a long document's parts, a large SVG's address
// and a gzip bomb's bound, and no word on any viewer's screen that a file is too large.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { gzipSync } from "node:zlib";
import ts from "typescript";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const [P, shared, held, relay, T, D, SAFE, IR, S] = await loadMany(
  [
    "files/progress",
    "deliverables/adapters/shared",
    "deliverables/localBytes",
    "files/relayRange",
    "deliverables/adapters/tabular",
    "deliverables/adapters/docs",
    "deliverables/adapters/safety",
    "md/imageRef",
    "files/stream",
  ],
  {
    "solid-js": `import { Show, createContext, createEffect, createMemo, createSignal, onCleanup, untrack, useContext } from ${JSON.stringify(SOLID)};`,
    "../attach/transfer": "const bytesOfBase64 = () => new Uint8Array(0);",
    "../sync": "const read = async () => null; const the = () => ({ status: null });",
  },
);
const [X] = await loadMany(["attach/transfer"], {});

const MiB = 1 << 20;
const tick = () => new Promise((r) => setTimeout(r, 0));
async function until(fn, what) {
  for (let i = 0; i < 600; i++) {
    solid.flush();
    if (fn()) return;
    await tick();
  }
  assert.fail(`never: ${what}`);
}
const roots = [];
after(() => roots.forEach((d) => d()));
const root = (fn) => solid.createRoot((d) => (roots.push(d), fn()));
const signal = () => new AbortController().signal;

// ------------------------------------------------------------------ the bar's words and pace

test("the readout is how much of how much, and what is in alone while the whole is not known", () => {
  assert.equal(P.readoutOf({ loaded: 4.2 * MiB, total: 13 * MiB }), "4.2 MB / 13 MB");
  assert.equal(P.readoutOf({ loaded: 20 * MiB, total: 13 * MiB }), "13 MB / 13 MB", "never past the whole");
  assert.equal(P.readoutOf({ loaded: 256 << 10, total: null }), "256 KB");
  // One decimal all the way under 10, so the figures keep their width as they count up.
  assert.deepEqual([7.9, 8, 8.1].map((n) => P.readoutOf({ loaded: n * MiB, total: 9 * MiB })), ["7.9 MB / 9.0 MB", "8.0 MB / 9.0 MB", "8.1 MB / 9.0 MB"]);
  assert.equal(P.readoutOf({ loaded: 5, total: 10 * MiB }), "5 B / 10 MB");
  assert.equal(P.sizeWords(8 * MiB), "8 MB", "a size that stands still is said as ever");
  assert.equal(P.fractionOf({ loaded: 5, total: 10 }), 0.5);
  for (const p of [null, { loaded: 5, total: null }, { loaded: 0, total: 0 }]) assert.equal(P.fractionOf(p), null);
});

/** A clock run by hand: `tick(ms)` goes by, and what was set for then is run. */
function clock() {
  const c = { at: 1000, timers: [] };
  c.now = () => c.at;
  c.set = (fn, ms) => (c.timers.push({ fn, due: c.at + ms }), c.timers.at(-1));
  c.clear = (t) => void (c.timers = c.timers.filter((x) => x !== t));
  c.tick = (ms) => {
    c.at += ms;
    for (const t of c.timers.filter((x) => x.due <= c.at)) c.clear(t), t.fn();
  };
  return c;
}

test("a fast read moves the bar at most every 60 ms, and its last bytes are always said", () => {
  const c = clock();
  const said = [];
  const on = P.throttled((p) => said.push(p.loaded), 60, c);
  for (let i = 1; i <= 100; i++) {
    on({ loaded: i, total: 100 });
    c.tick(5);
  }
  assert.equal(said[0], 1);
  assert.equal(said.at(-1), 100);
  assert.ok(said.length <= 11, String(said.length));
  assert.equal(c.timers.length, 0);
});

test("a burst before the line stalls is said whole: the bar never stands short of what is in", () => {
  const c = clock();
  const said = [];
  const on = P.throttled((p) => said.push(p.loaded), 60, c);
  for (let i = 1; i <= 12; i++) on({ loaded: i, total: 100 });
  assert.deepEqual(said, [1]);
  c.tick(60);
  assert.deepEqual(said, [1, 12], "the newest, once its turn comes");
  on({ loaded: 13, total: null });
  on.stop();
  c.tick(500);
  on({ loaded: 14, total: 100 });
  assert.deepEqual(said, [1, 12], "nothing after the read is over");
  assert.equal(c.timers.length, 0);
});

test("a compressed answer's length is not the length of what is read", () => {
  const of = (h) => P.lengthOf({ headers: new Headers(h) });
  assert.equal(of({ "content-length": "10" }), 10);
  assert.equal(of({ "content-length": "10", "content-encoding": "gzip" }), null);
  assert.equal(of({}), null);
});

// ------------------------------------------------------------------ every reader says how far it has got

/** An answer of `size` bytes in `n` chunks, its length said or not; `cancelled` once its body is let go. */
function answer(size, n, { said = true, status = 200 } = {}) {
  const w = { cancelled: false, given: 0 };
  const chunk = Math.ceil(size / n);
  const body = new ReadableStream({
    async pull(c) {
      await tick();
      if (w.given >= size) return c.close();
      const len = Math.min(chunk, size - w.given);
      c.enqueue(new Uint8Array(len).fill(1 + (w.given / chunk) % 200));
      w.given += len;
    },
    cancel: () => void (w.cancelled = true),
  });
  w.res = new Response(body, { status, headers: said ? { "content-length": String(size) } : {} });
  return w;
}

test("fetchBounded: 40 MB read whole with no most, said as it comes in; with no length said, still whole", async () => {
  for (const said of [true, false]) {
    const w = answer(40 * MiB, 40, { said });
    globalThis.fetch = async () => w.res;
    const at = [];
    const got = await shared.fetchBounded("https://hub.tail/files/stream/abc", Infinity, signal(), (p) => at.push(p));
    assert.equal(got.s, "ok");
    assert.equal(got.bytes.byteLength, 40 * MiB);
    assert.equal(at.length, 40);
    assert.deepEqual(at.at(-1), { loaded: 40 * MiB, total: said ? 40 * MiB : null });
    assert.ok(at.every((p, i) => i === 0 || p.loaded > at[i - 1].loaded));
  }
});

const BLOCK = relay.RELAY_BLOCK;
/** A file of `size` bytes read by range over a line; `gate`: every read past the first waits while it is set. */
function ranged(size) {
  const w = { asked: 0, gate: null };
  const source = new relay.RelayRangeSource(async (offset, length) => {
    w.asked++;
    await tick();
    if (offset > 0 && w.gate) await w.gate;
    return { bytes: new Uint8Array(Math.min(length, size - offset)).fill(7), size };
  });
  w.url = held.holdLocalRange(source, () => source.close());
  return w;
}

test("a held range past 32 MiB is read whole over the line, said block by block", async () => {
  const size = 33 * MiB + 5;
  const w = ranged(size);
  const at = [];
  const got = await held.readHeldBounded(w.url, Infinity, signal(), (p) => at.push(p));
  assert.equal(got.s, "ok");
  assert.equal(got.bytes.byteLength, size);
  assert.ok(got.bytes.every((b) => b === 7));
  assert.equal(at.length, Math.ceil(size / BLOCK));
  assert.deepEqual(at[0], { loaded: BLOCK, total: size });
  assert.deepEqual(at.at(-1), { loaded: size, total: size });
  held.dropLocalFile(w.url);
});

test("a kept file's pieces are said as they are taken", async () => {
  const size = 9 * MiB;
  const at = [];
  const got = await X.readKeptPieces(async ({ offset, length }) => ({ bytes: new Uint8Array(Math.min(length, size - offset)), size, eof: offset + length >= size, media_type: "text/html", name: "a.html" }), {}, { relay: false, onProgress: (p) => at.push(p) });
  assert.equal(got.blob.size, size);
  assert.deepEqual(at.at(-1), { loaded: size, total: size });
  assert.ok(at.length >= 3);
});

test("readBody folds a body into a Blob, said as it comes, and lets go of it when stopped", async () => {
  const w = answer(20 * MiB, 20);
  const at = [];
  const blob = await P.readBody(w.res, { onProgress: (p) => at.push(p.loaded) });
  assert.equal(blob.size, 20 * MiB);
  assert.equal(at.at(-1), 20 * MiB);
  const cut = answer(20 * MiB, 20);
  await assert.rejects(P.readBody(cut.res, { stopped: () => cut.given >= 5 * MiB }), (e) => P.isStop(e));
  assert.ok(cut.cancelled && cut.given < 20 * MiB);
});

test("Cancel lets go of the read, keeps its size, and the next ask reads it whole", async () => {
  const size = 20 * MiB;
  const w = ranged(size);
  let open;
  w.gate = new Promise((r) => (open = r));
  const r = root(() => shared.useBytesAgain(() => w.url, Infinity));
  await until(() => r.progress() !== null, "its first block said");
  assert.equal(r.progress().total, size);
  r.cancel();
  await until(() => r.bytes().s === "stopped", "cancelled");
  assert.deepEqual(r.bytes(), { s: "stopped", size });
  assert.equal(r.progress(), null);
  assert.equal(r.dropped(), false, "a cancelled read is no dropped one: never read again by itself");
  open();
  w.gate = null;
  for (let i = 0; i < 20; i++) await tick();
  solid.flush();
  assert.equal(r.bytes().s, "stopped", "what was on its way lands nowhere");
  r.retry();
  await until(() => r.bytes().s === "ok", "read again");
  assert.equal(r.bytes().bytes.byteLength, size);
  held.dropLocalFile(w.url);
});

// ------------------------------------------------------------------ a text of any size

test("a log is loaded a window at a time past 4 MiB, to its very end, every line once", async () => {
  const line = (i) => `line ${String(i).padStart(7, "0")} — said\n`;
  const text = new TextEncoder().encode(Array.from({ length: 260_000 }, (_, i) => line(i)).join(""));
  assert.ok(text.byteLength > 5 * MiB);
  const range = async (offset, length) => ({ bytes: text.subarray(offset, offset + length), size: text.byteLength });
  let v = await S.firstWindow(range);
  let past = false;
  while (S.moreToShow(v)) {
    v = await S.nextWindow(v, range);
    past ||= v.loaded > 4 * MiB && S.moreToShow(v);
  }
  assert.ok(past, "Load more still offered past 4 MiB");
  assert.equal(v.loaded, text.byteLength);
  assert.equal(v.text, new TextDecoder().decode(text));
});

test("a long document is drawn in parts that are its own text in order, never cut in a list, a table or a fence", () => {
  const src = Array.from({ length: 3000 }, (_, i) =>
    [`## Part ${i}`, "", `Words of part ${i}, see [the guide][guide] and note[^1].`, "", "- one", "", "  still one", "", "- two", "", "```js", "const a = 1;", "", "const b = 2;", "```", "", "| a | b |", "|---|---|", "| 1 | 2 |", ""].join("\n"),
  ).join("\n") + "\n[guide]: https://example.com/guide\n\n[^1]: A footnote.\n";
  const parts = D.splitLong({ t: "md", text: src, start: 100 }, 4096);
  assert.ok(parts.length > 20);
  const DEF = "\n\n[guide]: https://example.com/guide\n";
  let at = 0;
  for (const p of parts) {
    const own = p.text.endsWith(DEF) && !src.startsWith(p.text, at) ? p.text.slice(0, -DEF.length) : p.text;
    assert.equal(p.start, 100 + at);
    assert.ok(src.startsWith(own, at));
    assert.equal((own.match(/^```/gm) ?? []).length % 2, 0, "no fence cut in two");
    assert.doesNotMatch(own, /^(?:- |  |\|)/, "never starts inside a list or a table");
    assert.ok(p.text.includes("[guide]: https://example.com/guide"), "its link still leads somewhere");
    at += own.length;
  }
  assert.equal(at, src.length);
  const small = { t: "md", text: "# Short\n", start: 0 };
  assert.deepEqual(D.splitLong(small), [small]);
});

/** `line(i)` for as many lines as make `bytes`. */
const linesOf = (bytes, line) => {
  const out = [];
  for (let i = 0, n = 0; n < bytes; i++) (out.push(line(i)), (n += out[i].length + 1));
  return out;
};
const PART = D.PART_CHARS;
/** The parts of a document as its Preview draws them, each no longer than twice a part's length and a table's head. */
const partsOf = (src) => {
  const parts = D.splitLong({ t: "md", text: src, start: 0 });
  const most = Math.max(...parts.map((p) => p.text.length));
  assert.ok(most <= 2 * PART + 200, `the longest part is ${most} characters`);
  return parts;
};

test("6 MB of one table is drawn in parts: every row once, in order, its head said again over each", () => {
  const rows = linesOf(6 * MiB, (i) => `| ${i} | value ${i} |`);
  const parts = partsOf(`# Orders\n\n| id | note |\n|---|:--:|\n${rows.join("\n")}\n\nAfter the table.\n`);
  assert.ok(parts.length > 60);
  for (const p of parts.slice(1, -1)) assert.ok(p.joins && p.text.startsWith("| id | note |\n|---|:--:|\n| "), p.text.slice(0, 60));
  assert.deepEqual(parts.flatMap((p) => p.text.split("\n").filter((l) => /^\| \d/.test(l))), rows);
  assert.ok(!parts.at(-1).text.includes("| id |") || parts.at(-1).joins);
  assert.ok(parts.at(-1).text.endsWith("After the table.\n"));
});

test("6 MB of one list is drawn in parts cut between its own items, a numbered one going on from its number", () => {
  const items = linesOf(6 * MiB, (i) => `- item ${i}\n  goes on\n  - inside ${i}`);
  const parts = partsOf(items.join("\n"));
  assert.ok(parts.length > 60);
  for (const p of parts) assert.match(p.text, /^- item \d+\n {2}goes on\n {2}- inside/);
  assert.equal(parts.map((p) => p.text).join(""), items.join("\n"));
  // Every item written "1.", as many are: each part's first says which it is, and what is inside it moves in with it.
  const numbered = linesOf(1 * MiB, (i) => `1. step ${i}\n   - inside ${i}`);
  let n = 0;
  for (const p of partsOf(numbered.join("\n"))) {
    const [, said, step] = /^(\d+)\. step (\d+)\n/.exec(p.text);
    assert.equal(Number(step), n);
    assert.equal(Number(said), n + 1);
    assert.ok(p.text.split("\n")[1].startsWith(" ".repeat(said.length + 2) + "- inside"), p.text.slice(0, 60));
    n += p.text.match(/^\d+\. /gm).length;
  }
  assert.equal(n, numbered.length);
});

test("6 MB of one fenced log is drawn as plain windows of whole lines, all of it, with nothing of its fence", () => {
  for (const [open, close] of [["\`\`\`log", "\`\`\`\n\nAfter the log.\n"], ["~~~", ""]]) {
    const log = linesOf(6 * MiB, (i) => `09:00:${i % 60} step ${i} | - done`).join("\n");
    const parts = partsOf(`Before.\n\n${open}\n${log}\n${close}`);
    const code = parts.filter((p) => p.t === "code");
    assert.ok(code.length > 60);
    assert.equal(code.map((p) => p.text).join(""), log);
    for (const p of code.slice(0, -1)) assert.ok(p.text.endsWith("\n"));
    assert.deepEqual([code[0].joins, code[1].joins, code[0].ends, code.at(-1).ends], [undefined, true, undefined, true]);
    assert.equal(parts[0].text, "Before.\n\n");
    if (close) assert.equal(parts.at(-1).text.trim(), "After the log.");
  }
});

test("a document with Windows line ends is cut as the same one with plain ones: tables, fenced blocks and lists", () => {
  const fences = Array.from({ length: 24_000 }, (_, i) => `## Step ${i}\n\n\`\`\`js\nconst a = ${i};\n\nconst b = a;\n\`\`\`\n`).join("\n");
  const docs = {
    table: `# Orders\n\n| id | note |\n|---|:--:|\n${linesOf(3 * MiB, (i) => `| ${i} | value ${i} |`).join("\n")}\n\nAfter the table.\n`,
    fences,
    log: `Before.\n\n\`\`\`log\n${linesOf(3 * MiB, (i) => `step ${i} done`).join("\n")}\n\`\`\`\n\nAfter the log.\n`,
    list: linesOf(1 * MiB, (i) => `1. step ${i}\n   - inside ${i}`).join("\n"),
    diagram: `Before.\n\n\`\`\`mermaid\ngraph TD\nA-->B\n\`\`\`\n\nAfter.\n`,
  };
  for (const [name, src] of Object.entries(docs)) {
    const parts = D.previewParts(src.replaceAll("\n", "\r\n"), true);
    // Compared as a yes or no: a diff of megabytes says nothing.
    assert.ok(isDeepStrictEqual(parts, D.previewParts(src, true)), name);
    if (name !== "diagram") assert.ok(parts.length > 10, `${name}: ${parts.length}`);
  }
  const crlf = (name) => D.previewParts(docs[name].replaceAll("\n", "\r\n"), true);
  for (const p of crlf("table").slice(1, -1)) assert.ok(p.text.startsWith("| id | note |\n|---|:--:|\n| "), "each part a table of its own");
  for (const p of crlf("fences")) assert.equal((p.text.match(/^```/gm) ?? []).length % 2, 0, "no fenced block cut in two");
  assert.ok(crlf("log").filter((p) => p.t === "code").length > 10, "a long log as plain windows");
  assert.deepEqual(crlf("diagram").map((p) => p.t), ["md", "mermaid", "md"]);
  // Drawn whole, it is its prose alone, its line ends read the same.
  assert.deepEqual(D.previewParts("# A\r\n\r\nb\r\n", false), [{ t: "md", text: "# A\n\nb\n", start: 0 }]);
});

test("a line of 60,000 spaces is read once, under a table's head or not", () => {
  const gap = " ".repeat(60_000);
  const lines = [`| a | b${gap}|`, `|---|---${gap}x`, `|---|${gap}x`, `---${gap}|${gap}x`, `---${gap}x`, "After."];
  const t = performance.now();
  const parts = D.splitLong({ t: "md", text: lines.join("\n"), start: 0 }, 200_000);
  assert.ok(performance.now() - t < 500, `${Math.round(performance.now() - t)} ms`);
  assert.equal(parts.map((p) => p.text).join(""), lines.join("\n"));
  // Still a table's rule, however many spaces it ends in.
  const rows = Array.from({ length: 200 }, (_, i) => `| ${i} | v |`);
  for (const rule of ["|---|---|", "|---|---", "---|---", " | :--- | ---: | ", `|---|---|${" ".repeat(500)}`]) {
    const cut = D.splitLong({ t: "md", text: `| a | b |\n${rule}\n${rows.join("\n")}`, start: 0 }, 1000);
    assert.ok(cut.length > 1 && cut.slice(1).every((p) => p.text.startsWith(`| a | b |\n${rule}\n| `)), JSON.stringify(rule.slice(0, 20)));
  }
});

test("one endless item or row is cut inside itself alone, and one that opens with no space where its spaces start", () => {
  const most = 4096;
  const split = (text) => D.splitLong({ t: "md", text, start: 0 }, most);
  const long = Array.from({ length: 4000 }, (_, i) => `word${i}`).join(" ");
  // After a list and after a table, each a part and more long already.
  const items = Array.from({ length: 450 }, (_, i) => `- item ${i}`);
  const list = split([...items, `- ${long}`].join("\n"));
  assert.ok(list.some((p) => p.text.startsWith("- word0 word1 ")), "the item starts a part of its own");
  assert.deepEqual(list.flatMap((p) => p.text.split("\n").filter((l) => /^- item \d+$/.test(l))), items, "no item before it is cut");
  const head = "| a | b |\n|---|---|\n";
  const rows = Array.from({ length: 450 }, (_, i) => `| ${i} | v |`);
  const table = split(`${head}${rows.join("\n")}\n| long | ${long} |`);
  assert.ok(table.some((p) => p.text.startsWith(`${head}| long | word0 `)), "the row starts a part of its own, under the table's head");
  assert.deepEqual(table.flatMap((p) => p.text.split("\n").filter((l) => /^\| \d+ \| v \|$/.test(l))), rows, "no row before it is cut");
  // An address or a hash of three parts' length, then words.
  const opens = "x".repeat(3 * most);
  const parts = split(`${opens} ${long}`);
  assert.equal(parts[0].text, `${opens} `);
  assert.ok(parts.length > 4 && parts.slice(1).every((p) => p.text.length <= 2 * most));
  assert.equal(parts.map((p) => p.text).join(""), `${opens} ${long}`);
  assert.equal(split(`${opens} `).length, 1, "nothing after its space: one part");
});

test("a picture written in a long document stays with what names it, however long its line", () => {
  const data = (i) => String.fromCharCode(65 + i).repeat(200_000);
  const shapes = {
    "words for its name": (i) => `![Setup step ${i}, the first screen](data:image/png;base64,${data(i)})`,
    "an address set apart": (i) => `[image${i}]: <data:image/png;base64,${data(i)}>`,
    "an HTML tag": (i) => `<img alt="Setup step ${i}" width="600" src="data:image/png;base64,${data(i)}">`,
    "a table's row": (i) => `| ${i} | ![Setup step ${i}](data:image/png;base64,${data(i)}) |`,
    "a list's item": (i) => `- Setup step ${i} ![the first screen](data:image/png;base64,${data(i)}) then the next`,
  };
  for (const [name, shape] of Object.entries(shapes)) {
    const own = Array.from({ length: 12 }, (_, i) => shape(i));
    const table = name === "a table's row";
    const src = table ? `| n | screen |\n|---|---|\n${own.join("\n")}\n` : own.map((l, i) => `## Step ${i}\n\nSee ![][image${i}] and go on.\n\n${l}\n`).join("\n");
    const parts = D.previewParts(src, true);
    assert.ok(parts.length >= 6, `${name}: ${parts.length} parts`);
    const said = parts.flatMap((p) => p.text.split("\n")).filter((l) => /([A-L])\1{99}/.test(l));
    assert.ok(said.every((l) => own.includes(l)), `${name}: its bytes only ever in its own whole line`);
    assert.ok(own.every((l) => said.includes(l)), `${name}: none lost`);
    if (table) assert.ok(parts.every((p) => p.text.startsWith("| n | screen |\n|---|---|\n")), "every part a table of its own");
  }
});

test("a quote, a nested list, a paragraph and one endless line are bounded too, and nothing of them is lost", () => {
  const flat = (s) => s.replace(/\s+/g, " ").trim();
  for (const src of [
    linesOf(1 * MiB, (i) => `> said ${i}`).join("\n"),
    `- root\n${linesOf(1 * MiB, (i) => `  - inside ${i}`).join("\n")}`,
    linesOf(1 * MiB, (i) => `words ${i} go on`).join("\n"),
    linesOf(1 * MiB, (i) => `words ${i} go on`).join(" "),
    `\`\`\`\n${"x".repeat(1 * MiB)}\n\`\`\``,
  ]) {
    const parts = partsOf(src);
    assert.ok(parts.length >= 10, src.slice(0, 40));
    assert.equal(flat(parts.map((p) => p.text).join(parts[0].t === "code" ? "" : "\n")), flat(src.replaceAll("\`\`\`", "")));
  }
});

// ------------------------------------------------------------------ a large table

test("a table's first bytes are cut after a whole line, whatever they are encoded in", () => {
  const u8 = (s) => new TextEncoder().encode(s);
  assert.equal(T.wholeLines(u8("a,b\n1,2\n3,")), 8);
  assert.equal(T.wholeLines(u8("abc—").subarray(0, 5)), 3, "one long line: no half character");
  const le = new Uint8Array(Buffer.from("\ufeffa,b\n1,2\n3", "utf16le"));
  assert.equal(T.wholeLines(le), 18);
});

test("the start of a large CSV or NDJSON is its first whole rows, said cut, and never written back", () => {
  const csv = new TextEncoder().encode(`id,note\n1,"two\nlines"\n2,plain\n3,"open\n`);
  const d = T.readData(csv, "csv", "a.csv", "", { keepSource: true, start: true });
  assert.deepEqual(d.table.rows, [["1", "two\nlines"], ["2", "plain"]], "a record left open is no row of the file's");
  assert.equal(d.table.truncated, true);
  assert.equal(d.source, undefined, "only read in part: no edit writes it back");
  const nd = T.readData(new TextEncoder().encode('{"a":1}\n{"a":2}\n'), "ndjson", "a", "", { start: true });
  assert.equal(nd.table.rows.length, 2);
  assert.equal(nd.table.truncated, true);
  assert.equal(nd.errors, 0);
  assert.equal(T.readData(csv, "csv", "a.csv").table.truncated, false, "a whole file is not said cut");
});

// ------------------------------------------------------------------ a large picture

test("an SVG of 12 MB is drawn from a data: address of its own bytes, never a blob:", () => {
  const svg = new TextEncoder().encode(`<svg xmlns="http://www.w3.org/2000/svg">${"<path d='M0 0h1'/>".repeat(700_000)}</svg>`);
  assert.ok(svg.byteLength > 12 * MiB);
  const url = IR.fileUrl(svg, IR.SVG);
  assert.ok(url.startsWith("data:image/svg+xml;base64,"));
  assert.ok(Buffer.from(url.slice(url.indexOf(",") + 1), "base64").equals(Buffer.from(svg)));
  for (const n of [0, 1, 2, 3, 0x8000 - 1, 0x8000, 0x8000 + 1, 100_001]) {
    const b = new Uint8Array(n).map((_, i) => (i * 31) & 255);
    assert.equal(IR.base64(b), Buffer.from(b).toString("base64"), String(n));
  }
});

test("a large .svgz opens; a gzip bomb never does", async () => {
  const body = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg">${Array.from({ length: 400_000 }, (_, i) => `<path d="M${i} ${(i * 7919) % 1000}h1"/>`).join("")}</svg>`);
  assert.ok(body.length > 8 * MiB);
  const gz = new Uint8Array(gzipSync(body));
  assert.ok(Buffer.from(await SAFE.gunzipBounded(gz, SAFE.svgzMost(gz.byteLength))).equals(body));
  const bomb = new Uint8Array(gzipSync(Buffer.alloc(80 * MiB)));
  await assert.rejects(SAFE.gunzipBounded(bomb, SAFE.svgzMost(bomb.byteLength)));
  assert.equal(SAFE.svgzMost(1e12), SAFE.SVGZ_CEILING);
  // Its base64 address fits the longest text a browser holds (2^29 - 24 characters), with room for what comes before it.
  assert.ok(Math.ceil(SAFE.SVGZ_CEILING / 3) * 4 + 64 < 2 ** 29 - 24);
});

test("a card unpacks an .svgz to no more than it reads of any file, however small it is squeezed", async () => {
  const drawing = (n) => Buffer.concat([Buffer.from('<svg xmlns="http://www.w3.org/2000/svg">'), Buffer.alloc(n, " "), Buffer.from("</svg>")]);
  const past = new Uint8Array(gzipSync(drawing(40 * MiB)));
  assert.ok(past.byteLength < 128 << 10, "tiny as it stands");
  assert.equal(await SAFE.svgBytes(past, true), null, "said by its kind and size");
  assert.equal((await SAFE.svgBytes(past, false)).byteLength, drawing(40 * MiB).length, "opened, it is drawn");
  const small = drawing(1 * MiB);
  assert.ok(Buffer.from(await SAFE.svgBytes(new Uint8Array(gzipSync(small)), true)).equals(small));
  const plain = new Uint8Array(drawing(10));
  assert.equal(await SAFE.svgBytes(plain, true), plain);
  await assert.rejects(SAFE.svgBytes(new Uint8Array(gzipSync(Buffer.alloc(80 * MiB))), false), SAFE.OpensPast);
  // Damaged is damaged, in a card too: never said to be only large.
  await assert.rejects(SAFE.svgBytes(new Uint8Array([0x1f, 0x8b, 1, 2, 3]), true));
});

test("a reply reads an SVG past SVG_MOST by itself no more than an ask does; a photograph up to its own most", () => {
  assert.equal(IR.inlineAutoMost("out/Site plan.svg"), IR.SVG_MOST);
  assert.equal(IR.inlineAutoMost("/w/PLAN.SVG"), IR.SVG_MOST);
  for (const p of ["shot.png", "a.jpeg", "svg", "x.svg.png"]) assert.equal(IR.inlineAutoMost(p), IR.INLINE_AUTO_MOST);
});

// ------------------------------------------------------------------ let go of

test("what waits on a stalled read is free the moment it is let go of", async () => {
  const ctl = new AbortController();
  const never = P.untilAborted(new Promise(() => {}), ctl.signal);
  ctl.abort();
  await assert.rejects(never, (e) => P.isStop(e));
  await assert.rejects(P.untilAborted(Promise.resolve(1), ctl.signal), (e) => P.isStop(e));
  assert.equal(await P.untilAborted(Promise.resolve(1), new AbortController().signal), 1);
});

// ------------------------------------------------------------------ no word of it on screen

test("no viewer, card or trouble says a file is too large, nor sends a reader to a gate", () => {
  /** Words about something sent up or brought in, an icon, a theme, a drag or a dictation: a most of its own, never a file being opened or edited. */
  const UPLOADS = new Set(["pictures.ts", "dictation/session.ts", "files/desktopNative.ts", "wiki/editing.ts", "viz/view.ts", "settings/integrations/iconParse.ts", "settings/integrations/roster.gen.ts", "appearance/importExport.ts", "settings/appearance/ThemeFiles.tsx"]);
  const found = [];
  const walk = (dir) => {
    for (const f of readdirSync(dir)) {
      const p = join(dir, f);
      if (statSync(p).isDirectory()) {
        if (f !== "vendor") walk(p);
        continue;
      }
      if (!/\.tsx?$/.test(f)) continue;
      const rel = relative(SRC, p);
      const file = ts.createSourceFile(p, readFileSync(p, "utf8"), ts.ScriptTarget.ES2022, false, f.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
      const see = (n) => {
        const words = ts.isStringLiteralLike(n) || ts.isJsxText(n) || n.kind === ts.SyntaxKind.TemplateHead || n.kind === ts.SyntaxKind.TemplateMiddle || n.kind === ts.SyntaxKind.TemplateTail ? n.text : "";
        if (/too (?:large|big)\b|Load preview \(|draws it all at once/i.test(words) && !UPLOADS.has(rel)) found.push(`${rel}: ${words.trim()}`);
        ts.forEachChild(n, see);
      };
      see(file);
    }
  };
  walk(SRC);
  // Between the reader and its caller alone: matched by the caller, which reads on by range (`shownOverLine`).
  assert.deepEqual(found.sort(), ["deliverables/hubBridge.ts: Too large to show", "files/stream.ts: Too large to show", "files/threadFile.ts: Too large to show", "files/threadFile.ts: Too large to show"]);
});
