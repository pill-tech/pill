// An ask on its own screen, for the UI gate's visual pass, each in Ink (Dark) and Paper (Light): what a selection
// offers and the cite box with a comment typed, at 1440x900 (a mouse), 834x1194 and 390x844 (a finger), Back in sight;
// and a pop-out window at 520x780 and 960x780, its ask popped out itself (no Back) and read in full over its thread
// (Back). The same toolbar and cite box on an answer in a thread, which shares them. The cite box over an iPad's keys,
// each way round, with no answer bar under it. The running app on a real hub. Not a
// test (`ask-read-in-full.test.mjs` is):
//
//   CHROME=… node test/ask-cite-back-shots.mjs <folder>
//
// Writes <folder>/*.png and <folder>/notes.json; exits 1 when a state was not reached or something ran off the screen.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { BAR_ICON, CELLS, IN_ASK, IPADS, answerBar, askView, barIconWrong, cardOf, device, hubOf, keysDown, keysUp, offered, openAt, raiseAsk, select, typeInto } from "./ask-cite-lib.mjs";

const J = JSON.stringify;
/** Words of the seeded thread's answer that are picked. */
const IN_THREAD = "once its gateway restarts";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "ask-cite-back-shots");
mkdirSync(out, { recursive: true });
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];

const notes = [];
const missed = [];
const app = await openApp({ width: 1440, height: 900, threads: 1, hover: true });
await app.listen();

const MEASURE = `(() => {
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]; };
  // The column the words are read in: the ask's body, or the thread's scroller inside its padding.
  // A thread's cite box has its pane's room, not the column's (cite-popover-lib.mjs measures it).
  const col = document.querySelector('.main.akv .akv-b') ?? (document.querySelector('.slm.cit') ? null : document.querySelector('.th>.msgs'));
  const column = col && (() => { const s = getComputedStyle(col), l = col.getBoundingClientRect().left + col.clientLeft; return [Math.round(l + parseFloat(s.paddingLeft)), Math.round(l + col.clientWidth - parseFloat(s.paddingRight))]; })();
  const bar = document.querySelector('.pob')?.getBoundingClientRect(), main = document.querySelector('.pob-main')?.getBoundingClientRect();
  return {
    viewport: [innerWidth, innerHeight],
    column,
    barAir: bar && main ? [main.top - bar.top, bar.bottom - main.bottom] : null,
    barIcon: bar ? ${BAR_ICON} : null,
    back: box(document.querySelector('.main.akv .akv-bk')),
    sideBack: box([document.querySelector('.app.r27 > .sh > .sh-back')].find((e) => e?.getClientRects().length)),
    stepper: !!document.querySelector('.main.akv :is(.akv-sp, .rq-bar)'),
    menu: box(document.querySelector('.slm')),
    drawn: box(document.querySelector('.slm :is(.slb, .slc)')),
    controls: [...document.querySelectorAll('.slm button')].filter((b) => b.getClientRects().length).map(box),
    over: document.documentElement.scrollWidth - innerWidth,
    out: (() => { const t = document.querySelector('.slr textarea')?.getBoundingClientRect(), w = document.querySelector('.slr')?.getBoundingClientRect(); return t ? Math.round(t.bottom - w.bottom) : 0; })(),
  };
})()`;
async function shoot(tag, check = () => []) {
  await app.run(`document.fonts.ready.then(() => true)`);
  await sleep(500);
  await app.shot(join(out, `${tag}.png`));
  const m = await app.run(MEASURE);
  notes.push({ shot: tag, ...m });
  if (m.over > 1) missed.push(`${tag}: ${m.over}px past the window`);
  if (m.menu && (m.menu[0] < 0 || m.menu[1] < 0 || m.menu[0] + m.menu[2] > m.viewport[0] || m.menu[1] + m.menu[3] > m.viewport[1])) missed.push(`${tag}: the selection's box is off the screen: ${J(m.menu)}`);
  if (m.menu && m.column && (m.menu[0] < m.column[0] - 1 || m.menu[0] + m.menu[2] > m.column[1] + 1)) missed.push(`${tag}: the selection's box is out of its column ${J(m.column)}: ${J(m.menu)}`);
  if (m.menu && J(m.menu) !== J(m.drawn)) missed.push(`${tag}: something stands round the selection's box: ${J([m.menu, m.drawn])}`);
  if (m.barAir?.some((a) => a < 1)) missed.push(`${tag}: Open in main touches its bar's edge: ${J(m.barAir)}`);
  if (m.barAir && barIconWrong(m.barIcon)) missed.push(`${tag}: ${barIconWrong(m.barIcon)}`);
  if (m.out > 0) missed.push(`${tag}: the comment runs ${m.out}px out of its row`);
  for (const p of check(m)) missed.push(`${tag}: ${p}`);
}
const COMMENT = `document.querySelector('.slm .slc textarea')`;
/** What the selection offers, then the cite box empty and with a comment typed: `<at>-1-toolbar` to `-3-cite-comment`. */
async function shootCite(at, words, check) {
  await app.until(`!!${offered("Cite")}`, 5_000);
  await shoot(`${at}-1-toolbar`, check);
  await app.run(`${offered("Cite")}.click()`);
  await app.until(`!!${COMMENT}`, 5_000);
  await shoot(`${at}-2-cite-empty`, check);
  await app.run(typeInto(COMMENT, words));
  await shoot(`${at}-3-cite-comment`, check);
}
/** One Back with an ask open (#38479): the ask's own on a phone, the sidebar's elsewhere. */
const oneBack = (d, m) => (!!m.back === (d.name === "phone") && !!m.sideBack === (d.name !== "phone") ? [] : [`not one Back: the ask's ${J(m.back)}, the sidebar's ${J(m.sideBack)}`]);
/** A finger's controls under 44. */
const small = (d, m) => (d.finger ? m.controls.filter((c) => c[2] < 44 || c[3] < 44).map((c) => `a control under 44: ${J(c)}`) : []);
const tried = (tag, fn) => fn().catch((e) => void missed.push(`${tag}: ${String(e?.message ?? e).slice(0, 300)}`));

try {
  const hub = hubOf(app);
  const project = app.world.projects[0];
  hub.cmd("thread.create", { project, title: "Launch planning", harness: "claude-code" });
  const thread = hub.rows("thread").find((r) => r.title === "Launch planning").id;
  const title = "Pick the launch week";
  const { ask } = raiseAsk(hub, { project, thread, title });
  const threadHash = `#/p/${project}/t/${thread}`;
  const askHash = `#/p/${project}/inbox/${ask}`;
  const view = askView(ask);
  const readInFull = async (mode, pop) => {
    await openAt(app, threadHash, { mode, pop });
    await app.until(`!!${cardOf(title)}?.querySelector('.rdl .lk')`, 20_000);
    await app.run(`${cardOf(title)}.querySelector('.rdl .lk').click()`);
    await app.until(`!!${view}?.querySelector('.akq')`, 20_000);
  };

  for (const d of CELLS) {
    await device(app, d);
    for (const [mode, light] of MODES) {
      const at = `${d.name}-${d.width}x${d.height}-${light}`;
      await tried(at, async () => {
        await readInFull(mode, false);
        await app.until(select(`${view}.querySelector('.akv-b')`, IN_ASK, "nearest"), 10_000);
        await shootCite(at, "Which week is cheaper, and does the venue still hold both if we answer on Thursday?", (m) => [...oneBack(d, m), ...small(d, m)]);
        await app.run(`document.querySelector('.slm form.slc').requestSubmit()`);
        await app.until(`!document.querySelector('.slm')`, 5_000);
        await shoot(`${at}-4-cited`);
      });
    }
  }

  // An iPad's keys up under the comment, each way round: the box on them, the answer bar gone from under it.
  for (const d of IPADS) {
    await device(app, d);
    for (const [mode, light] of MODES) {
      const at = `${d.name}-${d.width}x${d.height}-${light}-keys`;
      await tried(at, async () => {
        await readInFull(mode, false);
        await app.until(select(`${view}.querySelector('.akv-b')`, IN_ASK, "nearest"), 10_000);
        await app.until(`!!${offered("Cite")}`, 5_000);
        await app.run(`${offered("Cite")}.click()`);
        await app.until(`!!${COMMENT}`, 5_000);
        await app.run(typeInto(COMMENT, "Which week is cheaper, and does the venue still hold both if we answer on Thursday?"));
        await app.run(keysUp(d.seen));
        await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
        await sleep(400);
        const bar = await app.run(answerBar(view));
        await shoot(at, (m) => [...small(d, m), ...(bar ? [`the answer bar shows under the comment: ${J(bar)}`] : []), ...(m.menu && m.menu[1] + m.menu[3] > d.seen ? ["the box runs under the keys"] : [])]);
        await app.run(keysDown);
      });
    }
  }

  /** Picks the answer's words, in sight: a thread still settling at its end goes back to it, away from them. */
  const pickInThread = async () => {
    const pane = `document.querySelector('.th>.msgs')`;
    for (let i = 0; i < 10; i++) {
      for (let was = "", same = 0; same < 5; await sleep(150)) {
        const now = await app.run(`(({ scrollHeight, clientHeight, scrollTop }) => [scrollHeight, clientHeight, Math.round(scrollTop)].join())(${pane})`);
        same = now === was ? same + 1 : 0;
        was = now;
      }
      await app.until(select(pane, IN_THREAD), 10_000);
      await sleep(700);
      if (await app.run(`(() => { const s = getSelection(); if (!s.rangeCount || s.isCollapsed) return false; const r = s.getRangeAt(0).getBoundingClientRect(), p = ${pane}.getBoundingClientRect(), m = document.querySelector('.slm')?.getBoundingClientRect(); return r.top >= p.top && r.bottom <= p.bottom && !!m && m.top >= 0; })()`)) return;
    }
    throw new Error("the words picked never stayed in sight");
  };
  // An answer's words in a thread: the seeded one, once its last words are in.
  for (const d of CELLS) {
    await device(app, d);
    for (const [mode, light] of MODES) {
      const at = `thread-${d.name}-${d.width}x${d.height}-${light}`;
      await tried(at, async () => {
        await openAt(app, `#/p/${project}/t/${app.world.threads[0]}`, { mode });
        await app.until(`[...document.querySelectorAll('.msgs .ag p')].some((p) => p.textContent.includes(${J(IN_THREAD)}))`, 30_000);
        await pickInThread();
        await shootCite(at, "Is this written down anywhere, or do we only know it from here?", (m) => small(d, m));
      });
    }
  }

  for (const [name, width, height] of [["narrow", 520, 780], ["wide", 960, 780]]) {
    await device(app, { width, height, finger: false });
    for (const [mode, light] of MODES) {
      const at = `popout-${name}-${width}x${height}-${light}`;
      await tried(at, async () => {
        await openAt(app, askHash, { mode, pop: true });
        await app.until(`!!${view}?.querySelector('.akq')`, 20_000);
        await shoot(`${at}-1-direct`, (m) => (m.back || m.stepper ? ["a Back or a stepper on an ask popped out itself"] : []));
        await readInFull(mode, true);
        await shoot(`${at}-2-over-its-thread`, (m) => [...(m.back ? [] : ["no Back"]), ...(m.stepper ? ["a stepper"] : [])]);
      });
    }
  }

  // The same bar for a project with a glyph, and one with its letter alone.
  await device(app, { width: 520, height: 780, finger: false });
  for (const [name, tag] of [["Harbor launch", "glyph"], ["Field notes", "letter"]]) {
    const of = hub.rows("project").find((p) => p.name === name).id;
    hub.cmd("thread.create", { project: of, title: `Week for ${name}`, harness: "claude-code" });
    const on = hub.rows("thread").find((r) => r.title === `Week for ${name}`).id;
    const its = raiseAsk(hub, { project: of, thread: on, title: `Pick a week for ${name}` }).ask;
    for (const [mode, light] of MODES) {
      const at = `popout-narrow-520x780-${light}-3-${tag}`;
      await tried(at, async () => {
        await openAt(app, `#/p/${of}/inbox/${its}`, { mode, pop: true });
        await app.until(`!!${askView(its)}?.querySelector('.akq') && !!document.querySelector('.pob .pob-pi')`, 20_000);
        await shoot(at);
      });
    }
  }
} finally {
  writeFileSync(join(out, "notes.json"), J({ notes, missed, errors: app.said.filter((x) => x.level === "error").map((x) => String(x.text).slice(0, 200)) }, null, 2));
  await app.close();
}
console.log(`${notes.length} pictures; ${missed.length ? `missed:\n${missed.join("\n")}` : "nothing missed"}`);
process.exit(missed.length ? 1 : 0);
