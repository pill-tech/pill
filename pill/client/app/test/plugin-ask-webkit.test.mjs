// An agent's ask to add or approve a plugin opens at once in WebKit, the engine of the Mac app, an iPhone and an iPad
// (itm_01MB69PWX7VWSFEVEG3YHRPWK1). Its facts stood under eight grids of one column, each measuring the next again, and
// opening one on a phone held the page for more than 15 seconds: nothing drawn, no press heard. So, in the real app on the
// demo hub, left to right and right to left, on a phone, a tablet and a desktop:
//
//   - each kind of plugin's ask is drawn and answers within OPENS_MS, and again with its technical details open; its card
//     in the thread the same way;
//   - so do the asks that draw their facts with the same list: one for a secret, and one to set computer use up;
//   - each list's facts stand one under another, each as wide as the list, from its start edge, its gap between them.
//
//   CHROME=… PLAYWRIGHT_DIR=<folder with node_modules/playwright and its WebKit> node --test test/plugin-ask-webkit.test.mjs
//
// Without PLAYWRIGHT_DIR it is skipped, and says so: plugin-ask.test.mjs holds the three lists' display without a browser.
// `PLUGIN_ASK_WEBKIT_SHOTS=<folder>` keeps a picture of each, Dark and Light.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HUB, J, askOf, cmd, rows, sleep } from "./asks-interactive-world.mjs";
import { factsMisread, seedPluginAsks } from "./plugin-ask-world.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const skip =
  (!process.env.PLAYWRIGHT_DIR && "PLAYWRIGHT_DIR is not set: WebKit is not measured") ||
  (!process.env.CHROME && "CHROME is not set") ||
  (!existsSync(HUB) && "no pill-hub build") ||
  (!existsSync(resolve(HERE, "../dist")) && "no build");
const shots = process.env.PLUGIN_ASK_WEBKIT_SHOTS ? resolve(process.env.PLUGIN_ASK_WEBKIT_SHOTS) : null;

/** Drawn and answering by then, on a slow machine too: about 2 s where it is well, and never within 15 where it froze. */
const OPENS_MS = 10_000;
const VIEWS = [
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "desktop", width: 1440, height: 900, finger: false },
];

let app = null;
let server = null;
let browser = null;
/** What is opened: `go` where to, `el` what is drawn there, `facts` its list, `fold` whether it has technical details. */
let surfaces = [];
const stop = new AbortController();

/** `p`, or a failure saying `what` once `ms` are gone: a page that is frozen answers nothing, and Playwright waits on it for good. */
const within = (p, ms, what) => {
  let timer;
  const late = new Promise((_, no) => (timer = setTimeout(() => no(new Error(what)), Math.max(0, ms))));
  return Promise.race([p, late]).finally(() => clearTimeout(timer));
};

/** WebKit, started again where the last one was stopped. */
async function webkit() {
  if (browser?.isConnected()) return browser;
  const { webkit: engine } = createRequire(join(resolve(process.env.PLAYWRIGHT_DIR), "package.json"))("playwright");
  server = await engine.launchServer();
  return (browser = await engine.connect(server.wsEndpoint()));
}
/** Killed, never asked to close: a frozen page holds its browser's close too. */
async function kill() {
  browser = null;
  await server?.kill().catch(() => {});
  server = null;
}

before(async () => {
  if (skip) return;
  const { openApp } = await import("./browser.mjs");
  process.env.PILL_STAND_IN_PLUGINS = "1";
  app = await openApp({ quiet: true, signal: stop.signal });
  const { asks, machine, thread } = seedPluginAsks(app.hub, app.world.projects[0]);
  const raise = (title, part) => {
    const ask = askOf(cmd(app.hub, "ask.raise", { thread, title, context: "The release job needs this before it can go on.", parts: [part] }, thread));
    assert.ok(ask?.id, `${title}: no ask was raised`);
    return ask;
  };
  const secret = raise("Add the parcel carrier's key", { id: "key", kind: "secret", name: "PARCEL_API_KEY", what: "The carrier's API key, with permission to make labels", service: "Parcel One", env: "PARCEL_API_KEY" });
  const cua = raise("Fill in the customs form on the server", { id: "cua", kind: "computer_use", what: "Fill in the customs form in the browser", permissions: ["screen_recording"], node: machine.id });
  const project = rows(app.hub, "ask").find((a) => a.id === asks.add.id)?.project ?? null;
  const ask = (name, id, facts, fold) => ({ name, go: { project, screen: { kind: "needs", ask: id } }, el: `document.querySelector('.main.akv[data-ask=${J(id)}]')`, facts, fold });
  surfaces = [
    ...Object.entries(asks).map(([name, a]) => ask(name, a.id, ".rbk-plg > .u-facts", true)),
    { name: "card", go: { project, screen: { kind: "thread", id: thread } }, el: `[...document.querySelectorAll('article.ask')].find((c) => c.querySelector('h3 span')?.textContent === ${J(asks.add.title)})`, facts: ".rbk-plg > .u-facts", fold: true },
    ask("secret", secret.id, ".um-secret-facts", false),
    ask("computer-use", cua.id, ".cua-part-facts", false),
  ];
  if (shots) mkdirSync(shots, { recursive: true });
});
after(async () => {
  await kill();
  await app?.close();
  stop.abort();
});

/** The app in a page of `view`, its words running `dir`. */
async function pageOf(view, dir, mode) {
  const ctx = await (await webkit()).newContext({ viewport: { width: view.width, height: view.height }, deviceScaleFactor: 2, hasTouch: view.finger, isMobile: view.finger });
  await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
  const page = await ctx.newPage();
  await page.goto(`http://127.0.0.1:${app.port}/?mode=${mode}`);
  await page.waitForFunction(`typeof __pill !== 'undefined' && __pill.whole !== false && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col')`, null, { timeout: 40_000, polling: 100 });
  await page.evaluate(`document.fonts.ready.then(() => { document.documentElement.dir = ${J(dir)}; return true; })`);
  return page;
}

/** Does `act` in the page, then waits for `there`, laid out and painted: how long it took, or a failure by OPENS_MS. */
async function opens(page, what, act, there) {
  const from = Date.now();
  const left = () => OPENS_MS - (Date.now() - from);
  const frozen = `${what}: the page is frozen, no answer in ${OPENS_MS} ms`;
  await within(page.evaluate(`(${act}, true)`), left(), frozen);
  while (!(await within(page.evaluate(`!!(${there})`), left(), frozen))) {
    if (left() <= 0) throw new Error(`${what}: not drawn in ${OPENS_MS} ms`);
    await sleep(50);
  }
  await within(page.evaluate(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(document.body.offsetHeight > 0))))`), left(), frozen);
  return Date.now() - from;
}

/** What of the lists of facts drawn under `el` is out of its place, in either direction. */
const LISTED = (el) => `(() => {
  const wrong = [], rtl = document.documentElement.dir === 'rtl';
  const lists = [...${el}.querySelectorAll('.u-facts')].filter((d) => d.getClientRects().length);
  if (!lists.length) return ['no facts'];
  for (const dl of lists) {
    const box = dl.getBoundingClientRect(), gap = parseFloat(getComputedStyle(dl).rowGap) || 0, all = [...dl.children];
    if (!all.length) wrong.push('a list with no facts');
    all.forEach((row, i) => {
      const says = row.querySelector('dt')?.textContent, r = row.getBoundingClientRect(), k = row.querySelector('dt').getBoundingClientRect();
      if (Math.abs(r.left - box.left) > 0.5 || Math.abs(r.right - box.right) > 0.5) wrong.push(says + ': ' + r.width + 'px wide in a list of ' + box.width);
      if (Math.abs(rtl ? k.right - box.right : k.left - box.left) > 0.5) wrong.push(says + ': its label is off the start edge');
      const on = i ? r.top - all[i - 1].getBoundingClientRect().bottom : gap;
      if (Math.abs(on - gap) > 0.5) wrong.push(says + ': ' + on + 'px under the fact before it, not ' + gap);
      if (row.scrollWidth > row.clientWidth + 1) wrong.push(says + ': wider than its list');
    });
  }
  return wrong;
})()`;

for (const view of VIEWS)
  for (const dir of ["ltr", "rtl"])
    test(`${view.name}, ${dir}: the asks that list facts open at once in WebKit, their details shut and open`, { skip, timeout: 600_000 }, async () => {
      const bad = [];
      for (const mode of shots ? ["ink", "paper"] : ["ink"]) {
        let page = null;
        for (const { name, go, el, facts, fold } of surfaces) {
          const at = `${name}, ${view.name} ${dir}`;
          const picture = async (part, of) => {
            if (!shots) return;
            // A thread just opened goes to its end as its last rows come in: brought back until it stays in the picture.
            for (let held = 0, i = 0; held < 2 && i < 20; i++) {
              held = (await page.evaluate(`(() => { const e = (${el}).querySelector(${J(of)}), b = e.getBoundingClientRect(); if (b.top > -1 && b.top < innerHeight / 2) return true; e.scrollIntoView({ block: ${J(part ? "start" : "center")} }); return false; })()`)) ? held + 1 : 0;
              await sleep(300);
            }
            await page.screenshot({ path: join(shots, `${name}${part}-${view.name}-${mode === "ink" ? "dark" : "light"}-${dir}.png`), timeout: OPENS_MS });
          };
          const read = async (open) => {
            for (const w of await page.evaluate(LISTED(`(${el})`))) bad.push(`${at}${open}: ${w}`);
            if (fold && dir === "ltr") for (const w of await page.evaluate(factsMisread(`(${el})`))) bad.push(`${at}${open}: ${w}`);
          };
          try {
            page ??= await pageOf(view, dir, mode);
            const first = await opens(page, at, `__pill.go(${J(go)})`, `(${el})?.querySelector(${J(facts)}) && !(${el}).querySelector('.rbk-plg')?.textContent.includes('Not known yet')`);
            await read("");
            await picture("", facts);
            let then = 0;
            if (fold) {
              const line = `(${el}).querySelector('.um-int-tech > .u-fold-t')`;
              assert.equal(await page.evaluate(`${line}.getAttribute('aria-expanded')`), "false", `${at}: its details are not shut as it opens`);
              then = await opens(page, `${at}, details`, `${line}.click()`, `${line}.getAttribute('aria-expanded') === 'true' && (${el}).querySelector('.um-int-tech-g .u-facts')`);
              await read(", details");
              await picture("-open", ".um-int-tech");
            }
            console.log(`${at}: ${first} ms${fold ? `, its details ${then} ms` : ""}`);
          } catch (e) {
            // Whatever is next is opened in a browser of its own: this one may never answer again.
            bad.push(String(e?.message ?? e));
            page = null;
            await kill();
          }
        }
        if (page) await within(page.context().close(), OPENS_MS, "the page does not close").catch(kill);
      }
      assert.deepEqual(bad, [], bad.join("\n"));
    });
