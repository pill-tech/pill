// Panes that scroll, and the grid rows they sit in. A scrolling `.main` sizes its implicit rows `max-content`
// (app.css), so a row whose item has a `min-height` never collapses to it under a long page (CSS Grid §11.5). Two
// screens that do not scroll as a whole keep their own rows:
// - the Assistant (`.main.asx`), whose pane never scrolls: its lists, a contact's details and the first-visit walkthrough
//   scroll inside the row left under its header, and never grow past the pane to be cut off;
// - the project page (`.main.dk`), whose composer sits in the last row: under a long outcome list its row is at least
//   the composer's height, so it draws below the list, never over its last rows, and the header holds its wrapped name.
// And Settings' two columns (the sidebar's list of areas, `.col.us-sidecol`, and the page's pane, `.main`) take the same
// `max-content` rows.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const must = (hub, name, args) => {
  const r = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  assert.ok(r.ok !== false && !r.error, `${name}: ${J(r).slice(0, 400)}`);
  return r;
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

// ------------------------------------------------------------------ the Assistant

/** The app at a size, the Assistant's stand-in rows in (`__pill.assistant.fixture`), on its Requests tab. */
async function assistant(app, { width, height, opts = {} }) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.assistant`, 30_000);
  await app.run(`__pill.assistant.fixture(${J(opts)})`);
  await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "requests" } })`);
}

/**
 * A pane with more in it than fits: a block as tall as a long list or a contact's whole thread is put at its end, and
 * the pane must scroll it, inside the Assistant's own bottom edge. Its box, its scroll and the pane's.
 */
const overfull = (sel) => `(() => {
  const p = document.querySelector(${J(sel)});
  if (!p) return null;
  if (!p.querySelector(':scope > .tall')) { const t = document.createElement('div'); t.className = 'tall'; t.style.cssText = 'height:2400px;flex:none'; p.append(t); }
  const m = document.querySelector('.main.asx').getBoundingClientRect();
  const r = p.getBoundingClientRect();
  return { scroll: p.scrollHeight, client: p.clientHeight, bottom: r.bottom, main: m.bottom, h: r.height };
})()`;
function scrolls(g, what) {
  assert.ok(g, `${what} drawn`);
  assert.ok(g.h > 40 && g.scroll > g.client + 1, `${what} scrolls what it holds: ${J(g)}`);
  assert.ok(g.bottom <= g.main + 0.5, `${what} ends inside the Assistant: ${J(g)}`);
}

test("the Assistant's lists and details scroll inside it on a wide screen (1440)", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await assistant(app, { width: 1440, height: 900 });
    await app.until(`!!document.querySelector('.asx .alp .ait') && !!document.querySelector('.asx .adp .adh')`, 15_000);
    await sleep(120);
    scrolls(await app.run(overfull(".asx .alp")), "the list");
    scrolls(await app.run(overfull(".asx .adp")), "the details");
    assert.equal(await app.run(`document.querySelector('.main.asx').scrollHeight <= document.querySelector('.main.asx').clientHeight + 0.5`), true, "the pane itself never overflows");
  } finally {
    await app.close();
  }
});

test("the Assistant's list, then what it opens, scroll inside it on a phone (390, touch)", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await assistant(app, { width: 390, height: 844 });
    await app.until(`!!document.querySelector('.asx .alp .ait')`, 15_000);
    await sleep(120);
    scrolls(await app.run(overfull(".asx .alp")), "the list");
    await app.run(`document.querySelector('.asx .alp .ait').click()`);
    await app.until(`!!document.querySelector('.asx .adp .adh')`, 15_000);
    await sleep(120);
    scrolls(await app.run(overfull(".asx .adp")), "the details");
  } finally {
    await app.close();
  }
});

// Beside capsules the welcome has no Pill Pal (168px and its gap on a phone), so it takes a shorter screen to outgrow.
test("the Assistant's first visit on a short phone (390x420): the walkthrough scrolls to its last button", async (t) => {
  const app = await openApp({ width: 390, height: 420, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await assistant(app, { width: 390, height: 420, opts: { firstTime: true, unnamed: true } });
    await app.until(`!!document.querySelector('.asx .awel h2')`, 15_000);
    await sleep(120);
    const g = await app.run(`(() => {
      const w = document.querySelector('.asx .awel'), m = document.querySelector('.main.asx').getBoundingClientRect();
      const last = [...w.querySelectorAll('button, a[href]')].at(-1);
      last.scrollIntoView({ block: 'end' });
      const r = w.getBoundingClientRect(), b = last.getBoundingClientRect();
      return { scroll: w.scrollHeight, client: w.clientHeight, bottom: r.bottom, wtop: r.top, main: m.bottom, last: { t: b.top, b: b.bottom, words: last.textContent.trim() } };
    })()`);
    assert.ok(g.scroll > g.client + 1, `the walkthrough scrolls: ${J(g)}`);
    assert.ok(g.bottom <= g.main + 0.5, `it ends inside the Assistant: ${J(g)}`);
    assert.ok(g.last.b <= g.bottom + 0.5 && g.last.t >= g.wtop - 0.5, `its last button scrolled into sight: ${J(g)}`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ the project page

const NAME = "A project with a long name that wraps onto a second line on a narrow screen, and a third on a phone sized one";

/** A project of 20 outcomes, so its page is taller than the window, under a long name. */
function many(app) {
  const base = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
  assert.ok(base, "the lean seed's outcome");
  const project = base.project;
  must(app.hub, "project.rename", { project, name: NAME });
  for (let i = 1; i <= 20; i++) must(app.hub, "outcome.create", { project, title: `Outcome ${i}: a name long enough to read like a real one` });
  return project;
}

/** The project page: does its overview scroll, does the header hold its name, and does the composer sit under it. */
const projectPage = `(() => {
  const m = document.querySelector('.main.dk > .pj-gl');
  const box = (e) => { const r = e.getBoundingClientRect(); return { t: r.top, b: r.bottom, h: r.height }; };
  const mh = document.querySelector('.main.dk > .mh');
  const list = document.querySelector('.main.dk > .pj-gl');
  const cmp = document.querySelector('.main.dk > .cmp');
  return {
    scrolls: m.scrollHeight > m.clientHeight + 0.5,
    mh: box(mh), h1: box(mh.querySelector('h1')), mhSpill: mh.scrollHeight > mh.clientHeight + 0.5,
    list: box(list), cmp: box(cmp),
    rows: document.querySelectorAll('.main.dk .gl-ro').length,
  };
})()`;

async function projectCheck(t, width, height) {
  const app = await openApp({ width, height, signal: t.signal });
  try {
    const project = many(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll('.main.dk .gl-ro').length >= 21 && !!document.querySelector('.main.dk > .cmp')`, 15_000);
    await sleep(120);
    const g = await app.run(projectPage);
    const at = `${width}x${height}`;
    assert.ok(g.scrolls, `the page is taller than the window: ${J(g)} ${at}`);
    assert.ok(g.h1.h >= 2 * 20 - 1, `the name wraps: ${J(g)} ${at}`);
    assert.ok(g.mh.b >= g.h1.b - 0.5 && !g.mhSpill, `the header holds its name: ${J(g)} ${at}`);
    assert.ok(g.list.t >= g.mh.b, `the list starts under the header: ${J(g)} ${at}`);
    assert.ok(g.cmp.t >= g.list.b - 0.5, `the composer sits under the list, never over it: ${J(g)} ${at}`);
    // Scrolled to the end, the composer is the last thing and the list's last row is clear of it.
    const end = await app.run(`(() => {
      const m = document.querySelector('.main.dk > .pj-gl'); m.scrollTop = m.scrollHeight;
      const last = [...document.querySelectorAll('.main.dk .gl-r')].at(-1).getBoundingClientRect();
      return { last: last.bottom, cmp: document.querySelector('.main.dk > .cmp').getBoundingClientRect().top };
    })()`);
    assert.ok(end.last <= end.cmp + 0.5, `the last row is clear of the composer: ${J(end)} ${at}`);
  } finally {
    await app.close();
  }
}

test("a project of 20 outcomes on a wide screen (1440): the composer under the list, the header round its name", (t) => projectCheck(t, 1440, 900));
test("a project of 20 outcomes on an iPad split view (768): the composer under the list, the header round its name", (t) => projectCheck(t, 768, 1024));

// ------------------------------------------------------------------ System Settings

test("Settings' two scrolling columns size their rows to their content", async (t) => {
  // The window is retired (UNIFIED_SPEC 7.12): on the desktop Settings' list of areas is the sidebar's body
  // (`.col.us-sidecol > .us-side`) and its page is the pane's (`.main > .us-page`), the two columns that scroll.
  // Tall enough that the list of areas (834 in Dec 2026) ends well above its column's end: a stretched row would show.
  const app = await openApp({ width: 1440, height: 1200, signal: t.signal });
  try {
    await app.run(`window.__pill.openSystem("Places")`);
    await app.until(`!!document.querySelector('.col.us-sidecol > .us-side') && document.querySelector('.main .us-page #us-t')?.textContent === 'Places'`, 15_000);
    assert.deepEqual(
      await app.run(`[[document.querySelector('.us-side').closest('.col'), 'us-sidecol'], [document.querySelector('.us-page').closest('.main'), 'us-main']].map(([e, c]) => [e.classList.contains(c), getComputedStyle(e).gridAutoRows, getComputedStyle(e).overflowY])`),
      [[true, "max-content", "auto"], [true, "max-content", "auto"]],
    );
    // Sized to its content, not stretched to the column: the list's box ends where its last row (and its padding) does.
    const side = await app.run(`(() => { const n = document.querySelector('.us-side'); const r = n.getBoundingClientRect(); const last = n.lastElementChild.getBoundingClientRect(); const pad = parseFloat(getComputedStyle(n).paddingBottom); const col = n.closest('.col').getBoundingClientRect(); return { height: r.height, content: last.bottom - r.top + pad, col: col.height }; })()`);
    assert.ok(Math.abs(side.height - side.content) <= 1, `the side list is its content's height: ${J(side)}`);
    assert.ok(side.content < side.col, `the list leaves room under it in the column, so a stretched row would show: ${J(side)}`);
  } finally {
    await app.close();
  }
});
