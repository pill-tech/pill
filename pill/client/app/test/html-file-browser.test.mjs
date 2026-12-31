// A web page an agent wrote as a file (`index.html`, everything on it drawn by its own script), opened in the app in a
// real browser (waves/active #61110, itm_01MAJJ3MWJ), in Files, beside a thread and Expanded, at a desktop's, an iPad
// upright's and a phone's size, Dark and Light:
//
// - Preview draws it and it works (its state, its form, its buttons), never a blank page; and nothing in its frame
//   reaches the app, its storage, its cookies, the network, the window above or a window of its own.
// - Source scrolls to its last line and to the end of its longest, by the wheel, a finger and the keyboard. Only real
//   input is sent: a box under `overflow:hidden` still takes a `scrollTop` a script sets, so setting one proves nothing.
// - Download saves the file as it is, byte for byte, and the browser opens it from disk; the hub's own address for it
//   never draws it.
// - Named by a path of its thread's own, its folder not known, it has no address in Files: Expand draws it in place
//   (itm_01MAKTN084), and the bar and Escape come back to the Side Panel, the same page still loaded. Expanded there or in Files it takes the
//   window: the sidebar folds, and is as it was once the file is left (#67304).
//
// Needs `target/release/pill-hub` and a Chrome. Pictures go to `HTML_FILE_SHOTS` (default: a scratch folder).

import { test } from "node:test";
import assert from "node:assert/strict";
import { createSocket } from "node:dgram";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { networkInterfaces, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { PROTOTYPE, SHOWN } from "./html-file-fixture.mjs";
import { outOf } from "./crumbs-up.mjs";
import { evalInSession, throwDescribed } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SURFACE = "section.dlv:not([data-placement=inline])";
const TOOL = (name) => `[...document.querySelectorAll('${SURFACE} .dla-page-tools button')].find((b) => (b.textContent.trim() || b.getAttribute('aria-label')) === ${J(name)})`;
const SIZES = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
/** The same, with an iPad on its side. */
const SIZES_AND_SIDE = [SIZES[0], ["landscape", 1180, 820, true], SIZES[1], SIZES[2]];

/**
 * The page's script ran in one of the view's frames (each a process of its own): what `expression` says there. A frame
 * nothing is drawn in is passed over: Expanded, the thread behind is kept out of sight, its card's own preview with it.
 */
async function inPage(app, expression) {
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
    try {
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
      const value = await evalInSession(app.cdp, sessionId, `document.getElementById('feed')?.getClientRects().length ? (${expression}) : undefined`)
        .catch(throwDescribed)
        .finally(() => app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {}));
      if (value !== undefined) return value;
    } catch (e) {
      // Its first line: evalInSession says the expression it was running after it, which may name any of these itself.
      if (!/No (target|session)|Session with given id|closed/i.test(e.message.split("\n")[0])) throw e;
    }
  }
  return undefined;
}
async function inPageUntil(app, expression, why) {
  let last;
  for (let i = 0; i < 80; i++) {
    last = await inPage(app, expression);
    if (last) return last;
    await sleep(250);
  }
  assert.fail(`${why}: ${J(last)}`);
}

async function size(app, w, h, touch) {
  await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: touch ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: w <= 600 });
}
async function open(app, mode, place) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&at=${Math.random()}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  await app.run(`__pill.go(${J(place)})`);
}

/** Where the lines stand: the box they scroll in, and the drawn lines' own sideways scroll (in the diff view's shadow root). */
const LINES = `(() => {
  const h = document.querySelector('${SURFACE} .dla-code-host'), c = h.querySelector('diffs-container')?.shadowRoot?.querySelector('[data-code]') ?? h.querySelector('[data-code]');
  const r = h.getBoundingClientRect(), last = [...c.querySelectorAll('[data-line]')].at(-1).getBoundingClientRect();
  return { top: Math.round(h.scrollTop), end: h.scrollHeight - h.clientHeight, left: Math.round(c.scrollLeft), far: c.scrollWidth - c.clientWidth, overflow: getComputedStyle(h).overflowY, x: Math.round(r.left + r.width / 2), y: Math.round(r.top + Math.min(r.height, innerHeight - r.top) / 2), lastSeen: last.bottom <= r.bottom + 1 && last.top >= r.top };
})()`;
/** Lets a scroll come to rest, then where the lines stand. */
async function rested(app) {
  let was = "";
  for (let i = 0; i < 40; i++) {
    await sleep(100);
    const now = await app.run(LINES);
    if (J(now) === was) return now;
    was = J(now);
  }
  return app.run(LINES);
}
const wheel = async (app, at, deltaX, deltaY) => {
  await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX, deltaY });
  return rested(app);
};
/** A finger pressed at the middle of the lines, dragged by (dx, dy) and lifted. */
const drag = async (app, at, dx, dy) => {
  const point = (k) => [{ x: Math.round(at.x + dx * (k - 0.5)), y: Math.round(at.y + dy * (k - 0.5)) }];
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: point(0) });
  for (let i = 1; i <= 12; i++) {
    await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: point(i / 12) });
    await sleep(16);
  }
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  return rested(app);
};
const KEYS = { ArrowDown: 40, ArrowRight: 39, End: 35, Home: 36 };
const key = async (app, name) => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: KEYS[name] });
  return rested(app);
};

/** Source shown, then read to its last line and along its longest, as a person at this size would. */
async function readsSource(app, name, touch, shot) {
  await app.run(`(${TOOL("Source")}.click(), true)`);
  await app.until(`(() => { const h = document.querySelector('${SURFACE} .dla-code-host'); return !!h && !h.querySelector('pre.fvt') && !!(h.querySelector('diffs-container')?.shadowRoot ?? h).querySelector('[data-line]'); })()`, 20_000);
  let at = await rested(app);
  console.log(`${name} source ${J(at)}`);
  assert.ok(at.end > 2_000 && at.far > 200, `${name}: longer and wider than its box: ${J(at)}`);
  assert.equal(at.top, 0);
  const by = touch ? (dx, dy) => drag(app, at, -dx, -dy) : (dx, dy) => wheel(app, at, dx, dy);
  at = await by(0, 300);
  assert.ok(at.top > 100, `${name}: ${touch ? "a finger" : "the wheel"} scrolls down: ${J(at)}`);
  at = await by(200, 0);
  assert.ok(at.left > 60, `${name}: and sideways: ${J(at)}`);
  if (shot) await app.shot(shot);
  for (let i = 0; i < 80 && at.top < at.end - 1; i++) at = await by(0, touch ? 500 : 2_000);
  assert.ok(at.top >= at.end - 1 && at.lastSeen, `${name}: down to its last line, whole: ${J(at)}`);
  if (touch) return;
  await app.run(`(document.querySelector('${SURFACE} .dla-code-host').focus(), true)`);
  at = await key(app, "Home");
  assert.equal(at.top, 0, `${name}: Home: ${J(at)}`);
  at = await key(app, "ArrowDown");
  assert.ok(at.top > 0, `${name}: Down: ${J(at)}`);
  const left = at.left;
  at = await key(app, "ArrowRight");
  assert.ok(at.left > left, `${name}: Right: ${J(at)}`);
  at = await key(app, "End");
  assert.ok(at.top >= at.end - 1, `${name}: End: ${J(at)}`);
}

/** Preview draws the page: its own script's posts, on its own ground, in the view's one frame. */
async function drawsPage(app, name) {
  await app.until(`!!document.querySelector('${SURFACE} .dla-html-live iframe.vfr')`, 30_000);
  const page = await inPageUntil(app, `document.querySelectorAll('#feed article').length >= ${SHOWN} && { posts: document.querySelectorAll('#feed article').length, seen: document.querySelector('#feed article').getBoundingClientRect().height > 40, ground: getComputedStyle(document.documentElement).backgroundColor, ink: getComputedStyle(document.querySelector('#feed article p')).color, over: getComputedStyle(document.body).backgroundColor, rem: getComputedStyle(document.documentElement).fontSize }`, `${name}: its script drew it`);
  assert.deepEqual(page, { posts: SHOWN, seen: true, ground: "rgb(251, 247, 240)", ink: "rgb(0, 0, 0)", over: "rgba(0, 0, 0, 0)", rem: "16px" }, `${name}: as a browser draws it`);
  const frame = await app.run(`(() => { const s = document.querySelector('${SURFACE}'), f = [...s.querySelectorAll('iframe')], r = f[0].getBoundingClientRect(); return { frames: f.length, sandbox: f[0].getAttribute('sandbox'), referrer: f[0].getAttribute('referrerpolicy'), srcdoc: f[0].hasAttribute('srcdoc'), big: r.width > 300 && r.height > 300, words: s.innerText }; })()`);
  assert.deepEqual({ ...frame, words: undefined }, { frames: 1, sandbox: "allow-scripts", referrer: "no-referrer", srcdoc: false, big: true, words: undefined }, name);
  assert.doesNotMatch(frame.words, /tried to open another page|couldn’t be loaded|linked from other files/i, name);
}

const skip = !existsSync(HUB) && "needs target/release/pill-hub";

test("an agent's index.html: Preview works and Source scrolls, in Files, beside a thread and Expanded, at every size", { skip, timeout: 600_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows, seedTextDeliverable } = await import("./deliverables-seed.mjs");
  const shots = process.env.HTML_FILE_SHOTS || mkdtempSync(join(tmpdir(), "html-file-shots-"));
  mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const node = rows(app.hub, "node").find((n) => /studio/i.test(String(n.name ?? "")));
    const path = join(dirname(app.hub), "files", "Film", "index.html");
    writeFileSync(path, PROTOTYPE);
    const { project, thread, deliverable } = seedTextDeliverable(app.hub, { name: "index.html", mime: "text/html", text: PROTOTYPE });
    for (const [name, w, h, touch] of SIZES) {
      await size(app, w, h, touch);
      for (const [look, mode] of [["dark", "ink"], ["light", "paper"]]) {
        await open(app, mode, { project: null, screen: { kind: "files", node: node.id, path } });
        await drawsPage(app, `${name} ${look} Files`);
        await sleep(400);
        await app.shot(join(shots, `${name}-${look}-files-preview.png`));
        await readsSource(app, `${name} ${look} Files`, touch, join(shots, `${name}-${look}-files-source.png`));
      }
      await open(app, "ink", { project, screen: { kind: "deliverable", id: deliverable } });
      await drawsPage(app, `${name} Expanded`);
      await sleep(400);
      await app.shot(join(shots, `${name}-dark-expanded-preview.png`));
      await readsSource(app, `${name} Expanded`, touch, join(shots, `${name}-dark-expanded-source.png`));
      // A phone has no panel beside its thread: the file there is the screen Expanded is.
      if (name === "phone") continue;
      await open(app, "ink", { project, screen: { kind: "thread", id: thread } });
      const card = `document.querySelector('.dlc[data-deliverable=${J(deliverable)}]')`;
      await app.until(`!!${card}`, 30_000);
      await app.run(`(() => { const c = ${card}; (c.querySelector('.dlc-crop') ?? c.querySelector('.dlc-act') ?? c).click(); return true; })()`);
      await app.until(`!!document.querySelector('section.dlv[data-placement=panel], section.dlv[data-placement=fullpage]')`, 20_000);
      await drawsPage(app, `${name} beside`);
      await sleep(400);
      await app.shot(join(shots, `${name}-dark-panel-preview.png`));
      await readsSource(app, `${name} beside`, touch, join(shots, `${name}-dark-panel-source.png`));
    }
    const errors = app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::|^\[network\]/i.test(s.text));
    assert.deepEqual(errors, [], "nothing said on the app's console");
  } finally {
    await app.close();
  }
});

/**
 * The Studio server's part the stand-in node leaves out, played in the page: a path of the thread's own, which a node
 * reads in the folder it gave the thread, read from `folder` here. A read of a folder, and any with no thread, goes as
 * it is; each is noted (`__asked`).
 */
const OWN_FOLDER = (folder) => `(() => {
  const p = __pill.the(), files = p.files.bind(p), read = p.read.bind(p), own = (t) => (t.thread && t.path && !/^[/~]/.test(t.path) ? { ...t, path: ${J(folder)} + '/' + t.path } : t);
  window.__asked = [];
  p.files = (ask) => (window.__asked.push({ what: ask.what, path: ask.path, thread: ask.thread ?? null }), files(ask.what === 'file' ? own(ask) : ask));
  p.read = (name, args) => read(name, name === 'files.stream_ticket' ? { ...args, target: own(args.target) } : args);
  return true;
})()`;

const DLP = `document.querySelector('.th > .dlp')`;
const PLACED = `document.querySelector('${SURFACE}')?.dataset.placement`;
const LINK = `[...document.querySelectorAll('.th a')].find((a) => a.textContent.trim() === 'the prototype page')`;
const press = (app, sel) => app.run(`(document.querySelector('${SURFACE} ${sel}').click(), true)`);
const KEY = async (app, key, code, vk, modifiers = 0) => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode: vk, modifiers });
};
const escape = (app) => KEY(app, "Escape", "Escape", 27);
/** The bar's More as it reads: every row's words, its check rows too; put away again by its own Escape. */
async function more(app, shot) {
  await press(app, '[aria-label="More"]');
  const items = await app.until(`(() => { const i = [...document.querySelectorAll('.dlv-menu [role^=menuitem]')].map((x) => x.textContent.trim()); return i.length > 0 && i; })()`, 5_000);
  if (shot) {
    await sleep(300);
    await app.shot(shot);
  }
  await escape(app);
  await app.until(`!document.querySelector('.dlv-menu [role^=menuitem]')`, 5_000);
  return items;
}
/**
 * A thread at rest on the Studio server with no folder of its own, `before` lines in it and then a link to the prototype
 * by a path of the thread's: what the owner's thread had.
 */
async function ownPage(app, before = 0) {
  const { rows } = await import("./deliverables-seed.mjs");
  const node = rows(app.hub, "node").find((n) => /studio/i.test(String(n.name ?? "")));
  let thread;
  for (let i = 0; i < 120 && !thread; i++) {
    thread = rows(app.hub, "thread").find((t) => t.node === node.id && !t.folder && t.project && !t.turn && !["running", "queued", "archived"].includes(t.state) && !(t.queued ?? []).length);
    if (!thread) await sleep(1_000);
  }
  assert.ok(thread, `a thread at rest on the Studio server, no folder of its own: ${J(rows(app.hub, "thread").filter((t) => t.node === node.id).map((t) => [t.title, t.folder, t.state]))}`);
  const own = join(dirname(app.hub), "files", "own");
  const path = "chong-prototype/index.html";
  mkdirSync(join(own, "chong-prototype"), { recursive: true });
  writeFileSync(join(own, path), PROTOTYPE);
  const lines = Array.from({ length: before }, (_, i) => ({ kind: "text", text: `Note ${i + 1}: the reading column wraps these words again whenever its width changes, so where they stand is what the reader keeps.` }));
  const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: thread.id, entries: [...lines, { kind: "text", text: `The prototype is ready: [the prototype page](${path})` }] }) }).then((r) => r.json());
  assert.equal(said.ok, true, J(said));
  return { node, thread, own, path };
}

test("an index.html by the thread's own path, its folder not known: Expand draws it in place and comes back to the Side Panel, never to Files", { skip, timeout: 600_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const shots = process.env.HTML_FILE_SHOTS || mkdtempSync(join(tmpdir(), "html-file-shots-"));
  mkdirSync(shots, { recursive: true });
  // Quiet: the demo's discussions come to rest, and none is asked again while this one is read.
  const app = await openApp({ width: 1440, height: 900, hover: true, quiet: true, signal: t.signal });
  await app.listen();
  try {
    const { node, thread, own, path } = await ownPage(app);
    /**
     * The page fills what is under the surface's tools, edge to edge (in a room between a phone's width and a desktop's,
     * as a phone centred on a stage), and nothing says it could not be read.
     */
    const fills = async (name) => {
      const at = await app.run(`(() => { const s = document.querySelector('${SURFACE}').getBoundingClientRect(), f = document.querySelector('${SURFACE} .dla-html-live iframe.vfr').getBoundingClientRect(), t = (document.querySelector('.th') ?? document.querySelector('.dlv-page')).getBoundingClientRect(); return { side: Math.max(Math.abs(s.left - f.left), Math.abs(s.right - f.right)), foot: s.bottom - f.bottom, stage: !!document.querySelector('${SURFACE} .vpw[data-staged]'), wide: f.width, off: Math.abs((f.left - s.left) - (s.right - f.right)), share: f.height / s.height, pane: Math.max(Math.abs(s.left - t.left), Math.abs(s.right - t.right), Math.abs(s.bottom - t.bottom)), over: document.documentElement.scrollWidth - innerWidth, lost: /Can.t read this here/.test(document.body.innerText) }; })()`);
      console.log(`${name} ${J(at)}`);
      assert.ok((at.stage ? Math.abs(at.wide - 390) <= 2 && at.off <= 2 && at.foot <= 24 : at.side <= 2) && at.share > 0.7 && at.over <= 0 && !at.lost, `${name}: ${J(at)}`);
      return at;
    };
    const panel = async (name) => {
      await app.until(`${PLACED} === 'panel' && !!${DLP} && ${DLP}.dataset.mode !== 'expanded'`, 20_000);
      await drawsPage(app, name);
    };
    const expanded = async (name) => {
      await press(app, ".dlv-expand");
      await app.until(`${PLACED} === 'fullpage' && ${DLP}?.dataset.mode === 'expanded'`, 20_000).catch(async (e) => assert.fail(`${name}: not Expanded in place: ${await app.run("location.hash")} (${e.message})`));
      await drawsPage(app, name);
      await sleep(400);
      assert.ok((await fills(name)).pane <= 2, `${name}: the whole pane`);
      assert.match(await app.run("location.hash"), new RegExp(thread.id), `${name}: still the thread's address`);
    };

    for (const [name, w, h, touch] of SIZES_AND_SIDE) {
      await size(app, w, h, touch);
      for (const [look, mode] of [["dark", "ink"], ["light", "paper"]]) {
        const as = `${name} ${look}`;
        await open(app, mode, { project: thread.project, screen: { kind: "thread", id: thread.id } });
        await app.run(OWN_FOLDER(own));
        await app.until(`!!${LINK}`, 30_000);
        await app.run(`(${LINK}.click(), true)`);
        if (name === "phone") {
          await app.until(`${PLACED} === 'mobile'`, 20_000);
          await drawsPage(app, `${as} Full screen`);
          await sleep(400);
          await fills(`${as} Full screen`);
          await app.shot(join(shots, `${name}-${look}-own-path-fullscreen.png`));
          await outOf(app, `${SURFACE} .dlv-bar`);
          await app.until(`!${DLP} && !!${LINK}`, 10_000);
        } else {
          await panel(`${as} beside`);
          await sleep(400);
          await app.shot(join(shots, `${name}-${look}-own-path-panel.png`));
          await expanded(`${as} Expanded`);
          await app.shot(join(shots, `${name}-${look}-own-path-expanded.png`));
          // Its tools work there: Source and back, a phone's width, Dark, and Full screen, whose Escape is its own.
          await app.run(`(${TOOL("Source")}.click(), true)`);
          await app.until(`(() => { const h = document.querySelector('${SURFACE} .dla-code-host'); return !!h && !!(h.querySelector('diffs-container')?.shadowRoot ?? h).querySelector('[data-line]'); })()`, 20_000);
          await app.run(`(${TOOL("Preview")}.click(), true)`);
          await drawsPage(app, `${as} Preview again`);
          await app.run(`(${TOOL("Mobile")}.click(), true)`);
          await app.until(`document.querySelector('${SURFACE} .dla-html-live iframe.vfr').getBoundingClientRect().width < 500`, 10_000);
          await app.run(`(${TOOL("Desktop")}.click(), true)`);
          await app.until(`document.querySelector('${SURFACE} .dla-html-live iframe.vfr').getBoundingClientRect().width > 500`, 10_000);
          await app.run(`(${TOOL("Dark")}.click(), true)`);
          await app.until(`${TOOL("Dark")}.getAttribute('aria-checked') === 'true'`, 5_000);
          await app.run(`(${TOOL("Light")}.click(), true)`);
          await app.run(`(${TOOL("Full screen")}.click(), true)`);
          await app.until(`!!document.querySelector('.vhv.vfull')`, 10_000);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await escape(app);
          await app.until(`!document.querySelector('.vhv.vfull')`, 10_000);
          assert.equal(await app.run(PLACED), "fullpage", `${as}: Full screen left, still Expanded`);
          await drawsPage(app, `${as} Full screen left`);

          // Back by the bar, then by Escape: the Side Panel again each time, the page drawn in it, never loaded again (#59658).
          const PAGE = `document.querySelector('${SURFACE} .dla-html-live iframe.vfr')`;
          await app.run(`(() => { const f = ${PAGE}; window.__page = { f, loads: 0 }; f.addEventListener("load", () => window.__page.loads++); return true; })()`);
          const samePage = async (way) => assert.deepEqual(await app.run(`({ same: ${PAGE} === window.__page.f, loads: window.__page.loads })`), { same: true, loads: 0 }, `${as}, ${way}: the page as it was`);
          // (On an iPad the file lies over the thread, so there is no Show beside: Escape is the way back.)
          const beside = async () => (name === "desktop" ? press(app, ".dlv-beside") : (await app.run(`(document.activeElement?.blur?.(), true)`), await escape(app)));
          await beside();
          await panel(`${as} beside again`);
          await samePage("beside again");
          const items = await more(app);
          assert.ok(!items.some((i) => /Open in Files|sidebar|new window|Dim paper/.test(i)), `${as}: no way to an address it has not, and nothing that does nothing: ${J(items)}`);
          await panel(`${as} beside, More closed`);
          await expanded(`${as} Expanded again`);
          await beside();
          await panel(`${as} beside once more`);
          await samePage("beside once more");
          await expanded(`${as} Expanded a third time`);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await escape(app);
          await panel(`${as} beside after Escape`);
          await samePage("Escape");
          await sleep(400);
          await app.shot(join(shots, `${name}-${look}-own-path-back.png`));
        }
        const wrong = await app.run(`window.__asked.filter((a) => a.what === 'folder' && !/^[/~]/.test(a.path ?? '/'))`);
        assert.deepEqual(wrong, [], `${as}: Files never asked for a path only the thread can read`);
      }
    }
    // The same page by its whole path: Expanded at its own address in Files.
    for (const [name, w, h, touch] of SIZES_AND_SIDE.slice(0, 3)) {
      await size(app, w, h, touch);
      await open(app, "ink", { project: null, screen: { kind: "files", node: node.id, path: join(own, path), view: "expanded" } });
      await app.until(`${PLACED} === 'fullpage'`, 20_000);
      await drawsPage(app, `${name} Files Expanded`);
      await fills(`${name} Files Expanded`);
    }
    const errors = app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::|^\[network\]/i.test(s.text));
    assert.deepEqual(errors, [], "nothing said on the app's console");
  } finally {
    await app.close();
  }
});

test("a file Expanded, over its thread or in Files, takes the window: the sidebar folds, and comes back as it was however the file is left", { skip, timeout: 900_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows, seedTextDeliverable } = await import("./deliverables-seed.mjs");
  const shots = process.env.HTML_FILE_SHOTS || mkdtempSync(join(tmpdir(), "html-file-shots-"));
  mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, hover: true, quiet: true, signal: t.signal });
  await app.listen();
  try {
    const { node, thread, own, path } = await ownPage(app, 40);
    const KEPT = "pill.sidebar.collapsed.v1";
    /** The frame: folded or not, what is kept of it, the file's room, the bar's Sidebar button and the window's strip. */
    const FRAME = `(() => {
      const shown = (e) => !!e && getComputedStyle(e).display !== 'none' && getComputedStyle(e).visibility !== 'hidden' && e.getClientRects().length > 0;
      const s = document.querySelector('${SURFACE}'), r = s?.getBoundingClientRect(), b = document.querySelector('.dlv-sb-toggle');
      return { off: document.querySelector('.app.r27').classList.contains('sb-off'), kept: localStorage.getItem(${J(KEPT)}), left: r ? Math.round(r.left) : null, right: r ? Math.round(innerWidth - r.right) : null, button: shown(b) ? b.getAttribute('aria-pressed') : null, strip: shown(document.querySelector('.app.r27 > .sb-pull')), edge: document.documentElement.getAttribute('data-u-dlv-edge'), over: document.documentElement.scrollWidth - innerWidth };
    })()`;
    const frame = async () => {
      await sleep(450);
      return app.run(FRAME);
    };
    const whole = (at, name) => assert.ok(at.off && at.left === 0 && at.right === 0 && at.button === "false" && !at.strip && at.edge === "toggle" && at.over <= 0, `${name}: the window is the file's: ${J(at)}`);
    const keys = () => KEY(app, "\\", "Backslash", 220, 2);
    const button = () => app.run(`(document.querySelector('.dlv-sb-toggle').click(), true)`);
    const blur = () => app.run(`(document.activeElement?.blur?.(), true)`);
    const inPanel = (name) => app.until(`${PLACED} === 'panel' && ${DLP}?.dataset.mode !== 'expanded'`, 20_000).catch((e) => assert.fail(`${name}: ${e.message}`));
    const expand = async (name) => {
      await press(app, ".dlv-expand");
      await app.until(`${PLACED} === 'fullpage' && ${DLP}?.dataset.mode === 'expanded'`, 20_000).catch((e) => assert.fail(`${name}: ${e.message}`));
      await drawsPage(app, name);
      return frame();
    };
    const thrd = { project: thread.project, screen: { kind: "thread", id: thread.id } };
    const beside = async (mode) => {
      await open(app, mode, thrd);
      await app.run(OWN_FOLDER(own));
      await app.until(`!!${LINK}`, 30_000);
    };

    for (const [name, w, h, touch] of SIZES_AND_SIDE) {
      await size(app, w, h, touch);
      for (const [look, mode] of [["dark", "ink"], ["light", "paper"]]) {
        // As the member had it: out, and (once) folded by hand, which is kept.
        for (const folded of name === "desktop" && look === "dark" ? [false, true] : [false]) {
          const as = `${name} ${look}${folded ? " folded by hand" : ""}`;
          await app.run(`(${folded ? `localStorage.setItem(${J(KEPT)}, '1')` : `localStorage.removeItem(${J(KEPT)})`}, true)`);
          await beside(mode);
          await app.run(`(${LINK}.click(), true)`);
          if (name === "phone") {
            await app.until(`${PLACED} === 'mobile'`, 20_000);
            await drawsPage(app, as);
            const at = await frame();
            assert.ok(!at.off && at.button === null && at.edge === null, `${as}: a phone folds nothing: ${J(at)}`);
            const items = await more(app, join(shots, `${name}-${look}-more.png`));
            assert.ok(!items.some((i) => /Dim paper|new window/.test(i)), `${as}: ${J(items)}`);
            continue;
          }
          await inPanel(as);
          await drawsPage(app, as);
          // Where the reader is in the thread: a line in its middle, at the pane's top.
          const LINES = `[...document.querySelectorAll('.th p, .th .md > *')].filter((e) => /^Note \\d+:/.test(e.textContent) && e.getClientRects().length)`;
          await app.run(`(${LINES}.find((e) => e.textContent.startsWith('Note 20:')).scrollIntoView({ block: 'start' }), true)`);
          await sleep(500);
          const READ = `(() => { const e = ${LINES}.find((x) => x.textContent.startsWith('Note 20:')); return e ? Math.round(e.getBoundingClientRect().top) : null; })()`;
          const [was, line] = [await frame(), await app.run(READ)];
          assert.equal(was.off, folded, `${as}: ${J(was)}`);
          assert.equal(was.button, null, `${as}: no Sidebar button in the Side Panel`);
          const back = async (how) => {
            await inPanel(`${as} ${how}`);
            const at = await frame();
            assert.deepEqual({ ...at, left: 0 }, { ...was, left: 0 }, `${as}: ${how} gives the sidebar back as it was, nothing kept`);
          };

          whole(await expand(as), as);
          await app.shot(join(shots, `${name}-${look}-expanded-in-place.png`));
          const items = await more(app, join(shots, `${name}-${look}-more.png`));
          assert.ok(!items.some((i) => /Dim paper|new window/.test(i)), `${as}: ${J(items)}`);
          assert.equal(await app.run(PLACED), "fullpage", `${as}: More's Escape is More's`);

          // The keys and the button bring it out and put it away, either one after the other.
          for (const [first, then] of [[keys, button], [button, keys]]) {
            await first();
            let at = await frame();
            assert.ok(!at.off && at.left > 100 && at.button === "true" && at.kept === was.kept, `${as}: out, and the button says so: ${J(at)}`);
            if (first === keys) {
              const row = await app.run(`(() => { const s = document.querySelector('${SURFACE}'), x = (e) => e.getBoundingClientRect().left; return { glyph: x(s.querySelector('.dlv-sb-toggle .ic')), tools: s.querySelector('.dlv-tool-row .dla-page-tools') ? x(s.querySelector('.dla-page-tools > *')) : null }; })()`);
              console.log(`${as} sidebar out ${J(row)}`);
              if (name === "tablet") assert.ok(row.tools !== null, `${as}: the tools are a row of their own`);
              if (row.tools !== null) assert.ok(Math.abs(row.tools - row.glyph) <= 1, `${as}: the tools start under the Sidebar button's glyph: ${J(row)}`);
              await app.shot(join(shots, `${name}-${look}-expanded-sidebar-out.png`));
            }
            await then();
            at = await frame();
            whole(at, `${as}: put away again`);
            assert.equal(at.kept, was.kept, `${as}: nothing kept`);
          }
          // The keyboard in the sidebar as it goes: on the button that brings it back, never lost.
          await keys();
          await frame();
          await app.run(`([...document.querySelectorAll('.app.r27 > .col button, .app.r27 > .sh button')].find((e) => e.getClientRects().length).focus(), true)`);
          await keys();
          await frame();
          assert.equal(await app.run(`document.activeElement?.classList.contains('dlv-sb-toggle')`), true, `${as}: the focus on the button`);

          // Left with the sidebar peeked out: as it was, and the next time folded afresh.
          await button();
          await frame();
          if (name === "desktop") await press(app, ".dlv-beside");
          else await blur().then(() => escape(app));
          await back("beside again");
          const after = await app.run(READ);
          console.log(`${as} reading ${J({ line, after })}`);
          assert.ok(line !== null && after !== null && Math.abs(after - line) <= 40, `${as}: the thread is where it was read: ${J({ line, after })}`);
          whole(await expand(`${as} again`), `${as}: folded afresh`);
          if (await app.run(`(() => { const b = document.querySelector('${SURFACE} .dlv-beside'); return !!b && b.getClientRects().length > 0; })()`)) {
            await press(app, ".dlv-beside");
            await back("Show beside the thread");
            assert.equal(await app.run(`${DLP}.dataset.mode`), "beside", `${as}: beside the thread, never over it`);
            await expand(`${as} after Show beside`);
            assert.equal(name, "desktop", `${as}: offered only where the file fits beside the thread`);
          } else assert.ok(["landscape", "tablet"].includes(name), `${as}: Show beside the thread`);
          await blur();
          await escape(app);
          await back("Escape");
          await app.shot(join(shots, `${name}-${look}-after-escape.png`));

          // Left for another screen while Expanded.
          await expand(`${as} before leaving`);
          await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
          await app.until(`!document.querySelector('.th > .dlp')`, 10_000);
          const left = await frame();
          assert.ok(left.off === folded && left.kept === was.kept && left.edge === null, `${as}: the thread left: ${J(left)}`);

          // The same page by its whole path, Expanded in Files: the same window, and back.
          await open(app, mode, { project: null, screen: { kind: "files", node: node.id, path: join(own, path), view: "expanded" } });
          await app.until(`${PLACED} === 'fullpage'`, 20_000);
          await drawsPage(app, `${as} Files`);
          whole(await frame(), `${as} Files`);
          await app.shot(join(shots, `${name}-${look}-expanded-in-files.png`));
          const inFiles = await more(app, join(shots, `${name}-${look}-files-more.png`));
          assert.ok(!inFiles.some((i) => /Dim paper|new window/.test(i)), `${as} Files: ${J(inFiles)}`);
          await keys();
          assert.equal((await frame()).off, false, `${as} Files: the keys`);
          await button();
          whole(await frame(), `${as} Files: the button`);
          await outOf(app, `${SURFACE} .dlv-bar`);
          await app.until(`${PLACED} === 'panel' || !document.querySelector('${SURFACE}')`, 10_000);
          const list = await frame();
          assert.ok(list.off === folded && list.kept === was.kept && list.edge === null && list.button === null, `${as} Files: back to the list: ${J(list)}`);
        }
      }
    }

    // What can't be read has its bar all the same (Close, its name, the Sidebar button), and the keys.
    await app.run(`(localStorage.removeItem(${J(KEPT)}), true)`);
    for (const [name, w, h, touch] of SIZES_AND_SIDE.slice(0, 3)) {
      await size(app, w, h, touch);
      await beside("ink");
      await app.run(`(${LINK}.click(), true)`);
      await inPanel(name);
      await drawsPage(app, `${name} before it goes`);
      await app.run(OWN_FOLDER(join(own, "gone")));
      // Expand reads nothing again (#59658): the page loaded stays. It is read as its thread is opened again.
      await expand(`${name}: gone, still as it was loaded`);
      await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
      await app.until(`!document.querySelector('.th') && !document.querySelector('${SURFACE}')`, 10_000);
      await app.run(`(__pill.go(${J(thrd)}), true)`);
      const LOST = `!document.querySelector('${SURFACE}') && ${DLP}?.dataset.mode === 'expanded' && !document.querySelector('.dlv-state[aria-label="Opening"]')`;
      await app.until(LOST, 30_000);
      let at = await frame();
      assert.ok(at.off && !at.strip && at.button === "false" && at.edge === "toggle", `${name}: not read, its bar has the button: ${J(at)}`);
      await keys();
      at = await frame();
      assert.equal(at.off, false, `${name}: and the keys work: ${J(at)}`);
      // In Files, one shown already and gone since: known as a file, so it is Expanded, not looked for as a folder.
      const gone = { project: null, screen: { kind: "files", node: node.id, path: join(own, `gone-${name}.html`), view: "expanded" } };
      writeFileSync(gone.screen.path, PROTOTYPE);
      await open(app, "ink", gone);
      await drawsPage(app, `${name} Files before it goes`);
      await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
      await app.until(`!document.querySelector('.main.fx')`, 10_000);
      rmSync(gone.screen.path);
      await app.run(`(__pill.go(${J(gone)}), true)`);
      await app.until(`/not found|did not load/i.test(document.querySelector('.main.fx')?.innerText ?? '')`, 30_000);
      at = await frame();
      assert.ok(at.off && !at.strip && at.button === "false" && at.edge === "toggle", `${name} Files: not read, its bar has the button: ${J(at)}`);
    }

    // Two threads side by side: the file takes its own pane alone, and the sidebar is let be.
    await size(app, 1720, 900, false);
    await beside("ink");
    const other = rows(app.hub, "thread").find((x) => x.id !== thread.id && x.project === thread.project && x.state !== "archived");
    await app.run(`(__pill.split.open(${J(other.id)}, ${J(other.project)}), true)`);
    await app.until(`__pill.split.state().shown && document.querySelectorAll('.th.pane[data-split-role]').length === 2`, 15_000);
    await app.run(`(${LINK}.click(), true)`);
    await app.until(`!!${DLP}?.querySelector('.dlv-expand')`, 20_000);
    await press(app, ".dlv-expand");
    await app.until(`${DLP}?.dataset.mode === 'expanded'`, 20_000);
    let at = await frame();
    assert.ok(!at.off && at.button === null && at.edge === null && at.left > 100, `one of two panes: ${J(at)}`);
    await app.run(`(__pill.split.close(), true)`);

    // A window of its own has no sidebar: nothing folds, no button.
    await size(app, 880, 800, false);
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink&at=${Math.random()}&popout=1#/p/${thread.project}/t/${thread.id}` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27.popout') && !!${LINK}`, 40_000);
    await app.run(OWN_FOLDER(own));
    await app.run(`(${LINK}.click(), true)`);
    await app.until(`!!${DLP}?.querySelector('.dlv-expand')`, 20_000);
    await press(app, ".dlv-expand");
    await app.until(`${DLP}?.dataset.mode === 'expanded'`, 20_000);
    at = await frame();
    // The pane's own 1px rule at its start, as every pane beside an unfolded frame has.
    assert.ok(!at.off && at.button === null && at.edge === null && !at.strip && at.left <= 1 && at.right === 0, `a pop-out: ${J(at)}`);

    // Whose an Escape is while the file is Expanded.
    await size(app, 1440, 900, false);
    await beside("ink");
    await app.run(`(${LINK}.click(), true)`);
    await inPanel("Escape");
    await expand("Escape");
    const still = async (what) => {
      await escape(app);
      await sleep(400);
      assert.equal(await app.run(PLACED), "fullpage", `${what} keeps its Escape`);
    };
    await app.run(`(__pill.toast({ id: "over-file", text: "Saved", action: { label: "Undo", run: () => {} } }), true)`);
    const UNDO = `document.querySelector('.u-toast-item[data-toast="over-file"]:not([data-leaving]) .u-toast-a')`;
    await app.until(`!!${UNDO} && !document.querySelector('.u-toast-item[data-toast="over-file"]').dataset.entering`, 5_000);
    await app.run(`(${UNDO}.focus({ preventScroll: true }), true)`);
    assert.equal(await app.run(`document.activeElement === ${UNDO}`), true);
    await still("a toast");
    await app.until(`!${UNDO}`, 5_000);
    await press(app, '[aria-label="More"]');
    await app.until(`!!document.querySelector('.dlv-menu [role^=menuitem]')`, 5_000);
    await still("More");
    await app.until(`!document.querySelector('.dlv-menu [role^=menuitem]')`, 5_000);
    for (const [what, html] of [["a field", '<input id="over">'], ["a confirm", '<div id="over" role="alertdialog" tabindex="-1">Sure?</div>'], ["a popover", '<div id="over" data-slot="popover-content" data-open="" popover="manual">Words</div>']]) {
      await app.run(`(() => { ${DLP}.insertAdjacentHTML('beforeend', ${J(html)}); const e = document.getElementById('over'); e.showPopover && e.hasAttribute('popover') ? e.showPopover() : e.focus(); return true; })()`);
      if (what === "a popover") await blur();
      await still(what);
      await app.run(`(document.getElementById('over').remove(), true)`);
    }
    await blur();
    await escape(app);
    await inPanel("then the file's own");

    // A deliverable the hub keeps has an id to open a window by; its web page has no paper to dim, its words do.
    const page = seedTextDeliverable(app.hub, { name: "kept.html", mime: "text/html", text: PROTOTYPE });
    await open(app, "ink", { project: page.project, screen: { kind: "deliverable", id: page.deliverable } });
    await drawsPage(app, "a deliverable");
    let rowsOf = await more(app);
    assert.ok(rowsOf.some((i) => /Open in new window/.test(i)) && !rowsOf.some((i) => /Dim paper/.test(i)), `a web page kept: ${J(rowsOf)}`);
    const words = seedTextDeliverable(app.hub, { name: "kept.md", mime: "text/markdown", text: "# Kept\n\nWords on paper.\n" });
    await open(app, "ink", { project: words.project, screen: { kind: "deliverable", id: words.deliverable } });
    await app.until(`!!document.querySelector('${SURFACE} .dla-md-body')`, 20_000);
    rowsOf = await more(app);
    assert.ok(rowsOf.some((i) => /Open in new window/.test(i)) && rowsOf.some((i) => /Dim paper/.test(i)), `a document kept: ${J(rowsOf)}`);

    const errors = app.said.filter((x) => x.level === "error" && !/favicon|ERR_|net::|^\[network\]/i.test(x.text));
    assert.deepEqual(errors, [], "nothing said on the app's console");
  } finally {
    await app.close();
  }
});

test("a deliverable Expanded: its name keeps its room with the sidebar out, and its own window has the paid sessions' pill", { skip, timeout: 420_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedDeliverables } = await import("./deliverables-seed.mjs");
  const shots = process.env.HTML_FILE_SHOTS || mkdtempSync(join(tmpdir(), "html-file-shots-"));
  mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 834, height: 1194, hover: true, quiet: true, signal: t.signal });
  await app.listen();
  try {
    // A workbook with a proposal waiting: Rev N, the proposal's pill, Compare and Notes all stand in its bar.
    const { project, deliverable } = seedDeliverables(app.hub);
    const at = { project, screen: { kind: "deliverable", id: deliverable } };
    const BAR = `(() => {
      const s = document.querySelector('${SURFACE}'), w = (q) => { const e = s.querySelector('.dlv-bar ' + q); return e && e.getClientRects().length ? Math.round(e.getBoundingClientRect().width * 10) / 10 : 0; }, c = s.querySelector('.dlv-compare-btn');
      return { surface: Math.round(s.getBoundingClientRect().width), name: w('.dlv-title'), toggle: w('.dlv-sb-toggle'), compare: w('.dlv-compare-btn'), word: w('.dlv-compare-word'), label: c?.getAttribute('aria-label') ?? null, pill: w('.dlv-proposal-pill'), over: document.documentElement.scrollWidth - innerWidth };
    })()`;
    // The bar as it was before the button stayed in it: no button, and Compare its word.
    const BEFORE = `.dlv-bar .dlv-sb-toggle{display:none!important}.dlv-bar .dlv-compare-btn{padding-inline:12px!important}.dlv-bar .dlv-compare-btn>.ic{display:none!important}.dlv-bar .dlv-compare-word{display:inline!important}`;
    for (const [name, w, h] of [["mini", 744, 1133], ["tablet", 834, 1194]]) {
      await size(app, w, h, true);
      for (const [look, mode] of [["dark", "ink"], ["light", "paper"]]) {
        const as = `${name} ${look}`;
        await open(app, mode, at);
        await app.until(`!!document.querySelector('${SURFACE} .dlv-grid td') && !!document.querySelector('${SURFACE} .dlv-bar .dlv-proposal-pill')`, 40_000);
        await app.run(`(document.querySelector('.dlv-sb-toggle').click(), true)`);
        await app.until(`!document.querySelector('.app.r27').classList.contains('sb-off')`, 10_000);
        await sleep(600);
        const now = await app.run(BAR);
        await app.shot(join(shots, `${name}-${look}-deliverable-sidebar-out.png`));
        await app.run(`(document.head.insertAdjacentHTML('beforeend', ${J(`<style id="was">${BEFORE}</style>`)}), true)`);
        await sleep(200);
        const was = await app.run(BAR);
        await app.run(`(document.getElementById('was').remove(), true)`);
        console.log(`${as} name ${J({ now, was })}`);
        assert.ok(now.surface < 600 && now.toggle >= 44 && now.pill > 0 && now.over <= 0, `${as}: ${J(now)}`);
        assert.ok(was.toggle === 0 && was.word > 0 && was.name > 0, `${as}: as it was: ${J(was)}`);
        assert.ok(now.name >= was.name - 3, `${as}: the name keeps its room: ${J({ now, was })}`);
        assert.ok(now.compare === 44 && now.word === 0 && now.label === "Compare", `${as}: Compare is its glyph, 44px, named: ${J(now)}`);
      }
    }

    // In a window of its own there is no sidebar: the pill is in the file's bar, and the file starts on the window's edge.
    await size(app, 880, 800, false);
    for (const [look, mode] of [["dark", "ink"], ["light", "paper"]]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&at=${Math.random()}&popout=1#/p/${project}/deliverable/${deliverable}` });
      await app.until(`typeof __pill !== 'undefined' && !!__pill.sessions && !!document.querySelector('.app.r27.popout') && !!document.querySelector('${SURFACE} .dlv-grid td')`, 40_000);
      await app.run(`__pill.sessions.fixture("ios").then(() => true)`);
      await app.until(`!!document.querySelector('${SURFACE} .dlv-bar .scp')`, 10_000).catch((e) => assert.fail(`${look}: the paid session's pill in the bar: ${e.message}`));
      await sleep(400);
      const own = await app.run(`(() => { const s = document.querySelector('${SURFACE}').getBoundingClientRect(), p = document.querySelectorAll('.scp'), b = document.querySelector('.dlv-sb-toggle'); return { pills: p.length, words: p[0].textContent.trim(), wide: Math.round(p[0].getBoundingClientRect().width), left: s.left, right: innerWidth - s.right, button: !!b, strip: !!document.querySelector('.app.r27 > .sb-pull'), edge: document.documentElement.getAttribute('data-u-dlv-edge'), over: document.documentElement.scrollWidth - innerWidth }; })()`);
      console.log(`own window ${look} ${J(own)}`);
      assert.ok(own.pills === 1 && /iOS Sim/.test(own.words) && own.wide > 40, `${look}: the pill: ${J(own)}`);
      assert.ok(own.left === 0 && own.right === 0 && !own.button && !own.strip && own.edge === null && own.over <= 0, `${look}: the whole window, nothing to fold: ${J(own)}`);
      await app.shot(join(shots, `popout-${look}-deliverable-paid-session.png`));
      await app.run(`__pill.sessions.clear().then(() => true)`);
    }
    const errors = app.said.filter((x) => x.level === "error" && !/favicon|ERR_|net::|^\[network\]/i.test(x.text));
    assert.deepEqual(errors, [], "nothing said on the app's console");
  } finally {
    await app.close();
  }
});

test("an agent's index.html works in its frame and reaches nothing outside it; one whose scripts are linked says so", { skip, timeout: 420_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows, seedTextDeliverable } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const node = rows(app.hub, "node").find((n) => /studio/i.test(String(n.name ?? "")));
    const dir = join(dirname(app.hub), "files", "Film");
    writeFileSync(join(dir, "index.html"), PROTOTYPE);
    await open(app, "ink", { project: null, screen: { kind: "files", node: node.id, path: join(dir, "index.html") } });
    await drawsPage(app, "Files");

    // It works: a post through its form, a like kept in its own storage, a form left empty refused.
    const used = await inPage(app, `(() => {
      const count = () => document.querySelectorAll('#feed article').length, words = document.getElementById('words'), post = document.getElementById('post'), was = count();
      post.click();
      const empty = count() - was;
      words.value = 'Hello from the preview';
      post.click();
      const first = document.querySelector('#feed article'), like = document.querySelectorAll('#feed article')[1].querySelector('button'), before = like.textContent;
      like.click();
      return { empty, added: count() - was, says: first.querySelector('p').textContent, cleared: words.value, before, after: like.textContent, kept: localStorage.getItem('gather.liked') };
    })()`);
    assert.deepEqual(used, { empty: 0, added: 1, says: "Hello from the preview", cleared: "", before: "Like 0", after: "Like 1", kept: "[1]" });

    // An ordinary link does nothing, one within the page scrolls to it, and a dialog's own form closes it.
    const linked = await inPage(app, `(async () => {
      const add = (html) => { const d = document.createElement('div'); d.innerHTML = html; document.body.append(d); return d; };
      for (const href of ['/profile', 'about.html', 'https://example.com/', '']) { const a = add('<a><b>Go</b></a>').firstChild; a.setAttribute('href', href); a.firstChild.click(); }
      const far = add('<div style="height:3000px"></div><p id="far">Here</p>');
      add('<a href="#far">Down</a>').firstChild.click();
      await new Promise((r) => setTimeout(r, 300));
      const down = scrollY;
      far.remove();
      const box = add('<dialog><form method="dialog"><button value="ok">OK</button></form></dialog>').firstChild;
      box.showModal();
      const opened = box.open;
      box.querySelector('button').click();
      return { down: down > 1000, opened, closed: !box.open, said: box.returnValue };
    })()`);
    assert.deepEqual(linked, { down: true, opened: true, closed: true, said: "ok" });
    // What it saves through the view's own bridge is not kept in the app's storage.
    await inPage(app, `(window.pill.save({ mine: 1 }), true)`);
    await sleep(1_000);
    assert.equal(await app.run(`Object.keys(localStorage).filter((k) => k.startsWith('pill:view:')).length`), 0, "nothing kept");
    assert.equal(await app.run(`document.querySelectorAll('${SURFACE} .dla-html-live .vgo').length`), 0, "never closed by a link");

    // And nothing past its frame: each try is made from inside it, as a hostile page would.
    await app.run(`(localStorage.setItem('zz.secret', 'the app\\'s'), true)`);
    const pages = async () => (await app.cdp("Target.getTargets", {})).targetInfos.filter((t) => t.type === "page").length;
    const [href, tabs] = [await app.run("location.href"), await pages()];
    const tried = await inPage(app, `(async () => {
      const says = async (fn) => { try { const v = await fn(); return v === null || v === undefined ? 'nothing' : 'reached'; } catch (e) { return 'refused'; } };
      const loads = (el) => new Promise((ok, no) => { el.onload = () => ok(1); el.onerror = no; document.body.append(el); setTimeout(no, 3000); });
      const hub = ${J(`http://127.0.0.1:${app.port}`)};
      return {
        origin: self.origin,
        above: await says(() => parent.document),
        its: await says(() => parent.localStorage),
        store: localStorage.getItem('zz.secret'),
        cookie: document.cookie,
        database: await says(() => new Promise((ok, no) => { const r = indexedDB.open('x'); r.onsuccess = ok; r.onerror = no; })),
        fetch: await says(() => fetch(hub + '/pill.json')),
        socket: await says(() => new Promise((ok, no) => { const w = new WebSocket(hub.replace('http', 'ws')); w.onopen = () => ok(1); w.onerror = no; setTimeout(no, 3000); })),
        beacon: await says(() => loads(Object.assign(new Image(), { src: hub + '/favicon.ico' }))),
        script: await says(() => loads(Object.assign(document.createElement('script'), { src: hub + '/sandbox/frame.html' }))),
        popup: await says(() => window.open('about:blank')),
        top: await says(() => { top.location = 'about:blank'; return null; }),
        sent: await says(() => { const f = document.createElement('form'); f.action = hub; f.target = '_top'; document.body.append(f); f.submit(); return null; }),
      };
    })()`);
    console.log(`tried ${J(tried)}`);
    assert.deepEqual({ ...tried, top: undefined, sent: undefined }, { origin: "null", above: "refused", its: "refused", store: null, cookie: "", database: "refused", fetch: "refused", socket: "refused", beacon: "refused", script: "refused", popup: "nothing", top: undefined, sent: undefined });
    await sleep(500);
    assert.equal(await app.run("location.href"), href, "the window above never moved");
    assert.equal(await pages(), tabs, "no window of its own");
    assert.equal(await app.run(`!!document.querySelector('${SURFACE} .dla-html-live iframe.vfr')`), true, "still shown");
    // Leaving for another page closes the view: another page is never drawn where the app's was.
    await inPage(app, `(setTimeout(() => (location.href = 'https://example.com/'), 0), true)`);
    await app.until(`/tried to open another page/.test(document.querySelector('${SURFACE} .dla-html .vgo')?.textContent ?? '') && !document.querySelector('${SURFACE} iframe')`, 10_000);

    // A generated page whose module imports from a CDN. Preview cannot draw it, and says why.
    const LINKED = '<!doctype html><html><head><title>App</title></head><body><div id="root"></div><script type="module">import { mount } from "https://esm.sh/app"; mount(root);</script></body></html>';
    writeFileSync(join(dir, "vite.html"), LINKED);
    await open(app, "ink", { project: null, screen: { kind: "files", node: node.id, path: join(dir, "vite.html") } });
    await app.until(`document.querySelector('${SURFACE} .dla-page-linked')?.textContent.trim() === 'Scripts linked from other files are off'`, 20_000);
    for (const [name, w, h, touch] of SIZES) {
      await size(app, w, h, touch);
      await sleep(400);
      const row = await app.run(`(() => { const t = document.querySelector('${SURFACE} .dla-page-tools'), r = t.getBoundingClientRect(), parts = [...t.children].filter((e) => e.getClientRects().length).map((e) => e.getBoundingClientRect()); return { over: t.scrollWidth - t.clientWidth, inside: parts.every((p) => p.left >= r.left - 1 && p.right <= innerWidth), apart: parts.every((p, i) => !i || p.left >= parts[i - 1].right - 1), said: (() => { const s = document.querySelector('${SURFACE} .dla-page-linked'), b = s.getBoundingClientRect(), f = document.querySelector('${SURFACE} .dla-html-live').getBoundingClientRect(); return s.scrollWidth <= s.clientWidth && b.left >= 0 && b.right <= innerWidth && b.height < 48 && f.top >= b.bottom - 1; })() }; })()`);
      console.log(`linked ${name} ${J(row)}`);
      if (process.env.HTML_FILE_SHOTS) await app.shot(join(process.env.HTML_FILE_SHOTS, `${name}-dark-linked-scripts.png`));
      assert.ok(row.over <= 1 && row.inside && row.apart, `${name}: the tools stay on their one line: ${J(row)}`);
      assert.ok(row.said, `${name}: why stands on a line of its own over the page: ${J(row)}`);
    }

    // Its card in a thread says so too, on one line in the crop, in line with the file's name; a page that is whole says nothing.
    const bare = seedTextDeliverable(app.hub, { name: "app.html", mime: "text/html", text: LINKED.replace("https://esm.sh/app", "app") });
    const whole = seedTextDeliverable(app.hub, { name: "index.html", mime: "text/html", text: PROTOTYPE });
    const crop = (id) => `document.querySelector('.dlc[data-deliverable=${J(id)}] .dlc-crop')`;
    for (const [name, w, h, touch] of SIZES) {
      await size(app, w, h, touch);
      for (const [look, mode] of [["dark", "ink"], ["light", "paper"]]) {
        await open(app, mode, { project: bare.project, screen: { kind: "thread", id: bare.thread } });
        await app.until(`!!${crop(bare.deliverable)}?.querySelector('.dla-page-linked') && !!${crop(bare.deliverable)}.querySelector('.dla-html-live iframe.vfr')`, 30_000);
        await sleep(400);
        const card = await app.run(`(() => { const c = ${crop(bare.deliverable)}, s = c.querySelector('.dla-page-linked'), b = s.getBoundingClientRect(), r = c.getBoundingClientRect(), f = c.querySelector('.dla-html-live iframe.vfr').getBoundingClientRect(), p = getComputedStyle(s), n = c.closest('.dlc').querySelector('.dlc-name').getBoundingClientRect(); return { says: s.textContent.trim(), line: b.height < 40 && s.scrollWidth <= s.clientWidth, inside: b.top >= r.top - 1 && b.right <= r.right + 1, even: p.paddingTop === p.paddingBottom, over: Math.abs(f.top - b.bottom) <= 1, fills: f.bottom >= r.bottom - 1, off: Math.round((b.left + parseFloat(getComputedStyle(s).paddingLeft) - n.left) * 10) / 10 }; })()`);
        console.log(`card ${name} ${look} ${J(card)}`);
        if (process.env.HTML_FILE_SHOTS) await app.shot(join(process.env.HTML_FILE_SHOTS, `${name}-${look}-card-linked-scripts.png`));
        assert.ok(Math.abs(card.off) <= 1, `${name} ${look}: in line with the name: ${J(card)}`);
        assert.deepEqual({ ...card, off: 0 }, { says: "Scripts linked from other files are off", line: true, inside: true, even: true, over: true, fills: true, off: 0 }, `${name} ${look}`);
      }
    }
    await open(app, "ink", { project: whole.project, screen: { kind: "thread", id: whole.thread } });
    await app.until(`!!${crop(whole.deliverable)}?.querySelector('.dla-html-live iframe.vfr')`, 30_000);
    assert.equal(await app.run(`${crop(whole.deliverable)}.querySelectorAll('.dla-page-linked').length`), 0, "a page that is whole: no note on its card");

    // A short page's own colour fills its card's crop, to the bottom edge, with no note over it.
    const short = seedTextDeliverable(app.hub, { name: "status.html", mime: "text/html", text: '<!doctype html><html><head><title>Status</title><style>body{margin:0;padding:16px;background:#1f6f5c;color:#fff;font:16px sans-serif}</style></head><body>All checks passed</body></html>' });
    await size(app, 1440, 900, false);
    for (const [look, mode] of [["dark", "ink"], ["light", "paper"]]) {
      await open(app, mode, { project: short.project, screen: { kind: "thread", id: short.thread } });
      await app.until(`!!${crop(short.deliverable)}?.querySelector('.dla-html-live iframe.vfr')`, 30_000);
      await sleep(800);
      const card = await app.run(`(() => { const c = ${crop(short.deliverable)}, f = c.querySelector('.dla-html-live iframe.vfr'), r = c.getBoundingClientRect(), b = f.getBoundingClientRect(); return { own: parseFloat(f.style.height) < r.height, top: Math.abs(b.top - r.top) <= 1, bottom: b.bottom >= r.bottom - 1, sides: Math.abs(b.left - r.left) <= 1 && Math.abs(b.right - r.right) <= 1, notes: c.querySelectorAll('.dla-page-linked').length }; })()`);
      console.log(`card short ${look} ${J(card)}`);
      if (process.env.HTML_FILE_SHOTS) await app.shot(join(process.env.HTML_FILE_SHOTS, `desktop-${look}-card-short-page.png`));
      assert.deepEqual(card, { own: true, top: true, bottom: true, sides: true, notes: 0 }, `${look}: a short page fills its card`);
    }
  } finally {
    await app.close();
  }
});

test("Download saves an agent's index.html as it is, and the browser opens it from disk; the hub's address never draws it", { skip, timeout: 180_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const node = rows(app.hub, "node").find((n) => /studio/i.test(String(n.name ?? "")));
    // A name with a space, words past ASCII and no charset of its own: what a wrong address or a re-encoding would break.
    const text = PROTOTYPE.replace('<meta charset="utf-8">', '<meta charset="utf-8"><!-- crème · 你好 -->');
    const path = join(dirname(app.hub), "files", "Film", "my page é.html");
    writeFileSync(path, text);
    const saved = mkdtempSync(join(tmpdir(), "html-file-saved-"));
    await app.cdp("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: saved, eventsEnabled: true });
    await app.send("Network.enable");
    await open(app, "ink", { project: null, screen: { kind: "files", node: node.id, path } });
    await drawsPage(app, "Files");
    await app.run(`(() => { const b = document.querySelector('${SURFACE} .dlv-download-btn'); if (b) { b.click(); return true; } document.querySelector('${SURFACE} .dlv-bar [aria-label^="More"]').click(); return false; })()`);
    if (!app.downloads.length) {
      await app.until(`(() => { const i = [...document.querySelectorAll('[role=menuitem]')].find((x) => x.textContent.trim() === 'Download'); if (!i) return ${J(false)}; i.click(); return true; })()`, 10_000).catch(() => {});
    }
    for (let i = 0; i < 100 && app.downloads[0]?.state !== "completed"; i++) await sleep(100);
    console.log(`download ${J(app.downloads)}`);
    assert.equal(app.downloads.length, 1);
    assert.equal(app.downloads[0].state, "completed");
    assert.equal(app.downloads[0].name, "my page é.html");
    const file = join(saved, readdirSync(saved)[0]);
    assert.ok(readFileSync(file).equals(Buffer.from(text, "utf8")), "byte for byte");

    // Opened from disk, in a tab of its own: the page, working, its words whole.
    const tab = async (url) => {
      const { targetId } = await app.cdp("Target.createTarget", { url });
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
      return { run: async (expression) => (await app.cdp("Runtime.evaluate", { expression, returnByValue: true }, sessionId)).result?.value };
    };
    const disk = await tab(pathToFileURL(file).href);
    let posts = 0;
    for (let i = 0; i < 40 && !posts; i++) posts = (await sleep(100), await disk.run("document.querySelectorAll('#feed article').length"));
    assert.equal(posts, SHOWN);
    assert.equal(await disk.run("document.characterSet"), "UTF-8");

    // The hub's address for it: saved, never drawn and never run on the hub's origin.
    const address = app.downloads[0].url;
    if (/\/files\/stream\//.test(address)) {
      const res = await fetch(address);
      assert.match(res.headers.get("content-disposition") ?? "", /^attachment;/);
      assert.equal(res.headers.get("content-type"), "application/octet-stream");
      assert.equal(res.headers.get("x-content-type-options"), "nosniff");
      assert.match(res.headers.get("content-security-policy") ?? "", /default-src 'none'; sandbox/);
    } else assert.match(address, /^blob:/);
  } finally {
    await app.close();
  }
});

// `connect-src` does not cover WebRTC: the sandbox host page's own header does (`Connection-Allowlist: ()`), in a browser
// that knows it. Told by what reaches a STUN server, not by what the page is told: one page sent `_headers`' rule for the
// host page whole, and the same page without that one header, so a run where no packet could ever arrive never passes.
test("WebRTC from the sandbox host page, or a frame made in it, reaches nothing under its Connection-Allowlist", { skip, timeout: 180_000 }, async (t) => {
  const host = Object.values(networkInterfaces()).flat().find((i) => i && i.family === "IPv4" && !i.internal)?.address;
  if (!host) return t.skip("no network address of this machine's own to reach");
  const rule = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../public/_headers"), "utf8").split("\n/sandbox/frame.html\n")[1].split(/\n(?=\S)/)[0];
  const sent = Object.fromEntries(rule.split("\n").map((l) => l.trim()).filter((l) => l && !l.startsWith("!")).map((l) => [l.slice(0, l.indexOf(":")), l.slice(l.indexOf(":") + 1).trim()]));
  assert.equal(sent["Connection-Allowlist"], "()");
  let packets = 0;
  const stun = createSocket("udp4");
  stun.on("message", () => packets++);
  await new Promise((r) => stun.bind(0, "0.0.0.0", r));
  const call = `const c = new RTCPeerConnection({ iceServers: [{ urls: 'stun:${host}:${stun.address().port}' }] }); c.createDataChannel('x'); c.createOffer().then((o) => c.setLocalDescription(o)).catch(() => {});`;
  const page = `<!doctype html><title>rtc</title><script>try { ${call} } catch {} const f = document.createElement('iframe'); f.srcdoc = ${J(`<script>try { ${call} } catch {}</script>`).replace(/</g, "\\u003c")}; document.documentElement.append(f); window.ran = true;</script>`;
  const server = createServer((req, res) => {
    const { "Connection-Allowlist": wall, ...rest } = sent;
    res.writeHead(200, { "content-type": "text/html; charset=utf-8", ...rest, ...(req.url.startsWith("/walled") ? { "Connection-Allowlist": wall } : {}) }).end(page);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const heard = async (path) => {
      packets = 0;
      const tab = await app.page(`http://127.0.0.1:${server.address().port}${path}`);
      await tab.until("window.ran === true");
      await sleep(4_000);
      await tab.close();
      return packets;
    };
    const [open, walled] = [await heard("/open"), await heard("/walled")];
    console.log(`webrtc ${J({ open, walled })}`);
    if (!open) return t.skip("this browser sent no WebRTC packet even without the header");
    assert.equal(walled, 0, `the header lets none out (${open} without it)`);
  } finally {
    await app.close();
    server.close();
    stun.close();
  }
});
