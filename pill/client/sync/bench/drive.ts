// Drives the measurements in a real browser: a headless Chrome, spoken to
// over its own debugging protocol (no other library), a small file server
// for the page, the stand-in hub over the real record, and the real hub with
// a stand-in node.
//
//   CHROME=/path/to/chrome-headless-shell [PHASES=base,lines,real] node dist/bench/drive.js
//   PHASES=hour HOUR_MINUTES=60 CUT_MINUTES=3 ...
//
// Phases: `base` (catch-up, switches, running, the start from the device),
// `lines` (the same over a bad line, shaped by the kernel; needs sudo),
// `real` (pieces from a node through the real hub), `hour` (an hour of
// running with the line dropped every few minutes), `tabs` (two tabs of one
// browser on one device database). Prints each measurement
// as it is taken, all of them as JSON at the end, and exits 1 if a check failed.

import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import { readFile, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join, resolve, dirname, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { digest } from "../src/digest.js";
import { cut, keyOf } from "../src/frames.js";
import type { Row } from "../src/frames.js";
import { StandIn } from "../test/hub.js";
import { RealHub, StandInNode } from "../test/real.js";

const here = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(here, "../.."); // pill/client/sync
type Send = (method: string, params?: Record<string, unknown>, sessionId?: string) => Promise<any>;
/** The app's test harnesses' evaluator (plain JavaScript, in no build of this package's): found from ROOT as it runs. */
const { evalInSession } = (await import(pathToFileURL(join(ROOT, "../app/test/eval-in-session.mjs")).href)) as {
  evalInSession(send: Send, sessionId: string, expression: string, opts?: { pollMs?: number }): Promise<any>;
};

const TYPES: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".json": "application/json" };

/**
 * The packages the client imports by name, and each one's browser build. A browser resolves no bare name, and an import
 * map reaches the page alone, never its worker, which is what reads the wire: so the name is put to its address in each
 * script as it is served.
 */
const PACKAGES: Record<string, string> = { fflate: fileURLToPath(import.meta.resolve("fflate/browser")) };
const PACKAGE_AT = "/packages/";
const addressed = (script: string) => script.replace(/(\bfrom\s*|\bimport\s*\(?\s*)(["'])([^"'./][^"']*)\2/g, (all, before: string, quote: string, name: string) => (Object.hasOwn(PACKAGES, name) ? `${before}${quote}${PACKAGE_AT}${name}.js${quote}` : all));

function serve(): Promise<{ port: number; close(): void }> {
  const server = createServer(async (req, res) => {
    let path: string;
    try {
      path = decodeURIComponent((req.url ?? "/").split("?")[0]!);
    } catch {
      res.writeHead(400).end(); // a malformed escape (`/%zz`)
      return;
    }
    const named = path.startsWith(PACKAGE_AT) && path.endsWith(".js") ? path.slice(PACKAGE_AT.length, -".js".length) : "";
    const known = Object.hasOwn(PACKAGES, named);
    const file = known ? PACKAGES[named]! : resolve(ROOT, "." + path);
    if (!known && !file.startsWith(ROOT + sep)) {
      res.writeHead(403).end();
      return;
    }
    try {
      const body = await readFile(file);
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream", "cache-control": "no-store" });
      res.end(extname(file) === ".js" ? addressed(body.toString("utf8")) : body);
    } catch {
      res.writeHead(404).end();
    }
  });
  return new Promise((r) => server.listen(0, "127.0.0.1", () => r({ port: (server.address() as { port: number }).port, close: () => server.close() })));
}

/** One connection to the browser, flattened sessions. */
class Cdp {
  private ws: WebSocket;
  private n = 0;
  private waiting = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();
  readonly events: Array<{ method: string; params: any; sessionId?: string }> = [];
  private constructor(ws: WebSocket) {
    this.ws = ws;
    ws.onmessage = (event) => {
      const m = JSON.parse(String(event.data));
      if (m.id !== undefined) {
        const w = this.waiting.get(m.id);
        this.waiting.delete(m.id);
        if (m.error) w?.reject(new Error(`${m.error.message} ${m.error.data ?? ""}`));
        else w?.resolve(m.result);
      } else this.events.push(m);
    };
  }
  static open(url: string): Promise<Cdp> {
    const ws = new WebSocket(url);
    return new Promise((resolve, reject) => {
      ws.onopen = () => resolve(new Cdp(ws));
      ws.onerror = () => reject(new Error("the browser's debugging line did not open"));
    });
  }
  send(method: string, params: Record<string, unknown> = {}, sessionId?: string): Promise<any> {
    const id = ++this.n;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  }
  close() {
    this.ws.close();
  }
}

async function launch(chrome: string): Promise<{ cdp: Cdp; stop(): Promise<void> }> {
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const args = [
    "--headless",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--no-first-run",
    "--no-default-browser-check",
    // The build server runs boxes without user namespaces, which Chrome's
    // sandbox needs. Only our own page is loaded.
    ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]),
    "about:blank",
  ];
  const child = spawn(chrome, args, { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise<string>((resolve, reject) => {
    let text = "";
    child.stderr.on("data", (d) => {
      text += String(d);
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) resolve(m[1]!);
    });
    child.on("exit", (code) => reject(new Error(`the browser stopped (${code}): ${text.slice(-2000)}`)));
  });
  const cdp = await Cdp.open(url);
  return {
    cdp,
    async stop() {
      cdp.close();
      child.kill("SIGKILL");
      await rm(profile, { recursive: true, force: true });
    },
  };
}


// ------------------------------------------------------------ a bad line

/**
 * Shapes the loopback traffic to and from `port` with the kernel's own
 * network emulator: `spec` is netem's (`delay 50ms`, `rate 1mbit loss 1%`),
 * applied to each direction. `null` takes it away. The loopback's packets
 * are made the size of a real network's (MTU 1500, no segment offload) while
 * it is on. Needs `sudo` on the build server.
 */
function shape(port: number, spec: string | null): string {
  const run = (...args: string[]) => execFileSync("sudo", ["-n", ...args], { stdio: "pipe" }).toString();
  try {
    run("tc", "qdisc", "del", "dev", "lo", "root");
  } catch {
    /* none */
  }
  const offload = (on: boolean) => {
    try {
      run("ethtool", "-K", "lo", "tso", on ? "on" : "off", "gso", on ? "on" : "off", "gro", on ? "on" : "off");
      return true;
    } catch {
      return false;
    }
  };
  if (!spec) {
    run("ip", "link", "set", "lo", "mtu", "65536");
    offload(true);
    return "plain";
  }
  run("ip", "link", "set", "lo", "mtu", "1500");
  const segmented = offload(false);
  run("tc", "qdisc", "add", "dev", "lo", "root", "handle", "1:", "prio", "bands", "4", "priomap", ..."1 2 2 2 1 2 0 0 1 1 1 1 1 1 1 1".split(" "));
  run("tc", "qdisc", "add", "dev", "lo", "parent", "1:4", "handle", "40:", "netem", ...spec.split(" "), "limit", "100000");
  for (const way of ["dport", "sport"]) {
    run("tc", "filter", "add", "dev", "lo", "parent", "1:0", "protocol", "ip", "prio", "1", "u32", "match", "ip", way, String(port), "0xffff", "flowid", "1:4");
  }
  return `${spec} each way on port ${port}, MTU 1500${segmented ? ", no offload" : ""}`;
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function main() {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const phases = new Set((process.env.PHASES ?? "base,lines,real").split(","));
  const results: Record<string, unknown> = {};
  const say = (name: string, value: unknown) => {
    results[name] = value;
    console.log(`${name}: ${JSON.stringify(value)}`);
  };
  const failures: string[] = [];
  const check = (ok: boolean, what: string) => {
    if (!ok) {
      failures.push(what);
      console.log(`FAILED: ${what}`);
    }
  };

  const needWorld = phases.has("base") || phases.has("lines") || phases.has("hour");
  // The tabs phase closes the first tab: nothing can follow it in that tab.
  if (phases.has("tabs") && phases.has("hour")) throw new Error("run the tabs phase without the hour");
  const hub = await StandIn.start([]);
  const files = await serve();
  const browser = await launch(chrome);
  let port = 0;
  try {
    const { cdp } = browser;
    const version = await cdp.send("Browser.getVersion");
    say("browser", { product: version.product, userAgent: version.userAgent });

    /** A tab with the bench page, and a way to run an expression in it. */
    const tab = async (page: string) => {
      const { targetId } = await cdp.send("Target.createTarget", { url: page });
      const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
      await cdp.send("Runtime.enable", {}, sessionId);
      await cdp.send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }, sessionId);
      // A promise is held by the page and asked after till it settles: seldom, as each look takes a little of the main
      // thread being measured.
      const run = (expression: string) =>
        evalInSession((method, params, session) => cdp.send(method, params, session), sessionId, expression, { pollMs: 100 }).catch((e) => {
          throw e?.exceptionDetails ? new Error(`${expression.slice(0, 200)}: ${JSON.stringify(e.exceptionDetails).slice(0, 2000)}`) : e;
        });
      for (let i = 0; !(await run("typeof bench !== 'undefined'")); i++) {
        // A module that did not load (a name the browser cannot resolve) is said as what it is.
        if (i === 100) throw new Error(`the bench page did not start: ${JSON.stringify(cdp.events.filter((e) => e.sessionId === sessionId && e.method === "Runtime.exceptionThrown").map((e) => e.params.exceptionDetails?.exception?.description ?? e.params.exceptionDetails?.text)).slice(0, 2000)}`);
        await sleep(50);
      }
      return { targetId, sessionId, run };
    };
    const first = await tab(`http://127.0.0.1:${files.port}/bench/page.html`);
    const { sessionId, run } = first;
    const heap = async () => {
      const out: Record<string, number> = {};
      const sessions = new Map<string, string>();
      for (const e of cdp.events) {
        if (e.method === "Target.attachedToTarget") sessions.set(e.params.sessionId, e.params.targetInfo.type);
        if (e.method === "Target.detachedFromTarget") sessions.delete(e.params.sessionId);
      }
      sessions.set(sessionId, "page");
      for (const [sid, type] of sessions) {
        try {
          await cdp.send("HeapProfiler.collectGarbage", {}, sid);
          const h = await cdp.send("Runtime.getHeapUsage", {}, sid);
          out[`${type}:${sid.slice(0, 6)}`] = h.usedSize;
        } catch {
          /* gone */
        }
      }
      return out;
    };

    const url = JSON.stringify(hub.url);
    const token = JSON.stringify(hub.token);
    port = Number(new URL(hub.url).port);
    let world: any = null;
    if (needWorld) {
      // The workspace of the architecture's measurements.
      const t0 = Date.now();
      world = await hub.ask("world", { threads: 10_000, items: 5_000, outcomes: 200, asks: 500 });
      say("world", { threads: world.threads, asks: world.asks, rev: world.rev, builtMs: Date.now() - t0 });
      // Transcripts for the threads likely to be warm or opened: the first
      // threads (asks, Hives) and, once the warm set is known, the rest of it.
      for (const thread of world.first_threads.slice(0, 64)) await hub.ask("say", { thread, count: 600, transcript: true });
      await run(`bench.firstCatchUp(${url}, ${token}, "probe")`);
      const probe = await run("bench.stats()");
      const filled = new Set<string>(world.first_threads.slice(0, 64));
      let added = 0;
      for (const thread of probe.warmThreads as string[]) {
        if (filled.has(thread)) continue;
        filled.add(thread);
        added++;
        await hub.ask("say", { thread, count: 600, transcript: true });
      }
      say("warm_set", { threads: (probe.warmThreads as string[]).length, transcriptsAdded: added });
      await run("bench.close()");
      await run(`bench.drop("probe")`);
    }
    const project = world ? JSON.stringify(world.projects[0]) : "null";

    if (phases.has("base")) {
      const projects = JSON.stringify(world.projects);
      const threads = JSON.stringify(world.first_threads);
      // 1. The first catch-up, three times, each into an empty database.
      for (let n = 1; n <= 3; n++) say(`first_catch_up_${n}`, await run(`bench.firstCatchUp(${url}, ${token}, "first-${n}", ${project})`));
      await run(`bench.drop("first-1")`);
      await run(`bench.drop("first-2")`);
      // Memory with 10,000 threads held and the warm set in; the database's size.
      await sleep(6_000);
      say("held", await run("bench.stats()"));
      say("storage", await run("bench.storage()"));
      say("heap_bytes", await heap());
      // 2. What a switch reads from the copy, with 10,000 threads held.
      say("switches", await run(`bench.switches(${threads}, ${projects}, 300)`));
      // 3. 300 threads running, one list and one thread on screen, the thread streaming.
      const streaming = world.first_threads[1] as string;
      await hub.ask("running", { threads: 300, per_second: 1, seconds: 25 });
      await hub.ask("stream", { thread: streaming, count: 1_000, every_ms: 20, block: 9_000 });
      say("running_300", await run(`bench.running(${project}, ${JSON.stringify(streaming)}, 15)`));
      say("heap_bytes_running", await heap());
      // 4. A streamed piece alone, from the socket to the subscriber.
      await sleep(12_000);
      await hub.ask("stream", { thread: streaming, count: 400, every_ms: 25, block: 9_001 });
      say("streamed_piece", await run(`bench.running(${project}, ${JSON.stringify(streaming)}, 8)`));
      // 5. The page closed and opened again with no network, from the
      // device's database: the first screen, then the copy whole.
      await run("bench.close()");
      for (let n = 1; n <= 5; n++) say(`start_from_device_${n}`, await run(`bench.startFromDevice(${url}, ${token}, "first-3", ${project})`));
      say("back_online", await run("bench.goOnline()"));
      await run("bench.close()");
      await run(`bench.drop("first-3")`);
    }

    if (phases.has("lines")) {
      // Threads with a transcript that no device holds or keeps warm.
      const cold = (await hub.ask("threads", { from: 5_000, count: 40 })).threads as string[];
      for (const thread of cold) await hub.ask("say", { thread, count: 600, transcript: true });
      const lines: Array<[string, string | null]> = [
        ["loopback", null],
        ["50 ms each way", "delay 50ms"],
        ["1 Mbit/s, 1% loss", "rate 1mbit loss 1%"],
        ["1 Mbit/s, 1% loss, 50 ms each way", "delay 50ms rate 1mbit loss 1%"],
      ];
      let n = 0;
      for (const [name, spec] of lines) {
        const how = shape(port, spec);
        try {
          const out: Record<string, unknown> = { how };
          for (let k = 1; k <= 2; k++) out[`first_catch_up_${k}`] = await run(`bench.firstCatchUp(${url}, ${token}, "line-${n}-${k}", ${project})`);
          out.open_never_held = await run(`bench.openNever(${JSON.stringify(cold.slice(n * 10, n * 10 + 10))})`);
          out.command_answer = await run(`bench.commands(${JSON.stringify(world.first_threads[2])}, 10)`);
          say(`line: ${name}`, out);
        } finally {
          shape(port, null);
        }
        await run("bench.close()");
        for (let k = 1; k <= 2; k++) await run(`bench.drop("line-${n}-${k}")`);
        n++;
      }
    }

    if (phases.has("real")) {
      // Pieces through the real hub, from a stand-in node.
      const dir = await mkdtemp(join(tmpdir(), "pill-real-"));
      const real = await RealHub.start(dir);
      let node: StandInNode | null = null;
      try {
        real.cmd("harness.add", { name: "a-harness", version: "1" });
        for (let k = 0; k < 31; k++) real.cmd("thread.create", { title: `Thread ${k}`, harness: "a-harness" });
        const threads = real.rows("thread").map((row) => row.id as string);
        const thread = threads[0]!;
        node = await StandInNode.start(real);
        const device = real.device("A browser");
        await run(`bench.reopen(${JSON.stringify(real.url)}, ${JSON.stringify(device.token)}, "real")`);
        const turn = async (t: string, count: number, every: number, block: number) => {
          real.cmd("thread.send", { thread: t, text: `Go on, ${block}` });
          await node!.ask("turn", { thread: t, within_ms: 10_000 });
          await node!.ask("stream", { thread: t, count, every_ms: every, block });
        };
        // Alone: 1,000 pieces 10 ms apart; the thread is opened 3 s in.
        await turn(thread, 1_000, 10, 1);
        await sleep(3_000);
        const alone = await run(`bench.watchTurn(${JSON.stringify(thread)}, 1002, 60000)`);
        say("real_turn_alone", alone);
        check(alone.problems.length === 0 && alone.texts === 1_000 && alone.anew === 0 && alone.last === 1002, "the thread opened mid-turn has every piece once and in order");
        // Beside 30 other threads streaming 20 pieces a second each.
        const before = (await node.ask("last", { thread })).sent as number;
        for (let k = 1; k <= 30; k++) await turn(threads[k]!, 400, 50, 2);
        await turn(thread, 1_000, 10, 2);
        await sleep(3_000);
        const busy = await run(`bench.watchTurn(${JSON.stringify(thread)}, ${before + 1002}, 60000)`);
        say("real_turn_beside_30", busy);
        check(busy.problems.length === 0 && busy.texts === 2_000 && busy.anew === 0, "beside 30 streaming threads, every piece once and in order");
        await run("bench.close()");
        await run(`bench.drop("real")`);
      } finally {
        await node?.stop();
        await real.stop();
        await rm(dir, { recursive: true, force: true });
      }
    }

    if (phases.has("tabs")) {
      // Two tabs of one browser on one device database: the browser's own
      // lock (navigator.locks) picks the one that writes.
      const tabs = await hub.ask("world", { threads: 2_000, items: 600, outcomes: 30, asks: 80 });
      const second = await tab(`http://127.0.0.1:${files.port}/bench/page.html`);
      await run(`bench.reopen(${url}, ${token}, "tabs")`);
      await second.run(`bench.reopen(${url}, ${token}, "tabs")`);
      const before = { first: await run("bench.status()"), second: await second.run("bench.status()") };
      check(before.first.writer === true && before.second.writer === false, "one tab writes, the other reads");
      // Both follow the record; only the writer saves.
      for (let n = 0; n < 20; n++) await hub.cmd("thread.rename", { thread: tabs.first_threads[n], title: `Both ${n}` });
      await sleep(2_000);
      const saves = { first: (await run("bench.stats()")).counts.saves, second: (await second.run("bench.stats()")).counts.saves };
      check(saves.second === 0, "the tab that reads saves nothing");
      // The writing tab is closed as a person closes it: the other takes over.
      const t0 = Date.now();
      await cdp.send("Target.closeTarget", { targetId: first.targetId });
      let after = await second.run("bench.status()");
      while (!after.writer && Date.now() - t0 < 10_000) {
        await sleep(5);
        after = await second.run("bench.status()");
      }
      const tookOverMs = Date.now() - t0;
      check(after.writer === true, "the reading tab writes once the other is closed");
      await sleep(2_500);
      const stats = await second.run("bench.stats()");
      const mine = await second.run("bench.digest()");
      // Opened again from the device alone: the copy the second tab wrote.
      const back = await second.run(`bench.startFromDevice(${url}, ${token}, "tabs", ${JSON.stringify(tabs.projects[0])})`);
      const fromDevice = await second.run("bench.digest()");
      check(fromDevice.digest === mine.digest && fromDevice.rev === mine.rev, "the device holds what the tab that took over wrote");
      say("tabs", { before: { first: before.first.writer, second: before.second.writer }, saves, tookOverMs, savesAfter: stats.counts.saves, saveMs: stats.counts.saveMs, slim: stats.slim, digest: [mine.digest, fromDevice.digest], back });
      await second.run("bench.close()");
      await second.run(`bench.drop("tabs")`);
    }

    if (phases.has("hour")) {
      // An hour with the line dropped and dialled again every few minutes,
      // while 300 threads run and one streams on screen; commands made all
      // along, some of them lost in a dropped line.
      const minutes = Number(process.env.HOUR_MINUTES ?? 60);
      const every = Number(process.env.CUT_MINUTES ?? 3);
      const seconds = minutes * 60;
      await run(`bench.reopen(${url}, ${token}, "hour")`);
      const streaming = world.first_threads[3] as string;
      await run(`bench.watchOn(${JSON.stringify(streaming)})`);
      await hub.ask("running", { threads: 300, per_minute: 12, seconds: seconds + 30 });
      await hub.ask("stream", { thread: streaming, count: Math.floor((seconds * 1000) / 100), every_ms: 100, block: 50_000 });
      const memory: unknown[] = [];
      const t0 = Date.now();
      let made = 0;
      let cuts = 0;
      let nextCut = every * 60_000;
      let nextSample = 0;
      let nextCommand = 0;
      while (Date.now() - t0 < seconds * 1000) {
        const at = Date.now() - t0;
        if (at >= nextCommand) {
          await run(`bench.sendItem(${project}, "hour-${++made}")`);
          nextCommand += 20_000;
        }
        if (at >= nextSample) {
          memory.push({ minute: Math.round(at / 60_000), heap: await heap(), stats: await run("bench.stats().then(s => ({rows: s.rows, runs: s.runs, runBytes: s.runBytes, waiting: s.waiting, resets: s.resets}))") });
          nextSample += 5 * 60_000;
        }
        if (at >= nextCut) {
          const way = cuts % 3;
          if (way === 0) await hub.ask("cut");
          else if (way === 1) {
            // A command sent on a line whose answers are lost: applied, then
            // sent again on the next line and answered with its first answer.
            await hub.ask("hold");
            await run(`bench.sendItem(${project}, "hour-${++made}")`);
            await sleep(500);
            await hub.ask("cut");
          } else {
            // Away for 20 s, with commands made meanwhile.
            await hub.ask("offline", { on: true });
            await run(`bench.sendItem(${project}, "hour-${++made}")`);
            await sleep(5_000);
            await run(`bench.sendItem(${project}, "hour-${++made}")`);
            await sleep(15_000);
            await hub.ask("offline", { on: false });
          }
          cuts++;
          nextCut += every * 60_000;
        }
        await sleep(1_000);
      }
      // The end: everything answered, the copy equal to the record.
      const end = Date.now() + 60_000;
      let answers = await run("bench.answers()");
      while (answers.answered < answers.sent && Date.now() < end) {
        await sleep(500);
        answers = await run("bench.answers()");
      }
      await sleep(3_000);
      let mine = await run("bench.digest()");
      let copy = await hub.ask("copy");
      while ((mine.rev !== copy.rev || mine.catching) && Date.now() < end) {
        await sleep(500);
        mine = await run("bench.digest()");
        copy = await hub.ask("copy");
      }
      const rows: Array<[string, string, Row]> = [];
      for (const c of ["core", "open", "threads"]) for (const { kind, row } of copy.rows[c]) rows.push([kind, keyOf(kind, row), row]);
      // A thread row the device holds cut to what a list draws is compared cut.
      const slim = new Set<string>(mine.slim);
      const theirs = digest(rows.map(([kind, key, row]) => [kind, key, kind === "thread" && slim.has(key) ? cut(row) : row]));
      const titles = new Map<string, number>();
      for (const [kind, , row] of rows) if (kind === "item" && String(row.title).startsWith("hour-")) titles.set(String(row.title), (titles.get(String(row.title)) ?? 0) + 1);
      const twice = [...titles].filter(([, n]) => n > 1).map(([t]) => t);
      memory.push({ minute: Math.round((Date.now() - t0) / 60_000), heap: await heap(), stats: await run("bench.stats().then(s => ({rows: s.rows, runs: s.runs, runBytes: s.runBytes, waiting: s.waiting, resets: s.resets}))") });
      const stats = await run("bench.stats()");
      const hourly = {
        minutes,
        cuts,
        dialled: (await hub.ask("stats")).dialled,
        commands: answers,
        itemsInRecord: titles.size,
        appliedTwice: twice,
        copy: mine,
        record: { rev: copy.rev, ...theirs },
        watched: await run("bench.watched()"),
        frames: stats.counts.frames,
        wire: stats.counts.wire,
        broken: stats.counts.broken,
        resets: stats.resets,
        memory,
      };
      say("hour", hourly);
      check(mine.digest === theirs.digest && mine.rev === copy.rev, "after the hour the copy equals the record");
      check(answers.answered === answers.sent && answers.refused.length === 0, "every command answered, none refused");
      check(titles.size === made && twice.length === 0, `every command applied once (${titles.size} of ${made}, twice: ${twice.length})`);
      const watched = hourly.watched as { disorder: number; problems: string[] } | null;
      check(!!watched && watched.disorder === 0 && watched.problems.length === 0, "the streamed thread on screen has every piece once and in order");
      await run("bench.close()");
    }
  } finally {
    if (port) {
      try {
        shape(port, null);
      } catch {
        /* not shaped */
      }
    }
    await browser.stop();
    files.close();
    await hub.stop();
  }
  console.log("RESULTS " + JSON.stringify(results));
  if (process.env.RESULTS) await writeFile(process.env.RESULTS, JSON.stringify(results, null, 2));
  if (failures.length) {
    console.log(`FAILURES ${JSON.stringify(failures)}`);
    process.exit(1);
  }
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
