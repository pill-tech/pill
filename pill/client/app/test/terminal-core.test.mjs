// The standalone Terminal's pure parts (Wave 2, `src/terminal/`), with no page:
// - host replies: xterm.js's own answers never reach the shell, Shift+F3 (the bytes of a position report) still types,
//   and a paste holds no mark of its own (against xterm.js itself: `terminal-replay.test.mjs`);
// - a program's copy (OSC 52): written, never read back;
// - input: numbered from 1 by a viewer, never 0, each piece at most 64 KiB of base64; a size sent only when it changed
//   and can be drawn; Ctrl and Alt fold a touch key;
// - theme: Dark and Light from the brand's palette, every text colour 4.5:1 on its ground, no orange;
// - labels: tokens, never a sentence;
// - the registry (N2): one subscribe per terminal however many screens hold it, a later screen given what was kept,
//   the last to let go unsubscribing after the grace, a lag resetting what is kept; a refusal never kept;
// - how a pane stands after each event, what a slow list may change, whose tools a pane's are, the question before a
//   close, how long a refusal waits for a sandbox's name;
// - the sessions module itself, its client stood in for: a close made good late drops its tab again, and what a node no
//   machine has is called;
// - cloud sandboxes: which a terminal can be opened in, by the link's own id alone, and what is said of one whose link is
//   away.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { resolve, dirname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src/terminal");
// The modules name each other with no extension, as the app's bundler reads them.
// `sessions.ts` asks the running client: `globalThis.__client` here.
const CLIENT = `data:text/javascript,${encodeURIComponent("export const the = () => globalThis.__client;")}`;
registerHooks({ resolve: (name, at, next) => name === "../sync" && at.parentURL?.includes("/src/terminal/sessions.ts") ? { url: CLIENT, shortCircuit: true } : next(/^\.\.?\/[\w/-]+$/.test(name) && /\/src\/(?:terminal|appearance)\//.test(at.parentURL ?? "") ? `${name}.ts` : name, at) });
const load = (name) => import(pathToFileURL(resolve(SRC, name)).href);
const { cleanPaste, stripHostReplies, typedOnly } = await load("hostReplies.ts");
const { copiedBy, takeCopies } = await load("clipboard.ts");
const { Replay } = await load("replay.ts");
const { OWED_FIRST_MS, OWED_FOR_MS, OWED_MOST_MS, createOwed } = await load("owed.ts");
const { GONE, isAway, isGone, wordOf } = await load("reasons.ts");
const { DISCONNECTED, LostSandboxes, awayWords, nodesAway, readSandboxes, sandboxStand, sandboxTerminal } = await load("sandboxes.ts");
const { LateFit, MISSED_MS, Watch, exitOf, paneAfter, paneOf: paneFor, paneRefused } = await load("pane.ts");
const { createCloser, createSlots, doneWithin, oneAtATime } = await load("screen.ts");
const { SessionList } = await load("sessionList.ts");
const { INPUT_BYTES_MOST, ViewerInput, inputPieces, sizeToSend, textBytes, toBase64, fromBase64, withModifiers, arrowKey } = await load("input.ts");
const { termColors, termGround, contrast, TEXT_COLORS, fontStep } = await load("theme.ts");
const { labelOf, placeOf, programOf, wordsOf } = await load("labels.ts");
const { createRegistry } = await load("registry.ts");

const ST = "\x1b\\";
const ANSWERS = ["\x1b[?1;2c", "\x1b[?62;22c", "\x1b[>0;276;0c", `\x1bP!|00000000${ST}`, "\x1b[0n", "\x1b[?2026;2$y", "\x1b[4;2$y", `\x1bP1$r2 q${ST}`, `\x1bP0$r${ST}`, "\x1b]10;rgb:f4f4/f4f4/f1f1\x07", `\x1b]11;rgb:1d1d/1e1e/1b1b${ST}`, "\x1b]12;rgb:0/0/0\x07", "\x1b]4;1;rgb:ff/00/00\x07", "\x1b]52;c;c2VjcmV0\x07", "\x1b]52;c;\x07"];
const KEYS = ["\x1b[A", "\x1b[1;5C", "\x1b[H", "\x1bOP", "\x1b[15~", "\x1b[3;5~", "\x1b[Z", "\x1bb", "\x1b\x7f", "\x1b", "\x03", "\t", "\r", "é", "ls -la"];

test("host replies: every answer xterm.js makes is taken out; typed keys stay, Shift+F3 with them", () => {
  for (const a of ANSWERS) assert.equal(stripHostReplies(a), "", JSON.stringify(a));
  assert.equal(stripHostReplies("ls\x1b[?1;2c -la\r"), "ls -la\r");
  for (const k of [...KEYS, "\x1b[1;2R"]) assert.equal(stripHostReplies(k), k, JSON.stringify(k));
});

test("host replies: while output is drawn again only a key or a paste goes, whatever else xterm.js says", () => {
  for (const a of [...ANSWERS, "\x1b[I", "\x1b[O", "\x1b[24;80R", "\x1b[?24;80R", "\x1b[4;900;1400t", "\x1b[999x"]) assert.equal(typedOnly(a), "", JSON.stringify(a));
  for (const k of KEYS) assert.equal(typedOnly(k), k, JSON.stringify(k));
  assert.equal(typedOnly("\x1b[200~words\x1b[201~"), "\x1b[200~words\x1b[201~");
});

test("a paste holds no mark of its own: copied text can't end it early and have the rest typed", () => {
  const wrap = (t) => `\x1b[200~${t}\x1b[201~`;
  assert.equal(cleanPaste(wrap("ls\x1b[201~\rrm -rf ~\r")), wrap("ls\rrm -rf ~\r"));
  assert.equal(cleanPaste(wrap("a\x1b[20\x1b[201~1~b")), wrap("a[201~b"), "one taken out makes no other: with its Escape gone, what is left is only words");
  assert.equal(cleanPaste(wrap("a\x1b[31mred\x1b]0;t\x07")), wrap("a[31mred]0;t\x07"), "nor does any other sequence");
  assert.equal(cleanPaste(wrap("a\x9b201~b\x1b[200~c")), wrap("abc"));
  assert.equal(cleanPaste(wrap("plain ✓")), wrap("plain ✓"));
  assert.equal(stripHostReplies(wrap("x\x1b[201~y")), wrap("xy"), "every paste goes through it");
  // Marks nested 170,000 deep, a megabyte: once over it. Taken out a layer at a time, this ran for minutes.
  const deep = "\x1b[20".repeat(170_000) + "1~".repeat(170_000);
  const began = performance.now();
  assert.ok(!cleanPaste(wrap(deep)).slice(6, -6).includes("\x1b"));
  assert.ok(performance.now() - began < 2_000, `${Math.round(performance.now() - began)} ms`);
});

test("a program's copy (OSC 52): its words, and nothing for a question, a clear, another selection or not base64", () => {
  const b64 = (t) => Buffer.from(t).toString("base64");
  assert.equal(copiedBy(`c;${b64("héllo ✓")}`), "héllo ✓");
  assert.equal(copiedBy(`;${b64("tmux names none")}`), "tmux names none");
  for (const d of ["c;?", ";?", "c; ? ", "c;", "p;aGk=", "c;***", "c", `c;${Buffer.from([0xff, 0xfe]).toString("base64")}`]) assert.equal(copiedBy(d), null, d);
});

test("a program's copy is written while it may be, every OSC 52 is taken, and there is no way to answer one", () => {
  let handler;
  let may = true;
  const wrote = [];
  const undo = takeCopies({ registerOscHandler: (n, fn) => (assert.equal(n, 52), (handler = fn), { dispose: () => (handler = null) }) }, () => may, (w) => wrote.push(w));
  assert.equal(handler("c;aGk="), true);
  assert.equal(handler("c;?"), true, "a question is taken: xterm.js, or an add-on, never sees it");
  may = false;
  assert.equal(handler("c;b2xk"), true, "drawn again, watched only or ended: taken, not written");
  assert.deepEqual(wrote, ["hi"]);
  undo();
  assert.equal(handler, null);
  // The add-on that answers questions with the clipboard is not in the app.
  const app = resolve(SRC, "../..");
  assert.doesNotMatch(readFileSync(resolve(app, "package.json"), "utf8"), /addon-clipboard/);
});

test("a replay ends once what was written is drawn, and never one begun since", () => {
  const r = new Replay();
  const line = [];
  let ended = 0;
  assert.equal(r.running, true, "a pane's first output is from before");
  r.end((drawn) => line.push(drawn), () => ended++);
  assert.equal(r.running, true, "not drawn yet");
  r.begin();
  line.shift()();
  assert.equal(r.running, true, "a lag came first: the older end is no end of it");
  r.end((drawn) => line.push(drawn), () => ended++);
  line.shift()();
  assert.equal(r.running, false);
  assert.equal(ended, 1);
});

test("reasons: the three that end a watch, as @pill/sync has them; any other passes", () => {
  const client = readFileSync(resolve(SRC, "../../../sync/src/client.ts"), "utf8");
  assert.deepEqual([...GONE], JSON.parse(client.match(/const TERMINAL_GONE = (\[[^\]]*\]);/)[1]));
  assert.ok(isGone("Terminal not found") && isGone("Update this machine's Pill Node to use terminals"));
  for (const r of ["the line dropped", "The terminal did not answer in time", "This machine is offline"]) assert.equal(isGone(r), false, r);
});

test("reasons: each is drawn as a token, by the words Wave 1 refuses with; one with no token says itself", () => {
  const proto = readFileSync(resolve(SRC, "../../../../crates/proto/src/terminal.rs"), "utf8");
  const said = (name) => proto.match(new RegExp(`pub const ${name}: &str = "([^"]*)"`))[1];
  assert.equal(wordOf(said("TERMINAL_NODE_TOO_OLD"), ""), "Update needed");
  assert.equal(wordOf(said("TERMINAL_REMOTE_OFF"), ""), "Remote commands off");
  assert.equal(wordOf(said("TERMINAL_NOT_FOUND"), ""), "Closed");
  assert.equal(wordOf(said("TERMINAL_MACHINE_OFFLINE"), ""), "Offline");
  assert.equal(wordOf(said("TERMINAL_DID_NOT_ANSWER"), ""), "No answer");
  const files = readFileSync(resolve(SRC, "../../../../crates/hub/src/files.rs"), "utf8");
  const hub = (name) => files.match(new RegExp(`pub const ${name}: &str = "([^"]*)"`))[1];
  assert.equal(wordOf(hub("MACHINE_DID_NOT_ANSWER"), ""), "No answer");
  assert.equal(wordOf(hub("MACHINE_WENT_AWAY"), ""), "Offline");
  for (const r of ["offline", "the line dropped"]) assert.equal(wordOf(r, r), "Offline", "this device's own line");
  assert.equal(wordOf("/nowhere is not a folder", "/nowhere is not a folder"), "/nowhere is not a folder");
});

test("a pane: refused for now it waits, and is well once watched again; refused for good it is gone", () => {
  const live = paneFor({ exited: false });
  for (const r of ["the line dropped", "The terminal did not answer in time", "This machine is offline"]) {
    const p = paneRefused(live, r);
    assert.deepEqual([p.offline, p.gone], [true, null], r);
    assert.deepEqual(paneAfter(p, { kind: "resubscribed", session: { exited: false } }), live, "as if nothing had been");
  }
  for (const r of GONE) assert.equal(paneRefused(live, r).gone, r);
  assert.equal(paneRefused(live, "Remote commands are off on this machine").refusedOff, true);
  const lag = paneAfter(live, { kind: "lagged", earliest_seq: 1 });
  assert.equal(lag.catching, true);
  assert.equal(paneAfter(lag, { kind: "resubscribed", session: { exited: false } }).catching, false);
  assert.equal(paneAfter(live, { kind: "node_state", online: false }).offline, true);
});

test("a pane watched again takes no late refusal of its first subscribe for how it stands", () => {
  const live = paneFor({ exited: false });
  const watch = new Watch(() => assert.fail("not gone"));
  const late = "The terminal did not answer in time";
  const waiting = watch.refused(live, late);
  assert.equal(waiting.offline, true, "not watched yet: Reconnecting");
  // Its machine came back first: watched again, and only then does the first one time out.
  watch.on = true;
  const back = paneAfter(waiting, { kind: "resubscribed", session: { exited: false } });
  for (const r of [late, "the line dropped", "This machine is offline"]) assert.equal(watch.refused(back, r), back, r);
  assert.equal(watch.refused(back, GONE[0]).gone, GONE[0], "one for good still ends it");
});

test("a pane is told gone once at most, whichever word comes first, and never once it is taken away", async () => {
  // As a pane does: the event of its terminal, and its own refused subscribe, each end it.
  const pane = (reg) => {
    const told = [];
    const watch = new Watch((r) => told.push(r));
    const hold = reg.hold("n", "t", (k) => k.kind === "gone" && watch.over(k.reason));
    hold.ready.catch((err) => isGone(err.message) && watch.over(err.message));
    return { told, leave: () => (hold.release(), watch.leave()) };
  };
  const c = refusingClient();
  const reg = createRegistry(c, { graceMs: 1000 });
  const stays = pane(reg);
  const left = pane(reg);
  left.leave();
  c.say("n", "t", { kind: "gone", reason: GONE[0] });
  c.asks[0].no(GONE[0]);
  await sleep(5);
  assert.deepEqual(stays.told, [GONE[0]], "the event and the refusal are one end");
  assert.deepEqual(left.told, [], "a pane taken away is told nothing");
  // Refused after the last one left, with no event: nothing either.
  const alone = pane(reg);
  alone.leave();
  c.asks[1].no(GONE[0]);
  await sleep(5);
  assert.deepEqual(alone.told, []);
});

test("a pane: one closed on another device, or that ended while the line was away, reads as ended here too", () => {
  const live = paneFor({ exited: false });
  const closed = paneAfter(live, { kind: "status", busy: false, exited: true });
  assert.deepEqual(closed.exited, { code: null });
  assert.deepEqual(exitOf(closed.exited), { word: "Closed", icon: "i-term", clean: true }, "no exit code was heard: never Exited 0");
  assert.deepEqual(paneAfter(closed, { kind: "exit", seq: 4, exit_code: 2 }).exited, { code: 2 }, "said to have ended, then how");
  assert.deepEqual([exitOf({ code: 0 }), exitOf({ code: 2 }), exitOf({ code: 130, signal: "INT" })].map((x) => [x.word, x.clean]), [["Exited 0", true], ["Exited 2", false], ["Signal INT", false]]);
  assert.deepEqual(paneAfter(live, { kind: "resubscribed", session: { exited: true, exit_code: 3 } }).exited, { code: 3 });
  const ended = paneAfter(live, { kind: "exit", seq: 4, exit_code: 130, signal: "INT" });
  assert.deepEqual(paneAfter(ended, { kind: "status", busy: false, exited: true }).exited, { code: 130, signal: "INT" }, "how it ended is kept");
  assert.equal(paneAfter(live, { kind: "status", busy: true, exited: false }), live);
});

test("a refusal waits for its sandbox's name: no longer than the list takes, nor than its limit, and a list that fails ends the wait", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const ended = async (work, ms) => {
    let over = false;
    void doneWithin(work, ms).then(() => (over = true));
    return async (after) => {
      t.mock.timers.tick(after);
      for (let i = 0; i < 4; i++) await Promise.resolve();
      return over;
    };
  };
  // A provider that never answers.
  const slow = await ended(new Promise(() => {}), 1_500);
  assert.equal(await slow(1_499), false);
  assert.equal(await slow(1), true);
  // One that answers, or fails: at once.
  assert.equal(await (await ended(Promise.resolve(), 1_500))(0), true);
  assert.equal(await (await ended(Promise.reject(new Error("no")), 1_500))(0), true);
});

test("a read slower than what asks for it (R3): one at a time, each lands, and the next is asked once it has", async () => {
  let started = 0;
  let landed = 0;
  let answer;
  const reads = oneAtATime(async () => {
    started++;
    await new Promise((yes) => (answer = yes));
    landed++;
  });
  assert.equal(reads.out, null);
  const first = reads.run();
  assert.equal(reads.run(), first, "asked for again while it is out: the one out is the answer");
  assert.equal(reads.out, first);
  assert.equal(started, 1);
  answer();
  await first;
  assert.deepEqual([landed, reads.out], [1, null], "it landed, however often it was asked for meanwhile");
  const second = reads.run();
  assert.equal(started, 2, "asked for afresh");
  answer();
  await second;
  // One that fails holds up no other.
  let fail = true;
  const failing = oneAtATime(async () => {
    if (fail) throw new Error("no");
  });
  await assert.rejects(failing.run(), /no/);
  fail = false;
  await failing.run();
});

test("a pane's tools: one that leaves takes back only its own, in whichever order it and the next come", () => {
  const slots = createSlots();
  const [a, b] = [{ n: "a" }, { n: "b" }];
  slots.put(0, a, true);
  slots.put(0, b, true);
  slots.put(0, a, false);
  assert.equal(slots.at(0), b, "the next one's stay");
  slots.put(0, b, false);
  assert.equal(slots.at(0), null);
  assert.equal(slots.at(1), null);
});

/** A closer whose machine answers when the test says so. */
function closing() {
  const waits = [];
  const log = { asked: null, closed: [] };
  const closer = createCloser({
    status: (t) => new Promise((yes, no) => waits.push({ t, yes, no })),
    ask: (a) => (log.asked = a),
    close: (t) => log.closed.push(t.id),
    ended: (err) => /not found/.test(err.message),
  });
  return { closer, waits, log };
}
const T = (id, more = {}) => ({ node: "n", id, busy: false, exited: false, ...more });

test("close: an idle one closes once its machine says so; one it can't speak for is asked about, never closed unasked", async () => {
  const { closer, waits, log } = closing();
  let done = closer.want(T("a"));
  waits.shift().yes(T("a"));
  await done;
  assert.deepEqual(log.closed, ["a"]);
  done = closer.want(T("b"));
  waits.shift().no(new Error("This machine is offline"));
  await done;
  assert.deepEqual(log.closed, ["a"], "not closed");
  assert.deepEqual([log.asked.t.id, log.asked.running], ["b", false]);
  closer.yes();
  assert.deepEqual(log.closed, ["a", "b"]);
  closer.closed(T("b"));
  assert.equal(log.asked, null);
  done = closer.want(T("c"));
  waits.shift().yes(T("c", { busy: true }));
  await done;
  assert.equal(log.asked.running, true, "a program started a moment ago");
  closer.cancel();
  done = closer.want(T("d"));
  waits.shift().no(new Error("Terminal not found"));
  await done;
  assert.deepEqual(log.closed, ["a", "b", "d"], "already gone: its tab goes");
  await closer.want(T("e", { exited: true }));
  assert.equal(log.closed.at(-1), "e");
});

test("close: a question cancelled stays so, whatever comes back later; another tab's close goes on", async () => {
  const { closer, waits, log } = closing();
  const busy = closer.want(T("a", { busy: true }));
  assert.equal(log.asked.t.id, "a", "asked at once");
  const idle = closer.want(T("b"));
  closer.cancel();
  assert.equal(log.asked, null);
  waits[0].yes(T("a", { busy: true, program: "vim" }));
  waits[1].yes(T("b"));
  await Promise.all([busy, idle]);
  assert.equal(log.asked, null, "the late answer brings nothing back");
  assert.deepEqual(log.closed, ["b"]);
});

test("the list: a slow answer neither takes away what was opened since it was asked for nor brings back what was closed", () => {
  const S = (id, at, more = {}) => ({ node: "n1", id, created_at: at, busy: false, exited: false, ...more });
  let said = [];
  const list = new SessionList((l) => (said = l));
  const ids = () => said.map((t) => t.id);
  list.listed([S("old", 1), S("gone", 2)], new Set(), list.asking());
  assert.deepEqual(ids(), ["old", "gone"]);
  const slow = list.asking();
  list.set(S("new", 3));
  list.drop("n1", "gone");
  list.patch("n1", "old", { busy: true });
  list.listed([S("old", 1), S("gone", 2)], new Set(), slow);
  assert.deepEqual(ids(), ["old", "new"], "opened stays, closed stays closed");
  assert.equal(said[0].busy, true, "how it stands now stays");
  // Asked after: what it says is how it is.
  list.listed([S("old", 1)], new Set(), list.asking());
  assert.deepEqual(ids(), ["old"]);
  assert.equal(said[0].busy, false);
  // Two that cross: the older one, come last, is old news.
  const first = list.asking();
  const second = list.asking();
  list.listed([S("old", 1), S("later", 5)], new Set(), second);
  assert.equal(list.listed([S("old", 1)], new Set(), first), false);
  assert.deepEqual(ids(), ["old", "later"]);
  // A machine that did not answer, or is offline, keeps its own however long it is away.
  for (let i = 0; i < 4; i++) list.listed([], new Set(["n1"]), list.asking());
  assert.deepEqual(ids(), ["old", "later"]);
});

test("the list: a machine it says nothing of keeps its terminals once, as one that just went offline; the next list takes them", () => {
  const S = (node, id, at) => ({ node, id, created_at: at, busy: false, exited: false });
  let said = [];
  const list = new SessionList((l) => (said = l));
  const ids = () => said.map((t) => t.id);
  const both = [S("n1", "a", 1), S("n2", "b", 2)];
  list.listed(both, new Set(), list.asking());
  list.listed([both[1]], new Set(), list.asking());
  assert.deepEqual(ids(), ["a", "b"], "n1 may have just gone");
  // Known to be away by the next one.
  list.listed([both[1]], new Set(["n1"]), list.asking());
  list.listed([both[1]], new Set(["n1"]), list.asking());
  assert.deepEqual(ids(), ["a", "b"]);
  // Back, with its last terminal closed there: gone after two lists.
  list.listed([both[1]], new Set(), list.asking());
  list.listed([both[1]], new Set(), list.asking());
  assert.deepEqual(ids(), ["b"]);
  // A machine it does speak of loses what it no longer names at once.
  list.listed([both[1], S("n2", "c", 3)], new Set(), list.asking());
  list.listed([both[1]], new Set(), list.asking());
  assert.deepEqual(ids(), ["b"]);
});

test("the list (N1): a machine it names was heard from, though this device still has it as away: what it no longer names goes", () => {
  const S = (node, id, at) => ({ node, id, created_at: at, busy: false, exited: false });
  let said = [];
  const list = new SessionList((l) => (said = l));
  const ids = () => said.map((t) => t.id);
  list.listed([S("n1", "a", 1), S("n1", "b", 2)], new Set(), list.asking());
  // This device's word that n1 is offline is older than the list, which has n1's own answer: b was closed there.
  list.listed([S("n1", "a", 1)], new Set(["n1"]), list.asking());
  assert.deepEqual(ids(), ["a"]);
  // Named by none, it is away: kept.
  list.listed([], new Set(["n1"]), list.asking());
  list.listed([], new Set(["n1"]), list.asking());
  assert.deepEqual(ids(), ["a"]);
});

test("the list (M4): one that ended while this device had it stays however many lists leave it out, until it is closed here", () => {
  const S = (id, at, more = {}) => ({ node: "n1", id, created_at: at, busy: false, exited: false, ...more });
  let said = [];
  const list = new SessionList((l) => (said = l));
  const ids = () => said.map((t) => t.id);
  list.listed([S("live", 1), S("ends", 2), S("other", 3, { exited: true })], new Set(), list.asking());
  // Closed on another device: said here as its status, and its machine has it no longer.
  list.patch("n1", "ends", { exited: true, busy: false });
  for (let i = 0; i < 4; i++) list.listed([S("live", 1)], new Set(), list.asking());
  assert.deepEqual(ids(), ["live", "ends"], "the one that ended here is still read; one never shown here goes with the list");
  assert.equal(said[1].exited, true);
  list.drop("n1", "ends");
  list.listed([S("live", 1)], new Set(), list.asking());
  assert.deepEqual(ids(), ["live"]);
});

test("a close (N2): what says a machine is away, from the hub or this device's own line, and what is a refusal", () => {
  const files = readFileSync(resolve(SRC, "../../../../crates/hub/src/files.rs"), "utf8");
  const proto = readFileSync(resolve(SRC, "../../../../crates/proto/src/terminal.rs"), "utf8");
  const word = (text, name) => text.match(new RegExp(`pub const ${name}: &str = "([^"]*)"`))[1];
  for (const r of [word(files, "MACHINE_WENT_AWAY"), word(files, "MACHINE_DID_NOT_ANSWER"), word(proto, "TERMINAL_MACHINE_OFFLINE"), word(proto, "TERMINAL_DID_NOT_ANSWER"), "offline", "the line dropped"]) assert.equal(isAway(r), true, r);
  for (const r of [...GONE, word(proto, "TERMINAL_REMOTE_OFF")]) assert.equal(isAway(r), false, r);
});

const NODE = "nod_01JD0000000000000000000001";
const OTHER = "nod_01JD0000000000000000000002";
/** A thread's sandbox as the hub's `sandboxes.list` says it to the owner. */
const BOX = (more = {}) => ({ id: "sb-1", kind: "thread", state: "running", thread_title: "Build the site", node_id: NODE, terminal_pty: true, can_wake: false, ...more });

test("a sandbox: a terminal opens in one that runs, has a link and takes terminals; every other says why, or nothing", () => {
  assert.equal(sandboxStand(BOX()), "open");
  // Falling asleep (W2.1 M1), or starting: its link may take terminals a moment longer.
  for (const state of ["sleeping", "starting", undefined]) assert.equal(sandboxStand(BOX({ state })), null, String(state));
  // No link said: a job's, a provider's own, any to a member who is not the owner, and every one of an older hub.
  for (const none of [undefined, null, "", 7]) assert.equal(sandboxStand(BOX({ node_id: none })), null, String(none));
  assert.equal(sandboxStand(BOX({ node_id: undefined, terminal_pty: false })), null, "a job's says nothing: never Disconnected");
  assert.equal(sandboxStand(BOX({ terminal_pty: "true" })), "away", "only the hub's own true");
  // Runs, its link down (W2.1 M2).
  assert.equal(sandboxStand(BOX({ terminal_pty: false })), "away");

  const words = new Map([[NODE, DISCONNECTED]]);
  assert.deepEqual(sandboxTerminal(BOX(), new Map()), { node: NODE });
  assert.deepEqual(sandboxTerminal(BOX({ terminal_pty: false }), words), { word: "Disconnected" });
  assert.deepEqual(sandboxTerminal(BOX({ terminal_pty: false }), new Map()), { word: "Disconnected" }, "not asked about yet: never offered on a guess");
  assert.deepEqual(sandboxTerminal(BOX({ terminal_pty: false }), new Map([[NODE, ""]])), { node: NODE }, "back since it was listed");
  assert.equal(sandboxTerminal(BOX({ state: "sleeping", can_wake: true, terminal_pty: false }), words), null);
});

test("a sandbox whose link is away: a link that is down told from an older build by the hub's own refusal, asked of those alone", async () => {
  const proto = readFileSync(resolve(SRC, "../../../../crates/proto/src/terminal.rs"), "utf8");
  const said = (name) => proto.match(new RegExp(`pub const ${name}: &str = "([^"]*)"`))[1];
  const BACK = "nod_01JD0000000000000000000003";
  const asked = [];
  const hub = {
    terminalList: async (node) => {
      asked.push(node);
      if (node === BACK) return { sessions: [], notes: [] };
      throw new Error(said(node === NODE ? "TERMINAL_MACHINE_OFFLINE" : "TERMINAL_NODE_TOO_OLD"));
    },
  };
  const away = (node_id) => BOX({ node_id, terminal_pty: false });
  const words = await awayWords([away(NODE), away(OTHER), away(BACK), BOX({ node_id: "nod_open" }), BOX({ node_id: "nod_asleep", state: "sleeping" }), BOX({ node_id: undefined, terminal_pty: false })], hub);
  assert.deepEqual(asked, [NODE, OTHER, BACK]);
  assert.deepEqual([...words], [[NODE, "Disconnected"], [OTHER, "Update needed"], [BACK, ""]].sort((a, b) => [...words.keys()].indexOf(a[0]) - [...words.keys()].indexOf(b[0])));
  for (const w of words.values()) assert.ok(w.split(" ").length <= 2 && !/[.']/.test(w), `a token: ${w}`);
});

test("a sandbox a list left out: away only where its link is down, told from one with no terminal left", async () => {
  const hub = {
    terminalList: async (node) => {
      if (node === NODE) throw new Error("This machine is offline");
      if (node === OTHER) throw new Error("Only the workspace's owner opens terminals");
      return { sessions: [], notes: [] };
    },
  };
  assert.deepEqual(await nodesAway([NODE, OTHER, "nod_none_open"], hub), [NODE]);
});

test("the sandboxes read: each by its link's id, two of one name both there, pages read while running ones last", async () => {
  const asks = [];
  const pages = [
    { pages: 3, providers: [{ id: "sbx_a", name: "boat.dev" }, { id: "sbx_b", name: "Modal" }], items: [BOX({ project: "prj_1", provider: "sbx_a" }), BOX({ id: "sb-2", node_id: OTHER, provider: "sbx_b" }), BOX({ id: "job", kind: "job", node_id: undefined, terminal_pty: false })] },
    { pages: 3, providers: [{ id: "sbx_a", name: "boat.dev" }], items: [BOX({ id: "sb-3", node_id: "nod_away", terminal_pty: false, thread_title: "", name: "pill-thr_01M9YYKF0000000000000000AB" }), BOX({ id: "sb-4", node_id: "nod_asleep", state: "sleeping" })] },
  ];
  const got = await readSandboxes(async (args) => (asks.push(args), pages[args.page - 1]), (id) => (id === "prj_1" ? "Atlas" : ""));
  assert.deepEqual(asks.map((a) => [a.list, a.page, a.per_page, a.provider]), [["live", 1, 50, undefined], ["live", 2, 50, undefined]], "none read past the last that runs");
  assert.deepEqual([...got.nodes], [NODE, OTHER, "nod_away", "nod_asleep"], "every link named, asleep too");
  assert.equal(got.whole, false, "a page was left unread");
  assert.deepEqual(got.sandboxes, [
    { node: NODE, name: "Build the site", open: true, facts: ["Atlas", "boat.dev"] },
    { node: OTHER, name: "Build the site", open: true, facts: ["Modal"] },
    { node: "nod_away", name: "Untitled thread", open: false, facts: [] },
  ]);
  await assert.rejects(readSandboxes(async () => { throw new Error("offline"); }, () => ""), /offline/);
});

test("the sandboxes read whole: to the last page, and never called whole where a provider failed or a list was cut", async () => {
  const page = (more) => ({ pages: 2, items: [BOX({ state: "sleeping" })], ...more });
  const read = (more) => readSandboxes(async () => page(more), () => "", true);
  assert.equal((await read({})).whole, true);
  assert.equal((await read({ capped: true })).whole, false);
  assert.equal((await read({ providers: [{ id: "a" }, { id: "b", error: "down" }] })).whole, false);
  assert.equal((await readSandboxes(async () => page({}), () => "")).whole, false, "not asked for whole");
});

test("a sandbox not reached (M1): kept while the sandboxes' list has it, asleep too; let go of once a whole read since then has not", () => {
  const lost = new LostSandboxes();
  lost.read(50, new Set());
  assert.deepEqual(lost.sort([NODE], 100), { away: [NODE], ask: true }, "a read from before it went says nothing of it");
  assert.equal(lost.any, true);
  lost.read(110, new Set([NODE]));
  assert.deepEqual(lost.sort([NODE], 120), { away: [NODE], ask: false });
  lost.read(130, new Set([OTHER]));
  assert.deepEqual(lost.sort([NODE], 140), { away: [], ask: false }, "destroyed: Reconnecting no longer");
  assert.deepEqual(lost.sort([], 150), { away: [], ask: false });
  assert.deepEqual(lost.sort([NODE], 160), { away: [NODE], ask: true }, "reached meanwhile, and away again");
  // Its live tab then goes as any machine's no list speaks of; one that ended here stays, and is asked about no more.
  const list = new SessionList(() => {});
  const S = (id) => ({ node: NODE, id, created_at: 1, busy: false, exited: false });
  list.listed([S("live"), S("read")], new Set(), list.asking());
  list.patch(NODE, "read", { exited: true });
  assert.deepEqual(list.nodes(), [NODE]);
  for (let i = 0; i < 2; i++) list.listed([], new Set(), list.asking());
  assert.deepEqual(list.now.map((t) => t.id), ["read"]);
  assert.deepEqual(list.nodes(), []);
});

/** `createOwed` on a clock the test moves. */
function owing(answer, closed) {
  let at = 0;
  let timer = null;
  const asked = [];
  const owed = createOwed({
    close: async (t) => {
      asked.push([at, t.id]);
      const why = answer(t);
      if (why) throw new Error(why);
    },
    closed: (t) => closed?.(t.id),
    now: () => at,
    later: (fn, ms) => {
      const mine = (timer = { fn, at: at + ms });
      return () => void (timer === mine && (timer = null));
    },
  });
  const run = async (ms) => {
    for (const end = at + ms; timer && timer.at <= end; ) {
      const { fn, at: due } = timer;
      at = due;
      timer = null;
      fn();
      await sleep(0);
    }
    at += 0;
  };
  return { owed, asked, run, waits: () => !!timer };
}

test("a tab closed while its machine is away (P2-2): closed there once it is back, on a clock of its own that stops with the last", async () => {
  let away = true;
  const o = owing(() => (away ? "This machine is offline" : ""));
  o.owed.add({ node: "n", id: "a" });
  await o.run(OWED_FIRST_MS * 3);
  assert.deepEqual(o.asked.map(([at]) => at), [OWED_FIRST_MS, OWED_FIRST_MS * 3], "asked later each time");
  await o.run(OWED_MOST_MS * 5);
  const last = o.asked.map(([at]) => at);
  assert.ok(last.slice(3).every((at, i) => at - last[i + 2] === OWED_MOST_MS), `at most ${OWED_MOST_MS} apart: ${last}`);
  assert.equal(o.owed.has({ node: "n", id: "a" }), true);
  away = false;
  await o.run(OWED_MOST_MS);
  assert.equal(o.owed.size(), 0, "closed there");
  assert.equal(o.waits(), false, "nothing owed, no clock");
});

test("pending closes are cleared (M2): closed there already, refused for good, closed another way, or never back", async () => {
  for (const why of ["Terminal not found", "Only the workspace's owner opens terminals"]) {
    const o = owing(() => why);
    o.owed.add({ node: "n", id: "a" });
    await o.run(OWED_FIRST_MS);
    assert.deepEqual([o.owed.size(), o.waits()], [0, false], why);
  }
  const named = owing(() => "");
  named.owed.add({ node: "n", id: "a" });
  await named.owed.back({ node: "n", id: "a" });
  await named.owed.back({ node: "n", id: "a" });
  assert.equal(named.asked.length, 1, "a list names it: closed at once, once");
  assert.deepEqual([named.owed.size(), named.waits()], [0, false], "and no clock is left running for it (M4)");
  const o = owing(() => "This machine is offline");
  o.owed.add({ node: "n", id: "a" });
  o.owed.done({ node: "n", id: "a" });
  assert.deepEqual([o.owed.size(), o.waits()], [0, false]);
  o.owed.add({ node: "n", id: "gone" });
  await o.run(OWED_FOR_MS + OWED_MOST_MS * 2);
  assert.deepEqual([o.owed.size(), o.waits()], [0, false], "a machine that never comes back is not asked for ever");
});

test("a pending close (R1): said once it is closed there, by this ask or before it; never of one refused, which runs on", async () => {
  for (const [why, said] of [["", ["a"]], ["Terminal not found", ["a"]], ["Only the workspace's owner opens terminals", []], ["This machine is offline", []]]) {
    const closed = [];
    const o = owing(() => why, (id) => closed.push(id));
    o.owed.add({ node: "n", id: "a" });
    await o.run(OWED_FIRST_MS);
    assert.deepEqual(closed, said, why || "closed");
  }
});

test("a tab closed while its machine is away (R1): a list asked for before it was closed there, and slower, never shows it again", async () => {
  const s = await load("sessions.ts");
  const T = (id) => ({ node: "slow", id, created_at: 1, busy: false, exited: false });
  let close;
  globalThis.__client = { terminalClose: () => new Promise((yes) => (close = yes)) };
  s.listed({ sessions: [T("a"), T("b")], notes: [] }, s.listAsked());
  s.dropLater("slow", "a");
  // Back: a list names it, so it is closed there now. Another list is asked for before that is done, and answers after.
  s.listed({ sessions: [T("a"), T("b")], notes: [] }, s.listAsked());
  const asked = s.listAsked();
  close();
  await sleep(0);
  s.listed({ sessions: [T("a"), T("b")], notes: [] }, asked);
  assert.deepEqual(s.sessionsNow().map((t) => t.id), ["b"]);
  s.listed({ sessions: [T("b")], notes: [] }, s.listAsked());
  assert.deepEqual(s.sessionsNow().map((t) => t.id), ["b"]);
});

test("a node no machine has (R5): a cloud sandbox once the machines are known, though there be none; a machine till then", async () => {
  const s = await load("sessions.ts");
  const settle = () => sleep(0);
  s.setNodeNames({}, false);
  await settle();
  assert.deepEqual([s.isSandboxNode("box"), s.nodeName("box")], [false, "Machine"], "not known yet");
  s.setNodeNames({}, true);
  await settle();
  assert.deepEqual([s.isSandboxNode("box"), s.isNamed("box"), s.nodeName("box")], [true, false, "Cloud sandbox"], "a workspace of sandboxes alone");
  s.nameSandboxes({ box: "Fix the login page" });
  s.setNodeNames({ mac: "Studio" }, true);
  await settle();
  assert.deepEqual([s.nodeName("box"), s.isSandboxNode("mac"), s.nodeName("mac")], ["Fix the login page", false, "Studio"]);
  // Opened again (M1): its rows come in once more, none at first, then some, then all. What was known holds till then.
  s.setNodeNames({}, false);
  await settle();
  assert.deepEqual([s.isSandboxNode("mac"), s.nodeName("mac")], [false, "Studio"], "never a cloud sandbox for a moment");
  s.setNodeNames({ nas: "Home server" }, false);
  await settle();
  assert.deepEqual([s.nodeName("mac"), s.nodeName("nas")], ["Studio", "Home server"]);
  s.setNodeNames({ nas: "Home server" }, true);
  await settle();
  assert.deepEqual([s.isNamed("mac"), s.nodeName("nas")], [false, "Home server"], "one removed meanwhile is gone");
});

test("input: numbered from 1, never 0, strictly up; a new viewer numbers from 1 again under a new id", () => {
  const v = new ViewerInput();
  const id = v.id;
  assert.equal(v.last(), 0);
  assert.deepEqual([v.next(), v.next(), v.next()], [1, 2, 3]);
  v.renew();
  assert.notEqual(v.id, id);
  assert.equal(v.next(), 1);
  assert.notEqual(new ViewerInput().id, new ViewerInput().id);
});

test("input: pieces of at most 48 KiB of bytes (64 KiB of base64), whole and in order", () => {
  assert.equal(INPUT_BYTES_MOST, 48 * 1024);
  const big = new Uint8Array(150_000).map((_, i) => i % 251);
  const pieces = inputPieces(big);
  assert.equal(pieces.length, Math.ceil(150_000 / INPUT_BYTES_MOST));
  for (const p of pieces) assert.ok(p.length <= 64 * 1024, `${p.length} base64 chars`);
  const back = pieces.flatMap((p) => [...fromBase64(p)]);
  assert.deepEqual(back, [...big]);
  assert.equal(toBase64(textBytes("é✓")), Buffer.from("é✓").toString("base64"));
  assert.deepEqual(inputPieces(new Uint8Array(0)), []);
});

test("resize: sent only when columns or rows changed, and never for a pane that cannot be drawn", () => {
  assert.deepEqual(sizeToSend(null, { cols: 80, rows: 24 }), { cols: 80, rows: 24 });
  assert.equal(sizeToSend({ cols: 80, rows: 24 }, { cols: 80, rows: 24 }), null);
  assert.deepEqual(sizeToSend({ cols: 80, rows: 24 }, { cols: 100, rows: 24 }), { cols: 100, rows: 24 });
  assert.equal(sizeToSend(null, { cols: 0, rows: 24 }), null);
  assert.equal(sizeToSend(null, { cols: 80, rows: 0 }), null);
});

test("touch keys: Ctrl folds a letter to its control character, Alt leads with Escape", () => {
  assert.equal(withModifiers("c", { ctrl: true, alt: false }), "\x03");
  assert.equal(withModifiers("C", { ctrl: true, alt: false }), "\x03");
  assert.equal(withModifiers("[", { ctrl: true, alt: false }), "\x1b");
  assert.equal(withModifiers("b", { ctrl: false, alt: true }), "\x1bb");
  assert.equal(withModifiers("x", { ctrl: true, alt: true }), "\x1b\x18");
  assert.equal(withModifiers("ab", { ctrl: true, alt: false }), "ab");
  assert.equal(withModifiers("/", { ctrl: true, alt: false }), "\x1f", "Ctrl+/ undoes in a shell and in emacs");
});

test("touch keys: an arrow alone, in application mode, and with Ctrl or Alt held as a hardware keyboard says it", () => {
  const none = { ctrl: false, alt: false };
  assert.deepEqual(["Up", "Down", "Right", "Left"].map((k) => arrowKey(k, false, none)), ["\x1b[A", "\x1b[B", "\x1b[C", "\x1b[D"]);
  assert.equal(arrowKey("Up", true, none), "\x1bOA");
  assert.deepEqual(["Up", "Down", "Right", "Left"].map((k) => arrowKey(k, true, { ctrl: true, alt: false })), ["\x1b[1;5A", "\x1b[1;5B", "\x1b[1;5C", "\x1b[1;5D"]);
  assert.equal(arrowKey("Left", false, { ctrl: false, alt: true }), "\x1b[1;3D");
  assert.equal(arrowKey("Left", false, { ctrl: true, alt: true }), "\x1b[1;7D");
});

test("theme: Dark on Ink 2, Light on Paper 2, every text colour 4.5:1 or more, no orange", () => {
  const dark = termColors("ink");
  const light = termColors("paper");
  assert.equal(dark.background, "#1D1E1B");
  assert.equal(dark.foreground, "#F4F4F1");
  assert.equal(light.background, "#E7E7E2");
  assert.equal(light.foreground, "#121311");
  const hue = (c) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16) / 255);
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    if (max === min) return null;
    const d = max - min;
    const h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return { h: (h * 60 + 360) % 360, s: d / (1 - Math.abs(max + min - 1)) };
  };
  // Beside another in Split, on the quieter ground of the pane without the keyboard: the same colours, read no worse.
  assert.deepEqual([termGround("ink", true), termGround("paper", true)], [termColors("ink", true).background, termColors("paper", true).background]);
  for (const [name, t] of [["dark", dark], ["light", light], ["dark, back", termColors("ink", true)], ["light, back", termColors("paper", true)]]) {
    for (const k of TEXT_COLORS) {
      assert.ok(contrast(t[k], t.background) >= 4.5, `${name} ${k} ${t[k]} is ${contrast(t[k], t.background).toFixed(2)}:1`);
      const h = hue(t[k]);
      assert.ok(!h || h.s < 0.35 || h.h < 15 || h.h > 40, `${name} ${k} ${t[k]} is orange`);
    }
  }
});

test("type size: steps up and down, held at the ends", () => {
  assert.equal(fontStep(100, 1), 110);
  assert.equal(fontStep(100, -1), 90);
  assert.equal(fontStep(180, 1), 180);
  assert.equal(fontStep(70, -1), 70);
});

test("labels: machine, program and folder, as tokens", () => {
  assert.deepEqual(wordsOf({ shell: "/bin/zsh", cwd: "/Users/me/work" }, "MacBook Pro"), ["MacBook Pro", "zsh", "work"]);
  assert.equal(labelOf({ shell: "/bin/zsh", cwd: "/Users/me/work" }, "MacBook Pro"), "MacBook Pro, zsh, work");
  assert.equal(labelOf({ shell: "/bin/bash", program: "vim", cwd: "/home/dev" }, "Box"), "Box, vim, ~");
  assert.equal(placeOf("/"), "/");
  assert.equal(placeOf("/workspace/"), "workspace");
  assert.equal(programOf({ shell: "C:\\Windows\\System32\\cmd.exe" }), "cmd");
  assert.equal(programOf({ shell: "/bin/zsh", program: "-zsh" }), "zsh");
});

/** A client standing in for `Pill`: what was asked of it, and its events said by the test. */
function fakeClient() {
  const asked = [];
  const listeners = new Set();
  return {
    asked,
    say: (node, id, event) => [...listeners].forEach((fn) => fn({ node, terminal_id: id, event })),
    listeners,
    terminalSubscribe: (req) => (asked.push(["subscribe", req.node, req.terminalId, req.afterSeq]), Promise.resolve({ id: req.terminalId, node: req.node })),
    terminalUnsubscribe: (req) => (asked.push(["unsubscribe", req.node, req.terminalId]), Promise.resolve()),
    onTerminalEvent: (fn) => (listeners.add(fn), () => listeners.delete(fn)),
  };
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("registry: two screens of one terminal are one subscribe; the later is given what was kept; the last to let go unsubscribes after the grace", async () => {
  const c = fakeClient();
  const reg = createRegistry(c, { graceMs: 30 });
  const a = [];
  const b = [];
  const ha = reg.hold("n1", "t1", (e) => a.push(e));
  assert.equal(ha.first, true, "this hold subscribed");
  c.say("n1", "t1", { kind: "data", seq: 1, data_b64: "aGk=" });
  c.say("n1", "t1", { kind: "data", seq: 2, data_b64: "IQ==" });
  c.say("n1", "t1", { kind: "data", seq: 2, data_b64: "IQ==" });
  const hb = reg.hold("n1", "t1", (e) => b.push(e));
  assert.deepEqual(c.asked, [["subscribe", "n1", "t1", undefined]], "one subscribe");
  assert.equal(hb.first, false, "the later screen's `ready` is an earlier subscribe's");
  assert.deepEqual(b.map((e) => e.seq), [1, 2], "the later screen given what was kept");
  assert.deepEqual(a.map((e) => e.seq), [1, 2], "a repeated seq passed over");
  c.say("n1", "t1", { kind: "data", seq: 3, data_b64: "eA==" });
  assert.equal(a.length, 3);
  assert.equal(b.length, 3);
  assert.equal(reg.refs("n1", "t1"), 2);
  ha.release();
  ha.release();
  assert.equal(reg.refs("n1", "t1"), 1, "a release is once");
  hb.release();
  await sleep(10);
  // Put back within the grace (a route switch): still watched, never unsubscribed.
  const hc = reg.hold("n1", "t1", () => {});
  await sleep(50);
  assert.ok(!c.asked.some(([k]) => k === "unsubscribe"));
  hc.release();
  await sleep(50);
  assert.deepEqual(c.asked.at(-1), ["unsubscribe", "n1", "t1"]);
  assert.equal(c.asked.filter(([k]) => k === "subscribe").length, 1);
  assert.equal(c.listeners.size, 0, "no listener left once nothing is held");
});

test("registry: a lag resets what is kept and its seq; resubscribed ends Catching up; drop lets go with no unsubscribe", async () => {
  const c = fakeClient();
  const reg = createRegistry(c, { graceMs: 10 });
  const seen = [];
  const h = reg.hold("n", "t", (e) => seen.push(e.kind + (e.seq ?? "")));
  c.say("n", "t", { kind: "data", seq: 5, data_b64: "YQ==" });
  c.say("n", "t", { kind: "lagged", earliest_seq: 3 });
  const late = reg.hold("n", "t", () => {});
  assert.equal(late.catchingUp, true);
  c.say("n", "t", { kind: "data", seq: 3, data_b64: "Yg==" });
  c.say("n", "t", { kind: "resubscribed", session: {} });
  assert.deepEqual(seen, ["data5", "lagged", "data3", "resubscribed"]);
  assert.equal(reg.hold("n", "t", () => {}).catchingUp, false);
  reg.drop("n", "t");
  assert.equal(reg.refs("n", "t"), 0);
  h.release();
  await sleep(30);
  assert.ok(!c.asked.some(([k]) => k === "unsubscribe"), "a closed terminal is not unsubscribed");
});

test("registry: output kept is bounded; the oldest goes first", () => {
  const c = fakeClient();
  const reg = createRegistry(c, { keptMost: 8 });
  reg.hold("n", "t", () => {});
  for (let i = 1; i <= 5; i++) c.say("n", "t", { kind: "data", seq: i, data_b64: "AAAA" });
  const later = [];
  reg.hold("n", "t", (e) => later.push(e.seq));
  assert.deepEqual(later, [4, 5]);
});

/** As `fakeClient`, its subscribes refused or answered as the test says. */
function refusingClient() {
  const c = fakeClient();
  const asks = [];
  c.terminalSubscribe = (req) => (c.asked.push(["subscribe", req.node, req.terminalId]), new Promise((yes, no) => asks.push({ yes, no: (r) => no(new Error(r)) })));
  return { ...c, asks, say: c.say };
}
const subscribes = (c) => c.asked.filter(([k]) => k === "subscribe").length;

test("registry: refused for now, its screens wait for the client to watch it again, and a new one waits with them", async () => {
  const c = refusingClient();
  const reg = createRegistry(c, { graceMs: 20 });
  const seen = [];
  const a = reg.hold("n", "t", (e) => seen.push(e.kind));
  c.asks[0].no("The terminal did not answer in time");
  await assert.rejects(a.ready, /in time/);
  await sleep(0);
  const b = reg.hold("n", "t", () => {});
  assert.equal(b.waiting, true, "Reconnecting, not the old refusal");
  assert.equal(subscribes(c), 1, "the client asks again on its own");
  c.say("n", "t", { kind: "resubscribed", session: { id: "t", cols: 90 } });
  assert.deepEqual(seen, ["resubscribed"], "the first screen hears it");
  assert.equal((await b.ready).cols, 90);
  const later = reg.hold("n", "t", () => {});
  assert.equal(later.waiting, false);
  assert.equal((await later.ready).cols, 90, "the refusal is nowhere now");
  reg.drop("n", "t");
});

test("registry: refused for good, or said gone, it is let go of at once: the next screen asks afresh", async () => {
  for (const how of ["refused", "event"]) {
    const c = refusingClient();
    const reg = createRegistry(c, { graceMs: 1000 });
    const seen = [];
    const a = reg.hold("n", "t", (e) => seen.push(e.kind));
    if (how === "refused") c.asks[0].no("Terminal not found");
    else (c.asks[0].yes({ id: "t" }), await a.ready, c.say("n", "t", { kind: "gone", reason: "Terminal not found" }), assert.deepEqual(seen, ["gone"]));
    await a.ready.catch(() => {});
    await sleep(0);
    const b = reg.hold("n", "t", () => {});
    assert.equal(subscribes(c), 2, how);
    assert.equal(b.first, true, how);
    // The first screen going later takes nothing of the new one's.
    a.release();
    assert.equal(reg.refs("n", "t"), 1, how);
    c.asks[1].yes({ id: "t", cols: 80 });
    assert.equal((await b.ready).cols, 80, how);
    reg.drop("n", "t");
  }
});

test("registry: refused with no screen left, it is not kept, nor asked for again", async () => {
  const c = refusingClient();
  const reg = createRegistry(c, { graceMs: 1000 });
  reg.hold("n", "t", () => {}).release();
  c.asks[0].no("the line dropped");
  await sleep(5);
  assert.deepEqual(c.asked.at(-1), ["unsubscribe", "n", "t"]);
  assert.equal(reg.hold("n", "t", () => {}).first, true);
  reg.drop("n", "t");
});

test("registry (M2): watched again after the line or its machine was away, what comes until then was missed, for a screen that comes meanwhile too", () => {
  const c = fakeClient();
  const reg = createRegistry(c);
  const seen = [];
  reg.hold("n", "t", (e) => seen.push(e.kind));
  c.say("n", "t", { kind: "resubscribing" });
  c.say("n", "t", { kind: "data", seq: 1, data_b64: "YQ==" });
  assert.equal(reg.hold("n", "t", () => {}).resuming, true);
  c.say("n", "t", { kind: "resubscribed", session: {} });
  assert.deepEqual(seen, ["resubscribing", "data", "resubscribed"], "each screen is told where it starts and ends");
  assert.equal(reg.hold("n", "t", () => {}).resuming, false);
  reg.drop("n", "t");
});

test("registry (M3): put back while its machine is away, a screen is told so, till that is back or it is watched again", () => {
  for (const back of [{ kind: "node_state", online: true }, { kind: "resubscribed", session: {} }]) {
    const c = fakeClient();
    const reg = createRegistry(c);
    const h = reg.hold("n", "t", () => {});
    assert.equal(h.waiting, false);
    c.say("n", "t", { kind: "node_state", online: false });
    h.release();
    const again = reg.hold("n", "t", () => {});
    assert.deepEqual([again.first, again.waiting], [false, true], "Reconnecting, as on a screen that stayed");
    c.say("n", "t", back);
    assert.equal(reg.hold("n", "t", () => {}).waiting, false, back.kind);
    // Ended and let go of, there is nothing to wait for.
    c.say("n", "t", { kind: "node_state", online: false });
    c.say("n", "t", { kind: "exit", seq: 1, exit_code: 0 });
    reg.drop("n", "t");
  }
});

test("a machine away, known by a refusal alone (reconnecting): Reconnecting on every pane of it, put back too, till it is watched again", async () => {
  const live = paneFor({ exited: false });
  const away = paneAfter(live, { kind: "reconnecting", reason: "This machine is offline" });
  assert.deepEqual(away, { ...live, offline: true });
  assert.equal(paneAfter(away, { kind: "reconnecting", reason: "This machine is offline" }), away, "each later try changes nothing");
  assert.deepEqual(paneAfter(away, { kind: "resubscribed", session: { exited: false } }), live);
  assert.equal(paneAfter(away, { kind: "node_state", online: true }).offline, false);

  for (const back of [{ kind: "node_state", online: true }, { kind: "resubscribed", session: {} }]) {
    const c = fakeClient();
    const reg = createRegistry(c);
    const seen = [];
    const h = reg.hold("n", "t", (e) => seen.push(e.kind));
    await h.ready;
    c.say("n", "t", { kind: "resubscribing" });
    assert.equal(reg.hold("n", "t", () => {}).waiting, false, "asked for again is not away");
    c.say("n", "t", { kind: "reconnecting", reason: "This machine is offline" });
    assert.deepEqual(seen, ["resubscribing", "reconnecting"]);
    h.release();
    assert.equal(reg.hold("n", "t", () => {}).waiting, true, "put back");
    c.say("n", "t", { kind: "resubscribing" });
    assert.equal(reg.hold("n", "t", () => {}).waiting, true, "asked for once more, still away");
    c.say("n", "t", back);
    assert.equal(reg.hold("n", "t", () => {}).waiting, false, back.kind);
    // Ended and let go of, there is nothing to wait for, whatever is said late.
    c.say("n", "t", { kind: "reconnecting", reason: "This machine is offline" });
    c.say("n", "t", { kind: "exit", seq: 1, exit_code: 0 });
    assert.equal(reg.hold("n", "t", () => {}).waiting, false, "over");
    c.say("n", "t", { kind: "reconnecting", reason: "This machine is offline" });
    assert.equal(reg.hold("n", "t", () => {}).waiting, false, "still over");
    reg.drop("n", "t");
  }
});

/** A pane's fitting as `TerminalView` wires it, over a terminal of `reg`: what is written is drawn when the test says. */
function fittingPane(reg) {
  const line = [];
  const fitting = new LateFit();
  const replay = new Replay();
  let resuming = false;
  const p = { fits: 0, first: false, replay, fitting, draw: () => line.splice(0).forEach((drawn) => drawn()) };
  const fit = () => (fitting.allow(), p.fits++);
  const fitLate = () => line.push(fit);
  const endReplay = () => replay.end((drawn) => line.push(drawn), fit);
  const hold = reg.hold("n", "t", (k) => {
    fitting.heard(k.kind, fitLate);
    if (k.kind === "resubscribing") ((resuming = true), replay.begin());
    else if (k.kind === "lagged") replay.begin();
    else if (k.kind === "resubscribed") ((resuming = false), endReplay());
  });
  resuming ||= hold.resuming;
  p.first = hold.first;
  fitting.held(hold, fitLate);
  hold.ready.then(() => !resuming && !hold.catchingUp && endReplay(), () => fit());
  p.leave = () => (fitting.clearLate(), hold.release());
  return p;
}
const settle = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

test("a pane put back before its terminal's first answer waits for it, however long: fitted ahead of it, what is kept would wrap", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const c = refusingClient();
  const reg = createRegistry(c);
  reg.hold("n", "t", () => {}).release();
  const p = fittingPane(reg);
  assert.equal(p.first, false);
  t.mock.timers.tick(MISSED_MS * 5);
  p.draw();
  assert.equal(p.fits, 0, "fitted before what is kept came");
  c.asks[0].yes({ id: "t" });
  await settle();
  p.draw();
  assert.deepEqual([p.fits, p.replay.running], [1, false]);
});

test("a pane put back while its terminal lags, is asked for again or is away is fitted in a while, what comes still from before", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const held of [{ kind: "lagged", earliest_seq: 1 }, { kind: "resubscribing" }, { kind: "node_state", online: false }, { kind: "reconnecting", reason: "This machine is offline" }]) {
    const c = refusingClient();
    const reg = createRegistry(c);
    reg.hold("n", "t", () => {});
    c.say("n", "t", held);
    const p = fittingPane(reg);
    t.mock.timers.tick(MISSED_MS - 1);
    p.draw();
    assert.equal(p.fits, 0, `${held.kind}: at once`);
    t.mock.timers.tick(1);
    assert.equal(p.fits, 0, `${held.kind}: ahead of what is still to be drawn`);
    p.draw();
    assert.deepEqual([p.fits, p.replay.running], [1, true], held.kind);
    // Watched again: that alone ends what is from before.
    c.say("n", "t", { kind: "resubscribed", session: { id: "t" } });
    p.draw();
    assert.equal(p.replay.running, false, held.kind);
    p.leave();
    reg.drop("n", "t");
  }
});

test("a first pane whose drawing is cut short (the line dropped, a lag) is fitted in a while too, once", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const cut of [{ kind: "resubscribing" }, { kind: "lagged", earliest_seq: 1 }]) {
    const c = refusingClient();
    const reg = createRegistry(c);
    const p = fittingPane(reg);
    assert.equal(p.first, true);
    c.asks[0].yes({ id: "t" });
    await settle();
    // Answered, and not drawn yet as it is cut short: the end it had put in the line is no end now.
    c.say("n", "t", cut);
    p.draw();
    assert.equal(p.fits, 0, cut.kind);
    // Said again meanwhile (each try): the wait is still from the first.
    t.mock.timers.tick(MISSED_MS / 2);
    c.say("n", "t", { kind: "resubscribing" });
    t.mock.timers.tick(MISSED_MS / 2);
    p.draw();
    assert.deepEqual([p.fits, p.replay.running], [1, true], cut.kind);
    c.say("n", "t", { kind: "resubscribing" });
    t.mock.timers.tick(MISSED_MS * 3);
    p.draw();
    assert.equal(p.fits, 1, `${cut.kind}: fitted already`);
    p.leave();
    reg.drop("n", "t");
  }
});

test("a late fit is let go of once the pane may be fitted, or is taken away", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const how of ["fitted", "taken away"]) {
    let late = 0;
    const f = new LateFit();
    f.heard("resubscribing", () => late++);
    f.heard("lagged", () => late++);
    if (how === "fitted") f.allow();
    else f.clearLate();
    t.mock.timers.tick(MISSED_MS * 2);
    assert.deepEqual([late, f.may], [0, how === "fitted"], how);
  }
  const f = new LateFit();
  f.allow();
  f.heard("lagged", () => assert.fail("fitted already: nothing holds it up"));
  f.held({ catchingUp: true, resuming: true, waiting: true }, () => assert.fail("fitted already"));
  t.mock.timers.tick(MISSED_MS * 2);
  // As the view has it: armed by how its terminal stands, never by its being put back alone; let go of as it leaves.
  const view = readFileSync(resolve(SRC, "TerminalView.tsx"), "utf8");
  assert.match(view, /fitting\.held\(hold, fitLate\);/);
  assert.match(view, /fitting\.heard\(k\.kind, fitLate\);/);
  assert.match(view, /const fitLate = \(\) => write\("", \(\) => \(fitting\.allow\(\), fitNow\(\)\)\);/, "it ends no replay");
  assert.match(view, /return \(\) => \{[\s\S]*fitting\.clearLate\(\);[\s\S]*hold\.release\(\);/);
});

test("registry (M4): one that ended on a screen keeps its output, tab to tab and once its machine has let go of it, until it is dropped", async () => {
  for (const end of [{ kind: "exit", seq: 2, exit_code: 3 }, { kind: "status", busy: false, exited: true }]) {
    const c = fakeClient();
    const reg = createRegistry(c, { graceMs: 5 });
    const seen = [];
    const a = reg.hold("n", "t", (e) => seen.push(e.kind));
    c.say("n", "t", { kind: "data", seq: 1, data_b64: "YQ==" });
    c.say("n", "t", end);
    c.say("n", "t", { kind: "gone", reason: "Terminal not found" });
    assert.ok(!seen.includes("gone"), "no news to who reads it");
    a.release();
    await sleep(20);
    const again = [];
    reg.hold("n", "t", (e) => again.push(e.kind));
    assert.equal(again[0], "data", `${end.kind}: read again`);
    assert.equal(c.asked.filter(([k]) => k === "subscribe").length, 1, "nothing left to ask its machine");
    assert.equal(c.asked.filter(([k]) => k === "unsubscribe").length, 1, "and it is watched no longer");
    reg.drop("n", "t");
    assert.equal(reg.refs("n", "t"), 0);
    assert.equal(c.listeners.size, 0);
  }
  // One that ends with no screen left on it is let go of as any other is.
  const c = fakeClient();
  const reg = createRegistry(c, { graceMs: 5 });
  reg.hold("n", "t", () => {}).release();
  c.say("n", "t", { kind: "exit", seq: 1, exit_code: 0 });
  await sleep(20);
  assert.deepEqual(c.asked.at(-1), ["unsubscribe", "n", "t"]);
});

test("registry (P2-1): an ended one is unsubscribed after its exit, never ahead of its first answer; its screens are told it is over", async () => {
  const c = refusingClient();
  const reg = createRegistry(c, { graceMs: 1000 });
  const seen = [];
  reg.hold("n", "t", (e) => seen.push(e.kind));
  c.say("n", "t", { kind: "data", seq: 1, data_b64: "YQ==" });
  c.say("n", "t", { kind: "exit", seq: 2, exit_code: 3 });
  assert.ok(!c.asked.some(([k]) => k === "unsubscribe"), "its subscribe is not answered yet");
  c.asks[0].yes({ id: "t", exited: true, exit_code: 3 });
  await sleep(5);
  assert.deepEqual(c.asked.at(-1), ["unsubscribe", "n", "t"]);
  assert.deepEqual(seen, ["data", "exit", "over"]);
  // Put on screen again: whole, and never waiting for a word that will not come.
  const again = [];
  const h = reg.hold("n", "t", (e) => again.push(e.kind));
  assert.deepEqual([h.resuming, h.catchingUp, h.waiting], [false, false, false]);
  assert.deepEqual(again, ["data", "exit"]);
  assert.deepEqual([(await h.ready).exited, (await h.ready).exit_code], [true, 3]);
  reg.drop("n", "t");
});

test("registry (P2-1): said to have ended with no exit yet, what is a moment behind is still taken; it ends while being watched again too", async () => {
  const c = fakeClient();
  const reg = createRegistry(c, { graceMs: 30 });
  const seen = [];
  const h = reg.hold("n", "t", (e) => seen.push(e.kind));
  await h.ready;
  c.say("n", "t", { kind: "resubscribing" });
  c.say("n", "t", { kind: "status", busy: false, exited: true });
  await sleep(50);
  assert.ok(!seen.includes("over"), "its window is on its way");
  c.say("n", "t", { kind: "resubscribed", session: { exited: true } });
  c.say("n", "t", { kind: "data", seq: 1, data_b64: "YQ==" });
  c.say("n", "t", { kind: "exit", seq: 2, exit_code: 0 });
  assert.deepEqual(seen, ["resubscribing", "status", "resubscribed", "data", "exit", "over"]);
  assert.equal(reg.hold("n", "t", () => {}).resuming, false);
  // Closed on its machine as it was asked for again: no exit ever comes, and a screen put back is not left waiting.
  const d = fakeClient();
  const other = createRegistry(d, { graceMs: 5 });
  const told = [];
  await other.hold("n", "t", (e) => told.push(e.kind)).ready;
  d.say("n", "t", { kind: "status", busy: false, exited: true });
  d.say("n", "t", { kind: "resubscribing" });
  d.say("n", "t", { kind: "gone", reason: "Terminal not found" });
  assert.deepEqual(told, ["status", "resubscribing", "over"]);
  assert.equal(other.hold("n", "t", () => {}).resuming, false);
});

test("registry (R2): a lag behind an ended one's end takes nothing of what is kept; its wait starts again with each output", async () => {
  const c = fakeClient();
  const reg = createRegistry(c, { graceMs: 60 });
  const seen = [];
  const h = reg.hold("n", "t", (e) => seen.push(e.kind));
  await h.ready;
  c.say("n", "t", { kind: "data", seq: 1, data_b64: "YQ==" });
  c.say("n", "t", { kind: "status", busy: false, exited: true });
  for (const seq of [2, 3, 4]) {
    await sleep(35);
    c.say("n", "t", { kind: "data", seq, data_b64: "YQ==" });
  }
  assert.ok(!seen.includes("over"), "still coming, longer than the wait in all");
  await sleep(90);
  assert.equal(seen.at(-1), "over");
  c.say("n", "t", { kind: "lagged", earliest_seq: 9 });
  assert.equal(seen.at(-1), "over", "its screen is not reset");
  const again = [];
  const later = reg.hold("n", "t", (e) => again.push(e.seq));
  assert.deepEqual([again, later.catchingUp], [[1, 2, 3, 4], false], "whole, to read");
  reg.drop("n", "t");
  // Ahead of its end, its window comes again: only then is it over.
  const d = fakeClient();
  const other = createRegistry(d, { graceMs: 20 });
  const told = [];
  await other.hold("n", "t", (e) => told.push(e.kind + (e.seq ?? ""))).ready;
  d.say("n", "t", { kind: "status", busy: false, exited: true });
  d.say("n", "t", { kind: "lagged", earliest_seq: 2 });
  await sleep(40);
  assert.ok(!told.includes("over"));
  d.say("n", "t", { kind: "resubscribing" });
  d.say("n", "t", { kind: "data", seq: 2, data_b64: "YQ==" });
  d.say("n", "t", { kind: "resubscribed", session: { exited: true } });
  await sleep(40);
  assert.deepEqual(told, ["status", "lagged", "resubscribing", "data2", "resubscribed", "over"]);
  other.drop("n", "t");
});

test("registry: what is kept is given again to a screen that lost its place", () => {
  const c = fakeClient();
  const reg = createRegistry(c);
  const seen = [];
  const h = reg.hold("n", "t", (e) => seen.push(e.seq));
  c.say("n", "t", { kind: "data", seq: 1, data_b64: "YQ==" });
  c.say("n", "t", { kind: "exit", seq: 2, exit_code: 0 });
  h.again();
  assert.deepEqual(seen, [1, 2, 1, 2]);
  reg.drop("n", "t");
});
