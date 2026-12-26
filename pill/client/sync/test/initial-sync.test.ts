// A device just paired, catching up a workspace of 10,000 threads through the real feed: what a first screen draws
// comes first and small (Home's threads, or a project's discussions), nothing is written to the device while the
// catch-up streams (the thread table is written whole once), the screen is told how far along it is, and no
// background storm of whole thread rows follows it over a relay.

import { test } from "node:test";
import assert from "node:assert/strict";

import { NoDisk } from "../src/disk.js";
import type { Delta } from "../src/disk.js";
import { fillsWhenIdle } from "../src/engine.js";
import type { Engine } from "../src/engine.js";
import type { Row } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import type { SyncPhase, SyncProgress } from "../src/protocol.js";
import { StandIn, until } from "./hub.js";
import { assertEqualsRecord, sleep } from "./util.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000 };

/** A disk that keeps nothing and writes down every save: when, mid catch-up or not, and the kinds written whole. */
class Recording extends NoDisk {
  engine: Engine | null = null;
  saves: Array<{ at: number; catching: boolean; parts: string[]; wholes: Array<[string, number]> }> = [];
  override async save(delta?: Delta) {
    if (!delta) return;
    const copy = this.engine?.copy;
    this.saves.push({
      at: performance.now(),
      catching: copy?.catching ?? false,
      parts: copy ? [...copy.whole] : [],
      wholes: delta.wholes.map(([kind, rows]) => [kind, rows.length]),
    });
  }
}

/** Every `get` `threads` the engine hands the line (direct or paced through a relay): the threads asked for. */
function recordFills(engine: Engine): string[][] {
  const asked: string[][] = [];
  const e = engine as unknown as { up: (key: string, frame: { t: string; what?: string; threads?: string[] }) => unknown };
  const up = e.up.bind(engine);
  e.up = (key, frame) => {
    if (frame.t === "get" && frame.what === "threads") asked.push([...(frame.threads ?? [])]);
    return up(key, frame);
  };
  return asked;
}

/** A world of 10,000 threads (500 in each of 20 projects), with Home threads and some of each archived. */
async function bigWorld(hub: StandIn) {
  const world = await hub.ask("world", { threads: 10_000, items: 200, outcomes: 20, asks: 50 });
  const project = world.projects[0] as string;
  const home: string[] = [];
  for (let n = 0; n < 250; n++) home.push((await hub.ask("thread", { title: `Home ${n}` })).id as string);
  for (const thread of home.slice(0, 10)) await hub.cmd("thread.archive", { thread });
  const copy = await hub.ask("copy");
  const threads = (copy.rows.threads as Array<{ kind: string; row: Row }>).filter((r) => r.kind === "thread").map((r) => r.row);
  const inProject = threads.filter((t) => t.project === project && (t.origin as Row).kind === "member");
  const archivedHere = inProject.slice(1, 31).map((t) => t.id as string);
  for (const thread of archivedHere) await hub.cmd("thread.archive", { thread });
  return { project, home, archivedHere, threads: threads.length };
}

test("a device just paired takes 10,000 threads: a small first part, no save while it streams, its progress said", async () => {
  const hub = await StandIn.start();
  try {
    const { project, threads } = await bigWorld(hub);
    for (const onScreen of [null, project]) {
      const disk = new Recording();
      const statuses: SyncProgress[] = [];
      const parts: Array<{ part: string; at: number; threads: Row[] }> = [];
      const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, project: onScreen, disk, locks: null, offline: true, saveEvery: 20, ...quick });
      disk.engine = engine;
      try {
        const caughtUp = engine.copy.caughtUp.bind(engine.copy);
        engine.copy.caughtUp = (rev, part) => {
          const applied = caughtUp(rev, part);
          parts.push({ part: part ?? "all", at: performance.now(), threads: part === "first" ? [...engine.copy.kind("thread").values()] : [] });
          return applied;
        };
        const unwatch = pill.onStatus((s) => s.sync && statuses.push(s.sync));
        const t0 = performance.now();
        engine.handle({ op: "online" });
        await until(() => engine.caughtUp, 60_000, "the first catch-up");
        const took = performance.now() - t0;
        await assertEqualsRecord(hub, engine, 60_000);
        await sleep(100);
        unwatch();

        // 1. What a first screen draws comes first, and small.
        assert.deepEqual(parts.map((p) => p.part), ["core", "first", "threads", "all"]);
        const first = parts[1]!.threads;
        for (const t of first) {
          assert.equal(t.project ?? null, onScreen, `${t.id as string} came with another place's first screen`);
          assert.notEqual(t.state, "archived");
        }
        // Home: the most recent 200 of its 240 threads not archived. The project: its 500 discussions but the 30
        // archived; never its hidden check-ins at rest.
        assert.equal(first.length, onScreen === null ? 200 : 470);
        assert.ok(first.every((t) => (t.origin as Row).hidden !== true));

        // 2. Nothing written while the catch-up streams: once at the first part's end (small), once at the thread
        // index's (the one time the thread table is written whole), then the rest once it ends.
        const mid = disk.saves.filter((s) => s.catching);
        assert.ok(mid.length <= 2, `${mid.length} saves mid catch-up: ${JSON.stringify(mid.map((s) => s.parts))}`);
        assert.ok(mid.every((s) => s.parts.includes("first")), "a save before the first part ended");
        const bigThreadWrites = disk.saves.flatMap((s) => s.wholes).filter(([kind, n]) => kind === "thread" && n > 1_000);
        assert.ok(bigThreadWrites.length <= 1, `the thread table was written whole ${bigThreadWrites.length} times`);
        const firstAt = parts[1]!.at;
        const threadsAt = parts[2]!.at;
        const during = disk.saves.filter((s) => s.at > firstAt && s.at < threadsAt && s.catching && !s.parts.includes("threads"));
        assert.ok(during.length <= 1, `${during.length} saves while the thread index streamed`);
        assert.ok(disk.saves.some((s) => !s.catching), "saved once it ended");

        // 3. Its progress, said: connecting, then each part, then ready; counts exact; not more than every 150 ms.
        const phases: SyncPhase[] = [];
        for (const s of statuses) if (phases[phases.length - 1] !== s.phase) phases.push(s.phase);
        const order: SyncPhase[] = ["connecting", "core", "first", "history", "ready"];
        const seen = phases.filter((p) => order.includes(p));
        assert.deepEqual(seen.filter((p, n) => seen.indexOf(p) === n), order, `phases ${phases.join(" > ")}`);
        const last = statuses[statuses.length - 1]!;
        assert.equal(last.phase, "ready");
        assert.equal(last.initial, false);
        assert.ok(statuses.filter((s) => s.phase !== "ready").every((s) => s.initial), "a device just paired is initial until it is caught up");
        assert.equal(last.partsDone, 4);
        assert.equal(last.partsTotal, 4);
        assert.ok(last.totalRows !== null && last.totalRows > threads, `total ${last.totalRows}`);
        assert.equal(last.rows, last.totalRows, "every row the hub said it would send came");
        assert.ok(last.wireBytes > 0);
        assert.equal(last.viaRelay, false);
        const history = statuses.filter((s) => s.phase === "history");
        const streamed = threadsAt - firstAt;
        if (streamed > 600) {
          assert.ok(history.some((s) => s.totalRows !== null && s.rows < s.totalRows && s.partTotalRows !== null && s.partRows <= s.partTotalRows), "no progress mid part");
        }
        assert.ok(history.length <= streamed / 150 + 4, `${history.length} statuses in ${Math.round(streamed)} ms of the thread index`);
        console.log(
          `10k threads, ${onScreen === null ? "Home" : "a project"} on screen: first part ${first.length} threads at ${Math.round(firstAt - t0)} ms, ` +
            `caught up in ${Math.round(took)} ms, ${last.totalRows} rows, ${last.wireBytes} bytes on the wire, ${mid.length} saves mid catch-up, ${statuses.length} statuses`,
        );
      } finally {
        await close();
      }
    }
  } finally {
    await hub.stop();
  }
});

test("over a relay no thread row is filled in the background nor for a list's rows watched; one opened comes whole at once", async () => {
  const hub = await StandIn.start();
  try {
    await hub.ask("world", { threads: 2_000, items: 50, outcomes: 10, asks: 20 });
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, offline: true, fillEvery: 30, fillBatch: 250, ...quick });
    try {
      // As if the line were on a pill.link relay.
      (engine as unknown as { throughRelay: () => boolean }).throughRelay = () => true;
      const asked = recordFills(engine);
      engine.handle({ op: "online" });
      // As the app's search does from the start: every thread listed, and each one's row watched (`useRowsOf`).
      const watched: Array<() => void> = [];
      const stopList = pill.watchList({ kind: "thread" }, (keys) => {
        for (const key of keys.slice(watched.length)) watched.push(pill.watchRow("thread", key, () => {}));
      });
      await pill.until((s) => s.caughtUp);
      assert.equal(pill.status.sync?.viaRelay, true);
      const slim = engine.copy.slim.size;
      assert.ok(slim >= 2_000, `${slim} rows held cut`);
      await until(() => watched.length >= slim, 5_000, "every listed row watched");
      await sleep(400);
      assert.deepEqual(asked, [], "rows were filled for a list, or in the background, through the relay");
      assert.equal(engine.copy.slim.size, slim);

      // On demand: a thread opened comes whole, alone.
      const opened = [...engine.copy.slim][0]!;
      const watch = pill.watchThread(opened, () => {});
      await until(() => !engine.copy.slim.has(opened), 5_000, "the opened row whole");
      assert.deepEqual(asked, [[opened]]);
      watch.stop();
      stopList();
      for (const stop of watched) stop();
      await assertEqualsRecord(hub, engine);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("on a direct line rows are filled while idle, the place on screen first, never archived threads or hidden workers, which come whole when opened", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 1_000, items: 100, outcomes: 10, asks: 20 });
    const project = world.projects[3] as string;
    const archived = (world.first_threads as string[]).slice(20, 30);
    for (const thread of archived) await hub.cmd("thread.archive", { thread });
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, project, offline: true, fillEvery: 30, fillBatch: 100, ...quick });
    try {
      const asked = recordFills(engine);
      engine.handle({ op: "online" });
      await pill.until((s) => s.caughtUp);
      const rows = engine.copy.kind("thread");
      const passedOver = () => [...engine.copy.slim].every((t) => !fillsWhenIdle(rows.get(t)));
      // Filled until only rows passed over are cut (an archived row that changed after the catch-up comes whole with
      // its change); then nothing more is asked for.
      await until(passedOver, 20_000, "every row worth filling filled");
      const done = asked.length;
      await sleep(200);
      assert.equal(asked.length, done, "asked again with nothing left worth filling");
      const filled = asked.flat();
      for (const t of archived) assert.ok(!filled.includes(t), `archived ${t} was filled in the background`);
      assert.ok(filled.every((t) => fillsWhenIdle(rows.get(t))));
      const cut = [...engine.copy.slim];
      assert.ok(cut.length > 0, "nothing was passed over");
      // The project on screen first: its rows lead the first batch.
      const here = (t: string) => rows.get(t)?.project === project;
      const firstBatch = asked[0]!;
      const leading = firstBatch.findIndex((t) => !here(t));
      assert.ok(leading === -1 || firstBatch.slice(leading).every((t) => !here(t)), "a row of another place came before the project's");
      assert.ok(firstBatch.filter(here).length >= 40, `${firstBatch.filter(here).length} of the project's rows in the first batch`);

      // A thread passed over, opened: whole at once.
      const watch = pill.watchThread(cut[0]!, () => {});
      await until(() => !engine.copy.slim.has(cut[0]!), 5_000, "the passed-over thread's row whole");
      watch.stop();
      await assertEqualsRecord(hub, engine);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a thread row watched whole comes whole, on a relay too, even a worker at rest passed over while idle; one watched plainly stays cut", async () => {
  const hub = await StandIn.start();
  try {
    await hub.ask("world", { threads: 1_000, items: 100, outcomes: 10, asks: 20 });
    // Workers at rest: never filled while idle, so held cut until asked for.
    const copy = await hub.ask("copy");
    const resting = (copy.rows.threads as Array<{ kind: string; row: Row }>)
      .filter((r) => r.kind === "thread" && !fillsWhenIdle(r.row) && r.row.state !== "archived")
      .map((r) => r.row.id as string);
    assert.ok(resting.length >= 3, `${resting.length} workers at rest`);
    const [early, later, plain] = resting as [string, string, string];
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, offline: true, fillEvery: 30, fillBatch: 250, ...quick });
    try {
      (engine as unknown as { throughRelay: () => boolean }).throughRelay = () => true;
      const asked = recordFills(engine);
      // Watched whole before the catch-up brought it: asked for once the catch-up ends.
      const stopEarly = pill.keepThreadWhole(early);
      // A plain watch is never told a row is cut (`Value.cut` goes to a whole hold alone).
      const plainCuts: boolean[] = [];
      const stopPlain = pill.watchRow("thread", plain, (_row, _pending, cut) => plainCuts.push(cut));
      engine.handle({ op: "online" });
      await pill.until((s) => s.caughtUp);
      await until(() => !engine.copy.slim.has(early), 5_000, "the row watched whole before the catch-up, whole");
      assert.ok(engine.copy.slim.has(later) && engine.copy.slim.has(plain), "only the row watched whole was filled");
      assert.ok(typeof engine.copy.kind("thread").get(early)?.created_rev === "number");

      // Watched whole after: asked for at once, alone.
      const n = asked.length;
      // What the hold is told, and what `threadWhole` reads, as each value lands: cut while the copy holds the row cut
      // (its whole row asked for, not come), then whole once it is filled.
      const told: Array<{ cut: boolean; whole: boolean | undefined; slim: boolean }> = [];
      assert.equal(pill.threadWhole(later), undefined, "not held whole yet: unknown");
      const stopLater = pill.keepThreadWhole(later, (_row, _pending, cut) => told.push({ cut, whole: pill.threadWhole(later), slim: engine.copy.slim.has(later) }));
      await until(() => !engine.copy.slim.has(later), 5_000, "the row watched whole after the catch-up, whole");
      assert.deepEqual(asked.slice(n), [[later]]);
      await until(() => told.at(-1)?.cut === false, 5_000, "the hold told the row is whole");
      const first = told[0]!;
      assert.equal(first.cut, true, `first told cut while held cut: ${JSON.stringify(told)}`);
      assert.equal(first.whole, false, "threadWhole reads false while cut");
      for (const t of told) if (t.cut) assert.equal(t.whole, false, "every cut value reads not whole");
      assert.deepEqual(told.at(-1), { cut: false, whole: true, slim: false }, "filled: told whole, threadWhole true");
      assert.equal(pill.threadWhole(later), true);
      assert.ok(told.findIndex((t) => !t.cut) > 0, "never told whole before it was cut");
      assert.ok(told.slice(told.findIndex((t) => !t.cut)).every((t) => !t.cut), "once whole, never told cut again");
      // Let go of, then watched whole again: a new subscription in the engine (the client shares one only while it is
      // held), and the copy holds the row whole already, so nothing more is asked.
      stopLater();
      await sleep(200);
      const again: boolean[] = [];
      const stopAgain = pill.keepThreadWhole(later, (_row, _pending, cut) => again.push(cut));
      await sleep(200);
      assert.deepEqual(asked.slice(n), [[later]], "a row already whole was asked for again");
      assert.deepEqual(again, [false], "held again while whole: told whole at once");
      assert.equal(pill.threadWhole(later), true);
      assert.ok(!engine.copy.slim.has(later), "the row let go of and held again stays whole");
      assert.ok(engine.copy.slim.has(plain), "a row watched plainly was filled");
      assert.ok(plainCuts.length > 0, "the plain watch was answered");
      assert.ok(plainCuts.every((c) => c === false), `a plain watch of a cut row is never told cut: ${JSON.stringify(plainCuts)}`);
      assert.equal(pill.threadWhole(plain), undefined, "a row watched plainly is not held whole");
      for (const stop of [stopEarly, stopPlain, stopAgain]) stop();
      await assertEqualsRecord(hub, engine);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});
