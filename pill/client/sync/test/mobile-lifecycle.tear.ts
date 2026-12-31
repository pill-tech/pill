// A deterministic simulation (anomalyco/tear, `tear test`) of the sync client through a phone's lifecycle: the real
// `Engine` (`engine.ts`) keeping its copy in the real `IdbDisk` (`disk.ts`) over `fake-indexeddb`, talking to a
// made-up hub over a made-up WebSocket, all on tear's virtual clock (`clock: "virtual"`).
//
// What a phone does to a page that a desktop tab never does, and the model does to the engine:
//   - put away and back (`shown` false, then true; `online`): the line is left open while hidden and checked on the
//     way back (`Line.nudge`, a ping that must be answered).
//   - a zombie socket: the hub (or a NAT on the way) forgot the connection while the phone slept, but the page's
//     socket still says open. What it sends goes nowhere (`swallow`), or reaches the hub whose answers never come
//     back (`applied`: the command is applied, its `done` lost).
//   - stale frames: what the old connection had queued arrives on its socket (and its `close` comes late) after a new
//     connection opened, as a WebView that flushes a dead socket's buffer on resume does.
//   - WebView storage eviction: the device's database deleted under the page (every connection force-closed, then
//     `deleteDatabase`), live or between launches, while the copy in memory is ahead of what the device holds.
//   - a launch whose read of the copy fails (`firstFails`: a WebKit IndexedDB connection lost at launch): the page
//     starts from nothing, while the outbox the last page left stays on the device. With `outbox`, the next read of
//     the outbox alone fails once too, so the commands made after the relaunch wait on a later read.
//   - a slow launch (`slowFirst`): the read of the copy waits on the clock (a WebView opening its database late), while
//     the page already sends commands (`client.send` never waits for `ready`).
// The hub keeps the ids it applied (a command sent again is answered `again`, never applied twice), and catches a
// device up from the revision its hello says it holds (`have.threads`): rows it already holds are not sent again.
// The last step of every trial is a drain (the hub up, the page shown, everything delivered).
//
// What it holds the engine to:
//   - applied-once (every step): every command id the hub applied is one the page made, and none was applied twice,
//     through zombies, swallowed and lost answers, and resends on new connections.
//   - no-stale-socket-bleed: a frame (or a close) on a socket that is not the line's moves nothing: the copy's
//     digest, the answers the page got and the line's own socket are as before it.
//   - eviction-recovery-converges (after a drain, in every trial an eviction touched): the copy's digest is the hub's,
//     at the hub's revision, and every thread reads as the hub holds it (`converged` when no eviction came).
//   - no-stuck-pending (after a drain): every command made has been answered, and every one not refused was applied,
//     unless the browser itself deleted it: made before an eviction and the page gone before the engine saved again;
//     or the page went before it could keep it: made while the device's outbox was not read yet (`outboxPending`:
//     nothing is kept there by number until it is), and the page gone while it still was not.
//
// And `launch-outbox-read-failed` (TEAR-W13 Step 4b): a launch whose read of the copy failed numbered its commands
// from nothing, so keeping them by number overwrote the commands the last page left waiting, which were never sent.
// Fixed in `engine.ts` (`outboxPending` set when `loadFirst` fails: nothing kept or dropped by number until the outbox
// is read and written afresh, `tryAdopt`/`adoptOutbox`: at once, when a command is made meanwhile, and at each save).
//
// And `slow-launch-outbox` (TEAR-W13-FU R1): a command made while the launch's read was still on its way was numbered
// from nothing and kept on the device at once, over the command the last page left under that number, which was then
// never sent. Fixed in `engine.ts` (`outboxPending` from the start until the read lands; the commands made meanwhile
// are numbered past the outbox read, `takeSaved`, and kept under their new number). `launch-outbox-adopt-failed`
// (TEAR-W13-FU m2) pins that a command made while the outbox is still unread after a failed launch is never kept by
// number before the outbox is read (`command`'s `!outboxPending` gate), and `slow-launch-command-kept` that one made
// while the launch's read was on its way is kept on the device once it lands (the put after `tryAdopt`).
//
// And `slow-zombie-drain`, `slow-zombie-drain-converged`: faults of this model, not of the engine. A welcome read late
// (`stale` on the line's own socket) is timed as a slow round trip, and a line that slow is given up to `DEAD_AFTER_MOST`
// of silence, not `DEAD_AFTER`. A drain of a fixed 63 s ended before a zombie line was found dead, and called the
// commands still waiting on it stuck. The drain now lasts as long as the line may (`drainRounds`).
//
// Planted bug (`--plant-bug`): `stale-frames-bleed`, a socket layer that hands what a dead connection had queued to
// the connection open now (as a WebView reusing one native socket object across a resume would): the line reads an
// old session's catch-up, batches and answers as the new one's. It breaks no-stale-socket-bleed.
//
// Real bug this model found and pins (`evicted-outbox-relaunch`, `pill/client/sync/tear.pins.json`): after the
// device's database was evicted under a live page, the engine's next (whole) save rewrote the rows but not the
// outbox, so a relaunch never sent the commands still waiting, nor answered them to the page. Fixed in `engine.ts`
// (`delta()` puts `outbox` on every whole save) and `disk.ts` (`IdbDisk.save` writes it in the same transaction).
//
//   bash pill/scripts/tear-run.sh test pill/client/sync/test/mobile-lifecycle.tear.ts --runs 200
//   bash pill/scripts/tear-run.sh test pill/client/sync/test/mobile-lifecycle.tear.ts --plant-bug

import "fake-indexeddb/auto";
import { IDBFactory, forceCloseDatabase } from "fake-indexeddb";

import { assert, choice, expect, host, test, type Choice, type HostCtx } from "@anomaly/tear/mbt";

import { IdbDisk } from "../src/disk.js";
import type { Delta } from "../src/disk.js";
import { digest } from "../src/digest.js";
import { Engine } from "../src/engine.js";
import { VERSION, WORKING_SET_FEATURE } from "../src/frames.js";
import type { Change, ClientFrame, Row } from "../src/frames.js";
import { DEAD_AFTER, DEAD_AFTER_MOST } from "../src/line.js";
import type { ToPage } from "../src/protocol.js";
import { saidOf } from "./said.js";

const BUG = "stale-frames-bleed";
const URL_ = "wss://hub.example.com/";
const KEY = "hpk_0123456789abcdef0123";
const MEMBER = "mem_01JD0000000000000000000003";
const DB = "mobile";
const THREADS = ["thr_03100000000000000000000000", "thr_03200000000000000000000000"] as const;
const TITLES = ["A", "B"] as const;
const OPEN_MS = 20;
/** One round of a drain: the clock moved on, then what the hub answered moved on it. */
const DRAIN_STEP_MS = 4_000;
const DRAIN_ANSWER_MS = 200;
/** The rounds a drain takes to find a silent line dead at `DEAD_AFTER`, dial again and catch up. */
const DRAIN_ROUNDS = 16;

/** A database factory that keeps every connection it opened, so the test can close them under the page. */
class Factory extends IDBFactory {
  readonly conns: IDBDatabase[] = [];
  override open(name: string, version?: number): IDBOpenDBRequest {
    const req = super.open(name, version);
    req.addEventListener("success", () => this.conns.push(req.result));
    return req;
  }
}

/** How long a slow launch's read of the copy waits before it begins (`slowFirst`). */
const SLOW_MS = 1_000;

/** What the trial does to one launch's reads (`Disk`). */
interface Faults {
  /** A save landed. */
  landed: () => void;
  /** The launch's read of the copy fails. */
  failFirst: () => boolean;
  /** The launch's read waits this long first (0: none). */
  slowFirst: () => number;
  /** A read of the outbox alone fails. */
  failOutbox: () => boolean;
}

/** The real disk, counting the saves that landed (a relaunch before one after an eviction loses what it dropped). */
class Disk extends IdbDisk {
  /** The page is gone (`restart`): a read still waiting to begin never does. */
  gone = false;
  constructor(
    name: string,
    factory: IDBFactory,
    private readonly faults: Faults,
  ) {
    super(name, factory);
  }
  override async save(delta: Delta): Promise<void> {
    await super.save(delta);
    this.faults.landed();
  }
  /**
   * The launch's read of the copy fails when the trial says so (`firstFails`: a WebKit connection lost at launch), or
   * begins only after a while on the clock (`slowFirst`).
   */
  override async loadFirst() {
    if (this.faults.failFirst()) throw new DOMException("The connection was lost.", "UnknownError");
    const wait = this.faults.slowFirst();
    if (wait > 0) {
      await new Promise<void>((resolve) => setTimeout(resolve, wait));
      if (this.gone) return new Promise<never>(() => {});
    }
    return super.loadFirst();
  }
  /** A read of the outbox alone fails when the trial says so (`firstFails` with `outbox`). */
  override async loadOutbox() {
    if (this.faults.failOutbox()) throw new DOMException("The connection was lost.", "UnknownError");
    return super.loadOutbox();
  }
}

const encoder = new TextEncoder();

function message(frame: object): ArrayBuffer {
  const body = encoder.encode(JSON.stringify(frame));
  const out = new Uint8Array(body.length + 2);
  out[0] = VERSION;
  out.set(body, 2);
  return out.buffer;
}

/** The authoritative hub: its rows, the changes made, and the commands it applied. */
class Hub {
  rev = 1;
  rows = new Map<string, Row>();
  readonly log: Array<{ rev: number; change: Change }> = [];
  readonly applied = new Map<string, number>();
  readonly effects = new Map<string, number>();
  up = true;
  conn: Conn | null = null;
  /** Sockets the hub let go of while the page's end still says open, and old ones whose frames may still arrive. */
  readonly old: FakeSocket[] = [];

  write(row: Row): void {
    const rev = ++this.rev;
    const held = this.rows.get(row.id as string);
    const next: Row = { ...row, rev, created_rev: (held?.created_rev as number | undefined) ?? rev };
    this.rows.set(row.id as string, next);
    this.log.push({ rev, change: { change: "put", row: { kind: "thread", row: next } } });
  }

  thread(id: string, title: string): Row {
    return { id, project: null, title, state: "asleep", origin: { kind: "member", member: MEMBER }, pinned: false, last_at: 1_767_225_600_000, body: `whole ${id}` };
  }
}

interface Conn {
  sock: FakeSocket;
  out: object[];
  sent: number;
  /** The hub forgot this connection; the page's socket still says open. */
  zombie: null | "swallow" | "applied";
}

class FakeSocket {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSING = 2;
  static readonly CLOSED = 3;
  readyState = 0;
  binaryType = "blob";
  bufferedAmount = 0;
  onopen: ((e: unknown) => void) | null = null;
  onmessage: ((e: unknown) => void) | null = null;
  onclose: ((e: unknown) => void) | null = null;
  onerror: ((e: unknown) => void) | null = null;
  conn: Conn | null = null;
  /** A close that never reached the page yet (a zombie's): delivered late by `stale`. */
  lateClose = false;
  /** This socket's number in the trial. */
  readonly n = ++sockets;

  constructor(
    readonly url: string,
    private readonly hub: Hub,
  ) {
    setTimeout(() => {
      if (this.readyState !== 0) return;
      if (!hub.up) {
        this.readyState = 3;
        this.onclose?.({ type: "close", code: 1006, reason: "refused" });
        return;
      }
      if (hub.conn) forget(hub, hub.conn, null);
      this.conn = { sock: this, out: [], sent: 0, zombie: null };
      hub.conn = this.conn;
      this.readyState = 1;
      this.onopen?.({ type: "open" });
    }, OPEN_MS);
  }

  send(data: Uint8Array): void {
    if (this.readyState !== 1 || !this.conn) throw new Error("not open");
    const frame = saidOf(data);
    if (!frame) return;
    // A zombie swallows what is sent, or the hub applies it and its answer is lost with the connection.
    if (this.conn.zombie === "swallow") return;
    if (this.conn.zombie === "applied" && frame.t !== "cmd") return;
    serve(this.hub, this.conn, frame);
  }

  deliver(n = Infinity): void {
    while (n-- > 0 && this.readyState === 1 && this.conn?.out.length) this.onmessage?.({ data: message(this.conn.out.shift()!) });
  }

  close(code = 1000, reason = ""): void {
    if (this.readyState >= 2) return;
    this.readyState = 3;
    if (this.hub.conn === this.conn) this.hub.conn = null;
    // A zombie's close never reached the hub nor comes back at once: it may arrive late (`stale`).
    if (this.conn?.zombie) {
      this.lateClose = true;
      return;
    }
    setTimeout(() => this.onclose?.({ type: "close", code, reason }), 0);
  }

  drop(): void {
    if (this.readyState >= 2) return;
    this.readyState = 3;
    if (this.hub.conn === this.conn) this.hub.conn = null;
    setTimeout(() => this.onclose?.({ type: "close", code: 1006, reason: "dropped" }), 0);
  }

  /**
   * What the old connection still had queued arrives now on this socket, and its close if it never came. `into` (the
   * planted bug only): a socket layer that hands them to the socket open now instead, as a WebView reusing one native
   * connection object across a resume would.
   */
  flushStale(into: FakeSocket | null = null): void {
    const out = this.conn?.out ?? [];
    while (out.length) (into ?? this).onmessage?.({ data: message(out.shift()!) });
    if (this.lateClose) {
      this.lateClose = false;
      this.onclose?.({ type: "close", code: 1006, reason: "late" });
    }
  }
}

/** The hub lets go of a connection: it becomes a zombie (the page's end still open) or is simply replaced. */
function forget(hub: Hub, conn: Conn, zombie: Conn["zombie"]): void {
  if (hub.conn === conn) hub.conn = null;
  if (zombie) conn.zombie = zombie;
  else if (!conn.zombie) conn.zombie = "swallow";
  if (!hub.old.includes(conn.sock)) hub.old.push(conn.sock);
}

function serve(hub: Hub, conn: Conn, frame: ClientFrame): void {
  switch (frame.t) {
    case "hello": {
      const have = Number((frame.have as { threads?: number } | undefined)?.threads ?? 0);
      const since = have > 0 && have <= hub.rev ? have : 0;
      conn.out.push({ t: "welcome", member: MEMBER, rev: hub.rev, batch_ms: 100, screenful: 400, warm_most: 64, version: 1, features: [WORKING_SET_FEATURE], hub_key: KEY });
      if (since) {
        // Caught up from where the device says it is: only what changed since.
        conn.out.push({ t: "rows", changes: hub.log.filter((l) => l.rev > since).map((l) => l.change) });
      } else {
        conn.out.push({ t: "rows", reset: ["core", "open", "threads"], changes: [...hub.rows.values()].map((row) => ({ change: "put", row: { kind: "thread", row } })) });
      }
      conn.out.push({ t: "caught_up", rev: hub.rev });
      conn.sent = hub.rev;
      return;
    }
    case "ping":
      if (conn.zombie) return;
      setTimeout(() => conn.sock.readyState === 1 && !conn.zombie && conn.sock.onmessage?.({ data: message({ t: "pong", n: frame.n }) }), 0);
      return;
    case "cmd": {
      const done = hub.applied.get(frame.id);
      if (done !== undefined) {
        conn.out.push({ t: "done", id: frame.id, rev: done, output: {}, again: true });
        return;
      }
      const a = (frame.args ?? {}) as { thread?: string; title?: string };
      const row = a.thread ? hub.rows.get(a.thread) : undefined;
      if (frame.name !== "thread.rename" || !row) {
        conn.out.push({ t: "refused", id: frame.id, reason: "not taken", rejected: { why: "invalid" } });
        return;
      }
      hub.write({ ...row, title: a.title ?? "" });
      hub.applied.set(frame.id, hub.rev);
      hub.effects.set(frame.id, (hub.effects.get(frame.id) ?? 0) + 1);
      conn.out.push({ t: "done", id: frame.id, rev: hub.rev, output: {} });
      return;
    }
    default:
      return;
  }
}

function tick(hub: Hub): void {
  const conn = hub.conn;
  if (!conn || conn.sock.readyState !== 1 || conn.sent >= hub.rev) return;
  conn.out.push({ t: "rows", from: conn.sent, to: hub.rev, changes: hub.log.filter((l) => l.rev > conn.sent).map((l) => l.change) });
  conn.sent = hub.rev;
}

interface Made {
  id: string;
  thread: string;
  title: string;
  /** Lost with the page: the browser deleted it (made before an eviction, the page gone before the engine saved
   * again), or the page went while its outbox was still not read (`unread`), before it could keep it. */
  lostToBrowser: boolean;
  /** Made before the latest eviction, no save landed since. */
  atRisk: boolean;
  /** Made while the engine's outbox was not read yet (`outboxPending`), by the page of this relaunch (`restarts`). */
  unread: number | null;
}

interface App {
  hub: Hub;
  engine: Engine;
  factory: Factory;
  bug: boolean;
  clock: NonNullable<HostCtx["clock"]>;
  made: Made[];
  answers: Record<string, boolean>;
  next: number;
  evictions: number;
  /** Launch reads of the copy still to fail (`firstFails`), and how many failed. */
  firstFails: number;
  firstFailed: number;
  /** The next launch that fails also fails its next read of the outbox (`firstFails` with `outbox`). */
  firstFailsOutbox: boolean;
  /** Reads of the outbox alone still to fail, and how many failed. */
  outboxFails: number;
  outboxFailed: number;
  /** Launch reads still to be slow (`slowFirst`), how many were, and whether one is waiting to begin now. */
  slowFirsts: number;
  slowed: number;
  slowWaiting: boolean;
  /** Commands made while a slow launch's read was still waiting. */
  madeWhileSlow: number;
  zombies: number;
  /** Drains begun on a zombie line given longer than `DEAD_AFTER`. */
  slowZombies: number;
  stales: number;
  /** Stale frames that came on a socket not the line's: what no-stale-socket-bleed checks. */
  bleedChecks: number;
  restarts: number;
  shown: boolean;
  drained: boolean;
}

type Act =
  | { op: "rename"; thread: string; title: string }
  | { op: "hubRename"; thread: string; title: string }
  | { op: "tick" }
  | { op: "deliver"; all: boolean }
  | { op: "shown"; visible: boolean }
  | { op: "online" }
  | { op: "zombie"; mode: "swallow" | "applied" }
  | { op: "stale" }
  | { op: "drop" }
  | { op: "hubUp"; up: boolean }
  | { op: "advance"; ms: number }
  | { op: "evict" }
  | { op: "firstFails"; outbox?: boolean }
  | { op: "slowFirst" }
  | { op: "restart"; evict: boolean }
  | { op: "drain" };

interface Bleed {
  before: { digest: string; answers: string; socket: number | null };
  after: { digest: string; answers: string; socket: number | null };
}

type Reply =
  | { op: "stale"; bleed: Bleed | null }
  | {
      op: "drain";
      engine: { rev: number; digest: string; catching: boolean };
      hub: { rev: number; digest: string };
      reads: Record<string, string | null>;
      want: Record<string, string | null>;
      lost: string[];
      unanswered: string[];
      evicted: boolean;
    }
  | null;

interface Snap {
  open: boolean;
  queued: number;
  hubUp: boolean;
  shown: boolean;
  waiting: number;
  oldWaiting: number;
  strangers: string[];
  twice: string[];
  evictions: number;
  firstFailed: number;
  outboxFailed: number;
  slowed: number;
  madeWhileSlow: number;
  zombies: number;
  slowZombies: number;
  stales: number;
  bleedChecks: number;
  restarts: number;
  drained: boolean;
}

/** Which socket the engine's line is on now (its number), or none. */
const lineSocket = (e: Engine): number | null => lineSock(e)?.n ?? null;
const lineSock = (e: Engine): FakeSocket | null => (e as unknown as { line: { socket: FakeSocket | null } }).line.socket;
let sockets = 0;
/** Silence after which the engine's line is dead now: longer than `DEAD_AFTER` once a slow round trip was measured. */
const lineDeadAfter = (e: Engine): number => (e as unknown as { line: { deadAfter: number } }).line.deadAfter;
/**
 * The rounds a drain takes: as many more as the line gives a silent hub past `DEAD_AFTER`, and never more than its own
 * most (`DEAD_AFTER_MOST`), so a line that waits longer than it may still fails the drain.
 */
const drainRounds = (e: Engine): number =>
  DRAIN_ROUNDS + Math.ceil((Math.min(lineDeadAfter(e), DEAD_AFTER_MOST) - DEAD_AFTER) / (DRAIN_STEP_MS + DRAIN_ANSWER_MS));
/** The engine's outbox is not read yet (`outboxPending`): nothing is kept on the device by number until it is. */
const pending = (e: Engine): boolean => (e as unknown as { outboxPending: boolean }).outboxPending;

function makeEngine(app: App): Engine {
  const engine = new Engine({
    url: URL_,
    token: "pd_token",
    disk: new Disk(DB, app.factory, {
      landed: () => {
        for (const m of app.made) m.atRisk = false;
      },
      failFirst: () => {
        if (app.firstFails <= 0) return false;
        app.firstFails -= 1;
        app.firstFailed += 1;
        if (app.firstFailsOutbox) app.outboxFails = 1;
        app.firstFailsOutbox = false;
        return true;
      },
      slowFirst: () => {
        if (app.slowFirsts <= 0) return 0;
        app.slowFirsts -= 1;
        app.slowed += 1;
        app.slowWaiting = true;
        setTimeout(() => (app.slowWaiting = false), SLOW_MS);
        return SLOW_MS;
      },
      failOutbox: () => {
        if (app.outboxFails <= 0) return false;
        app.outboxFails -= 1;
        app.outboxFailed += 1;
        return true;
      },
    }),
    post: (m: ToPage) => {
      if (m.op === "answer") app.answers[m.answer.id] = m.answer.ok;
    },
    socket: class extends FakeSocket {
      constructor(url: string) {
        super(url, app.hub);
      }
    } as unknown as typeof WebSocket,
    locks: null,
    healthz: null,
    saveEvery: 50,
    saveRetryEvery: 200,
    waitFirst: 100,
    waitMost: 2_000,
    dialMost: 3_000,
    workingSet: true,
    whole: true,
    hubKey: KEY,
  });
  void engine.start();
  if (!app.shown) engine.handle({ op: "shown", visible: false });
  return engine;
}

/** The device's storage deleted under the page: every connection force-closed, then the database deleted. */
async function evict(app: App): Promise<void> {
  // fake-indexeddb types `forceCloseDatabase` over the constructor; it takes a connection (its `FDBDatabase`).
  for (const db of app.factory.conns.splice(0)) (forceCloseDatabase as unknown as (db: IDBDatabase) => void)(db);
  await new Promise<void>((resolve) => {
    const req = app.factory.deleteDatabase(`pill-sync:${DB}`);
    req.onsuccess = req.onerror = () => resolve();
    req.onblocked = () => resolve();
  });
  app.evictions += 1;
  // A command the page does not hold in memory (one left on the device by the page before, not read yet: its launch's
  // read failed) was only on the device: the browser deleted it. One the page holds is its to keep (`atRisk` until a
  // save lands, as the device holds none of it now).
  const held = new Set((app.engine as unknown as { waiting: Array<{ id: string }> }).waiting.map((w) => w.id));
  for (const m of app.made) {
    if (app.answers[m.id] !== undefined) continue;
    m.atRisk = true;
    if (!held.has(m.id)) m.lostToBrowser = true;
  }
}

const engineHost = host<App, Act, Reply, Snap>({
  clock: "virtual",
  open(ctx) {
    sockets = 0;
    const hub = new Hub();
    hub.write(hub.thread("thr_03100000000000000000000000", "one"));
    hub.write(hub.thread("thr_03200000000000000000000000", "two"));
    const app = {
      hub,
      factory: new Factory(),
      bug: ctx.bug === BUG,
      clock: ctx.clock!,
      made: [],
      answers: {},
      next: 0,
      evictions: 0,
      firstFails: 0,
      firstFailed: 0,
      firstFailsOutbox: false,
      outboxFails: 0,
      outboxFailed: 0,
      slowFirsts: 0,
      slowed: 0,
      slowWaiting: false,
      madeWhileSlow: 0,
      zombies: 0,
      slowZombies: 0,
      stales: 0,
      bleedChecks: 0,
      restarts: 0,
      shown: true,
      drained: false,
    } as unknown as App;
    app.engine = makeEngine(app);
    return app;
  },
  async act(app, a) {
    const conn = app.hub.conn;
    app.drained = a.op === "drain";
    switch (a.op) {
      case "rename": {
        const id = `c${app.next++}`;
        app.made.push({ id, thread: a.thread, title: a.title, lostToBrowser: false, atRisk: false, unread: pending(app.engine) ? app.restarts : null });
        if (app.slowWaiting) app.madeWhileSlow += 1;
        app.engine.command(id, "thread.rename", { thread: a.thread, title: a.title });
        return null;
      }
      case "hubRename": {
        const row = app.hub.rows.get(a.thread)!;
        app.hub.write({ ...row, title: a.title });
        return null;
      }
      case "tick":
        tick(app.hub);
        return null;
      case "deliver":
        conn?.sock.deliver(a.all ? Infinity : 1);
        return null;
      case "shown":
        app.shown = a.visible;
        app.engine.handle({ op: "shown", visible: a.visible });
        return null;
      case "online":
        app.engine.handle({ op: "online" });
        return null;
      case "zombie":
        if (conn && conn.sock.readyState === 1) {
          forget(app.hub, conn, a.mode);
          app.zombies += 1;
        }
        return null;
      case "stale": {
        // The oldest socket the hub let go of that still has frames (or a close) to give: they arrive now.
        const sock = app.hub.old.find((s) => (s.conn?.out.length ?? 0) > 0 || s.lateClose);
        if (!sock) return { op: "stale", bleed: null };
        app.hub.old.splice(app.hub.old.indexOf(sock), 1);
        app.stales += 1;
        const current = lineSocket(app.engine) === sock.n;
        const read = () => ({ digest: app.engine.digest().digest, answers: JSON.stringify(app.answers), socket: lineSocket(app.engine) });
        const before = read();
        sock.flushStale(app.bug && !current ? lineSock(app.engine) : null);
        for (let i = 0; i < 4; i++) await Promise.resolve();
        // Only a socket that is not the line's is checked: the line's own is still read as ever.
        if (!current) app.bleedChecks += 1;
        return { op: "stale", bleed: current ? null : { before, after: read() } };
      }
      case "drop":
        conn?.sock.drop();
        return null;
      case "hubUp":
        app.hub.up = a.up;
        if (!a.up) conn?.sock.drop();
        return null;
      case "advance":
        await app.clock.advanceMs(a.ms);
        return null;
      case "firstFails":
        app.firstFails = 1;
        app.firstFailsOutbox = a.outbox === true;
        return null;
      case "slowFirst":
        app.slowFirsts = 1;
        return null;
      case "evict":
        await evict(app);
        return null;
      case "restart":
        // The page goes away (the OS kills it in the background) and is launched again: what was saved is all it has.
        // A slow read of its copy still waiting to begin never lands. A command this page made while its outbox was not
        // read yet, and still is not, was never kept on the device: it goes with the page.
        if (pending(app.engine)) for (const m of app.made) if (m.unread === app.restarts && app.answers[m.id] === undefined) m.lostToBrowser = true;
        (app.engine as unknown as { disk: Disk }).disk.gone = true;
        app.slowWaiting = false;
        app.engine.stop();
        await app.clock.advanceMs(100);
        if (a.evict) await evict(app);
        for (const m of app.made) if (m.atRisk) m.lostToBrowser = true;
        app.restarts += 1;
        app.engine = makeEngine(app);
        return null;
      case "drain": {
        app.hub.up = true;
        if (!app.shown) {
          app.shown = true;
          app.engine.handle({ op: "shown", visible: true });
        }
        // Long enough for the keepalive to find a zombie line (nothing heard past the line's `deadAfter`: 45 s, up to
        // 90 s once a welcome read late was timed as a slow round trip) and dial again.
        const rounds = drainRounds(app.engine);
        if (rounds > DRAIN_ROUNDS && app.hub.conn === null && lineSock(app.engine)?.readyState === 1) app.slowZombies += 1;
        for (let i = 0; i < rounds; i++) {
          await app.clock.advanceMs(i === 0 ? 50 : DRAIN_STEP_MS);
          tick(app.hub);
          app.hub.conn?.sock.deliver();
          await app.clock.advanceMs(DRAIN_ANSWER_MS);
          app.hub.conn?.sock.deliver();
        }
        const d = app.engine.digest();
        const hubRows: Array<[string, string, Row]> = [...app.hub.rows].map(([id, row]) => ["thread", id, row]);
        const reads: Record<string, string | null> = {};
        const want: Record<string, string | null> = {};
        for (const t of THREADS) {
          const r = app.engine.read("thread", t);
          reads[t] = r ? String(r.title) : null;
          want[t] = String(app.hub.rows.get(t)!.title);
        }
        const taken = app.made.filter((m) => app.answers[m.id] !== false && !m.lostToBrowser);
        return {
          op: "drain",
          engine: { rev: d.rev, digest: d.digest, catching: d.catching },
          hub: { rev: app.hub.rev, digest: digest(hubRows).digest },
          reads,
          want,
          lost: taken.filter((m) => !app.hub.applied.has(m.id)).map((m) => m.id),
          unanswered: app.made.filter((m) => app.answers[m.id] === undefined && !m.lostToBrowser).map((m) => m.id),
          evicted: app.evictions > 0,
        };
      }
    }
  },
  observe(app) {
    const conn = app.hub.conn;
    const made = new Set(app.made.map((m) => m.id));
    return {
      open: conn !== null && conn.sock.readyState === 1,
      queued: conn?.out.length ?? 0,
      hubUp: app.hub.up,
      shown: app.shown,
      waiting: app.engine.stats().waiting,
      oldWaiting: app.hub.old.filter((s) => (s.conn?.out.length ?? 0) > 0 || s.lateClose).length,
      strangers: [...app.hub.applied.keys()].filter((id) => !made.has(id)),
      twice: [...app.hub.effects].filter(([, n]) => n > 1).map(([id]) => id),
      evictions: app.evictions,
      firstFailed: app.firstFailed,
      outboxFailed: app.outboxFailed,
      slowed: app.slowed,
      madeWhileSlow: app.madeWhileSlow,
      zombies: app.zombies,
      slowZombies: app.slowZombies,
      stales: app.stales,
      bleedChecks: app.bleedChecks,
      restarts: app.restarts,
      drained: app.drained,
    };
  },
  close(app) {
    app.engine.stop();
  },
});

const MAX_STEPS = 22;

export default test<Act, undefined, { engine: typeof engineHost }>({
  id: "mobile-lifecycle",
  description: "The engine survives a phone's suspend and resume, zombie sockets, stale frames and storage eviction, applying every command once and converging",
  maxSteps: MAX_STEPS,
  bug: BUG,
  hosts: { engine: engineHost },
  // Floors under what --runs 200 reaches on every seed (labels collected bare in `check`), so a lifecycle path that
  // stops being reached fails the run. Each is the lowest share across seeds 1..12 less 3 binomial SD at that share,
  // rounded down (job_01MA7DCZGHT91640YPJAZBWTNT, after the TEAR-W13-FU `slowFirst` and `firstFails` with `outbox`
  // cases; held-out seeds 13..24 all above their floors); min..max over 1..12: commands waiting 96.5..100, evicted
  // 83..91.5, relaunched 82.5..90, hidden 75.5..85.5, zombie 39..50, launch read failed 36.5..46.5, launch read slow
  // 24.5..34, stale delivered 16.5..28, outbox read failed 16.5..25, made while the launch read 9.5..20. Stale on a
  // dead socket (4.5..17) dips under 5% on a seed and holds no floor.
  cover: {
    drained: 100,
    "commands waiting": 92,
    evicted: 75,
    relaunched: 74,
    hidden: 66,
    zombie: 28,
    "launch read failed": 26,
    "launch read slow": 15,
    "stale delivered": 8,
    "outbox read failed": 8,
    "made while the launch read": 3,
  },

  choices(w): Choice<Act>[] {
    if (w.step >= MAX_STEPS - 1) return [choice<Act>({ op: "drain" })];
    const s = w.snapshots.engine;
    const out: Choice<Act>[] = [];
    for (const thread of THREADS) {
      for (const title of TITLES) out.push(choice<Act>({ op: "rename", thread, title }, 2));
      out.push(choice<Act>({ op: "hubRename", thread, title: "H" }, 2));
    }
    if (s.open) {
      out.push(choice<Act>({ op: "tick" }, 4), choice<Act>({ op: "drop" }, 1));
      out.push(choice<Act>({ op: "zombie", mode: "swallow" }, 2), choice<Act>({ op: "zombie", mode: "applied" }, 2));
      if (s.queued > 0) out.push(choice<Act>({ op: "deliver", all: false }, 3), choice<Act>({ op: "deliver", all: true }, 5));
    }
    if (s.oldWaiting > 0) out.push(choice<Act>({ op: "stale" }, 3));
    out.push(choice<Act>({ op: "shown", visible: !s.shown }, 3), choice<Act>({ op: "online" }, 1));
    out.push(choice<Act>({ op: "hubUp", up: !s.hubUp }, 1));
    for (const ms of [OPEN_MS, 3_500, 50_000]) out.push(choice<Act>({ op: "advance", ms }, ms === OPEN_MS ? 3 : 2));
    out.push(choice<Act>({ op: "evict" }, 3), choice<Act>({ op: "restart", evict: false }, 3), choice<Act>({ op: "restart", evict: true }, 1));
    out.push(choice<Act>({ op: "firstFails" }, 1));
    // Appended last, so the pins taken before keep their trials.
    out.push(choice<Act>({ op: "slowFirst" }, 2), choice<Act>({ op: "firstFails", outbox: true }, 1));
    return out;
  },
  act(w, a) {
    w.hosts.engine.send(a);
  },
  reply(_w, _sent, reply) {
    const r = reply as Reply;
    if (!r) return;
    if (r.op === "stale") {
      if (!r.bleed) return;
      expect(r.bleed.after.digest, "no-stale-socket-bleed").toEqual(r.bleed.before.digest);
      expect(r.bleed.after.answers, "no-stale-socket-bleed").toEqual(r.bleed.before.answers);
      assert(r.bleed.after.socket === r.bleed.before.socket, "no-stale-socket-bleed", "a stale socket's frame or close moved the line");
      return;
    }
    const converged = r.evicted ? "eviction-recovery-converges" : "converged";
    assert(r.lost.length === 0, "no-stuck-pending", `commands made, not refused and never applied by the hub: ${r.lost.join(", ")}`);
    assert(r.unanswered.length === 0, "no-stuck-pending", `commands never answered: ${r.unanswered.join(", ")}`);
    assert(!r.engine.catching, converged, "still catching up after a drain");
    expect(r.engine.rev, converged).toEqual(r.hub.rev);
    expect(r.engine.digest, converged).toEqual(r.hub.digest);
    expect(r.reads, converged).toEqual(r.want);
  },
  check(w) {
    const s = w.snapshots.engine;
    assert(s.strangers.length === 0, "applied-once", `the hub applied ${s.strangers.join(", ")}, which the page never made`);
    assert(s.twice.length === 0, "applied-once", `commands applied twice: ${s.twice.join(", ")}`);
    w.collect(s.shown ? "shown" : "hidden");
    if (s.evictions > 0) w.collect("evicted");
    if (s.firstFailed > 0) w.collect("launch read failed");
    if (s.outboxFailed > 0) w.collect("outbox read failed");
    if (s.slowed > 0) w.collect("launch read slow");
    if (s.madeWhileSlow > 0) w.collect("made while the launch read");
    if (s.zombies > 0) w.collect("zombie");
    if (s.slowZombies > 0) w.collect("drained from a slow zombie");
    if (s.stales > 0) w.collect("stale delivered");
    if (s.bleedChecks > 0) w.collect("stale on a dead socket");
    if (s.restarts > 0) w.collect("relaunched");
    if (s.waiting > 0) w.collect("commands waiting");
    if (s.drained) w.collect("drained");
  },
});
