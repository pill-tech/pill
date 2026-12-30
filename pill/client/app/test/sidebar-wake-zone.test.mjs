// A snoozed row's wake time and what stands before it on its line: the thread's title, however long, and its Draft end
// clear of the day and hour it wakes (`Wed 20:30`, `周三 09:00`, `28 Sept`), in every language the app speaks, whatever
// the day and the hour, at the usual text size, the smallest, the two largest and one larger still, on a desktop, a tablet
// and a phone, left to right and right to left; and by no more than that needs, so the title keeps its room. Its Draft
// takes none of it: it stands under the wake time, on the second line, inside the row on a title of one line too. The wake
// time, and an ordinary row's time, stand on the title's first line at every text size. Under a mouse the row's actions
// take the wake time's place, and Draft's.
//
// Measured in the running app on a real hub. SHOTS=<folder> takes pictures too, dark and light, and writes what was
// measured (wake-measures.json); DIST=<build> serves another build; BEFORE=1 measures without holding it to anything.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { test } from "node:test";
import assert from "node:assert/strict";
import { cmd as hubCmd, openAppWithRoom, rows } from "./browser.mjs";

const J = JSON.stringify;
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const BEFORE = !!process.env.BEFORE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const VIEWS = [
  { view: "desktop", width: 1440, height: 900 },
  { view: "tablet", width: 834, height: 1194, finger: true },
  { view: "phone", width: 390, height: 844, finger: true, phone: true },
];
const LANGS = { en: "en", "zh-CN": "zh-Hans", "zh-TW": "zh-Hant" };
/** Every wake time there is, by how wakeLabel (shell/settle.tsx) says one: 24 hours, a weekday this week, a date after. */
const DAYS = { en: "Sun Mon Tue Wed Thu Fri Sat", "zh-CN": "周日 周一 周二 周三 周四 周五 周六", "zh-TW": "週日 週一 週二 週三 週四 週五 週六" };
const DATES = {
  en: Array.from({ length: 12 }, (_, m) => new Date(2027, m, 28).toLocaleDateString("en-GB", { day: "numeric", month: "short" })),
  "zh-CN": ["12月28日"],
  "zh-TW": ["12月28日"],
};
const labels = (lang) => [...DAYS[lang].split(" ").flatMap((d) => HOURS.map((h) => `${d} ${h}`)), ...DATES[lang], "20:30"];
/** Its figures are not all as wide: a nought is the widest, so midnight is the widest hour there is. */
const HOURS = ["00:00", "09:00", "20:30"];
/** Clear of the wake time by at least this, and the widest of them by no more than that: a time's own room in its row. */
const CLEAR = 8;
const MOST = 14;
/**
 * The other text sizes, each with its least gap. 150 is more than Settings offers (`TEXT_STEPS`), put on the root as the
 * setting puts its own (sidebar-text-scale.mjs): the rows still hold together there, though a tablet's column is then too
 * narrow for a word of seven letters, and the widest hour of all, a Wednesday's midnight, ends 3 from the title.
 */
const OFFERED = 125;
const SIZES = [{ size: 116, clear: CLEAR }, { size: 125, clear: CLEAR }, { size: 150, clear: 2 }, { size: 85, clear: 5 }];
/** What stands on a line has its middle on the line's, to a pixel. */
const LEVEL = 1;
/** The other faces the interface may be drawn in (appearance/faces.ts). */
const FACES = ["inter", "atkinson", "system"];

const LONG = "Compare every onboarding draft with the support team's notes, then fold the answers back into the guide before the next review";
const DRAFTED = "Rewrite the invite mail so that it says who asked, and what happens after you accept it";
/** One line at every size, on the narrowest column. */
const SHORT = "Notes";
const LATER = "Plan the winter docs sweep";
/** Not snoozed: one line, and two with a Draft of its own. */
const PLAIN = "Inbox";
const PLAIN_DRAFTED = "Check the billing copy in every language before the new prices go out to everyone";
const DRAFTS = [DRAFTED, SHORT, PLAIN_DRAFTED];
const COL = ".app.r27 > .col";

async function seed(app) {
  const cmd = (name, args) => {
    const r = hubCmd(app.hub, name, args);
    assert.notEqual(r.ok, false, `${name}: ${J(r).slice(0, 300)}`);
    return r?.result?.output?.row?.id ?? r?.output?.row?.id ?? r?.result?.row?.id ?? r?.row?.id ?? null;
  };
  const project = cmd("project.create", { name: "Meridian" });
  const place = rows(app.hub, "place").find((p) => p.name === "This Mac")?.id;
  const ids = {};
  for (const title of ["Search ranking notes", PLAIN_DRAFTED, PLAIN, LATER, SHORT, DRAFTED, LONG]) {
    ids[title] = cmd("thread.create", { project, title, harness: "claude-code", ...(place ? { place } : {}) });
    cmd("thread.send", { thread: ids[title], text: "Look into it." });
  }
  const end = Date.now() + 120_000;
  for (;;) {
    const now = rows(app.hub, "thread").filter((t) => Object.values(ids).includes(t.id));
    if (now.every((t) => !t.turn && t.last_turn && !["running", "queued"].includes(t.state))) break;
    assert.ok(Date.now() < end, `the seeded turns ended: ${J(now.map((t) => [t.title, t.state]))}`);
    await sleep(500);
  }
  const at = (days, h, m) => new Date(new Date().getFullYear(), new Date().getMonth(), new Date().getDate() + days, h, m).getTime();
  for (const [title, until] of [[LONG, at(1, 20, 30)], [DRAFTED, at(2, 9, 0)], [SHORT, at(3, 20, 30)], [LATER, at(30, 9, 0)]]) cmd("thread.snooze", { thread: ids[title], until });
  return { project, ids };
}

let loads = 0;
/** The project's list with Snoozed open (a phone: the list alone). */
async function open(app, v, s, { mode, dir, lang }) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: !!v.phone });
  await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  const [hover, pointer] = v.finger ? ["none", "coarse"] : ["hover", "fine"];
  await app.send("Emulation.setEmulatedMedia", { features: [["hover", hover], ["any-hover", hover], ["pointer", pointer], ["any-pointer", pointer]].map(([name, value]) => ({ name, value })) });
  for (const title of DRAFTS) await app.run(`(localStorage.setItem('pill:draft:${s.ids[title]}', 'and one more thing'), true)`);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&load=${++loads}#/` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && __pill.the().status.caughtUp && document.documentElement.lang === ${J(LANGS[lang])}`, 30_000);
  await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
  const other = s.ids["Search ranking notes"];
  await app.run(`(__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(other)} } }), true)`);
  await app.until(`!!document.querySelector('.th .thh')`, 30_000);
  await sleep(600);
  if (v.phone) {
    await app.run(`(document.querySelector('.th .thh .u-cr-it[data-parent]>.u-cr-a')?.click(), true)`);
    await app.until(`!!document.querySelector('.app.r27.side > .col li.trw')`, 20_000);
  }
  await app.until(`(() => { const f = document.querySelector('${COL} .tfl[data-fold=snoozed] > .cl > .fh'); if (f?.getAttribute('aria-expanded') === 'false') f.click(); return document.querySelectorAll('${COL} li.trw > .wk').length === 4; })()`, 20_000);
  if (!v.finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: dir === "rtl" ? 200 : v.width - 200, y: 60, button: "none" });
  await app.run(`(document.activeElement?.blur?.(), document.querySelector('${COL} .tfl[data-fold=snoozed]').scrollIntoView({ block: 'center' }), document.fonts.ready.then(() => true))`);
  await sleep(400);
}

/**
 * Each row with a time as the app drew it: where its time, its wake time and its Draft stand by its title's lines. A snoozed
 * one then with every wake time there is put in its place: how wide that is, and the room between it and where the title
 * may end, and the title's own words. `full`: a Chinese character is drawn as wide as it is tall. A machine with no
 * Chinese font draws a narrower stand-in, and its room says nothing.
 */
const MEASURE = (all) => `(() => {
  const r1 = (n) => Math.round(n * 10) / 10;
  const text = (e) => { const g = document.createRange(); g.selectNodeContents(e); return [...g.getClientRects()].filter((b) => b.width > 0); };
  const mid = (b) => (b.top + b.bottom) / 2;
  const rtl = getComputedStyle(document.querySelector('${COL}')).direction === 'rtl';
  const gap = (b, t) => r1(rtl ? b.left - t.right : t.left - b.right);
  const past = (b, t) => r1(rtl ? b.left - t.left : t.right - b.right);
  const lines = (e) => { const o = e.getBoundingClientRect(), out = []; for (const b of text(e)) if (mid(b) < o.bottom && !out.some((m) => Math.abs(m - mid(b)) < 6)) out.push(mid(b)); return out; };
  return [...document.querySelectorAll('${COL} li.trw:has(> :is(.wk, .tr-at))')].map((li) => {
    const wk = li.querySelector(':scope > .wk'), at = wk ?? li.querySelector(':scope > .tr-at'), row = li.querySelector(':scope > .row'), one = row.querySelector(':scope > .one'), dft = row.querySelector(':scope > .dft');
    const box = row.getBoundingClientRect(), o = one.getBoundingClientRect(), its = lines(one), t0 = text(at)[0];
    const words = text(one).map((b) => (rtl ? { left: Math.max(b.left, o.left) } : { right: Math.min(b.right, o.right) }));
    const say = { title: one.textContent.trim().slice(0, 24), lines: its.length, tall: r1(box.height), titleWide: r1(o.width), titleEnd: past(o, box), level: r1(mid(t0) - its[0]) };
    if (dft) {
      const d = text(dft)[0];
      say.draft = { level: r1(mid(d) - its[0]), second: its[1] === undefined ? null : r1(mid(d) - its[1]), underTime: r1(d.top - t0.bottom), endByTime: past(d, t0), fromTitle: gap(o, d), foot: r1(box.bottom - dft.getBoundingClientRect().bottom), head: r1(o.top - box.top) };
    }
    if (!wk) return say;
    const was = wk.textContent;
    const look = (w) => {
      wk.firstChild.data = w;
      const t = text(wk)[0];
      return { words: w, wide: r1(t.width), room: gap(o, t), clear: Math.min(...words.map((b) => gap(b, t))) };
    };
    const drawn = look(was), every = ${J(all)}.map(look);
    const full = look('周').wide > 0.95 * parseFloat(getComputedStyle(wk).fontSize);
    wk.firstChild.data = was;
    const first = document.createRange(), word = one.textContent.trim().split(' ')[0], node = document.createTreeWalker(one, NodeFilter.SHOW_TEXT).nextNode();
    first.setStart(node, node.data.indexOf(word)); first.setEnd(node, node.data.indexOf(word) + word.length);
    return { ...say, snoozed: true, full, firstWord: r1(first.getBoundingClientRect().width), drawn, widest: every.reduce((a, b) => (b.wide > a.wide ? b : a)), least: every.reduce((a, b) => (b.room < a.room ? b : a)) };
  });
})()`;

/** What holds of the rows at any text size, in any face: `clear` is the least gap before a wake time. */
const hold = (rows, clear, at, size = 100) => {
  const woken = rows.filter((r) => r.snoozed), plain = rows.filter((r) => !r.snoozed);
  assert.equal(woken.length, 4, at);
  assert.ok(plain.some((r) => r.lines === 1) && plain.some((r) => r.lines === 2), `${at}: ordinary rows of one line and two: ${J(plain)}`);
  for (const r of rows) assert.ok(Math.abs(r.level) <= LEVEL, `${at}: its time on its title's first line: ${J(r)}`);
  for (const r of woken) {
    assert.ok(r.least.room >= clear && r.least.clear >= clear, `${at}: clear of every wake time: ${J(r)}`);
    if (size <= OFFERED) assert.ok(r.firstWord <= r.titleWide, `${at}: its first word whole: ${J(r)}`);
    assert.ok(Math.abs(r.titleWide - woken[0].titleWide) <= 0.5, `${at}: a Draft takes nothing from its title: ${J(woken.map((x) => [x.title, x.titleWide]))}`);
  }
  const drafts = woken.filter((r) => r.draft);
  assert.deepEqual(drafts.map((r) => Math.min(r.lines, 2)).sort(), [1, 2], `${at}: a Draft on a title of one line, and of two: ${J(drafts)}`);
  for (const r of drafts) {
    const d = r.draft;
    assert.ok(d.underTime >= 0 && Math.abs(d.endByTime) <= 0.5 && d.fromTitle >= clear, `${at}: Draft under the wake time, ending where it does, clear of the title: ${J(r)}`);
    assert.ok(d.second === null || Math.abs(d.second) <= LEVEL, `${at}: on the title's second line: ${J(r)}`);
    assert.ok(Math.abs(d.foot - d.head) <= 0.5, `${at}: inside the row, with the room under it that the title has over it: ${J(r)}`);
  }
  for (const r of plain) if (r.draft) assert.ok(Math.abs(r.draft.level) <= LEVEL && r.draft.endByTime > 0, `${at}: an ordinary row's Draft before its time, on its line: ${J(r)}`);
};

const SEEN = `((e) => !!e && e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && e.getBoundingClientRect().width > 2)`;
const LI = (title) => `[...document.querySelectorAll('${COL} li.trw')].find((l) => l.querySelector(':scope > .row > .one')?.textContent.trim() === ${J(title)})`;

const measures = {};
for (const v of VIEWS) {
  test(`${v.view} ${v.width}x${v.height}: a snoozed row's title and Draft end clear of the time it wakes, in every language`, { timeout: 600_000 }, async (t) => {
    const had = process.env.PILL_DEMO_HUB_ENV;
    process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "i18n_chinese,appearance_customization" });
    const app = await openAppWithRoom({ width: v.width, height: v.height, hover: !v.finger, quiet: true, dist: process.env.DIST ?? "", signal: t.signal }).finally(() => {
      if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
      else process.env.PILL_DEMO_HUB_ENV = had;
    });
    const shoot = async (name, clip) => {
      if (!SHOTS) return;
      const { data } = await app.send("Page.captureScreenshot", { format: "png", ...(clip ? { clip: { ...clip, scale: 1 } } : {}) });
      writeFileSync(join(SHOTS, `wake-${v.view}-${name}.png`), Buffer.from(data, "base64"));
    };
    /** The list and its open fold, up close. */
    const fold = () => app.run(`(() => { const c = document.querySelector('${COL}').getBoundingClientRect(), b = document.querySelector('${COL} .tfl[data-fold=snoozed]').getBoundingClientRect(), y = Math.max(0, document.querySelector('${COL} li.trw').getBoundingClientRect().top - 8); return { x: c.left, y, width: c.width, height: b.bottom + 8 - y }; })()`);
    const textAt = async (size) => {
      await app.run(`(__pillAppearance.changeDevice({ fontScale: ${Math.min(size, OFFERED)} }), new Promise((r) => setTimeout(() => r(true), 400)))`);
      if (size > OFFERED) await app.run(`(document.documentElement.style.setProperty('--u-scale', '${size / 100}'), new Promise((r) => setTimeout(() => r(true), 400)))`);
      assert.equal(await app.run("getComputedStyle(document.documentElement).getPropertyValue('--u-scale').trim() || '1'"), String(size / 100), `text at ${size}%`);
    };
    const faceOf = async (face) => {
      await app.run(`(__pillAppearance.changeAppearance({ ui_font: ${J(face)} }), true)`);
      await app.until(`(document.documentElement.dataset.uFont ?? 'instrument_sans') === ${J(face)}`, 10_000);
      await app.run(`new Promise((r) => setTimeout(() => document.fonts.ready.then(() => r(true)), 400))`);
    };
    try {
      const s = await seed(app);
      await app.until("localStorage.getItem('pill.locale.enabled') === '1'", 30_000);
      for (const lang of Object.keys(LANGS)) {
        hubCmd(app.hub, "member.set_ui_prefs", { locale: lang });
        await app.until(`document.documentElement.lang === ${J(LANGS[lang])}`, 20_000);
        for (const mode of SHOTS && lang !== "zh-TW" ? ["ink", "paper"] : ["ink"]) {
          for (const dir of lang === "en" ? ["ltr", "rtl"] : ["ltr"]) {
            const tag = `${v.view} ${lang} ${dir}`;
            await open(app, v, s, { mode, dir, lang });
            const got = await app.run(MEASURE(labels(lang)));
            measures[tag] = got;
            const name = `${lang}-${mode === "ink" ? "dark" : "light"}${dir === "rtl" ? "-rtl" : ""}`;
            await shoot(name);
            await shoot(`${name}-close`, await fold());
            if (!BEFORE) {
              hold(got, CLEAR, tag);
              for (const r of got) if (r.snoozed && (lang === "en" || r.full)) assert.ok(r.widest.room <= MOST, `${tag}: and the title keeps its room: ${J(r)}`);
            }
            if (!v.finger && dir === "ltr") {
              const { x, y } = await app.run(`(() => { const b = (${LI(DRAFTED)}).getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + 16 }; })()`);
              await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" });
              await sleep(300);
              const over = await app.run(`(() => { const li = ${LI(DRAFTED)}, seen = ${SEEN}; return { tray: seen(li.querySelector(':scope > .ra')), wake: seen(li.querySelector(':scope > .wk')), draft: seen(li.querySelector(':scope > .row > .dft')) }; })()`);
              if (!BEFORE) assert.deepEqual(over, { tray: true, wake: false, draft: false }, `${tag}: hovered, its actions in the wake time's place, and Draft gone with it`);
              await shoot(`${name}-hover-close`, await fold());
              await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: v.width - 200, y: 60, button: "none" });
              await sleep(200);
            }
            if (!BEFORE) {
              // Lit by a swipe or a sweep, Draft goes with the wake time; a count and a mark stand on the first line, before both.
              const lit = await app.run(`(() => { const li = ${LI(DRAFTED)}, seen = ${SEEN}, look = () => ['.wk', '.row > .dft'].map((q) => seen(li.querySelector(':scope > ' + q))); const rest = look(); li.dataset.sw = 'open'; const swiped = look(); delete li.dataset.sw; li.classList.add('swept'); const swept = look(); li.classList.remove('swept'); return { rest, swiped, swept }; })()`);
              assert.deepEqual(lit, { rest: [true, true], swiped: [false, false], swept: [false, false] }, tag);
              const ends = await app.run(`(() => { const li = ${LI(DRAFTED)}, row = li.querySelector(':scope > .row'), put = (c, w) => { const e = document.createElement('span'); e.className = c; e.textContent = w; row.append(e); return e; }; const rc = put('rc num', '3'), mk = put('mk', ''), b = (e) => e.getBoundingClientRect(), g = document.createRange(); g.selectNodeContents(row.querySelector('.one')); const l = g.getClientRects()[0], cy = (r) => (r.top + r.bottom) / 2, apart = (p, q) => p.right <= q.left + 0.5 || q.right <= p.left + 0.5 || p.bottom <= q.top + 0.5 || q.bottom <= p.top + 0.5; const t = document.createRange(); t.selectNodeContents(li.querySelector(':scope > .wk')); const all = [b(row.querySelector('.one')), b(rc), b(mk), t.getBoundingClientRect(), b(row.querySelector('.dft'))]; const out = { apart: all.every((p, i) => all.every((q, j) => i >= j || apart(p, q))), mark: Math.round((cy(b(mk)) - cy(l)) * 10) / 10, count: Math.round((cy(b(rc)) - cy(l)) * 10) / 10 }; rc.remove(); mk.remove(); return out; })()`);
              assert.ok(ends.apart && Math.abs(ends.mark) <= LEVEL && Math.abs(ends.count) <= LEVEL, `${tag}: a count and a mark on the first line, over nothing: ${J(ends)}`);
            }
            for (const { size, clear } of SIZES) {
              await textAt(size);
              const at = `${tag}, text at ${size}%`, sized = await app.run(MEASURE(labels(lang)));
              if (mode === "ink") measures[at] = sized;
              if (!BEFORE) {
                hold(sized, clear, at, size);
                for (const [i, r] of sized.entries()) if (r.snoozed) assert.ok(Math.abs(r.widest.wide / got[i].widest.wide - size / 100) < 0.08, `${at}: its words are that size: ${J(r)}`);
              }
              if (size > 100) await shoot(`${name}-${size}`);
              await shoot(`${name}-${size}-close`, await fold());
            }
            if (mode === "ink" && dir === "ltr") {
              for (const face of FACES) {
                await faceOf(face);
                for (const { size, clear } of [{ size: 100, clear: CLEAR }, ...SIZES]) {
                  await textAt(size);
                  const at = `${tag}, ${face} at ${size}%`, faced = (measures[at] = await app.run(MEASURE(labels(lang))));
                  if (!BEFORE) hold(faced, clear, at, size);
                }
              }
              await faceOf("instrument_sans");
            }
            await textAt(100);
          }
        }
      }
    } catch (e) {
      await shoot("failed").catch(() => {});
      throw e;
    } finally {
      if (SHOTS) writeFileSync(join(SHOTS, "wake-measures.json"), J(measures, null, 1));
      await app.close();
    }
  });
}
