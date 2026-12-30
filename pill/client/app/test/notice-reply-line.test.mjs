// The reply line in a notice's foot, one line while empty however long the name it is to, in Chrome and in WebKit, the
// engine of an iPhone, an iPad and Safari (itm_01MB1EW61ND0RVHZYFRM0N7VQP). WebKit wraps a textarea's own placeholder and
// cuts none with an ellipsis: on an iPad "Reply to" and a long thread's name stood on two lines, the second sliced by the
// foot. Measured in the real app on the demo hub, on Notice Focus and in the plain notice's sheet, on a desktop, an iPad
// both ways, and a phone both ways:
//
//   - empty: one line, whole from top to foot, cut with an ellipsis where it is longer than its field, never under the mic,
//     the field's own placeholder there for a screen reader and unseen; right to left (cut at the name's end, never at
//     "Reply to") and at the largest text too;
//   - written in: the words alone, the field growing to 160px and no more; emptied, or sent, the line as it was;
//   - pasted into while empty: the very words copied, their blank lines, indents and double spaces with them;
//   - the mic and Send on the middle of its last line, and each action's words inside its button, at the largest text too;
//   - spoken into: the bar alone; Escape leaves the line, its words kept.
//
//   CHROME=… PLAYWRIGHT_DIR=<folder with node_modules/playwright and its WebKit> node --test test/notice-reply-line.test.mjs
//
// Without PLAYWRIGHT_DIR the WebKit half is skipped, and says so. `NOTICE_REPLY_SHOTS=<folder>` keeps pictures of each,
// Dark and Light; `NOTICE_REPLY_DIST=<built app>` measures another build.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const HUB = resolve(here, "../../../target/release/pill-hub");
const DIST = process.env.NOTICE_REPLY_DIST ? resolve(process.env.NOTICE_REPLY_DIST) : resolve(here, "../dist");
const skip = (!process.env.CHROME && "CHROME is not set") || (!existsSync(HUB) && "no pill-hub build") || (!existsSync(DIST) && "no build");
const shots = process.env.NOTICE_REPLY_SHOTS ? resolve(process.env.NOTICE_REPLY_SHOTS) : null;

const TO = "User Persona Simulations (5x gpt-6.3-astra Isolated Live E2E)";
const WORDS = `Reply to ${TO}`;
/** Three lines, each short enough for a phone: none wraps. */
const LINES = "Run it again on Friday.\nKeep the same five personas.\nSend me the two that failed.";

/** Copied and pasted into the empty field: what a field that folds its spaces would change. */
const PASTES = ["Looks good.\n\nRun it again on Friday.", "Run:\n    cargo test  --all"];

/** `plain` and `file`: where each notice's reply line stands there, Notice Focus or the sheet. */
const VIEWS = [
  { name: "desktop", width: 1440, height: 900, plain: "focus", file: "focus" },
  { name: "desktop-1200", width: 1200, height: 900, plain: "sheet", file: "focus" },
  { name: "ipad-landscape", width: 1376, height: 1032, finger: true, plain: "focus", file: "focus" },
  { name: "tablet", width: 834, height: 1194, finger: true, plain: "sheet", file: "focus" },
  { name: "phone", width: 390, height: 844, finger: true, plain: "sheet", file: "focus" },
  { name: "phone-landscape", width: 844, height: 390, finger: true, plain: "sheet", file: "focus" },
];

const HOST = { focus: ".main.akv[data-notice] .akn-bar", sheet: ".u-sheet.mbi-sheet .u-sheet-f" };
const LINE = `[...document.querySelectorAll('.nc-line')].find((e) => e.getClientRects().length)`;

/** In the page: the reply line as drawn. */
const READ = `(() => {
  const line = ${LINE}, lt = line.querySelector('.nc-lt'), ph = line.querySelector('.nc-ph');
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; };
  const seen = (e) => !!e && e.getClientRects().length > 0;
  const words = (() => { if (!seen(ph)) return null; const g = document.createRange(); g.selectNodeContents(ph); return [...g.getClientRects()].filter((r) => r.width > 0).map((r) => ({ l: r.left, r: r.right, t: r.top, b: r.bottom })); })();
  // Its first and last letters: where it starts, and where it would end were it not cut.
  const letter = (i) => { const n = [...ph.childNodes].find((x) => x.nodeType === 3 && x.data.trim()), at = i < 0 ? n.data.trimEnd().length - 1 : n.data.search(/\\S/), g = document.createRange(); g.setStart(n, at); g.setEnd(n, at + 1); const r = g.getBoundingClientRect(); return { l: r.left, r: r.right }; };
  const css = getComputedStyle(lt), host = Object.values(${J(HOST)}).map((sel) => line.closest(sel)).find(Boolean);
  const label = (b) => { const g = document.createRange(); g.selectNodeContents(b); const r = g.getBoundingClientRect(); return { l: r.left, r: r.right }; };
  return {
    // The middle of the field's last line as laid out, and how many lines its height holds.
    last: { mid: lt.getBoundingClientRect().bottom - parseFloat(css.paddingBottom) - parseFloat(css.lineHeight) / 2, lines: (lt.clientHeight - parseFloat(css.paddingTop) - parseFloat(css.paddingBottom)) / parseFloat(css.lineHeight) },
    mic: seen(line.querySelector('.nc-mic')) ? box(line.querySelector('.nc-mic')) : null, go: seen(line.querySelector('.nc-go')) ? box(line.querySelector('.nc-go')) : null,
    acts: [...(host?.querySelectorAll('.btn, .u-btn') ?? [])].filter((b) => !line.contains(b) && seen(b)).map((b) => ({ said: b.textContent.trim(), ...box(b), label: label(b) })),
    host: Object.entries(${J(HOST)}).find(([, sel]) => line.closest(sel))?.[0] ?? null,
    finger: matchMedia('(pointer: coarse)').matches, rtl: getComputedStyle(line).direction === 'rtl', grows: CSS.supports('field-sizing', 'content'),
    line: box(line), field: { ...box(lt), scroll: lt.scrollHeight, client: lt.clientHeight, value: lt.value, shown: lt.placeholder, said: lt.getAttribute('aria-label') },
    ph: seen(ph) ? { ...box(ph), said: ph.textContent.trim(), hidden: ph.getAttribute('aria-hidden'), cut: Math.max(...words.map((r) => r.r)) - Math.min(...words.map((r) => r.l)) > ph.clientWidth + 0.5, over: getComputedStyle(ph).textOverflow, first: letter(0), last: letter(-1), lines: new Set(words.map((r) => Math.round(r.t))).size, top: Math.min(...words.map((r) => r.t)), foot: Math.max(...words.map((r) => r.b)) } : null,
    buttons: [...line.querySelectorAll('.nc-l button')].filter(seen).map(box),
    wide: document.documentElement.scrollWidth - document.documentElement.clientWidth,
  };
})()`;

/** What is wrong with the empty line, each said. `most`: as tall as it may be, at the default size of text. */
function faults(at, m, { most = null } = {}) {
  const bad = [];
  const say = (x) => bad.push(`${at}: ${x}`);
  if (m.field.value !== "" || m.field.shown !== WORDS || m.field.said !== WORDS) say(`the field is not the empty one to its thread: ${J(m.field)}`);
  if (most && m.line.h > most) say(`${m.line.h.toFixed(1)}px tall, over one line's ${most}`);
  if (m.field.scroll > m.field.client + 1) say(`the field holds ${m.field.scroll}px in ${m.field.client}`);
  if (m.wide > 0) say(`the page is ${m.wide}px too wide`);
  if (!m.ph) return say("its words are not drawn on one line of their own"), bad;
  if (m.ph.said !== WORDS || m.ph.hidden !== "true") say(`it says ${J(m.ph.said)}, aria-hidden ${m.ph.hidden}`);
  if (m.ph.lines !== 1) say(`its words stand on ${m.ph.lines} lines`);
  if (m.ph.over !== "ellipsis") say("cut with no ellipsis");
  if (m.ph.first.l < m.ph.l || m.ph.first.r > m.ph.r) say(`its first letter is cut: ${J(m.ph.first)} in ${J([m.ph.l, m.ph.r])}`);
  if (!m.ph.cut && Math.abs(m.rtl ? m.field.r - m.ph.last.r - 14 : m.ph.first.l - m.field.l - 14) > 2) say(`whole, it does not stand on its start edge: ${J([m.ph.first, m.ph.last])} in ${J([m.field.l, m.field.r])}`);
  if (m.ph.top < m.field.t - 0.5 || m.ph.foot > m.field.b + 0.5) say(`its words (${m.ph.top.toFixed(1)} to ${m.ph.foot.toFixed(1)}) are cut by the field (${m.field.t.toFixed(1)} to ${m.field.b.toFixed(1)})`);
  const [left, right] = m.rtl ? [4, 14] : [14, 4];
  if ([m.ph.l - m.field.l - left, m.field.r - m.ph.r - right, m.ph.t - m.field.t, m.ph.b - m.field.b].some((d) => Math.abs(d) > 0.5)) say(`its words are not over the field: ${J([m.ph, m.field])}`);
  if (!m.buttons.length || m.buttons.some((b) => b.l < m.ph.r - 0.5 && b.r > m.ph.l + 0.5)) say(`a button stands over it: ${J([m.ph, m.buttons])}`);
  return bad;
}

/** What is off beside the words: the mic and Send within 1px of their last line's middle, each action's words inside its button. */
function beside(at, m, lines) {
  const bad = [];
  const mid = m.ph ? (m.ph.top + m.ph.foot) / 2 : m.last.mid;
  if (Math.abs(m.last.lines - lines) > 0.05) bad.push(`${at}: ${m.last.lines.toFixed(2)} lines tall, not ${lines}`);
  if (!m.mic) bad.push(`${at}: no mic`);
  if (!!m.go !== !m.ph) bad.push(`${at}: Send is ${m.go ? "" : "not "}there`);
  for (const [name, b] of [["the mic", m.mic], ["Send", m.go]])
    if (b && Math.abs((b.t + b.b) / 2 - mid) > 1) bad.push(`${at}: ${name} stands ${((b.t + b.b) / 2 - mid).toFixed(2)}px under the middle of its last line`);
  if (!m.acts.length) bad.push(`${at}: no action in the foot`);
  for (const b of m.acts) if (b.label.l < b.l || b.label.r > b.r) bad.push(`${at}: ${J(b.said)} (${(b.label.r - b.label.l).toFixed(1)}px) runs out of its button (${b.w.toFixed(1)}px)`);
  return bad;
}

let app = null;
let project = "";
const notices = {};
const stop = new AbortController();
before(async () => {
  if (skip) return;
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_HUB_BIN = HUB;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "redpill" });
  const { openApp } = await import("./browser.mjs");
  const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
  const { madeId } = await import("./asks-interactive-world.mjs");
  try {
    app = await openApp({ quiet: true, room: 64, signal: stop.signal, ...(process.env.NOTICE_REPLY_DIST ? { dist: DIST } : {}) });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  project = madeId(cmd(app.hub, "project.create", { name: "Atlas Store" }));
  const thread = madeId(cmd(app.hub, "thread.create", { project, title: TO, harness: "claude-code" }));
  const post = (key, text) => {
    cmd(app.hub, "notice.post", { project, thread, text, key }, thread);
    return rows(app.hub, "notice").find((n) => n.text === text).id;
  };
  notices.file = post("reply-file", "The five personas' report is ready\n\nThree finished the checkout. Two stopped at the address form.");
  const file = registerKept(app.hub, { project, thread, name: "Persona report.md", mime: "text/markdown", bytes: Buffer.from("# Persona report\n\nThree of five finished the checkout.\n\n## What stopped the others\n\nThe address form asked for a county, and neither had one to give.\n") });
  cmd(app.hub, "deliverable.pin", { notice: notices.file, deliverables: [{ deliverable: file }] }, thread);
  notices.plain = post("reply-plain", "All five personas ran overnight\n\nThree finished the checkout and two stopped at the address form. Nothing was charged, and the test store is as it was.");
  if (shots) mkdirSync(shots, { recursive: true });
});
after(async () => {
  await app?.close();
  stop.abort();
});

async function launch(engine) {
  if (engine === "webkit") return createRequire(join(resolve(process.env.PLAYWRIGHT_DIR), "package.json"))("playwright").webkit.launch();
  const { chromeExecutable } = await import("./playwright-launch.mjs");
  const { chromium } = await import("playwright-core");
  return chromium.launch({ args: ["--no-sandbox"], executablePath: chromeExecutable() });
}

const laid = (page) => page.evaluate(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => r(true), 80)))))`);
const until = (page, expr, ms = 20_000) => page.waitForFunction(expr, null, { timeout: ms, polling: 100 });

/** The notice opened as its member opens it: pressed in the Inbox's list. */
async function openNotice(page, id, mode) {
  await page.goto("about:blank");
  await page.goto(`http://127.0.0.1:${app.port}/?mode=${mode}`);
  await until(page, `typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp === true`, 40_000);
  await page.evaluate(`(__pill.go(${J({ project, screen: { kind: "needs" } })}), true)`);
  await until(page, `!!document.querySelector(':is(.main.akn,.main.mbi) li, .main.mbi #mbi-tab-notices')`);
  await page.evaluate(`(document.querySelector('.main.mbi #mbi-tab-notices')?.click(), true)`);
  const face = `document.querySelector(${J(`:is(.main.akn,.main.mbi) li[data-notice-id="${id}"] > :is(.ar,.mbi-face,.akno-face)`)})`;
  await until(page, `!!${face}`);
  await page.evaluate(`(${face}.click(), true)`);
  await until(page, `!!${LINE}`);
  await page.evaluate(`Promise.all(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished.catch(() => {}))).then(() => true)`);
  // A file's own words in, so no picture has them waiting.
  if (id === notices.file) await until(page, `!document.querySelector('.akp-wait')`).catch(() => {});
  await laid(page);
}

const root = (page, { dir = "ltr", scale = 1, density = null }) =>
  page
    .evaluate(
      `(() => { const h = document.documentElement; h.dir = ${J(dir)}; ${density ? `h.dataset.uDensity = ${J(density)}` : "delete h.dataset.uDensity"}; h.toggleAttribute('data-u-sized', ${scale !== 1}); for (const k of ['--u-scale', '--u-read-scale']) ${scale !== 1} ? h.style.setProperty(k, ${J(String(scale))}) : h.style.removeProperty(k); return true; })()`,
    )
    .then(() => laid(page));

for (const engine of ["chrome", "webkit"]) {
  const off = skip || (engine === "webkit" && !process.env.PLAYWRIGHT_DIR && "PLAYWRIGHT_DIR is not set: WebKit is not measured");
  for (const view of VIEWS)
    test(`${engine}, ${view.name}: a notice's reply line is one line while empty, and grows only as it is written in`, { skip: off, timeout: 300_000 }, async () => {
      const browser = await launch(engine);
      const bad = [];
      try {
        const ctx = await browser.newContext({ viewport: { width: view.width, height: view.height }, deviceScaleFactor: 2, hasTouch: !!view.finger, isMobile: !!view.finger });
        await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
        const page = await ctx.newPage();
        const errors = [];
        page.on("pageerror", (e) => errors.push(String(e).slice(0, 300)));
        for (const mode of shots ? ["ink", "paper"] : ["ink"])
          for (const kind of ["plain", "file"]) {
            const at = `${engine} ${browser.version()} ${view.name} ${kind}`;
            const shot = (state) => shots && page.screenshot({ path: join(shots, `${engine}-${view.name}-${kind}-${view[kind]}-${state}-${mode === "ink" ? "dark" : "light"}.png`) });
            const read = () => page.evaluate(READ);
            await openNotice(page, notices[kind], mode);
            const rest = await read();
            await shot("empty");
            console.log(`${at}: ${rest.host}, line ${rest.line.h.toFixed(1)}px, field ${rest.field.w.toFixed(0)}px wide, ${rest.ph ? `${rest.ph.lines} line, ${rest.ph.cut ? "cut" : "whole"}` : "no words of its own"}, field-sizing ${rest.grows}`);
            if (rest.host !== view[kind]) bad.push(`${at}: drawn in ${rest.host}, not ${view[kind]}`);
            if (rest.finger !== !!view.finger) bad.push(`${at}: coarse pointer ${rest.finger}`);
            bad.push(...faults(at, rest, { most: view.finger ? 46 : 36 }), ...beside(at, rest, 1));
            if (view.name === "phone" && rest.ph && !rest.ph.cut) bad.push(`${at}: the name fits a phone, so nothing is shown cut`);

            // Written in: three lines, then more than it shows at once.
            const focus = () => page.evaluate(`(${LINE}.querySelector('.nc-lt').focus(), true)`);
            const empty = async () => {
              await focus();
              await page.evaluate(`(${LINE}.querySelector('.nc-lt').select(), true)`);
              await page.keyboard.press("Backspace");
              await laid(page);
            };
            await focus();
            await page.keyboard.insertText(LINES);
            await laid(page);
            const three = await read();
            await shot("written");
            bad.push(...beside(`${at}, three lines`, three, three.grows ? 3 : 1));
            if (three.ph) bad.push(`${at}: written in, the words to whom it goes still stand there`);
            if (three.field.value !== LINES) bad.push(`${at}: it holds ${J(three.field.value)}`);
            if (three.grows && three.field.h < 3 * 24) bad.push(`${at}: three lines in ${three.field.h}px`);
            if (mode === "paper") continue; // The rest is no matter of color.
            await page.keyboard.insertText(`\n${LINES}\n${LINES}\n${LINES}`);
            await laid(page);
            const most = await read();
            if (most.field.h > 160.5 || (most.grows && most.field.h < 159.5)) bad.push(`${at}: twelve lines in ${most.field.h}px, not 160`);
            await empty();
            const again = await read();
            bad.push(...faults(`${at}, emptied`, again, { most: view.finger ? 46 : 36 }));
            if (Math.abs(again.line.h - rest.line.h) > 0.5) bad.push(`${at}: emptied, ${again.line.h}px, ${rest.line.h} before`);

            // Pasted from the clipboard into the empty field, the words are the ones copied, to the space.
            for (const text of PASTES) {
              await page.evaluate(`(() => { const f = document.createElement('textarea'); f.id = 'copied'; f.style.cssText = 'position:fixed;top:0;left:0;width:200px;height:80px'; ${LINE}.parentElement.append(f); f.value = ${J(text)}; f.focus(); f.select(); return true; })()`);
              await page.keyboard.press("ControlOrMeta+C");
              await page.evaluate(`(document.getElementById('copied').remove(), true)`);
              await focus();
              if (!(await read()).ph) bad.push(`${at}: not empty before a paste`);
              await page.keyboard.press("ControlOrMeta+V");
              await laid(page);
              const { field } = await read();
              if (field.value !== text) bad.push(`${at}: pasted ${J(text)}, it holds ${J(field.value)}`);
              await empty();
            }

            // One letter, then a space alone: words of the member's, so none of the line's own.
            for (const text of ["a", " "]) {
              await page.keyboard.insertText(text);
              await laid(page);
              const m = await read();
              if (m.ph) bad.push(`${at}: ${J(text)} is written over the line's own words`);
              if (m.field.value !== text) bad.push(`${at}: ${J(text)} typed, it holds ${J(m.field.value)}`);
              if (Math.abs(m.line.h - rest.line.h) > 0.5) bad.push(`${at}: ${J(text)} typed, the line is ${m.line.h}px, ${rest.line.h} before`);
              if (text.trim()) bad.push(...beside(`${at}, one letter`, m, 1));
              await empty();
            }
            // Escape leaves the line, its words kept, and closes nothing.
            await page.keyboard.insertText("Kept");
            await page.keyboard.press("Escape");
            const left = await page.evaluate(`(() => { const f = ${LINE}?.querySelector('.nc-lt'); return f ? [f.value, document.activeElement === f] : null; })()`);
            if (J(left) !== J(["Kept", false])) bad.push(`${at}: Escape left ${J(left)}`);
            await empty();
            await page.evaluate(`(document.activeElement.blur(), true)`);

            // Its own placeholder is never seen, wrapped or not: with the line's words away the field is as one with none.
            await page.evaluate(`(${LINE}.querySelector('.nc-ph')?.style.setProperty('visibility', 'hidden'), true)`);
            const clip = { x: rest.field.l, y: rest.field.t, width: rest.field.w, height: rest.field.h };
            const native = await page.screenshot({ clip });
            await page.evaluate(`(() => { const f = ${LINE}.querySelector('.nc-lt'); f.dataset.was = f.placeholder; f.placeholder = ' '; return true; })()`);
            const none = await page.screenshot({ clip });
            if (!native.equals(none)) bad.push(`${at}: the field's own placeholder is drawn too`);
            await page.evaluate(`(() => { const f = ${LINE}.querySelector('.nc-lt'); f.placeholder = f.dataset.was; delete f.dataset.was; ${LINE}.querySelector('.nc-ph')?.style.removeProperty('visibility'); return true; })()`);

            // Right to left, and the largest text: one line, whole.
            for (const to of [{ dir: "rtl" }, { scale: 1.5 }, { dir: "rtl", scale: 1.5 }]) {
              await root(page, to);
              const m = await read();
              const state = `${to.dir ?? "ltr"}-${to.scale ?? 1}`;
              if (m.rtl !== (to.dir === "rtl")) bad.push(`${at}: not ${state}`);
              bad.push(...faults(`${at} ${state}`, m), ...beside(`${at} ${state}`, m, 1));
              await shot(state);
              if (!to.scale) continue;
              // Written in at that size: one line, then two.
              for (const [n, text] of [[1, "Run it again"], [2, "\non Friday"]]) {
                await focus();
                await page.keyboard.insertText(text);
                await laid(page);
                const w = await read();
                bad.push(...beside(`${at} ${state}, ${n} written`, w, w.grows ? n : 1));
              }
              await shot(`${state}-written`);
              await empty();
              await page.evaluate(`(document.activeElement.blur(), true)`);
            }
            // Every larger text offered (appearance/device.ts), and Comfortable: the first letter moves nothing, and under a
            // mouse the line is as tall as the buttons it shares the foot with.
            for (const to of [{ scale: 1.08 }, { scale: 1.16 }, { scale: 1.25 }, { scale: 1, density: "comfortable" }, { scale: 1.25, density: "comfortable" }]) {
              await root(page, to);
              const state = `${to.scale}${to.density ? `-${to.density}` : ""}`;
              const bare = await read();
              await shot(`${state}-empty`);
              await focus();
              await page.keyboard.insertText("a");
              await laid(page);
              const m = await read();
              await shot(`${state}-letter`);
              console.log(`${at} ${state}: line ${bare.line.h.toFixed(1)}px empty, ${m.line.h.toFixed(1)}px with a letter, buttons ${[...new Set(bare.acts.map((b) => b.h.toFixed(1)))].join(" and ")}px`);
              if (Math.abs(m.line.h - bare.line.h) > 0.5) bad.push(`${at} ${state}: a letter typed, the line is ${m.line.h}px, ${bare.line.h} before`);
              if (!view.finger && bare.host === "focus" && bare.acts.some((b) => Math.abs(b.h - m.line.h) > 0.5)) bad.push(`${at} ${state}: the line is ${m.line.h}px beside buttons of ${J(bare.acts.map((b) => b.h))}`);
              bad.push(...faults(`${at} ${state}`, bare), ...beside(`${at} ${state}`, bare, 1), ...beside(`${at} ${state}, one letter`, m, 1));
              await empty();
              await page.evaluate(`(document.activeElement.blur(), true)`);
            }
            // Comfortable: a finger's line is as tall as the buttons it shares the foot with.
            await root(page, { density: "comfortable" });
            const roomy = await read();
            bad.push(...faults(`${at} comfortable`, roomy), ...beside(`${at} comfortable`, roomy, 1));
            if (Math.abs(roomy.line.h - (view.finger ? 48 : 36)) > 0.5) bad.push(`${at} comfortable: the line is ${roomy.line.h}px`);
            await root(page, {});

            // Spoken into, the bar has the line's place: none of its words under it. Its words, then, are the member's.
            const stage = (phase, text) => page.evaluate(`__pill.dictation.stage(${J(phase)}, { who: ${LINE}.querySelector('[data-mic]').dataset.mic, levels: "demo"${text ? `, text: ${J(text)}` : ""} })`);
            await stage("recording");
            await until(page, `!!${LINE}?.matches('.vcb-rec') && !!${LINE}.querySelector('.vcb')?.getClientRects().length`);
            await laid(page);
            const spoken = await read();
            await shot("speaking");
            if (spoken.ph || spoken.field.h) bad.push(`${at}: the line's words stand under the recording`);
            if (Math.abs(spoken.line.h - rest.line.h) > 2) bad.push(`${at}: spoken into, ${spoken.line.h}px, ${rest.line.h} before`);
            await stage(null, "Split the phone orders out");
            await until(page, `/Split the phone orders out/.test(${LINE}?.querySelector('.nc-lt')?.value ?? '')`);
            await laid(page);
            if ((await read()).ph) bad.push(`${at}: the words spoken stand over the line's own`);
            await empty();
            bad.push(...faults(`${at}, spoken and emptied`, await read(), { most: view.finger ? 46 : 36 }));

            // Sent, the field is emptied by the page, not by a key: the line's own words are back.
            await focus();
            await page.keyboard.insertText("Run it again on Friday.");
            await until(page, `!!${LINE}?.querySelector('.nc-go')`);
            await page.evaluate(`(${LINE}.querySelector('.nc-go').click(), true)`);
            await until(page, `${LINE}?.querySelector('.nc-lt')?.value === ''`);
            await laid(page);
            const sent = await read();
            bad.push(...faults(`${at}, sent`, sent, { most: view.finger ? 46 : 36 }), ...beside(`${at}, sent`, sent, 1));
          }
        if (errors.length) bad.push(`errors on the page: ${J(errors)}`);
      } finally {
        await browser.close();
      }
      assert.deepEqual(bad, [], bad.join("\n"));
    });
}
