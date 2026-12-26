// The Terminal against xterm.js itself (its parser and its answers, no page): what a program's output can make this
// device send to the shell. Every query xterm.js 6 answers is asked, live and drawn again, and nothing goes; keys and
// pastes go through both. The pane's own wiring, in a browser on a real shell: `terminal-pty-e2e.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

registerHooks({ resolve: (name, at, next) => next(/^\.\/[\w-]+$/.test(name) && at.parentURL?.includes("/src/terminal/") ? `${name}.ts` : name, at) });
// xterm.js's bundle looks for a page's globals as it loads; its parser and buffers need none of them.
globalThis.self ??= globalThis;
globalThis.window ??= globalThis;
const xterm = await import("@xterm/xterm");
const Terminal = xterm.Terminal ?? xterm.default.Terminal;
const { muteHostQueries, stripHostReplies, typedOnly } = await import("../src/terminal/hostReplies.ts");
const { takeCopies } = await import("../src/terminal/clipboard.ts");
const { Replay } = await import("../src/terminal/replay.ts");

const ST = "\x1b\\";
/** Every query, by name, as a program asks it. */
const QUERIES = {
  DA1: "\x1b[c",
  "DA1, 0": "\x1b[0c",
  DA2: "\x1b[>c",
  DA3: "\x1b[=c",
  "DSR, status": "\x1b[5n",
  "DSR, position": "\x1b[6n",
  "DEC DSR": "\x1b[?6n",
  "DECRQM, DEC": "\x1b[?2026$p",
  "DECRQM, ANSI": "\x1b[4$p",
  "DECRQSS, cursor": `\x1bP$q q${ST}`,
  "DECRQSS, margins": `\x1bP$qr${ST}`,
  "OSC 4": "\x1b]4;1;?\x07",
  "OSC 4, chained": "\x1b]4;1;?;2;?\x07",
  "OSC 10": "\x1b]10;?\x07",
  "OSC 10, chained": "\x1b]10;?;?\x07",
  "OSC 11": `\x1b]11;?${ST}`,
  "OSC 11, set and asked": "\x1b]11;rgb:00/00/00;?\x07",
  "OSC 12": "\x1b]12;?\x07",
  "OSC 52": "\x1b]52;c;?\x07",
  "focus reports on": "\x1b[?1004h",
};
const write = (t, s) => new Promise((drawn) => t.write(s, drawn));

/** A terminal wired as a pane is: its queries taken, its output's copies, and what it says filtered by the replay. */
function wired() {
  const t = new Terminal({ allowProposedApi: true, cols: 80, rows: 24 });
  const raw = [];
  const sent = [];
  const copies = [];
  const replay = new Replay();
  muteHostQueries(t.parser);
  takeCopies(t.parser, () => !replay.running, (w) => copies.push(w));
  t.onData((d) => {
    raw.push(d);
    const s = replay.running ? typedOnly(d) : stripHostReplies(d);
    if (s) sent.push(s);
  });
  return { t, raw, sent, copies, replay };
}

test("unwired, xterm.js answers: the queries here are ones it knows", async () => {
  const t = new Terminal({ allowProposedApi: true, cols: 80, rows: 24 });
  const said = [];
  t.onData((d) => said.push(d));
  for (const name of ["DA1", "DA2", "DSR, status", "DSR, position", "DECRQM, DEC", "DECRQM, ANSI", "DECRQSS, cursor", "focus reports on"]) {
    said.length = 0;
    await write(t, QUERIES[name]);
    assert.equal(said.length, 1, `${name}: ${JSON.stringify(said)}`);
  }
});

test("a history that holds every query, drawn again, types nothing, and copies nothing", async () => {
  const { t, sent, copies, replay } = wired();
  for (const [name, q] of Object.entries(QUERIES)) {
    await write(t, `before ${name}\r\n${q}after\r\n`);
    assert.deepEqual(sent, [], name);
  }
  await write(t, "\x1b]52;c;b2xk\x07");
  assert.deepEqual(copies, [], "a copy from before is not made again");
  // In one piece too, cut across two writes, and once it has ended.
  const all = Object.values(QUERIES).join("");
  t.write(all.slice(0, 31));
  await write(t, all.slice(31));
  await new Promise((done) => replay.end((drawn) => t.write("", drawn), done));
  assert.deepEqual(sent, []);
});

test("live, the node answers: xterm.js sends nothing but its focus report; a copy is made", async () => {
  const { t, sent, copies, replay } = wired();
  await new Promise((done) => replay.end((drawn) => t.write("", drawn), done));
  for (const [name, q] of Object.entries(QUERIES)) if (name !== "focus reports on") await write(t, q);
  assert.deepEqual(sent, []);
  await write(t, QUERIES["focus reports on"]);
  assert.deepEqual(sent, ["\x1b[O"], "a program that turns them on now is told how it stands");
  await write(t, "\x1b]52;c;aGk=\x07");
  assert.deepEqual(copies, ["hi"]);
  // Setting a colour is still xterm.js's own, never an answer.
  await write(t, "\x1b]11;rgb:10/20/30\x07");
  assert.equal(sent.length, 1);
});

test("what was missed while the line was away (M2) copies nothing and answers nothing; what comes once it is watched again does", async () => {
  const { t, sent, copies, replay } = wired();
  const drawn = () => new Promise((done) => replay.end((mark) => t.write("", mark), done));
  await drawn();
  // As a pane does: `resubscribing`, what was missed, `resubscribed`, and what is said next, all given at once.
  replay.begin();
  t.write(`${Object.values(QUERIES).join("")}\x1b]52;c;b2xk\x07missed`);
  const live = drawn();
  await live;
  t.write("\x1b]52;c;bmV3\x07");
  await write(t, "");
  assert.deepEqual(copies, ["new"]);
  assert.deepEqual(sent, []);
});

test("a key typed while output is drawn again still goes", async () => {
  const { t, sent } = wired();
  t.write("x".repeat(5000) + QUERIES.DA1);
  for (const k of ["l", "s", "\r", "\x1b[A", "\x1b"]) t.input(k, true);
  await write(t, "");
  assert.deepEqual(sent, ["l", "s", "\r", "\x1b[A", "\x1b"]);
});

test("a reset written in turn wipes what was still to be drawn, once; the window after it stands alone", async () => {
  const { t } = wired();
  const lines = () => Array.from({ length: t.buffer.active.length }, (_, i) => t.buffer.active.getLine(i).translateToString(true)).filter(Boolean);
  t.write("one\r\ntwo\r\n");
  t.write("\x1b[?1049h\x1b[31mhalf a sequ\x1b]0;tit");
  t.write(Uint8Array.of(0x1b, 0x63));
  await write(t, "one\r\ntwo\r\nthree");
  assert.deepEqual(lines(), ["one", "two", "three"]);
  assert.equal(t.buffer.active.type, "normal");
  // What `reset()` at once does instead: the lines still waiting are drawn after it.
  const u = new Terminal({ allowProposedApi: true, cols: 80, rows: 24 });
  u.write("one\r\n");
  u.reset();
  await write(u, "one\r\n");
  assert.equal(u.buffer.active.getLine(1).translateToString(true), "one", "drawn twice");
});
