// A turn's `data-over` (src/thread/turnOver.ts), which shows its row of actions, says what `:hover` and `:focus-within`
// say of it, whatever moved them: the pointer, or the page under a pointer at rest (a scroll, a reply growing, a pressed
// button gone), of which a browser tells the turn nothing. The real module on a list of turns, with real input; every
// turn is compared, and each case first says which turn the browser itself has under the pointer, so none passes for a
// thing that never happened.
//
//   CHROME=… node --test test/turn-over-browser.test.mjs                                          (Chromium)
//   PLAYWRIGHT_DIR=… BROWSER=webkit node --test test/turn-over-browser.test.mjs   (WebKit: Safari, the macOS and iOS apps)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";

const SOURCE = resolve(dirname(fileURLToPath(import.meta.url)), "../src/thread/turnOver.ts");
const MODULE = ts
  .transpileModule(readFileSync(SOURCE, "utf8"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } })
  .outputText.replace(/^export function /gm, "function ");

const PAGE = `<!doctype html><style>
  body{margin:0;font:16px/24px sans-serif} .msgs{position:absolute;inset:0 0 100px;overflow:auto;overflow-anchor:none} .ag{display:block;height:auto;margin:0 0 20px;padding:8px}
  .w{margin:0;min-height:120px} .ag-tl{height:24px} #out{position:absolute;inset:auto 0 0;height:100px}
</style><div class="msgs"></div><div id="out"><input id="composer"></div>`;

/** In the page: turns made and taken away as the thread does it, and what each says beside what the browser says. */
const HARNESS = `(() => {
  const list = document.querySelector('.msgs');
  globalThis.T = {
    list,
    turn(n, before) {
      const el = document.createElement('article');
      el.className = 'ag'; el.id = 't' + n;
      el.innerHTML = '<p class="w"><span>Words of turn ' + n + '</span></p><div class="card"></div><div class="ag-tl"><button>Copy</button><button>Fork</button></div>';
      watchOver(el);
      if (before) list.prepend(el); else list.append(el);
      return el;
    },
    gone(el) { el.remove(); leaveOver(el); },
    says() {
      const all = [...list.querySelectorAll('.ag')], is = (f) => all.filter(f).map((e) => e.id);
      return { browser: is((e) => e.matches(':is(:hover,:focus-within)')), turn: is((e) => e.hasAttribute('data-over')) };
    },
  };
  for (let n = 0; n < 24; n++) T.turn(n);
})()`;

const SETTLED = 600;

test(`in ${BROWSER}: a turn says it is pointed at or holds the focus exactly while the browser says so`, { timeout: 180_000 }, async (t) => {
  const browser = await launchBrowser();
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 900, height: 700 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  const at = async (id) => {
    const r = await page.evaluate((i) => { const b = document.querySelector(`#${i} .w`).getBoundingClientRect(); return [b.left + 60, b.top + b.height / 2]; }, id);
    return page.mouse.move(r[0], r[1]);
  };
  /** Once at rest: the turns the browser names are these, and the turns that say so are the same. */
  const same = async (what, expected) => {
    await page.waitForTimeout(SETTLED);
    const says = await page.evaluate(() => T.says());
    assert.deepEqual(says.browser, expected, `${what}: the case itself, as the browser has it`);
    assert.deepEqual(says.turn, says.browser, `${what}: what the turns say`);
  };
  const fresh = async () => {
    // A page of its own each time: the module's one watch starts anew.
    await page.goto("about:blank");
    await page.mouse.move(450, 660);
    await page.setContent(PAGE);
    await page.addScriptTag({ content: `(() => {${MODULE}\nglobalThis.watchOver = watchOver; globalThis.leaveOver = leaveOver;})();\n${HARNESS}` });
  };
  const out = () => page.mouse.move(450, 660);

  await t.test("the pointer from turn to turn and off them, and a press as soon as it lands", async () => {
    await fresh();
    await same("nowhere", []);
    await at("t0");
    assert.deepEqual((await page.evaluate(() => T.says())).turn, ["t0"], "said by the time the pointer has landed");
    await same("on the first", ["t0"]);
    await at("t1");
    await same("on the second", ["t1"]);
    await out();
    await same("off them", []);
  });

  for (const [when, ms] of [["at rest", SETTLED], ["just landed", 30]])
    await t.test(`the list scrolled by a script under a pointer ${when}`, async () => {
      await fresh();
      for (const [from, to] of [["t0", "t2"], ["t3", "t5"], ["t6", "t8"]]) {
        await page.evaluate((id) => void (T.list.scrollTop = document.querySelector(`#${id}`).offsetTop), from);
        await at(from);
        await page.waitForTimeout(ms);
        await page.evaluate(([a, b]) => void (T.list.scrollTop += document.querySelector(`#${b}`).offsetTop - document.querySelector(`#${a}`).offsetTop), [from, to]);
        await same(`${from} to ${to}`, [to]);
        await out();
        await same("off them", []);
      }
    });

  await t.test("a turn above grows, or one is put in above, under a pointer at rest", async () => {
    await fresh();
    await at("t2");
    await same("before", ["t2"]);
    const step = await page.evaluate(() => document.querySelector("#t2").offsetTop - document.querySelector("#t1").offsetTop);
    await page.evaluate((d) => void (document.querySelector("#t0 .card").style.height = `${d}px`), step);
    await same("the first grown by a turn", ["t1"]);
    await page.evaluate(() => void T.turn(90, true));
    await same("one more above", ["t0"]);
    await out();
    await same("off them", []);
  });

  await t.test("the words under the pointer are drawn again as it leaves", async () => {
    await fresh();
    for (let i = 0; i < 6; i++) {
      await at("t1");
      await page.waitForTimeout(60);
      await page.evaluate(() => void (document.querySelector("#t1 .w").outerHTML = '<p class="w"><span>Words drawn again</span></p>'));
      await out();
      await same(`time ${i + 1}`, []);
    }
  });

  await t.test("a card pressed goes, and its turn gets shorter than where the pointer rests", async () => {
    await fresh();
    await page.evaluate(() => {
      const c = document.querySelector("#t0 .card");
      c.style.height = "160px";
      c.innerHTML = '<button style="width:200px;height:160px">Approve</button>';
      c.firstChild.onclick = () => ((c.innerHTML = ""), (c.style.height = "0"));
    });
    const r = await page.evaluate(() => { const b = document.querySelector("#t0 .card button").getBoundingClientRect(); return [b.left + 100, b.bottom - 10]; });
    await page.mouse.move(r[0], r[1]);
    await same("before", ["t0"]);
    await page.mouse.click(r[0], r[1]);
    await same("pressed", ["t1"]);
    await out();
    await same("off them", []);
  });

  for (const [when, ms] of [["at once", 0], ["once the hub answers, its room kept", 900]])
    await t.test(`a button pressed by the keyboard goes ${when}`, async () => {
      await fresh();
      await page.evaluate((wait) => {
        const c = document.querySelector("#t0 .card");
        c.style.height = "40px";
        c.innerHTML = "<button>Allow</button>";
        c.firstChild.onclick = () => (wait ? setTimeout(() => (c.innerHTML = ""), wait) : (c.innerHTML = ""));
        c.firstChild.focus();
      }, ms);
      await same("focused", ["t0"]);
      await page.keyboard.press("Enter");
      if (ms) await same("pressed, still there", ["t0"]);
      await page.waitForTimeout(ms);
      await same("gone", []);
      await page.focus("#composer");
      await same("the composer focused", []);
    });

  await t.test("the focus moves inside a turn, to another, and to the composer", async () => {
    await fresh();
    await page.evaluate(() => document.querySelector("#t1 button").focus());
    await same("in it", ["t1"]);
    await page.evaluate(() => document.querySelector("#t1 button:last-child").focus());
    await same("still in it", ["t1"]);
    await page.evaluate(() => document.querySelector("#t2 button").focus());
    await same("in the next", ["t2"]);
    await page.focus("#composer");
    await same("in the composer", []);
  });

  await t.test("a reply streams in, the list held at its end, under a pointer at rest", async () => {
    await fresh();
    await page.evaluate(() => void (T.list.scrollTop = T.list.scrollHeight));
    await page.mouse.move(80, 300);
    await page.waitForTimeout(SETTLED);
    const before = (await page.evaluate(() => T.says())).browser;
    assert.equal(before.length, 1, "the pointer rests on a turn");
    // A line every 30 ms for 1.5 s, the end kept in sight.
    await page.evaluate(async () => {
      const w = document.querySelector("#t23 .w");
      for (let i = 0; i < 50; i++) {
        w.append(document.createElement("br"), `line ${i}`);
        T.list.scrollTop = T.list.scrollHeight;
        await new Promise((r) => setTimeout(r, 30));
      }
    });
    await same("at rest again", ["t23"]);
    assert.notDeepEqual(before, ["t23"], "another turn came under it");
    await out();
    await same("off them", []);
  });

  await t.test("a turn taken off the page while it is pointed at leaves nothing behind", async () => {
    await fresh();
    await at("t1");
    await same("before", ["t1"]);
    await page.evaluate(() => T.gone(document.querySelector("#t1")));
    await same("the next under it", ["t2"]);
    await page.evaluate(() => { for (const el of [...T.list.querySelectorAll(".ag")]) T.gone(el); T.turn(50); });
    await at("t50");
    await same("all gone, then a new one", ["t50"]);
  });

  await t.test("a turn drawn while another's resize is being told: no ResizeObserver loop, and its size is watched", async () => {
    await fresh();
    await at("t1");
    await same("before", ["t1"]);
    const loops = await page.evaluate(async () => {
      const said = [], first = document.querySelector("#t0"), frames = () => new Promise((r) => setTimeout(r, 300));
      addEventListener("error", (e) => /ResizeObserver loop/.test(e.message) && said.push(e.message));
      let on = false;
      new ResizeObserver(() => on && ((on = false), T.turn(91))).observe(first);
      await frames();
      on = true;
      first.querySelector(".card").style.height = "10px";
      await frames();
      return { said, drawn: !!document.querySelector("#t91") };
    });
    assert.deepEqual(loops, { said: [], drawn: true });
    // The new turn put first and grown under the pointer at rest: heard by its size alone.
    await page.evaluate(() => { T.list.prepend(document.querySelector("#t91")); T.list.scrollTop = 0; });
    await page.waitForTimeout(SETTLED);
    await page.evaluate(() => void (document.querySelector("#t91 .card").style.height = "600px"));
    await same("grown under the pointer", ["t91"]);
    await out();
    await same("off them", []);
  });

  assert.deepEqual(errors, [], "no error in the page");
});
