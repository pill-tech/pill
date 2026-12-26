// A standalone terminal through the page's face (`Pill.terminal*`): each ask
// goes to the worker as the hub's `get` reads it, events come to every
// listener as they came, and a watched terminal is watched again on its own
// from the last `seq` it was sent when its node or the line comes back, or
// from the start of its node's window once it lagged.

import { test } from "node:test";
import assert from "node:assert/strict";

import { Pill } from "../src/client.js";
import type { Port, TerminalEvent } from "../src/client.js";
import type { ToPage, ToWorker } from "../src/protocol.js";
import { FEATURES, TERMINAL_PTY } from "../src/frames.js";
import type { TerminalEventKind } from "../src/frames.js";

const NODE = "nod_01JD0000000000000000000008";

function recorded(): { pill: Pill; sent: ToWorker[]; deliver(m: ToPage): void } {
  const sent: ToWorker[] = [];
  let listener: ((e: MessageEvent) => void) | null = null;
  const port: Port = {
    postMessage: (m) => sent.push(m as ToWorker),
    addEventListener: (_t, fn) => (listener = fn),
  };
  const pill = new Pill(port);
  return { pill, sent, deliver: (m) => listener?.({ data: m } as MessageEvent) };
}

type GetMessage = Extract<ToWorker, { op: "get" }>;
const gets = (sent: ToWorker[]) => sent.filter((m): m is GetMessage => m.op === "get");

function event(terminal: string, e: TerminalEventKind): ToPage {
  return { op: "terminal_event", frame: { node: NODE, terminal_id: terminal, event: e } };
}

const session = { id: "pty-1", node: NODE, cwd: "/home/a", shell: "zsh", cols: 80, rows: 24, busy: false, exited: false, created_at: 1, host_replies: true };

test("a client says it reads terminals", () => {
  assert.ok(FEATURES.includes(TERMINAL_PTY));
});

test("each terminal ask goes to the worker as the hub reads it, and is answered as the hub answers", async () => {
  const { pill, sent, deliver } = recorded();
  const opened = pill.terminalOpen({ node: NODE, cols: 80, rows: 24, cwd: "~/src" });
  const subscribed = pill.terminalSubscribe({ node: NODE, terminalId: "pty-1", afterSeq: 4 });
  const [open, sub] = gets(sent);
  deliver({ op: "reply", req: sub!.req, value: session });
  assert.deepEqual(await subscribed, session);
  void pill.terminalInput({ node: NODE, terminalId: "pty-1", viewerId: "tab-a", seq: 1, dataB64: "bHMNCg==" });
  void pill.terminalResize({ node: NODE, terminalId: "pty-1", cols: 100, rows: 30 });
  const listed = pill.terminalList();
  assert.deepEqual(
    gets(sent).map((m) => m.ask),
    [
      { what: "terminal_open", node: NODE, cols: 80, rows: 24, cwd: "~/src" },
      { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1", after_seq: 4 },
      { what: "terminal_input", node: NODE, terminal_id: "pty-1", viewer_id: "tab-a", seq: 1, data_b64: "bHMNCg==" },
      { what: "terminal_resize", node: NODE, terminal_id: "pty-1", cols: 100, rows: 30 },
      { what: "terminal_list" },
    ],
  );
  const list = gets(sent)[4];
  deliver({ op: "reply", req: open!.req, value: session });
  deliver({ op: "reply", req: list!.req, value: { sessions: [session], notes: [] } });
  assert.deepEqual(await opened, session);
  assert.deepEqual(await listed, { sessions: [session], notes: [] });
  const closed = pill.terminalStatus({ node: NODE, terminalId: "pty-1" });
  deliver({ op: "reply", req: gets(sent).at(-1)!.req, failed: "Terminal not found" });
  await assert.rejects(closed, /Terminal not found/);
});

test("a watched terminal is watched again from its last seq when its node or the line comes back, and from the start once it lagged", async () => {
  const { pill, sent, deliver } = recorded();
  const seen: TerminalEvent[] = [];
  const stop = pill.onTerminalEvent((e) => seen.push(e));
  void pill.terminalSubscribe({ node: NODE, terminalId: "pty-1" });
  void pill.terminalSubscribe({ node: NODE, terminalId: "pty-2" });
  deliver(event("pty-1", { kind: "data", seq: 1, data_b64: "aGk=" }));
  deliver(event("pty-1", { kind: "data", seq: 2, data_b64: "aGk=" }));
  deliver(event("pty-2", { kind: "exit", seq: 7, exit_code: 0 }));
  assert.equal(seen.length, 3);

  // Its node went and came back: from its last seq.
  const before = gets(sent).length;
  deliver(event("pty-1", { kind: "node_state", online: false }));
  assert.equal(gets(sent).length, before, "nothing asked while its node is away");
  deliver(event("pty-1", { kind: "node_state", online: true }));
  assert.deepEqual(gets(sent).at(-1)!.ask, { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1", after_seq: 2 });

  // The line opened again: every terminal watched, each from its own.
  deliver({ op: "status", status: { ...pill.status, line: "open" } });
  const again = gets(sent).slice(-2).map((m) => m.ask);
  assert.deepEqual(again, [
    { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1", after_seq: 2 },
    { what: "terminal_subscribe", node: NODE, terminal_id: "pty-2", after_seq: 7 },
  ]);

  // Lagged: listeners told first (they reset), then the node's whole window.
  const count = gets(sent).length;
  deliver(event("pty-1", { kind: "lagged", earliest_seq: 3 }));
  assert.equal(seen.at(-1)!.event.kind, "lagged");
  assert.equal(gets(sent).length, count);
  await new Promise((r) => setTimeout(r, 400));
  assert.deepEqual(gets(sent).at(-1)!.ask, { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1" });

  // Let go: never watched again.
  void pill.terminalUnsubscribe({ node: NODE, terminalId: "pty-1" });
  void pill.terminalClose({ node: NODE, terminalId: "pty-2" });
  const after = gets(sent).length;
  deliver(event("pty-1", { kind: "node_state", online: true }));
  deliver({ op: "status", status: { ...pill.status, line: "dialling" } });
  deliver({ op: "status", status: { ...pill.status, line: "open" } });
  assert.equal(gets(sent).length, after);
  stop();
  deliver(event("pty-9", { kind: "data", seq: 1, data_b64: "aGk=" }));
  assert.equal(seen.at(-1)!.terminal_id, "pty-1", "a listener let go is told nothing more");
});

// --- Step 4 (Review 1) -------------------------------------------------------

const tick = () => new Promise((r) => setTimeout(r, 0));
const open = (pill: Pill): ToPage => ({ op: "status", status: { ...pill.status, line: "open" } });
const lastAsk = (sent: ToWorker[]) => gets(sent).at(-1)!;
const inputs = (sent: ToWorker[]) => gets(sent).filter((m) => m.ask.what === "terminal_input").map((m) => (m.ask as { seq: number }).seq);

async function watching(): Promise<{ pill: Pill; sent: ToWorker[]; deliver(m: ToPage): void; seen: TerminalEvent[] }> {
  const { pill, sent, deliver } = recorded();
  deliver(open(pill));
  const seen: TerminalEvent[] = [];
  pill.onTerminalEvent((e) => seen.push(e));
  const subscribed = pill.terminalSubscribe({ node: NODE, terminalId: "pty-1" });
  deliver({ op: "reply", req: lastAsk(sent).req, value: session });
  await subscribed;
  return { pill, sent, deliver, seen };
}

test("P2-2: watched again on its own, a terminal says so, and input typed meanwhile goes after, in order, under its own numbers", async () => {
  const { pill, sent, deliver, seen } = await watching();
  deliver(event("pty-1", { kind: "data", seq: 3, data_b64: "aGk=" }));
  deliver(event("pty-1", { kind: "node_state", online: false }));
  deliver(event("pty-1", { kind: "node_state", online: true }));
  const again = lastAsk(sent);
  assert.deepEqual(again.ask, { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1", after_seq: 3 });
  const typed = [5, 6].map((seq) => pill.terminalInput({ node: NODE, terminalId: "pty-1", viewerId: "tab", seq, dataB64: "aw==" }));
  assert.deepEqual(inputs(sent), [], "input went before the terminal was watched again");
  deliver({ op: "reply", req: again.req, value: session });
  await tick();
  assert.deepEqual(inputs(sent), [5, 6]);
  assert.deepEqual(seen.at(-1)!.event, { kind: "resubscribed", session });
  for (const m of gets(sent).filter((m) => m.ask.what === "terminal_input")) deliver({ op: "reply", req: m.req, value: null });
  await Promise.all(typed);

  // Lost mid-reconnect (the hub has not this line watching yet): sent again under the same number once watched.
  const seventh = pill.terminalInput({ node: NODE, terminalId: "pty-1", viewerId: "tab", seq: 7, dataB64: "aw==" });
  deliver({ op: "reply", req: lastAsk(sent).req, failed: "Subscribe to this terminal first" });
  await tick();
  const resub = lastAsk(sent);
  assert.deepEqual(resub.ask, { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1", after_seq: 3 });
  deliver({ op: "reply", req: resub.req, value: session });
  await tick();
  assert.deepEqual(inputs(sent), [5, 6, 7, 7]);
  deliver({ op: "reply", req: lastAsk(sent).req, value: null });
  await seventh;

  // Too much typed while it reconnects: refused here, never let go in silence.
  deliver(event("pty-1", { kind: "node_state", online: true }));
  const held = Array.from({ length: 64 }, (_, n) =>
    pill.terminalInput({ node: NODE, terminalId: "pty-1", viewerId: "tab", seq: 8 + n, dataB64: "aw==" }).then(
      () => "written",
      (err: Error) => err.message,
    ),
  );
  await assert.rejects(pill.terminalInput({ node: NODE, terminalId: "pty-1", viewerId: "tab", seq: 72, dataB64: "aw==" }), /Too much was typed/);

  // Gone for good (closed, after a node restart): said, let go, its waiting input refused.
  deliver({ op: "reply", req: lastAsk(sent).req, failed: "Terminal not found" });
  await tick();
  assert.deepEqual(seen.at(-1)!.event, { kind: "gone", reason: "Terminal not found" });
  assert.deepEqual(await Promise.all(held), Array.from({ length: 64 }, () => "Terminal not found"));
  const count = gets(sent).length;
  deliver(event("pty-1", { kind: "node_state", online: true }));
  deliver({ op: "status", status: { ...pill.status, line: "dialling" } });
  deliver(open(pill));
  assert.equal(gets(sent).length, count, "a terminal gone was asked for again");
});

test("W2.1b M2: listeners are told it is asked for again ahead of what was missed, and that it is watched after it", async () => {
  const { pill, sent, deliver, seen } = await watching();
  const missed = () => {
    deliver(event("pty-1", { kind: "data", seq: seen.length + 1, data_b64: "aGk=" }));
    deliver({ op: "reply", req: lastAsk(sent).req, value: session });
    return tick();
  };
  // Its node went and came back.
  deliver(event("pty-1", { kind: "node_state", online: false }));
  deliver(event("pty-1", { kind: "node_state", online: true }));
  await missed();
  assert.deepEqual(seen.map((e) => e.event.kind), ["node_state", "node_state", "resubscribing", "data", "resubscribed"]);
  // The line itself did: no word of the terminal from the hub at all.
  seen.length = 0;
  deliver({ op: "status", status: { ...pill.status, line: "dialling" } });
  deliver(open(pill));
  await missed();
  assert.deepEqual(seen.map((e) => e.event.kind), ["resubscribing", "data", "resubscribed"]);
  // A hub can't say it: the word is this client's own.
  seen.length = 0;
  deliver({ op: "terminal_event", frame: { node: NODE, terminal_id: "pty-1", event: { kind: "resubscribing" } as unknown as TerminalEventKind } });
  assert.deepEqual(seen.map((e) => e.event.kind), ["unknown"]);
});

test("P2-4: after a lag, output still on its way is not passed on; the whole window asked for afresh is, and tracked", async () => {
  const { sent, deliver, seen } = await watching();
  deliver(event("pty-1", { kind: "data", seq: 4, data_b64: "aGk=" }));
  deliver(event("pty-1", { kind: "lagged", earliest_seq: 5 }));
  deliver(event("pty-1", { kind: "data", seq: 6, data_b64: "aGk=" }));
  assert.deepEqual(
    seen.map((e) => e.event.kind),
    ["data", "lagged"],
    "a straggler from before the lag was shown",
  );
  await new Promise((r) => setTimeout(r, 400));
  const fresh = lastAsk(sent);
  assert.deepEqual(fresh.ask, { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1" });
  deliver(event("pty-1", { kind: "data", seq: 40, data_b64: "aGk=" }));
  deliver({ op: "reply", req: fresh.req, value: session });
  await tick();
  deliver(event("pty-1", { kind: "data", seq: 41, data_b64: "aGk=" }));
  assert.deepEqual(
    seen.filter((e) => e.event.kind === "data").map((e) => (e.event as { seq: number }).seq),
    [4, 40, 41],
  );
  deliver(event("pty-1", { kind: "node_state", online: true }));
  assert.deepEqual(lastAsk(sent).ask, { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1", after_seq: 41 });
});

test("P2-5: a terminal that keeps lagging is asked for again later each time, and never once let go of", async () => {
  const { pill, sent, deliver } = await watching();
  const asksOf = () => gets(sent).filter((m) => m.ask.what === "terminal_subscribe").length;
  // First lag: within a quarter second or so.
  deliver(event("pty-1", { kind: "lagged", earliest_seq: 1 }));
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(asksOf(), 2);
  deliver({ op: "reply", req: lastAsk(sent).req, value: session });
  await tick();
  // Lagging again soon after: twice as long (375 to 625 ms).
  deliver(event("pty-1", { kind: "lagged", earliest_seq: 1 }));
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(asksOf(), 2, "asked again as soon as before");
  await new Promise((r) => setTimeout(r, 450));
  assert.equal(asksOf(), 3);
  // Let go of while it waits: never asked for again.
  deliver({ op: "reply", req: lastAsk(sent).req, value: session });
  await tick();
  deliver(event("pty-1", { kind: "lagged", earliest_seq: 1 }));
  void pill.terminalUnsubscribe({ node: NODE, terminalId: "pty-1" });
  await new Promise((r) => setTimeout(r, 1_400));
  assert.equal(asksOf(), 3, "a terminal let go of was asked for again");
});

test("W2.1b P2-1: one that was well for long is asked for later each time as it fails, up to 5 s, never from the first again; one let go of is not asked for", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1_000_000 });
  const settle = async () => {
    for (let i = 0; i < 5; i++) await Promise.resolve();
  };
  const { pill, sent, deliver } = recorded();
  deliver(open(pill));
  const asksOf = () => gets(sent).filter((m) => m.ask.what === "terminal_subscribe").length;
  const subscribed = pill.terminalSubscribe({ node: NODE, terminalId: "pty-1" });
  deliver({ op: "reply", req: lastAsk(sent).req, value: session });
  await subscribed;
  // Well for ten minutes, then its node away as the line opens again: refused for the next minute.
  t.mock.timers.tick(600_000);
  deliver({ op: "status", status: { ...pill.status, line: "dialling" } });
  deliver(open(pill));
  let answered = asksOf() - 1;
  const from = asksOf();
  const refuse = async () => {
    if (asksOf() === answered) return;
    answered = asksOf();
    deliver({ op: "reply", req: lastAsk(sent).req, failed: "This machine is offline" });
    await settle();
  };
  for (let ms = 0; ms < 60_000; ms += 50) {
    await refuse();
    t.mock.timers.tick(50);
  }
  const asked = asksOf() - from;
  assert.ok(asked >= 10 && asked <= 25, `${asked} in a minute`);
  // Let go of (one that ended): the line opening again asks for nothing.
  void pill.terminalUnsubscribe({ node: NODE, terminalId: "pty-1" });
  const before = asksOf();
  deliver({ op: "status", status: { ...pill.status, line: "dialling" } });
  deliver(open(pill));
  t.mock.timers.tick(60_000);
  assert.equal(asksOf(), before);
});

test("a terminal refused as its node is offline is asked for again until the node is back, with no word of it from the hub", async () => {
  const { pill, sent, deliver } = recorded();
  deliver(open(pill));
  const seen: TerminalEvent[] = [];
  pill.onTerminalEvent((e) => seen.push(e));
  const asksOf = () => gets(sent).filter((m) => m.ask.what === "terminal_subscribe").length;
  const refuse = () => deliver({ op: "reply", req: lastAsk(sent).req, failed: "This machine is offline" });
  // The hub makes no viewer of a line it refuses, so no `node_state` ever comes.
  const first = pill.terminalSubscribe({ node: NODE, terminalId: "pty-1" });
  refuse();
  await assert.rejects(first, /offline/);
  assert.equal(asksOf(), 1, "not at once");
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(asksOf(), 2);
  // What is typed meanwhile waits.
  const typed = pill.terminalInput({ node: NODE, terminalId: "pty-1", viewerId: "tab", seq: 1, dataB64: "aw==" });
  assert.deepEqual(inputs(sent), []);
  // Still away: later each time.
  refuse();
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(asksOf(), 2, "asked again as soon as before");
  await new Promise((r) => setTimeout(r, 450));
  assert.equal(asksOf(), 3);
  // Back.
  deliver({ op: "reply", req: lastAsk(sent).req, value: session });
  await tick();
  assert.deepEqual(seen.map((e) => e.event), [{ kind: "resubscribing" }, { kind: "reconnecting", reason: "This machine is offline" }, { kind: "resubscribing" }, { kind: "resubscribed", session }], "its first refusal is the caller's answer; each one after it is said");
  assert.deepEqual(inputs(sent), [1]);
  deliver({ op: "reply", req: lastAsk(sent).req, value: null });
  await typed;

  // The line itself down: nothing is asked until it opens again.
  deliver(event("pty-1", { kind: "node_state", online: true }));
  const before = asksOf();
  deliver({ op: "status", status: { ...pill.status, line: "dialling" } });
  refuse();
  await new Promise((r) => setTimeout(r, 1_000));
  assert.equal(asksOf(), before, "asked with no line to ask on");
  deliver(open(pill));
  assert.equal(asksOf(), before + 1);
  // Let go of while it waits: never asked for again.
  refuse();
  await tick();
  void pill.terminalUnsubscribe({ node: NODE, terminalId: "pty-1" });
  await new Promise((r) => setTimeout(r, 1_500));
  assert.equal(asksOf(), before + 1);
});

test("a machine that goes offline while the line is down is said to be away once the line is back, and what is typed goes once it is watched again", async () => {
  const { pill, sent, deliver, seen } = await watching();
  deliver(event("pty-1", { kind: "data", seq: 3, data_b64: "aGk=" }));
  const kinds = () => seen.splice(0).map((e) => e.event.kind);
  kinds();
  const drop = () => deliver({ op: "status", status: { ...pill.status, line: "dialling" } });
  // A quick drop of the line alone: nothing says it is away.
  drop();
  deliver(open(pill));
  deliver({ op: "reply", req: lastAsk(sent).req, value: session });
  await tick();
  assert.deepEqual(kinds(), ["resubscribing", "resubscribed"]);

  // The machine went too, with no line to say so on: the hub refuses, makes no viewer, and never sends a `node_state`.
  drop();
  deliver(open(pill));
  assert.deepEqual(kinds(), ["resubscribing"], "asked for, not yet known to be away");
  deliver({ op: "reply", req: lastAsk(sent).req, failed: "This machine is offline" });
  await tick();
  assert.deepEqual(seen.splice(0).map((e) => e.event), [{ kind: "reconnecting", reason: "This machine is offline" }]);
  const typed = pill.terminalInput({ node: NODE, terminalId: "pty-1", viewerId: "tab", seq: 1, dataB64: "aw==" });
  assert.deepEqual(inputs(sent), [], "it waits");

  // The line goes as it is asked for again: said still, and asked for again once the line opens, not before.
  await new Promise((r) => setTimeout(r, 400));
  drop();
  deliver({ op: "reply", req: lastAsk(sent).req, failed: "the line dropped" });
  await tick();
  assert.deepEqual(kinds(), ["resubscribing", "reconnecting"]);
  const before = gets(sent).length;
  await new Promise((r) => setTimeout(r, 1_000));
  assert.equal(gets(sent).length, before, "asked with no line to ask on");

  // Both back: watched from where it was, and what was typed goes.
  deliver(open(pill));
  assert.deepEqual(lastAsk(sent).ask, { what: "terminal_subscribe", node: NODE, terminal_id: "pty-1", after_seq: 3 });
  deliver({ op: "reply", req: lastAsk(sent).req, value: session });
  await tick();
  assert.deepEqual(kinds(), ["resubscribing", "resubscribed"]);
  assert.deepEqual(inputs(sent), [1]);
  deliver({ op: "reply", req: lastAsk(sent).req, value: null });
  await typed;

  // Refused for good, it is gone, never away.
  drop();
  deliver(open(pill));
  deliver({ op: "reply", req: lastAsk(sent).req, failed: "Terminal not found" });
  await tick();
  assert.deepEqual(kinds(), ["resubscribing", "gone"]);
});

test("M12: an event of a kind this client does not know reads as unknown", async () => {
  const { deliver, seen } = await watching();
  deliver({ op: "terminal_event", frame: { node: NODE, terminal_id: "pty-1", event: { kind: "bell" } as unknown as TerminalEventKind } });
  deliver({ op: "terminal_event", frame: { node: NODE, terminal_id: "pty-1", event: { kind: "gone", reason: "spoofed" } as unknown as TerminalEventKind } });
  deliver({ op: "terminal_event", frame: { node: NODE, terminal_id: "pty-1", event: { kind: "reconnecting", reason: "spoofed" } as unknown as TerminalEventKind } });
  deliver(event("pty-1", { kind: "input_refused", viewer_id: "tab", seq: 2, reason: "Remote commands are off on this machine" }));
  assert.deepEqual(
    seen.map((e) => e.event.kind),
    ["unknown", "unknown", "unknown", "input_refused"],
  );
});
