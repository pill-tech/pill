// Sidebar Pages, kit 3 (wiki `architecture/sidebar-pages/kit-3-workbench/rollout-and-lint` §9): what it adds to kit.css
// moves nothing already made. Every stock Built-In View made for kit 2 is drawn twice in real Chromium, over the sample it
// carries, by the shipped assembler: with the kit's sheet cut where kit 3 begins, and with all of it. Desktop (a mouse) and phone (a
// finger), Dark and Light: four pairs a View, each held to 3 levels of 255 a channel. That much is the browser's own noise: a View
// drawn twice with one sheet differs by up to 2, and which one does changes from run to run. One has two pictures of its
// own, whichever sheet it has: `video_production.delivery_matrix` on a desk in Dark, nine pixels of a line's end by 14
// (15 of 100 pairs with one sheet on both sides). So a pair further apart is drawn again, and stands only if the View has a
// picture with kit 3's rules that it has without them, to those 3 levels. What the rules moved would be in every one.
//
//   CHROME=<headless Chrome> node --test test/sidebar-pages-kit3-still.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { decodePng } from "./deliverables-chip-probe.mjs";
import { launchBrowser } from "./playwright-launch.mjs";
import { packages } from "./stock-views-shots.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const { assemble } = await load("sidebar-pages/sandbox");
const { layoutCss } = await load("views/model");
const ALL = readFileSync(resolve(HERE, "../src/sidebar-pages/kit.css"), "utf8");
const AT = ALL.indexOf("/* ── Kit 3: the workbench.");
const MOST = 3;
const N = "0123456789abcdef0123456789abcdef";
const T = "fedcba9876543210fedcba9876543210";
const STOCK = packages();
/** Those made for kit 2. One made for kit 3 is drawn by its rules, and is not the same without them. */
const VIEWS = STOCK.filter((v) => v.manifest.kit === 2);
/** How many more times a pair further apart than that is drawn, to tell the browser's own two pictures from a change. */
const AGAIN = 4;
/** More Views than this over it are no accident: none is drawn again. */
const FEW = 3;
/** How many Views are drawn at once. */
const SIDE_BY_SIDE = 4;

let browser;
before(async () => {
  browser = await launchBrowser();
});
after(() => browser?.close());

/** The app's end of a View drawn alone at the top of a page: nothing is connected, so each draws its sample. */
const answer = () => {
  addEventListener("message", (e) => {
    const port = e.ports && e.ports[0];
    if (!e.data || e.data.t !== "hello" || !port) return;
    port.onmessage = ({ data: m }) => {
      if (m.t === "ready") window.__ready = true;
      if (m.t !== "call") return;
      const value = m.m === "contract.call" ? { ok: false, code: "unavailable" } : m.m === "store.get" ? { key: m.a[0], value: null, entry_rev: 0, rev: 0 } : m.m === "route.get" ? {} : /list$/.test(m.m) ? [] : null;
      port.postMessage({ t: "reply", id: m.id, ok: true, value });
    };
  });
};

async function drawn(context, html, errors) {
  const page = await context.newPage();
  try {
    page.on("pageerror", (e) => errors.push(String(e)));
    await page.route("http://view.test/", (r) => r.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: html }));
    await page.goto("http://view.test/");
    await page.waitForFunction(() => window.__ready === true, null, { timeout: 15_000 });
    await page.waitForTimeout(300);
    const words = await page.evaluate(() => document.body.innerText.length);
    return { words, png: await page.screenshot({ animations: "disabled" }) };
  } finally {
    await page.close();
  }
}

/** The furthest two pictures are apart on any channel, and how many pixels are at all. */
function apart(a, b) {
  if (a.equals(b)) return { most: 0, pixels: 0 };
  const [x, y] = [decodePng(a), decodePng(b)];
  assert.deepEqual([x.w, x.h], [y.w, y.h]);
  const n = { most: 0, pixels: 0 };
  for (let j = 0; j < x.h; j++)
    for (let i = 0; i < x.w; i++) {
      const [p, q] = [x.at(i, j), y.at(i, j)];
      const d = Math.max(Math.abs(p[0] - q[0]), Math.abs(p[1] - q[1]), Math.abs(p[2] - q[2]));
      if (d) n.pixels++;
      if (d > n.most) n.most = d;
    }
  return n;
}

/** The two nearest of a View's pictures with one sheet and with the other. */
const nearest = (these, those) => these.flatMap((a) => those.map((b) => apart(a, b))).reduce((x, y) => (y.most < x.most ? y : x));

test("the sheet is cut where kit 3 begins, and what is left is the kit as it was", () => {
  assert.ok(STOCK.length >= 56, `${STOCK.length} stock Views`);
  assert.ok(STOCK.every((v) => [2, 3].includes(v.manifest.kit)));
  assert.ok(AT > 50_000 && !ALL.slice(0, AT).includes("data-kit") && ALL.slice(AT).includes(".u-wb"));
});

for (const [frame, pointer, width, height] of [["desk", "fine", 1180, 856], ["phone", "coarse", 390, 740]])
  for (const mode of ["dark", "light"])
    test(`the ${VIEWS.length} stock Views of kit 2 are drawn the same with kit 3's rules as without: ${frame}, ${mode}`, async () => {
      const context = await browser.newContext({ viewport: { width, height }, hasTouch: pointer === "coarse", reducedMotion: "reduce" });
      // One hour for every View, so a time it says is the same in both pictures.
      await context.clock.setFixedTime(new Date("2026-12-28T15:00:00Z"));
      await context.addInitScript(answer);
      const errors = [];
      const said = [];
      const left = [...VIEWS];
      const work = async () => {
        for (let v = left.shift(); v; v = left.shift()) {
          const html = (css) => assemble({ html: v.html, nonce: N, token: T, kitCss: css + layoutCss(v.manifest.layout), theme: { mode, frame, pointer, safeB: 0, kb: 0 } });
          const without = { html: html(ALL.slice(0, AT)), pngs: [] };
          const all = { html: html(ALL), pngs: [] };
          const one = async (x) => {
            const d = await drawn(context, x.html, errors);
            x.pngs.push(d.png);
            return d;
          };
          await one(without);
          const { words } = await one(all);
          said.push({ view: v.manifest.template_id, words, ...apart(without.pngs[0], all.pngs[0]), again: async () => (await one(without), await one(all), nearest(without.pngs, all.pngs)) });
        }
      };
      try {
        await Promise.all(Array.from({ length: SIDE_BY_SIDE }, work));
        // The browser's own two pictures are one View's now and then; rules that move many are told at once.
        const over = said.filter((s) => s.most > MOST);
        if (over.length <= FEW)
          for (const s of over)
            for (let i = 1; i <= AGAIN && s.most > MOST; i++) {
              Object.assign(s, await s.again());
              console.log(`  ${s.view}: over ${MOST} at first; drawn ${i} more, ${s.most}`);
            }
      } finally {
        await context.close();
      }
      const off = said.filter((s) => s.most > 0).sort((a, b) => b.most - a.most);
      console.log(`  ${frame} ${mode}: ${said.length} pairs, ${said.length - off.length} the same to the byte, the rest by ${off[0]?.most ?? 0} of 255 at most${off.length ? ` (${off.map((s) => `${s.view} ${s.most}/${s.pixels}px`).join(", ")})` : ""}`);
      assert.equal(said.length, VIEWS.length);
      assert.deepEqual(errors, []);
      assert.ok(Math.min(...said.map((s) => s.words)) > 40, "each drew its words");
      assert.deepEqual(said.filter((s) => s.most > MOST).map(({ view, most, pixels }) => ({ view, most, pixels })), []);
    });
