// The client dialling the real hub (`pill-hub run`), not the stand-in: a
// device paired with the hub's own program, a first catch-up that equals
// the hub's record, a command drawn at once and confirmed, and a refused
// one taken back with its reason.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";

import { startLocal } from "../src/local.js";
import { cut, keyOf } from "../src/frames.js";
import type { Row } from "../src/frames.js";
import type { Window } from "../src/protocol.js";
import { until } from "./hub.js";
import { RealHub, StandInNode } from "./real.js";
import { AT_ONCE, KEEP_NOTHING, sleep } from "./util.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000 };

test("the client dials the real hub: paired by its token, caught up to its record, a command confirmed and a refused one taken back", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-real-hub-"));
  const hub = await RealHub.start(dir);
  try {
    // A harness, and a thread made before the device ever dials.
    assert.equal(hub.cli(["cmd", "harness.add", JSON.stringify({ name: "a-harness", version: "1" })]).ok, true);
    const before = hub.cli(["cmd", "thread.create", JSON.stringify({ title: "Made before", harness: "a-harness" })]);
    assert.equal(before.ok, true, JSON.stringify(before));
    const paired = hub.cli(["device", "A test device"]);
    assert.equal(paired.ok, true, JSON.stringify(paired));

    // A token that is no device's is not let in.
    const stranger = await startLocal({ url: hub.url, token: "not a device's token", ...quick });
    await sleep(500);
    assert.equal(stranger.engine.copy.rev, 0);
    assert.equal(stranger.engine.copy.rows.get("thread")?.size ?? 0, 0);
    await stranger.close();

    const { pill, engine, close } = await startLocal({ url: hub.url, token: paired.token, ...quick });
    try {
      await pill.until((s) => s.caughtUp);

      // What the device holds equals the hub's record, row for row.
      const same = async () => {
        for (const kind of ["thread", "harness", "member"]) {
          const record = hub.rows(kind);
          const as = (row: Row) => (kind === "thread" && engine.copy.slim.has(keyOf(kind, row)) ? cut(row) : row);
          const differs = () => record.find((row) => !isDeepStrictEqual(engine.copy.get(kind, keyOf(kind, row)), as(row)));
          await until(() => !differs(), 10_000, `the copy's ${kind} rows equal to the hub's`).catch(() => {
            const row = differs()!;
            assert.deepEqual(engine.copy.get(kind, keyOf(kind, row)), as(row), `the copy's ${kind} ${keyOf(kind, row)} and the hub's`);
          });
          const held = [...(engine.copy.rows.get(kind)?.keys() ?? [])].sort();
          assert.deepEqual(held, record.map((row) => keyOf(kind, row)).sort(), `the ${kind} rows held`);
        }
      };
      await same();

      // The settings, as the record lists them, each with its commands and their schemas.
      const listed = await pill.settings();
      assert.deepEqual(listed.settings, hub.cli(["get", "settings", "{}"]).result.settings);
      const memory = listed.settings.find((s) => s.name === "Memory" && s.scope === "project");
      assert.equal(((memory?.commands as Row[] | undefined) ?? [])[0]?.name, "project.set_memory");

      // A picture handed to the hub is kept there, and read back by where it is kept.
      const pixel = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89]).toString("base64");
      const kept = await pill.send("picture.upload", { data: pixel }).answer;
      assert.equal(kept.ok, true, JSON.stringify(kept));
      const at = String((kept.ok && kept.output.at) || "");
      assert.match(at, /^sha256:/);
      const read = await pill.picture(at);
      assert.deepEqual(read, { at, media_type: "image/png", data: pixel });

      // Hive's lines on a project since the member looked, as the hub says them.
      const looked = await pill.send("project.create", { name: "Looked at" }).answer;
      assert.equal(looked.ok, true, JSON.stringify(looked));
      const project = String((looked.ok && looked.output.project) || hub.rows("project").find((p) => p.name === "Looked at")?.id || "");
      const since = await pill.sinceSeen(project);
      assert.equal(since.project, project);
      assert.ok(Array.isArray(since.lines) && since.lines.every((l) => typeof l === "string"), JSON.stringify(since));
      assert.equal(typeof since.since, "number");
      assert.deepEqual(await pill.sinceSeen(project), since, "asked again with nothing new, the same lines");

      const threads = hub.rows("thread");
      assert.equal(threads.length, 2, "Made before + Looked at's Project setup");
      assert.ok(threads.some((row) => row.project === project && row.project_setup === true), "project.create opens Project setup");
      const thread = threads.find((row) => row.title === "Made before")!.id as string;

      // Drawn at once, then confirmed by the hub.
      const seen: string[] = [];
      const stop = pill.watchRow("thread", thread, (row) => seen.push(row?.title as string));
      await until(() => seen.length > 0);
      const sent = pill.send("thread.rename", { thread, title: "Renamed on the device" });
      await until(() => seen.at(-1) === "Renamed on the device", 1_000, "the rename drawn at once");
      const answer = await sent.answer;
      assert.equal(answer.ok, true, JSON.stringify(answer));
      await until(() => !pill.pending("thread", thread), 5_000, "the drawn row standing");
      assert.equal(hub.rows("thread").find((row) => row.id === thread)!.title, "Renamed on the device");

      // A thread made from the device.
      const made = await pill.send("thread.create", { title: "Made on the device", harness: "a-harness" }).answer;
      assert.equal(made.ok, true, JSON.stringify(made));
      await until(() => hub.rows("thread").length === 3, 5_000, "the hub holding the new thread");

      // Refused, with the reason, and taken back.
      const refused = await pill.send("thread.rename", { thread, title: "Too late" }, { expect: [{ row: { kind: "thread", id: thread }, rev: 1 }] }).answer;
      assert.equal(refused.ok, false);
      if (!refused.ok) assert.ok(refused.reason.length > 0);
      await until(() => pill.row("thread", thread)?.title === "Renamed on the device" && !pill.pending("thread", thread));

      // A repeat of an id gets the first answer, and does nothing again.
      const id = pill.newId("cmd");
      const first = await pill.send("thread.rename", { thread, title: "Once" }, { id }).answer;
      const again = await pill.send("thread.rename", { thread, title: "Once" }, { id }).answer;
      assert.equal(first.ok, true);
      assert.deepEqual(again, first);
      // Another command under a used id is refused, and changes nothing.
      const other = await pill.send("thread.rename", { thread, title: "Twice" }, { id }).answer;
      assert.equal(other.ok, false);
      if (!other.ok) assert.equal(other.rejected.why, "id_reused");
      await until(() => pill.row("thread", thread)?.title === "Once" && !pill.pending("thread", thread)).catch(async (e) => {
        throw new Error(`${e.message}: ${JSON.stringify({ row: pill.row("thread", thread), pending: pill.pending("thread", thread), stats: engine.stats(), other })}`);
      });
      assert.equal(hub.rows("thread").find((row) => row.id === thread)!.title, "Once");

      stop();
      await same();
      const clients = hub.cli(["get", "clients", "{}"]);
      assert.equal(clients.ok, true, JSON.stringify(clients));
      assert.ok(clients.result.ever >= 1, JSON.stringify(clients.result));
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

/** The pieces hold every stored piece from `after` on, once and in order. */
function assertWhole(w: Window) {
  let next = w.after + 1;
  for (const p of w.pieces) {
    const first = p.first || p.seq;
    assert.equal(first, next, `a piece starting at ${first} where ${next} was next`);
    next = p.seq + 1;
  }
  assert.equal(next - 1, w.last);
}

/** The times a node stamped on the text it streamed, in the order drawn. */
function stamps(w: Window): number[] {
  const out: number[] = [];
  for (const p of w.pieces) {
    if (p.entry?.kind !== "text") continue;
    for (const m of String(p.entry.text).matchAll(/t=(\d+) /g)) out.push(Number(m[1]));
  }
  return out;
}

function middle(xs: number[], q: number): number {
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor(s.length * q))] ?? 0;
}

test("pieces through the real hub: a thread opened in the middle of a node's turn has every piece once and in order; closed it gets nothing more; opened again only what it lacks", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-real-node-"));
  const hub = await RealHub.start(dir);
  let node: StandInNode | null = null;
  try {
    hub.cmd("harness.add", { name: "a-harness", version: "1" });
    hub.cmd("thread.create", { title: "A turn streams here", harness: "a-harness" });
    const thread = hub.rows("thread")[0]!.id as string;
    node = await StandInNode.start(hub);
    const { token } = hub.device("A test device");
    const { pill, engine, close } = await startLocal({ url: hub.url, token, ...quick, closeGrace: AT_ONCE }, KEEP_NOTHING);
    try {
      await pill.until((s) => s.caughtUp);
      // A message starts a turn on the node, and the node streams it: its
      // start, 600 pieces of text 5 ms apart in one block, its end.
      hub.cmd("thread.send", { thread, text: "Go on" });
      const turn = await node.ask("turn", { thread });
      assert.equal(turn.text, "Go on");
      await node.ask("stream", { thread, count: 600, every_ms: 5, block: 7 });
      await sleep(1_200);
      // Opened in the middle of the turn.
      const delays: number[] = [];
      let seen = 0;
      const watch = pill.watchThread(
        thread,
        (w) => {
          const all = stamps(w);
          if (all.length > seen && w.live) delays.push((performance.timeOrigin + performance.now()) * 1000 - all[all.length - 1]!);
          seen = all.length;
        },
        100_000,
      );
      const streamed = (await node.ask("streamed", { thread })).last as number;
      assert.equal(streamed, 602, "a start, 600 pieces and an end");
      await until(() => pill.thread(thread)?.last === streamed, 10_000, "the turn's end on screen");
      while (pill.thread(thread)!.after > 0) {
        const before = pill.thread(thread)!.after;
        watch.more(1_000);
        await until(() => pill.thread(thread)!.after < before, 5_000, "older pieces");
      }
      let w = pill.thread(thread)!;
      assertWhole(w);
      const times = stamps(w);
      assert.equal(times.length, 600, "every piece of text once");
      for (let i = 1; i < times.length; i++) assert.ok(times[i]! > times[i - 1]!, `piece ${i} in order`);
      assert.ok(w.pieces[0]!.turn && w.pieces[w.pieces.length - 1]!.turn, "the turn's start and end are its first and last pieces");
      assert.equal(engine.threads.anew, 0, "no hole: the run never started anew");
      assert.ok((engine.counts.types.piece ?? 0) > 100, "pieces came one by one");
      console.log(
        `node to subscriber, through the real hub, ${delays.length} pieces: median ${(middle(delays, 0.5) / 1000).toFixed(2)} ms, 99th ${(middle(delays, 0.99) / 1000).toFixed(2)} ms`,
      );

      // Closed: nothing more comes piece by piece.
      watch.stop();
      await sleep(200);
      const pieceFrames = engine.counts.types.piece ?? 0;
      hub.cmd("thread.send", { thread, text: "And more" });
      const second = await node.ask("turn", { thread, after: turn.turn });
      await node.ask("stream", { thread, count: 50, every_ms: 2, block: 8 });
      const later = (await node.ask("streamed", { thread })).last as number;
      assert.notEqual(second.turn, turn.turn);
      await sleep(400);
      assert.equal(engine.counts.types.piece ?? 0, pieceFrames, "a closed thread was sent pieces one by one");

      // Opened again: only what it lacks.
      const held = engine.threads.run(thread)!.last;
      const again = pill.watchThread(thread, () => {}, 100_000);
      await until(() => pill.thread(thread)?.last === later, 5_000, "the pieces it lacked");
      assert.ok(held >= streamed);
      assert.equal(engine.threads.anew, 0, "opened again it was sent only what follows what it held");
      w = pill.thread(thread)!;
      assertWhole(w);
      again.stop();
    } finally {
      await close();
    }
  } finally {
    await node?.stop();
    await hub.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test("the stand-in node tells only the turn it is asked for: one stopped before it is told is never told, nor told into the turn after it; what joins an open turn leaves it open", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-real-turns-"));
  const hub = await RealHub.start(dir);
  let node: StandInNode | null = null;
  try {
    hub.cmd("harness.add", { name: "a-harness", version: "1" });
    hub.cmd("thread.create", { title: "Stopped before it is told", harness: "a-harness" });
    const thread = hub.rows("thread")[0]!.id as string;
    const n = (node = await StandInNode.start(hub));
    const row = () => hub.rows("thread").find((t) => t.id === thread)!;
    const sent = async () => (await n.ask("last", { thread })).sent as number;
    const words = (text: string) => [{ kind: "text", text }];
    /** Whether the hub runs the turn the node took: the node knows it by its order's id, `turn:<thread>:<turn>:<n>`. */
    const runs = (turn: string) => row().state === "running" && !!row().turn && turn.split(":").includes(row().turn as string);
    let after: string | undefined;
    /** A message sent, and the turn the hub starts for it taken by the node. */
    const take = async (text: string): Promise<string> => {
      hub.cmd("thread.send", { thread, text });
      const { turn } = await n.ask("turn", { thread, ...(after ? { after } : {}) });
      return (after = turn as string);
    };
    /** The turn stopped untold: the node's own end of it, its only piece, is kept by the hub, and the turn is over there. */
    const stop = async () => {
      const before = await sent();
      hub.cmd("thread.interrupt", { thread });
      // Asked again at once: a second stop, whether it reaches the node or not, changes nothing.
      hub.cmd("thread.interrupt", { thread });
      await until(async () => (await sent()) > before, 10_000, "the node ending the stopped turn");
      assert.equal((await n.ask("streamed", { thread })).last, before + 1, "one end, and nothing else");
      await until(() => !row().turn && row().state !== "running", 10_000, "the hub ending the stopped turn");
    };
    /** Every way to tell a turn, asked for one that is over: refused, and nothing sent. */
    const untold = async (turn: string) => {
      const before = await sent();
      assert.deepEqual(await n.ask("play", { thread, turn, steps: [{ entry: words("late")[0] }] }), { started: false });
      assert.deepEqual(await n.ask("say", { thread, turn, entries: words("late"), wait: true }), { started: false, joined: false });
      assert.deepEqual(await n.ask("say", { thread, turn, entries: words("late"), join: true, wait: true }), { started: false, joined: false });
      assert.deepEqual(await n.ask("stream", { thread, turn, count: 3, every_ms: 1 }), { started: false });
      assert.equal(await sent(), before, "no piece of it was sent");
    };

    // Stopped, stopped again, then told late.
    const first = await take("The first");
    await stop();
    hub.cmd("thread.interrupt", { thread });
    await untold(first);
    assert.ok(!row().turn && row().state !== "running", "the thread stays stopped");

    // Stopped, and the next turn taken with nothing told in between: what is late for the one is not told into the other.
    const second = await take("The second");
    await stop();
    const third = await take("The third");
    assert.notEqual(third, second);
    await untold(second);
    assert.ok(runs(third), `the turn after it still runs: ${third}, ${JSON.stringify(row())}`);

    // Joined to the open turn: its words are sent, with no start or end, and the turn runs on.
    const before = await sent();
    assert.deepEqual(await n.ask("say", { thread, turn: third, entries: words("from outside"), chunk: 100, every_ms: 1, join: true, wait: true }), { started: true, joined: true });
    assert.equal(await sent(), before + 1, "its one piece, and no mark");
    // Not all sent in time: refused, and no more of it is sent.
    await assert.rejects(n.ask("say", { thread, entries: words("x".repeat(200)), chunk: 1, every_ms: 50, join: true, wait: true, within_ms: 120 }), /not in time/);
    const cut = await sent();
    assert.ok(cut < before + 1 + 200, "cut before its end");
    await sleep(300);
    assert.equal(await sent(), cut, "nothing more of it once it is cut");
    await until(async () => (await n.ask("last", { thread })).acked === cut, 10_000, "the hub keeping every piece sent, none missing");
    assert.ok(runs(third), `what joined did not end the turn: ${third}, ${JSON.stringify(row())}`);

    // The open turn is still told, whole, and ends as itself.
    assert.deepEqual(await n.ask("stream", { thread, turn: third, count: 5, every_ms: 1, block: 7 }), { started: true });
    assert.equal((await n.ask("streamed", { thread })).last, cut + 7, "a start, 5 pieces and an end");
    await until(() => !row().turn && row().state !== "running", 10_000, "the hub ending the told turn");
    await untold(third);
  } finally {
    await node?.stop();
    await hub.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test("a thread only kept is read ahead whole through the real hub, and is never left there as watched: its screen's pictures stop, come as it is shown, and stop again", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-real-rest-"));
  const hub = await RealHub.start(dir);
  let node: StandInNode | null = null;
  try {
    hub.cmd("harness.add", { name: "a-harness", version: "1" });
    hub.cmd("thread.create", { title: "On a screen", harness: "a-harness" });
    const thread = hub.rows("thread")[0]!.id as string;
    node = await StandInNode.start(hub, "A machine", { PILL_STAND_IN_CUA: "1" });
    const { token } = hub.device("A test device");
    const { pill, engine, close } = await startLocal({ url: hub.url, token, ...quick });
    try {
      await pill.until((s) => s.caughtUp);
      hub.cmd("thread.send", { thread, text: "Go on" });
      await node.ask("turn", { thread });
      await node.ask("stream", { thread, count: 20, every_ms: 2, block: 7 });
      const last = (await node.ask("streamed", { thread })).last as number;
      let shown = 0;
      pill.onCuaPip((frame) => void (frame.thread_id === thread && shown++));
      // Every picture the hub sent this device, seen or not.
      const sent = () => engine.counts.types.cua_pip ?? 0;
      await node.ask("cua_hold", { thread, jpeg_base64: "/9j/2Q==", every_ms: 25 });

      const warm = pill.watchThread(thread, () => {}, 200, { resting: true });
      // Not that it is live: a first picture read off the socket with the pieces has it closed on the hub, and so no longer
      // live, before the page is told of either.
      await until(() => pill.thread(thread)?.last === last, 5_000, "read ahead whole");
      assert.equal(pill.thread(thread)!.after, 0, "from its first piece");
      // The hub finds out at its first picture: closed there, and no more come.
      await until(() => sent() > 0, 5_000, "a first picture");
      await sleep(150);
      let n = sent();
      await sleep(400);
      assert.equal(sent(), n, "none is sent while nobody sees it");
      assert.equal(shown, 0, "nor was one handed on");

      const pane = pill.watchThread(thread, () => {});
      await until(() => shown > 3, 5_000, "shown: they come");
      await until(() => pill.thread(thread)!.live, 5_000, "live again, opened on the hub as it was shown");
      const held = pill.thread(thread)!;
      pane.rest(true);
      await sleep(150);
      n = sent();
      const seen = shown;
      await sleep(400);
      assert.deepEqual([sent(), shown], [n, seen], "out of sight, kept by its pane and the reading ahead: none again");
      assert.deepEqual([pill.thread(thread)!.after, pill.thread(thread)!.last], [held.after, held.last], "its view as it was");
      pane.rest(false);
      await until(() => shown > seen + 3, 5_000, "back on screen: they come");
      pane.stop();
      warm.stop();
    } finally {
      await close();
    }
  } finally {
    await node?.stop();
    await hub.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test(
  "a device revoked by the real hub is cut off at once and shows it signed out, with the reason",
  async () => {
    const dir = await mkdtemp(join(tmpdir(), "pill-real-revoke-"));
    const hub = await RealHub.start(dir);
    try {
      const { device, token } = hub.device("A phone");
      const { pill, close } = await startLocal({ url: hub.url, token, ...quick });
      try {
        await pill.until((s) => s.caughtUp);
        hub.cmd("device.revoke", { device });
        const t0 = performance.now();
        await until(() => pill.status.signedOut !== undefined, 3_000, "the device shown signed out");
        assert.ok(performance.now() - t0 < 1_000, "told at once, not when the line was dropped");
        assert.match(pill.status.signedOut!, /revoked/);
        assert.equal(pill.status.line, "stopped");
      } finally {
        await close();
      }
    } finally {
      await hub.stop();
      await rm(dir, { recursive: true, force: true });
    }
  },
);
