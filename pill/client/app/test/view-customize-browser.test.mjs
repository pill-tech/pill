// The Customize panel in the running app on a real hub: how it is reached, what it holds, that a setting is drawn in the
// View and kept by the hub, and that the View's frame is the same element, never loaded again, however the panel opens,
// closes, is dragged or changes form. On a hub that does not offer it (`view_customize`), nothing of it is there.
//
//   CHROME=… node --test test/view-customize-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { describe, test, before, after } from "node:test";
import assert from "node:assert/strict";
import { evalInSession, openApp } from "./browser.mjs";
import { cmd, hubRead, rows } from "./deliverables-seed.mjs";
import { hubPid } from "./hub-pid.mjs";
import { renamedHtml, seedCustomize, trackerHtml } from "./view-customize-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let app;
let row;
let project;

async function start(features, signal) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    app = await openApp({ width: 1440, height: 900, signal, hover: true, listen: true });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  project = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id ?? rows(app.hub, "project")[0].id;
  row = seedCustomize(app.hub, project);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
}

const go = (screen) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
const ready = () => app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 20_000);
const open = async (slug, customize = false) => {
  await go({ kind: "none" });
  await sleep(300);
  await go({ kind: "view", slug, ...(customize ? { customize: true } : {}) });
  await ready();
  await sleep(400);
};
const at = (sel, name) => `[...document.querySelectorAll(${J(sel)})].find((e) => (e.getAttribute("aria-label") ?? e.textContent).replace(/\\s+/g, " ").trim() === ${J(name)} || e.textContent.replace(/\\s+/g, " ").trim() === ${J(name)})`;
const press = async (sel, name) => {
  await app.until(`!!${at(sel, name)}`, 10_000).catch(() => assert.fail(`no ${name} in ${sel}`));
  await app.run(`(${at(sel, name)}.click(), true)`);
  await sleep(150);
};
const text = (sel) => app.run(`document.querySelector(${J(sel)})?.textContent.replace(/\\s+/g, " ").trim() ?? null`);
const box = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const b = e.getBoundingClientRect(); return { x: b.x, y: b.y, w: b.width, h: b.height, r: b.right, b: b.bottom }; })()`);
const key = async (k, modifiers = 0) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: { Escape: 27, Enter: 13, Home: 36, ArrowLeft: 37, ArrowRight: 39 }[k], modifiers });
  await sleep(150);
};
const held = async (what, fn, ms = 10_000) => {
  for (const until = Date.now() + ms; Date.now() < until; await sleep(100)) if (await fn()) return;
  assert.fail(what);
};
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
/** Marks the frame and its document as they are now; `same()` holds while neither is another. */
const mark = async () => {
  await app.run("(window.__frame = document.querySelector('.vw-canvas > iframe'), true)");
  const boot = await inFrame("window.boot");
  return async (what) => {
    assert.equal(await app.run("window.__frame.isConnected && window.__frame === document.querySelector('.vw-canvas > iframe')"), true, `${what}: another frame`);
    assert.equal(await inFrame("window.boot"), boot, `${what}: the page was loaded again`);
  };
};
const custom = (slug) => row(slug).custom?.values ?? {};
const size = async (width, height, touch = false) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await sleep(600);
};
const panel = () => app.run("!!document.querySelector('.vwc')");
const detent = () => app.run("document.querySelector('.vwc')?.dataset.detent ?? null");
const hash = () => app.run("location.hash");
const drag = async (from, to, touch = false) => {
  const step = async (type, x, y) => (touch ? app.send("Input.dispatchTouchEvent", { type: { down: "touchStart", move: "touchMove", up: "touchEnd" }[type], touchPoints: type === "up" ? [] : [{ x, y, id: 1 }] }) : app.send("Input.dispatchMouseEvent", { type: { down: "mousePressed", move: "mouseMoved", up: "mouseReleased" }[type], x, y, button: "left", buttons: type === "up" ? 0 : 1, clickCount: 1 }));
  if (!touch) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: from.x, y: from.y });
  await step("down", from.x, from.y);
  // A mouse's own moves are held by the pressed element wherever they go; these are sent to the frame under them, so the
  // first stays on what was pressed, as a hand's does.
  if (!touch) await step("move", from.x + Math.sign(to.x - from.x) * 4, from.y + Math.sign(to.y - from.y) * 4), await sleep(60);
  for (let i = 1; i <= 8; i++) await step("move", from.x + ((to.x - from.x) * i) / 8, from.y + ((to.y - from.y) * i) / 8), await sleep(30);
  await sleep(150);
  await step("up", to.x, to.y);
  await sleep(600);
};

/**
 * A phone's bar with the line down, on a View in the sidebar, on one with a longer name and on a hidden one: the crumbs
 * drawn, each with what is seen of it, and the room round the name. The hub is held still, so the word there is the app's own.
 */
async function barsReconnecting() {
  await size(390, 844, true);
  const { title } = row("odd-settings");
  cmd(app.hub, "sidebar_page.archive", { page: row("weekly-digest").id });
  await open("weekly-digest");
  await open("odd-settings");
  await open("release-tracker");
  const read = () => app.run(`({
    word: document.querySelector(".vw-screen .u-bar .sy-st:not([hidden])")?.textContent.trim() ?? null,
    button: !!document.querySelector(".vw-screen .u-bar .vwc-btn"),
    crumbs: [...document.querySelectorAll(".vw-screen .u-cr-it")].filter((e) => e.getClientRects().length).map((e) => {
      const name = e.querySelector(".u-cr-l");
      return { says: (name ?? e.querySelector(".u-cr-g")).textContent.trim(), named: (name ?? e.querySelector(".u-cr-g")).getBoundingClientRect().width > 8, tile: e.matches("[data-root]") };
    }),
    ...(() => {
      const edges = (sel) => [...document.querySelectorAll(".vw-screen .u-bar " + sel)].at(-1)?.getBoundingClientRect();
      const [chevron, name, who, word] = [".u-cr-c", ".u-bar-t", ".u-bar-who", ".sy-st:not([hidden])"].map(edges);
      const title = document.querySelector(".vw-screen .u-bar-t");
      return { before: name.left - chevron.right, after: word ? word.left - Math.max(name.right, who.right) : null, cut: title.scrollWidth > title.clientWidth };
    })(),
  })`);
  const pid = hubPid(app.hub);
  process.kill(pid, "SIGSTOP");
  try {
    await app.until("!!document.querySelector('.vw-screen .u-bar .sy-st:not([hidden])')", 90_000);
    const shown = await read();
    await go({ kind: "view", slug: "odd-settings" });
    await held("the longer name's bar", async () => (await text(".vw-screen .u-bar"))?.includes(title) && (await read()).word !== null);
    const long = await read();
    await go({ kind: "view", slug: "weekly-digest" });
    await held("the hidden View's bar", async () => (await text(".vw-screen .u-bar"))?.includes("Weekly digest") && (await read()).word !== null);
    return { shown, long, hidden: await read() };
  } finally {
    process.kill(pid, "SIGCONT");
    await app.until("__pill.the().status.line === 'open' && __pill.the().status.caughtUp === true", 60_000);
    cmd(app.hub, "sidebar_page.unarchive", { page: row("weekly-digest").id });
    await size(1440, 900);
  }
}

describe("a hub that offers it", () => {
  const stop = new AbortController();
  before(() => start("view_customize,view_data_contracts,views_ux_v2,view_references", stop.signal), { timeout: 240_000 });
  after(async () => {
    await app?.close();
    stop.abort();
  });

  test("the bar's Customize opens the panel beside the View and Back closes it; the frame is never another, nor loaded again", async () => {
    await open("release-tracker");
    const same = await mark();
    const wide = await box(".vw-canvas > iframe");
    assert.equal(await app.run("document.querySelector('.vwc-btn').getAttribute('aria-expanded')"), "false");
    await press(".vwc-btn", "Customize");
    await app.until("!!document.querySelector('.vwc[data-form=side]')", 5000);
    assert.match(await hash(), /\/view\/release-tracker\/customize$/);
    await same("opened");
    const p = await box(".vwc");
    assert.equal(p.w, 400);
    // The sidebar gives its room: beside a 400px panel the View keeps 900 at least.
    assert.equal(await app.run("document.querySelector('.app.r27').classList.contains('sb-off')"), true);
    const v = await box(".vw-canvas > iframe");
    assert.ok(v.w >= 900 && Math.abs(v.r - p.x) <= 1, J({ v, p }));
    assert.equal(await app.run("document.activeElement.closest('.vwc') !== null"), true, "the focus is in it");
    assert.equal(await app.run("(() => { const e = document.querySelector('.vwc'); return e.tagName + '|' + e.getAttribute('aria-label'); })()"), "ASIDE|Customize Release readiness");
    assert.equal(await text(".vwc-lin"), "Built-in 2.0.0");
    // Its edge, dragged and by the keys, held between 360 and half.
    await drag({ x: p.x, y: 500 }, { x: p.x - 120, y: 500 });
    const dragged = await box(".vwc");
    assert.ok(Math.abs(dragged.w - 520) <= 2, J({ p, dragged }));
    await same("dragged");
    await drag({ x: (await box(".vwc")).x, y: 500 }, { x: 1430, y: 500 });
    assert.equal(Math.round((await box(".vwc")).w), 360);
    await drag({ x: (await box(".vwc")).x, y: 500 }, { x: 40, y: 500 });
    assert.ok((await box(".vwc")).w <= (await box(".vw-host")).w / 2 + 1);
    await app.run("(document.querySelector('.vwc-edge').focus(), true)");
    await key("Home");
    assert.equal((await box(".vwc")).w, 400);
    await key("ArrowLeft");
    assert.equal((await box(".vwc")).w, 416);
    await key("Home");
    await same("by the keys");
    // Back closes it, and only it; Forward opens it.
    await app.run("(history.back(), true)");
    await held("Back closes the panel", async () => !(await panel()));
    assert.match(await hash(), /\/view\/release-tracker$/);
    assert.equal(await app.run("document.querySelector('.app.r27').classList.contains('sb-off')"), false, "the sidebar is back");
    assert.equal((await box(".vw-canvas > iframe")).w, wide.w);
    await held("the focus is back on the button", () => app.run("document.activeElement?.classList.contains('vwc-btn')"));
    await app.run("(history.forward(), true)");
    await held("Forward opens it", panel);
    await key("Escape");
    await held("Escape closes it", async () => !(await panel()));
    assert.match(await hash(), /\/view\/release-tracker$/);
    await same("Back, Forward and Escape");
    // A narrower window, where it is a sheet: still the same frame.
    await press(".vwc-btn", "Customize");
    await size(900, 900);
    await app.until("!!document.querySelector('.vwc[data-form=sheet]')", 5000);
    await same("a sheet");
    await size(1440, 900);
    await app.until("!!document.querySelector('.vwc[data-form=side]')", 5000);
    await same("beside it again");
    await press(".vwc .u-ib", "Close");
    await held("closed", async () => !(await panel()));
  });

  test("each kind of setting is drawn in the View at once, kept by the hub, and all put back by Reset settings, with Undo", async () => {
    await open("release-tracker", true);
    const same = await mark();
    const heads = () => inFrame("[...document.querySelectorAll('#hd th')].map((e) => e.textContent)");
    const services = () => inFrame("[...document.querySelectorAll('#b tr td:first-child')].map((e) => e.textContent)");
    assert.deepEqual(await app.run("[...document.querySelectorAll('.vwc-g > h3')].map((e) => e.textContent)"), ["Show", "Layout", "Badge", "Changes"]);
    assert.equal(await app.run(`!!${at(".vwc button", "Reset settings")}`), false, "nothing is changed");
    // A choice of two, side by side.
    await press(".vwc [role=radio]", "Stale");
    await held("the View shows the stale", async () => J(await services()) === J(["media-store", "search-indexer"]));
    await held("kept", () => custom("release-tracker").start === "stale");
    assert.equal(await text(".vwc-lin"), "Built-in 2.0.0", "Reset settings says it is changed, once");
    assert.equal(await app.run(`!!${at(".vwc-end button", "Reset settings")}`), true);
    // A number, by its steps.
    await press(".vwc button", "Increase Stale after");
    await press(".vwc button", "Increase Stale after");
    await held("kept", () => custom("release-tracker").stale_days === 16);
    // A list from the View's own data.
    await press(".vwc-open", "Owners, All");
    assert.deepEqual(await app.run("[...document.querySelectorAll('.vwc-set [role=checkbox]')].map((e) => e.textContent)"), ["All", "Payments", "Search", "Messaging", "Identity", "Platform"]);
    await press(".vwc-set [role=checkbox]", "Search");
    await held("the View shows its own", async () => J(await services()) === J(["search-indexer"]));
    // A list in the member's own order: moved by a press, told once, and the focus stays on it.
    await press(".vwc-open", "Columns, All");
    await app.run("(window.__heard = [], new MutationObserver(() => { const t = document.querySelector('[data-announcer=polite]').textContent; if (t) window.__heard.push(t); }).observe(document.querySelector('[data-announcer=polite]'), { childList: true, characterData: true, subtree: true }), true)");
    await press(".vwc-mv", "Move Checks up");
    await held("the View has them in that order", async () => J(await heads()) === J(["Service", "Owner", "Checks", "Version", "Rollback"]));
    await sleep(300);
    assert.deepEqual(await app.run("[...new Set(window.__heard)]"), ["Checks moved to 2 of 4"]);
    assert.equal(await app.run("document.activeElement.getAttribute('aria-label')"), "Move Checks up");
    // And by its grip.
    const grip = (n) => `[data-option=${n}] .vwc-grip`;
    const [from, to] = [await box(grip("rollback")), await box(grip("owner"))];
    await drag({ x: from.x + 16, y: from.y + 16 }, { x: to.x + 16, y: to.y + 2 });
    await held("dragged first", async () => J(await heads()) === J(["Service", "Rollback", "Owner", "Checks", "Version"]));
    // Text, as it is typed.
    await app.run("(() => { const i = document.querySelector('.vwc-text input'); i.focus(); i.value = 'Ready?'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()");
    await held("the View's heading", async () => (await inFrame("document.getElementById('h').textContent")) === "Ready?");
    await same("changed all along");
    const was = custom("release-tracker");
    assert.deepEqual(Object.keys(was).sort(), ["columns", "heading", "owners", "stale_days", "start"]);
    assert.equal(row("release-tracker").version, 1, "no version of it is made");
    await press(".vwc button", "Reset settings");
    await held("put back", () => !row("release-tracker").custom);
    await held("in the View too", async () => J(await heads()) === J(["Service", "Owner", "Version", "Checks", "Rollback"]) && (await services()).length === 7);
    assert.equal(await app.run(`!!${at(".vwc button", "Reset settings")}`), false);
    // Its name ends in its key, on a desktop.
    await app.run("([...document.querySelectorAll('.u-toasts button')].find((b) => b.textContent.trim().startsWith('Undo')).click(), true)");
    await held("as they were", () => J(custom("release-tracker")) === J(was));
    await same("reset, and undone");
  });

  test("one refused goes back and says why; one made on another device is drawn here", async () => {
    await open("release-tracker", true);
    const id = row("release-tracker").id;
    cmd(app.hub, "sidebar_page.customize", { page: id, clear: true });
    await held("reset by another", async () => !(await app.run("!!document.querySelector('.vwc-end')")));
    const same = await mark();
    // Another's change reaches the hub first: this one was made over what is no more.
    await app.run(`(() => { const p = __pill.the(); const send = p.send; p.send = (name, args, ...rest) => { p.send = send; return send.call(p, name, name === "sidebar_page.customize" ? { ...args, expected_rev: args.expected_rev - 1 } : args, ...rest); }; return true; })()`);
    await press(".vwc [role=switch]", "Compact rows").catch(() => app.run("(document.querySelector('.vwc-tog [role=switch]').click(), true)"));
    await held("said", () => app.run("document.body.textContent.includes('Changed elsewhere. Try again.')"));
    await held("and put back", async () => (await app.run("document.querySelector('.vwc-tog [role=switch]').getAttribute('aria-checked')")) === "false");
    assert.equal(await inFrame("document.querySelector('.tight') !== null"), false);
    assert.deepEqual(custom("release-tracker"), {});
    cmd(app.hub, "sidebar_page.customize", { page: id, set: { compact: true } });
    await held("another device's", async () => (await app.run("document.querySelector('.vwc-tog [role=switch]').getAttribute('aria-checked')")) === "true");
    await held("in the View", () => inFrame("document.querySelector('.tight') !== null"));
    await same("told");
    // Another's first, on another setting: both are kept, and nothing is said.
    await app.run("(__pill.toasts.dismissAll(), true)");
    await sleep(800);
    await app.run(`(() => { const p = __pill.the(); const send = p.send; p.send = (name, args, ...rest) => { p.send = send; window.__asked = true; const answer = new Promise((r) => setTimeout(() => r(send.call(p, name, args, ...rest).answer), 1500)); return { id: "later", answer }; }; return true; })()`);
    await press(".vwc [role=radio]", "Failed");
    await held("sent", () => app.run("window.__asked === true"));
    cmd(app.hub, "sidebar_page.customize", { page: id, set: { stale_days: 30 } });
    await held("both kept", () => custom("release-tracker").badge === "failed" && custom("release-tracker").stale_days === 30);
    // (The words told to a screen reader stay in their own region: a toast is what is looked for.)
    assert.equal(await app.run("document.querySelectorAll('.u-toast-item:not([data-leaving])').length"), 0);
    cmd(app.hub, "sidebar_page.customize", { page: id, clear: true });
  });

  /** The next change of a setting sent as one the hub refuses. */
  const refuseNext = () => app.run(`(() => { const p = __pill.the(); const send = p.send; p.send = (name, args, ...rest) => { p.send = send; return send.call(p, name, { ...args, set: { compact: "no" } }, ...rest); }; return true; })()`);
  const typeIn = (sel, words) => app.run(`(() => { const i = document.querySelector(${J(sel)}); i.focus(); i.value = ${J(words)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  const shown = (sel) => app.run(`document.querySelector(${J(sel)}).value`);

  test("a field shows what the setting is while it has the focus: stepped from what was typed, put back by a refusal, never sent again", async () => {
    await open("release-tracker", true);
    const id = row("release-tracker").id;
    cmd(app.hub, "sidebar_page.customize", { page: id, clear: true });
    await held("at its defaults", async () => (await shown(".vwc-num-i")) === "14");
    await typeIn(".vwc-num-i", "20");
    await key("ArrowUp");
    assert.equal(await shown(".vwc-num-i"), "21");
    await held("kept", () => custom("release-tracker").stale_days === 21);
    // Refused with the focus still in it: back at once, and leaving it sends nothing.
    await refuseNext();
    await typeIn(".vwc-num-i", "33");
    await key("Enter");
    await held("put back", async () => (await shown(".vwc-num-i")) === "21");
    assert.equal(await app.run("document.activeElement.matches('.vwc-num-i')"), true);
    await app.run("(document.activeElement.blur(), true)");
    await refuseNext();
    await typeIn(".vwc-text input", "Refused");
    await sleep(700);
    await held("put back too", async () => (await shown(".vwc-text input")) === "Services");
    assert.equal(await app.run("document.activeElement.matches('.vwc-text input')"), true);
    // Another's words, while the focus is there and nothing is being typed: shown, and not written over by leaving.
    cmd(app.hub, "sidebar_page.customize", { page: id, set: { heading: "Theirs", stale_days: 9 } });
    await held("theirs", async () => (await shown(".vwc-text input")) === "Theirs" && (await shown(".vwc-num-i")) === "9");
    await app.run("(document.activeElement.blur(), true)");
    await sleep(900);
    assert.deepEqual(custom("release-tracker"), { heading: "Theirs", stale_days: 9 });
    cmd(app.hub, "sidebar_page.customize", { page: id, clear: true });
  });

  test("a toast stands beside the panel and under the View's bar at every size: never over its head or the bar's tools", async () => {
    const id = row("release-tracker").id;
    const meets = (sel) => app.run(`(() => { const toast = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card')?.getBoundingClientRect(); const over = document.querySelector(${J(sel)})?.getBoundingClientRect(); return toast && over && over.width ? { meets: toast.left < over.right && toast.right > over.left && toast.top < over.bottom && toast.bottom > over.top, toast: [toast.left, toast.top, toast.right, toast.bottom].map(Math.round), over: [over.left, over.top, over.right, over.bottom].map(Math.round) } : null; })()`);
    const clear = async (what) => {
      await app.until("!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card')", 8000);
      await sleep(700);
      for (const sel of [".vwc-h", ".vw-screen .u-bar-tools"]) {
        const got = await meets(sel);
        assert.ok(got && !got.meets, `${what} over ${sel}: ${J(got)}`);
      }
      await app.run("(__pill.toasts.dismissAll(), true)");
      await sleep(500);
    };
    try {
      for (const [w, h, touch] of [[1440, 900, false], [1194, 834, true], [834, 1194, true], [390, 844, true]]) {
        await size(w, h, touch);
        cmd(app.hub, "sidebar_page.customize", { page: id, clear: true });
        await open("release-tracker", true);
        await sleep(500);
        await refuseNext();
        await press(".vwc [role=radio]", "Stale");
        await clear(`a refusal at ${w}`);
        cmd(app.hub, "sidebar_page.customize", { page: id, set: { compact: true } });
        await press(".vwc button", "Reset settings");
        await clear(`Undo at ${w}`);
      }
      // Closed, they are back in the corner.
      await size(1440, 900);
      await press(".vwc .u-ib", "Close");
      await held("closed", async () => !(await panel()));
      assert.equal(await app.run("document.documentElement.dataset.uToastUnderBar ?? document.documentElement.style.getPropertyValue('--u-toast-beside')"), "");
    } finally {
      await size(1440, 900);
      cmd(app.hub, "sidebar_page.customize", { page: id, clear: true });
    }
  });

  test("dragged wide in a wide window, the sidebar folds once and the panel stays under the pointer", async () => {
    for (const w of [1728, 1920]) {
      await size(w, 900);
      await open("release-tracker", true);
      await app.run("(document.querySelector('.vwc-edge').focus(), true)");
      await key("Home");
      await sleep(400);
      await app.run("(window.__folds = [], window.__w = [], new MutationObserver(() => { const on = document.querySelector('.app.r27').classList.contains('sb-off'); if (window.__folds.at(-1) !== on) window.__folds.push(on); }).observe(document.querySelector('.app.r27'), { attributes: true, attributeFilter: ['class'] }), new ResizeObserver(() => window.__w.push(Math.round(document.querySelector('.vwc').getBoundingClientRect().width))).observe(document.querySelector('.vwc')), true)");
      const p = await box(".vwc");
      await drag({ x: p.x, y: 500 }, { x: w - 760, y: 500 });
      const [folds, widths] = [await app.run("window.__folds"), await app.run("window.__w")];
      assert.ok(folds.length <= 1, `${w}: ${J(folds)}`);
      assert.deepEqual(widths, [...widths].sort((a, b) => a - b), `${w}: only ever wider`);
      assert.ok(Math.abs((await box(".vwc")).w - 760) <= 2, J(await box(".vwc")));
      await app.run("(document.querySelector('.vwc-edge').focus(), true)");
      await key("Home");
    }
    await size(1440, 900);
  });

  test("with the line down a change is drawn at once and waits; with it back the hub has every one, and nothing is said to have failed", { timeout: 120_000 }, async () => {
    await open("release-tracker", true);
    const same = await mark();
    const on = (name) => app.run(`${at(".vwc [role=radio]", name)}?.getAttribute("aria-checked")`);
    const pid = hubPid(app.hub);
    process.kill(pid, "SIGSTOP");
    try {
      await app.run("(document.querySelector('.vwc-tog [role=switch]').click(), true)");
      await held("drawn in the View", () => inFrame("document.querySelector('.tight') !== null"));
      await app.until("__pill.the().status.line !== 'open'", 60_000);
      await press(".vwc [role=radio]", "Failed");
      assert.equal(await on("Failed"), "true");
      assert.equal(await app.run("document.querySelector('.vwc-tog [role=switch]').getAttribute('aria-checked')"), "true", "and the first still drawn");
      assert.equal(await app.run("document.body.textContent.includes('Not saved')"), false);
    } finally {
      process.kill(pid, "SIGCONT");
    }
    await held("both kept", () => custom("release-tracker").badge === "failed" && custom("release-tracker").compact === true, 45_000).catch((e) => assert.fail(`${e.message}: ${J(custom("release-tracker"))}`));
    assert.equal(await on("Failed"), "true");
    assert.equal(await app.run("document.body.textContent.includes('Not saved')"), false);
    await same("with the line down");
    cmd(app.hub, "sidebar_page.customize", { page: row("release-tracker").id, clear: true });
  });

  test("a View that hears no change is loaded again where it was scrolled to, and waits while something is typed in it", async () => {
    await open("weekly-digest", true);
    await inFrame("(scrollTo(0, 700), true)");
    await sleep(400);
    const boot = await inFrame("window.boot");
    await press(".vwc [role=radio]", "Day");
    await held("loaded again", async () => (await inFrame("document.getElementById('h')?.textContent + ' ' + (window.boot !== " + boot + ")").catch(() => "")) === "Digest by the day true");
    await held("where it was", async () => Math.abs((await inFrame("scrollY")) - 700) < 3);
    await inFrame("(() => { const i = document.getElementById('note'); i.value = 'mine'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()");
    await sleep(300);
    await press(".vwc [role=radio]", "Week");
    await app.until("!!document.querySelector('.vw-fresh')", 5000);
    assert.equal(await inFrame("document.getElementById('note').value"), "mine");
    // Put back as the frame has it: nothing waits any more.
    await press(".vwc [role=radio]", "Day");
    await held("nothing waits", async () => !(await app.run("!!document.querySelector('.vw-fresh')")));
    await press(".vwc [role=radio]", "Week");
    await app.until("!!document.querySelector('.vw-fresh')", 5000);
    await app.run("(document.querySelector('.vw-fresh').click(), true)");
    await held("then taken", async () => (await inFrame("document.getElementById('h')?.textContent").catch(() => "")) === "Digest by the week");
  });

  test("options from data that is empty, not there, or has no source say so in a word; many have a field to find one", async () => {
    await open("odd-settings", true);
    const said = () => app.run("Object.fromEntries([...document.querySelectorAll('.vwc-g:first-child .vwc-row')].map((r) => [r.querySelector('.vwc-l').firstChild.textContent, r.querySelector('.vwc-val')?.textContent]))");
    await held("each said", async () => J(await said()) === J({ Teams: "No options", Regions: "No options", Stages: "Unavailable", Customers: "All" }), 15_000).catch(async (e) => assert.fail(`${e.message}: ${J(await said())}`));
    assert.equal(await app.run(`!!${at(".vwc button", "Read Stages again")}`), true);
    await press(".vwc-open", "Customers, All");
    assert.equal(await app.run("document.querySelectorAll('.vwc-opt').length"), 61);
    await app.run("(() => { const i = document.querySelector('.vwc-set input'); i.focus(); i.value = 'globex r'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()");
    await held("found", async () => J(await app.run("[...document.querySelectorAll('.vwc-opt')].map((e) => e.textContent)")) === J(["Globex Retail", "Globex Rail"]));
    assert.equal(await app.run("document.querySelector('.vwc').scrollWidth <= document.querySelector('.vwc').clientWidth"), true, "a long name wraps");
  });

  test("a View with no settings has its last versions, one undone by a press; Describe a change opens an unsent brief", async () => {
    await open("plain-view", true);
    assert.deepEqual(await app.run("[...document.querySelectorAll('.vwc-g > h3')].map((e) => e.textContent)"), ["Changes"]);
    assert.deepEqual(await app.run("[...document.querySelectorAll('.vwc-v')].map((r) => r.querySelector('.vwc-vn').textContent + ' ' + r.querySelector('.vwc-vw').textContent)"), ["v4 Sorted by priority", "v3 Days open", "v2 Owner column"]);
    assert.equal(await app.run("!!document.querySelector('.vwc-lin')"), false, "no lineage of a built-in");
    // Right to left: the name beside its number, the time at the row's other end (its Undo past it).
    await app.run("(document.documentElement.setAttribute('dir', 'rtl'), true)");
    await sleep(400);
    const [li, vn, vw, va] = await Promise.all(["", " .vwc-vn", " .vwc-vw", " .vwc-va"].map((s) => box(`.vwc-v:nth-child(2)${s}`)));
    assert.ok(Math.abs(va.x - li.x) <= 1 && vn.x - vw.r <= 14 && Math.abs(vn.r - li.r) <= 1, J({ li, vn, vw, va }));
    await app.run("(document.documentElement.removeAttribute('dir'), true)");
    await sleep(300);
    await press(".vwc-undo", "Undo to v3");
    await held("back to v3, as a new one", () => row("plain-view").version === 5 && row("plain-view").versions.at(-1).reverted_from === 3);
    await press(".vwc-open", "All versions");
    await app.until("!!document.querySelector('.vw-history li')", 5000);
    await key("Escape");
    await sleep(400);
    assert.equal(await panel(), true, "the sheet's Escape is its own");
    await press(".vwc-f .u-btn", "Describe a change");
    await held("a new discussion", async () => /\/new$/.test(await hash()));
    await held("with its brief, not sent", () => app.run("/Not sent/.test(document.body.textContent) && document.body.textContent.includes('Open bugs')"));
  });

  test("a View's own route is kept as the panel opens and closes", async () => {
    await open("release-tracker");
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "view", slug: "release-tracker", params: { tab: "a" } } }, { replace: true }), true)`);
    await press(".vwc-btn", "Customize");
    assert.match(await hash(), /release-tracker\/customize\?tab=a$/);
    await inFrame("(pill.route.set({ tab: 'b' }), true)");
    await held("written over the panel's address", async () => /customize\?tab=b$/.test(await hash()));
    await app.run("(history.back(), true)");
    await held("closed, the route as the View has it", async () => /release-tracker\?tab=b$/.test(await hash()));
    // Closed by its `×`, after the View moved on: one Back then leaves the View.
    await go({ kind: "views" });
    await sleep(300);
    await go({ kind: "view", slug: "release-tracker", params: { tab: "a" } });
    await ready();
    await press(".vwc-btn", "Customize");
    await held("open", panel);
    await inFrame("(pill.route.set({ tab: 'b' }), true)");
    await held("moved on", async () => /customize\?tab=b$/.test(await hash()));
    await press(".vwc .u-ib", "Close");
    await held("closed", async () => !(await panel()) && /release-tracker\?tab=b$/.test(await hash()));
    await sleep(500);
    await app.run("(history.back(), true)");
    await held("the screen before the View", async () => /\/views$/.test(await hash()));
    // A link to the View at a route of its own, the panel open: that route is where it goes.
    await open("release-tracker", true);
    await go({ kind: "view", slug: "release-tracker", params: { tab: "c" } });
    await held("there", async () => /release-tracker\?tab=c$/.test(await hash()) && !(await panel()));
    await sleep(500);
    assert.match(await hash(), /release-tracker\?tab=c$/);
    assert.deepEqual(await inFrame("pill.route.get?.() ?? pill.route.params ?? { tab: 'c' }"), { tab: "c" });
  });

  test("Customize is in a View's row menus, never a pin's, and never beside Edit with agent", async () => {
    await open("release-tracker");
    const lines = () => app.run("[...document.querySelectorAll('[role=menuitem]')].filter((e) => e.getClientRects().length).map((e) => e.textContent.trim())");
    await press(".vw-more", "View actions");
    assert.deepEqual((await lines()).filter((x) => /Edit with agent|Customize/.test(x)), []);
    await key("Escape");
    await go({ kind: "views" });
    await app.until("document.querySelectorAll('.vw-index .vw-open').length > 3", 10_000);
    await press(".vw-index button", "Actions for Open bugs");
    assert.deepEqual((await lines()).slice(0, 2), ["Open", "Customize"]);
    await press("[role=menuitem]", "Customize");
    await held("opened with it", async () => /plain-view\/customize$/.test(await hash()));
    await app.run("(history.back(), true)");
    await held("Back closes it first", async () => /plain-view$/.test(await hash()));
    // The sidebar's row: a right click.
    const b = await box(`.col [data-view="${row("weekly-digest").id}"]`).then((x) => x ?? box(".col [data-view-menu]"));
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: b.x + 40, y: b.y + b.h / 2, button: "right", buttons: type === "mousePressed" ? 2 : 0, clickCount: 1 });
    await sleep(400);
    assert.ok((await lines()).includes("Customize"), J(await lines()));
    await key("Escape");
  });

  test("a phone's sheet: Half with settings and Compact without, the View live over it, and a way down a step at a time", async () => {
    await size(390, 844, true);
    try {
      await open("release-tracker");
      const same = await mark();
      const btn = await box(".vwc-btn");
      assert.ok(btn.w >= 44 && btn.h >= 44, J(btn));
      await press(".vwc-btn", "Customize");
      await held("Half", async () => (await detent()) === "half");
      await sleep(500);
      const [p, host] = [await box(".vwc"), await box(".vw-host")];
      assert.ok(Math.abs(p.h / host.h - 0.56) < 0.01 && Math.abs(p.b - host.b) <= 1 && p.w === host.w, J({ p, host }));
      const view = await box(".vw-canvas > iframe");
      // Nothing dimmed or inert: a finger over the View is the View's.
      assert.equal(await app.run("document.elementFromPoint(195, 200)?.matches('iframe') && !document.querySelector('.vw-canvas').closest('[inert]')"), true);
      for (const t of await app.run("[...document.querySelectorAll('.vwc button, .vwc [role=radio], .vwc input')].filter((e) => e.getBoundingClientRect().height > 2 && !e.matches('.u-switch, .vwc-grab')).map((e) => { const b = e.getBoundingClientRect(); return [e.getAttribute('aria-label') ?? e.textContent, Math.round(b.height)]; })")) assert.ok(t[1] >= 44 || t[0] === "Stale after, days", J(t));
      // Pulled down by its top: Compact, the View standing over it, not laid out again.
      await drag({ x: 195, y: p.y + 10 }, { x: 195, y: p.y + 220 }, true);
      assert.equal(await detent(), "compact");
      const low = await box(".vwc");
      assert.deepEqual(await box(".vw-canvas > iframe"), view);
      assert.ok(Math.abs(view.b - low.y) <= 1, J({ view, low }));
      await drag({ x: 195, y: low.y + 10 }, { x: 195, y: low.y - 260 }, true);
      assert.equal(await detent(), "half", "and pulled up again");
      // Back: Half to Compact, Compact to closed.
      await app.run("(history.back(), true)");
      await held("Back goes to Compact", async () => (await detent()) === "compact");
      assert.match(await hash(), /customize$/);
      await sleep(500);
      await app.run("(history.back(), true)");
      await held("then closes it", async () => !(await panel()));
      await same("a sheet all along");
      await press(".vwc-btn", "Customize");
      await held("Half again", async () => (await detent()) === "half");
      await key("Escape");
      assert.equal(await detent(), "compact");
      await sleep(500);
      const c = await box(".vwc");
      await drag({ x: 195, y: c.y + 10 }, { x: 195, y: c.y + 120 }, true);
      await held("pulled away", async () => !(await panel()));
      // The bar's own button closes it in one press, as its `×` does.
      await press(".vwc-btn", "Customize");
      await held("Half", async () => (await detent()) === "half");
      await sleep(500);
      await press(".vwc-btn", "Customize");
      await held("closed in one", async () => !(await panel()));
      assert.equal(await app.run("document.querySelector('.vwc-btn').getAttribute('aria-expanded')"), "false");
      await open("plain-view");
      await press(".vwc-btn", "Customize");
      await held("Compact", async () => (await detent()) === "compact");
      // One with Refresh has no room in its bar: first in the menu, a rule under it.
      await open("with-refresh");
      assert.equal(await app.run("!!document.querySelector('.vwc-btn')"), false);
      await press(".vw-more", "View actions");
      await sleep(400);
      assert.equal(await app.run("(() => { const m = document.querySelector('.u-menu-sheet'); const [first, second] = [...m.querySelectorAll('[role=menuitem], .u-menu-r')]; return first.textContent.trim() + '|' + second.matches('.u-menu-r') + '|' + /Edit with agent/.test(m.textContent); })()"), "Customize|true|false");
      await press("[role=menuitem]", "Customize");
      await held("opened", panel);
    } finally {
      await size(1440, 900);
    }
  });

  test("in High Contrast no clear border of the panel's is drawn, and a number's step has its edge inside the pill", async () => {
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] });
    try {
      for (const [w, h, touch] of [[1440, 900, false], [834, 1194, true], [390, 844, true]]) {
        const where = `${w}x${h}`;
        await size(w, h, touch);
        await open("release-tracker", true);
        await app.until("!!document.querySelector('.vwc-num > .u-ib')", 10_000);
        assert.equal(await app.run("matchMedia('(forced-colors: active)').matches"), true, where);
        const rings = await app.run(`[...document.querySelectorAll('.vwc :is(button, input, .vwc-num, .u-seg), .vw-screen .vwc-btn')].filter((e) => e.getClientRects().length).flatMap((e) => { const s = getComputedStyle(e); return ["Top", "Right", "Bottom", "Left"].some((k) => parseFloat(s["border" + k + "Width"]) >= 2 && !/, 0\\)$/.test(s["border" + k + "Color"])) ? [e.className + " " + s.borderColor] : []; })`);
        assert.deepEqual(rings, [], `${where}: a clear border drawn`);
        // Held down and let go of elsewhere: nothing is set.
        await app.run("(document.querySelector('.vwc-num').scrollIntoView({ block: 'center' }), true)");
        await sleep(200);
        const b = await box(".vwc-num > .u-ib:last-of-type");
        const at = { x: b.x + b.w / 2, y: b.y + b.h / 2 };
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
        await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", buttons: 1, clickCount: 1 });
        // Its edge comes in over 0.16s (pointer-hover.css): read once it is there.
        await sleep(400);
        const held = await app.run(`(() => { const e = document.querySelector(".vwc-num > .u-ib:last-of-type"), n = e.parentElement, s = getComputedStyle(e), t = getComputedStyle(n), a = e.getBoundingClientRect(), b = n.getBoundingClientRect(); return { down: e.matches(":active"), edge: !/^rgba\\(\\d+, \\d+, \\d+, 0\\)/.test(s.boxShadow), past: a.top < b.top + parseFloat(t.borderTopWidth) - 0.5, pill: !/^(none|rgba\\(\\d+, \\d+, \\d+, 0\\))/.test(t.boxShadow) }; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2, button: "left", buttons: 1 });
        await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: 2, y: 2, button: "left", buttons: 0, clickCount: 1 });
        assert.deepEqual(held, { down: true, edge: !touch, past: touch, pill: true }, `${where}: a step held down`);
      }
    } finally {
      await app.send("Emulation.setEmulatedMedia", { features: [] });
      await size(1440, 900);
    }
  });

  test("a phone's bar with the line down: the project by its tile beside Customize, and a hidden View's crumbs all named", { timeout: 200_000 }, async () => {
    const { shown, long, hidden } = await barsReconnecting();
    assert.equal(shown.button, true);
    // A name as long as `Release readiness` is whole beside the word; a longer one is cut, and never lies over the trail.
    assert.deepEqual([shown.cut, long.cut, long.button], [false, true, true], J({ shown, long }));
    for (const bar of [shown, long, hidden]) assert.ok(bar.before >= 3.5 && bar.after >= 11.5, `4px after the chevron, 12 before the word: ${J({ shown, long, hidden })}`);
    assert.deepEqual(shown.crumbs, [{ says: "Cobalt", named: false, tile: true }]);
    assert.ok(hidden.crumbs.length > 1 && hidden.crumbs.every((c) => c.named || c.tile), J(hidden));
    assert.ok(hidden.crumbs.some((c) => c.says === "Views" && c.named), J(hidden));
  });

  test("a narrow pop-out gone on from a long-titled thread, the line down: the thread's crumb gives way, never the View's name or its buttons", { timeout: 200_000 }, async () => {
    const title = "Compare the regional renewal forecasts with last year's signed contracts and write up every difference for the board";
    const thread = rows(app.hub, "thread").find((t) => t.project === project && t.title && !t.parent && t.state !== "archived").id;
    cmd(app.hub, "thread.rename", { thread, title });
    // The query is another each time, so the address is loaded, never only its hash changed.
    const load = async (query, at, there) => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?${query}at=${Date.now()}${at}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector(${J(there)}) && __pill.the().status.caughtUp === true`, 30_000);
    };
    await size(420, 800);
    try {
      await load("popout=1&", `#/p/${project}/t/${thread}`, ".app.r27.popout.phn");
      await held("the thread it was opened on", async () => (await text("#th-title"))?.includes(title));
      await go({ kind: "view", slug: "odd-settings" });
      await ready();
      const pid = hubPid(app.hub);
      process.kill(pid, "SIGSTOP");
      try {
        await app.until("!!document.querySelector('.vw-screen .u-bar .sy-st:not([hidden])')", 90_000);
        const [crumb, name, customize, more] = [await text(".vw-screen .u-cr-it .u-cr-l"), await box(".vw-screen .u-bar-t"), await box(".vw-screen .vwc-btn"), await box(".vw-screen .vw-more")];
        const seen = J({ crumb, name, customize, more });
        assert.equal(crumb, title, "the way back to the thread, by its whole title");
        assert.ok(name.w > 0, `the View's name is seen: ${seen}`);
        for (const b of [customize, more]) assert.ok(b.w > 0 && b.x >= 0 && b.r <= 420, `inside the window: ${seen}`);
      } finally {
        process.kill(pid, "SIGCONT");
        await app.until("__pill.the().status.line === 'open' && __pill.the().status.caughtUp === true", 60_000);
      }
    } finally {
      await size(1440, 900);
      await load("", "#/", ".col");
    }
  });

  test("a version that adds settings brings them into the open panel, with what is kept", async () => {
    await open("plain-view", true);
    cmd(app.hub, "sidebar_page.upsert", { project, slug: "plain-view", title: "Open bugs", html: trackerHtml(), note: "Settings" });
    await held("they are there", () => app.run("document.querySelectorAll('.vwc-g').length === 4"), 20_000);
  });

  test("a renamed setting is as it was chosen last, under whichever name: the panel, the View and the hub say the same", async () => {
    const put = (html, note) => cmd(app.hub, "sidebar_page.upsert", { project, slug: "renamed", title: "Renamed", html, note });
    const set = (change) => cmd(app.hub, "sidebar_page.customize", { page: row("renamed").id, set: change });
    const [before, after] = [renamedHtml("start"), renamedHtml("opens", ["start"])];
    put(before, "First");
    set({ start: "beta" });
    put(after, "Renamed");
    set({ opens: "gamma" });
    // The first version brought back, another chosen under its name, then the later one again.
    put(before, "Back");
    set({ start: "beta" });
    put(after, "Again");
    assert.deepEqual(custom("renamed"), { opens: "gamma", start: "beta" }, "both are kept");
    await open("renamed", true);
    const panelSays = () => app.run("document.querySelector('.vwc [role=radio][aria-checked=true]')?.textContent");
    const hubSays = () => hubRead(app.hub, "sidebar_page.read", { page: row("renamed").id }).customize?.values;
    assert.deepEqual(hubSays(), { opens: "beta" });
    await held("the panel", async () => (await panelSays()) === "Beta");
    await held("the View", async () => (await inFrame("document.getElementById('h').textContent")) === "beta");
    // Changed here, neither older one holds again.
    await press(".vwc [role=radio]", "Alpha");
    await held("kept", () => J(custom("renamed")) === "{}");
    await sleep(500);
    assert.deepEqual([await panelSays(), hubSays() ?? {}], ["Alpha", {}]);
  });

  test("nothing it does is an error", async () => {
    assert.deepEqual((app.said ?? []).filter((l) => /error|Uncaught/i.test(String(l?.text ?? l)) && /customize|vwc|solid/i.test(String(l?.text ?? l))), []);
  });
});

describe("a hub that does not offer it", () => {
  const stop = new AbortController();
  before(() => start("-view_customize,view_data_contracts,views_ux_v2,view_references", stop.signal), { timeout: 240_000 });
  after(async () => {
    await app?.close();
    stop.abort();
  });

  test("nothing of it is there: no button, no menu line, no panel at its address, and the page runs as published", async () => {
    await open("release-tracker", true);
    assert.equal(await app.run("document.querySelectorAll('.vwc, .vwc-btn, [data-customize], [data-view-menu]').length"), 0);
    assert.equal(await app.run("document.querySelector('.vw-host').getAttribute('style')"), null);
    assert.equal(await app.run("document.querySelector('.app.r27').classList.contains('sb-off')"), false);
    assert.equal(await inFrame("document.getElementById('pill-customize').textContent.includes('\"values\"')"), false);
    await press(".vw-more", "View actions");
    const lines = await app.run("[...document.querySelectorAll('[role=menuitem]')].filter((e) => e.getClientRects().length).map((e) => e.textContent.trim())");
    assert.deepEqual(lines, ["Edit with agent", "History", "About this view", "Rename", "Move to…", "Copy link", "Hide from sidebar", "Delete view"]);
    await key("Escape");
    await go({ kind: "views" });
    await app.until("document.querySelectorAll('.vw-index .vw-open').length > 3", 10_000);
    await press(".vw-index button", "Actions for Open bugs");
    assert.equal(await app.run("[...document.querySelectorAll('[role=menuitem]')].some((e) => e.textContent.trim() === 'Customize')"), false);
    await key("Escape");
  });

  test("a phone's bar with the line down keeps every crumb's name, as before", { timeout: 200_000 }, async () => {
    const { shown, hidden } = await barsReconnecting();
    for (const bar of [shown, hidden]) assert.ok(!bar.button && bar.crumbs.length > 0 && bar.crumbs.every((c) => c.named), J(bar));
  });
});
