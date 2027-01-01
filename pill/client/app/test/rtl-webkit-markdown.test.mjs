// Markdown's to-do lists and tables right to left, in Chrome and in WebKit, the engine of the Mac app, an iPhone and an
// iPad (Review 2 of RTL Wave 2, waves/active #64914). WebKit swaps the room at the start and the end of a block with
// `unicode-bidi: plaintext` on each line that reads left to right: an English to-do's box was drawn over its last letters
// and an English cell stood 12 or 20px off its column's edge, neither of which Chrome shows. So the words alone are
// isolated (md/ownWay.ts), and this measures what is drawn, in each engine, in the real app on the demo hub:
//
//   - a wiki doc, and a reply in a thread: tight, loose, wrapped, nested and numbered to-dos, English and Arabic. Right to
//     left each box stands on its item's start edge as near its words as left to right, never over them; each cell's
//     words on their cell's start edge, a column of figures on its end; each line in its own order;
//   - left to right a cell has no isolate, and a to-do's does nothing: every letter stands where it does with it taken out.
//     The page turned while they stand there, each way;
//   - a reply that streams in, letter by letter: no box over a word on the way, the caret after the last words, and the
//     same page at the end as the words drawn at once.
//
//   CHROME=… PLAYWRIGHT_DIR=<folder with node_modules/playwright and its WebKit> node --test test/rtl-webkit-markdown.test.mjs
//
// Without PLAYWRIGHT_DIR the WebKit half is skipped, and says so. `RTL_ENGINE_SHOTS=<folder>` keeps pictures of the wiki doc
// and the reply at every size, Dark and Light.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;

// ------------------------------------------------------------------------------------------------- the hooks alone

const { todoHook, cellHook } = await load("md/ownWay");
const BOX = '<input data-markdown="input" disabled="" type="checkbox" readonly="">';
const li = (inner) => `<li data-markdown="li">${inner}</li>`;

test("a to-do's words are isolated run by run, its lists, code and paragraphs left as they are", () => {
  assert.equal(todoHook(li(`${BOX} Roll <strong>back</strong>.`)), `<li class="md-todo" data-markdown="li">${BOX} <bdi class="md-own">Roll <strong>back</strong>.</bdi></li>`);
  // A nested list, code and a rule between two runs of words: the runs alone are wrapped.
  const list = '<ul data-markdown="ul">\n<li data-markdown="li">in</li>\n</ul>';
  const code = '<div data-markdown="code-block"><pre><code>x</code></pre></div>';
  assert.equal(todoHook(li(`${BOX} one\n${list}\n${code}\ntwo<hr>three`)), `<li class="md-todo" data-markdown="li">${BOX} <bdi class="md-own">one</bdi>\n${list}\n${code}\n<bdi class="md-own">two</bdi><hr><bdi class="md-own">three</bdi></li>`);
  // Loose: the box and its words in the item's first paragraph; the next paragraph is one like any other.
  assert.equal(
    todoHook(`<li data-markdown="li">\n<p data-markdown="p">${BOX} one</p>\n<p data-markdown="p">two</p>\n</li>`),
    `<li class="md-todo" data-markdown="li">\n<p class="md-todo" data-markdown="p">${BOX} <bdi class="md-own">one</bdi></p>\n<p data-markdown="p">two</p>\n</li>`,
  );
  for (const same of [li("plain"), li(`words, then ${BOX}`), li(""), li(`<p data-markdown="p">plain</p>`)]) assert.equal(todoHook(same), same);
  assert.equal(todoHook(li(BOX)), `<li class="md-todo" data-markdown="li">${BOX}</li>`, "no words yet, no isolate");
});

test("a cell's words are isolated, an empty cell left empty", () => {
  assert.equal(cellHook('<td data-markdown="td" style="text-align:right">8 <code>s</code></td>'), '<td data-markdown="td" style="text-align:right"><bdi class="md-own">8 <code>s</code></bdi></td>');
  assert.equal(cellHook('<th data-markdown="th">Step</th>'), '<th data-markdown="th"><bdi class="md-own">Step</bdi></th>');
  assert.equal(cellHook('<td data-markdown="td"></td>'), '<td data-markdown="td"></td>');
});

// ------------------------------------------------------------------------------------------------- live

const AR = "\u0634\u063a\u0651\u0644 \u0627\u0644\u0623\u0645\u0631 build \u0645\u0631\u0629 \u0648\u0627\u062d\u062f\u0629.";
const AR_LONG = Array(9).fill("\u0634\u063a\u0651\u0644 \u0627\u0644\u0623\u0645\u0631 \u0645\u0631\u0629 \u0648\u0627\u062d\u062f\u0629").join(" ") + ".";
const LONG = "Tell each team that holds a machine on the old version what moves next, who moves it and when, and wait for every one of them to say yes before the next roll starts. Then write it down.";
const LISTS = [
  "- [x] Drain the edge first.",
  "- [ ] Is the queue empty? Then roll.",
  `- [ ] ${AR}`,
  `- [ ] ${LONG}`,
  `- [ ] ${AR_LONG}`,
  "- [ ] Move three machines.",
  "  - [ ] The first one, by hand.",
  `  - [x] ${AR}`,
  "    - [ ] Then its twin.",
  "- A plain item, no box.",
  "",
  "And after it:",
  "",
  "- [ ] Tell the team it is done.",
  "",
  `- [x] ${AR}`,
  "",
  `- [ ] ${LONG}`,
  "",
  "  A second paragraph of the same item.",
  "",
  "1. [ ] Count them again.",
  "2. [x] Close it.",
];
const TABLE = [
  `| Step | Note | \u0627\u0644\u062d\u0627\u0644\u0629 | Machines | Who |`,
  "| --- | --- | --- | --- | --- |",
  `| Roll back | Takes 8 s. | ${AR} | 14 | Hive. |`,
  `| ${AR} | ${LONG} | \u062a\u0645 | 3 | Sam, then Cobalt. |`,
  "| Close it. | \u062a\u0645 | Done. | 120 | \u062a\u0645 |",
];
const BODY = ["## Rolling back", "", "Read it all first, then start.", "", ...TABLE, "", "Before the next one:", "", ...LISTS].join("\n");
const SLUG = "rtl/to-dos-and-tables";
const TITLE = "To-dos and tables";
const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

/** In the page: `root`'s to-dos, cells and other blocks, as drawn. */
const READ = (root) => `(() => {
  const RTLCH = /[\\u0590-\\u08FF\\uFB1D-\\uFDFF\\uFE70-\\uFEFF]/;
  const root = document.querySelector(${J(root)}), rtl = getComputedStyle(root).direction === 'rtl';
  const chars = (el, skip) => {
    const out = [], walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let t = walk.nextNode(); t; t = walk.nextNode()) {
      if (skip && t.parentElement.closest(skip) !== el.closest(skip)) continue;
      for (let i = 0; i < t.length; i++) {
        if (/\\s/.test(t.data[i])) continue;
        const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1);
        const b = r.getBoundingClientRect();
        if (b.width > 0) out.push({ c: t.data[i], l: b.left, r: b.right, t: b.top, b: b.bottom });
      }
    }
    return out;
  };
  const lines = (cs) => { const out = []; for (const c of cs) { const at = out.find((l) => l[0].t < c.b - 2 && c.t < l[0].b - 2); if (at) at.push(c); else out.push([c]); } return out; };
  const start = (l) => (rtl ? Math.max(...l.map((x) => x.r)) : Math.min(...l.map((x) => x.l)));
  const said = (el) => el.textContent.trim().replace(/\\s+/g, ' ').slice(0, 36);
  // A line of one script reads from its first letter to its last, its full stop at its end.
  const order = (cs) => {
    const ar = RTLCH.test(cs[0].c), ls = lines(cs), first = ls[0], last = ls.at(-1), end = cs.at(-1);
    return (ar ? !first.some((x) => x.r > first[0].r + 0.5) && !last.some((x) => x.l < end.l - 0.5) : !first.some((x) => x.l < first[0].l - 0.5) && !last.some((x) => x.r > end.r + 0.5));
  };
  const inner = (el) => { const c = getComputedStyle(el), r = el.getBoundingClientRect(); return [r.left + parseFloat(c.paddingLeft) + parseFloat(c.borderLeftWidth), r.right - parseFloat(c.paddingRight) - parseFloat(c.borderRightWidth)]; };
  const todos = [...root.querySelectorAll('input[type=checkbox]')].map((box) => {
    const li = box.closest('li'), words = box.parentElement.querySelector(':scope > .md-own'), cs = words ? chars(words) : [];
    if (!cs.length) return { words: said(li), missing: true };
    const b = box.getBoundingClientRect(), [l, r] = inner(li), ls = lines(cs);
    const over = cs.some((x) => x.l < b.right - 0.5 && x.r > b.left + 0.5 && x.t < b.bottom - 0.5 && x.b > b.top + 0.5);
    return { words: said(words), arabic: RTLCH.test(cs[0].c), loose: box.parentElement !== li, lines: ls.length, edge: rtl ? r - b.right : b.left - l, gap: rtl ? b.left - start(ls[0]) : start(ls[0]) - b.right, top: b.top - ls[0][0].t, wrapped: ls.slice(1).map((x) => (rtl ? r - start(x) : start(x) - l)), over, order: order(cs) };
  });
  const cells = [...root.querySelectorAll('th, td')].map((c) => {
    const cs = chars(c), [l, r] = inner(c), fig = c.hasAttribute('data-fig');
    return { words: said(c), arabic: cs.length ? RTLCH.test(cs[0].c) : false, fig, off: Math.max(...lines(cs).map((x) => (fig ? (rtl ? Math.min(...x.map((y) => y.l)) - l : r - Math.max(...x.map((y) => y.r))) : (rtl ? r - start(x) : start(x) - l)))), order: order(cs) };
  });
  const prose = [...root.querySelectorAll('p, li, h2')].filter((e) => !e.matches('.md-todo') && !e.querySelector('p, li')).map((e) => { const cs = chars(e), [l, r] = inner(e); return { words: said(e), off: Math.max(...lines(cs).map((x) => (rtl ? r - start(x) : start(x) - l))), order: order(cs) }; });
  const held = root.querySelectorAll(':is(th, td) > .md-own').length;
  const own = [...root.querySelectorAll('.md-own')].map((e) => { const c = getComputedStyle(e); return c.direction + '/' + c.unicodeBidi; });
  const blocks = [...root.querySelectorAll('.md-todo, th, td')].map((e) => { const c = getComputedStyle(e); return c.direction + '/' + c.unicodeBidi; });
  return { rtl, todos, cells, held, prose, own: [...new Set(own)].sort(), blocks: [...new Set(blocks)].sort() };
})()`;

/** In the page: every letter's place, then again with the isolates taken out and their words left; put back after. */
const INERT = (root) => `(() => {
  const root = document.querySelector(${J(root)});
  const at = () => { const out = [], walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT); for (let t = walk.nextNode(); t; t = walk.nextNode()) for (let i = 0; i < t.length; i++) { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); const b = r.getBoundingClientRect(); out.push([t.data[i], b.left, b.top, b.width, b.height]); } return out; };
  const withThem = at(), put = [];
  for (const o of root.querySelectorAll('.md-own')) { const kids = [...o.childNodes], here = document.createComment(''); o.before(here); here.after(...kids); o.remove(); put.push(() => { here.before(o); o.append(...kids); here.remove(); }); }
  const without = at();
  put.forEach((f) => f());
  const moved = withThem.filter((a, i) => !without[i] || a[0] !== without[i][0] || a.slice(1).some((v, k) => Math.abs(v - without[i][k + 1]) > 0.05));
  return { isolates: put.length, letters: withThem.length, same: withThem.length === without.length, moved: moved.length, first: moved.slice(0, 3) };
})()`;

/** What is wrong with one reading, each said. */
function faults(at, now, ltr, { figures = 0 } = {}) {
  const bad = [];
  const say = (x) => bad.push(`${at}: ${x}`);
  if (now.todos.length !== 14 || now.todos.filter((x) => x.arabic).length < 3 || now.todos.filter((x) => x.loose).length < 3 || now.todos.filter((x) => x.lines > 1).length < (at.includes("desktop") ? 0 : 3)) say(`not the to-dos it should read: ${J(now.todos)}`);
  if (now.cells.length !== 20 || now.cells.filter((x) => x.fig).length !== figures) say(`not the cells it should read: ${J(now.cells)}`);
  if (now.held !== (now.rtl ? 20 : 0)) say(`${now.held} cells' words are isolated`);
  now.todos.forEach((x, i) => {
    if (x.missing) return say(`"${x.words}" has no words by its box`);
    if (x.over) say(`the box of "${x.words}" is drawn over its words`);
    if (x.gap < 4 || x.gap > 12) say(`the box of "${x.words}" stands ${x.gap.toFixed(1)}px off its words`);
    if (x.edge < -0.5 || x.edge > 6) say(`the box of "${x.words}" stands ${x.edge.toFixed(1)}px in from its item's start edge`);
    if (Math.abs(x.edge - now.todos[0].edge) > 0.6) say(`the box of "${x.words}" is out of the column (${x.edge.toFixed(1)}px in, the first ${now.todos[0].edge.toFixed(1)})`);
    if (x.wrapped.some((w) => Math.abs(w) > 1.5)) say(`a wrapped line of "${x.words}" is off the item's start edge: ${J(x.wrapped)}`);
    if (now.rtl && !x.order) say(`"${x.words}" is out of its order`);
    const l = ltr?.todos[i];
    if (l && (Math.abs(x.gap - l.gap) > 2 || Math.abs(x.edge - l.edge) > 1.5 || Math.abs(x.top - l.top) > 1)) say(`the box of "${x.words}" is not where it stands left to right: ${J([x.edge, x.gap, x.top])} against ${J([l.edge, l.gap, l.top])}`);
  });
  for (const x of now.cells) {
    if (Math.abs(x.off) > 1.5) say(`the cell "${x.words}" stands ${x.off.toFixed(1)}px off its ${x.fig ? "end" : "start"} edge`);
    if (now.rtl && !x.order) say(`the cell "${x.words}" is out of its order`);
  }
  if (now.rtl)
    for (const x of now.prose) {
      if (Math.abs(x.off) > 1.5) say(`"${x.words}" stands ${x.off.toFixed(1)}px off the start edge`);
      if (!x.order) say(`"${x.words}" is out of its order`);
    }
  const way = now.rtl ? "rtl" : "ltr";
  // The isolate never turns what is in it, and no block that holds a box or room is `plaintext`.
  if (now.own.some((x) => !x.startsWith(`${way}/`)) || (!now.rtl && J(now.own) !== J(["ltr/normal"]))) say(`the isolates are ${J(now.own)}`);
  if (now.blocks.some((x) => !x.startsWith(`${way}/`) || x.endsWith("plaintext"))) say(`the to-dos' and cells' blocks are ${J(now.blocks)}`);
  return bad;
}
const px = (all) => (all.length ? `${Math.min(...all).toFixed(1)} to ${Math.max(...all).toFixed(1)}px` : "none");
const tell = (at, r) =>
  console.log(`${at}: ${r.todos.length} to-dos, English gap ${px(r.todos.filter((x) => !x.arabic).map((x) => x.gap))}, Arabic ${px(r.todos.filter((x) => x.arabic).map((x) => x.gap))}, box in ${px(r.todos.map((x) => x.edge))}, height ${px(r.todos.map((x) => x.top))}; ${r.cells.length} cells, English off the edge ${px(r.cells.filter((x) => !x.arabic).map((x) => x.off))}, Arabic ${px(r.cells.filter((x) => x.arabic).map((x) => x.off))}; isolates ${r.own}`);

const HUB = resolve(here, "../../../target/release/pill-hub");
const skip = (!process.env.CHROME && "CHROME is not set") || (!existsSync(HUB) && "no pill-hub build") || (!existsSync(resolve(here, "../dist")) && "no build");
const shots = process.env.RTL_ENGINE_SHOTS ? resolve(process.env.RTL_ENGINE_SHOTS) : null;

let app = null;
let project = "";
const stop = new AbortController();
before(async () => {
  if (skip) return;
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./rtl-bidi-probe.mjs");
  app = await openApp({ quiet: true, signal: stop.signal });
  project = app.world.projects[0];
  cmd(app.hub, "wiki.write", { project, slug: SLUG, title: TITLE, summary: "Rolling back in 3 steps.", body: BODY, expected_version: 0, change_summary: "New doc" });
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

const laid = (page) => page.evaluate(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => r(true), 60)))))`);
const turn = async (page, dir) => (await page.evaluate(`(document.documentElement.dir = ${J(dir)}, true)`), laid(page));
const WIKI = ".wk-md[data-markdown=root]";
const REPLY = "#rtl-reply [data-markdown=root]";

async function openAt(browser, view, mode) {
  const ctx = await browser.newContext({ viewport: { width: view.width, height: view.height }, deviceScaleFactor: 2, hasTouch: view.finger, isMobile: view.finger });
  await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
  const page = await ctx.newPage();
  await page.goto(`http://127.0.0.1:${app.port}/?mode=${mode}#/p/${encodeURIComponent(project)}/wiki/${encodeURIComponent(SLUG)}`);
  const there = `document.querySelectorAll(${J(`${WIKI} td`)}).length === 15 && document.documentElement.dataset.mode === ${J(mode)}`;
  await page.waitForFunction(there, null, { timeout: 40_000, polling: 100 });
  await laid(page);
  return { page, close: () => ctx.close() };
}
/** Words mounted as a reply in a thread's turns, over the page. */
const mount = (page, props) =>
  page.evaluate(`(() => {
    window.__rtl?.stop(); document.getElementById('rtl-reply')?.remove();
    const host = document.createElement('div');
    host.id = 'rtl-reply';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--u-ground)';
    host.innerHTML = '<div class="th"><div class="msgs"><div data-col style="max-width:720px;margin:0 auto;display:grid;grid-template-columns:minmax(0,1fr)"></div></div></div>';
    document.querySelector('.bd .pd').append(host);
    window.__rtl = __pillWords.mount(host.querySelector('[data-col]'), ${J(props)});
    return true;
  })()`);
/** The page right to left at its table and, where they are under the first screen, at its to-dos. */
async function pictures(page, root, name, todos) {
  await turn(page, "rtl");
  for (const [part, sel] of [["", ".pz-tw"], ...(todos ? [["-todos", "input[type=checkbox]"]] : [])]) {
    await page.evaluate(`(document.querySelector(${J(root)}).querySelector(${J(sel)}).scrollIntoView({ block: 'start' }), true)`);
    await laid(page);
    await page.screenshot({ path: join(shots, `${name}${part}.png`) });
  }
}

for (const engine of ["chrome", "webkit"]) {
  const off = skip || (engine === "webkit" && !process.env.PLAYWRIGHT_DIR && "PLAYWRIGHT_DIR is not set: WebKit is not measured");

  test(`${engine}: to-dos and tables, a wiki doc's and a reply's, stand on the start edge right to left, and left to right as they ever did`, { skip: off, timeout: 420_000 }, async () => {
    const browser = await launch(engine);
    const bad = [];
    try {
      console.log(`${engine} ${browser.version()}`);
      for (const view of VIEWS)
        for (const mode of shots ? ["ink", "paper"] : ["ink"]) {
          const { page, close } = await openAt(browser, view, mode);
          try {
            for (const [name, root, figures] of [["wiki", WIKI, 0], ["reply", REPLY, 4]]) {
              if (name === "reply") {
                await mount(page, { text: BODY });
                await page.waitForFunction(`document.querySelectorAll(${J(`${REPLY} td[data-fig]`)}).length === 3`, null, { timeout: 20_000 });
              }
              const at = `${engine} ${view.name} ${name}`;
              // The pictures first, of the page as it was drawn: the reading below takes the isolates out and puts them back.
              if (shots) await pictures(page, root, `${engine}-${name}-${view.name}-${mode === "ink" ? "dark" : "light"}-rtl`, view.name !== "desktop");
              await turn(page, "ltr");
              const ltr = await page.evaluate(READ(root));
              const inert = await page.evaluate(INERT(root));
              if (inert.isolates !== 14 || !inert.same || inert.moved) bad.push(`${at}: left to right the isolates move letters: ${J(inert)}`);
              tell(`${at} ltr`, ltr);
              bad.push(...faults(`${at} ltr`, ltr, null, { figures }));
              await turn(page, "rtl");
              const rtl = await page.evaluate(READ(root));
              tell(`${at} rtl`, rtl);
              bad.push(...faults(`${at} rtl`, rtl, ltr, { figures }));
              await turn(page, "ltr");
              bad.push(...faults(`${at} back ltr`, await page.evaluate(READ(root)), ltr, { figures }));
              await turn(page, "rtl");
            }
          } finally {
            await close();
          }
        }
    } finally {
      await browser.close();
    }
    assert.deepEqual(bad, [], bad.join("\n"));
  });

  test(`${engine}: a reply that streams in right to left keeps each box off its words, its caret after them, and ends as if drawn at once`, { skip: off, timeout: 240_000 }, async () => {
    const browser = await launch(engine);
    try {
      const { page, close } = await openAt(browser, VIEWS[2], "ink");
      try {
        await turn(page, "rtl");
        const text = [...TABLE.slice(0, 3), "", ...LISTS.slice(0, 3), ...LISTS.slice(5, 8), "", "Then:", "", "- [ ] Tell the team.", "", `- [x] ${AR}`].join("\n");
        await mount(page, { text: "", live: true });
        const got = await page.evaluate(`(async () => {
          const text = ${J(text)}, over = [], astray = [];
          let boxes = 0, carets = 0;
          for (let n = 2; n <= text.length; n += 3) {
            __rtl.set({ text: text.slice(0, n) });
            await new Promise((r) => requestAnimationFrame(() => r()));
            const root = document.querySelector(${J(REPLY)});
            const caret = root.querySelector('[data-markdown=caret]'), beside = caret?.previousSibling;
            if (caret?.parentElement.closest('.md-own')) carets++;
            if (beside?.nodeType === 1 && beside.matches('.md-own')) astray.push(text.slice(Math.max(0, n - 20), n));
            for (const box of root.querySelectorAll('input[type=checkbox]')) {
              const words = box.parentElement.querySelector(':scope > .md-own');
              if (!words) continue;
              boxes++;
              const b = box.getBoundingClientRect(), range = document.createRange();
              range.selectNodeContents(words);
              if ([...range.getClientRects()].some((r) => r.width > 1 && r.left < b.right - 0.5 && r.right > b.left + 0.5 && r.top < b.bottom - 0.5 && r.bottom > b.top + 0.5)) over.push(words.textContent);
            }
          }
          __rtl.set({ text, live: false });
          await new Promise((r) => setTimeout(r, 600));
          window.__streamed = document.querySelector(${J(REPLY)}).cloneNode(true);
          return { boxes, carets, over, astray };
        })()`);
        await mount(page, { text });
        await page.waitForFunction(`document.querySelectorAll(${J(`${REPLY} input[type=checkbox]`)}).length === 8`, null, { timeout: 20_000 });
        await laid(page);
        const same = await page.evaluate(`(() => {
          const bare = (root) => { const c = root.cloneNode(true), walk = document.createTreeWalker(c, NodeFilter.SHOW_COMMENT), out = []; while (walk.nextNode()) out.push(walk.currentNode); out.forEach((x) => x.remove()); c.normalize(); return c; };
          const a = bare(window.__streamed), b = bare(document.querySelector(${J(REPLY)}));
          return { ok: a.isEqualNode(b), streamed: a.innerHTML, once: b.innerHTML };
        })()`);
        console.log(`${engine}: ${got.boxes} boxes read as it streamed, the caret in its words ${got.carets} times`);
        assert.ok(got.boxes > 200 && got.carets > 40, `too little read on the way: ${J([got.boxes, got.carets])}`);
        assert.deepEqual(got.over, [], "a box over its words on the way");
        assert.deepEqual(got.astray, [], "the caret beside the words' isolate, not in it");
        assert.ok(same.ok, `streamed in, not as drawn at once:\n${same.streamed}\n\n${same.once}`);
        // The page turned three times while a longer table streams in: at the end, the same again.
        const longer = [...TABLE, "", ...LISTS].join("\n");
        await turn(page, "ltr");
        await mount(page, { text: "", live: true });
        const turns = await page.evaluate(`(async () => {
          const text = ${J(longer)}, root = () => document.querySelector(${J(REPLY)}), held = [];
          const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
          const table = text.indexOf('\\n\\n'), at = { [Math.floor(table / 2)]: 'rtl', [Math.floor(table * 0.7)]: 'ltr', [Math.floor(table * 0.9)]: 'rtl' };
          for (let n = 1; n <= text.length; n++) {
            __rtl.set({ text: text.slice(0, n) });
            if (at[n]) {
              document.documentElement.dir = at[n];
              await frame();
              held.push([at[n], root().querySelectorAll('th, td').length, root().querySelectorAll(':is(th, td) > .md-own').length]);
            }
            if (n % 5 === 0) await frame();
          }
          __rtl.set({ text, live: false });
          await new Promise((r) => setTimeout(r, 600));
          window.__turned = root().cloneNode(true);
          return held;
        })()`);
        assert.equal(turns.length, 3, J(turns));
        for (const [dir, cells, own] of turns) assert.ok(cells > 4 && (dir === "rtl" ? own > 4 : own === 0), `turned ${dir} as it streamed: ${J(turns)}`);
        await mount(page, { text: longer });
        await page.waitForFunction(`document.querySelectorAll(${J(`${REPLY} input[type=checkbox]`)}).length === 14`, null, { timeout: 20_000 });
        await laid(page);
        const again = await page.evaluate(`(() => {
          const bare = (root) => { const c = root.cloneNode(true), walk = document.createTreeWalker(c, NodeFilter.SHOW_COMMENT), out = []; while (walk.nextNode()) out.push(walk.currentNode); out.forEach((x) => x.remove()); c.normalize(); return c; };
          const a = bare(window.__turned), b = bare(document.querySelector(${J(REPLY)}));
          return { ok: a.isEqualNode(b), streamed: a.innerHTML, once: b.innerHTML };
        })()`);
        assert.ok(again.ok, `turned as it streamed in, not as drawn at once:\n${again.streamed}\n\n${again.once}`);
      } finally {
        await close();
      }
    } finally {
      await browser.close();
    }
  });
}
