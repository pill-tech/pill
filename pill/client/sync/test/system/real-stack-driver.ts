// The real stack of the real-binary crash-resume system test (`../real-stack-crash.system.ts`), run in real time in a
// process of its own, outside tear's hooks: the real `pill-hub` (`pill-hub run` over one data folder, killed with
// SIGKILL and started again over the same folder), a real paired node (`stand_in_node`), and two devices, each the real
// `@pill/sync` `Engine` keeping its copy in the real `IdbDisk` (over `fake-indexeddb`, kept in this process across a
// device's restart, as a browser keeps IndexedDB), dialling the hub through a TCP proxy of its own so the test can cut
// its line.
//
// Tear's host (`real-stack-host.ts`) talks to it synchronously: `start` makes the stack and prints where it listens,
// `call` sends one action or observation and prints the answer, `serve` is the stack itself. Every action ends at a
// barrier: the stack has settled (the hub answers; every device not revoked has its line open, is caught up, holds no
// command, and shows what the hub holds), or the barrier timed out, which the snapshot says. What the snapshot shows
// is normalized: logical names (`t1`, `t2`, `A1`, `q1`, `i1`) for ids, no revisions, ports, PIDs, folders or times, so a
// run replays from tear's token and `--twice` sees the same exchanges.
//
// Planted bug `hub-acks-before-durable` (the test's `--plant-bug`): a SIGKILL of the hub loses the writes of the step
// before it (the data folder is put back as it was one step earlier, as by a hub that answered `done` before what it
// wrote was durable). Every device was answered `done` for those writes, so `durable-across-sigkill` fails.
//
//   node dist/test/system/real-stack-driver.js start [--bug NAME]
//   node dist/test/system/real-stack-driver.js call <dir> '<json>'
//
// Binaries: PILL_HUB_BIN and PILL_STAND_IN_NODE_BIN, else pill/target/release/{pill-hub,examples/stand_in_node}.
// Folders: under PILL_TEAR_REAL_STACK_TMP when set, else /tmp (a short path: the hub's socket lives in it).

import { execFile, execFileSync, spawn } from "node:child_process";
import type { ChildProcess } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createConnection, createServer } from "node:net";
import type { Server, Socket } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createInterface } from "node:readline";

import type { Engine } from "../../src/engine.js";
import type { Answer, Status, ToPage } from "../../src/protocol.js";
import type { Row } from "../../src/frames.js";

export const BUG = "hub-acks-before-durable";

const here = dirname(fileURLToPath(import.meta.url));
// dist/test/system -> the repository's pill/ folder.
const PILL = resolve(here, "../../../../..");
const HUB_BIN = process.env["PILL_HUB_BIN"] || join(PILL, "target/release/pill-hub");
const NODE_BIN = process.env["PILL_STAND_IN_NODE_BIN"] || join(PILL, "target/release/examples/stand_in_node");

/** How long an action's barrier waits for the stack to settle. */
const SETTLE_MS = Number(process.env["PILL_TEAR_REAL_STACK_SETTLE_MS"] || 8_000);
/** A stack no call reached for this long stops itself: nothing outlives a test runner that died. */
const IDLE_MS = Number(process.env["PILL_TEAR_REAL_STACK_IDLE_MS"] || 180_000);
const HARNESS = "h";
const SEEDED = ["t1", "t2"] as const;
export const DEVICES = ["A", "B"] as const;
export type DeviceName = (typeof DEVICES)[number];
export type SeededThread = (typeof SEEDED)[number];

export type StackAction =
  | { op: "create"; device: DeviceName }
  | { op: "rename"; device: DeviceName; thread: SeededThread; title: string }
  | { op: "answer"; device: DeviceName }
  | { op: "burst_crash"; device: DeviceName }
  | { op: "crash_hub" }
  | { op: "drop"; device: DeviceName }
  | { op: "restart_device"; device: DeviceName }
  | { op: "restart_node" }
  | { op: "revoke"; device: DeviceName }
  | { op: "raise" }
  | { op: "claim"; thread: SeededThread };

/** What an action's reply says: settled or not, and an outcome only a hub-side action has. */
export interface StackReply {
  settled: boolean;
  outcome?: "done" | "refused" | "skipped";
}

export interface ViewSnap {
  /** The seeded threads' titles. */
  threads: Record<string, string | null>;
  /** Threads made by a device's `create`, by their title (the command's label): how many the view holds of each. */
  created: Record<string, number>;
  /** Asks raised by the test still open, by logical id (a device's copy keeps open asks only, so only those compare). */
  asks: Record<string, "open">;
  /** The item's holder, as a logical thread name (`t1`, `t2`), or null. */
  holder: string | null;
}

export interface DeviceSnap {
  view: ViewSnap;
  open: boolean;
  caughtUp: boolean;
  signedOut: boolean;
  /** Commands the engine still holds. */
  waiting: number;
  /**
   * Labels of the commands made on this device, in order, each with its answer: `done` (a first answer or an `again`:
   * which one a command got depends on when a kill lands, so they are one here), `refused` or `none`.
   */
  made: Array<{ label: string; answer: "done" | "refused" | "none"; afterRevoke: boolean }>;
  /** Restarts of this device after its revocation (a fresh engine over a fresh IndexedDB, holding the revoked token). */
  revokedRestarts: number;
  /** Of those, the ones whose fresh engine dialled the hub (its line through the proxy) and was then shown signed out. */
  revokedRejected: number;
}

export interface HubSnap {
  view: ViewSnap;
  /** Every database the hub keeps passed `PRAGMA integrity_check` after its last start (`unchecked`: none could be read). */
  integrity: "ok" | "unchecked" | string;
  /** Every ask raised by the test, by logical id: its state on the hub (`missing` when it holds none). */
  askStates: Record<string, string>;
  starts: number;
  /** `ask.answer`s the hub took as new (not `again`, not refused), by ask. */
  answersTaken: Record<string, number>;
  /** Claims of the item the hub took, by thread, in order. */
  claims: string[];
  /** The paired node is connected to the hub (`pill-hub get status`: `connected`). */
  nodeConnected: boolean;
  /** Device-made threads the hub made after a device's revocation, by label. */
  createdAfterRevoke: string[];
}

export interface StackSnap {
  settled: boolean;
  /** Why the last barrier did not settle (empty when it did). */
  unsettled: string;
  hub: HubSnap;
  devices: Record<DeviceName, DeviceSnap>;
  revoked: DeviceName[];
}

// ---------------------------------------------------------------------------------------------------------------------
// The client side of the daemon: `start` and `call`.

function stackRoot(): string {
  const base = process.env["PILL_TEAR_REAL_STACK_TMP"] || "/tmp";
  mkdirSync(base, { recursive: true });
  return mkdtempSync(join(base, "rs-"));
}

/** The environment a process of the stack starts with: nothing of tear's (its native shim, its virtual time), nothing of pill's. */
export function cleanEnv(extra: Record<string, string> = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [name, value] of Object.entries(process.env)) {
    if (name.startsWith("PILL_") || name.startsWith("TEAR_") || name === "LD_PRELOAD" || name.startsWith("DYLD_") || name === "BUN_OPTIONS" || name === "NODE_OPTIONS") continue;
    env[name] = value;
  }
  for (const keep of ["PILL_HUB_BIN", "PILL_STAND_IN_NODE_BIN", "PILL_TEAR_REAL_STACK_TMP", "PILL_TEAR_REAL_STACK_SETTLE_MS", "PILL_TEAR_REAL_STACK_IDLE_MS"]) {
    const v = process.env[keep];
    if (v !== undefined) env[keep] = v;
  }
  return { ...env, ...extra };
}

async function startDaemon(bug: string | null): Promise<void> {
  const dir = stackRoot();
  const log = join(dir, "driver.log");
  writeFileSync(log, "");
  const child = spawn(process.execPath, [fileURLToPath(import.meta.url), "serve", dir, bug ?? ""], {
    detached: true,
    stdio: ["ignore", "ignore", "ignore"],
    env: cleanEnv(),
  });
  child.unref();
  const ready = join(dir, "ready.json");
  const end = Date.now() + 120_000;
  while (!existsSync(ready)) {
    if (Date.now() > end || child.exitCode !== null) {
      process.stdout.write(JSON.stringify({ error: `the stack did not start: ${readFileSync(log, "utf8").slice(-4000)}` }) + "\n");
      process.exitCode = 1;
      return;
    }
    await sleep(25);
  }
  process.stdout.write(readFileSync(ready, "utf8").trim() + "\n");
}

async function callDaemon(dir: string, body: string): Promise<void> {
  const sock = createConnection(join(dir, "driver.sock"));
  sock.setEncoding("utf8");
  let got = "";
  await new Promise<void>((done, fail) => {
    sock.on("connect", () => sock.write(body.replace(/\n/g, " ") + "\n"));
    sock.on("data", (d) => {
      got += d;
      if (got.includes("\n")) {
        sock.end();
        done();
      }
    });
    sock.on("error", fail);
    sock.on("close", () => done());
  });
  process.stdout.write(got.split("\n")[0] + "\n");
}

// ---------------------------------------------------------------------------------------------------------------------
// The stack.

function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}

async function freePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", () => r()));
  const port = (server.address() as { port: number }).port;
  await new Promise<void>((r) => server.close(() => r()));
  return port;
}

/** One device's TCP way to the hub: what it carries now can be cut. */
class Proxy {
  private server: Server | null = null;
  private pairs = new Set<[Socket, Socket]>();
  port = 0;
  /** Connections it took, ever: whether a device dialled since a mark. */
  accepted = 0;
  constructor(private readonly target: () => number) {}

  async start(): Promise<void> {
    this.server = createServer((down) => {
      const up = createConnection(this.target(), "127.0.0.1");
      const pair: [Socket, Socket] = [down, up];
      this.pairs.add(pair);
      this.accepted += 1;
      const end = () => {
        this.pairs.delete(pair);
        down.destroy();
        up.destroy();
      };
      down.on("error", end).on("close", end);
      up.on("error", end).on("close", end);
      down.pipe(up);
      up.pipe(down);
    });
    await new Promise<void>((r) => this.server!.listen(0, "127.0.0.1", () => r()));
    this.port = (this.server.address() as { port: number }).port;
  }

  /** Cuts every connection it carries (a TCP drop): both ends see their socket reset. */
  cut(): void {
    for (const [down, up] of this.pairs) {
      down.resetAndDestroy();
      up.resetAndDestroy();
    }
    this.pairs.clear();
  }

  async stop(): Promise<void> {
    this.cut();
    await new Promise<void>((r) => (this.server ? this.server.close(() => r()) : r()));
  }
}

interface Made {
  id: string;
  label: string;
  name: string;
  /** For `ask.answer`: the ask's logical id. */
  ask?: string;
  afterRevoke: boolean;
}

interface Device {
  name: DeviceName;
  id: string;
  token: string;
  idb: unknown;
  engine: Engine | null;
  status: Status | null;
  answers: Map<string, Answer>;
  made: Made[];
  proxy: Proxy;
  next: number;
  revokedRestarts: number;
  revokedRejected: number;
}

class Stack {
  private hub: ChildProcess | null = null;
  private node: ChildProcess | null = null;
  private hubLog = "";
  private clientsPort = 0;
  private nodesPort = 0;
  private starts = 0;
  private integrity = "unchecked";
  private owner = "";
  private nodeId = "";
  private nodeKey = "";
  /** Seeded thread: its id. */
  private seeded: Record<string, string> = {};
  private itemId = "";
  /** Logical ask id: the hub's. */
  private asks: Array<{ q: string; id: string; part: string }> = [];
  private claims: string[] = [];
  private revoked: DeviceName[] = [];
  /** Labels a device made after any revocation. */
  private devices = new Map<DeviceName, Device>();
  private settled = true;
  private unsettled = "";
  /** For the planted bug: the data folder as it was at the end of the last two settled steps. */
  private snaps: string[] = [];
  private steps = 0;
  private fakeIdb: typeof import("fake-indexeddb") | null = null;

  constructor(
    readonly dir: string,
    readonly bug: string | null,
  ) {}

  /** A line in the stack's log (`driver.log`, kept when the stack does not stop cleanly). */
  note(s: string): void {
    writeFileSync(join(this.dir, "driver.log"), `${new Date().toISOString()} ${s}\n`, { flag: "a" });
  }

  private get data(): string {
    return join(this.dir, "hub");
  }

  // --- the hub ----------------------------------------------------------------------------------------------------

  private hubEnv(): NodeJS.ProcessEnv {
    return cleanEnv({
      PILL_HUB_DATA: this.data,
      PILL_HUB_NODES: `127.0.0.1:${this.nodesPort}`,
      PILL_HUB_CLIENTS: `127.0.0.1:${this.clientsPort}`,
      PILL_HUB_GATEWAY: "off",
      PILL_HUB_HARNESSES: "off",
      PILL_HUB_LOCAL_NODE: "off",
      PILL_HUB_RELEASE_CHECK_MS: "0",
      // The test acts as a thread (`--as-thread-id`): its asks and claims.
      PILL_HUB_DEMO_SEATS: "1",
    });
  }

  /** The hub's own program over the data folder, as a person at a terminal. */
  cli(args: string[]): any {
    const out = execFileSync(HUB_BIN, [...args, "--data", this.data], { env: this.hubEnv(), timeout: 20_000 }).toString();
    return JSON.parse(out);
  }

  /** Same, without blocking the stack's event loop (the engines keep running). */
  cliAsync(args: string[]): Promise<any> {
    return new Promise((done, fail) => {
      execFile(HUB_BIN, [...args, "--data", this.data], { env: this.hubEnv(), timeout: 20_000, maxBuffer: 1 << 28 }, (err, stdout) => {
        if (err && !stdout) return fail(err);
        try {
          done(JSON.parse(String(stdout)));
        } catch (e) {
          fail(e);
        }
      });
    });
  }

  async cmd(name: string, args: unknown, as: string[] = []): Promise<any> {
    return this.cliAsync(["cmd", name, JSON.stringify(args), ...as]);
  }

  private async startHub(): Promise<void> {
    for (const f of ["clients.addr", "nodes.addr"]) rmSync(join(this.data, f), { force: true });
    this.hubLog = "";
    const child = spawn(HUB_BIN, ["run", "--data", this.data], { env: this.hubEnv(), stdio: ["ignore", "ignore", "pipe"] });
    child.stderr!.on("data", (d) => {
      this.hubLog = (this.hubLog + String(d)).slice(-8000);
    });
    this.hub = child;
    const end = Date.now() + 30_000;
    for (;;) {
      if (child.exitCode !== null) throw new Error(`the hub stopped while starting (${child.exitCode}): ${this.hubLog}`);
      if (existsSync(join(this.data, "clients.addr")) && existsSync(join(this.data, "nodes.addr")) && existsSync(join(this.data, "hub.sock"))) {
        try {
          const rows = await this.cliAsync(["get", "rows", JSON.stringify({ kind: "workspace" })]);
          if (rows.ok) break;
        } catch {
          /* not taking commands yet */
        }
      }
      if (Date.now() > end) throw new Error(`the hub did not start: ${this.hubLog}`);
      await sleep(25);
    }
    this.starts += 1;
    this.integrity = this.checkIntegrity();
  }

  /** `PRAGMA integrity_check` on every database the hub keeps at its folder's top, read-only beside the running hub. */
  private checkIntegrity(): string {
    let sqlite: { DatabaseSync: new (path: string, opts?: { readOnly?: boolean }) => { prepare(sql: string): { all(): unknown[] }; close(): void } };
    try {
      sqlite = process.getBuiltinModule("node:sqlite") as typeof sqlite;
    } catch {
      return "unchecked";
    }
    if (!sqlite) return "unchecked";
    const bad: string[] = [];
    let checked = 0;
    for (const f of readdirSync(this.data).sort()) {
      if (!f.endsWith(".db")) continue;
      try {
        const db = new sqlite.DatabaseSync(join(this.data, f), { readOnly: true });
        const rows = db.prepare("PRAGMA integrity_check").all() as Array<Record<string, unknown>>;
        db.close();
        checked += 1;
        const said = rows.map((r) => String(Object.values(r)[0])).join("; ");
        if (said !== "ok") bad.push(`${f}: ${said}`);
      } catch (e) {
        bad.push(`${f}: ${(e as Error).message}`);
      }
    }
    if (bad.length > 0) return bad.join(" | ");
    return checked > 0 ? "ok" : "unchecked";
  }

  /** Best effort, synchronous: SIGKILL to every process of the stack still running (a daemon going down any way). */
  killAllNow(): void {
    for (const child of [this.hub, this.node]) {
      if (child && child.exitCode === null && child.signalCode === null) {
        try {
          child.kill("SIGKILL");
        } catch {
          /* already gone */
        }
      }
    }
  }

  private async killHub(): Promise<void> {
    const hub = this.hub;
    if (!hub || hub.exitCode !== null || hub.signalCode !== null) return;
    const ended = new Promise((r) => hub.once("exit", r));
    hub.kill("SIGKILL");
    await ended;
  }

  /** The hub's data folder, copied while the hub is stopped (SIGSTOP): what a SIGKILL there would leave. */
  private snapshotData(): string {
    const to = join(this.dir, `snap-${this.steps}`);
    const pid = this.hub?.pid;
    if (pid) process.kill(pid, "SIGSTOP");
    try {
      cpSync(this.data, to, { recursive: true, filter: (src) => !src.endsWith(".sock") });
    } finally {
      if (pid) process.kill(pid, "SIGCONT");
    }
    return to;
  }

  /** SIGKILL, then the same folder started again; with the planted bug, the folder as it was one step earlier. */
  private async crashHub(): Promise<void> {
    await this.killHub();
    if (this.bug === BUG && this.snaps.length >= 2) {
      const back = this.snaps[this.snaps.length - 2]!;
      rmSync(this.data, { recursive: true, force: true });
      cpSync(back, this.data, { recursive: true });
    }
    await this.startHub();
    // The node lost its hub: it is started again if it ended.
    if (!this.node || this.node.exitCode !== null || this.node.signalCode !== null) await this.startNode();
  }

  // --- the node ---------------------------------------------------------------------------------------------------

  private async startNode(): Promise<void> {
    const child = spawn(NODE_BIN, ["--hub", `127.0.0.1:${this.nodesPort}`, "--node", this.nodeId, "--key", this.nodeKey], {
      env: cleanEnv(),
      stdio: ["pipe", "pipe", "ignore"],
    });
    this.node = child;
    const lines = createInterface({ input: child.stdout! });
    await new Promise<void>((done, fail) => {
      const timer = setTimeout(() => fail(new Error("the stand-in node did not say ready")), 20_000);
      child.once("exit", (code) => {
        clearTimeout(timer);
        fail(new Error(`the stand-in node stopped: ${code}`));
      });
      lines.once("line", () => {
        clearTimeout(timer);
        done();
      });
    });
  }

  private async killNode(): Promise<void> {
    const node = this.node;
    if (!node || node.exitCode !== null || node.signalCode !== null) return;
    const ended = new Promise((r) => node.once("exit", r));
    node.kill("SIGKILL");
    await ended;
  }

  // --- the devices ------------------------------------------------------------------------------------------------

  private async startEngine(d: Device): Promise<void> {
    const { Engine } = await import("../../src/engine.js");
    const { IdbDisk } = await import("../../src/disk.js");
    d.status = null;
    d.engine = new Engine({
      url: `ws://127.0.0.1:${d.proxy.port}/`,
      token: d.token,
      disk: new IdbDisk(`device-${d.name}`, d.idb as IDBFactory),
      post: (m: ToPage) => {
        if (m.op === "answer") d.answers.set(m.answer.id, m.answer);
        else if (m.op === "status") d.status = m.status;
      },
      locks: null,
      healthz: null,
      saveEvery: 20,
      waitFirst: 20,
      waitMost: 200,
      dialMost: 600,
    });
    await d.engine.start();
  }

  private async stopEngine(d: Device): Promise<void> {
    const e = d.engine;
    if (!e) return;
    d.engine = null;
    e.stop();
    await e.saveNow().catch(() => undefined);
  }

  private command(d: Device, name: string, args: Record<string, unknown>, label: string, ask?: string): void {
    const { rowId } = this.ids!;
    const id = rowId("cmd");
    d.made.push({ id, label, name, ...(ask ? { ask } : {}), afterRevoke: this.revoked.length > 0 });
    d.engine?.command(id, name, args as never);
  }

  private ids: typeof import("../../src/ids.js") | null = null;

  // --- start and stop ---------------------------------------------------------------------------------------------

  async start(): Promise<void> {
    this.fakeIdb = await import("fake-indexeddb");
    (globalThis as unknown as Record<string, unknown>)["IDBKeyRange"] = this.fakeIdb.IDBKeyRange;
    this.ids = await import("../../src/ids.js");
    this.clientsPort = await freePort();
    this.nodesPort = await freePort();
    const made = JSON.parse(execFileSync(HUB_BIN, ["init", "--workspace", "A workspace", "--owner", "Its owner", "--timezone=UTC", "--data", this.data], { env: cleanEnv() }).toString());
    if (!made.owner) throw new Error(`init: ${JSON.stringify(made)}`);
    this.owner = String(made.owner);
    await this.startHub();
    await this.must("harness.add", { name: HARNESS, version: "1" });
    for (const [t, title] of [["t1", "one"], ["t2", "two"]] as const) {
      const answer = await this.must("thread.create", { title, harness: HARNESS });
      this.seeded[t] = firstId(output(answer), "thr_") ?? "";
    }
    if (!this.seeded["t1"] || !this.seeded["t2"]) {
      // The answer names no thread: found by title.
      const rows = await this.rows("thread");
      for (const [t, title] of [["t1", "one"], ["t2", "two"]] as const) this.seeded[t] = String(rows.find((r) => r.title === title)?.id ?? "");
    }
    const item = await this.must("item.file", { thread: this.seeded["t1"], title: "The item" });
    this.itemId = firstId(output(item), "itm_") ?? "";
    if (!this.itemId) throw new Error(`item.file named no item: ${JSON.stringify(item)}`);
    const paired = this.cli(["pair", "A machine"]);
    if (!paired.ok) throw new Error(`pair: ${JSON.stringify(paired)}`);
    this.nodeId = String(paired.node);
    this.nodeKey = String(paired.key);
    await this.startNode();
    for (const name of DEVICES) {
      const dev = this.cli(["device", `Device ${name}`]);
      if (!dev.ok) throw new Error(`device: ${JSON.stringify(dev)}`);
      const proxy = new Proxy(() => this.clientsPort);
      await proxy.start();
      const d: Device = { name, id: String(dev.device), token: String(dev.token), idb: new this.fakeIdb.IDBFactory(), engine: null, status: null, answers: new Map(), made: [], proxy, next: 0, revokedRestarts: 0, revokedRejected: 0 };
      this.devices.set(name, d);
      await this.startEngine(d);
    }
    await this.barrier();
    if (this.bug === BUG) this.snaps.push(this.snapshotData());
  }

  async stop(): Promise<void> {
    for (const d of this.devices.values()) {
      await this.stopEngine(d);
      await d.proxy.stop();
    }
    await this.killNode();
    await this.killHub();
  }

  private async must(name: string, args: unknown, as: string[] = []): Promise<any> {
    const answer = await this.cmd(name, args, as);
    if (!answer.ok) throw new Error(`${name}: ${JSON.stringify(answer)}`);
    return answer;
  }

  /** Every row of a kind, page by page. */
  private async rows(kind: string): Promise<Row[]> {
    const all: Row[] = [];
    for (let after: string | null = null; ; ) {
      const answer: any = await this.cliAsync(["get", "rows", JSON.stringify({ kind, limit: 5000, ...(after !== null ? { after } : {}) })]);
      if (!answer.ok) throw new Error(`get rows ${kind}: ${JSON.stringify(answer)}`);
      for (const r of answer.result as Array<{ kind: string; row: Row }>) all.push(r.row);
      if (!answer.has_more) return all;
      after = answer.next_after as string;
    }
  }

  // --- actions ----------------------------------------------------------------------------------------------------

  async act(a: StackAction): Promise<StackReply> {
    this.steps += 1;
    let outcome: StackReply["outcome"];
    const dev = "device" in a ? this.devices.get(a.device)! : null;
    switch (a.op) {
      case "create": {
        const label = `${dev!.name}${++dev!.next}`;
        this.command(dev!, "thread.create", { title: label, harness: HARNESS }, label);
        break;
      }
      case "rename":
        this.command(dev!, "thread.rename", { thread: this.seeded[a.thread], title: a.title }, `${dev!.name}:${a.thread}=${a.title}`);
        break;
      case "answer": {
        // The last ask raised, answered or not: the hub takes one answer of a part and refuses the next.
        const open = this.asks[this.asks.length - 1];
        if (!open) {
          outcome = "skipped";
          break;
        }
        this.command(dev!, "ask.answer", { ask: open.id, part: open.part, value: { kind: "chosen", options: ["a"] } }, `${dev!.name}:${open.q}`, open.q);
        break;
      }
      case "burst_crash": {
        // Three makes at once, the hub killed the moment the first is answered (or after a short wait): some are
        // applied before the kill, the rest after its restart, from the device's own outbox.
        const before = dev!.answers.size;
        for (let i = 0; i < 3; i++) {
          const label = `${dev!.name}${++dev!.next}`;
          this.command(dev!, "thread.create", { title: label, harness: HARNESS }, label);
        }
        // With the planted bug the kill waits for all three, so which writes it loses never depends on timing.
        const want = before + (this.bug === BUG ? 3 : 1);
        const end = Date.now() + 2_000;
        while (dev!.answers.size < want && Date.now() < end) await sleep(2);
        await this.crashHub();
        break;
      }
      case "crash_hub":
        await this.crashHub();
        break;
      case "drop":
        dev!.proxy.cut();
        break;
      case "restart_device": {
        await this.stopEngine(dev!);
        if (!this.revoked.includes(dev!.name)) {
          await this.startEngine(dev!);
          break;
        }
        // Revoked: a fresh install still holding the revoked token (a new IndexedDB, so nothing it kept says it was
        // signed out), with a write queued as it dials. Only the hub can turn it away now.
        dev!.idb = new this.fakeIdb!.IDBFactory();
        dev!.status = null;
        dev!.revokedRestarts += 1;
        const mark = dev!.proxy.accepted;
        await this.startEngine(dev!);
        const label = `${dev!.name}${++dev!.next}`;
        this.command(dev!, "thread.create", { title: label, harness: HARNESS }, label);
        await this.barrier();
        // `status` is set by the engine's own messages since, which the compiler cannot see.
        const said = dev!.status as Status | null;
        if (dev!.proxy.accepted > mark && said?.signedOut !== undefined) dev!.revokedRejected += 1;
        break;
      }
      case "restart_node":
        await this.killNode();
        await this.startNode();
        break;
      case "revoke": {
        const answer = await this.cmd("device.revoke", { device: dev!.id });
        if (!answer.ok) this.note(`revoke ${dev!.name}: ${JSON.stringify(answer).slice(0, 600)}`);
        outcome = answer.ok ? "done" : "refused";
        if (answer.ok && !this.revoked.includes(dev!.name)) this.revoked.push(dev!.name);
        break;
      }
      case "raise": {
        if (await this.openAsk()) {
          outcome = "skipped";
          break;
        }
        const q = `q${this.asks.length + 1}`;
        const answer = await this.cmd(
          "ask.raise",
          {
            title: `Ask ${q}`,
            context: "Asked by the real-stack test.",
            blocking: false,
            to: this.owner,
            parts: [{ id: "d", kind: "choice", question: "Go on?", required: true, options: [{ id: "a", label: "Yes", consequence: "." }, { id: "b", label: "No", consequence: "." }] }],
          },
          ["--as-thread-id", this.seeded["t1"]!],
        );
        if (!answer.ok) throw new Error(`ask.raise: ${JSON.stringify(answer)}`);
        const id = firstId(output(answer), "ask_");
        if (!id) throw new Error(`ask.raise named no ask: ${JSON.stringify(answer)}`);
        this.asks.push({ q, id, part: "d" });
        outcome = "done";
        break;
      }
      case "claim": {
        const answer = await this.cmd("item.claim", { item: this.itemId, lease: 3_600_000 }, ["--as-thread-id", this.seeded[a.thread]!]);
        outcome = answer.ok ? "done" : "refused";
        this.note(`claim ${a.thread}: ${JSON.stringify(answer).slice(0, 600)}`);
        if (answer.ok) this.claims.push(a.thread);
        break;
      }
    }
    await this.barrier();
    if (this.bug === BUG && this.settled) {
      this.snaps.push(this.snapshotData());
      while (this.snaps.length > 2) rmSync(this.snaps.shift()!, { recursive: true, force: true });
    }
    return { settled: this.settled, ...(outcome ? { outcome } : {}) };
  }

  private async openAsk(): Promise<{ q: string; id: string; part: string } | null> {
    if (this.asks.length === 0) return null;
    const last = this.asks[this.asks.length - 1]!;
    const row = (await this.rows("ask")).find((r) => r.id === last.id);
    return row && String(row.state) === "open" ? last : null;
  }

  // --- what it shows ----------------------------------------------------------------------------------------------

  /** The hub's normalized view, read from its record. */
  private async hubView(): Promise<ViewSnap> {
    const [threads, asks, items] = await Promise.all([this.rows("thread"), this.rows("ask"), this.rows("item")]);
    return this.view(threads, asks, items);
  }

  private view(threads: Row[], asks: Row[], items: Row[]): ViewSnap {
    const byId = new Map(threads.map((t) => [String(t.id), t]));
    const out: ViewSnap = { threads: {}, created: {}, asks: {}, holder: null };
    for (const t of SEEDED) {
      const row = byId.get(this.seeded[t]!);
      out.threads[t] = row ? String(row.title) : null;
    }
    const seededIds = new Set(Object.values(this.seeded));
    for (const row of threads) {
      if (seededIds.has(String(row.id))) continue;
      const title = String(row.title);
      if (!/^[AB]\d+$/.test(title)) continue;
      out.created[title] = (out.created[title] ?? 0) + 1;
    }
    out.created = sorted(out.created);
    for (const a of this.asks) {
      const row = asks.find((r) => r.id === a.id);
      if (row && String(row.state) === "open") out.asks[a.q] = "open";
    }
    const item = items.find((r) => r.id === this.itemId);
    const holder = item ? holderOf(item) : null;
    out.holder = holder ? (Object.entries(this.seeded).find(([, id]) => id === holder)?.[0] ?? "other") : null;
    return out;
  }

  private deviceView(d: Device): ViewSnap {
    const e = d.engine;
    if (!e) return { threads: {}, created: {}, asks: {}, holder: null };
    const all = (kind: string): Row[] => [...((e as unknown as { copy: { rows: Map<string, Map<string, Row>> } }).copy.rows.get(kind)?.keys() ?? [])].map((k) => e.read(kind, k)).filter((r): r is Row => !!r);
    return this.view(all("thread"), all("ask"), all("item"));
  }

  private deviceSnap(d: Device): DeviceSnap {
    const st = d.status;
    return {
      view: this.deviceView(d),
      open: st?.line === "open",
      caughtUp: !!st?.caughtUp,
      signedOut: st?.signedOut !== undefined,
      waiting: d.engine ? (d.engine.stats() as { waiting: number }).waiting : 0,
      made: d.made.map((m) => {
        const a = d.answers.get(m.id);
        const answer = !a ? "none" : a.ok ? "done" : "refused";
        return { label: m.label, answer, afterRevoke: m.afterRevoke };
      }),
      revokedRestarts: d.revokedRestarts,
      revokedRejected: d.revokedRejected,
    };
  }

  private answersTaken(): Record<string, number> {
    const out: Record<string, number> = {};
    for (const d of this.devices.values()) {
      for (const m of d.made) {
        if (!m.ask) continue;
        const a = d.answers.get(m.id);
        if (a?.ok && !a.again) out[m.ask] = (out[m.ask] ?? 0) + 1;
      }
    }
    return sorted(out);
  }

  private async hubSnap(): Promise<HubSnap> {
    const [threads, asks, items] = await Promise.all([this.rows("thread"), this.rows("ask"), this.rows("item")]);
    const view = this.view(threads, asks, items);
    const askStates: Record<string, string> = {};
    for (const a of this.asks) {
      const row = asks.find((r) => r.id === a.id);
      askStates[a.q] = row ? String(row.state) : "missing";
    }
    const createdAfterRevoke: string[] = [];
    for (const d of this.devices.values()) {
      if (!this.revoked.includes(d.name)) continue;
      for (const m of d.made) if (m.afterRevoke && m.name === "thread.create" && (view.created[m.label] ?? 0) > 0) createdAfterRevoke.push(m.label);
    }
    return {
      view,
      integrity: this.integrity,
      askStates,
      starts: this.starts,
      answersTaken: this.answersTaken(),
      claims: [...this.claims],
      nodeConnected: await this.nodeConnected(),
      createdAfterRevoke,
    };
  }

  /** The paired node is among the hub's connected nodes (`pill-hub get status`). */
  private async nodeConnected(): Promise<boolean> {
    try {
      const status = await this.cliAsync(["get", "status", "{}"]);
      const connected = status?.result?.connected ?? status?.connected;
      return Array.isArray(connected) ? connected.includes(this.nodeId) : typeof connected === "number" ? connected > 0 : false;
    } catch {
      return false;
    }
  }

  async snapshot(): Promise<StackSnap> {
    const hub = await this.hubSnap();
    const devices = {} as Record<DeviceName, DeviceSnap>;
    for (const d of this.devices.values()) devices[d.name] = this.deviceSnap(d);
    return { settled: this.settled, unsettled: this.unsettled, hub, devices, revoked: [...this.revoked] };
  }

  /** Why the stack has not settled yet ("" when it has). */
  private async notSettled(): Promise<string> {
    if (!this.hub || this.hub.exitCode !== null) return "the hub is not running";
    let hub: ViewSnap;
    try {
      hub = await this.hubView();
    } catch (e) {
      return `the hub does not answer: ${(e as Error).message}`;
    }
    const hubJson = JSON.stringify(hub);
    if (!(await this.nodeConnected())) return "the node is not connected to the hub";
    for (const d of this.devices.values()) {
      if (this.revoked.includes(d.name)) {
        if (d.status?.signedOut === undefined) return `device ${d.name} is not shown signed out`;
        continue;
      }
      const st = d.status;
      if (st?.line !== "open") return `device ${d.name}'s line is ${st?.line ?? "not started"}`;
      if (!st.caughtUp) return `device ${d.name} is not caught up`;
      const waiting = d.engine ? (d.engine.stats() as { waiting: number }).waiting : 0;
      if (waiting > 0) return `device ${d.name} holds ${waiting} command(s)`;
      const unanswered = d.made.filter((m) => !d.answers.has(m.id)).map((m) => m.label);
      if (unanswered.length > 0) return `device ${d.name} has no answer for ${unanswered.join(", ")}`;
      const view = JSON.stringify(this.deviceView(d));
      if (view !== hubJson) return `device ${d.name} shows ${view}, the hub holds ${hubJson}`;
    }
    return "";
  }

  /** Waits until the stack settles, or SETTLE_MS: then says why not. */
  async barrier(): Promise<void> {
    const end = Date.now() + SETTLE_MS;
    let why = await this.notSettled();
    while (why !== "" && Date.now() < end) {
      await sleep(40);
      why = await this.notSettled();
    }
    // Settled once: held for a moment more, so a batch still on its way cannot land after the snapshot.
    if (why === "") {
      await sleep(100);
      why = await this.notSettled();
    }
    this.settled = why === "";
    this.unsettled = why;
  }
}

function holderOf(item: Row): string | null {
  const claim = (item.claim ?? item.claimed ?? item.lease ?? null) as Record<string, unknown> | string | null;
  if (claim === null || claim === undefined) return (item.thread_holding as string | undefined) ?? (item.holder_thread as string | undefined) ?? null;
  if (typeof claim === "string") return claim;
  return (claim["thread"] as string | undefined) ?? (claim["by"] as string | undefined) ?? null;
}

/** What a command's answer from the hub's program says it made (`result.output`). */
function output(answer: any): unknown {
  return answer?.result?.output ?? answer?.output ?? null;
}

/** The first string under `v` (depth first) that starts with `prefix`: an id an answer names, wherever it puts it. */
function firstId(v: unknown, prefix: string): string | null {
  if (typeof v === "string") return v.startsWith(prefix) ? v : null;
  if (Array.isArray(v)) {
    for (const x of v) {
      const found = firstId(x, prefix);
      if (found) return found;
    }
    return null;
  }
  if (v && typeof v === "object") {
    const o = v as Record<string, unknown>;
    if (typeof o["id"] === "string" && o["id"].startsWith(prefix)) return o["id"];
    for (const x of Object.values(o)) {
      const found = firstId(x, prefix);
      if (found) return found;
    }
  }
  return null;
}

function sorted<T>(o: Record<string, T>): Record<string, T> {
  const out: Record<string, T> = {};
  for (const k of Object.keys(o).sort()) out[k] = o[k]!;
  return out;
}

async function serve(dir: string, bug: string | null): Promise<void> {
  const log = (s: string) => writeFileSync(join(dir, "driver.log"), `${new Date().toISOString()} ${s}\n`, { flag: "a" });
  const stack = new Stack(dir, bug);
  let idle: NodeJS.Timeout | null = null;
  /** Stops every process of the stack (awaited), once, however many ways ask for it. */
  let stopping: Promise<void> | null = null;
  const teardown = (): Promise<void> =>
    (stopping ??= stack.stop().catch((e) => {
      log(`stop: ${(e as Error).message}`);
      stack.killAllNow();
    }));
  const finish = async (code: number) => {
    await teardown();
    if (code === 0) rmSync(dir, { recursive: true, force: true });
    process.exit(code);
  };
  // However the daemon goes, its hub and node go with it: nothing of a stack outlives it.
  process.on("exit", () => stack.killAllNow());
  process.on("SIGINT", () => void finish(130));
  process.on("uncaughtException", (e) => {
    log(`uncaught: ${e.stack ?? e}`);
    stack.killAllNow();
    process.exit(1);
  });
  process.on("unhandledRejection", (e) => {
    log(`unhandled rejection: ${(e as Error)?.stack ?? e}`);
    stack.killAllNow();
    process.exit(1);
  });
  const touch = () => {
    if (idle) clearTimeout(idle);
    idle = setTimeout(() => {
      log("idle: nothing asked; stopping");
      void finish(3);
    }, IDLE_MS);
  };
  process.on("SIGTERM", () => void finish(0));
  try {
    await stack.start();
  } catch (e) {
    log(`start: ${(e as Error).stack ?? e}`);
    await stack.stop().catch(() => undefined);
    process.exit(1);
  }
  const server = createServer((sock) => {
    sock.setEncoding("utf8");
    let buf = "";
    sock.on("data", (d) => {
      buf += d;
      const nl = buf.indexOf("\n");
      if (nl < 0) return;
      const line = buf.slice(0, nl);
      buf = "";
      touch();
      void (async () => {
        let out: unknown;
        let stop = false;
        try {
          const msg = JSON.parse(line) as { op: "observe" } | { op: "stop" } | { op: "act"; action: StackAction };
          if (msg.op === "observe") out = await stack.snapshot();
          else if (msg.op === "act") out = await stack.act(msg.action);
          else {
            // Every process of the stack is gone before the answer says so: whoever checks for strays next sees none.
            await teardown();
            out = { stopped: true };
            stop = true;
          }
        } catch (e) {
          log(`call ${line}: ${(e as Error).stack ?? e}`);
          out = { error: (e as Error).message };
        }
        if (!stop) {
          sock.end(JSON.stringify(out) + "\n");
          return;
        }
        server.close();
        sock.end(JSON.stringify(out) + "\n", () => void finish(0));
      })();
    });
  });
  await new Promise<void>((r) => server.listen(join(dir, "driver.sock"), () => r()));
  touch();
  writeFileSync(join(dir, "ready.json"), JSON.stringify({ dir, pid: process.pid }));
}

// A main only when run as a program (the host imports this file's types alone).
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [mode, ...rest] = process.argv.slice(2);
  if (mode === "start") {
    const at = rest.indexOf("--bug");
    const bug = at >= 0 ? rest[at + 1] || null : null;
    await startDaemon(bug);
  } else if (mode === "call") {
    await callDaemon(rest[0]!, rest[1]!);
  } else if (mode === "serve") {
    await serve(rest[0]!, rest[1] || null);
  } else {
    process.stderr.write("usage: real-stack-driver.js start [--bug NAME] | call <dir> <json> | serve <dir> <bug>\n");
    process.exit(2);
  }
}
