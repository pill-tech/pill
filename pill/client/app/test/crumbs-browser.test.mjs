// The trail as drawn, in a real headless Chrome (wiki ux/structured-breadcrumbs, "visual spec"; the lab of
// test/crumbs-lab.mjs: the real component, hook, resolver and router, the hub stood in):
// - none above beside the pane: nothing drawn, the header as it is; else a named list of links, the title after it;
// - a parent not on the device: "Thread" at once with a link that works, one read of the hub, its name in place, the
//   header's height still; one the hub has no more is left out;
// - the room in steps of the header's width; `…` with every screen above, root first, by the mouse and by the keyboard;
// - a plain press climbs, one with a key held is the browser's; a mouse's fourth and fifth buttons step once;
// - the start edge, the targets with a mouse and a finger, long names cut, right to left (a file's bar too), High Contrast.
//
//   CHROME=/path/to/chrome node --test test/crumbs-browser.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { freePort } from "./browser.mjs";
import { crumbsLabServer } from "./crumbs-lab.mjs";
import { launchBrowser } from "./playwright-launch.mjs";

if (!process.env.CHROME && !process.env.PLAYWRIGHT_DIR) throw new Error("CHROME is not set: the path to a headless Chrome");

let server, base, browser;
before(async () => {
  const port = await freePort();
  server = await crumbsLabServer({ port });
  await server.listen();
  base = `http://127.0.0.1:${port}/test/fixtures/crumbs-lab/index.html`;
  browser = await launchBrowser();
});
after(async () => {
  await browser?.close();
  await server?.close();
});

const X = "prj_x";
const name = (i) => ["Replace header Back with breadcrumbs", "Step 1", "Foundation wave", "Resolver", "Write its tests"][i];
/** Threads a..e in project X, each the next one's parent. */
const CHAIN = Object.fromEntries([["project prj_x", { id: X, name: "Pill", icon: { kind: "glyph", glyph: "bag" } }], ...["a", "b", "c", "d", "e"].map((id, i) => [`thread ${id}`, { id, title: name(i), project: X, ...(i ? { parent: { thread: "abcde"[i - 1] } } : {}) }])]);
const FINGER = { hasTouch: true, isMobile: true };

async function open(hash, { rows = CHAIN, query = {}, width = 1440, height = 900, ...context } = {}) {
  const ctx = await browser.newContext({ viewport: { width, height }, ...context });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript((r) => (globalThis.__lab ??= { rows: r, asked: [], answers: [] }), rows);
  await page.goto(`${base}?${new URLSearchParams(query)}${hash}`);
  await page.waitForFunction(() => !!globalThis.__crumbsLab && !!document.querySelector("#lab-t")?.textContent, null, { timeout: 45_000 });
  const go = (to) => page.evaluate((h) => { const { route } = globalThis.__crumbsLab; route.go(route.parseHash(h)); }, to);
  return { page, ctx, errors, go, close: () => ctx.close() };
}
const words = (page) => page.$$eval("nav.u-cr li", (all) => all.map((li) => li.querySelector(".u-cr-l")?.textContent ?? "…"));
const hash = (page) => page.evaluate(() => location.hash);
const box = (page, sel) => page.$eval(sel, (e) => { const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, r: r.right }; });
const room = async (page, px, want) => {
  await page.evaluate((w) => globalThis.__crumbsLab.setWidth(w), `${px}px`);
  await page.waitForFunction((r) => document.querySelector("nav.u-cr")?.dataset.room === r, want, { timeout: 5000 });
};

test("nothing above: no element, no height, no mark on the header; else a labelled list of links before the title", async () => {
  const t = await open("#/inbox");
  assert.equal(await t.page.$("nav.u-cr"), null);
  assert.equal(await t.page.$eval("#lab-h", (h) => h.hasAttribute("data-trail")), false);
  assert.equal(await t.page.$eval("#lab-t", (h) => h.hasAttribute("aria-current")), false);
  // A title that has not come yet is no trail; one that has is a list of itself.
  for (const [leaf, items] of [["", 0], ["Settings", 1]]) {
    const l = await open("#/inbox", { query: { leaf } });
    assert.deepEqual([await l.page.$$eval("nav.u-cr", (x) => x.length), await l.page.$$eval("nav.u-cr li", (x) => x.length)], [items, items], `leaf "${leaf}"`);
    await l.close();
  }
  await t.go("#/p/prj_x/t/c");
  await t.page.waitForSelector("nav.u-cr");
  assert.deepEqual(await words(t.page), ["Pill", name(0), name(1)]);
  const said = await t.page.$eval("nav.u-cr", (n) => ({ label: n.getAttribute("aria-label"), list: n.firstElementChild.tagName, hrefs: [...n.querySelectorAll("a")].map((a) => a.getAttribute("href")), next: !!(n.compareDocumentPosition(document.querySelector("#lab-t")) & Node.DOCUMENT_POSITION_FOLLOWING), hidden: [...n.querySelectorAll("svg")].every((s) => s.getAttribute("aria-hidden") === "true"), titles: [...n.querySelectorAll("a")].map((a) => a.title), marks: n.querySelectorAll(".u-cr-i").length }));
  assert.deepEqual(said, { label: "Breadcrumb", list: "OL", hrefs: ["#/p/prj_x/", "#/p/prj_x/t/a", "#/p/prj_x/t/b"], next: true, hidden: true, titles: ["Pill", name(0), name(1)], marks: 1 });
  assert.equal(await t.page.$eval("#lab-h", (h) => h.dataset.trail), "stacked");
  // Back to a root: the mark goes with the trail.
  await t.go("#/inbox");
  await t.page.waitForFunction(() => !document.querySelector("nav.u-cr") && !document.querySelector("#lab-h").hasAttribute("data-trail"));
  assert.deepEqual(t.errors, []);
  await t.close();
});

test("parents not on the device: their kind at once, one read, their names in place, nothing moved; one that is gone is left out", async () => {
  const rows = { "project prj_x": CHAIN["project prj_x"], "thread c": CHAIN["thread c"] };
  const t = await open("#/p/prj_x/t/c", { rows });
  assert.deepEqual(await words(t.page), ["Pill", "Thread"]);
  assert.equal(await t.page.$eval("nav.u-cr li:last-child a", (a) => a.getAttribute("href")), "#/p/prj_x/t/b");
  const was = await box(t.page, "#lab-h");
  await t.page.waitForFunction(() => globalThis.__lab.answers.length > 0);
  const entry = (thread, title, parent) => ({ thread, project: "prj_x", current: { title }, lineage: { parent } });
  await t.page.evaluate((all) => globalThis.__lab.answers[0](all), [entry("b", name(1), "a"), entry("a", name(0), null)]);
  await t.page.waitForFunction((n) => document.querySelector("nav.u-cr").textContent.includes(n), name(0));
  assert.deepEqual(await words(t.page), ["Pill", name(0), name(1)]);
  assert.deepEqual(await box(t.page, "#lab-h"), was, "the header stands as it did");
  await t.page.waitForTimeout(150);
  assert.deepEqual(await t.page.evaluate(() => globalThis.__lab.asked), ["c"], "asked once");
  await t.close();
  const g = await open("#/p/prj_x/t/c", { rows });
  await g.page.waitForFunction(() => globalThis.__lab.answers.length > 0);
  await g.page.evaluate(() => globalThis.__lab.answers[0]([]));
  // Left with the project alone, which the sidebar beside it shows already: no trail, and today's header.
  await g.page.waitForFunction(() => !document.querySelector("nav.u-cr"));
  await g.close();
  // Refused (offline): what is there stays, and works.
  const o = await open("#/p/prj_x/t/c", { rows });
  await o.page.waitForFunction(() => globalThis.__lab.answers.length > 0);
  await o.page.evaluate(() => globalThis.__lab.answers[0](null));
  await o.page.waitForTimeout(100);
  assert.deepEqual(await words(o.page), ["Pill", "Thread"]);
  await o.page.click("nav.u-cr li:last-child a");
  assert.equal(await hash(o.page), "#/p/prj_x/t/b");
  assert.deepEqual(o.errors, []);
  await o.close();
});

test("the room, in steps of the header's width: what is named; the full path always whole, by the mouse and the keyboard", async () => {
  const t = await open("#/p/prj_x/t/e");
  const { page } = t;
  await room(page, 1000, "wide");
  assert.deepEqual(await words(page), ["Pill", "…", name(2), name(3)]);
  await room(page, 700, "mid");
  assert.deepEqual(await words(page), ["Pill", "…", name(3)]);
  await room(page, 400, "tight");
  assert.deepEqual(await words(page), ["…", name(3)]);
  await page.focus(".u-cr-more");
  await page.keyboard.press("Enter");
  await page.waitForSelector(".u-cr-menu [role=menuitem]");
  const all = ["Pill", name(0), name(1), name(2), name(3)];
  assert.deepEqual(await page.$$eval(".u-cr-menu [role=menuitem] .u-menu-l", (x) => x.map((e) => e.textContent.trim())), all);
  assert.equal(await page.getAttribute(".u-cr-more", "aria-label"), "Show full path");
  const starts = await page.$$eval(".u-cr-menu .u-menu-l", (x) => x.map((e) => Math.round(e.getBoundingClientRect().x)));
  assert.equal(new Set(starts).size, 1, `the names start on one line: ${starts}`);
  await page.keyboard.press("Escape");
  await page.waitForSelector(".u-cr-menu [role=menuitem]", { state: "hidden" });
  await page.waitForFunction(() => document.activeElement?.classList.contains("u-cr-more"));
  await page.click(".u-cr-more");
  await page.click(`.u-cr-menu [role=menuitem]:has-text("${name(0)}")`);
  await page.waitForFunction(() => location.hash === "#/p/prj_x/t/a");
  assert.deepEqual(t.errors, []);
  await t.close();
});

test("a press climbs and goes back over what it left; one with a key held is the browser's", async () => {
  const t = await open("#/p/prj_x/t/a");
  for (const id of ["b", "c", "d"]) await t.go(`#/p/prj_x/t/${id}`);
  await t.page.waitForFunction(() => document.querySelectorAll("nav.u-cr a").length === 4);
  const n = await t.page.evaluate(() => history.length);
  await t.page.click("nav.u-cr a >> nth=2", { modifiers: ["Shift"] }).catch(() => {});
  assert.equal(await hash(t.page), "#/p/prj_x/t/d", "Shift: a window of the browser's, this one still");
  await t.page.click("nav.u-cr a >> nth=1");
  await t.page.waitForFunction(() => location.hash === "#/p/prj_x/t/a");
  assert.equal(await t.page.evaluate(() => history.length), n, "stepped back, nothing written");
  assert.equal(await t.page.evaluate(() => globalThis.__crumbsLab.route.canGoBackHistory()), false);
  await t.close();
});

test("a mouse's fourth and fifth buttons go one step back and forward, in a field too", async () => {
  const t = await open("#/p/prj_x/t/a", { query: { field: "1" } });
  for (const id of ["b", "c", "d"]) await t.go(`#/p/prj_x/t/${id}`);
  await t.page.waitForFunction(() => location.hash === "#/p/prj_x/t/d");
  const cdp = await t.ctx.newCDPSession(t.page);
  const at = await box(t.page, "#lab-f");
  const press = async (button, buttons) => {
    for (const type of ["mousePressed", "mouseReleased"]) await cdp.send("Input.dispatchMouseEvent", { type, x: at.x + 5, y: at.y + 5, button, buttons: type === "mousePressed" ? buttons : 0, clickCount: 1 });
    await t.page.waitForTimeout(250);
    return hash(t.page);
  };
  assert.equal(await press("back", 8), "#/p/prj_x/t/c", "one step, never two");
  assert.equal(await press("back", 8), "#/p/prj_x/t/b");
  assert.equal(await press("forward", 16), "#/p/prj_x/t/c");
  await t.close();
});

test("a mouse: the trail and the title start on one line, a row over it, targets 24 high that touch, no name past the header", async () => {
  const t = await open("#/p/prj_x/t/e");
  const { page } = t;
  for (const [px, want] of [[1000, "wide"], [560, "mid"], [320, "tight"]]) {
    await room(page, px, want);
    const at = await page.evaluate(() => {
      const r = (e) => e.getBoundingClientRect();
      const text = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect(); };
      const items = [...document.querySelectorAll("nav.u-cr .u-cr-a")].map(r);
      return { first: items[0].x, title: text(document.querySelector("#lab-t")).x, items: items.map((b) => [b.x, b.right, b.height]), nav: r(document.querySelector("nav.u-cr")), who: r(document.querySelector("#lab-t")).y, end: r(document.querySelector("#lab-h")).right, scroll: document.documentElement.scrollWidth <= innerWidth };
    });
    assert.ok(Math.abs(at.first - at.title) <= 0.5, `${want}: ${at.first} and ${at.title}`);
    for (const [i, [x, right, h]] of at.items.entries()) {
      assert.ok(h >= 24, `${want}: ${h} high`);
      assert.ok(right <= at.end - 16 + 0.5, `${want}: inside the header`);
      if (i) assert.ok(Math.abs(x - at.items[i - 1][1]) <= 0.5, `${want}: no gap between two`);
    }
    assert.ok(at.nav.height <= 24.5 && at.nav.bottom <= at.who + 0.5, `${want}: one line, over the title`);
    assert.ok(at.scroll, want);
  }
  // The tone under the pointer reaches past the words and leaves the page's edge 8px at least.
  await page.hover("nav.u-cr li:last-child .u-cr-a");
  const tone = await page.$eval("nav.u-cr li:last-child .u-cr-g", (g) => { const c = getComputedStyle(g, "::before"); return { ground: c.backgroundColor, start: c.left, radius: c.borderTopLeftRadius }; });
  assert.deepEqual([tone.start, tone.radius], ["-6px", "999px"]);
  assert.notEqual(tone.ground, "rgba(0, 0, 0, 0)");
  await t.close();
});

test("a finger, on a phone and an iPad: every target 44 by 44, a short name's too; the trail shares the tools' row, the title has the next", async () => {
  const rows = { ...CHAIN, "thread b": { ...CHAIN["thread b"], title: "QA" } };
  for (const [width, height, what] of [[390, 844, "phone"], [834, 1194, "iPad"]]) {
    const t = await open("#/p/prj_x/t/c", { rows, width, height, ...FINGER });
    await t.page.waitForSelector("nav.u-cr a");
    assert.deepEqual(await words(t.page), what === "phone" ? ["…", "QA"] : ["Pill", "…", "QA"]);
    for (const b of await t.page.$$eval(".u-cr-a", (all) => all.map((e) => { const r = e.getBoundingClientRect(); return [r.width, r.height]; }))) assert.ok(b[0] >= 44 && b[1] >= 44, `${what}: ${b}`);
    const [nav, tools, title, header] = [await box(t.page, "nav.u-cr"), await box(t.page, ".u-trail-tools"), await box(t.page, "#lab-t"), await box(t.page, "#lab-h")];
    assert.ok(Math.abs(nav.y + nav.h / 2 - (tools.y + tools.h / 2)) <= 1, `${what}: one middle line`);
    assert.ok(title.y >= nav.y + nav.h - 0.5 && title.w >= header.w - 33, `${what}: the title's own row, whole`);
    if (what === "phone") {
      await t.page.tap(".u-cr-more");
      await t.page.waitForSelector(".u-menu-sheet.u-cr-menu [role=menuitem]");
      for (const h of await t.page.$$eval(".u-cr-menu [role=menuitem]", (all) => all.map((e) => e.getBoundingClientRect().height))) assert.ok(h >= 44, `a row ${h} high`);
    }
    assert.deepEqual(t.errors, []);
    await t.close();
  }
});

test("inline: one row with the title, which keeps half of it; long names are cut, the parent's last, and said whole", async () => {
  const [long, root, own] = ["parent", "root", "title"].map((x) => `The ${x}'s name, long enough to run past any header it is ever drawn in, whatever the width of it`);
  const rows = { ...CHAIN, "project prj_x": { ...CHAIN["project prj_x"], name: root }, "thread a": { ...CHAIN["thread a"], title: long }, "thread b": { ...CHAIN["thread b"], title: own } };
  const t = await open("#/p/prj_x/t/b", { rows, query: { shape: "inline" } });
  await room(t.page, 700, "mid");
  const at = await t.page.evaluate(() => { const r = (s) => document.querySelector(s).getBoundingClientRect(); return { nav: r("nav.u-cr"), title: r("#lab-t"), items: [...document.querySelectorAll("nav.u-cr li")].map((e) => e.getBoundingClientRect().width), header: r("#lab-h").width - 32 }; });
  assert.ok(at.nav.width <= at.header / 2 + 0.5, "half the row at most");
  assert.ok(Math.abs(at.nav.y + at.nav.height / 2 - (at.title.y + at.title.height / 2)) <= 1.5, "centred on each other");
  assert.ok(at.items[0] >= 47.5 && at.items[0] < at.items[1], `the root gives way first: ${at.items}`);
  assert.equal(await t.page.getAttribute("nav.u-cr li:last-child a", "title"), long);
  await t.close();
});

test("right to left: the separators turn, in a file's bar too, and the trail starts at the title's edge", async () => {
  for (const bar of ["", "dlv"]) {
    const t = await open("#/p/prj_x/t/c", { query: { dir: "rtl", bar } });
    await t.page.waitForSelector("nav.u-cr a");
    assert.deepEqual([...new Set(await t.page.$$eval(".u-cr-c", (all) => all.map((e) => getComputedStyle(e).scale)))], ["-1 1"], bar || "plain");
    const [first, title] = [await box(t.page, "nav.u-cr li:first-child a"), await box(t.page, "#lab-t")];
    assert.ok(Math.abs(first.r - title.r) <= 0.5, `${first.r} and ${title.r}`);
    await t.close();
  }
  const l = await open("#/p/prj_x/t/c", { query: { bar: "dlv" } });
  assert.equal(await l.page.$eval(".u-cr-c", (e) => getComputedStyle(e).scale), "none", "left to right: as drawn");
  await l.close();
});

test("High Contrast: the crumb a key is on takes the system's selection", async () => {
  const t = await open("#/p/prj_x/t/c", { forcedColors: "active" });
  await t.page.waitForSelector("nav.u-cr a");
  await t.page.keyboard.press("Tab");
  const drawn = await t.page.evaluate(() => {
    const a = document.activeElement;
    const probe = document.createElement("i");
    probe.style.cssText = "forced-color-adjust:none;background:Highlight";
    document.body.append(probe);
    return { on: a.className, ground: getComputedStyle(a.querySelector(".u-cr-g"), "::before").backgroundColor, want: getComputedStyle(probe).backgroundColor };
  });
  assert.equal(drawn.on, "u-cr-a");
  assert.equal(drawn.ground, drawn.want);
  await t.close();
});
