// A scale and latency simulation against the real hub (`pill-hub run`, a
// release build) on a record of its own: hundreds of projects, thousands of
// threads, writes of every kind going on at once, stand-in nodes streaming
// the turns the hub starts, and real clients (this package's own engine,
// the code a browser runs in its worker) dialling the hub's feed.
//
//   npm run scale                       builds, then runs with the defaults
//   SIM_PROJECTS=200 SIM_THREADS=2400 SIM_SECONDS=60 node dist/bench/scale.js
//
// It measures:
//
// - write to client: from a command leaving the writer to each client's copy
//   being at (or past) the revision the hub committed it at, for every write
//   and every connected client, while the writes go on (a command that
//   changed nothing is left out: any copy has it at once);
// - live pieces: from a node stamping a piece to a client that has its thread
//   on screen having it;
// - a new device's first catch-up of the whole workspace, alone and with
//   every other client dialling at once;
// - a device away while the writes go on, from dialling again to caught up;
// - writes a second, the hub's answer time, errors, the hub's memory.
//
// Every number is printed as a table and written as JSON (`SIM_OUT`, else
// `scale-result.json` in the working directory). It exits 1 if anything was
// lost or refused: a command, a batch out of order, a client that never got
// to a revision, a copy whose projects, threads, outcomes, items,
// playbooks, channels or notices differ from the hub's by key or revision,
// a piece a node sent that the hub never acknowledged, or a message the hub
// took that never became a turn. A hub, node or client process that stops,
// or a run past its deadline, ends it at once.
//
// The settings, each an environment variable:
//
//   SIM_PROJECTS 200      SIM_THREADS 2400     SIM_OUTCOMES 3 (each project)
//   SIM_ITEMS 5 (each)    SIM_CHANNELS 50      SIM_CLIENTS 24
//   SIM_CLIENT_PROCS 4    SIM_NODES 8          SIM_SECONDS 60 (writes at a set rate)
//   SIM_RATE 600 (writes a second, besides turns)   SIM_SATURATE_S 15 (as fast as answered)
//   SIM_INFLIGHT 64       SIM_SOCKETS 16       SIM_HOT 300 (threads that take turns)
//   SIM_TURN_EVERY_S 6    SIM_TURN_PIECES 40   SIM_PIECE_MS 25
//   SIM_AWAY 4 (clients)  SIM_AWAY_S 10        SIM_OPEN 6 (threads on screen a client)
//   SIM_HUB (the hub's program)  SIM_NODE (the stand-in node's)  SIM_HUB_ENV (JSON, more of the hub's)
//   SIM_KEEP (keep the hub's folder)   SIM_SHOW_HUB_LOG (print the hub's log at the end)
//   SIM_HUB_PID_FILE (where to write the hub's process id)   SIM_DEADLINE_S (the whole run, at most)
//
// `bench/profile.sh` runs it with perf sampling the hub (or one of its
// threads) on Linux, for finding where the hub's time goes.

import { execFileSync, fork, spawn } from "node:child_process";
import type { ChildProcess } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import type { Socket } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { monitorEventLoopDelay, performance } from "node:perf_hooks";
import { createHash } from "node:crypto";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

import { Pill } from "../src/client.js";
import type { Port } from "../src/client.js";
import { Engine } from "../src/engine.js";
import { keyOf } from "../src/frames.js";
import type { Row } from "../src/frames.js";
import { ulid } from "../src/ids.js";
import type { ToWorker } from "../src/protocol.js";

const here = dirname(fileURLToPath(import.meta.url));
const PILL = resolve(here, "../../../.."); // pill/
const SELF = fileURLToPath(import.meta.url);

const wall = () => performance.timeOrigin + performance.now();
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

function num(name: string, fallback: number): number {
  const v = process.env[name];
  if (v === undefined || v.trim() === "") return fallback;
  const n = Number(v);
  if (!Number.isFinite(n)) throw new Error(`${name} is not a number: ${v}`);
  return n;
}

function quantile(sorted: number[], q: number): number {
  if (sorted.length === 0) return NaN;
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil(sorted.length * q) - 1))]!;
}

interface Dist {
  n: number;
  p50: number;
  p95: number;
  p99: number;
  max: number;
  mean: number;
}

function dist(xs: number[]): Dist {
  const s = Float64Array.from(xs).sort();
  const arr = Array.from(s);
  const mean = arr.length ? arr.reduce((a, b) => a + b, 0) / arr.length : NaN;
  const r = (x: number) => Math.round(x * 100) / 100;
  return { n: arr.length, p50: r(quantile(arr, 0.5)), p95: r(quantile(arr, 0.95)), p99: r(quantile(arr, 0.99)), max: r(arr.at(-1) ?? NaN), mean: r(mean) };
}

/** The kinds whose rows are checked row by row against the hub's, at the end. */
const CHECKED = ["project", "thread", "outcome", "item", "playbook", "channel", "notice"] as const;

/** Each row by its key, at its revision: what two copies must agree on. */
function digestOf(keyed: Array<[string, number]>): { count: number; digest: string } {
  const lines = keyed.map(([key, rev]) => `${key}\t${rev}\n`).sort();
  const hash = createHash("sha256");
  for (const line of lines) hash.update(line);
  return { count: lines.length, digest: hash.digest("hex") };
}

/** The keys and revisions of a kind's rows in a client's copy. */
function keyedIn(engine: Engine, kind: string): Array<[string, number]> {
  return [...(engine.copy.rows.get(kind) ?? new Map<string, Row>()).entries()].map(([key, row]) => [key, Number(row.rev ?? 0)]);
}

// ===================================================================== clients
//
// A process of its own holds several clients, so the measuring is not one
// event loop shared with the writers. It is told what to do over IPC.

interface ClientPlan {
  index: number;
  token: string;
  project: string;
  open: string[];
}

interface ClientReport {
  index: number;
  /** The revision the copy was at after each batch or catch-up, and when (wall ms). */
  revs: number[];
  times: number[];
  /** Live pieces: stamp to applied, ms. */
  pieceMs: number[];
  /** The first catch-up: dial to `first`, and to caught up (ms); frames and bytes. */
  cold: { startedAt: number; firstMs: number; caughtUpMs: number; frames: number; wire: number; json: number } | null;
  /** Each time away: dial again to caught up. */
  returns: Array<{ index: number; awayAt: number; backAt: number; caughtUpMs: number; revBefore: number; revAfter: number; frames: number; wire: number }>;
  behind: number;
  broken: number;
  signedOut: string | null;
  frames: number;
  wire: number;
  rows: Record<string, number>;
  slim: number;
  rev: number;
  loopP99: number;
}

class SimClient {
  engine: Engine;
  pill: Pill;
  away = false;
  report: ClientReport;
  private coldStart = 0;
  private coldFirst = 0;
  private backAt = 0;
  private awayAt = 0;
  private revBefore = 0;
  private frames0 = 0;
  private wire0 = 0;

  constructor(readonly plan: ClientPlan, url: string) {
    const self = this;
    // A device whose line is away cannot dial: its socket throws, as a
    // dial with no network does, and the line waits and tries again.
    class Gated extends WebSocket {
      constructor(address: string | URL, protocols?: string | string[]) {
        if (self.away) throw new Error("the device is away");
        super(address, protocols);
      }
    }
    const channel = new MessageChannel();
    this.engine = new Engine({
      url,
      token: plan.token,
      post: (m) => channel.port1.postMessage(m),
      socket: Gated as unknown as typeof WebSocket,
      locks: null,
      waitFirst: 100,
      waitMost: 1_000,
      project: plan.project,
    });
    channel.port1.onmessage = (event: MessageEvent) => this.engine.handle(event.data as ToWorker);
    this.pill = new Pill(channel.port2 as unknown as Port);
    this.report = {
      index: plan.index,
      revs: [],
      times: [],
      pieceMs: [],
      cold: null,
      returns: [],
      behind: 0,
      broken: 0,
      signedOut: null,
      frames: 0,
      wire: 0,
      rows: {},
      slim: 0,
      rev: 0,
      loopP99: 0,
    };
    const engine = this.engine as unknown as { frame(frame: any, size: any): void };
    const applied = engine.frame.bind(this.engine);
    engine.frame = (frame: any, size: any) => {
      applied(frame, size);
      this.seen(frame);
    };
  }

  private seen(frame: any) {
    const at = wall();
    switch (frame.t) {
      case "rows":
        if (frame.to !== undefined) this.mark(frame.to, at);
        break;
      case "behind":
        this.report.behind++;
        break;
      case "caught_up":
        if (frame.part === "first" && this.coldFirst === 0) this.coldFirst = at;
        if (frame.part) break;
        this.mark(frame.rev, at);
        if (!this.report.cold && this.coldStart) {
          const c = this.engine.counts;
          this.report.cold = {
            startedAt: this.coldStart,
            firstMs: (this.coldFirst || at) - this.coldStart,
            caughtUpMs: at - this.coldStart,
            frames: c.frames,
            wire: c.wire,
            json: c.json,
          };
        }
        if (this.backAt) {
          const c = this.engine.counts;
          this.report.returns.push({
            index: this.plan.index,
            awayAt: this.awayAt,
            backAt: this.backAt,
            caughtUpMs: at - this.backAt,
            revBefore: this.revBefore,
            revAfter: frame.rev,
            frames: c.frames - this.frames0,
            wire: c.wire - this.wire0,
          });
          this.backAt = 0;
        }
        break;
      case "piece": {
        const text = frame.p?.entry?.kind === "text" ? String(frame.p.entry.text) : "";
        const m = /t=(\d+) /.exec(text);
        if (m) this.report.pieceMs.push(at - Number(m[1]) / 1000);
        break;
      }
    }
  }

  private mark(rev: number, at: number) {
    const revs = this.report.revs;
    if (revs.length && revs[revs.length - 1]! >= rev) return;
    revs.push(rev);
    this.report.times.push(at);
  }

  async start() {
    this.coldStart = wall();
    await this.engine.start();
  }

  caughtUp(): boolean {
    return this.report.cold !== null;
  }

  openThreads() {
    this.pill.view(this.plan.project);
    for (const thread of this.plan.open) this.pill.watchThread(thread, () => {}, 50);
  }

  goAway() {
    this.away = true;
    this.awayAt = wall();
    this.revBefore = this.engine.copy.rev;
    this.engine.line.restart("the device went away");
  }

  comeBack() {
    this.away = false;
    this.frames0 = this.engine.counts.frames;
    this.wire0 = this.engine.counts.wire;
    this.backAt = wall();
    this.engine.line.nudge();
  }

  final(): ClientReport {
    const c = this.engine.counts;
    this.report.frames = c.frames;
    this.report.wire = c.wire;
    this.report.broken = c.broken;
    this.report.signedOut = this.engine.signedOut;
    this.report.rev = this.engine.copy.rev;
    this.report.slim = this.engine.copy.slim.size;
    for (const [kind, rows] of this.engine.copy.rows) this.report.rows[kind] = rows.size;
    return this.report;
  }

  stop() {
    this.engine.stop();
  }
}

async function clientProcess() {
  const loop = monitorEventLoopDelay({ resolution: 10 });
  loop.enable();
  const clients = new Map<number, SimClient>();
  const reply = (id: number, value: unknown) => process.send!({ id, value });
  process.on("message", async (message: any) => {
    const { id, op } = message;
    try {
      switch (op) {
        case "start": {
          // Each dials at once; the answer comes when every one has caught up.
          const made: SimClient[] = [];
          for (const plan of message.plans as ClientPlan[]) {
            const client = new SimClient(plan, message.url);
            clients.set(plan.index, client);
            made.push(client);
          }
          await Promise.all(made.map((c) => c.start()));
          const end = Date.now() + 300_000;
          while (!made.every((c) => c.caughtUp())) {
            if (Date.now() > end) throw new Error("clients did not catch up within 300 s");
            await sleep(5);
          }
          reply(id, made.map((c) => c.report.cold));
          break;
        }
        case "open":
          for (const c of clients.values()) c.openThreads();
          reply(id, true);
          break;
        case "away":
          for (const i of message.clients as number[]) clients.get(i)?.goAway();
          reply(id, true);
          break;
        case "back": {
          const back = (message.clients as number[]).map((i) => clients.get(i)!).filter(Boolean);
          const counted = back.map((c) => c.report.returns.length);
          for (const c of back) c.comeBack();
          const end = Date.now() + 120_000;
          while (!back.every((c, i) => c.report.returns.length > counted[i]!)) {
            if (Date.now() > end) throw new Error("returning clients did not catch up within 120 s");
            await sleep(2);
          }
          reply(id, back.map((c) => c.report.returns.at(-1)));
          break;
        }
        case "at": {
          // Every client at or past a revision.
          const end = Date.now() + (message.within ?? 60_000);
          while (![...clients.values()].every((c) => c.engine.copy.rev >= message.rev)) {
            if (Date.now() > end) break;
            await sleep(10);
          }
          reply(id, [...clients.values()].map((c) => c.engine.copy.rev));
          break;
        }
        case "digest": {
          // Each client's rows of the checked kinds, once its copy is at `rev`.
          const end = Date.now() + (message.within ?? 30_000);
          while (![...clients.values()].every((c) => c.engine.copy.rev >= message.rev) && Date.now() < end) await sleep(10);
          reply(
            id,
            [...clients.values()].map((c) => ({
              index: c.plan.index,
              rev: c.engine.copy.rev,
              kinds: Object.fromEntries(CHECKED.map((kind) => [kind, digestOf(keyedIn(c.engine, kind))])),
            })),
          );
          break;
        }
        case "rows": {
          const c = clients.get(message.index);
          reply(id, c ? keyedIn(c.engine, message.kind) : []);
          break;
        }
        case "report": {
          const loopP99 = loop.percentile(99) / 1e6;
          const out = [...clients.values()].map((c) => ({ ...c.final(), loopP99 }));
          reply(id, out);
          break;
        }
        case "stop":
          for (const c of clients.values()) c.stop();
          reply(id, true);
          setTimeout(() => process.exit(0), 50);
          break;
      }
    } catch (e) {
      process.send!({ id, error: (e as Error).stack ?? String(e) });
    }
  });
  // Its driver gone, nothing is left to measure for.
  process.on("disconnect", () => process.exit(0));
  process.send!({ ready: true });
}

class ClientProc {
  private n = 0;
  private waiting = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();
  /** Why the process is gone: every ask waiting, and every ask after, fails with it. */
  gone: string | null = null;
  private constructor(readonly child: ChildProcess) {}

  static start(): Promise<ClientProc> {
    const child = fork(SELF, ["--clients"], { stdio: ["ignore", "inherit", "inherit", "ipc"] });
    const proc = new ClientProc(child);
    return new Promise((ok, fail) => {
      const end = (why: string) => {
        proc.gone ??= why;
        for (const w of proc.waiting.values()) w.reject(new Error(`a client process: ${proc.gone}`));
        proc.waiting.clear();
        fail(new Error(`a client process: ${proc.gone}`));
      };
      child.on("error", (e) => end(`failed: ${e.message}`));
      child.on("exit", (code, signal) => end(`stopped (${signal ?? code})`));
      child.on("disconnect", () => end("its channel closed"));
      child.on("message", (m: any) => {
        if (m?.ready) return ok(proc);
        const w = proc.waiting.get(m?.id);
        if (!w) return;
        proc.waiting.delete(m.id);
        if (m.error) w.reject(new Error(m.error));
        else w.resolve(m.value);
      });
    });
  }

  ask<T = any>(op: string, args: Record<string, unknown> = {}): Promise<T> {
    if (this.gone !== null || !this.child.connected) return Promise.reject(new Error(`a client process: ${this.gone ?? "not connected"}`));
    const id = ++this.n;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.child.send({ id, op, ...args }, (e) => {
        if (!e) return;
        this.waiting.delete(id);
        reject(new Error(`a client process: ${e.message}`));
      });
    });
  }

  /** Asks it to stop, and kills it if it has not within `ms`. */
  async stop(ms = 5_000): Promise<void> {
    if (this.child.exitCode !== null || this.child.signalCode !== null) return;
    const ended = new Promise<void>((r) => this.child.once("exit", () => r()));
    await Promise.race([this.ask("stop").catch(() => {}), sleep(ms)]);
    const killer = setTimeout(() => this.child.kill("SIGKILL"), ms);
    if (this.child.exitCode === null && this.child.signalCode === null) await Promise.race([ended, sleep(ms * 2)]);
    clearTimeout(killer);
  }
}

// ======================================================================= hub

function cleanEnv(extra: Record<string, string> = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [k, v] of Object.entries(process.env)) if (!k.startsWith("PILL_")) env[k] = v;
  return { ...env, ...extra };
}

class Hub {
  child!: ChildProcess;
  url = "";
  nodes = "";
  log = "";
  member = "";
  key = "";
  constructor(
    readonly program: string,
    readonly data: string,
  ) {}

  cli(args: string[]): any {
    return JSON.parse(execFileSync(this.program, [...args, "--data", this.data], { env: cleanEnv(), maxBuffer: 1 << 30 }).toString());
  }

  async start(extra: Record<string, string>) {
    const made = JSON.parse(execFileSync(this.program, ["init", "--workspace", "Scale", "--owner", "The owner", "--timezone=UTC", "--data", this.data], { env: cleanEnv() }).toString());
    if (!made.ok) throw new Error(`init: ${JSON.stringify(made)}`);
    this.member = made.owner;
    this.child = spawn(this.program, ["run"], {
      env: cleanEnv({ PILL_HUB_DATA: this.data, PILL_HUB_NODES: "127.0.0.1:0", PILL_HUB_GATEWAY: "off", PILL_HUB_HARNESSES: "off", PILL_HUB_LOCAL_NODE: "off", PILL_HUB_CLIENTS: "127.0.0.1:0", PILL_HUB_RELEASE_CHECK_MS: "0", PILL_HUB_DEMO_SEATS: "1" /* many devices paired from the command line: demos and tests alone */, ...extra }),
      stdio: ["ignore", "ignore", "pipe"],
    });
    this.child.stderr!.on("data", (d) => {
      this.log += String(d);
      if (this.log.length > 200_000) this.log = this.log.slice(-100_000);
    });
    const read = (name: string) => (existsSync(join(this.data, name)) ? readFileSync(join(this.data, name), "utf8").trim() : "");
    const end = Date.now() + 60_000;
    while (!(read("clients.addr") && read("nodes.addr") && existsSync(join(this.data, "hub.sock")))) {
      if (this.child.exitCode !== null) throw new Error(`the hub stopped: ${this.log.slice(-3000)}`);
      if (Date.now() > end) throw new Error(`the hub did not listen: ${this.log.slice(-3000)}`);
      await sleep(20);
    }
    this.url = `ws://${read("clients.addr")}/`;
    this.nodes = read("nodes.addr");
    this.key = read("local.key");
  }

  /** Resident memory, now and its peak (KiB), and processor seconds, where the system says. */
  usage(): { rss: number; hwm: number; cpu: number } {
    const pid = this.child.pid!;
    try {
      const status = readFileSync(`/proc/${pid}/status`, "utf8");
      const kb = (name: string) => Number(new RegExp(`${name}:\\s+(\\d+)`).exec(status)?.[1] ?? 0);
      const stat = readFileSync(`/proc/${pid}/stat`, "utf8").split(") ")[1]!.split(" ");
      const ticks = Number(stat[11]) + Number(stat[12]);
      return { rss: kb("VmRSS"), hwm: kb("VmHWM"), cpu: ticks / 100 };
    } catch {
      try {
        const out = execFileSync("ps", ["-o", "rss=,time=", "-p", String(pid)]).toString().trim().split(/\s+/);
        const [m, s] = (out[1] ?? "0:0").split(":").map(Number);
        return { rss: Number(out[0]), hwm: 0, cpu: (m ?? 0) * 60 + (s ?? 0) };
      } catch {
        return { rss: 0, hwm: 0, cpu: 0 };
      }
    }
  }

  /** Gone already: it exited, or a signal ended it (then `exitCode` stays null). */
  private gone(): boolean {
    return !this.child || this.child.exitCode !== null || this.child.signalCode !== null;
  }

  async stop() {
    if (this.gone()) return;
    const ended = new Promise<void>((r) => this.child.once("exit", () => r()));
    this.child.kill("SIGTERM");
    const t = setTimeout(() => this.child.kill("SIGKILL"), 10_000);
    // Bounded: an exit already past never fires again.
    await Promise.race([ended, sleep(15_000)]);
    clearTimeout(t);
  }
}

/** One connection to the hub's command socket: a line out, a line back, in order. */
class Conn {
  private buf = "";
  private queue: Array<(v: any) => void> = [];
  /** Why the connection is gone: every send waiting, and every send after, is answered with it. */
  private gone: string | null = null;
  readonly sock: Socket;
  constructor(path: string) {
    this.sock = createConnection(path);
    this.sock.setEncoding("utf8");
    this.sock.on("data", (chunk: string) => {
      this.buf += chunk;
      let nl: number;
      while ((nl = this.buf.indexOf("\n")) >= 0) {
        const line = this.buf.slice(0, nl);
        this.buf = this.buf.slice(nl + 1);
        const done = this.queue.shift();
        let answer: any;
        try {
          answer = JSON.parse(line);
        } catch {
          answer = { ok: false, error: `the hub's answer is not JSON: ${line.slice(0, 200)}` };
        }
        done?.(answer);
      }
    });
    this.sock.on("error", (e) => this.end(`socket: ${e.message}`));
    this.sock.on("end", () => this.end("the hub closed the command socket"));
    this.sock.on("close", () => this.end("the command socket closed"));
  }
  private end(why: string) {
    this.gone ??= why;
    for (const q of this.queue.splice(0)) q({ ok: false, error: this.gone, gone: true });
  }
  get load() {
    return this.queue.length;
  }
  ready(): Promise<void> {
    return new Promise((ok, fail) => {
      this.sock.once("connect", () => ok());
      this.sock.once("error", fail);
    });
  }
  send(request: unknown): Promise<any> {
    if (this.gone !== null) return Promise.resolve({ ok: false, error: this.gone, gone: true });
    return new Promise((r) => {
      this.queue.push(r);
      this.sock.write(JSON.stringify(request) + "\n");
    });
  }
}

interface Write {
  name: string;
  /** Sent and answered, wall ms. */
  t0: number;
  t1: number;
  rev: number;
  phase: string;
  /** Applied and changed nothing: no event, no revision of its own. Left out of latencies. */
  noop: boolean;
}

class Writer {
  private conns: Conn[] = [];
  private n = 0;
  readonly writes: Write[] = [];
  readonly errors: Array<{ name: string; args: unknown; error: string }> = [];
  inflight = 0;
  lastRev = 0;
  phase = "seed";

  constructor(
    private hub: Hub,
    private fatal: Fatal,
  ) {}

  async open(count: number) {
    for (let i = 0; i < count; i++) {
      const c = new Conn(join(this.hub.data, "hub.sock"));
      await c.ready();
      this.conns.push(c);
    }
  }

  async cmd(name: string, args: Record<string, unknown>): Promise<any> {
    const conn = this.conns.reduce((a, b) => (b.load < a.load ? b : a));
    const request = { do: "command", as: { kind: "member", member: this.hub.member, key: this.hub.key }, id: `sim-${++this.n}-${ulid()}`, name, args };
    this.inflight++;
    const t0 = wall();
    const answer = await conn.send(request);
    const t1 = wall();
    this.inflight--;
    if (answer.ok !== true) {
      const error = String(answer.error ?? JSON.stringify(answer));
      this.errors.push({ name, args, error });
      // No answer from the hub at all: the run is over.
      if (answer.gone) this.fatal.fail(`a command got no answer from the hub: ${error}`);
      return null;
    }
    const rev = Number(answer.result?.revision ?? 0);
    if (rev > this.lastRev) this.lastRev = rev;
    const noop = Array.isArray(answer.result?.events) && answer.result.events.length === 0;
    this.writes.push({ name, t0, t1, rev, phase: this.phase, noop });
    return answer.result;
  }

  close() {
    for (const c of this.conns) c.sock.destroy();
  }
}

/** Runs `jobs` with at most `width` going at once. */
async function pooled<T>(jobs: Array<() => Promise<T>>, width: number): Promise<T[]> {
  const out: T[] = new Array(jobs.length);
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.min(width, jobs.length) }, async () => {
      while (next < jobs.length) {
        const i = next++;
        out[i] = await jobs[i]!();
      }
    }),
  );
  return out;
}

class StandInNode {
  private n = 0;
  private waiting = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();
  /** Why the node is gone: every ask waiting, and every ask after, fails with it. */
  private gone: string | null = null;
  private constructor(
    readonly child: ChildProcess,
    readonly name: string,
  ) {}
  static start(program: string, hub: Hub, name: string, auto: string): Promise<StandInNode> {
    const paired = hub.cli(["pair", name]);
    if (!paired.ok) throw new Error(`pair: ${JSON.stringify(paired)}`);
    const child = spawn(program, ["--hub", hub.nodes, "--node", paired.node, "--key", paired.key, "--auto", auto], { stdio: ["pipe", "pipe", "pipe"] });
    child.stderr!.on("data", (d) => process.stderr.write(`[${name}] ${d}`));
    const node = new StandInNode(child, name);
    const lines = createInterface({ input: child.stdout! });
    return new Promise((ok, fail) => {
      const end = (why: string) => {
        node.gone ??= why;
        for (const w of node.waiting.values()) w.reject(new Error(`${name}: ${node.gone}`));
        node.waiting.clear();
        fail(new Error(`${name}: ${node.gone}`));
      };
      child.on("error", (e) => end(`could not run: ${e.message}`));
      child.on("exit", (code, signal) => end(`stopped (${signal ?? code})`));
      child.stdin!.on("error", (e) => end(`its input closed: ${e.message}`));
      lines.on("line", (line) => {
        let m: any;
        try {
          m = JSON.parse(line);
        } catch {
          process.stderr.write(`[${name}] not JSON: ${line.slice(0, 200)}\n`);
          return;
        }
        if (m.ready) return ok(node);
        const w = node.waiting.get(m.id);
        if (!w) return;
        node.waiting.delete(m.id);
        if (m.error !== undefined) w.reject(new Error(`${name} ${m.id}: ${m.error}`));
        else w.resolve(m.ok);
      });
    });
  }
  ask(op: string, args: Record<string, unknown> = {}): Promise<any> {
    if (this.gone !== null) return Promise.reject(new Error(`${this.name}: ${this.gone}`));
    const id = ++this.n;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.child.stdin!.write(JSON.stringify({ id, op, ...args }) + "\n");
    });
  }
  stop() {
    if (this.child.exitCode === null && this.child.signalCode === null) this.child.kill("SIGTERM");
  }
}

// ====================================================================== main

/**
 * The first thing that makes the run pointless: the hub, a node or a client
 * process gone, the command socket closed, or the run over its deadline.
 * `promise` rejects with it; loops check `why` so a dead hub's instant
 * answers never spin.
 */
class Fatal {
  why: string | null = null;
  private rejectWith!: (e: Error) => void;
  readonly promise = new Promise<never>((_, reject) => (this.rejectWith = reject));
  constructor() {
    this.promise.catch(() => {});
  }
  fail(why: string) {
    if (this.why !== null) return;
    this.why = why;
    this.rejectWith(new Error(why));
  }
}

/** The words every message that asks a thread for a turn starts with. */
const TURN_PREFIX = "sim-turn ";

function pick<T>(xs: T[]): T {
  return xs[Math.floor(Math.random() * xs.length)]!;
}

function weighted<T>(table: Array<[number, T]>): T {
  const total = table.reduce((a, [w]) => a + w, 0);
  let r = Math.random() * total;
  for (const [w, v] of table) if ((r -= w) < 0) return v;
  return table[table.length - 1]![1];
}

/** The first time a client's copy was at or past `rev`, wall ms; NaN if never. */
function reached(revs: number[], times: number[], rev: number): number {
  let lo = 0;
  let hi = revs.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (revs[mid]! < rev) lo = mid + 1;
    else hi = mid;
  }
  return lo < revs.length ? times[lo]! : NaN;
}

async function main() {
  const cfg = {
    projects: num("SIM_PROJECTS", 200),
    threads: num("SIM_THREADS", 2400),
    outcomes: num("SIM_OUTCOMES", 3),
    items: num("SIM_ITEMS", 5),
    channels: num("SIM_CHANNELS", 50),
    clients: num("SIM_CLIENTS", 24),
    clientProcs: num("SIM_CLIENT_PROCS", 4),
    nodes: num("SIM_NODES", 8),
    seconds: num("SIM_SECONDS", 60),
    rate: num("SIM_RATE", 600),
    saturateS: num("SIM_SATURATE_S", 15),
    inflight: num("SIM_INFLIGHT", 64),
    sockets: num("SIM_SOCKETS", 16),
    hot: num("SIM_HOT", 300),
    turnEveryS: num("SIM_TURN_EVERY_S", 6),
    turnPieces: num("SIM_TURN_PIECES", 40),
    pieceMs: num("SIM_PIECE_MS", 25),
    away: num("SIM_AWAY", 4),
    awayS: num("SIM_AWAY_S", 10),
    open: num("SIM_OPEN", 6),
  };
  const program = process.env.SIM_HUB ?? resolve(PILL, "target/release/pill-hub");
  const nodeProgram = process.env.SIM_NODE ?? resolve(PILL, "target/release/examples/stand_in_node");
  const hubEnv: Record<string, string> = process.env.SIM_HUB_ENV ? JSON.parse(process.env.SIM_HUB_ENV) : {};
  const out = process.env.SIM_OUT ?? resolve("scale-result.json");
  const say = (line: string) => console.log(`[${(performance.now() / 1000).toFixed(1)}s] ${line}`);
  say(`config ${JSON.stringify(cfg)}`);

  const dir = mkdtempSync(join(tmpdir(), "pill-scale-"));
  const hub = new Hub(program, join(dir, "hub"));
  const nodes: StandInNode[] = [];
  const procs: ClientProc[] = [];
  const fatal = new Fatal();
  // Set once the run is over: what stops after this is meant to.
  let stopping = false;
  const deadlineS = num("SIM_DEADLINE_S", cfg.seconds + cfg.saturateS + 900);
  const deadline = setTimeout(() => fatal.fail(`the run went past its deadline of ${deadlineS} s`), deadlineS * 1000);
  process.on("unhandledRejection", (e) => fatal.fail(`unhandled: ${(e as Error)?.stack ?? String(e)}`));
  const writer = new Writer(hub, fatal);
  const rss: Array<{ t: number; rss: number }> = [];
  let rssTimer: ReturnType<typeof setInterval> | null = null;
  const loop = monitorEventLoopDelay({ resolution: 10 });
  loop.enable();
  const failed: string[] = [];
  // Failed until shown otherwise: a run that ends early, with nothing left
  // to keep it going, does not end as a success.
  process.exitCode = 1;
  const body = async () => {
    await hub.start(hubEnv);
    hub.child.on("exit", (code, signal) => {
      if (!stopping) fatal.fail(`the hub stopped (${signal ?? code})`);
    });
    if (process.env.SIM_HUB_PID_FILE) writeFileSync(process.env.SIM_HUB_PID_FILE, String(hub.child.pid));
    say(`hub up: feed ${hub.url}, nodes ${hub.nodes}`);
    rssTimer = setInterval(() => rss.push({ t: wall(), rss: hub.usage().rss }), 1_000);
    await writer.open(cfg.sockets);
    await writer.cmd("harness.add", { name: "sim", version: "1" });

    // ---------------------------------------------------------------- nodes
    for (let i = 0; i < cfg.nodes; i++) {
      const node = await StandInNode.start(nodeProgram, hub, `sim-node-${i}`, `${cfg.turnPieces}:${cfg.pieceMs}`);
      node.child.on("exit", (code, signal) => {
        if (!stopping) fatal.fail(`${node.name} stopped (${signal ?? code})`);
      });
      nodes.push(node);
    }
    say(`${nodes.length} nodes dialled in, each streaming ${cfg.turnPieces} pieces ${cfg.pieceMs} ms apart a turn`);

    // ----------------------------------------------------------------- seed
    const seedStart = wall();
    const projects = Array.from({ length: cfg.projects }, () => `prj_${ulid()}`);
    await pooled(projects.map((id, i) => () => writer.cmd("project.create", { id, name: `Project ${i}` })), cfg.inflight);
    const outcomes: Array<{ id: string; project: string }> = [];
    const playbooks: string[] = [];
    const threads: Array<{ id: string; project: string }> = [];
    const seedJobs: Array<() => Promise<unknown>> = [];
    for (const project of projects) {
      for (let o = 0; o < cfg.outcomes; o++) {
        const id = `out_${ulid()}`;
        outcomes.push({ id, project });
        seedJobs.push(() => writer.cmd("outcome.create", { id, project, title: `Outcome ${o}` }));
      }
      const pb = `pbk_${ulid()}`;
      playbooks.push(pb);
      seedJobs.push(() =>
        writer.cmd("playbook.create", { id: pb, scope: { kind: "project", project }, name: "Ship", steps: [{ title: "Draft", closes_on: { kind: "manual" } }, { title: "Review", closes_on: { kind: "manual" } }] }),
      );
    }
    for (let t = 0; t < cfg.threads; t++) {
      const id = `thr_${ulid()}`;
      const project = projects[t % projects.length]!;
      threads.push({ id, project });
      seedJobs.push(() => writer.cmd("thread.create", { id, project, title: `Thread ${t}`, harness: "sim" }));
    }
    const channels = Array.from({ length: cfg.channels }, (_, i) => `sim-channel-${i}`);
    for (const name of channels) seedJobs.push(() => writer.cmd("channel.add", { name, kind: "sim" }));
    await pooled(seedJobs, cfg.inflight);
    const itemJobs: Array<() => Promise<unknown>> = [];
    for (const { id: outcome, project } of outcomes) {
      for (let i = 0; i < Math.ceil(cfg.items / cfg.outcomes); i++) itemJobs.push(() => writer.cmd("item.file", { project, outcome, title: `Item ${i}` }));
    }
    await pooled(itemJobs, cfg.inflight);
    const seedMs = wall() - seedStart;
    const seedOps = writer.writes.length;
    say(`seeded ${projects.length} projects, ${threads.length} threads, ${outcomes.length} outcomes, ${playbooks.length} playbooks, ${itemJobs.length} items, ${channels.length} channels: ${seedOps} commands in ${(seedMs / 1000).toFixed(1)} s (${Math.round(seedOps / (seedMs / 1000))}/s)`);
    if (writer.errors.length) throw new Error(`seeding refused: ${JSON.stringify(writer.errors.slice(0, 5))}`);

    // The threads that take turns: spread over all but the quiet projects
    // (the last tenth), which are paused and resumed instead.
    const quietFrom = Math.floor(projects.length * 0.9);
    const quiet = projects.slice(quietFrom);
    const loud = new Set(projects.slice(0, quietFrom));
    const hot = threads.filter((t) => loud.has(t.project)).slice(0, cfg.hot);

    // -------------------------------------------------------------- clients
    const tokens = Array.from({ length: cfg.clients }, (_, i) => hub.cli(["device", `sim-device-${i}`]).token as string);
    const plans: ClientPlan[] = tokens.map((token, index) => {
      const project = pick(projects.slice(0, quietFrom));
      const own = hot.filter((t) => t.project === project).map((t) => t.id);
      const open = [...own, ...Array.from({ length: cfg.open }, () => pick(hot).id)].slice(0, cfg.open);
      return { index, token, project, open };
    });
    for (let i = 0; i < cfg.clientProcs; i++) {
      const proc = await ClientProc.start();
      proc.child.on("exit", (code, signal) => {
        if (!stopping) fatal.fail(`client process ${i} stopped (${signal ?? code})`);
      });
      procs.push(proc);
    }
    const procOf = (index: number) => procs[index % procs.length]!;
    // One device alone first: the whole workspace to a device with nothing.
    say("a new device catches up alone…");
    const [solo] = await procOf(0).ask("start", { url: hub.url, plans: [plans[0]] });
    say(`  first screen in ${solo.firstMs.toFixed(0)} ms, caught up in ${solo.caughtUpMs.toFixed(0)} ms (${solo.frames} frames, ${(solo.wire / 1024).toFixed(0)} KiB on the line, ${(solo.json / 1048576).toFixed(1)} MiB of JSON)`);
    say(`the other ${plans.length - 1} devices dial at once…`);
    const herdStart = wall();
    const herd = (
      await Promise.all(procs.map((p, pi) => p.ask("start", { url: hub.url, plans: plans.slice(1).filter((pl) => pl.index % procs.length === pi) })))
    ).flat();
    const herdMs = wall() - herdStart;
    const herdDist = dist(herd.map((c: any) => c.caughtUpMs));
    say(`  all caught up in ${herdMs.toFixed(0)} ms; each p50 ${herdDist.p50} ms p95 ${herdDist.p95} ms max ${herdDist.max} ms`);
    await Promise.all(procs.map((p) => p.ask("open")));

    // ----------------------------------------------------------------- load
    let stopTurns = false;
    let turnsSent = 0;
    // The messages the hub took: each must become a turn a node is given.
    const sentTexts: string[] = [];
    const turnLoop = (async () => {
      // Each hot thread is sent a message every `turnEveryS`, spread evenly.
      const gap = (cfg.turnEveryS * 1000) / Math.max(1, hot.length);
      let i = 0;
      let next = performance.now();
      while (!stopTurns && !fatal.why) {
        const t = hot[i++ % hot.length]!;
        const text = `${TURN_PREFIX}${i}`;
        void writer.cmd("thread.send", { thread: t.id, text }).then((r) => {
          if (!r) return;
          turnsSent++;
          sentTexts.push(text);
        });
        next += gap;
        const wait = next - performance.now();
        if (wait > 1) await sleep(wait);
      }
    })();

    let seq = 0;
    const pausedNow = new Set<string>();
    const ops: Array<[number, () => Promise<unknown>]> = [
      [20, () => writer.cmd("thread.rename", { thread: pick(threads).id, title: `Renamed ${++seq}` })],
      [10, () => writer.cmd("thread.seen", { thread: pick(threads).id, rev: writer.lastRev })],
      [
        8,
        () => {
          const id = `thr_${ulid()}`;
          const project = pick(projects);
          // Picked by later writes once it exists, not before.
          return writer.cmd("thread.create", { id, project, title: `New thread ${++seq}`, harness: "sim" }).then((r) => r && threads.push({ id, project }));
        },
      ],
      [
        4,
        () => {
          const id = `out_${ulid()}`;
          const project = pick(projects);
          return writer.cmd("outcome.create", { id, project, title: `Deliverable ${++seq}` }).then((r) => r && outcomes.push({ id, project }));
        },
      ],
      [6, () => writer.cmd("outcome.rename", { outcome: pick(outcomes).id, title: `Deliverable renamed ${++seq}` })],
      [8, () => writer.cmd("outcome.state", { outcome: pick(outcomes).id, text: `Where it stands: step ${++seq}` })],
      [
        10,
        () => {
          const o = pick(outcomes);
          return writer.cmd("item.file", { project: o.project, outcome: o.id, title: `Owed ${++seq}` });
        },
      ],
      [4, () => writer.cmd("project.rename", { project: pick(projects), name: `Project renamed ${++seq}` })],
      [
        2,
        async () => {
          const project = pick(quiet);
          if (pausedNow.has(project)) return;
          pausedNow.add(project);
          await writer.cmd("project.pause", { project, reason: `Held for review ${++seq}` });
          await writer.cmd("project.resume", { project });
          pausedNow.delete(project);
        },
      ],
      [
        3,
        () => {
          const id = `pbk_${ulid()}`;
          return writer
            .cmd("playbook.create", { id, scope: { kind: "project", project: pick(projects) }, name: `Playbook ${++seq}`, steps: [{ title: "Do", closes_on: { kind: "manual" } }] })
            .then((r) => r && playbooks.push(id));
        },
      ],
      [3, () => writer.cmd("playbook.update", { playbook: pick(playbooks), guidance: `Revised ${++seq}` })],
      [10, () => writer.cmd("notice.post", { project: pick(projects), text: `Something happened ${++seq}` })],
      [4, () => writer.cmd("channel.update", { channel: pick(channels), settings: { sim_seq: ++seq } })],
    ];

    // At a set rate, with no more than `inflight` waiting: what could not be
    // sent in time is counted, not queued.
    writer.phase = "sustained";
    const sustainedStart = wall();
    const revAtStart = writer.lastRev;
    const cpuAtStart = hub.usage().cpu;
    let skipped = 0;
    const awayClients = Array.from({ length: Math.min(cfg.away, cfg.clients - 1) }, (_, i) => 1 + i * Math.max(1, Math.floor((cfg.clients - 1) / Math.max(1, cfg.away))));
    let returns: any[] = [];
    const awayPlan = (async () => {
      if (!awayClients.length || cfg.seconds < cfg.awayS + 10) return;
      await sleep(Math.max(5_000, (cfg.seconds * 1000 - cfg.awayS * 1000) / 2));
      say(`${awayClients.length} devices go away for ${cfg.awayS} s while the writes go on`);
      await Promise.all(procs.map((p, pi) => p.ask("away", { clients: awayClients.filter((c) => c % procs.length === pi) })));
      await sleep(cfg.awayS * 1000);
      returns = (await Promise.all(procs.map((p, pi) => p.ask("back", { clients: awayClients.filter((c) => c % procs.length === pi) })))).flat();
      const d = dist(returns.map((r: any) => r.caughtUpMs));
      say(`  back: caught up in p50 ${d.p50} ms max ${d.max} ms, ${Math.round(returns.reduce((a: number, r: any) => a + (r.revAfter - r.revBefore), 0) / returns.length)} revisions behind on average`);
    })();
    {
      const end = performance.now() + cfg.seconds * 1000;
      let owed = 0;
      let last = performance.now();
      let reported = performance.now();
      while (performance.now() < end && !fatal.why) {
        await sleep(5);
        const now = performance.now();
        owed += ((now - last) / 1000) * cfg.rate;
        last = now;
        while (owed >= 1) {
          owed--;
          if (writer.inflight >= cfg.inflight) {
            skipped++;
            continue;
          }
          void weighted(ops)();
        }
        if (now - reported > 10_000) {
          reported = now;
          const w = writer.writes.filter((x) => x.phase === "sustained");
          say(`  ${w.length} writes, ${turnsSent} turns sent, hub at revision ${writer.lastRev}, ${Math.round(hub.usage().rss / 1024)} MiB, ${skipped} not sent in time`);
        }
      }
    }
    await awayPlan;
    const sustainedEnd = wall();
    const cpuAtSustainedEnd = hub.usage().cpu;
    const revAtSustainedEnd = writer.lastRev;

    // As fast as the hub answers, `inflight` at once.
    writer.phase = "saturate";
    const satStart = wall();
    if (cfg.saturateS > 0) {
      say(`as fast as the hub answers for ${cfg.saturateS} s, ${cfg.inflight} at once…`);
      const end = performance.now() + cfg.saturateS * 1000;
      await Promise.all(
        Array.from({ length: cfg.inflight }, async () => {
          while (performance.now() < end && !fatal.why) await weighted(ops)();
        }),
      );
    }
    const satEnd = wall();
    const cpuAtSatEnd = hub.usage().cpu;
    stopTurns = true;
    await turnLoop;
    writer.phase = "drain";
    const drainEnd = Date.now() + 60_000;
    while (writer.inflight > 0) {
      if (fatal.why) throw new Error(fatal.why);
      if (Date.now() > drainEnd) throw new Error(`${writer.inflight} commands still unanswered 60 s after the writes stopped`);
      await sleep(10);
    }
    const finalRev = writer.lastRev;
    say(`writes done at revision ${finalRev}; waiting for every client to get there…`);
    const finalRevs = (await Promise.all(procs.map((p) => p.ask("at", { rev: finalRev, within: 60_000 })))).flat() as number[];

    // Every message the hub took becomes a turn, and every piece a node sent
    // is acknowledged: nothing streamed is lost.
    say(`waiting for every turn to be taken and every piece acknowledged…`);
    const pieceErrors: string[] = [];
    const settleEnd = Date.now() + 180_000;
    let nodeTotals: any[] = [];
    let untaken: string[] = [];
    for (;;) {
      const within_ms = Math.max(1_000, settleEnd - Date.now());
      nodeTotals = await Promise.all(nodes.map((n) => n.ask("settled", { within_ms }).catch((e: Error) => ({ error: e.message }))));
      const taken = new Set<string>((await Promise.all(nodes.map((n) => n.ask("taken", { prefix: TURN_PREFIX })))).flat());
      untaken = sentTexts.filter((t) => !taken.has(t));
      if ((!untaken.length && nodeTotals.every((t) => !t.error)) || Date.now() > settleEnd) break;
      await sleep(1_000);
    }
    for (const [i, t] of nodeTotals.entries()) {
      if (t.error) pieceErrors.push(`${nodes[i]!.name}: not settled: ${t.error}`);
      else if (t.sent !== t.acked) pieceErrors.push(`${nodes[i]!.name}: ${t.sent} pieces sent, ${t.acked} acknowledged`);
    }
    if (untaken.length) pieceErrors.push(`${untaken.length} messages the hub took never became a turn (first: ${untaken.slice(0, 3).join(", ")})`);
    if (turnsSent > 0 && nodeTotals.every((t) => !t.turns)) pieceErrors.push(`${turnsSent} messages sent and no turn taken by any node`);

    // Every row of the checked kinds, by its key and revision, the same in
    // every client's copy as in the hub's record at one revision.
    say(`comparing every client's rows with the hub's…`);
    const rowCheck = await checkRows(hub, procs);
    const hubThreads = rowCheck.counts.thread ?? 0;
    const hubProjects = rowCheck.counts.project ?? 0;
    const hubRev = rowCheck.rev;
    const reports = (await Promise.all(procs.map((p) => p.ask("report")))).flat() as ClientReport[];
    const usage = hub.usage();

    // -------------------------------------------------------------- results
    const awayWindows = new Map<number, Array<[number, number]>>();
    for (const r of returns) awayWindows.set(r.index, [...(awayWindows.get(r.index) ?? []), [r.awayAt, r.backAt + r.caughtUpMs]]);
    const sync: Record<string, number[]> = { sustained: [], saturate: [] };
    const syncByKind: Record<string, number[]> = {};
    let missed = 0;
    // The slowest sample, and where it fell, so an outlier can be explained.
    let worst: { ms: number; client: number; command: string; at_s: number; away: boolean } | null = null;
    const startedAt = performance.timeOrigin;
    for (const w of writer.writes) {
      if (w.phase !== "sustained" && w.phase !== "saturate") continue;
      // A command that changed nothing moved no revision: any copy has it at once.
      if (w.noop) continue;
      for (const c of reports) {
        const at = reached(c.revs, c.times, w.rev);
        if (Number.isNaN(at)) {
          missed++;
          continue;
        }
        // A write the device could only have after it came back is measured
        // as its catch-up, not here.
        const windows = awayWindows.get(c.index) ?? [];
        if (windows.some(([a, b]) => at > a && w.t0 <= b)) continue;
        const ms = Math.max(0, at - w.t0);
        if (!worst || ms > worst.ms) worst = { ms, client: c.index, command: w.name, at_s: (w.t0 - startedAt) / 1000, away: awayClients.includes(c.index) };
        sync[w.phase]!.push(ms);
        (syncByKind[w.name] ??= []).push(ms);
      }
    }
    const answer = (phase: string) => dist(writer.writes.filter((w) => w.phase === phase).map((w) => w.t1 - w.t0));
    const count = (phase: string) => writer.writes.filter((w) => w.phase === phase).length;
    const sustainedS = (sustainedEnd - sustainedStart) / 1000;
    const satS = (satEnd - satStart) / 1000;
    const pieces = reports.flatMap((r) => r.pieceMs);
    const piecesSent = nodeTotals.reduce((a: number, t: any) => a + (t.sent ?? 0), 0);
    const piecesAcked = nodeTotals.reduce((a: number, t: any) => a + (t.acked ?? 0), 0);
    const turnsTaken = nodeTotals.reduce((a: number, t: any) => a + (t.turns ?? 0), 0);
    const totalThreads = threads.length;

    const copyErrors: string[] = [...rowCheck.errors];
    for (const r of reports) {
      if (r.rev < finalRev) copyErrors.push(`client ${r.index} at revision ${r.rev}, writes ended at ${finalRev}`);
      if (r.broken) copyErrors.push(`client ${r.index}: ${r.broken} batches out of order`);
      if (r.signedOut) copyErrors.push(`client ${r.index} signed out: ${r.signedOut}`);
    }
    const errors = writer.errors.length + missed + copyErrors.length + pieceErrors.length;

    const result = {
      config: cfg,
      scale: { projects: hubProjects, threads: hubThreads, threads_seeded: cfg.threads, threads_at_end: totalThreads, outcomes: outcomes.length, playbooks: playbooks.length, channels: channels.length, clients: cfg.clients, nodes: cfg.nodes, hub_revision: hubRev },
      seed: { commands: seedOps, seconds: seedMs / 1000, ops_per_s: seedOps / (seedMs / 1000) },
      sustained: {
        seconds: sustainedS,
        target_rate: cfg.rate,
        writes: count("sustained"),
        writes_per_s: count("sustained") / sustainedS,
        not_sent_in_time: skipped,
        record_revisions_per_s: (revAtSustainedEnd - revAtStart) / sustainedS,
        hub_cpu_cores: (cpuAtSustainedEnd - cpuAtStart) / sustainedS,
        answer_ms: answer("sustained"),
        write_to_client_ms: dist(sync.sustained!),
      },
      saturate: {
        seconds: satS,
        inflight: cfg.inflight,
        writes: count("saturate"),
        writes_per_s: count("saturate") / Math.max(satS, 1e-9),
        hub_cpu_cores: (cpuAtSatEnd - cpuAtSustainedEnd) / Math.max(satS, 1e-9),
        answer_ms: answer("saturate"),
        write_to_client_ms: dist(sync.saturate!),
      },
      write_to_client_worst: worst,
      write_to_client_by_command_ms: Object.fromEntries(Object.entries(syncByKind).map(([k, v]) => [k, dist(v)])),
      turns: { sent: turnsSent, taken_by_nodes: turnsTaken, never_taken: untaken.length, pieces_sent: piecesSent, pieces_acked: piecesAcked, live_piece_ms: dist(pieces) },
      rows_checked: { rev: rowCheck.rev, counts: rowCheck.counts, clients: reports.length, attempts: rowCheck.attempts },
      no_change_commands: writer.writes.filter((w) => w.noop).length,
      cold_start: {
        alone: solo,
        herd: { clients: herd.length, all_ms: herdMs, each_caught_up_ms: herdDist, each_first_screen_ms: dist(herd.map((c: any) => c.firstMs)) },
      },
      reconnect: { clients: returns.length, away_s: cfg.awayS, caught_up_ms: dist(returns.map((r: any) => r.caughtUpMs)), revisions_behind: dist(returns.map((r: any) => r.revAfter - r.revBefore)), wire_kib: dist(returns.map((r: any) => r.wire / 1024)), each: returns },
      clients: {
        behind_frames: reports.reduce((a, r) => a + r.behind, 0),
        wire_mib_total: reports.reduce((a, r) => a + r.wire, 0) / 1048576,
        final_revisions: finalRevs,
        event_loop_p99_ms: Math.max(...reports.map((r) => r.loopP99)),
      },
      hub_memory: { rss_mib_end: usage.rss / 1024, rss_mib_peak: Math.max(usage.hwm, ...rss.map((r) => r.rss)) / 1024, cpu_s_total: usage.cpu },
      driver_event_loop_p99_ms: loop.percentile(99) / 1e6,
      errors: { total: errors, refused: writer.errors.length, refused_first: writer.errors.slice(0, 10), never_reached: missed, copies: copyErrors.slice(0, 20), pieces: pieceErrors },
    };
    writeFileSync(out, JSON.stringify(result, null, 2));
    writeFileSync(out.replace(/\.json$/, "") + ".hub.log", hub.log);
    if (process.env.SIM_SHOW_HUB_LOG) console.log(`\nthe hub's log:\n${hub.log.slice(-20_000)}`);
    printTable(result);
    console.log(`\nJSON: ${out}`);
    if (errors) failed.push(`${errors} errors`);
  };
  try {
    const running = body();
    running.catch(() => {});
    await Promise.race([running, fatal.promise]);
  } catch (e) {
    failed.push((e as Error).stack ?? String(e));
    console.error(`\nthe hub's log, last lines:\n${hub.log.slice(-4000)}`);
  } finally {
    stopping = true;
    clearTimeout(deadline);
    if (rssTimer) clearInterval(rssTimer);
    // Each step on its own: one that fails leaves the others to run.
    const step = async (what: string, fn: () => unknown) => {
      try {
        await fn();
      } catch (e) {
        console.error(`cleanup, ${what}: ${(e as Error).message}`);
      }
    };
    await step("client processes", () => Promise.all(procs.map((p) => p.stop())));
    await step("nodes", () => nodes.forEach((n) => n.stop()));
    await step("command socket", () => writer.close());
    await step("hub", () => hub.stop());
    await step("the hub's folder", () => !process.env.SIM_KEEP && rmSync(dir, { recursive: true, force: true }));
  }
  if (failed.length) console.error(`\nFAILED: ${failed.join("\n")}`);
  // What the run left waiting (a dead hub's commands) must not keep it alive.
  process.exit(failed.length ? 1 : 0);
}

/** The hub's rows of the checked kinds, by key and revision, at `rev`. */
interface HubRows {
  rev: number;
  keyed: Map<string, Map<string, number>>;
}

/**
 * Brings `rows` up to the hub's own: from revision 0, what a client with
 * nothing would hold once told the whole feed, which the hub answers a page
 * at a time; after that, what changed since. The hub may move on between two
 * pages: a row put on one and gone on a later one is taken out again, and
 * the rows are the hub's at the last page's revision. Returns how many rows
 * of each kind (any kind, checked or not) the pages told of.
 */
function readOn(hub: Hub, rows: HubRows): Record<string, number> {
  const told: Record<string, number> = {};
  for (;;) {
    const page = hub.cli(["get", "changes", JSON.stringify({ rev: rows.rev, limit: 5000 })]);
    if (!page.ok) throw new Error(`the hub's rows, from revision ${rows.rev}: ${JSON.stringify(page).slice(0, 300)}`);
    for (const change of page.result.changes as Array<{ change: "put"; row: { kind: string; row: Row } } | { change: "gone"; row: { kind: string; id: string } }>) {
      told[change.row.kind] = (told[change.row.kind] ?? 0) + 1;
      const kept = rows.keyed.get(change.row.kind);
      if (!kept) continue;
      if (change.change === "put") kept.set(keyOf(change.row.kind, change.row.row), Number(change.row.row.rev ?? 0));
      else kept.delete(change.row.id);
    }
    rows.rev = Number(page.result.rev);
    if (!page.result.has_more) return told;
  }
}

/** How long the hub may go on writing before its rows are compared as they are. */
const CHECK_WITHIN_MS = 60_000;

/**
 * The hub's rows of the checked kinds at one revision, against every
 * client's copy: each row by its key and revision. The hub still writes now
 * and then (its own upkeep), so a copy may be past the rows read: then only
 * what changed since is read, and the copies asked again, until both are at
 * one revision. Never one that is: rows that differ there are an error.
 */
async function checkRows(hub: Hub, procs: ClientProc[]): Promise<{ rev: number; counts: Record<string, number>; errors: string[]; attempts: number }> {
  const rows: HubRows = { rev: 0, keyed: new Map(CHECKED.map((kind) => [kind, new Map()])) };
  const end = Date.now() + CHECK_WITHIN_MS;
  const moved: string[] = [];
  for (let attempt = 1; ; attempt++) {
    const from = rows.rev;
    const told = readOn(hub, rows);
    const { rev, keyed } = rows;
    if (attempt > 1) moved.push(`${from} to ${rev}: ${Object.entries(told).map(([kind, n]) => `${n} ${kind}`).join(", ") || "nothing"}`);
    const hubDigests = Object.fromEntries(CHECKED.map((kind) => [kind, digestOf([...keyed.get(kind)!.entries()])]));
    const copies = (await Promise.all(procs.map((p) => p.ask("digest", { rev, within: 30_000 })))).flat() as Array<{
      index: number;
      rev: number;
      kinds: Record<string, { count: number; digest: string }>;
    }>;
    if (copies.some((c) => c.rev > rev) && Date.now() < end) {
      await sleep(200);
      continue;
    }
    if (moved.length) console.log(`the hub wrote on while its rows were read (${moved.length} times): ${moved.slice(-5).join("; ")}`);
    const errors: string[] = [];
    for (const copy of copies) {
      if (copy.rev !== rev) {
        errors.push(`client ${copy.index} at revision ${copy.rev}, the hub's rows at ${rev}`);
        continue;
      }
      for (const kind of CHECKED) {
        const mine = copy.kinds[kind]!;
        if (mine.digest === hubDigests[kind]!.digest) continue;
        // Which rows differ, a few of them.
        const proc = procs[copy.index % procs.length]!;
        const held = new Map<string, number>(await proc.ask("rows", { index: copy.index, kind }));
        const want = keyed.get(kind)!;
        const diff: string[] = [];
        for (const [key, r] of want) if (held.get(key) !== r) diff.push(`${key} hub ${r} client ${held.get(key) ?? "none"}`);
        for (const [key, r] of held) if (!want.has(key)) diff.push(`${key} hub none client ${r}`);
        errors.push(`client ${copy.index} ${kind}: ${mine.count} rows, the hub ${hubDigests[kind]!.count}; ${diff.slice(0, 5).join("; ")}`);
      }
    }
    return { rev, counts: Object.fromEntries(CHECKED.map((kind) => [kind, hubDigests[kind]!.count])), errors, attempts: attempt };
  }
}

function printTable(r: any) {
  const f = (x: number, d = 0) => (Number.isFinite(x) ? x.toFixed(d) : "-");
  const row = (label: string, d: Dist) => `  ${label.padEnd(34)} ${f(d.p50, 1).padStart(8)} ${f(d.p95, 1).padStart(8)} ${f(d.p99, 1).padStart(8)} ${f(d.max, 1).padStart(9)} ${String(d.n).padStart(9)}`;
  const lines = [
    "",
    "pill.dev scale simulation",
    "=========================",
    `  projects ${r.scale.projects}   threads ${r.scale.threads}   outcomes ${r.scale.outcomes}   playbooks ${r.scale.playbooks}   channels ${r.scale.channels}`,
    `  live clients ${r.scale.clients}   nodes ${r.scale.nodes}   hub revision ${r.scale.hub_revision}`,
    "",
    `  seeding                            ${r.seed.commands} commands, ${f(r.seed.ops_per_s)} /s`,
    `  sustained writes                   ${f(r.sustained.writes_per_s)} /s (target ${r.sustained.target_rate}), ${f(r.sustained.record_revisions_per_s)} record revisions/s, hub ${f(r.sustained.hub_cpu_cores, 2)} cores`,
    `  saturated writes                   ${f(r.saturate.writes_per_s)} /s at ${r.saturate.inflight} in flight, hub ${f(r.saturate.hub_cpu_cores, 2)} cores`,
    `  turns                              ${r.turns.sent} sent, ${r.turns.taken_by_nodes} taken; ${r.turns.pieces_sent} pieces streamed, ${r.turns.pieces_acked} acknowledged`,
    `  hub memory                         ${f(r.hub_memory.rss_mib_end)} MiB at the end, ${f(r.hub_memory.rss_mib_peak)} MiB peak`,
    "",
    `  latency (ms)                            p50      p95      p99       max   samples`,
    row("write → every client (sustained)", r.sustained.write_to_client_ms),
    row("write → every client (saturated)", r.saturate.write_to_client_ms),
    row("command answered (sustained)", r.sustained.answer_ms),
    row("command answered (saturated)", r.saturate.answer_ms),
    row("live piece → client on screen", r.turns.live_piece_ms),
    row("cold start, devices dialling at once", r.cold_start.herd.each_caught_up_ms),
    row("reconnect delta catch-up", r.reconnect.caught_up_ms),
    "",
    `  cold start, one device alone        first screen ${f(r.cold_start.alone.firstMs)} ms, caught up ${f(r.cold_start.alone.caughtUpMs)} ms, ${f(r.cold_start.alone.wire / 1024)} KiB on the line`,
    `  reconnect after ${r.reconnect.away_s} s away           ${f(r.reconnect.revisions_behind.p50)} revisions behind (p50), ${f(r.reconnect.wire_kib.p50)} KiB`,
    `  slowest write → client             ${r.write_to_client_worst ? `${f(r.write_to_client_worst.ms)} ms: client ${r.write_to_client_worst.client}${r.write_to_client_worst.away ? " (one that went away)" : ""}, ${r.write_to_client_worst.command} at ${f(r.write_to_client_worst.at_s, 1)} s` : "-"}`,
    `  client event loop p99              ${f(r.clients.event_loop_p99_ms, 1)} ms; driver ${f(r.driver_event_loop_p99_ms, 1)} ms; behind frames ${r.clients.behind_frames}`,
    `  rows checked                       ${Object.entries(r.rows_checked.counts).map(([k, n]) => `${n} ${k}`).join(", ")}: every client's, by key and revision, at revision ${r.rows_checked.rev}`,
    `  pieces                             ${r.turns.pieces_sent} sent, ${r.turns.pieces_acked} acknowledged; ${r.turns.never_taken} messages never a turn`,
    `  errors                             ${r.errors.total} (refused ${r.errors.refused}, never reached ${r.errors.never_reached}, copies ${r.errors.copies.length}, pieces ${r.errors.pieces.length})`,
  ];
  console.log(lines.join("\n"));
  if (r.errors.refused_first.length) console.log(`  first refusals: ${JSON.stringify(r.errors.refused_first.slice(0, 3))}`);
  if (r.errors.copies.length) console.log(`  copy errors: ${r.errors.copies.slice(0, 5).join("; ")}`);
  if (r.errors.pieces.length) console.log(`  piece errors: ${r.errors.pieces.slice(0, 5).join("; ")}`);
}

if (process.argv.includes("--clients")) void clientProcess();
else
  main().catch((e) => {
    console.error(e);
    process.exit(1);
  });
