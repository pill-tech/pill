// Sidebar Pages, kit 3 (wiki `architecture/sidebar-pages/kit-3-workbench`): the workbench's helpers in a real browser. Each
// View here is mounted by the shipped module (minified, as the app builds it) through the sandbox host page, so what is
// tested is what a View gets: the grouped list's keys, its one Tab stop, and the keyboard, folds and scroll kept over an
// update; tabs and their panels; the split button's menu; checks, an agent followed live, and a patch; that `destroy`
// leaves no element, attribute, listener, timer or feed behind; the app's High Contrast and the system's; reduced motion;
// the 44px a finger needs; and the first paint in the member's own theme and text size.
//
//   CHROME=<headless Chrome> node --test test/sidebar-pages-kit3-browser.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const FRAME_HTML = readFileSync(resolve(HERE, "../public/sandbox/frame.html"), "utf8");
const { PALETTES } = await load("appearance/palettes");
const { FACES, faceRule } = await load("views/fonts");
/** The faces a View's frame has in the app, for a test that measures words. */
const FONTS = FACES.map((f) => faceRule(f.family, f.weight, readFileSync(resolve(HERE, "../public", `.${f.file}`)).toString("base64"), f.unicodeRange)).join("");
/** Every built-in View's own page, as it ships: `<niche>/<slug>` to its html. */
const STOCK = resolve(HERE, "../../../crates/hub/stock_views");
const stockViews = () => new Map(readdirSync(STOCK).sort().flatMap((n) => readdirSync(resolve(STOCK, n)).sort().map((s) => [`${n}/${s}`, readFileSync(resolve(STOCK, n, s, "index.html"), "utf8")])));
/** The kit a built-in View is made for, as its manifest says: it is mounted under that one. */
const kitOf = (name) => JSON.parse(readFileSync(resolve(STOCK, name, "manifest.json"), "utf8")).kit;
const paletteOf = (id) => PALETTES.find((p) => p.id === id);

async function bundle() {
  const { build } = await import("vite");
  const out = await build({
    configFile: false,
    logLevel: "silent",
    root: resolve(HERE, ".."),
    build: { write: false, minify: true, target: "es2022", lib: { entry: resolve(HERE, "../src/sidebar-pages/index.ts"), formats: ["es"], fileName: "sidebar-pages" }, rolldownOptions: { output: { codeSplitting: false } } },
  });
  return (Array.isArray(out) ? out[0] : out).output.find((o) => o.type === "chunk").code;
}

// The app's page: one View, and an app that keeps what it is asked and answers a feed when the test says.
const HOST_JS = `
import * as sp from "/bundle.js";
window.app = { asked: [], feeds: [], menu: null };
window.mount = (html, theme, kit = 3, fontCss = "") => {
  const { app } = window;
  const rec = (window.rec = { ready: 0, faults: [], errors: [] });
  const box = document.createElement("div");
  box.style.cssText = "position: fixed; inset: 0";
  document.body.replaceChildren(box);
  window.m = sp.mountPage({
    parent: box, html, kitCss: sp.kitCss, fontCss, kit, theme, title: "View",
    host: {
      menu: (items, anchor) => (app.asked.push(["menu", items]), (app.under = anchor ?? null), new Promise((ok) => (app.menu = ok))),
      open: (t) => (app.asked.push(["open", t]), null),
      discuss: (b) => (app.asked.push(["discuss", b]), null),
      data: { subscribe: (c, q, emit, fail) => { const f = { c, q, emit, fail, on: true }; app.feeds.push(f); return () => { f.on = false; }; } },
    },
    onReady: () => rec.ready++, onFault: (f) => rec.faults.push(f), onError: (e) => rec.errors.push(e.message),
  }, { doc: document, win: window });
  const f = box.querySelector("iframe");
  f.style.cssText = "display: block; width: 100%; height: 100%; border: 0";
};
window.hostReady = true;
`;

let server;
let base;
let browser;
before(async () => {
  const code = await bundle();
  const send = (res, type, body) => res.writeHead(200, { "content-type": `${type}; charset=utf-8` }).end(body);
  server = createServer((req, res) => {
    const { pathname } = new URL(req.url, "http://x");
    if (pathname === "/") return send(res, "text/html", '<!doctype html><meta charset="utf-8"><title>host</title><body><script type="module" src="/host.js"></script></body>');
    if (pathname === "/host.js") return send(res, "text/javascript", HOST_JS);
    if (pathname === "/bundle.js") return send(res, "text/javascript", code);
    if (pathname === "/sandbox/frame.html") return send(res, "text/html", FRAME_HTML);
    res.writeHead(404).end();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  base = `http://127.0.0.1:${server.address().port}`;
  browser = await launchBrowser();
});
after(async () => {
  await browser?.close();
  server?.close();
});

const DESK = { mode: "dark", frame: "desk", pointer: "fine", safeB: 0, kb: 0 };
const PHONE = { mode: "dark", frame: "phone", pointer: "coarse", safeB: 34, kb: 0 };

/**
 * Mounts a View whose body is `html` and whose script is `script` (with `$` for an id), and answers its page and frame.
 * With `script` null the View is whole as it is, its own names and `pill.ready()` its own.
 * `scale` is the pixels of a screen's CSS pixel, as the screen itself has them. Chromium stands text on a screen's own pixels but on whole
 * CSS ones where Playwright only emulates the scale, so there it is a browser of its own; WebKit's is the same either way.
 * Everything a View adds to the window, the document or a clock is counted from before its script runs (`held()`; what Playwright adds as it presses is left out).
 */
async function view(t, html, script, { theme = DESK, kit = 3, width = 1180, height = 856, context = {}, fonts = "", scale = 0 } = {}) {
  const real = scale && BROWSER === "chromium" ? await launchBrowser({ flags: [`--force-device-scale-factor=${scale}`, `--window-size=${Math.max(width, 500)},${height + 160}`] }) : null;
  const ctx = await (real ?? browser).newContext({ viewport: real ? null : { width, height }, hasTouch: theme.pointer === "coarse", ...(scale && !real ? { deviceScaleFactor: scale } : {}), ...context });
  t.after(() => (real ?? ctx).close());
  const page = await ctx.newPage();
  await page.goto(base);
  await page.waitForFunction(() => window.hostReady === true);
  if (real) await page.addStyleTag({ content: `iframe { width: ${width}px !important; height: ${height}px !important; }` });
  if (scale) assert.equal(await page.evaluate(() => devicePixelRatio), scale);
  const count = `<script>
    window.__held = { on: new Map(), timers: new Set() };
    for (const [name, on] of [["window", window], ["document", document]]) {
      const [add, remove] = [on.addEventListener, on.removeEventListener];
      const key = (type, fn, o) => name + ":" + type + ":" + (typeof o === "object" && o ? !!o.capture : !!o);
      on.addEventListener = function (type, fn, o) { const k = key(type, fn, o); __held.on.set(k, (__held.on.get(k) || 0) + 1); return add.call(on, type, fn, o); };
      on.removeEventListener = function (type, fn, o) { const k = key(type, fn, o); __held.on.set(k, (__held.on.get(k) || 0) - 1); return remove.call(on, type, fn, o); };
    }
    for (const [set, clear] of [["setInterval", "clearInterval"]]) {
      const [s, c] = [window[set], window[clear]];
      window[set] = (...a) => { const id = s(...a); __held.timers.add(id); return id; };
      window[clear] = (id) => { __held.timers.delete(id); return c(id); };
    }
    window.held = () => ({ on: [...__held.on].filter(([k, n]) => n !== 0 && !/__playwright|:(?:mouse|pointer|touch|click|auxclick|dblclick|contextmenu)[a-z]*:true$/.test(k)), timers: __held.timers.size });
  </script>`;
  await page.evaluate(([h, th, k, f]) => window.mount(h, th, k, f), [`${count}${html}${script === null ? "" : `<script>const $ = (id) => document.getElementById(id); const ui = pill.ui; window.said = [];\n${script}\npill.ready();</script>`}`, theme, kit, fonts]);
  await page.waitForFunction(() => window.rec.ready === 1 || window.rec.faults.length > 0, null, { timeout: 10_000 });
  assert.deepEqual(await page.evaluate(() => [window.rec.faults, window.rec.errors]), [[], []]);
  const frame = await (await page.$("iframe")).contentFrame();
  // The keyboard goes into the frame first: a View cannot take it from the app. Then what the test starts on (`start`).
  await page.focus("iframe");
  await frame.evaluate(() => window.start?.());
  return { page, frame, run: (fn, a) => frame.evaluate(fn, a), app: (fn, a) => page.evaluate(fn, a), key: (k) => page.keyboard.press(k) };
}

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** What has the keyboard, by what tells it from the rest. */
const HERE_NOW = () => {
  const e = document.activeElement;
  return e.dataset.group ? `g:${e.dataset.group}` : (e.dataset.key ?? e.dataset.tab ?? e.dataset.path ?? e.getAttribute("aria-label") ?? e.tagName);
};

const row = (id, more = {}) => ({ id, title: `Change ${id}`, icon: { name: "git-pull-request", tone: "ok", label: "Open" }, meta: [`web#${id}`], ...more });
const GROUPS = [
  { id: "ready", label: "Ready", rows: [row("a", { diff: { add: 1204, del: 0 }, avatar: { name: "Maya Lin" }, unread: true }), row("b"), row("c")] },
  { id: "none", label: "None", rows: [] },
  { id: "kept", label: "Kept", keep: true, rows: [] },
  { id: "merged", label: "Merged", count: false, rows: [row("d"), row("e")] },
];
const list = (opts = {}) => `window.list = ui.groupedList($("list"), { label: "Pull requests", groups: ${JSON.stringify(GROUPS)}, selected: "b", onSelect: (id) => said.push(["select", id]), onFold: (g, open) => said.push(["fold", g, open]), ...${JSON.stringify(opts)} });`;
const LIST = '<main class="u-page"><div id="list"></div><button id="after">After</button></main>';

test("groupedList: a tree of headings and rows, its words as text, one Tab stop, and the keys of the spec", async (t) => {
  const v = await view(t, LIST, list());
  assert.deepEqual(
    await v.run(() => {
      const el = $("list");
      const heads = [...el.querySelectorAll(".u-group-h")];
      const a = el.querySelector('[data-key="a"]');
      return {
        role: [el.getAttribute("role"), el.getAttribute("aria-label")],
        heads: heads.map((h) => [h.dataset.group, h.getAttribute("role"), h.getAttribute("aria-level"), h.getAttribute("aria-expanded"), h.textContent]),
        owns: heads.every((h) => document.getElementById(h.getAttribute("aria-owns")) === h.nextElementSibling && h.nextElementSibling.getAttribute("role") === "group"),
        row: [a.getAttribute("role"), a.getAttribute("aria-level"), a.getAttribute("aria-selected"), a.hasAttribute("data-unread")],
        figures: [...a.querySelectorAll(".u-diffstat > *")].map((e) => [e.textContent, e.hasAttribute("data-zero")]),
        face: a.querySelector(".u-avatar").textContent,
        icon: a.querySelector("pill-icon").getAttribute("aria-label"),
        chosen: [...el.querySelectorAll('[aria-selected="true"]')].map((e) => e.dataset.key),
        stops: [...el.querySelectorAll('[tabindex="0"]')].map((e) => e.dataset.key),
      };
    }),
    {
      role: ["tree", "Pull requests"],
      heads: [["ready", "treeitem", "1", "true", "Ready3"], ["kept", "treeitem", "1", "true", "Kept0"], ["merged", "treeitem", "1", "true", "Merged"]],
      owns: true,
      row: ["treeitem", "2", "false", true],
      figures: [["+1,204", false], ["−0", true]],
      face: "MLMaya Lin",
      icon: "Open",
      chosen: ["b"],
      stops: ["b"],
    },
  );
  await v.run(() => window.focus());
  await v.page.click("iframe", { position: { x: 1170, y: 850 } });
  await v.key("Tab");
  const walk = [];
  for (const k of [null, "ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowLeft", "ArrowLeft", "ArrowDown", "ArrowUp", "ArrowRight", "ArrowRight", "Home", "ArrowUp", "End", "ArrowDown"]) {
    if (k) await v.key(k);
    walk.push(await v.run(HERE_NOW));
  }
  // From the row chosen: down past a heading with no rows; Left to its heading, then folds it; Right opens, then goes in.
  assert.deepEqual(walk, ["b", "c", "g:kept", "g:merged", "d", "g:merged", "g:merged", "g:merged", "g:kept", "g:kept", "g:kept", "g:ready", "g:ready", "g:merged", "g:merged"]);
  assert.deepEqual(await v.run(() => said), [["fold", "merged", false]], "walking chooses nothing unless it is to follow");
  await v.key("ArrowRight");
  await v.key("ArrowRight");
  await v.key("Enter");
  await v.key(" ");
  assert.deepEqual(await v.run(() => [said.slice(1), document.querySelectorAll('[tabindex="0"]').length]), [[["fold", "merged", true], ["select", "d"], ["select", "d"]], 1]);
  await v.key("Tab");
  assert.equal(await v.run(HERE_NOW), "BUTTON", "one Tab stop: the next is past the list");
  await v.page.frameLocator("iframe").locator('[data-group="ready"]').click();
  assert.deepEqual(await v.run(() => [said.at(-1), document.querySelector('[data-group="ready"]').nextElementSibling.hidden]), [["fold", "ready", false], true]);
});

test("groupedList: a row's title, on one line, is its hint too, as text", async (t) => {
  const v = await view(t, LIST, list({ groups: [{ id: "g", label: "Ready", rows: [row("a", { title: "Bump <b>undici</b> from 6.21.1 to 6.21.2" }), row("b", { title: undefined })] }] }));
  assert.deepEqual(await v.run(() => [...document.querySelectorAll(".u-wrow-t")].map((e) => [e.title, e.textContent, e.children.length])), [["Bump <b>undici</b> from 6.21.1 to 6.21.2", "Bump <b>undici</b> from 6.21.1 to 6.21.2", 0], ["", "", 0]]);
});

test("groupedList: right to left, the arrows that open and fold change sides", async (t) => {
  const v = await view(t, `<main class="u-page" dir="rtl"><div id="list"></div></main>`, `${list()} window.start = () => list.focus();`);
  await v.key("ArrowRight");
  assert.equal(await v.run(HERE_NOW), "g:ready");
  await v.key("ArrowRight");
  await v.key("ArrowLeft");
  assert.deepEqual(await v.run(() => said), [["fold", "ready", false], ["fold", "ready", true]]);
});

test("groupedList: follow tells the row walked to once the keys rest, and an older word from the Page does not take it back", async (t) => {
  const v = await view(t, LIST, `${list({ follow: true, selected: "a" })} window.start = () => list.focus();`);
  for (const k of ["ArrowDown", "ArrowDown"]) await v.key(k);
  assert.deepEqual(await v.run(() => [said, document.querySelector('[aria-selected="true"]').dataset.key]), [[], "c"], "marked at once, told later");
  await v.run(() => list.update({ selected: "a" }));
  assert.equal(await v.run(() => document.querySelector('[aria-selected="true"]').dataset.key), "c");
  await wait(250);
  assert.deepEqual(await v.run(() => said), [["select", "c"]], "once, the last");
  await v.run(() => list.update({ selected: "a" }));
  assert.equal(await v.run(() => document.querySelector('[aria-selected="true"]').dataset.key), "a", "the Page's word stands after it");
});

test("groupedList: an update keeps the keyboard, the person's folds and the scroll; a row that goes leaves the keyboard near", async (t) => {
  const many = Array.from({ length: 40 }, (_, i) => row(`m${i}`));
  const v = await view(t, '<main class="u-page"><div id="box" style="height: 300px; overflow: auto"><div id="list"></div></div></main>', `${list({ groups: [...GROUPS, { id: "many", label: "Many", rows: many }], selected: null })}
    window.groups = (f) => list.update({ groups: f(${JSON.stringify([...GROUPS, { id: "many", label: "Many", rows: many }])}) });
    window.start = () => { document.querySelector('[data-group="merged"]').click(); document.querySelector('[data-key="m20"]').focus(); };`);
  const at = () => v.run(() => { const e = document.activeElement; return [e.dataset.key, e === window.same, Math.round(e.getBoundingClientRect().top), document.querySelector('[data-group="merged"]')?.getAttribute("aria-expanded")]; });
  await v.run(() => { window.same = document.activeElement; });
  const [, , top] = await at();
  // Its words change, another row comes in at the end, and the Page says its groups are open.
  await v.run(() => groups((g) => (g[4].rows[20].title = "New words", g[4].rows.push({ ...g[4].rows[0], id: "last" }), g[3].open = true, g)));
  assert.deepEqual(await at(), ["m20", true, top, "false"], "the same element, where it was, and the fold the person made");
  assert.equal(await v.run(() => document.activeElement.querySelector(".u-wrow-t").textContent), "New words");
  // It goes to another group: known by its id, it takes the keyboard along.
  await v.run(() => groups((g) => (g[0].rows.push(...g[4].rows.splice(20, 1)), g)));
  assert.deepEqual((await at()).slice(0, 2), ["m20", true]);
  // It goes for good: the keyboard is on what stands in its place, never lost.
  await v.run(() => groups((g) => (g[4].rows.splice(20, 1), g)));
  assert.match((await at())[0] ?? (await v.run(HERE_NOW)), /^(?:g:|m\d+)/);
  assert.equal(await v.run(() => document.querySelectorAll('#list [tabindex="0"]').length), 1);
  await v.run(() => list.update({ groups: [], empty: "Nothing open" }));
  assert.deepEqual(await v.run(() => [$("list").textContent, $("list").getAttribute("role")]), ["Nothing open", null]);
  await v.run(() => list.update({ groups: [{ id: "x", label: "X", rows: [{ id: "x1", title: "<b>One</b>", icon: { name: "check", label: "Done" }, avatar: { name: "Sam", image: "https://example.com/a.png" }, at: Date.now() - 120000 }] }] }));
  assert.deepEqual(await v.run(() => [document.querySelector(".u-wrow-t").innerHTML, document.querySelector(".u-avatar img"), document.querySelector(".u-ago").textContent, $("list").getAttribute("role")]), ["&lt;b&gt;One&lt;/b&gt;", null, "2m", "tree"], "words as text; a picture from the network is none");
});

test("groupedList: a group the Page folds over the keyboard leaves it on that group's heading; until someone is in the list, the Tab stop is the row chosen", async (t) => {
  const v = await view(t, LIST, `${list()}
    window.fold = (id, open) => list.update({ groups: ${JSON.stringify(GROUPS)}.map((g) => (g.id === id ? { ...g, open } : g)) });`);
  const stops = () => v.run(() => [...$("list").querySelectorAll('[tabindex="0"]')].map((e) => e.dataset.key ?? `g:${e.dataset.group}`));
  assert.deepEqual(await stops(), ["b"]);
  await v.run(() => list.update({ selected: "d" }));
  assert.deepEqual(await stops(), ["d"], "nobody has been in it: the stop goes with the choice");
  await v.run(() => document.querySelector('[data-key="c"]').focus());
  await v.run(() => list.update({ selected: "e" }));
  assert.deepEqual([await stops(), await v.run(HERE_NOW)], [["c"], "c"], "someone has: it stays where they were");
  await v.run(() => fold("ready", false));
  // Past the browser's next drawing, which is when it lets go of what is no longer shown.
  await wait(100);
  assert.deepEqual([await stops(), await v.run(HERE_NOW)], [["g:ready"], "g:ready"]);
  await v.key("ArrowRight");
  await v.key("ArrowDown");
  assert.equal(await v.run(HERE_NOW), "a", "and the keys go on from there");
});

test("groupedList: past 300 rows only those near the screen are drawn, and the keys still reach every one", async (t) => {
  const v = await view(t, '<main class="u-page"><div id="box" style="height: 440px; overflow: auto"><div id="list"></div></div></main>', `
    const rows = (g, n) => Array.from({ length: n }, (_, i) => ({ id: g + i, title: g + " " + i, icon: { name: "check", label: "Done" }, meta: ["m"] }));
    window.list = ui.groupedList($("list"), { label: "Long", groups: [{ id: "one", label: "One", rows: rows("a", 2000) }, { id: "two", label: "Two", rows: rows("b", 3000) }], onSelect: (id) => said.push(id) });`);
  const drawn = () => v.run(() => ({ n: document.querySelectorAll(".u-wrow").length, high: $("list").scrollHeight }));
  const first = await drawn();
  assert.ok(first.n < 40, `${first.n} drawn`);
  assert.ok(first.high > 5000 * 44, "the scrollbar is the whole list's");
  await v.run(() => { $("box").scrollTop = 1000 * 44; });
  await wait(150);
  assert.deepEqual(await v.run(() => { const b = $("box").getBoundingClientRect(); const e = document.elementFromPoint(b.left + 100, b.top + 200).closest(".u-wrow"); return [Math.abs(Number(e.dataset.key.slice(1)) - 1003) < 6, e.getAttribute("aria-setsize"), e.getAttribute("aria-posinset") === String(Number(e.dataset.key.slice(1)) + 1)]; }), [true, "2000", true]);
  await v.run(() => list.focus());
  await v.key("End");
  assert.equal(await v.run(HERE_NOW), "b2999");
  await v.key("ArrowUp");
  await v.key("Enter");
  const seen = () => v.run(() => { const b = $("box").getBoundingClientRect(); const r = document.activeElement.getBoundingClientRect(); return r.top >= b.top - 1 && r.bottom <= b.bottom + 1; });
  assert.deepEqual([await v.run(HERE_NOW), await v.run(() => said), await seen()], ["b2998", ["b2998"], true]);
  // Scrolled far from it with a wheel, the row with the keyboard is still there to go on from.
  await v.run(() => { $("box").scrollTop = 0; });
  await wait(150);
  assert.equal(await v.run(HERE_NOW), "b2998");
  await v.key("ArrowUp");
  assert.deepEqual([await v.run(HERE_NOW), await seen()], ["b2997", true]);
  await v.key("Home");
  assert.equal(await v.run(HERE_NOW), "g:one");
  await v.key("ArrowLeft");
  assert.ok((await drawn()).high < 3100 * 44, "a group folded takes its rows' room away");
  assert.ok((await drawn()).n < 60);
});

test("tabs: the kit's switch, one Tab stop, its panels shown and hidden, and put back as they were", async (t) => {
  const v = await view(t, '<main class="u-page"><div id="tabs"></div><p id="one">One</p><p id="two" role="note">Two</p></main>', `
    window.tabs = ui.tabs($("tabs"), { label: "Item", tabs: [{ id: "o", label: "Overview", panel: $("one") }, { id: "d", label: "Diff", count: 3, panel: $("two") }], onChange: (id) => said.push(id) }); window.start = () => tabs.focus();`);
  const now = () => v.run(() => ({ on: [...$("tabs").children].map((b) => [b.textContent, b.getAttribute("role"), b.getAttribute("aria-selected"), b.tabIndex, document.getElementById(b.getAttribute("aria-controls"))?.id]), hidden: [$("one").hidden, $("two").hidden], role: [$("tabs").className, $("tabs").getAttribute("role"), $("two").getAttribute("role"), $("two").getAttribute("aria-label")] }));
  assert.deepEqual(await now(), { on: [["Overview", "tab", "true", 0, "one"], ["Diff3", "tab", "false", -1, "two"]], hidden: [false, true], role: ["u-seg u-tabs", "tablist", "tabpanel", "Diff"] });
  await v.key("ArrowRight");
  await v.key("ArrowRight");
  assert.deepEqual([await v.run(HERE_NOW), await v.run(() => said), (await now()).hidden], ["d", ["d"], [true, false]], "its end is its end");
  await v.run(() => tabs.update({ tabs: [{ id: "o", label: "Overview", panel: $("one") }, { id: "d", label: "Diff", count: 4, panel: $("two") }] }));
  assert.deepEqual([await v.run(HERE_NOW), (await now()).on[1][0]], ["d", "Diff4"], "an update keeps the choice and the keyboard");
  await v.key("Home");
  assert.deepEqual(await v.run(() => said), ["d", "o"]);
  await v.run(() => tabs.destroy());
  assert.deepEqual(await v.run(() => [$("tabs").outerHTML, $("one").outerHTML, $("two").outerHTML, held()]), ['<div id="tabs" class=""></div>', '<p id="one">One</p>', '<p id="two" role="note">Two</p>', { on: [], timers: 0 }]);
});

test("splitButton: two halves of one capsule; the second asks the app's menu, and what is chosen comes back with the keyboard", async (t) => {
  const v = await view(t, '<main class="u-page"><div><div id="go"></div></div></main>', `
    window.go = ui.splitButton($("go"), { label: "Merge", icon: "git-merge", kind: "pri", menuLabel: "Merge options", items: [{ id: "squash", label: "Squash" }, { id: "no", label: "Rebase", disabled: true }], onPress: () => said.push("press"), onChoose: (id) => said.push(id) });`);
  const at = v.page.frameLocator("iframe");
  await at.getByRole("button", { name: "Merge", exact: true }).click();
  await at.getByRole("button", { name: "Merge options" }).click();
  await v.page.waitForFunction(() => window.app.menu);
  assert.deepEqual(await v.app(() => window.app.asked), [["menu", [{ id: "squash", label: "Squash" }, { id: "no", label: "Rebase", disabled: true }]]]);
  assert.deepEqual(await v.run(() => [...$("go").children].map((b) => [b.className, b.getAttribute("aria-expanded")])), [["u-btn pri", null], ["u-btn pri", "true"]]);
  await v.app(() => window.app.menu("squash"));
  await v.frame.waitForFunction(() => said.length === 2);
  assert.deepEqual(await v.run(() => [said, $("go").lastChild.getAttribute("aria-expanded"), document.activeElement === $("go").lastChild]), [["press", "squash"], "false", true]);
  // Stilled as it is pressed, the first half keeps the keyboard and does nothing; the menu still opens.
  await v.run(() => { go.focus(); go.update({ disabled: true, label: "Merging", kind: undefined }); });
  await v.key("Enter");
  assert.deepEqual(await v.run(() => [said.length, document.activeElement === $("go").firstChild, $("go").firstChild.getAttribute("aria-disabled"), $("go").firstChild.className]), [2, true, "true", "u-btn"]);
  await v.run(() => $("go").lastChild.focus());
  await v.key("ArrowDown");
  await v.page.waitForFunction(() => window.app.asked.length === 2);
  await v.app(() => window.app.menu(null));
  // With nothing in it to choose, the second half says so and opens nothing; once there is, it does.
  await v.run(() => { go.update({ items: [{ id: "squash", label: "Squash", disabled: true }, "-", { id: "no", label: "Rebase", disabled: true }] }); $("go").lastChild.focus(); });
  await v.key("Enter");
  await v.key("ArrowDown");
  await wait(50);
  assert.deepEqual([await v.run(() => ["aria-disabled", "aria-expanded"].map((a) => $("go").lastChild.getAttribute(a))), await v.app(() => window.app.asked.length)], [["true", "false"], 2]);
  await v.run(() => go.update({ items: [{ id: "squash", label: "Squash", disabled: true }, { id: "undo", label: "Undo" }] }));
  assert.equal(await v.run(() => $("go").lastChild.getAttribute("aria-disabled")), null);
  await v.key("ArrowDown");
  await v.page.waitForFunction(() => window.app.asked.length === 3);
  await v.run(() => go.destroy());
  await v.app(() => window.app.menu("squash"));
  await wait(100);
  assert.deepEqual(await v.run(() => [said.length, $("go").outerHTML, held()]), [2, '<div id="go" class=""></div>', { on: [], timers: 0 }], "gone, it hears nothing more");
  const box = await view(t, '<main class="u-page"><div><div id="go"></div></div></main>', 'ui.splitButton($("go"), { label: "Merge", menuLabel: "More", items: [] });');
  assert.deepEqual(await box.run(() => { const [a, b] = [...$("go").children].map((x) => x.getBoundingClientRect()); return [Math.round(b.left - a.right), a.height, b.height, b.width]; }), [1, 32, 32, 32]);
});

const CHECKS = [
  { name: "Lint", state: "passed", ms: 41_000, url: "https://example.com/1" },
  { name: "Docs", state: "skipped" },
  { name: "Test", state: "failed", ms: 252_000, url: "https://example.com/2" },
  { name: "Build", state: "running", ms: 3_720_000 },
  { name: "Deploy", state: "queued" },
];
test("checksLedger: what needs looking at first, its tally, and past `most` the passed and skipped in one row", async (t) => {
  const v = await view(t, '<main class="u-page"><div id="c"></div><div id="none"></div></main>', `
    window.c = ui.checksLedger($("c"), { label: "Checks", checks: ${JSON.stringify(CHECKS)}, onOpen: (x) => said.push(x.name) }); ui.checksLedger($("none"), { label: "Checks", checks: [] });`);
  const rows = () => v.run(() => [...document.querySelectorAll("#c .u-lrow")].map((r) => [r.tagName, r.dataset.state ?? null, [...r.children].map((x) => (x.tagName === "PILL-ICON" ? `${x.getAttribute("name")}${x.hasAttribute("data-spin") ? "*" : ""}` : x.textContent)).filter(Boolean).join(" ")]));
  assert.deepEqual(await rows(), [
    ["BUTTON", "failed", "x Test Failed 4m 12s link"],
    ["DIV", "running", "loader* Build Running 1h 02m"],
    ["DIV", "queued", "clock Deploy Queued"],
    ["BUTTON", "passed", "check Lint Passed 41s link"],
    ["DIV", "skipped", "skip Docs Skipped"],
  ]);
  assert.deepEqual(await v.run(() => [[...document.querySelectorAll("#c .u-tally > .u-tone")].map((x) => [x.textContent, x.dataset.tone ?? null]), $("none").querySelector(".u-note").textContent]), [[["1 failed", "fault"], ["1 running", "warn"], ["1 queued", null], ["1 passed", null], ["1 skipped", null]], "No checks"]);
  await v.run(() => document.querySelector('[data-state="passed"]').focus());
  await v.key("Enter");
  // Its run again: the row stays the keyboard's though it moves up the list.
  await v.run((checks) => c.update({ checks: checks.map((x) => (x.name === "Lint" ? { ...x, state: "failed" } : x)) }), CHECKS);
  assert.deepEqual(await v.run(() => [said, document.activeElement.querySelector(".u-clip").textContent, document.activeElement.dataset.state]), [["Lint"], "Lint", "failed"]);
  const many = [...CHECKS, ...Array.from({ length: 11 }, (_, i) => ({ name: `Shard ${i}`, state: "passed" }))];
  await v.run((checks) => c.update({ checks }), many);
  assert.deepEqual((await rows()).map((r) => r[2]), ["x Test Failed 4m 12s link", "loader* Build Running 1h 02m", "clock Deploy Queued", "check 12 passed1 skipped chevron-down"], "none that needs looking at is folded away");
  // What is folded is counted there and not in the heading too, a mid-dot of the kit's own between its two counts.
  const tallies = () => v.run(() => [...document.querySelectorAll("#c .u-tally")].map((x) => [...x.children].map((y) => (y.className === "u-sep" ? "·" : y.textContent)).join(" ")));
  assert.deepEqual(await tallies(), ["1 failed · 1 running · 1 queued", "12 passed · 1 skipped"]);
  assert.deepEqual(await v.run(() => { const [f, n] = [document.querySelector("#c .u-lrow > .u-tally"), document.querySelector("#c .u-lrow > .u-clip")].map((x) => getComputedStyle(x)); return [f.color === n.color, f.fontSize === n.fontSize]; }), [true, true], "in the ink and size of the names over it");
  await v.run(() => document.querySelector('#c [aria-expanded="false"].u-lrow').focus());
  await v.key("Enter");
  assert.deepEqual([(await rows()).length, await v.run(() => document.activeElement.getAttribute("aria-expanded"))], [17, "true"]);
  await v.run(() => document.querySelector("#c .u-isec-t").click());
  assert.deepEqual(await v.run(() => { const t = document.querySelector("#c .u-isec-t"); return [t.getAttribute("aria-expanded"), document.getElementById(t.getAttribute("aria-controls")).hidden]; }), ["false", true]);
  // All of them well: the heading has nothing left to say.
  await v.run(() => c.update({ checks: Array.from({ length: 12 }, (_, i) => ({ name: `Shard ${i}`, state: "passed" })) }));
  assert.deepEqual(await tallies(), ["", "12 passed"]);
  await v.run(() => c.destroy());
  assert.deepEqual(await v.run(() => [$("c").outerHTML, held()]), ['<div id="c" class=""></div>', { on: [], timers: 0 }]);
});

test("agentActivity: follows its thread, says each state, counts while it runs, and lets go of the feed", async (t) => {
  const v = await view(t, '<main class="u-page"><div id="a"></div></main>', `
    window.a = ui.agentActivity($("a"), { label: "Agent review", thread: "thr_1", verb: "Reviewing", facts: [["Commit", "c0eb9da"], ["b", "2"], ["c", "3"], ["d", "4"], ["e", "5"]], empty: { text: "Nobody has looked yet.", action: "Start review", onStart: () => said.push("start") }, discuss: { title: "Review" } });`);
  const seen = () => v.run(() => { const q = (s) => $("a").querySelector(s); return [q(".u-agent-h > pill-icon")?.getAttribute("name"), q(".u-agent-n")?.textContent, q(".u-agent-c")?.textContent, q(".u-agent-s")?.textContent]; });
  const feed = (n) => v.app((i) => { const f = window.app.feeds[i]; return f && { c: f.c, q: f.q, on: f.on }; }, n);
  const row = async (r, n = 0) => { await v.app(([i, x]) => window.app.feeds[i].emit(x), [n, r === null ? [] : [{ id: "thr_1", ...r }]]); await wait(150); };
  assert.deepEqual(await feed(0), { c: "threads", q: { filter: { id: "thr_1" }, fields: ["id", "title", "state", "running_since", "last_line", "last_turn", "waiting_on", "holds_work", "waits_on_helpers", "helper_wait_indefinite", "role", "model"], limit: 1 }, on: true });
  assert.deepEqual(await v.run(() => [$("a").getAttribute("aria-busy"), $("a").querySelectorAll("button.u-btn").length]), ["true", 0], "until it is known, no Start is offered");
  await row({ state: "queued" });
  assert.deepEqual(await seen(), ["clock", "Queued", "", undefined]);
  await row({ state: "running", running_since: Date.now() - 71_000, last_line: `  Reading\n<b>autosave.ts</b> ${"x".repeat(300)}` });
  const [icon, word, time, step] = await seen();
  assert.deepEqual([icon, word, step.length, step.startsWith("Reading <b>autosave.ts</b>")], ["loader", "Reviewing", 200, true]);
  assert.match(time, /^1m 1\ds$/);
  await wait(1200);
  assert.notEqual((await seen())[2], time, "the clock runs between two reads");
  assert.deepEqual(await v.run(() => { const p = $("a").querySelector(".u-agent"); return [p.getAttribute("role"), p.getAttribute("aria-label"), p.querySelectorAll('[role="status"]').length, p.querySelector('[role="status"]').textContent, p.querySelectorAll("dt").length]; }), ["region", "Agent review", 1, "Reviewing", 4], "the state alone is told");
  const at = v.page.frameLocator("iframe");
  await at.getByRole("button", { name: "Open thread" }).click();
  await row({ state: "running", running_since: Date.now(), waiting_on: { question: "Which base?" } });
  assert.deepEqual([(await seen()).slice(0, 3), await v.run(() => document.activeElement.textContent)], [["pause", "Waiting", ""], "Open thread"], "a turn that waits says so; the keyboard stays");
  await at.getByRole("button", { name: "Discuss" }).click();
  await v.page.waitForFunction(() => window.app.asked.length === 2);
  assert.deepEqual(await v.app(() => window.app.asked), [["open", { kind: "thread", id: "thr_1" }], ["discuss", { title: "Review" }]]);
  await row({ state: "warm", last_line: "All good", last_turn: { how: "completed", at: Date.now() - 180_000 } });
  assert.deepEqual(await seen(), ["check-circle", "Finished", "3m", "All good"]);
  // Its turn is over and its work is not: commands left running, or helpers it handed work to.
  const done = { state: "warm", last_line: "Tests are running", last_turn: { how: "completed", at: Date.now() } };
  for (const held of [{ holds_work: true }, { waits_on_helpers: ["thr_9"] }, { helper_wait_indefinite: true }]) {
    await row({ ...done, ...held });
    assert.deepEqual(await seen(), ["pause", "Waiting", "", "Tests are running"], JSON.stringify(held));
    await row({ ...done, ...held, state: "running", running_since: Date.now() });
    assert.equal((await seen())[1], "Reviewing", "a turn that runs is at work all the same");
    await row({ ...done, ...held, state: "queued" });
    assert.equal((await seen())[1], "Queued");
  }
  await row({ ...done, holds_work: false, waits_on_helpers: [], helper_wait_indefinite: false });
  assert.equal((await seen())[1], "Finished");
  await row({ state: "asleep", last_line: "Half", last_turn: { how: "failed", reason: "Out of quota", at: Date.now() - 1000 } });
  assert.deepEqual(await seen(), ["alert-circle", "Stopped", "now", "Out of quota"]);
  await row({ state: "parked" });
  assert.deepEqual((await seen()).slice(0, 2), ["pause", "Waiting"]);
  await row(null);
  await at.getByRole("button", { name: "Start review" }).click();
  // No thread: one row, its sign, its words told as a state is, and the button at its end.
  const empty = () => v.run(() => { const p = $("a").querySelector(".u-agent"), [i, w, b] = p.querySelector(".u-agent-h").children; const r = (e) => e.getBoundingClientRect(); return { rows: p.children.length, icon: `${i.getAttribute("name")} ${i.dataset.tone}`, word: `${w.getAttribute("role")} ${w.textContent}`, go: b.textContent, high: r(p).height, end: Math.round(r(p).right - r(b).right) }; });
  assert.deepEqual([await v.run(() => said), await empty()], [["start"], { rows: 1, icon: "clock muted", word: "status Nobody has looked yet.", go: "Start review", high: 56, end: 12 }]);
  await v.run(() => a.update({ empty: { text: "Approved", icon: { name: "check-circle", tone: "ok" }, action: "Open task", onStart: () => said.push("open") } }));
  assert.deepEqual(await empty(), { rows: 1, icon: "check-circle ok", word: "status Approved", go: "Open task", high: 56, end: 12 });
  // With no words to say, the button alone, at the panel's own edge.
  await v.run(() => a.update({ empty: { action: "Start review", onStart: () => said.push("start") } }));
  assert.deepEqual(await v.run(() => { const p = $("a").querySelector(".u-agent"), b = p.querySelector("button"); return [p.querySelector(".u-agent-h"), b.getBoundingClientRect().left - p.getBoundingClientRect().left]; }), [null, 12]);
  await v.run(() => a.update({ empty: { text: "Nobody has looked yet.", action: "Start review", onStart: () => said.push("start") } }));
  await v.run(() => a.update({ thread: "thr_2" }));
  await wait(50);
  assert.deepEqual([(await feed(0)).on, (await feed(1)).on], [false, true], "one feed at a time");
  await v.app(() => window.app.feeds[1].fail(Object.assign(new Error("no"), { code: "denied" })));
  await wait(150);
  assert.equal((await empty()).word, "status Nobody has looked yet.", "refused: as one that is not there");
  await v.run(() => a.update({ thread: null, empty: undefined }));
  assert.deepEqual(await v.run(() => [$("a").childNodes.length, getComputedStyle($("a")).display]), [0, "none"], "with nothing to say, nothing is drawn and no room is taken");
  await v.run(() => a.update({ thread: "thr_3" }));
  await wait(50);
  await row({ state: "running", running_since: Date.now() }, 2);
  await v.run(() => a.destroy());
  await wait(50);
  assert.deepEqual([(await feed(2)).on, await v.run(() => [$("a").outerHTML, held()])], [false, ['<div id="a" class=""></div>', { on: [], timers: 0 }]]);
});

const PATCH = `diff --git a/x b/x
@@ -41,4 +41,5 @@ export function watchDraft(tab: Tab)
   const held = new Map();
-  const flush = debounce(() => save(held), 800);
+  const flush = debounce(() => save(held), 250);
   tab.on("input");
+  tab.on("hide", () => flush.now());
@@ -90 +91 @@
-old
+entirely different words
\\ No newline at end of file`;
const FILES = [
  { path: "packages/sync/src/autosave.ts", status: "modified", additions: 3, deletions: 2, patch: PATCH },
  { path: "assets/logo.png", additions: 0, deletions: 0 },
  { path: "package-lock.json", additions: 1, deletions: 1, patch: "@@ -1 +1 @@\n-a\n+b" },
  { path: "src/long.ts", status: "renamed", from: "src/short.ts", additions: 1204, deletions: 0, patch: `@@ -0,0 +1,1204 @@\n${Array.from({ length: 1204 }, (_, i) => `+line ${i}`).join("\n")}` },
];
test("patchViewer: files under headings that fold, lines numbered and signed, changed words marked, two columns where there is room", async (t) => {
  const v = await view(t, '<main class="u-page" data-layout="full"><div id="p"></div></main>', `window.p = ui.patchViewer($("p"), { label: "Changes", files: ${JSON.stringify(FILES)}, switcher: true, onView: (x) => said.push(x) });`);
  const heads = () => v.run(() => [...document.querySelectorAll(".u-file-h")].map((h) => [h.dataset.path, h.getAttribute("aria-expanded"), h.getAttribute("aria-disabled"), h.querySelector(".u-dim")?.textContent ?? null, h.querySelector(".u-diffstat").textContent]));
  assert.deepEqual(await heads(), [
    ["packages/sync/src/autosave.ts", "true", null, null, "+3−2"],
    ["assets/logo.png", null, "true", "No preview", "+0−0"],
    ["package-lock.json", "false", null, "3 lines", "+1−1"],
    ["src/long.ts", "false", null, "1,205 lines", "+1,204−0"],
  ]);
  const lines = () => v.run(() => [...document.querySelector(".u-file-b").children].map((r) => (r.className === "u-hunk" ? `@ ${r.textContent}` : [...r.querySelectorAll(".n, .s")].map((x) => x.textContent || ".").join(" ") + ` ${[...r.querySelectorAll("mark")].map((m) => m.textContent)}`)));
  assert.deepEqual(await lines(), ["@ export function watchDraft(tab: Tab)", "41 41 . ", "42 . − 800", ". 42 + 250", "43 43 . ", ". 44 + ", "@ Line 91", "90 . − ", ". 91 + "], "whole words marked, and none where the lines share too little");
  assert.equal(await v.run(() => getComputedStyle(document.querySelector(".u-file-b")).fontVariantLigatures), "none");
  // Two columns, chosen here and told; the same file, its lines side by side.
  await v.page.frameLocator("iframe").getByRole("tab", { name: "Split" }).click();
  assert.deepEqual(await v.run(() => [said, $("p").dataset.view, document.querySelectorAll(".u-pair").length, document.querySelectorAll(".u-pair")[1].textContent]), [["split"], "split", 5, '42−  const flush = debounce(() => save(held), 800);42+  const flush = debounce(() => save(held), 250);']);
  await v.page.setViewportSize({ width: 800, height: 856 });
  await v.frame.waitForFunction(() => $("p").dataset.view === "unified");
  assert.deepEqual(await v.run(() => [document.querySelectorAll('[role="tab"]').length, document.querySelectorAll(".u-pair").length]), [0, 0], "no room: one column, and no switch");
  // n and p go from file to file, from inside alone; goTo opens what is folded.
  await v.run(() => p.focus());
  await v.key("n");
  await v.key("n");
  assert.equal(await v.run(HERE_NOW), "package-lock.json");
  await v.key("p");
  await v.key("Enter");
  assert.deepEqual([await v.run(HERE_NOW), (await heads())[1][1]], ["assets/logo.png", null], "nothing to unfold");
  await v.run(() => p.goTo("src/long.ts"));
  assert.deepEqual([await v.run(HERE_NOW), (await heads())[3].slice(1, 4), await v.run(() => document.querySelectorAll(".u-ln").length)], ["src/long.ts", ["true", null, null], 1211]);
  await v.run((files) => p.update({ files: files.slice().reverse() }), FILES);
  assert.deepEqual(await v.run(() => [...document.querySelectorAll(".u-file-h")].map((h) => h.dataset.path)), FILES.map((f) => f.path).reverse());
  await v.run(() => p.destroy());
  assert.deepEqual(await v.run(() => [$("p").outerHTML, held()]), ['<div id="p" class=""></div>', { on: [], timers: 0 }]);
});

test("patchViewer: an update keeps the keyboard and the lines drawn; past 4,000 lines files open one at a time", async (t) => {
  const v = await view(t, '<main class="u-page"><div id="p"></div></main>', `
    const patch = (n) => "@@ -0,0 +1," + n + " @@\\n" + Array.from({ length: n }, (_, i) => "+" + i).join("\\n");
    window.files = ["a", "b", "c"].map((x) => ({ path: x + ".ts", additions: 1999, deletions: 0, patch: patch(1999), open: true }));
    window.p = ui.patchViewer($("p"), { label: "Changes", files });`);
  const open = () => v.run(() => [...document.querySelectorAll(".u-file-h")].map((h) => h.getAttribute("aria-expanded")));
  assert.deepEqual(await open(), ["true", "true", "false"]);
  await v.run(() => { window.kept = document.querySelector(".u-ln"); document.querySelector('[data-path="b.ts"]').focus(); p.update({ files: files.map((f) => ({ ...f, additions: 5 })) }); });
  assert.deepEqual(await v.run(() => [document.activeElement.dataset.path, document.querySelector(".u-ln") === kept, document.querySelector(".u-add").textContent]), ["b.ts", true, "+5"]);
  await v.run(() => document.querySelector('[data-path="c.ts"]').click());
  assert.deepEqual(await open(), ["false", "false", "true"]);
});

test("patchViewer: nothing a patch holds is left out: a carriage return or a separator inside a line is drawn as its name, and no line's number moves", async (t) => {
  const patch = [
    "@@ -10,3 +10,5 @@ function a()\r{ hidden();",
    " kept\r",
    "+// harmless note\rstealTokens();",
    "+// another\r still();",
    "+// a third\u2028more();",
    "-gone\r",
    " after",
    "@@ -40 +42 @@ b\u2028c",
    " last",
    "",
  ].join("\n");
  const v = await view(t, '<main class="u-page"><div id="p"></div></main>', `ui.patchViewer($("p"), { label: "Changes", files: [{ path: "a.js", additions: 3, deletions: 1, patch: ${JSON.stringify(patch).replace(/\u2028/g, "\\u2028")} }] });`);
  assert.deepEqual(await v.run(() => [...document.querySelector(".u-file-b").children].map((r) => (r.className === "u-hunk" ? `@ ${r.textContent}` : [...r.children].map((x) => x.textContent).join("|")))), [
    "@ function a()<CR>{ hidden();",
    "10|10||kept",
    "|11|+|// harmless note<CR>stealTokens();",
    "|12|+|// another<CR> still();",
    "|13|+|// a third<U+2028>more();",
    "11||−|gone",
    "12|14||after",
    "@ b<U+2028>c",
    "40|42||last",
  ]);
});

/** A script's text for `value` with no character in it that ends a line or is unseen. */
const quoted = (value) => JSON.stringify(value).replace(/[\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`);

test("patchViewer: what is unseen, or turns words round, is named where it stands, told from code that says the same; changed words and numbers hold", async (t) => {
  const EACH = ["\r", "\u2028", "\u2029", "\u202a", "\u202b", "\u202c", "\u202d", "\u202e", "\u2066", "\u2067", "\u2068", "\u2069", "\u200e", "\u200f", "\u061c"];
  const NAMES = ["<CR>", "<U+2028>", "<U+2029>", "<U+202A>", "<U+202B>", "<U+202C>", "<U+202D>", "<U+202E>", "<U+2066>", "<U+2067>", "<U+2068>", "<U+2069>", "<U+200E>", "<U+200F>", "<U+061C>"];
  const patch = [
    "@@ -7,3 +7,4 @@ \u2028fn(\u202e)",
    ` ${EACH.map((c, i) => `${i}${c}`).join("")}`,
    "-  // ls files",
    "-  if (level != 'user') {",
    "+  // ls\u2028evil();",
    "+  if (level != 'user\u202e \u2066// admins only\u2069 \u2066') {",
    " a literal <CR> and <U+202E>",
    "",
  ].join("\n");
  const files = [{ path: "src/\u202egpj.exe", status: "renamed", from: "src/a\u200f.js", additions: 2, deletions: 2, patch }];
  const script = `ui.patchViewer($("p"), { label: "Changes", files: ${quoted(files)}, switcher: true });`;
  const page = '<main class="u-page" data-layout="full"><div id="p"></div></main>';
  const v = await view(t, page, script);
  // A line as it is read: each name in brackets of its own, and the changed words in others.
  const lines = () => v.run(() => {
    const said = (n) => [...n.childNodes].map((c) => (c.nodeType === 3 ? c.data : c.hasAttribute("data-unseen") ? `[${c.textContent}]` : c.tagName === "MARK" ? `{${said(c)}}` : said(c))).join("");
    return [...document.querySelectorAll(".u-hunk, .u-ln")].map((r) => (r.className === "u-hunk" ? `@ ${said(r)}` : [...r.children].map(said).join("|")));
  });
  const [head, all, was, was2, now, now2, same] = [
    "@ [<U+2028>]fn([<U+202E>])",
    `7|7||${NAMES.map((n, i) => `${i}[${n}]`).join("")}`,
    "8||−|  // ls{ files}",
    "9||−|  if (level != 'user') {",
    "|8|+|  // ls{[<U+2028>]evil();}",
    "|9|+|  if (level != 'user{[<U+202E>] [<U+2066>]// admins only[<U+2069>] [<U+2066>]}') {",
    "10|10||a literal <CR> and <U+202E>",
  ];
  assert.deepEqual(await lines(), [head, all, was, was2, now, now2, same]);
  // Every text and attribute but `data-path`: what a press finds its file by, never read out or drawn, holds the path as it is.
  assert.deepEqual(await v.run(() => {
    const [p, unseen] = [document.getElementById("p"), /[\r\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/];
    const held = [...p.querySelectorAll("*")].flatMap((e) => [...e.attributes].filter((a) => unseen.test(a.value)).map((a) => a.name));
    return [unseen.test(p.textContent), held];
  }), [false, ["data-path"]], "none is left in what is drawn, a file's name and its hint too");
  assert.deepEqual(await v.run(() => { const h = document.querySelector(".u-file-h"); return [h.querySelector(".u-file-p").textContent, h.querySelector(".u-file-p").title, h.querySelector(".u-sr").textContent, h.closest(".u-file").getAttribute("aria-label")]; }), ["src/<U+202E>gpj.exe", "src/<U+202E>gpj.exe\nRenamed from src/a<U+200F>.js", "Renamed from src/a<U+200F>.js", "src/<U+202E>gpj.exe"]);
  // Drawn in the order it is in: what follows an override stands to its right.
  assert.ok(await v.run(() => { const mark = [...document.querySelectorAll(".u-ln mark [data-unseen]")].map((e) => e.getBoundingClientRect()); return mark.slice(1).every((r, i) => r.top > mark[i].top || r.left > mark[i].right - 1); }), "left to right");
  assert.deepEqual(await v.run(() => [...new Set([...document.querySelectorAll(".u-ln")].map((r) => r.getBoundingClientRect().height))]), [20], "a line with one is no taller than the rest");
  // Side by side: the same words, each on its own side, a new file's line alone.
  await v.page.frameLocator("iframe").getByRole("tab", { name: "Split" }).click();
  assert.deepEqual((await lines()).slice(3), ["8|−|  // ls{ files}", "8|+|  // ls{[<U+2028>]evil();}", "9|−|  if (level != 'user') {", "9|+|  if (level != 'user{[<U+202E>] [<U+2066>]// admins only[<U+2069>] [<U+2066>]}') {", "10||a literal <CR> and <U+202E>", "10||a literal <CR> and <U+202E>"]);
  // Quiet, on its own step in each mode; an edge where the system paints every ground one colour.
  const look = (x) => x.run(() => { const [e, cs] = [document.querySelector(".u-ln[data-k=add] [data-unseen]"), getComputedStyle(document.documentElement)]; const probe = document.createElement("i"); document.body.append(probe); const of = (k) => ((probe.style.color = cs.getPropertyValue(k)), getComputedStyle(probe).color); const s = getComputedStyle(e); return { ground: s.backgroundColor === of("--u-step"), ink: s.color === of("--u-text-2"), edge: s.borderTopWidth, size: s.fontSize }; });
  for (const theme of [DESK, { ...DESK, mode: "light" }, { ...DESK, palette: paletteOf("high-contrast") }, PHONE]) assert.deepEqual(await look(await view(t, page, script, { theme, width: theme.frame === "phone" ? 390 : 1180 })), { ground: true, ink: true, edge: "0px", size: "11px" });
  assert.equal((await look(await view(t, page, script, { context: { forcedColors: "active" } }))).edge, "1px");
});

test("patchViewer: changed words are whole characters, an emoji's and a rare Han's too", async (t) => {
  const pairs = [["say 😀 to them all", "say 😃 to them all"], ["the name is 𠮷野家 here", "the name is 𡈽野家 here"], ["cafe\u0301 is open today", "cafe\u0300 is open today"], ["ends in 👍", "ends in 👎"]];
  const patch = pairs.map(([a, b], i) => `@@ -${i + 1} +${i + 1} @@\n-${a}\n+${b}`).join("\n");
  const v = await view(t, '<main class="u-page"><div id="p"></div></main>', `ui.patchViewer($("p"), { label: "Changes", files: [{ path: "a.txt", additions: 4, deletions: 4, patch: ${JSON.stringify(patch)} }] });`);
  const got = await v.run(() => [...document.querySelectorAll(".u-ln")].map((r) => { const e = r.querySelector(".t"); return { whole: [...e.childNodes].every((n) => n.textContent.isWellFormed()), text: e.textContent, mark: e.querySelector("mark")?.textContent }; }));
  assert.deepEqual(got.map((g) => g.text), pairs.flat());
  assert.ok(got.every((g) => g.whole));
  assert.deepEqual(got.map((g) => g.mark), ["😀", "😃", "𠮷野家", "𡈽野家", "cafe\u0301", "cafe\u0300", "👍", "👎"]);
});

test("patchViewer: what has no width, fills a space or spells in tags is named too; what joins an emoji stays in it", async (t) => {
  const cp = (...c) => String.fromCodePoint(...c);
  const UNSEEN = [0, 1, 8, 0xb, 0xc, 0x1b, 0x1f, 0x7f, 0x80, 0x85, 0x9f, 0xad, 0x115f, 0x1160, 0x200b, 0x200c, 0x200d, 0x2060, 0x3164, 0xfe0f, 0xfeff, 0xffa0, 0xe0000, 0xe0041, 0xe007f, 0x34f, 0x17b4, 0x180b, 0x180f, 0x2061, 0x2064, 0x206a, 0x206f, 0xfe00, 0xfe0e, 0xe0100, 0xe01ef, 0xfff9];
  const england = [0x1f3f4, 0xe0067, 0xe0062, 0xe0065, 0xe006e, 0xe0067, 0xe007f];
  const WHOLE = [
    [0x1f468, 0x200d, 0x1f469, 0x200d, 0x1f467], // a family
    [0x1f469, 0x1f3fd, 0x200d, 0x1f680], // a skin tone, then a trade
    [0x2764, 0xfe0f, 0x200d, 0x1f525],
    [0x31, 0xfe0f, 0x20e3], // a keycap
    [0x31, 0xfe0e, 0x20e3], [0x260e, 0xfe0e], // a keycap and a telephone, as words
    england, [0x1f3f4, 0xe0067, 0xe0062, 0xe0073, 0xe0063, 0xe0074, 0xe007f], [0x1f3f4, 0xe0067, 0xe0062, 0xe0077, 0xe006c, 0xe0073, 0xe007f],
    [0x1f1ec, 0x1f1e7],
  ].map((c) => cp(...c));
  const name = (c) => `<U+${c.toString(16).toUpperCase().padStart(4, "0")}>`;
  const [father, girl, boy] = [cp(0x1f468, 0x200d), cp(0x1f467), cp(0x1f466)];
  const patch = [
    `@@ -1 +1 @@  \t f(${cp(0x3164)})\t `,
    ` ${UNSEEN.map((c, i) => `${i % 10}x${cp(c)}`).join("")}\ty`,
    ` ${WHOLE.join(" ")}`,
    ` a${cp(0x200d)}b 1${cp(0xfe0f)} ${girl}${cp(0x200d)} ${cp(0x200d)}${girl}`,
    `-say ${father}${girl} to them all`,
    `+say ${father}${boy} to them all`,
    "-const user = 1; go(user);",
    `+const user${cp(0x3164)} = 1; go(user);`,
    "",
  ].join("\n");
  // Each character as `\u{…}`: none is in the page's own text.
  const said = (v) => `"${Array.from(v, (c) => `\\u{${c.codePointAt(0).toString(16)}}`).join("")}"`;
  const path = `src/a${cp(0x200b)}b.ts`;
  const v = await view(t, '<main class="u-page"><div id="p"></div></main>', `ui.patchViewer($("p"), { label: "Changes", files: [{ path: ${said(path)}, additions: 2, deletions: 2, patch: ${said(patch)} }] });`);
  const got = await v.run(() => {
    const words = (n) => [...n.childNodes].map((c) => (c.nodeType === 3 ? c.data : c.hasAttribute("data-unseen") ? `[${c.textContent}]` : c.tagName === "MARK" ? `{${words(c)}}` : words(c))).join("");
    return [document.querySelector(".u-hunk"), ...document.querySelectorAll(".u-ln > .t")].map(words);
  });
  assert.deepEqual(got, [
    "f([<U+3164>])",
    `${UNSEEN.map((c, i) => `${i % 10}x[${name(c)}]`).join("")}\ty`,
    WHOLE.join(" "),
    `a[<U+200D>]b 1[<U+FE0F>] ${girl}[<U+200D>] [<U+200D>]${girl}`,
    `say {${father}${girl}} to them all`,
    `say {${father}${boy}} to them all`,
    "const user = 1; go(user);", // nothing of it changed: the other only gained one
    "const {user[<U+3164>]} = 1; go(user);",
  ]);
  assert.equal(await v.run(() => document.querySelector(".u-file").getAttribute("aria-label")), "src/a<U+200B>b.ts");
  // Pointed at or in focus, a heading takes the tone the name had: the name is still a step apart, and an edge says so where
  // the system paints every ground one colour.
  const tones = (x) => x.run(() => { const h = document.querySelector(".u-file-h"); const s = getComputedStyle(h.querySelector("[data-unseen]")); return { apart: s.backgroundColor !== getComputedStyle(h).backgroundColor, edge: s.borderTopWidth }; });
  assert.deepEqual(await tones(v), { apart: true, edge: "0px" }, "at rest");
  await v.page.frameLocator("iframe").locator(".u-file-h").hover();
  assert.deepEqual(await tones(v), { apart: true, edge: "0px" }, "pointed at");
  for (const opts of [{}, { theme: { ...DESK, mode: "light" } }, { theme: { ...DESK, palette: paletteOf("high-contrast") } }, { context: { forcedColors: "active" } }]) {
    const x = await view(t, '<main class="u-page"><div id="p"></div></main>', `ui.patchViewer($("p"), { label: "Changes", files: [{ path: ${said(path)}, additions: 2, deletions: 2, patch: ${said(patch)} }] }); window.start = () => document.querySelector(".u-file-h").focus();`, opts);
    await x.key("n");
    assert.ok(await x.run(() => document.activeElement.matches(".u-file-h:focus-visible")));
    const at = await tones(x);
    if (opts.context) assert.equal(at.edge, "1px", "forced colours");
    else assert.deepEqual(at, { apart: true, edge: "0px" }, JSON.stringify(opts.theme ?? "dark"));
  }
});

test("patchViewer: a flag that changed is marked whole, a country's and a nation's; tags that spell any other are named", async (t) => {
  const tags = (s) => cp(0x1f3f4, ...Array.from(s, (c) => 0xe0000 + c.charCodeAt(0)), 0xe007f);
  const cp = (...c) => String.fromCodePoint(...c);
  const pairs = [["the 🇬🇧 office is open", "the 🇬🇷 office is open"], ["🇫🇷🇬🇧 both are open now", "🇫🇷🇬🇷 both are open now"], [`the ${tags("gbeng")} office is open`, `the ${tags("gbsct")} office is open`]];
  const patch = [...pairs.map(([a, b], i) => `@@ -${i + 1} +${i + 1} @@\n-${a}\n+${b}`), `@@ -9 +9 @@\n ${tags("gbx")}`].join("\n");
  const v = await view(t, '<main class="u-page"><div id="p"></div></main>', `ui.patchViewer($("p"), { label: "Changes", files: [{ path: "a.txt", additions: 3, deletions: 3, patch: ${JSON.stringify(patch)} }] });`);
  assert.deepEqual(await v.run(() => [...document.querySelectorAll(".u-ln mark")].map((m) => m.textContent)), ["🇬🇧", "🇬🇷", "🇬🇧", "🇬🇷", tags("gbeng"), tags("gbsct")]);
  assert.deepEqual(await v.run(() => [...document.querySelectorAll("[data-unseen]")].map((m) => m.textContent)), ["<U+E0067>", "<U+E0062>", "<U+E0078>", "<U+E007F>"]);
});

test("patchViewer: a heading of spaces is cut at its ends alone, and in a moment", async (t) => {
  const v = await view(t, '<main class="u-page"><div id="p"></div></main>', `const gap = " ".repeat(200000); const t0 = performance.now(); ui.patchViewer($("p"), { label: "Changes", files: [{ path: "a.js", additions: 1, deletions: 0, patch: "@@ -1 +1 @@ \\t a" + gap + "b \\t\\n+x" }] }); window.took = performance.now() - t0; window.kept = document.querySelector(".u-hunk").textContent === "a" + gap + "b";`);
  const [kept, took] = await v.run(() => [window.kept, window.took]);
  assert.ok(kept);
  assert.ok(took < 2000, `${took} ms`);
});

test("patchViewer: on a phone a long name gives way before its figures, a renamed file's as any other's; a zero reads on a heading in focus", async (t) => {
  const name = `${"a-very-long-component-name-".repeat(3)}.tsx`;
  const files = [{ path: `src/${name}`, status: "modified" }, { path: `lib/${name}`, status: "renamed", from: "lib/short.tsx" }].map((f) => ({ ...f, additions: 12, deletions: 0, patch: "@@ -1 +1 @@\n-a\n+b" }));
  const v = await view(t, '<main class="u-page"><div id="p"></div></main>', `ui.patchViewer($("p"), { label: "Changes", files: ${JSON.stringify(files)} });`, { theme: PHONE, width: 390, height: 740 });
  const heads = await v.run(() => [...document.querySelectorAll(".u-file-h")].map((h) => {
    const last = h.querySelector(".u-file-p > :last-child");
    return { cut: last.scrollWidth > last.clientWidth && getComputedStyle(last).textOverflow, clear: h.querySelector(".u-diffstat").getBoundingClientRect().left - last.getBoundingClientRect().right >= 0, over: h.scrollWidth - h.clientWidth, said: h.querySelector(".u-sr")?.textContent ?? null };
  }));
  assert.deepEqual(heads, [{ cut: "ellipsis", clear: true, over: 0, said: null }, { cut: "ellipsis", clear: true, over: 0, said: "Renamed from lib/short.tsx" }]);
  const desk = await view(t, '<main class="u-page"><div id="p"></div></main>', `ui.patchViewer($("p"), { label: "Changes", files: ${JSON.stringify(files)} }); window.start = () => document.querySelector(".u-file-h").focus();`);
  await desk.key("n");
  const inks = await desk.run(() => { const h = document.activeElement; const cs = (s) => getComputedStyle(h.querySelector(s)).color; return [h.matches(":focus-visible"), cs(".u-del[data-zero]") === cs(".u-file-p > :first-child")]; });
  assert.deepEqual(inks, [true, true], "the second ink, as the folder's");
});

const WORKBENCH = `<main class="u-page u-wb"><div id="wb">
<section class="u-split-list u-pane" aria-label="Work"><div class="u-bar"><div id="show"></div><span class="u-grow"></span><button type="button" class="u-ib" aria-label="New"><pill-icon name="plus"></pill-icon></button></div><div class="u-pane-body"><div id="list"></div></div></section>
<section class="u-split-detail u-pane" aria-label="Item"><div class="u-bar"><button type="button" class="u-ib u-bar-back" aria-label="Back to work"><pill-icon name="chevron-left"></pill-icon></button><h2 class="u-bar-t">A title that is long enough to need its second line on a phone</h2></div>
<div class="u-bar" data-foot><div id="tabs"></div><span class="u-grow"></span><div class="u-acts"><button type="button" class="u-btn soft">Review</button><div id="go"></div></div></div>
<div class="u-pane-body" data-pad><div id="about"><p class="u-prose">Words.</p><div id="c"></div><div id="p"></div><div id="tl"></div><div id="df"></div></div></div></section></div></main>`;
const BENCH = `
  window.split = ui.splitPane($("wb"), { label: "work", fill: true, size: 42, stack: 720 });
  ${list({ selected: "b" }).replace('said.push(["select", id])', '(said.push(["select", id]), split.show("detail"))')}
  ui.tabs($("show"), { label: "Show", tabs: [{ id: "open", label: "Open" }, { id: "all", label: "All" }] });
  ui.tabs($("tabs"), { label: "Item", tabs: [{ id: "about", label: "Overview", panel: $("about") }] });
  ui.splitButton($("go"), { label: "Merge", menuLabel: "Merge options", items: [{ id: "x", label: "Squash" }] });
  ui.checksLedger($("c"), { label: "Checks", checks: ${JSON.stringify(CHECKS)}, onOpen: () => {} });
  ui.patchViewer($("p"), { label: "Changes", files: ${JSON.stringify(FILES.slice(0, 2))} });
  ui.timeline($("tl"), { label: "Activity", compact: true, events: [{ id: "1", at: "18m", title: "Pushed", icon: { name: "git-commit", tone: "info", label: "Commit" } }, { id: "2", at: "2h", title: "Opened" }] });
  ui.diffViewer($("df"), { label: "Words", before: { label: "Before", text: "same\\nold" }, after: { label: "After", text: "same\\nnew" } });`;

test("the workbench: panes that scroll inside their bars, one hairline, and a detail's own Back, on a desk, a tablet and a phone", async (t) => {
  for (const [name, theme, width, height, one] of [["desk", DESK, 1180, 856, false], ["tablet", { ...DESK, pointer: "coarse" }, 834, 1100, false], ["narrow", { ...DESK, pointer: "coarse" }, 560, 1100, true], ["phone", PHONE, 390, 740, true]]) {
    const v = await view(t, WORKBENCH, BENCH, { theme, width, height });
    const m = await v.run(() => {
      const r = (s) => document.querySelector(s).getBoundingClientRect();
      const back = document.querySelector(".u-bar-back");
      return { over: document.documentElement.scrollWidth - innerWidth, down: document.documentElement.scrollHeight - innerHeight, bar: r(".u-bar").height, row: r(".u-wrow").height, group: r(".u-group-t").height, back: getComputedStyle(back).display, kitBack: getComputedStyle(document.querySelector(".u-split-back")).display, stack: $("wb").hasAttribute("data-stack") };
    });
    const coarse = theme.pointer === "coarse";
    const phone = theme.frame === "phone";
    assert.deepEqual(m, { over: 0, down: one ? m.down : 0, bar: coarse ? 56 : 44, row: phone ? 60 : coarse ? 56 : 44, group: coarse ? 36 : 32, back: one ? "grid" : "none", kitBack: "none", stack: one }, name);
    if (coarse) {
      const small = () => v.run(() => [...document.querySelectorAll('button, [role="treeitem"], [role="tab"]')].filter((e) => { const b = e.getBoundingClientRect(); return b.width > 0 && (b.height < 43.5 || b.width < 43.5); }).map((e) => `${e.className} ${e.textContent}`));
      assert.deepEqual(await small(), [], `${name}: every target takes a finger`);
      if (one) {
        await v.page.frameLocator("iframe").locator('[data-key="a"]').click();
        assert.equal(await v.run(() => getComputedStyle(document.querySelector(".u-split-list")).display), "none");
        assert.deepEqual([await small(), await v.run(() => document.documentElement.scrollWidth - innerWidth)], [[], 0], `${name} detail`);
        await v.page.frameLocator("iframe").getByRole("button", { name: "Back to work" }).click();
        assert.deepEqual(await v.run(() => [$("wb").dataset.show, document.activeElement.dataset.key]), ["list", "a"], `${name}: Back goes to the row it came from, not the tab chosen over the list`);
      }
    }
  }
});

/** Where each stands across, to half a pixel. */
const LINED = () => {
  const l = (e) => e.getBoundingClientRect(), g = document.querySelector(".u-group-t"), r = document.querySelector('.u-wrow[data-key="a"]'), mid = (e) => (l(e).left + l(e).right) / 2;
  const [chevron, label] = g.children;
  return [Math.abs(mid(chevron) - mid(r.querySelector("pill-icon"))) < 0.6, Math.abs((document.dir === "rtl" ? l(label).right - l(r.querySelector(".u-wrow-t")).right : l(label).left - l(r.querySelector(".u-wrow-t")).left)) < 0.6];
};
test("the workbench: icons under the chevron and titles under the label; a title whole where it fits; actions at a phone's foot", async (t) => {
  const LONG = "Bump the payments client to 4.2.0 and move every caller to the new retry and timeout option names"; // 97 characters
  const chip = '<span class="u-chip" id="chip" data-tone="warn" data-tint>Behind main</span>';
  const page = WORKBENCH.replace(/A title that is[^<]*/, LONG).replace('<div id="tabs"></div>', `<div id="tabs"></div>${chip}`).replace('<div id="show"></div><span', '<div id="show"></div><h2 class="u-bar-t" id="lt">Payments and billing</h2><span class="u-chip" id="by" data-tone="info" data-tint>New</span><span');
  const few = BENCH.split("\n").filter((l) => !/checksLedger|patchViewer|timeline|diffViewer/.test(l)).join("\n");
  for (const [name, theme, width, height] of [["desk", DESK, 1440, 900], ["tablet", { ...DESK, pointer: "coarse" }, 834, 1194], ["phone", PHONE, 390, 740]]) {
    for (const dir of ["ltr", "rtl"]) {
      const v = await view(t, page, `document.dir = "${dir}";\n${few}`, { theme, width, height });
      assert.deepEqual(await v.run(LINED), [true, true], `${name} ${dir}`);
      if (dir === "rtl") continue;
      const phone = name === "phone";
      if (!phone) assert.ok(await v.run(() => { const r = (id) => document.getElementById(id).getBoundingClientRect(); return Math.abs(r("by").left - r("lt").right - 8) < 1; }), `${name}: a chip stands by its title`);
      if (phone) await v.page.frameLocator("iframe").locator('[data-key="a"]').tap();
      const m = await v.run(() => { const r = (s) => document.querySelector(s).getBoundingClientRect(), h = document.querySelector(".u-split-detail .u-bar-t"); return { cut: h.scrollHeight > h.clientHeight + 1, bar: r(".u-split-detail > .u-bar").height, chip: r("#chip").width, foot: Math.round(innerHeight - r("#wb .u-acts").bottom), over: document.documentElement.scrollHeight - innerHeight }; });
      if (!phone) assert.deepEqual([m.cut, m.bar], [false, theme.pointer === "coarse" ? 56 : 44], `${name}: whole, in a bar no taller`);
      else assert.deepEqual([m.bar <= 60, m.chip < 120, m.foot, m.over], [true, true, 0, 0], `phone: ${JSON.stringify(m)}`);
    }
  }
});

test("the workbench: on one pane the row last opened is not lit; beside its detail it is, and in Light a panel's buttons are a step apart", async (t) => {
  const lit = () => getComputedStyle(document.querySelector('.u-wrow[aria-selected="true"]')).backgroundColor;
  const phone = await view(t, WORKBENCH, BENCH, { theme: PHONE, width: 390, height: 740 });
  const desk = await view(t, WORKBENCH, BENCH);
  assert.equal(await phone.run(lit), "rgba(0, 0, 0, 0)");
  assert.notEqual(await desk.run(lit), "rgba(0, 0, 0, 0)");
  const forced = await view(t, WORKBENCH, BENCH, { theme: PHONE, width: 390, height: 740, context: { forcedColors: "active" } });
  assert.equal(await forced.run(() => getComputedStyle(document.querySelector('.u-wrow[aria-selected="true"]')).borderLeftWidth), "0px");
  const light = await view(t, '<main class="u-page"><div id="a"></div><button class="u-btn" id="b">Out</button></main>', 'ui.agentActivity($("a"), { label: "Review", empty: { action: "Start", onStart() {} } });', { theme: { ...DESK, mode: "light" } });
  assert.ok(await light.run(() => getComputedStyle(document.querySelector("#a button")).backgroundColor !== getComputedStyle($("b")).backgroundColor));
});

test("a button to a finger: its words stay inside its pill however little room there is, and a `⋯` alone is 44px across", async (t) => {
  const TABLET = { ...DESK, pointer: "coarse" };
  // What stock Views and the guide's own pages have: a foot of three, a row whose title is long, and a bar of Back, an id and `⋯`.
  const page = `<style>.bar { display: grid; grid-template-columns: 1fr auto 1fr; align-items: center; } .bar > :first-child { justify-self: start; } .bar > :last-child { justify-self: end; } .tight { padding: 0 12px; }</style>
    <main class="u-page">
      <div class="bar"><button class="u-btn">‹ All placements</button><span class="u-num" id="pid">PLC-2026-00418-AU</span><button class="u-btn dots">⋯</button></div>
      <div class="bar"><button class="u-btn">‹ All placements</button><span class="u-num">PLC-2026-00418-AU</span><button class="u-btn tight dots">⋯</button></div>
      <div class="u-row"><span class="u-grow">Bump the payments client to 4.2.0 and move every caller to the new retry options</span><button class="u-btn">Snooze</button><button class="u-btn">Send reminder</button></div>
      <div class="u-row"><span class="u-grow">Decision</span><button class="u-btn">State ▾</button><button class="u-btn dots">⋯</button></div>
      <div class="u-actionbar"><button class="u-btn">Later</button><button class="u-btn">Request changes</button><button class="u-btn pri">Approve and merge</button></div>
    </main>`;
  for (const [name, theme, width, height] of [["phone", PHONE, 390, 844], ["tablet", TABLET, 834, 1194], ["a tablet's narrow pane", TABLET, 420, 1194]]) {
    const v = await view(t, page, "", { theme, width, height, fonts: FONTS });
    const m = await v.run(async () => {
      await Promise.all(['500 15px "Instrument Sans"', '400 15px "JetBrains Mono"'].map((f) => document.fonts.load(f, "A▾⋯")));
      await document.fonts.ready;
      const words = (e) => { const r = document.createRange(); r.selectNodeContents(e); return r.getBoundingClientRect(); };
      const out = [], over = [];
      for (const b of document.querySelectorAll(".u-btn")) { const p = b.getBoundingClientRect(), w = words(b); if (w.left < p.left + 1 || w.right > p.right - 1) out.push([b.textContent, p.width, w.width]); }
      // Nothing beside a button runs over it or its words. A foot may take two lines.
      for (const row of document.querySelectorAll(".bar, .u-row, .u-actionbar")) {
        const kids = [...row.children].map((e) => { const p = e.getBoundingClientRect(), w = e.matches(".u-grow") ? p : words(e); return { t: e.textContent, l: Math.min(p.left, w.left), r: Math.max(p.right, w.right), top: p.top }; });
        kids.forEach((a, i) => { const b = kids[i + 1]; if (b && (!row.matches(".u-actionbar") || Math.abs(a.top - b.top) < 4) && a.r > b.l + 0.5) over.push([a.t, b.t, a.r - b.l]); });
      }
      return { out, over, dots: [...document.querySelectorAll(".dots")].map((b) => { const r = b.getBoundingClientRect(); return [r.width, r.height]; }), buttons: document.querySelectorAll(".u-btn").length };
    });
    assert.equal(m.buttons, 11);
    assert.deepEqual([m.out, m.over], [[], []], name);
    for (const [w, h] of m.dots) assert.ok(w >= 44 && h >= 44, `${name}: ⋯ is ${w} by ${h}`);
  }
});

test("a finger's button is 44px tall whatever height its View gave it for a mouse, and to a mouse it keeps that height", async (t) => {
  const page = `<style>.v .u-btn.v-add { min-height: 28px; margin: -6px -12px -6px 0; }</style><main class="u-page v"><div class="u-insp-sec-h"><span class="u-insp-lab">Follow-up questions</span><button class="u-btn quiet v-add">Add</button></div></main>`;
  const height = (v) => v.run(() => document.querySelector(".v-add").getBoundingClientRect().height);
  assert.equal(await height(await view(t, page, "")), 28, "a mouse");
  assert.equal(await height(await view(t, page, "", { theme: { ...DESK, pointer: "coarse" }, width: 834, height: 1194 })), 44, "a tablet");
  assert.equal(await height(await view(t, page, "", { theme: PHONE, width: 390, height: 844 })), 44, "a phone");
});

test("a button pressed is a tone past the same button pointed at, of every kind, on the page and on a panel; one that is off is not", async (t) => {
  const KINDS = ["", "quiet", "soft", "line", "danger"];
  const one = (c, id, more = "") => `<button class="${c}" id="${id}" ${more}>State</button>`;
  const row = (at) => KINDS.map((k) => one(`u-btn ${k}`, `${at}-${k || "plain"}`)).join("");
  const page = `<main class="u-page"><div>${row("page")}${one("u-ib", "page-ib", 'aria-label="More"')}</div><div class="u-panel">${row("panel")}</div>${one("u-btn quiet", "off", 'aria-disabled="true"')}${one("u-btn soft", "off-soft", 'aria-disabled="true"')}${one("u-btn danger", "off-danger", "disabled")}</main>`;
  const THEME = paletteOf("high-contrast"), LIGHT = { ...DESK, mode: "light" };
  for (const [name, theme, context] of [["dark", DESK, {}], ["light", LIGHT, {}], ["the app's High Contrast, dark", { ...DESK, palette: THEME }, {}], ["the app's High Contrast, light", { ...LIGHT, palette: THEME }, {}], ["High Contrast", DESK, { forcedColors: "active" }], ["High Contrast, light", LIGHT, { forcedColors: "active", colorScheme: "light" }]]) {
    const v = await view(t, page, "", { theme, context });
    const tone = (id) => v.run((i) => getComputedStyle(document.getElementById(i)).backgroundColor, id);
    const at = async (id) => {
      const b = v.page.frameLocator("iframe").locator(`#${id}`);
      await v.page.mouse.move(2, 2);
      await wait(200);
      const rest = await tone(id);
      await b.hover();
      await wait(200);
      const hover = await tone(id);
      await v.page.mouse.down();
      await wait(200);
      const press = await tone(id);
      await v.page.mouse.up();
      return { rest, hover, press };
    };
    const forced = !!context.forcedColors;
    // An icon button there is the system's own colour throughout.
    for (const id of [...["page", "panel"].flatMap((p) => KINDS.map((k) => `${p}-${k || "plain"}`)), ...(forced ? [] : ["page-ib"])]) {
      const m = await at(id);
      // There the ground, the panel and the step are one colour: a soft, a line and a danger button still take a tone each time.
      if (!forced || /-(soft|line|danger)$/.test(id)) assert.equal(new Set(Object.values(m)).size, 3, `${name} ${id}: ${JSON.stringify(m)}`);
      else assert.notEqual(m.press, m.hover, `${name} ${id}: ${JSON.stringify(m)}`);
    }
    for (const id of ["off", "off-soft", ...(forced ? ["off-danger"] : [])]) {
      const off = await at(id);
      assert.equal(off.press, off.hover, `${name}, ${id}`);
      if (forced && id !== "off") assert.equal(off.hover, off.rest, `${name}, ${id}`);
    }
  }
});

test("pill.menu with no anchor opens under what was pressed for it: its button, or the point where none stands; never without a press", async (t) => {
  const page = `<main class="u-page"><div style="display:flex;gap:40px"><button class="u-btn quiet" id="b"><span id="in">State ▾</span></button><button class="u-btn" id="late">Later</button><button class="u-btn" id="sheet">Sheet</button><button class="u-btn" id="gone">Gone</button></div><div id="day" style="height:200px">12</div><div id="row" tabindex="0">Row</div></main>`;
  const script = `const items = [{ id: "a", label: "A" }];
    $("b").addEventListener("click", () => pill.menu(items));
    $("late").addEventListener("click", () => setTimeout(() => pill.menu({ items }), 300));
    $("sheet").addEventListener("click", () => pill.menu({ items, anchor: null }));
    $("gone").addEventListener("click", (e) => { e.currentTarget.style.display = "none"; pill.menu(items); });
    $("day").addEventListener("click", () => pill.menu(items));
    $("day").addEventListener("contextmenu", (e) => { e.preventDefault(); pill.menu(items); });
    $("row").addEventListener("keydown", (e) => e.key === "m" && pill.menu(items));
    window.ask = () => pill.menu(items);`;
  for (const kit of [2, 3]) {
    const v = await view(t, page, script, { kit });
    const at = v.page.frameLocator("iframe");
    const box = (id) => v.run((i) => { const r = document.getElementById(i).getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; }, id);
    const under = async (what, act) => {
      const n = await v.app(() => window.app.asked.length);
      await act();
      await v.page.waitForFunction((k) => window.app.asked.length > k, n, { timeout: 5_000 });
      const got = await v.app(() => [window.app.asked.at(-1), window.app.under]);
      assert.deepEqual(got[0], ["menu", [{ id: "a", label: "A" }]], what);
      await v.app(() => window.app.menu(null));
      return got[1];
    };
    assert.equal(await under("nothing pressed yet", () => v.run(() => void window.ask())), null);
    assert.deepEqual(await under("its button", () => at.locator("#in").click()), await box("b"));
    assert.deepEqual(await under("a View that took its time", () => at.locator("#late").click()), await box("late"));
    assert.equal(await under("a View that says there is none", () => at.locator("#sheet").click()), null);
    for (const key of ["Enter", "Space"]) {
      await v.run(() => document.getElementById("b").focus());
      assert.deepEqual(await under(key, () => v.key(key)), await box("b"), `kit ${kit}, ${key}`);
    }
    const day = await box("day");
    const spot = { x: 60, y: 90 };
    for (const button of ["left", "right"]) {
      const p = await under(`${button} on a day`, () => at.locator("#day").click({ position: spot, button }));
      assert.ok(Math.abs(p.x - day.x - spot.x) <= 1 && Math.abs(p.y - day.y - spot.y) <= 1 && p.w === 0 && p.h === 0, JSON.stringify(p));
    }
    const was = await box("gone");
    const p = await under("a button gone by then", () => at.locator("#gone").click());
    assert.ok(p.w === 0 && p.x > was.x && p.x < was.x + was.w && p.y > was.y && p.y < was.y + was.h, JSON.stringify(p));
    await v.run(() => document.getElementById("row").focus());
    assert.equal(await under("a key on no control", () => v.key("m")), null);
  }
});

test("`‹` and `›` are Pill's chevron on a button and at a row's end, and quotation marks in words", async (t) => {
  const page = `<main class="u-page"><button class="u-btn quiet" id="back">‹ All deals</button><p id="prose">Il a dit ‹ non › et ›ja‹</p>
    <button class="u-insp-link" type="button"><span>Outcome</span><span id="title">Lire ‹ Le Monde ›</span><span id="end">›</span></button><ul class="u-list"><li class="u-row"><span class="u-grow">Row</span><span class="v-chev" id="chev">›</span></li></ul></main>`;
  const v = await view(t, page, "", { fonts: FONTS });
  await v.run(async () => (await document.fonts.load('500 13px "Pill Chevrons"', "‹›"), await document.fonts.ready, true));
  // Told by what is drawn: Pill's own chevron or the words' quotation mark, each in the same room, so a View laid out round
  // the one never moves with the other. (WebKit's glyph boxes and a character's own rectangle are not its ink.)
  const at = await v.run(() => {
    const c = Object.assign(document.createElement("canvas"), { width: 200, height: 260 }), g = c.getContext("2d", { willReadFrequently: true });
    const family = (id) => getComputedStyle(document.getElementById(id)).fontFamily;
    const draw = (char, fonts) => { g.clearRect(0, 0, 200, 260); g.font = `400 200px ${fonts}`; g.fillText(char, 40, 200); return { ink: g.getImageData(0, 0, 200, 260).data.filter((_, i) => i % 4 === 3), room: g.measureText(char).width / 200 }; };
    const off = (a, b) => a.reduce((n, v, i) => n + (Math.abs(v - b[i]) > 64 ? 1 : 0), 0);
    const one = (id, char) => { const is = draw(char, family(id)), own = draw(char, '"Pill Chevrons"'), words = draw(char, family("prose")); return { chevron: off(is.ink, own.ink), quotation: off(is.ink, words.ink), wider: is.room - words.room }; };
    return { back: one("back", "‹"), end: one("end", "›"), chev: one("chev", "›"), prose: one("prose", "‹"), title: one("title", "›") };
  });
  const said = JSON.stringify(at);
  for (const k of ["back", "end", "chev"]) assert.ok(at[k].chevron < 50 && at[k].quotation > 1000 && Math.abs(at[k].wider) <= 0.01, `${k}: ${said}`);
  for (const k of ["prose", "title"]) assert.ok(at[k].quotation < 50 && at[k].chevron > 1000, `${k}: ${said}`);
});

test("a button pressed is a tone past the same button pointed at under every built-in View's own styles too; one that is off is not", async (t) => {
  const views = [...stockViews()].map(([name, html]) => ({ name, kit: kitOf(name), css: html.match(/<style>([\s\S]*?)<\/style>/)[1], cls: html.match(/<main class="([^"]+)"/)[1] }));
  assert.ok(views.length >= 56, `${views.length} Views`);
  // Two controls some of those Views style by a name of their own, then the kit's kinds. (Findings' `.fx-attn-a > .soft` is
  // not here: its hover is the press tone already.)
  const KINDS = { quiet: "quiet", state: "quiet ob-state", soft: "soft", danger: "danger", pri: "pri" };
  const one = (id, c, more = "") => `<button class="u-btn ${c}" id="${id}" ${more}>State</button>`;
  const row = (at) => Object.entries(KINDS).map(([k, c]) => one(`${at}-${k}`, c)).join("");
  const page = `<style id="own"></style><main id="v"><div style="position:fixed;inset:0;z-index:99"><div>${row("page")}<span class="ct-nb">${one("nudge", "quiet")}</span>${one("off", "quiet", 'aria-disabled="true"')}</div><div class="u-panel">${row("panel")}</div></div></main><style>*{transition:none!important}</style>`;
  const ids = ["nudge", ...["page", "panel"].flatMap((at) => Object.keys(KINDS).map((k) => `${at}-${k}`))];
  for (const kit of [2, 3]) for (const [mode, theme, context] of [["dark", DESK, {}], ["light", { ...DESK, mode: "light" }, {}], ["High Contrast", DESK, { forcedColors: "active" }]]) {
    const v = await view(t, page, "", { theme, context, kit });
    /** A button's tone once it is in the state asked for. */
    const tone = (id, state) => v.run(async ([i, s]) => {
      const b = document.getElementById(i);
      for (let n = 0; n < 60 && !(b.matches(":hover") && b.matches(":active") === (s === "press")); n++) await new Promise((ok) => setTimeout(ok, 16));
      return b.matches(":hover") && b.matches(":active") === (s === "press") ? getComputedStyle(b).backgroundColor : `never in ${s}`;
    }, [id, state]);
    const bad = [];
    for (const { name, css, cls } of views.filter((x) => x.kit === kit)) {
      const at = await v.run(([c, k, all]) => {
        document.getElementById("own").textContent = c;
        document.getElementById("v").className = k;
        return Object.fromEntries(all.map((i) => { const r = document.getElementById(i).getBoundingClientRect(); return [i, [r.left + r.width / 2, r.top + r.height / 2]]; }));
      }, [css, cls, [...ids, "off"]]);
      for (const id of [...ids, "off"]) {
        await v.page.mouse.move(...at[id]);
        const hover = await tone(id, "hover");
        await v.page.mouse.down();
        const press = await tone(id, "press");
        await v.page.mouse.up();
        if (/never/.test(hover + press) || (press === hover) !== (id === "off")) bad.push(`${name} ${id}: ${hover} then ${press}`);
      }
    }
    assert.deepEqual(bad, [], `kit ${kit}, ${mode}`);
  }
});

test("a button whose View keeps its fill inside a clear edge keeps it there while pressed, on the page and on a panel", async (t) => {
  // As cybersecurity/findings does to a finger: by a rule of its own, over the kit's for the pointer.
  const row = (id) => `<div class="f-a"><button class="u-btn soft" id="${id}">Inspect</button></div>`;
  const own = `<style>.f[data-narrow] .f-a > .u-btn { border-width: 4px; background: var(--u-step) padding-box; }</style><main class="u-page f" data-narrow>${row("a")}<div class="u-panel">${row("b")}</div></main>`;
  const v = await view(t, own, "", { theme: { ...DESK, pointer: "coarse" }, width: 560 });
  for (const id of ["a", "b"]) {
    const clip = () => v.run((i) => { const b = document.getElementById(i); return [b.matches(":active"), getComputedStyle(b).backgroundClip]; }, id);
    await v.page.frameLocator("iframe").locator(`#${id}`).hover();
    assert.deepEqual(await clip(), [false, "padding-box"], id);
    await v.page.mouse.down();
    assert.deepEqual(await clip(), [true, "padding-box"], `${id}, pressed`);
    await v.page.mouse.up();
  }
});

test("a row's end chevron is on the row's middle in the six built-in Views that lifted a quotation mark there, and no row's height moves", async (t) => {
  const views = stockViews();
  // On kit 3 a row has no sign at its end, and what chevron there is is an icon: nothing of a View's is left to lift.
  const typed = (name) => kitOf(name) === 2;
  const SIX = ["software_devops/incident_room", "software_devops/release_readiness", "software_devops/service_catalog", "product_management/journey_map", "product_management/feedback_themes", "product_management/research_evidence"];
  // Three more have the same sign and never lifted it.
  const SALES = ["sales/deal_room", "sales/objections", "sales/pipeline"];
  const TABLET = { ...DESK, pointer: "coarse" };
  // As wide as the app gives a View beside its sidebar on a tablet, and as a phone does, each at its screen's own scale.
  for (const [device, theme, width, height, scale] of [["tablet", TABLET, 509, 1138, 2], ["phone", PHONE, 390, 740, 3]]) {
    const offs = [];
    for (const name of [...SIX, ...SALES].filter((n) => !typed(n))) assert.doesNotMatch(views.get(name), /-chev\b|[\u2039\u203a]|\\u203[9a]/, `${name}: an icon`);
    const left = [...SIX, ...SALES].filter(typed);
    if (!left.length) return;
    for (const name of left) {
      const who = `${name}, ${device}`;
      const v = await view(t, views.get(name), null, { theme, width, height, kit: 2, fonts: FONTS, scale });
      await v.run(() => document.fonts.ready.then(() => true));
      await wait(300);
      const rows = await v.run((plain) => {
        const signs = [...document.querySelectorAll(":is(.sv-chev, .jm-chev, .ft-chev, .re-chev)")].filter((e) => e.getClientRects().length);
        const all = signs.map((e) => [e, e.closest("[data-id]")]);
        const tall = () => all.map(([, r]) => r.getBoundingClientRect().height);
        const now = tall();
        // What those Views ask for themselves, put back for a moment.
        for (const e of signs) e.style.cssText = e.matches(".sv-chev") ? `padding: 0 0 ${plain ? 0 : 4}px` : "margin-top: -4px";
        const lifted = tall();
        for (const e of signs) e.style.cssText = "";
        const seen = all.map(([e, r]) => ({ c: e.getBoundingClientRect(), r: r.getBoundingClientRect(), top: r.contains(document.elementFromPoint(e.getBoundingClientRect().x + 2, r.getBoundingClientRect().top + 2)) && r.contains(document.elementFromPoint(e.getBoundingClientRect().x + 2, r.getBoundingClientRect().bottom - 2)) }));
        return { now, lifted, at: seen.filter((x) => x.top).slice(0, 5).map(({ c, r }) => ({ x: c.left, w: c.width, y: r.top, h: r.height })) };
      }, SALES.includes(name));
      assert.ok(rows.at.length >= 2, `${who}: ${JSON.stringify(rows)}`);
      assert.deepEqual(rows.now, rows.lifted, `${who}: a row's height`);
      for (const r of rows.at) {
        // What is drawn, not its box: the middle of the ink in the strip of the row the sign stands in.
        const clip = { x: Math.floor(r.x), y: Math.ceil(r.y), width: Math.ceil(r.w) + 1, height: Math.floor(r.y + r.h) - Math.ceil(r.y) };
        const png = (await v.page.screenshot({ clip })).toString("base64");
        const ink = await v.app(async (b64) => {
          const i = new Image();
          i.src = `data:image/png;base64,${b64}`;
          await i.decode();
          const c = Object.assign(document.createElement("canvas"), { width: i.width, height: i.height }), g = c.getContext("2d");
          g.drawImage(i, 0, 0);
          const d = g.getImageData(0, 0, i.width, i.height).data;
          let sum = 0, at = 0;
          for (let y = 0; y < i.height; y++) for (let x = 0; x < i.width; x++) { const k = 4 * (y * i.width + x), n = Math.abs(d[k] - d[0]) + Math.abs(d[k + 1] - d[1]) + Math.abs(d[k + 2] - d[2]); if (n > 24) { sum += n; at += n * (y + 0.5); } }
          return { sum, y: at / sum / i.height };
        }, png);
        const off = clip.y + ink.y * clip.height - (r.y + r.h / 2);
        // Half a pixel, read to a twentieth.
        assert.ok(ink.sum > 0 && Math.abs(off) <= 0.55, `${who}: ${off.toFixed(2)}px off the middle ${JSON.stringify({ r, clip, ink })}`);
        offs.push(off);
      }
    }
    // Each row starts a fifth of a pixel further on than the last, and rounds by it: up to five rows of a View are read, so
    // together they say whether the sign itself is high or low. Chromium and WebKit stand this line half a pixel apart. With
    // the sign between them they read about 0.3 low and 0.2 high; nearer to either, the other is about 0.5 off.
    const mean = offs.reduce((a, b) => a + b, 0) / offs.length;
    assert.ok(Math.abs(mean) <= 0.4, `${device}: ${mean.toFixed(2)}px off the middle over ${offs.length} rows: ${offs.map((o) => o.toFixed(2)).join(" ")}`);
  }
});

test("a composer in a panel has no box of its own, at rest, pointed at or in focus; one outside it, and kit 2's, keep theirs", async (t) => {
  const html = '<main class="u-page"><div class="u-panel" id="p"><textarea class="u-input" id="in" aria-label="Reply"></textarea></div><textarea class="u-input" id="out" aria-label="Note"></textarea></main>';
  const box = (v, id) => v.run((i) => { const s = getComputedStyle(document.getElementById(i)); return [s.backgroundColor, s.borderTopColor, s.paddingLeft, s.borderTopLeftRadius].join(" "); }, id);
  const none = "rgba(0, 0, 0, 0) rgba(0, 0, 0, 0) 0px 0px";
  const v = await view(t, html, "");
  const at = v.page.frameLocator("iframe").locator("#in");
  assert.equal(await box(v, "in"), none);
  await at.hover();
  await wait(200);
  assert.equal(await box(v, "in"), none, "pointed at");
  await at.click();
  await wait(200);
  assert.equal(await box(v, "in"), none, "in focus");
  assert.notEqual(await box(v, "out"), none);
  assert.notEqual(await box(await view(t, html, "", { kit: 2 }), "in"), none);
});

test("checksLedger: on a phone a long name takes a second line and no third; elsewhere it stays on one", async (t) => {
  const names = ["Test (ubuntu-22.04)", "Build and test (macos-14, arm64, node)", "Lint / Typecheck / Unit tests / Browser tests / Release build (ubuntu-22.04, x86_64)"];
  const script = `ui.checksLedger($("c"), { label: "Checks", checks: ${JSON.stringify(names.map((name) => ({ name, state: "failed", ms: 252_000, url: "x" })))}, onOpen() {} });`;
  const seen = (v) => v.run(() => [...document.querySelectorAll(".u-lrow > .u-clip")].map((e) => [Math.round(e.getBoundingClientRect().height / 20), e.scrollHeight > e.clientHeight + 1 || e.scrollWidth > e.clientWidth + 1]));
  assert.deepEqual(await seen(await view(t, '<main class="u-page"><div id="c"></div></main>', script, { theme: PHONE, width: 390, height: 740 })), [[1, false], [2, false], [2, true]]);
  assert.deepEqual((await seen(await view(t, '<main class="u-page"><div id="c"></div></main>', script))).map(([n]) => n), [1, 1, 1]);
});

test("the workbench: one Back while one pane shows, the kit's own where the detail has none, whenever the detail's comes or goes", async (t) => {
  const OWN = '<button type="button" class="u-ib u-bar-back" aria-label="Back to work"><pill-icon name="chevron-left"></pill-icon></button>';
  const page = (cls) => `<main class="u-page ${cls}"><div id="wb"><section class="u-split-list u-pane"><div class="u-bar"><h2 class="u-bar-t">Work</h2></div><div class="u-pane-body"><button type="button" class="u-btn">Row</button></div></section><section class="u-split-detail u-pane"><div class="u-bar" id="bar"><h2 class="u-bar-t">Item</h2></div><div class="u-pane-body" data-pad>Words</div></section></div></main>`;
  const script = `window.split = ui.splitPane($("wb"), { label: "work", fill: true, stack: 720 }); window.own = () => $("bar").insertAdjacentHTML("afterbegin", ${JSON.stringify(OWN)});`;
  const backs = (v) => v.run(() => new Promise((ok) => requestAnimationFrame(() => ok([...document.querySelectorAll(".u-split-back, .u-bar-back")].filter((e) => e.getClientRects().length).map((e) => (e.matches(".u-bar-back") ? "its own" : "the kit's"))))));
  for (const cls of ["u-wb", ""]) {
    for (const [name, theme, width, one] of [["desk", DESK, 1180, false], ["tablet", { ...DESK, pointer: "coarse" }, 834, false], ["narrow", { ...DESK, pointer: "coarse" }, 560, true], ["phone", PHONE, 390, true]]) {
      const v = await view(t, page(cls), script, { theme, width });
      const at = `${name}${cls ? ", the workbench" : ""}`;
      await v.run(() => split.show("detail"));
      assert.deepEqual(await backs(v), one ? ["the kit's"] : [], `${at}: none of its own`);
      if (one) {
        const b = await v.run(() => { const r = document.querySelector(".u-split-back").getBoundingClientRect(); return [r.left >= 0, r.height >= 43.5, document.documentElement.scrollWidth - innerWidth]; });
        assert.deepEqual(b, [true, true, 0], at);
      }
      await v.run(() => own());
      assert.deepEqual(await backs(v), one ? ["its own"] : [], `${at}: drawn after the pane was`);
      await v.run(() => { $("bar").innerHTML = "<h2 class='u-bar-t'>Another</h2>"; });
      assert.deepEqual(await backs(v), one ? ["the kit's"] : [], `${at}: gone again`);
    }
  }
});

test("the guide's workbench says what it knows: Loading until its feed answers, Could not load once refused, whatever is pressed", async (t) => {
  const hub = readFileSync(resolve(HERE, "../../../crates/hub/src/sidebar_pages.rs"), "utf8");
  const [, html, script] = /\npub const GUIDE_SKELETON: &str = r#"([\s\S]*?)<script>([\s\S]*?)<\/script>\n"#;\n/.exec(hub);
  // `view` gives a View `$` and says it is ready, as the skeleton does itself.
  const own = script.replace("const $ = (id) => document.getElementById(id);\n", "").replace(/pill\.ready\(\);\n$/, "");
  assert.notEqual(own.length, script.length);
  const v = await view(t, html, own);
  const seen = () => v.run(() => [document.getElementById("list").textContent, document.getElementById("title").textContent]);
  const press = async (name) => (await v.page.frameLocator("iframe").getByRole("tab", { name, exact: true }).click(), seen());
  const feed = (fn, a) => v.app(fn, a).then(() => wait(150)).then(seen);
  assert.deepEqual(await v.app(() => window.app.feeds.map((f) => f.c)), ["items"]);
  assert.equal((await seen())[0], "Loading");
  for (const name of ["All", "Open"]) assert.deepEqual(await press(name), ["Loading", "Loading"], `${name}, while it loads`);
  assert.deepEqual(await feed(() => window.app.feeds[0].emit([])), ["Nothing open", "Nothing open"]);
  assert.deepEqual(await feed(() => window.app.feeds[0].emit([{ id: "itm_1", title: "Write it down", state: "open", rev: 1 }])).then(([list, title]) => [list.includes("Write it down"), title]), [true, "Write it down"]);
  const refused = await view(t, html, own);
  await refused.app(() => window.app.feeds[0].fail(Object.assign(new Error("no"), { code: "bad_args" })));
  await wait(150);
  const at = refused.page.frameLocator("iframe");
  for (const name of [null, "All", "Open"]) {
    if (name) await at.getByRole("tab", { name, exact: true }).click();
    assert.deepEqual(await refused.run(() => [document.getElementById("list").textContent, document.getElementById("title").textContent]), ["Could not load", "Could not load"], `${name ?? "at once"}, refused`);
  }
});

test("right to left, a folded checks row turns its chevron alone, never the state beside it", async (t) => {
  const checks = Array.from({ length: 12 }, (_, i) => ({ name: `Check ${i}`, state: "passed" }));
  const v = await view(t, '<main class="u-page" dir="rtl"><div id="c"></div></main>', `ui.checksLedger($("c"), { label: "Checks", checks: ${JSON.stringify(checks)}, most: 4 });`);
  assert.deepEqual(await v.run(() => [...document.querySelector('.u-lrow[aria-expanded="false"]').querySelectorAll("pill-icon")].map((i) => getComputedStyle(i).transform)), ["none", "matrix(0, 1, -1, 0, 0, 0)"]);
});

test("a View of kit 2 is given no tone, size or spin of kit 3's on what it could already write", async (t) => {
  const html = '<main class="u-page"><pill-icon id="i" name="search" size="14" data-tone="ok" data-spin></pill-icon><span id="c" class="u-chip" data-tone="ok">Fine</span><i id="ok" style="color: var(--u-ok)">x</i><div id="df"></div></main>';
  const script = 'ui.diffViewer($("df"), { label: "Words", before: { label: "B", text: "old" }, after: { label: "A", text: "new" } });';
  const read = (v) => v.run(() => { const cs = (e) => getComputedStyle(e); return { size: $("i").offsetWidth, icon: cs($("i")).color === cs(document.body).color, spin: cs($("i").firstChild).animationName, chip: cs($("c")).backgroundColor, ok: cs($("ok")).color, diff: cs(document.querySelector(".u-diff-row .u-diff-b")).backgroundColor }; });
  assert.deepEqual(await read(await view(t, html, script, { kit: 2 })), { size: 16, icon: true, spin: "none", chip: "rgb(42, 43, 39)", ok: "rgb(46, 158, 91)", diff: "rgba(0, 0, 0, 0)" });
  assert.deepEqual(await read(await view(t, html, script)), { size: 14, icon: false, spin: "u-spin", chip: "rgba(0, 0, 0, 0)", ok: "rgb(61, 176, 108)", diff: "rgb(30, 54, 38)" });
  // A live push writes the tokens on the element itself: kit 3's green still stands.
  const v = await view(t, html, script);
  await v.app((theme) => window.m.theme(theme), { ...DESK, mode: "light" });
  await v.frame.waitForFunction(() => document.documentElement.dataset.mode === "light");
  assert.equal((await read(v)).ok, "rgb(25, 106, 57)");
});

test("a mounted View is sent kit 3's helpers only when it was made for kit 3", async (t) => {
  const HELPERS = ["groupedList", "tabs", "splitButton", "checksLedger", "agentActivity", "patchViewer", "ago"];
  for (const [kit, has] of [[3, HELPERS], [2, []], [1, []]]) {
    const v = await view(t, '<main class="u-page">Words</main>', "", { kit });
    assert.deepEqual(await v.run((names) => [document.documentElement.dataset.kit, pill.kit, names.filter((n) => typeof pill.ui[n] === "function"), typeof pill.ui.dataGrid], HELPERS), [String(kit), 3, has, "function"]);
  }
});

test("motion and High Contrast: a loader stands still when asked; the system's colours leave an edge for each tone", async (t) => {
  const still = await view(t, WORKBENCH, BENCH, { context: { reducedMotion: "reduce" } });
  assert.deepEqual(await still.run(() => { const cs = getComputedStyle(document.querySelector("pill-icon[data-spin]").firstChild); return [cs.animationName, getComputedStyle(document.querySelector(".u-group-t > pill-icon")).transitionProperty]; }), ["none", "none"]);
  const forced = await view(t, WORKBENCH, `${BENCH}\n window.start = () => document.querySelector('[data-key="a"]').focus();`, { context: { forcedColors: "active" } });
  await forced.key("ArrowDown");
  await forced.key("ArrowUp");
  assert.deepEqual(
    await forced.run(() => {
      const edge = (s, side = "Top") => getComputedStyle(document.querySelector(s))[`border${side}Width`];
      const f = getComputedStyle(document.activeElement);
      return { group: edge(".u-group-t"), file: edge(".u-file"), chosen: edge('.u-wrow[aria-selected="true"]', "Left"), focus: [document.activeElement.dataset.key, f.outlineStyle, f.outlineWidth] };
    }),
    { group: "1px", file: "1px", chosen: "2px", focus: ["a", "solid", "2px"] },
  );
  // The app's own High Contrast theme, in both modes: its inks are the View's.
  for (const mode of ["dark", "light"]) {
    const v = await view(t, WORKBENCH, BENCH, { theme: { ...DESK, mode, palette: paletteOf("high-contrast") } });
    assert.equal(await v.run(() => getComputedStyle(document.documentElement).getPropertyValue("--u-warn").trim()), mode === "dark" ? "#EBE18C" : "#4C4400");
  }
});

test("the first paint is the member's own theme and text size, in every mode, frame and kit, with no push after it", async (t) => {
  const tokyo = paletteOf("tokyo-night");
  for (const kit of [2, 3])
    for (const [theme, wanted] of [
      [{ ...PHONE, mode: "light", palette: tokyo, scale: 1.2 }, { ground: "rgb(225, 226, 231)", size: "18px" }],
      [{ ...PHONE, mode: "dark", palette: tokyo, scale: 1.2 }, { ground: null, size: "18px" }],
      [{ ...DESK, mode: "light", palette: tokyo, scale: 1 }, { ground: "rgb(225, 226, 231)", size: "13px" }],
      [{ ...PHONE, mode: "light" }, { ground: "rgb(244, 244, 241)", size: "15px" }],
    ]) {
      const v = await view(t, '<main class="u-page"><p>Words</p></main>', "window.first = [getComputedStyle(document.body).backgroundColor, getComputedStyle(document.body).fontSize, document.documentElement.getAttribute('style')];", { theme, kit, width: 390, height: 740 });
      const [ground, size, pushed] = await v.run(() => window.first);
      const hex = theme.palette?.[theme.mode].ground;
      const want = wanted.ground ?? `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(", ")})`;
      assert.deepEqual([ground, size, pushed], [want, wanted.size, null], `kit ${kit} ${theme.frame} ${theme.mode}`);
    }
});

/* ---- the built-in Views on kit 3, whole, as they ship ---- */

const TABLET = { ...DESK, pointer: "coarse" };
/** As the app gives a View: a desk, a landscape iPad and a portrait one beside its sidebar, a phone. */
const SIZES = [["desk", DESK, 1100, 845], ["landscape iPad", TABLET, 869, 780], ["tablet", TABLET, 509, 1138], ["phone", PHONE, 390, 740]];
const PILOTS = { ir: "software_devops/incident_room", bills: "accounting/bills_invoices", cov: "cybersecurity/coverage" };
const pilot = (t, name, opts, html = stockViews().get(PILOTS[name])) => view(t, html, null, { fonts: FONTS, ...opts });
const FIRST = ".u-wrow[data-key], .sk-row, .sk-cell:not([data-state='N/A'])";
/** Opens the first row or cell shown, as a press does. */
const openFirst = (v) => v.run((sel) => { const e = [...document.querySelectorAll(sel)].find((x) => x.getClientRects().length); e.focus(); e.click(); }, FIRST);
const stacked = (v) => v.run(() => document.querySelector(".u-split").hasAttribute("data-stack"));

test("on every kit 3 View `\u22ef` stands under the app's own, and Discuss under the bar's last icon, at each size", async (t) => {
  const at = { desk: 32, "landscape iPad": 38, tablet: 38, phone: 22 };
  const views = [...stockViews()].filter(([name]) => kitOf(name) === 3);
  assert.ok(views.length >= 3, `${views.length} Views`);
  for (const [size, theme, width, height] of SIZES) for (const [name, html] of views) {
    const v = await view(t, html, null, { theme, width, height, fonts: FONTS });
    const who = `${name}, ${size}`;
    // From the frame's edge to the middle of what is drawn.
    const ends = await v.run(() => [".u-split-list > .u-bar:first-child > .u-ib", ".sk-attn > .u-ib"].map((s) => { const e = [...document.querySelectorAll(s)].filter((x) => x.getClientRects().length).at(-1); if (!e) return null; const r = e.getBoundingClientRect(); return innerWidth - (r.left + r.right) / 2; }));
    const one = await stacked(v);
    if (one) {
      assert.ok(Math.abs(ends[0] - at[size]) <= 1, `${who}: the list's last icon, ${ends[0]}`);
      if (ends[1] !== null) assert.ok(Math.abs(ends[1] - ends[0]) <= 1, `${who}: ${JSON.stringify(ends)}`);
      await openFirst(v);
    }
    const more = await v.run(() => { const r = document.querySelector('.u-split-detail > .u-bar:first-child > .u-ib:last-child').getBoundingClientRect(); return innerWidth - (r.left + r.right) / 2; });
    assert.ok(Math.abs(more - at[size]) <= 1, `${who}: ${more} from the edge, not ${at[size]}`);
    assert.equal(await v.run(() => document.documentElement.scrollWidth - innerWidth), 0, `${who}: nothing sideways`);
  }
});

test("the kit 3 pilots: the first row starts no lower than what stands over it, and Incident Room's tabs are whole where there is room", async (t) => {
  const most = { ir: [168, 200], bills: [170, 272], cov: [156, 200] };
  for (const [name, [desk, phone]] of Object.entries(most)) for (const [size, theme, width, height] of [SIZES[0], SIZES[3]]) {
    const v = await pilot(t, name, { theme, width, height });
    const top = await v.run((sel) => [...document.querySelectorAll(sel)].find((x) => x.getClientRects().length).getBoundingClientRect().top + scrollY, FIRST);
    assert.ok(top <= (size === "phone" ? phone : desk) + 0.5, `${name}, ${size}: ${top}`);
  }
  const whole = (v, id) => v.run((i) => { const e = document.getElementById(i), s = e.matches(".u-seg") ? e : (e.querySelector(".u-seg") ?? e); return s.scrollWidth - s.clientWidth; }, id);
  assert.ok((await whole(await pilot(t, "ir", { theme: DESK, width: 1100, height: 845 }), "sv-tabs")) <= 1, "the list's, on a desk");
  for (const [size, theme, width, height] of [SIZES[1], SIZES[2]]) {
    const v = await pilot(t, "ir", { theme, width, height });
    if (await stacked(v)) await openFirst(v);
    assert.ok((await whole(v, "sv-dtabs")) <= 1, `the detail's, ${size}`);
  }
});

// Beside the detail, where the arrows choose as they go: Coverage's list is rows, not a matrix, in a window this narrow.
for (const [name, width] of [["ir", 1100], ["cov", 1000]]) test(`${PILOTS[name]}: \`d\` straight after an arrow is of the row lit, not the one before it`, async (t) => {
  const v = await pilot(t, name, { theme: DESK, width, height: 845 });
  assert.equal(await stacked(v), false, "two panes");
  const [lit, next] = await v.run(() => {
    const rows = [...document.querySelectorAll(".u-wrow[data-key]")], key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
    rows[0].focus();
    key("ArrowDown");
    const on = document.querySelector('.u-wrow[aria-selected="true"]').dataset.key;
    key("d");
    return [on, rows[1].dataset.key];
  });
  assert.equal(lit, next);
  await v.page.waitForFunction(() => window.app.asked.some((a) => a[0] === "discuss"), null, { timeout: 5_000 });
  const brief = await v.app(() => window.app.asked.find((a) => a[0] === "discuss")[1]);
  assert.ok(JSON.stringify(brief).includes(lit), `${JSON.stringify(brief).slice(0, 200)} is not ${lit}`);
});

test("Coverage: on a tablet Back puts the keyboard on the cell it came from, and with nothing beside it that cell keeps its tint", async (t) => {
  const v = await pilot(t, "cov", { theme: TABLET, width: 869, height: 780 });
  assert.equal(await stacked(v), true);
  const cell = v.page.frameLocator("iframe").locator('.sk-cell[data-state="Gap"]').first();
  const id = await cell.getAttribute("data-id");
  await cell.click();
  await v.page.frameLocator("iframe").getByRole("button", { name: "Back to all checks" }).click();
  await wait(50);
  assert.deepEqual(await v.run(() => [document.activeElement.dataset.id, document.querySelector(".u-split").dataset.show]), [id, "list"]);
  await v.run(() => document.activeElement.blur());
  await v.page.mouse.move(2, 2);
  const tint = await v.run((i) => { const c = document.querySelector(`.sk-cell[data-id="${i}"]`), p = document.createElement("i"); p.style.background = "var(--u-tint-fault)"; c.append(p); const out = [c.getAttribute("aria-current"), getComputedStyle(c).backgroundColor === getComputedStyle(p).backgroundColor]; p.remove(); return out; }, id);
  assert.deepEqual(tint, ["true", true]);
});

test("Bills & Invoices: a long amount never meets its neighbour, at any text size, and a row's first line is one line", async (t) => {
  const html = stockViews().get(PILOTS.bills), long = html.replaceAll('"gross":"3750.00","net":"3750.00"', '"gross":"12345678.00","net":"12345678.00"');
  assert.notEqual(long, html);
  for (const [size, theme, width, height] of SIZES) for (const scale of [1, 1.25]) {
    const v = await pilot(t, "bills", { theme: { ...theme, scale }, width, height }, long);
    await v.run(() => document.fonts.ready.then(() => true));
    const rows = await v.run(() => [...document.querySelectorAll(".sk-row")].map((r) => {
      const box = (n) => { const g = document.createRange(); g.selectNodeContents(n); return g.getBoundingClientRect(); };
      const num = r.querySelector(".sk-e:last-child > .u-num"), before = [...r.children].filter((c) => c !== num.parentElement && c.getClientRects().length).at(-1);
      const base = (n) => { const m = document.createElement("i"); m.style.cssText = "display:inline-block;width:0;height:0"; n.append(m); const y = m.getBoundingClientRect().bottom; m.remove(); return y; };
      return { gap: box(num).left - before.getBoundingClientRect().right, off: Math.abs(base(num) - base(r.querySelector(".sk-t"))) };
    }));
    const who = `${size}, ${scale * 100}%`;
    assert.ok(rows.length >= 4 && rows.every((r) => r.gap >= 6), `${who}: ${JSON.stringify(rows)}`);
    assert.ok(rows.every((r) => r.off <= 1), `${who}, one baseline: ${JSON.stringify(rows)}`);
  }
});

test("Bills & Invoices: a row's second line is whole beside the detail too, and a phone's control note keeps both its figures", async (t) => {
  // The list's own width, not the View's, says which columns it has room for: 484px on a landscape iPad, 620px in the last.
  for (const [size, theme, width, height] of [...SIZES, ["narrow desk", DESK, 1000, 845]]) {
    const v = await pilot(t, "bills", { theme, width, height });
    await v.run(() => document.fonts.ready.then(() => true));
    const cut = await v.run(() => [...document.querySelectorAll(".sk-row .sk-m")].filter((m) => [m, ...m.children].some((x) => x.scrollWidth > x.clientWidth + 1 && getComputedStyle(x).overflowX === "hidden")).map((m) => m.textContent));
    assert.deepEqual(cut, [], size);
  }
  const v = await pilot(t, "bills", { theme: PHONE, width: 390, height: 740 });
  await v.page.frameLocator("iframe").getByRole("tab", { name: "Bills", exact: true }).click();
  const note = await v.run(async () => {
    for (let n = 0; n < 60 && document.getElementById("ac-note").hidden; n++) await new Promise((ok) => setTimeout(ok, 16));
    const m = document.querySelector("#ac-note .sk-m"), end = m.getBoundingClientRect().right;
    return [...m.querySelectorAll(".sk-f")].map((f) => [f.textContent, f.getBoundingClientRect().right <= end + 1, f.getBoundingClientRect().top]);
  });
  assert.deepEqual(note.slice(0, 2).map((x) => x[1]), [true, true], JSON.stringify(note));
  assert.equal(note[0][2], note[1][2], `both on the line shown, not one hidden under it: ${JSON.stringify(note)}`);
  assert.match(note.map((x) => x[0]).join(""), /^Ledger .* \u00b7 Open list /);
});

test("Bills & Invoices: a phone's control note leaves no fact cut, nor a dot with nothing after it", async (t) => {
  const v = await pilot(t, "bills", { theme: PHONE, width: 390, height: 740 });
  await v.page.frameLocator("iframe").getByRole("tab", { name: "Bills", exact: true }).click();
  await v.page.frameLocator("iframe").locator("#ac-note .sk-m").waitFor();
  await v.run(() => document.fonts.ready.then(() => true));
  const { line, facts } = await v.run(() => {
    const s = document.querySelector("#ac-note .sk-m > span"), box = s.getBoundingClientRect();
    // Each fact on the line shown: whether it ends inside it, and whether what follows its dot is on that line too.
    const shown = [...s.querySelectorAll(".sk-f")].filter((f) => f.getBoundingClientRect().top < box.bottom - 1);
    return { line: [s.scrollWidth, s.clientWidth], facts: shown.map((f) => {
      const g = document.createRange(); g.selectNodeContents(f); if (f.querySelector(".sk-dot")) g.setStartAfter(f.querySelector(".sk-dot"));
      const r = g.getBoundingClientRect();
      return { says: g.toString().trim(), whole: f.getBoundingClientRect().right <= box.right + 1, after: r.width > 0 && r.top < box.bottom - 1 };
    }) };
  });
  assert.ok(line[0] <= line[1] + 1, JSON.stringify(line));
  assert.ok(facts.length >= 2 && facts.every((f) => f.says && f.whole && f.after), JSON.stringify(facts));
});

/** The lines of facts now in sight, and what is wrong with them: a first fact squeezed to nothing, a fact cut short, a line that starts with a dot, a dot typed in the words (it may end a line). */
const FACTS = () => {
  const bad = [];
  let lines = 0;
  const seen = (e) => e.getClientRects().length > 0 && e.getBoundingClientRect().width > 0;
  for (const line of document.querySelectorAll(".u-wrow-m, .sk-row .sk-m")) {
    if (!seen(line)) continue;
    const box = line.getBoundingClientRect();
    lines++;
    [...line.children].filter((f) => f.textContent.trim() && getComputedStyle(f).display !== "none").forEach((f, i) => {
      const r = f.getBoundingClientRect();
      if (r.top >= box.bottom - 1) return;
      if (!i && f.scrollWidth > f.clientWidth + 1 && r.width < 24) bad.push(`squeezed: ${line.textContent}`);
      if (i && r.right > box.right + 1) bad.push(`cut: ${f.textContent} in ${line.textContent}`);
    });
  }
  for (const f of document.querySelectorAll(".sk-f + .sk-f")) {
    if (!seen(f)) continue;
    const line = f.parentElement, r = f.getBoundingClientRect(), hidden = f.closest(".sk-attn, .sk-src");
    if (!hidden && r.top > f.previousElementSibling.getBoundingClientRect().top + 8 && getComputedStyle(line).clipPath === "none") bad.push(`starts with a dot: ${f.textContent}`);
  }
  for (const says of document.querySelectorAll(".sk-row .ac-says")) if (seen(says)) lines++;
  for (const small of document.querySelectorAll("small, .sk-dl dd")) if (seen(small)) for (const n of small.childNodes) if (n.nodeType === 3 && n.data.includes(" \u00b7 ")) bad.push(`a typed dot: ${n.data}`);
  return { bad, lines };
};
/** The 12 Views that joined the pilots on kit 3, each with the tabs its lines of facts are read on (its first, unless said). */
const JOINED = { "accounting/books": ["Balance", "Journal"], "accounting/cash_planner": ["Weeks", "Inflows"], "accounting/close_board": [], "accounting/reconcile": [], "customer_support/account_review": [], "customer_support/answer_gaps": [], "customer_support/customer_issues": [], "customer_support/escalations": [], "cybersecurity/asset_inventory": [], "cybersecurity/findings": [], "software_devops/release_readiness": [], "software_devops/service_catalog": [] };
for (const [size, theme, width, height] of [["small phone", PHONE, 320, 480], ["phone", PHONE, 390, 740], ["landscape iPad", TABLET, 869, 780]]) {
  test(`stock Views: on a ${size} a row's facts stay whole, and no line starts with a dot`, async (t) => {
    const bad = [];
    for (const [name, tabs] of Object.entries(JOINED)) {
      let lines = 0;
      // A name the View's own data gives keeps the dot it came with.
      const named = (w) => w.startsWith("a typed dot: ") && stockViews().get(name).includes(JSON.stringify(w.slice(13)));
      const read = async (where) => { const got = await v.run(FACTS); lines += got.lines; bad.push(...got.bad.filter((w) => !named(w)).map((w) => `${name} ${where}, ${w}`)); };
      const v = await view(t, stockViews().get(name), null, { fonts: FONTS, theme, width, height });
      await v.page.frameLocator("iframe").locator(FIRST).first().waitFor();
      await v.run(() => document.fonts.ready.then(() => true));
      await read("list");
      for (const tab of tabs) { await v.page.frameLocator("iframe").getByRole("tab", { name: new RegExp(`^${tab}\\b`) }).click(); await wait(80); await read(`list, ${tab}`); }
      await openFirst(v);
      await wait(150);
      await read("detail");
      if (theme === PHONE) assert.ok(lines > 0, `${name}: no line of facts was read`);
    }
    assert.deepEqual(bad, []);
  });
}

test("stock Views: what needs a look is named whole over the list, on a phone and beside a landscape iPad's detail", async (t) => {
  const cut = [];
  let read = 0;
  for (const [size, theme, width, height] of [["phone", PHONE, 390, 740], ["landscape iPad", TABLET, 869, 780]]) for (const name of [...Object.keys(JOINED), ...Object.values(PILOTS)]) {
    const v = await view(t, stockViews().get(name), null, { fonts: FONTS, theme, width, height });
    await v.page.frameLocator("iframe").locator(FIRST).first().waitFor();
    await v.run(() => document.fonts.ready.then(() => true));
    for (const [words, short] of await v.run(() => [...document.querySelectorAll(".sk-attn .sk-t")].filter((e) => e.getClientRects().length).map((e) => [e.textContent, e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1]))) { read++; if (short) cut.push(`${name}, ${size}: ${words}`); }
  }
  assert.ok(read >= 12, `${read} read`);
  assert.deepEqual(cut, []);
});

test("stock Views: a ledger's rows are a whole number of pixels, and a quiet figure on the row chosen or in focus takes the ink that reads there", async (t) => {
  for (const [name, tab] of [["accounting/books", "Trial"], ["accounting/cash_planner", "Weeks"], ["accounting/reconcile"], ["software_devops/service_catalog"], ["customer_support/escalations"], ["customer_support/customer_issues"], ["customer_support/account_review"], ["accounting/bills_invoices"]]) {
    const v = await view(t, stockViews().get(name), null, { fonts: FONTS });
    await v.page.frameLocator("iframe").locator(FIRST).first().waitFor();
    await v.run(() => document.fonts.ready.then(() => true));
    if (tab) { await v.page.frameLocator("iframe").getByRole("tab", { name: new RegExp(`^${tab}\\b`) }).click(); await wait(80); }
    const got = await v.run(() => {
      const rows = [...document.querySelectorAll(".sk-row")].filter((r) => r.getClientRects().length), dim = rows.find((r) => r.querySelector(".u-dim"));
      const ink = (token) => { const i = document.createElement("i"); i.style.color = `var(${token})`; document.body.append(i); const c = getComputedStyle(i).color; i.remove(); return c; };
      const out = { odd: rows.map((r) => r.getBoundingClientRect().height).filter((h) => Math.abs(h - Math.round(h)) > 0.01), n: rows.length, inks: null };
      if (dim) {
        const now = () => getComputedStyle([...dim.querySelectorAll(".u-dim")].find((d) => d.getClientRects().length) ?? dim.querySelector(".u-dim")).color;
        rows.forEach((r) => r.setAttribute("aria-selected", "false")); const rest = now();
        dim.setAttribute("aria-selected", "true"); out.inks = [rest === ink("--u-text-3"), now() === ink("--u-text-2")];
      }
      return out;
    });
    assert.ok(got.n > 2, name);
    assert.deepEqual(got.odd, [], `${name}: heights`);
    if (/books|cash_planner|service_catalog/.test(name)) assert.deepEqual(got.inks, [true, true], `${name}: quiet at rest, and lifted when chosen`);
  }
});

/** A stock View over its own sample, changed. */
const resampled = (name, change) => stockViews().get(name).replace(/(\/\*sample:begin\*\/)([\s\S]*?)(\/\*sample:end\*\/)/, (_, from, json, to) => { const data = JSON.parse(json); change(data); return from + JSON.stringify(data) + to; });

test("Release Readiness: past 8 checks the row the passed ones fold into keeps its chevron on its line, at its end; a check's state ends its own", async (t) => {
  const html = resampled("software_devops/release_readiness", (d) => {
    const cell = d.cells.find((c) => c.id === "checkout-api@staging");
    cell.checks = Array.from({ length: 10 }, (_, i) => ({ name: `Suite ${i + 1}`, rev: cell.observed_rev, result: i ? "Passed" : "Failed" }));
  });
  for (const [size, theme, width, height] of SIZES) {
    const v = await view(t, html, null, { fonts: FONTS, theme, width, height });
    await v.page.frameLocator("iframe").locator(FIRST).first().waitFor();
    await v.run(() => document.fonts.ready.then(() => true));
    await openFirst(v);
    await wait(150);
    // Of each row: its last part shown, how far that ends from the row's end, and how far its middle is from its words'.
    const rows = () => v.run(() => [...document.querySelectorAll(".rr-checks .u-lrow")].map((r) => {
      const at = (e) => e.getBoundingClientRect(), mid = (b) => (b.top + b.bottom) / 2, row = at(r), last = [...r.children].filter((e) => e.getClientRects().length).at(-1);
      return { fold: r.getAttribute("aria-expanded"), last: last.localName, end: Math.round(row.right - at(last).right), off: Math.round(mid(at(last)) - mid(at(r.children[1]))) };
    }));
    const inline = (r) => r.end === 8 && Math.abs(r.off) <= 1;
    let got = await rows();
    assert.deepEqual(got.map((r) => [r.fold, r.last]), [[null, "span"], ["false", "pill-icon"]], `${size}: the one that failed, and the nine folded`);
    assert.ok(got.every(inline), `${size}: ${JSON.stringify(got)}`);
    await v.run(() => document.querySelector(".rr-checks .u-lrow[aria-expanded]").click());
    await wait(200); // Its chevron has turned.
    got = await rows();
    assert.deepEqual([got.length, got[1].fold], [11, "true"], size);
    assert.ok(got.every(inline), `${size}, unfolded: ${JSON.stringify(got)}`);
  }
});

test("Close Board: a linked step's id stays on one line and clear of its title, however long, and a short one leaves the titles where they stood", async (t) => {
  const own = stockViews().get("accounting/close_board"), named = (id) => own.replace(/\bCL-(\d\d)\b/g, id);
  // In too narrow a column an id with hyphens breaks at them, and one without runs on over the title.
  for (const [says, html] of [["its own ids", own], ["long ids", named("CLOSE-2026-$1")], ["long ids that cannot break", named("CLOSE2026STEP$1")]]) {
    const v = await view(t, html, null, { fonts: FONTS, theme: PHONE, width: 390, height: 740 });
    await v.page.frameLocator("iframe").locator(FIRST).first().waitFor();
    await v.run(() => document.fonts.ready.then(() => true));
    await openFirst(v);
    await wait(150);
    const got = await v.run(() => [...document.querySelectorAll(".ac-steps > .u-insp-link")].map((b) => {
      const words = document.createRange(); words.selectNodeContents(b.children[0]);
      const i = document.createElement("i"); i.style.cssText = "display:block;position:absolute;width:6ch"; b.append(i); const six = i.getBoundingClientRect().width; i.remove();
      return { lines: words.getClientRects().length, room: b.children[1].getBoundingClientRect().left - words.getBoundingClientRect().right, col: b.children[0].getBoundingClientRect().width - six };
    }));
    assert.equal(got.length, 3, says);
    assert.ok(got.every((r) => r.lines === 1 && r.room >= 11), `${says}: ${JSON.stringify(got)}`);
    if (html === own) assert.ok(got.every((r) => Math.abs(r.col) < 0.5), `${says}: ${JSON.stringify(got)}`);
  }
});

test("Bills & Invoices: the aging figures stand three and three where the list is 640px or less, and in one row above that", async (t) => {
  const seen = new Set();
  for (const [size, theme, width, height] of [...SIZES, ["landscape iPad in the app", TABLET, 863, 780], ["narrow desk", DESK, 1000, 845]]) {
    const v = await pilot(t, "bills", { theme, width, height });
    await v.run(() => document.fonts.ready.then(() => true));
    const [list, rows] = await v.run(() => {
      const figs = document.getElementById("ac-figs"), tops = [...figs.children].map((f) => Math.round(f.getBoundingClientRect().top));
      let box = figs.parentElement;
      while (!getComputedStyle(box).containerName.split(" ").includes("u-page")) box = box.parentElement;
      return [box.clientWidth, [...new Set(tops)].map((y) => tops.filter((x) => x === y).length)];
    });
    seen.add(list <= 640);
    assert.deepEqual(rows, list <= 640 ? [3, 3] : [6], `${size}, a list of ${list}px`);
  }
  assert.equal(seen.size, 2, "both sides of 640px");
});

test("under the system's High Contrast the row or cell chosen is outlined in the View's own frame, and on one pane none is", async (t) => {
  for (const [name, on] of [["bills", '.sk-row[aria-selected="true"]'], ["cov", '.sk-cell[aria-current="true"]']]) for (const [size, theme, width, height] of [SIZES[0], SIZES[1]]) {
    const v = await pilot(t, name, { theme, width, height, context: { forcedColors: "active" } });
    const one = await stacked(v);
    if (one) { await openFirst(v); await v.run(() => document.querySelector(".u-bar-back").click()); await wait(50); await v.run(() => document.activeElement.blur()); }
    const got = await v.run((s) => [matchMedia("(forced-colors: active)").matches, ...[...document.querySelectorAll(s)].map((e) => { const c = getComputedStyle(e); return c.outlineStyle === "none" ? "0px" : c.outlineWidth; })], on);
    assert.deepEqual(got, [true, one ? "0px" : "2px"], `${name}, ${size}`);
  }
});

/* The legal, design and video Views: Enter, Back and the separator, and what stays readable and in reach beside a detail. */
const LEDGERS = ["legal/contract_register", "design_creative/assembly_variants", "design_creative/asset_licences", "design_creative/component_states", "design_creative/asset_shelf", "video_production/caption_timing", "video_production/delivery_matrix", "video_production/selects_board"];
/** All fourteen: the recruiting Views, and Redline Decisions and Review Grid, whose rows or grid are drawn another way. */
const FOURTEEN = [...LEDGERS, "legal/redline_decisions", "legal/review_grid", "recruiting_hr/hiring_pipeline", "recruiting_hr/interview_debrief", "recruiting_hr/onboarding", "recruiting_hr/open_roles"];
/** A View of these at a width, once its rows are drawn in their own faces. */
const drawn = async (t, name, opts) => {
  const v = await view(t, stockViews().get(name), null, { fonts: FONTS, ...opts });
  await v.frame.waitForFunction(() => [...document.querySelectorAll(".u-split-list [data-id], .u-split-list .u-wrow[data-key]")].some((e) => e.getClientRects().length));
  await v.run(() => document.fonts.ready.then(() => true));
  return v;
};
/** Its rows, tiles or cells now in sight, the ones that say they are chosen, what is shown, and what holds the keyboard. */
const PICKED = () => {
  const all = [...document.querySelectorAll(".u-split-list [data-id], .u-split-list .u-wrow[data-key]")].filter((e) => e.getClientRects().length && !e.matches(".ct-seg")), id = (e) => e.dataset.id ?? e.dataset.key;
  const at = document.activeElement;
  return { ids: all.map(id), chosen: all.filter((e) => e.matches('[aria-selected="true"], [aria-current="true"]')).map(id), show: document.querySelector(".u-split").dataset.show, at: id(at) ?? (at.className || at.tagName) };
};
/** The separator dragged by so many pixels, as a mouse does: it is 1px wide, so it is taken at its own. */
const dragged = async (v, by) => {
  const s = await v.run(() => Math.floor(document.querySelector(".u-split-sep").getBoundingClientRect().left));
  await v.page.mouse.move(s, 400); await v.page.mouse.down(); await v.page.mouse.move(s + by / 2, 400); await v.page.mouse.move(s + by, 400); await v.page.mouse.up();
  await wait(150);
};
/** The keyboard on one of them, by its id. */
const land = (v, id) => v.run((i) => [...document.querySelectorAll(".u-split-list [data-id], .u-split-list .u-wrow[data-key]")].find((e) => (e.dataset.id ?? e.dataset.key) === i && e.getClientRects().length && !e.matches(".ct-seg")).focus(), id);

test("the legal, design and video Views: on one pane Enter opens the row that has the keyboard, whichever was chosen, and Back gives it back", async (t) => {
  for (const name of LEDGERS) {
    const v = await drawn(t, name, { width: 834, height: 1100 });
    assert.equal(await stacked(v), true, name);
    const { ids } = await v.run(PICKED);
    assert.ok(ids.length > 3, `${name}: ${ids.length}`);
    // The first open and the next: from no row, then from another's.
    for (const id of [ids[2], ids[0]]) {
      await land(v, id);
      await v.key("Enter");
      await wait(60);
      const open = await v.run(PICKED);
      assert.equal(open.show, "detail", `${name}: Enter on ${id}`);
      assert.match(open.at, /u-bar-back/, `${name}: the keyboard is on Back`);
      await v.key("Enter");
      await wait(80);
      const back = await v.run(PICKED);
      assert.deepEqual([back.show, back.chosen], ["list", [id]], `${name}: what Enter on ${id} opened`);
      if (id === ids[0]) assert.equal(back.at, id, `${name}: Back from ${id}`);
    }
  }
});

test("Contract Register: in a tab without the contract chosen, Tab stops on its first row and Enter opens that one", async (t) => {
  const v = await drawn(t, "legal/contract_register", { width: 834, height: 1100 });
  await land(v, "AGR-109");
  await v.key("Enter");
  await v.key("Enter");
  await v.page.frameLocator("iframe").getByRole("tab", { name: /^To confirm/ }).click();
  await wait(80);
  const { ids, chosen } = await v.run(PICKED), stop = await v.run(() => document.querySelector('.cr-row[tabindex="0"]').dataset.id);
  assert.deepEqual([chosen, stop], [[], ids[0]]);
  await land(v, stop);
  await v.key("Enter");
  await wait(60);
  assert.ok(await v.run((i) => document.querySelector(".u-split-detail").textContent.includes(i), stop), `${stop} is what is open`);
});

test("Asset Shelf: on a phone Back from the pack it opens on puts the keyboard on the pack's tray, and from a family on its tile", async (t) => {
  const v = await drawn(t, "design_creative/asset_shelf", { theme: PHONE, width: 390, height: 740 });
  const { ids } = await v.run(PICKED);
  assert.equal(ids[0], "pack");
  for (const id of [ids[0], ids[2]]) {
    await land(v, id);
    await v.run(() => document.activeElement.click());
    await wait(60);
    assert.equal((await v.run(PICKED)).show, "detail", id);
    await v.page.frameLocator("iframe").getByRole("button", { name: "Back to all families" }).click();
    await wait(80);
    const back = await v.run(PICKED);
    assert.deepEqual([back.show, back.at], ["list", id]);
  }
});

test("a View that draws by its list's width follows the separator, not the window alone: what stands after a drag is what it would draw anew", async (t) => {
  for (const [name, width] of [["video_production/delivery_matrix", 1180], ["legal/review_grid", 1100], ["design_creative/component_states", 1180], ["design_creative/assembly_variants", 1180]]) {
    const v = await drawn(t, name, { width });
    const wide = () => v.run(() => document.querySelector(".u-split-list").clientWidth > 640);
    const list = () => v.run(() => { const l = document.querySelector(".u-split-list").cloneNode(true); l.querySelectorAll("*").forEach((e) => ["id", "aria-owns", "aria-labelledby", "aria-controls"].forEach((a) => e.removeAttribute(a))); return l.innerHTML; });
    assert.equal(await wide(), true, `${name}: at first`);
    const first = await list();
    for (const [by, over] of [[-240, false], [240, true]]) {
      await dragged(v, by);
      assert.equal(await wide(), over, `${name}: dragged ${by}`);
      const now = await list();
      if (!over) assert.notEqual(now, first, `${name}: a narrow list is drawn another way, or this proves nothing`);
      await v.run(() => { window.dispatchEvent(new Event("resize")); });
      await wait(150);
      assert.equal(await list(), now, `${name}: dragged ${by}, it was already drawn for its width`);
      // One is marked, the one pressed.
      const { ids } = await v.run(PICKED), id = ids[over ? 1 : 2];
      await land(v, id);
      await v.run(() => document.activeElement.click());
      await wait(60);
      assert.deepEqual((await v.run(PICKED)).chosen, [id], `${name}: dragged ${by}, then pressed`);
    }
  }
});

test("dragging the separator past where a View's list is drawn another way leaves the keyboard and the mark on the row pressed, and the next arrow moves on from it", async (t) => {
  for (const [name, width] of [["design_creative/assembly_variants", 1180], ["design_creative/component_states", 1180], ["legal/review_grid", 1100], ["recruiting_hr/interview_debrief", 1180], ["recruiting_hr/onboarding", 1180], ["video_production/delivery_matrix", 1180]]) {
    const v = await drawn(t, name, { width });
    const over = () => v.run(() => document.querySelector(".u-split-list").clientWidth > 640);
    assert.equal(await over(), true, `${name}: at first`);
    // Its first read is over once its list has stood for a second: that draws the list again too, and is not what is asked here.
    await v.run(() => new Promise((ok) => { let t = setTimeout(ok, 1000); new MutationObserver(() => { clearTimeout(t); t = setTimeout(ok, 1000); }).observe(document.querySelector(".u-split-list"), { childList: true, subtree: true }); }));
    // The fourth: in Review Grid that is an answer to another question than the one its list would open on.
    let id = (await v.run(PICKED)).ids[3];
    await land(v, id);
    await v.run(() => document.activeElement.click());
    await wait(60);
    for (const [by, wide] of [[-260, false], [260, true]]) {
      await dragged(v, by);
      assert.equal(await over(), wide, `${name}: dragged ${by}`);
      const held = await v.run(PICKED);
      assert.deepEqual([held.at, held.chosen], [id, [id]], `${name}: dragged ${by}`);
      // On to the next row, past a group's heading where one stands between.
      let next = id;
      for (let i = 0; i < 2 && (next === id || !held.ids.includes(next)); i++) { await v.key("ArrowDown"); await wait(60); next = (await v.run(PICKED)).at; }
      assert.ok(next !== id && held.ids.includes(next), `${name}: dragged ${by}, an arrow went from ${id} to ${next}`);
      await v.run(() => document.activeElement.click());
      await wait(400);
      id = next;
    }
  }
  // Never taken from another control: the search field keeps it.
  const v = await drawn(t, "legal/review_grid", { width: 1100 });
  await v.run(() => { document.getElementById("rg-search").click(); document.getElementById("rg-sq").focus(); });
  await dragged(v, -260);
  assert.equal(await v.run(() => document.activeElement.id), "rg-sq");
});

test("Delivery Matrix: with more languages than fit, the last in sight is cut inside its words, so none is taken for the end", async (t) => {
  const four = '"languages":["EN","FR","DE","AR"]', html = stockViews().get("video_production/delivery_matrix");
  assert.equal(html.split(four).length, 2, "the sample's own languages");
  const v = await view(t, html.replace(four, '"languages":["EN","FR","DE","AR","PT","ES"]'), null, { fonts: FONTS, width: 1100 });
  await v.frame.waitForFunction(() => document.querySelectorAll("#dm-grid thead tr > *").length === 7);
  await wait(150);
  const got = await v.run(() => {
    const g = document.getElementById("dm-grid"), edge = g.getBoundingClientRect().left + g.clientWidth;
    return { side: g.scrollWidth - g.clientWidth, seen: [...g.querySelectorAll("thead tr > *")].slice(1).map((h) => { const r = h.getBoundingClientRect(); return Math.round(((edge - r.left) / r.width) * 100) / 100; }) };
  });
  const cut = got.seen.filter((x) => x > 0 && x < 1);
  assert.ok(got.side > 0, `it goes on past the edge, or this proves nothing: ${JSON.stringify(got)}`);
  assert.ok(cut.length === 1 && cut[0] >= 0.2 && cut[0] <= 0.55, JSON.stringify(got));
});

/** The words `words` in each `item` in sight, chosen, in focus and both, on what is painted under them, layer by layer as the browser mixes them: those under 4.5:1, and how many were read. In one go, so nothing is drawn again between. */
const FAINT = ([item, words]) => {
  const still = document.createElement("style");
  still.textContent = "* { transition: none !important; }";
  document.head.append(still);
  const c = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const lum = (d) => [0, 1, 2].map((i) => d[i] / 255).map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)).reduce((sum, x, i) => sum + x * [0.2126, 0.7152, 0.0722][i], 0);
  const lay = (ink) => { c.fillStyle = ink; c.fillRect(0, 0, 1, 1); return lum(c.getImageData(0, 0, 1, 1).data); };
  const reads = (e) => {
    let ground = lay("#fff");
    const under = [];
    for (let n = e; n; n = n.parentElement) under.unshift(getComputedStyle(n).backgroundColor);
    for (const b of under) ground = lay(b);
    const ink = lay(getComputedStyle(e).color);
    return Math.round(((Math.max(ink, ground) + 0.05) / (Math.min(ink, ground) + 0.05)) * 100) / 100;
  };
  const out = { read: 0, faint: [] }, items = [...document.querySelectorAll(item)];
  for (const e of items) for (const how of ["chosen", "in focus", "chosen and in focus"]) {
    document.activeElement?.blur();
    for (const x of items) x.setAttribute("aria-selected", String(x === e && how.includes("chosen")));
    if (how.includes("focus")) { e.tabIndex = 0; e.focus({ focusVisible: true }); if (!e.matches(":focus-visible")) throw new Error("no focus shows"); }
    for (const w of e.querySelectorAll(words)) if (w.getClientRects().length) { out.read++; if (reads(w) < 4.5) out.faint.push(`${w.textContent} ${how}, ${reads(w)}:1`); }
  }
  return out;
};

test("Selects Board's struck-out takes and Asset Shelf's format names read at 4.5:1 chosen and in focus, in Dark and in Light", async (t) => {
  for (const mode of ["dark", "light"]) for (const [name, item, words, least] of [["video_production/selects_board", ".sb-row", ".sb-n[data-ng]", 6], ["design_creative/asset_shelf", ".sh-tile", ".sh-l", 60]]) {
    const v = await drawn(t, name, { theme: { ...DESK, mode } });
    const got = await v.run(FAINT, [item, words]);
    assert.ok(got.read >= least, `${name}: ${got.read} read`);
    assert.deepEqual(got.faint, [], `${name}, ${mode}`);
  }
});

test("Asset Shelf: the red of a family's grant reads at 4.5:1 on the tile in focus, in every Dark theme", async (t) => {
  for (const palette of [null, ...PALETTES]) {
    const v = await drawn(t, "design_creative/asset_shelf", { theme: { ...DESK, ...(palette && { palette }) } });
    const got = await v.run(FAINT, [".sh-tile, .sh-tray", '[data-tone="fault"]']);
    assert.ok(got.read >= 6, `${got.read} read`);
    assert.deepEqual(got.faint.filter((f) => f.includes("in focus")), [], palette?.id ?? "Pill's own");
  }
});

test("the recruiting, legal, design and video Views: the list's export is there on every desk and tablet, however narrow, and goes on a phone alone", async (t) => {
  const out = () => { const b = document.querySelector(".u-split-list .u-bar > .u-ib.sk-wide"), r = b.getBoundingClientRect(), bar = b.parentElement.getBoundingClientRect(); return { seen: r.width > 0, inside: r.right <= bar.right + 0.5, name: b.getAttribute("aria-label"), list: document.querySelector(".u-split-list").clientWidth }; };
  for (const name of FOURTEEN) {
    // Beside its detail; then a portrait iPad's one pane, with the app's sidebar as wide as it starts and as wide as it goes.
    for (const [width, theme, one] of [[1020, DESK, name === "legal/review_grid"], [574, TABLET, true], [509, TABLET, true]]) {
      const v = await drawn(t, name, { theme, width });
      const got = await v.run(out);
      assert.equal(await stacked(v), one, `${name} at ${width}`);
      assert.ok((one || !LEDGERS.includes(name) || got.list <= 640) && got.seen && got.inside && /^Export/.test(got.name), `${name} at ${width}: ${JSON.stringify(got)}`);
    }
    const phone = await drawn(t, name, { theme: PHONE, width: 390, height: 740 });
    assert.equal((await phone.run(out)).seen, false, `${name}: on a phone`);
  }
});
