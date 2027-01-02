// How soon the composer moves once the native keyboard says it is coming, and what the page spends before that, for the
// record (wiki design/silky-motion/switch-and-send, C5: within 50 ms of the keys). A phone (390x844, a finger) with its
// CPU slowed, New thread and a long thread; the keys said as the iOS app says them (`__pillKeyboardInset`, 336 px over
// 250 ms, the web view not resized). Not a test.
//
//   CHROME=… node test/keyboard-rise-probe.mjs [--rate 4] [--runs 5] [--dist <a built app>]
//
// Prints a `RISE {…}` line a screen: `task` the script the keys' word runs (shell/viewport.ts), `moved` when a frame first
// shows the composer on its way, both from that word (medians, ms); a `DRAWN {…}` line: as many runs again, traced, each
// with the page's own `moved` beside what the screen was given in the slide's first 250 ms, the page busy or not (its first
// frame, how many, the longest wait between two): a page too busy to look says a late `moved` of a slide already on its
// way; and a `COST {…}` line: each write to the root alone, with the style and layout it costs.

import { openApp } from "./browser.mjs";
import { chromePage, longThread, openAt, sleep } from "./send-glide-fixture.mjs";

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? Number(process.argv[i + 1]) : fallback;
};
const RATE = arg("rate", 4);
const RUNS = arg("runs", 5);
const DIST = process.argv.includes("--dist") ? process.argv[process.argv.indexOf("--dist") + 1] : "";
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const r1 = (n) => Math.round(n * 10) / 10;
const CMP = `document.querySelector('.app.r27 > .th:not([data-parked]) > .cmp')`;

const RISE = `(async () => {
  const c = ${CMP}, from = c.getBoundingClientRect().top;
  await new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
  const t0 = performance.now();
  performance.mark('kb-word');
  window.__pillKeyboardInset(336, { duration: 250 });
  const task = performance.now() - t0;
  let moved = null, frames = 0;
  // Read as a frame is made: the place it is about to show, timed there (its own drawing is not counted).
  while (moved === null && frames < 120) {
    const at = await new Promise((r) => requestAnimationFrame(() => { const top = c.getBoundingClientRect().top; r({ t: performance.now(), top }); }));
    frames++;
    if (Math.abs(at.top - from) >= 1) moved = at.t - t0;
  }
  return { task, moved, frames };
})()`;
const DOWN = `(window.__pillKeyboardInset(0, { duration: 0 }), true)`;
const COST = `(() => {
  const root = document.documentElement, app = document.querySelector('.app.r27'), read = () => { ${CMP}.getBoundingClientRect(); };
  const cost = (on, off) => {
    const all = [];
    for (let i = 0; i < 5; i++) {
      read();
      const t = performance.now();
      on(); read();
      all.push(performance.now() - t);
      off(); read();
    }
    return Math.round(all.sort((a, b) => a - b)[2] * 10) / 10;
  };
  const prop = (n, v) => cost(() => root.style.setProperty(n, v), () => root.style.removeProperty(n));
  const attr = (el, n, v = '') => cost(() => el.setAttribute(n, v), () => el.removeAttribute(n));
  return { elements: document.querySelectorAll('*').length, appH: prop('--app-h', '508px'), kb: prop('--kb', '336px'), vvTop: prop('--vv-top', '1px'), unknown: prop('--probe', '1px'), dataUKb: attr(root, 'data-u-kb', 'native'), slideMark: attr(app, 'data-kb-slide'), all: cost(() => { root.style.setProperty('--app-h', '508px'); root.style.setProperty('--kb', '336px'); root.setAttribute('data-u-kb', 'native'); }, () => { root.style.removeProperty('--app-h'); root.style.removeProperty('--kb'); root.removeAttribute('data-u-kb'); }) };
})()`;

const app = await openApp({ width: 390, height: 844, room: 40, ...(DIST ? { dist: DIST } : {}) });
let traced = [];
let over = null;
app.on("Tracing.dataCollected", (p) => traced.push(...p.value));
app.on("Tracing.tracingComplete", () => over?.());
/** The frames given to the screen (the compositor's, whatever the page is at) in the 250 ms from the keys' word. */
async function drawn() {
  traced = [];
  await app.send("Tracing.start", { transferMode: "ReportEvents", traceConfig: { includedCategories: ["blink.user_timing", "devtools.timeline", "disabled-by-default-devtools.timeline", "disabled-by-default-devtools.timeline.frame"] } });
  const { moved } = await app.run(RISE);
  await sleep(500);
  const done = new Promise((r) => (over = r));
  await app.send("Tracing.end");
  await done;
  const t0 = traced.find((e) => e.name === "kb-word")?.ts;
  const at = traced.filter((e) => e.name === "DrawFrame").map((e) => (e.ts - t0) / 1000).filter((t) => t >= 0 && t <= 250).sort((a, b) => a - b);
  const busy = Math.max(0, ...traced.filter((e) => e.name === "UpdateLayoutTree" && e.ts > t0 && e.ts < t0 + 400_000).map((e) => e.dur / 1000));
  return { moved: r1(moved ?? -1), first: r1(at[0] ?? -1), frames: at.length, longestWait: r1(Math.max(...at.map((t, i) => t - (at[i - 1] ?? 0)))), longestStyle: r1(busy), notComposited: traced.filter((e) => e.name === "Animation" && e.args?.data?.compositeFailed).map((e) => e.args.data.compositeFailed) };
}
try {
  await app.until(`!!__pill.the().status?.member`, 30_000);
  const id = await longThread(app, "Keyboard rise");
  const page = chromePage(app);
  await page.size({ width: 390, height: 844, finger: true });
  const screens = [
    ["new", async () => (await page.run(`(__pill.go({ project: null, screen: { kind: "new" } }), true)`), await page.until(`!!document.querySelector('.th.fresh #msg')`, 20_000))],
    ["thread", () => openAt(page, id)],
  ];
  for (const [screen, open] of screens) {
    await open();
    await page.run(`(document.querySelector('.app.r27 > .th:not([data-parked]) #msg').focus(), true)`);
    await sleep(1_500);
    await app.send("Emulation.setCPUThrottlingRate", { rate: RATE });
    const runs = [];
    for (let i = 0; i < RUNS; i++) {
      runs.push(await page.run(RISE));
      await sleep(600);
      await page.run(DOWN);
      await sleep(900);
    }
    console.log(`RISE ${JSON.stringify({ screen, rate: RATE, task: r1(median(runs.map((r) => r.task))), moved: r1(median(runs.map((r) => r.moved ?? 9999))), runs: runs.map((r) => [r1(r.task), r1(r.moved ?? -1), r.frames]) })}`);
    const seen = [];
    for (let i = 0; i < RUNS; i++) {
      seen.push(await drawn());
      await sleep(600);
      await page.run(DOWN);
      await sleep(900);
    }
    console.log(`DRAWN ${JSON.stringify({ screen, rate: RATE, first: median(seen.map((d) => (d.first < 0 ? 9999 : d.first))), notComposited: seen.flatMap((d) => d.notComposited), runs: seen.map((d) => [d.moved, d.first, d.frames, d.longestWait, d.longestStyle]) })}`);
    console.log(`COST ${JSON.stringify({ screen, rate: RATE, ...(await page.run(COST)) })}`);
    await app.send("Emulation.setCPUThrottlingRate", { rate: 1 });
  }
} finally {
  await app.close();
}
