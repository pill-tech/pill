// Prompt-to-Top (thread/promptAnchor.ts) in Safari's engine (Playwright WebKit) on the app as a person meets it
// (demo/run.mjs: a real hub, a stand-in node, the built app, one thread of a long history), at Desktop 1440x900 (mouse),
// iPad 834x1194 and Phone 390x844 (coarse pointer, touch), in Ink and Paper. Every frame is sampled as it is about to be
// drawn (a resize watch made after the thread's, fed a resize each frame), and in each cell:
//   - a message sent from the end lands at the top, and stays there as the composer clears (the screen growing back,
//     its room never laid out a frame stale) and as its reply unfolds: never parked early, never a jump;
//   - once the reply fills the screen it parks, the scroll still, Jump to latest offered;
//   - Jump to latest mid-stream: at the end and following it in every frame for 1.5s and at least 30 frames; after the
//     turn ends too (still parked and offered as it ends, before it is pressed);
//   - the room's box laid out at the room the thread wrote, in every frame sampled;
//   - a steer sent while the reply streams, and one sent while the prompt is still held: the end, the steer in sight,
//     never held at the top;
//   - two messages sent in a row, the second before the page knows the first one's turn runs: the same;
//   - a short reply that finishes under its prompt: nothing moves, Jump to latest never offered;
//   - a tall fold opened under it, past its room: the row pressed stays where it is, Jump to latest offered;
//   - no uncaught error in the page, "ResizeObserver loop completed with undelivered notifications" above all.
// Fail-loud: any failed check or page error exits 1 (2: the harness could not start). A JSON report goes to --out and,
// with --shots, a picture of each scene.
//
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> node test/webkit-qa/prompt-to-top.mjs --out <file.json> [--shots <dir>] [--only phone-ink,desktop-paper]
//
// Needs `npm run build` (dist/) and the hub and stand-in node in pill/target/release.

import { spawn, execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "../..");
const HUB = resolve(APP, "../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const OUT = resolve(arg("out", join(tmpdir(), "webkit-prompt-to-top.json")));
const SHOTS = arg("shots", "") ? resolve(arg("shots", "")) : "";
const ONLY = (arg("only", "") ?? "").split(",").filter(Boolean);
const STREAM_ASK = "show me a long stream";
const TIMES_ASK = "show me the times";

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPAD = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const SIZES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, dsf: 2 },
  { name: "tablet", width: 834, height: 1194, coarse: true, dsf: 2, ua: IPAD },
  { name: "phone", width: 390, height: 844, coarse: true, dsf: 3, ua: IPHONE },
];
const CELLS = SIZES.flatMap((s) => ["ink", "paper"].map((mode) => ({ ...s, mode, id: `${s.name}-${mode}` }))).filter((c) => !ONLY.length || ONLY.includes(c.id));

const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { maxBuffer: 64 << 20 }).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { maxBuffer: 64 << 20 }).toString());

function freePort() {
  return new Promise((res, rej) => {
    const s = createServer();
    s.on("error", rej);
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });
}

async function startDemo() {
  const port = await freePort();
  const dir = mkdtempSync(join(tmpdir(), "pill-webkit-ptt-"));
  const demo = spawn(process.execPath, [join(APP, "demo/run.mjs"), "--port", String(port), "--dir", dir, "--threads", "0"], { stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  await new Promise((res, rej) => {
    const t = setTimeout(() => rej(new Error(`the demo did not start in 180s: ${log.slice(-3000)}`)), 180_000);
    demo.stdout.on("data", (d) => {
      log += d;
      if (String(d).includes("app: http")) clearTimeout(t), res();
    });
    demo.on("exit", (c) => (clearTimeout(t), rej(new Error(`the demo stopped (${c}): ${log.slice(-3000)}`))));
  });
  return { port, dir, hub: join(dir, "hub"), demo };
}

async function rest(hub, id, { stop = true } = {}) {
  for (let i = 0; i < 300; i++) {
    const t = rows(hub, "thread").find((x) => x.id === id);
    if (t && t.state !== "running" && t.state !== "queued" && !t.turn) return;
    if (stop && i % 25 === 0) cmd(hub, "thread.interrupt", { thread: id });
    await sleep(200);
  }
  throw new Error("the thread did not come to rest");
}

const MSGS = `document.querySelector('.th .msgs')`;
const JUMP = `.th .desk-dn`;
/** Where the thread stands, and the newest message holding `mark` on its screen. */
const STATE = (mark) => `(() => {
  const s = ${MSGS}, b = s.getBoundingClientRect(), R = s.querySelector(':scope > .th-reach');
  const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(${J(mark)})).pop();
  return { top: Math.round(s.scrollTop), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), h: s.scrollHeight, c: s.clientHeight, anchor: s.dataset.anchor ?? null, reach: R ? R.getAttribute('data-reach') : null, room: R ? R.offsetHeight : null, meTop: me ? Math.round(me.getBoundingClientRect().top - b.top) : null, inset: Math.round(parseFloat(getComputedStyle(s).paddingTop)), jump: !!document.querySelector(${J(JUMP)}) };
})()`;
/** Every frame from here on, as it is about to be drawn, with the newest message holding `mark`. */
const FRAMES_ON = (mark) => `(() => {
  const s = ${MSGS};
  if (!window.__pbox) {
    const box = (window.__pbox = document.createElement('div'));
    box.style.cssText = 'position:fixed;left:0;top:0;height:1px;width:1px;opacity:0;pointer-events:none';
    document.body.append(box);
    new ResizeObserver(() => {
      if (!window.__pon) return;
      const b = s.getBoundingClientRect(), R = s.querySelector(':scope > .th-reach');
      const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(window.__pmark)).pop();
      window.__pf.push({ t: Math.round(performance.now()), top: Math.round(s.scrollTop), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), h: s.scrollHeight, c: s.clientHeight, anchor: s.dataset.anchor ?? null, reach: R ? R.getAttribute('data-reach') : null, room: R ? R.offsetHeight : null, meTop: me ? Math.round(me.getBoundingClientRect().top - b.top) : null, jump: !!document.querySelector(${J(JUMP)}) });
    }).observe(box);
  }
  window.__pmark = ${J(mark)};
  window.__pf = [];
  window.__pon = true;
  let n = 0;
  const tick = () => { window.__pbox.style.width = ((++n % 2) + 1) + 'px'; if (window.__pon) requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  return true;
})()`;
const FRAMES_OFF = `(window.__pon = false, window.__pf.slice())`;

async function runCell(webkit, demo, cell, id) {
  const rec = { id: cell.id, viewport: `${cell.width}x${cell.height}@${cell.dsf}`, coarse: cell.coarse, checks: [], observed: {}, page_errors: [] };
  const check = (name, ok, detail) => {
    rec.checks.push({ name, ok: !!ok, ...(ok ? {} : { detail: J(detail).slice(0, 2500) }) });
    console.log(`  ${ok ? "✓" : "✖"} ${cell.id}: ${name}${ok ? "" : ` ${J(detail).slice(0, 700)}`}`);
  };
  const browser = await webkit.launch();
  rec.browser = `WebKit ${browser.version()}`;
  try {
    const ctx = await browser.newContext({
      viewport: { width: cell.width, height: cell.height },
      deviceScaleFactor: cell.dsf,
      hasTouch: cell.coarse,
      isMobile: cell.coarse,
      ...(cell.ua ? { userAgent: cell.ua } : {}),
      colorScheme: cell.mode === "paper" ? "light" : "dark",
    });
    await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
    const page = await ctx.newPage();
    page.on("pageerror", (e) => rec.page_errors.push(String(e?.message ?? e).slice(0, 400)));
    const run = (expr) => page.evaluate(expr);
    const until = async (expr, ms = 30_000) => {
      const end = Date.now() + ms;
      for (;;) {
        const v = await page.evaluate(expr).catch(() => null);
        if (v) return v;
        if (Date.now() > end) return null;
        await sleep(50);
      }
    };
    const press = async (sel) => (cell.coarse ? page.locator(sel).first().tap() : page.locator(sel).first().click());
    // A press on something in the thread, where it stands, as a finger or a mouse makes it. Never a locator's own: one that
    // finds it moving or covered tries again after scrolling it to the foot of the thread, then to its middle, and a check
    // that nothing moved would then read the tool's scroll (the 309px of a phone's tall fold on a slow machine, #45261).
    const pressAt = async (sel) => {
      const AT = `(() => { const n = document.querySelector(${J(sel)}); if (!n) return null; const r = n.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; return n.contains(document.elementFromPoint(x, y)) ? { x, y } : null; })()`;
      let was = null;
      for (const end = Date.now() + 15_000; Date.now() < end; await sleep(50)) {
        const at = await run(AT);
        if (at && was && Math.abs(at.x - was.x) < 1 && Math.abs(at.y - was.y) < 1) return cell.coarse ? page.touchscreen.tap(at.x, at.y) : page.mouse.click(at.x, at.y);
        was = at;
      }
      throw new Error(`not in sight and still to be pressed: ${sel}`);
    };
    const shot = async (name) => SHOTS && page.screenshot({ path: join(SHOTS, `webkit-${cell.id}-${name}.png`) });
    const open = async () => {
      // Never a steer the stand-in did not take, kept for a reload (pending.ts): the scene starts clean.
      await run(`(sessionStorage.removeItem('pill.pending-steers.v1'), true)`).catch(() => {});
      await page.goto(`http://127.0.0.1:${demo.port}/${cell.mode === "paper" ? "?mode=paper" : "?mode=ink"}`);
      if (!(await until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .u-dock, .app')`, 60_000))) throw new Error("the app did not start");
      await run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
      const at = await until(`(() => { const s = ${MSGS}; return !!s && s.querySelectorAll(':scope > [data-k]').length > 0 && s.scrollHeight - s.clientHeight - s.scrollTop <= 2 && !s.querySelector(':scope > article.me[data-pending]') && { gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop) }; })()`, 30_000);
      await sleep(800);
      return at;
    };
    const type = async (text) => {
      await page.locator(".th #msg").first().focus();
      await run(`(() => { const m = document.querySelector('.th #msg'); m.__api?.focus?.(); return true; })()`);
      await page.keyboard.insertText(text);
      if (!(await until(`document.querySelector('.th #msg').textContent.includes(${J(text)})`, 5_000))) throw new Error(`not typed: ${text}`);
    };
    const send = () => press(".th .sendc .snd");
    // As the page has it (not the hub, which knows first): until then Send makes a message of its own, never a steer.
    const RUNS = `__pill.the().row('thread', ${J(id)})?.state === 'running'`;
    const running = () => until(RUNS, 30_000);
    // From the frame it landed at the top on: held, the message where it landed (within 2px); parked, the scroll still.
    const stillness = (frames, inset) => {
      const from = frames.findIndex((f) => f.anchor === "anchored" && f.meTop !== null && f.meTop <= inset + 16);
      if (from < 0) return { from, moved: [{ none: true }], tail: 0 };
      const tail = frames.slice(from);
      const first = tail[0];
      const firstParked = tail.find((f) => f.anchor === "parked");
      const moved = tail.filter((f) => (f.anchor === "anchored" ? f.meTop === null || Math.abs(f.meTop - first.meTop) > 2 : f.anchor === "parked" ? Math.abs(f.top - firstParked.top) > 2 : true));
      return { from, moved, tail: tail.length };
    };

    // Every frame sampled, across the scenes: the room's box laid out at the room the thread wrote, in each one.
    const sampled = [];
    const opened = await open();
    check("a thread opened again opens at its end", !!opened, opened);

    // 1. Sent from the end, held at the top through the composer clearing and the reply unfolding, then parked.
    const mark = `${STREAM_ASK} 600 (webkit ${cell.id}): walk me through every part, in order`;
    await type(mark);
    await run(FRAMES_ON(mark));
    await send();
    const landed = await until(`(() => { const s = ${STATE(mark)}; return s.anchor === 'anchored' && s.meTop !== null && s.meTop >= 0 && s.meTop <= s.inset + 16 && s.gap <= 2 && s; })()`, 15_000);
    check("sent: the message at the top of the screen, the room to its foot", !!landed, landed ?? (await run(STATE(mark))));
    await sleep(500);
    await shot("sent");
    const parked = await until(`(() => { const s = ${STATE(mark)}; return s.anchor === 'parked' && s.jump && s; })()`, 120_000);
    await sleep(1_500);
    const later = await run(STATE(mark));
    const frames = await run(FRAMES_OFF);
    sampled.push(...frames);
    const st = stillness(frames, landed?.inset ?? 10);
    const early = frames.filter((f, i) => f.anchor === "parked" && i > 0 && frames[i - 1].anchor === "anchored" && (f.h <= f.top + f.c + 2 || f.meTop > (landed?.inset ?? 10) + 40));
    rec.observed.sent = { landed, parked, later, frames: frames.length, moved: st.moved.length, firstMoves: st.moved.slice(0, 3) };
    check("held through the composer clearing and the reply unfolding: no frame moved", st.tail > 10 && st.moved.length === 0, { moved: st.moved.slice(0, 4), tail: st.tail, around: st.moved.length ? frames.slice(Math.max(0, frames.indexOf(st.moved[0]) - 3), frames.indexOf(st.moved[0]) + 2) : [] });
    check("never parked before the reply fills the screen", early.length === 0, early.slice(0, 3));
    check("parked once it fills the screen, Jump to latest offered, the scroll still", !!parked && Math.abs(later.top - parked.top) <= 2 && later.anchor === "parked" && later.jump, { parked, later });
    await shot("parked");

    // 2. Jump to latest mid-stream: at the end, and following it on. Judged in every frame drawn (a read between two
    // frames can catch a piece laid out before the follow put the end back): never Jump to latest offered again, never a
    // gap held for more than a frame or two, and the reply followed as it grows.
    await press(JUMP);
    const back = await until(`(() => { const s = ${STATE(mark)}; return s.gap <= 2 && !s.jump && !s.anchor && s; })()`, 10_000);
    await run(FRAMES_ON(mark));
    // A second and a half, and on until 30 frames are drawn (at most 15s): judged on as many frames on a slow machine as
    // on a fast one, never fewer for a host that draws a few a second.
    const sampleUntil = Date.now() + 15_000;
    await sleep(1_500);
    while (Date.now() < sampleUntil && (await run(`window.__pf.length`)) < 30) await sleep(100);
    const jumpFrames = await run(FRAMES_OFF);
    sampled.push(...jumpFrames);
    const follow1 = await run(STATE(mark));
    let run3 = 0, worst = 0;
    for (const f of jumpFrames) (run3 = f.gap > 2 ? run3 + 1 : 0), (worst = Math.max(worst, run3));
    const dropped = jumpFrames.filter((f) => f.jump || f.anchor);
    rec.observed.jumpMid = { back, follow1, frames: jumpFrames.length, lagFrames: jumpFrames.filter((f) => f.gap > 2).length, longestLag: worst, maxGap: Math.max(0, ...jumpFrames.map((f) => f.gap)) };
    check("Jump to latest mid-stream: at the end", !!back, back ?? (await run(STATE(mark))));
    check("Jump to latest mid-stream: followed in every frame a second and a half on (no Jump again, no lag past 2 frames), the reply grown", !!back && jumpFrames.length > 20 && dropped.length === 0 && worst <= 2 && follow1.h > back.h, rec.observed.jumpMid);

    // 3. A steer sent while the reply streams: the end, the steer in sight, never held.
    const steer = `Also flag anything risky (webkit ${cell.id})`;
    await type(steer);
    await run(FRAMES_ON(steer));
    await send();
    const steered = await until(`(() => { const s = ${STATE(steer)}; return s.meTop !== null && s.gap <= 2 && !s.jump && s; })()`, 15_000);
    await sleep(1_000);
    const steerFrames = await run(FRAMES_OFF);
    sampled.push(...steerFrames);
    const steerLater = await run(STATE(steer));
    check("steer while streaming: the end, the steer in sight, never held", !!steered && steerFrames.every((f) => !f.anchor) && steerLater.meTop !== null && steerLater.meTop >= 0 && steerLater.meTop < cell.height, { steered, steerLater, held: steerFrames.filter((f) => f.anchor).length });
    await rest(demo.hub, id);

    // 4. Jump to latest after the turn ended: a new reply parked, then stopped, then Jump.
    await open();
    const mark2 = `${STREAM_ASK} 600 (webkit ${cell.id}, after the end): every part`;
    await type(mark2);
    await send();
    const parked2 = await until(`(() => { const s = ${STATE(mark2)}; return s.anchor === 'parked' && s.jump && s; })()`, 120_000);
    await rest(demo.hub, id);
    await sleep(800);
    const ended = await run(STATE(mark2));
    // The turn's end moves nothing: the reply still parked where it was, Jump to latest still offered, before it is pressed.
    const endedHeld = !!parked2 && ended.jump && Math.abs(ended.top - parked2.top) <= 2;
    if (ended.jump) await press(JUMP);
    const back2 = await until(`(() => { const s = ${STATE(mark2)}; return s.gap <= 2 && !s.jump && !s.anchor && s; })()`, 10_000);
    await sleep(1_000);
    const back2Later = await run(STATE(mark2));
    rec.observed.jumpAfter = { parked2, ended, endedHeld, back2, back2Later };
    check("Jump to latest after the turn ended: still parked and offered as it ends, then at the end, and still there a second on", endedHeld && !!back2 && back2Later.gap <= 2 && !back2Later.jump, { parked2, ended, back2, back2Later });

    // 5. A short reply that finishes under its prompt: nothing moves, never parked.
    await sleep(500);
    await type(TIMES_ASK);
    await run(FRAMES_ON(TIMES_ASK));
    await send();
    const shortLanded = await until(`(() => { const s = ${STATE(TIMES_ASK)}; return s.anchor && s.meTop !== null && s.meTop <= s.inset + 16 && s.gap <= 2 && s; })()`, 15_000);
    await rest(demo.hub, id, { stop: false });
    await sleep(1_000);
    const shortDone = await run(STATE(TIMES_ASK));
    const shortFrames = await run(FRAMES_OFF);
    sampled.push(...shortFrames);
    const from = shortLanded ? shortFrames.findIndex((f) => f.meTop !== null && Math.abs(f.meTop - shortLanded.meTop) <= 2) : -1;
    const shortMoved = from < 0 ? [{ none: true }] : shortFrames.slice(from).filter((f) => f.meTop === null || Math.abs(f.meTop - shortLanded.meTop) > 2);
    rec.observed.short = { shortLanded, shortDone, moved: shortMoved.length };
    check("short reply: the prompt at the top, never moved through its end", !!shortLanded && shortMoved.length === 0, { shortLanded, moved: shortMoved.slice(0, 4) });
    check("short reply: never parked, Jump to latest never offered", !shortDone.jump && shortFrames.slice(Math.max(0, from)).every((f) => f.anchor !== "parked" && !f.jump), { shortDone });
    await shot("short-done");

    // 6. A tall fold opened under it, past its room: the row pressed stays put, Jump to latest offered.
    const RUN = `(() => { const s = ${MSGS}, b = s.getBoundingClientRect(); const a = [...s.querySelectorAll(':scope > article.ag')].pop(); return a && [...a.querySelectorAll('[data-work] button.fold[aria-expanded="false"]')].find((x) => { const r = x.getBoundingClientRect(); return r.height > 0 && r.top > b.top && r.bottom < b.bottom; }) || null; })()`;
    const runKey = await until(`(() => { const f = ${RUN}; return f ? f.closest('[data-work]').dataset.work : null; })()`, 5_000);
    if (!runKey) check("tall fold: a closed run of work in the finished reply, on screen", false, await run(STATE(TIMES_ASK)));
    else {
      const rowY = `(() => { const r = ${MSGS}.querySelector('[data-work="' + CSS.escape(${J(runKey)}) + '"]'); return r ? Math.round(r.getBoundingClientRect().top - ${MSGS}.getBoundingClientRect().top) : null; })()`;
      const before = { y: await run(rowY), ...(await run(STATE(TIMES_ASK))) };
      await run(`(() => { const st = document.createElement('style'); st.id = 'pt-tall-run'; st.textContent = '.th .msgs [data-work="' + CSS.escape(${J(runKey)}) + '"] ul.wl{min-height:2400px}'; document.head.append(st); return true; })()`);
      await pressAt(`.th .msgs [data-work="${runKey}"] button.fold`);
      await sleep(1_000);
      const after = { y: await run(rowY), ...(await run(STATE(TIMES_ASK))) };
      rec.observed.tallFold = { before, after };
      check("tall fold past the room: the row pressed stays where it was, Jump to latest offered", before.y !== null && after.y !== null && Math.abs(after.y - before.y) <= 2 && after.jump && after.h > before.h + 1000, { before, after });
      await run(`(document.getElementById('pt-tall-run')?.remove(), true)`);
    }

    // 7. A steer sent while the prompt is still held, the room drawn: let go of, the end, the steer in sight.
    await open();
    const mark3 = `${STREAM_ASK} 600 (webkit ${cell.id}, early steer): every part`;
    await type(mark3);
    await send();
    const held3 = await until(`(() => { const s = ${STATE(mark3)}; return s.anchor === 'anchored' && s.reach && s; })()`, 15_000);
    const ran3 = await running();
    const steer3 = `Keep it short (webkit ${cell.id})`;
    await type(steer3);
    const atSend = await run(STATE(mark3));
    await send();
    const early3 = await until(`(() => { const s = ${STATE(steer3)}; return s.meTop !== null && !s.anchor && s.gap <= 2 && !s.jump && s; })()`, 15_000);
    rec.observed.earlySteer = { ran3, held3, atSend, early3 };
    check("early steer: sent while held with the room drawn, then let go of, the end, the steer in sight", !!held3 && !!ran3 && atSend.anchor === "anchored" && !!early3, { ran3, held3, atSend, early3: early3 ?? (await run(STATE(steer3))) });
    await shot("steer-early");
    await rest(demo.hub, id);

    // 8. Two sent in a row, the second as soon as it is typed (`ran`: whether the page knew the first one's turn ran by
    // then): never held at the top, the end followed. Given to that turn it is drawn in the thread, the first one's reply
    // coming in above it; behind the first one, still waiting for its turn, it is the queue's (pending.ts `behindQueued`)
    // and listed over the composer (`listed`), never both.
    await open();
    const mark4 = `${STREAM_ASK} 600 (webkit ${cell.id}, two in a row): every part`;
    await type(mark4);
    await send();
    const mark5 = `And keep it short (webkit ${cell.id}, right after)`;
    await type(mark5);
    const ranAtSend = await run(RUNS);
    await send();
    const LISTED = `((__pill.the().row('thread', ${J(id)})?.queued ?? []).some((q) => String(q.text).includes(${J(mark5)})) && Number(document.querySelector('.th .qs .qn')?.textContent) >= 1)`;
    const second = await until(`(() => { const s = ${STATE(mark5)}, listed = ${LISTED}; return (s.meTop !== null) !== listed && !s.anchor && s.gap <= 2 && !s.jump && { ...s, listed }; })()`, 15_000);
    // Followed, in every frame drawn as the first reply streams on (a read between two frames can catch a piece laid out
    // before the follow put the end back): never held, never Jump to latest, never short of the end past two frames.
    await run(FRAMES_ON(mark5));
    // At most 15s, as in scene 2: a slow machine draws as few as three frames a second.
    const rowUntil = Date.now() + 15_000;
    await sleep(2_500);
    while (Date.now() < rowUntil && (await run(`window.__pf.length`)) < 30) await sleep(100);
    const inRow = await run(FRAMES_OFF);
    sampled.push(...inRow);
    let lagging = 0, longest = 0;
    for (const f of inRow) (lagging = f.gap > 2 ? lagging + 1 : 0), (longest = Math.max(longest, lagging));
    const settled = await until(`(() => { const s = ${STATE(mark5)}; return s.gap <= 2 && !s.jump && !s.anchor && s; })()`, 1_000);
    const secondLater = settled ?? (await run(STATE(mark5)));
    const lost = inRow.filter((f) => f.anchor || f.jump).length;
    const grew = second && inRow.length ? inRow.at(-1).h - second.h : 0;
    rec.observed.twoInARow = { ran: ranAtSend, frames: inRow.length, longestLag: longest, lost, grew, second, secondLater };
    check("two sent in a row: the end, the second in the thread or listed as queued, never held at the top", !!second && inRow.length > 20 && lost === 0 && longest <= 2 && grew > 0 && !!settled, rec.observed.twoInARow);
    await rest(demo.hub, id);

    // The room's box at the room the thread wrote, in every frame drawn: never a frame on a stale height (WebKit 26 kept
    // the old room box's height a frame or more, the scroll clamped short of the room and the prompt jumped).
    const roomed = sampled.filter((f) => f.reach !== null);
    const stale = sampled.filter((f) => (f.reach === null ? f.room !== null && f.room !== 0 : f.room !== Number(f.reach)));
    rec.observed.room = { frames: sampled.length, roomed: roomed.length, stale: stale.length };
    check("the room's box at the room written, in every frame drawn", sampled.length > 50 && roomed.length > 10 && stale.length === 0, { ...rec.observed.room, first: stale.slice(0, 4) });

    const ro = rec.page_errors.filter((e) => /ResizeObserver loop/i.test(e));
    check("no ResizeObserver loop error in the page", ro.length === 0, ro.slice(0, 3));
    check("no uncaught error in the page", rec.page_errors.length === 0, rec.page_errors.slice(0, 3));
    await ctx.close();
  } catch (e) {
    check("cell runs", false, String(e?.stack ?? e));
  } finally {
    await browser.close();
  }
  return rec;
}

async function main() {
  const report = { tool: "pill/client/app/test/webkit-qa/prompt-to-top.mjs", commit: process.env.QA_COMMIT ?? null, started: new Date().toISOString(), cells: [], ok: false };
  let demo = null;
  let code = 1;
  try {
    const dir = process.env.PLAYWRIGHT_DIR;
    const { webkit } = dir ? createRequire(join(resolve(dir), "package.json"))("playwright") : await import("playwright");
    if (SHOTS) mkdirSync(SHOTS, { recursive: true });
    demo = await startDemo();
    console.log(`demo on :${demo.port}; cells: ${CELLS.map((c) => c.id).join(", ")}`);
    for (const cell of CELLS) {
      // A thread of its own a cell: a long history to send from the end of, told before the cell starts.
      const title = `Prompt to top (webkit ${cell.id})`;
      const made = cmd(demo.hub, "thread.create", { title, harness: "claude-code" });
      const id = rows(demo.hub, "thread").find((t) => t.title === title)?.id ?? J(made).match(/"(thr_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
      if (!id) throw new Error(`no thread made: ${J(made).slice(0, 400)}`);
      cmd(demo.hub, "thread.send", { thread: id, text: `${STREAM_ASK} 60` });
      for (let i = 0; ; i++) {
        const t = rows(demo.hub, "thread").find((x) => x.id === id);
        if (t && Number(t.last_seq ?? 0) > 3 && !t.turn && t.state !== "running") break;
        if (i > 900) throw new Error("the history was not told in time");
        await sleep(200);
      }
      console.log(`== ${cell.id} (thread ${id})`);
      report.cells.push(await runCell(webkit, demo, cell, id));
    }
    report.ok = report.cells.length === CELLS.length && report.cells.every((c) => c.checks.length > 0 && c.checks.every((k) => k.ok));
    code = report.ok ? 0 : 1;
  } catch (e) {
    report.harness_error = String(e?.stack ?? e).slice(0, 4000);
    console.error(`harness error: ${report.harness_error}`);
    code = 2;
  } finally {
    report.finished = new Date().toISOString();
    writeFileSync(OUT, `${J(report, null, 1)}\n`);
    if (demo) {
      demo.demo.kill("SIGTERM");
      await sleep(500);
      rmSync(demo.dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }
  }
  const all = report.cells.flatMap((c) => c.checks);
  console.log(`WEBKIT_PROMPT_TOP_RESULT ${report.ok ? "PASS" : "FAIL"} cells=${report.cells.length}/${CELLS.length} checks=${all.filter((k) => k.ok).length}/${all.length} ${J(report.cells.map((c) => ({ id: c.id, browser: c.browser, errors: c.page_errors.length, failed: c.checks.filter((k) => !k.ok).map((k) => k.name) })))} exit=${code}`);
  process.exit(code);
}

main();
