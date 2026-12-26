// The rebuilt setup guide, filmed from its first frame to the app coming in, for looking at. The page's clock is stepped
// a sixtieth at a time (`?film`, craft/clock.ts) and each frame is drawn whole before the next, so a machine with no
// graphics chip films it at its true speed. What the hub does (a name kept, a harness added, a code made) is real; the
// sign-in and the phone are the review build's samples.
//
//   CHROME=… node test/onboarding-flow-films.mjs <folder> <device>:<theme>[:join] […]
//
// `:join`: connecting to another device instead: Welcome, the connect screen, Back, and there again: its cap at each step,
// and landed, from which there is no way back. The pairing's states are put up by the review build's hand.

import { execFileSync } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { as } from "./device-agents.mjs";
import { studio } from "./onboarding-flow-shots.mjs";

const out = resolve(process.argv[2] ?? "shots/onboarding-films");
const wanted = process.argv.slice(3);
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const FPS = 60;

/** The clock in our hands before the first thing moves; the wall's timers slowed as much while a take is made. */
const EARLY = `(() => {
  const i = setInterval(() => { if (window.__film) { __film.hand(); clearInterval(i); } }, 1);
  const timeout = window.setTimeout.bind(window);
  window.__wall = 1;
  window.setTimeout = (f, ms, ...a) => timeout(f, (Number(ms) || 0) * window.__wall, ...a);
  window.__dot = (x, y, down, touch) => {
    let d = document.getElementById('film-dot');
    if (x === null) return void d?.remove();
    if (!d) { d = document.createElement('div'); d.id = 'film-dot'; d.style.cssText = 'position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;border-radius:50%'; document.body.append(d); }
    const s = touch ? 44 : 20;
    d.style.width = d.style.height = s + 'px';
    d.style.background = document.documentElement.dataset.mode === 'paper' ? 'rgba(18,19,17,' + (down ? .34 : .2) + ')' : 'rgba(255,255,255,' + (down ? .42 : .26) + ')';
    d.style.transform = 'translate(' + (x - s / 2) + 'px,' + (y - s / 2) + 'px) scale(' + (down ? .8 : 1) + ')';
  };
})()`;

async function film(device, theme, what = "") {
  const name = `onboarding${what && `-${what}`}-${device}-${theme}`;
  const dir = join(out, `.${name}`);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  // a desk at one and a half: as sharp as the clip is watched, and half the drawing
  const s = await studio(device, device === "desktop" ? { scale: 1.5 } : {});
  const { app, d } = s;
  const list = [];
  let n = 0;
  const frame = async (secs = 1 / FPS) => {
    const { data } = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 95, optimizeForSpeed: true });
    const f = join(dir, `${String(n++).padStart(5, "0")}.jpg`);
    writeFileSync(f, Buffer.from(data, "base64"));
    list.push([f, secs]);
  };
  /** So long of it, frame by frame; `each` is told how far through it is. */
  const roll = async (ms, each) => {
    const count = Math.max(1, Math.round((ms / 1000) * FPS));
    for (let i = 0; i < count; i++) {
      if (each) await each((i + 1) / count);
      await app.run(`(__film.step(${1000 / FPS}), new Promise((r) => requestAnimationFrame(() => r(true))))`);
      await frame();
    }
  };
  const hold = (ms) => frame(ms / 1000);
  /** A move to be looked at closely: from now, so long. */
  const marks = [];
  const mark = (what, ms) => marks.push([what, list.reduce((t, [, x]) => t + x, 0), ms / 1000]);
  let at = d.finger ? null : [d.width * 0.62, d.height * 0.86];
  const box = (sel) => app.run(`(() => { const e = ${sel}; if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
  /** The pointer goes to it and presses it; a finger is simply there. */
  const press = async (sel, after = 700) => {
    const to = await box(sel);
    if (!to) throw new Error(`nothing to press: ${sel}`);
    if (!d.finger) {
      const from = at;
      await roll(420, async (p) => {
        const e = p < 0.5 ? 4 * p ** 3 : 1 - (-2 * p + 2) ** 3 / 2;
        const [x, y] = [from[0] + (to[0] - from[0]) * e, from[1] + (to[1] - from[1]) * e];
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
        await app.run(`__dot(${x}, ${y}, false, false)`);
      });
      at = to;
      await app.run(`__dot(${to[0]}, ${to[1]}, true, false)`);
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: to[0], y: to[1], button: "left", clickCount: 1 });
      await roll(60);
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: to[0], y: to[1], button: "left", clickCount: 1 });
      await app.run(`__dot(${to[0]}, ${to[1]}, false, false)`);
    } else {
      await app.run(`__dot(${to[0]}, ${to[1]}, true, true)`);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: to[0], y: to[1], id: 1 }] });
      await roll(90);
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await app.run(`__dot(null)`);
    }
    // what the press asked of the page and the hub has its moment, off the film
    await wait(260);
    await roll(after);
  };
  const type = async (words, each = 75) => {
    for (const c of words) {
      await app.send("Input.insertText", { text: c });
      await roll(each);
    }
  };
  const PRI = `document.querySelector('.ofl-acts .onb-btn.pri')`;
  const until = async (js) => (await app.until(js, 20_000), await wait(120));
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: EARLY });
    await as(app, device);
    await app.run(`localStorage.clear()`).catch(() => {});
    // connecting is the desktop app's: the capsule has the computer's own name
    await s.load(theme, "#/onboarding", what === "join" ? "shell=local" : "");
    await app.run(`window.__wall = 40`);
    if (at) await app.run(`__dot(${at[0]}, ${at[1]}, false, false)`);
    if (what === "join") {
      const stage = async (to) => (await app.run(`(window.__wall = 1, __film.onboarding.join(${JSON.stringify(to)}), true)`), await wait(400), await app.run(`(window.__wall = 40, true)`));
      await roll(4200);
      await hold(400);
      mark("in", 2000);
      await press(`document.querySelector('.ofl-have')`, 1800);
      await hold(500);
      mark("back", 2200);
      await press(d.width >= 1000 ? `[...document.querySelectorAll('.ofl-acts button')].find((b) => b.textContent.trim() === 'Back')` : `document.querySelector('.ofl-bar [aria-label=Back]')`, 2600);
      await hold(500);
      await press(`document.querySelector('.ofl-have')`, 1800);
      await hold(300);
      await press(`document.querySelector('.ofl-link input')`, 150);
      await app.send("Input.insertText", { text: "https://pill.link/pair/k7wq2mxd4tzrn8vb#k=nJ2sVb0cXqYw7RkT4mLzE9hUa6PdG1oF3iNxQ5vC8sM&t=pd_7Yk2mQ" });
      await roll(500);
      mark("near", 1200);
      await stage({ at: "connecting" });
      await roll(1400);
      await stage({ at: "waiting", expiresAt: Date.now() + 179_000 });
      await roll(1500);
      await hold(700);
      mark("landed", 2200);
      await stage({ at: "paired" });
      await roll(2400);
      await hold(1200);
    } else {
    // They come in; one is told, and all of them know.
    mark("in", 1600);
    await roll(4200);
    await hold(500);
    await press(`document.querySelector('.ofl-cp input')`, 250);
    await type("Prices include tax");
    await roll(200);
    await press(`document.querySelector('.ofl-snd')`, 1900);
    await hold(700);
    // Named.
    mark("name", 2000);
    await press(PRI, 1500);
    mark("otto", 1800);
    await press(`[...document.querySelectorAll('.ofl-ideas button')].find((b) => b.textContent.trim() === 'Otto')`, 1300);
    if ((await app.run(`document.querySelector('#onb-name').value`)) !== "Otto") throw new Error("the name picked is not the one it has");
    await hold(400);
    // Signed in: the cap goes on.
    await press(PRI, 1500);
    await press(`document.querySelector('.onb-hr .onb-add')`, 200);
    await until(`!!document.querySelector('.onb-hr.open .acx-go')`);
    await roll(700);
    await hold(500);
    mark("cap", 1000);
    await app.run(`__film.sampleSignIn('claude-code')`);
    await wait(120);
    await roll(1500);
    await hold(500);
    // What Pill may do on this Mac: a turn for each.
    await press(PRI, 1500);
    mark("allowed", 1400);
    for (const id of ["notifications", "screen_recording"]) {
      await app.run(`__film.sampleAllow(['${id}'])`);
      await wait(120);
      await roll(1200);
    }
    await hold(500);
    // A phone: a second one, with the same name.
    await press(PRI, 1500);
    await press(PRI, 100);
    await app.run(`__film.sampleRelay(true)`);
    await until(`!!document.querySelector('.onb .pqr svg')`);
    await roll(1100);
    await hold(700);
    mark("paired", 1400);
    await app.run(`__film.setSamplePaired({ id: 'sample', name: "Maya's iPhone", os: 'iOS 27' })`);
    await wait(120);
    await roll(2000);
    await hold(500);
    await press(PRI, 1600);
    await hold(700);
    // And in.
    mark("arrive", 2600);
    await press(`document.querySelector('.onb-start')`, 2400);
    await app.run(`__dot(null)`);
    await roll(200);
    await hold(1200);
    }
  } catch (e) {
    console.error(`FAIL ${name}: ${e?.stack ?? e}`);
    process.exitCode = 1;
  } finally {
    await app.close();
  }
  if (!list.length) return;
  writeFileSync(join(dir, "list.txt"), `${list.map(([f, t]) => `file '${f}'\nduration ${t.toFixed(5)}`).join("\n")}\nfile '${list.at(-1)[0]}'\n`);
  const mp4 = join(out, `${name}.mp4`);
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", join(dir, "list.txt"), "-vf", `fps=${FPS},scale=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p`, "-c:v", "libx264", "-preset", "slow", "-crf", "17", "-movflags", "+faststart", mp4]);
  // The whole of it as one sheet, two looks a second, to read without playing it.
  const secs = list.reduce((t, [, x]) => t + x, 0);
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-i", mp4, "-vf", `fps=2,scale=${d.width > 900 ? 360 : 180}:-2,tile=${d.width > 900 ? "6x14" : "12x7"}`, "-frames:v", "1", "-q:v", "4", join(out, `${name}-sheet.jpg`)]);
  for (const [what, from, long] of marks) execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-ss", from.toFixed(3), "-t", long.toFixed(3), "-i", mp4, "-vf", `fps=${(12 / long).toFixed(4)},scale=${d.width > 900 ? 640 : 300}:-2,tile=${d.width > 900 ? "4x3" : "6x2"}`, "-frames:v", "1", "-q:v", "3", join(out, `${name}-${what}.jpg`)]);
  console.log(`film ${name}: ${list.length} frames, ${secs.toFixed(1)}s`);
  rmSync(dir, { recursive: true, force: true });
}
for (const w of wanted) await film(...w.split(":"));
