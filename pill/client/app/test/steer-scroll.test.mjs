// While a turn runs (B18): Send gives the words to the running turn and draws them in the thread at once, however
// long the node holds them; Queue holds them for the next turn, in the Queued tray, and never steers; a refused steer
// takes its bubble back and gives the words back. Typing in the composer (B21), one line or many, growing and
// shrinking it, never moves the thread: held at its end it stays there, scrolled up it keeps the turn being read.
// Real keys and clicks over the browser's own protocol, against a real hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openAppWithRoom as openApp, rows } from "./browser.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
/** What asks the stand-in node for a turn played piece by piece and held open, word for word (demo/seed.mjs `LIVE_ASK`). */
const LIVE_ASK = "show me live work";
/** How long a message no turn takes is drawn as sent before the queue lists it (thread/pending.ts `SETTLE_MS`). */
const SETTLE_MS = 15_000;
/** How long one whose turn was refused still is (thread/pending.ts `AHEAD_MS`). */
const AHEAD_MS = 3_000;

async function eventually(f, what, ms = 15_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await sleep(150);
  }
}

/** Real input: typed text, a key, a click at an element's centre. */
function keys(app) {
  const key = async (k, { shift = false } = {}) => {
    const codes = { Enter: 13, Backspace: 8, PageUp: 33 };
    const base = { key: k, code: k, windowsVirtualKeyCode: codes[k], nativeVirtualKeyCode: codes[k], modifiers: shift ? 8 : 0 };
    await app.send("Input.dispatchKeyEvent", { type: k === "Enter" ? "keyDown" : "rawKeyDown", ...base, ...(k === "Enter" ? { text: "\r", unmodifiedText: "\r" } : k === "Backspace" ? { commands: ["deleteBackward"] } : {}) });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
  };
  return {
    key,
    type: async (text) => {
      for (const ch of text) {
        if (ch === "\n") await key("Enter", { shift: true });
        else await app.send("Input.insertText", { text: ch });
      }
    },
    click: async (selectorExpr) => {
      const at = await app.run(`(() => { const r = (${selectorExpr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    },
    /** A mouse button pressed (and later let go) at the middle of what `selectorExpr` names. */
    mouse: async (selectorExpr, type) => {
      const at = await app.run(`(() => { const r = (${selectorExpr}).getBoundingClientRect(); return { x: r.left + r.width * 0.4, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    },
    wheel: async (selectorExpr, deltaY) => {
      const at = await app.run(`(() => { const r = (${selectorExpr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY });
    },
  };
}

const frames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 30))))`;
// The Queued tray is folded until opened (T5, Composer.tsx `Queued`): its rows (`.qt`) are drawn only once its head is
// open, and it folds again each time it is drawn anew. Opened wherever it is read, so a listing is never missed.
const UNFOLD = `for (const h of document.querySelectorAll('.th .qs .qh[aria-expanded=false]')) h.click();`;

test("Send while a turn runs draws the steer at once and keeps it; Queue only queues; a refused steer gives the words back", { timeout: 400_000 }, async (t) => {
  // Four live turns of about 30 s and the waits between them: some three minutes, past `npm test`'s own limit.
  const app = await openApp({ signal: t.signal });
  const input = keys(app);
  try {
    // The first message of a new thread, from Home's composer (deliver()): from Send, through the hop to the hub's id in
    // its queue, to its turn or the queue (its model may wait for a slot), it is drawn in one place at a time (Review 2
    // P1-1: it was drawn as sent and listed as queued at once).
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#nt-t') && !!document.querySelector('#msg') && !document.querySelector('#th-title')`, 15_000);
    const opening = "Plan the launch week.";
    await app.run(`(() => {
      window.__first = { most: 0, seen: [], queued: [] };
      const sent = () => [...document.querySelectorAll('.th article.me')].filter((e) => e.textContent.includes(${J(opening)})).length;
      const listed = () => [...document.querySelectorAll('.th .qs .qt')].some((e) => e.textContent.includes(${J(opening)}));
      const unfold = () => { ${UNFOLD} };
      const places = () => sent() + (listed() ? 1 : 0);
      window.__sent = sent;
      window.__places = places;
      window.__firstObserver = new MutationObserver(() => {
        unfold();
        const n = places();
        window.__first.most = Math.max(window.__first.most, n);
        if (n > 1) window.__first.seen.push([...document.querySelectorAll('.th article.me, .th .qs .qt')].map((e) => e.className + (e.dataset.pending ? '#' + e.dataset.pending : '')));
        // Listed as queued: only once no turn has taken it within the settle time, or its turn was refused; never on its
        // way to a turn.
        if (listed() && window.__first.queued.length < 10) {
          const id = (location.hash.match(/thr_[0-9A-Z]+/) ?? [])[0];
          const row = id ? __pill.the().row('thread', id) : null;
          window.__first.queued.push({ state: row?.state ?? null, how: row?.last_turn?.how ?? null, after: Math.round(performance.now() - (window.__first.at ?? 0)) });
        }
      });
      window.__firstObserver.observe(document.body, { childList: true, subtree: true, characterData: true });
      return true;
    })()`);
    await app.run(`document.querySelector('#msg').focus()`);
    await input.type(opening);
    await app.run(`(window.__first.at = performance.now(), true)`);
    await input.key("Enter");
    const home = await app.until(`(location.hash.match(/thr_[0-9A-Z]+/) ?? [])[0]`, 15_000);
    // Drawn as sent (in the thread, not the Queued tray) within a moment of Send.
    await app.until(`window.__sent() === 1`, 5_000);
    // Past the queue's settle time: drawn as sent, then (still waiting for its turn) listed as queued, or its copy.
    await sleep(18_000);
    const first = await app.run(`(window.__firstObserver.disconnect(), { ...window.__first, now: window.__places(), state: __pill.the().row('thread', ${J(home)})?.state })`);
    assert.deepEqual({ most: first.most, now: first.now }, { most: 1, now: 1 }, `the first message drawn in one place at a time: ${J(first)}`);
    // In one place, and the right one: drawn as sent from Send; listed as queued only where no turn took it within the
    // settle time (its turn waits for a slot, or none can start), or a few seconds after its turn was refused (here: no
    // harness is named for it; #58688), never while a turn runs to take it.
    assert.deepEqual(first.queued.filter((x) => x.after < (x.how === "failed" ? AHEAD_MS : SETTLE_MS) - 1_000 || x.state === "running"), [], `never listed as queued on its way to a turn: ${J(first)}`);
    if (first.state === "running" || !first.queued.length) assert.equal(await app.run(`window.__sent()`), 1, `drawn as sent, not queued: ${J(first)}`);
    // Its wait cancelled, so it holds no slot from the turns below.
    if (await app.run(`!![...document.querySelectorAll('.th .slw button')].find((b) => b.textContent.trim() === 'Cancel wait')`)) {
      await app.run(`[...document.querySelectorAll('.th .slw button')].find((b) => b.textContent.trim() === 'Cancel wait').click()`);
      await eventually(() => rows(app.hub, "thread").find((x) => x.id === home)?.state !== "queued", "its wait cancelled", 15_000);
    }

    // A thread of its own whose turns the stand-in plays piece by piece and holds open (demo/seed.mjs `liveWork`):
    // each step below starts one, and fails if it has ended before the step is done.
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Steer and queue", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const id = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(id)})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await app.until(`document.querySelector('#th-title') && !!document.querySelector('.th #msg') && location.hash.includes(${J(id)})`, 15_000);
    const state = () => rows(app.hub, "thread").find((x) => x.id === id)?.state;
    const queueButton = `[...document.querySelectorAll('.th .sendc button')].find((b) => b.textContent.trim() === 'Queue')`;
    /** A new turn that runs for a while (about 30 s): the composer steers while it does. */
    const live = async () => {
      await eventually(() => state() !== "running" && !(rows(app.hub, "thread").find((x) => x.id === id)?.queued ?? []).length, "the last turn over", 60_000);
      // Sent from the composer, as a person sends it (a message the thread takes at once).
      await app.run(`(() => { const t = document.querySelector('.th #msg'); t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true })); t.focus(); return true; })()`);
      await input.type(LIVE_ASK);
      await input.key("Enter");
      await eventually(() => state() === "running", "the live turn running", 30_000);
      await app.until(`!!${queueButton}`, 20_000);
      await app.run(`(window.__said = [], true)`);
    };
    const running = (what) => assert.equal(state(), "running", `the turn still runs: ${what}`);
    await live();

    // Every steer and send the page makes, passed through to the hub unless a refusal is asked for; and, for each
    // watched words, the most places the thread ever drew them at once (a bubble, its copy, the Queued tray).
    await app.run(`(() => {
      const t = __pill.the();
      const real = t.send.bind(t);
      window.__real = real;
      window.__said = [];
      window.__refuse = null;
      // A refusal answered only once the turn has ended (the page still showed it running when the steer went).
      window.__late = false;
      t.send = (name, args, opts) => {
        if (name === 'thread.steer' || name === 'thread.send') window.__said.push([name === 'thread.steer' ? 'steer' : 'send', args.text]);
        if (name === 'thread.steer' && window.__refuse) {
          const r = window.__refuse;
          const no = { id: 'stub', ok: false, reason: r.reason, rejected: r };
          const over = () => new Promise((done) => { const h = setInterval(() => { if (t.row('thread', args.thread)?.state !== 'running') (clearInterval(h), done(no)); }, 50); });
          return { id: 'stub', answer: window.__late ? over() : Promise.resolve(no) };
        }
        return real(name, args, opts);
      };
      window.__most = {};
      window.__dup = {};
      // Each bubble or copy in the thread is a place; the Queued tray is one place however it lists it.
      const count = (w) => [...document.querySelectorAll('.th article.me')].filter((e) => e.textContent.includes(w)).length + ([...document.querySelectorAll('.th .qs .qt')].some((e) => e.textContent.includes(w)) ? 1 : 0);
      window.__watch = (w) => {
        const n = count(w);
        if (n > 1) (window.__dup[w] ??= []).push([...document.querySelectorAll('.th article.me, .th .qs .qt')].filter((e) => e.textContent.includes(w)).map((e) => e.className + (e.dataset.pending ? '#' + e.dataset.pending : '')));
        window.__most[w] = Math.max(window.__most[w] ?? 0, n);
      };
      new MutationObserver(() => { ${UNFOLD} for (const w of Object.keys(window.__most)) window.__watch(w); }).observe(document.querySelector('.th'), { childList: true, subtree: true, characterData: true });
      return true;
    })()`);
    const bubble = (w) => `[...document.querySelectorAll('.th article.me.me-snt')].some((e) => e.textContent.includes(${J(w)}))`;
    const copy = (w) => `[...document.querySelectorAll('.th article.me:not(.me-snt)')].some((e) => e.textContent.includes(${J(w)}))`;
    // Read only once a folded tray has drawn its rows (a frame after it is opened), so "not in the tray" is never read off a folded head.
    const inTray = (w) => `(async () => { if (document.querySelector('.th .qs .qh[aria-expanded=false]')) { ${UNFOLD} await ${frames}; } return [...document.querySelectorAll('.th .qs .qt')].some((e) => e.textContent.includes(${J(w)})); })()`;
    const watch = (w) => app.run(`(window.__most[${J(w)}] = 0, window.__watch(${J(w)}), true)`);
    const most = async (w, what) => assert.equal(await app.run(`window.__most[${J(w)}]`), 1, `${what}: ${J(await app.run(`window.__dup`))}`);

    step("Send (Enter) while it runs: thread.steer only, drawn at once, kept while the node holds it");
    const steer = "Check the worker's role before the retry.";
    await watch(steer);
    await app.run(`document.querySelector('.th #msg').focus()`);
    // Shift+Enter is a new line, never a send.
    await input.type("first line\nsecond");
    assert.equal(await app.run(`document.querySelector('.th #msg').value`), "first line\nsecond");
    assert.deepEqual(await app.run(`window.__said`), [], "Shift+Enter sent nothing");
    await app.run(`(document.querySelector('.th #msg').select(), true)`);
    await input.type(steer);
    await input.key("Enter");
    // Drawn before any answer could come back.
    await app.until(bubble(steer), 500);
    assert.equal(await app.run(`document.querySelector('.th #msg').value`), "");
    await sleep(800);
    assert.deepEqual(await app.run(`window.__said`), [["steer", steer]], "a steer alone: no message as well");
    assert.equal(await app.run(inTray(steer)), false, "not in the Queued tray");
    // The stand-in node holds every steer (it never echoes one): kept past the queue's settle time while the turn runs.
    for (let i = 1; i <= 8; i++) {
      await sleep(2_000);
      running(`${i * 2} s after the steer`);
      assert.equal(await app.run(bubble(steer)), true, `still drawn ${i * 2} s on`);
    }
    await most(steer, "never drawn twice");

    step("Queue (a real click) while it runs: thread.send only, in the Queued tray, never drawn as sent");
    await live();
    const queued = "Then time the cold start.";
    await watch(queued);
    await app.run(`(window.__said = [], document.querySelector('.th #msg').focus(), true)`);
    await input.type(queued);
    await input.click(queueButton);
    assert.equal(await app.run(bubble(queued)), false, "never drawn as a steer");
    await app.until(inTray(queued), 10_000);
    await eventually(() => (rows(app.hub, "thread").find((x) => x.id === id)?.queued ?? []).some((m) => m.text === queued), "held by the hub for the next turn");
    // The hub's row takes the place of the device's own copy of it meanwhile (its id changes): still only queued.
    await sleep(2_000);
    running("while the message waits");
    assert.equal(await app.run(inTray(queued)), true, "still in the tray");
    assert.equal(await app.run(bubble(queued)), false, "not drawn as sent while it waits");
    assert.deepEqual(await app.run(`window.__said`), [["send", queued]], "a message alone: never a steer, never sent twice");
    assert.equal(await app.run(`document.querySelector('.th #msg').value`), "");
    await most(queued, "drawn in one place");

    step("a steer refused as a conflict while the turn still runs: sent as a message, queued, drawn once");
    await live();
    const late = "Use the staging cluster.";
    await watch(late);
    await app.run(`(window.__said = [], window.__refuse = { why: 'conflict', reason: 'no turn is running in this thread; send the message instead' }, document.querySelector('.th #msg').focus(), true)`);
    await input.type(late);
    await input.key("Enter");
    await app.until(`window.__said.some(([k, w]) => k === 'send' && w === ${J(late)})`);
    assert.deepEqual(await app.run(`window.__said`), [["steer", late], ["send", late]]);
    await app.until(inTray(late), 10_000);
    await sleep(1_500);
    running("after the fallback");
    assert.equal(await app.run(bubble(late)), false, "it waits in the queue: no bubble");
    await most(late, "the bubble and the queue never both");
    assert.equal(await app.run(`document.querySelector('.th #msg').value`), "");
    assert.equal(await app.run(`!!document.querySelector('.th .cmpw[data-refused]')`), false);

    step("any other refusal: the bubble goes, the words come back with why");
    const kept = "Also check the retry budget.";
    await app.run(`(window.__said = [], window.__refuse = { why: 'invalid', reason: 'a message tags at most 4 roles or models' }, document.querySelector('.th #msg').focus(), true)`);
    await input.type(kept);
    await input.key("Enter");
    const back = await app.until(`(() => { const a = document.querySelector('.th .cmpw[data-refused]'); return a && { value: document.querySelector('.th #msg').value, why: a.textContent }; })()`);
    running("when the refusal came");
    assert.equal(back.value, kept);
    assert.ok(back.why.trim(), J(back));
    // Drawn with no live region (the composer goes inert whole behind a modal): said at once by the app's announcer.
    assert.equal(await app.run(`document.querySelector('.th .cmpw[data-refused]').getAttribute('role')`), null);
    await app.until(`(document.querySelector('[data-announcer=urgent]')?.textContent ?? '') === ${J(back.why.trim())}`, 5_000);
    assert.equal(await app.run(bubble(kept)), false, "its bubble is taken back");
    assert.deepEqual(await app.run(`window.__said`), [["steer", kept]]);
    await app.run(`(() => { const t = document.querySelector('.th #msg'); t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);

    step("a steer refused as a conflict once the turn has ended: its bubble stands for the message until its copy");
    await live();
    const after = "Then write up what changed.";
    await watch(after);
    await app.run(`(window.__said = [], window.__late = true, window.__refuse = { why: 'conflict', reason: 'no turn is running in this thread; send the message instead' }, document.querySelector('.th #msg').focus(), true)`);
    await input.type(after);
    await input.key("Enter");
    await app.until(bubble(after), 500);
    // The turn ends; the refusal comes; the words go as a message the thread takes at once, under the same bubble.
    await app.until(`window.__said.some(([k, w]) => k === 'send' && w === ${J(after)})`, 60_000);
    assert.deepEqual(await app.run(`window.__said`), [["steer", after], ["send", after]]);
    await app.until(copy(after), 30_000);
    await sleep(1_000);
    assert.equal(await app.run(bubble(after)), false, "its copy took its place");
    assert.equal(await app.run(inTray(after)), false);
    await most(after, "the bubble, the queue and the copy: never two at once");
    // Every message sent to start a turn has its copy, and none is left drawn as sent beside it.
    assert.equal(await app.run(`[...document.querySelectorAll('.th article.me.me-snt')].filter((e) => e.textContent.includes(${J(LIVE_ASK)})).length`), 0, "no bubble left beside a copy");
  } finally {
    await app.close();
  }
});

test("typing in the composer never moves the thread: held at its end, or scrolled up to an earlier turn", async (t) => {
  const app = await openApp({ long: 1, entries: 400, width: 1280, height: 800, signal: t.signal });
  const input = keys(app);
  try {
    const project = app.world.projects[0];
    const id = app.world.long[0];
    assert.ok(id, "a long thread was seeded");
    // Its history is told once its first turn ends, then its last turn is stopped.
    await eventually(() => {
      const t = rows(app.hub, "thread").find((x) => x.id === id);
      return t && Number(t.last_seq ?? 0) > 300 && !t.turn && t.state !== "running";
    }, "the long history told", 120_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
    const msgs = `document.querySelector('.th .msgs')`;
    const gap = `(${msgs}.scrollHeight - ${msgs}.scrollTop - ${msgs}.clientHeight)`;
    await app.until(`${msgs} && ${msgs}.scrollHeight > ${msgs}.clientHeight * 4 && ${gap} < 2`, 30_000);
    await app.run(frames);
    assert.equal(await app.run(`!!document.querySelector('.th .vsp')`), true, "a long thread: only the turns near the screen are drawn");

    // The most the thread was ever away from its end when it scrolled, and whether Jump to latest showed.
    await app.run(`(() => {
      window.__sc = { worst: 0, away: false };
      const s = ${msgs};
      // Moved up and left away from the end, as Thread's onScroll reads a reader scrolling away (what B21 did). The
      // field growing by several lines in one frame can leave a scroll event a few lines short of the end before the
      // thread is put back at it, unpainted: the scroll never moved up for that.
      window.__sc.far = [];
      let last = s.scrollTop;
      s.addEventListener('scroll', () => {
        const g = s.scrollHeight - s.scrollTop - s.clientHeight;
        if (s.scrollTop < last - 2 && g >= 40) window.__sc.far.push({ g: Math.round(g), up: Math.round(last - s.scrollTop), field: Math.round(document.querySelector('.th #msg').getBoundingClientRect().height) });
        window.__sc.worst = Math.max(window.__sc.worst, s.scrollTop < last - 2 ? g : 0);
        last = s.scrollTop;
      });
      new MutationObserver(() => { if (document.querySelector('.th .desk-dn')) window.__sc.away = true; }).observe(document.querySelector('.th'), { childList: true, subtree: true });
      return true;
    })()`);
    const field = `document.querySelector('.th #msg')`;
    const height = async () => app.run(`${field}.getBoundingClientRect().height`);
    await app.run(`${field}.focus()`);

    step("held at its end: one line typed, key by key");
    await input.type("Check the artifact store again");
    await app.run(frames);
    const one = await height();
    assert.ok((await app.run(gap)) <= 1, `at the end after one line: ${await app.run(gap)}`);

    step("held at its end: grown line by line to the field's limit, typed into, then shrunk");
    await input.type("\nagainst today's numbers\nand yesterday's\nand last week's\nline five\nline six\nline seven\nline eight\nline nine\nline ten\nline eleven");
    await app.run(frames);
    const tall = await height();
    assert.ok(tall > one + 100, `the field grew: ${one} -> ${tall}`);
    assert.ok((await app.run(gap)) <= 1, `at the end once grown: ${await app.run(gap)}`);
    // Every key into a tall field measures it again (where the thread used to be left up and away).
    await input.type(" and more words on the last line");
    await app.run(frames);
    assert.ok((await app.run(gap)) <= 1, `at the end while typing into a tall field: ${await app.run(gap)}`);
    for (let i = 0; i < 120; i++) await input.key("Backspace");
    await app.run(frames);
    assert.ok((await height()) < tall, "the field shrank");
    assert.ok((await app.run(gap)) <= 1, `at the end once shrunk: ${await app.run(gap)} ${J(await app.run(`({ sc: window.__sc, field: document.querySelector('.th #msg').getBoundingClientRect().height, value: document.querySelector('.th #msg').value.length, h: ${msgs}.scrollHeight, c: ${msgs}.clientHeight, top: ${msgs}.scrollTop, jump: !!document.querySelector('.th .desk-dn') })`))}`);
    const sc = await app.run(`window.__sc`);
    assert.deepEqual(sc.far, [], `never moved up and away from the end: ${J(sc)}`);
    assert.equal(sc.away, false, "Jump to latest never showed");

    step("scrolled up to an earlier turn: typing, growing and shrinking keep that turn where it is");
    await app.run(`(${field}.value = '', ${field}.dispatchEvent(new InputEvent('input', { bubbles: true })), true)`);
    await app.run(frames);
    for (let i = 0; i < 4; i++) await input.wheel(msgs, -700);
    await app.until(`${gap} > 1500`, 5_000);
    await app.run(frames);
    await app.run(frames);
    const anchor = await app.run(`(() => {
      const s = ${msgs};
      const top = s.getBoundingClientRect().top;
      const a = [...s.querySelectorAll(':scope > [data-k]')].find((e) => e.getBoundingClientRect().bottom > top + 40);
      return { k: a.dataset.k, off: a.getBoundingClientRect().top - top };
    })()`);
    const where = `(() => { const s = ${msgs}; const a = s.querySelector(':scope > [data-k="' + ${J(anchor.k)} + '"]'); return a ? a.getBoundingClientRect().top - s.getBoundingClientRect().top : null; })()`;
    const kept = async (what) => {
      await app.run(frames);
      const off = await app.run(where);
      assert.ok(off !== null && Math.abs(off - anchor.off) <= 2, `${what}: the turn read stays put (${anchor.off} -> ${off})`);
      assert.ok((await app.run(gap)) > 1000, `${what}: still scrolled up`);
    };
    await app.run(`${field}.focus()`);
    await input.type("A question about this turn");
    await kept("one line typed");
    await input.type("\nsecond\nthird\nfourth\nfifth\nsixth\nseventh\neighth\nninth\ntenth");
    await kept("grown to its limit");
    await input.type(" more");
    await kept("typed into a tall field");
    for (let i = 0; i < 80; i++) await input.key("Backspace");
    await kept("shrunk");

    // P2-1: while the thread grows at its end (a turn streaming in), a scroll up the reader makes is theirs, however it
    // comes: a pointer held on the thread a while before the scroll, or keys after a click on a turn's words.
    await app.run(`(() => {
      const s = ${msgs};
      window.__grow = (px) => {
        let d = s.querySelector(':scope > .t-grow');
        if (!d) (d = document.createElement('div')), (d.className = 't-grow'), (d.style.height = '0px'), s.append(d);
        d.style.height = parseFloat(d.style.height) + px + 'px';
      };
      return true;
    })()`);
    const pinned = async (what) => {
      await app.run(`(${field}.value = '', ${field}.dispatchEvent(new InputEvent('input', { bubbles: true })), true)`);
      if (await app.run(`!!document.querySelector('.th .desk-dn')`)) await app.run(`document.querySelector('.th .desk-dn').click()`);
      await app.until(`${gap} <= 1 && !document.querySelector('.th .desk-dn')`, 5_000);
      await app.run(frames);
      // Jump to latest holds the thread at its end for 250 ms on purpose (Thread.tsx `onJump`: a flick still coasting),
      // whatever scrolls it with no input of the reader's. Past that, however fast the page was drawn.
      await sleep(400);
      step(what);
    };
    const stays = async (what) => {
      // Where the reader's scroll up left it (turns that got shorter may have brought the end up to it since: the page's
      // own clamp, never a write of the thread's).
      const left = await app.run(gap);
      // More streams in after it: never pulled back to the end. Every pixel of it lands below the reader.
      for (let i = 0; i < 5; i++) await app.run(`(window.__grow(60), ${frames})`);
      await sleep(300);
      const now = await app.run(gap);
      assert.ok(now >= left + 300 - 2, `${what}: none of what came in after followed (${left} -> ${now} from the end)`);
      assert.ok(now > 300, `${what}: left where the reader took it (${now} from the end)`);
      assert.equal(await app.run(`!!document.querySelector('.th .desk-dn')`), true, `${what}: Jump to latest offered`);
    };

    await pinned("a scroll up with no input as the turn grows (find in the page, a screen reader): the reader's");
    // Content growing below never moves the scroll up: a scroll up in the same frames is never the end clamping.
    await app.run(`(window.__growing = setInterval(() => window.__grow(12), 16), true)`);
    await sleep(150);
    await app.run(`(window.__grow(12), ${msgs}.scrollTop -= 600, true)`);
    await sleep(500);
    await app.run(`(clearInterval(window.__growing), true)`);
    await stays("no input, growing");

    // A scroll up in the same frame the turns get shorter reads as the end clamping: only the reader's own input tells
    // it apart. Each step below has nothing else to go on.
    await app.run(`(${msgs}.querySelector(':scope > .t-grow').style.height = '400px', true)`);
    await pinned("a pointer held on the thread while the composer had the focus, then a scroll up as the turns get shorter");
    await app.run(`${field}.focus()`);
    await input.mouse(msgs, "mousePressed");
    assert.equal(await app.run(`document.activeElement !== ${field}`), true, "the press took the focus from the composer (its blur)");
    await sleep(1_500);
    await app.run(`(window.__grow(-100), ${msgs}.scrollTop -= 600, true)`);
    await stays("held pointer");
    await input.mouse(msgs, "mouseReleased");
    await app.run(frames);
    assert.ok((await app.run(gap)) > 300, "let go: still where the reader left it");

    await app.run(`(${msgs}.querySelector(':scope > .t-grow').style.height = '1500px', true)`);
    await pinned("a click on a turn's words, then Page Up as the turns get shorter frame after frame");
    await input.mouse(msgs, "mousePressed");
    await input.mouse(msgs, "mouseReleased");
    await sleep(1_500);
    assert.equal(await app.run(`document.activeElement === document.body`), true, "the focus is the page's");
    // Shorter by less than a page in all (about 340px over the ~950ms below), so the Page Up is still the reader's way
    // up from the end once they are done: shrunk by more than a page, the page's own clamp brings the end up to the
    // reader and the gap reads only what streams in after (it read so on base too, but for the 44px a band once took
    // from the pane as the end was let go of).
    await app.run(`(window.__growing = setInterval(() => window.__grow(-6), 16), true)`);
    await sleep(150);
    await input.key("PageUp");
    await sleep(800);
    await app.run(`(clearInterval(window.__growing), true)`);
    await stays("Page Up");

    // And typing still never moves it, back at the end.
    await app.run(`(${msgs}.querySelector(':scope > .t-grow')?.remove(), true)`);
    await pinned("B21 again, held at the end: one line, grown, shrunk");
    await app.run(`${field}.focus()`);
    await input.type("Once more\nwith\nfive\nlines\nhere");
    await app.run(frames);
    assert.ok((await app.run(gap)) <= 1, `at the end once grown again: ${await app.run(gap)}`);
    for (let i = 0; i < 25; i++) await input.key("Backspace");
    await app.run(frames);
    assert.ok((await app.run(gap)) <= 1, `at the end once shrunk again: ${await app.run(gap)}`);
    assert.equal(await app.run(`!!document.querySelector('.th .desk-dn')`), false, "never let go of the end");
  } finally {
    await app.close();
  }
});
