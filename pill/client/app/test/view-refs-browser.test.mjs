// A View named in a message, on the real app against a real hub (demo/run.mjs), a mouse at 1440, a finger at 834 and 390:
//   - @ lists Views beside threads, outcomes and tasks, found by a name of several words, each with its own icon; taken, it
//     is a chip at the caret, sent as `[[pill:ref:view:spg_…]]`, drawn in the message as a chip that opens the View, and
//     whose card says where it sits and stands, its version and when it changed.
//   - A sidebar row dragged over the rows is put in order; dragged off them it is a reference: a chip in the composer (as
//     Chrome's own drag, as WebKit hands one over, on the pointer, under a held finger), a new discussion with it on a
//     project of the rail. A pinned Wiki doc is dragged as the doc. Alt+Arrow still moves a row; a click still opens it.
//   - All views' rows and the open View's name drag the same way, their buttons still pressed.
//   - A mouse's drag carries the same chip a finger's does, never the row; the project it is over is a step of tone, the
//     open one's too, with no line round it; under a finger the chip stands over the fingertip.
//   - The prompt docked over its long answer, and Attach reference's window, name a View as its chip does; a card says a
//     View Suggested, Hidden or Home's.
//   - A View's own icon (a brand's mark, an SVG, a picture) is drawn everywhere one is named: its row, the @ list, the
//     chip in the words and in the message, its card, what a drag carries, Attach reference and a Wiki doc's words, a
//     step deeper where the theme would lose it; on a hub that keeps none, its stroke in each, and nothing of it said.
//   - A View's chip in a message just sent stays the chip it is while the hub is silent and what it waits on is said under
//     it, in a thread left and opened again, as the hub's own copy takes its place, and by its name in the queue.
//   - A sealed project's View is refused in plain words, the draft kept; a hub that does not offer the part shows none,
//     and its rows are still put in order.
// `VIEW_REF_SHOTS=<dir>` keeps a picture of each surface, Dark and Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, ownThread } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { TALL_ASK, told } from "./deliverables-inline-seed.mjs";
import { hubPid } from "./hub-pid.mjs";
import { LINE_BACK, LINE_SAYS, SENT } from "./send-glide-fixture.mjs";
import { seedBadges } from "./view-badges-seed.mjs";
import { seedViews, viewHtml } from "./views-seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const built = (() => {
  try {
    return statSync(HUB).isFile();
  } catch {
    return false;
  }
})();
const skip = process.env.CHROME && built ? false : "needs CHROME and a built pill-hub";
const SHOTS = process.env.VIEW_REF_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

const MSG = `document.querySelector('form.comp #msg')`;
const VALUE = `(${MSG}?.value ?? null)`;
const RING = `!!document.querySelector('form.comp.drop')`;
const GHOST = `document.querySelector('.ref-ghost')`;
const LIST = `document.querySelector('[data-slot=trigger-menu-content][data-open]')`;
const VIEWS = `[...(${LIST}?.querySelectorAll('.mng:not([hidden])') ?? [])].find((g) => g.querySelector('.mng-lbl')?.textContent === 'Views')`;
const SHOWN = `[...(${VIEWS}?.querySelectorAll('[role=option]') ?? [])].filter((o) => o.getClientRects().length)`;
const ROW = (id) => `.col li.vw-li:has(> [data-view="${id}"])`;
const ORDER = `[...document.querySelectorAll('.col li.vw-li > [data-view]')].map((b) => b.dataset.view)`;
const TOKEN = (kind, id) => `[[pill:ref:${kind}:${id}]]`;
const CARD = `document.querySelector('.ehc[data-open]')`;

/** The page's own drag, as the browser sends one (`degraded`: as WebKit hands it over, its own types left out). */
const INSTALL = `(() => {
  // What the last presses did, for a failure's message.
  window.__presses = [];
  for (const t of ['pointerdown', 'pointerup', 'pointercancel', 'touchstart', 'touchend', 'click', 'contextmenu', 'dragstart']) window.addEventListener(t, (e) => { window.__presses.push(t + ' ' + Math.round(performance.now()) + ' ' + String(e.target.closest?.('[data-view]')?.textContent ?? e.target.className)); window.__presses.splice(0, window.__presses.length - 16); }, true);
  const hide = (t) => t.startsWith('application/x-pill-');
  const strip = (dt) => ({ get types() { return Array.from(dt.types).filter((t) => !hide(t)); }, getData: (t) => (hide(t) || t === 'text/html' ? '' : dt.getData(t)), get files() { return dt.files; }, get items() { return dt.items; }, get dropEffect() { return dt.dropEffect; }, set dropEffect(v) { dt.dropEffect = v; }, get effectAllowed() { return dt.effectAllowed; } });
  const fire = (el, type, dt, x, y, degraded, from) => { const ev = new DragEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, dataTransfer: dt, relatedTarget: from ?? null }); if (degraded) Object.defineProperty(ev, 'dataTransfer', { value: strip(dt) }); return el.dispatchEvent(ev); };
  const tick = () => new Promise((r) => setTimeout(r, 0));
  window.__dnd = async (src, x, y, { degraded = false, drop = true } = {}) => {
    const s = document.querySelector(src);
    if (!s) return { error: 'no source ' + src };
    const r = s.getBoundingClientRect(), dt = new DataTransfer();
    let effect = 'none';
    Object.defineProperty(dt, 'dropEffect', { configurable: true, get: () => effect, set: (v) => (effect = v) });
    if (!fire(s, 'dragstart', dt, r.left + 8, r.top + r.height / 2)) return { error: 'the drag was refused' };
    await tick();
    const t = document.elementFromPoint(x, y);
    fire(t, 'dragenter', dt, x, y, degraded);
    const accepted = !fire(t, 'dragover', dt, x, y, degraded);
    await tick();
    const got = { accepted, effect, ring: ${RING}, line: document.querySelector('.col li.vw-li[data-drop]')?.dataset.drop ?? null, on: t.id || t.className };
    if (drop) fire(t, 'drop', dt, x, y, degraded);
    fire(s, 'dragend', dt, x, y);
    await tick();
    return { ...got, after: { ring: ${RING}, line: !!document.querySelector('.col li.vw-li[data-drop]'), lifted: !!document.querySelector('.col li.vw-li[data-lifted]'), dragging: document.documentElement.dataset.dragging ?? null } };
  };
  return true;
})()`;
const REST = { ring: false, line: false, lifted: false, dragging: null };

const at = (app, sel, fx = 0.4, fy = 0.5) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return { x: Math.round(r.left + r.width * ${fx}), y: Math.round(r.top + r.height * ${fy}) }; })()`);
const mouse = (app, type, p, extra = {}) => app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, ...extra });
const touch = (app, type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p.x, y: p.y, id: 1 }] : [] });
const between = (a, b, i, n) => ({ x: a.x + ((b.x - a.x) * i) / n, y: a.y + ((b.y - a.y) * i) / n });
const clear = (app) => app.run(`(${MSG}.value = '', true)`);
const typed = async (app, text) => {
  await app.run(`(${MSG}.value = '', ${MSG}.focus(), true)`);
  // A key at a time, as a person types: the list opens on the @ and narrows with each letter, a space among them too.
  for (const letter of text) {
    await app.send("Input.insertText", { text: letter });
    await sleep(25);
  }
};
const CODES = { Enter: 13, Escape: 27, ArrowUp: 38, ArrowDown: 40 };
const key = async (app, name, modifiers = 0) => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: CODES[name], modifiers });
};
const seen = (app, what) => async (e) => {
  throw new Error(`${e.message}: ${J(await app.run(what).catch((x) => String(x)))}`);
};

/** A row pressed at `from` and dragged to `to` with no drag of the browser's own (an iPad's trackpad); a finger holds it first. */
async function onPointer(app, from, to, { finger = false, release = true } = {}) {
  await app.run(`(() => { for (const e of document.querySelectorAll('[draggable=true]')) { e.dataset.was = '1'; e.setAttribute('draggable', 'false'); } return true; })()`);
  if (finger) {
    await touch(app, "touchStart", from);
    await sleep(450);
  } else {
    await mouse(app, "mouseMoved", from);
    await mouse(app, "mousePressed", from, { button: "left", buttons: 1, clickCount: 1 });
  }
  for (let i = 1; i <= 14; i++) {
    const p = between(from, to, i, 14);
    if (finger) await touch(app, "touchMove", p);
    else await mouse(app, "mouseMoved", p, { button: "left", buttons: 1 });
    await sleep(16);
  }
  const during = await app.run(`({ ghost: !!${GHOST}, mode: ${GHOST}?.dataset.mode ?? null, mark: ${GHOST}?.querySelector('use')?.getAttribute('href') ?? null, ring: ${RING}, line: document.querySelector('.col li.vw-li[data-drop]')?.dataset.drop ?? null })`);
  const end = async () => {
    if (finger) await touch(app, "touchEnd");
    else await mouse(app, "mouseReleased", to, { button: "left", buttons: 0, clickCount: 1 });
    await sleep(80);
    await app.run(`(() => { for (const e of document.querySelectorAll('[data-was]')) { delete e.dataset.was; e.setAttribute('draggable', 'true'); } return true; })()`);
  };
  if (release) await end();
  return { ...during, end };
}

/** The app on a demo hub told to offer these parts by name beside its track's own. */
async function appOn(features, opts) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    return await openApp(opts);
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
/** With the Views' own icons and badges, as a hub that offers a reference to one does; `PLAIN`: one that keeps neither. */
const OFFERED = "composer_ux_v2,view_references,sidebar_view_badges";
const PLAIN = "composer_ux_v2,view_references,-sidebar_view_badges";
const READY = `typeof __pill !== 'undefined' && __pill.the().hasFeature('view_ref')`;

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true },
];

for (const d of DEVICES)
  test(`${d.name}: a View cited with @, dragged from the sidebar and put in order there, sent, hovered and opened`, { skip, timeout: 600_000 }, async (t) => {
    const app = await appOn(OFFERED, { width: d.width, height: d.height, hover: !d.touch, quiet: true, signal: t.signal });
    await app.listen();
    try {
      if (d.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const w = seedViews(app.hub);
      assert.ok(w.project, w.said.join("; "));
      cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug: "flaky-tests", title: "Flaky tests by owner", icon: "clock", html: viewHtml("Flaky tests", [["Uploads", "3"]]), status: "draft" });
      const pages = () => rows(app.hub, "sidebar_page");
      const viewOf = (slug, project = w.project) => pages().find((v) => v.slug === slug && (v.project ?? null) === project);
      const board = viewOf("release-board");
      assert.ok(board, w.said.join("; "));
      const project = w.project;
      const goTo = (screen, p = project) => app.run(`(__pill.go(${J({ project: p, screen })}), true)`);
      const theme = async (mode) => {
        await app.run(`(localStorage.setItem('pill.theme', ${J(mode)}), true)`);
        await app.send("Page.reload", {});
        await sleep(500);
        await app.until(`typeof __pill !== 'undefined' && __pill.the().hasFeature('view_ref')`, 30_000);
        await app.run(INSTALL);
      };
      const shot = async (what, mode) => {
        if (!SHOTS) return;
        await app.until(`!document.querySelector('.u-toast-item')`, 8_000).catch(() => {});
        await sleep(300);
        await app.shot(join(SHOTS, `${d.name}-${mode}-${what}.png`));
      };
      const away = () => (d.touch ? null : mouse(app, "mouseMoved", { x: 4, y: 4 }));
      const thread = (await (await theme("dark"), ownThread(app, "Release checks", project))).id;
      const openThread = async () => {
        await goTo({ kind: "thread", id: thread });
        await app.until(`location.hash.includes(${J(thread)}) && !!${MSG}`, 20_000);
      };
      /** Where the sidebar's rows are: beside the thread, or (a phone) the project's own list. */
      const openRows = async () => {
        if (d.name === "phone") await goTo({ kind: "none" });
        await app.until(`${ORDER}.length >= 3`, 20_000).catch(seen(app, `({ hash: location.hash, order: ${ORDER} })`));
        await sleep(300);
      };

      for (const mode of ["dark", "light"]) {
        const first = mode === "dark";
        if (!first) await theme(mode);
        await openThread();

        step(`${d.name} ${mode}: @ lists Views, three before a name is typed`);
        await typed(app, "Check @");
        await app.until(`!!(${VIEWS})`, 15_000).catch(seen(app, `({ list: ${LIST}?.textContent ?? null, value: ${VALUE} })`));
        const before = await app.run(`${SHOWN}.map((o) => ({ title: o.querySelector('.pkn').textContent, where: o.querySelector('.pka').textContent, icon: o.querySelector('use').getAttribute('href') }))`);
        assert.ok(before.length > 0 && before.length <= 3 && before.every((v) => v.where === before[0].where), `this project's own, three at most: ${J(before)}`);
        assert.ok((await app.run(`${LIST}.querySelector('[role=listbox]').getAttribute('aria-label')`)).endsWith("tasks and views"));
        await app.run(`(${VIEWS}.scrollIntoView({ block: 'nearest' }), true)`);
        await shot("1-at-menu", mode);

        step(`${d.name} ${mode}: a name of several words finds it, suggested ones too; Enter puts the chip at the caret`);
        await typed(app, "Check @Flaky tests by");
        await app.until(`${SHOWN}.length === 1`, 10_000).catch(seen(app, `${LIST}?.textContent ?? null`));
        assert.deepEqual(await app.run(`${SHOWN}.map((o) => [o.querySelector('.pkn').textContent, o.querySelector('.pka').textContent.includes('Suggested'), o.querySelector('.pkm').textContent, o.querySelector('use').getAttribute('href')])`), [["Flaky tests by owner", false, "Suggested", "#i-clock"]]);
        await typed(app, "Check @release b");
        await app.until(`${SHOWN}.some((o) => o.querySelector('.pkn').textContent === 'Release board')`, 10_000);
        await shot("2-at-filter", mode);
        if (d.touch) await app.run(`(${SHOWN}.find((o) => o.querySelector('.pkn').textContent === 'Release board').click(), true)`);
        else await key(app, "Enter");
        await app.until(`(${VALUE} ?? '').includes(${J(TOKEN("view", board.id))})`, 5_000).catch(seen(app, VALUE));
        assert.ok((await app.run(VALUE)).startsWith(`Check ${TOKEN("view", board.id)}`), "in place of the @ and what was typed");
        const chip = `document.querySelector('form.comp #msg .ich[data-kind=view]')`;
        assert.deepEqual(await app.run(`[${chip}.querySelector('.icht').textContent.trim(), ${chip}.querySelector('use').getAttribute('href')]`), ["Release board", "#i-kanban"]);
        await app.send("Input.insertText", { text: "before the release" });
        await away();
        await shot("3-chip-in-composer", mode);

        step(`${d.name} ${mode}: sent, it is a chip that says and opens the View`);
        await app.run(`(document.querySelector('form.comp').requestSubmit(), true)`);
        const sent = `[...document.querySelectorAll('.th button.ech[data-entity="${board.id}"]')].at(-1)`;
        await app.until(`!!${sent}`, 20_000).catch(seen(app, `({ value: ${VALUE}, th: document.querySelector('.th')?.textContent.slice(-400) })`));
        assert.equal(await app.run(`${sent}.querySelector('use').getAttribute('href')`), "#i-kanban", "its own icon");
        await app.run(`(${sent}.scrollIntoView({ block: 'center' }), true)`);
        await sleep(400);
        const said = rows(app.hub, "thread").find((x) => x.id === thread);
        assert.ok(said, "the thread is there");
        if (!d.touch) {
          // Its copy may land in place of the message drawn as sent, and the thread scroll under the pointer, as it is
          // hovered: found and hovered again then. A card that closes for anything else is a fault.
          let card = null;
          for (let tries = 0; !card; tries++) {
            assert.ok(tries < 6, "its card opens under the mouse, and stays");
            await app.run(`(${sent}.scrollIntoView({ block: 'center' }), true)`);
            await sleep(200);
            const c = await app.run(`(() => { const el = (window.__hovered = ${sent}); const r = el.getBoundingClientRect(); window.__hoveredAt = [r.left, r.top]; return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
            await mouse(app, "mouseMoved", { x: c.x, y: c.y + 60 });
            await mouse(app, "mouseMoved", c);
            const open = await app.until(`!!${CARD}?.querySelector('.ehb[data-kind=view]')`, 2_500).then(() => true, () => false);
            if (!open) continue;
            await sleep(400);
            card = await app.run(`!${CARD} ? null : ({ kind: ${CARD}.querySelector('.ehk').textContent, project: ${CARD}.querySelector('.ehpn')?.textContent, state: ${CARD}.querySelector('.ehs').textContent, tone: ${CARD}.querySelector('.ehs').dataset.tone, title: ${CARD}.querySelector('.eht').textContent, icon: ${CARD}.querySelector('.eht use').getAttribute('href'), facts: [...${CARD}.querySelectorAll('.ehf')].map((f) => [f.querySelector('dt').textContent, f.querySelector('dd').textContent.trim()]) })`);
            if (card) break;
            const why = await app.run(`(() => { const r = __hovered.getBoundingClientRect(); return { replaced: !__hovered.isConnected, moved: Math.abs(r.left - __hoveredAt[0]) > 2 || Math.abs(r.top - __hoveredAt[1]) > 2 }; })()`);
            assert.ok(why.replaced || why.moved, `its card closed under a mouse at rest on it: ${J(why)}`);
            step(`${d.name} ${mode}: hovered again, its chip ${why.replaced ? "replaced by the hub's copy" : "moved"} under the mouse`);
          }
          assert.deepEqual([card.kind, card.state, card.title, card.icon], ["View", "Pinned", "Release board", "#i-kanban"], J(card));
          assert.ok(card.project && card.tone === "muted", `where it is, and Pinned said quietly: ${J(card)}`);
          assert.deepEqual([card.facts[0], card.facts.map((f) => f[0])], [["Version", "v1"], ["Version", "Updated"]], J(card));
          await shot("4-hover-card", mode);
          await away();
        } else await shot("4-sent-chip", mode);
        await app.run(`(${sent}.click(), true)`);
        await app.until(`location.hash.endsWith('/view/release-board')`, 10_000).catch(seen(app, "location.hash"));
        await app.until(`document.querySelector('.vw-screen .u-bar-t')?.textContent.trim() === 'Release board'`, 10_000);
        await sleep(600);
        await shot("5-opened", mode);

        // ---------------------------------------------------------------- the sidebar
        await openThread();
        // Come back to, still waiting for a turn or taken by one, it is a chip yet: never the token it was written as.
        await app.until(`!!${sent}`, 10_000).catch(seen(app, `document.querySelector('.th')?.textContent.slice(0, 600)`));
        assert.ok(!(await app.run(`document.querySelector('.th').textContent`)).includes("[[pill:"), "no token in the thread");
        await openRows();
        step(`${d.name} ${mode}: over the rows a View is put in order, the line showing where; the row never opens`);
        const order = await app.run(ORDER);
        const hash = await app.run("location.hash");
        const [a, c] = [order[0], order[2]];
        const moved = await onPointer(app, await at(app, ROW(a)), await at(app, ROW(c), 0.4, 0.8), { finger: d.touch, release: false });
        assert.deepEqual([moved.ghost, moved.mode, moved.line, moved.ring], [true, "reorder", "after", false], J(moved));
        await shot("6-reorder", mode);
        await moved.end();
        await app.until(`${ORDER}.indexOf(${J(a)}) === 2`, 10_000).catch(seen(app, ORDER));
        assert.equal(await app.run("location.hash"), hash, "nothing opened");
        assert.equal(await app.run(`!!${GHOST} || !!document.querySelector('.col li.vw-li:is([data-drop], [data-lifted])')`), false, "all of it gone");

        if (d.name !== "phone") {
          step(`${d.name} ${mode}: off the rows it is a reference, a chip in the composer`);
          await clear(app);
          const to = await at(app, "form.comp #msg", 0.5, 0.5);
          const over = await onPointer(app, await at(app, ROW(board.id)), to, { finger: d.touch, release: false });
          assert.deepEqual([over.ghost, over.mode, over.mark, over.ring, over.line], [true, null, "#i-kanban", true, null], J(over));
          await shot("7-drag-to-composer", mode);
          const was = await app.run(ORDER);
          await over.end();
          await app.until(`(${VALUE} ?? '').trim() === ${J(TOKEN("view", board.id))}`, 5_000).catch(seen(app, VALUE));
          assert.deepEqual(await app.run(ORDER), was, "never moved");
          await shot("8-dropped", mode);
          await clear(app);
        }
        if (!first || d.name === "phone") continue;

        step(`${d.name}: the browser's own drag, Chrome's and WebKit's: a chip in the words, and an order over the rows`);
        for (const degraded of [false, true]) {
          await clear(app);
          const to = await at(app, "form.comp #msg", 0.5, 0.5);
          const got = await app.run(`__dnd(${J(ROW(board.id))}, ${to.x}, ${to.y}, { degraded: ${degraded} })`);
          assert.deepEqual([got.accepted, got.effect, got.ring, got.after], [true, "copy", true, REST], J(got));
          await app.until(`(${VALUE} ?? '').trim() === ${J(TOKEN("view", board.id))}`, 5_000).catch(seen(app, VALUE));
          await clear(app);
          const now = await app.run(ORDER);
          const last = await at(app, ROW(now[1]), 0.4, 0.2);
          const put = await app.run(`__dnd(${J(ROW(now[2]))}, ${last.x}, ${last.y}, { degraded: ${degraded} })`);
          assert.deepEqual([put.accepted, put.effect, put.line, put.after], [true, "move", "before", REST], J(put));
          await app.until(`${J([now[0], now[2], now[1]])}.join() === ${ORDER}.slice(0, 3).join()`, 10_000).catch(seen(app, ORDER));
          assert.equal(await app.run(VALUE), "", "put in order, never a reference too");
        }

        step(`${d.name}: Alt+Arrow moves the focused row, and a plain press opens one`);
        const now = await app.run(ORDER);
        await app.run(`(document.querySelector('.col [data-view="${now[1]}"]').focus(), true)`);
        await key(app, "ArrowUp", 1);
        await app.until(`${ORDER}[0] === ${J(now[1])}`, 10_000).catch(seen(app, ORDER));
        // A finger's click is let go for 400 ms after a drag ends (`swallowClick`), as a drag's own release makes one.
        await sleep(500);
        const press = await at(app, ROW(board.id));
        if (d.touch) {
          await touch(app, "touchStart", press);
          await touch(app, "touchEnd");
        } else for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await mouse(app, type, press, type === "mouseMoved" ? {} : { button: "left", clickCount: 1 });
        await app.until(`location.hash.endsWith('/view/release-board')`, 10_000).catch(seen(app, `({ hash: location.hash, press: ${J(press)}, order: ${ORDER}, now: Math.round(performance.now()), presses: window.__presses, under: document.elementFromPoint(${press.x}, ${press.y})?.outerHTML.slice(0, 200) })`));

        step(`${d.name}: the open View's name onto a project of the rail starts a discussion there with it`);
        const other = app.world.projects.find((p) => p !== project);
        const rail = await at(app, `.rail button[data-project="${other}"]`, 0.5, 0.5);
        const title = await at(app, ".vw-screen .u-bar-t", 0.5, 0.5);
        if (d.touch) {
          const named = await onPointer(app, title, rail, { finger: true, release: false });
          assert.equal(named.ghost, true, `its name drags: ${J(named)}`);
          await named.end();
        } else {
          // A mouse's is the browser's own drag, which a plain press arms: never before one, so its words are still selected.
          const armed = `document.querySelector('.vw-screen .u-bar-t').draggable`;
          assert.equal(await app.run(armed), false, "no drag of its own at rest");
          await mouse(app, "mouseMoved", title);
          await mouse(app, "mousePressed", title, { button: "left", buttons: 1, clickCount: 1 });
          assert.equal(await app.run(armed), true, "armed by the press");
          const named = await app.run(`__dnd('.vw-screen .u-bar-t', ${rail.x}, ${rail.y})`);
          await mouse(app, "mouseReleased", title, { button: "left", buttons: 0, clickCount: 1 });
          assert.ok(!named.error && named.accepted, J(named));
        }
        await app.until(`location.hash.includes(${J(other)}) && !!document.querySelector('.acs .chr')`, 10_000).catch(seen(app, "location.hash"));
        assert.deepEqual(await app.run(`[...document.querySelectorAll('.acs .chr')].map((x) => [x.querySelector('.acw').textContent.trim(), x.querySelector('use').getAttribute('href')])`), [["Release board", "#i-kanban"]]);
        await app.run(`(document.querySelector('.acs .chr .ib').click(), true)`);

        step(`${d.name}: a row of All views drags as the View; its menu's button does not`);
        await goTo({ kind: "views" });
        await app.until(`!!document.querySelector('.vw-index [data-row="${board.id}"]')`, 10_000);
        await app.run(`(document.querySelector('.vw-index [data-row="${board.id}"]').closest('li').dataset.test = 'row', true)`);
        const fromMenu = await onPointer(app, await at(app, `li[data-test=row] .vw-le [data-slot$="trigger"], li[data-test=row] .vw-le button:last-of-type`, 0.5, 0.5), rail, { finger: d.touch });
        assert.equal(fromMenu.ghost, false, "a press on its actions is theirs");
        await key(app, "Escape");
        const listed = await onPointer(app, await at(app, "li[data-test=row]", 0.2, 0.5), rail, { finger: d.touch });
        assert.equal(listed.ghost, true, J(listed));
        await app.until(`location.hash.includes(${J(other)}) && !!document.querySelector('.acs .chr')`, 10_000).catch(seen(app, "location.hash"));
        await app.run(`(document.querySelector('.acs .chr .ib').click(), true)`);
      }
    } catch (e) {
      // What was on the screen as it failed, beside the pictures.
      if (SHOTS) await app.shot(join(SHOTS, `FAILED-${d.name}.png`)).catch(() => {});
      throw e;
    } finally {
      await app.close();
    }
  });

/** Attach reference's window, opened from the comment on an ask of a choice; its Views group. */
async function attachOpen(app, project, ask) {
  await app.run(`(location.hash = ${J(`#/p/${project}/inbox/${ask}`)}, true)`);
  const page = `document.querySelector('.main.akv[data-ask="${ask}"]')`;
  await app.until(`!!${page}?.querySelector('.aop-o')`, 20_000).catch(seen(app, "location.hash"));
  await app.run(`(${page}.querySelector('.aop-o input').click(), true)`);
  const clip = `${page}.querySelector('.akb .akna-clip')`;
  await app.until(`!!${clip}`, 10_000);
  await app.run(`(() => { const b = ${page}.querySelector('.akb .akb-cm'); if (b?.getClientRects().length) b.click(); return true; })()`);
  await app.until(`${clip}.getClientRects().length > 0`, 5_000);
  await app.run(`(${clip}.click(), true)`);
  const group = `[...document.querySelectorAll('.rfw .rg')].find((g) => g.querySelector('.rgl')?.textContent === 'Views')`;
  await app.until(`!!(${group})`, 15_000).catch(seen(app, `document.querySelector('.rfw')?.textContent ?? null`));
  return group;
}

/** Records what the browser is given to draw under a mouse's drag, so it can be looked at: a headless Chrome draws none. */
const RECORD = `(() => {
  const real = DataTransfer.prototype.setDragImage;
  window.__given = null;
  DataTransfer.prototype.setDragImage = function (el, x, y) { window.__given = { el: el.cloneNode(true), x, y }; return real.call(this, el, x, y); };
  return true;
})()`;
/** The recorded picture put where the browser draws it, for the pointer at `p`. */
const drawGiven = (p) => `(() => { const g = window.__given; Object.assign(g.el.style, { left: (${p.x} - g.x) + 'px', top: (${p.y} - g.y) + 'px', zIndex: 2147483647 }); g.el.id = 'given'; document.body.append(g.el); return true; })()`;

for (const d of DEVICES)
  test(`${d.name}: what is dragged and where it lands is plain to see, and every place that names a View names it alike`, { skip, timeout: 900_000 }, async (t) => {
    const app = await appOn(OFFERED, { width: d.width, height: d.height, hover: !d.touch, quiet: true, signal: t.signal });
    await app.listen();
    try {
      if (d.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const w = seedViews(app.hub);
      const project = w.project;
      cmd(app.hub, "sidebar_page.upsert", { project, slug: "flaky-tests", title: "Flaky tests by owner", icon: "clock", html: viewHtml("Flaky tests", [["Uploads", "3"]]), status: "draft" });
      const viewOf = (slug, p = project) => rows(app.hub, "sidebar_page").find((v) => v.slug === slug && (v.project ?? null) === p).id;
      const [board, flaky, hidden, home] = [viewOf("release-board"), viewOf("flaky-tests"), viewOf("old-roadmap"), viewOf("habits", null)];
      const goTo = (screen, p = project) => app.run(`(__pill.go(${J({ project: p, screen })}), true)`);
      const theme = async (mode) => {
        await app.run(`(localStorage.setItem('pill.theme', ${J(mode)}), true)`);
        await app.send("Page.reload", {});
        await sleep(500);
        await app.until(READY, 30_000);
        await app.run(INSTALL);
      };
      const shot = async (what, mode) => {
        if (!SHOTS) return;
        await app.until(`!document.querySelector('.u-toast-item')`, 8_000).catch(() => {});
        await sleep(300);
        await app.shot(join(SHOTS, `${d.name}-${mode}-${what}.png`));
      };
      await theme("dark");
      const thread = (await ownThread(app, "Release checks", project)).id;
      const ended = async (send) => {
        const row = () => rows(app.hub, "thread").find((x) => x.id === thread);
        const before = Number(row()?.last_seq ?? 0);
        send();
        for (let i = 0; i < 480; i++) {
          const r = row();
          if (r && Number(r.last_seq ?? 0) >= before + 4 && !r.turn && r.state !== "running" && r.state !== "queued") return;
          await sleep(250);
        }
        throw new Error("the turn did not end");
      };
      const PROMPT = "Check Release board before the release";
      await ended(() => cmd(app.hub, "thread.send_attached", { thread, text: `Check ${TOKEN("view", board)} before the release` }));
      for (let i = 0; i < 3; i++) await told(app.hub, thread, TALL_ASK, 100, 240_000);
      await ended(() => cmd(app.hub, "thread.send_attached", { thread, text: `Compare ${[board, flaky, hidden, home].map((v) => TOKEN("view", v)).join(" ")}` }));
      const ask = (() => {
        cmd(app.hub, "ask.raise", { title: "Which board first", context: "Both are ready and the team starts with one of them today, so a pick is needed before noon.", parts: [{ id: "v", kind: "choice", question: "Which one first?", options: [{ id: "a", label: "The release board", consequence: "Shows what is blocked." }, { id: "b", label: "The bug list", consequence: "Shows what is open." }], recommended: "a" }] }, thread);
        return rows(app.hub, "ask").find((a) => a.title === "Which board first").id;
      })();
      const openThread = async () => {
        await goTo({ kind: "thread", id: thread });
        await app.until(`location.hash.includes(${J(thread)}) && !!${MSG} && !!document.querySelector('.th article.me')`, 20_000);
        await sleep(400);
      };

      for (const mode of ["dark", "light"]) {
        if (mode !== "dark") await theme(mode);
        await openThread();

        if (!d.touch) {
          step(`${d.name} ${mode}: a card says a View Pinned quietly, Suggested and Hidden in a capsule, and Home's with its mark; no line round it`);
          const chip = (v) => `[...document.querySelectorAll('.th button.ech[data-entity="${v}"]')].at(-1)`;
          for (const [v, name, state, tone, place] of [[board, "Release board", "Pinned", "muted", null], [flaky, "Flaky tests by owner", "Suggested", "chip", null], [hidden, "Old roadmap", "Hidden", "chip", null], [home, "Habits", "Pinned", "muted", "Home"]]) {
            for (let tries = 0; ; tries++) {
              await app.until(`!!${chip(v)}`, 15_000).catch(seen(app, `document.querySelector('.th')?.textContent.slice(-500)`));
              await mouse(app, "mouseMoved", { x: 4, y: 4 });
              await sleep(400);
              await app.run(`(${chip(v)}.scrollIntoView({ block: 'center' }), true)`);
              await sleep(200);
              const c = await app.run(`(() => { const r = ${chip(v)}.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
              await mouse(app, "mouseMoved", { x: c.x, y: c.y + 60 });
              await mouse(app, "mouseMoved", c);
              if (await app.until(`${CARD}?.querySelector('.eht')?.textContent === ${J(name)}`, 2_500).then(() => true, () => false)) break;
              assert.ok(tries < 5, `the card of ${name} opens under the mouse`);
            }
            await sleep(400);
            const card = await app.run(`(() => { const c = ${CARD}, s = c.querySelector('.ehs'), g = getComputedStyle(s), i = c.querySelector('.eht .ic').getBoundingClientRect(); return { state: s.textContent, tone: s.dataset.tone, capsule: g.backgroundColor !== 'rgba(0, 0, 0, 0)' && parseFloat(g.borderTopLeftRadius) >= s.getBoundingClientRect().height / 2, border: getComputedStyle(c).borderTopWidth, icon: [i.width, i.height], place: c.querySelector('.ehpn').textContent, mark: c.querySelector('.ehp > .ic use')?.getAttribute('href') ?? null }; })()`);
            assert.deepEqual([card.state, card.tone, card.capsule, card.border, card.icon], [state, tone, tone === "chip", "0px", [16, 16]], J(card));
            assert.deepEqual([card.place === "Home", card.mark], [place === "Home", place ? "#i-home" : null], J(card));
            await shot(`10-card-${name.split(" ")[0].toLowerCase()}`, mode);
          }
          await mouse(app, "mouseMoved", { x: 4, y: 4 });
        }

        step(`${d.name} ${mode}: over its long answer, the prompt is docked by the View's name, never by its token or ID`);
        const bubble = `[...document.querySelectorAll('.th article.me')].find((a) => a.textContent.includes('before the release'))`;
        // The first message is far up a list that draws only what is near: scrolled to until it is drawn.
        for (let i = 0; i < 60 && !(await app.run(`!!${bubble}`)); i++) {
          await app.run(`(() => { const s = document.querySelector('.th .msgs'); s.dispatchEvent(new WheelEvent('wheel', { deltaY: -400, bubbles: true })); s.scrollTop -= s.clientHeight * 0.7; return true; })()`);
          await sleep(120);
        }
        await app.run(`(() => { const s = document.querySelector('.th .msgs'); s.dispatchEvent(new WheelEvent('wheel', { deltaY: 40, bubbles: true })); s.scrollTop += ${bubble}.getBoundingClientRect().bottom - s.getBoundingClientRect().top + 24; return true; })()`);
        const DOCKED = `(document.querySelector('.th .rdk-q')?.textContent ?? null)`;
        await app.until(`${DOCKED} === ${J(PROMPT)}`, 10_000).catch(seen(app, `({ docked: ${DOCKED}, bubble: ${bubble}?.textContent ?? null })`));
        await shot("9-prompt-docked", mode);

        if (d.name !== "phone") {
          await app.until(`${ORDER}.length >= 3`, 20_000);
          const others = app.world.projects.find((p) => p !== project);
          const railOf = (p) => `.rail button[data-project="${p}"]`;
          const look = (p) => app.run(`(() => { const b = document.querySelector(${J(railOf(p))}), g = getComputedStyle(b); return { on: b.classList.contains('dpo'), bg: g.backgroundColor, shadow: g.boxShadow, outline: g.outlineStyle }; })()`);
          const rest = await look(others);
          const from = await at(app, ROW(board));
          const into = await at(app, "form.comp #msg", 0.5, 0.5);
          const flat = async (over) => {
            const got = [];
            for (const p of [project, others]) {
              await over(await at(app, railOf(p), 0.5, 0.5));
              await sleep(220);
              got.push(await look(p));
            }
            assert.ok(got.every((g) => g.on && g.shadow === "none" && g.outline === "none") && got[0].bg === got[1].bg && got[1].bg !== rest.bg, `one flat step of tone, the open project's too: ${J({ rest, got })}`);
          };
          if (!d.touch) {
            step(`${d.name} ${mode}: a real mouse drag carries the View's chip, never a picture of its row, and marks what it is over`);
            await app.run(RECORD);
            await app.send("Input.setInterceptDrags", { enabled: true });
            const data = { items: [{ mimeType: "text/plain", data: "Release board" }], files: [], dragOperationsMask: 19 };
            try {
              await mouse(app, "mouseMoved", from);
              await mouse(app, "mousePressed", from, { button: "left", buttons: 1, clickCount: 1 });
              for (let i = 1; i <= 8; i++) {
                await mouse(app, "mouseMoved", { x: from.x + 4 * i, y: from.y + 2 * i }, { button: "left", buttons: 1 });
                await sleep(16);
              }
              await app.until(`!!window.__given`, 3_000).catch(seen(app, "window.__presses"));
              const given = await app.run(`({ x: __given.x, y: __given.y, chip: __given.el.firstElementChild?.className ?? null, says: __given.el.textContent, mark: __given.el.querySelector('use')?.getAttribute('href') ?? null, pad: __given.el.style.padding, left: !!document.querySelector('.ref-drag-at') })`);
              assert.deepEqual(given, { x: 0, y: 0, chip: "ref-ghost", says: "Release board", mark: "#i-kanban", pad: "14px 24px 36px 12px", left: false });
              for (const type of ["dragEnter", "dragOver"]) await app.send("Input.dispatchDragEvent", { type, ...into, data });
              await app.until(RING, 3_000);
              await app.run(drawGiven(into));
              await shot("7-mouse-drag-to-composer", mode);
              await flat(async (p) => {
                for (const type of ["dragEnter", "dragOver"]) await app.send("Input.dispatchDragEvent", { type, ...p, data });
                await app.run(drawGiven(p));
              });
              await shot("11-over-a-project", mode);
              await app.send("Input.dispatchDragEvent", { type: "dragCancel", ...into, data }).catch(() => {});
              await mouse(app, "mouseReleased", into, { button: "left", buttons: 0, clickCount: 1 });
            } finally {
              await app.send("Input.setInterceptDrags", { enabled: false }).catch(() => {});
              await app.run(`(document.querySelector('#given')?.remove(), document.querySelector(${J(ROW(board))})?.dispatchEvent(new DragEvent('dragend', { bubbles: true })), true)`);
            }
          } else {
            step(`${d.name} ${mode}: the chip a finger drags is whole in the window, and what it is over is marked`);
            const held = await onPointer(app, from, into, { finger: true, release: false });
            assert.equal(held.ghost, true, J(held));
            const chip = await app.run(`(() => { const r = ${GHOST}.getBoundingClientRect(); return { left: r.left, right: r.right, bottom: r.bottom }; })()`);
            assert.ok(chip.left >= 8 && chip.right <= d.width - 8, J({ chip, into }));
            await shot("7-finger-drag-to-composer", mode);
            await flat((p) => touch(app, "touchMove", p));
            const edge = await app.run(`(() => { const r = ${GHOST}.getBoundingClientRect(); return { left: r.left, top: r.top }; })()`);
            assert.ok(edge.left >= 8 && edge.top >= 8, J(edge));
            await shot("11-over-a-project", mode);
            // Let go over nothing that takes it: back in the thread's own words.
            await touch(app, "touchMove", { x: d.width - 40, y: 120 });
            await held.end();
          }
          await app.until(`!document.documentElement.dataset.dragging && !${GHOST}`, 3_000);
          await app.until(`!document.querySelector('.rail button.dpo')`, 2_000).catch(seen(app, `document.querySelector('.rail button.dpo')?.outerHTML.slice(0, 200) ?? null`));
        }

        step(`${d.name} ${mode}: All views`);
        await goTo({ kind: "views" });
        const listed = `.vw-index li:has([data-row="${board}"])`;
        await app.until(`!!document.querySelector(${J(listed)})`, 15_000);
        await shot("12-all-views", mode);
        assert.equal(await app.run(`document.querySelector(${J(listed)}).draggable`), d.name !== "phone");
        if (d.name === "phone") {
          const kept = await onPointer(app, await at(app, listed, 0.3, 0.5), { x: 200, y: 700 }, { finger: true });
          assert.equal(kept.ghost, false, "nowhere on a phone to drop one: a held row lifts nothing");
          await key(app, "Escape");
          await sleep(500);
        }

        step(`${d.name} ${mode}: Attach reference lists Views, a suggested one marked apart from where it is`);
        const group = await attachOpen(app, project, ask);
        await app.run(`(${group}.scrollIntoView({ block: 'end' }), true)`);
        await sleep(300);
        const row = await app.run(`(() => { const r = [...(${group}).querySelectorAll('.rr')].find((x) => x.querySelector('.rn').textContent === 'Flaky tests by owner'); const m = r.querySelector('.rwm'), a = r.getBoundingClientRect(), b = m.getBoundingClientRect(); return { where: r.querySelector('.rw').textContent, mark: m.textContent, whole: m.scrollWidth <= m.clientWidth + 1 && b.right <= a.right }; })()`);
        assert.ok(row.mark === "Suggested" && row.whole && !row.where.includes("Suggested"), J(row));
        await shot("13-attach-reference", mode);
        await key(app, "Escape");
        await sleep(300);
      }
    } catch (e) {
      if (SHOTS) await app.shot(join(SHOTS, `FAILED-look-${d.name}.png`)).catch(() => {});
      throw e;
    } finally {
      await app.close();
    }
  });

/** How a mark is drawn: its own (`mark`, `picture`) or the kit's stroke, its size, and the first paint a mark has. */
const DRAWN = (el) => `(() => { const e = ${el}; if (!e) return null; const r = e.getBoundingClientRect(); return { as: e.tagName === 'IMG' ? 'picture' : e.classList.contains('vw-emblem') ? 'mark' : 'stroke', w: Math.round(r.width), h: Math.round(r.height), paint: [e, ...e.querySelectorAll('*')].map((x) => x.getAttribute('fill')).find((f) => /^#/.test(f ?? '')) ?? null }; })()`;

for (const d of DEVICES)
  test(`${d.name}: a View's own icon is drawn in every place that names it`, { skip, timeout: 600_000 }, async (t) => {
    const app = await appOn(OFFERED, { width: d.width, height: d.height, hover: !d.touch, quiet: true, signal: t.signal });
    await app.listen();
    try {
      if (d.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const w = seedBadges(app.hub);
      assert.deepEqual(w.said, []);
      const project = w.project;
      cmd(app.hub, "sidebar_page.upsert", { project, slug: "support", title: "Support chats", icon: "message", custom_icon: { kind: "brand", brand: "whatsapp" }, html: viewHtml("Support chats", [["Waiting", "6"]]) });
      cmd(app.hub, "sidebar_page.update_meta", { page: w.id("support"), before: w.id("open-prs") });
      const [chats, prs, growth, mascot] = ["support", "open-prs", "growth", "mascot"].map((slug) => w.id(slug));
      cmd(app.hub, "wiki.write", { project, slug: "handover", title: "Handover", summary: "Who watches what", body: `Watch [view: "Support chats" (${chats})](pill-ref://view/${chats}) and ${mascot} each morning.`, change_summary: "Written" });
      const goTo = (screen) => app.run(`(__pill.go(${J({ project, screen })}), true)`);
      const theme = async (mode) => {
        await app.run(`(localStorage.setItem('pill.theme', ${J(mode)}), true)`);
        await app.send("Page.reload", {});
        await sleep(500);
        await app.until(READY, 30_000);
        await app.run(INSTALL);
      };
      const shot = async (what, mode) => {
        if (!SHOTS) return;
        await app.until(`!document.querySelector('.u-toast-item')`, 8_000).catch(() => {});
        await sleep(300);
        await app.shot(join(SHOTS, `${d.name}-${mode}-${what}.png`));
      };
      await theme("dark");
      const thread = (await ownThread(app, "Morning round", project)).id;
      cmd(app.hub, "ask.raise", { title: "Who takes the first round", context: "Both are free this morning and the first round starts at nine, so a pick is needed before then.", parts: [{ id: "v", kind: "choice", question: "Who goes first?", options: [{ id: "a", label: "Priya", consequence: "Knows the chats." }, { id: "b", label: "Tom", consequence: "Knows the builds." }], recommended: "a" }] }, thread);
      const ask = rows(app.hub, "ask").find((x) => x.title === "Who takes the first round").id;
      const drawn = (el, why) => app.until(`(${DRAWN(el)})?.as !== 'stroke' && !!(${el})`, 15_000).then(() => app.run(DRAWN(el)), seen(app, `({ why: ${J(why)}, at: (${el})?.outerHTML.slice(0, 200) ?? null })`));
      const paints = {};

      for (const mode of ["dark", "light"]) {
        if (mode !== "dark") await theme(mode);
        await goTo({ kind: "thread", id: thread });
        await app.until(`location.hash.includes(${J(thread)}) && !!${MSG}`, 20_000);

        step(`${d.name} ${mode}: its own icon in the @ list, unfiltered and found by name, and in the chip`);
        await typed(app, "Watch @");
        await app.until(`${SHOWN}.length === 3`, 15_000).catch(seen(app, `${LIST}?.textContent ?? null`));
        const inList = (i) => `${SHOWN}[${i}]?.querySelector('.mnm').firstElementChild`;
        assert.deepEqual([(await drawn(inList(0), "the first of the list")).as, (await drawn(inList(1), "the second")).as], ["mark", "mark"]);
        await app.run(`(${VIEWS}.scrollIntoView({ block: 'nearest' }), true)`);
        await shot("20-own-at-menu", mode);
        await typed(app, "Watch @support c");
        await app.until(`${SHOWN}.length === 1`, 10_000);
        if (d.touch) await app.run(`(${SHOWN}[0].click(), true)`);
        else await key(app, "Enter");
        await app.until(`(${VALUE} ?? '').includes(${J(TOKEN("view", chats))})`, 5_000).catch(seen(app, VALUE));
        const inWords = await drawn(`document.querySelector('form.comp #msg .ich[data-kind=view] > :is(.ic, .vw-emblem)')`, "the chip in the words");
        assert.deepEqual([inWords.as, inWords.w, inWords.h], ["mark", 16, 16]);
        assert.match(inWords.paint, /^#[0-9A-Fa-f]{6}$/, "in its brand's own colour");
        paints[mode] = inWords.paint;
        await app.run(`(${MSG}.value = ${J(`Watch ${[chats, prs, growth, mascot].map((v) => TOKEN("view", v)).join(" ")} `)}, true)`);
        await drawn(`[...document.querySelectorAll('form.comp #msg .ich[data-kind=view]')].at(-1)?.firstElementChild`, "a picture in the words");
        await shot("21-own-chip", mode);

        step(`${d.name} ${mode}: and in the message sent`);
        await app.run(`(document.querySelector('form.comp').requestSubmit(), true)`);
        const sent = (v) => `[...document.querySelectorAll('.th button.ech[data-entity="${v}"]')].at(-1)`;
        for (const [v, as] of [[chats, "mark"], [prs, "mark"], [growth, "mark"], [mascot, "picture"]]) assert.equal((await drawn(`${sent(v)}?.firstElementChild`, `sent ${v}`)).as, as);
        await app.run(`(${sent(chats)}.scrollIntoView({ block: 'center' }), true)`);
        if (d.touch) await shot("22-own-sent", mode);
        else {
          for (let tries = 0; ; tries++) {
            await mouse(app, "mouseMoved", { x: 4, y: 4 });
            await sleep(300);
            await app.run(`(${sent(chats)}.scrollIntoView({ block: 'center' }), true)`);
            await sleep(200);
            const c = await app.run(`(() => { const r = ${sent(chats)}.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
            await mouse(app, "mouseMoved", { x: c.x, y: c.y + 60 });
            await mouse(app, "mouseMoved", c);
            if (await app.until(`${CARD}?.querySelector('.eht')?.textContent === 'Support chats'`, 2_500).then(() => true, () => false)) break;
            assert.ok(tries < 5, "its card opens under the mouse");
          }
          await sleep(400);
          const title = await drawn(`${CARD}.querySelector('.ehpt').firstElementChild`, "the card's title");
          assert.deepEqual([title.as, title.w, title.h, title.paint], ["mark", 18, 18, inWords.paint], "one colour wherever a reference stands");
          await shot("22-own-sent-and-card", mode);
          await mouse(app, "mouseMoved", { x: 4, y: 4 });
        }

        if (d.name !== "phone") {
          step(`${d.name} ${mode}: a drag carries it, as its row wears it`);
          await app.until(`!!document.querySelector(${J(ROW(chats))})`, 20_000);
          assert.equal((await drawn(`document.querySelector(${J(ROW(chats))})?.querySelector('.nvi')`, "its row, the icon leading")).as, "mark");
          const from = await at(app, ROW(chats)), into = await at(app, "form.comp #msg", 0.5, 0.5);
          if (d.touch) {
            const held = await onPointer(app, from, into, { finger: true, release: false });
            const chip = await drawn(`${GHOST}?.firstElementChild`, "the chip a finger drags");
            assert.deepEqual([chip.as, chip.w, chip.paint], ["mark", 16, inWords.paint], J(held));
            await shot("23-own-drag", mode);
            await touch(app, "touchMove", { x: d.width - 40, y: 120 });
            await held.end();
          } else {
            await app.run(RECORD);
            await app.send("Input.setInterceptDrags", { enabled: true });
            const data = { items: [{ mimeType: "text/plain", data: "Support chats" }], files: [], dragOperationsMask: 19 };
            try {
              await mouse(app, "mouseMoved", from);
              await mouse(app, "mousePressed", from, { button: "left", buttons: 1, clickCount: 1 });
              for (let i = 1; i <= 8; i++) {
                await mouse(app, "mouseMoved", { x: from.x + 4 * i, y: from.y + 2 * i }, { button: "left", buttons: 1 });
                await sleep(16);
              }
              await app.until(`!!window.__given`, 3_000).catch(seen(app, "window.__presses"));
              for (const type of ["dragEnter", "dragOver"]) await app.send("Input.dispatchDragEvent", { type, ...into, data });
              await app.run(drawGiven(into));
              const chip = await app.run(DRAWN(`document.querySelector('#given .ref-ghost').firstElementChild`));
              assert.deepEqual([chip.as, chip.w, chip.paint], ["mark", 16, inWords.paint]);
              await shot("23-own-drag", mode);
              await app.send("Input.dispatchDragEvent", { type: "dragCancel", ...into, data }).catch(() => {});
              await mouse(app, "mouseReleased", into, { button: "left", buttons: 0, clickCount: 1 });
            } finally {
              await app.send("Input.setInterceptDrags", { enabled: false }).catch(() => {});
              await app.run(`(document.querySelector('#given')?.remove(), document.querySelector(${J(ROW(chats))})?.dispatchEvent(new DragEvent('dragend', { bubbles: true })), true)`);
            }
          }
        }

        step(`${d.name} ${mode}: in Attach reference`);
        const group = await attachOpen(app, project, ask);
        const inPicker = (name) => `[...(${group}).querySelectorAll('.rr')].find((x) => x.querySelector('.rn').textContent === ${J(name)})?.firstElementChild`;
        for (const [name, as] of [["Support chats", "mark"], ["Mascot board", "picture"], ["Release signing", "stroke"]]) {
          if (as === "stroke") assert.equal((await app.run(DRAWN(inPicker(name)))).as, as, "one with none of its own: the kit's");
          else assert.equal((await drawn(inPicker(name), `${name} in the window`)).as, as);
        }
        await app.run(`(${group}.scrollIntoView({ block: 'start' }), true)`);
        await shot("24-own-attach-reference", mode);
        await key(app, "Escape");
        await sleep(300);

        step(`${d.name} ${mode}: in a Wiki doc's words, a link's chip and an ID's alike`);
        await goTo({ kind: "wiki", slug: "handover" });
        const inDoc = (v) => `document.querySelector('[data-markdown="root"] .ech[data-entity="${v}"]')?.firstElementChild`;
        assert.deepEqual([(await drawn(inDoc(chats), "a link in a doc")).paint, (await drawn(inDoc(mascot), "an ID in a doc")).as], [inWords.paint, "picture"]);
      }
      assert.notEqual(paints.dark, paints.light, "a step deeper on paper, where its brand's green would be lost");

      step(`${d.name}: the theme changed under a chip already painted, it is drawn again for it`);
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
      await theme("system");
      await goTo({ kind: "wiki", slug: "handover" });
      const doc = `(${DRAWN(`document.querySelector('[data-markdown="root"] .ech[data-entity="${chats}"]')?.firstElementChild`)})?.paint`;
      await app.until(`${doc} === ${J(paints.dark)}`, 15_000).catch(seen(app, doc));
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });
      await app.until(`${doc} === ${J(paints.light)}`, 10_000).catch(seen(app, doc));

      step(`${d.name}: a doc open as the app starts, painted before or after the hub says what it offers, has its chips`);
      await app.send("Page.reload", {});
      await sleep(500);
      await app.until(READY, 30_000);
      for (const v of [chats, mascot]) await app.until(`!!document.querySelector('[data-markdown="root"] .ech[data-entity="${v}"] .echt')`, 20_000).catch(seen(app, `document.querySelector('[data-markdown="root"]')?.innerHTML.slice(0, 600) ?? null`));
    } catch (e) {
      if (SHOTS) await app.shot(join(SHOTS, `FAILED-own-${d.name}.png`)).catch(() => {});
      throw e;
    } finally {
      await app.close();
    }
  });

/** The newest message drawn that holds `mark`, and how the View in it is drawn: never by its ID or its token. */
const IN_MESSAGE = (mark, view) => `(() => {
  const m = [...document.querySelectorAll('.th .msgs > article.me')].filter((a) => a.textContent.includes(${J(mark)})).pop();
  if (!m) return null;
  const c = m.querySelector('button.ech[data-entity="${view}"]');
  return { chip: c?.textContent.trim() ?? null, icon: !!c?.querySelector('.ic, .vw-emblem'), raw: /pill:ref|spg_/.test(m.textContent), local: 'pending' in m.dataset, says: ${SENT}?.textContent.trim() ?? null };
})()`;

for (const d of DEVICES)
  test(`${d.name}: a View's chip in a message just sent stays a chip while the hub is silent, as the thread is opened again, and once the hub has it; in the queue it is its name`, { skip, timeout: 300_000 }, async (t) => {
    const app = await appOn(OFFERED, { width: d.width, height: d.height, hover: !d.touch, quiet: true, signal: t.signal });
    let paused = 0;
    try {
      if (d.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const w = seedViews(app.hub);
      const board = rows(app.hub, "sidebar_page").find((v) => v.slug === "release-board" && v.project === w.project);
      await app.until(READY, 30_000);
      const other = (await ownThread(app, "Night shift", w.project)).id;
      const thread = (await ownThread(app, "Release checks", w.project)).id;
      await app.run(INSTALL);
      const open = async (id) => {
        await app.run(`(__pill.go(${J({ project: w.project, screen: { kind: "thread", id } })}), true)`);
        await app.until(`location.hash.includes(${J(id)}) && !!${MSG}`, 20_000);
      };
      const send = async (words) => {
        await app.run(`(${MSG}.value = ${J(`${words} ${TOKEN("view", board.id)} `)}, true)`);
        await app.until(`!!document.querySelector('form.comp #msg .ich[data-kind=view]')`, 5_000);
        await app.run(`(document.querySelector('form.comp').requestSubmit(), true)`);
      };
      const drawn = (mark) => IN_MESSAGE(mark, board.id);
      const whole = (got, why) => assert.deepEqual([got?.chip, got?.icon, got?.raw], ["Release board", true, false], `${why}: ${J(got)}`);
      const watch = (mark) => app.run(`(() => { const w = (window.__vr = { on: true, seen: [] }); const look = () => { const g = ${drawn(mark)}; const k = JSON.stringify(g); if (g && w.seen.at(-1) !== k) w.seen.push(k); if (w.on) requestAnimationFrame(look); }; look(); return true; })()`);
      const watched = async () => (await app.run(`(window.__vr.on = false, window.__vr.seen)`)).map((x) => JSON.parse(x));

      step(`${d.name}: the hub silent: Sending, then the line lost`);
      const ASK = "Look over";
      const pid = hubPid(app.hub);
      paused = pid;
      process.kill(pid, "SIGSTOP");
      await watch(ASK);
      await send(ASK);
      const says = (words) => app.until(`(() => { const g = ${drawn(ASK)}; return g?.says === ${J(words)} && g; })()`, 10_000).catch(seen(app, drawn(ASK)));
      whole(await says("Sending"), "on its way");
      await app.run(LINE_SAYS("dialling"));
      const lost = await says("Reconnecting \u00b7 Sending");
      whole(lost, "the line lost");
      assert.equal(lost.local, true, "this device's own still");
      if (SHOTS) await app.shot(join(SHOTS, `${d.name}-dark-30-sent-reconnecting.png`));

      step(`${d.name}: left and opened again, the hub silent still`);
      await open(other);
      await app.until(`!${drawn(ASK)}`, 10_000);
      await open(thread);
      await app.until(`!!${drawn(ASK)}`, 10_000).catch(seen(app, `document.querySelector('.th .msgs')?.textContent.slice(-300) ?? null`));
      whole(await says("Reconnecting \u00b7 Sending"), "opened again");

      step(`${d.name}: the hub back: its own copy takes the place`);
      await app.run(LINE_BACK);
      process.kill(pid, "SIGCONT");
      paused = 0;
      await app.until(`(() => { const g = ${drawn(ASK)}; return g && !g.local && !g.says; })()`, 60_000).catch(seen(app, drawn(ASK)));
      const all = await watched();
      assert.ok(all.some((g) => g.local) && all.some((g) => !g.local), `drawn first and then its copy: ${J(all)}`);
      for (const g of all) whole(g, "in every frame");
      await app.until(`(() => { const r = __pill.the().row('thread', ${J(thread)}); return !!r && !['running', 'queued'].includes(r.state) && !(r.queued ?? []).length; })()`, 90_000);

      step(`${d.name}: held behind an ask: its name in the queue, its chip once it goes`);
      const WAIT = "Then check";
      cmd(app.hub, "ask.raise", { title: "Hold the release", context: "The release waits for a pick between the two hosts before anything else is done today.", blocking: true, parts: [{ id: "v", kind: "choice", question: "Which host?", options: [{ id: "a", label: "The first", consequence: "It is free now." }, { id: "b", label: "The second", consequence: "It is free at noon." }], recommended: "a" }] }, thread);
      const ask = rows(app.hub, "ask").find((x) => x.title === "Hold the release").id;
      await app.until(`!!__pill.the().row('ask', ${J(ask)})`, 20_000);
      await watch(WAIT);
      await send(WAIT);
      const QUEUED = `document.querySelector('section.qs[aria-label="Queued messages"]')`;
      const listed = await app.until(`${QUEUED}?.textContent.includes(${J(WAIT)}) && ${QUEUED}.textContent`, 40_000).catch(seen(app, `({ queue: ${QUEUED}?.outerHTML.slice(0, 600) ?? null, message: ${drawn(WAIT)} })`));
      assert.match(listed, /Then check\s+Release board/, "by its name");
      assert.doesNotMatch(listed, /pill:ref|spg_/);
      if (SHOTS) await app.shot(join(SHOTS, `${d.name}-dark-31-queued.png`));
      cmd(app.hub, "ask.answer", { ask, part: "v", value: { kind: "chosen", options: ["a"] } });
      await app.until(`(() => { const g = ${drawn(WAIT)}; return g && !g.local && !${QUEUED}?.textContent.includes(${J(WAIT)}); })()`, 90_000).catch(seen(app, `({ queue: ${QUEUED}?.textContent ?? null, message: ${drawn(WAIT)}, row: (({ state, queued }) => ({ state, queued: queued?.length }))(__pill.the().row('thread', ${J(thread)})) })`));
      for (const g of await watched()) whole(g, "in every frame, before the queue and after it");
    } catch (e) {
      if (SHOTS) await app.shot(join(SHOTS, `FAILED-waits-${d.name}.png`)).catch(() => {});
      throw e;
    } finally {
      if (paused) process.kill(paused, "SIGCONT");
      await app.close();
    }
  });

test("on a hub that keeps no icons of a View's own, one is its stroke wherever it is named, and its card is told nothing of it", { skip, timeout: 300_000 }, async (t) => {
  const app = await appOn(PLAIN, { width: 1440, height: 900, hover: true, quiet: true, signal: t.signal });
  try {
    const w = seedViews(app.hub);
    cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug: "support", title: "Support chats", icon: "message", custom_icon: { kind: "brand", brand: "whatsapp" }, html: viewHtml("Support chats", [["Waiting", "6"]]) });
    const row = rows(app.hub, "sidebar_page").find((v) => v.slug === "support" && v.project === w.project);
    assert.ok(row.icon_custom, "the record keeps it whatever is offered");
    await app.until(READY, 30_000);
    assert.ok(!(await app.run("__pill.the().status.features")).includes("feat:sidebar_view_badges"));
    const { id: thread } = await ownThread(app, "Morning round", w.project);
    await app.run(INSTALL);
    await typed(app, "Watch @support c");
    await app.until(`${SHOWN}.length === 1`, 15_000).catch(seen(app, `${LIST}?.textContent ?? null`));
    assert.equal(await app.run(`${SHOWN}[0].querySelector('.mnm use').getAttribute('href')`), "#i-bubble");
    await key(app, "Enter");
    await app.until(`!!document.querySelector('form.comp #msg .ich[data-kind=view]')`, 5_000);
    cmd(app.hub, "thread.send_attached", { thread, text: `Watch ${TOKEN("view", row.id)} today` });
    await app.until(`!!document.querySelector('.th button.ech[data-entity="${row.id}"]')`, 20_000);
    const told = await app.run(`__pill.the().read('entities.resolve', { ids: [${J(row.id)}] }).then((r) => (r.entities ?? r.result?.entities ?? r)[${J(row.id)}] ?? r)`);
    assert.equal(told.icon, "message", J(told));
    assert.ok(!("icon_custom" in told), J(told));
    await sleep(500);
    assert.equal(await app.run(`document.querySelectorAll('.vw-emblem').length`), 0, "its own icon nowhere");
  } finally {
    await app.close();
  }
});

test("a sealed project's View is refused in plain words, the draft kept; a pinned Wiki doc goes as the doc", { skip, timeout: 300_000 }, async (t) => {
  const app = await appOn(OFFERED, { width: 1440, height: 900, hover: true, quiet: true, signal: t.signal });
  try {
    const w = seedViews(app.hub);
    const project = w.project;
    cmd(app.hub, "project.create", { name: "Vault" });
    const vault = rows(app.hub, "project").find((p) => p.name === "Vault").id;
    cmd(app.hub, "compartment.create", { name: "Clients", sealed: true });
    cmd(app.hub, "project.set_compartment", { project: vault, compartment: rows(app.hub, "compartment").find((c) => c.name === "Clients").id });
    cmd(app.hub, "sidebar_page.upsert", { project: vault, slug: "numbers", title: "Vault numbers", icon: "wallet", html: viewHtml("Vault numbers", [["In", "1"]]) });
    cmd(app.hub, "wiki.write", { project, slug: "runbook", title: "Launch runbook", summary: "How to launch", body: "Steps.", change_summary: "Written" });
    const doc = rows(app.hub, "wiki_page").find((x) => x.slug === "runbook" && x.project === project);
    cmd(app.hub, "sidebar_page.upsert", { project, wiki_page: doc.id });
    const all = rows(app.hub, "sidebar_page");
    const [sealed, pin, board] = [all.find((v) => v.slug === "numbers"), all.find((v) => v.wiki_page === doc.id), all.find((v) => v.slug === "release-board" && v.project === project)];
    await app.until(`typeof __pill !== 'undefined' && __pill.the().hasFeature('view_ref')`, 30_000);
    const { id: thread } = await ownThread(app, "Release checks", project);
    await app.run(INSTALL);

    step("the @ list offers no sealed View to open work");
    await typed(app, "See @");
    await app.until(`!!(${VIEWS})`, 15_000);
    assert.ok(!(await app.run(`[...${VIEWS}.querySelectorAll('[role=option] .pkn')].map((o) => o.textContent)`)).includes("Vault numbers"));
    await key(app, "Escape");

    step("one put in by hand is refused, said plainly, and the draft comes back");
    await app.run(`(${MSG}.value = ${J(`See ${TOKEN("view", sealed.id)}`)}, document.querySelector('form.comp').requestSubmit(), true)`);
    await app.until(`document.querySelector('.cmp').textContent.includes('This thread can’t access that view')`, 15_000).catch(seen(app, `document.querySelector('.cmp').textContent`));
    await app.until(`(${VALUE} ?? '').includes(${J(TOKEN("view", sealed.id))})`, 5_000).catch(seen(app, VALUE));
    assert.ok(!J(rows(app.hub, "thread").find((x) => x.id === thread).queued ?? []).includes(sealed.id), "nothing of it reached the thread");
    await clear(app);

    step("a pinned Wiki doc is dragged as the doc");
    // The sidebar draws its first five: the pin put first, to be one of them.
    cmd(app.hub, "sidebar_page.update_meta", { page: pin.id, before: (await app.run(ORDER))[0] });
    await app.until(`!!document.querySelector(${J(ROW(pin.id))})`, 10_000).catch(seen(app, ORDER));
    const to = await at(app, "form.comp #msg", 0.5, 0.5);
    await app.run(`__dnd(${J(ROW(pin.id))}, ${to.x}, ${to.y})`);
    await app.until(`(${VALUE} ?? '').trim() === ${J(TOKEN("wiki", doc.id))}`, 5_000).catch(seen(app, VALUE));
    await clear(app);

  } finally {
    await app.close();
  }
});

test("a hub told to leave them out, which takes a reference to a View and does not offer the part: none in the list, none in a drag, and the rows still put in order", { skip, timeout: 300_000 }, async (t) => {
  const app = await appOn("-view_references", { width: 1440, height: 900, hover: true, quiet: true, signal: t.signal });
  try {
    const w = seedViews(app.hub);
    const board = rows(app.hub, "sidebar_page").find((v) => v.slug === "release-board" && v.project === w.project);
    await app.until(READY, 30_000);
    assert.ok(!(await app.run("__pill.the().status.features")).includes("feat:view_references"));
    await ownThread(app, "Release checks", w.project);
    await app.run(INSTALL);
    await typed(app, "See @");
    await app.until(`[...(${LIST}?.querySelectorAll('.mng:not([hidden]) .mng-lbl') ?? [])].some((l) => l.textContent === 'Threads')`, 15_000);
    await sleep(800);
    assert.equal(await app.run(`!!(${VIEWS})`), false);
    assert.ok((await app.run(`${LIST}.querySelector('[role=listbox]').getAttribute('aria-label')`)).endsWith("outcomes and tasks"));
    await key(app, "Escape");
    await clear(app);
    await app.until(`${ORDER}.length >= 3`, 20_000);
    const to = await at(app, "form.comp #msg", 0.5, 0.5);
    const got = await app.run(`__dnd(${J(ROW(board.id))}, ${to.x}, ${to.y})`);
    assert.deepEqual([got.ring, got.after], [false, REST], J(got));
    assert.equal(await app.run(VALUE), "", "neither a chip nor its name as words");
    // A message that names one all the same (written while the part was on): its words, no chip and no card.
    const { id: thread } = rows(app.hub, "thread").find((x) => x.title === "Release checks");
    cmd(app.hub, "thread.send_attached", { thread, text: `Mind ${TOKEN("view", board.id)} today` });
    await app.until(`[...document.querySelectorAll('.th article.me')].some((m) => m.textContent.includes('Mind Release board today'))`, 20_000).catch(seen(app, `document.querySelector('.th')?.textContent.slice(-400)`));
    assert.equal(await app.run(`!!document.querySelector('.th .ech[data-kind=view]')`), false);
    const now = await app.run(ORDER);
    const moved = await onPointer(app, await at(app, ROW(now[0])), await at(app, ROW(now[1]), 0.4, 0.8));
    assert.deepEqual([moved.ghost, moved.line], [false, "after"], J(moved));
    await app.until(`${ORDER}[1] === ${J(now[0])}`, 10_000).catch(seen(app, ORDER));

    /** Pressed, what `el` says of a View is words: no chip, no control, no card, and the screen stays where it is. */
    const words = async (el, why) => {
      const here = await app.run("location.hash");
      assert.match(await app.run(`${el}.textContent`), /Release board/, why);
      const drawn = await app.run(`(() => { const e = ${el}; return [e.matches('.ech, button, [role=button], [data-entity]') || !!e.querySelector('.ech, button, [role=button], [data-entity], svg'), e.getAttribute('href'), getComputedStyle(e).textDecorationLine, (e.focus(), document.activeElement === e)]; })()`);
      assert.deepEqual(drawn, [false, null, "none", false], `${why}: ${J(drawn)}`);
      await app.run(`(${el}.scrollIntoView({ block: 'center' }), true)`);
      await sleep(200);
      const c = await app.run(`(() => { const r = ${el}.getBoundingClientRect(); return { x: r.left + Math.min(20, r.width / 2), y: r.top + r.height / 2 }; })()`);
      await mouse(app, "mouseMoved", c);
      await sleep(700);
      assert.equal(await app.run(`!!${CARD}`), false, `${why}: no card`);
      await mouse(app, "mousePressed", c, { button: "left", buttons: 1, clickCount: 1 });
      await mouse(app, "mouseReleased", c, { button: "left", buttons: 0, clickCount: 1 });
      await sleep(500);
      assert.equal(await app.run("location.hash"), here, `${why}: pressed, it goes nowhere`);
    };
    const link = `Mind the [Release board](pill-ref://view/${board.id}) today.`;

    step("an agent's reply that links one: its words, and a press goes nowhere; the same while it still streams");
    await app.run(`(() => { for (const [id, live] of [['vr-said', false], ['vr-live', true]]) { const w = document.createElement('div'); w.id = id; document.querySelector('.th').prepend(w); __pillWords.mount(w, { text: ${J(link)}, live, thread: ${J(thread)} }); } return true; })()`);
    await app.until(`!!document.querySelector('#vr-said a[data-ref-off]') && !!document.querySelector('#vr-live a')`, 15_000).catch(seen(app, `document.querySelector('#vr-said')?.innerHTML ?? null`));
    await words(`document.querySelector('#vr-said a')`, "an agent's reply");
    const here = await app.run("location.hash");
    await app.run(`(document.querySelector('#vr-live a').click(), true)`);
    await sleep(500);
    assert.equal(await app.run("location.hash"), here, "a link still streaming in, not marked yet: pressed, it goes nowhere");
    await app.run(`(document.querySelectorAll('#vr-said, #vr-live').forEach((e) => e.remove()), true)`);

    step("a message that lists one: its name under the words, and a press goes nowhere");
    cmd(app.hub, "thread.send_attached", { thread, text: "Look at this first", refs: [{ kind: "view", id: board.id }] });
    const listed = `[...document.querySelectorAll('.th ul[aria-label="References"] > li')].at(-1)`;
    await app.until(`!!(${listed})`, 20_000).catch(seen(app, `document.querySelector('.th')?.textContent.slice(-400)`));
    await words(listed, "a message's list");

    step("a comment kept with an answer, and a Wiki doc's link: the same");
    cmd(app.hub, "ask.raise", { title: "Which board first", context: "Both are ready and the team starts with one of them today, so a pick is needed before noon.", parts: [{ id: "v", kind: "choice", question: "Which one first?", options: [{ id: "a", label: "The first", consequence: "Shows what is blocked." }, { id: "b", label: "The second", consequence: "Shows what is slow." }], recommended: "a" }] }, thread);
    const ask = rows(app.hub, "ask").find((x) => x.title === "Which board first").id;
    cmd(app.hub, "ask.answer", { ask, part: "v", value: { kind: "chosen", options: ["a"] }, note: "As it says here", note_refs: [{ kind: "view", id: board.id }] });
    await app.run(`(location.hash = ${J(`#/p/${w.project}/inbox/${ask}`)}, true)`);
    const saved = `document.querySelector('.main.akv[data-ask="${ask}"] .akna-sent > li')`;
    await app.until(`!!${saved}`, 20_000).catch(seen(app, `document.querySelector('.main.akv')?.textContent.slice(0, 400) ?? location.hash`));
    await words(saved, "an answer's comment");
    cmd(app.hub, "wiki.write", { project: w.project, slug: "handover", title: "Handover", summary: "Who watches what", body: link, change_summary: "Written" });
    await app.run(`(__pill.go(${J({ project: w.project, screen: { kind: "wiki", slug: "handover" } })}), true)`);
    await app.until(`!!document.querySelector('[data-markdown="root"] a[data-ref-off]')`, 20_000).catch(seen(app, `document.querySelector('[data-markdown="root"]')?.innerHTML ?? null`));
    await words(`document.querySelector('[data-markdown="root"] a[data-ref-off]')`, "a Wiki doc");
  } finally {
    await app.close();
  }
});
