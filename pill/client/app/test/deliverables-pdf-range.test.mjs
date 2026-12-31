// A PDF read from its stream address a part at a time (`pdfRange.ts`): the first page of a large file opens from a
// few ranges, never the whole file; a part asked for after the ticket ran out mints the address again (once, for
// every part waiting on it) and asks again; a server that gives the whole file (`200`) gives it as data; and a reader
// let go stops every read in flight.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const R = await load("deliverables/adapters/pdfRange");

/** A hub's stream: `size` bytes; tickets in `dead` answer 404; `ranges: false` answers 200 with the whole file. */
function hub({ size = 5_000_000, dead = new Set(), ranges = true } = {}) {
  const body = new Uint8Array(size).map((_, i) => i % 251);
  const asked = [];
  const fetch = async (url, init) => {
    const range = init.headers?.Range ?? null;
    asked.push({ url, range, credentials: init.credentials });
    if (init.signal?.aborted) throw Object.assign(new Error("aborted"), { name: "AbortError" });
    if (dead.has(url)) return new Response("no such ticket", { status: 404 });
    const m = /^bytes=(\d+)-(\d+)$/.exec(range ?? "");
    if (!ranges || !m) return new Response(body, { status: 200, headers: { "Content-Length": String(size) } });
    const start = Number(m[1]);
    const end = Math.min(size - 1, Number(m[2]));
    return new Response(body.slice(start, end + 1), { status: 206, headers: { "Content-Range": `bytes ${start}-${end}/${size}` } });
  };
  return { body, asked, fetch };
}

test("Content-Range is read as numbers, and anything else is not", () => {
  assert.deepEqual(R.parseContentRange("bytes 0-65535/2219000"), { start: 0, end: 65535, total: 2219000 });
  assert.equal(R.parseContentRange("bytes 0-10/*"), null);
  assert.equal(R.parseContentRange("bytes 10-5/100"), null);
  assert.equal(R.parseContentRange(null), null);
});

test("a large PDF opens by range: its first part only, never the whole file; each page's part read as asked", async () => {
  const h = hub();
  const r = new R.RangeReader("https://hub.example/files/stream/t1", { fetch: h.fetch });
  const src = await r.open();
  assert.equal(src.kind, "range");
  assert.equal(src.total, 5_000_000);
  assert.equal(src.initial.length, R.INITIAL_RANGE);
  assert.deepEqual(h.asked, [{ url: "https://hub.example/files/stream/t1", range: `bytes=0-${R.INITIAL_RANGE - 1}`, credentials: "omit" }]);
  const part = await r.read(1_048_576, 1_048_576 + R.RANGE_CHUNK);
  assert.equal(part.length, R.RANGE_CHUNK);
  assert.deepEqual([...part.subarray(0, 4)], [...h.body.subarray(1_048_576, 1_048_580)]);
  assert.ok(h.asked.every((a) => a.range), "every read a range");
  const read = h.asked.reduce((n, a) => n + (Number(/-(\d+)$/.exec(a.range)[1]) - Number(/=(\d+)-/.exec(a.range)[1]) + 1), 0);
  assert.ok(read < 5_000_000 / 10, `read ${read} bytes of 5,000,000`);
});

test("a ticket that ran out mid-document is minted again once for every part waiting on it, and the parts asked again", async () => {
  const dead = new Set();
  const h = hub({ dead });
  let mints = 0;
  const remint = async () => {
    mints += 1;
    await new Promise((r) => setTimeout(r, 5));
    return `https://hub.example/files/stream/t${mints + 1}`;
  };
  const r = new R.RangeReader("https://hub.example/files/stream/t1", { fetch: h.fetch, remint, mayRemint: () => true });
  await r.open();
  dead.add("https://hub.example/files/stream/t1");
  const [a, b, c] = await Promise.all([r.read(100_000, 200_000), r.read(300_000, 400_000), r.read(900_000, 1_000_000)]);
  assert.equal(mints, 1, "one re-mint for the three parts");
  assert.equal(r.url, "https://hub.example/files/stream/t2");
  assert.deepEqual([a.length, b.length, c.length], [100_000, 100_000, 100_000]);
  assert.deepEqual([...b.subarray(0, 3)], [...h.body.subarray(300_000, 300_003)]);
});

test("a re-mint the guard refuses, or one that gives nothing, fails the part with the hub's answer", async () => {
  const dead = new Set(["https://hub.example/s/x"]);
  const h = hub({ dead });
  const r = new R.RangeReader("https://hub.example/s/x", { fetch: h.fetch, remint: async () => "https://hub.example/s/y", mayRemint: () => false });
  await assert.rejects(r.open(), /did not load \(404\)/);
  const none = new R.RangeReader("https://hub.example/s/x", { fetch: h.fetch, remint: async () => null });
  await assert.rejects(none.open(), /404/);
});

test("the first answer expired: minted again and opened from the fresh address", async () => {
  const dead = new Set(["https://hub.example/s/old"]);
  const h = hub({ dead });
  const r = new R.RangeReader("https://hub.example/s/old", { fetch: h.fetch, remint: async () => "https://hub.example/s/new" });
  const src = await r.open();
  assert.equal(src.kind, "range");
  assert.equal(r.url, "https://hub.example/s/new");
});

test("a server that sends the whole file (200), or a small PDF whose first part is all of it, opens as data", async () => {
  const whole = hub({ size: 300_000, ranges: false });
  const a = await new R.RangeReader("https://h/s/a", { fetch: whole.fetch }).open();
  assert.equal(a.kind, "whole");
  assert.equal(a.data.length, 300_000);
  const small = hub({ size: 20_000 });
  const b = await new R.RangeReader("https://h/s/b", { fetch: small.fetch }).open();
  assert.equal(b.kind, "whole");
  assert.equal(b.data.length, 20_000);
  assert.equal(small.asked.length, 1, "one request");
});

test("a reader let go stops its reads: nothing read after lands", async () => {
  const h = hub();
  const r = new R.RangeReader("https://h/s/c", { fetch: h.fetch });
  await r.open();
  r.abort();
  await assert.rejects(r.read(0, 10), (e) => e.name === "AbortError");
});

test("a ticket that runs out as the file moves to pill.link: the address held on this device is never read from here, whoever hears of it first", async () => {
  const t1 = "https://hub.example/s/t1";
  for (const held of ["local:range-1", "blob:https://app.example/1"])
    for (const first of ["the view", "the reader"]) {
      const at = `${held}, ${first} first`;
      const dead = new Set();
      const h = hub({ dead });
      let mints = 0;
      // Said by the view while the reader waits on its re-mint; checked below, as what a re-mint throws is swallowed.
      let told = null;
      const r = new R.RangeReader(t1, {
        fetch: h.fetch,
        remint: async () => {
          mints += 1;
          // As `DeliverableView` does: the fresh address is drawn, then answered; the view may say it before the answer.
          await new Promise((ok) => setTimeout(ok, 1));
          if (first === "the view") {
            told = r.isReminting;
            r.adopt(held);
          }
          return held;
        },
      });
      await r.open();
      dead.add(t1);
      const parts = await Promise.allSettled([r.read(100_000, 200_000), r.read(300_000, 400_000)]);
      if (first === "the reader") r.adopt(held);
      assert.deepEqual(parts.map((p) => p.reason?.message), Array(2).fill("Part of the PDF did not load (404)"), at);
      assert.equal(mints, 1, at);
      assert.equal(told, first === "the view" ? true : null, at);
      assert.equal(r.url, t1, `${at}: not taken`);
      assert.ok(h.asked.every((a) => a.url === t1), `${at}: never fetched`);
    }
});

const M = await load("deliverables/adapters/remint");

/** A reader whose re-mints the adapter's guard rules (`rangeMayRemint`), on a clock the test moves. */
function guarded(h, { mintDead = false } = {}) {
  let clock = 0;
  let mints = 0;
  const guard = M.remintGuard();
  const view = "dlv_1|rev_1";
  const r = new R.RangeReader("https://hub.example/s/t1", {
    fetch: h.fetch,
    now: () => clock,
    remint: async () => {
      mints += 1;
      const url = `https://hub.example/s/t${mints + 1}`;
      if (mintDead) h.dead.add(url);
      return url;
    },
    mayRemint: (age) => M.rangeMayRemint(guard, view, age),
  });
  return { r, wait: (ms) => (clock += ms), mints: () => mints };
}

test("two idle pauses on one document: each ticket that ran out is minted again, and the page reads on (P1-2)", async () => {
  const dead = new Set();
  const h = { ...hub({ dead }), dead };
  const g = guarded(h);
  await g.r.open();
  g.wait(M.TICKET_IDLE_MS + 5_000);
  dead.add("https://hub.example/s/t1");
  assert.equal((await g.r.read(1_000_000, 1_000_100)).length, 100, "read on after the first pause");
  assert.equal(g.r.url, "https://hub.example/s/t2");
  g.wait(M.TICKET_IDLE_MS + 5_000);
  dead.add("https://hub.example/s/t2");
  assert.equal((await g.r.read(2_000_000, 2_000_100)).length, 100, "and after the second, on the same document");
  assert.equal(g.r.url, "https://hub.example/s/t3");
  assert.equal(g.mints(), 2);
});

test("an address refused as soon as it is minted stops after one re-mint", async () => {
  const dead = new Set();
  const h = { ...hub({ dead }), dead };
  const g = guarded(h, { mintDead: true });
  await g.r.open();
  g.wait(M.TICKET_IDLE_MS + 5_000);
  dead.add("https://hub.example/s/t1");
  await assert.rejects(g.r.read(1_000_000, 1_000_100), /did not load \(404\)/);
  g.wait(1_000);
  await assert.rejects(g.r.read(1_000_000, 1_000_100), /did not load \(404\)/);
  g.wait(1_000);
  await assert.rejects(g.r.read(1_000_000, 1_000_100), /did not load \(404\)/);
  assert.equal(g.mints(), 1, "minted once, never again and again");
});

/** A hub whose first `fails` answers fail on the way: thrown `TypeError`s (a dropped network) or a gateway's status. */
function flaky(fails, how) {
  const h = hub();
  let n = 0;
  const fetch = async (url, init) => {
    n += 1;
    if (n <= fails) {
      if (how === "network") throw new TypeError("Failed to fetch");
      return new Response("bad gateway", { status: how });
    }
    return h.fetch(url, init);
  };
  return { fetch, tries: () => n };
}

test("a part that fails on the way (a dropped network, a 502, 503 or 504) is asked again twice, a moment apart (P2-3)", async () => {
  for (const how of ["network", 502, 503, 504]) {
    const waits = [];
    const f = flaky(2, how);
    const r = new R.RangeReader("https://h/s/t", { fetch: f.fetch, sleep: async (ms) => void waits.push(ms) });
    const src = await r.open();
    assert.equal(src.kind, "range", String(how));
    assert.equal(f.tries(), 3, `${how}: two tries more`);
    assert.deepEqual(waits, [...R.RETRY_DELAYS_MS], `${how}: a moment apart`);
  }
});

test("a part that keeps failing on the way is said to have failed after two more tries; a refusal or an error of the file's is never asked again", async () => {
  const f = flaky(99, 503);
  const r = new R.RangeReader("https://h/s/t", { fetch: f.fetch, sleep: async () => undefined });
  await assert.rejects(r.open(), /\(503\)/);
  assert.equal(f.tries(), 3);
  const net = flaky(99, "network");
  await assert.rejects(new R.RangeReader("https://h/s/t", { fetch: net.fetch, sleep: async () => undefined }).open(), TypeError);
  assert.equal(net.tries(), 3);
  for (const status of [400, 403, 500]) {
    const once = flaky(99, status);
    await assert.rejects(new R.RangeReader("https://h/s/t", { fetch: once.fetch, sleep: async () => undefined }).open(), new RegExp(`\\(${status}\\)`));
    assert.equal(once.tries(), 1, `${status} is not asked again`);
  }
});

test("a reader let go while it waits to ask again stops: nothing more is asked", async () => {
  const f = flaky(99, 503);
  let r;
  r = new R.RangeReader("https://h/s/t", { fetch: f.fetch, sleep: async () => r.abort() });
  await assert.rejects(r.open(), (e) => e.name === "AbortError");
  assert.equal(f.tries(), 1);
});

test("the ranges asked for are kept only when said (M4): a long read keeps no list", async () => {
  const h = hub();
  const quiet = new R.RangeReader("https://h/s/q", { fetch: h.fetch });
  await quiet.open();
  await quiet.read(0, 10);
  assert.deepEqual(quiet.asked, []);
  const kept = new R.RangeReader("https://h/s/k", { fetch: h.fetch, record: true });
  await kept.open();
  await kept.read(100, 110);
  assert.deepEqual(kept.asked, [[0, R.INITIAL_RANGE - 1], [100, 109]]);
});
