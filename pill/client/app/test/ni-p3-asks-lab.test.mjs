// What drives the NI-P3 asks lab over CDP (test/ni-p3-asks-lab.mjs: `cdpLine`, `labPage`, `openLab`, `probe`), on a
// stand-in socket, no browser: a command the browser never answers is given up on, its timer and its place let go of,
// and a lab that never draws says what everything was doing. In a real Chrome: test/ni-p3-asks-drive.test.mjs.
//
//   node --test test/ni-p3-asks-lab.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { cdpLine, labPage, openLab, pageWatch, probe } from "./ni-p3-asks-lab.mjs";

/** The browser's end of the socket: `answer(message)` is a command's result, `{ error }` its refusal, undefined no reply. */
class Socket extends EventTarget {
  readyState = WebSocket.OPEN;
  constructor(answer = () => undefined) {
    super();
    this.answer = answer;
  }
  say(message) {
    this.dispatchEvent(Object.assign(new Event("message"), { data: JSON.stringify(message) }));
  }
  send(text) {
    const m = JSON.parse(text);
    const a = this.answer(m);
    if (a !== undefined) queueMicrotask(() => this.say({ id: m.id, ...(a.error ? a : { result: a }) }));
  }
  end(kind, more) {
    this.readyState = WebSocket.CLOSED;
    this.dispatchEvent(Object.assign(new Event(kind), more));
  }
}

const timers = () => process.getActiveResourcesInfo().filter((x) => x === "Timeout").length;
const failure = (p) => p.then(() => assert.fail("it did not fail"), (e) => e);

/** A server on a port of its own, for the length of `use`. */
async function serving(handler, use) {
  const server = createServer(handler);
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  try {
    return await use(`http://127.0.0.1:${server.address().port}/`);
  } finally {
    server.closeAllConnections();
    await new Promise((r) => server.close(r));
  }
}

test("a command with no answer is given up on, named, with nothing left waiting; its late answer is nothing", async () => {
  const before = timers();
  const ws = new Socket();
  const line = cdpLine(ws, { timeoutMs: 60_000 });
  const lost = line.send("Runtime.evaluate", {}, { timeoutMs: 30 });
  assert.equal(line.pending(), 1);
  assert.equal(timers(), before + 1);
  const e = await failure(lost);
  assert.match(e.message, /^Runtime\.evaluate \(id 1\): no answer from the browser after \d+ ms$/);
  assert.deepEqual([e.cdpMethod, e.cdpId], ["Runtime.evaluate", 1]);
  assert.ok(e.elapsedMs >= 25 && e.elapsedMs < 10_000, `${e.elapsedMs} ms`);
  assert.equal(line.pending(), 0);
  assert.equal(timers(), before);
  ws.say({ id: 1, result: {} });
  assert.equal(line.pending(), 0);

  // The line's own limit, where a command names none.
  const short = cdpLine(new Socket(), { timeoutMs: 30 });
  assert.match((await failure(short.send("Page.enable"))).message, /^Page\.enable \(id 1\): no answer/);
});

test("a command answered or refused lets its timer go; an event is no answer", async () => {
  const before = timers();
  const events = [];
  const ws = new Socket((m) => (m.method === "No.such" ? { error: { message: "'No.such' wasn't found" } } : { got: m.params, session: m.sessionId }));
  const line = cdpLine(ws, { onEvent: (m) => events.push(m.method) });
  assert.deepEqual(await line.send("Page.enable", { a: 1 }, { sessionId: "S" }), { got: { a: 1 }, session: "S" });
  assert.match((await failure(line.send("No.such"))).message, /^No\.such \(id 2\): 'No\.such' wasn't found after \d+ ms$/);
  ws.say({ method: "Page.loadEventFired", params: {} });
  assert.deepEqual(events, ["Page.loadEventFired"]);
  assert.equal(line.pending(), 0);
  assert.equal(timers(), before);
});

for (const [kind, more, says] of [
  ["close", { code: 1006 }, /socket closed \(1006\)/],
  ["error", { message: "reset" }, /socket failed \(reset\)/],
])
  test(`the socket's ${kind} rejects every command waiting at once, and each one after`, async () => {
    const before = timers();
    const ws = new Socket();
    const line = cdpLine(ws, { timeoutMs: 60_000 });
    const waiting = [line.send("Page.navigate"), line.send("Runtime.evaluate")].map(failure);
    ws.end(kind, more);
    assert.equal(line.pending(), 0);
    assert.equal(timers(), before);
    const [a, b] = await Promise.all(waiting);
    assert.match(a.message, /^Page\.navigate \(id 1\): /);
    assert.match(b.message, /^Runtime\.evaluate \(id 2\): /);
    for (const e of [a, b, await failure(line.send("Page.enable"))]) assert.match(e.message, says);
    assert.match(line.gone(), says);
    assert.equal(timers(), before);
  });

test("a socket that will not take a command: rejected, nothing left waiting", async () => {
  const before = timers();
  const ws = new Socket(() => {
    throw new Error("not now");
  });
  const line = cdpLine(ws);
  assert.match((await failure(line.send("Page.enable"))).message, /not sent: not now/);
  ws.readyState = WebSocket.CLOSING;
  assert.match((await failure(line.send("Page.enable"))).message, /socket is not open/);
  assert.equal(line.pending(), 0);
  assert.equal(timers(), before);
});

const asks = (requestId, url, loaderId = "L1") => ({ method: "Network.requestWillBeSent", params: { requestId, loaderId, request: { method: "GET", url } } });

/** A browser whose page never draws: `look` answers the read of the page's state, `events` come as it navigates. */
const stuckBrowser = (look, events = []) => {
  const ws = new Socket(({ method, params }) => {
    if (method === "Target.createTarget") return { targetId: "T" };
    if (method === "Target.attachToTarget") return { sessionId: "S" };
    if (method === "Page.navigate") {
      for (const e of events) ws.say(e);
      return { loaderId: "L1" };
    }
    if (method === "Runtime.evaluate") return params.expression.includes("__nipLab") ? { result: { value: false } } : look();
    return {};
  });
  return ws;
};

test("a lab that never draws says the page's state, its requests, its server, its errors and its browser", async () => {
  const before = timers();
  await serving(
    (_, res) => res.writeHead(200).end("ok"),
    async (url) => {
      const page = await labPage(
        stuckBrowser(() => ({ result: { value: { readyState: "interactive", href: url, root: 0 } } }), [
          asks("0", "http://lab/of-the-page-before.js", "L0"),
          asks("1", "http://lab/done.js"),
          { method: "Network.loadingFinished", params: { requestId: "1" } },
          asks("2", "http://lab/never.js"),
          asks("3", "http://lab/half.js"),
          { method: "Network.responseReceived", params: { requestId: "3", response: { status: 200 } } },
          asks("4", "http://lab/outdated.js"),
          { method: "Network.responseReceived", params: { requestId: "4", response: { status: 504 } } },
          { method: "Network.loadingFinished", params: { requestId: "4" } },
          asks("6", "http://lab/outdated-cut.js"),
          { method: "Network.responseReceived", params: { requestId: "6", response: { status: 500 } } },
          { method: "Network.loadingFailed", params: { requestId: "6", errorText: "net::ERR_ABORTED", canceled: true } },
          asks("5", "http://lab/cut.js"),
          { method: "Network.loadingFailed", params: { requestId: "5", errorText: "net::ERR_CONNECTION_RESET" } },
          { method: "Runtime.exceptionThrown", params: { exceptionDetails: { exception: { description: "Error: broke" } } } },
          { method: "Log.entryAdded", params: { entry: { level: "error", text: "Failed to load resource", url: "http://lab/outdated.js" } } },
        ]),
      );
      const { message } = await failure(openLab(page, url, { what: `{"state":"sl-locked"}`, ms: 50 }));
      const lines = message.split("\n  ");
      assert.match(lines[0], /^the lab did not draw \{"state":"sl-locked"\} in \d+ ms$/);
      assert.equal(lines[1], `page: document.readyState interactive, children of #root 0, at ${url}`);
      assert.match(lines[2], /^pending requests \(2\): GET http:\/\/lab\/never\.js \[no response, \d+ ms\]; GET http:\/\/lab\/half\.js \[HTTP 200, body not in, \d+ ms\]$/);
      assert.equal(lines[3], "failed requests (3): GET http://lab/outdated.js [HTTP 504]; GET http://lab/outdated-cut.js [HTTP 500]; GET http://lab/cut.js [net::ERR_CONNECTION_RESET]");
      assert.match(lines[4], /^lab server: HTTP 200 in \d+ ms$/);
      assert.equal(lines[5], "page errors (1): Error: broke");
      assert.equal(lines[6], "browser log (1): Failed to load resource (http://lab/outdated.js)");
      assert.equal(lines[7], "browser: connected");
      assert.equal(lines.length, 8);
      assert.equal(page.pending(), 0);
    },
  );
  assert.equal(timers(), before);
});

test("with hundreds of requests in flight, one that stalls and those that fail late are told of; what is not shown is counted", async () => {
  const url = "http://127.0.0.1:1/";
  const of = async (events) => (await failure(openLab(await labPage(stuckBrowser(() => undefined, events)), url, { ms: 20, lookMs: 40 }))).message;
  // A load as the lab's: 300 at once, all answered but the last three.
  const all = Array.from({ length: 300 }, (_, i) => asks(`${i}`, `http://lab/m${i}.js`));
  const done = all.slice(0, 297).map((e) => ({ method: "Network.loadingFinished", params: { requestId: e.params.requestId } }));
  const late = await of([
    ...all,
    ...done,
    { method: "Network.responseReceived", params: { requestId: "298", response: { status: 504 } } },
    { method: "Network.loadingFinished", params: { requestId: "298" } },
    { method: "Network.loadingFailed", params: { requestId: "299", errorText: "net::ERR_CONNECTION_RESET" } },
  ]);
  assert.match(late, /\n  pending requests \(1\): GET http:\/\/lab\/m297\.js \[no response, \d+ ms\]\n/);
  assert.match(late, /\n  failed requests \(2\): GET http:\/\/lab\/m298\.js \[HTTP 504\]; GET http:\/\/lab\/m299\.js \[net::ERR_CONNECTION_RESET\]\n/);

  // None of them answered: the first 20 shown, the rest counted.
  const none = await of(all);
  assert.match(none, /\n  pending requests \(300\): GET http:\/\/lab\/m0\.js .*; GET http:\/\/lab\/m19\.js \[no response, \d+ ms\]; and 280 more\n/);

  // Past the most kept: said, never left out in silence.
  const flood = await of(Array.from({ length: 5_000 }, (_, i) => asks(`${i}`, `http://lab/m${i}.js`)));
  assert.match(flood, /\n  pending requests \(4096, and 904 past the most kept\): .*; and 4076 more\n/);
});

test("a wedged page and a silent server take nothing from what is said", async () => {
  await serving(
    () => {},
    async (url) => {
      const page = await labPage(stuckBrowser(() => undefined, [asks("1", "http://lab/never.js")]));
      const { message } = await failure(openLab(page, url, { ms: 20, lookMs: 40 }));
      assert.match(message, /page: document\.readyState not read: Runtime\.evaluate \(id \d+\): no answer from the browser after \d+ ms\n/);
      assert.match(message, /pending requests \(1\): GET http:\/\/lab\/never\.js/);
      assert.match(message, /lab server: no answer in \d+ ms\n/);
      assert.equal(page.pending(), 0);
    },
  );
  // Nothing on the port any more.
  const url = await serving(() => {}, (u) => u);
  assert.match(await probe(url), /^ECONNREFUSED after \d+ ms$/);
});

test("a look at the page that is lost is made again; a navigation refused is said", async () => {
  let looks = 0;
  const ws = stuckBrowser(() => undefined);
  const { answer } = ws;
  ws.answer = (m) => {
    if (m.method === "Page.navigate") return { errorText: "net::ERR_CONNECTION_REFUSED" };
    if (!m.params.expression?.includes("__nipLab")) return answer(m);
    return ++looks === 1 ? undefined : { result: { value: looks === 3 } };
  };
  const page = await labPage(ws);
  await openLab(page, "http://127.0.0.1:1/", { ms: 60_000, askMs: 30 });
  assert.equal(looks, 3);
  assert.equal(page.pending(), 0);
  looks = 3;
  const { message } = await failure(openLab(page, "http://127.0.0.1:1/", { ms: 20, lookMs: 40 }));
  assert.match(message, /\n  navigation failed: net::ERR_CONNECTION_REFUSED$/);

  // Navigation the browser answers with an error, and one it never answers.
  const navigating = async (reply) => {
    const ws = stuckBrowser(() => undefined);
    const { answer } = ws;
    ws.answer = (m) => (m.method === "Page.navigate" ? reply : answer(m));
    return (await failure(openLab(await labPage(ws), "http://127.0.0.1:1/", { ms: 20, lookMs: 40 }))).message;
  };
  assert.match(await navigating({ error: { message: "Cannot navigate to invalid URL" } }), /\n  navigation failed: Page\.navigate \(id \d+\): Cannot navigate to invalid URL after \d+ ms$/);
  assert.match(await navigating(undefined), /\n  navigation failed: Page\.navigate \(id \d+\): no answer from the browser after \d+ ms$/);
});

for (const [how, reply, opts, bound] of [
  ["done", {}, {}, 5_000],
  ["refused", { error: { message: "'HeapProfiler.collectGarbage' wasn't found" } }, {}, 5_000],
  ["never answered, given up on after `askMs`", undefined, { ms: 5_000, askMs: 30 }, 30],
  ["never answered, given up on after `ms` where that is less", undefined, { ms: 30, askMs: 5_000 }, 30],
])
  test(`the last page's garbage is collected before the next is opened, and nothing of either is told of as the next one's: ${how}`, async () => {
    const before = timers();
    const order = [];
    const bounds = [];
    const error = (value) => ({ method: "Runtime.consoleAPICalled", params: { type: "error", args: [{ value }] } });
    const ws = stuckBrowser(() => undefined);
    const { answer } = ws;
    let page;
    ws.answer = (m) => {
      if (!page) return answer(m);
      // What is still told of as each is sent; compared below, as a throw here is only a command not sent.
      order.push([m.method, page.said.length, page.watch.asked.size]);
      if (m.method === "HeapProfiler.collectGarbage") {
        ws.say(error("the last page, as it went"));
        ws.say(asks("late", "http://lab/of-the-last-page.js", "L0"));
        return reply;
      }
      if (m.method === "Page.navigate") {
        ws.say(error("this page"));
        return { loaderId: "L1" };
      }
      return { result: { value: true } };
    };
    page = await labPage(ws);
    const { send, watch: { reset } } = page;
    page.watch.reset = () => (order.push("reset"), reset());
    page.send = (method, params, more) => (method === "HeapProfiler.collectGarbage" && bounds.push(more?.timeoutMs), send(method, params, more));
    ws.say(error("the last page"));
    ws.say(asks("old", "http://lab/of-the-last-page.js", "L0"));
    await openLab(page, "http://127.0.0.1:1/", opts);
    assert.deepEqual(order, ["reset", ["HeapProfiler.collectGarbage", 0, 0], "reset", ["Page.navigate", 0, 0], ["Runtime.evaluate", 1, 0]]);
    assert.deepEqual(bounds, [bound], "how long it is waited for");
    assert.deepEqual(page.said, ["this page"]);
    assert.equal(page.pending(), 0);
    assert.equal(timers(), before);
  });

test("a test can end the wait itself, once it has seen enough", async () => {
  const page = await labPage(stuckBrowser(() => undefined, [asks("1", "http://lab/never.js")]));
  const { message } = await failure(openLab(page, "http://127.0.0.1:1/", { ms: 60_000, lookMs: 40, enough: () => page.watch.asked.size === 1 }));
  assert.match(message, /\n  pending requests \(1\): GET http:\/\/lab\/never\.js/);
  assert.ok(Number(message.match(/ in (\d+) ms\n/)[1]) < 60_000, message);
  assert.equal(page.pending(), 0);
});

test("a page that crashed, or a browser that went, is said at once, not waited for", async () => {
  await serving(
    (_, res) => res.end(),
    async (url) => {
      // Crashed with a look at it unanswered, which Chrome then never answers.
      const dying = stuckBrowser(() => undefined);
      const { answer } = dying;
      dying.answer = (m) => {
        if (!m.params.expression?.includes("__nipLab")) return answer(m);
        queueMicrotask(() => dying.say({ method: "Inspector.targetCrashed", params: {} }));
      };
      const crashed = await labPage(dying);
      const { message: said } = await failure(openLab(crashed, url, { ms: 600_000, askMs: 600_000, lookMs: 600_000 }));
      assert.match(said, /document\.readyState not read: the page crashed\n/);
      assert.match(said, /browser: the page crashed\n/);
      assert.equal(crashed.pending(), 0);
      // Chrome starts it again with the next load.
      dying.say({ method: "Inspector.targetReloadedAfterCrash", params: {} });
      assert.equal(crashed.gone(), null);

      const ws = stuckBrowser(() => undefined);
      const cut = await labPage(ws);
      const opening = failure(openLab(cut, url, { ms: 600_000 }));
      ws.end("close", { code: 1006 });
      const { message } = await opening;
      assert.match(message, /browser: the browser's debugging socket closed \(1006\)/);
      assert.match(message, /last look at the page failed: Runtime\.evaluate \(id \d+\): the browser's debugging socket closed \(1006\)/);
      assert.equal(cut.pending(), 0);
    },
  );
});

test("an exception Chrome takes back is no longer said, by its session and id", () => {
  const watch = pageWatch();
  const threw = (exceptionId, sessionId) => watch.on({ method: "Runtime.exceptionThrown", sessionId, params: { exceptionDetails: { exceptionId, exception: { description: "Error: broke" } } } });
  const revoked = (exceptionId, sessionId) => watch.on({ method: "Runtime.exceptionRevoked", sessionId, params: { exceptionId } });
  threw(1, "A");
  threw(1, "B");
  watch.on({ method: "Runtime.consoleAPICalled", params: { type: "error", args: [{ value: "Error: broke" }] } });
  revoked(1, "A");
  assert.deepEqual(watch.said, ["Error: broke", "Error: broke"]);
  revoked(1, "A");
  revoked(2, "B");
  assert.equal(watch.said.length, 2, "one revoked again, or never said, takes nothing out");
  // The load before's, taken back once the next has begun: not this load's.
  watch.reset();
  watch.on({ method: "Runtime.consoleAPICalled", params: { type: "error", args: [{ value: "its own" }] } });
  revoked(1, "B");
  assert.deepEqual(watch.said, ["its own"]);
});

test("what a load is watched for is bounded, and the next load starts from nothing", () => {
  const watch = pageWatch();
  for (let i = 0; i < 5_000; i++) {
    watch.on(asks(`p${i}`, "http://lab/pending.js"));
    watch.on({ method: "Runtime.consoleAPICalled", params: { type: "error", args: [{ value: "again" }] } });
    watch.on({ method: "Log.entryAdded", params: { entry: { level: "error", text: "again" } } });
  }
  assert.deepEqual([watch.asked.size, watch.said.length, watch.logs.length], [4096, 100, 100]);
  assert.deepEqual(watch.over, { asked: 904, said: 4_900, logs: 4_900 });
  watch.reset();
  for (let i = 0; i < 5_000; i++) {
    watch.on(asks(`f${i}`, "http://lab/failed.js"));
    watch.on({ method: "Network.loadingFailed", params: { requestId: `f${i}`, errorText: "net::ERR_FAILED" } });
  }
  assert.deepEqual([watch.asked.size, watch.said.length, watch.logs.length, watch.failed.length], [0, 0, 0, 4096]);
  assert.deepEqual(watch.over, { failed: 904 });
  watch.reset();
  assert.deepEqual([watch.failed.length, watch.over], [0, {}]);
  // The page before's, ending late: not this load's.
  watch.on({ method: "Network.loadingFailed", params: { requestId: "p1", errorText: "net::ERR_ABORTED", canceled: true } });
  assert.equal(watch.failed.length, 0);
});
