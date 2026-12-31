// A turn's helpers card (`.crw`, CrewCard.tsx) at every text size: each name keeps the tails of its g, y and p, and a
// role or model that does not fit the name's line is out of sight whole.
//
// Seen in a pop-out 608px wide, Ink, at 125% (Settings > Appearance > Text size): "Page design" and "Product copy" cut
// along the foot. A row's line (`.crw-w`) shows its first line and clips the next; it was 20px whatever the text size,
// so a name's 25px line lost its last 5px. It is as tall as that line now.
//
// The real app on a real hub (demo/run.mjs, the rich seed), its long discussion's first answer (discussionTour.mjs),
// the three helpers renamed as a member renames a thread, one of them with a helper of its own; in Playwright's WebKit
// and Chromium: a desktop (1440x900) and a pop-out (608x760) under a mouse, an iPad upright (834x1194) and a phone
// (390x844) under a finger, in Ink and Paper, left to right and right to left, at 85 to 125% as the setting puts them
// on the page and at 150% (past its largest) on the root. With capsules, as hubs have them, a row leads with its
// harness's mark (`data-marks`); `--pals` is the same card on a hub without them, a Pill Pal on each row.
//
// Read as the engine laid it out: where the words' baseline is (a zero-size inline-block put before them for the reading
// alone) and how far their ink runs from it (canvas `measureText`), against every box that clips them. To prove that
// reading sees the bug, it is made again under the rule the row had, put back for the reading: at 125% a tail must read
// as cut.
//
//   CHROME=… PLAYWRIGHT_DIR=… node test/crew-text-scale-shots.mjs <folder> [--pals] [--engines webkit,chromium]
// (PLAYWRIGHT_DIR: a folder where `npm i playwright && npx playwright install --with-deps webkit chromium` ran.)
//
// Writes <engine>-<view>-<theme>-<100|125>.png (the window), closeup-<engine>-<theme>.png (the card before and after in
// the pop-out at 125%) and notes.json; exits 1 when a reading is wrong or a frame was not reached.

import { mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { TOUR, TOUR_HELPERS, TOUR_TITLE } from "../demo/discussionTour.mjs";
import { cmd, openAppWithRoom, rows } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const args = process.argv.slice(2);
const flag = (name, or) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : or);
const engines = flag("--engines", "webkit,chromium").split(",");
const pals = args.includes("--pals");
const out = resolve(args.find((a) => !a.startsWith("--")) ?? "crew-text-scale-shots");
mkdirSync(out, { recursive: true });

const VIEWS = [
  { view: "desktop", width: 1440, height: 900 },
  { view: "popout", width: 608, height: 760, popout: true },
  { view: "tablet", width: 834, height: 1194, finger: true },
  { view: "phone", width: 390, height: 844, finger: true },
];
const SIZES = [85, 92, 100, 108, 116, 125, 150];
const OFFERED = 125;
/** The name's line at each size, px: what the row must be as tall as (20px as it was drawn at 100%). */
const LINE = { 85: 17, 92: 18, 100: 20, 108: 22, 116: 23, 125: 25, 150: 30 };
const NAMES = { "Trace failed batch 4471": "Page design", "Patch the bank file encoder": "Product copy", "Replay March bank files": "Typography and page spacing on every pricing page" };
const KID = "Copy for the empty pages";
/** The rule the row had, put back for the "before" reading and picture alone. */
const OLD = ".th .crw .crw-w{height:20px!important;gap:0 8px!important}";
/** Ink past a clip by more than this is cut, px: the rounding of a reading, well under half a device pixel. */
const NEAR = 0.05;

/** The card on screen: each row's line and what is on it, and every other word of the card against what clips it. */
const READ = `(() => {
  const r2 = (n) => Math.round(n * 100) / 100, box = (e) => e.getBoundingClientRect();
  const cv = document.createElement('canvas').getContext('2d');
  const seen = (e) => getComputedStyle(e).display !== 'none' && box(e).width > 0 && box(e).height > 0;
  const card = document.querySelector('.th .crw');
  /** An element's own words: their baseline, their ink, and the nearest edges that clip them, inside the card. */
  const words = (e) => {
    const cs = getComputedStyle(e), text = e.textContent.trim();
    cv.font = cs.fontWeight + ' ' + cs.fontSize + ' ' + cs.fontFamily;
    const t = cv.measureText(text), mark = document.createElement('span');
    mark.style.cssText = 'display:inline-block;width:0;height:0;overflow:hidden;vertical-align:baseline';
    e.prepend(mark);
    const base = box(mark).bottom;
    mark.remove();
    let top = -Infinity, bottom = Infinity;
    for (let p = e; p !== card.parentElement; p = p.parentElement) if (getComputedStyle(p).overflowY !== 'visible') { top = Math.max(top, box(p).top); bottom = Math.min(bottom, box(p).bottom); }
    return { text: text.slice(0, 60), font: cs.fontSize + '/' + cs.lineHeight, base, inkTop: base - t.actualBoundingBoxAscent, inkBottom: base + t.actualBoundingBoxDescent, top, bottom };
  };
  const cut = (w) => ({ text: w.text, font: w.font, below: r2(Math.max(0, w.inkBottom - w.bottom)), above: r2(Math.max(0, w.top - w.inkTop)) });
  const lines = [...card.querySelectorAll('.crw-r')].map((r) => {
    const w = r.querySelector('.crw-w'), n = r.querySelector('.crw-n'), clip = box(w), name = words(n), next = r.querySelector('.crw-t');
    const more = [...w.querySelectorAll('.crw-m')].filter(seen).map((m) => {
      const at = words(m), wrapped = box(m).top >= box(n).bottom - 1;
      return { ...cut(at), wrapped, peek: wrapped ? r2(Math.max(0, clip.bottom - Math.min(at.inkTop, box(m).top))) : 0, clear: wrapped ? r2(at.inkTop - clip.bottom) : null, off: wrapped ? 0 : r2(at.base - name.base) };
    });
    const parts = ['.crw-p', '.crw-b', '.crw-e'].map((s) => r.querySelector(s)).filter(seen).map(box).sort((a, b) => a.left - b.left);
    return {
      name: cut(name), room: r2(name.bottom - name.inkBottom), h: r2(clip.height), more, row: r2(box(r.querySelector('.crw-f')).height),
      over: r2(Math.max(0, next && seen(next) ? clip.bottom - box(next).top : 0, ...parts.slice(1).map((b, i) => parts[i].right - b.left))),
      out: r2(Math.max(0, ...parts.map((b) => Math.max(box(r.querySelector('.crw-f')).top - b.top, b.bottom - box(r.querySelector('.crw-f')).bottom)))),
    };
  });
  const rest = [...card.querySelectorAll('.crw-h > b, .crw-h > span:not(.crw-ty), .crw-ty > span, .crw-t, .crw-s, .crw-stop, .crw-kids .hb-w > *, .crw-kids .rt, .crw-kids .hb-l')].filter((e) => seen(e) && e.textContent.trim()).map((e) => ({ what: e.closest('.crw-kids') ? 'crw-kids ' + (e.className || e.localName) : e.className || e.parentElement.className + ' ' + e.localName, ...cut(words(e)) }));
  return { lines, rest, marks: card.hasAttribute('data-marks'), kids: card.querySelectorAll('.crw-kids li').length, wide: card.scrollWidth - card.clientWidth };
})()`;

/** What is wrong with the card as read at `size`. */
function faults(r, size) {
  const f = [];
  for (const l of r.lines) {
    if (l.h !== LINE[size]) f.push(`"${l.name.text}": its line is ${l.h}px, not ${LINE[size]}`);
    for (const w of [l.name, ...l.more.filter((m) => !m.wrapped)]) if (w.below > NEAR || w.above > NEAR) f.push(`"${w.text}" cut by ${w.below}px below, ${w.above}px above`);
    for (const m of l.more) if (m.peek > 0 || Math.abs(m.off) > 0.5) f.push(`"${m.text}" beside "${l.name.text}": ${m.peek}px in sight from the next line, ${m.off}px off its baseline`);
    if (l.over > NEAR || l.out > NEAR) f.push(`"${l.name.text}": parts ${l.over}px over each other, ${l.out}px out of the row`);
  }
  for (const w of r.rest) if (w.below > NEAR || w.above > NEAR) f.push(`${w.what} "${w.text}" cut by ${w.below}px below, ${w.above}px above`);
  if (r.wide > 0) f.push(`the card scrolls sideways by ${r.wide}px`);
  return f;
}

const notes = { pals, engines: {}, runs: [], before: [], wrong: [] };
const stop = new AbortController();
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: `appearance_customization${pals ? ",-capsules" : ""}` });
const app = await openAppWithRoom({ rich: true, signal: stop.signal });
const browsers = [];
try {
  // ---- the discussion, as a member's words and renames make it
  const threads = () => rows(app.hub, "thread"), named = (title) => threads().find((t) => t.title === title)?.id;
  const must = (name, a) => {
    const r = cmd(app.hub, name, a);
    if (r?.ok === false) throw new Error(`${name}: ${J(r).slice(0, 300)}`);
    return r.result?.output?.row?.id;
  };
  const eventually = async (f, what, ms) => {
    for (const end = Date.now() + ms; !f(threads()); await sleep(300)) if (Date.now() > end) throw new Error(`not in time: ${what}`);
  };
  const told = (t) => !!t && !t.turn && !["running", "queued"].includes(t.state) && Number(t.last_seq ?? 0) >= 4;
  await eventually((all) => Object.keys(NAMES).every((n) => told(all.find((t) => t.title === n))), "the helpers told", 240_000);
  const helpers = Object.fromEntries(Object.keys(NAMES).map((n) => [n, named(n)]));
  const project = rows(app.hub, "project").find((p) => p.name === "Backoffice & Payments").id;
  const [held, words] = Object.entries(TOUR_HELPERS)[0];
  must("thread.send", { thread: helpers[held], text: words });
  await eventually((all) => all.find((t) => t.id === helpers[held])?.state === "running", `${held} at work`, 60_000);
  const D = must("thread.create", { project, title: TOUR_TITLE });
  must("thread.send", { thread: D, text: TOUR[0] });
  await eventually((all) => told(all.find((t) => t.id === D)), "the first answer", 120_000);
  const kid = must("thread.create", { project, title: KID, harness: "claude-code", parent: { thread: helpers["Trace failed batch 4471"], as: "helper" } });
  must("thread.send", { thread: kid, text: "Write the copy for each empty page." });
  await eventually((all) => told(all.find((t) => t.id === kid)), "the helper's own helper", 120_000);
  for (const [was, title] of Object.entries(NAMES)) must("thread.rename", { thread: helpers[was], title });

  // ---- every frame, two engines side by side, four pages at a time in each
  const pw = createRequire(join(resolve(process.env.PLAYWRIGHT_DIR ?? "."), "package.json"))("playwright");
  const frame = async (engine, browser, v, theme, dir) => {
    const tag = `${engine}-${v.view}-${theme}-${dir}`;
    const ctx = await browser.newContext({ viewport: { width: v.width, height: v.height }, deviceScaleFactor: 2, hasTouch: !!v.finger, isMobile: !!v.finger, reducedMotion: "reduce" });
    try {
      await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
      const page = await ctx.newPage(), mode = theme === "dark" ? "ink" : "paper";
      const until = (e, ms = 40_000) => page.waitForFunction(e, null, { timeout: ms, polling: 100 });
      await page.goto(`http://127.0.0.1:${app.port}/?${v.popout ? "popout=1&" : ""}mode=${mode}#/t/${D}`);
      await until(`typeof __pill !== 'undefined' && __pill.whole !== false && __pill.the().status.caughtUp && document.documentElement.dataset.mode === ${J(mode)} && __pillAppearance?.offered() === true`);
      if (dir === "rtl") await page.evaluate("(document.documentElement.dir = 'rtl', true)");
      // The card a little under the pane's top, as a wheel brings it there.
      const toCard = async () => {
        await until(`(() => {
          const m = document.querySelector('.th .msgs'), c = m?.querySelector('.crw');
          if (!m) return false;
          const by = c ? c.getBoundingClientRect().top - m.getBoundingClientRect().top - 120 : -m.clientHeight * 0.8;
          if (c && (Math.abs(by) < 8 || (by < 0 && m.scrollTop <= 1) || (by > 0 && m.scrollTop >= m.scrollHeight - m.clientHeight - 1))) return true;
          m.dispatchEvent(new WheelEvent('wheel', { deltaY: Math.sign(by) * 40, bubbles: true }));
          m.scrollTop += by;
          return false;
        })()`);
        await until(`(() => { const n = [...document.querySelectorAll('.th .crw .crw-n')].map((x) => x.textContent); return ${J(Object.values(NAMES))}.every((x) => n.includes(x)); })()`);
        await page.evaluate("document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))");
      };
      const coarse = await page.evaluate("matchMedia('(pointer: coarse)').matches");
      if (coarse !== !!v.finger) notes.wrong.push(`${tag}: the pointer is ${coarse ? "coarse" : "fine"}`);
      const old = async (on) => {
        await page.evaluate(`(() => { document.getElementById('old-rule')?.remove(); if (${on}) { const s = document.createElement('style'); s.id = 'old-rule'; s.textContent = ${J(OLD)}; document.head.append(s); } return true; })()`);
        await page.evaluate("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))");
      };
      for (const size of SIZES) {
        await page.evaluate(`(document.documentElement.style.removeProperty('--u-scale'), __pillAppearance.changeDevice({ fontScale: 100 }), __pillAppearance.changeDevice({ fontScale: ${Math.min(size, OFFERED)} }), true)`);
        if (size > OFFERED) await page.evaluate(`(document.documentElement.style.setProperty('--u-scale', '${size / 100}'), true)`);
        await toCard();
        const read = await page.evaluate(READ);
        notes.runs.push({ tag, engine, view: v.view, size, ...read });
        if (read.lines.length !== 3 || read.marks === pals || (v.view !== "phone" && !read.kids)) notes.wrong.push(`${tag} ${size}%: ${read.lines.length} rows, marks ${read.marks}, ${read.kids} under them`);
        for (const x of faults(read, size)) notes.wrong.push(`${tag} ${size}%: ${x}`);
        const pic = dir === "ltr" && [100, 125].includes(size), after = pic && size === 125 && v.popout && (await page.locator(".th .crw").screenshot({ animations: "disabled" }));
        if (pic) await page.screenshot({ path: join(out, `${engine}-${v.view}-${theme}-${size}.png`), animations: "disabled" });
        // The same reading under the rule the row had.
        await old(true);
        const was = await page.evaluate(READ);
        notes.before.push({ tag, engine, view: v.view, size, lines: was.lines });
        if (size === 125 && !was.lines.some((l) => l.name.below > NEAR)) notes.wrong.push(`${tag}: under the old 20px no tail reads as cut at 125% (${J(was.lines.map((l) => l.name))}): the reading proves nothing`);
        if (after) closeups.push({ engine, theme, before: await page.locator(".th .crw").screenshot({ animations: "disabled" }), after });
        await old(false);
      }
    } catch (e) {
      notes.wrong.push(`${tag}: ${String(e?.stack ?? e).slice(0, 600)}`);
    } finally {
      await ctx.close();
    }
  };
  const closeups = [];
  await Promise.all(engines.map(async (engine) => {
    const browser = await pw[engine].launch();
    browsers.push(browser);
    notes.engines[engine] = browser.version();
    const jobs = VIEWS.flatMap((v) => ["dark", "light"].flatMap((theme) => ["ltr", "rtl"].map((dir) => () => frame(engine, browser, v, theme, dir))));
    await Promise.all(Array.from({ length: 4 }, async () => { for (let job; (job = jobs.shift()); ) await job(); }));
    // Before and after, one over the other, twice their size.
    for (const c of closeups.filter((x) => x.engine === engine)) {
      const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, deviceScaleFactor: 1 });
      const img = (b) => `<img style="display:block;width:1160px" src="data:image/png;base64,${b.toString("base64")}">`;
      await page.setContent(`<body style="margin:0;padding:20px;background:#8a8a8a;color:#111;font:600 20px system-ui"><p style="margin:0 0 8px">Before: 125%, pop-out 608px</p>${img(c.before)}<p style="margin:20px 0 8px">After</p>${img(c.after)}</body>`);
      await page.evaluate("Promise.all([...document.images].map((i) => i.decode())).then(() => true)");
      await page.screenshot({ path: join(out, `closeup-${engine}-${c.theme}.png`), fullPage: true });
      await page.close();
    }
  }));
} catch (e) {
  notes.wrong.push(`threw: ${String(e?.stack ?? e).slice(0, 1500)}`);
} finally {
  for (const b of browsers) await b.close().catch(() => {});
  await app.close();
  stop.abort();
}

// ---- what was read, a line a size: the least room under a name's ink, and how much of it the old rule cut
const max = (l) => (l.length ? Math.max(...l) : null), min = (l) => (l.length ? Math.min(...l) : null);
notes.table = engines.flatMap((engine) => SIZES.map((size) => {
  const now = notes.runs.filter((r) => r.engine === engine && r.size === size), l = now.flatMap((r) => r.lines), was = notes.before.filter((r) => r.engine === engine && r.size === size).flatMap((r) => r.lines);
  const wrapped = l.flatMap((x) => x.more).filter((m) => m.wrapped), first = l.flatMap((x) => [x.name, ...x.more.filter((m) => !m.wrapped)]);
  return { engine, size, cards: now.length, h: [...new Set(l.map((x) => x.h))].join("/"), cut: max(first.map((x) => x.below)), room: min(l.map((x) => x.room)), wrapped: wrapped.length, peek: max(wrapped.map((m) => m.peek)), clear: min(wrapped.map((m) => m.clear)), rest: max(now.flatMap((r) => r.rest).map((x) => Math.max(x.below, x.above))), oldCut: max(was.map((x) => x.name.below)), oldClear: min(was.flatMap((x) => x.more).filter((m) => m.wrapped).map((m) => m.clear)) };
}));
const want = engines.length * VIEWS.length * 4 * SIZES.length;
if (notes.runs.length !== want) notes.wrong.push(`${notes.runs.length} readings of ${want}`);
for (const engine of engines) if (!notes.table.some((r) => r.engine === engine && r.wrapped)) notes.wrong.push(`${engine}: no role or model ever wrapped: the next line was never read`);
writeFileSync(join(out, "notes.json"), J(notes, null, 1));
console.table(notes.table);
console.log(`${pals ? "pals" : "marks"}: ${notes.runs.length} readings; ${J(notes.engines)}\nwrong (${notes.wrong.length}):\n${notes.wrong.slice(0, 60).join("\n")}`);
process.exit(notes.wrong.length ? 1 : 0);
