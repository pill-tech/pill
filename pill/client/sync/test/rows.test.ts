// The copy against the real record, through the real feed: after a first
// catch-up, after changes, after an hour's changes missed, and after being
// sent the collections whole. Deletions included.

import { test } from "node:test";
import assert from "node:assert/strict";

import { fillsWhenIdle } from "../src/engine.js";
import { startLocal } from "../src/local.js";
import { LISTS } from "../src/lists.js";
import { StandIn, until } from "./hub.js";
import { assertEqualsRecord, checkIns, sleep } from "./util.js";
import { DICTATION_CHUNKED_AUDIO } from "../src/dictation.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000 };

test("the copy equals the record after a first catch-up, after changes, after an hour missed, and when sent whole", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 2_000, items: 600, outcomes: 30, asks: 80 });
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      // 1. A first catch-up: everything, whole.
      const rows = await assertEqualsRecord(hub, engine);
      assert.ok(rows > 2_700, `${rows} rows`);
      assert.equal(engine.copy.resets, 3);

      // A list on screen follows the copy.
      const project = world.projects[0] as string;
      // The project's threads, and the check-in its Hive was opened with to place the items.
      const listed = 2_000 / 20 + (await checkIns(hub, project));
      let lists = 0;
      const stop = pill.watchList(LISTS.discussions(project), () => lists++);
      await until(() => pill.list(LISTS.discussions(project)) !== undefined);
      assert.equal(pill.list(LISTS.discussions(project))!.length, listed);

      // 2. Changes while connected: renames, items closed (they leave the
      // copy), asks answered (they leave too), new threads.
      const outcome = (await hub.ask("outcome", { project, title: "Ship it" })).id as string;
      const items: string[] = [];
      for (let n = 0; n < 12; n++) items.push((await hub.ask("item", { outcome, title: `Item ${n}` })).id);
      const asks: string[] = [];
      const asking: string[] = [];
      for (let n = 0; n < 6; n++) {
        const thread = (await hub.ask("thread", { project, title: `Asking ${n}` })).id;
        asking.push(thread);
        asks.push((await hub.ask("ask", { thread, title: `Which ${n}?` })).id);
      }
      for (let round = 0; round < 6; round++) {
        await hub.cmd("thread.rename", { thread: world.first_threads[round], title: `Round ${round}` });
        await hub.ask("close", { item: items[round]! });
        await hub.cmd("ask.answer", { ask: asks[round]!, part: "p1", value: { kind: "text", text: "This one." }, through: "" });
        await assertEqualsRecord(hub, engine);
      }
      assert.equal(engine.copy.get("ask", asks[0]!), undefined, "an answered ask has left the copy");
      assert.equal(engine.copy.get("item", items[0]!), undefined, "a closed item has left the copy");
      assert.equal(engine.copy.resets, 3, "changes came as changes");
      // The six new discussions joined the list, and any check-in the hub
      // opened meanwhile: raising asks or closing items may open a hidden
      // one in the project (HM-1), or a worker scoped to an item (HM-2).
      const keys = pill.list(LISTS.discussions(project))!;
      assert.equal(keys.length, 2_000 / 20 + 6 + (await checkIns(hub, project)));
      for (const thread of asking) assert.ok(keys.includes(thread), `${thread} is in the list`);
      // It wakes once with the list, then once a batch that moves it, not
      // once a row: at most once for each thread that joined.
      const joined = keys.length - listed;
      assert.ok(joined >= 6, `${joined} joined`);
      assert.ok(lists >= 2 && lists <= 1 + joined, `the list woke ${lists} times for ${joined} joined`);
      stop();

      // 3. An hour's changes missed: the device is offline while the
      // workspace keeps going, then comes back.
      await hub.ask("offline", { on: true });
      await until(() => engine.line.state !== "open");
      for (let n = 0; n < 300; n++) await hub.cmd("thread.rename", { thread: world.first_threads[n % 64], title: `Away ${n}` });
      for (let n = 6; n < 12; n++) await hub.ask("close", { item: items[n]! });
      for (let n = 0; n < 40; n++) await hub.ask("thread", { project, title: `New while away ${n}` });
      await hub.ask("offline", { on: false });
      engine.handle({ op: "online" });
      await assertEqualsRecord(hub, engine);
      assert.equal(engine.copy.resets, 3, "what was missed came as changes, not whole");

      // 4. Sent whole: the hub now holds another record, behind the
      // revision the client has. Every row of the old one goes.
      await hub.ask("offline", { on: true });
      await until(() => engine.line.state !== "open");
      await hub.ask("world", { threads: 60, items: 10, outcomes: 3, asks: 4 });
      await hub.ask("offline", { on: false });
      engine.handle({ op: "online" });
      const after = await assertEqualsRecord(hub, engine);
      assert.ok(after < 200, `${after} rows`);
      assert.equal(engine.copy.resets, 6, "every collection was sent whole");
      assert.equal(engine.counts.broken, 0);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("while the record changes all the time the copy equals it whenever both are at one revision", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 400, items: 100, outcomes: 10, asks: 20 });
    const { engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await assertEqualsRecord(hub, engine);
      await hub.ask("running", { threads: 200, per_second: 5, seconds: 2 });
      await sleep(2_500);
      await assertEqualsRecord(hub, engine);
      assert.equal(engine.counts.broken, 0);
      assert.ok((engine.counts.types.rows ?? 0) > 10, "changes came in batches");
      void world;
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a first catch-up comes in parts: the first screen is whole before the thread index and the rest; rows cut to a list come whole when a thread is opened", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 2_000, items: 600, outcomes: 30, asks: 80 });
    const project = world.projects[0] as string;
    const statuses: Array<{ first: boolean; caughtUp: boolean }> = [];
    const parts: Array<{ part: string; threads: number; asks: number; items: number; outcomes: number }> = [];
    // No idle fill: on a slow machine it would make rows whole before they are counted as cut.
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, project, offline: true, fillEvery: 60_000, ...quick });
    try {
      // What the copy holds as each part is said to be whole.
      const caughtUp = engine.copy.caughtUp.bind(engine.copy);
      engine.copy.caughtUp = (rev, part) => {
        const n = (kind: string) => engine.copy.kind(kind).size;
        parts.push({ part: part ?? "all", threads: n("thread"), asks: n("ask"), items: n("item"), outcomes: n("outcome") });
        return caughtUp(rev, part);
      };
      const unwatch = pill.onStatus((s) => statuses.push({ first: s.first, caughtUp: s.caughtUp }));
      engine.handle({ op: "online" });
      await assertEqualsRecord(hub, engine);
      unwatch();
      // Beside the threads asked for, the check-ins opened with the Hives to place the items: threads too.
      const [ours, all] = [await checkIns(hub, project), await checkIns(hub)];
      assert.deepEqual(parts.map((p) => p.part), ["core", "first", "threads", "all"]);
      const [core, first, index] = parts as [typeof parts[0], typeof parts[0], typeof parts[0]];
      assert.ok(core.outcomes === 30 && core.threads === 0 && core.asks === 0, JSON.stringify(core));
      // The first screen: the project's discussions and the asks; not the
      // rest of the index, not the items. The check-ins the hub opened with
      // the project's Hive are no discussion: at rest, they come with the
      // rest of the index (only one running would come first).
      assert.deepEqual([first.threads, first.asks, first.items], [2_000 / 20 + (await checkIns(hub, project, ["running"])), 80, 0]);
      assert.ok(ours > 0, "the items opened no check-in");
      assert.deepEqual([index.threads, index.items], [2_000 + all, 0]);
      assert.ok(statuses.some((s) => s.first && !s.caughtUp), "a status said the first screen was whole before the catch-up ended");
      assert.ok(engine.counts.core > 0 && engine.counts.core <= engine.counts.first);
      assert.ok(engine.counts.first <= engine.counts.index && engine.counts.index <= engine.counts.caughtUp);
      assert.equal(engine.copy.kind("ask").size, 80);

      // Every thread row came cut to what a list draws.
      assert.equal(engine.copy.slim.size, 2_000 + all);
      const thread = world.first_threads[3] as string;
      assert.equal(engine.copy.get("thread", thread)!.model, undefined);

      // Opened, its row comes whole.
      const watch = pill.watchThread(thread, () => {});
      await until(() => !engine.copy.slim.has(thread), 5_000, "the opened thread's row whole");
      const copy = await hub.ask("copy");
      const record = (copy.rows.threads as Array<{ kind: string; row: Record<string, unknown> }>).find((r) => r.kind === "thread" && r.row.id === thread)!.row;
      assert.deepEqual(engine.copy.get("thread", thread), record);
      watch.stop();

      // A change to a thread comes whole.
      const other = world.first_threads[4] as string;
      await hub.cmd("thread.rename", { thread: other, title: "Renamed" });
      await until(() => !engine.copy.slim.has(other), 5_000, "the changed thread's row whole");
      await assertEqualsRecord(hub, engine);
    } finally {
      await close();
    }

    // Taken whole: no parts, nothing cut.
    const whole = await startLocal({ url: hub.url, token: hub.token, project, whole: true, ...quick });
    try {
      await assertEqualsRecord(hub, whole.engine);
      assert.equal(whole.engine.copy.slim.size, 0);
      assert.equal(whole.engine.counts.first, 0);
    } finally {
      await whole.close();
    }
  } finally {
    await hub.stop();
  }
});

test("rows cut to a list are filled in while the device is idle, in small batches, never while a list or thread is loading, until the copy is whole", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 2_000, items: 100, outcomes: 10, asks: 20 });
    const project = world.projects[0] as string;
    const every = 150;
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, project, fillEvery: every, fillBatch: 250, ...quick });
    try {
      // Every request for whole rows, with when it went.
      const asked: Array<{ at: number; n: number }> = [];
      const send = engine.line.send.bind(engine.line);
      engine.line.send = (frame) => {
        if (frame.t === "get" && frame.what === "threads") asked.push({ at: performance.now(), n: frame.threads.length });
        return send(frame);
      };
      await pill.until((s) => s.caughtUp);
      const caught = performance.now();
      assert.equal(engine.copy.slim.size, 2_000 + (await checkIns(hub)));

      // A list put on screen: nothing is asked for until the device has been idle a while. Timed from when the engine
      // is told of it: the page's subscription takes a moment to reach it, and a fill due in that moment is not one
      // made while it knew a list was loading.
      let loading = Infinity;
      const handle = engine.handle.bind(engine);
      engine.handle = (message) => {
        const list = (w: object) => "list" in w;
        const told = (message.op === "sub" && list(message.what)) || (message.op === "subs" && message.subs.some((s) => list(s.what)));
        if (told && loading === Infinity) loading = performance.now();
        handle(message);
      };
      const stop = pill.watchList(LISTS.discussions(project), () => {});
      // Every row filled in but the hidden check-ins, which are filled in only when opened (`fillsWhenIdle`).
      const passedOver = await checkIns(hub);
      await until(() => engine.copy.slim.size === passedOver, 20_000, "every cut row filled in");
      assert.ok([...engine.copy.slim].every((t) => !fillsWhenIdle(engine.copy.get("thread", t))), "a row worth filling was left cut");
      stop();
      assert.ok(loading < Infinity, "the engine was told of the list");
      assert.ok(asked.length >= 8, `${asked.length} batches`);
      assert.ok(asked.every((a) => a.n <= 250), "small batches");
      assert.ok(asked.every((a) => a.at >= caught), "nothing asked for during the catch-up");
      assert.ok(!asked.some((a) => a.at > loading && a.at < loading + every - 5), "nothing asked for while the list loads");
      // One batch at a time.
      for (let n = 1; n < asked.length; n++) assert.ok(asked[n]!.at - asked[n - 1]!.at >= every - 5);
      await assertEqualsRecord(hub, engine);

      // Whole: nothing more is asked for.
      const done = asked.length;
      await sleep(every * 4);
      assert.equal(asked.length, done);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a sign-in address from the hub reaches the page as it came and is kept nowhere", async () => {
  const hub = await StandIn.start();
  try {
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await until(() => pill.status.caughtUp, 5_000, "the first catch-up");
      const before = engine.digest().digest;
      const got: Array<{ account: string; link: string; code?: string }> = [];
      const stop = pill.onSignInLink((l) => got.push(l));
      await until(async () => (await hub.ask("sign_in_link", { account: "gemini", link: "https://accounts.example/sign-in?client=pill", code: "ABCD-1234" })).sent > 0, 5_000, "a connected device");
      await until(() => got.length > 0, 5_000, "the address on the page");
      assert.deepEqual(got[0], { account: "gemini", link: "https://accounts.example/sign-in?client=pill", code: "ABCD-1234" });
      // Not in the copy, nor in what is saved.
      assert.equal(engine.digest().digest, before);
      stop();
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("how a sign-in's catchers stand reaches the page as the hub says it, of an account or a flow, and is kept nowhere", async () => {
  const hub = await StandIn.start();
  try {
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await until(() => pill.status.caughtUp, 5_000, "the first catch-up");
      const before = engine.digest().digest;
      const got: unknown[] = [];
      const stop = pill.onOauthCapture((s) => got.push(s));
      await until(async () => (await hub.ask("oauth_capture", { account: "codex", state: "listening", port: 1455 })).sent > 0, 5_000, "a connected device");
      await hub.ask("oauth_capture", { account: "codex", state: "caught", port: 1455 });
      await hub.ask("oauth_capture", { flow_id: "rmo_1", state: "from_a_later_hub" });
      await until(() => got.length > 2, 5_000, "all three on the page");
      assert.deepEqual(got, [
        { account: "codex", state: "listening", port: 1455 },
        { account: "codex", state: "caught", port: 1455 },
        { flow_id: "rmo_1", state: "from_a_later_hub" },
      ]);
      assert.equal(engine.digest().digest, before);
      stop();
      await hub.ask("oauth_capture", { account: "codex", state: "none" });
      await sleep(50);
      assert.equal(got.length, 3, "let go, nothing more is heard");
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a change of a View's store from the hub reaches the page as it came and is kept nowhere", async () => {
  const hub = await StandIn.start();
  try {
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await until(() => pill.status.caughtUp, 5_000, "the first catch-up");
      const before = engine.digest().digest;
      // The hub keeps a View's member-scoped store: said in the welcome, read by the View's host.
      assert.equal(pill.hasFeature("sidebar_page_member_store"), true);
      assert.ok(pill.status.features?.includes("catch_up_parts"));
      assert.equal(pill.hasFeature("not_a_feature"), false);
      // Recordings of any length, in pieces: said in the welcome, so a mic pressed never waits to ask.
      assert.equal(pill.hasFeature(DICTATION_CHUNKED_AUDIO), true);
      const got: unknown[] = [];
      const stop = pill.onSidebarPageStoreChanged((c) => got.push(c));
      const page = "spg_01JD0000000000000000000019";
      const set = { page, scope: "member", key: "__ls__:theme", value: "dark", entry_rev: 3, removed: false, updated_at: 1794873600000 };
      await until(async () => (await hub.ask("sidebar_page_store_changed", set)).sent > 0, 5_000, "a connected device");
      await until(() => got.length > 0, 5_000, "the change on the page");
      assert.deepEqual(got[0], { page, scope: "member", key: "__ls__:theme", value: "dark", entry_rev: 3, removed: false, updated_at: 1794873600000 });
      // Removed: no value, said as removed.
      await hub.ask("sidebar_page_store_changed", { page, scope: "member", key: "__ls__:theme", entry_rev: 0, removed: true, updated_at: 1794873600001 });
      await until(() => got.length > 1, 5_000, "the removal on the page");
      assert.deepEqual(got[1], { page, scope: "member", key: "__ls__:theme", entry_rev: 0, removed: true, updated_at: 1794873600001 });
      // Not in the copy, nor in what is saved; and let go, nothing more is heard.
      assert.equal(engine.digest().digest, before);
      stop();
      await hub.ask("sidebar_page_store_changed", { ...set, scope: "page", key: "columns" });
      await sleep(300);
      assert.equal(got.length, 2);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a View's sign-in is kept on the hub, read back as metadata alone, and its changes reach the page and nothing else", async () => {
  const hub = await StandIn.start();
  try {
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await until(() => pill.status.caughtUp, 5_000, "the first catch-up");
      assert.equal(pill.hasFeature("sidebar_page_auth"), true);
      const before = engine.digest().digest;
      const page = "spg_01JD0000000000000000000019";
      assert.deepEqual(await pill.pageAuthStatus("github", { page }), { connected: false, provider: "github", scope: "page", expired: false });
      const secret = "gho_never_back_7f6e5d";
      const kept = await pill.pageAuthConnect("github", { kind: "oauth", access_token: secret, refresh_token: "ghr_never_back_4c3b2a", account_label: "octo@example.com" }, { page });
      assert.equal(kept.connected, true);
      assert.equal(kept.kind, "oauth");
      assert.equal(kept.account_label, "octo@example.com");
      assert.equal(kept.version, 1);
      assert.ok(!JSON.stringify(kept).includes(secret), "never a value back");
      await pill.pageAuthConnect("linear", { kind: "api_key", secret: "lin_never_back_1a2b3c" }, { scope: "workspace" });
      const list = await pill.pageAuthList(page);
      assert.deepEqual(list.map((s) => [s.provider, s.scope]).sort(), [["github", "page"], ["linear", "workspace"]]);
      assert.ok(!JSON.stringify(list).includes("never_back"));
      // A View's own sign-in names its View; a malformed one is refused by the hub.
      await assert.rejects(pill.pageAuthStatus("github"), /names the View/);
      await assert.rejects(pill.pageAuthConnect("github", { kind: "api_key" }, { page }), /secret/);
      assert.deepEqual(await pill.pageAuthDisconnect("github", { page }), { connected: false, provider: "github", scope: "page", expired: false });
      // Changes from the hub reach the page as metadata, kept nowhere.
      const got: unknown[] = [];
      const stop = pill.onSidebarPageAuthChanged((c) => got.push(c));
      const change = { page, status: { connected: true, provider: "github", scope: "page", kind: "oauth", updated_at: 1794873600000, expired: false, version: 2 } };
      await until(async () => (await hub.ask("sidebar_page_auth_changed", change)).sent > 0, 5_000, "a connected device");
      await until(() => got.length > 0, 5_000, "the change on the page");
      assert.deepEqual(got[0], change);
      assert.equal(engine.digest().digest, before, "nothing of it in the copy");
      stop();
      await hub.ask("sidebar_page_auth_changed", change);
      await sleep(300);
      assert.equal(got.length, 1);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("the health row is held as the hub sends it, read from the page, and sent again after a dropped line", async () => {
  const hub = await StandIn.start();
  try {
    const row = (well: boolean, at: number) => ({
      well,
      at,
      recall: { known: false, behind_s: null, answering: null, last_answered: null },
      harnesses: [{ name: "a harness", working: well, why: well ? null : "the provider answered 429", errors_last_hour: well ? 0 : 1, last_error: null }],
      places: [{ kind: "hub", id: null, name: "the hub", up: true, away_since: null }],
      // What the hub has checked: the stand-in sends none (the hub fills it in since its health checks).
      checks: [],
    });
    await hub.ask("health", { row: row(true, 1) });
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      const seen: Array<Record<string, unknown> | null> = [];
      const stop = pill.watchHealth((h) => seen.push(h));
      await until(() => (pill.health() as { at?: number } | null | undefined)?.at === 1, 5_000, "the health row after welcome");
      assert.deepEqual(pill.health(), row(true, 1));

      await hub.ask("health", { row: row(false, 2) });
      await until(() => (pill.health() as { at?: number } | null | undefined)?.at === 2, 5_000, "the changed health row");
      assert.equal((pill.health() as { well: boolean }).well, false);

      // Not part of the copy's rows, nor of what is saved.
      const before = engine.digest().digest;

      // After a dropped line the hub sends it again.
      engine.copy.kind("health").clear();
      await hub.ask("cut");
      await until(() => engine.copy.get("health", "workspace") !== undefined, 10_000, "the health row after the line came back");
      assert.equal(engine.digest().digest, before);
      stop();
      assert.ok(seen.length >= 2);
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});
