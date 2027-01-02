// The Discussions reading surface on a real hub, in Chrome.
//   Two devices of one member's: what was read on one is read on the other. "New" stands where the member had read to on
//   whichever they read last, never over a discussion neither opened, and goes once they write, on either. The head never
//   counts what is new. A window left open says what came while it was out of sight.
//   One long discussion (demo/discussionTour.mjs): its helpers in one card, the question docked over a long reply, cards
//   of one width, the open discussion kept in sight under Working, and a command beside a sub-agent said to run.
//   Answers only (`feat:discussions_answers_only`): the member's choice on both devices, folding what is over and nothing
//   else; and on a hub that does not say it, nothing of it, whatever the member's row keeps. Find and Lineage open the
//   work they lead into.
//   More unread than a thread opens with, and a read mark the hub hears late: New still stands where it should.
//   A quoted passage and a second opinion's answer are never cut to hide three of their own lines or fewer, and
//   measuring them never lets go of the thread's end.
//   A jump to a question (Ctrl+↑) still on its way is let go of by Find's next match and by both ways back to the latest.
//
//   CHROME=… node --test test/discussions-ux-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp, ownThread } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { TOUR, TOUR_HELPERS, TOUR_TITLE } from "../demo/discussionTour.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const FLAG = "discussions_answers_only";

/** The app on a demo hub started with `env` more. */
async function appOn(t, env, opts = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    return await openApp({ width: 1440, height: 900, hover: true, ...opts, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

/** Another device of the same member's, paired on its own token, with nothing kept: its page at `hash`, `opts` as `app.page`'s (`heard`, a size). */
async function secondDevice(app, hash = "", opts = {}) {
  const made = JSON.parse(execFileSync(HUB, ["device", "Second screen", "--data", app.hub], { timeout: 20_000 }).toString());
  assert.ok(made.token, `a second device: ${Object.keys(made)}`);
  // `__pill` is there only for a page that says it is a test's.
  const script = `globalThis.__PILL_TEST__ = true; { const real = window.fetch; window.fetch = (u, o) => (String(u?.url ?? u).split("?")[0].endsWith("/pill.json") ? Promise.resolve(new Response(${J(J({ url: "/feed", token: made.token }))}, { headers: { "content-type": "application/json" } })) : real.call(window, u, o)); }`;
  const page = await app.page(`http://127.0.0.1:${app.port}/${hash}`, { script, ...opts });
  await page.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .th') && __pill.the().status.caughtUp === true`, 30_000);
  return page;
}

/** What an agent says in a thread, a finished turn of its own, with nobody asking. */
async function say(app, thread, ...entries) {
  const out = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread, entries: entries.map((e) => (typeof e === "string" ? { kind: "text", text: e } : e)) }) }).then((r) => r.json());
  assert.equal(out.ok, true, J(out));
}
const LONG = (name) => `${name}.\n\n${Array.from({ length: 40 }, (_, n) => `Line ${n + 1} of ${name}, long enough to fill the pane.`).join("\n\n")}`;

const go = (page, id, project = null) => page.run(`(__pill.go({ project: ${J(project)}, screen: ${id ? `{ kind: "thread", id: ${J(id)} }` : `{ kind: "none" }`} }), true)`);
const drawn = (words) => `[...document.querySelectorAll('.th article.ag')].some((a) => a.textContent.includes(${J(words)}))`;
/** The seam as it is drawn, and what the head says of new replies: nothing, whatever is new. */
const NEW = `(() => { const s = document.querySelector('.th .fsh'); const p = document.querySelector('.th .th-new'); return { seam: s ? s.querySelector('span').textContent : null, under: s?.nextElementSibling?.textContent.replace(/\\s+/g, ' ').slice(0, 200) ?? null, head: p?.textContent.trim() ?? document.querySelector('.th .thh')?.textContent.match(/\\d+\\+? new\\b/)?.[0] ?? null }; })()`;
/** The head counts nothing for a while, however late what is new is known. */
async function headCountsNothing(page, why) {
  for (let i = 0; i < 12; i++) {
    const now = await page.run(NEW);
    assert.equal(now.head, null, `${why}: ${J(now)}`);
    await sleep(100);
  }
}
/**
 * Scrolls up as a wheel does, older messages read in on the way, until the seam rests in sight clear of the docked
 * question, the head counting nothing at any step. How far under the pane's top it then is.
 */
async function upToSeam(page, ms = 60_000) {
  const UP = `(() => {
    const m = document.querySelector('.th .msgs'), s = document.querySelector('.th .fsh');
    const top = s ? Math.round(s.getBoundingClientRect().top - m.getBoundingClientRect().top) : null;
    // At the thread's very start it rests where it stands: there is nothing further up.
    if (top !== null && (Math.abs(top - 88) <= 12 || (m.scrollTop <= 1 && top >= 0 && top < m.clientHeight - 40))) return top;
    const by = top !== null ? top - 88 : -m.clientHeight * 0.5;
    m.dispatchEvent(new WheelEvent('wheel', { deltaY: Math.sign(by) * 40, bubbles: true }));
    m.scrollTop += by;
    return null;
  })()`;
  let rested = 0;
  let top = null;
  for (const end = Date.now() + ms; rested < 4; await sleep(100)) {
    top = await page.run(UP);
    rested = top === null ? 0 : rested + 1;
    const now = await page.run(NEW);
    assert.equal(now.head, null, `on the way up: ${J(now)}`);
    if (Date.now() > end) throw new Error(`the seam never came to rest in sight: ${J(now)}`);
  }
  return top;
}
/** When the hub last heard the member saw a thread. */
const heardAt = (app, id) => Number(rows(app.hub, "seen").find((r) => r.row?.id === id)?.at ?? 0);
async function heardAfter(app, id, at, what) {
  for (const end = Date.now() + 15_000; Date.now() < end; await sleep(100)) if (heardAt(app, id) > at) return;
  throw new Error(`the hub never heard ${what}`);
}
/** Leaves a thread as a member does, and waits until the hub has heard it was read. */
async function leave(app, page, id, what) {
  const at = Date.now() - 1;
  await go(page, null);
  await page.until(`!document.querySelector('.th #msg') || !location.hash.includes(${J(id)})`, 10_000);
  await heardAfter(app, id, at, what);
  // Both clocks past the mark: what is said next is later than it on any of them (reading.ts, SAME_MS).
  await sleep(1_700);
}
/**
 * To the thread's end, from where the reader had left it: a thread gone back to stands where it was scrolled
 * (shell/keptPanes.ts), with what came meanwhile under it.
 */
async function toLatest(page) {
  await page.until(`!!document.querySelector('.th .desk-dn')`, 10_000);
  await page.run(`(document.querySelector('.th .desk-dn').click(), true)`);
}
/** Nothing new is said for a while, however late a mark comes. */
async function nothingNew(page, why) {
  for (let i = 0; i < 12; i++) {
    const now = await page.run(NEW);
    assert.deepEqual([now.seam, now.head], [null, null], `${why}: ${J(now)}`);
    await sleep(100);
  }
}

test("two devices: New stands where the member had read to on whichever they read last, and goes once they write on either", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, {}, { quiet: true });
  try {
    await app.listen();
    const { id: D } = await ownThread(app, "Payout checks");
    await say(app, D, "The first finding: nothing was paid twice.");
    await app.until(drawn("The first finding"), 15_000);
    await nothingNew(app, "read as it came in");
    await leave(app, app, D, "the first device leaving");
    await say(app, D, LONG("The second finding"));
    await say(app, D, LONG("The third finding"));

    step("the second device, which never opened it, opens it cold: two new since the first device read it");
    const other = await secondDevice(app, `#/t/${D}`, { heard: true });
    try {
      await other.until(drawn("The third finding"), 20_000);
      await headCountsNothing(other, "two new above");
      step("scrolled up to, New stands over the first of them");
      await upToSeam(other);
      const met = await other.run(NEW);
      assert.equal(met.seam, "2 replies", J(met));
      assert.match(met.under, /The second finding/, "over the first reply not read, under the one that was");
      assert.match(await other.run(`document.querySelector('.th .fsh').getAttribute('aria-label')`), /^New since .+, 2 replies$/);
      await leave(app, other, D, "the second device leaving");

      step("back on the first device: read on the second, so nothing is new, whatever this one last saw");
      await go(app, D);
      await app.until(drawn("The third finding"), 15_000);
      await nothingNew(app, "read on the other device");
      await leave(app, app, D, "the first device leaving again");

      step("the member writes on the first device: what was new on the second goes");
      await say(app, D, "The fourth finding.");
      await go(other, D);
      await toLatest(other);
      await other.until(drawn("The fourth finding"), 15_000);
      await other.until(`document.querySelector('.th .fsh > span')?.textContent === '1 reply'`, 10_000);
      await go(app, D);
      await app.until(`document.querySelector('.th .fsh > span')?.textContent === '1 reply' && !!document.querySelector('.th #msg')?.__api`, 10_000);
      // On their own device it goes as the message is drawn as sent, never only once the hub's copy of it is in.
      await app.run(`(() => {
        const m = document.querySelector('.th .msgs');
        new MutationObserver((_, o) => {
          if (!m.querySelector(':scope > [data-pending]')) return;
          o.disconnect();
          requestAnimationFrame(() => requestAnimationFrame(() => (globalThis.__asSent = { sent: !!m.querySelector(':scope > [data-pending]'), fresh: !!m.querySelector(':scope > .fsh') })));
        }).observe(m, { childList: true });
        document.querySelector('.th #msg').__api.focus();
        return true;
      })()`);
      await app.send("Input.insertText", { text: "Thanks, ship it." });
      await app.until(`document.querySelector('.th #msg').textContent.includes('Thanks, ship it.')`, 5_000);
      const at = await app.run(`(() => { const r = document.querySelector('.th .sendc .snd').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
      await app.until(`!!globalThis.__asSent`, 10_000);
      assert.deepEqual(await app.run(`globalThis.__asSent`), { sent: true, fresh: false }, "gone with the message drawn as sent");
      await other.until(`[...document.querySelectorAll('.th article.me')].some((m) => m.textContent.includes('Thanks, ship it.')) && !document.querySelector('.th .fsh')`, 20_000);
      await nothingNew(other, "answered on the other device");
      await app.until(`(() => { const r = __pill.the().row('thread', ${J(D)}); return !!r && !r.turn && r.state !== 'running' && r.state !== 'queued'; })()`, 60_000);

      step("a window left open: what came while it was out of sight is new as it is looked at again");
      const sight = (state) => other.run(`(Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => ${J(state)} }), document.dispatchEvent(new Event('visibilitychange')), true)`);
      await sleep(1_700);
      await sight("hidden");
      await sleep(1_700);
      await say(app, D, "The fifth finding.");
      await other.until(drawn("The fifth finding"), 15_000);
      assert.equal((await other.run(NEW)).seam, null, "not while nobody looks");
      await sight("visible");
      await other.until(`document.querySelector('.th .fsh > span')?.textContent === '1 reply'`, 10_000);
      assert.match((await other.run(NEW)).under, /The fifth finding/);

      step("the same, its last read mark heard late: a reply that came before the hub heard it is still new");
      await sleep(1_700);
      await other.run(`(() => { const p = __pill.the(), send = p.send; window.__late = []; window.__letGo = () => { p.send = send; for (const a of window.__late.splice(0)) send.apply(p, a); return true; }; p.send = (...a) => (a[0] === 'thread.seen' ? (window.__late.push(a), { answer: new Promise(() => {}) }) : send.apply(p, a)); return true; })()`);
      await sight("hidden");
      assert.equal(await other.run(`window.__late.length`), 1, "told as it goes out of sight");
      await sleep(1_700);
      await say(app, D, "The sixth finding.");
      await other.until(drawn("The sixth finding"), 15_000);
      await sleep(1_700);
      const before = heardAt(app, D);
      await other.run(`window.__letGo()`);
      await heardAfter(app, D, before, "the late mark");
      await other.until(`(() => { const p = __pill.the(); const m = p.picks({ kind: 'seen', where: { 'row.kind': 'thread' } }, ['at', 'seen_rev']); const k = m?.keys.find((k) => k.endsWith(${J(D)})); return !!k && m.picked[k].at > ${before}; })()`, 15_000);
      await sight("visible");
      await other.until(`(() => { const s = document.querySelector('.th .fsh'); return s?.querySelector('span')?.textContent === '1 reply' && s.nextElementSibling.textContent.includes('The sixth finding'); })()`, 10_000);

      step("a discussion never opened on either says nothing is new: all of it is");
      const N = cmd(app.hub, "thread.create", { project: null, title: "Never opened", harness: "claude-code" }).result.output.row.id;
      await say(app, N, "One.");
      await say(app, N, LONG("Two"));
      for (const page of [app, other]) {
        await go(page, N);
        await page.until(drawn("Line 40 of Two"), 15_000);
        await nothingNew(page, "never read before");
      }
    } finally {
      await other.close();
    }
    const errors = app.said.filter((s) => s.level === "error");
    assert.deepEqual(errors, [], `no console errors: ${J(errors)}`);
  } finally {
    await app.close();
  }
});

test("a reply said the moment before a thread is gone back to stands under New, though its pane kept an older window", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, {}, { quiet: true });
  try {
    const { id: D } = await ownThread(app, "Said just now");
    await say(app, D, "The first word.");
    await app.until(drawn("The first word"), 15_000);
    for (let n = 1; n <= 4; n++) {
      await leave(app, app, D, `the member leaving, ${n}`);
      assert.equal(await app.run(`!!document.querySelector('.th[data-parked]')`), true, "its pane is kept");
      // Its watch rests, so the worker sends what comes once a second at most: gone back to well before that.
      await say(app, D, `Just now, ${n}.`);
      await go(app, D);
      await app.until(`(() => { const s = document.querySelector('.th:not([data-parked]) .fsh'); return s?.querySelector('span')?.textContent === '1 reply' && s.nextElementSibling.textContent.includes(${J(`Just now, ${n}.`)}); })()`, 5_000);
      // Said while it is on screen: read as it comes, New as it was.
      await say(app, D, `On screen, ${n}.`);
      await app.until(drawn(`On screen, ${n}.`), 15_000);
      assert.equal((await app.run(NEW)).seam, "1 reply");
    }
  } finally {
    await app.close();
  }
});

test("more unread than a thread opens with: the head counts none of it, and reading back finds New over the first", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, {}, { quiet: true });
  try {
    await app.listen();
    const { id: D } = await ownThread(app, "A long absence");
    await say(app, D, "The finding they had read.");
    await app.until(drawn("The finding they had read"), 15_000);
    await leave(app, app, D, "the member leaving");
    const REPLIES = 20;
    for (let n = 1; n <= REPLIES; n++) await say(app, D, ...Array.from({ length: 45 }, (_, i) => `Reply ${n}, part ${i + 1}.`));
    // Opened by a page begun since: the one it was left on has read on as they came (shell/keptPanes.ts, hive/warmTop.ts).
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp && !!document.querySelector('.col')`, 30_000);
    await go(app, D);
    await app.until(drawn(`Reply ${REPLIES}, part 45.`), 20_000);
    await headCountsNothing(app, "more new than the window holds");
    const held = await app.run(`(() => { const w = __pill.the().thread(${J(D)}); return { more: w.more, pieces: w.pieces.length }; })()`);
    const cut = await app.run(NEW);
    assert.equal(held.more, true, `older pieces than the window holds: ${J(held)}`);
    assert.equal(cut.seam, null, "no divider where the first new reply is not");

    step("scrolled up, older messages are read in until the first of them is: New stands there, with how many");
    await upToSeam(app, 120_000);
    const met = await app.run(NEW);
    assert.equal(met.seam, `${REPLIES} replies`, J(met));
    assert.match(met.under, /Reply 1, part 1\./, "over the first reply not read");
    const errors = app.said.filter((s) => s.level === "error");
    assert.deepEqual(errors, [], `no console errors: ${J(errors)}`);
  } finally {
    await app.close();
  }
});

/** The question's top under the pane's, or null when it is not drawn; and whether the `reconciled` line of an answer is in sight. */
const PANE = `const m = document.querySelector('.th .msgs');
  const topOf = (n) => { const q = [...m.querySelectorAll(':scope > article.me')].find((e) => e.textContent.includes('Question ' + n + '?')); return q ? Math.round(q.getBoundingClientRect().top - m.getBoundingClientRect().top) : null; };
  const seen = (n) => { const p = [...m.querySelectorAll('article.ag p')].find((e) => e.textContent.includes('of Answer ' + n + ', reconciled')); const r = p?.getBoundingClientRect(), b = m.getBoundingClientRect(); return !!r && r.height > 0 && r.top >= b.top && r.bottom <= b.bottom; };
  const frame = () => new Promise((r) => requestAnimationFrame(r));
  const polite = document.querySelector('[data-announcer=polite]');
  const said = [];
  const heard = new MutationObserver(() => polite.textContent && said.push(polite.textContent));
  heard.observe(polite, { childList: true, subtree: true, characterData: true });
  const up = () => { const mac = /Mac|iPhone|iPad/.test(navigator.userAgent); document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true })); };`;
/** Hops up by the key, each jump let finish (it says where it is once it has), to question `n`. How far under the pane's top it lands. */
async function hopTo(page, n) {
  const all = [];
  for (let i = 0; i < 8; i++) {
    const at = await page.run(`(async () => { ${PANE}
      up();
      for (const end = performance.now() + 6_000; performance.now() < end && !said.some((s) => /Question \\d/.test(s)); ) await frame();
      heard.disconnect();
      return { said, top: topOf(${n}) };
    })()`);
    all.push(at);
    if (at.said.some((s) => s.includes(`Question ${n}?`))) return at.top;
  }
  throw new Error(`never at question ${n}: ${J(all)}`);
}
/**
 * The key's jump up to question `n`, and `press` while it is on its way: in the same task, before it has moved the pane,
 * or (`held`) two frames on, landed and held there while what is around it is drawn. Then every frame for longer than a
 * jump may hold the pane (2.5s, `READING_SETTLE_MS`): where the question stood, and all that was said.
 */
const cutShort = (page, n, press, held) =>
  page.run(`(async () => { ${PANE}
    up();
    let there = null;
    if (${held}) {
      await frame();
      await frame();
      there = { top: topOf(${n}), said: [...said], seen: seen(${n}) };
    }
    ${press};
    const tops = [];
    for (const end = performance.now() + 3_200; performance.now() < end; ) {
      await frame();
      tops.push(topOf(${n}));
    }
    heard.disconnect();
    return { there, tops, said, seen: seen(${n}), short: Math.round(m.scrollHeight - m.scrollTop - m.clientHeight), down: !!document.querySelector('.th .desk-dn'), away: !!document.querySelector('.th .tf-jump-b') };
  })()`);

test("a jump to a question still on its way is let go of by Find's next match and by both ways back to the latest", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, {}, { quiet: true });
  try {
    await app.listen();
    const { id: D } = await ownThread(app, "Eight questions");
    const member = await app.run(`__pill.the().status.member`);
    const tell = async (...entries) => {
      const out = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: D, entries, every_ms: 1, chunk: 400 }) }).then((r) => r.json());
      assert.equal(out.ok, true, J(out));
    };
    // Each answer taller than the pane; a word for Find in the middle of two of them, well under their questions.
    const answer = (n) => Array.from({ length: 40 }, (_, i) => `Line ${i + 1} of Answer ${n}${i === 24 && (n === 6 || n === 8) ? ", reconciled" : ""}.`).join("\n\n");
    for (let n = 1; n <= 8; n++) await tell({ kind: "message", from: { kind: "member", member }, text: `Question ${n}?` }, { kind: "text", text: answer(n) });
    await app.until(drawn("Line 40 of Answer 8."), 20_000);
    const LATEST = `document.querySelector('.th .desk-dn').click()`;
    const FIELD = `[...document.querySelectorAll('.tf-in')].find((e) => e.offsetParent !== null)`;
    const OLDER = `${FIELD}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', shiftKey: true, bubbles: true, cancelable: true }))`;
    /** It was on its way when it was let go of, and from then on it never took the pane nor said it was there. */
    const letGo = (cut, at, held, why) => {
      if (held) {
        assert.ok(cut.there.top !== null && Math.abs(cut.there.top - at) <= 2, `${why}: landed: ${J({ at, there: cut.there })}`);
        assert.deepEqual([cut.there.said, cut.there.seen], [[], false], `${why}: still held there`);
      } else assert.deepEqual(cut.tops.filter((y) => y !== null && Math.abs(y - at) <= 2), [], `${why}: never taken to the question`);
      assert.deepEqual(cut.said.filter((s) => /Question \d/.test(s)), [], `${why}: never said to be at the question`);
    };

    for (const held of [false, true]) {
      const when = held ? "landed and held" : "just pressed";
      step(`Jump to latest, the jump ${when}: the pane goes to the end and stays`);
      const at = await hopTo(app, 7);
      const cut = await cutShort(app, 6, LATEST, held);
      letGo(cut, at, held, `Jump to latest, ${when}`);
      assert.ok(cut.short <= 4 && !cut.down, `at the end: ${J({ ...cut, tops: cut.tops.slice(-3) })}`);
    }

    step("Find opened, on the newest of its two matches");
    const openFind = async (page) => {
      await page.run(`(() => { const mac = /Mac|iPhone|iPad/.test(navigator.userAgent); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true })); return true; })()`);
      await page.until(`!!(${FIELD})`, 10_000);
      await page.run(`(() => { const i = ${FIELD}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'reconciled'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    };
    const onMatch = (page, n, at) => page.until(`(() => { ${PANE} heard.disconnect(); return seen(${n}) && [...document.querySelectorAll('.tf-n')].some((e) => e.textContent.replace(/\\s/g, '') === '${at}/2'); })()`, 15_000);
    await openFind(app);
    for (const held of [false, true]) {
      const when = held ? "landed and held" : "just pressed";
      await onMatch(app, 8, 1);
      step(`Find's older match, the jump ${when}: the match comes into sight and stays`);
      const at = await hopTo(app, 7);
      const cut = await cutShort(app, 6, OLDER, held);
      letGo(cut, at, held, `Find, ${when}`);
      assert.equal(cut.seen, true, `the match in sight: ${J({ ...cut, tops: cut.tops.slice(-3) })}`);
      await onMatch(app, 6, 2);
      // Round to the newest again.
      await app.run(`(${OLDER}, true)`);
    }

    step("far behind the latest, on a device that never held the match (the window jumped to): its own Jump to latest");
    for (let n = 1; n <= 30; n++) await tell(...Array.from({ length: 45 }, (_, i) => ({ kind: "text", text: `Reply ${n}, part ${i + 1}.` })));
    for (const held of [false, true]) {
      const when = held ? "landed and held" : "just pressed";
      // A new one each time: only pieces far from any a device holds are jumped to in a window of their own (engine.ts, `JUMP_NEAR`).
      const other = await secondDevice(app, `#/t/${D}`, { heard: true });
      try {
        await other.until(drawn("Reply 30, part 45."), 20_000);
        await openFind(other);
        // Both found, neither held: none is stepped onto until Older is pressed.
        await other.until(`document.querySelector('.th .tf-n')?.textContent.trim() === '2'`, 15_000);
        await other.run(`(${OLDER}, true)`);
        await onMatch(other, 8, 1);
        await other.until(`!!document.querySelector('.th .tf-jump-b')`, 10_000);
        const at = await hopTo(other, 8);
        const cut = await cutShort(other, 7, `document.querySelector('.th .tf-jump-b').click()`, held);
        letGo(cut, at, held, `the way back from Find, ${when}`);
        assert.ok(cut.short <= 4 && !cut.down && !cut.away, `at the live end: ${J({ ...cut, tops: cut.tops.slice(-3) })}`);
        assert.equal(await other.run(drawn("Reply 30, part 45.")), true, "the latest is drawn");
      } finally {
        await other.close();
      }
    }
    const errors = app.said.filter((s) => s.level === "error");
    assert.deepEqual(errors, [], `no console errors: ${J(errors)}`);
  } finally {
    await app.close();
  }
});

/** `n` letters of plain words. */
const prose = (n) => "The retry keeps the batch as it was first sent and pays nobody twice. ".repeat(Math.ceil(n / 70)).slice(0, n - 1).trimEnd() + ".";
/** Each box cut to `most` lines: how many lines its words are, how many are drawn, and whether it says there is more. */
const CUTS = (box, toggle) => `[...document.querySelectorAll(${J(`.th ${box}`)})].map((el) => {
  const line = parseFloat(getComputedStyle(el).lineHeight), top = el.getBoundingClientRect().top;
  const r = document.createRange();
  r.selectNodeContents(el);
  return { line, words: Math.round((r.getBoundingClientRect().bottom - top) / line), drawn: Math.round((el.clientHeight / line) * 10) / 10, more: [...document.querySelectorAll(${J(`.th ${toggle}`)})].some((b) => b.getAttribute('aria-controls') === el.id) };
})`;
/** Three lines past the cut or fewer are drawn, with nothing to press; more are cut at `most`, with the way to them. */
function neverCutShort(cuts, most, at) {
  for (const c of cuts) {
    const whole = c.words <= most + 3;
    assert.deepEqual([c.drawn, c.more], [whole ? c.words : most, !whole], `${at}: ${J(c)}`);
  }
  const lengths = new Set(cuts.map((c) => c.words));
  for (const n of [most + 1, most + 2, most + 3, most + 4]) assert.ok(lengths.has(n), `${at}: one of ${n} lines among ${J([...lengths])}`);
}

test("a quoted passage and a second opinion's answer: three of their own lines or fewer are never hidden, more have a way to them", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, {}, { quiet: true });
  try {
    const { id: D } = await ownThread(app, "Quotes and second opinions");
    const text = Array.from({ length: 16 }, (_, n) => `> "${prose(60 + n * 40)}"\nComment: Point ${n + 1}.`).join("\n\n");
    assert.equal((await app.run(`__pill.the().send("thread.send", { thread: ${J(D)}, text: ${J(text)} }).answer`)).ok, true);
    await app.until(`document.querySelectorAll('.th article.me .cte blockquote p').length === 16`, 20_000);
    // Its answer first: the turn it starts may not have begun as the message is drawn.
    await app.until(`document.querySelectorAll('.th article.ag:not([data-ahead])').length >= 1 && (() => { const r = __pill.the().row('thread', ${J(D)}); return !!r && !r.turn && r.state !== 'running' && r.state !== 'queued'; })()`, 60_000);
    // A message sent is drawn anew once the hub has it, its passages as short as they are cut until each has measured
    // itself, and measured again as words are drawn anew or a pane resizes. Neither is the reader scrolling up: taken for
    // it, the thread let go of its end and what came in next was out of sight.
    await sleep(1_500);
    const held = `(() => { const m = document.querySelector('.th .msgs'); return { atEnd: m.scrollHeight - m.scrollTop - m.clientHeight <= 1, jump: !!document.querySelector('.th .desk-dn') }; })()`;
    assert.deepEqual(await app.run(held), { atEnd: true, jump: false }, "answered, the thread is still at its end");
    const whole = await app.run(`(async () => {
      const ps = [...document.querySelectorAll('.th article.me .cte blockquote p')];
      for (let i = 0; i < 3; i++) {
        for (const p of ps) p.firstChild.data = p.firstChild.data;
        await new Promise((r) => setTimeout(r, 200));
      }
      return ps.filter((p) => p.hasAttribute('data-whole')).length;
    })()`);
    assert.ok(whole > 0, "one of them at least drawn whole");
    assert.deepEqual(await app.run(held), { atEnd: true, jump: false }, "measured again, the thread is still at its end");
    // Seven to ten short lines each, broken where written, so they are as many on a phone as on a desktop.
    const LINES = [7, 8, 9, 10];
    const answers = LINES.map((n) => ({ kind: "consult", consult_id: `cns_01M9DF68C0KN5V8R26FZKNZV${String(n).padStart(2, "0")}`, model: "gpt-6.1-sol", harness: "codex", question: "Is it safe?", read_only: true, blocking: true, state: "done", started_at: Date.now() - 5_000, duration_ms: 4_000, answer: Array.from({ length: n }, (_, i) => `Point ${i + 1} of ${n} holds.`).join("  \n") }));
    await say(app, D, ...answers);
    const all = (page) =>
      page.until(`document.querySelectorAll('.th .cns-a').length === ${LINES.length}`, 20_000).catch(async (e) => {
        throw new Error(`${e.message}: ${J(await page.run(`({ cards: document.querySelectorAll('.th .cns').length, turns: [...document.querySelectorAll('.th .msgs > [data-k]')].map((t) => t.dataset.k + ' ' + t.className), says: document.querySelector('.th .msgs')?.textContent.slice(-300), pieces: (__pill.the().thread(${J(D)})?.pieces ?? []).slice(-8).map((p) => p.entry?.kind ?? Object.keys(p).join()) })`))}`);
      });
    await all(app);
    const small = await secondDevice(app, `#/t/${D}`, { width: 390, height: 844 });
    try {
      await all(small);
      for (const [name, page] of [["a desktop", app], ["a phone", small]]) {
        await sleep(1_000);
        neverCutShort(await page.run(CUTS(".cns-a", ".cns-more")), 6, `${name}, an answer`);
        await toStart(page);
        await page.until(`document.querySelectorAll('.th article.me .cte blockquote p').length === 16`, 10_000);
        await sleep(500);
        neverCutShort(await page.run(CUTS(".cte blockquote p", ".cte-more")), 3, `${name}, a quote`);
      }
    } finally {
      await small.close();
    }
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------- the long discussion

const row = (app, id) => rows(app.hub, "thread").find((x) => x.id === id);
async function eventually(f, what, ms = 60_000) {
  for (const end = Date.now() + ms; ; await sleep(250)) {
    const v = await f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
  }
}
/** The tour told up to its `n`th question on the rich seed, one helper of its first answer held at work: its id. */
async function tour(app, n) {
  const project = rows(app.hub, "project").find((p) => p.name === "Backoffice & Payments").id;
  const helper = (title) => rows(app.hub, "thread").find((x) => x.title === title)?.id;
  const rests = (id) => !row(app, id)?.turn && !["running", "queued"].includes(row(app, id)?.state);
  for (const title of ["Trace failed batch 4471", ...Object.keys(TOUR_HELPERS)]) await eventually(() => Number(row(app, helper(title))?.last_seq ?? 0) >= 4 && rests(helper(title)), `${title} told`, 240_000);
  const [held, words] = Object.entries(TOUR_HELPERS)[0];
  cmd(app.hub, "thread.send", { thread: helper(held), text: words });
  await eventually(() => row(app, helper(held))?.state === "running", `${held} at work`);
  const D = cmd(app.hub, "thread.create", { project, title: TOUR_TITLE }).result.output.row.id;
  for (const text of TOUR.slice(0, n)) {
    const before = Number(row(app, D)?.last_seq ?? 0);
    cmd(app.hub, "thread.send", { thread: D, text });
    await eventually(() => Number(row(app, D)?.last_seq ?? 0) >= before + 4 && rests(D), `the answer to "${text.slice(0, 40)}"`, 120_000);
  }
  return { D, project, held };
}
/** What of the work the thread draws; `folded`: the lines that stand for it. */
const WORK = `(() => { const q = (s) => document.querySelectorAll('.th ' + s).length; return { folded: [...document.querySelectorAll('.th .rcp .rcp-t')].map((r) => [...r.children].map((x) => x.textContent).join(', ')), runs: q('.btw:not(.rcp) .wkh'), crews: q('.crw'), changes: q('.chg'), agents: q('.mc[data-kind=subagent]') }; })()`;
/** Brings the thread's start into sight, as a wheel does. */
const toStart = async (page) => {
  for (let i = 0; i < 60; i++) {
    if (await page.run(`(() => { const s = document.querySelector('.th .msgs'); if (s.scrollTop <= 1) return true; s.dispatchEvent(new WheelEvent('wheel', { deltaY: -40, bubbles: true })); s.scrollTop = Math.max(0, s.scrollTop - s.clientHeight * 0.8); return false; })()`)) return;
    await sleep(80);
  }
};
const MORE = `document.querySelector('.th .thh [aria-label="More"]')`;
const ANSWERS = `[...document.querySelectorAll('.upop .mi')].find((i) => i.textContent.trim() === 'Answers only')`;
async function openMore(page) {
  await page.run(`(${MORE}.click(), true)`);
  await page.until(`[...document.querySelectorAll('.upop .mi')].some((i) => /^(Pin|Unpin)$/.test(i.textContent.trim()))`, 10_000);
}
/** More, shut by the choice made in it alone: no Escape, and its button no longer said to be open. */
const shutByChoice = (page) => page.until(`!document.querySelector('[data-slot=menu-content]:popover-open') && ${MORE}.getAttribute('aria-expanded') !== 'true'`, 5_000);
const closeMore = async (page) => {
  await page.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
  await page.until(`!document.querySelector('.upop .mi')`, 10_000);
};

test("a long discussion: one card of helpers, the question docked, one width, its row kept under Working; answers only on both devices", { timeout: 600_000 }, async (t) => {
  const app = await appOn(t, { PILL_HUB_FEATURES: FLAG }, { rich: true });
  try {
    const { D, project, held } = await tour(app, 3);
    await go(app, D, project);
    await app.until(`document.querySelectorAll('.th article.ag:not([data-ahead])').length >= 2`, 20_000);
    await sleep(800);

    step("a second opinion and a question between threads are as wide as the messages' column, with no sentence of facts");
    await app.until(`!!document.querySelector('.th .cns') && !!document.querySelector('.th .peer')`, 15_000);
    const wide = await app.run(`(() => { const w = (e) => Math.round(e.getBoundingClientRect().width); const col = document.querySelector('.th .mc[data-kind=consult]').parentElement; const s = getComputedStyle(col); return { col: Math.round(col.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight)), consult: w(document.querySelector('.th .cns')), peer: w(document.querySelector('.th .peer')), pads: [...new Set([...document.querySelectorAll('.th :is(.cns, .peer)')].map((e) => getComputedStyle(e).paddingLeft))], facts: [...document.querySelectorAll('.th .cns .cns-k')].map((k) => [...k.childNodes].filter((n) => n.nodeType === 3).map((n) => n.textContent).join("").trim()) }; })()`);
    assert.ok(Math.abs(wide.consult - wide.col) <= 1 && Math.abs(wide.peer - wide.col) <= 1, J(wide));
    assert.deepEqual([wide.pads, wide.facts], [["24px"], ["xhigh", "Reviewer", "Read-only"]], J(wide));

    step("the first answer: three helpers in one card, each named by its work");
    await toStart(app);
    await app.until(`document.querySelectorAll('.th .crw .crw-r').length === 3`, 15_000);
    const crew = await app.run(`(() => { const c = document.querySelector('.th .crw'); return { cards: document.querySelectorAll('.th .crw').length, names: [...c.querySelectorAll('.crw-n')].map((n) => n.textContent), tally: [...c.querySelectorAll('.crw-ty > span')].map((x) => x.textContent) }; })()`);
    assert.deepEqual(crew, { cards: 1, names: ["Trace failed batch 4471", ...Object.keys(TOUR_HELPERS)], tally: ["1 running", "2 done"] }, J(crew));
    const failed = await app.run(`(() => { const f = document.querySelector('.th .alh > .as.st.bad'); if (!f) return null; const l = f.closest('.alh').getBoundingClientRect(), r = f.getBoundingClientRect(); return { word: f.textContent.trim(), inside: r.top >= l.top - 1 && r.bottom <= l.bottom + 1, end: Math.round(l.right - r.right) }; })()`);
    if (failed) assert.ok(failed.inside && failed.end >= 0, `Failed on its row's own line: ${J(failed)}`);

    // Who does it is whole or not there, and the name loses no letter to it; what counts or ticks keeps its figures even.
    const squeezed = await app.run(`[...document.querySelectorAll('.th .crw-r')].map((r) => {
      const n = r.querySelector('.crw-n'), m = r.querySelector('.crw-m').firstChild, was = m.data, g = document.createRange();
      const seen = () => m.parentElement.getBoundingClientRect().top < r.querySelector('.crw-w').getBoundingClientRect().bottom;
      const before = seen();
      m.data = 'Workhorse '.repeat(40);
      g.selectNodeContents(n);
      const out = { name: n.textContent, box: n.getBoundingClientRect().width, words: g.getBoundingClientRect().width, before, after: seen() };
      m.data = was;
      return out;
    })`);
    for (const s of squeezed) assert.ok(s.before && !s.after && s.box >= s.words - 0.01, `the name whole, a role with no room for it gone: ${J(s)}`);
    assert.deepEqual(await app.run(`[...new Set([...document.querySelectorAll('.th :is(.crw-s, .crw-ty)')].map((e) => getComputedStyle(e).fontVariantNumeric))]`), ["tabular-nums"]);

    step("the question is docked once its bubble is above the top, on one line, and a press goes back to it");
    assert.equal(await app.run(`document.querySelector('.th .rdk-q')?.textContent ?? null`), null, "its own bubble is in sight");
    await app.run(`(() => { const s = document.querySelector('.th .msgs'); s.dispatchEvent(new WheelEvent('wheel', { deltaY: 40, bubbles: true })); s.scrollTop += document.querySelector('.th article.me').getBoundingClientRect().bottom - s.getBoundingClientRect().top + 160; return true; })()`);
    // A long question is cut at its end, as the Turn outline cuts it.
    await app.until(`(document.querySelector('.th .rdk-q')?.textContent ?? '').length > 20`, 10_000);
    const asked = await app.run(`document.querySelector('.th .rdk-q').textContent`);
    assert.ok(TOUR[0].startsWith(asked.replace(/(…|\.\.\.)$/, "").trimEnd()), asked);
    await app.until(`document.querySelector('.th .rdk-q').getAnimations().every((a) => a.playState !== 'running')`, 5_000);
    const dock = await app.run(`(() => { const q = document.querySelector('.th .rdk-q'), r = q.getBoundingClientRect(), m = document.querySelector('.th .msgs').getBoundingClientRect(); return { h: r.height, top: Math.round(r.top - m.top), radius: parseFloat(getComputedStyle(q).borderTopLeftRadius) >= 16, says: q.getAttribute('aria-label') }; })()`);
    // A wheel over it scrolls the messages under it, as one beside it does.
    const topNow = () => app.run(`document.querySelector('.th .msgs').scrollTop`);
    const wheeled = await topNow();
    const over = await app.run(`(() => { const r = document.querySelector('.th .rdk-q').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", ...over, deltaX: 0, deltaY: 60 });
    await app.until(`Math.abs(document.querySelector('.th .msgs').scrollTop - ${wheeled + 60}) <= 2`, 5_000);
    assert.deepEqual(dock, { h: 32, top: 8, radius: true, says: `Answering: ${asked.replace(/[.?!…]+$/, "")}. Go to the question` });
    await app.run(`(document.querySelector('.th .rdk-q').click(), true)`);
    await app.until(`(() => { const q = [...document.querySelectorAll('.th article.me')].find((m) => m.textContent.includes(${J(TOUR[0])})); const m = document.querySelector('.th .msgs').getBoundingClientRect(); return !!q && q.getBoundingClientRect().top >= m.top - 1 && !document.querySelector('.th .rdk-q'); })()`, 10_000);

    step("answers only, chosen on the second device, is the first's too: what is over folds, what still runs does not");
    const other = await secondDevice(app);
    try {
      await go(other, D, project);
      await other.until(`document.querySelectorAll('.th article.ag').length >= 2`, 20_000);
      const whole = await app.run(WORK);
      assert.deepEqual(whole.folded, []);
      assert.ok(whole.runs >= 1 && whole.crews === 1 && whole.changes === 1, J(whole));
      await openMore(other);
      assert.equal(await other.run(`${ANSWERS}?.getAttribute('aria-checked')`), "false");
      await other.run(`(${ANSWERS}.click(), true)`);
      await shutByChoice(other);
      await other.until(`document.querySelectorAll('.th .rcp').length >= 1`, 10_000);
      await app.until(`document.querySelectorAll('.th .rcp').length >= 1`, 15_000);
      assert.equal(rows(app.hub, "member").find((m) => m.ui_prefs)?.ui_prefs.answers_only, true, "kept by the hub");
      assert.equal(await app.run(`Object.keys(localStorage).some((k) => /answers/.test(k))`), false, "and by no device alone");
      await sleep(400);
      const folded = await app.run(WORK);
      // One helper of the crew still runs, so the crew stays whole, and out of the count.
      assert.equal(folded.crews, 1, J(folded));
      assert.match(folded.folded[0], /^\d+ steps?, 3 files$/, J(folded));
      assert.deepEqual([folded.runs, folded.changes, folded.agents], [0, 0, 0], J(folded));
      assert.doesNotMatch(folded.folded.join(" "), /fail/i, "a line of counts never says a failure");
      assert.ok(await app.run(drawn("Found it. A merchant name over 35 characters")), "the answer stays");
      assert.ok(await app.run(`document.querySelector('.th .crw')?.textContent.includes(${J(held)})`));

      step("a press opens that turn's work alone, and closes it");
      const line = `document.querySelector('.th .rcp .fold')`;
      assert.match(await app.run(`${line}.getAttribute('aria-label')`), /^Show the work: /);
      const lines = folded.folded.length;
      await app.run(`(${line}.click(), true)`);
      await app.until(`${line}.getAttribute('aria-expanded') === 'true' && document.querySelectorAll('.th .chg').length === 1`, 10_000);
      assert.equal((await app.run(WORK)).folded.length, lines, "its line stays, to close it by");
      await app.run(`(${line}.click(), true)`);
      await app.until(`document.querySelectorAll('.th .chg').length === 0`, 10_000);

      step("turned off on the first device, the second reads everything again, and the hub keeps nothing of it");
      await openMore(app);
      assert.equal(await app.run(`${ANSWERS}?.getAttribute('aria-checked')`), "true", "the other device's choice, ticked here");
      await app.run(`(${ANSWERS}.click(), true)`);
      await shutByChoice(app);
      await app.until(`document.querySelectorAll('.th .rcp').length === 0`, 10_000);
      await other.until(`document.querySelectorAll('.th .rcp').length === 0`, 15_000);
      assert.ok(rows(app.hub, "member").every((m) => m.ui_prefs?.answers_only === undefined));
      cmd(app.hub, "member.set_ui_prefs", { answers_only: true });
      await app.until(`document.querySelectorAll('.th .rcp').length >= 1`, 15_000);
    } finally {
      await other.close();
    }

    step("Find and Lineage lead into work that rests folded: its line opens, and what was looked for is there");
    const inSight = (what) => `(() => { const e = ${what}, m = document.querySelector('.th .msgs').getBoundingClientRect(), r = e?.getBoundingClientRect(); return !!r && r.height > 0 && r.bottom > m.top && r.top < m.bottom; })()`;
    const ASKED = "Can any path pay a merchant twice?";
    const CARD = `document.querySelector('.th .mc[data-kind=consult]')`;
    const opened = () => app.run(`[...document.querySelectorAll('.th .rcp .fold')].filter((b) => b.getAttribute('aria-expanded') === 'true').length`);
    await app.until(`!document.querySelector('.th .cns')`, 10_000);
    const folded = (await app.run(WORK)).folded.length;
    await app.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true, cancelable: true })), true)`);
    const field = `[...document.querySelectorAll('.tf-in')].find((e) => e.offsetParent !== null)`;
    await app.until(`!!(${field})`, 10_000);
    await app.run(`(() => { const i = ${field}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(ASKED)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.until(inSight(CARD), 20_000).catch(async (e) => {
      throw new Error(`Find: ${e.message}: ${J(await app.run(WORK))} ${J(await app.run(`document.querySelector('.tf-n')?.textContent ?? null`))}`);
    });
    await app.run(`(${field}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
    await app.until(`!(${field})`, 10_000);
    assert.equal(await opened(), 1, `that turn's line alone is opened, of ${folded}`);
    // Folded again by hand, and gone to from its row in Lineage.
    await app.run(`([...document.querySelectorAll('.th .rcp .fold')].find((b) => b.getAttribute('aria-expanded') === 'true').click(), true)`);
    await app.until(`!document.querySelector('.th .cns')`, 10_000);
    await app.run(`([...document.querySelectorAll('.th .thh button')].find((b) => /lineage/i.test(b.getAttribute('aria-label') ?? '')).click(), true)`);
    const ROW = `document.querySelector('.lnr[data-kind=consult] button.lnr-b')`;
    await app.until(`!!(${ROW})`, 15_000);
    await app.run(`(${ROW}.click(), true)`);
    await app.until(inSight(CARD), 10_000).catch(async (e) => {
      throw new Error(`Lineage: ${e.message}: ${J(await app.run(WORK))}`);
    });
    assert.equal(await opened(), 1, "its turn's line is open");
    // A sub-agent's card, found by its call's own words, which Find reads with Tool output on.
    const AGENT = `[...document.querySelectorAll('.th .mc[data-kind=subagent]')].find((c) => c.textContent.includes('Check the ledger for repeats'))`;
    assert.equal(await app.run(`!!(${AGENT})`), false, "folded in its turn's line");
    await app.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true, cancelable: true })), true)`);
    await app.until(`!!(${field})`, 10_000);
    await app.run(`([...document.querySelectorAll('.tf-t')].find((b) => b.textContent.trim() === 'Tool output').click(), true)`);
    await app.run(`(() => { const i = ${field}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'Check the ledger for repeats'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.until(inSight(AGENT), 20_000).catch(async (e) => {
      throw new Error(`Find, a sub-agent: ${e.message}: ${J(await app.run(WORK))} ${J(await app.run(`document.querySelector('.tf-n')?.textContent ?? null`))}`);
    });
    await app.run(`([...document.querySelectorAll('.tf-t')].find((b) => b.textContent.trim() === 'Tool output').click(), true)`);
    await app.run(`(${field}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
    await app.until(`!(${field})`, 10_000);
    assert.equal(await opened(), 2, "its turn's line is open too");
    await app.run(`(document.querySelector('.lnp .lnp-x')?.click(), true)`);
    await app.until(`!document.querySelector('.lnp .lnp-x')`, 10_000);

    step("two late findings under a docked question: the head counts neither, and New is read clear of the dock");
    await leave(app, app, D, "the first device leaving the long discussion");
    await say(app, D, LONG("The first late finding"));
    await say(app, D, LONG("The second late finding"));
    await go(app, D, project);
    await toLatest(app);
    await app.until(`${drawn("Line 40 of The second late finding")} && !!document.querySelector('.th .rdk[data-on]')`, 20_000);
    await headCountsNothing(app, "two late findings above");
    const rests = await upToSeam(app);
    const late = await app.run(NEW);
    assert.equal(late.seam, "2 replies", J(late));
    assert.match(late.under, /The first late finding/, "over the first of them");
    const fade = await app.run(`(() => { const d = document.querySelector('.th .rdk[data-on] > .rdk-in'); return d ? parseFloat(getComputedStyle(d, '::before').height) : null; })()`);
    assert.ok(fade > 0 && rests >= fade, `the question stays docked, New clear of it and its fade: ${J({ rests, fade })}`);

    step("Lineage: a group's count ends where its rows' states do, on a phone and beside the pane");
    const countEnds = async (page) => {
      await page.run(`([...document.querySelectorAll('.th .thh button')].find((b) => /lineage/i.test(b.getAttribute('aria-label') ?? '')).click(), true)`);
      await page.until(`!!document.querySelector('.lnb-grp .lnb-gh') && document.querySelectorAll('.lnb-grp .lnr-s').length > 0`, 15_000);
      return page.run(`[...document.querySelectorAll('.lnb-grp')].filter((g) => g.querySelector('.lnr-s')).map((g) => { const h = g.querySelector('.lnb-gh'); return { chevrons: !!g.querySelector('button.lnr-x'), count: Math.round((h.getBoundingClientRect().right - parseFloat(getComputedStyle(h).paddingRight)) * 10) / 10, states: [...new Set([...g.querySelectorAll('.lnr-s')].map((s) => Math.round(s.getBoundingClientRect().right * 10) / 10))] }; })`);
    };
    const small = await secondDevice(app, "", { width: 390, height: 844 });
    try {
      await go(small, D, project);
      await small.until(`document.querySelectorAll('.th article.ag').length >= 1`, 20_000);
      for (const [name, page] of [["a phone", small], ["a desktop", app]]) {
        const groups = await countEnds(page);
        assert.ok(groups.length >= 1, name);
        for (const g of groups) for (const end of g.states) assert.ok(Math.abs(end - g.count) <= 0.5, `${name}: ${J(groups)}`);
      }
      await go(app, D, project);
    } finally {
      await small.close();
    }

    // Left partway up, the reader goes back to the end: the live turn is drawn there.
    await app.until(`!!document.querySelector('.th .desk-dn')`, 10_000);
    await app.run(`(document.querySelector('.th .desk-dn').click(), true)`);
    await app.until(`(() => { const m = document.querySelector('.th .msgs'); return !document.querySelector('.th .desk-dn') && m.scrollHeight - m.scrollTop - m.clientHeight < 4; })()`, 15_000);

    step("at work: the head says how long, the command beside a sub-agent is said to run, and its row stays under Working");
    cmd(app.hub, "thread.send", { thread: D, text: TOUR.at(-1) });
    await app.until(`document.querySelector('.th .th-word')?.textContent.trim() === 'Running' && !!document.querySelector('.th .th-el')`, 30_000);
    assert.match(await app.run(`document.querySelector('.th .th-el').textContent`), /^(<1|\d+) ?(s|sec|min)/);
    await app.until(`(() => { const m = document.querySelector('.th .msgs'); return !!m && [...m.querySelectorAll('*')].some((e) => e.children.length === 0 && /Replaying 10 to 31 March/.test(e.textContent) && e.getClientRects().length > 0); })()`, 30_000);
    // The live turn is drawn whole, whatever the choice: its runs, its sub-agent.
    const live = await app.run(`(() => { const a = [...document.querySelectorAll('.th article.ag')].at(-1); return { folded: !!a.querySelector('.rcp'), agent: !!a.querySelector('.mc[data-kind=subagent]'), says: a.textContent.replace(/\\s+/g, ' ').slice(0, 200) }; })()`);
    assert.deepEqual([live.folded, live.agent], [false, true], `live work is never folded: ${J(live)}`);
    const working = `document.querySelector('nav.col section.tfl[aria-label=Working]')`;
    await app.until(`!!${working}?.querySelector('.tfl-peek li')`, 20_000);
    const peek = await app.run(`(() => { const f = ${working}; return { open: f.querySelector('[aria-expanded]')?.getAttribute('aria-expanded'), rows: [...f.querySelectorAll('li')].map((l) => l.textContent.includes(${J(TOUR_TITLE)})) }; })()`);
    assert.deepEqual(peek, { open: "false", rows: [true] }, "the open discussion alone, the rest folded");
  } finally {
    await app.close();
  }
});

test("answers only on a hub that does not say it: no item, no folding, and nothing written, whatever the member's row keeps", { timeout: 600_000 }, async (t) => {
  const app = await appOn(t, { PILL_HUB_FEATURES: `-${FLAG}` }, { rich: true });
  try {
    const { D, project } = await tour(app, 1);
    assert.equal(await app.run(`(__pill.the().status.features ?? []).includes(${J(`feat:${FLAG}`)})`), false, "a hub told to leave it out");
    // Chosen on a Redpill hub before this one was put back on Stable.
    cmd(app.hub, "member.set_ui_prefs", { answers_only: true });
    await app.run(`(() => { const p = __pill.the(); const send = p.send; window.__sent = []; p.send = (name, ...rest) => { window.__sent.push(name); return send.call(p, name, ...rest); }; return true; })()`);
    await go(app, D, project);
    await app.until(`document.querySelectorAll('.th .crw .crw-r').length === 3`, 20_000);
    await sleep(600);
    const work = await app.run(WORK);
    assert.deepEqual(work.folded, [], J(work));
    assert.ok(work.runs >= 1 && work.changes === 1, J(work));
    await openMore(app);
    assert.equal(await app.run(`!!${ANSWERS}`), false, "no Answers only in More");
    await closeMore(app);
    assert.equal(await app.run(`window.__sent.includes('member.set_ui_prefs')`), false);
  } finally {
    await app.close();
  }
});

for (const [name, width, height] of [["a phone", 390, 844], ["a tablet", 834, 1194]]) {
  test(`under a finger on ${name}: a choice ticked in More closes it, and the tap reaches nothing beneath`, { timeout: 300_000 }, async (t) => {
    const app = await appOn(t, { PILL_HUB_FEATURES: FLAG }, { quiet: true, width, height, hover: false });
    try {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] });
      // On, so that More offers Don't auto settle too; a year, so nothing is settled under the test.
      cmd(app.hub, "workspace.set_auto_settle", { after_ms: 365 * 86_400_000 });
      const { id } = await ownThread(app, "Payout checks, read by touch");
      await say(app, id, LONG("The replay"));
      await app.until(drawn("Line 40 of The replay"), 15_000);
      const DONT = `[...document.querySelectorAll('.upop .mi')].find((i) => i.textContent.trim() === 'Don\u2019t auto settle')`;
      await app.run(`(() => { window.__clicks = []; document.addEventListener('click', (e) => window.__clicks.push(e.target.closest('.upop .mi, .thh [aria-label="More"]')?.textContent.trim() ?? e.target.outerHTML.slice(0, 120)), true); return true; })()`);
      /** A finger's tap on the middle of `what`, once it stands still with nothing over it. */
      const tap = async (what) => {
        const at = await app.until(`(() => { const e = ${what}; if (!e || (e.closest('.upop') ?? e).getAnimations().some((a) => a.playState === 'running')) return null; const r = e.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; return e.contains(document.elementFromPoint(x, y)) ? { x, y } : null; })()`, 10_000);
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...at, id: 1 }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      };
      const kept = {
        "Answers only": () => rows(app.hub, "member").some((m) => m.ui_prefs?.answers_only === true),
        "Don\u2019t auto settle": () => row(app, id)?.no_auto_settle === true,
      };
      for (const [label, item] of [["Answers only", ANSWERS], ["Don\u2019t auto settle", DONT]]) {
        for (const on of [true, false]) {
          step(`${name}: ${label}, ${on ? "ticked" : "unticked"} by a tap`);
          await tap(MORE);
          await app.until(`${item}?.getAttribute('aria-checked') === '${!on}'`, 10_000);
          const hash = await app.run(`(window.__clicks.length = 0, location.hash)`);
          await tap(item);
          await shutByChoice(app);
          await eventually(() => kept[label]() === on, `${label} ${on ? "kept" : "let go"} by the hub`);
          // Long enough for a late click to land on what the menu lay over.
          await sleep(500);
          assert.deepEqual(await app.run(`window.__clicks`), [label], "one click, the item's own");
          assert.equal(await app.run(`location.hash`), hash, "nothing beneath it was opened");
          await shutByChoice(app);
          assert.equal(await app.run(`!!document.activeElement?.matches('input, textarea, [contenteditable]')`), false, "no field takes the focus, so no keyboard comes up");
        }
      }
    } finally {
      await app.close();
    }
  });
}

test("on a phone: the docked question never stops a swipe, and the head is as tall at work as at rest", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, {}, { quiet: true, width: 390, height: 844, hover: false });
  try {
    step("a swipe that begins on the docked question scrolls the messages; a tap on it goes to the question");
    const { id: long } = await ownThread(app, "Payout checks, read on a phone");
    const asked = "How did the March replay go?";
    await app.run(`__pill.the().send("thread.send", { thread: ${J(long)}, text: ${J(asked)} }).answer`);
    await app.until(`document.querySelectorAll('.th article.ag:not([data-ahead])').length >= 1 && (() => { const r = __pill.the().row('thread', ${J(long)}); return !!r && !r.turn && r.state !== 'running' && r.state !== 'queued'; })()`, 60_000);
    await say(app, long, LONG("The replay"));
    await app.until(drawn("Line 40 of The replay"), 15_000);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }] });
    await app.until(`document.querySelector('.th .rdk-q')?.textContent === ${J(asked)}`, 10_000);
    await sleep(1_500);
    const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
    const pill = await app.run(`(() => { const r = document.querySelector('.th .rdk-q').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
    const from = await app.run(`document.querySelector('.th .msgs').scrollTop`);
    await touch("touchStart", pill.x, pill.y);
    // Drawn down and held still before it lifts, so it is a drag and never a fling to the thread's top.
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", pill.x, pill.y + i * 25);
      await sleep(30);
    }
    for (let i = 0; i < 5; i++) {
      await sleep(60);
      await touch("touchMove", pill.x, pill.y + 250);
    }
    await touch("touchEnd");
    await app.until(`document.querySelector('.th .msgs').scrollTop < ${from - 150}`, 5_000);
    await sleep(1_500);
    assert.equal(await app.run(`document.querySelector('.th .rdk-q')?.textContent ?? null`), asked, "still docked, and no tap was taken for the swipe");
    // Words selected with a mouse, from below up to where the question stands: the click that ends it is no tap.
    const stood = await app.run(`document.querySelector('.th .msgs').scrollTop`);
    const mouse = (type, y) => app.send("Input.dispatchMouseEvent", { type, x: pill.x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
    await app.run(`(window.__clicks = 0, document.querySelector('.th .msgs').addEventListener('click', () => window.__clicks++, true), true)`);
    await mouse("mousePressed", pill.y + 200);
    for (let i = 1; i <= 5; i++) await mouse("mouseMoved", pill.y + 200 - i * 40);
    await mouse("mouseReleased", pill.y);
    await sleep(800);
    assert.equal(await app.run(`window.__clicks`), 1, "the drag ends in a click on the messages");
    assert.deepEqual(await app.run(`[document.querySelector('.th .rdk-q')?.textContent ?? null, document.querySelector('.th .msgs').scrollTop]`), [asked, stood], "a selection goes nowhere");
    await app.run(`(getSelection().removeAllRanges(), true)`);
    step("the way back to the latest floats over the foot: the messages show, scroll and are pressed beside it");
    const foot = await app.run(`(() => {
      const b = document.querySelector('.th .desk-band.over'), d = b?.querySelector('.desk-dn'), m = document.querySelector('.th .msgs');
      if (!d) return null;
      const r = b.getBoundingClientRect(), k = d.getBoundingClientRect();
      const at = (x, y) => { const e = document.elementFromPoint(x, y); return e === d || d.contains(e) ? 'button' : m.contains(e) ? 'messages' : e?.className ?? null; };
      return { says: b.hasAttribute('data-says'), ground: getComputedStyle(b).backgroundColor, tall: Math.round(r.height), tap: [Math.round(k.width), Math.round(k.height)], pad: getComputedStyle(m).scrollPaddingBottom, beside: [at(r.left + 8, r.top + 22), at(k.left - 12, r.top + 22)], corners: [at(k.left + 2, k.top + 2), at(k.right - 2, k.bottom - 2)], y: Math.round(r.top + 22), x: Math.round(r.left + 60), top: m.scrollTop };
    })()`);
    assert.ok(foot, "Jump to latest is offered");
    assert.deepEqual([foot.says, foot.ground, foot.tall, foot.tap, foot.pad], [false, "rgba(0, 0, 0, 0)", 44, [44, 44], "44px"], J(foot));
    assert.deepEqual([foot.beside, foot.corners], [["messages", "messages"], ["button", "button"]], J(foot));
    await touch("touchStart", foot.x, foot.y);
    for (let i = 1; i <= 8; i++) {
      await touch("touchMove", foot.x, foot.y - i * 20);
      await sleep(30);
    }
    for (let i = 0; i < 5; i++) {
      await sleep(60);
      await touch("touchMove", foot.x, foot.y - 160);
    }
    await touch("touchEnd");
    await app.until(`document.querySelector('.th .msgs').scrollTop > ${foot.top + 90}`, 5_000);
    await sleep(1_500);
    assert.equal(await app.run(`document.querySelector('.th .rdk-q')?.textContent ?? null`), asked, "still docked");
    await touch("touchStart", pill.x, pill.y);
    await touch("touchEnd");
    await app.until(`(() => { const q = [...document.querySelectorAll('.th article.me')].find((m) => m.textContent.includes(${J(asked)})); const m = document.querySelector('.th .msgs').getBoundingClientRect(); return !!q && q.getBoundingClientRect().top >= m.top - 1 && !document.querySelector('.th .rdk-q'); })()`, 10_000);
    await app.send("Emulation.setEmulatedMedia", { features: [] });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });

    step("the head keeps one height as work starts");
    const { id } = await ownThread(app, "Payout checks on a phone");
    const tall = () => app.run(`Math.round(document.querySelector('.th .thh').getBoundingClientRect().height * 10) / 10`);
    const rest = await tall();
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(TOUR.at(-1))} }).answer`);
    assert.equal(sent.ok, true, J(sent));
    await app.until(`document.querySelector('.th .th-word')?.textContent.trim() === 'Running' && !!document.querySelector('.th .th-el')`, 30_000);
    assert.equal(await tall(), rest, "the head never moves as work starts");
  } finally {
    await app.close();
  }
});
