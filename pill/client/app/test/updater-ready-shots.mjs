// The desktop app's staged update, for looking at by eye (UI Quality Gate, layer 3; itm_01MASZ03F1): its toast over Home
// with a Redpill version, the longest it says ("1.0.2-redpill.14 ready"), and the confirm of "Restart to update" while the
// running threads are still being read, then answered with none, one, three and eight (how far its buttons move), and
// Update's own confirm while they are. The running app on the demo's hub, the desktop's shell stood in
// (`__PILL_TEST_UPDATER__`), on a desktop, a tablet and a phone, Dark and Light. Not a test; it exits 1 when a picture is
// missing or, unless `--measure` says only to measure, when the toast's words take a second line or the buttons move.
//
//   CHROME=… node test/updater-ready-shots.mjs <folder> [--dist <built app>] [--measure]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { demoAtRest, openApp } from "./browser.mjs";

const args = process.argv.slice(2);
const out = resolve(args[0] ?? "updater-ready-shots");
const dist = args.includes("--dist") ? resolve(args[args.indexOf("--dist") + 1]) : "";
const only = args.includes("--measure");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const VERSION = "1.0.2-redpill.14";

const SHELL = `(() => {
  if (window.top !== window) return;
  const heard = new Set();
  const u = (window.__up = { state: { current_version: "1.0.2-redpill.13", channel: "redpill", channel_pinned: true, install_mode: "self_update", phase: "idle", version: null, published_at: null, notes: null, bytes_done: null, bytes_total: null, checked_at: 1797000000, error_code: null }, move(to) { Object.assign(u.state, to); for (const cb of heard) cb({ ...u.state }); return true; } });
  const as = () => Promise.resolve({ ...u.state });
  window.__PILL_TEST_UPDATER__ = { version: 1, getState: as, checkNow: as, download: as, cancel: as, restartToUpdate: as, setChannel: as, onState: (cb) => (heard.add(cb), () => heard.delete(cb)) };
})();`;
/** The running threads' list, not read until `__read(n)`; then `n` of the demo's own threads, for a quiet demo runs none. */
const HOLD = `(() => {
  const p = __pill.the(), list = p.list.bind(p), watchList = p.watchList.bind(p), waiting = [];
  let keys;
  const held = (s) => s?.kind === 'thread' && s.where?.state === 'running';
  p.list = (s) => (held(s) ? keys : list(s));
  p.watchList = (s, cb) => {
    if (!held(s)) return watchList(s, cb);
    let gone = false;
    waiting.push(() => gone || cb(keys));
    if (keys) queueMicrotask(() => gone || cb(keys));
    return () => void (gone = true);
  };
  window.__read = (n) => new Promise((done) => {
    const take = (all) => { if (keys || (all?.length ?? 0) < n) return; keys = all.slice(0, n); waiting.forEach((go) => go()); done(true); };
    if (!n) return take([]);
    watchList({ kind: 'thread' }, take);
    take(list({ kind: 'thread' }));
  });
  return true;
})()`;

const VIEWS = [
  { name: "desktop-1440x900", width: 1440, height: 900 },
  { name: "tablet-834x1194-coarse", width: 834, height: 1194, finger: true },
  { name: "phone-390x844-coarse", width: 390, height: 844, finger: true },
];
const TOAST = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].find((c) => c.textContent.includes(${J(VERSION)}))`;
const CONFIRM = `document.querySelector('.pcf')`;
const OWN = `document.querySelector('section[data-desktop]')`;
const press = (within, label) => `(() => { const b = [...${within}.querySelectorAll('button')].find((b) => b.checkVisibility() && b.textContent.trim() === ${J(label)}); b.click(); return true; })()`;

/** The confirm at rest. */
const STOOD = `(() => { const c = ${CONFIRM}; return !!c && getComputedStyle(c).opacity === '1' && !c.getAnimations().length; })()`;
/** The confirm: its words, how tall it is, where its buttons stand, and the least contrast a bar has on it while it checks. */
const AT = `(() => {
  const c = ${CONFIRM}, x = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const lum = (...over) => { for (const f of over) { x.fillStyle = f; x.fillRect(0, 0, 1, 1); } const [r, g, b] = [...x.getImageData(0, 0, 1, 1).data].map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const on = getComputedStyle(c).backgroundColor;
  const against = (bar) => { const [a, b] = [lum(on), lum(on, getComputedStyle(bar).backgroundColor)].sort((a, b) => b - a); return Math.round(((a + 0.05) / (b + 0.05)) * 100) / 100; };
  const r = c.getBoundingClientRect(), bars = [...c.querySelectorAll('.us-stops-wait .u-sk > i')].map(against);
  return { words: c.innerText.replace(/\\s*\\n\\s*/g, ' | '), tall: Math.round(r.height * 10) / 10, buttons: Math.round(c.querySelector('.pcfb').getBoundingClientRect().top * 10) / 10, disabled: [...c.querySelectorAll('.pcfb button')].filter((b) => b.disabled).map((b) => b.textContent.trim()), ...(bars.length ? { contrast: Math.min(...bars) } : {}) };
})()`;
/** How many threads the check finds running, and the most its answer may move the buttons, in px (waves/active #81735). */
const ANSWERS = [[0, 0], [1, 0], [3, 0], [8, 8]];

const missed = [];
const said = {};
const moves = [];
for (const finger of [false, true]) {
  const app = await openApp({ width: finger ? 834 : 1440, height: finger ? 1194 : 900, hover: !finger, realistic: true, quiet: true, dist });
  let loads = 0;
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SHELL });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.run(`(localStorage.setItem('pill.welcome-seen', '1'), true)`);
    await demoAtRest(app, { ms: 240_000 });
    for (const v of VIEWS.filter((v) => !!v.finger === finger)) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: false });
      for (const [mode, data] of [["dark", "ink"], ["light", "paper"]]) {
        const shot = async (state, more = {}) => {
          said[`${state}-${v.name}-${mode}`] = { ...more, sideways: await app.run(`document.scrollingElement.scrollWidth > innerWidth + 1`) };
          await app.shot(join(out, `${state}-${v.name}-${mode}.png`));
        };
        try {
          const fresh = async (fixture = { state: "none", desktopManaged: true, nodes: 0 }) => {
            const load = `r${++loads}`;
            await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${data}&load=${load}#/` });
            await app.until(`location.search.includes(${J(load)}) && typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(data)} && !!__pill.the?.()?.status?.caughtUp`, 40_000);
            await app.run(`document.fonts.ready.then(() => true)`);
            await app.run(`(__pill.fleet.fixture(${J(fixture)}), true)`);
            await app.run(HOLD);
            await app.run(`__up.move({ phase: "ready", version: ${J(VERSION)} })`);
          };
          await fresh();
          await app.until(`!!(${TOAST})`, 15_000);
          await wait(600);
          const m = await app.run(`(() => { const c = ${TOAST}, t = c.querySelector('.u-toast-t'), r = c.getBoundingClientRect(); return { words: t.textContent, lines: Math.round(t.getBoundingClientRect().height / parseFloat(getComputedStyle(t).lineHeight)), card: [r.left, r.top, r.width, r.height].map(Math.round) }; })()`);
          await shot("toast", m);
          if (m.lines !== 1 && !only) missed.push(`toast ${v.name} ${mode}: ${J(m)}`);

          for (const [n, most] of ANSWERS) {
            if (n !== ANSWERS[0][0]) await fresh();
            await app.run(`(location.hash = '#/settings/updates', true)`);
            await app.until(`${OWN}?.dataset.desktop === 'ready'`, 20_000);
            await app.run(press(OWN, "Restart to update"));
            await app.until(STOOD, 10_000);
            const before = await app.run(AT);
            if (n === ANSWERS[0][0]) await shot("restart-checking", before);
            await app.run(`__read(${n})`);
            await app.until(`!${CONFIRM}.querySelector('.us-stops-wait')`, 10_000);
            await wait(300);
            const after = await app.run(AT);
            const moved = { dialog: [before.tall, after.tall], buttons: Math.abs(after.buttons - before.buttons) };
            moves.push({ view: v.name, mode, threads: n, ...moved });
            if (n === 0 || n === 3) await shot(`restart-${n}-threads`, { ...after, ...moved });
            else said[`restart-${n}-threads-${v.name}-${mode}`] = { ...after, ...moved };
            if (!after.words.includes(n ? "Running threads" : "Nothing else stops.")) missed.push(`${v.name} ${mode}, ${n} threads: ${after.words}`);
            if (moved.buttons > most && !only) missed.push(`${v.name} ${mode}, ${n} threads: its buttons moved ${moved.buttons}px`);
          }

          // Update's own confirm, which waits the same way.
          await fresh({ state: "available", scope: "nodes" });
          await app.run(`(location.hash = '#/settings/updates', true)`);
          const offer = `[...document.querySelectorAll('.us-page section.upv button')].find((b) => b.checkVisibility() && b.textContent.trim() === 'Update')`;
          await app.until(`!!${offer}`, 20_000);
          await app.run(`(${offer}.click(), true)`);
          await app.until(STOOD, 10_000);
          await shot("update-checking", await app.run(AT));
        } catch (e) {
          missed.push(`${v.name} ${mode}: ${String(e?.message ?? e).split("\n")[0]}`);
          await app.shot(join(out, `FAILED-${v.name}-${mode}.png`)).catch(() => {});
        }
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "measures.json"), JSON.stringify({ missed, moves, said }, null, 1));
console.log(JSON.stringify(said, null, 1));
for (const m of moves) console.log(`moved ${J(m)}`);
if (missed.length) {
  console.error(missed.join("\n"));
  process.exit(1);
}
