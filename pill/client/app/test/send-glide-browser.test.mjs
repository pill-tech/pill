// A message sent from higher up in a long thread, and Jump to latest, as a person sees them (thread/follow.ts `glide`,
// promptAnchor.ts, virtual.ts `tail`): one smooth move down, straight to where it ends, in every frame drawn. Never to the
// end and back up; never over a blank spacer, from so far up that the turns at the end are not drawn; never a second jump
// as a phone's keyboard goes away under it; stopped where it is by the reader's own scroll; at once with less motion.
// And what a message waits on said under it (pending.ts `sentWait`) while the hub is silent: still drawn as sent
// past 15 s, never listed as Queued, the thread's head saying the same, its line the very one its turn then takes, nothing
// moving. A flick down still coasting as Jump to latest or Send is pressed never leaves the reader partway.
//
// A real hub, a stand-in node, the built app, in Chrome; with PLAYWRIGHT_DIR (as test/webkit-qa/boat.sh installs it), the
// same in Safari's engine.
//
//   CHROME=/path/to/chrome [PLAYWRIGHT_DIR=/tmp/pw-webkit] node --test test/send-glide-browser.test.mjs

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { hubPid } from "./hub-pid.mjs";
import { ALL_TOLD, FRAMES_BACK, FRAMES_OFF, FRAMES_ON, HEAD, HOLD_BACK, JUMP, LINE_BACK, LINE_SAYS, MSGS, STATE, chromePage, longThread, openAt, readUp, sleep, webkitPage } from "./send-glide-fixture.mjs";

const J = JSON.stringify;
const PW_DIR = process.env.PLAYWRIGHT_DIR;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const DESKTOP = { width: 1440, height: 900 };
const TABLET = { width: 834, height: 1194, finger: true };
const PHONE = { width: 390, height: 844, finger: true };
const SEND = ".th .sendc .snd";
/** The stand-in node's short reply (demo/seed.mjs `TIMES_ASK`, asked word for word). */
const ASK = "show me the times";

let app;
const stop = new AbortController();
before(async () => {
  app = await openApp({ ...DESKTOP, hover: true, room: 40, signal: stop.signal });
  await app.until(`!!__pill.the().status?.member`, 30_000);
});
after(async () => {
  await app?.close();
  stop.abort();
});

/** The frames of one move: from the first that moved to the first at rest where it ended. */
const moving = (frames, at) => {
  const from = frames.findIndex((f, i) => i > 0 && at(f) !== null && at(frames[i - 1]) !== null && Math.abs(at(f) - at(frames[i - 1])) > 1);
  const end = at(frames.at(-1));
  const to = frames.findIndex((f, i) => i >= from && at(f) !== null && Math.abs(at(f) - end) <= 1);
  return from < 0 ? [] : frames.slice(from, to + 1);
};
/**
 * Seen to move: in five frames or more where the page draws them at a browser's pace. A machine too slow for that (WebKit
 * drawn by the CPU, a frame every few hundred ms) is held to one in between at least, and one whose every frame takes longer
 * than the whole move, which has none to show, to its first and its last: how the move is eased is held to the frame by
 * follow-glide.test.mjs, on a clock of its own.
 */
const seenToMove = (frames) => {
  const every = (frames.at(-1).t - frames[0].t) / Math.max(1, frames.length - 1);
  return frames.length >= (every <= 50 ? 5 : every <= 280 ? 3 : 2);
};
const brief = (frames) => J(frames.map((f) => [f.t - frames[0].t, f.top, f.me, f.gap, f.blank, f.anchor]));

/** Something done in the page as the glide is on its way (`ms` or `n` frames in, as `when` says), watched for from before the Send. */
const ONCE_GLIDING = (when, act) => `(window.__mid = new Promise((done) => { const s = ${MSGS}, t0 = performance.now(); let n = 0, on = 0; (function look() { if (s.dataset.anchor === 'gliding') (on ||= performance.now()), n++; const ms = on && performance.now() - on; if (on && (${when})) { ${act}; return done(true); } if (performance.now() - t0 > 20000) return done(false); requestAnimationFrame(look); })(); }), true)`;

/** Sent from `up` above the end: the frames, and where it came to rest. `mid`: `ONCE_GLIDING`. */
async function sendFrom(page, id, up, mid) {
  await openAt(page, id);
  await readUp(page, up);
  if (up === Infinity) assert.ok(await page.run(`!!${MSGS}.querySelector(':scope > .vsp') && !${MSGS}.textContent.includes('Rack 36 ')`), "the end is not drawn from here");
  const before = await page.run(STATE(ASK));
  await page.type(ASK);
  // The one just sent alone: every earlier one of the same words is above it.
  await page.run(FRAMES_ON(ASK));
  if (mid) await page.run(mid);
  await page.press(SEND);
  if (mid) {
    assert.equal(await page.run(`window.__mid`), true, "caught on its way");
    return { before, frames: await page.run(FRAMES_OFF) };
  }
  const rest = await page.until(`(() => { const s = ${STATE(ASK)}; return s.anchor !== null && s.anchor !== 'gliding' && s.me !== null && s.me >= 0 && s.me <= s.inset + 12 && s; })()`, 15_000).catch(async () => ({ missed: true, ...(await page.run(STATE(ASK))) }));
  await sleep(300);
  return { before, rest, frames: await page.run(FRAMES_OFF) };
}

/** One move, straight there: the message only ever comes up, in several frames, none of them blank or past it. */
function oneMove({ rest, frames }, what) {
  assert.equal(rest.missed, undefined, `${what}: the message held at the top: ${J(rest)}`);
  // From the first frame it is on its way: the message just sent drawn below the screen's top.
  const way = frames.slice(frames.findIndex((f) => f.anchor === "gliding"));
  const land = way.findIndex((f) => f.anchor !== "gliding");
  const going = way.slice(0, land + 1);
  assert.ok(seenToMove(going), `${what}: seen to move, ${going.length} frames: ${brief(way.slice(0, 12))}`);
  going.reduce((a, b) => (assert.ok(b.me <= a.me + 1, `${what}: only ever up: ${brief(going)}`), b));
  assert.ok(going.every((f) => f.me >= rest.me - 2), `${what}: never past where it stands: ${brief(going)}`);
  assert.equal(Math.max(...way.map((f) => f.blank)), 0, `${what}: never a blank spacer: ${brief(going)}`);
  assert.ok(way.slice(land).every((f) => f.me !== null && Math.abs(f.me - way[land].me) <= 2), `${what}: still once there: ${brief(way.slice(land).slice(0, 12))}`);
  assert.ok(way.every((f) => !f.jump), `${what}: Jump to latest not offered`);
}

function cases(page, sizes) {
  for (const [name, size] of sizes) {
    test(`${name}: sent from two screens up: one move to the top of the screen`, { timeout: 180_000 }, async () => {
      const id = await longThread(app, `Glide near ${name}`);
      await page().size(size);
      const got = await sendFrom(page(), id, size.height * 2);
      oneMove(got, name);
    });

    test(`${name}: sent from the top of a long thread, its end not drawn: one move, among drawn turns`, { timeout: 180_000 }, async () => {
      const id = await longThread(app, `Glide far ${name}`);
      await page().size(size);
      oneMove(await sendFrom(page(), id, Infinity), name);
    });

    test(`${name}: Jump to latest: one move down to the end, and it is followed again`, { timeout: 180_000 }, async () => {
      const id = await longThread(app, `Glide jump ${name}`);
      await page().size(size);
      for (const up of [size.height * 2, Infinity]) {
        await openAt(page(), id);
        await readUp(page(), up);
        await page().run(FRAMES_ON("Rack"));
        await page().press(JUMP);
        await page().until(`(() => { const s = ${STATE("Rack")}; return s.gap <= 1 && !s.jump; })()`, 10_000);
        await sleep(400);
        const frames = await page().run(FRAMES_OFF);
        const way = moving(frames, (f) => f.gap);
        assert.ok(way.length > 0 && seenToMove(way), `${up}: seen to move: ${brief(way)}`);
        way.reduce((a, b) => (assert.ok(b.gap <= a.gap + 1, `${up}: only ever nearer: ${brief(way)}`), b));
        assert.equal(Math.max(...way.map((f) => f.blank)), 0, `${up}: never a blank spacer: ${brief(way)}`);
        assert.ok(frames.at(-1).gap <= 1 && !frames.at(-1).jump);
      }
    });
  }

  test("the reader's own scroll stops it where it is, and the reply never takes them on", { timeout: 180_000 }, async () => {
    const id = await longThread(app, "Glide stopped");
    await page().size(DESKTOP);
    // In the first frame it has moved, still well short: their wheel, turned up.
    const { frames } = await sendFrom(page(), id, 1800, ONCE_GLIDING("n >= 1", "s.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true })); window.__stoppedAt = s.scrollTop"));
    await sleep(1_500);
    const at = await page().run(`window.__stoppedAt`);
    const now = await page().run(STATE(ASK));
    assert.ok(Math.abs(now.top - at) <= 1, `left where they stopped it: ${at} then ${now.top}`);
    assert.ok(now.jump && now.anchor === null && now.me > now.inset + 20, `let go of, Jump to latest offered: ${J(now)} ${brief(frames.slice(0, 20))}`);
  });

  test("a flick down still coasting as Jump to latest, or Send, is pressed: it gets there all the same", { timeout: 240_000 }, async () => {
    const id = await longThread(app, "Glide coasting");
    await page().size(DESKTOP);
    /** The wheel turned down as `press` is made, and on after it, as a flick's momentum is told. */
    const coast = async (press) => {
      for (let i = 0; i < 4; i++) await page().wheel(120), await sleep(16);
      await press();
      for (let i = 0; i < 40; i++) await page().wheel(Math.max(4, 120 - i * 3)), await sleep(16);
    };
    await openAt(page(), id);
    await readUp(page(), Infinity);
    await coast(() => page().press(JUMP));
    const end = await page().until(`(() => { const s = ${STATE("Rack")}; return s.gap <= 1 && !s.jump && s; })()`, 5_000).catch(() => page().run(STATE("Rack")));
    assert.ok(end.gap <= 1 && !end.jump, `at the end: ${J(end)}`);
    await openAt(page(), id);
    await readUp(page(), 5_000);
    await page().type(ASK);
    await coast(() => page().press(SEND));
    const top = await page().until(`(() => { const s = ${STATE(ASK)}; return s.anchor !== null && s.anchor !== 'gliding' && s.me !== null && s.me <= s.inset + 12 && s; })()`, 5_000).catch(() => page().run(STATE(ASK)));
    assert.ok(top.me !== null && top.me >= 0 && top.me <= top.inset + 12 && !top.jump, `at the top: ${J(top)}`);
  });

  test("a phone's keyboard put away on the way: no second jump, the room as tall as the screen", { timeout: 180_000 }, async () => {
    const id = await longThread(app, "Glide keyboard");
    await page().size(PHONE);
    const KEYS = `document.querySelector('.th').style`;
    await openAt(page(), id);
    await page().run(`(${KEYS}.boxSizing = 'border-box', ${KEYS}.paddingBottom = '300px', true)`);
    await sleep(300);
    await readUp(page(), 1500);
    await page().type(ASK);
    await page().run(FRAMES_ON(ASK));
    await page().run(ONCE_GLIDING("ms > 120", `${KEYS}.paddingBottom = ''`));
    await page().press(SEND);
    assert.equal(await page().run(`window.__mid`), true, "caught on its way");
    const rest = await page().until(`(() => { const s = ${STATE(ASK)}; return s.anchor && s.anchor !== 'gliding' && s.me <= s.inset + 12 && s; })()`, 10_000).catch(async () => ({ missed: true, ...(await page().run(STATE(ASK))) }));
    await sleep(400);
    const frames = await page().run(FRAMES_OFF);
    oneMove({ rest, frames }, "keyboard");
    const views = [...new Set(frames.filter((f) => f.anchor === "gliding" || f.anchor === "anchored").map((f) => f.view))];
    assert.ok(Math.max(...views) - Math.min(...views) > 200, `the screen grew under it: ${J(views)}`);
    assert.ok(frames.at(-1).gap <= 2, `no gap under the room: ${J(frames.at(-1))}`);
  });

  // The page told of a turn's start and its end at once: it never sees it run (promptAnchor.ts `turnOver`).
  for (const [when, at] of [["once the message is at the top", "there"], ["with the message still on its way there", "way"], ["before the message sets off", "off"]]) {
    for (const [what, ask, long] of [["a short reply", ASK, false], ["a reply past the screen", "show me a long stream 6", true]]) {
      test(`a turn begun and ended in one update, ${when}: let go of, nothing moves (${what})`, { timeout: 240_000 }, async () => {
        const id = await longThread(app, `One update ${at} ${long ? "long" : "short"}`);
        const row = () => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "thread" }), "--data", app.hub]).toString()).result.map((r) => r.row).find((r) => r.id === id);
        await page().size(PHONE);
        await openAt(page(), id);
        await page().type(ask);
        await page().run(HOLD_BACK);
        if (at === "way") await page().run(ONCE_GLIDING("n >= 1", FRAMES_BACK));
        if (at === "off") await page().run(FRAMES_BACK);
        await page().press(SEND);
        if (at === "way") assert.equal(await page().run(`window.__mid`), true, "caught on its way");
        else if (at === "off") await page().until(`${STATE(ask)}.me !== null`, 10_000);
        else await page().until(`(() => { const s = ${STATE(ask)}; return s.anchor === 'anchored' && s.me <= s.inset + 12; })()`, 15_000);
        // Its turn runs and ends at the hub, the page told nothing: seen to have run first, then at rest.
        for (let i = 0, ran = false; ; i++) {
          assert.ok(i < 600, `the turn ran and ended at the hub: ${J(row())}`);
          const r = row();
          ran ||= r.state === "running" || !!r.turn;
          if (ran && !r.turn && r.state !== "running" && r.state !== "queued") break;
          await sleep(100);
        }
        // What the worker had still to say of it.
        await sleep(700);
        const waits = await page().run(STATE(ask));
        assert.deepEqual([waits.anchor === "anchored", waits.me <= waits.inset + 12, waits.reply], [at === "there", at === "there", false], `${at === "there" ? "held" : "not there yet"}, no reply drawn: ${J(waits)}`);
        await page().run(FRAMES_ON(ask));
        const told = await page().run(ALL_TOLD);
        assert.ok(told.said > 0, "told at once");
        if (at !== "there") assert.notEqual(told.at, "anchored", "told before it was there");
        const s = await page().until(`(() => { const s = ${STATE(ask)}; return s.reply && s.anchor === null && s.me <= s.inset + 12 && s; })()`, 5_000).catch(async () => ({ missed: true, ...(await page().run(STATE(ask))) }));
        assert.equal(s.missed, undefined, `let go of once answered: ${J(s)}`);
        await sleep(500);
        const frames = await page().run(FRAMES_OFF);
        const end = await page().run(STATE(ask));
        assert.ok(end.anchor === null && end.me >= 0 && end.me <= end.inset + 12, `let go of, the message at the top: ${J(end)}`);
        assert.equal(end.jump, long, `Jump to latest ${long ? "offered" : "not offered"}: ${J(end)}`);
        const there = frames.slice(Math.max(0, frames.findIndex((f) => f.me !== null && Math.abs(f.me - end.me) <= 2)));
        assert.ok(there.length > 5 && there.every((f) => f.me !== null && Math.abs(f.me - end.me) <= 2), `still once there: ${brief(there.filter((f) => f.me === null || Math.abs(f.me - end.me) > 2).slice(0, 8))}`);
      });
    }
  }

  test("less motion asked for: there in one frame", { timeout: 180_000 }, async () => {
    const id = await longThread(app, "Glide still");
    await page().size(DESKTOP, "ink", true);
    const { rest, frames } = await sendFrom(page(), id, 1800);
    assert.equal(rest.missed, undefined, J(rest));
    assert.deepEqual(frames.filter((f) => f.anchor === "gliding"), [], "never seen on its way");
    assert.equal(Math.max(...frames.map((f) => f.blank)), 0);
  });

  test("the hub silent past 15 s: still drawn as sent, what it waits on under it, never Queued; its turn takes the same line", { timeout: 240_000 }, async () => {
    const id = await longThread(app, "Hub silent");
    await page().size(PHONE);
    await openAt(page(), id);
    const pid = hubPid(app.hub);
    const listed = `document.querySelectorAll('.th .cmp .ql > .qr, .th [data-q]').length`;
    let paused = true;
    process.kill(pid, "SIGSTOP");
    try {
      await page().type(ASK);
      await page().run(FRAMES_ON(ASK));
      await page().run(`(addEventListener('click', () => (window.__sentAt = performance.now()), { capture: true, once: true }), true)`);
      await page().press(SEND);
      // Drawn, and that frame read: the page asked between two of them can be a frame ahead.
      await page().until(`window.__sg.frames.some((f) => f.kind === 'sending')`, 10_000);
      const early = await page().run(FRAMES_OFF);
      const said = early.find((f) => f.kind);
      // From the press itself: a slow machine draws the message late, and what is said of it no later.
      const quiet = said.t - (await page().run(`window.__sentAt`));
      assert.ok(quiet >= 440, `nothing said under it for a moment: ${quiet} ms`);
      // The head all that while, from the first frame the message is drawn in: never the word it had before.
      const alone = early.filter((f) => f.me !== null && !f.kind);
      assert.deepEqual([...new Set(alone.map((f) => f.head))], ["Sending"], `the head says it at once: ${J(alone.map((f) => [f.t - alone[0].t, f.head]))}`);
      // Where it stands once it is there: a slow machine can say what it waits on while it is still on its way.
      const sending = await page().until(`(() => { const s = ${STATE(ASK)}; return s.anchor === 'anchored' && s.kind === 'sending' && s; })()`, 10_000);
      assert.deepEqual([sending.says, sending.head, sending.tkH, await page().run(listed)], ["Sending", "Sending", 32, 0]);
      // The line gone, each retry failing: said as the rest of the app says it, reconnecting, then offline once down 20 s.
      const same = (s, head, says, under = sending.tkUnder) => assert.deepEqual([s.says, s.head, s.tkH, s.tkUnder, s.me], [says, head, 32, under, sending.me], J(s));
      await page().run(LINE_SAYS("dialling"));
      const down = Date.now();
      same(await page().until(`(() => { const s = ${STATE(ASK)}; return s.says?.startsWith('Reconnecting') && s; })()`, 5_000), "Sending", "Reconnecting · Sending");
      for (let i = 0; Date.now() - down < 17_000; i++) {
        await page().run(LINE_SAYS(i % 2 ? "dialling" : "offline"));
        await sleep(1_000);
        same(await page().run(STATE(ASK)), "Sending", "Reconnecting · Sending");
      }
      assert.equal(await page().run(listed), 0, "past 15 s: not listed as queued");
      // No reply is on its way then: its sender goes, its room with it, and the line stands right under the message.
      same(await page().until(`(() => { const s = ${STATE(ASK)}; return s.kind === 'unsent' && s; })()`, 15_000), "Waiting to send", "Waiting to send", 12);
      assert.equal(await page().run(`document.querySelectorAll('.th > .msgs > [data-ahead]').length`), 0, "no sender under it");
      assert.equal(await page().run(listed), 0);
      // The line back, its sender with it, the app's own bar gone from over the thread: read in the frames drawn (the page asked between two of
      // them can be laid out for the taller screen, and not yet put back in place).
      await page().run(FRAMES_ON(ASK));
      await page().run(LINE_BACK);
      await page().until(`window.__sg.frames.some((f) => f.says === 'Sending' && !f.bar)`, 5_000);
      await sleep(300);
      const back = await page().run(FRAMES_OFF);
      same(back.at(-1), "Sending", "Sending");
      assert.ok(back.every((f) => Math.abs(f.me - sending.me) <= 2), `the message never moved as the bar went: ${brief(back.filter((f) => Math.abs(f.me - sending.me) > 2).slice(0, 5))}`);
      await page().run(FRAMES_ON(ASK));
      paused = false;
      process.kill(pid, "SIGCONT");
      await page().until(`!${STATE(ASK)}.kind && !['running', 'queued'].includes(__pill.the().row('thread', ${J(id)})?.state) && __pill.the().row('thread', ${J(id)})?.queued?.length !== 1`, 60_000);
      const frames = await page().run(FRAMES_OFF);
      // Into its turn: the same line, the same place, its words alone changed. Until the reply is drawn, which goes over it:
      // a hub back from silence can say both at once.
      const thinking = frames.find((f) => f.says === "Thinking" && !f.reply);
      assert.ok(!thinking || (Math.abs(thinking.tkUnder - sending.tkUnder) <= 0.5 && thinking.tkH === 32), `the turn takes the same line: ${J([sending, thinking])}`);
      assert.ok(frames.every((f) => f.me === null || Math.abs(f.me - sending.me) <= 2), `the message never moved: ${brief(frames.filter((f) => Math.abs(f.me - sending.me) > 2).slice(0, 5))}`);
    } finally {
      if (paused) process.kill(pid, "SIGCONT");
    }
  });

  test("the line lost under a message just sent, 390 px wide: Reconnecting said once, in its line; the header and the message stay put", { timeout: 180_000 }, async () => {
    const id = await longThread(app, "Release night");
    await page().size(PHONE);
    await openAt(page(), id);
    const pid = hubPid(app.hub);
    const look = async () => ({ ...(await page().run(STATE(ASK))), ...(await page().run(HEAD("Reconnecting"))) });
    process.kill(pid, "SIGSTOP");
    try {
      await page().type(ASK);
      await page().press(SEND);
      await page().until(`(() => { const s = ${STATE(ASK)}; return s.anchor === 'anchored' && s.kind === 'sending'; })()`, 10_000);
      const sending = await look();
      assert.deepEqual([sending.says, sending.lines, sending.said], ["Sending", 1, []], J(sending));
      await page().run(LINE_SAYS("dialling"));
      await page().until(`${STATE(ASK)}.says === 'Reconnecting · Sending'`, 5_000);
      // Once it is said, and a while on: a label in the header is given its place a moment after it is drawn.
      for (const ms of [0, 100, 900]) {
        await sleep(ms);
        const s = await look();
        assert.deepEqual([s.says, s.head, s.said, s.lines, s.tall, s.me], ["Reconnecting · Sending", "Sending", ["line"], 1, sending.tall, sending.me], J([sending, s]));
      }
      await page().run(LINE_BACK);
    } finally {
      process.kill(pid, "SIGCONT");
    }
  });
}

describe("in Chrome", () => {
  let page;
  before(() => void (page = chromePage(app)));
  cases(() => page, [["desktop 1440x900", DESKTOP], ["tablet 834x1194", TABLET], ["phone 390x844", PHONE]]);
});

describe("in WebKit", { skip: !PW_DIR && "PLAYWRIGHT_DIR is not set" }, () => {
  let page;
  before(async () => {
    page = await webkitPage(app, PW_DIR);
    console.log(`webkit ${page.version}`);
  });
  after(() => page?.close());
  cases(() => page, [["desktop 1440x900", DESKTOP], ["tablet 834x1194", TABLET], ["phone 390x844", PHONE]]);
});
