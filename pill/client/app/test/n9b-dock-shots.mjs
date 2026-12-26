// Pictures of the dock going with the screen that has it (board waves/active #58817, Minors 1 to 4), on the running app
// over the demo's hub, each in Ink (dark) and Paper (light):
// - phone 390x844 (a finger): a thread (no dock) to a wiki page and to an outcome (a dock), and Back; the project's list
//   to an outcome, and Back, where both have it; a push from a thread on its first frame, each move frozen at 20% of its
//   time (about half its way), and settled; a thread to a wiki page and Back right to left; the same push with the
//   keyboard closing as it starts, its dock back late;
// - phone on its side, 844x390, a 59px cutout at each end: a swipe back from a thread half way and all but off, landed;
// - tablet 834x1194 (a finger) and desktop 1440x900 (a mouse): a thread and a wiki page, where nothing slides.
// What each measured is checked beside it: a fault is said at the end, and the script exits 1. `sheet.html` has them all,
// captioned, on its own (nothing it needs is beside it).
//
//   CHROME=… node test/n9b-dock-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/n9b-dock");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const faults = [];
const taken = [];

/**
 * Every move from now on held at `share` of its time; null lets them all run on. `crawl`: not stopped, a fiftieth of its
 * speed, for what gets on a move whose clock runs (a dock back late).
 */
const HOLD = (share, crawl = false) => `(() => {
  if (!window.__held) {
    window.__held = [];
    const orig = Element.prototype.animate;
    Element.prototype.animate = function (k, o) {
      const a = orig.call(this, k, o);
      if (window.__share != null && o?.id === 'n9b') (window.__crawl ? (a.playbackRate = 0.02) : a.pause(), (a.currentTime = o.duration * window.__share), window.__held.push(a));
      return a;
    };
  }
  window.__share = ${J(share)};
  window.__crawl = ${crawl};
  if (window.__share === null) for (const a of window.__held.splice(0)) (a.playbackRate = 1), a.play();
  return true;
})()`;
/** What is drawn: the pane, the sheet going, each dock (live, or a copy on a layer), and every layer of a move. */
const READ = `(() => {
  const app = document.querySelector('.app.r27');
  const at = (e) => Math.round(e.getBoundingClientRect().left);
  const drawn = (e) => e.checkVisibility({ visibilityProperty: true });
  const pane = [...app.querySelectorAll(':scope > :is(.main, .th)')].find(drawn);
  const one = (s) => { const e = document.querySelector(s); return e ? at(e) : null; };
  return {
    pane: pane ? at(pane) : null, sheet: one('.u-tx-ghost.u-tx-pane'), plate: one('.u-swb-plate'),
    live: [...app.querySelectorAll(':scope > .u-dock')].filter(drawn).map(at),
    copies: [...document.querySelectorAll(':is(.u-tx-ghost, .u-tx-still, .u-tx-dock) .u-dock')].filter(drawn).map(at),
    layers: document.querySelectorAll('[class^=u-tx-], [class^=u-swb-], [data-tx-dock], [data-tx-in]').length,
  };
})()`;

for (const [device, width, height, touches, label] of [
  ["phone", 390, 844, true, "Phone 390×844, touch"],
  ["landscape", 844, 390, true, "Phone on its side 844×390, touch, 59px cutouts"],
  ["tablet", 834, 1194, true, "Tablet 834×1194, touch"],
  ["desktop", 1440, 900, false, "Desktop 1440×900, mouse"],
]) {
  const app = await openApp({ width, height, hover: !touches });
  try {
    if (touches) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) });
    }
    await app.until(`typeof __pill !== 'undefined'`, 30_000);
    const project = app.world.projects[0];
    const list = { project, screen: { kind: "none" } };
    const thread = { project, screen: { kind: "thread", id: rows(app.hub, "thread").find((t) => t.project === project && t.title && t.state !== "archived").id } };
    const wiki = { project, screen: { kind: "wiki", slug: "architecture" } };
    const outcome = { project, screen: { kind: "outcome", id: rows(app.hub, "outcome").find((o) => o.project === project && !o.parent).id } };
    const go = (to) => `(__pill.go(${J(to)}), true)`;
    const BACK = `(__pill.nav.back(), true)`;

    for (const mode of ["ink", "paper"]) {
      const theme = mode === "ink" ? "Dark" : "Light";
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`document.querySelector('.app.r27')?.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
      await app.run(`document.fonts.ready.then(() => (globalThis.__PILL_MOTION__ = true))`);
      if (device === "landscape") await app.run(`(['--u-safe-l', '--u-safe-r'].forEach((k) => document.documentElement.style.setProperty(k, '59px')), true)`);
      const shot = async (name, caption, ok) => {
        const got = await app.run(READ);
        if (!ok(got)) faults.push(`${device} ${theme}, ${caption}: ${J(got)}`);
        const j = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 88 });
        const file = `${device}-${theme.toLowerCase()}-${name}`;
        await app.shot(join(out, `${file}.png`));
        taken.push({ label: `${label}, ${theme}`, caption, width, data: j.data });
        console.log(`SHOT ${file} ${J(got)}`);
      };
      const at = async (to) => {
        await app.until(`document.querySelector('.app.r27')?.dataset.screen === __pillRoute.hashOf(${J(to)}) && !document.querySelector('[class^=u-tx-], [data-swb-active]')`, 15_000);
        await wait(700);
      };
      const open = async (to) => (await app.run(go(to)), at(to));
      /** One move: its first frame, part way, and where it lands. */
      const move = async (name, words, act, to, mid, home, first = null) => {
        await app.run(HOLD(first ? 0 : 0.2));
        await app.run(act);
        await app.until(`window.__held.length > 0`, 5000);
        await wait(250);
        if (first) {
          await shot(`${name}-1-first`, `${words}, first frame`, first);
          await app.run(`(window.__held.forEach((a) => (a.currentTime = a.effect.getTiming().duration * 0.2)), true)`);
          await wait(100);
        }
        await shot(`${name}-2-mid`, `${words}, 20% of its time`, mid);
        await app.run(HOLD(null));
        await at(to);
        await shot(`${name}-3-settled`, `${words}, settled`, home);
      };
      const bare = (g) => !g.live.length && !g.copies.length && !g.layers;
      const docked = (g) => g.live.length === 1 && g.live[0] === 12 && !g.copies.length && !g.layers;
      const near = (a, b) => Math.abs(a - b) <= 1;

      if (device === "phone") {
        for (const dir of ["ltr", "rtl"]) {
          const way = dir === "rtl" ? -1 : 1;
          await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
          for (const [to, name] of dir === "rtl" ? [[wiki, "Wiki page"]] : [[wiki, "Wiki page"], [outcome, "Outcome"]]) {
            const id = `${dir === "rtl" ? "rtl-" : ""}${to.screen.kind}`;
            const said = dir === "rtl" ? ", right to left" : "";
            await open(list);
            await open(thread);
            await move(`${id}-push`, `Thread to ${name}${said}`, go(to), to, (g) => way * g.pane > 20 && g.live.length === 1 && near(g.live[0] - 12, g.pane) && !g.copies.length, docked, (g) => g.pane === way * width && near(g.live[0] - 12, g.pane));
            await move(`${id}-back`, `Back from ${name} to Thread${said}`, BACK, thread, (g) => !g.live.length && g.copies.length === 1 && way * g.sheet > 20 && near(g.copies[0] - 12, g.sheet), bare);
          }
        }
        await app.run(`(document.documentElement.dir = "ltr", true)`);
        await open(list);
        await open(thread);
        await app.run(`(document.documentElement.dataset.uKb = "native", true)`);
        await wait(200);
        await app.run(HOLD(0.2, true));
        await app.run(`(setTimeout(() => delete document.documentElement.dataset.uKb, 33), ${go(wiki)})`);
        await app.until(`document.querySelector('.app.r27').dataset.txDock === "in"`, 5000);
        await wait(150);
        await shot("late-push-2-mid", "Thread to Wiki page, keyboard closing as it starts, 20% of its time", (g) => g.pane > 20 && g.live.length === 1 && near(g.live[0] - 12, g.pane) && !g.copies.length);
        await app.run(HOLD(null));
        await at(wiki);
        await shot("late-push-3-settled", "Thread to Wiki page, keyboard closing as it starts, settled", docked);
        const stands = (g) => g.live.length === 1 && g.live[0] === 12 && !g.copies.length;
        await open(list);
        await move("shared-push", "Project list to Outcome", go(outcome), outcome, stands, docked);
        await move("shared-back", "Back from Outcome to the list", BACK, list, stands, docked);
      } else if (device === "landscape") {
        await open(list);
        await open(thread);
        const finger = (type, x) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y: 195, id: 1 }] });
        await finger("touchStart", 6);
        let from = 6;
        for (const [name, share] of [["half", 0.5], ["near-end", 0.95]]) {
          const to = 6 + Math.round(width * share);
          for (let i = 1; i <= 12; i++) (await finger("touchMove", from + ((to - from) * i) / 12), await wait(16));
          from = to;
          await wait(200);
          await shot(`swipe-${name}`, `Swipe back from Thread, ${share * 100}% of the way`, (g) => near(g.plate, to - 6));
        }
        await finger("touchEnd");
        await at(list);
        await shot("swipe-landed", "Swipe back from Thread, landed", (g) => !g.layers && g.live.length === 1);
      } else {
        await open(thread);
        await shot("thread", "Thread", bare);
        await app.run(go(wiki));
        const now = await app.run(READ);
        if (now.layers || now.live.length) faults.push(`${device} ${theme}: something slides: ${J(now)}`);
        await at(wiki);
        await shot("wiki", "Wiki page", bare);
      }
    }
  } catch (e) {
    faults.push(`${device}: ${String(e.message ?? e).slice(0, 400)}`);
  } finally {
    await app.close();
  }
}

const groups = [...new Set(taken.map((s) => s.label))];
writeFileSync(
  join(out, "sheet.html"),
  `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>The dock goes with its screen</title><style>body{margin:32px;background:#e9e9e4;color:#121311;font:500 14px/20px system-ui,sans-serif}h2{margin:40px 0 12px;font-size:18px;line-height:24px}section{display:flex;flex-wrap:wrap;gap:24px 20px}figure{flex:none;margin:0;max-width:100%}img{display:block;max-width:100%;border-radius:16px}figcaption{margin-top:8px}</style>${groups
    .map((g) => `<h2>${g}</h2><section>${taken.filter((s) => s.label === g).map((s) => `<figure><img width="${Math.min(s.width, 640) === 390 ? 260 : Math.min(s.width, 640)}" src="data:image/jpeg;base64,${s.data}" alt="${s.caption}"><figcaption>${s.caption}</figcaption></figure>`).join("")}</section>`)
    .join("")}`,
);
console.log(`${taken.length} pictures, ${faults.length ? `FAULTS:\n${faults.join("\n")}` : "no faults"}`);
process.exitCode = faults.length ? 1 : 0;
