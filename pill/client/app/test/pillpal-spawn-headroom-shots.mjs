// Pictures of New project's pals mid-spawn (itm_01M9XN9R4MCCCXDCVY6V8R2CEF) for looking at by eye (UI Quality Gate
// L2): the sheet opens, its pals settle, then each is asked for its spawn again with the page's clock slowed 40 times,
// and the picture is taken in the drop's first frames, high in its fall (the very top of it, a little later, is the
// click test's to check, frame by frame). The spawn's sky (live.js SKY, SPAWN_HEADROOM) grows the canvas upward
// (.pps-jump) so nothing reaches its top rows, and lets pointers through it (.pps-pass); with no sky the head, hat or
// halo is cut flat at the stage's top. Each pal's state as the picture is taken goes in notes.txt (FAIL lines first).
// Desktop 1440x900 (mouse), tablet 834x1194 and phone 390x844 (both touch, coarse pointer), Ink (dark) and Paper
// (light). Not a test (npm test runs test/*.test.mjs only), but it exits 1 when a check fails, so a run checks itself.
// Then the Assistant's first visit (itm_01M9YH97J06ZF544HK8ZZ69BGT), its pal bare and wearing its model's harness: it
// plays the spawn again, the clock slowed 10 times and stopped just past the drop's highest frame, and the picture
// shows the pal whole inside the welcome pane's top edge (80px, 56px on a phone), the pane clipping anything above it.
// CHROME=… node test/pillpal-spawn-headroom-shots.mjs <folder> [--dist <built app>]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { LIVE } from "./pillpal.mjs";
import { TEAM } from "./np-team.mjs";

const args = process.argv.slice(2);
const di = args.indexOf("--dist");
const dist = di >= 0 ? resolve(args[di + 1]) : "";
const out = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--dist") ?? "shots/pillpal-spawn-headroom");
mkdirSync(join(out, "jpg"), { recursive: true });
mkdirSync(join(out, "small"), { recursive: true });
const checks = [];
const notes = [];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const check = (what, ok, data) => checks.push(`${ok ? "PASS" : "FAIL"} ${what}${ok ? "" : `: ${JSON.stringify(data)}`}`);

// One clock for the page, slowed on demand: performance.now and every frame's timestamp, so the stages' own clocks
// (frames, wakes, the scroll hold) agree. window.__slow(k): from now on, k real milliseconds to one of the page's.
const SLOW = `(() => {
  const rn = performance.now.bind(performance);
  let base = 0, real0 = 0, slow = 1;
  const clock = () => base + (rn() - real0) / slow;
  window.__slow = (k) => { base = clock(); real0 = rn(); slow = k; return true; };
  performance.now = clock;
  const raf = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (cb) => raf(() => cb(clock()));
})();`;

const PALS = `[...document.querySelectorAll('.np-pal canvas.pps-cv')]`;
/** Each pal: its pose, whether the headroom is on (and lets pointers through), the canvas's height, the alpha of its top two rows, its highest ink row. */
const LOOK = `(() => ${PALS}.map((cv) => {
  const st = cv.parentElement, p = __pillStage.pose(cv);
  const cp = document.createElement('canvas');
  cp.width = cv.width; cp.height = cv.height;
  const g = cp.getContext('2d', { willReadFrequently: true });
  g.drawImage(cv, 0, 0);
  const px = g.getImageData(0, 0, cv.width, cv.height).data;
  let topAlpha = 0, inkTop = -1;
  for (let y = 0; y < cv.height && inkTop < 0; y++) for (let x = 0; x < cv.width; x++) {
    const a = px[(y * cv.width + x) * 4 + 3];
    if (y < 2) topAlpha = Math.max(topAlpha, a);
    if (a > 24) { inkTop = y; break; }
  }
  return { role: st.closest('.np-role')?.dataset.role, clip: p.clip, win: p.win, harness: p.harness, frames: p.frames, nominal: p.h, h: cv.height, jump: st.classList.contains('pps-jump'), pass: st.classList.contains('pps-pass'), topAlpha, inkTop };
}))()`;

/**
 * The Assistant's first-visit pal, from its spawn asked for again until just past the drop's highest frame (its
 * topmost visible pixel nearest the welcome pane's top edge), where the page's clock is stopped: the least room seen,
 * in CSS px, and the stage's state then.
 */
const AWEL_PEAK = `(() => new Promise((done) => {
  const box = document.querySelector('.asx .awel'), st = box.querySelector('.awel-pal .pps'), cv = st.querySelector('canvas.pps-cv');
  const cp = document.createElement('canvas');
  let last = __pillStage.pose(cv).frames, min = Infinity, at = null, since = 0;
  const look = () => {
    const p = __pillStage.pose(cv);
    if (p.frames > last && cv.width && cv.height) {
      last = p.frames;
      cp.width = cv.width; cp.height = cv.height;
      const g = cp.getContext('2d', { willReadFrequently: true });
      g.drawImage(cv, 0, 0);
      const px = g.getImageData(0, 0, cv.width, cv.height).data;
      let row = -1;
      for (let y = 0; y < cv.height && row < 0; y++) for (let x = 0; x < cv.width; x++) if (px[(y * cv.width + x) * 4 + 3] > 8) { row = y; break; }
      const r = cv.getBoundingClientRect(), b = box.getBoundingClientRect();
      const room = row < 0 ? Infinity : r.top + (row * r.height) / cv.height - (b.top + box.clientTop);
      if (room < min) { min = room; since = 0; at = { clip: p.clip, jump: st.classList.contains('pps-jump'), pass: st.classList.contains('pps-pass'), scrollTop: box.scrollTop, size: p.h }; }
      else if (++since >= 3 && min < Infinity) { window.__slow(1e9); return done({ room: min, ...at }); }
      if (p.clip === 'idle' && !st.classList.contains('pps-jump')) return done({ room: min, ...at, over: true });
    }
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
  window.__slow(10);
  __pillStage.poke(cv, 'spawn');
  setTimeout(() => done({ room: min, ...at, timeout: true }), 60000);
}))()`;

for (const [device, width, height] of [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["phone", 390, 844],
]) {
  const app = await openApp({ width, height, webgl: true, ...(dist ? { dist } : {}) });
  const touch = device !== "desktop";
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE + SLOW });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: touch });
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [mode, theme] of [
      ["ink", "dark"],
      ["paper", "light"],
    ]) {
      const what = `${device} ${theme}`;
      try {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
        if (touch)
          await app.send("Emulation.setEmulatedMedia", {
            features: [
              { name: "hover", value: "none" },
              { name: "pointer", value: "coarse" },
              { name: "any-hover", value: "none" },
              { name: "any-pointer", value: "coarse" },
            ],
          });
        await app.run(`__pill.the().until((s) => !!s.member)`);
        await app.run(`location.hash = '#/settings/projects/add', true`);
        // Open, both pals drawn, their first spawn played out and the stages at rest.
        await app.until(`${TEAM} && (() => { const c = ${PALS}; return c.length === 2 && !!window.__pillStage && c.every((cv) => { const p = __pillStage.pose(cv); return p && p.frames > 1 && p.clip === 'idle' && !cv.parentElement.classList.contains('pps-jump'); }); })()`, 60_000);
        await wait(600);
        const rest = await app.run(LOOK);
        // Slowed, the spawn again on both: its drop's first frames.
        const f0 = rest.map((r) => r.frames);
        await app.run(`window.__slow(40), ${PALS}.map((cv) => __pillStage.poke(cv, 'spawn'))`);
        await app.until(`(() => { const f = ${JSON.stringify(f0)}; return ${PALS}.every((cv, i) => __pillStage.pose(cv).frames >= f[i] + 2); })()`, 30_000);
        const mid = await app.run(LOOK);
        await app.shot(join(out, `${device}-${theme}-spawn.png`));
        const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 60 });
        writeFileSync(join(out, "jpg", `${device}-${theme}-spawn.jpg`), Buffer.from(g.data, "base64"));
        // Small copies to carry out of a sandbox: the roles with the heading over them at CSS size, the whole screen at half.
        const team = await app.run(`(() => { const r = document.querySelector('.np-team').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
        const pad = 12;
        const clip = { x: Math.max(0, team[0] - pad), y: Math.max(0, team[1] - pad), width: Math.min(width, team[2] + 2 * pad), height: Math.min(height, team[3] + 2 * pad), scale: 0.5 };
        for (const [name, c, q] of [["team", clip, 70], ["full", { x: 0, y: 0, width, height, scale: 0.25 }, 55]]) {
          const s = await app.send("Page.captureScreenshot", { format: "jpeg", quality: q, clip: c, captureBeyondViewport: false });
          writeFileSync(join(out, "small", `${device}-${theme}-${name}.jpg`), Buffer.from(s.data, "base64"));
        }
        notes.push(`${what} rest ${JSON.stringify(rest)}`, `${what} spawn ${JSON.stringify(mid)}`);
        for (const [i, m] of mid.entries()) {
          const who = `${what} ${m.role} (${m.harness ? "harness" : "bare"}, Window ${m.win})`;
          check(`${who}: spawn playing`, m.clip === "spawn", m);
          check(`${who}: headroom on mid-spawn`, m.jump && m.h === rest[i].nominal + Math.round(rest[i].nominal * 0.5), m);
          check(`${who}: nothing in the canvas's top rows (no head, hat or halo cut)`, m.topAlpha === 0, m);
          check(`${who}: pointers let through the sky (nobody clicked)`, m.pass, m);
        }
        await app.run(`window.__slow(1)`);
        await app.until(`${PALS}.every((cv) => __pillStage.pose(cv).clip === 'idle' && !cv.parentElement.classList.contains('pps-jump'))`, 60_000);
        const back = await app.run(LOOK);
        for (const [i, b] of back.entries()) check(`${what} ${b.role}: back to its own picture after`, !b.jump && !b.pass && b.h === rest[i].h, b);
      } catch (e) {
        checks.push(`FAIL ${what}: ${String(e.message ?? e).slice(0, 400)}`);
        await app.shot(join(out, `${device}-${theme}-error.png`)).catch(() => {});
      }
      // The Assistant's first visit: its pal's spawn at its highest, inside the welcome pane's top edge. Bare (no
      // model set: Window A) and wearing its model's harness (Window B, under its Crown Halo).
      for (const harness of [null, "claude-code"]) {
        const wa = `${what} assistant ${harness ?? "bare"}`;
        const tag = `${device}-${theme}-assistant${harness ? "-harness" : ""}`;
        try {
          await app.run(`window.__slow(1), true`);
          await app.until(`!!__pill.assistant`, 30_000);
          await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
          await app.run(`__pill.assistant.fixture(${JSON.stringify({ firstTime: true, unnamed: true, ...(harness ? { harness } : {}) })})`);
          await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "requests" } })`);
          const ST = `document.querySelector('.asx .awel .awel-pal .pps')`;
          await app.until(`${ST}?.dataset.pal === 'live' && (() => { const p = __pillStage.pose(${ST}.querySelector('canvas.pps-cv')); return p && p.frames > 1 && p.clip === 'idle' && p.win === ${JSON.stringify(harness ? "B" : "A")} && !${ST}.classList.contains('pps-jump'); })()`, 60_000);
          await wait(600);
          const phone = await app.run(`document.querySelector('.asx').classList.contains('aphn')`);
          const pk = await app.run(AWEL_PEAK);
          await app.shot(join(out, `${tag}-spawn.png`));
          const r = await app.run(`(() => { const b = document.querySelector('.asx .awel').getBoundingClientRect(); return [b.left, b.top, b.width, Math.min(b.height, 420)]; })()`);
          for (const [name, c, q] of [
            ["", { x: Math.max(0, r[0]), y: Math.max(0, r[1] - 24), width: Math.min(width, r[2]), height: Math.min(height, r[3] + 24), scale: 0.5 }, 70],
            ["-full", { x: 0, y: 0, width, height, scale: 0.25 }, 55],
          ]) {
            const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: q, clip: c, captureBeyondViewport: false });
            writeFileSync(join(out, "small", `${tag}${name}.jpg`), Buffer.from(g.data, "base64"));
          }
          notes.push(`${wa} peak ${JSON.stringify({ phone, ...pk })}`);
          check(`${wa}: the phone layout only on the phone`, phone === (device === "phone"), { phone });
          check(`${wa}: caught mid-spawn, past its highest frame`, pk.clip === "spawn" && !pk.timeout && !pk.over, pk);
          check(`${wa}: the pal's top inside the pane's top edge (${Number(pk.room).toFixed(1)}px to spare)`, pk.room > 0 && pk.scrollTop === 0, pk);
          check(`${wa}: headroom on and pointers let through mid-spawn`, pk.jump && pk.pass, pk);
          await app.run(`window.__slow(1), true`);
          await app.until(`(() => { const st = ${ST}; return __pillStage.pose(st.querySelector('canvas.pps-cv')).clip === 'idle' && !st.classList.contains('pps-jump') && !st.classList.contains('pps-pass'); })()`, 60_000);
        } catch (e) {
          checks.push(`FAIL ${wa}: ${String(e.message ?? e).slice(0, 400)}`);
          await app.shot(join(out, `${tag}-error.png`)).catch(() => {});
        }
      }
    }
  } finally {
    await app.close();
  }
}

const fails = checks.filter((c) => c.startsWith("FAIL"));
writeFileSync(join(out, "notes.txt"), [...fails, ...checks.filter((c) => c.startsWith("PASS")), "", ...notes].join("\n") + "\n");
console.log(`${checks.length - fails.length} pass, ${fails.length} fail → ${out}`);
process.exitCode = fails.length ? 1 : 0;
