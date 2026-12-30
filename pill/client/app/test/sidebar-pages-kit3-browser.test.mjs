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
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { launchBrowser } from "./playwright-launch.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const FRAME_HTML = readFileSync(resolve(HERE, "../public/sandbox/frame.html"), "utf8");
const { PALETTES } = await load("appearance/palettes");
const { FACES, faceRule } = await load("views/fonts");
/** The faces a View's frame has in the app, for a test that measures words. */
const FONTS = FACES.map((f) => faceRule(f.family, f.weight, readFileSync(resolve(HERE, "../public", `.${f.file}`)).toString("base64"), f.unicodeRange)).join("");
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
      menu: (items) => (app.asked.push(["menu", items]), new Promise((ok) => (app.menu = ok))),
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
 * Everything a View adds to the window, the document or a clock is counted from before its script runs (`held()`; what Playwright adds as it presses is left out).
 */
async function view(t, html, script, { theme = DESK, kit = 3, width = 1180, height = 856, context = {}, fonts = "" } = {}) {
  const ctx = await browser.newContext({ viewport: { width, height }, hasTouch: theme.pointer === "coarse", ...context });
  t.after(() => ctx.close());
  const page = await ctx.newPage();
  await page.goto(base);
  await page.waitForFunction(() => window.hostReady === true);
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
  await page.evaluate(([h, th, k, f]) => window.mount(h, th, k, f), [`${count}${html}<script>const $ = (id) => document.getElementById(id); const ui = pill.ui; window.said = [];\n${script}\npill.ready();</script>`, theme, kit, fonts]);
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
