// A thread's handoff on its way to the hub (thread/handingOff.ts): what is sent meanwhile waits for the hub's word on
// it, the latest pick's where the member picked again, and is told why when the thread did not move. A message sent
// behind it (thread/uploadSend.ts) takes that word as Send is pressed, so a refusal is heard however late the message
// could go; while it waits it can be cancelled or edited, and its words are on the device (thread/waitingWords.ts).

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany } from "./ts.mjs";

const H = await load("thread/handingOff");

const held = () => {
  let settle;
  const answer = new Promise((r) => (settle = r));
  return { answer, settle };
};
/** Whether a promise has settled, a few turns of the queue on. */
const settled = async (p) => {
  let done = false;
  void p.then(() => (done = true));
  for (let i = 0; i < 8; i++) await Promise.resolve();
  return done;
};

test("nothing waits on a thread that is not being handed off", async () => {
  assert.equal(H.handingOff("t0"), false);
  assert.equal(await H.handedOff("t0"), null);
});

test("a send waits until the thread moved, and only on its own thread's handoff", async () => {
  const h = held();
  H.handOff("t1", h.answer);
  assert.equal(H.handingOff("t1"), true);
  assert.equal(H.handingOff("t2"), false);
  const sent = H.handedOff("t1");
  assert.equal(await settled(sent), false, "still on its way");
  h.settle(null);
  assert.equal(await sent, null, "moved: it goes");
  assert.equal(H.handingOff("t1"), false);
});

test("a refused handoff says why to every send that waited on it, and none after it waits", async () => {
  const h = held();
  H.handOff("t1", h.answer);
  const sent = [H.handedOff("t1"), H.handedOff("t1")];
  h.settle("Antigravity needs you to sign in");
  assert.deepEqual(await Promise.all(sent), ["Antigravity needs you to sign in", "Antigravity needs you to sign in"]);
  assert.equal(H.handingOff("t1"), false);
  assert.equal(await H.handedOff("t1"), null);
});

test("picked again before the first answered: the latest pick's answer counts", async () => {
  for (const [first, last] of [["refused", null], [null, "refused"]]) {
    const [a, b] = [held(), held()];
    H.handOff("t1", a.answer);
    const sent = H.handedOff("t1");
    H.handOff("t1", b.answer);
    a.settle(first);
    assert.equal(await settled(sent), false, "the first alone lets nothing go");
    assert.equal(H.handingOff("t1"), true);
    b.settle(last);
    assert.equal(await sent, last);
    assert.equal(H.handingOff("t1"), false);
  }
});

// ------------------------------------------------------------------------------------- messages sent behind a handoff

const STUBS = {
  "../sync": "const lineTakesBytes = () => false, mayCrossRelay = () => false, isSlowRelay = () => false, send = () => ({ answer: Promise.resolve({ ok: true }) });",
  "../files/stream": "const directUpload = () => ({ origin: null, ticket: async () => null }), hubPipelinesUploads = () => false, relayFragment = () => 0;",
  "../attach/format": "const plainReason = (r, f) => (typeof r === 'string' && r ? r : f);",
  "../attach/transfer":
    "class UploadStopped extends Error { constructor(n) { super(`Stopped ${n}`); this.name = 'UploadStopped'; } } const DIRECT_UPLOAD_MIN = 1048576; const inTurn = (f) => f(); const pieceBytes = () => 1000; const uploadFile = (...a) => globalThis.__fakeUpload(...a);",
  "../shell/unsaved": "const holdReload = () => () => {};",
  "../shell/Announcer": "const announce = () => {};",
};
const [HO, U, M] = await loadMany(["thread/handingOff", "thread/uploadSend", "thread/composerModel"], STUBS);
const turns = async (n = 8) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
/** Messages sent to `thread` as its composer sends them: what went, and what the device keeps of each. */
function lane(thread) {
  const sent = [];
  const kept = new Map();
  const put = (label, value = [label], handles = []) =>
    U.sendWhenUploaded({
      thread, key: thread, placement: "bubble", how: "send", newThread: null, value, handles, cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, carriesMore: false,
      waitsFor: () => HO.onceHandedOff(thread),
      kept: { put: (text) => void kept.set(label, text), drop: () => void kept.delete(label) },
      dispatch: async (text) => (sent.push(text), null),
    });
  return { sent, kept, put };
}
/** A file still going up, until `finish`. */
function goingUp(name) {
  let finish;
  globalThis.__fakeUpload = () => new Promise((ok, no) => (finish = (kept) => (kept ? ok({ id: `att_${"0".repeat(26)}`, name, mime: "image/png" }) : no(new Error("Couldn't upload")))));
  const handle = new U.UploadHandle(new File([new Uint8Array(4)], name, { type: "image/png" }));
  return { handle, chip: { ...M.attChip(handle.id, name, "image/png"), status: "pending" }, finish: (kept = true) => finish(kept) };
}

test("refused before the message could go: it never goes by itself, whatever it waited on; Retry sends it", async () => {
  // Its handoff refused in the same task it was sent in.
  const now = held();
  HO.handOff("r1", now.answer);
  const a = lane("r1");
  const plain = a.put("plain");
  now.settle("Not signed in");
  await turns();
  assert.deepEqual([plain.phase(), plain.error(), plain.sendFailed(), a.sent], ["error", "Not signed in", true, []]);
  U.retryOutgoing(plain.id);
  await turns();
  assert.deepEqual(a.sent, ["plain"], "asked for by the member, who was told");

  // Its file still going up as it was refused, kept or not after.
  for (const uploads of [true, false]) {
    const h = held();
    const thread = `r2-${uploads}`;
    HO.handOff(thread, h.answer);
    const b = lane(thread);
    const file = goingUp("a.png");
    const item = b.put("with a file", ["see ", file.chip], [file.handle]);
    h.settle("Not signed in");
    await turns();
    assert.equal(HO.handingOff(thread), false, "no longer on its way");
    file.finish(uploads);
    await turns();
    assert.deepEqual([item.phase(), item.error(), b.sent], ["error", "Not signed in", []]);
    U.cancelOutgoing(item.id);
  }

  // Its file failed first: the refusal is said over that, never hidden behind a Retry of the file alone.
  const h = held();
  HO.handOff("r3", h.answer);
  const c = lane("r3");
  const file = goingUp("b.png");
  const item = c.put("with a file", ["see ", file.chip], [file.handle]);
  file.finish(false);
  await turns();
  assert.deepEqual([item.phase(), item.sendFailed()], ["error", false]);
  h.settle("Not signed in");
  await turns();
  assert.deepEqual([item.error(), item.sendFailed(), c.sent], ["Not signed in", true, []]);
  U.cancelOutgoing(item.id);
});

test("two sent behind a refused handoff: the first cancelled, the second still never goes by itself", async () => {
  const h = held();
  HO.handOff("two", h.answer);
  const { sent, put } = lane("two");
  const [first, second] = [put("one"), put("two")];
  h.settle("Not signed in");
  await turns();
  assert.deepEqual([first, second].map((i) => [i.phase(), i.error()]), [["error", "Not signed in"], ["error", "Not signed in"]]);
  U.cancelOutgoing(first.id);
  await turns();
  assert.deepEqual([second.phase(), sent], ["error", []]);
  U.cancelOutgoing(second.id);
  assert.equal(U.outgoing().length, 0);
});

test("taken: they go in order once the thread moved; one picked again meanwhile is waited for too", async () => {
  const [h, later] = [held(), held()];
  HO.handOff("ok", h.answer);
  const { sent, kept, put } = lane("ok");
  put("one");
  put("two");
  HO.handOff("ok", later.answer);
  h.settle(null);
  await turns();
  assert.deepEqual(sent, [], "the latest pick is not answered yet");
  later.settle(null);
  await turns();
  assert.deepEqual(sent, ["one", "two"]);
  assert.equal(kept.size, 0, "theirs is the outbox now");

  // Sent before the pick, its file still going up: it waits for that one as it would go.
  const file = goingUp("c.png");
  put("a file", [file.chip], [file.handle]);
  const after = held();
  HO.handOff("ok", after.answer);
  file.finish();
  await turns();
  assert.equal(sent.length, 2);
  after.settle(null);
  await turns();
  assert.equal(sent.length, 3);
});

test("while it waits it is not being sent: Cancel and Edit take it back, its words on the device until then", async () => {
  const h = held();
  HO.handOff("wait", h.answer);
  const { sent, kept, put } = lane("wait");
  const file = goingUp("d.png");
  const [one, two] = [put("one"), put("two", ["two ", file.chip], [file.handle])];
  await turns();
  assert.deepEqual([one.phase(), two.phase()], ["uploading", "uploading"]);
  assert.deepEqual([...kept], [["one", "one"], ["two", "two "]], "at once, but for a file only this page has");
  file.finish();
  await turns();
  assert.match(kept.get("two"), /^two \[\[pill:att:att_0+:d\.png\]\]$/, "the hub has it now");
  U.cancelOutgoing(one.id);
  assert.deepEqual([...kept.keys()], ["two"]);
  assert.equal(U.editOutgoing(two.id), "wait");
  assert.equal(U.editBackFor("wait").value[0], "two ");
  U.takeEditBack("wait");
  assert.equal(kept.size, 0);
  h.settle(null);
  await turns();
  assert.deepEqual([sent, U.outgoing().length], [[], 0], "taken back: never sent");

  // Refused: kept until the member says what becomes of it.
  const no = held();
  HO.handOff("wait", no.answer);
  const item = put("kept");
  no.settle("Not signed in");
  await turns();
  assert.deepEqual([...kept.keys()], ["kept"]);
  U.retryOutgoing(item.id);
  await turns();
  assert.deepEqual([sent, kept.size], [["kept"], 0]);
});

test("a page gone with words waiting: they come back to their thread's draft, before what it holds, once", async () => {
  const store = new Map();
  const was = { localStorage: Object.getOwnPropertyDescriptor(globalThis, "localStorage"), navigator: Object.getOwnPropertyDescriptor(globalThis, "navigator") };
  const put = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  put("localStorage", { get length() { return store.size; }, key: (i) => [...store.keys()][i] ?? null, getItem: (k) => store.get(k) ?? null, setItem: (k, v) => void store.set(k, String(v)), removeItem: (k) => void store.delete(k) });
  // Each lock's holders and those waiting, first come first served.
  const queues = new Map();
  put("navigator", {
    locks: {
      request: (name, run) => {
        const ran = (queues.get(name) ?? Promise.resolve()).then(run);
        queues.set(name, ran.catch(() => {}));
        return ran;
      },
    },
  });
  try {
    const T = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    const page = () => loadMany(["thread/waitingWords", "drafts"], { "./attach/entities": 'const entityOf = () => undefined; const resolveIds = () => {}; const titleNow = () => "";' });
    const draft = (words, more = {}) => ({ words, dictated: false, cites: [], notes: [], refs: [], pastes: [], ...more });
    const [W1] = await page();
    const [one, two, gone] = [W1.waitingWords(T), W1.waitingWords(T), W1.waitingWords(T)];
    one.put(draft("first", { notes: [{ id: "n1" }] }));
    two.put(draft("second", { dictated: true }));
    gone.put(draft("sent since"));
    gone.drop();

    const [W2, D2] = await page();
    D2.keepDraft(T, "typed after");
    assert.deepEqual(D2.draftedThreads(), [T], "never drawn as a draft of its own");
    const given = W2.giveBackWaiting();
    await turns();
    assert.equal(D2.draftOf(T), "typed after", "its page still runs: it will send them");

    // The page goes, and its lock with it.
    for (const name of queues.keys()) queues.set(name, Promise.resolve());
    void given;
    const [W3, D3] = await page();
    await W3.giveBackWaiting();
    assert.equal(D3.draftOf(T), "first\n\nsecond\n\ntyped after");
    assert.deepEqual([D3.partOf("notes", T), D3.dictatedOf(T)], [[{ id: "n1" }], true]);
    assert.ok(![...store.keys()].some((k) => k.includes("waiting:")), [...store.keys()].join());
    await W3.giveBackWaiting();
    assert.equal(D3.draftOf(T), "first\n\nsecond\n\ntyped after", "once");
  } finally {
    for (const [name, d] of Object.entries(was)) d ? Object.defineProperty(globalThis, name, d) : delete globalThis[name];
  }
});
