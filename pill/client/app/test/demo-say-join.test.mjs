// What comes into a thread from outside its turns while one is still told there (the demo's `/__demo/say`: a line's
// message, one an older node kept) joins that turn: it never ends it, so the thread runs on until the turn's own end,
// and the next message sent there is taken by a turn of its own and written. A turn of its own told beside the hub's
// ended the hub's turn early (an end names no turn); the hub's own end, come later, then ended the next turn the hub
// started before it was told, its message taken from the queue and never written (attachment-chips' "Words alone").

import { test } from "node:test";
import assert from "node:assert/strict";
import { openAppWithRoom as openApp, ownThread } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("a line's message that comes in mid-turn joins it: the turn runs to its own end, and the next message is written", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const { id } = await ownThread(app, "A line's message mid-turn");
    const row = `__pill.the().row('thread', ${J(id)})`;
    const where = async () => J(await app.run(`(() => { const r = ${row}; const w = __pill.the().thread(${J(id)}); return { state: r?.state, queued: (r?.queued ?? []).map((q) => q.text), last: w?.last, tail: (w?.pieces ?? []).slice(-6).map((p) => [p.seq, p.turn?.mark ?? p.entry?.kind, String(p.entry?.text ?? '').slice(0, 30)]) }; })()`));
    const said = (text) => `(__pill.the().thread(${J(id)})?.pieces ?? []).some((p) => p.entry?.kind === 'message' && p.entry?.from?.kind === 'member' && p.entry.text === ${J(text)})`;

    // A reply streamed for several seconds: still being told when the line's message comes in.
    const ASK = "show me a long stream 12";
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(ASK)} }).answer`);
    assert.equal(sent.ok, true, J(sent));
    await app.until(`(() => { const r = ${row}; return r?.state === 'running' && (__pill.the().thread(${J(id)})?.pieces ?? []).some((p) => /Part 1\\b/.test(String(p.entry?.text ?? ''))); })()`, 30_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await where()}`);
    });

    // Answered once it is sent on the node's line; the hub keeps it a moment later, so it is waited for below.
    const line = "On the line: the photo from this morning";
    const said2 = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, {
      method: "POST",
      body: J({ thread: id, entries: [{ kind: "message", from: { kind: "contact", contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, text: line }] }),
    }).then((r) => r.json());
    assert.equal(said2.ok, true, J(said2));
    await app.until(`(__pill.the().thread(${J(id)})?.pieces ?? []).some((p) => p.entry?.text === ${J(line)})`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await where()}`);
    });
    // The turn is not over: the line's message ended nothing, and the stream is still coming.
    await sleep(500);
    assert.equal(await app.run(`${row}?.state`), "running", `still running after the line's message: ${await where()}`);

    // Its own end, then a message of the member's: a turn of its own takes it, and its words are written.
    await app.until(`(() => { const r = ${row}; return !!r && r.state !== 'running' && r.state !== 'queued' && !(r.queued ?? []).length; })()`, 90_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await where()}`);
    });
    const NEXT = "Words after the stream";
    const next = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(NEXT)} }).answer`);
    assert.equal(next.ok, true, J(next));
    await app.until(said(NEXT), 30_000).catch(async (e) => {
      throw new Error(`the next message's copy, written by its own turn: ${e.message}: ${await where()}`);
    });
  } finally {
    await app.close();
  }
});

test("a turn stopped before the demo tells it is never told: the thread stays stopped, no turn of its own opened in it", { timeout: 120_000 }, async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // Stopped the moment it runs, several times over: the demo looks for new turns every 700 ms, so most of these land
    // before it tells the turn. Told all the same, its start came after its end and opened a turn that ran for half a
    // minute (composer-ux-v2's "Stop pressed at once").
    let early = 0;
    for (let i = 0; i < 6; i++) {
      const { id } = await ownThread(app, `Stopped before it is told ${i}`);
      const got = await app.run(`(async () => {
        const p = __pill.the(), row = () => p.row('thread', ${J(id)});
        const sent = await p.send("thread.send", { thread: ${J(id)}, text: "show me live work" }).answer;
        for (const end = Date.now() + 30_000; row()?.state !== 'running' && Date.now() < end; ) await new Promise((r) => setTimeout(r, 5));
        const turn = row()?.turn ?? null, told = Number(row()?.last_seq ?? 0);
        const stopped = await p.send("thread.interrupt", { thread: ${J(id)} }).answer;
        return { sent: sent.ok, turn, told, stopped: stopped.ok };
      })()`);
      assert.ok(got.sent && got.turn && got.stopped, J(got));
      if (got.told === 0) early++;
      const row = `__pill.the().row('thread', ${J(id)})`;
      await app.until(`(${row})?.state !== 'running'`, 8_000);
      // Past the demo's next looks for turns.
      for (const end = Date.now() + 2_500; Date.now() < end; await sleep(100)) {
        const now = await app.run(`({ state: (${row})?.state, turn: (${row})?.turn ?? null })`);
        assert.ok(now.state !== "running" && !now.turn, `stopped, and stays so: ${J({ i, got, now })}`);
      }
    }
    assert.ok(early > 0, "the premise: one at least stopped before it was told");
  } finally {
    await app.close();
  }
});

test("the demo says nothing for a turn that is over, or for one named by no id: a failure each time, and nothing of it in the transcript", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const { id } = await ownThread(app, "Said for a turn that is over");
    const row = `__pill.the().row('thread', ${J(id)})`;
    /** What is written after piece `after`: each piece's mark, or its words. */
    const written = (after) => app.run(`(__pill.the().thread(${J(id)})?.pieces ?? []).filter((p) => p.seq > ${after}).map((p) => p.turn?.mark ?? p.entry?.text ?? p.entry?.kind)`);
    const say = async (text, turn) => {
      const answer = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, {
        method: "POST",
        // `turn` left out of the JSON where it is undefined: none named.
        body: J({ thread: id, turn, entries: [{ kind: "message", from: { kind: "contact", contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, text }] }),
      });
      return { status: answer.status, ...(await answer.json()) };
    };

    // A turn told to its end, and the id the node knew it by: `turn:<thread>:<turn>:<message>`.
    const sent = await app.run(`(async () => {
      const p = __pill.the(), row = () => p.row('thread', ${J(id)});
      const sent = await p.send("thread.send", { thread: ${J(id)}, text: "A turn of its own" }).answer;
      for (const end = Date.now() + 30_000; !row()?.turn && Date.now() < end; ) await new Promise((r) => setTimeout(r, 5));
      return { ok: sent.ok, message: sent.output?.message ?? null, turn: row()?.turn ?? null };
    })()`);
    assert.ok(sent.ok && sent.message && sent.turn, J(sent));
    await app.until(`(() => { const r = ${row}, w = __pill.the().thread(${J(id)}); return !!r && r.state !== 'running' && !r.turn && w?.pieces.at(-1)?.turn?.mark === 'ended'; })()`, 60_000);
    const before = await app.run(`__pill.the().thread(${J(id)}).last`);

    const over = `turn:${id}:${sent.turn}:${sent.message}`;
    for (const [turn, why] of [[over, /is not open in/], ["turn:none", /is not open in/], [123, /no turn's id/], ["", /no turn's id/], [{}, /no turn's id/], [null, /no turn's id/]]) {
      const got = await say(`Refused: ${J(turn)}`, turn);
      assert.equal(got.status, 500, J({ turn, got }));
      assert.equal(got.ok, false, J({ turn, got }));
      assert.match(got.error, why, J({ turn, got }));
    }

    // With no `turn` it is said, in a turn of its own here. It comes after all that was refused, so once its end is in the
    // transcript anything written for those would be there before it.
    const line = "Said for no turn in particular";
    const said = await say(line);
    assert.ok(said.status === 200 && said.ok === true, J(said));
    await app.until(`(() => { const all = __pill.the().thread(${J(id)})?.pieces ?? [], at = all.findIndex((p) => p.entry?.text === ${J(line)}); return at >= 0 && all.slice(at).some((p) => p.turn?.mark === 'ended'); })()`, 10_000);
    assert.deepEqual(await written(before), ["started", line, "ended"], "that line's own turn, and nothing else");
  } finally {
    await app.close();
  }
});
