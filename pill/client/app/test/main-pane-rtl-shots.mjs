// The main pane right to left, in the real app (itm_01MB5S55N54Y928HYZEP7M6ZJF), in Chromium and in Playwright's WebKit,
// the iPad app's engine. Desktop 1440x900 (a mouse), an iPad in portrait 834x1194 and a phone 390x844 (a finger), each in
// Ink (dark) and Paper (light), left to right and right to left:
//   - Home: every thread row's title starts on one edge, whether the row has a time and a mark or not (and its last
//     line under it, when it has one: the demo's have none), and its time ends on the row's end edge; New thread stands
//     at the head's end;
//   - a project's column: Show N more's token reads "8 unread" (the unread ones it folds away) in that order, the
//     column's and its rows' end insets are the same in both directions, and no thread row ends under the drag edge;
//   - an outcome's pane (`.main`): its insets the same in both directions.
// What each measured goes to notes.json; it exits 1 when a reading is wrong, or missing where its view has it (a
// phone's Home is not measured, and its column has no drag edge).
//
//   PLAYWRIGHT_DIR=… node test/main-pane-rtl-shots.mjs <folder>
// (PLAYWRIGHT_DIR: a folder where `npm i playwright && npx playwright install --with-deps chromium webkit` ran.)

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseAppPort, rows as hubRows } from "./browser.mjs";

const J = JSON.stringify;
const here = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.argv[2] ?? "main-pane-rtl-shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const near = (a, b, d = 1) => Math.abs(a - b) <= d;

const VIEWS = [
  { view: "desktop", width: 1440, height: 900, touch: false },
  { view: "ipad", width: 834, height: 1194, touch: true },
  { view: "phone", width: 390, height: 844, touch: true },
];
/** Threads made in the project, newest first in its column, so they push the demo's own under Show N more. */
const CHECKS = 8;
/** What Show N more then reads: the demo's own unread threads, folded away (one made with no message counts as read). */
const UNREAD = "8 unread";
const TITLES = ["Plan the offsite", "Renew the domain before the end of the month", "Gym schedule", "Tax documents"];

/** Home's thread rows, each box measured from its row's own start and end edge, in the page's direction. */
const HOME = `(() => {
  const r1 = (n) => Math.round(n * 10) / 10;
  const rtl = getComputedStyle(document.querySelector('.app')).direction === 'rtl';
  const text = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect(); };
  const start = (row, b) => r1(rtl ? row.right - b.right : b.left - row.left);
  const end = (row, b) => r1(rtl ? b.left - row.left : row.right - b.right);
  const rows = [...document.querySelectorAll('.home-msgs .htl .htr')].filter((e) => e.checkVisibility()).map((e) => {
    const row = e.getBoundingClientRect(), name = e.querySelector('.ht-name'), line = e.querySelector('.ht-line'), at = e.querySelector('.ht-at'), mk = e.querySelector('.ht-top > .mk');
    return { title: name.textContent, name: start(row, text(name)), nameBox: start(row, name.getBoundingClientRect()), line: line ? start(row, text(line)) : null, lineBox: line ? start(row, line.getBoundingClientRect()) : null, at: at ? end(row, text(at)) : null, mark: mk ? end(row, mk.getBoundingClientRect()) : null };
  });
  const head = document.querySelector('.home-th > .thh'), btn = head?.querySelector(':scope > .btn'), hb = head?.getBoundingClientRect();
  const glance = [...document.querySelectorAll('.home-msgs .gl-r > .gl-o')].map((e) => { const row = e.getBoundingClientRect(), t = e.querySelector('.gl-t'); return { title: t.textContent, name: start(row, text(t)) }; });
  return { rtl, rows, glance, newThread: btn ? r1(end(hb, btn.getBoundingClientRect()) - parseFloat(getComputedStyle(head).paddingInlineEnd)) : null, overflowX: document.documentElement.scrollWidth - innerWidth };
})()`;
/** The column: its end inset and its rows', and Show N more's unread token, its number against its word. */
const COLUMN = `(() => {
  const r1 = (n) => Math.round(n * 10) / 10;
  const col = document.querySelector('.app > .col');
  if (!col) return null;
  const rtl = getComputedStyle(col).direction === 'rtl', cb = col.getBoundingClientRect();
  const rows = [...col.querySelectorAll('li.trw > .row')].filter((e) => e.checkVisibility())
    .map((e) => e.getBoundingClientRect());
  const row = rows[0];
  const split = document.querySelector('.app > .sb-split')?.getBoundingClientRect();
  // Of every thread row in view, the one that reaches furthest under it.
  const under = (row) => (rtl ? split.right - row.left : row.right - split.left);
  const over = row && split ? r1(Math.max(...rows.map(under))) : null;
  const unread = document.querySelector('.app > .col .sb-unread bdi');
  let order = null;
  if (unread) {
    const t = unread.firstChild, at = (a, b) => { const g = document.createRange(); g.setStart(t, a); g.setEnd(t, b); return g.getBoundingClientRect().left; };
    order = { words: t.data, numberFirst: at(0, 1) < at(t.data.length - 1, t.data.length) };
  }
  return { padEnd: parseFloat(getComputedStyle(col).paddingInlineEnd), rowToEdge: row ? r1(rtl ? row.left - cb.left : cb.right - row.right) : null, rowUnderSplit: over, splitW: split ? r1(split.width) : null, unread: order };
})()`;
const MAIN = `(() => { const m = document.querySelector('.app > .main'); if (!m) return null; const cs = getComputedStyle(m); return { cls: m.className, start: parseFloat(cs.paddingInlineStart), end: parseFloat(cs.paddingInlineEnd) }; })()`;

const notes = { runs: [], wrong: [] };
let demo, dir, taken = 0;
try {
  const require = createRequire(process.env.PLAYWRIGHT_DIR ? join(resolve(process.env.PLAYWRIGHT_DIR), "package.json") : import.meta.url);
  const engines = require("playwright");
  dir = mkdtempSync(join(tmpdir(), "pill-main-rtl-"));
  demo = spawn(process.execPath, [resolve(here, "../demo/run.mjs"), "--port", "0", "--dir", dir, "--quiet"], { stdio: ["ignore", "pipe", "pipe"] });
  let said = "";
  demo.stderr.on("data", (d) => (said += d));
  const port = await new Promise((res, rej) => {
    let text = "";
    demo.stdout.on("data", (d) => {
      text += d;
      const p = parseAppPort(text);
      if (p) res(p);
    });
    demo.on("error", rej);
    demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${said.slice(-2000)}`)));
  });
  const project = JSON.parse(readFileSync(join(dir, "seeded.json"), "utf8")).projects[0];
  const outcome = hubRows(join(dir, "hub"), "outcome").find((o) => o.project === project && o.state !== "closed")?.id ?? null;
  let seeded = false;
  for (const engine of ["chromium", "webkit"]) {
    const browser = await engines[engine].launch();
    notes[engine] = browser.version();
    try {
      for (const v of VIEWS)
        for (const mode of ["ink", "paper"]) {
          const read = {};
          for (const d of ["ltr", "rtl"]) {
            const tag = `${engine}-${v.view}-${mode === "ink" ? "dark" : "light"}-${d}`;
            const ctx = await browser.newContext({ viewport: { width: v.width, height: v.height }, hasTouch: v.touch, ...(v.view === "phone" ? { isMobile: true } : {}), deviceScaleFactor: 2 });
            // Nothing read yet, so the threads folded away count as unread.
            await ctx.addInitScript("globalThis.__PILL_TEST__ = true; try { localStorage['pill.seen.threads'] = '{\"base\":0,\"at\":{}}'; } catch {}");
            const page = await ctx.newPage();
            const shot = async (name) => {
              await page.evaluate("document.fonts.ready.then(() => true)");
              await wait(400);
              await page.screenshot({ path: join(out, `${tag}-${name}.png`) });
              taken++;
            };
            try {
              await page.goto(`http://127.0.0.1:${port}/?mode=${mode}#/`);
              await page.waitForFunction(() => typeof __pill !== "undefined" && __pill.the().status.caughtUp, null, { timeout: 60_000 });
              if (!seeded) {
                for (const title of TITLES) await page.evaluate(`__pill.the().send("thread.create", { title: ${J(title)}, harness: "claude-code" }).answer`);
                for (let i = 1; i <= CHECKS; i++) await page.evaluate(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Column check ${i}", harness: "claude-code" }).answer`);
                seeded = true;
              }
              if (d === "rtl") await page.evaluate("(document.documentElement.dir = 'rtl', true)");
              const got = (read[d] = {});
              const bad = (why) => notes.wrong.push(`${tag}: ${why}`);
              await page.evaluate("__pill.go({ project: null, screen: { kind: 'none' } })");
              if (v.view !== "phone") {
                await page.waitForSelector(".home-msgs .htl .htr .ht-at", { timeout: 60_000 });
                // Down to the rows, the one with a time in sight.
                await page.evaluate("document.querySelector('.home-msgs .htl .ht-at').scrollIntoView({ block: 'center' })");
                await wait(500);
                got.home = await page.evaluate(HOME);
                const rows = got.home.rows;
                if (rows.length < 3 || !rows.some((r) => r.at !== null) || !rows.some((r) => r.at === null)) bad(`not both kinds of row: ${J(rows)}`);
                for (const r of rows) {
                  if (!near(r.name, rows[0].name)) bad(`"${r.title}" starts ${r.name}px in, "${rows[0].title}" ${rows[0].name}px`);
                  if (r.line !== null && !near(r.line, r.name)) bad(`"${r.title}": its last line starts ${r.line}px in, its title ${r.name}px`);
                  if (r.at !== null && !near(r.at, 12)) bad(`"${r.title}": its time ends ${r.at}px in`);
                }
                if (got.home.newThread === null) bad("no New thread in Home's head");
                else if (!near(got.home.newThread, 0)) bad(`New thread ${got.home.newThread}px short of the head's end`);
                if (got.home.overflowX > 0) bad(`the page ${got.home.overflowX}px wider than the window`);
              }
              await shot("home");
              await page.evaluate(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
              // The first page's threads are still coming in: read once the count is whole, or as it stands after 15s.
              await page.waitForFunction(`document.querySelector('.app > .col .sb-unread bdi')?.textContent === ${J(UNREAD)}`, null, { timeout: 15_000 }).catch(() => {});
              await wait(1200);
              got.column = await page.evaluate(COLUMN);
              const { unread, rowUnderSplit } = got.column ?? {};
              if (!unread) bad(`no unread token on Show more: ${J(got.column)}`);
              else if (unread.words !== UNREAD || !unread.numberFirst) bad(`the token does not read "${UNREAD}": ${J(unread)}`);
              if (v.view !== "phone") {
                // 0.5: a fraction of a pixel, as rounded.
                if (rowUnderSplit == null) bad(`no row, or no drag edge, to measure: ${J(got.column)}`);
                else if (rowUnderSplit > 0.5) bad(`a row ends ${rowUnderSplit}px under the sidebar's drag edge`);
              }
              await shot("project");
              if (!outcome) bad("the demo has no open outcome to measure");
              else {
                await page.evaluate(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome)} } })`);
                await wait(1000);
                got.main = await page.evaluate(MAIN);
                await shot("outcome");
              }
            } catch (e) {
              notes.wrong.push(`${tag}: ${String(e.stack ?? e).slice(0, 500)}`);
            } finally {
              await ctx.close();
            }
          }
          const L = read.ltr ?? {}, R = read.rtl ?? {};
          notes.runs.push({ engine, view: v.view, mode, ltr: L, rtl: R });
          const pair = (what, l, r) => {
            if (l == null || r == null) notes.wrong.push(`${engine}-${v.view}-${mode}: ${what} not read: ${l} left to right, ${r} right to left`);
            else if (!near(l, r)) notes.wrong.push(`${engine}-${v.view}-${mode}: ${what} ${l} left to right, ${r} right to left`);
          };
          pair("the column's end inset", L.column?.padEnd, R.column?.padEnd);
          pair("a row's end from the column's", L.column?.rowToEdge, R.column?.rowToEdge);
          if (v.view !== "phone") {
            pair("Home's rows start", L.home?.rows[0]?.name, R.home?.rows[0]?.name);
            pair("a row's end from the drag edge", L.column?.rowUnderSplit, R.column?.rowUnderSplit);
          }
          pair("the pane's start inset", L.main?.start, R.main?.start);
          pair("the pane's end inset", L.main?.end, R.main?.end);
        }
    } finally {
      await browser.close();
    }
  }
} catch (e) {
  notes.wrong.push(String(e.stack ?? e).slice(0, 2000));
} finally {
  demo?.kill("SIGTERM");
  await wait(500);
  if (dir) rmSync(dir, { recursive: true, force: true });
}
writeFileSync(join(out, "notes.json"), J(notes, null, 1));
for (const w of notes.wrong) console.log(`FAIL ${w}`);
for (const r of notes.runs) console.log(`READ ${J(r).slice(0, 2600)}`);
console.log(`shots: ${taken} taken, ${notes.wrong.length} wrong`);
process.exit(taken && !notes.wrong.length ? 0 : 1);
