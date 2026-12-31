// The line to the hub: one WebSocket, the hello, messages read in the order
// they came, and dialling again when it drops, with a growing wait, or at
// once when the device comes back online or the page is shown again. A line
// still said open when the page is shown again, or when its timers find they
// were frozen, is checked at once: a socket a sleep left half-open (iOS over
// Tailscale) is found out in seconds, not at the keepalive's dead time. Bytes
// still leaving (a large upload on a slow link) count as the line being alive.
// A message is read and handed on in the task that brought it (`decodeSync`):
// nothing waits on anything else, so frames keep the order they came in.

import { encode, decodeSync, LineError } from "./wire.js";
import type { Read } from "./wire.js";
import type { ClientFrame, HubFrame } from "./frames.js";
import type { Activity } from "./relay.js";

/** Now in milliseconds since 1970, to the microsecond where the platform has it. The same clock in a page and its worker. */
export const clock = () => (typeof performance !== "undefined" ? performance.timeOrigin + performance.now() : Date.now());

export type LineState = "offline" | "dialling" | "open" | "stopped";

export interface LineOptions {
  url: string;
  /**
   * What to send first on a new connection: the hello (unless the socket said it already), then anything else (a frame, or one already encoded). `moved`:
   * the line moved onto it while open (`swap`), rather than dialled it after a drop.
   */
  greet(moved: boolean): Array<ClientFrame | Uint8Array<ArrayBuffer>>;
  /**
   * Settles which device the hello on a socket just opened says it is, before the line is open: a promise where that
   * takes a word with the hub or the browser (`Credentials.authorise`), and null where there is nothing to settle. One
   * that fails has the line dialled again.
   */
  authorise?(ws: WebSocket): Promise<void> | null;
  /** The hub refused this socket's hello before it was welcomed: whether the device has another way to say who it is. */
  refused?(ws: WebSocket): boolean;
  /** A frame from the hub, in the order they came. */
  frame(frame: HubFrame, size: { wire: number; json: number; heard: number; readMs: number }): void;
  /** The state of the line changed. `why` says why it closed, if it did. */
  state?(state: LineState, why?: string): void;
  /** The WebSocket to use. The global one by default. */
  socket?: typeof WebSocket;
  /** The first wait before dialling again, and the longest. */
  waitFirst?: number;
  waitMost?: number;
  /** Silence after which an idle client sends a ping, and takes the line as dead. */
  pingAfter?: number;
  deadAfter?: number;
  /** A dial not open by then is given up and dialled again. */
  dialMost?: number;
  /**
   * How long a ping sent to check a line said open (the page shown again, the device back online, the timers found
   * frozen) waits for any answer before the line is taken as dead and dialled again. 4 s by default; 6 s when a dial
   * is given longer than 10 s: through a relay, and with several ways raced (the engine lengthens `dialMost` then).
   * A phone's radio, asleep a moment ago, may take a few seconds to carry the first answer. Left out, it grows with the
   * round trip measured, to `PROBE_WAIT_MOST`.
   */
  probeMost?: number;
  /** The longest wait between dials while the hub swaps its binary (a `bye` with why `updating`), until it welcomes again. */
  waitUpdating?: number;
  /** The hub said the token is no paired device's: no more dialling. */
  signedOut?(reason: string): void;
  /** Whether the device says it has a network (`navigator.onLine`, taken as yes where it does not say). */
  onLine?(): boolean;
  /** A round trip to the hub was measured (`Line.srttMs`, `Line.rttVarMs` count it already): `sample`, in milliseconds. */
  rtt?(sample: number): void;
}

/** Silence after which a line is dead, unless told otherwise. */
export const DEAD_AFTER = 45_000;
/** The longest a line whose round trips are slow is given: silent before it is dead, and to answer a check. */
export const DEAD_AFTER_MOST = 90_000;
export const PROBE_WAIT_MOST = 15_000;
/** The round trip from which `deadAfter` grows. */
const DEAD_GROWS_FROM = 500;
/** How many pings not answered yet are remembered. */
const PINGS_OUT_MOST = 16;

const clamp = (least: number, most: number, v: number) => Math.min(most, Math.max(least, v));

/**
 * Why a line is nudged (`Line.nudge`). A `wake` (the page shown, its timers found frozen) leaves a dial begun a moment
 * ago to finish. `online` (the device has a network again) begins again a dial begun while it had none, which cannot
 * open; one begun since is left to finish as on a wake. `chosen` (the person chose a way) begins any dial again: the
 * next one races what they chose. `gentle` (the app in front again after something lay over it a moment, never put
 * away) is a wake that takes no open line for dead before it was asked: however long silent, it is pinged first.
 * `back` (the OS woke the app in the back to fetch: a push, a refresh) is `online` for a line that is not open and
 * `gentle` for one that is, save that a page that was suspended finds that out by its own timers (`keepAlive`) and dials
 * a line dead by then at once: the little time the OS gives is not spent waiting on a socket that cannot answer.
 */
export type Nudge = "wake" | "online" | "chosen" | "gentle" | "back";

/**
 * After the hub closes a line for breaking the frames (a `bye` with why `protocol`), the least wait before dialling
 * again; each such close in a row doubles it, to `waitMost`. A line that broke them once will break them again: a
 * welcome alone does not end the wait, so a device never dials, is welcomed and is closed four times a second.
 */
export const PROTOCOL_WAIT_FIRST = 2_000;
/** How long a welcomed line stays up before a `protocol` close is let go of, and dials are quick again. */
export const PROTOCOL_STABLE = 5_000;

/** Whether this device says it has a network: yes where it does not say. */
const deviceOnLine = () => (globalThis as { navigator?: { onLine?: boolean } }).navigator?.onLine !== false;

export class Line {
  private ws: WebSocket | null = null;
  private wait: number;
  private redial: ReturnType<typeof setTimeout> | null = null;
  private keep: ReturnType<typeof setInterval> | null = null;
  private dialTimer: ReturnType<typeof setTimeout> | null = null;
  /** A ping is out to check the line: unanswered by then, the line is dialled again. Anything heard ends it. */
  private probeTimer: ReturnType<typeof setTimeout> | null = null;
  /** The ping out is a `gentle` check's: the keepalive's own check of a frozen page leaves it to decide. */
  private gentleProbe = false;
  /** When the dial on its way began: a wake right after it leaves it to finish. */
  private dialledAt = 0;
  /** The dial on its way began while the device said it had no network: `online` begins it again, however young. */
  private dialledOffline = false;
  /** When the keepalive last ran: a tick long after it means the page was frozen (put away on iOS). */
  private lastTick = 0;
  /** Bytes waiting to go out at the keepalive's last tick, and when fewer were seen than the tick before (bytes left). */
  private lastBuffered = 0;
  private movedAt = 0;
  private heard = 0;
  private sent = 0;
  /**
   * This line's welcome said `binary_bytes` (the engine says so, and unsays it for each new line): a binary message
   * from the hub is read; until then, or on a line that did not say it, one closes the line.
   */
  takesBytes = false;
  private pings = 0;
  /** When each of this line's own pings not answered yet went, by its number; and when its hello did, until its welcome. */
  private pingsOut = new Map<number, number>();
  private helloAt: number | null = null;
  /** The smoothed round trip and how far it varies (RFC 6298), and when the last was measured. */
  private srtt: number | null = null;
  private rttVar = 0;
  private measuredAt = 0;
  /** A round trip was measured on the connection open now: until then the figures are the last connection's. */
  private measured = false;
  /**
   * Measure at least this often while the line is open, however much is heard on it (0: only as the keepalive's pings
   * and the hello are answered, which a busy line hardly ever sends).
   */
  measureEvery = 0;
  /** Messages waiting to be read behind the one being read (`deliver`), and whether one is. */
  private inbox: Array<() => void> = [];
  private reading = false;
  private current: LineState = "offline";
  private stoppedFor: string | null = null;
  /** The hub said it is updating: dials come quickly, at most `waitUpdating` apart, until a welcome. */
  private swapping = false;
  /** The least wait while the hub keeps closing lines for breaking the frames (`PROTOCOL_WAIT_FIRST`); 0 when it is not. */
  private protocolWait = 0;
  /** When this line was welcomed; 0 before, and once it is gone. */
  private welcomedAt = 0;
  /** This line's `bye` said `protocol` already: its close does not count again. */
  private saidProtocol = false;
  /** This side is closing the line on purpose (`restart`, `stop`), while it says so. */
  private purposeful = false;
  readonly opts: Required<Omit<LineOptions, "state" | "socket" | "signedOut" | "probeMost" | "onLine" | "rtt" | "authorise" | "refused">> &
    Pick<LineOptions, "state" | "socket" | "signedOut" | "probeMost" | "onLine" | "rtt" | "authorise" | "refused">;

  constructor(opts: LineOptions) {
    const set = Object.fromEntries(Object.entries(opts).filter(([, v]) => v !== undefined)) as LineOptions;
    this.opts = { waitFirst: 250, waitMost: 30_000, waitUpdating: 500, pingAfter: 25_000, deadAfter: DEAD_AFTER, dialMost: 10_000, ...set };
    this.wait = this.opts.waitFirst;
  }

  get state(): LineState {
    return this.current;
  }

  /**
   * How long a check waits for an answer: as told, else 4 s, or 6 s when a dial is given longer than 10 s (a relay, or
   * ways raced under `MultiLine`: the engine lengthens `dialMost` once it races them, so this is read late), and as much
   * longer as the round trips measured are slow.
   */
  get probeWait(): number {
    if (this.opts.probeMost !== undefined) return this.opts.probeMost;
    const base = this.opts.dialMost > 10_000 ? 6_000 : 4_000;
    return this.srtt === null ? base : clamp(base, PROBE_WAIT_MOST, Math.round(this.srtt * 4 + this.rttVar * 2));
  }

  /** Silence after which the line is dead: as told, else `DEAD_AFTER`, and longer where round trips are slow. */
  get deadAfter(): number {
    const told = this.opts.deadAfter;
    if (told !== DEAD_AFTER || this.srtt === null) return told;
    return clamp(told, DEAD_AFTER_MOST, Math.round(told + (this.srtt - DEAD_GROWS_FROM) * 60));
  }

  /** The smoothed round trip to the hub, in milliseconds; null before one was measured. After a drop, the last line's until the next is welcomed. */
  get srttMs(): number | null {
    return this.srtt;
  }

  /** How far round trips vary (RFC 6298 `RTTVAR`), in milliseconds; null before one was measured. */
  get rttVarMs(): number | null {
    return this.srtt === null ? null : this.rttVar;
  }

  /** The smoothed round trip of the line open now, in milliseconds; null while none is, or before one was measured on it. */
  get rttMs(): number | null {
    return this.open && this.measured ? this.srtt : null;
  }

  /**
   * A ping sent at `sentAt` (or the hello) was answered at `at`. The first on a connection starts the figures afresh: it
   * may go another way than the last one did. One the page slept through says nothing of the line, and is left out.
   */
  private sample(sentAt: number, at: number) {
    const ms = at - sentAt;
    if (ms < 0 || ms > DEAD_AFTER_MOST || at - this.lastTick > this.tickEvery * 2 + 1_000) return;
    if (this.srtt === null || !this.measured) {
      this.srtt = ms;
      this.rttVar = ms / 2;
    } else {
      this.rttVar = 0.75 * this.rttVar + 0.25 * Math.abs(this.srtt - ms);
      this.srtt = 0.875 * this.srtt + 0.125 * ms;
    }
    this.measured = true;
    this.measuredAt = at;
    this.opts.rtt?.(ms);
  }

  /** A frame came at `at`: whether it answers this line's hello or one of its own pings (any other `pong` is not its to time). */
  private timed(frame: HubFrame, at: number) {
    if (frame.t === "welcome") {
      const sentAt = this.helloAt;
      this.helloAt = null;
      if (sentAt !== null) this.sample(sentAt, at);
      return;
    }
    if (frame.t !== "pong") return;
    const sentAt = this.pingsOut.get(frame.n);
    if (sentAt === undefined) return;
    // The hub answers in order: one sent before it is never answered now.
    for (const n of [...this.pingsOut.keys()]) if (n <= frame.n) this.pingsOut.delete(n);
    this.sample(sentAt, at);
  }

  /** Sends a ping of this line's own, to be timed. */
  private ping(ws: WebSocket): boolean {
    const n = ++this.pings;
    const at = Date.now();
    if (!this.sendOn(ws, { t: "ping", n })) return false;
    this.pingsOut.set(n, at);
    if (this.pingsOut.size > PINGS_OUT_MOST) this.pingsOut.delete(this.pingsOut.keys().next().value!);
    return true;
  }

  private set(state: LineState, why?: string) {
    if (state === this.current && why === undefined) return;
    this.current = state;
    this.opts.state?.(state, why);
  }

  /** Dial, unless a line is up or being dialled. */
  dial(): void {
    if (this.stoppedFor !== null || this.ws) return;
    if (this.redial) {
      clearTimeout(this.redial);
      this.redial = null;
    }
    const Socket = this.opts.socket ?? WebSocket;
    let ws: WebSocket;
    try {
      ws = new Socket(this.opts.url);
    } catch (e) {
      this.dropped(`the address could not be dialled: ${(e as Error).message}`);
      return;
    }
    ws.binaryType = "arraybuffer";
    this.ws = ws;
    this.dialledAt = Date.now();
    this.dialledOffline = !(this.opts.onLine ?? deviceOnLine)();
    this.set("dialling");
    // A dial can hang with no answer and no close (a line dropped before the
    // upgrade, a network that swallows packets): give it up and dial again.
    this.dialTimer = setTimeout(() => {
      this.dialTimer = null;
      if (this.ws === ws && this.current !== "open") this.close(ws, "the hub did not answer the dial");
    }, this.opts.dialMost);
    ws.onopen = () => {
      if (this.ws !== ws) return;
      const settled = () => {
        if (this.ws !== ws) return;
        this.stopDialTimer();
        this.opened(ws);
      };
      // Still a dial until then, and given no longer than one.
      const settling = this.opts.authorise?.(ws);
      if (settling) settling.then(settled, (e: unknown) => this.close(ws, e instanceof Error ? e.message : "the device could not be told"));
      else settled();
    };
    this.wire(ws);
  }

  /** The line is open on `ws` (dialled, or `moved` onto it): the hello goes first, then the pings. */
  private opened(ws: WebSocket, moved = false) {
    this.heard = this.sent = this.measuredAt = this.lastTick = Date.now();
    this.pingsOut.clear();
    this.measured = false;
    // Another way: nothing the last one took says anything of it.
    if (moved) this.srtt = null;
    this.set("open");
    this.helloAt = null;
    const frames = this.opts.greet(moved);
    // Greeting it, this side let the line go (`restart`).
    if (this.ws !== ws) return;
    for (const frame of frames) {
      if (!(frame instanceof Uint8Array) && frame.t === "hello") this.helloAt = Date.now();
      this.sendOn(ws, frame);
    }
    // Its hello went before the line was open (`RelaySocket.saidEarly`), so the welcome times nothing: a ping does.
    if (this.helloAt === null && (ws as { saidEarly?: unknown }).saidEarly) this.ping(ws);
    this.keepAlive();
  }

  /**
   * Moves the line to another connection to the same hub, already open
   * (a better way, `multiline.ts`), without going offline: the hello goes
   * on the new one and the old one is closed with no redial. Whatever the
   * old one still sends is dropped; frames read before it are applied in
   * order. Returns whether it moved: only an open line moves. The line
   * stays `open` throughout, and says no reason: it did not close.
   */
  swap(ws: WebSocket): boolean {
    const old = this.ws;
    if (this.stoppedFor !== null || !old || this.current !== "open" || ws.readyState !== 1) return false;
    old.onmessage = null;
    old.onclose = null;
    old.onerror = null;
    if ("onactivity" in old) (old as Activity).onactivity = null;
    this.stopProbe();
    // The new one was not welcomed yet.
    this.settle();
    this.welcomedAt = 0;
    this.ws = ws;
    ws.binaryType = "arraybuffer";
    this.wire(ws);
    try {
      old.close(1000, "moved to another way to the hub");
    } catch {
      /* already closed */
    }
    this.opened(ws, true);
    return true;
  }

  /**
   * Reads a message now, unless one is being read already (a socket that answers within `send`, while a frame is
   * handled): then it waits its turn behind it, in the same task. Frames keep the order they came in either way.
   */
  private deliver(read: () => void) {
    this.inbox.push(read);
    if (this.reading) return;
    this.reading = true;
    try {
      for (let next = this.inbox.shift(); next; next = this.inbox.shift()) next();
    } finally {
      this.reading = false;
    }
  }

  /** What `ws` hears is the line's while it is the line's socket. */
  private wire(ws: WebSocket) {
    // A socket through the relay (or end to end) hears a long message a piece at a time, each opened as it comes: the
    // hub is there while it comes in (its answer to a ping waits behind it), so the line is not dropped meanwhile.
    if ("onactivity" in ws) {
      (ws as Activity).onactivity = () => {
        if (this.ws !== ws) return;
        this.heard = Date.now();
        this.stopProbe();
      };
    }
    ws.onmessage = (event: MessageEvent) => {
      if (this.ws !== ws) return;
      const at = (this.heard = Date.now());
      this.stopProbe();
      const heard = clock();
      const data = event.data;
      if (typeof data === "string") {
        this.close(ws, "the hub sent text");
        return;
      }
      this.deliver(() => {
        if (this.ws !== ws) return;
        const t0 = clock();
        let read: Read;
        try {
          read = decodeSync(data as ArrayBuffer, undefined, this.takesBytes);
        } catch (e) {
          if (e instanceof LineError) {
            this.close(ws, e.message);
            return;
          }
          throw e;
        }
        this.timed(read.frame, at);
        this.opts.frame(read.frame, { wire: read.wire, json: read.json, heard, readMs: clock() - t0 });
      });
    };
    ws.onclose = (event: CloseEvent) => {
      if (this.ws !== ws) return;
      // 4001: the token is no paired device's. The `bye` before it says the
      // same; a close is read even when that frame was not.
      if (event.code === 4001) {
        this.bye("token", event.reason || "the device is not paired");
        return;
      }
      // 1002: the hub closed it for breaking the frames; read as its `bye` when that frame was not.
      if (event.code === 1002 && !this.saidProtocol) this.bye("protocol", event.reason || "protocol error");
      this.dropped(event.reason || `closed (${event.code})`);
    };
    ws.onerror = () => {
      /* onclose follows */
    };
  }

  /** The line is open and a frame can go now. */
  get open(): boolean {
    return this.ws !== null && this.current === "open";
  }

  /** The socket the line is on now, open or dialling. */
  get socket(): WebSocket | null {
    return this.ws;
  }

  /** Sends a frame if the line is open. Returns whether it went. */
  send(frame: ClientFrame): boolean {
    if (!this.ws || this.current !== "open") return false;
    return this.sendOn(this.ws, frame);
  }

  /** Sends a frame already encoded (`encode`), if the line is open. Returns whether it went. */
  sendEncoded(bytes: Uint8Array<ArrayBuffer>): boolean {
    if (!this.ws || this.current !== "open") return false;
    return this.sendOn(this.ws, bytes);
  }

  private sendOn(ws: WebSocket, frame: ClientFrame | Uint8Array<ArrayBuffer>): boolean {
    try {
      ws.send(frame instanceof Uint8Array ? frame : encode(frame));
      this.sent = Date.now();
      return true;
    } catch {
      return false;
    }
  }

  /** The hub said hello back: the next drop starts the wait afresh. */
  welcomed(): void {
    this.welcomedAt = Date.now();
    this.saidProtocol = false;
    this.wait = Math.max(this.opts.waitFirst, this.protocolWait);
    this.swapping = false;
  }

  /** A line welcomed long enough ago (`PROTOCOL_STABLE`) ends the wait a `protocol` close began. */
  private settle(): void {
    if (this.protocolWait === 0 || this.welcomedAt === 0 || Date.now() - this.welcomedAt < PROTOCOL_STABLE) return;
    this.protocolWait = 0;
    this.wait = this.opts.waitFirst;
  }

  /** The least wait before the next dial, while a `protocol` close holds one (tests and diagnostics). */
  get protocolBackoff(): number {
    return this.protocolWait;
  }

  /** The hub is swapping its binary: dialling again in quick steps until it is back. */
  get updating(): boolean {
    return this.swapping;
  }

  /**
   * The line is being closed on purpose by this side (`restart`, `stop`), not dropped by its way: true only while
   * the state that close brings is said.
   */
  get closingOnPurpose(): boolean {
    return this.purposeful;
  }

  /** The hub said it updates and is not back in time: the quick steps end, and the wait grows again as after any drop. */
  endUpdating(): void {
    this.swapping = false;
  }

  /** Closes this connection and dials again after the wait. */
  restart(why: string): void {
    if (!this.ws) return;
    this.purposeful = true;
    try {
      this.close(this.ws, why);
    } finally {
      this.purposeful = false;
    }
  }

  /**
   * Dial now: the device is online again, the page was shown, or the person chose a way (`Nudge`). A dial still
   * hanging is begun again, unless it began a moment ago (a burst of wakes, or a wake's own redial, would only throw it
   * away), and was not begun with no network when the device is back `online`, nor nudged by a way `chosen`. A line
   * said open is checked (`check`): one that cannot be open is dialled again at once; its wait after a drop is left as
   * it was.
   */
  nudge(why: Nudge = "wake"): void {
    if (this.stoppedFor !== null) return;
    const ws = this.ws;
    if (ws && this.current === "open") {
      this.check(ws, why === "gentle" || why === "back");
      if (why === "back") this.gentleProbe = false;
      return;
    }
    this.settle();
    this.wait = Math.max(this.opts.waitFirst, this.protocolWait);
    const young = Date.now() - this.dialledAt < this.probeWait;
    const doomed = why === "chosen" || ((why === "online" || why === "back") && this.dialledOffline);
    if (ws && this.current === "dialling" && young && !doomed) return;
    if (ws) {
      this.close(ws, "dialling again");
      if (this.redial) clearTimeout(this.redial);
      this.redial = null;
    }
    if (!this.ws) this.dial();
  }

  /**
   * The line is said open, but the page was away (hidden, frozen, offline): its socket may be one the sleep left
   * half-open, which says open and hears nothing. Closed for sure, or silent past the dead time with nothing going
   * out, it is dialled again at once; silent a moment, a ping goes, and with no answer in `probeWait` (and no bytes
   * leaving meanwhile) it is dialled again. Heard just now, it is left as it is. The bytes waiting are counted before
   * the ping goes: the ping's own leaving the socket is no sign of the line. `gentle` (the page never went away): a
   * socket still open is never dropped unasked, only once its ping goes unanswered.
   */
  private check(ws: WebSocket, gentle = false) {
    if (ws.readyState !== 1) {
      this.redialNow(ws, "the line closed while away");
      return;
    }
    const silent = Date.now() - this.heard;
    if (!gentle && silent >= this.deadAfter && buffered(ws) === 0) {
      this.redialNow(ws, "nothing heard while away");
      return;
    }
    if (silent <= 1_500 || this.probeTimer) return;
    const left = buffered(ws);
    if (!this.ping(ws)) {
      this.redialNow(ws, "the line could not send");
      return;
    }
    this.probe(ws, Math.min(this.probeWait, this.deadAfter), "the hub did not answer the wake check", left);
    this.gentleProbe = gentle;
  }

  /**
   * Waits `ms` for anything from the hub on `ws`. Nothing heard, the line is closed and dialled again at once, unless
   * bytes left the socket meanwhile: an upload still going out on a slow link, whose answer (and the ping's) waits
   * behind it, is waited on for another `ms`. A socket whose bytes sit unsent (one a sleep left half-open) is not.
   * `left` is what waited before the check's own ping went: only bytes that were there before it count.
   */
  private probe(ws: WebSocket, ms: number, why: string, left: number) {
    this.stopProbe();
    const fire = () => {
      this.probeTimer = null;
      if (this.ws !== ws || this.current !== "open") return;
      const now = buffered(ws);
      if (now < left) {
        left = now;
        this.probeTimer = setTimeout(fire, ms);
        return;
      }
      this.redialNow(ws, why);
    };
    this.probeTimer = setTimeout(fire, ms);
  }

  /** Closes `ws` and dials again now, not after the wait: the hub was there a moment ago, only this socket is dead. */
  private redialNow(ws: WebSocket, why: string) {
    this.close(ws, why);
    if (this.stoppedFor !== null || this.ws) return;
    if (this.redial) clearTimeout(this.redial);
    this.redial = null;
    this.wait = this.opts.waitFirst;
    this.dial();
  }

  /** The hub said goodbye. */
  bye(why: string, reason: string): void {
    if (why === "token") {
      // Never once welcomed: then the device itself was signed out, however it said who it is.
      const ws = this.ws;
      if (ws && this.welcomedAt === 0 && this.opts.refused?.(ws)) {
        this.redialNow(ws, "the hub did not take this device's proof");
        return;
      }
      this.stop(`the device is not paired: ${reason}`);
      this.opts.signedOut?.(reason);
      return;
    }
    if (why === "updating") {
      this.swapping = true;
      this.wait = Math.min(this.opts.waitFirst, this.opts.waitUpdating);
      return;
    }
    if (why === "stopping") this.wait = Math.max(this.wait, 2_000);
    if (why === "protocol") {
      if (this.saidProtocol) return;
      this.saidProtocol = true;
      // Begun afresh after a line that stayed up; doubled after one that did not.
      this.settle();
      this.protocolWait = this.protocolWait === 0 ? PROTOCOL_WAIT_FIRST : Math.min(this.protocolWait * 2, Math.max(this.opts.waitMost, PROTOCOL_WAIT_FIRST));
      this.wait = Math.max(this.wait, this.protocolWait);
      // This line is done: its welcome no longer counts toward letting the wait go.
      this.welcomedAt = 0;
    }
  }

  /** Dials again after `stop`: what stopped it was settled (a hub key the person chose to trust). */
  resume(): void {
    if (this.stoppedFor === null) return;
    this.stoppedFor = null;
    this.wait = this.opts.waitFirst;
    this.set("offline");
    this.dial();
  }

  /** No more dialling: the device must be paired again, or the client is done. */
  stop(why: string): void {
    this.stoppedFor = why;
    if (this.redial) clearTimeout(this.redial);
    this.redial = null;
    const ws = this.ws;
    this.ws = null;
    this.stopKeep();
    this.stopDialTimer();
    this.stopProbe();
    ws?.close(1000, why);
    this.purposeful = true;
    try {
      this.set("stopped", why);
    } finally {
      this.purposeful = false;
    }
  }

  private close(ws: WebSocket, why: string) {
    if (this.ws !== ws) return;
    try {
      ws.close(1000, why.slice(0, 120));
    } catch {
      /* already closed */
    }
    this.dropped(why);
  }

  private dropped(why: string) {
    this.settle();
    this.welcomedAt = 0;
    this.saidProtocol = false;
    this.ws = null;
    this.stopKeep();
    this.stopDialTimer();
    this.stopProbe();
    if (this.stoppedFor !== null) return;
    this.set("offline", why);
    // A growing wait, with some of it left to chance so many clients do
    // not all dial at the same moment.
    const wait = Math.max(this.wait * (0.75 + Math.random() * 0.5), this.protocolWait);
    this.wait = Math.max(Math.min(this.wait * 2, this.swapping ? this.opts.waitUpdating : this.opts.waitMost), this.protocolWait);
    this.redial = setTimeout(() => {
      this.redial = null;
      this.dial();
    }, wait);
  }

  /**
   * Every `min(2.5 s, pingAfter / 2)`: silent past `pingAfter` (and nothing sent), a ping; nothing heard and no bytes
   * gone out past `deadAfter` (and no check out), the line is dropped. A tick that comes long after the last (more than two intervals
   * and a second) means the page was frozen, as iOS does to a page put away with no word: the line is checked then
   * as on a wake (`check`). Nothing measured for `measureEvery`, a ping goes however much is heard.
   */
  private keepAlive() {
    this.stopKeep();
    const every = this.tickEvery;
    this.lastTick = Date.now();
    this.lastBuffered = 0;
    this.movedAt = 0;
    this.keep = setInterval(() => {
      const ws = this.ws;
      if (!ws || this.current !== "open") return;
      const now = Date.now();
      const frozen = now - this.lastTick > every * 2 + 1_000;
      this.lastTick = now;
      // An answer from before the sleep may be read only now: it would be timed with the sleep in it.
      if (frozen) {
        this.pingsOut.clear();
        this.helloAt = null;
      }
      const waiting = buffered(ws);
      if (waiting < this.lastBuffered) this.movedAt = now;
      this.lastBuffered = waiting;
      if (frozen && !this.gentleProbe) {
        this.check(ws);
        return;
      }
      // A check out (`check`) decides for itself, waiting while bytes still leave.
      if (!this.probeTimer && now - Math.max(this.heard, this.movedAt) > this.deadAfter) {
        this.close(ws, "nothing heard from the hub");
        return;
      }
      const measure = this.measureEvery > 0 && this.welcomedAt !== 0 && this.pingsOut.size === 0 && now - this.measuredAt >= this.measureEvery;
      if ((measure || now - Math.max(this.heard, this.sent) > this.opts.pingAfter) && !this.ping(ws)) {
        this.close(ws, "the line could not send");
      }
    }, every);
  }

  /** How often the keepalive looks. */
  private get tickEvery(): number {
    return Math.min(2_500, this.opts.pingAfter / 2);
  }

  private stopProbe() {
    if (this.probeTimer) clearTimeout(this.probeTimer);
    this.probeTimer = null;
    this.gentleProbe = false;
  }

  private stopDialTimer() {
    if (this.dialTimer) clearTimeout(this.dialTimer);
    this.dialTimer = null;
  }

  private stopKeep() {
    if (this.keep) clearInterval(this.keep);
    this.keep = null;
  }
}

/** Bytes a socket holds still to send (none for a socket that does not say). */
function buffered(ws: WebSocket): number {
  return ws.bufferedAmount || 0;
}
