// The guide's first screen under Set up Pill: `Have an agent do it`, and the quiet last line (`Already have Pill on another
// device? Connect`). On a phone's width each is 44 tall to a mouse as to a finger, the line starts where the button over it
// ends (neither takes the other's press), its words 12 under that, and all of it is on the screen as it opens, on a short
// phone and the smallest too, in every language, with nothing to scroll. Wider, a mouse has the line itself and a finger its 44.
// A phone itself never has the line (offered.ts: it is for the computer Pill runs on): held to the same without it, its last
// button 8 off the screen's foot, and its words the size they were while Android's keyboard makes the page short.
//
// Measured in the running app on a real hub. SHOTS=<folder> takes pictures too, dark and light, and writes what was
// measured (welcome-measures.json); DIST=<build> serves another build; BEFORE=1 measures without holding it to anything.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { test } from "node:test";
import assert from "node:assert/strict";
import { cmd, openApp } from "./browser.mjs";

const J = JSON.stringify;
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const BEFORE = !!process.env.BEFORE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const LANGS = { en: "en", "zh-CN": "zh-Hans", "zh-TW": "zh-Hant" };
const VIEWS = [
  { view: "phone-mouse", width: 390, height: 844, tall: 44, shot: true },
  { view: "phone-finger", width: 390, height: 844, finger: true, tall: 44, shot: true },
  { view: "short-phone-mouse", width: 375, height: 667, tall: 44, shot: true },
  { view: "short-phone-finger", width: 375, height: 667, finger: true, tall: 44, shot: true },
  { view: "smallest-phone-mouse", width: 320, height: 568, tall: 44, shot: true },
  { view: "smallest-phone-finger", width: 320, height: 568, finger: true, tall: 44, shot: true },
  { view: "small-phone-mouse", width: 360, height: 640, tall: 44, shot: true },
  { view: "small-phone-finger", width: 360, height: 640, finger: true, tall: 44, shot: true },
  { view: "low-phone-mouse", width: 390, height: 720, tall: 44, shot: true },
  { view: "low-phone-finger", width: 390, height: 720, finger: true, tall: 44, shot: true },
  { view: "widest-phone-mouse", width: 699, height: 900, tall: 44 },
  { view: "narrowest-tablet-mouse", width: 700, height: 900, tall: 20 },
  { view: "tablet-finger", width: 834, height: 1194, finger: true, tall: 44, shot: true },
  { view: "desktop-mouse", width: 1440, height: 900, tall: 20, shot: true },
  { view: "desktop-finger", width: 1366, height: 1024, finger: true, tall: 44 },
];

const MEASURE = `(() => {
  const r1 = (n) => Math.round(n * 10) / 10, e = document.querySelector('.ofl .ofl-have'), b = e.getBoundingClientRect();
  const g = document.createRange(); g.selectNodeContents(e);
  const words = g.getBoundingClientRect(), over = [...document.querySelectorAll('.ofl-pane.big > .ofl-acts .onb-btn')].map((x) => x.getBoundingClientRect()).reduce((a, x) => (x.bottom > a.bottom ? x : a));
  const at = (y) => document.elementFromPoint(b.left + b.width / 2, y), on = (y) => { const x = at(y); return x === e || e.contains(x); };
  const main = document.querySelector('.ofl-main'), pri = document.querySelector('.ofl-pane.big > .ofl-acts .onb-btn.pri').getBoundingClientRect(), q = document.querySelector('.ofl-pane.big > .ofl-acts .onb-btn.q').getBoundingClientRect();
  return { agent: r1(q.height), agentFromFirst: r1(q.top - pri.bottom), first: r1(pri.height), tall: r1(b.height), line: r1(parseFloat(getComputedStyle(e).lineHeight)), fromButton: r1(b.top - over.bottom), wordsFromButton: r1(b.top + parseFloat(getComputedStyle(e).paddingTop) - over.bottom), foot: r1(innerHeight - b.bottom), wide: r1(b.width), pastSides: r1(Math.max(0, -b.left, b.right - innerWidth)), scrolls: main.scrollHeight - main.clientHeight, room: r1(document.querySelector('.ofl-room').getBoundingClientRect().height), pressed: [on(b.top + 1), on(b.bottom - 1)], words: r1(words.width) };
})()`;

/** The same with no line: what a phone has. Its last button is what has to be on the screen. */
const NO_LINE = `(() => {
  const r1 = (n) => Math.round(n * 10) / 10, box = (s) => document.querySelector(s).getBoundingClientRect(), css = (s, p) => r1(parseFloat(getComputedStyle(document.querySelector(s))[p]));
  const main = document.querySelector('.ofl-main'), pri = box('.ofl-pane.big > .ofl-acts .onb-btn.pri'), q = box('.ofl-pane.big > .ofl-acts .onb-btn.q');
  return { first: r1(pri.height), agentFromFirst: r1(q.top - pri.bottom), agent: r1(q.height), foot: r1(innerHeight - q.bottom), pastSides: r1(Math.max(0, -q.left, q.right - innerWidth)), scrolls: main.scrollHeight - main.clientHeight, room: r1(box('.ofl-room').height), heading: css('.ofl-h', 'fontSize'), lede: css('.ofl-lede', 'marginTop'), field: css('.ofl-cp', 'marginTop'), keys: document.documentElement.hasAttribute('data-u-kb'), line: !!document.querySelector('.ofl-have') };
})()`;

/** Every phone between: as wide and as tall as they come. */
const WIDTHS = [320, 344, 360, 375, 390, 412, 430];
const HEIGHTS = [568, 600, 601, 640, 667, 700, 701, 720, 740, 760, 789, 800, 844];

/** The app on a hub of its own that offers these. */
async function start(features, signal) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features, PILL_HUB_TAILSCALE_URL: "off" });
  return openApp({ bare: true, hover: true, quiet: true, webgl: !!SHOTS, dist: process.env.DIST ?? "", signal }).finally(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
}
let loads = 0;
/** The welcome, just opened on this screen, once `ready` is on it and its words are in their places. */
async function openWelcome(app, v, mode, forced, ready) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: !!v.finger && v.width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  const [hover, pointer] = v.finger ? ["none", "coarse"] : ["hover", "fine"];
  await app.send("Emulation.setEmulatedMedia", { features: [["hover", hover], ["any-hover", hover], ["pointer", pointer], ["any-pointer", pointer], ["forced-colors", forced ? "active" : "none"]].map(([name, value]) => ({ name, value })) });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&load=${++loads}#/` });
  await app.until(`new URLSearchParams(location.search).get('load') === '${loads}' && typeof __pill !== 'undefined' && !!__pill.onboarding && document.documentElement.dataset.mode === ${J(mode)}`, 60_000);
  await app.run(`(__pill.onboarding.open('welcome'), true)`);
  await app.until(`!!document.querySelector(${J(ready)})`, 40_000);
  await app.run(`document.fonts.ready.then(() => true)`);
  // Its words come in by turns, each rising to its place.
  if (SHOTS) await app.until(`!!document.querySelector('.ofl-cv[data-on], .ofl-flat')`, 20_000).catch(() => {});
  await sleep(SHOTS ? 3500 : 1500);
  assert.equal(await app.run(`matchMedia('(pointer: ${pointer})').matches && innerWidth === ${v.width}`), true, `${v.view}: the pointer and the width asked for`);
}
async function speak(app, lang) {
  cmd(app.hub, "member.set_ui_prefs", { locale: lang });
  await app.until(`document.documentElement.lang === ${J(LANGS[lang])}`, 60_000);
}
/** The open page made this size, and `measure` once it is laid out. */
async function sized(app, width, height, measure) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
  await app.until(`innerWidth === ${width} && innerHeight === ${height}`, 5_000);
  return app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(${measure}))))`);
}
const picture = async (app, name) => writeFileSync(join(SHOTS, `welcome-${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));

const measures = {};
test("the welcome's two quiet ways on: 44 each on a phone's width to a mouse as to a finger, apart, on the screen", { timeout: SHOTS ? 3_600_000 : 900_000 }, async (t) => {
  const app = await start("none,capsules,onboarding_flow,onboarding_join,i18n_chinese", t.signal);
  const open = (v, mode, forced) => openWelcome(app, v, mode, forced, ".ofl .ofl-have");
  const hold = (v, m, tag) => {
    if (BEFORE) return;
    assert.equal(m.tall, v.tall, `${tag}: ${J(m)}`);
    assert.ok(m.fromButton >= 0 && m.pressed.every(Boolean), `${tag}: its own from edge to edge, and over no button: ${J(m)}`);
    assert.ok(m.foot >= 0 && m.pastSides === 0, `${tag}: all of it on the screen: ${J(m)}`);
    if (v.width < 700) assert.deepEqual([m.first, m.agentFromFirst, m.agent, m.wordsFromButton, m.scrolls], [52, 6, 44, 12, 0], `${tag}: Set up Pill, 6, Have an agent do it at 44, the line's words 12 under it, and nothing to scroll: ${J(m)}`);
    else assert.equal(m.agent, 48, `${tag}: ${J(m)}`);
  };
  const shoot = (name) => picture(app, name);
  try {
    await app.until("localStorage.getItem('pill.locale.enabled') === '1'", 30_000);
    for (const lang of Object.keys(LANGS)) {
      await speak(app, lang);
      for (const v of VIEWS) {
        for (const mode of SHOTS && v.shot && lang !== "zh-TW" ? ["ink", "paper"] : ["ink"]) {
          await open(v, mode, false);
          const tag = `${v.view} ${lang}`, m = (measures[tag] = await app.run(MEASURE));
          if (SHOTS && v.shot && lang !== "zh-TW") await shoot(`${v.view}-${lang}-${mode === "ink" ? "dark" : "light"}`);
          hold(v, m, tag);
        }
      }
    }
    // Every phone between: as wide and as tall as they come, nothing to scroll and the line whole.
    for (const lang of SHOTS ? [] : Object.keys(LANGS)) {
      await speak(app, lang);
      await open(VIEWS[1], "ink", false);
      const over = [];
      for (const width of WIDTHS) for (const height of HEIGHTS) {
        const m = await sized(app, width, height, MEASURE);
        if (m.scrolls !== 0 || m.foot < 0 || m.pastSides !== 0) over.push({ width, height, scrolls: m.scrolls, foot: m.foot, room: m.room });
      }
      measures[`between ${lang}`] = over;
      if (!BEFORE) assert.deepEqual(over, [], `${lang}: a phone it does not fit`);
    }
    // Side by side, a phone's width is the same to a mouse as to a finger.
    if (!BEFORE) for (const lang of Object.keys(LANGS)) for (const p of ["phone", "short-phone", "smallest-phone", "small-phone", "low-phone"]) assert.deepEqual(measures[`${p}-mouse ${lang}`], measures[`${p}-finger ${lang}`], `${p} ${lang}: a mouse's and a finger's`);
    // Windows' High Contrast changes its colours alone.
    for (const v of VIEWS.slice(0, 2)) {
      await open(v, "ink", true);
      const tag = `${v.view} zh-TW, high contrast`;
      hold(v, (measures[tag] = await app.run(MEASURE)), tag);
    }
  } catch (e) {
    if (SHOTS) await shoot("failed").catch(() => {});
    throw e;
  } finally {
    if (SHOTS) writeFileSync(join(SHOTS, "welcome-measures.json"), J(measures, null, 1));
    await app.close();
  }
});

const bare = {};
test("the welcome as a phone has it, with no line: its last button 8 off the foot and nothing to scroll, and its words as large with the keyboard up", { timeout: 900_000 }, async (t) => {
  const app = await start("none,capsules,onboarding_flow,i18n_chinese", t.signal);
  const LAST = ".ofl-pane.big > .ofl-acts .onb-btn.q";
  const phone = { view: "no-line", width: 320, height: 568, finger: true };
  try {
    await app.until("localStorage.getItem('pill.locale.enabled') === '1'", 30_000);
    for (const lang of Object.keys(LANGS)) {
      await speak(app, lang);
      for (const mode of SHOTS && lang !== "zh-TW" ? ["paper", "ink"] : ["ink"]) {
        await openWelcome(app, phone, mode, false, LAST);
        if (SHOTS && lang !== "zh-TW") await picture(app, `no-line-320x568-${lang}-${mode === "ink" ? "dark" : "light"}`);
      }
      // With pictures the capsules are drawn, seconds of work a size: then the size pictured alone.
      const over = [];
      for (const width of SHOTS ? [phone.width] : WIDTHS) for (const height of SHOTS ? [phone.height] : HEIGHTS) {
        const m = (bare[`no line ${width}x${height} ${lang}`] = await sized(app, width, height, NO_LINE));
        assert.deepEqual([m.line, m.keys], [false, false], `${width}x${height} ${lang}: no line, and no keyboard: ${J(m)}`);
        if (J([m.first, m.agentFromFirst, m.agent, m.foot, m.pastSides, m.scrolls]) !== J([52, 6, 44, 8, 0, 0])) over.push({ width, height, ...m });
      }
      if (!BEFORE) assert.deepEqual(over, [], `${lang}: a phone it does not fit`);
    }
    // Android's keyboard shortens the page itself (public/boot-guard.js), an ordinary phone's to less than the smallest is
    // tall: nothing said there gets smaller as a finger goes to the field.
    await speak(app, "en");
    await openWelcome(app, { view: "keyboard", width: 412, height: 915, finger: true }, "ink", false, LAST);
    const rest = (bare["keyboard: at rest 412x915"] = await app.run(NO_LINE));
    await app.run(`(document.querySelector('.ofl-cp > input').focus(), true)`);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 412, height: 500, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerHeight === 500 && document.documentElement.hasAttribute('data-u-kb')`, 10_000);
    const up = (bare["keyboard: up 412x500"] = await sized(app, 412, 500, NO_LINE));
    // The same page as short with no keyboard is a small phone's: its heading is the smaller one.
    await app.run(`(document.activeElement.blur(), true)`);
    await sized(app, 412, 915, "true");
    await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 10_000);
    const short = (bare["no keyboard 412x568"] = await sized(app, 412, 568, NO_LINE));
    if (!BEFORE) {
      assert.deepEqual([rest.heading, up.heading, short.heading], [53.6, 53.6, 44], `the heading at rest, with the keyboard up, and on a phone as short: ${J({ rest, up, short })}`);
      assert.deepEqual([up.keys, up.lede, up.field, up.room, short.keys], [true, rest.lede, 14, 148, false], `what the keyboard's own rules say is what holds: ${J({ rest, up, short })}`);
    }
  } catch (e) {
    if (SHOTS) await picture(app, "no-line-failed").catch(() => {});
    throw e;
  } finally {
    if (SHOTS) writeFileSync(join(SHOTS, "welcome-no-line-measures.json"), J(bare, null, 1));
    await app.close();
  }
});
