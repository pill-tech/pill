// Views UX V1–V10 in the running app, on a hub that offers `views_ux_v2` and on one told to leave it out: an earlier version looked at
// (read only, whatever its own code tries), another View reached from the open one's name, the age of a View's data and
// the shapes a new one starts from, each drawn on the first alone; and what every hub has: All views' groups, field and
// moves, the projects Move to lists, and a kit table of several numbers in a narrow pane.
//
//   CHROME=… node --test test/views-ux-v2-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { describe, test, before, after } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { openApp, evalInSession } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { seedViews, viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let app;
let w;

/** The app on a demo hub started with `env` more, seeded, and every read and command it sends kept by name; `signal` stops it. */
async function start(env, signal) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    app = await openApp({ width: 1440, height: 900, signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  w = seedViews(app.hub);
  assert.ok(w.project, w.said.join("; "));
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
  await app.run(`(() => {
    const p = __pill.the();
    window.__v2 = [];
    const [read, send] = [p.read, p.send];
    p.read = (name, args, ...rest) => (window.__v2.push([name, args ?? {}]), read.call(p, name, args, ...rest));
    p.send = (name, args, ...rest) => (window.__v2.push([name, args ?? {}]), send.call(p, name, args, ...rest));
    return true;
  })()`);
}
const row = (slug, project = w.project) => rows(app.hub, "sidebar_page").find((r) => r.slug === slug && (r.project ?? null) === project);
const publish = (v, project = w.project) => {
  cmd(app.hub, "sidebar_page.upsert", { ...(project ? { project } : { home: true }), icon: "table", ...v });
  return row(v.slug, project);
};
const pinned = () => rows(app.hub, "sidebar_page").filter((r) => r.project === w.project && r.status === "pinned").sort((a, b) => (a.rank < b.rank ? -1 : 1)).map((r) => r.slug);
const go = async (screen, project = w.project) => {
  await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
  await sleep(250);
  await app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
};
const named = (name, within = "body") => `[...document.querySelectorAll(${J(["button", "[role=menuitem]", "[role=radio]"].map((s) => `${within} ${s}`).join())})].find((b) => b.getAttribute("aria-label") === ${J(name)} || b.textContent.trim() === ${J(name)})`;
const has = (name, within) => app.run(`!!${named(name, within)}`);
const press = async (name, within) => {
  await app.until(`!!${named(name, within)}`, 10_000);
  await app.run(`(${named(name, within)}.click(), true)`);
};
const text = (sel) => app.run(`document.querySelector(${J(sel)})?.textContent.replace(/\\s+/g, " ").trim() ?? ""`);
const all = (sel) => app.run(`[...document.querySelectorAll(${J(sel)})].map((n) => n.textContent.replace(/\\s+/g, " ").trim())`);
const type = (sel, words) => app.run(`(() => { const i = document.querySelector(${J(sel)}); i.focus(); i.value = ${J(words)}; i.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
const key = async (k, modifiers = 0) => {
  for (const kind of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type: kind, key: k, code: k, windowsVirtualKeyCode: { Escape: 27, Enter: 13, ArrowUp: 38, ArrowDown: 40 }[k], modifiers });
};
const ready = () => app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 20_000);
const held = async (what, fn, ms = 10_000) => {
  for (const until = Date.now() + ms; Date.now() < until; await sleep(200)) if (await fn()) return;
  assert.fail(what);
};
const sentNow = () => app.run("window.__v2.splice(0)");
const doc = () => app.run("(() => { const f = document.querySelector('.vw-canvas > iframe'); return f ? __pillFrameDoc(f) : ''; })()");
/** Evaluates in the View's own frame, a target of its own. */
const inFrame = async (expression) => {
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  const t = targetInfos.filter((x) => x.type === "iframe" && /\/sandbox\/frame\.html/.test(x.url)).at(-1);
  assert.ok(t, "no frame for the View");
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
  try {
    return await evalInSession(app.cdp, sessionId, expression);
  } finally {
    await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
  }
};
/** A press as a pointer makes it, at the middle of what the page (or, `framed`, the View's own page) finds: the browser counts it as the person's. */
const clickOn = async (find, framed = false) => {
  const mid = `(() => { const e = ${find}; e.scrollIntoView({ block: "nearest" }); const b = e.getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()`;
  let [x, y] = framed ? await inFrame(mid) : await app.run(mid);
  if (framed) {
    const [fx, fy] = await app.run("(() => { const b = document.querySelector('.vw-canvas > iframe').getBoundingClientRect(); return [b.x, b.y]; })()");
    [x, y] = [x + fx, y + fy];
  }
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
};
/**
 * Runs `fn` with each read of a View's datasets answered by `window.__sets` (null: refused, as offline), counted in
 * `window.__asked`, and asked again every 400 ms where the app would wait 30 s.
 */
const withSets = async (fn) => {
  await app.run(`(() => {
    const p = __pill.the();
    const [was, every] = [p.read, window.setInterval];
    window.__asked = 0;
    p.read = (name, args, ...rest) => {
      if (name !== "sidebar_page.read" || args?.html || args?.version) return was.call(p, name, args, ...rest);
      window.__asked++;
      return window.__sets ? Promise.resolve({ datasets: window.__sets }) : Promise.reject(new Error("offline"));
    };
    window.setInterval = (f, ms, ...a) => every(f, ms === 30000 ? 400 : ms, ...a);
    window.__unset = () => ((p.read = was), (window.setInterval = every));
    return true;
  })()`);
  try {
    await fn();
  } finally {
    await app.run("(window.__unset(), true)");
  }
};
const say = (sets) => app.run(`(window.__sets = ${J(sets)}, window.__asked = 0, true)`);
const asked = () => app.until("window.__asked > 1", 10_000);
const about = async () => {
  await press("View actions");
  await press("About this view", "[role=menu]");
  await app.until("!!document.querySelector('.vw-about')", 10_000);
};
/** What About's facts say of the View's data. */
const dataFact = () => app.run("(() => { const k = [...document.querySelectorAll('.vw-about dt')].find((n) => n.textContent.trim() === 'Data'); return k ? k.nextElementSibling.textContent.trim() : null; })()");
const history = async (slug) => {
  await go({ kind: "view", slug });
  await ready();
  await openHistory();
};
const openHistory = async () => {
  await press("View actions");
  await press("History", "[role=menu]");
  await app.until("!!document.querySelector('.vw-history li')", 10_000);
};
const look = async (version) => {
  await press(`Preview v${version}`, ".vw-history");
  await app.until(`document.querySelector('.vw-previewing b')?.textContent === 'v${version}'`, 10_000);
  await ready();
  await sleep(600);
};

// ---- what every hub has: the same on both, run in each

function everywhere() {
  test("All views' groups are the sidebar's, one press pins a suggestion, and a pinned row moves by its menu and by Alt+Arrow", async () => {
    await go({ kind: "views" });
    await app.until("document.querySelectorAll('.vw-index .vw-group').length > 1", 10_000);
    // Every pinned row is the sidebar's: one group of them all, the sidebar's own rows in its order.
    assert.ok(pinned().length > 5, `${pinned().length} pinned, past the five the sidebar once kept`);
    await app.until(`document.querySelectorAll('.vw-index .vw-group:first-child li').length === ${pinned().length}`, 10_000);
    assert.deepEqual(await all(".vw-index .vw-group > h2"), [`On the sidebar ${pinned().length}`, "Suggested 1", "Hidden 1"]);
    const inIndex = () => app.run("[...document.querySelectorAll('.vw-index .vw-group:first-child [data-row]')].map((b) => b.dataset.row)");
    const inSidebar = () => app.run("[...document.querySelectorAll('.col li.vw-li > [data-view]')].map((b) => b.dataset.view)");
    assert.deepEqual(await inSidebar(), pinned().map((slug) => row(slug).id));
    assert.deepEqual(await inIndex(), await inSidebar());
    await press("Pin Deploy calendar to sidebar", ".vw-index");
    await held("the suggestion was not pinned", () => row("deploy-calendar").status === "pinned");
    const [first, second] = pinned();
    await press(`Actions for ${row(second).title}`, ".vw-index");
    await press("Move up", "[role=menu]");
    await held(`${second} did not move over ${first}`, () => pinned()[0] === second && pinned()[1] === first);
    // Back down by the keyboard, the focus still on the row.
    const at = `document.activeElement?.getAttribute("data-row") === ${J(row(second).id)}`;
    await app.run(`(document.querySelector('.vw-index [data-row="${row(second).id}"]').focus(), true)`);
    await key("ArrowDown", 1);
    await held(`${second} did not move back`, () => pinned()[0] === first && pinned()[1] === second);
    await app.until(at, 5000);
    // What each place offers: down from the first; up and down from the second (its top is a step up); all from the
    // third on; no further down from the last.
    const MOVES = ["Move to top", "Move up", "Move down"];
    const offered = async (slug) => {
      await press(`Actions for ${row(slug).title}`, ".vw-index");
      await app.until("!!document.querySelector('[role=menu] [role=menuitem]')", 5000);
      const lines = (await all("[role=menu] [role=menuitem]")).filter((x) => MOVES.includes(x));
      await key("Escape");
      await app.until("!document.querySelector('[role=menu]')", 5000);
      return lines;
    };
    assert.deepEqual(await offered(pinned()[0]), ["Move down"]);
    assert.deepEqual(await offered(pinned()[1]), ["Move up", "Move down"]);
    assert.deepEqual(await offered(pinned()[2]), MOVES);
    const last = pinned().at(-1);
    assert.deepEqual(await offered(last), ["Move to top", "Move up"]);
    await press(`Actions for ${row(last).title}`, ".vw-index");
    await press("Move to top", "[role=menu]");
    await held(`${last} is not on top`, () => pinned()[0] === last);
    await held("the sidebar and All views do not follow", async () => J(await inSidebar()) === J(pinned().map((slug) => row(slug).id)) && J(await inIndex()) === J(await inSidebar()));
  });

  test("a field and the kinds come with 8 rows, never before; Enter opens the first found; nothing stays hidden once they go", async () => {
    // Home holds three: a glance.
    await go({ kind: "views" }, null);
    await app.until("!!document.querySelector('.vw-index .vw-group')", 10_000);
    assert.equal(await app.run("!!document.querySelector('.vw-find')"), false);
    for (let i = 4; i <= 7; i++) publish({ slug: `home-${i}`, title: `Home ${i}`, html: viewHtml(`Home ${i}`, [["A", "1"]]) }, null);
    await app.until("document.querySelectorAll('.vw-index .vw-open').length === 7", 10_000);
    assert.equal(await app.run("!!document.querySelector('.vw-find')"), false, "seven rows: no field");
    publish({ slug: "home-8", title: "Home 8", html: viewHtml("Home 8", [["A", "1"]]) }, null);
    await app.until("!!document.querySelector('.vw-find input')", 10_000);
    assert.deepEqual(await all(".vw-find [role=radio]"), [], "one kind: no switch");
    await type(".vw-find input", "home 8");
    await app.until("document.querySelectorAll('.vw-index .vw-open').length === 1", 5000);
    // Under eight again: the field goes, and what it held narrows nothing.
    cmd(app.hub, "sidebar_page.delete", { page: row("home-8", null).id });
    await app.until("!document.querySelector('.vw-find') && document.querySelectorAll('.vw-index .vw-open').length === 7", 10_000);

    await go({ kind: "views" });
    await app.until("!!document.querySelector('.vw-find input')", 10_000);
    await press("Deliverables", ".vw-find");
    await held("only the pinned Deliverables", async () => (await all(".vw-index .vw-kind")).every((k) => k !== "View"));
    await press("All", ".vw-find");
    await type(".vw-find input", "nothing by this name");
    await app.until("document.querySelector('#vw-groups .vw-quiet')?.textContent === 'No views found'", 5000);
    // Quiet outside a sheet too: the second ink, not the page's own.
    const [words, second, ink] = await app.run(`(() => { const p = document.querySelector("#vw-groups .vw-quiet"); const t = document.createElement("i"); t.style.color = "var(--u-text-2)"; p.after(t); const got = [p, t, p.parentElement].map((e) => getComputedStyle(e).color); t.remove(); return got; })()`);
    assert.ok(words === second && words !== ink, J({ words, second, ink }));
    await type(".vw-find input", "times build");
    await app.until("document.querySelectorAll('.vw-index .vw-open').length === 1", 5000);
    await app.run("(document.querySelector('.vw-find input').focus(), true)");
    await key("Enter");
    await app.until("location.hash.endsWith('/view/build-times')", 10_000);
  });

  test("Move to shows each project's own icon, and a field to find one past eight projects", async () => {
    const live = () => rows(app.hub, "project").filter((p) => p.state !== "archived");
    const open = async () => {
      await go({ kind: "views" });
      await press("Actions for Build times", ".vw-index");
      await press("Move to…", "[role=menu]");
      await app.until("document.querySelectorAll('#vw-move-to .vw-pick').length > 1", 10_000);
    };
    while (live().length < 8) cmd(app.hub, "project.create", { name: `Filler ${live().length}` });
    if (live().length === 8) {
      await app.until(`__pill.the().list("project", {}).length >= 8`, 5000).catch(() => {});
      await open();
      await held("eight projects listed", async () => (await app.run("document.querySelectorAll('#vw-move-to .vw-pick').length")) === 9);
      assert.equal(await app.run("!!document.querySelector('.vw-move-find')"), false, "eight projects: no field");
      await key("Escape");
      cmd(app.hub, "project.create", { name: "Ninth harbour" });
    } else cmd(app.hub, "project.create", { name: "Ninth harbour" });
    await open();
    await app.until("!!document.querySelector('.vw-move-find input')", 10_000);
    assert.equal(await app.run("[...document.querySelectorAll('#vw-move-to .vw-pi')].every((n) => n.childElementCount === 1)"), true, "an icon on every row");
    await type(".vw-move-find input", "ninth");
    await app.until("document.querySelectorAll('#vw-move-to .vw-pick').length === 1", 5000);
    assert.deepEqual(await all("#vw-move-to .vw-ln"), ["Ninth harbour"]);
    await key("Escape");
    await key("Escape");
    // From an open View, whose sheet stays with it: each opening lists every project again.
    await go({ kind: "view", slug: "build-times" });
    await ready();
    const reopen = async () => {
      await press("View actions", ".vw-screen");
      await press("Move to…", "[role=menu]");
      await app.until("document.querySelectorAll('#vw-move-to .vw-pick').length > 1", 10_000);
    };
    await reopen();
    await type(".vw-move-find input", "ninth");
    await app.until("document.querySelectorAll('#vw-move-to .vw-pick').length === 1", 5000);
    await press("Close", ".vw-move");
    await app.until("!document.querySelector('#vw-move-to')", 5000);
    await reopen();
    assert.equal(await app.run("document.querySelector('.vw-move-find input').value"), "");
    await key("Escape");
  });

  test("on a phone a cell a View wraps its own way stays wrapped, and long headings over several numbers wrap within the page", async () => {
    const long = "Crash on start with no network after a very long sleep on an older machine";
    const table = (id, heads) =>
      `<table class="u-table" id="${id}"><thead><tr><th>Campaign</th>${heads.map((h) => `<th class="u-num">${h}</th>`).join("")}</tr></thead><tbody><tr><td>${long}</td>${heads.map(() => '<td class="u-num">12</td>').join("")}</tr></tbody></table>`;
    const html =
      `<main class="u-page"><table class="u-table" id="own"><thead><tr><th>Name</th><th>Note</th><th class="u-num">Runs</th></tr></thead><tbody><tr><td>Sync</td><td class="note">${long}</td><td class="u-num">4</td></tr></tbody></table>` +
      `<table class="u-table" id="none"><tbody><tr><td>Sync</td><td class="bare">${long}</td></tr></tbody></table><table class="u-table" id="plain"><tbody><tr><td>${long}</td><td class="u-num">4</td></tr></tbody></table><div id="grid"></div>` +
      `${table("cost", ["Cost per signup", "Cost per install", "Cost per trial", "Cost per seat"])}${table("word", ["Conversions", "Impressions", "Acquisition", "Subscribers"])}${table("week", ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])}` +
      `${table("three", ["Conversions", "Impressions", "Subscribers"])}<div class="u-panel">${table("held", ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])}</div><div class="u-panel" style="padding: 0">${table("flush", ["Mon", "Tue"])}</div><div class="u-panel" id="shown">${table("back", ["Mon", "Tue"])}</div></main>` +
      `<style>.u-table td.note { white-space: normal; } td.bare { white-space: normal; }</style>` +
      `<script>{ const s = document.getElementById("shown").style; s.display = "none"; s.display = ""; } pill.ui.dataGrid(document.getElementById("grid"), { label: "Runs", key: "id", columns: [{ key: "name", label: "Name", sub: "where" }, { key: "a", label: "A", num: true }], rows: [{ id: "1", name: "Sync", where: "Here", a: 12 }] }); pill.ready();</script>`;
    publish({ slug: "kit-wraps", title: "Kit wraps", layout: "full", html });
    const size = (width, height, mobile) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
    const measure = `(() => {
        const page = document.querySelector(".u-page");
        const edge = page.getBoundingClientRect().right - parseFloat(getComputedStyle(page).paddingRight);
        const cell = (q) => { const e = document.querySelector(q); return { wraps: getComputedStyle(e).whiteSpace, cut: e.scrollWidth > e.clientWidth + 1, tall: e.offsetHeight > 30 }; };
        // A word drawn on more than one line is broken inside.
        const broken = (x) => { const n = x.firstChild; const out = []; let k = 0; for (const w of n.data.split(" ")) { const r = document.createRange(); r.setStart(n, k); r.setEnd(n, k + w.length); if (new Set([...r.getClientRects()].map((b) => Math.round(b.top))).size > 1) out.push(w); k += w.length + 1; } return out; };
        const heads = (id) => { const t = document.getElementById(id); const c = [...t.tHead.rows[0].cells]; return { past: t.getBoundingClientRect().right > edge + 0.5, name: c[0].offsetWidth, cut: c.filter((x) => x.scrollWidth > x.clientWidth + 1).length, broken: c.flatMap(broken), row: c[0].offsetHeight, faces: new Set(c.map((x) => getComputedStyle(x).fontFamily)).size }; };
        // How far a panel's table stands in from where the panel's own words start.
        const inset = (id) => { const t = document.getElementById(id), p = t.parentElement, h = t.tHead.rows[0].cells[0]; return Math.round(h.getBoundingClientRect().left + parseFloat(getComputedStyle(h).paddingLeft) - p.getBoundingClientRect().left - parseFloat(getComputedStyle(p).paddingLeft)); };
        return { inset: inset("held"), flush: inset("flush"), back: inset("back"), room: document.documentElement.clientWidth, frame: document.documentElement.dataset.frame, width: innerWidth, sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth, note: cell("#own td.note"), bare: cell("#none td.bare"), plain: cell("#plain td"), two: cell("#grid td.u-dgrid-two").wraps, cost: heads("cost"), word: heads("word"), week: heads("week"), three: heads("three"), held: heads("held") };
      })()`;
    const open = async (width, height, mobile) => {
      await size(width, height, mobile);
      await go({ kind: "view", slug: "kit-wraps" });
      await ready();
      await sleep(400);
      return inFrame(measure);
    };
    try {
      // This browser's scrollbar takes 10px of the page and a phone's lies over it: 370 here is a 360px phone's room. The
      // 390 below keeps the bar, so the name has its 80px there with one too.
      const small = await open(370, 780, true);
      assert.deepEqual([small.frame, small.width, small.room, small.sideways], ["phone", 370, 360, 0], J(small));
      for (const id of ["cost", "word", "week", "three", "held"]) assert.deepEqual([small[id].broken, small[id].cut, small[id].past], [[], 0, false], `${id} on a 360px phone: ${J(small)}`);
      // Four headings of eleven letters leave the name less than the 80px every other table does.
      for (const id of ["cost", "word", "week", "three", "held"]) assert.ok(small[id].name >= (id === "word" ? 60 : 80), `${id}: the name keeps its room on a 360px phone: ${J(small)}`);
      const m = await open(390, 844, true);
      assert.deepEqual([m.frame, m.width, m.sideways], ["phone", 390, 0], J(m));
      for (const own of ["note", "bare"]) assert.deepEqual(m[own], { wraps: "normal", cut: false, tall: true }, `${own}: ${J(m)}`);
      assert.equal(m.plain.wraps, "nowrap", "a cell with no wrapping of its own keeps one line");
      assert.equal(m.two, "normal", "a grid's cell of two lines");
      for (const id of ["cost", "word", "week", "three", "held"]) {
        assert.ok(!m[id].past && m[id].cut === 0 && m[id].name >= 80, `${id}: ${J(m)}`);
        assert.deepEqual(m[id].broken, [], `${id}: a heading's word is whole: ${J(m)}`);
      }
      assert.ok(m.week.row <= 34, `short headings take one line: ${J(m)}`);
      const wide = await open(1440, 900, false);
      for (const at of [small, m, wide]) assert.deepEqual([at.inset, at.back, at.flush], [0, 0, 12], `a panel's table lines up with its heading at any width, one hidden and shown again too, and one in a panel with no padding keeps its own: ${J(at)}`);
      for (const at of [m, wide]) for (const id of ["cost", "word", "week"]) assert.equal(at[id].faces, 1, `${id}: a heading over numbers is in the words' face: ${J(at[id])}`);
    } finally {
      await size(1440, 900, false);
    }
  });

  test("a kit table with several numbers a row stays a table in a narrow pane: no cell over another, nothing past its edge, one of its own at any width", async () => {
    const long = "Crash on start with no network after a very long sleep on an older machine";
    const cells = (n) => Array.from({ length: n }, (_, i) => `<td class="u-num">${1200 + i} min</td>`).join("");
    const heads = (n) => Array.from({ length: n }, (_, i) => `<th class="u-num">N${i + 1}</th>`).join("");
    const table = (id, n, extra = "") => `<table class="u-table" id="${id}"><thead><tr><th>Name</th>${extra ? "<th>Owner</th>" : ""}${heads(n)}</tr></thead><tbody><tr><td>${long}</td>${extra}${cells(n)}</tr><tr><td>Short</td>${extra}${cells(n)}</tr></tbody></table>`;
    const html =
      `<main class="u-page">${table("one", 1)}${table("three", 3)}${table("text", 2, "<td>Priya Nair-Lindqvist</td>")}<table class="u-table" id="prio"><tbody><tr><td>${long}</td><td class="u-num">1</td><td class="u-num" data-prio="2">2</td></tr></tbody></table><div id="grid"></div></main>` +
      `<style>#three td { border-bottom-width: 3px; }</style>` +
      `<script>pill.ui.dataGrid(document.getElementById("grid"), { label: "Runs", key: "id", columns: [{ key: "name", label: "Name", sub: "where" }, { key: "a", label: "A", num: true }, { key: "b", label: "B", num: true }, { key: "c", label: "C", num: true, prio: 2 }], rows: [{ id: "1", name: ${J(long)}, where: ${J(long)}, a: 12, b: 34, c: 5 }, { id: "2", name: "Short", where: "Here", a: 1, b: 2, c: 3 }] }); pill.ready();</script>`;
    publish({ slug: "kit-tables", title: "Kit tables", layout: "full", html });
    const measure = `(() => {
      const box = (e) => e.getBoundingClientRect();
      const out = { sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth, over: [], past: [], display: {}, heads: {}, line: "" };
      for (const t of document.querySelectorAll(".u-table")) {
        const id = t.id || "grid";
        out.display[id] = getComputedStyle(t).display;
        out.heads[id] = t.tHead ? getComputedStyle(t.tHead).display !== "none" : null;
        if (box(t).right > innerWidth + 0.5) out.past.push(id);
        for (const r of t.rows) {
          const c = [...r.cells].filter((x) => box(x).width > 0);
          for (const x of c) if (x.scrollWidth > x.clientWidth + 1 && x.classList.contains("u-num")) out.past.push(id + ": " + x.textContent);
          for (let i = 0; i < c.length; i++) for (let k = i + 1; k < c.length; k++) {
            const [a, b] = [box(c[i]), box(c[k])];
            if (Math.min(a.right, b.right) - Math.max(a.left, b.left) > 0.5 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 0.5) out.over.push(id + ": " + c[i].textContent + " / " + c[k].textContent);
          }
        }
      }
      out.line = getComputedStyle(document.querySelector("#three tbody td")).borderBottomWidth;
      return out;
    })()`;
    const size = (width, height, mobile) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
    try {
      for (const [name, width, height, mobile, narrow] of [["phone", 390, 844, true, true], ["narrow pane", 640, 900, false, null], ["desktop", 1440, 900, false, false]]) {
        await size(width, height, mobile);
        await go({ kind: "view", slug: "kit-tables" });
        await ready();
        await sleep(400);
        const m = await inFrame(measure);
        assert.deepEqual([m.over, m.past, m.sideways], [[], [], 0], `${name}: ${J(m)}`);
        assert.equal(m.line, "3px", `${name}: the View's own style of its table holds`);
        if (narrow === null) continue;
        const card = narrow ? "block" : "table";
        assert.deepEqual(m.display, { one: card, three: "table", text: "table", prio: card, grid: "table" }, name);
        assert.deepEqual(m.heads, { one: !narrow, three: true, text: true, prio: null, grid: true }, name);
      }
    } finally {
      await size(1440, 900, false);
    }
  });
}

// ---- Offered: the four gated parts drawn

describe("a hub that offers views_ux_v2", { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 }, () => {
  const stop = new AbortController();
  before(() => start({ PILL_HUB_FEATURES: "stock_view_updates" }, stop.signal));
  after(async () => {
    await app?.close();
    stop.abort();
  });

  test("an earlier version is looked at with nothing changed, left, then reverted to", async () => {
    assert.equal(row("open-bugs").version, 2, "seeded at v2");
    await history("open-bugs");
    await sentNow();
    await look(1);
    assert.equal(await text(".vw-previewing"), "v1 Preview, read only");
    assert.doesNotMatch(await doc(), /Flaky upload/, "v1's own page is drawn");
    const now = row("open-bugs");
    assert.equal(now.version, 2, "nothing published");
    assert.notEqual(now.last_good_version, 1, "a look is never told as the last version that worked");
    assert.deepEqual((await sentNow()).map(([n]) => n).filter((n) => /ready_ack|report_error|upsert|revert|store_set|action_run|view_contract/.test(n)), []);
    // History names the one looked at, with no second way into it.
    await openHistory();
    assert.equal(await has("Preview v1", ".vw-history"), false);
    assert.ok((await all(".vw-history .vw-tag")).includes("Previewing"));
    await key("Escape");
    await press("Back to v2", ".vw-fellback");
    await app.until("!document.querySelector('.vw-previewing')", 10_000);
    await ready();
    assert.match(await doc(), /Flaky upload/, "the live version again");
    await openHistory();
    await look(1);
    await press("Revert to v1", ".vw-fellback");
    await held("v1 was not published again", () => row("open-bugs").version === 3);
    await app.until("!document.querySelector('.vw-previewing')", 10_000);
    await ready();
    assert.doesNotMatch(await doc(), /Flaky upload/, "v3 is v1's page, live");
    // Reverted from History while another is looked at: the live version that made is shown, the preview over.
    await openHistory();
    await look(1);
    await openHistory();
    await press("Revert to v2", ".vw-history");
    await held("v2 was not published again", () => row("open-bugs").version === 4);
    await app.until("!document.querySelector('.vw-previewing')", 10_000);
    await ready();
    assert.match(await doc(), /Flaky upload/, "v4 is v2's page, live");
  });

  test("an earlier version can only read, whatever its own code tries: no tool call, action, save, sign-in, slot or discussion, and none is kept", async () => {
    // Its code tries each on its own as it starts, and says what it was answered.
    const tries = `
      const said = {};
      const one = async (name, fn) => { try { const v = await fn(); said[name] = v && v.ok === false ? v.code : "done"; } catch (e) { said[name] = e && e.code ? e.code : "refused"; } };
      (async () => {
        await one("call", () => pill.call("ask.raise", { title: "From an old version", parts: [{ id: "c", kind: "choice", question: "Now?", options: [{ id: "yes", label: "Yes" }] }] }));
        await one("run", () => pill.actions.run("sync", {}));
        await one("set", () => pill.store.set("plan", "old"));
        await one("setMember", () => pill.store.set("plan", "old", { scope: "member" }));
        await one("remove", () => pill.store.delete("plan"));
        await one("authStatus", () => pill.auth.status("github"));
        await one("authConnect", () => pill.auth.connect("github", { kind: "api_key" }));
        await one("authDisconnect", () => pill.auth.disconnect("github"));
        await one("contract", () => pill.contract.call("tasks", "list"));
        await one("discuss", () => pill.discuss({ title: "From an old version" }));
        await one("route", () => pill.route.set({ week: "13" }));
        await one("get", () => pill.store.get("plan"));
        try { localStorage.setItem("draft", "old"); } catch {}
        pill.dirty(true);
        document.body.setAttribute("data-said", JSON.stringify(said));
      })();`;
    publish({ slug: "old-code", title: "Old code", html: `<main class="u-page"><p>Old</p></main><script>pill.ready();${tries}</script>` });
    const v = publish({ slug: "old-code", title: "Old code", html: viewHtml("Old code", [["Now", "Live"]]) });
    assert.equal(v.version, 2);
    const asks = rows(app.hub, "ask").length;
    await history("old-code");
    const hash = await app.run("location.hash");
    await sentNow();
    await look(1);
    await held("the old version's code did not finish", async () => !!(await inFrame("document.body.getAttribute('data-said')")), 15_000);
    await sleep(1500);
    assert.deepEqual(JSON.parse(await inFrame("document.body.getAttribute('data-said')")), {
      call: "unsupported", run: "unsupported", set: "unsupported", setMember: "unsupported", remove: "unsupported",
      authStatus: "unsupported", authConnect: "unsupported", authDisconnect: "unsupported", contract: "unsupported", discuss: "unsupported",
      route: "done", get: "done",
    });
    // Of all it tried, the app asked the hub for one thing: what the store holds.
    const sent = await sentNow();
    const wrote = sent.filter(([n]) => !["sidebar_page.read", "sidebar_page.store_get"].includes(n) && /^(sidebar_page|view_contract|page_auth|ask|thread|discussion)/.test(n));
    assert.deepEqual(wrote, [], "nothing written");
    assert.equal(await app.run("location.hash"), hash, "the address is as it was");
    assert.equal(rows(app.hub, "ask").length, asks, "no ask raised");
    const now = row("old-code");
    assert.deepEqual([now.version, now.last_good_version === 1], [2, false]);
    assert.equal(await app.run("!!document.querySelector('.brc, .pa-sheet')"), false, "no discussion and no sign-in sheet");
    // What it said was unsaved holds nothing: back at once, and from one earlier version to another too.
    await press("Back to v2", ".vw-fellback");
    await app.until("!document.querySelector('.vw-previewing')", 10_000);
    await ready();
    assert.match(await doc(), /Live/);
  });

  test("a new live version published meanwhile never takes the preview's place; Back goes to it", async () => {
    publish({ slug: "moving", title: "Moving", html: viewHtml("Moving", [["Word", "First"]]) });
    publish({ slug: "moving", title: "Moving", html: viewHtml("Moving", [["Word", "Second"]]) });
    await history("moving");
    // Its read held back, so it is still under way as the earlier version is opened.
    await app.run(`(() => { const p = __pill.the(); const was = p.read; window.__slow = was; p.read = (name, args, ...rest) => name === "sidebar_page.read" && args?.html && !args.version ? new Promise((r) => setTimeout(r, 2500)).then(() => was.call(p, name, args, ...rest)) : was.call(p, name, args, ...rest); return true; })()`);
    try {
      publish({ slug: "moving", title: "Moving", html: viewHtml("Moving", [["Word", "Third"]]) });
      await app.until("[...document.querySelectorAll('.vw-history .vw-lv')].some((n) => n.textContent === 'v3')", 10_000);
      await look(1);
      await sleep(3500);
      assert.match(await doc(), /First/, "still v1 under v1's bar");
      assert.equal(await text(".vw-previewing b"), "v1");
      assert.equal(await app.run("!!document.querySelector('.vw-fresh')"), false);
    } finally {
      await app.run("(__pill.the().read = window.__slow, true)");
    }
    await press("Back to v3", ".vw-fellback");
    await app.until("!document.querySelector('.vw-previewing')", 10_000);
    await ready();
    assert.match(await doc(), /Third/);
  });

  test("a built-in View's newer version is offered on the live one alone: no Update in the bar or a phone's menu, nor Refresh, while an earlier one is looked at", async () => {
    // With data to refresh, on a machine that never connects: nothing runs.
    cmd(app.hub, "node.pair", { name: "Away for updates", public_key: `sha256:${"6f".repeat(32)}` });
    const node = rows(app.hub, "node").find((n) => n.name === "Away for updates").id;
    const actions = [{ name: "builds", script: "echo 1", dataset: "builds", target_node: node }];
    for (const word of ["First", "Second"]) publish({ slug: "built-in", title: "Built in", html: viewHtml("Built in", [["Word", word]]), actions });
    const { id, version, bundle_sha256 } = row("built-in");
    assert.equal(version, 2);
    // Only the hub makes a built-in View: given its lineage in the record's own file, then renamed so the app hears of it.
    const db = new DatabaseSync(join(app.hub, "record.db"));
    try {
      db.exec("PRAGMA busy_timeout = 10000");
      const origin = { template_id: "test.built_in", template_version: "1.0.0", base_sha256: bundle_sha256, state: "built_in" };
      assert.equal(Number(db.prepare("UPDATE r_sidebar_page SET body = json_set(body, '$.origin', json(?)) WHERE id = ?").run(J(origin), id).changes), 1);
    } finally {
      db.close();
    }
    cmd(app.hub, "sidebar_page.update_meta", { page: id, title: "Built-in" });
    assert.deepEqual([row("built-in").origin?.state, row("built-in").version], ["built_in", 2]);
    // The hub ships no newer one of it: its answer is given here.
    await app.run(`(() => { const p = __pill.the(); const was = p.read; window.__offers = was; p.read = (name, ...rest) => name === "view_offer.updates" ? Promise.resolve({ updates: [{ page: ${J(id)}, version: 2, from: "1.0.0", to: "1.0.1" }] }) : was.call(p, name, ...rest); return true; })()`);
    const size = (width, height, mobile) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
    const inBar = `[...document.querySelectorAll(".vw-screen .u-bar button")].filter((b) => b.textContent.trim() === "Update").length`;
    /** What is offered now: how many Updates in the bar, whether it has Refresh, and the menu's own lines of Update. */
    const offered = async () => {
      const bar = await app.run(inBar);
      const refresh = await has("Refresh", ".vw-screen .u-bar");
      await press("View actions");
      await app.until("document.querySelectorAll('[role=menuitem]').length > 3", 10_000);
      const menu = (await all("[role=menuitem]")).filter((l) => l.startsWith("Update"));
      await key("Escape");
      await app.until("!document.querySelector('[role=menuitem]')", 10_000);
      return { bar, refresh, menu };
    };
    try {
      for (const phone of [false, true]) {
        const what = phone ? "phone" : "desktop";
        const live = phone ? { bar: 0, refresh: true, menu: ["Update to 1.0.1"] } : { bar: 1, refresh: true, menu: [] };
        await size(...(phone ? [390, 844, true] : [1440, 900, false]));
        await go({ kind: "view", slug: "built-in" });
        await ready();
        assert.equal(await app.run("!!document.querySelector('.app.phn .vw-stage')"), phone);
        await held(`${what}: the live version is never offered its update`, async () => J(await offered()) === J(live));
        await openHistory();
        await look(1);
        assert.deepEqual(await offered(), { bar: 0, refresh: false, menu: [] }, `${what}: nothing to take or refresh while v1 is looked at`);
        await press("Back to v2", ".vw-fellback");
        await app.until("!document.querySelector('.vw-previewing')", 10_000);
        await ready();
        assert.deepEqual(await offered(), live, `${what}: offered again on the live version`);
      }
    } finally {
      await size(1440, 900, false);
      await app.run("(__pill.the().read = window.__offers, true)");
    }
    assert.equal(row("built-in").version, 2, "nothing taken");
  });

  test("what is typed and not saved is never lost to a look, and a version with Data sources has none", async () => {
    publish({ slug: "typed", title: "Typed", html: viewHtml("Typed", [["Word", "First"]]) });
    publish({ slug: "typed", title: "Typed", html: `<main class="u-page"><p>Typed</p></main><script>pill.ready(); pill.dirty(true);</script>` });
    await history("typed");
    await app.run("(document.querySelector('.vw-canvas > iframe').dataset.kept = 'yes', true)");
    await press("Preview v1", ".vw-history");
    await app.until("[...document.querySelectorAll('.u-toast-t')].some((t) => t.textContent.includes('not saved yet'))", 5000);
    assert.equal(await app.run("!document.querySelector('.vw-previewing') && document.querySelector('.vw-canvas > iframe')?.dataset.kept === 'yes'"), true, "the same frame, untouched");

    publish({ slug: "slotted", title: "Slotted", html: viewHtml("Slotted", [["Open", "4"]]), contracts: [{ slot: "tasks", contract: "work.items@1", mode: "read_only" }] });
    publish({ slug: "slotted", title: "Slotted", html: viewHtml("Slotted", [["Open", "5"]]), contracts: [] });
    publish({ slug: "slotted", title: "Slotted", html: viewHtml("Slotted", [["Open", "6"]]) });
    await history("slotted");
    assert.equal(await has("Preview v2", ".vw-history"), true);
    assert.equal(await has("Preview v1", ".vw-history"), false, "v1 declared Data sources");
    assert.equal(await has("Revert to v1", ".vw-history"), true);
    await key("Escape");
  });

  test("another View is reached from the open one's name, in the sidebar's order, with All views at the foot", async () => {
    await go({ kind: "view", slug: "release-board" });
    await ready();
    await press("Switch view", ".vw-screen");
    await app.until("document.querySelectorAll('[role=menu] .u-menu-l').length > 1", 5000);
    // Each row's own words, less the one a screen reader hears of the open one.
    const lines = await app.run("[...document.querySelectorAll('[role=menu] .u-menu-l')].map((n) => { const own = n.cloneNode(true); own.querySelectorAll('.u-sr').forEach((x) => x.remove()); return own.textContent.trim(); })");
    assert.equal(lines.at(-1), "All views");
    assert.ok(pinned().length > 7, "more pinned than the menu lists");
    const want = pinned().slice(0, 7);
    if (!want.includes("release-board")) want.splice(-1, 1, "release-board");
    assert.deepEqual(lines.slice(0, -1), want.map((s) => row(s).title));
    await press("Build times", "[role=menu]");
    await app.until("location.hash.endsWith('/view/build-times')", 10_000);
    await ready();
    // The frame is told nothing of the sidebar.
    assert.doesNotMatch(await doc(), /Release board|Pull requests/);
    // On an iPad's taller rows All views is still in sight, with nothing to scroll to.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 0, mobile: false });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    try {
      await go({ kind: "view", slug: "release-board" });
      await ready();
      await press("Switch view", ".vw-screen");
      await app.until("document.querySelectorAll('[role=menu] .u-menu-l').length === 8", 5000);
      await sleep(400);
      const m = await app.run("(() => { const box = document.querySelector('[role=menu]'); const last = [...box.querySelectorAll('[role=menuitem]')].at(-1); return { row: last.getBoundingClientRect().height, below: last.getBoundingClientRect().bottom - box.getBoundingClientRect().bottom, scrolls: box.scrollHeight - box.clientHeight }; })()");
      assert.ok(m.row >= 44 && m.below <= 0 && m.scrolls <= 1, J(m));
      await key("Escape");
    } finally {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    }
  });

  test("on a phone the way to another View stands right after the name, short or cut, either way round, clear of the bar's tools", async () => {
    // With Refresh in the bar beside View actions, on a machine that never connects: nothing runs.
    cmd(app.hub, "node.pair", { name: "Away for the bar", public_key: `sha256:${"7c".repeat(32)}` });
    const node = rows(app.hub, "node").find((n) => n.name === "Away for the bar").id;
    const actions = [{ name: "signups", script: "echo 1", dataset: "signups", target_node: node }];
    const LONG = "Weekly signups by channel, region and plan";
    const far = rows(app.hub, "project").find((p) => p.name === "Security report").id;
    const made = [];
    const put = (slug, title, project = w.project) => {
      // An agent's label is 24 characters at most: a longer name is one a person gave it, by Rename.
      const page = publish({ slug, title: title.slice(0, 7).trim(), html: viewHtml(title, [["Signups", "240"]]), actions }, project).id;
      made.push(page);
      if (title.length > 7) cmd(app.hub, "sidebar_page.update_meta", { page, title });
    };
    // Every distance along the line from where it starts: the left, or right to left the right.
    const measure = `(() => {
      const rtl = getComputedStyle(document.documentElement).direction === "rtl";
      const box = (e) => { const b = e.getBoundingClientRect(); return { start: rtl ? innerWidth - b.right : b.left, end: rtl ? innerWidth - b.left : b.right, mid: (b.top + b.bottom) / 2, width: b.width, height: b.height }; };
      const bar = document.querySelector(".vw-screen .u-bar");
      const name = bar.querySelector(".u-bar-t");
      const words = document.createRange();
      words.selectNodeContents(name);
      const ink = box(words), room = box(name);
      const way = bar.querySelector(".vw-switch");
      const at = way && box(way), glyph = way && box(way.querySelector("svg"));
      const tools = [...bar.querySelectorAll(".u-bar-tools > *")].map((e) => e.querySelector("svg") ?? e).map(box).filter((b) => b.width > 0);
      // How far a press on its middle lines reaches it: what is drawn over it takes its own.
      const reach = (dx, dy) => { const b = way.getBoundingClientRect(); let n = 0; for (let i = -30; i <= 30; i++) if (way.contains(document.elementFromPoint(b.left + b.width / 2 + dx * i, b.top + b.height / 2 + dy * i))) n++; return n; };
      const mid = way && way.getBoundingClientRect(), top = way && document.elementFromPoint(mid.left + mid.width / 2, mid.top + mid.height / 2);
      const nameEnd = Math.min(ink.end, room.end);
      return {
        phone: document.documentElement.dataset.uAt, trail: bar.dataset.trail ?? null, words: name.textContent,
        cut: name.scrollWidth > name.clientWidth, nameEnd, nameStart: room.start, trailEnd: box(bar.querySelector(".u-cr")).end,
        trailCut: [...bar.querySelectorAll(".u-cr-l")].filter((e) => e.scrollWidth > e.clientWidth).map((e) => e.textContent.trim()),
        gap: way && glyph.start - nameEnd, row: way && Math.abs(glyph.mid - ink.mid), box: way && [at.width, at.height], reach: way && [reach(1, 0), reach(0, 1)], over: way && !way.contains(top) ? (top?.getAttribute("class") ?? top?.tagName ?? "nothing") : null,
        tools: tools.length, clear: tools[0].start - (way ? glyph.end : nameEnd), last: tools.at(-1).end, wide: innerWidth,
        sideways: Math.max(document.documentElement.scrollWidth - document.documentElement.clientWidth, bar.scrollWidth - bar.clientWidth),
      };
    })()`;
    const open = async (slug, project = w.project) => {
      await go({ kind: "view", slug }, project);
      await ready();
      // An earlier test's toast, its time held while a menu was open, stands over a phone's bar until it goes.
      await app.until("!document.querySelector('.u-toast-item')", 10_000);
      await sleep(400);
      return app.run(measure);
    };
    /** Beside its name on one line, clear of the tools, with nothing past the page. */
    const beside = (m, what) => {
      assert.deepEqual([m.phone, m.trail, m.sideways], ["phone", "inline", 0], `${what}: ${J(m)}`);
      assert.ok(m.gap >= 2 && m.gap <= 12, `${what}: the way to another View is ${m.gap}px from the name: ${J(m)}`);
      assert.ok(m.row <= 3, `${what}: on the name's line: ${J(m)}`);
      assert.deepEqual(m.box, [44, 44], `${what}: a finger's target: ${J(m)}`);
      assert.ok(m.clear >= 8 && m.last <= m.wide, `${what}: clear of the bar's tools: ${J(m)}`);
      assert.ok(m.nameStart >= m.trailEnd - 1, `${what}: after its trail: ${J(m)}`);
    };
    /** A cut name's own end moves with its letters: the room is after the way to another View, never as much as before it. */
    const nearer = (m, what) => {
      assert.ok(m.clear >= 15.5, `${what}: ${m.clear}px before the bar's tools: ${J(m)}`);
      assert.ok(m.reach[0] >= 35, `${what}: ${m.reach[0]}px across is its own: ${J(m)}`);
    };
    try {
      put("bar-short", "Growth");
      put("bar-long", LONG);
      put("bar-far", LONG, far);
      put("bar-far-other", "Growth", far);
      put("bar-alone", "Growth", w.empty);
      await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      assert.equal(await app.run("matchMedia('(pointer: coarse)').matches"), true, "a finger");
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        const short = await open("bar-short");
        beside(short, `${dir}, a short name`);
        assert.deepEqual([short.words, short.cut, short.tools], ["Growth", false, 2], J(short));
        assert.ok(short.reach[0] >= 43 && short.reach[1] >= 43, `${dir}: all of its target is its own: ${J(short)}`);
        const long = await open("bar-long");
        beside(long, `${dir}, a long name`);
        nearer(long, `${dir}, a long name`);
        assert.deepEqual([long.words, long.cut, long.tools], [LONG, true, 2], J(long));
        const both = await open("bar-far", far);
        beside(both, `${dir}, a long name after a long trail`);
        nearer(both, `${dir}, a long name after a long trail`);
        assert.deepEqual([both.cut, both.trailCut], [true, ["Security report"]], `${dir}, both are cut: ${J(both)}`);
        // The sync's words stand before the tools: the name gives them the room.
        await app.run(`__pill.showSync({ phase: "history", initial: false, rows: 3460, totalRows: 10175 }).then(() => true)`);
        try {
          await app.until("(document.querySelector('.vw-screen .u-bar-tools > .sy-st')?.getBoundingClientRect().width ?? 0) > 0", 10_000);
          await sleep(300);
          const syncing = await app.run(measure);
          beside(syncing, `${dir}, a long name while it syncs`);
          nearer(syncing, `${dir}, a long name while it syncs`);
          assert.equal(syncing.tools, 3, J(syncing));
        } finally {
          await app.run("__pill.showSync(null).then(() => true)");
        }
        // The only View on its sidebar has no other to go to: the name alone, whole.
        const alone = await open("bar-alone", w.empty);
        assert.deepEqual([alone.gap, alone.cut, alone.sideways], [null, false, 0], `${dir}, a View alone: ${J(alone)}`);
      }
    } finally {
      await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
      for (const page of made) cmd(app.hub, "sidebar_page.delete", { page });
    }
  });

  test("on an iPad the way to another View stands as near the name as on a desktop: a 32px face in a finger's 44px, pressed, open and under a trackpad too", async () => {
    const measure = `(() => {
      const rtl = getComputedStyle(document.documentElement).direction === "rtl";
      const box = (e) => { const b = e.getBoundingClientRect(); return { start: rtl ? innerWidth - b.right : b.left, end: rtl ? innerWidth - b.left : b.right }; };
      const words = document.createRange();
      words.selectNodeContents(document.querySelector(".vw-screen .u-bar-t"));
      const way = document.querySelector(".vw-screen .vw-switch"), b = way.getBoundingClientRect(), css = getComputedStyle(way);
      const nameEnd = box(words).end;
      let reach = 0;
      for (let i = -30; i <= 30; i++) if (way.contains(document.elementFromPoint(b.left + b.width / 2 + i, b.top + b.height / 2))) reach++;
      return {
        frame: document.documentElement.dataset.uAt, x: b.left + b.width / 2, y: b.top + b.height / 2, open: way.getAttribute("aria-expanded") === "true",
        gap: box(way.querySelector("svg")).start - nameEnd, box: [b.width, b.height], face: [way.clientWidth, way.clientHeight], clear: box(way).start + way.clientLeft - nameEnd,
        clip: css.backgroundClip, edge: css.borderTopColor, filled: css.backgroundColor !== "rgba(0, 0, 0, 0)", shade: css.boxShadow, reach,
        opted: css.forcedColorAdjust, ring: css.outlineStyle === "none" ? "none" : [css.outlineWidth, css.outlineStyle, css.outlineColor, css.outlineOffset].join(" "),
      };
    })()`;
    const faced = (m, filled, what) => {
      assert.deepEqual([m.frame, m.box, m.face, m.clip, m.edge, m.filled, m.shade], ["desk", [44, 44], [32, 32], "padding-box", "rgba(0, 0, 0, 0)", filled, "none"], `${what}: ${J(m)}`);
      assert.ok(m.clear >= 2, `${what}: its face is clear of the name: ${J(m)}`);
    };
    // Pressed or under the pointer, held as the inspector holds it: by a node's id, good until the document is asked for again.
    const hold = async (nodeId, states) => {
      await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: states });
      await sleep(300);
    };
    // A trackpad beside the finger: Chrome emulates none, so the app's own rules for one are let in, then put back.
    const trackpad = (on, told = /any-hover: hover\) and \(any-pointer: fine/) => app.run(`(() => {
      const kept = (window.__trackpad ??= []);
      if (!${on}) { for (const [rule, was] of kept.splice(0)) rule.media.mediaText = was; return 0; }
      const walk = (rules) => { for (const rule of rules) {
        if (rule instanceof CSSMediaRule && ${told}.test(rule.media.mediaText)) { kept.push([rule, rule.media.mediaText]); rule.media.mediaText = "all"; }
        if (rule.cssRules) walk(rule.cssRules);
      } };
      for (const sheet of document.styleSheets) walk(sheet.cssRules);
      return kept.length;
    })()`);
    const WAY = ".vw-screen .vw-switch", TOOL = ".vw-screen .u-bar-tools .u-ib";
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 0, mobile: false });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("DOM.enable");
    await app.send("CSS.enable");
    try {
      assert.equal(await app.run("matchMedia('(pointer: coarse)').matches"), true, "a finger");
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await go({ kind: "view", slug: "release-board" });
        await ready();
        await app.until("!document.querySelector('.u-toast-item')", 10_000);
        await sleep(400);
        const rest = await app.run(measure);
        assert.ok(rest.gap >= 9 && rest.gap <= 13, `${dir}: on an iPad the way to another View is ${rest.gap}px from the name: ${J(rest)}`);
        faced(rest, false, `${dir}, at rest`);
        assert.ok(rest.reach >= 43, `${dir}: all of its target is its own: ${J(rest)}`);
        const { root } = await app.send("DOM.getDocument", { depth: 0 });
        const [way, tool] = await Promise.all([WAY, TOOL].map(async (selector) => (await app.send("DOM.querySelector", { nodeId: root.nodeId, selector })).nodeId));
        assert.ok(way && tool, `${dir}: the way and a tool of the bar`);
        await hold(way, ["active"]);
        faced(await app.run(measure), true, `${dir}, pressed`);
        await hold(way, []);
        // Under a trackpad: the kit's shade follows a button's whole box, so this one takes none; a bar's tool, whose face is its box, does.
        assert.ok((await trackpad(true)) >= 2, "the rules for a trackpad");
        await hold(tool, ["hover"]);
        assert.notEqual(await app.run(`getComputedStyle(document.querySelector(${J(TOOL)})).boxShadow`), "none", "a tool of the bar takes the shade");
        await hold(tool, []);
        await hold(way, ["hover"]);
        faced(await app.run(measure), true, `${dir}, under a trackpad`);
        await hold(way, []);
        await trackpad(false);
        // Open, by a finger.
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: rest.x, y: rest.y }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        await app.until("document.querySelectorAll('[role=menu] .u-menu-l').length > 1", 5000);
        await sleep(400);
        const open = await app.run(measure);
        assert.equal(open.open, true, `${dir}: ${J(open)}`);
        faced(open, true, `${dir}, open`);
        await key("Escape");
        await app.until("!document.querySelector('[role=menu]')", 5000);
        // In High Contrast its border stays clear, its circle has an edge once pointed at, pressed or open, and the keyboard's ring is 2px off that circle.
        await app.run("(document.activeElement?.blur(), true)");
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] });
        await sleep(300);
        assert.deepEqual(await app.run("['(forced-colors: active)', '(pointer: coarse)'].map((q) => matchMedia(q).matches)"), [true, true], "High Contrast, and a finger");
        const sys = await app.run(`(() => { const i = document.createElement("i"); i.style.forcedColorAdjust = "none"; document.body.append(i); const said = ["ButtonBorder", "CanvasText"].map((c) => ((i.style.color = c), getComputedStyle(i).color)); i.remove(); return said; })()`);
        const contrast = async (edged, ring, what) => {
          const m = await app.run(measure);
          assert.deepEqual([m.box, m.face, m.edge, m.opted, m.shade, m.ring], [[44, 44], [32, 32], "rgba(0, 0, 0, 0)", "none", `${edged ? sys[0] : "rgba(0, 0, 0, 0)"} 0px 0px 0px 1px inset`, ring ? `2px solid ${sys[1]} -4px` : "none"], `${dir}, High Contrast, ${what}: ${J(m)}`);
          assert.equal(m.gap, rest.gap, `${dir}, High Contrast, ${what}: nothing moves`);
        };
        await contrast(false, false, "at rest");
        await hold(way, ["active"]);
        await contrast(true, false, "pressed");
        await hold(way, ["focus", "focus-visible"]);
        await contrast(false, true, "the keyboard on it");
        await hold(way, []);
        assert.ok((await trackpad(true, /^\(any-hover: hover\)$/)) >= 1, "High Contrast's rules for a trackpad");
        await hold(way, ["hover"]);
        await contrast(true, false, "under a trackpad");
        await hold(way, []);
        await trackpad(false);
        await app.run(`(document.querySelector(${J(WAY)}).setAttribute("aria-expanded", "true"), true)`);
        await sleep(300);
        await contrast(true, false, "open");
        await app.run(`(document.querySelector(${J(WAY)}).setAttribute("aria-expanded", "false"), true)`);
        await app.send("Emulation.setEmulatedMedia", { features: [] });
      }
    } finally {
      await app.send("Emulation.setEmulatedMedia", { features: [] });
      await trackpad(false);
      await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    }
  });

  test("the age of a View's data, and a refresh that failed, are in its bar and in About; a phone says only what is wrong", async () => {
    const v = publish({ slug: "with-data", title: "With data", html: viewHtml("With data", [["A", "1"]]) });
    cmd(app.hub, "sidebar_page.dataset_put", { page: v.id, name: "builds", data: { n: 1 } });
    await go({ kind: "view", slug: "release-board" });
    await ready();
    await sleep(500);
    assert.equal(await app.run("!!document.querySelector('.vw-data')"), false, "nothing is said of a View that keeps no data");
    await go({ kind: "view", slug: "with-data" });
    await ready();
    await app.until("!!document.querySelector('.vw-data[data-state=fresh]')", 10_000);
    assert.match(await text(".vw-data"), /^Data/);
    const size = (width, height, mobile) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
    try {
      await size(390, 844, true);
      await app.until("!!document.querySelector('.app.phn .vw-stage')", 10_000);
      await sleep(400);
      assert.equal(await app.run("!!document.querySelector('.vw-data')"), false, "fresh data earns no line on a phone");
      cmd(app.hub, "sidebar_page.dataset_put", { page: v.id, name: "builds", error: "timed out" });
      await go({ kind: "view", slug: "with-data" });
      await app.until("!!document.querySelector('.vw-dataline .vw-data[data-state=failed]')", 15_000);
    } finally {
      await size(1440, 900, false);
    }
    await go({ kind: "view", slug: "with-data" });
    await app.until("!!document.querySelector('.vw-data[data-state=failed]')", 15_000);
    assert.match(await text(".vw-data"), /^Refresh failed ?Data /);
    await app.run("(document.querySelector('.vw-data').click(), true)");
    await app.until("!!document.querySelector('.vw-about ul[aria-label=Data] li')", 10_000);
    assert.match(await text(".vw-about ul[aria-label=Data] li"), /^builds ?Updated just now ?Refresh failed$/);
    await key("Escape");
  });

  test("a phone's line is for a refresh that failed alone, never one under way, out of date or not run yet", async () => {
    publish({ slug: "phone-data", title: "Phone data", html: viewHtml("Phone data", [["A", "1"]]) });
    const size = (width, height, mobile) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
    const set = (state) => [{ name: "builds", state, ...(state === "never-ran" ? {} : { last_good: { at: Date.now() - 3_600_000 } }) }];
    await withSets(async () => {
      try {
        for (const mobile of [false, true]) {
          await size(...(mobile ? [390, 844, true] : [1440, 900, false]));
          await say(set("fresh"));
          await go({ kind: "view", slug: "phone-data" });
          await ready();
          assert.equal(await app.run("!!document.querySelector('.app.phn .vw-stage')"), mobile);
          const top = () => app.run("document.querySelector('.vw-canvas').getBoundingClientRect().top");
          const still = await top();
          for (const state of ["refreshing", "stale", "never-ran"]) {
            await say(set(state));
            if (!mobile) {
              await app.until(`!!document.querySelector('.vw-data[data-state="${state}"]')`, 10_000);
              continue;
            }
            await asked();
            await sleep(200);
            assert.equal(await app.run("!!document.querySelector('.vw-dataline, .vw-data')"), false, state);
            assert.equal(await top(), still, `${state}: the View stays where it is`);
          }
          await say(set("failed"));
          await app.until(`!!document.querySelector('${mobile ? ".vw-dataline " : ""}.vw-data[data-state=failed]')`, 10_000);
        }
      } finally {
        await size(1440, 900, false);
      }
    });
  });

  test("data an earlier version filled and the live one does not is told of no more; an agent's is, though no action names it", async () => {
    // A machine that never connects: nothing runs, and the publish waits for none (the demo's own are too old to ask).
    cmd(app.hub, "node.pair", { name: "Away for data", public_key: `sha256:${"5e".repeat(32)}` });
    const node = rows(app.hub, "node").find((n) => n.name === "Away for data").id;
    const act = (name) => ({ name, script: "echo 1", dataset: name, target_node: node });
    const html = (word) => viewHtml("Renamed data", [["Word", word]]);
    const v = publish({ slug: "renamed-data", title: "Renamed data", html: html("One"), actions: [act("builds")] });
    assert.deepEqual(v.actions.map((a) => a.dataset), ["builds"]);
    cmd(app.hub, "sidebar_page.dataset_put", { page: v.id, name: "builds", error: "timed out" });
    await go({ kind: "view", slug: "renamed-data" });
    await ready();
    await app.until("!!document.querySelector('.vw-data[data-state=failed]')", 10_000);
    // v2 fills another. The hub keeps the old one, still failed; the bar lets it go as v2 is heard.
    publish({ slug: "renamed-data", title: "Renamed data", html: html("Two"), actions: [act("ci-builds")] });
    await app.until("!document.querySelector('.vw-data')", 10_000);
    // Neither filled nor read: named in About, never None.
    await about();
    assert.equal(await dataFact(), "ci-builds");
    await key("Escape");
    cmd(app.hub, "sidebar_page.dataset_put", { page: v.id, name: "ci-builds", data: { n: 1 } });
    cmd(app.hub, "sidebar_page.dataset_put", { page: v.id, name: "pushed", data: { n: 1 } });
    await go({ kind: "view", slug: "renamed-data" });
    await ready();
    await app.until("!!document.querySelector('.vw-data[data-state=fresh]')", 10_000);
    await about();
    assert.deepEqual((await all(".vw-about ul[aria-label=Data] .vw-ln")).sort(), ["ci-builds", "pushed"]);
    await key("Escape");
    // Not read (offline), then nothing kept yet, then filled: About names it, and the bar comes with no Refresh.
    await withSets(async () => {
      await say(null);
      await go({ kind: "view", slug: "renamed-data" });
      await ready();
      await asked();
      await about();
      assert.equal(await dataFact(), "ci-builds");
      await key("Escape");
      await say([]);
      await asked();
      await say([{ name: "ci-builds", state: "fresh", last_good: { at: Date.now() } }]);
      await app.until("!!document.querySelector('.vw-data[data-state=fresh]')", 10_000);
      // One that keeps none is asked once.
      await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
      await sleep(600);
      await say([]);
      await go({ kind: "view", slug: "release-board" });
      await ready();
      await sleep(1500);
      assert.equal(await app.run("window.__asked"), 1);
    });
  });

  test("an earlier version neither downloads nor leaves by itself, not even from the press that opened it; a press in it does both", async () => {
    const thread = rows(app.hub, "thread").find((x) => x.project === w.project).id;
    const old = `<main class="u-page"><button class="u-btn" id="csv">Export</button><button class="u-btn" id="open">Open</button></main><script>
      const said = [];
      const one = async (name, fn) => { let v; try { v = (await fn()) === false ? "refused" : "done"; } catch { v = "refused"; } said.push(name + " " + v); document.body.setAttribute("data-said", said.join(", ")); };
      const csv = () => pill.export.csv({ filename: "old.csv", rows: [["a", 1]] });
      const open = () => pill.open({ kind: "thread", id: ${J(thread)} });
      document.getElementById("csv").onclick = () => one("csv", csv);
      document.getElementById("open").onclick = () => one("open", open);
      pill.ready();
      (async () => { await one("csv", csv); await one("open", open); await one("copy", () => pill.clipboard.write("old")); })();
    </script>`;
    publish({ slug: "eager", title: "Eager", html: old });
    publish({ slug: "eager", title: "Eager", html: viewHtml("Eager", [["Now", "Live"]]) });
    const saved = mkdtempSync(join(tmpdir(), "views-ux-v2-"));
    await app.cdp("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: saved, eventsEnabled: true });
    try {
      await history("eager");
      const [hash, had] = [await app.run("location.hash"), app.downloads.length];
      const find = `[...document.querySelectorAll('.vw-history button')].find((b) => b.getAttribute("aria-label") === "Preview v1" || b.textContent.trim() === "Preview v1")`;
      await app.until(`!!${find}`, 5000);
      await sleep(400);
      await clickOn(find);
      assert.equal(await app.run("navigator.userActivation.isActive"), true, "the browser counts the press");
      await app.until("document.querySelector('.vw-previewing b')?.textContent === 'v1'", 10_000);
      await ready();
      await held("its code did not finish", async () => (await inFrame("document.body.getAttribute('data-said') ?? ''")).split(", ").length === 3);
      assert.equal(await inFrame("document.body.getAttribute('data-said')"), "csv refused, open refused, copy refused");
      await sleep(5500);
      assert.equal(app.downloads.length, had, "nothing downloaded");
      assert.equal(await app.run("location.hash"), hash, "still on the View");
      await clickOn("document.getElementById('csv')", true);
      await held("the press in it did not export", () => app.downloads.length === had + 1);
      assert.equal(app.downloads.at(-1).name, "old.csv");
      await clickOn("document.getElementById('open')", true);
      await app.until(`location.hash !== ${J(hash)} && !document.querySelector('.vw-previewing')`, 10_000);
    } finally {
      rmSync(saved, { recursive: true, force: true });
    }
  });

  test("New view offers six shapes and a blank start, each an unsent brief; an empty sidebar offers them in place", async () => {
    const threads = rows(app.hub, "thread").length;
    await go({ kind: "views" });
    await press("New view", ".vw-index");
    await app.until("!!document.querySelector('.vw-new .vw-start')", 10_000);
    assert.deepEqual(await all(".vw-new .vw-start .vw-ln"), ["Workbench", "Tracker", "Dashboard", "Board", "Calendar", "Table"]);
    await app.run("([...document.querySelectorAll('.vw-new .vw-start')].find((b) => b.textContent.includes('Board')).click(), true)");
    await app.until("document.querySelector('.brc .brk')?.textContent === 'New view'", 15_000);
    assert.match(await text(".brc"), /Make a new board/);
    assert.match(await text("body"), /Not sent/);
    await sleep(800);
    assert.equal(rows(app.hub, "thread").length, threads, "nothing is sent");
    if (w.empty) {
      await go({ kind: "views" }, w.empty);
      await app.until("document.querySelectorAll('.vw-first .vw-start').length === 6", 10_000);
      assert.equal(await has("Start blank", ".vw-first"), true);
    }
  });

  everywhere();
});

// ---- Left out: none of the four, and nothing asked for them

describe("a hub told to leave views_ux_v2 out", { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 }, () => {
  const stop = new AbortController();
  before(() => start({ PILL_HUB_FEATURES: "-views_ux_v2" }, stop.signal));
  after(async () => {
    await app?.close();
    stop.abort();
  });

  test("no switcher, no data age, no preview, no shapes; and no read of a View's datasets", async () => {
    assert.equal(await app.run("(__pill.the().status.features ?? []).includes('feat:views_ux_v2')"), false);
    cmd(app.hub, "sidebar_page.dataset_put", { page: row("open-bugs").id, name: "builds", data: { n: 1 } });
    cmd(app.hub, "sidebar_page.dataset_put", { page: row("open-bugs").id, name: "builds", error: "timed out" });
    await sentNow();
    await go({ kind: "view", slug: "open-bugs" });
    await ready();
    await sleep(1000);
    assert.equal(await app.run("!!document.querySelector('.vw-switch, .vw-data, .vw-dataline')"), false);
    const reads = (await sentNow()).filter(([n]) => n === "sidebar_page.read");
    assert.deepEqual(reads.filter(([, a]) => !a.html), [], "only a page's HTML is read");
    await openHistory();
    assert.equal(await has("Revert to v1", ".vw-history"), true);
    assert.equal(await app.run("[...document.querySelectorAll('.vw-history button')].some((b) => /^Preview/.test(b.textContent.trim()))"), false);
    await key("Escape");
    await press("View actions");
    await press("About this view", "[role=menu]");
    await app.until("!!document.querySelector('.vw-about')", 10_000);
    assert.equal(await app.run("!!document.querySelector('.vw-about ul[aria-label=Data]')"), false);
    await key("Escape");
    // New view is the plain brief at once.
    await go({ kind: "views" });
    await press("New view", ".vw-index");
    await app.until("document.querySelector('.brc .brk')?.textContent === 'New view'", 15_000);
    assert.equal(await app.run("!!document.querySelector('.vw-new, .vw-start')"), false);
    if (w.empty) {
      await go({ kind: "views" }, w.empty);
      await app.until("!!document.querySelector('.vw-index .u-empty')", 10_000);
      assert.match(await text(".vw-index .u-empty"), /Ask an agent for a tracker or a dashboard/);
      assert.equal(await app.run("!!document.querySelector('.vw-start')"), false);
      assert.equal(await has("New view", ".vw-index .u-empty"), true);
    }
  });

  everywhere();
});
