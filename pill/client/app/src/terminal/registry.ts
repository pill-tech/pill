// The terminals this device watches, one subscription each, however many screens show them (Wave 1's N2). The hub
// keeps one viewer per terminal per line: two panes of one split, or a pane put on screen again after a route switch,
// that each subscribed and unsubscribed on their own would let go of the other's. So each `(node, terminal)` is
// subscribed once, its output kept here (as much as its node keeps, then the oldest let go), and every screen that
// holds it is a reference: one more is given what was kept, then each event; the last to let go unsubscribes, a moment
// later (`GRACE_MS`), so a screen put back at once (a route switch, a remount) finds it still watched.
//
// A subscribe refused for good (`isGone`), or a terminal said gone, is let go of here at once: the next screen asks
// afresh. One refused for now (the line dropped, no answer in time) is asked again by the client on its own, and
// answers as `resubscribed`: its screens stay, and a screen that comes meanwhile waits for that, never handed the old
// refusal.
//
// One that ended while a screen had it is kept whole until it is closed here (`drop`), and watched no longer: closed on
// another device, or let go of by its machine, there is nothing left to subscribe to, and its output is still read here,
// tab to tab. It is unsubscribed once all it said has come: its `exit` is its last event; one said to have ended with no
// exit (closed elsewhere, or its exit a moment behind) is given `graceMs` for it, from the last output that came. Its
// screens are told `over` then, and a lag said after that is passed over.
//
// Pure: the client is passed in (`TerminalClient`), so a test stands one in.

import type { TerminalEvent, TerminalSessionInfo } from "@pill/sync";
import { isGone, reasonOf } from "./reasons";

/** What of `Pill` the registry uses. */
export interface TerminalClient {
  terminalSubscribe(req: { node: string; terminalId: string; afterSeq?: number }): Promise<TerminalSessionInfo>;
  terminalUnsubscribe(req: { node: string; terminalId: string }): Promise<void>;
  onTerminalEvent(fn: (event: TerminalEvent) => void): () => void;
}

/** How long a terminal no screen holds stays watched. */
export const GRACE_MS = 1500;
/** The most output kept for a screen that comes later: as much as a node's window, base64 counted. */
export const KEPT_B64_MOST = 1_400_000;

/** What a screen is told: the terminal's events, and `over`: ended, all it said given, and watched no longer. */
export type HeldEvent = TerminalEvent["event"] | { kind: "over" };
type Listener = (event: HeldEvent) => void;

interface Entry {
  node: string;
  id: string;
  refs: number;
  listeners: Set<Listener>;
  /** Output and exit, in order, as base64 (what a later screen is given first). */
  kept: Array<{ seq: number; data_b64?: string; exit?: { exit_code: number; signal?: string } }>;
  keptB64: number;
  /** The last output `seq` taken: one at or below it again is passed over (a lag starts from 0 again). */
  lastSeq: number;
  /** The subscribe asked for: settled with the terminal, or its refusal; while it waits to be watched again, not yet. */
  ready: Promise<TerminalSessionInfo>;
  /** Settles `ready` where it waits for the client to watch it again (`resubscribed`, or `gone`). */
  settle?: { yes: (t: TerminalSessionInfo) => void; no: (err: Error) => void };
  /** Not yet watched again after a lag (`lagged` until `resubscribed`). */
  catchingUp: boolean;
  /** Being watched again by the client (`resubscribing` until `resubscribed`): output that comes is what was missed. */
  resuming: boolean;
  /** Its machine is away (`node_state`, or `reconnecting`: refused as it was asked for again), till back or watched again. */
  away: boolean;
  /** It ended while a screen had it: kept to read, whatever becomes of it on its machine, until it is closed here. */
  ended: boolean;
  /** All an ended one said has come (its exit, or nothing more in `graceMs`). */
  whole: boolean;
  /** Its first subscribe has been answered: an unsubscribe ahead of that would have it refused. */
  answered: boolean;
  /** Ended and unsubscribed: only what is kept is left. */
  over: boolean;
  ending?: ReturnType<typeof setTimeout>;
  timer?: ReturnType<typeof setTimeout>;
}

const keyOf = (node: string, id: string) => `${node}\u0000${id}`;

export interface Hold {
  /** The subscribe: the terminal as it stood once what it lacked was sent, or why it can't be watched. */
  ready: Promise<TerminalSessionInfo>;
  /** Whether this hold made the subscribe: its `ready` is how the terminal stands now, not as it stood for an earlier screen. */
  first: boolean;
  /** Whether it was lagging when this screen took it: its screen shows Catching up until `resubscribed`. */
  catchingUp: boolean;
  /** Whether it was refused for now, or its machine was away, when this screen took it: Reconnecting until that is back or `resubscribed`. */
  waiting: boolean;
  /** Whether it was being watched again when this screen took it: what comes was said before, until `resubscribed`. */
  resuming: boolean;
  /** What is kept, given to this screen once more (it lost its place in it). */
  again(): void;
  /** Lets go of it: the last screen to do so unsubscribes, `GRACE_MS` later. */
  release(): void;
}

export interface Registry {
  /** Holds a terminal for a screen: `onEvent` is given what was kept, at once, then every event of it. */
  hold(node: string, id: string, onEvent: Listener): Hold;
  /** How many screens hold it now (0 once let go). */
  refs(node: string, id: string): number;
  /** Lets go of a terminal at once, every screen of it (it was closed): no unsubscribe follows. */
  drop(node: string, id: string): void;
}

export function createRegistry(client: TerminalClient, opts: { graceMs?: number; keptMost?: number } = {}): Registry {
  const grace = opts.graceMs ?? GRACE_MS;
  const keptMost = opts.keptMost ?? KEPT_B64_MOST;
  const entries = new Map<string, Entry>();
  let off: (() => void) | null = null;

  const listen = () => {
    if (off) return;
    off = client.onTerminalEvent((ev) => {
      const e = entries.get(keyOf(ev.node, ev.terminal_id));
      if (!e) return;
      const k = ev.event;
      // Behind its end: its window is asked for no more, so what is kept is all there will be to read.
      if (k.kind === "lagged" && e.over) return;
      if (k.kind === "data") {
        if (k.seq <= e.lastSeq) return;
        // Still coming: what is a moment behind is waited for from here (`finish`, below).
        if (e.ending !== undefined) (clearTimeout(e.ending), delete e.ending);
        e.lastSeq = k.seq;
        e.kept.push({ seq: k.seq, data_b64: k.data_b64 });
        e.keptB64 += k.data_b64.length;
        while (e.keptB64 > keptMost && e.kept.length > 1) e.keptB64 -= e.kept.shift()!.data_b64?.length ?? 0;
      } else if (k.kind === "exit") {
        e.ended ||= e.refs > 0;
        e.whole = true;
        e.kept.push({ seq: k.seq, exit: { exit_code: k.exit_code, ...(k.signal ? { signal: k.signal } : {}) } });
      } else if (k.kind === "lagged") {
        // Its screens reset; its node's whole window comes again, from the start.
        e.kept = [];
        e.keptB64 = 0;
        e.lastSeq = 0;
        e.catchingUp = true;
      } else if (k.kind === "status") {
        e.ended ||= k.exited && e.refs > 0;
      } else if (k.kind === "node_state") {
        e.away = !k.online;
      } else if (k.kind === "resubscribing") {
        e.resuming = true;
      } else if (k.kind === "reconnecting") {
        if (!e.over) e.away = true;
      } else if (k.kind === "resubscribed") {
        e.catchingUp = false;
        e.resuming = false;
        e.away = false;
        e.ended ||= k.session.exited && e.refs > 0;
        if (e.settle) e.settle.yes(k.session);
        else e.ready = Promise.resolve(k.session);
        delete e.settle;
      }
      // Gone from its machine once it ended: no news to whoever reads it.
      if (k.kind === "gone" && e.ended) return ((e.whole = true), finish(e));
      for (const fn of [...e.listeners]) fn(k);
      if (e.ended) return finish(e);
      if (k.kind === "gone") {
        e.settle?.no(new Error(k.reason));
        delete e.settle;
        if (entries.get(keyOf(e.node, e.id)) === e) stop(e);
      }
    });
  };

  /** An ended one let go of on its machine, once all it said has come; what is kept stays, to read. */
  const finish = (e: Entry) => {
    if (e.over || !e.answered || entries.get(keyOf(e.node, e.id)) !== e) return;
    if (!e.whole) {
      // Its window is on its way again: `resubscribed` comes back here.
      if (e.catchingUp || e.resuming || e.ending !== undefined) return;
      e.ending = setTimeout(() => {
        delete e.ending;
        if (e.catchingUp || e.resuming) return;
        e.whole = true;
        finish(e);
      }, grace);
      return;
    }
    if (e.ending !== undefined) (clearTimeout(e.ending), delete e.ending);
    if (e.timer !== undefined) (clearTimeout(e.timer), delete e.timer);
    e.over = true;
    e.catchingUp = false;
    e.resuming = false;
    e.away = false;
    const exit = e.kept.at(-1)?.exit;
    e.ready = Promise.resolve({ id: e.id, node: e.node, exited: true, ...(exit ? { exit_code: exit.exit_code } : {}) } as TerminalSessionInfo);
    void client.terminalUnsubscribe({ node: e.node, terminalId: e.id }).catch(() => undefined);
    for (const fn of [...e.listeners]) fn({ kind: "over" });
  };

  const stop = (e: Entry) => {
    entries.delete(keyOf(e.node, e.id));
    if (e.ending !== undefined) clearTimeout(e.ending);
    if (e.timer !== undefined) clearTimeout(e.timer);
    if (entries.size === 0 && off) (off(), (off = null));
  };

  const give = (e: Entry, onEvent: Listener) => {
    for (const piece of e.kept) {
      if (piece.data_b64 !== undefined) onEvent({ kind: "data", seq: piece.seq, data_b64: piece.data_b64 });
      else if (piece.exit) onEvent({ kind: "exit", seq: piece.seq, ...piece.exit });
    }
  };

  /** Its first subscribe refused: let go of for good, or kept waiting for the client to watch it again. */
  const refused = (e: Entry, reason: string) => {
    if (entries.get(keyOf(e.node, e.id)) !== e || e.settle) return;
    if (isGone(reason)) return stop(e);
    if (e.refs === 0) {
      // No screen to wait for: the client stops asking.
      stop(e);
      return void client.terminalUnsubscribe({ node: e.node, terminalId: e.id }).catch(() => undefined);
    }
    e.ready = new Promise((yes, no) => (e.settle = { yes, no }));
    e.ready.catch(() => undefined);
  };

  return {
    hold(node, id, onEvent) {
      listen();
      const key = keyOf(node, id);
      let e = entries.get(key);
      const first = !e;
      if (e) {
        if (e.timer !== undefined) (clearTimeout(e.timer), delete e.timer);
        // What it said before this screen came, in order, then what comes.
        give(e, onEvent);
      } else {
        // Listened to before it is subscribed: the window comes as events ahead of the subscribe's answer.
        const made: Entry = { node, id, refs: 0, listeners: new Set(), kept: [], keptB64: 0, lastSeq: 0, catchingUp: false, resuming: false, away: false, ended: false, whole: false, answered: false, over: false, ready: Promise.resolve(null as unknown as TerminalSessionInfo) };
        entries.set(key, made);
        const asked = client.terminalSubscribe({ node, terminalId: id });
        made.ready = asked;
        // Watched again before it could answer (`resubscribed` came first): its late refusal is no word on now.
        asked.then(
          (t) => {
            made.answered = true;
            made.ended ||= !!t?.exited && made.refs > 0;
            if (made.ended) finish(made);
          },
          (err: unknown) => {
            made.answered = true;
            if (made.ended && made.whole) finish(made);
            else if (made.ready === asked) refused(made, reasonOf(err));
          },
        );
        e = made;
      }
      const entry = e;
      entry.refs++;
      entry.listeners.add(onEvent);
      // It ended while no screen had it, a moment ago: this one reads it to its end.
      if (entry.whole && !entry.ended) ((entry.ended = true), finish(entry));
      let let_go = false;
      return {
        ready: entry.ready,
        first,
        catchingUp: entry.catchingUp,
        waiting: !!entry.settle || entry.away,
        resuming: entry.resuming,
        again: () => give(entry, onEvent),
        release() {
          if (let_go) return;
          let_go = true;
          entry.listeners.delete(onEvent);
          entry.refs--;
          if (entry.refs > 0 || entry.over || entries.get(key) !== entry) return;
          entry.timer = setTimeout(() => {
            delete entry.timer;
            // An ended one whose window is not here whole (its machine is away) too: the next screen asks for it afresh.
            if (entry.refs > 0 || entry.over || entries.get(key) !== entry) return;
            stop(entry);
            void client.terminalUnsubscribe({ node, terminalId: id }).catch(() => undefined);
          }, grace);
        },
      };
    },
    refs(node, id) {
      return entries.get(keyOf(node, id))?.refs ?? 0;
    },
    drop(node, id) {
      const e = entries.get(keyOf(node, id));
      if (!e) return;
      e.listeners.clear();
      e.refs = 0;
      stop(e);
    },
  };
}
