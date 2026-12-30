// The phone's own Inbox (MobileInbox.tsx) in a real browser against a real hub: the pane takes no padding of its own
// (the bar on the gutter, rows 358 wide at 390, tabs edge to edge, nothing between it and the Dock), every row's time on
// one edge, the tabs switch by press and by key, a member with no asks and some notices lands on Notices and comes back
// to it, an Inbox that loaded empty stays on Asks when a notice comes later, a notice's whole row opens it while its Dismiss only dismisses and its file's line opens Notice Focus, Back from
// an ask puts the keyboard on its row, a tick that just moved refuses a press after the window crossed 600px, and a
// notice whose heading opens with a year keeps it in its row and its sheet's head, which draws no block (#28340). Its bar
// holds History's clock alone, each tab's own action at the tabs' end; and Inbox history's own tabs, search and filters,
// what stands while its list is read, and its tools as its page narrows and widens.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openApp, openAppWithRoom } from "./browser.mjs";
import { reloadCold } from "./cold-device.mjs";
import { HUB, cmd, rows, seedDeliverables } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { createLatencyProxy } from "./latency-proxy.mjs";

const J = JSON.stringify;
// The demo's hub is told to offer Inbox History by name (`features.ts`), so it is there at whatever stage it is, beside any
// hub settings given (the same walk where no answer changes on its row: "inbox_history,-inbox_row_chooser").
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "inbox_history", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
const PHONE = { width: 390, height: 844, deviceScaleFactor: 0, mobile: true };
// PILL_SHOTS=<folder>: the newest-first Inbox's pictures, Dark and Light, at each surface (UI Quality Gate L2).
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

/** A project of its own, a thread in it, and what the thread raised or posted. */
function project(hub, name) {
  const p = made(cmd(hub, "project.create", { name })) ?? rows(hub, "project").find((x) => x.name === name)?.id;
  assert.ok(p, `${name} made`);
  const title = `${name} thread`;
  const t = made(cmd(hub, "thread.create", { project: p, title, harness: "claude-code" })) ?? rows(hub, "thread").find((x) => x.title === title)?.id;
  assert.ok(t, `${title} made`);
  return { p, t };
}
function approve(hub, thread, title) {
  cmd(hub, "ask.raise", { title, context: "The worker needs a restart before the demo; approving restarts it once.", parts: [{ kind: "approve", action: title, does: "One service, briefly.", where: "staging", undo: "Start it again." }] }, thread);
  const a = rows(hub, "ask").find((x) => x.title === title);
  assert.ok(a, `${title} raised`);
  return a.id;
}
/** A notice the thread posts; with no project, it takes the thread's (as `notice_post` does with a thread alone). */
function notice(hub, project, thread, text, key) {
  cmd(hub, "notice.post", { ...(project ? { project } : {}), thread, text, key }, thread);
  // Found by its words: a notice's row does not carry the key it was posted with.
  const n = rows(hub, "notice").find((x) => x.text === text);
  assert.ok(n, `${key} posted`);
  return n.id;
}
const askState = (hub, id) => rows(hub, "ask").find((a) => a.id === id)?.state;

/** A press with the mouse at a point, as a member's. */
async function clickAt(app, [x, y]) {
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
}
/** Where an element's middle is, brought into view first: null when it is not there. */
const centre = (el) => `(() => { const e = ${el}; if (!e) return null; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`;
const go = (app, p, screen = { kind: "needs" }) => app.run(`(window.__pill.go({ project: ${J(p)}, screen: ${J(screen)} }), true)`);

test("the phone's Inbox: the pane on the screen's gutters, times on one edge, tabs by press and by key", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Mobile pane");
    approve(app.hub, t, "Restart the pane worker");
    cmd(app.hub, "ask.raise", { title: "Name the pane release", context: "The release needs a name before the notes go out.", parts: [{ id: "name", kind: "text", question: "What do we call it?" }] }, t);
    notice(app.hub, p, t, "Pane notice", "pane-1");
    await go(app, p);
    await app.until(`!!document.querySelector('.main.mbi .mbi-r[data-ask-id] .mbi-tick') && document.querySelectorAll('.main.mbi .mbi-r[data-ask-id]').length >= 2`, 20_000);
    step("no padding of its own; the bar's title on the gutter; rows 358 wide; tabs edge to edge; the Dock right under it");
    const box = await app.run(`(() => {
      const main = document.querySelector('.main.mbi'), s = getComputedStyle(main), r = (e) => e.getBoundingClientRect();
      const dock = document.querySelector('.u-dock');
      return {
        pad: [s.paddingTop, s.paddingRight, s.paddingBottom, s.paddingLeft],
        title: Math.round(r(main.querySelector('h1')).left),
        rows: [...main.querySelectorAll('.mbi-r')].map((l) => Math.round(r(l).width)),
        rowLeft: Math.round(r(main.querySelector('.mbi-r')).left),
        tabs: [Math.round(r(main.querySelector('.mbi-tabs')).left), Math.round(r(main.querySelector('.mbi-tabs')).right)],
        vw: document.documentElement.clientWidth,
        gap: dock ? Math.round(r(dock).top - r(main).bottom) : null,
        times: [...main.querySelectorAll('.mbi-r .mbi-at')].map((e) => Math.round(r(e).right)),
        // An ask's row less its lines: line 1's measured box holds its 14px top, so what is left is the 4 + 12 of rhythm
        // under it (16), and nothing more (an answer changed from the row is a 24px pill in a button of its own, counted as
        // the line it draws); what its answer does takes its own lines, 4 over them and 4 under.
        slack: [...main.querySelectorAll('.mbi-r[data-ask-id]')].map((l) => { const h = (e) => (e ? r(e).height : 0), three = l.querySelector('.mbi-face > .mbi-3'); return Math.round(h(l) - h(l.querySelector('.mbi-m')) - h(l.querySelector('.mbi-face > .mbi-t')) - (three && h(three) ? h(three) + 4 : 0) - (l.querySelector(':scope > .mbi-chw') ? 24 + 4 : 0) - (l.querySelector('.mbi-face > .mbi-gist') ? h(l.querySelector('.mbi-face > .mbi-gist')) + 8 : 0)); }),
        heights: [...main.querySelectorAll('.mbi-r[data-ask-id]')].map((l) => Math.round(r(l).height)),
        // Between a ticked ask's words and its tick's box: the 8px column gap and the tick's own 4px.
        tickGap: [...main.querySelectorAll('.mbi-r.tk[data-ask-id]')].map((l) => Math.round(r(l.querySelector(':scope > .mbi-tick')).left - r(l.querySelector(':scope > .mbi-face')).right)),
      };
    })()`);
    assert.deepEqual(box.pad, ["0px", "0px", "0px", "0px"], J(box));
    assert.ok(box.rows.every((w) => Math.abs(w - (box.vw - 32)) <= 1) && box.rowLeft === 16, `rows run gutter to gutter: ${J(box)}`);
    assert.deepEqual(box.tabs, [0, box.vw], `the tabs' rule runs edge to edge: ${J(box)}`);
    assert.ok(Math.max(...box.times) - Math.min(...box.times) <= 1, `every row's time on one edge, tick or none: ${J(box)}`);
    // Compact rows (Visual P2, #18676): no band between line 1 and the title, none under the answer. A one-line title
    // with its answer stands 94px, as at Step 1, and what that answer does adds its lines (18px each) and 8px.
    assert.ok(box.slack.every((x) => x <= 18), `an ask's row holds its lines and 16px of rhythm, no more: ${J(box)}`);
    assert.ok(box.heights.every((h) => h <= 122), `one-line asks stand at most 122px, what the answer does (one line here) among them: ${J(box)}`);
    assert.ok(box.tickGap.length >= 1 && box.tickGap.every((g) => g >= 12), `a title keeps 8px of air beside its tick (and the tick's 4px): ${J(box)}`);

    step("at Home, a root screen: the bar's title and the Dock where Usage (another root screen) has them");
    const rootBox = `(() => { const main = document.querySelector('.main'), dock = document.querySelector('.u-dock'), r = (e) => e.getBoundingClientRect(); return { title: Math.round(r(main.querySelector('h1')).left), gap: dock ? Math.round(r(dock).top - r(main).bottom) : null }; })()`;
    // A root (#62368): no Back, opened from outside (an address of its own) or with screens opened before it this session.
    await app.run(`(location.hash = "#/inbox", true)`);
    await app.until(`!!document.querySelector('.main.mbi h1') && !document.querySelector('.main.mbi .u-cr-it[data-parent]>.u-cr-a')`, 10_000);
    const inbox = await app.run(rootBox);
    await go(app, p, { kind: "none" });
    await go(app, null);
    await app.until(`location.hash === '#/inbox' && !!document.querySelector('.main.mbi h1')`, 10_000);
    assert.equal(await app.run(`!!document.querySelector('.main.mbi .u-cr-it[data-parent]>.u-cr-a')`), false);
    await go(app, null, { kind: "usage" });
    await app.until(`!!document.querySelector('.main.uu-host h1')`, 10_000);
    const usage = await app.run(rootBox);
    assert.ok(Math.abs(inbox.title - 16) <= 1 && Math.abs(inbox.title - usage.title) <= 1, `the bar's title on the 16px gutter, as Usage's: ${J({ inbox, usage })}`);
    assert.ok(inbox.gap !== null && Math.abs(inbox.gap - usage.gap) <= 1, `no more room over the Dock than Usage leaves: ${J({ inbox, usage })}`);
    await go(app, p);
    await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 10_000);

    step("in a project, a root too: the name and its scope from the start, History's clock alone at the end; the tab's own action on the tabs' line");
    const HEAD = `(() => {
      const main = document.querySelector('.main.mbi'), r = (e) => { const b = e.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, w: b.width, h: b.height }; };
      const h1 = main.querySelector('h1'), range = document.createRange(); range.selectNodeContents(h1);
      const act = main.querySelector('.mbi-tabs > .u-btn'), list = main.querySelector('.mbi-tabs > [role=tablist]');
      return {
        vw: innerWidth, beside: !!main.querySelector('.u-bar-end'), name: r(range), scope: r(main.querySelector('.isp-pill')), tools: [...main.querySelectorAll('.u-bar-tools > *')].filter((e) => e.getClientRects().length).map((e) => e.getAttribute('aria-label')),
        clock: r(main.querySelector('.mbi-hist')), roles: [...list.children].map((c) => c.getAttribute('role')), list: r(list), tabs: r(main.querySelector('.mbi-tabs')),
        act: act ? { words: act.textContent.trim(), ...r(act), end: r(act.querySelector('span')).r } : null,
      };
    })()`;
    for (const [w, h] of [[390, 844], [375, 667]]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: true });
      for (const [tab, words] of [["asks", "Quick review"], ["notices", "Clear all"]]) {
        await app.run(`(document.querySelector('#mbi-tab-${tab}').click(), true)`);
        await app.until(`innerWidth === ${w} && document.querySelector('.main.mbi .mbi-tabs > .u-btn')?.textContent.trim() === ${J(words)}`, 5_000);
        const head = await app.run(HEAD);
        assert.ok(head.beside && head.scope.l >= head.name.r + 4 && head.scope.r <= head.clock.l, `the scope between the name and the clock: ${J(head)}`);
        assert.deepEqual(head.tools, ["Inbox history"], "the bar holds the clock alone");
        assert.ok(head.clock.w >= 44 && head.clock.h >= 44, `a finger's clock: ${J(head)}`);
        assert.deepEqual(head.roles, ["tab", "tab"], "a tab list of tabs alone");
        assert.ok(head.act.w >= 44 && head.act.h >= 44 && head.act.l >= head.list.r + 8, `its own 44px, clear of the tabs: ${J(head)}`);
        assert.ok(head.act.t >= head.tabs.t - 1 && head.act.b <= head.tabs.b + 1, `on the tabs' line: ${J(head)}`);
        assert.ok(Math.abs(head.act.end - (head.vw - 16)) <= 1, `its last letter on the gutter: ${J(head)}`);
      }
    }
    await app.send("Emulation.setDeviceMetricsOverride", PHONE);
    await app.run(`(document.querySelector('#mbi-tab-asks').click(), true)`);

    step("with no History press (a hub that does not offer it), the bar stands as it did: its height and the name");
    // Taken out and put back in one go, so the page never draws without it.
    const bars = await app.run(`(() => {
      const bar = document.querySelector('.main.mbi .u-bar'), clock = bar.querySelector('.mbi-hist'), at = clock.parentNode, next = clock.nextSibling;
      const now = () => { const g = document.createRange(); g.selectNodeContents(bar.querySelector('h1')); const n = g.getBoundingClientRect(); return [bar.getBoundingClientRect().height, n.left, n.right, n.top].map(Math.round); };
      const withIt = now(); clock.remove(); const without = now(); at.insertBefore(clock, next);
      return { withIt, without, back: bar.contains(clock) };
    })()`);
    assert.deepEqual(bars.without, bars.withIt, J(bars));
    assert.equal(bars.back, true);

    step("tabs: a press, then the arrow keys");
    await app.run(`(document.querySelector('#mbi-tab-notices').click(), true)`);
    await app.until(`document.querySelector('#mbi-tab-notices').getAttribute('aria-selected') === 'true' && !!document.querySelector('#mbi-panel-notices li.mbi-no')`, 5_000);
    assert.equal(await app.run(`document.querySelector('#mbi-tab-notices').getAttribute('aria-label')`), "Notices, 1");
    await app.run(`(document.querySelector('#mbi-tab-notices').focus(), document.querySelector('#mbi-tab-notices').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true })), true)`);
    await app.until(`document.querySelector('#mbi-tab-asks').getAttribute('aria-selected') === 'true' && document.activeElement?.id === 'mbi-tab-asks' && !!document.querySelector('#mbi-panel-asks')`, 5_000);
  } finally {
    await app.close();
  }
});

test("Inbox history: tabs by key, the phone's filters in a sheet, one line for what is on, the list from its top, kept over Back; a hub without the read", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Ledger pane");
    for (let i = 1; i <= 14; i++) notice(app.hub, p, t, `Ledger notice ${i}`, `ledger-${i}`);
    const open = approve(app.hub, t, "Restart the ledger worker");
    const history = { kind: "needs", history: true };
    const rowsN = `document.querySelectorAll('.main.ih .ih-row').length`;
    const picked = `document.querySelector('.main.ih [role=tab][aria-selected=true]')?.textContent.trim()`;
    const key = (sel, k) => app.run(`(document.querySelector(${J(sel)}).dispatchEvent(new KeyboardEvent('keydown', { key: ${J(k)}, bubbles: true, cancelable: true })), true)`);
    const choose = (sel, v) => app.run(`(() => { const s = document.querySelector(${J(sel)}); s.value = ${J(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await go(app, p);
    await app.until(`!!document.querySelector('.main.mbi .mbi-hist')`, 20_000);
    await app.run(`(document.querySelector('.main.mbi .mbi-hist').click(), true)`);
    await app.until(`location.hash.endsWith('/inbox/history') && ${rowsN} === 15`, 20_000);

    step("the phone at rest: a 44px search painted whole, one Filter press, no filter shown, nothing sideways");
    const rest = await app.run(`(() => {
      const main = document.querySelector('.main.ih'), r = (e) => e.getBoundingClientRect(), find = main.querySelector('.ih-search'), cs = getComputedStyle(find);
      return { painted: r(find).height - parseFloat(cs.borderTopWidth) - parseFloat(cs.borderBottomWidth), left: r(find).left, tab: (() => { const g = document.createRange(); g.selectNodeContents(main.querySelector('.ih-tab')); return Math.round(g.getBoundingClientRect().left); })(), tabW: Math.min(...[...main.querySelectorAll('.ih-tab')].map((e) => r(e).width)), title: r(main.querySelector('.ih-title')).left, tabH: r(main.querySelector('.ih-tab')).height,
        filter: [r(main.querySelector('.ih-fb')).width, r(main.querySelector('.ih-fb')).height], selects: main.querySelectorAll('select').length, on: !!main.querySelector('.ih-on'),
        fills: [...new Set([...main.querySelectorAll('.ih-status')].map((e) => getComputedStyle(e).backgroundColor))], wide: document.scrollingElement.scrollWidth - innerWidth };
    })()`);
    assert.equal(rest.painted, 44, J(rest));
    assert.ok(rest.left === 16 && rest.tab === 16 && rest.title === 16, `tabs, search and rows on one edge: ${J(rest)}`);
    assert.ok(rest.tabH >= 44 && rest.tabW >= 44 && rest.filter.every((x) => x >= 44), J(rest));
    assert.ok(rest.selects === 0 && !rest.on, `no filter on the page itself: ${J(rest)}`);
    assert.deepEqual(rest.fills, ["rgba(0, 0, 0, 0)"], "a status is a plain word");
    assert.ok(rest.wide <= 0, J(rest));

    step("scrolled, the tabs and the search stay; another tab starts at its top");
    const top0 = await app.run(`document.querySelector('.main.ih .ih-search').getBoundingClientRect().top`);
    await app.run(`(() => { const s = document.querySelector('.main.ih .ih-scroll'); s.scrollTop = 300; return s.scrollTop; })()`).then((y) => assert.ok(y > 100, `the list scrolls: ${y}`));
    assert.equal(await app.run(`document.querySelector('.main.ih .ih-search').getBoundingClientRect().top`), top0);
    await app.run(`(document.querySelector('#ih-tab-all').focus(), true)`);
    await key("#ih-tab-all", "End");
    await app.until(`${picked} === 'Notices' && document.activeElement?.id === 'ih-tab-notices' && ${rowsN} === 14 && document.querySelector('.main.ih .ih-scroll').scrollTop === 0`, 10_000);
    await key("#ih-tab-notices", "ArrowLeft");
    await app.until(`${picked} === 'Asks' && document.activeElement?.id === 'ih-tab-asks' && ${rowsN} === 1`, 10_000);
    await key("#ih-tab-asks", "Home");
    await app.until(`${picked} === 'All' && ${rowsN} === 15`, 10_000);

    step("Filter: its sheet, a status picked, the slash key left alone under it, Done");
    await app.run(`(document.querySelector('.main.ih .ih-fb').click(), true)`);
    await app.until(`!!document.querySelector('.ih-sheet select[aria-label="Status"]')`, 5_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.ih-sheet select')].map((s) => s.getAttribute('aria-label'))`), ["Status", "When"], "a project's own list picks no project");
    assert.ok(await app.run(`[...document.querySelectorAll('.ih-sheet select')].every((s) => s.getBoundingClientRect().height >= 44)`), "44px rows");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    await app.until(`matchMedia('(pointer: coarse)').matches`, 5_000);
    const rowsOf = await app.run(`[...document.querySelectorAll('.ih-sheet .ih-f')].map((f) => { const r = f.getBoundingClientRect(), s = f.querySelector('select').getBoundingClientRect(), v = f.querySelector('.sel-v').getBoundingClientRect(), i = f.querySelector('.ic').getBoundingClientRect(); return { covers: s.left <= r.left && s.right >= r.right && s.height >= 44, end: Math.round(i.right - r.right), words: getComputedStyle(f.querySelector('.sel-v')).textAlign }; })`);
    assert.ok(rowsOf.every((r) => r.covers && r.end === 0 && r.words === "end"), `under a finger the whole row is the press, its value at its end: ${J(rowsOf)}`);
    await app.send("Emulation.setEmulatedMedia", { features: [] });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.until(`!matchMedia('(pointer: coarse)').matches`, 5_000);
    await key("body", "/");
    assert.equal(await app.run(`document.activeElement?.closest('.ih-search') === null`), true, "the slash key does not reach under the sheet");
    // A choice keeps the tab and the search: only the filters are the sheet's.
    await choose('.ih-sheet select[aria-label="Status"]', "answered");
    await app.until(`!!document.querySelector('.main.ih .u-empty')`, 10_000);
    await choose('.ih-sheet select[aria-label="Status"]', "open");
    await app.until(`${rowsN} === 15`, 10_000);
    await choose('.ih-sheet select[aria-label="When"]', "7d");
    await app.run(`([...document.querySelectorAll('.ih-sheet button')].find((b) => b.textContent.trim() === 'Done').click(), true)`);
    await app.until(`!document.querySelector('.ih-sheet select') && document.querySelector('.main.ih .ih-on-w')?.textContent === 'Open \u00b7 Last 7 days'`, 5_000);
    assert.equal(await app.run(`document.querySelector('.main.ih .ih-fb').getAttribute('aria-label')`), "Filter, 2 on");

    step("an ask opened and Back: the filters as they were; Clear takes them off and keeps the keyboard on the page");
    await app.run(`(document.querySelector('.main.ih .ih-row[data-entry=${J(open)}]').click(), true)`);
    await app.until(`location.hash.includes(${J(open)})`, 10_000);
    await app.run(`(history.back(), true)`);
    await app.until(`location.hash.endsWith('/inbox/history') && document.querySelector('.main.ih .ih-on-w')?.textContent === 'Open \u00b7 Last 7 days'`, 10_000);
    await app.run(`(() => { const b = document.querySelector('.main.ih .ih-on .ih-clear'); b.focus(); b.click(); return true; })()`);
    await app.until(`!document.querySelector('.main.ih .ih-on') && document.activeElement?.id === 'ih-tab-all' && ${rowsN} === 15`, 10_000);

    step("the desktop: the filters beside the search on one line, no fill at rest");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await go(app, null, history);
    await app.until(`document.querySelectorAll('.main.ih .ih-filters select').length === 3 && ${rowsN} > 0`, 10_000);
    const desk = await app.run(`(() => { const mid = (e) => { const b = e.getBoundingClientRect(); return Math.round(b.top + b.height / 2); }; const s = [...document.querySelectorAll('.main.ih .ih-filters select')], f = document.querySelector('.main.ih .ih-search'); return { search: f.getBoundingClientRect().height, mids: [f, ...s].map(mid), fills: s.map((x) => getComputedStyle(x).backgroundColor) }; })()`);
    assert.equal(desk.search, 40, J(desk));
    assert.ok(Math.max(...desk.mids) - Math.min(...desk.mids) <= 1, `one line: ${J(desk)}`);
    assert.ok(desk.fills.every((x) => x === "rgba(0, 0, 0, 0)"), `words, not pills: ${J(desk)}`);

    step("Alt+Left on a tab is the app's Back, never the tab before; a modifier's arrow is left to the browser");
    await app.run(`(document.querySelector('#ih-tab-asks').click(), true)`);
    await app.until(`${picked} === 'Asks'`, 5_000);
    const pressed = (mod) => app.run(`(() => { const b = document.querySelector('#ih-tab-asks'); b.focus(); const e = new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true, ${mod}: true }); b.dispatchEvent(e); return { taken: e.defaultPrevented, tab: ${picked} ?? null }; })()`);
    for (const mod of ["metaKey", "ctrlKey"]) assert.deepEqual(await pressed(mod), { taken: false, tab: "Asks" }, mod);
    const at = await app.run(`location.hash`);
    await pressed("altKey");
    await app.until(`location.hash !== ${J(at)}`, 5_000);
    await go(app, null, history);
    await app.until(`${picked} === 'Asks' && ${rowsN} > 0`, 10_000);

    step("a hub without the read: plain words and Try again, which reads once it can");
    await app.run(`(() => { const e = window.__pill.the(), own = e.read; window.__ihOwn = own; e.read = (n, ...a) => (n === 'inbox.history' ? Promise.reject(new Error('\`inbox.history\` is not one of the reads')) : own.call(e, n, ...a)); return true; })()`);
    await app.run(`(document.querySelector('#ih-tab-notices').click(), true)`);
    await app.until(`document.querySelector('.main.ih .u-fail p')?.textContent === 'Update your hub to view Inbox history'`, 10_000);
    await app.run(`(() => { const e = window.__pill.the(); e.read = window.__ihOwn; document.querySelector('.main.ih .u-fail button').click(); return true; })()`);
    await app.until(`!document.querySelector('.main.ih .u-fail') && ${rowsN} > 0`, 10_000);
  } finally {
    await app.close();
  }
});

test("Inbox history between two reads: an empty tab says nothing of the next one, and the line of what is on goes with its list", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Slow ledger");
    for (let i = 1; i <= 5; i++) notice(app.hub, p, t, `Slow notice ${i}`, `slow-${i}`);
    const rowsN = `document.querySelectorAll('.main.ih .ih-row').length`;
    // The page's read held until let go: what stands meanwhile is what a slow line shows.
    const hold = () => app.run(`(() => { const e = window.__pill.the(), own = (window.__ihOwn ??= e.read), gate = new Promise((r) => (window.__ihGo = r)); e.read = (n, ...a) => (n === 'inbox.history' ? gate.then(() => own.call(e, n, ...a)) : own.call(e, n, ...a)); return true; })()`);
    const letGo = () => app.run(`(() => { window.__pill.the().read = window.__ihOwn; window.__ihGo(); return true; })()`);
    const seen = () => app.run(`(() => { const m = document.querySelector('.main.ih'), r = (e) => (e ? Math.round(e.getBoundingClientRect().top) : null); return { empty: m.querySelector('.u-empty h2')?.textContent ?? null, bars: !!m.querySelector('.u-sk'), count: m.querySelector('.ih-n').textContent.trim(), rows: m.querySelectorAll('.ih-row').length, focus: document.activeElement?.id ?? '', line: !!m.querySelector('.ih-on'), words: m.querySelector('.ih-on-w')?.textContent ?? null, list: r(m.querySelector('.ih-scroll')) }; })()`);
    const press = (q) => app.run(`(document.querySelector(${J(q)}).click(), true)`);
    const status = async (v) => {
      await press(".main.ih .ih-fb");
      await app.until(`!!document.querySelector('.ih-sheet select[aria-label="Status"]')`, 5_000);
      await app.run(`(() => { const s = document.querySelector('.ih-sheet select[aria-label="Status"]'); s.value = ${J(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      await app.run(`([...document.querySelectorAll('.ih-sheet button')].find((b) => b.textContent.trim() === 'Done').click(), true)`);
      await app.until(`!document.querySelector('.ih-sheet')`, 5_000);
    };
    await go(app, p, { kind: "needs", history: true });
    await app.until(`${rowsN} === 5`, 20_000);

    step("from an empty Asks to Notices: bars and no count, never No notices yet nor 0 results");
    await press("#ih-tab-asks");
    await app.until(`document.querySelector('.main.ih .u-empty h2')?.textContent === 'No asks yet'`, 10_000);
    assert.equal((await seen()).count, "0 results");
    await hold();
    await press("#ih-tab-notices");
    await sleep(200);
    let s = await seen();
    assert.deepEqual([s.empty, s.bars, s.count, s.rows], [null, true, "", 0], J(s));
    await letGo();
    await app.until(`${rowsN} === 5 && document.querySelector('.main.ih .ih-n').textContent.trim() === '5 results'`, 10_000);

    step("Clear filters on No matches: bars, the keyboard on the tab, never No notices yet");
    await status("dismissed");
    await app.until(`document.querySelector('.main.ih .u-empty h2')?.textContent === 'No matches'`, 10_000);
    await hold();
    await app.run(`(() => { const b = document.querySelector('.main.ih .u-empty button'); b.focus(); b.click(); return true; })()`);
    await sleep(200);
    s = await seen();
    assert.deepEqual([s.empty, s.bars, s.count, s.focus], [null, true, "", "ih-tab-notices"], J(s));
    await letGo();
    await app.until(`${rowsN} === 5`, 10_000);

    step("a search that finds nothing, typed further, holds its words: no bars between two pauses");
    const type = (q) => app.run(`(() => { const i = document.querySelector('.main.ih .ih-search input'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(q)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await type("zep");
    await app.until(`document.querySelector('.main.ih .u-empty h2')?.textContent === 'No matches'`, 10_000);
    await hold();
    await type("zeppelin");
    await sleep(400);
    s = await seen();
    assert.deepEqual([s.empty, s.bars, s.count], ["No matches", false, "0 results"], J(s));
    await letGo();
    await press(".main.ih .u-search-x");
    await app.until(`${rowsN} === 5`, 10_000);

    step("the line of what is on comes and goes with the list it is about: the rows never move on their own");
    const rest = (await seen()).list;
    await hold();
    await status("open");
    s = await seen();
    assert.deepEqual([s.line, s.list], [false, rest], `not before its list: ${J(s)}`);
    await letGo();
    await app.until(`document.querySelector('.main.ih .ih-on-w')?.textContent === 'Active'`, 10_000);
    const under = (await seen()).list;
    assert.ok(under > rest, J({ under, rest }));
    await hold();
    await app.run(`(() => { const b = document.querySelector('.main.ih .ih-on .ih-clear'); b.focus(); b.click(); return true; })()`);
    await sleep(200);
    s = await seen();
    assert.deepEqual([s.words, s.list, s.rows, s.focus], [null, under, 5, "ih-tab-notices"], `the words gone at once, the rows still: ${J(s)}`);
    await letGo();
    await app.until(`!document.querySelector('.main.ih .ih-on')`, 10_000);
    assert.equal((await seen()).list, rest);
  } finally {
    await app.close();
  }
});

test("Inbox history by its page's width: a narrow one keeps one line of tools and a filter sheet; widened, the sheet goes for good", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const { t, p } = project(app.hub, "Narrow ledger");
    for (let i = 1; i <= 4; i++) notice(app.hub, p, t, `Narrow notice ${i}`, `narrow-${i}`);
    approve(app.hub, t, "Restart the narrow worker");
    const size = (width) => app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 0, mobile: false });
    const look = () => app.run(`(() => { const m = document.querySelector('.main.ih'), b = (e) => e.getBoundingClientRect(), up = (e) => e.getClientRects().length > 0; const c = [...m.querySelectorAll('.ih-search, .ih-filters select, .ih-filters .ih-clear, .ih-fb')].filter(up); return { page: m.clientWidth, search: [Math.round(b(m.querySelector('.ih-search')).width), Math.round(b(m.querySelector('.ih-search')).height)], mids: [...new Set(c.map((e) => Math.round(b(e).top + b(e).height / 2)))], selects: m.querySelectorAll('.ih-filters select').length, press: m.querySelectorAll('.ih-fb').length, past: Math.round(Math.max(...c.map((e) => b(e).right)) - b(m).right), wide: document.scrollingElement.scrollWidth - innerWidth }; })()`);
    await go(app, null, { kind: "needs", history: true });
    await app.until(`document.querySelectorAll('.main.ih .ih-row').length > 0 && document.querySelectorAll('.main.ih .ih-filters select').length === 3`, 20_000);

    step("every filter on and the page as narrow as a wide one gets: still one line, the search still to be read");
    const choose = (label, v) => app.run(`(() => { const s = [...document.querySelectorAll('.ih-filters select, .ih-sheet select')].find((x) => x.getAttribute('aria-label') === ${J(label)}); s.value = ${J(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await choose("Status", "open");
    await choose("Project", p);
    await choose("When", "30d");
    await app.until(`!!document.querySelector('.main.ih .ih-filters .ih-clear') && document.querySelectorAll('.main.ih .ih-row').length === 5`, 10_000);
    // The window that leaves the page `w` wide: the sidebar takes its share, which may turn with the window.
    let win = 1440;
    const pageAt = async (w) => {
      for (let i = 0; i < 5; i++) {
        const now = (await look()).page;
        if (now === w) return;
        win += w - now;
        await size(win);
        await sleep(300);
      }
      throw new Error(`no window leaves the page ${w} wide: ${J(await look())} at ${win}`);
    };
    await pageAt(640);
    await app.until(`!!document.querySelector('.main.ih .ih-filters')`, 5_000);
    let at = await look();
    assert.ok(at.mids.length === 1 && at.selects === 3 && at.search[0] >= 176 && at.past <= 0 && at.wide <= 0, `one line at 640: ${J(at)}`);

    step("a pixel under: the search and one Filter press on the same line, the words of what is on under it");
    await pageAt(639);
    await app.until(`!!document.querySelector('.main.ih .ih-fb')`, 5_000);
    at = await look();
    assert.ok(at.mids.length === 1 && at.selects === 0 && at.press === 1 && at.search[0] >= 480 && at.past <= 0, `one line at 639: ${J(at)}`);
    assert.match(await app.run(`document.querySelector('.main.ih .ih-on-w').textContent`), / \u00b7 Narrow ledger \u00b7 Last 30 days$/);

    step("its filters in the sheet, each value ending on the sheet's own edge, tinted for the keyboard; widened, the sheet goes and the slash key works");
    await app.run(`(document.querySelector('.main.ih .ih-fb').click(), true)`);
    await app.until(`document.querySelectorAll('.ih-sheet select').length === 3`, 5_000);
    const ends = await app.run(`[...document.querySelectorAll('.ih-sheet .ih-f')].map((f) => Math.round(f.querySelector('.ic').getBoundingClientRect().right - f.getBoundingClientRect().right))`);
    assert.deepEqual(ends, [0, 0, 0], "one edge");
    // Tab from Close to the first value: a keyboard's focus, tinted as the mouse's is.
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await app.until(`document.activeElement?.matches('.ih-sheet select')`, 5_000);
    const fills = await app.run(`[...document.querySelectorAll('.ih-sheet select')].map((s) => getComputedStyle(s).backgroundColor)`);
    assert.ok(fills[0] !== "rgba(0, 0, 0, 0)" && fills.slice(1).every((x) => x === "rgba(0, 0, 0, 0)"), `the one the keyboard is on: ${J(fills)}`);
    const narrowed = win;
    await size(1440);
    await app.until(`!document.querySelector('.ih-sheet') && document.querySelectorAll('.main.ih .ih-filters select').length === 3`, 5_000);
    await sleep(300);
    await app.run(`(document.activeElement?.blur?.(), document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '/', bubbles: true, cancelable: true })), true)`);
    assert.equal(await app.run(`!!document.activeElement?.closest('.ih-search')`), true, "the slash key takes the search");
    await size(narrowed);
    await app.until(`!!document.querySelector('.main.ih .ih-fb')`, 5_000);
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.ih-sheet')`), false, "narrowed again, the sheet does not come back by itself");
  } finally {
    await app.close();
  }
});

test("no asks and some notices: the Inbox lands on Notices once they load, and Back from a notice comes back to it", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Mobile notices only");
    // Posted with the thread alone: their project is the thread's, read a step after the notices load (P2-A, #18710).
    const n1 = notice(app.hub, null, t, "## Backups finished\n\nAll three machines.", "only-1");
    notice(app.hub, null, t, "The nightly build is green.", "only-2");
    await go(app, p);
    await app.until(`document.querySelector('.main.mbi #mbi-tab-notices')?.getAttribute('aria-selected') === 'true' && document.querySelectorAll('.main.mbi li.mbi-no').length === 2`, 20_000).catch(async (e) => {
      const at = await app.run(`({ hash: location.hash, selected: document.querySelector('.main.mbi [role=tab][aria-selected=true]')?.id ?? null, tabs: [...document.querySelectorAll('.main.mbi [role=tab]')].map((t) => t.getAttribute('aria-label')), rows: document.querySelectorAll('.main.mbi li.mbi-no').length, nil: document.querySelector('.main.mbi .mbi-nil')?.textContent ?? null })`).catch((x) => String(x));
      throw new Error(`${e.message}\n${J(at)}\nnotices: ${J(rows(app.hub, "notice").filter((n) => n.from?.thread === t).map((n) => ({ project: n.project ?? null, from: n.from })))}`);
    });
    assert.equal(await app.run(`document.querySelector('#mbi-tab-asks .mbi-tab-n').textContent`), "0");
    step("a notice opened on its own screen; an ask arrives meanwhile; Back");
    await go(app, p, { kind: "needs", notice: n1 });
    await app.until(`location.hash.includes('/notice/') && !document.querySelector('.main.mbi')`, 10_000);
    // With an ask waiting, a fresh landing would pick Asks: Notices after Back is the tab kept, not landed on again.
    approve(app.hub, t, "Restart the notices-only worker");
    await sleep(800);
    await app.run(`(history.back(), true)`);
    await app.until(`!!document.querySelector('.main.mbi') && document.querySelector('#mbi-tab-asks .mbi-tab-n')?.textContent === '1'`, 10_000);
    await sleep(500);
    assert.equal(await app.run(`document.querySelector('#mbi-tab-notices').getAttribute('aria-selected')`), "true", "Back restored the Notices tab");
  } finally {
    await app.close();
  }
});

test("the last access request granted, and Notices opened before the hub says so: that tab stays where it was scrolled, and All clear is at the top of Asks", async (t) => {
  const app = await openAppWithRoom({ width: 390, height: 844, signal: t.signal });
  let proxy;
  try {
    const { p, t } = project(app.hub, "Mobile cleared");
    for (let i = 1; i <= 20; i++) notice(app.hub, p, t, `Cleared notice ${i}\n\nKept for later.`, `cleared-${i}`);
    const studio = rows(app.hub, "node").find((n) => /studio/i.test(String(n.name))) ?? rows(app.hub, "node")[0];
    cmd(app.hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
    cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard" });
    assert.deepEqual(signInSeeded(HUB, app.hub).refused, [], "the profile is signed in");
    // The stand-in agent asks for GitHub (demo/run.mjs).
    cmd(app.hub, "thread.send", { thread: t, text: "show me integrations" });
    const asked = () => rows(app.hub, "integration_access_request").find((r) => r.thread === t)?.id;
    for (const end = Date.now() + 90_000; !asked() && Date.now() < end; ) await sleep(300);
    const id = asked();
    assert.ok(id, "an access request came");

    proxy = await createLatencyProxy(app.port);
    await app.send("Page.navigate", { url: `http://127.0.0.1:${proxy.port}/` });
    await app.until(`location.port === ${J(String(proxy.port))} && typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 60_000);
    await go(app, p);
    const count = `document.querySelector('#mbi-tab-asks .mbi-tab-n')?.textContent`;
    const list = `document.querySelector('.main.mbi .mbi-scroll')`;
    const tick = `document.querySelector('.main.mbi li[data-request-id="${id}"] > .mbi-tick')`;
    await app.until(`!!document.querySelector('#mbi-tab-asks')`, 20_000);
    await app.run(`(document.querySelector('#mbi-tab-asks').click(), true)`);
    await app.until(`!!${tick} && ${count} === '1'`, 20_000);
    await app.until(`__pillFocus.pressCounts('row:${id}', performance.now())`, 10_000);

    step("granted, its answer slow; Notices opened and scrolled meanwhile");
    const GRANT = "integration.resolve_access_request";
    proxy.hold(GRANT, { delayMs: 6_000 });
    await clickAt(app, await app.run(centre(tick)));
    const sent = await proxy.seen(GRANT);
    await app.run(`(document.querySelector('#mbi-tab-notices').click(), true)`);
    await app.until(`(document.querySelector('#mbi-panel-notices .mbi-more')?.click(), ${list}.scrollHeight - ${list}.clientHeight > 400)`, 5_000);
    const top = await app.run(`(${list}.scrollTop = 300, ${list}.scrollTop)`);
    assert.equal(top, 300);
    assert.deepEqual([await app.run(count), sent.forwardedAt ?? null], ["0", null], "scrolled before the hub has said so, the request counted as gone at the press");

    await app.until(`${count} === '0'`, 15_000);
    await sleep(500);
    assert.deepEqual(await app.run(`[document.querySelector('#mbi-tab-notices').getAttribute('aria-selected'), ${list}.scrollTop]`), ["true", top], "Notices stays where it was scrolled");

    step("Asks shown: All clear, at its top");
    await app.run(`(document.querySelector('#mbi-tab-asks').click(), true)`);
    await app.until(`!!document.querySelector('#mbi-panel-asks .aclr')`, 5_000);
    const at = await app.run(`(() => { const s = ${list}, c = document.querySelector('.aclr').getBoundingClientRect(), v = s.getBoundingClientRect(); return { top: s.scrollTop, clear: [Math.round(c.top), Math.round(c.bottom)], view: [Math.round(v.top), Math.round(v.bottom)] }; })()`);
    assert.ok(at.top === 0 && at.clear[0] >= at.view[0] && at.clear[1] <= at.view[1], `All clear in view on Asks: ${J(at)}`);
  } finally {
    await proxy?.close().catch(() => {});
    await app.close();
  }
});

test("an Inbox that loaded empty stays on Asks: a notice that comes later is counted on its tab, never moves the member", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Mobile empty then notice");
    await go(app, p);
    await app.until(`!!document.querySelector('.main.mbi .mbi-nil') && document.querySelector('#mbi-tab-asks')?.getAttribute('aria-selected') === 'true'`, 20_000);
    // Past the 1.5s a poster may hold the first look up plus the 0.6s an empty Inbox settles (`EMPTY_SETTLE_MS`), with
    // margin: the Inbox has loaded and been counted empty. Bounded below this wait in mobile-inbox.test.mjs.
    await sleep(3_000);
    step("a notice arrives (its project its thread's, counted a step later)");
    notice(app.hub, null, t, "Backups finished.", "late-1");
    await app.until(`document.querySelector('#mbi-tab-notices .mbi-tab-n')?.textContent === '1'`, 10_000);
    await sleep(800);
    assert.equal(await app.run(`document.querySelector('#mbi-tab-asks').getAttribute('aria-selected')`), "true", "still on Asks");
    step("a fresh look lands afresh: nothing was kept for the scope, so Notices, where the notice waits");
    await go(app, null, { kind: "usage" });
    await app.until(`!document.querySelector('.main.mbi')`, 10_000);
    await go(app, p);
    await app.until(`document.querySelector('.main.mbi #mbi-tab-notices')?.getAttribute('aria-selected') === 'true'`, 10_000);
  } finally {
    await app.close();
  }
});

test("a cold working-set device: a quiet project's older notice comes in the Inbox's first page, and the Inbox lands on Notices for it", async (t) => {
  // Nothing seeded: the demo's own world goes on by itself after it opens, and a notice of its posted late would be one more
  // than the 100 counted here.
  const app = await openApp({ bare: true, width: 390, height: 844, signal: t.signal });
  try {
    cmd(app.hub, "harness.add", { name: "claude-code", version: "1" });
    await go(app, null, { kind: "usage" });
    // Posted by threads (the Inbox lists a thread's or a routine's notices): the busy project's thread comes with the
    // working set (the poster of a notice it holds), so the Inbox would count what it holds the moment it loads.
    const { p, t: quiet } = project(app.hub, "Quiet notices");
    const { p: q, t: busy } = project(app.hub, "Busy notices");
    step("the quiet project's notice first, then more than a working set's 100 in another project");
    const old = notice(app.hub, p, quiet, "Quarterly export finished.", "quiet-1");
    const BUSY = 105;
    for (let i = 0; i < BUSY; i++) cmd(app.hub, "notice.post", { project: q, thread: busy, text: `Busy export ${String(i + 1).padStart(3, "0")} is ready`, key: `busy-${i}` }, busy);
    // Every notice read: the working set holds the newest 100 alone, none as unread since the last look.
    const seen = await app.run(`window.__pill.the().send('member.seen', { list: 'needs_you', rev: 9007199254740991 }).answer.then((a) => a.ok)`);
    assert.equal(seen, true, "the Inbox's mark moved past every notice");
    step("the device starts cold: its copy let go, so the hub sends the working set");
    await reloadCold(app);
    await app.until(`!!window.__pill?.the?.().status?.caughtUp && window.__pill.the().workingSetActive === true`, 30_000);
    const held = await app.run(`new Promise((done) => { let keys = []; const stop = window.__pill.the().watchList({ kind: 'notice', order: [{ field: 'at', desc: true }] }, (k) => (keys = k)); setTimeout(() => { stop(); done(keys); }, 1500); })`);
    assert.ok(held.length === 100 && !held.includes(old), `the working set holds the newest 100, never the quiet notice: ${J({ held: held.length, old: held.includes(old) })}`);
    step("the quiet project's Inbox: its first page brings the notice, and the Inbox lands on Notices");
    await go(app, p);
    await app.until(`document.querySelector('.main.mbi #mbi-tab-notices')?.getAttribute('aria-selected') === 'true' && !!document.querySelector(${J(`.main.mbi li.mbi-no[data-notice-id="${old}"]`)})`, 20_000).catch(async (e) => {
      const at = await app.run(`({ hash: location.hash, selected: document.querySelector('.main.mbi [role=tab][aria-selected=true]')?.id ?? null, tabs: [...document.querySelectorAll('.main.mbi [role=tab]')].map((t) => t.getAttribute('aria-label')), rows: document.querySelectorAll('.main.mbi li.mbi-no').length, nil: document.querySelector('.main.mbi .mbi-nil')?.textContent ?? null })`).catch((x) => String(x));
      throw new Error(`${e.message}\n${J(at)}`);
    });
    assert.equal(await app.run(`document.querySelector('.main.mbi .mbi-nil')?.textContent ?? null`), null, "never \"No open asks\"");
    assert.equal(await app.run(`document.querySelector('#mbi-tab-notices .mbi-tab-n')?.textContent`), "1");
    assert.equal(await app.run(`document.querySelector('#mbi-tab-asks .mbi-tab-n')?.textContent`), "0");
  } finally {
    await app.close();
  }
});

test("a notice whose heading opens with a year keeps it: its row and its sheet's head say \"2026. Year in review\", the head draws no list, quote or heading (#28340)", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Heading year notices");
    const n = notice(app.hub, p, t, "## 2026. Year in review [#1](https://example.com/pr/1)\n\nEvery shard migrated.", "year-1");
    await go(app, p);
    // On its Notices tab by a press: where a look lands is the landing tests' (this one is the head's words).
    await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
    await app.run(`(document.querySelector('#mbi-tab-notices').click(), true)`);
    const row = `document.querySelector(${J(`.main.mbi li.mbi-no[data-notice-id="${n}"]`)})`;
    await app.until(`!!${row}`, 20_000);
    // The row's title (an unread one ends ", new" for a screen reader).
    assert.match(await app.run(`${row}.querySelector('.mbi-t').textContent.trim()`), /^2026\. Year in review #1(, new)?$/);
    await clickAt(app, await app.run(centre(`${row}.querySelector('.mbi-t')`)));
    const sheetHead = `document.querySelector('.u-sheet.mbi-sheet .u-sheet-h')`;
    await app.until(`!!${sheetHead}?.querySelector('a[href="https://example.com/pr/1"]')`, 5_000);
    // The head's own markdown (the sheet's title wraps it in its dialog heading): inline words, never a block.
    const md = `${sheetHead}.querySelector('.mbi-tw:not(.plain)')`;
    const head = await app.run(`({ words: ${sheetHead}.textContent.trim(), md: !!${md}, blocks: ${md}?.querySelectorAll('ol, ul, li, blockquote, input, h1, h2, h3, h4, h5, h6').length ?? -1 })`);
    assert.deepEqual(head, { words: "2026. Year in review #1", md: true, blocks: 0 }, J(head));
    // The body opens after the title line: its words are not said again.
    assert.equal(await app.run(`document.querySelector('.u-sheet.mbi-sheet .u-sheet-b .mbi-words')?.textContent.includes('Year in review') ?? null`), false);
  } finally {
    await app.close();
  }
});

test("a notice's whole row opens it; its Dismiss only dismisses; its file's line opens Notice Focus", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const w = seedDeliverables(app.hub);
    const plain = notice(app.hub, w.project, w.thread, "**Dinner** is booked\n\nTable for four at eight.", "row-plain");
    const other = notice(app.hub, w.project, w.thread, "Backups finished.", "row-other");
    const LONG = "The migration of every nightly export to the new cold-storage bucket in the second region finished overnight without a single failure across all shards";
    const long = notice(app.hub, w.project, w.thread, `${LONG}\n\nNothing else to do.`, "row-long");
    const linked = notice(app.hub, w.project, w.thread, "PR ready: [#4821](https://example.com/pr/4821)\n\nReview it before noon.", "row-link");
    const LONG_LINKED = "Wrote the summary of every nightly export to [summary.md](https://example.com/s.md) with the failures listed by machine and region overnight, all shards";
    const longLinked = notice(app.hub, w.project, w.thread, `${LONG_LINKED}\n\nNothing else.`, "row-long-link");
    const listed = notice(app.hub, w.project, w.thread, "- Fixed [#12](https://example.com/pr/12)\n\nShipped.", "row-list");
    await go(app, w.project);
    await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
    await app.run(`(document.querySelector('#mbi-tab-notices').click(), true)`);
    const row = (id) => `document.querySelector(${J(`.main.mbi li.mbi-no[data-notice-id="${id}"]`)})`;
    // Every notice shown (a list shows five, then "Show N more").
    await app.until(`(document.querySelector('.main.mbi .mbi-more')?.click(), !!${row(plain)} && !!${row(other)} && !!${row(long)} && !!${row(linked)} && !!${row(longLinked)} && !!${row(listed)} && !!document.querySelector(${J(`.main.mbi li.mbi-no[data-notice-id="${w.notice}"] > .mbi-att`)}))`, 20_000);
    const sheetHead = `document.querySelector('.u-sheet.mbi-sheet .u-sheet-h')`;
    const sheetBody = `document.querySelector('.u-sheet.mbi-sheet .u-sheet-b')`;
    const closeSheet = async () => {
      await app.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
      await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 5_000);
      await sleep(300);
    };
    step("a long first line: cut once in the head with \"…\", the rest in the body, never the whole line twice");
    await clickAt(app, await app.run(centre(`${row(long)}.querySelector('.mbi-t')`)));
    await app.until(`${sheetHead}?.textContent.includes('The migration of every nightly export')`, 5_000);
    await app.until(`(${sheetBody}?.textContent ?? '').includes('Nothing else to do.')`, 5_000);
    // The body's words (under the sheet's who and when line).
    const said = await app.run(`({ head: ${sheetHead}.textContent.trim(), body: ${sheetBody}.querySelector('.mbi-words').textContent.trim() })`);
    assert.ok(said.head.endsWith("…"), J(said));
    assert.ok(!said.body.includes(LONG) && said.body.startsWith("…") && !said.body.includes("The migration of every nightly export"), `the long line is said once: ${J(said)}`);
    await closeSheet();
    step("a first line with a link: the link opens from the sheet's head");
    await clickAt(app, await app.run(centre(`${row(linked)}.querySelector('.mbi-t')`)));
    const link = `${sheetHead}?.querySelector('a[href="https://example.com/pr/4821"]')`;
    await app.until(`!!${link}`, 5_000);
    // Measured once the sheet has risen (its slide-in moves the head under the probe).
    await app.run(`Promise.race([Promise.all(document.getAnimations().map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
    await sleep(200);
    const hit = await app.run(`(() => { const a = ${link}; const r = a.getBoundingClientRect(); const e = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { at: !!e && a.contains(e), body: ${sheetBody}.querySelector('.mbi-words')?.textContent.includes('#4821') ?? false, met: e ? e.tagName.toLowerCase() + '.' + String(e.className).slice(0, 60) : null, box: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)] }; })()`);
    assert.deepEqual({ at: hit.at, body: hit.body }, { at: true, body: false }, `the link is what a press on it meets, and it is not said again in the body: ${J(hit)}`);
    await closeSheet();
    step("a long first line with a link, cut past it: the link opens from the head, and the body goes on from the cut");
    await clickAt(app, await app.run(centre(`${row(longLinked)}.querySelector('.mbi-t')`)));
    await app.until(`!!${sheetHead}?.querySelector('a[href="https://example.com/s.md"]') && (${sheetBody}?.textContent ?? '').includes('Nothing else.')`, 5_000);
    const cut = await app.run(`({ head: ${sheetHead}.textContent.trim(), body: ${sheetBody}.querySelector('.mbi-words').textContent.trim(), links: ${sheetBody}.querySelectorAll('.mbi-words a[href="https://example.com/s.md"]').length })`);
    assert.ok(cut.head.endsWith("…") && cut.body.startsWith("…shards") && !cut.body.includes("Wrote the summary") && cut.links === 0, `the long linked line is said once: ${J(cut)}`);
    await closeSheet();
    step("a first line that is a list item: the head draws its words and link, never a list");
    await clickAt(app, await app.run(centre(`${row(listed)}.querySelector('.mbi-t')`)));
    await app.until(`!!${sheetHead}?.querySelector('a[href="https://example.com/pr/12"]')`, 5_000);
    assert.equal(await app.run(`${sheetHead}.querySelectorAll('ul, ol, li, blockquote, code').length`), 0, "no block drawn in the head");
    await closeSheet();
    step("a press on line 1's words (who, when) opens the plain notice's sheet");
    await clickAt(app, await app.run(centre(`${row(plain)}.querySelector('.mbi-who')`)));
    await app.until(`document.querySelector('.u-sheet.mbi-sheet .u-sheet-h')?.textContent.includes('Dinner is booked')`, 5_000);
    assert.equal(await app.run(`document.querySelector('.u-sheet.mbi-sheet .u-sheet-b').textContent.includes('Dinner is booked')`), false, "the title is said once");
    await closeSheet();
    step("Dismiss dismisses, and opens nothing");
    await clickAt(app, await app.run(centre(`${row(other)}.querySelector('.mbi-dx')`)));
    await app.until(`!${row(other)}`, 5_000);
    await sleep(500);
    assert.equal(await app.run(`!!document.querySelector('.u-sheet.mbi-sheet')`), false, "no sheet opened under Dismiss");
    step("the file's line takes the press itself and opens its notice in Notice Focus");
    const pill = `document.querySelector(${J(`.main.mbi li.mbi-no[data-notice-id="${w.notice}"] > .mbi-att`)})`;
    const pillAt = await app.run(centre(pill));
    assert.equal(await app.run(`(() => { const e = document.elementFromPoint(${pillAt[0]}, ${pillAt[1]}); return !!e && !!e.closest('.mbi-att'); })()`), true, "the pill, not the row's button, takes the press");
    await clickAt(app, pillAt);
    await app.until(`location.hash.endsWith(${J(`/notice/${encodeURIComponent(w.notice)}`)})`, 10_000);
    assert.equal(await app.run(`!!document.querySelector('.u-sheet.mbi-sheet')`), false, "no plain sheet opened");
  } finally {
    await app.close();
  }
});

test("Back from an ask puts the keyboard on its row; J, K and A do nothing on the phone", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Mobile back focus");
    const a = approve(app.hub, t, "Restart the focus worker");
    const b = approve(app.hub, t, "Restart the focus queue");
    await go(app, p);
    const face = `document.querySelector(${J(`.main.mbi li[data-ask-id="${a}"] > .ar`)})`;
    await app.until(`!!${face}`, 20_000);
    step("A on the phone answers nothing");
    await app.run(`(${face}.focus(), true)`);
    for (const key of ["j", "a", "k", "a", "j", "j", "a"]) await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: ${J(key)}, bubbles: true })), true)`);
    await sleep(1000);
    assert.deepEqual([askState(app.hub, a), askState(app.hub, b)], ["open", "open"], "no key answered either ask");
    step("open the ask from its row, then up to the Inbox by its trail");
    await clickAt(app, await app.run(centre(face)));
    await app.until(`!!document.querySelector(${J(`.main.akv[data-ask="${a}"]`)})`, 10_000);
    await app.run(`(document.querySelector('.main.akv .u-cr-it[data-parent]>.u-cr-a').click(), true)`);
    await app.until(`document.activeElement === ${face}`, 10_000);
  } finally {
    await app.close();
  }
});

test("a tick that just moved refuses a press, after the window crossed 600px three times; once still, it answers", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const { p, t } = project(app.hub, "Mobile crossing");
    const x = approve(app.hub, t, "Restart the crossing worker");
    const y = approve(app.hub, t, "Restart the crossing queue");
    await go(app, p);
    step("the desktop's list first, then the window narrows to a phone's");
    await app.until(`!!document.querySelector(${J(`.main.akn .akrl > li[data-ask-id="${x}"]`)}) && !document.querySelector('.main.mbi')`, 20_000);
    const tick = (id) => `document.querySelector(${J(`.main.mbi li[data-ask-id="${id}"] > .mbi-tick`)})`;
    // Phone, desktop, phone: the watch follows every crossing, not only the first.
    await app.send("Emulation.setDeviceMetricsOverride", PHONE);
    await app.until(`!!${tick(x)} && !!${tick(y)}`, 20_000);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`!!document.querySelector(${J(`.main.akn .akrl > li[data-ask-id="${x}"]`)}) && !document.querySelector('.main.mbi')`, 20_000);
    await app.send("Emulation.setDeviceMetricsOverride", PHONE);
    await app.until(`!!${tick(x)} && !!${tick(y)}`, 20_000);
    await sleep(800);
    // The row on top goes; the one under it moves up into its place.
    const ids = await app.run(`[...document.querySelectorAll('.main.mbi li[data-ask-id]')].map((l) => l.dataset.askId).filter((id) => ${J([x, y])}.includes(id))`);
    const [top, under] = ids;
    assert.ok(top && under, J(ids));
    const was = await app.run(`${tick(under)}.getBoundingClientRect().top`);
    cmd(app.hub, "ask.withdraw", { ask: top, note: "Done by hand." });
    // As soon as it has moved: a press where it now stands.
    const at = await app.run(`new Promise((done) => { const end = performance.now() + 10000; const look = () => { const b = ${tick(under)}; const r = b?.getBoundingClientRect(); if (r && Math.abs(r.top - ${was}) > 4) return done([r.left + r.width / 2, r.top + r.height / 2]); if (performance.now() > end) return done(null); requestAnimationFrame(look); }; look(); })`);
    assert.ok(at, "the row under moved up");
    await clickAt(app, at);
    await sleep(1500);
    assert.equal(askState(app.hub, under), "open", "a press on a tick that had just moved is refused");
    step("still for a while: the same tick answers");
    await sleep(600);
    await clickAt(app, await app.run(centre(tick(under))));
    const end = Date.now() + 10_000;
    while (askState(app.hub, under) === "open" && Date.now() < end) await sleep(200);
    assert.notEqual(askState(app.hub, under), "open", "the tick answers once its row has been still");
  } finally {
    await app.close();
  }
});

// Newest first (owner, 18 Dec 2026): the Inbox lists asks newest first, Blocking and Non-blocking alike, on the desktop
// (a mouse), the tablet and the phone (a finger); a group of more than six shows its five newest; one raised while it
// is open lands on top.
for (const [surface, width, height, finger] of [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
]) {
  test(`the ${surface}'s Inbox lists asks newest first, in Blocking and Non-blocking, and a new one lands on top`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      const { p, t } = project(app.hub, `Newest first ${surface}`);
      const raise = (title, blocking) => {
        cmd(app.hub, "ask.raise", { title, context: "The release waits on this before the notes go out to the team.", blocking, parts: [{ kind: "approve", action: title, does: "Once, on staging.", where: "staging", undo: "Take it back from the release page." }] }, t);
        const a = rows(app.hub, "ask").find((x) => x.title === title);
        assert.ok(a, `${title} raised`);
        return a.id;
      };
      // Raised oldest first, the two kinds interleaved.
      const order = [["B1", true], ["N1", false], ["N2", false], ["B2", true], ["N3", false], ["N4", false], ["N5", false], ["B3", true], ["N6", false], ["N7", false]];
      const id = {};
      for (const [k, blocking] of order) id[k] = raise(`${blocking ? "Unblock" : "Tidy"} ${k} ${surface}`, blocking);
      const ids = (...ks) => ks.map((k) => id[k]);
      const groups = `(() => Object.fromEntries([...document.querySelectorAll('.main .gp[data-group=blocking], .main .gp[data-group=open]')].map((g) => [g.dataset.group, { ids: [...g.querySelectorAll(':is(.akrl, .mbi-l) > li[data-ask-id]')].map((l) => l.dataset.askId), more: g.querySelector('.sa')?.textContent.trim() ?? null }])))()`;
      // Every group opened (the desktop's and the tablet's Non-blocking starts folded beside Blocking), none shown whole.
      const unfold = `(() => { for (const b of document.querySelectorAll('.main .gp:is([data-group=blocking], [data-group=open]) h2 .fw[aria-expanded=false]')) b.click(); return true; })()`;
      // Eight listed with each group's newest among them: three Blocking and N1..N5 (N6 and N7 not in yet) are eight too.
      const listedNow = `(() => { const g = ${groups}; const n = (g.blocking?.ids.length ?? 0) + (g.open?.ids.length ?? 0); return g.blocking?.ids.includes(${J(id.B3)}) && g.open?.ids.includes(${J(id.N7)}) ? n : -1; })()`;

      for (const mode of ["ink", "paper"]) {
        step(`${surface} ${mode}: Blocking, then Non-blocking, each newest first`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/p/${p}/needs` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await app.until(`${unfold} && ${listedNow} === 8`, 20_000).catch(async (e) => {
          throw new Error(`${e.message}\n${J(await app.run(groups))}`);
        });
        const g = await app.run(groups);
        assert.deepEqual(Object.keys(g), ["blocking", "open"], "Blocking, then Non-blocking");
        assert.deepEqual(g.blocking, { ids: ids("B3", "B2", "B1"), more: null }, "Blocking: the newest first");
        assert.deepEqual(g.open, { ids: ids("N7", "N6", "N5", "N4", "N3"), more: "Show 2 more" }, "Non-blocking: the five newest, the two oldest folded");
        if (SHOTS) {
          await app.run(`(window.scrollTo(0, 0), document.querySelector('.main')?.scrollTo?.(0, 0), true)`);
          await sleep(400);
          await app.shot(join(SHOTS, `inbox-newest-first-${surface}-${mode === "ink" ? "dark" : "light"}.png`));
        }
      }

      step("Show all: every one, still newest first");
      await app.run(`(document.querySelector('.main .gp[data-group=open] .sa').click(), true)`);
      await app.until(`(${groups}).open?.ids.length === 7`, 10_000);
      assert.deepEqual((await app.run(groups)).open, { ids: ids("N7", "N6", "N5", "N4", "N3", "N2", "N1"), more: null });

      step("one raised while the Inbox is open lands on top of its group");
      id.N8 = raise(`Tidy N8 ${surface}`, false);
      await app.until(`(${groups}).open?.ids[0] === ${J(id.N8)}`, 15_000);
      id.B4 = raise(`Unblock B4 ${surface}`, true);
      await app.until(`(${groups}).blocking?.ids[0] === ${J(id.B4)}`, 15_000);
      const after = await app.run(groups);
      assert.deepEqual(after.blocking.ids, ids("B4", "B3", "B2", "B1"));
      assert.deepEqual(after.open.ids, ids("N8", "N7", "N6", "N5", "N4", "N3", "N2", "N1"));
    } finally {
      await app.close();
    }
  });
}

// When an ask reached the member (`surfaced_at`, kept by the hub): an older ask raised to Hive and passed on to the
// member (`ask.escalate`), and an older one held while its project was paused and asked again as it resumed, each land
// on top of the Inbox, above asks raised to the member since (M1). Snoozed and Settled list newest first too (M5). On
// the desktop (a mouse) and the phone (a finger).
const HOME_GROUPS = `(() => Object.fromEntries([...document.querySelectorAll('.main .gp[data-group]')].map((g) => [g.dataset.group, [...g.querySelectorAll(':is(.akrl, .mbi-l) > li[data-ask-id]')].map((l) => l.dataset.askId)])))()`;
// Every fold opened and every group shown whole: Non-blocking beside Blocking, Snoozed, Settled.
const OPEN_ALL = `(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`;
const raiseAs = (hub, thread, title) => {
  cmd(hub, "ask.raise", { title, context: "The release waits on this before the notes go out to the team.", parts: [{ kind: "approve", action: title, does: "Once, on staging.", where: "staging", undo: "Take it back from the release page." }] }, thread);
  const a = rows(hub, "ask").find((x) => x.title === title);
  assert.ok(a, `${title} raised`);
  return a;
};
/** A helper the thread starts: what it raises goes to Hive (`for_hive`), not the member. */
function helperOf(hub, p, parent, title) {
  const h = made(cmd(hub, "thread.create", { project: p, title, harness: "claude-code", parent: { thread: parent, as: "helper" } }, parent)) ?? rows(hub, "thread").find((x) => x.title === title)?.id;
  assert.ok(h, `${title} made`);
  return h;
}
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
/** A listed ask's row as the member sees it: drawn new (`nw` on the desktop's row; `, new` on every title), and its time. */
const ROW_SEEN = (id) => `(() => { const li = document.querySelector('.main :is(.akrl, .mbi-l) > li[data-ask-id=${J(id)}]'); if (!li) return null; const b = li.querySelector('button.ar'); return { desk: !!b?.classList.contains('akr'), nw: !!b?.classList.contains('nw'), title: [...(li.querySelector('.akr-t, .mbi-t')?.childNodes ?? [])].filter((n) => !n.classList?.contains('akr-wt') && !n.classList?.contains('mbi-wt')).map((n) => n.textContent).join('').trim(), at: (li.querySelector('.akr-at, .mbi-at')?.textContent ?? '').trim() }; })()`;
/** The Home Inbox's seen mark this device keeps (`seen.ts`): every ask that reached the list up to it was looked at. */
const HOME_MARK = `(() => { try { return Number(JSON.parse(localStorage.getItem('pill.seen.rev') ?? '{}')?.needs_you?.[''] ?? 0); } catch { return 0; } })()`;
const isNew = (r) => !!r && r.title.endsWith(", new") && (!r.desk || r.nw);

for (const [surface, width, height, finger] of [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
]) {
  test(`the ${surface}'s Inbox: an ask passed on by Hive or released as its project resumes lands on top, new, at the time it came back; Snoozed and Settled newest first`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    // Dark or Light by the device's scheme (Theme: System), so a picture of each is taken without reloading the page,
    // which would count as another look at the Inbox.
    const FINGER = [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }];
    const scheme = (dark) => app.send("Emulation.setEmulatedMedia", { features: [...(finger ? FINGER : []), { name: "prefers-color-scheme", value: dark ? "dark" : "light" }] });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await scheme(true);
      await app.run(`(localStorage.setItem('pill.theme', 'system'), true)`);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'ink'`, 30_000);
      step(`${surface}: an ask raised to Hive, an ask in a project then paused, then two raised to the member`);
      const { p, t } = project(app.hub, `Surfaced ${surface}`);
      const helper = helperOf(app.hub, p, t, `Surfaced helper ${surface}`);
      const hives = raiseAs(app.hub, helper, `Passed on ${surface}`);
      assert.ok(hives.for_hive, `raised to Hive: ${J(hives)}`);
      assert.equal(hives.surfaced_at ?? null, null, "Hive's: in nobody's Inbox");
      const paused = project(app.hub, `Paused ${surface}`);
      const held = raiseAs(app.hub, paused.t, `Held ${surface}`);
      assert.equal(held.surfaced_at, held.raised.at, "raised to the member: in their Inbox as it was raised");
      cmd(app.hub, "project.pause", { project: paused.p, reason: "Waiting on the launch date" });
      assert.ok(askRow(app.hub, held.id).held, "held while its project is paused");
      await sleep(20);
      const a = raiseAs(app.hub, t, `Newer A ${surface}`);
      await sleep(20);
      const b = raiseAs(app.hub, t, `Newer B ${surface}`);

      step(`${surface}: Snoozed and Settled, three asks each`);
      const snoozing = project(app.hub, `Snoozing ${surface}`);
      const snoozed = [];
      for (const n of [1, 2, 3]) {
        snoozed.push(raiseAs(app.hub, snoozing.t, `Snoozed ${n} ${surface}`).id);
        await sleep(20);
      }
      cmd(app.hub, "thread.snooze", { thread: snoozing.t, until: Date.now() + 3_600_000 });
      const settling = project(app.hub, `Settling ${surface}`);
      // Proposals: an ask that stays open when its thread is settled (other asks are withdrawn with it).
      const settled = [];
      for (const n of [1, 2, 3]) {
        const before = new Set(rows(app.hub, "ask").map((x) => x.id));
        const out = cmd(app.hub, "outcome.propose", { title: `Settled ${n} ${surface}` }, settling.t);
        assert.ok(out.ok !== false, J(out).slice(0, 400));
        const made = rows(app.hub, "ask").find((x) => !before.has(x.id) && x.thread === settling.t && x.state === "open");
        assert.ok(made, `proposal ${n} raised`);
        settled.push(made.id);
        await sleep(20);
      }
      cmd(app.hub, "thread.archive", { thread: settling.t });
      assert.ok(settled.every((id) => askRow(app.hub, id)?.state === "open"), "proposals stay open when their thread is settled");

      const mine = (ids, of) => ids.filter((x) => of.includes(x));
      const open = () => app.run(`(() => { ${OPEN_ALL}; const g = ${HOME_GROUPS}; return [...(g.blocking ?? []), ...(g.open ?? [])]; })()`);
      const listed = (ids, out = []) => `(() => { ${OPEN_ALL}; const g = ${HOME_GROUPS}; const all = [...(g.blocking ?? []), ...(g.open ?? [])]; return ${J(ids)}.every((x) => all.includes(x)) && !${J(out)}.some((x) => all.includes(x)); })()`;
      const inbox = () => app.run(`(window.__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
      // Away from the Inbox, to a thread, so coming back is a new look that counts from the last one.
      const away = async () => {
        await app.run(`(window.__pill.go({ project: ${J(p)}, screen: { kind: "thread", id: ${J(t)} } }), true)`);
        await app.until(`location.hash.includes(${J(t)})`, 20_000);
      };
      /** Looks at the Inbox until this device's mark has passed `rev` (a look counts from the revision the app has then). */
      const lookPast = async (rev, ids, out) => {
        for (let i = 0; i < 20; i++) {
          await inbox();
          await app.until(listed(ids, out), 20_000);
          await sleep(150);
          await away();
          const mark = await app.run(HOME_MARK);
          if (mark >= rev) return mark;
          await sleep(250);
        }
        throw new Error(`the Inbox's mark never passed ${rev}: ${await app.run(HOME_MARK)}`);
      };
      await inbox();
      await app.until(listed([a.id, b.id], [held.id, hives.id]), 20_000);
      assert.deepEqual(mine(await open(), [a.id, b.id]), [b.id, a.id], "raised to the member: newest first");

      step(`${surface}: the member looks at the Inbox; every ask listed is seen`);
      const looked = await lookPast(Number(b.created_rev), [a.id, b.id], [held.id, hives.id]);
      assert.ok(Number(hives.created_rev) <= looked, `the premise: the ask Hive holds was made before the look (${hives.created_rev} <= ${looked})`);

      step(`${surface}: Hive passes its ask on; back in the Inbox it is on top, new, at the time it came`);
      await sleep(1100);
      cmd(app.hub, "ask.escalate", { ask: hives.id, note: "The member picks the paper." }, hives.for_hive);
      const passed = askRow(app.hub, hives.id);
      assert.ok(!passed.for_hive && passed.surfaced_at > passed.raised.at, `reached the member now: ${J(passed)}`);
      assert.ok(Number(passed.surfaced_rev) > looked, `came back after the look: ${J(passed)}`);
      await inbox();
      await app.until(listed([hives.id]), 15_000);
      assert.deepEqual(mine(await open(), [hives.id, a.id, b.id]), [hives.id, b.id, a.id], "passed on: above the asks raised to the member since");
      await app.until(`(${ROW_SEEN(hives.id)})?.at !== ''`, 10_000);
      const p1 = await app.run(ROW_SEEN(hives.id));
      assert.ok(isNew(p1), `passed on since the last look: new, though made before it: ${J(p1)}`);
      for (const x of [a, b]) assert.ok(!isNew(await app.run(ROW_SEEN(x.id))), `${x.title}: seen at the last look`);

      step(`${surface}: the paused project resumes; back in the Inbox its held ask is on top, new`);
      const second = await lookPast(Number(passed.surfaced_rev), [hives.id, a.id, b.id], [held.id]);
      await sleep(1100);
      cmd(app.hub, "project.resume", { project: paused.p });
      const released = askRow(app.hub, held.id);
      assert.ok(!released.held && released.surfaced_at > passed.surfaced_at, `asked again now: ${J(released)}`);
      assert.ok(Number(released.created_rev) <= second && Number(released.surfaced_rev) > second, `made before the look, back after it: ${J({ second, released })}`);
      await inbox();
      await app.until(listed([held.id]), 15_000);
      const ids = [held.id, hives.id, a.id, b.id];
      assert.deepEqual(mine(await open(), ids), [held.id, hives.id, b.id, a.id], "released: on top, then the one passed on, then the rest newest first");
      // The demo's own blocking ask stands in Blocking above; these are Non-blocking, where the released one is first.
      const top = await app.run(`(() => { ${OPEN_ALL}; return (${HOME_GROUPS}).open?.[0] ?? null; })()`);
      assert.equal(top, held.id, "index 0 of Non-blocking");
      await app.until(`(${ROW_SEEN(held.id)})?.at !== ''`, 10_000);
      const r1 = await app.run(ROW_SEEN(held.id));
      assert.ok(isNew(r1), `released since the last look: new: ${J(r1)}`);
      assert.ok(!isNew(await app.run(ROW_SEEN(hives.id))), "the one passed on: seen at the last look");
      if (SHOTS) {
        for (const dark of [true, false]) {
          await scheme(dark);
          await app.until(`document.documentElement.dataset.mode === ${J(dark ? "ink" : "paper")}`, 10_000);
          await app.run(`(${OPEN_ALL}, window.scrollTo(0, 0), document.querySelector('.main')?.scrollTo?.(0, 0), true)`);
          await sleep(400);
          await app.shot(join(SHOTS, `inbox-resurfaced-${surface}-${dark ? "dark" : "light"}.png`));
        }
        await scheme(true);
      }

      step(`${surface}: a row's time is when it reached the member, not when it was raised`);
      // The page's clock held 89 s after it was released: when it reached the member reads 1 minute; when it was raised
      // (over a second before that) would read 2.
      const frozen = Number(released.surfaced_at) + 89_000;
      assert.ok(Number(released.surfaced_at) - Number(released.raised.at) >= 1000, `the premise: raised well before: ${J(released)}`);
      await away();
      await app.run(`(window.__realNow ??= Date.now, Date.now = () => ${frozen}, true)`);
      try {
        await inbox();
        await app.until(listed([held.id]), 15_000);
        await app.until(`(${ROW_SEEN(held.id)})?.at !== ''`, 10_000);
        const r2 = await app.run(ROW_SEEN(held.id));
        assert.match(r2.at, /^(1 min ago|1m)$/, `the time it was released, not raised: ${J(r2)}`);
      } finally {
        await app.run(`(window.__realNow && (Date.now = window.__realNow), true)`);
      }

      step(`${surface}: Snoozed and Settled, newest first`);
      await app.until(`(() => { ${OPEN_ALL}; const g = ${HOME_GROUPS}; return (g.snoozed?.length ?? 0) >= 3 && (g.settled?.length ?? 0) >= 3; })()`, 15_000).catch(async (e) => {
        throw new Error(`${e.message}\n${J(await app.run(HOME_GROUPS))}`);
      });
      const g = await app.run(HOME_GROUPS);
      assert.deepEqual(mine(g.snoozed, snoozed), [...snoozed].reverse(), "Snoozed: the newest first");
      assert.deepEqual(mine(g.settled, settled), [...settled].reverse(), "Settled: the newest first");
    } finally {
      await app.close();
    }
  });
}

// In its own thread an ask stands where it was raised (M2): its cards keep raised order even when the older was passed
// on to the member later (and so is newer in the Inbox), and on a thread that waits on the member its owner perches on
// the last card.
test("a thread's loose asks stand in the order they were raised, the owner perched on the last", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const cards = `[...document.querySelectorAll('.th .msgs [data-mc-key^="ask:"]')].map((c) => c.dataset.mcKey.slice(4))`;
    const openThread = async (p, id, n) => {
      await app.run(`(window.__pill.go({ project: ${J(p)}, screen: { kind: "thread", id: ${J(id)} } }), true)`);
      await app.until(`location.hash.includes(${J(id)}) && ${cards}.length >= ${n}`, 20_000).catch(async (e) => {
        throw new Error(`${e.message}\n${J(await app.run(`({ hash: location.hash, cards: ${cards} })`))}`);
      });
    };
    const { p, t } = project(app.hub, "Loose asks");
    const helper = helperOf(app.hub, p, t, "Loose asks helper");
    const first = raiseAs(app.hub, helper, "Loose first");
    await sleep(20);
    const second = raiseAs(app.hub, helper, "Loose second");
    await sleep(20);
    const third = raiseAs(app.hub, helper, "Loose third");
    // Passed on second, third, then first: the Inbox reads first, third, second; raised order is first, second, third;
    // and neither is the other reversed, so the thread's order is told apart from either.
    for (const x of [second, third, first]) {
      cmd(app.hub, "ask.escalate", { ask: x.id, note: "" }, x.for_hive);
      await sleep(20);
    }
    const order = [first, second, third].map((x) => x.id);
    const at = (x) => askRow(app.hub, x.id).surfaced_at;
    assert.ok(at(first) > at(third) && at(third) > at(second), "the premise: first reached the member last, second first");

    step("the Inbox: the oldest, passed on last, on top");
    await app.run(`(window.__pill.go({ project: ${J(p)}, screen: { kind: "needs" } }), true)`);
    await app.until(`(() => { ${OPEN_ALL}; const g = ${HOME_GROUPS}; return [...(g.blocking ?? []), ...(g.open ?? [])].filter((x) => ${J(order)}.includes(x)).length === 3; })()`, 20_000);
    const inbox = await app.run(`(() => { const g = ${HOME_GROUPS}; return [...(g.blocking ?? []), ...(g.open ?? [])].filter((x) => ${J(order)}.includes(x)); })()`);
    assert.deepEqual(inbox, [first.id, third.id, second.id], "the Inbox: by when each reached the member");

    step("the thread: in the order they were raised, not the Inbox's");
    await openThread(p, helper, 3);
    assert.deepEqual(await app.run(cards), order, "raised order, not the Inbox's");

    step("a thread that waits on the member: its loose asks in raised order, the owner perched on the last");
    // The demo's second discussion: a first turn, then two asks raised outside it ("Is a nightly rebuild enough?", then
    // "What should the release notes highlight?"), loose after its last turn. The Inbox lists the later first.
    const [wp] = app.world.projects;
    const waiting = app.world.threads[1];
    const own = rows(app.hub, "ask").filter((a) => a.thread === waiting && a.state === "open").sort((a, b) => a.raised.at - b.raised.at || a.created_rev - b.created_rev);
    const nightly = own.find((a) => a.title === "Is a nightly rebuild enough?")?.id;
    const notes = own.find((a) => a.title === "What should the release notes highlight?")?.id;
    assert.ok(nightly && notes, `the premise: the seed's two asks: ${J(own.map((a) => a.title))}`);
    await openThread(wp, waiting, 2);
    const perch = `(() => { const ps = [...document.querySelectorAll('.th .msgs > .desk-perched')]; return { desk: document.querySelector('.th .desk')?.dataset.desk ?? null, perched: ps.map((p) => p.querySelector('[data-mc-key^="ask:"]')?.dataset.mcKey.slice(4) ?? null), cards: ${cards} }; })()`;
    await app.until(`${perch}.perched.length === 1`, 15_000).catch(async (e) => {
      throw new Error(`${e.message}\n${J(await app.run(perch))}`);
    });
    const shown = await app.run(perch);
    const loose = shown.cards.filter((id) => own.some((a) => a.id === id));
    assert.deepEqual(loose, own.map((a) => a.id).filter((id) => loose.includes(id)), `its cards in raised order: ${J(shown)}`);
    assert.ok(loose.includes(nightly) && loose.includes(notes), `both of the seed's asks are loose cards: ${J(shown)}`);
    assert.ok(loose.indexOf(nightly) < loose.indexOf(notes), `the earlier raised first: ${J(shown)}`);
    assert.equal(shown.desk, "needs", "its owner waits on the member");
    assert.deepEqual(shown.perched, [shown.cards[shown.cards.length - 1]], "the owner perches on the last card");
  } finally {
    await app.close();
  }
});
