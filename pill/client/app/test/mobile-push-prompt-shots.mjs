// Pictures for the look by eye of the one offer to turn on notifications, on the running app over Home: on a phone
// (390x844) and a tablet (834x1194), a finger on each, in Dark and Light. Then (`stress-*`) right to left, over a phone's
// home indicator and on its side. Every measure is said (`facts-<view>.json`); one that misses exits 1. Not a test of the
// suite.
// CHROME=… node test/mobile-push-prompt-shots.mjs <folder> [phone|tablet]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const out = resolve(process.argv[2] ?? "shots");
const only = process.argv[3];
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const facts = [];
const misses = [];
const hold = (at, what, ok, got) => {
  facts.push({ at, what, ok: !!ok, got });
  if (!ok) misses.push(`${at}: ${what} ${J(got)}`);
  console.log(`${ok ? "ok  " : "MISS"} ${at}: ${what} ${J(got)}`);
};
const SHEET = `(() => {
  const s = document.querySelector('.u-sheet.mpp'), c = getComputedStyle(s), r = s.getBoundingClientRect();
  const box = (e) => e.getBoundingClientRect();
  const over = [...s.querySelectorAll('*')].filter((e) => { const b = box(e); return b.width && (b.right > r.right + 0.5 || b.left < r.left - 0.5); }).map((e) => e.className || e.tagName);
  const all = [...s.querySelectorAll('.u-sheet-f button')];
  const btns = all.map((b) => { const x = box(b), k = getComputedStyle(b); return { t: b.textContent.trim(), w: Math.round(x.width), h: Math.round(x.height), painted: Math.round(x.height - (k.backgroundClip === 'padding-box' ? parseFloat(k.borderTopWidth) * 2 : 0)), radius: parseFloat(k.borderTopLeftRadius), shadow: k.boxShadow, cut: b.scrollWidth > b.clientWidth + 1 }; });
  // The line's own rows as drawn: how wide each is.
  const words = document.createRange(); words.selectNodeContents(s.querySelector('#mpp-why'));
  const rows = Object.values([...words.getClientRects()].reduce((at, q) => ({ ...at, [Math.round(q.top)]: (at[Math.round(q.top)] ?? 0) + q.width }), {})).map(Math.round);
  const h = box(s.querySelector('h2')), p = box(s.querySelector('#mpp-why')), body = s.querySelector('.u-sheet-b');
  return { shadow: c.boxShadow, border: c.borderTopWidth, radius: parseFloat(c.borderTopLeftRadius), rows, foot: Math.round(innerHeight - r.bottom), wide: Math.round(r.width), tall: Math.round(r.height), over, btns,
    title: Math.round(p.top - h.bottom), gap: Math.round(Math.min(...all.map((b) => box(b).top)) - p.bottom), aligned: Math.abs(h.left - p.left) < 1, scrolls: body.scrollHeight > body.clientHeight + 1,
    seen: all.every((b) => box(b).top >= 0 && box(b).bottom <= innerHeight) && r.top >= 0 };
})()`;

for (const [view, width, height] of [["phone", 390, 844], ["tablet", 834, 1194]]) {
  if (only && only !== view) continue;
  const app = await openApp({ width, height, quiet: true });
  const shoot = async (name) => {
    await wait(500);
    const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  };
  const show = async (on) => {
    await app.run(`(__pill.showMobilePushPrompt(${on}), true)`);
    await app.until(`${on ? "!!" : "!"}document.querySelector('.u-sheet.mpp .mpp-go')`, 5_000);
    await wait(500);
  };
  const check = async (at, s) => {
    hold(at, "nothing past its edges, nothing cut, nothing to scroll", !s.over.length && !s.scrolls && s.seen && !s.btns.some((b) => b.cut), s);
    hold(at, "full pills a finger can press, no outline", s.btns.length === 2 && s.btns.every((b) => b.h >= 44 && b.radius >= b.painted / 2 && b.shadow === "none"), s.btns);
  };
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    for (const [mode, look] of [["ink", "dark"], ["paper", "light"]]) {
      const at = `${view}-${look}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      await wait(800);
      hold(at, "a finger", await app.run(`matchMedia('(pointer: coarse)').matches`), true);
      await show(true);
      const s = await app.run(SHEET);
      await check(at, s);
      hold(at, "no outline, no shadow, soft corners", s.shadow === "none" && s.border === "0px" && s.radius >= 16, [s.shadow, s.border, s.radius]);
      hold(at, "one rhythm: title, line, buttons, on one edge", s.aligned && s.title >= 4 && s.title <= 12 && s.gap >= 12 && s.gap <= 24 && s.tall <= 240, [s.title, s.gap, s.tall]);
      if (view === "phone") hold(at, "stands on the foot", s.foot === 0 && s.wide === width, [s.foot, s.wide]);
      else hold(at, "compact on a tablet", s.wide === 336, s.wide);
      hold(at, "its line on one row on a phone; on a tablet no word left alone on the last", view === "phone" ? s.rows.length === 1 : s.rows.length === 1 || (s.rows.length === 2 && s.rows[1] >= s.rows[0] / 2), s.rows);
      await shoot(`push-prompt-${at}`);
      await show(false);
    }
    const stress = async (name, before, after) => {
      await app.run(`(${before}, true)`);
      await show(true);
      await check(`${view}-${name}`, await app.run(SHEET));
      await shoot(`stress-${name}-${view}`);
      await show(false);
      await app.run(`(${after}, true)`);
    };
    await stress("rtl", `document.documentElement.dir = 'rtl'`, `document.documentElement.dir = ''`);
    if (view === "phone") {
      await stress("indicator", `document.documentElement.style.setProperty('--u-safe-b', '34px')`, `document.documentElement.style.removeProperty('--u-safe-b')`);
      await app.send("Emulation.setDeviceMetricsOverride", { width: 844, height: 390, deviceScaleFactor: 0, mobile: true });
      await wait(500);
      await stress("sideways", "0", "0");
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, `facts-${only ?? "all"}.json`), J({ facts, misses }, null, 1));
if (misses.length) {
  console.log(`\n${misses.length} missed:\n${misses.join("\n")}`);
  process.exit(1);
}
