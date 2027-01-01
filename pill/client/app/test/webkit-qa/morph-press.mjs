// A real press while a file is carried between the Side Panel, Expanded and Compare (shell/morph.ts, shell/morphPress.ts)
// in Safari's engine, which draws the desktop app (WKWebView under Tauri) and the iPhone and iPad apps (Capacitor):
// Desktop with a mouse; a large iPad on its side, an iPad on its side and upright and a phone with a finger's tap. The
// Chrome suite (n9e-polish-browser.test.mjs) says more of it; this says the same presses are not lost here.
//
//   CHROME=… PLAYWRIGHT_DIR=<folder with node_modules/playwright> node test/webkit-qa/morph-press.mjs [--engine webkit|chromium]
//
// Needs `npm run build` and the hub and stand-in node in pill/target/release; CHROME draws the sample poster
// (demo/polish-review.mjs). Exit 1 on any failed check or a step that threw.

import { spawn, execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const at = process.argv.indexOf("--engine");
const ENGINE = at > 0 ? process.argv[at + 1] : "webkit";

let bad = 0;
const check = (name, ok, got) => {
  if (!ok) bad++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` (got ${J(got)?.slice(0, 600)})`}`);
};

const dir = mkdtempSync(join(tmpdir(), "pill-morph-press-"));
const demo = spawn(process.execPath, [join(APP, "demo/run.mjs"), "--port", "0", "--dir", dir, "--threads", "0", "--quiet"], { stdio: ["ignore", "pipe", "pipe"] });
let log = "";
demo.stderr.on("data", (d) => (log += d));
const port = await new Promise((res, rej) => {
  const t = setTimeout(() => rej(new Error(`the demo did not start: ${log.slice(-2000)}`)), 120_000);
  demo.stdout.on("data", (d) => {
    log += d;
    const m = /\bapp: http:\/\/127\.0\.0\.1:(\d+)\//.exec(log);
    if (m) clearTimeout(t), res(Number(m[1]));
  });
  demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
});
const seeded = JSON.parse(execFileSync(process.execPath, [join(APP, "demo/polish-review.mjs"), "--dir", dir]).toString().trim().split("\n").at(-1));

const pw = createRequire(join(resolve(process.env.PLAYWRIGHT_DIR || "/tmp/pw-webkit"), "package.json"))("playwright");
const browser = await pw[ENGINE].launch(ENGINE === "chromium" && process.env.CHROME ? { executablePath: process.env.CHROME, args: ["--no-sandbox"] } : {});
console.log(`NOTE engine ${ENGINE} ${browser.version()}`);

/** `__pill`, which a shipped build leaves out, with motion, which a test is otherwise without; and what each press of the browser's own came down on, heard before the app hears it. */
const HEARD = `globalThis.__PILL_TEST__ = true; globalThis.__PILL_MOTION__ = true; window.__came = []; window.addEventListener('pointerdown', (e) => e.isTrusted && window.__came.push({ held: e.target === document.documentElement, during: document.documentElement.dataset.morph ?? null }), true);`;
/** Long enough that a machine with no GPU still presses during it. */
const SLOW = `(() => { const s = document.createElement('style'); s.textContent = 'html[data-morph]::view-transition-group(*),html[data-morph]::view-transition-old(*),html[data-morph]::view-transition-new(*){animation-duration:6s !important}'; document.head.append(s); return true; })()`;
const POSTER = `[...document.querySelectorAll('[data-deliverable]')].find((c) => c.querySelector('img'))`;
const CLOSE = `document.querySelector('section.dlv .dlv-bar .dlv-close')`;
// Never the small one in the thread's own card.
const VIEW = `document.querySelector('section.dlv:not([data-placement=inline]) .dlv-canvas[data-side=main] .dla-viewport')`;
const FIELD = `document.querySelector('.th #msg')`;
const CHIP = `${FIELD}.querySelector('.ich[data-type=quote]')`;
const button = (re) => `[...document.querySelectorAll('section.dlv .dlv-bar button')].find((b) => ${re}.test(b.getAttribute('aria-label') ?? b.title ?? ''))`;
const placed = (p) => `!!document.querySelector('section.dlv[data-placement=${p}] .dla-stage:not([data-wait])')`;
// Where a file first opens: beside the thread where it has 900px, which of the iPads the largest on its side has.
const VIEWS = [["desktop", 1440, 900, false, "panel"], ["large iPad on its side", 1366, 1024, true, "panel"], ["iPad on its side", 1194, 834, true, "fullpage"], ["iPad upright", 834, 1194, true, "fullpage"], ["phone", 390, 844, true, "mobile"]];

try {
  for (const [name, width, height, touch, first] of VIEWS) {
    const ctx = await browser.newContext({ viewport: { width, height }, ...(touch ? { hasTouch: true, isMobile: true } : {}) });
    try {
      await ctx.addInitScript(HEARD);
      const page = await ctx.newPage();
      page.on("pageerror", (e) => /ResizeObserver loop completed/.test(e?.message ?? "") || check(`${name}: no error in the page`, false, `${e?.message} ${e?.stack}`));
      const run = (expr) => page.evaluate(expr);
      const until = async (expr, ms = 20_000) => {
        for (const end = Date.now() + ms; ; await sleep(30)) {
          if (await run(expr).catch(() => null)) return true;
          if (Date.now() > end) return false;
        }
      };
      const must = async (expr, ms) => {
        if (!(await until(expr, ms))) throw new Error(`not in time: ${expr}`);
      };
      const press = async (sel) => {
        const p = await run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        await (touch ? page.touchscreen.tap(p.x, p.y) : page.mouse.click(p.x, p.y));
      };
      const during = async (move) => {
        await must(`${placed(move.split("-")[1])} && document.documentElement.dataset.morph === ${J(move)} && document.getAnimations().some((a) => a.effect?.pseudoElement?.startsWith('::view-transition') && a.playState === 'running')`);
        await sleep(120);
      };
      /** `sel` pressed part way through `move`: it did what it does (`then`), though the page was held as it came. */
      const pressDuring = async (move, sel, what, then) => {
        await during(move);
        await press(sel);
        const did = await until(then, 3000);
        const came = await run(`window.__came.at(-1)`);
        check(`${name}: ${what} pressed during ${move}`, did && came?.held === true && came.during === move, { did, came });
        if (!did) throw new Error(`${what} was lost`);
      };
      await page.goto(`http://127.0.0.1:${port}/`);
      await must(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 60_000);
      await run(`(__pill.go({ project: ${J(seeded.project)}, screen: { kind: "thread", id: ${J(seeded.poster)} } }), true)`);
      await must(`${POSTER}?.querySelector('img')?.naturalWidth > 0 && !document.querySelector('.th .live :is(.tk, .arun)')`, 120_000);
      await run(SLOW);
      await sleep(900);
      const opened = async () => {
        // Back from Expanded draws the thread again: the file beside it, or the card to open it from, is there in a moment.
        await must(`${placed(first)} || ${POSTER}?.querySelector('img')?.naturalWidth > 0`);
        if (!(await run(placed(first)))) await run(`(${POSTER}.querySelector('img').click(), true)`);
        await must(`${placed(first)} && !document.documentElement.hasAttribute('data-morph')`);
        await sleep(700);
      };
      await opened();
      if (first === "panel") {
        for (let i = 1; i <= 3; i++) {
          await opened();
          await press(button(/^Expand/));
          await pressDuring("panel-fullpage", CLOSE, `Back (${i} of 3)`, `!document.querySelector('section.dlv[data-placement=fullpage]')`);
        }
        await opened();
        await press(button(/^Expand/));
        await pressDuring("panel-fullpage", button(/^Compare/), "Compare", placed("compare"));
        await pressDuring("fullpage-compare", button(/^Compare/), "Compare again", placed("fullpage"));
        await pressDuring("compare-fullpage", button(/^Show beside/), "Show beside", placed("panel"));
        await pressDuring("fullpage-panel", VIEW, "the picture", placed("fullpage"));
        if (!touch) {
          // The composer beside it: the caret where it is pressed; its chip, which cancels `pointerdown`, opened and taken off.
          const landing = async () => {
            if (!(await run(placed("fullpage")))) {
              await press(button(/^Expand/));
              await must(placed("fullpage"));
            }
            await must(`!document.documentElement.hasAttribute('data-morph')`);
            await sleep(500);
            await press(button(/^Show beside/));
            await during("fullpage-panel");
            await must(`!!${CHIP}?.getClientRects().length && ${FIELD}.value.includes('one')`, 4000);
          };
          await must(`!document.documentElement.hasAttribute('data-morph')`);
          await press(button(/^Show beside/));
          await opened();
          await run(`(${FIELD}.__api.insertQuote('Carried by the wind'), ${FIELD}.__api.insertText('one two'), true)`);
          await landing();
          const gap = await run(`(() => { const n = [...${FIELD}.childNodes].find((n) => n.nodeType === 3 && n.data.includes('one two')); const at = n.data.indexOf(' two'); const r = document.createRange(); r.setStart(n, at); r.setEnd(n, at + 1); const b = r.getBoundingClientRect(); return { x: b.left + 1, y: b.top + b.height / 2 }; })()`);
          await page.mouse.click(gap.x, gap.y);
          const came = await run(`window.__came.at(-1)`);
          await page.keyboard.press("s");
          check(`${name}: typed where the composer was pressed during fullpage-panel`, (await until(`${FIELD}.value.includes('ones two')`, 3000)) && came?.held === true && came.during === "fullpage-panel", { came, value: await run(`${FIELD}.value`), on: await run(`document.activeElement?.outerHTML.slice(0, 120)`) });
          await landing();
          await pressDuring("fullpage-panel", `${CHIP}.querySelector('.icht')`, "a chip", `!!document.querySelector('.icq-pop .nec')`);
          await run(`([...document.querySelectorAll('.icq-pop .nec button')].find((b) => b.textContent.trim() === 'Cancel').click(), true)`);
          await must(`!document.querySelector('.icq-pop')`, 3000);
          await landing();
          await pressDuring("fullpage-panel", `${CHIP}.querySelector('.icx')`, "a chip's ×", `!${CHIP}`);
        }
      } else if (first === "fullpage") {
        await press(button(/^Compare/));
        await pressDuring("fullpage-compare", button(/^Compare/), "Compare again", placed("fullpage"));
        await pressDuring("compare-fullpage", CLOSE, "Back", `!document.querySelector('section.dlv[data-placement=fullpage]')`);
      } else {
        await press(CLOSE);
        check(`${name}: Back`, await until(`!document.querySelector('section.dlv[data-placement=mobile]')`, 5000));
        check(`${name}: no view transition holds the page`, await run(`window.__came.length > 0 && window.__came.every((c) => !c.held && !c.during)`), await run(`window.__came`));
      }
      check(`${name}: nothing left named`, await until(`!document.documentElement.hasAttribute('data-morph') && ![...document.querySelectorAll('*')].some((e) => e.style?.viewTransitionName)`));
    } catch (e) {
      check(`${name}: to the end`, false, String(e?.message ?? e));
    } finally {
      await ctx.close();
    }
  }
} finally {
  await browser.close().catch(() => {});
  demo.kill("SIGTERM");
  await sleep(500);
  rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
console.log(`MORPH_PRESS ${ENGINE}: ${bad ? `${bad} failed` : "all pass"}`);
process.exit(bad ? 1 : 0);
