// What goes up through a pill.link relay, paced under what the relay may hold of a stream.
//
// The Cloudflare relay holds what a device sends past the hub's credit in memory, at most 1 MiB a stream, and closes
// the device's whole line (4029) past that (`pill/vendor/pill-link/docs/protocol.md`, "Relays on Cloudflare Durable
// Objects"). A device never sees that credit. So through a relay, every `cmd` and `get` the engine sends is counted at
// what the relay charges for it (`relayCost`) from when it goes until the hub answers it (the hub answers only once it
// has read all of it, and it reads a stream in order); one that does not fit waits its turn until answers free room:
// large ones in the order made, and a small one (a message typed, a read) ahead of the large ones it does not depend on
// (`subjectsOf`), so an upload waiting its turn does not hold up the chat. A message that could never fit is refused
// before it goes: sent, it would close the line, and a command kept on the device would be sent again on every line
// after, closing each.
//
// The hub reads a stream in order, so any answer says it has read everything sent before what it answers, too. And a
// command or read may be answered long after it was read (a transcription, a Memory answer: minutes). So while one
// waits its turn behind bytes held, the engine sends a read receipt: a `ping` the hub answers with a `pong` as it reads
// it, never counted (a few dozen bytes), at most one on its way. Its `pong` frees everything sent before it.

/** The size of one sealed fragment of a message (`pill_link/tunnel.ts`, `MAX_FRAGMENT`): what costs are counted at. */
const FRAGMENT = 16 * 1024;
/** What each fragment costs the relay past its bytes: its kind byte, its 16-byte tag, and a flat 128 per frame. */
const FRAME_COST = 1 + 16 + 128;

/**
 * What the relay charges its buffer for the stream for one message of `messageBytes` (as `wire.encode` makes it),
 * sealed in fragments of `fragment` bytes (version 1's 16 KiB unless said: the most frames, so never too little).
 */
export function relayCost(messageBytes: number, fragment: number = FRAGMENT): number {
  return messageBytes + Math.ceil(messageBytes / Math.max(FRAGMENT, fragment)) * FRAME_COST;
}

/**
 * The most a line has on its way up through a relay, unanswered, as the relay counts it (`relayCost`). It leaves the
 * relay a quarter of its 1 MiB for what is never counted (hellos, opens, pings: a few hundred bytes each).
 */
export const RELAY_IN_FLIGHT = 768 * 1024;

/**
 * The most one message may cost the relay, and the most in flight when one larger than `RELAY_IN_FLIGHT` or a small one
 * goes beside what is: 1 MiB less a 64 KiB window for what is never counted. A larger message is refused before it goes.
 */
export const RELAY_MESSAGE_MOST = 960 * 1024;

/**
 * Through a relay that agreed fragments past 16 KiB (`PLK2`; pill.link from its 256 KiB frames on), which holds 4 MiB
 * a stream: the same quarter left for what is never counted, and the same margin under it for one message alone.
 */
export const RELAY_IN_FLIGHT_WIDE = 3 * 1024 * 1024;
export const RELAY_MESSAGE_MOST_WIDE = 4 * 1024 * 1024 - 256 * 1024;

/**
 * Through a relay that agreed 512 KiB fragments (`PLK2`; pill.link from its 512 KiB frames on), which holds 8 MiB a
 * stream: the same quarter left for what is never counted, and the same margin under it for one message alone. Its
 * costs are counted at the fragment agreed (`Pacer.fragment`), as the relay seals them.
 */
export const RELAY_IN_FLIGHT_512 = 6 * 1024 * 1024;
export const RELAY_MESSAGE_MOST_512 = 8 * 1024 * 1024 - 256 * 1024;

/** The fragment past which a line through a relay is wide (`RELAY_IN_FLIGHT_WIDE`): version 1's. */
export const NARROW_FRAGMENT = 16 * 1024;

/** The fragment from which a line through a relay is the widest (`RELAY_IN_FLIGHT_512`). */
export const WIDEST_FRAGMENT = 512 * 1024;

/**
 * A frame this small (a message typed, a rename, a read) may also go into what `RELAY_MESSAGE_MOST` leaves past
 * `RELAY_IN_FLIGHT`, so a long transcription or an upload's piece waiting for its answer does not hold up the chat.
 */
export const RELAY_SMALL = 16 * 1024;

/** What a command or a read carries past its base64: its name, id and other arguments. Enough for a file's name. */
export const ENVELOPE = 2 * 1024;

/** What `bytes` of a file cost the relay as base64 inside one command or read (`ENVELOPE` for the rest of it). */
export function base64Cost(bytes: number): number {
  return relayCost(4 * Math.ceil(bytes / 3) + ENVELOPE);
}

/** The most bytes of a file one message may carry as base64 through a relay, its cost at most `most`. */
export function base64Most(most: number = RELAY_MESSAGE_MOST): number {
  let lo = 0;
  let hi = most;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (base64Cost(mid) <= most) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** The words a refusal says for a message too large to cross a relay. Read by the app (`plainError`) as said here. */
export const TOO_LARGE_FOR_RELAY = "too large to send through the pill.link relay";

/**
 * Where a read receipt's number starts (`Pacer.receipt`), kept apart from the keepalive pings a line sends of its own
 * (`line.ts`: 1, 2, 3 …), so a keepalive's `pong` never frees what a receipt's would.
 */
export const RECEIPT_FROM = 2 ** 40;

/**
 * How many small frames may pass one large frame that waits its turn. Past this (or `messageMost - most` bytes of them)
 * they wait until it has gone, so a steady run of small ones never starves it.
 */
export const OVERTAKE_MOST = 64;

/** The longest text in a command's arguments that may name something (an id, a slug); longer is content, but for a path. */
const NAME_MOST = 128;

/** Arguments that name something however long they are: a path, a slug, what is moved and where. */
const PATHS: ReadonlySet<string> = new Set(["path", "paths", "slug", "target", "from", "to"]);

/** A long name as a subject: its length and both its ends. Two that differ may be taken for one, never one for two. */
const longName = (text: string) => `${text.length} ${text.slice(0, NAME_MOST / 2)} ${text.slice(-NAME_MOST / 2)}`;

const NOTHING: ReadonlySet<string> = new Set();

/**
 * What a frame's place among the others depends on: two that share a subject go in the order made. The hub carries out
 * a line's commands in that order, so a command's are its name (two edits of the settings), the rows it expects as
 * they were (`expect`), and every short text and every path in its arguments (the thread, the page, the upload it is
 * about): the last, small piece of an upload never passes the pieces before it, nor a short message a long one in the
 * same thread. Two that only name the same project are taken for tied too: that costs a wait, where the reverse would
 * cost their order.
 *
 * The hub answers most reads in tasks of their own, in no order with anything, so a read has no subject but for three
 * kinds whose order counts. A recording's pieces share its `id`. And all that is asked of one terminal (its `node` and
 * `terminal_id`) goes in the order made: the hub takes typing, a resize and an unsubscribe as they come, and a piece of
 * typing that comes after a later one is dropped as written already, with no error. So is a person's input on the desktop a
 * thread drives (`cua_input`). What is not a `Paced` frame has none.
 */
export function subjectsOf(item: unknown): ReadonlySet<string> {
  const frame = (item as { frame?: Record<string, unknown> } | null | undefined)?.frame;
  if (frame?.t === "get") {
    if (typeof frame.terminal_id === "string") return new Set([`terminal ${String(frame.node ?? "")}/${frame.terminal_id}`]);
    if (frame.what === "cua_input") return new Set([`desktop ${String(frame.thread)}`]);
    return typeof frame.id === "string" ? new Set([`get ${frame.id}`]) : NOTHING;
  }
  if (frame?.t !== "cmd") return NOTHING;
  const out = new Set([`name ${String(frame.name)}`]);
  if (Array.isArray(frame.expect)) {
    for (const e of frame.expect as Array<{ row?: { id?: unknown } } | null>) if (typeof e?.row?.id === "string") out.add(`cmd ${e.row.id}`);
  }
  /** What is left to look at, each with the argument it is in (a list's own name for what is in it). */
  const left: Array<[string, unknown]> = [["", frame.args]];
  while (left.length) {
    const [key, v] = left.pop()!;
    if (typeof v === "string") {
      if (v && v.length <= NAME_MOST) out.add(`cmd ${v}`);
      else if (v && PATHS.has(key)) out.add(`long ${longName(v)}`);
    } else if (Array.isArray(v)) {
      for (const inner of v) left.push([key, inner]);
    } else if (v && typeof v === "object" && !ArrayBuffer.isView(v)) {
      for (const [k, inner] of Object.entries(v)) left.push([k, inner]);
    }
  }
  return out;
}

/** A frame waiting its turn. */
export interface Turn<T> {
  key: string;
  cost: number;
  /** What the caller keeps with it: the frame, and what sending it again takes. */
  item: T;
}

/** A turn in its lane: its place among all offered, and its subjects once something small was offered behind it. */
interface Queued<T> {
  turn: Turn<T>;
  n: number;
  subjects?: ReadonlySet<string>;
}

/**
 * Bytes in flight through a relay, at most `most` at once, keyed by what answers them (a command's id, a read's
 * request). What waits does so in two lanes, each in the order offered. Small ones (at most `small`) go first, into what
 * is held up to `messageMost`; the rest go while what is held stays within `most`, or, for one larger than `most` (and
 * at most `messageMost`), once it fits `messageMost` with what is held. A small one that shares a subject (`subjectsOf`)
 * with one waiting among the large waits behind it, in their lane. At most `OVERTAKE_MOST` small ones, or
 * `messageMost - most` bytes of them, pass a large one that waits first in its lane; then they wait for it to go. None
 * large ever passes a small one offered before it. An answer frees what it answers and everything sent before it (sent,
 * not offered: a small one that passed a large one was read before it); while one waits, a read receipt (`receipt`)
 * frees what the hub has read without waiting for its answers. Off (a direct line), everything goes at once and nothing
 * is held.
 */
export class Pacer<T> {
  /** What is held, by key: its cost, and the place it went in on the line (`sentN`). */
  private held = new Map<string, { cost: number; at: number }>();
  private bytes = 0;
  /** Small frames waiting, and the rest (with the small ones tied to one of them): each in the order offered. */
  private quick: Array<Queued<T>> = [];
  private bulk: Array<Queued<T>> = [];
  /** How many were offered: a turn's place among them. */
  private offeredN = 0;
  /** What passed the first of `bulk` since it came to be first: how many small frames, and their cost. */
  private passed = { n: 0, cost: 0 };
  /** How many have gone on the line, in order: a frame's place among them says what an answer after it covers. */
  private sentN = 0;
  /** The last read receipt's number (`RECEIPT_FROM` up, never reused). */
  private receiptN = RECEIPT_FROM;
  /** The read receipt on its way: its number, and how many had gone before it. */
  private receiptOut: { n: number; at: number } | null = null;
  /** Whether frames are paced: the line is through a relay. */
  on = false;
  /**
   * The fragment a message's cost is counted at (`relayCost`): the one agreed on a line through a relay that agreed
   * `WIDEST_FRAGMENT` or more, else version 1's, as ever.
   */
  fragment = NARROW_FRAGMENT;

  /** The bounds of a narrow line (`reset` with `wide` false). */
  private readonly narrow: { most: number; messageMost: number };

  constructor(
    /**
     * Sends a turn whose room came: false when it could not go (the line closed), `"dropped"` when it is not to go any
     * more. Nothing is held for either.
     */
    private readonly go: (turn: Turn<T>) => boolean | "dropped",
    public most: number = RELAY_IN_FLIGHT,
    public messageMost: number = RELAY_MESSAGE_MOST,
    readonly small: number = RELAY_SMALL,
    /** What a turn's place depends on (`subjectsOf`). */
    private readonly subjects: (item: T) => ReadonlySet<string> = subjectsOf,
  ) {
    this.narrow = { most, messageMost };
  }

  /** The bytes held now. */
  get inFlight(): number {
    return this.bytes;
  }

  /** How many wait their turn. */
  get waiting(): number {
    return this.quick.length + this.bulk.length;
  }

  /** Whether a message of `cost` can never go through the relay. */
  tooLarge(cost: number): boolean {
    return this.on && cost > this.messageMost;
  }

  /**
   * Offers a frame of `cost`, answered under `key`: `"go"` when it may be sent now (its bytes held until `answered`),
   * `"wait"` when it waits its turn (`go` sends it once there is room), `"too_large"` when it can never go. Off, `"go"`
   * and nothing is held. A small one may go while large ones wait.
   */
  offer(key: string, cost: number, item: T): "go" | "wait" | "too_large" {
    if (!this.on) return "go";
    if (cost > this.messageMost) return "too_large";
    const q: Queued<T> = { turn: { key, cost, item }, n: ++this.offeredN };
    const lane = cost <= this.small && !this.tied(q) ? this.quick : this.bulk;
    lane.push(q);
    // What waited before it did not fit (or could not go): only it can be the one to go now.
    if (this.nextLane() !== lane || lane[0] !== q) return "wait";
    this.take(lane);
    return "go";
  }

  /**
   * The hub answered `key`: it has read it, and everything sent before it on this line (it reads a stream in order).
   * Their bytes are let go, and what waits goes as room allows.
   */
  answered(key: string): void {
    const h = this.held.get(key);
    if (h === undefined) return;
    this.release(h.at);
  }

  /** `key` never went (the line closed as it was sent): its bytes alone are let go. */
  unsent(key: string): void {
    const h = this.held.get(key);
    if (h === undefined) return;
    this.held.delete(key);
    this.bytes -= h.cost;
  }

  /** `key`, still waiting its turn, is not to go any more: whether it was waiting. What it held back goes as room allows. */
  withdraw(key: string): boolean {
    for (const lane of [this.quick, this.bulk]) {
      const at = lane.findIndex((q) => q.turn.key === key);
      if (at < 0) continue;
      lane.splice(at, 1);
      if (lane === this.bulk && at === 0) this.passed = { n: 0, cost: 0 };
      this.next();
      return true;
    }
    return false;
  }

  /**
   * A read receipt to send now, its number, or `null` when none is due. One is due when a frame waits its turn behind
   * bytes held and no receipt is on its way: sent after everything that went, its `pong` (`receipted`) frees all of
   * it about a round trip after the hub reads it, not once the hub answers it.
   */
  receipt(): number | null {
    if (!this.on || !this.waiting || this.bytes === 0 || this.receiptOut) return null;
    this.receiptOut = { n: ++this.receiptN, at: this.sentN };
    return this.receiptN;
  }

  /** A `pong` came for `n`: when it is the receipt on its way, everything sent before it is let go. */
  receipted(n: number): void {
    const out = this.receiptOut;
    if (!out || out.n !== n) return;
    this.receiptOut = null;
    this.release(out.at);
  }

  /**
   * A new line, or none: nothing is held, nothing waits. What waited is given back, in order. `fragment`: what the line's
   * relay agreed a frame carries. `WIDEST_FRAGMENT` or more: it holds 8 MiB a stream (`RELAY_IN_FLIGHT_512`), and
   * costs are counted at that fragment; past `NARROW_FRAGMENT` (or `true`): 4 MiB (`RELAY_IN_FLIGHT_WIDE`); else the
   * bounds it was made with.
   */
  reset(on: boolean, fragment: number | boolean = 0): Array<Turn<T>> {
    const f = fragment === true ? NARROW_FRAGMENT + 1 : fragment === false ? 0 : fragment;
    const widest = f >= WIDEST_FRAGMENT;
    const wide = f > NARROW_FRAGMENT;
    this.on = on;
    this.fragment = widest ? f : NARROW_FRAGMENT;
    this.most = widest ? Math.max(this.narrow.most, RELAY_IN_FLIGHT_512) : wide ? Math.max(this.narrow.most, RELAY_IN_FLIGHT_WIDE) : this.narrow.most;
    this.messageMost = widest
      ? Math.max(this.narrow.messageMost, RELAY_MESSAGE_MOST_512)
      : wide
        ? Math.max(this.narrow.messageMost, RELAY_MESSAGE_MOST_WIDE)
        : this.narrow.messageMost;
    this.held.clear();
    this.bytes = 0;
    this.receiptOut = null;
    this.passed = { n: 0, cost: 0 };
    return [...this.quick.splice(0), ...this.bulk.splice(0)].sort((a, b) => a.n - b.n).map((q) => q.turn);
  }

  /** Lets go of everything that went at or before place `at`, then sends what waits as room allows. */
  private release(at: number) {
    for (const [key, h] of this.held) {
      if (h.at > at) continue;
      this.held.delete(key);
      this.bytes -= h.cost;
    }
    this.next();
  }

  private fits(cost: number): boolean {
    const after = this.bytes + cost;
    // A small one may use the reserve past `most`, as may one that is larger than `most` by itself.
    return this.bytes === 0 || after <= this.most || ((cost <= this.small || cost > this.most) && after <= this.messageMost);
  }

  /** Whether a small turn shares a subject with one waiting in `bulk`: it goes after it. */
  private tied(q: Queued<T>): boolean {
    if (!this.bulk.length) return false;
    q.subjects = this.subjects(q.turn.item);
    if (!q.subjects.size) return false;
    return this.bulk.some((b) => {
      b.subjects ??= this.subjects(b.turn.item);
      for (const s of q.subjects!) if (b.subjects.has(s)) return true;
      return false;
    });
  }

  /** The lane whose first turn goes next, or `null` when nothing that waits may go now. */
  private nextLane(): Array<Queued<T>> | null {
    const small = this.quick[0];
    const large = this.bulk[0];
    // The one first in `bulk` that a small one would pass, and whether it was passed often enough: then that one is next.
    const passes = small !== undefined && large !== undefined && large.n < small.n;
    const spent = this.passed.n >= OVERTAKE_MOST || this.passed.cost >= this.messageMost - this.most;
    if (small && !(passes && spent)) {
      if (this.fits(small.turn.cost)) return this.quick;
      // No large one passes a small one offered before it.
      if (!passes) return null;
    }
    return large && this.fits(large.turn.cost) ? this.bulk : null;
  }

  /** Takes the first turn of `lane` as gone: out of its lane, its bytes held. */
  private take(lane: Array<Queued<T>>): Queued<T> {
    const q = lane.shift()!;
    if (lane === this.bulk) this.passed = { n: 0, cost: 0 };
    else if (this.bulk.length && this.bulk[0]!.n < q.n) {
      this.passed.n++;
      this.passed.cost += q.turn.cost;
    }
    this.hold(q.turn.key, q.turn.cost);
    return q;
  }

  private hold(key: string, cost: number) {
    const at = ++this.sentN;
    this.held.set(key, { cost: (this.held.get(key)?.cost ?? 0) + cost, at });
    this.bytes += cost;
  }

  /**
   * Sends what waits while it fits. One that cannot go (the line closed) stays first in its lane, for the next line; one
   * dropped is out of it, and the next goes.
   */
  private next() {
    for (let lane = this.nextLane(); lane; lane = this.nextLane()) {
      const passed = { ...this.passed };
      const q = this.take(lane);
      const went = this.go(q.turn);
      if (went === "dropped") {
        this.unsent(q.turn.key);
        // It passed nothing.
        if (lane === this.quick) this.passed = passed;
      } else if (!went) {
        this.unsent(q.turn.key);
        lane.unshift(q);
        this.passed = passed;
        return;
      }
    }
  }
}
