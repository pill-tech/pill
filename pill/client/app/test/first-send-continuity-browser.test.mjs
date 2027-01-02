// New thread's first send, as a person sees it (wiki design/silky-motion/switch-and-send, slice C): every part of the
// thread is at its last place in the first frame that shows it, and stays there until the reply begins. The worker's
// answers are held 300 ms, as a phone's are (~270 ms in the owner's recording), and every frame drawn meanwhile is read:
//
// - S1: the head, the message, its time, the reply's sender and the live line never move, nor does the composer (a phone);
// - S2: no frame without a composer;
// - S3: "Loading…", "Choose a model" and "New thread" never shown after Send;
// - S4: the composer never cut off by what holds it, the keys coming up or going down;
// - the sender is drawn only where a reply is on its way: not with the hub out of reach, nor behind a queue;
//   and gone, its room with it, once the hub is lost under it;
// - refused, the message, the sender and the row go together, and the draft is back where it was written; in a thread
//   that already ends on a message of the member's (a fork) too;
// - what a message will offer is under it from the first frame, dimmed: its time never moves as its copy lands;
// - an iPad's and a desktop's composer goes from the middle to the foot once, `transform` alone, with an iPad's keys or
//   their bar up too; at once with less motion.
//
// A real hub, a stand-in node, the built app, in Chrome.
//   CHROME=/path/to/chrome node --test test/first-send-continuity-browser.test.mjs

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { cmd, openApp, ownThread, rows } from "./browser.mjs";
import { hubPid } from "./hub-pid.mjs";
import { LINE_BACK, LINE_SAYS, chromePage, sleep } from "./send-glide-fixture.mjs";

const J = JSON.stringify;
const PHONE = { width: 390, height: 844, finger: true };
const TABLET = { width: 834, height: 1194, finger: true };
const DESKTOP = { width: 1440, height: 900 };
/** The head on a phone: the trail 44, the title 4 + 26, the state line 20, the foot 10, the rule 1. */
const HEAD = 105;
const HELD_MS = 300;
/** The line says nothing for the first 450 ms after Send (`FEEDBACK_MS`), read a frame or two short of it. */
const QUIET_MS = 420;
/** How long the composer takes to its foot (thread/composerTravel.ts). */
const TRAVEL_MS = 280;

let app;
let page;
let project;
const stop = new AbortController();
before(async () => {
  app = await openApp({ ...DESKTOP, hover: true, room: 40, signal: stop.signal });
  await app.until(`!!__pill.the().status?.member`, 30_000);
  const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.kind === "project");
  project = hive.scope.project;
  page = chromePage(app);
});
after(async () => {
  await app?.close();
  stop.abort();
});

/**
 * What the worker says from now on reaches the page `ms` later, in order; and while frames of a send are read (`FRAMES_ON`,
 * `SUBMIT`), not before the thread was drawn in `SEEN` of them: a slow machine can take longer than `ms` to its first one,
 * and would draw it with the reply in it. A thread not drawn without the worker's word gets it after `SEEN_MOST`.
 */
const SEEN = 10;
const SEEN_MOST = 4_000;
const SLOW_WORKER = (ms) => `(() => {
  const p = __pill.the(), real = Object.getPrototypeOf(p).receive, line = [];
  let again = 0;
  const seen = () => {
    const w = window.__fs;
    return !${ms} || !w?.on || w.sent === undefined || performance.now() - w.sent > ${SEEN_MOST} || w.frames.slice(w.from).filter((f) => !f.fresh).length >= ${SEEN};
  };
  // One to a task, as a worker's messages come: the page draws or settles between any two.
  const go = () => {
    again = 0;
    const open = seen();
    if (line.length && open) real.call(p, line.shift());
    if (line.length) again = setTimeout(go, open ? 0 : 10);
  };
  p.receive = (m) => void setTimeout(() => (line.push(m), again || go()), ${ms});
  return true;
})()`;
/**
 * The transcript's first read on this page holds the message sent already, and its reply's start: nothing of it reaches
 * the page until the hub's copy is here, and then it all does at once (a slow line, a quick hub). `__whole`: it did so.
 */
const READ_WHOLE = `(() => {
  const p = __pill.the(), real = Object.getPrototypeOf(p).receive, line = [];
  let open = false;
  window.__whole = false;
  const here = () => location.hash.match(/thr_\\w+/)?.[0];
  const drawn = () => (window.__fs?.frames ?? []).filter((f) => !f.fresh).length >= ${SEEN};
  const copied = () => line.some((m) => m.op === 'values' && m.values.some((v) => here() && p.bySub.get(v.sub)?.key === 't:' + here() && v.value?.pieces?.some((x) => x.entry?.kind === 'message')));
  const go = () => {
    if (open) return;
    if (!drawn() || !copied()) return void setTimeout(go, 10);
    open = window.__whole = true;
    while (line.length) real.call(p, line.shift());
  };
  p.receive = (m) => (open ? real.call(p, m) : void line.push(m));
  window.__left = () => (open ? 0 : 1);
  go();
  return true;
})()`;
/** Each thing the worker says reaches the page on its own, two frames after the one before: a turn's start and the message it took are never drawn at once. */
const WORKER_APART = `(() => { const p = __pill.the(), real = Object.getPrototypeOf(p).receive; let at = 0; p.receive = (m) => { const now = performance.now(); at = Math.max(at + 34, now + 60); setTimeout(() => real.call(p, m), at - now); }; return true; })()`;
/**
 * As `WORKER_APART`, always in the one order that shows what the thread says between: a turn's start, then the message it
 * took, its words a few frames after the reply is drawn, and the thread's row that says it runs `ms` after that, however
 * soon the hub told it (it tells rows apart from the transcript, in batches). By what is drawn and not by the clock, as a
 * slow machine draws nothing for longer than any time given; a reply never drawn without its row is let go of after
 * `ROW_MOST`. `__took`, `__ran`: when the message and that row reached the page. `__left`: what is still to come.
 */
const ROW_MOST = 4_000;
const ROW_BEHIND = (ms) => `(() => {
  const p = __pill.the(), real = Object.getPrototypeOf(p).receive, behind = new Map(), told = new Set(), begun = new Set(), took = new Set(), line = [];
  const nap = (t) => new Promise((r) => setTimeout(r, t));
  let going = false, drawn = false;
  window.__took = window.__ran = null;
  window.__left = () => line.length + (going ? 1 : 0) + (window.__ran === null ? 1 : 0);
  const go = async () => {
    if (going) return;
    going = true;
    while (line.length) {
      const { m, then } = line.shift();
      await nap(34);
      real.call(p, m);
      await then?.();
    }
    going = false;
  };
  const put = (m, then) => { line.push({ m, then }); void go(); };
  // The thread on screen's alone: another one kept warm may have a turn of its own begun, whose message is not the one sent.
  const here = () => location.hash.match(/thr_\\w+/)?.[0];
  const runs = (r) => !!r && typeof r.id === 'string' && r.id === here() && r.state === 'running';
  const held = (v) => {
    if (told.has(v.sub) || !(behind.has(v.sub) || runs(v.value))) return false;
    if (!behind.has(v.sub)) {
      behind.set(v.sub, []);
      if (drawn) later(v.sub);
    }
    behind.get(v.sub).push(v);
    return true;
  };
  const later = (sub) => void setTimeout(() => { told.add(sub); put({ op: 'values', values: behind.get(sub) }, () => void (window.__ran ??= performance.now())); }, ${ms});
  const arrived = async () => {
    if (drawn) return;
    window.__took = performance.now();
    const w = window.__fs, at = window.__took - w.sent;
    while (!(w.frames.at(-1)?.ahead === false && w.frames.at(-1).t > at) && performance.now() - window.__took < ${ROW_MOST}) await nap(10);
    drawn = true;
    for (const sub of behind.keys()) later(sub);
    await nap(150);
  };
  // A window whose newest turn's start and message came at once: the start alone first.
  const startOnly = (v) => {
    const ps = v.value?.pieces;
    if (!Array.isArray(ps) || !here() || p.bySub.get(v.sub)?.key !== 't:' + here()) return null;
    const i = ps.findLastIndex((x) => x.turn?.mark);
    if (i < 0 || ps[i].turn.mark !== 'started') return null;
    if (ps.slice(i + 1).some((x) => x.entry?.kind === 'message')) took.add(ps[i].seq);
    if (begun.has(ps[i].seq)) return null;
    begun.add(ps[i].seq);
    return i === ps.length - 1 ? null : { ...v, value: { ...v.value, pieces: ps.slice(0, i + 1), last: ps[i].seq } };
  };
  p.receive = (m) => {
    if (m.op !== 'values') return put(m);
    const before = took.size, values = m.values.filter((v) => !held(v)), first = values.map(startOnly).filter(Boolean);
    if (first.length) put({ op: 'values', values: first });
    put({ ...m, values }, took.size > before ? arrived : undefined);
  };
  return true;
})()`;
const WORKER_BACK = `(() => { delete __pill.the().receive; delete window.__left; return true; })()`;
/** Nothing held by `ROW_BEHIND` is still to come: its worker is never taken off over what it holds. */
const ALL_HERE = `!window.__left?.()`;

const TH = ".app.r27 > .th:not([data-parked])";
/** Every frame from here on, by its time from Send: where each part stands, and what is said. */
const FRAMES_ON = `(() => {
  const q = (s) => document.querySelector(${J(TH)} + s);
  const top = (el) => (el ? Math.round(el.getBoundingClientRect().top * 10) / 10 : null);
  const w = (window.__fs = { on: true, frames: [], t0: performance.now() });
  const read = () => {
    if (!w.on) return;
    const th = document.querySelector(${J(TH)});
    const cmp = q(' > .cmp'), box = q(' > .cmp > .comp'), me = [...document.querySelectorAll(${J(TH)} + ' > .msgs > article.me')].pop();
    const ags = [...document.querySelectorAll(${J(TH)} + ' > .msgs > article.ag')].filter((a) => me && me.compareDocumentPosition(a) & Node.DOCUMENT_POSITION_FOLLOWING);
    const b = box?.getBoundingClientRect();
    // Cut off: by any box round it that clips, short of the page's own.
    let cut = 0;
    if (b) for (let p = box.parentElement; p && p !== document.body; p = p.parentElement) {
      const o = getComputedStyle(p);
      if (o.overflowY === 'visible') continue;
      const r = p.getBoundingClientRect();
      cut = Math.max(cut, b.bottom - r.bottom, r.top - b.top);
    }
    w.frames.push({
      t: Math.round(performance.now() - (w.sent ?? w.t0)), at: document.timeline.currentTime, fresh: !!th?.classList.contains('fresh'),
      head: q(' > .thh') ? Math.round(q(' > .thh').getBoundingClientRect().height * 10) / 10 : null,
      title: q(' > .thh h1')?.textContent.trim() ?? null, state: q(' > .thh .th-q')?.textContent.trim() ?? null,
      me: top(me), time: me?.querySelector('.me-ts') ? Math.round(me.querySelector('.me-ts').getBoundingClientRect().right) : null,
      mine: document.querySelectorAll(${J(TH)} + ' > .msgs > [data-pending]').length, acts: me?.querySelectorAll('.me-tl > .ib').length ?? null,
      sender: top(ags[0]), who: ags[0]?.querySelector('.hd') ? [...ags[0].querySelector('.hd').childNodes].filter((n) => !n.matches?.('time, button')).map((n) => n.textContent).join('').replace(/\\s+/g, ' ').trim() : null, ahead: ags[0]?.hasAttribute('data-ahead') ?? null, senders: ags.length,
      thinks: !!q(' > .msgs > .live .tkl'),
      words: !!ags[0] && [...ags[0].childNodes].some((n) => !n.matches?.('.hd') && n.textContent.trim() !== ''),
      live: top(q(' > .msgs > .live')), says: q(' > .msgs > .live')?.textContent.trim() ?? null, liveH: q(' > .msgs > .live')?.getBoundingClientRect().height ?? null,
      cmp: b ? Math.round(b.bottom * 10) / 10 : null, cmpH: b ? Math.round(b.height) : null, cut: Math.round(cut), keys: document.documentElement.hasAttribute('data-u-kb'), bar: document.documentElement.hasAttribute('data-u-kb-bar'), on: cmp?.getAnimations().map((a) => a.id).join() ?? null, put: cmp?.style.transform ?? null,
      z: cmp ? getComputedStyle(cmp).zIndex : null, desk: q(' > .desk') ? getComputedStyle(q(' > .desk')).zIndex : null,
      loading: /Loading/.test(th?.querySelector('.msgs')?.textContent ?? ''), choose: /Choose a model|No model/.test(cmp?.textContent ?? ''),
    });
    requestAnimationFrame(read);
  };
  requestAnimationFrame(read);
  return true;
})()`;
const FRAMES_OFF = `(window.__fs.on = false, window.__fs.frames)`;

async function openNew(at) {
  await page.run(`(__pill.go({ project: ${J(at)}, screen: { kind: "new" } }), true)`);
  await page.until(`!!document.querySelector('${TH}.fresh #msg')?.__api`, 20_000);
  // A page under test is still unless it asks for its motion (`reducedMotion`, spatialTransition.ts): asked for here, the
  // composer's way to the foot being one of the things read. With less motion emulated, that still decides.
  await page.run(`(globalThis.__PILL_MOTION__ = true, delete document.documentElement.dataset.uStill, true)`);
  // The hub's word on whether a Home thread can run, asked as the composer opens: with it, Send opens the thread at once.
  await sleep(1_200);
}
const SUBMIT = `(window.__fs && ((window.__fs.sent = performance.now()), (window.__fs.from = window.__fs.frames.length)), document.querySelector('${TH} > .cmp > .comp').requestSubmit(), true)`;

/** The composer's words put there whole, in the wire's form: a token in them is drawn as its chip. */
async function put(text) {
  await page.run(`(() => { const m = document.querySelector('${TH} #msg'); m.focus(); m.value = ${J(text)}; m.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await page.until(`document.querySelector('${TH} #msg').value === ${J(text)}`, 5_000);
  await sleep(300);
}
/** The thread on screen at rest: the hub has its row, and no turn of it runs or waits. */
const AT_REST = `(() => { const id = location.hash.match(/thr_\\w+/)?.[0]; const r = __pill.the().row('thread', id); return r?.rev > 0 && r.last_turn && r.state !== 'running' && r.state !== 'queued'; })()`;
/** A thread of a sealed project's: named in a message from outside it, the hub refuses the message. */
let sealed = "";
function sealedThread() {
  if (sealed) return sealed;
  const made = (name, args) => cmd(app.hub, name, args).result.output.row.id;
  assert.equal(cmd(app.hub, "compartment.create", { name: "Vault", sealed: true }).ok, true);
  const vault = made("project.create", { name: "Vault work" });
  assert.equal(cmd(app.hub, "project.set_compartment", { project: vault, compartment: rows(app.hub, "compartment").find((c) => c.name === "Vault").id }).ok, true);
  return (sealed = made("thread.create", { title: "Audit", project: vault }));
}
const WHY = `(document.querySelector('.cmp .cmpw[data-refused]')?.textContent.trim() ?? '')`;

/** Sends `words` from New thread with the worker slow, and gives every frame until `ms` after. `keys`: that many px of an iPad's keys, or their bar, up. */
async function firstSend(at, words, { ms = 1_400, slow = HELD_MS, worker = SLOW_WORKER(slow), keys = 0 } = {}) {
  await openNew(at);
  await page.type(words);
  if (keys) await page.run(`(window.__pillKeyboardInset(${keys}, { duration: 0 }), true)`);
  await sleep(300);
  await page.run(worker);
  await page.run(FRAMES_ON);
  // New thread as it stood is one of the frames, however slow the machine.
  await page.until(`window.__fs.frames.length > 0`, 10_000);
  await page.run(SUBMIT);
  // A slow machine takes its time to the thread's first frame: `ms` of frames are read from there.
  await page.until(`window.__fs.frames.some((f) => !f.fresh)`, 30_000);
  await sleep(ms);
  await page.until(`window.__fs.frames.filter((f) => !f.fresh).length >= 12`, 30_000);
  await page.until(ALL_HERE, 30_000);
  const frames = await page.run(FRAMES_OFF);
  await page.run(WORKER_BACK);
  return { all: frames, thread: frames.filter((f) => !f.fresh) };
}
/** Sends `words` in the thread on screen, at rest, and gives every frame from the one the message is drawn in until `ms` after. */
async function sendAtRest(words, worker, ms) {
  await page.type(words);
  await sleep(300);
  await page.run(worker);
  await page.run(`(window.__n = document.querySelectorAll('${TH} > .msgs > article.me').length, true)`);
  await page.run(FRAMES_ON);
  await page.run(SUBMIT);
  await page.until(`document.querySelectorAll('${TH} > .msgs > article.me').length > window.__n && !!document.querySelector('${TH} > .msgs > [data-ahead]')`, 2_000);
  await sleep(ms);
  await page.until(ALL_HERE, 30_000);
  const frames = await page.run(FRAMES_OFF);
  await page.run(WORKER_BACK);
  const from = frames.findIndex((f) => f.ahead === true);
  assert.ok(from >= 0, "drawn");
  return frames.slice(from);
}
const values = (frames, key) => [...new Set(frames.map((f) => f[key]))];
const still = (frames, key, what) => {
  const v = values(frames, key);
  assert.equal(v.length, 1, `${what} moved: ${J(v)} over ${frames.length} frames: ${J(frames.filter((f, i) => i === 0 || f[key] !== frames[i - 1][key]).slice(0, 6))}`);
  assert.notEqual(v[0], null, `${what} is drawn`);
};
/** Until the reply says anything (its real head stands where the one before it did). */
const beforeReply = (frames) => {
  const at = frames.findIndex((f) => f.ahead === false);
  return at < 0 ? frames : frames.slice(0, at + 1);
};

/** Of those, the ones whose reply has no words yet: a slow machine can draw its first ones in the frame its head comes in, and they go over the live line. */
const wordless = (frames) => frames.filter((f) => !f.words);

/** S1, S2 and S3 over a first send's frames. */
function holds({ all, thread }, title, { phone }) {
  assert.ok(thread.length >= 10, `the thread's frames: ${thread.length}, the first ${thread[0]?.t} ms after Send`);
  const f = beforeReply(thread);
  assert.ok(wordless(f).length > 0, `the thread drawn before its reply says anything: ${J(thread.slice(0, 3).map(({ t, ahead, words, says }) => ({ t, ahead, words, says })))}`);
  assert.deepEqual(all.filter((x) => x.cmp === null), [], "S2: a composer in every frame");
  assert.deepEqual(thread.filter((x) => x.loading), [], "S3: no Loading…");
  assert.deepEqual(thread.filter((x) => x.choose), [], "S3: a model all along");
  assert.deepEqual(values(thread, "title"), [title], "S3: its name from the first frame");
  still(f, "head", "the head");
  still(f, "me", "the message");
  still(f, "sender", "the reply's sender");
  still(wordless(f), "live", "the live line");
  still(f, "time", "the message's time");
  still(f, "acts", "what the message will offer");
  // (What it thinks is said in the line itself, which grows by it: on a slow machine from the reply's first frame.)
  still(wordless(f).filter((x) => !x.thinks), "liveH", "the live line's height");
  assert.deepEqual(values(f, "senders"), [1], "one sender, never two");
  assert.equal(values(f, "who").length, 1, `the sender's name and model from the start: ${J(values(f, "who"))}`);
  if (phone) {
    still(thread, "cmp", "the composer");
    still(thread, "cmpH", "the composer's height");
    assert.deepEqual(values(all, "head"), [HEAD], "the head as tall on New thread as after");
  }
  // Blank for the first moment after Send, then what it waits on: never words that go again.
  const said = J(f.filter((x, i) => i === 0 || x.says !== f[i - 1].says).map((x) => [x.t, x.says]));
  assert.ok(f.filter((x) => x.t < QUIET_MS).every((x) => x.says === "" || x.says === "Thinking"), `nothing said of it at once: ${said}`);
  assert.ok(f[0].t >= HELD_MS || f[0].says === "", `the live line's room, with nothing said yet: ${said}`);
}

describe("a phone", () => {
  before(() => page.size(PHONE));

  test("Home: nothing moves from the first frame of the thread until its reply", async () => {
    const got = await firstSend(null, "Test");
    holds(got, "Test", { phone: true });
    assert.equal(got.all[0].title, "New thread");
    assert.match(got.all[0].state, /^Start in.*Home/, "where it starts, on the state line");
    assert.equal(got.thread[0].state.replace(/\s.*/, ""), "Sending");
  });

  test("a project's discussion: Hive its sender from the start", async () => {
    const got = await firstSend(project, "What is left to do here?");
    holds(got, "What is left to do here?", { phone: true });
    assert.equal(got.all[0].title, "New discussion");
    assert.match(got.thread[0].who, /^Hive/);
  });

  test("where it starts, on the state line: a finger has 44px of it, syncing or not", async () => {
    await openNew(null);
    const TAPS = `(() => { const b = document.querySelector('${TH} .ntp-pill.ntp-quiet'), r = b.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; return [-21, 0, 21].map((d) => { const h = document.elementFromPoint(x, y + d); return b === h || b.contains(h) ? 'pill' : h?.className ?? null; }); })()`;
    try {
      assert.deepEqual(await page.run(TAPS), ["pill", "pill", "pill"]);
      await page.run(`(__pill.showSync({ phase: "history", initial: false, rows: 6512, totalRows: 10175 }), true)`);
      await sleep(400);
      assert.deepEqual(await page.run(TAPS), ["pill", "pill", "pill"], "with the sync's words beside it");
    } finally {
      await page.run(`(__pill.showSync(null), true)`);
    }
  });

  test("large text (125%): the head taller, and as tall after Send as before", async () => {
    const KEY = "pill.appearance.device";
    await page.run(`(localStorage.setItem(${J(KEY)}, ${J(J({ fontScale: 125 }))}), true)`);
    await page.size(PHONE);
    try {
      const { all } = await firstSend(null, "Test");
      const heads = values(all, "head");
      assert.equal(heads.length, 1, J(heads));
      assert.ok(heads[0] > HEAD, `taller than at 100%: ${heads[0]}`);
    } finally {
      await page.run(`(localStorage.removeItem(${J(KEY)}), true)`);
      await page.size(PHONE);
    }
  });

  test("a long first line: cut on one line, as the hub names it, the head as tall", async () => {
    const got = await firstSend(null, "Plan the launch of the new billing page and tell everyone who has to know about it");
    holds(got, "Plan the launch of the new billing page and tell everyone…", { phone: true });
  });

  test("an answer that takes its time: Sending in the line kept for it, nothing moving as it comes", async () => {
    const pid = hubPid(app.hub);
    await openNew(null);
    await page.type("Slowly now");
    await sleep(300);
    await page.run(FRAMES_ON);
    process.kill(pid, "SIGSTOP");
    let frames;
    let soon;
    try {
      await page.run(SUBMIT);
      await sleep(1_500);
      // However slow the machine: enough frames of it to say nothing moved, and its word drawn.
      await page.until(`(() => { const t = window.__fs.frames.filter((f) => !f.fresh); return t.length >= 12 && t.at(-1).says === 'Sending'; })()`, 30_000);
      soon = await page.run(`[...document.querySelectorAll('${TH} > .msgs > [data-pending] .me-tl > .ib')].map((e) => { const s = getComputedStyle(e); return [s.visibility, s.opacity, s.pointerEvents, e.getAttribute('aria-hidden')].join(); })`);
      frames = (await page.run(FRAMES_OFF)).filter((f) => !f.fresh);
    } finally {
      process.kill(pid, "SIGCONT");
    }
    holds({ all: frames, thread: frames }, "Slowly now", { phone: true });
    assert.equal(frames.at(-1).says, "Sending");
    assert.deepEqual(soon, Array(3).fill("visible,0.45,none,true"), "what it will offer: there, dimmed, not to be pressed yet");
    assert.ok(frames.find((f) => f.says === "Sending").t >= QUIET_MS, "blank for its first moment");
  });

  test("the message in the transcript already as it is first read: drawn once, where it was", async () => {
    for (let i = 0; i < 3; i++) {
      const got = await firstSend(null, "Test", { worker: READ_WHOLE });
      assert.equal(await page.run(`window.__whole`), true, `send ${i}: its copy came with the first read`);
      holds(got, "Test", { phone: true });
      assert.equal(await page.run(`document.querySelectorAll('${TH} > .msgs > article.me').length`), 1, `send ${i}: one message`);
    }
  });

  test("the reply's turn known before its message is: never drawn over it", async () => {
    for (let i = 0; i < 6; i++) {
      const { thread } = await firstSend(null, "Test", { worker: WORKER_APART });
      still(beforeReply(thread), "me", `send ${i}: the message`);
      assert.deepEqual(values(thread, "senders"), [1], `send ${i}: one sender under it in every frame`);
    }
  });

  test("the thread's row behind its transcript: the live line and the head's word stay as the reply's turn begins", async () => {
    // Until the reply says anything, and until the row that says its turn runs is here.
    const gap = async (frames, what) => {
      const [took, ran] = await page.run(`[window.__took - window.__fs.sent, window.__ran - window.__fs.sent].map(Math.round)`);
      const words = frames.findIndex((f) => f.words);
      const f = words < 0 ? frames : frames.slice(0, words);
      // The app waits for no row: what the transcript has is drawn in the next frame or two, however long the machine takes over them.
      const first = frames.find((x) => x.ahead === false)?.t ?? Infinity;
      const between = frames.filter((x) => x.t > took && x.t < first).map((x) => x.t);
      assert.ok(first < ran && f.some((x) => x.ahead === false), `${what}: the reply's turn and its message drawn before the row: ${J({ took, ran, first, between })}`);
      assert.ok(between.length <= 2, `${what}: drawn as they come: ${J({ took, ran, first, between })}`);
      const seen = J(f.filter((x, i) => i === 0 || ["ahead", "live", "state", "says", "me", "sender"].some((k) => x[k] !== f[i - 1][k])).map((x) => [x.t, x.ahead, x.me, x.sender, x.live, x.says, x.state]));
      assert.deepEqual(values(f, "senders"), [1], `${what}: one sender in every frame: ${seen}`);
      assert.ok(f.every((x) => x.live !== null && x.liveH >= 32), `${what}: the live line in every frame: ${seen}`);
      assert.equal(new Set(f.map((x) => Math.round(x.live - x.sender))).size, 1, `${what}: the line where it was under its sender: ${seen}`);
      assert.equal(new Set(f.map((x) => Math.round(x.sender - x.me))).size, 1, `${what}: the sender where it was under the message: ${seen}`);
      assert.deepEqual(f.filter((x) => !/^(Sending|Starting|Running)/.test(x.state)), [], `${what}: never at rest: ${seen}`);
      const says = f.map((x) => x.says).filter((x, i, all) => x !== all[i - 1]);
      assert.ok(says.lastIndexOf("") <= 0, `${what}: never words that go again: ${seen}`);
      return f;
    };
    for (let i = 0; i < 2; i++) {
      const { thread } = await firstSend(null, "show me the times", { worker: ROW_BEHIND(400), ms: 2_000 });
      still(await gap(thread, `new ${i}`), "me", `new ${i}: the message`);
      await page.until(AT_REST, 60_000);
      await sleep(600);
      await gap(await sendAtRest("show me the times", ROW_BEHIND(400), 2_000), `at rest ${i}`);
      await page.until(AT_REST, 60_000);
    }
  });

  test("a message to a thread at rest has its sender at once too", async () => {
    await firstSend(null, "show me the times", { ms: 200, slow: 0 });
    await page.until(AT_REST, 60_000);
    await sleep(600);
    assert.equal(await page.run(`document.querySelectorAll('${TH} > .msgs > [data-ahead]').length`), 0, "at rest: none");
    const frames = await sendAtRest("show me the times", SLOW_WORKER(HELD_MS), 900);
    // From the frame the message is drawn in: its sender and its live line with it, one reply's head and no more.
    const mine = beforeReply(frames);
    assert.deepEqual(values(mine, "senders"), [1], J(values(mine, "senders")));
    const bare = wordless(mine);
    assert.ok(bare.length > 0 && bare.every((f) => f.live !== null && f.liveH >= 32), "the live line's room from the same frame");
    assert.equal(new Set(bare.map((f) => Math.round(f.live - f.sender))).size, 1, "the line stands where it will stay under its sender");
    assert.equal(new Set(mine.map((f) => Math.round(f.sender - f.me))).size, 1, "and the sender under the message");
  });

  test("the hub out of reach: waiting to be sent, no sender", async () => {
    await openNew(null);
    // Out of reach for good, not a line coming back (which is sending, and says so): said once it is down 20 s.
    await page.run(LINE_SAYS("offline"));
    await page.until(`/Offline/.test(document.body.innerText)`, 30_000);
    const pid = hubPid(app.hub);
    process.kill(pid, "SIGSTOP");
    try {
      await sleep(400);
      await page.type("Out of reach");
      await page.run(SUBMIT);
      await sleep(900);
      const at = await page.run(`({ fresh: !!document.querySelector('${TH}.fresh'), ahead: document.querySelectorAll('${TH} > .msgs > [data-ahead]').length })`);
      assert.equal(at.ahead, 0, J(at));
    } finally {
      process.kill(pid, "SIGCONT");
      await page.run(LINE_BACK);
    }
  });

  test("a message to a thread at rest naming a file: its time where it will stay, no Edit kept room for", async () => {
    await firstSend(null, "show me the times", { ms: 200, slow: 0 });
    await page.until(AT_REST, 60_000);
    await sleep(600);
    await put("Look at [[pill:file::/work/src/a.ts]] please");
    assert.equal(await page.run(`document.querySelectorAll('${TH} #msg .ich').length`), 1, "a chip among the words");
    const before = await page.run(`document.querySelectorAll('${TH} > .msgs > article.me[data-k]').length`);
    await page.run(SLOW_WORKER(HELD_MS));
    await page.run(FRAMES_ON);
    await page.run(SUBMIT);
    await page.until(`document.querySelectorAll('${TH} > .msgs > article.me[data-k]').length > ${before} && !document.querySelector('${TH} > .msgs > [data-pending]')`, 20_000);
    await page.until(`window.__fs.frames.at(-1).mine === 0 && window.__fs.frames.some((f) => f.mine > 0)`, 10_000);
    await sleep(300);
    const frames = await page.run(FRAMES_OFF);
    await page.run(WORKER_BACK);
    const from = frames.findIndex((f) => f.mine > 0);
    assert.ok(from >= 0, "drawn as sent");
    const mine = frames.slice(from);
    assert.ok(mine.at(-1).mine === 0, "and its copy after it");
    still(mine, "acts", "what it offers");
    still(mine, "time", "its time");
    assert.equal(mine[0].acts, 2, "Copy and Fork: what carries a file is never edited");
    await page.until(AT_REST, 60_000);
  });

  test("refused: the message, its sender and the thread go in one frame, and the draft is back", async () => {
    const words = `Look at [[pill:ref:thread:${sealedThread()}]] please`;
    const home = () => rows(app.hub, "thread").filter((r) => !r.project).map((r) => r.id);
    const before = new Set(home());
    await openNew(null);
    await put(words);
    await page.run(SLOW_WORKER(HELD_MS));
    await page.run(FRAMES_ON);
    await page.run(SUBMIT);
    try {
      const id = await page.until(`location.hash.match(/thr_\\w+/)?.[0] ?? false`, 5_000);
      await page.until(`!!${WHY} && !!document.querySelector('${TH}.fresh #msg')`, 20_000);
      await sleep(400);
      const frames = await page.run(FRAMES_OFF);
      const thread = frames.filter((f) => !f.fresh);
      assert.ok(thread.some((f) => f.mine === 1 && f.ahead === true), "it was sent, its sender with it");
      assert.deepEqual(thread.filter((f) => (f.mine > 0) !== (f.ahead === true) || (f.ahead === true) !== (f.live !== null)), [], "never one without the others");
      const back = frames.slice(frames.findLastIndex((f) => !f.fresh) + 1);
      assert.ok(back.length > 0 && back.every((f) => f.fresh && f.title === "New thread" && f.me === null && f.sender === null && f.live === null), "New thread again, nothing of it left");
      assert.equal(await page.run(`document.querySelector('${TH} #msg').value`), words, "its words back, chip and all");
      assert.equal(await page.run(`!!__pill.the().row('thread', ${J(id)})`), false, "its row gone from the device");
      let left = [];
      for (let i = 0; i < 50 && (i === 0 || left.length); i++) (i && (await sleep(200)), (left = home().filter((id) => !before.has(id))));
      assert.deepEqual(left, [], "nor a thread at the hub");
    } finally {
      await page.run(WORKER_BACK);
      await put("");
    }
  });

  test("refused in a fork that ends on the member's own message: no sender stays under that one", async () => {
    await firstSend(null, "show me the times", { ms: 200, slow: 0 });
    await page.until(AT_REST, 60_000);
    const { source, upto } = await page.run(`({ source: location.hash.match(/thr_\\w+/)[0], upto: Number(document.querySelector('${TH} > .msgs > article.me[data-k]').dataset.k.slice(1)) })`);
    const fork = cmd(app.hub, "thread.fork", { thread: source, upto }).result.output.row.id;
    await page.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(fork)} } }), true)`);
    await page.until(`location.hash.includes(${J(fork)}) && !!document.querySelector('${TH} > .msgs > article.me[data-k]') && !!document.querySelector('${TH} #msg')?.__api && __pill.the().row('thread', ${J(fork)})?.rev > 0`, 20_000);
    await sleep(1_500);
    assert.equal(await page.run(`document.querySelectorAll('${TH} > .msgs > article.ag').length`), 0, "it ends on the message");
    await put(`Look at [[pill:ref:thread:${sealedThread()}]] please`);
    await page.run(SLOW_WORKER(HELD_MS));
    await page.run(FRAMES_ON);
    await page.run(SUBMIT);
    try {
      await page.until(`!!${WHY}`, 20_000);
      await sleep(900);
      const frames = await page.run(FRAMES_OFF);
      assert.ok(frames.some((f) => f.mine === 1 && f.ahead === true), "it was sent, its sender with it");
      assert.deepEqual(frames.filter((f) => (f.mine > 0) !== (f.ahead === true)).map(({ t, mine, ahead }) => ({ t, mine, ahead })), [], "the sender goes with the message");
      const end = frames.at(-1);
      assert.deepEqual([end.mine, end.senders, end.live], [0, 0, null], `nothing left on its way: ${J(end)}`);
    } finally {
      await page.run(WORKER_BACK);
      await put("");
    }
  });

  test("behind a question that holds the thread: the message waits in the queue, no sender in any frame", async () => {
    const { id } = await ownThread(app, "Held by a question");
    const ask = cmd(app.hub, "ask.raise", { thread: id, title: "Hold the next turn", blocking: true, parts: [{ kind: "approve", action: "Take the next turn", does: "Lets the thread run what waits in its queue", where: "This thread", undo: "Nothing to undo" }] }).result.output.ask.id;
    await page.until(`!!__pill.the().row('ask', ${J(ask)}) && !!document.querySelector('${TH} #msg')?.__api`, 20_000);
    await put("Waits its turn");
    await page.run(SLOW_WORKER(HELD_MS));
    await page.run(FRAMES_ON);
    await page.run(SUBMIT);
    await page.until(`(__pill.the().row('thread', ${J(id)})?.queued ?? []).some((q) => q.local !== true)`, 20_000);
    await sleep(900);
    const frames = await page.run(FRAMES_OFF);
    await page.run(WORKER_BACK);
    assert.ok(frames.length >= 10, `${frames.length} frames`);
    assert.deepEqual(frames.filter((f) => f.ahead !== null || f.senders > 0), [], "no reply is on its way");
    cmd(app.hub, "thread.archive", { thread: id });
  });

  test("the hub lost after the send: the sender goes, its room with it, and both are back with the hub", { timeout: 120_000 }, async () => {
    await openNew(null);
    const pid = hubPid(app.hub);
    const look = `(() => { const a = document.querySelector('${TH} > .msgs > [data-ahead]'), l = document.querySelector('${TH} > .msgs > .live'), m = document.querySelector('${TH} > .msgs > .me');
      return { says: l?.textContent.trim() ?? null, at: l ? Math.round(l.getBoundingClientRect().top) : null, under: l && m ? Math.round(l.getBoundingClientRect().top - m.getBoundingClientRect().bottom) : null, sender: !!a }; })()`;
    process.kill(pid, "SIGSTOP");
    try {
      await page.type("Lost on the way");
      await page.run(SUBMIT);
      const sending = await page.until(`(() => { const s = ${look}; return s.says === 'Sending' && s; })()`, 10_000);
      assert.equal(sending.sender, true, J(sending));
      await page.run(LINE_SAYS("offline"));
      const lost = await page.until(`(() => { const s = ${look}; return s.says === 'Waiting to send' && s; })()`, 40_000);
      assert.equal(lost.sender, false, J([sending, lost]));
      assert.ok(lost.under < sending.under - 20, `the line closer to the message: ${J([sending, lost])}`);
      // The Offline bar moves all of it down by about what the sender took.
      assert.ok(Math.abs(lost.at - sending.at) <= 12, `so it stands near where it did: ${J([sending, lost])}`);
      await page.run(LINE_BACK);
      const back = await page.until(`(() => { const s = ${look}; return s.says === 'Sending' && s; })()`, 10_000);
      assert.deepEqual([back.sender, back.under], [true, sending.under], J([sending, back]));
    } finally {
      process.kill(pid, "SIGCONT");
      await page.run(`window.__realLine ? ${LINE_BACK} : true`);
    }
  });

  test("S4: the keys coming up and going down never cut the composer off, and it stays with them", async () => {
    await openNew(null);
    await page.run(`(document.querySelector('${TH} #msg').focus(), true)`);
    await sleep(500);
    const slide = async (kb) => {
      const from = await page.run(`document.querySelector('${TH} > .cmp > .comp').getBoundingClientRect().bottom`);
      await page.run(FRAMES_ON);
      // Read in the task that says the keys move: the slide as it is given to the browser, whatever it then draws of it.
      const during = await page.run(`(window.__pillKeyboardInset(${kb}, { duration: 250 }), {
        mark: document.querySelector('.app.r27').hasAttribute('data-kb-slide'),
        slides: document.querySelector('${TH} > .cmp').getAnimations().map((a) => [a.id, a.effect.getTiming().duration, a.effect.getKeyframes().map((k) => parseFloat(k.translate.split(' ')[1] ?? 0))]),
      })`);
      await sleep(600);
      const frames = await page.run(FRAMES_OFF);
      return { from, during, frames, tops: frames.map((f) => f.cmp) };
    };
    // Slid there: the whole way in the keys' own time, and seen on it. How many frames of it there are is the machine's.
    const slid = ({ from, during, frames, tops }, way) => {
      const seen = J({ from, during, frames: frames.map((f) => [f.t, f.cmp, f.on]) });
      const to = tops.at(-1);
      assert.equal(during.slides.length, 1, seen);
      const [id, ms, [start, end]] = during.slides[0];
      assert.deepEqual([id, ms, start], ["pill-kb", 250, 0], seen);
      assert.ok(Math.abs(from + end - to) <= 1 && Math.sign(to - from) === way, `slid to where it stays: ${seen}`);
      assert.ok(tops.some((y) => Math.min(from, to) + 2 < y && y < Math.max(from, to) - 2), `seen on its way: ${seen}`);
      assert.ok(tops.every((y, i) => i === 0 || (y - tops[i - 1]) * way >= -0.5), `one way: ${seen}`);
    };
    try {
      const up = await slide(336);
      assert.equal(up.during.mark, true, "the shell is marked while its foot slides");
      slid(up, -1);
      assert.deepEqual(up.frames.filter((f) => f.cut > 0), [], "never cut off on the way up");
      assert.ok(up.frames.at(-1).cmp <= 844 - 336 && up.frames.at(-1).cmp > 844 - 336 - 40, "on the keys");
      assert.equal(await page.run(`document.querySelector('.app.r27').hasAttribute('data-kb-slide')`), false, "and let go of at rest");
      assert.notEqual(await page.run(`getComputedStyle(document.querySelector('.app.r27')).overflowY`), "visible");
      const down = await slide(0);
      slid(down, 1);
      assert.deepEqual(down.frames.filter((f) => f.cut > 0), [], "nor on the way down");
      assert.equal(await page.run(`document.querySelector('.app.r27').hasAttribute('data-kb-slide')`), false);
    } finally {
      // Never left up for the tests after it.
      await page.run(`(window.__pillKeyboardInset(0, { duration: 0 }), true)`);
    }
  });

  test("the keys turned back before the heights are written: nothing left of the slide, at rest or on the keys", async () => {
    await openNew(null);
    await page.run(`(document.querySelector('${TH} #msg').focus(), true)`);
    await sleep(500);
    // Both said in one task, before the frame after which the first is written (`startLead`, shell/viewport.ts).
    const turned = (first, then) =>
      page.run(`(async () => {
        const shell = document.querySelector('.app.r27'), root = document.documentElement, cmp = document.querySelector('${TH} > .cmp');
        const now = () => ({ mark: shell.hasAttribute('data-kb-slide'), slides: cmp.getAnimations().filter((a) => a.id === 'pill-kb').length, appH: root.style.getPropertyValue('--app-h'), keys: root.hasAttribute('data-u-kb') });
        const was = now(), at = Math.round(cmp.getBoundingClientRect().bottom);
        window.__pillKeyboardInset(${first}, { duration: 250 });
        const led = now();
        window.__pillKeyboardInset(${then}, { duration: 250 });
        const back = now();
        await new Promise((r) => setTimeout(r, 600));
        return { was, led, back, after: now(), moved: Math.round(cmp.getBoundingClientRect().bottom) - at };
      })()`);
    const check = (got, what) => {
      assert.deepEqual([got.led.mark, got.led.slides, got.led.appH], [true, 1, got.was.appH], `${what}: begun, the heights not written yet: ${J(got)}`);
      assert.deepEqual([got.back, got.after, got.moved], [got.was, got.was, 0], `${what}: as it was, unmarked, nothing sliding: ${J(got)}`);
    };
    const up = await turned(336, 0);
    assert.deepEqual(up.was, { mark: false, slides: 0, appH: "", keys: false }, J(up));
    check(up, "up, then down");
    await page.run(`(window.__pillKeyboardInset(336, { duration: 0 }), true)`);
    await sleep(300);
    const down = await turned(0, 336);
    assert.equal(down.was.keys, true, J(down));
    check(down, "down, then up");
    await page.run(`(window.__pillKeyboardInset(0, { duration: 0 }), true)`);
  });

  test("sent with the keys up: one row over them at once, then down with them, nothing else moving it", async () => {
    await openNew(null);
    await page.type("With the keys up");
    await page.run(`(window.__pillKeyboardInset(336, { duration: 0 }), true)`);
    await sleep(500);
    await page.run(SLOW_WORKER(HELD_MS));
    await page.run(FRAMES_ON);
    await page.run(SUBMIT);
    await sleep(200);
    await page.run(`(window.__anims = document.querySelector('${TH} > .cmp').getAnimations().map((a) => a.id), window.__pillKeyboardInset(0, { duration: 250 }), window.__anims.push(...document.querySelector('${TH} > .cmp').getAnimations().map((a) => a.id)), true)`);
    await sleep(700);
    const frames = (await page.run(FRAMES_OFF)).filter((f) => !f.fresh);
    await page.run(WORKER_BACK);
    assert.deepEqual(await page.run(`window.__anims`), ["pill-kb"], "the keyboard's slide alone");
    assert.deepEqual(frames.filter((f) => f.cmp === null || f.cut > 0), []);
    const tops = frames.map((f) => f.cmp);
    assert.ok(tops[0] <= 844 - 336, `over the keys first: ${tops[0]}`);
    assert.ok(tops.every((y, i) => i === 0 || y >= tops[i - 1] - 0.5), `down once, never back up: ${J(tops)}`);
  });
});

/** Whether the machine drew no frame for most of the composer's way: from the last one it stood in to the next. */
const asleep = ({ all, thread }) => {
  const from = all.findLast((f) => f.fresh).cmp;
  const go = thread.findIndex((f) => f.cmp > from + 2);
  return go > 0 && thread[go].at - thread[go - 1].at >= TRAVEL_MS * 0.6;
};

for (const [name, size] of [["an iPad", TABLET], ["a desktop", DESKTOP]])
  describe(name, () => {
    before(() => page.size(size));

    // An iPad's Shortcuts Bar (a hardware keyboard's), its thinnest, and its soft keys: none of them keeps it from going.
    for (const [keys, up] of [[0, ""], ...(size === TABLET ? [[55, ", over the Shortcuts Bar"], [24, ", over a thin one"], [400, ", over the soft keys"]] : [])])
      test(`the thread is whole at once, and the composer goes from the middle to the foot, once${up}`, async () => {
        try {
          let got = await firstSend(null, "Test", { keys });
          // A machine that drew nothing for most of its way (by the clock its motion runs on) shows none of it: sent again.
          for (let i = 0; i < 4 && asleep(got); i++) got = await firstSend(null, "Test", { keys });
          holds(got, "Test", { phone: false });
          const from = got.all.findLast((f) => f.fresh).cmp;
          const tops = got.thread.map((f) => f.cmp);
          const end = tops.at(-1);
          assert.ok(end - from > 100, `it has a way to go: ${from} to ${end}`);
          assert.ok(Math.abs(tops[0] - from) <= 2, `from where it stood: ${from}, first ${tops[0]}: ${J(got.all.slice(got.all.findLastIndex((f) => f.fresh)).slice(0, 8).map(({ t, cmp, bar, keys, on, put }) => ({ t, cmp, bar, keys, on, put })))}`);
          assert.ok(tops.every((y, i) => i === 0 || y >= tops[i - 1] - 0.5), `one way: ${J(tops)}`);
          // Somewhere else in every frame of its way (its first 60%: the end of the curve is less than a pixel a frame), as many as the machine draws.
          const go = got.thread.findIndex((f) => f.cmp > from + 2);
          // Its time runs from the last frame it stood in: a slow machine may draw the next one well on its way.
          const way = got.thread.filter((f, i) => i === go || (i > go && f.at - got.thread[go - 1].at < TRAVEL_MS * 0.6));
          const seen = J(got.thread.slice(Math.max(0, go - 2), go + 24).map((f) => [f.t, Math.round(f.at), f.cmp, f.on]));
          assert.ok(way[0].cmp < end - 2, `seen on its way, never there at one step: ${seen}`);
          assert.equal(new Set(way.map((f) => f.cmp)).size, way.length, `moving in every frame of it: ${seen}`);
          // Over the Desk, whose fade it crosses just above the foot, from where it is put until it rests.
          const travels = (f) => f.on.split(",").includes("cmp-travel");
          assert.ok(got.thread.some(travels), `seen as it travels: ${seen}`);
          assert.deepEqual(got.thread.filter((f) => f.put || travels(f)).filter((f) => !(Number(f.desk) >= 1 && Number(f.z) > Number(f.desk))).map(({ t, z, desk }) => ({ t, z, desk })), [], "over the Desk in every frame of its way");
          // (A slow machine may still be ending the last of it.)
          await page.until(`!document.querySelector('${TH} > .cmp').getAnimations().length`, 5_000);
          const left = await page.run(`(() => { const c = document.querySelector('${TH} > .cmp'); return { transform: getComputedStyle(c).transform, translate: getComputedStyle(c).translate, z: getComputedStyle(c).zIndex, change: c.style.willChange, on: c.getAnimations().length }; })()`);
          assert.deepEqual(left, { transform: "none", translate: "none", z: "auto", change: "", on: 0 }, "nothing left on it");
        } finally {
          if (keys) await page.run(`(window.__pillKeyboardInset(0, { duration: 0 }), true)`);
        }
      });

    if (size === TABLET)
      test("the keys going as it travels: the two add up, down to the foot and never back", async () => {
        await openNew(null);
        await page.type("Test");
        await page.run(`(window.__pillKeyboardInset(400, { duration: 0 }), true)`);
        await sleep(400);
        await page.run(FRAMES_ON);
        await page.run(SUBMIT);
        await page.until(`document.querySelector('${TH}:not(.fresh) > .cmp')?.getAnimations().some((a) => a.id === 'cmp-travel')`, 10_000);
        const both = await page.run(`(window.__pillKeyboardInset(0, { duration: 250 }), new Promise((r) => requestAnimationFrame(() => setTimeout(() => r(document.querySelector('${TH} > .cmp').getAnimations().map((a) => a.id).sort())))))`);
        await sleep(900);
        const all = await page.run(FRAMES_OFF);
        const tops = all.filter((f) => !f.fresh).map((f) => f.cmp);
        assert.deepEqual(both, ["cmp-travel", "pill-kb"], "both on it at once");
        assert.ok(tops.every((y, i) => i === 0 || y >= tops[i - 1] - 0.5), `one way: ${J(tops)}`);
        assert.ok(tops.at(-1) > size.height - 60, `at the window's foot: ${tops.at(-1)}`);
      });

    test("with less motion: at its foot in the first frame", async () => {
      await page.size(size, "ink", true);
      const got = await firstSend(null, "Test");
      holds(got, "Test", { phone: false });
      still(got.thread, "cmp", "the composer");
      await page.size(size);
    });
  });
