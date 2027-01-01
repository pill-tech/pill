// Expand and Back keep the file that is already loaded, and a web page zooms (#59658), on the real app against a real
// hub, in a real Chrome. In an ask, a notice, Files and beside a thread, the page is zoomed and scrolled, then Expanded
// and put back twice (by Back, then by Escape):
//
//   - it is the same surface and the same frame all along: the frame never loads again, no skeleton is drawn, and (where
//     nothing else on the screen shows the file) nothing of it is read from the hub or fetched;
//   - the page in it is the one that was running (a mark its own window holds is still there), scrolled where it was; its
//     zoom is as it was, and what stood in the middle of the view still does, Expanded as in the panel.
//
// In Files too, edits not saved yet stay as they are across Expand and Back with nothing asked, while edits dropped on
// the way into Compare leave nothing of themselves behind (no notice, no Retry), there or back in the panel.
//
// A finger that pulls an Expanded file away puts it back the same way: nothing loaded again, nothing asked. And whichever
// way it goes back, the ask or the notice it came from stands where the reader had scrolled it.
//
// And the zoom itself, on a desktop, a tablet and a phone (a finger): the capsule's steps and its figure, the keys, a
// Ctrl+wheel on the tools, the pinch the phone and iPad apps hand on; one scroll each way; the frame's sandbox and
// address never touched. Its line of tools holds them at every width, the zoom under the page only where it has no room.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { outOf } from "./crumbs-up.mjs";
import { NOTES_TEXT, seedHtml, seedNotes } from "./deliverables-html-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const S = "section.dlv:not([data-placement=inline])";
const VIEW = `${S} .dla-html-live>.viz>.vpw`;
const FRAME = `${VIEW} iframe.vfr`;
/** The capsule drawn now: among the tools, or over the page's foot where the surface is narrow. */
const CAPSULE = `[...document.querySelectorAll(${J(`${S} .dla-zoomer`)})].find((e) => e.getClientRects().length)`;
const tool = (label) => `${CAPSULE}?.querySelector(${J(`[aria-label=${J(label)}]`)})`;
const FIGURE = `${CAPSULE}?.querySelector(".dla-zoomer-n")`;
const $ = (sel) => `document.querySelector(${J(sel)})`;
/** Every word drawn in `el`, those of a code file too: it draws its lines in a shadow root, out of `innerText`'s sight. */
const words = (el) => `(function all(n) { return (n.innerText ?? n.textContent ?? "") + [...n.querySelectorAll("*")].map((e) => (e.shadowRoot ? [...e.shadowRoot.children].filter((c) => c.tagName !== "STYLE").map(all).join("\\n") : "")).join("\\n"); })(${el})`;

/** What `expression` says inside the page shown (its frame is a process of its own). */
async function inPage(app, expression) {
  // By the frame's own address (its channel is in it): a thread's card draws the same page in a frame of its own.
  const at = await app.run(`${$(FRAME)}?.src ?? ""`);
  if (!at) return undefined;
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url === at)) {
    const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
    try {
      const r = await app.cdp("Runtime.evaluate", { expression: `document.title === "Hosted pages" && innerWidth > 0 ? (${expression}) : undefined`, returnByValue: true }, sessionId);
      if (r.result?.value !== undefined) return r.result.value;
    } finally {
      await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
    }
  }
  return undefined;
}

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];

/** What a person's hands do, on `app`. */
function hands(app) {
  const mid = (el) => app.run(`(() => { const e = ${el}; if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; })()`);
  const inView = async (el) => {
    // What is off the screen is scrolled to first, as a person would; what lies over it is a fault, by its name.
    const under = () => app.run(`(() => { const e = ${el}; if (!e) return null; const r = e.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2, hit = document.elementFromPoint(x, y); return { ok: !!hit && (e === hit || e.contains(hit)), hit: hit?.className?.baseVal ?? hit?.className ?? null, y: Math.round(y), room: innerHeight }; })()`);
    const was = await under();
    if (was && !was.ok) {
      await app.run(`(${el}.scrollIntoView({ block: "center" }), true)`);
      await sleep(300);
      const now = await under();
      console.log(`scrolled to ${el.slice(0, 120)}: ${J({ was, now })}`);
      assert.ok(now.ok, `${el}: in view and nothing over it ${J({ was, now })}`);
    }
  };
  const press = async (el) => {
    await inView(el);
    const at = await mid(el);
    assert.ok(at && at.w > 0 && at.h > 0, `${el} is drawn`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: type === "mouseMoved" ? "none" : "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: type === "mouseMoved" ? 0 : 1 });
  };
  const key = async (k, code, vk, text) => {
    await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, ...(text ? { text } : {}) });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
  };
  const wheel = (p, deltaX, deltaY, modifiers = 0) => app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: p.x, y: p.y, deltaX, deltaY, modifiers, button: "none" });
  const zoom = () => app.run(`parseInt(${FIGURE}?.querySelector("bdi")?.textContent ?? "0", 10)`);
  return { mid, inView, press, key, wheel, zoom };
}

const size = async (app, d) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: !!d.mobile });
  await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Page.reload", { ignoreCache: false });
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .scr, .app')", 30_000);
};
/**
 * Every frame's loads, counted from before the page's own first line: a frame's first may come well after it is drawn
 * (`loading="lazy"`, a busy machine), and is never taken for one a move made.
 */
const LOADS = `window.__loads = new WeakMap(); document.addEventListener("load", (e) => { if (e.target instanceof HTMLIFrameElement) window.__loads.set(e.target, (window.__loads.get(e.target) ?? 0) + 1); }, true);`;
const loadsOf = `(window.__loads.get(document.querySelector(${J(FRAME)})) ?? 0)`;
const opened = async (app) => {
  await drawn(app);
  // The view's host page loads first, then the page written in its place: settled once the page itself answers.
  for (let i = 0; ; i++) {
    const n = await app.run(loadsOf);
    const there = await inPage(app, `document.readyState === "complete"`);
    await sleep(400);
    if (there && n > 0 && (await app.run(loadsOf)) === n) return;
    assert.ok(i < 60, `the page came up: ${J({ loads: n, there })}`);
  }
};
const drawn = (app) => app.until(`(() => { const f = document.querySelector(${J(FRAME)}); return !!f && f.getBoundingClientRect().height > 100 && !!${FIGURE}; })()`, 30_000);

/** From now on: the very elements drawn, every load of the frame, every skeleton drawn, every read of the file. */
const watch = (app, id) =>
  app.run(`(() => {
    const id = ${J(id)};
    const s = document.querySelector(${J(S)}), v = document.querySelector(${J(VIEW)}), f = document.querySelector(${J(FRAME)});
    const w = (window.__w = { s, v, f, src: f.getAttribute("src"), was: window.__loads.get(f) ?? 0, waits: [], reads: [] });
    const WAIT = ".dlv-skel, .dlv-state-shell, .dla-wait, iframe.vfr";
    new MutationObserver((all) => {
      for (const m of all) for (const n of m.addedNodes) {
        if (!(n instanceof Element)) continue;
        // A thread's own cards are other surfaces: they come and go with its screen.
        for (const e of [n, ...n.querySelectorAll("*")]) if (e.matches(WAIT) && e !== f && !e.closest(".dlc, [data-placement=inline]")) w.waits.push(e.className || e.tagName);
      }
    }).observe(document.body, { childList: true, subtree: true });
    const p = __pill.the();
    const read = p.read.bind(p);
    p.read = (name, args, ...rest) => (/^deliverables\\.|stream/.test(name) && JSON.stringify(args ?? {}).includes(id) && w.reads.push(name), read(name, args, ...rest));
    const fetched = window.fetch.bind(window);
    window.fetch = (u, ...rest) => (/\\/files\\//.test(String(u?.url ?? u)) && w.reads.push(String(u?.url ?? u)), fetched(u, ...rest));
    return true;
  })()`);
const kept = (app) =>
  app.run(`(() => { const w = window.__w; return {
    surface: document.querySelector(${J(S)}) === w.s, view: document.querySelector(${J(VIEW)}) === w.v, frame: document.querySelector(${J(FRAME)}) === w.f,
    address: w.f.getAttribute("src") === w.src, sandbox: w.f.getAttribute("sandbox"), loads: (window.__loads.get(w.f) ?? 0) - w.was, waits: w.waits.slice(0, 6), reads: w.reads.slice(0, 6),
    placement: w.s.dataset.placement,
  }; })()`);

/** What part of the page stands in the middle of the view: a share of its width, and the room it is seen in. */
const middle = (app) => app.run(`(() => { const v = ${$(VIEW)}; return { at: (v.scrollLeft + v.clientWidth / 2) / v.scrollWidth, room: v.clientWidth, left: v.scrollLeft }; })()`);
/** Where the file stands on the screen, and how long the page it is in is and how far that is scrolled. */
const onPage = (app) => app.run(`(() => { const s = ${$(S)}; let p = s.parentElement; while (p && !(p.scrollHeight > p.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(p).overflowY))) p = p.parentElement; return { top: Math.round(s.getBoundingClientRect().top * 100) / 100, long: p?.scrollHeight ?? null, at: p?.scrollTop ?? null }; })()`);
/** The ask or the notice scrolled as far as it goes, where any page shorter behind the file would be cut short. */
const toEnd = async (app, h) => {
  await app.run(`(() => { let p = ${$(S)}.parentElement; while (p && !(p.scrollHeight > p.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(p).overflowY))) p = p.parentElement; if (p) p.scrollTop = p.scrollHeight; return true; })()`);
  await sleep(400);
  await h.inView($(`${S} .dlv-expand`));
  const was = await onPage(app);
  assert.ok(was.at > 40, `the page behind is scrolled ${J(was)}`);
  return was;
};
const stands = (was, now, what) => assert.ok(Math.abs(now.top - was.top) <= 1 && Math.abs(now.at - was.at) <= 1, `${what}: where the reader had it ${J({ was, now })}`);
/** The line of tools runs past its strip by this much (0: every tool on it), and where the zoom is drawn. */
const lineOf = `(() => {
  const s = ${$(S)}, t = s.querySelector(".dla-page-tools"), strip = t.closest(".dlv-tool-row, .dlv-bottom, .dlv-bar-slot"), c = ${CAPSULE};
  return { width: Math.round(s.getBoundingClientRect().width * 100) / 100, strip: strip.className, past: Math.max(strip.scrollWidth - strip.clientWidth, t.scrollWidth - t.clientWidth), over: c.classList.contains("dla-zoom-foot"), words: [...t.querySelectorAll(".vsg-w .vtw")].every((e) => e.getBoundingClientRect().width > 4) };
})()`;
const lineFits = async (app, name) => {
  const line = await app.run(lineOf);
  assert.ok(line.past <= 0, `${name}: every tool on its line ${J(line)}`);
};

/** Every save refused from here on, and what the page asks answered yes, and counted. */
const REFUSE = `(() => {
  window.__asked = [];
  window.confirm = (words) => (window.__asked.push(words), true);
  const p = __pill.the(), send = p.send.bind(p);
  p.send = (name, args, ...rest) => (name === "deliverable.commit_revision" ? { answer: Promise.resolve({ ok: false, reason: "The hub couldn't be reached" }) } : send(name, args, ...rest));
  return true;
})()`;

/** Zoomed and scrolled, then Expanded and put back, twice. `reads`: nothing else on the screen reads the file. */
async function expandAndBack(app, name, { big, reads = true, escape = true }) {
  const h = hands(app);
  for (let i = 0; i < 3; i++) await h.press(tool("Zoom in"));
  assert.equal(await h.zoom(), 195, `${name}: three steps in`);
  await sleep(300);
  // Off the middle, so a place kept in pixels would show: the room Expanded is another width.
  await app.run(`(() => { const v = ${$(VIEW)}; v.scrollLeft = Math.round(v.clientWidth * 0.75); return true; })()`);
  // Down the page, by a real wheel over it; the frame just resized may take a moment to be the one under the pointer.
  await inPage(app, `(window.__mark = "the same page", true)`);
  const over = await app.run(`(() => { const r = ${$(VIEW)}.getBoundingClientRect(); const x = r.left + r.width / 2, y = (Math.max(0, r.top) + Math.min(innerHeight, r.bottom)) / 2; return { x, y, hit: document.elementFromPoint(x, y)?.className ?? null }; })()`);
  assert.equal(over.hit, "vfr", `${name}: nothing lies over the page`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: over.x, y: over.y, button: "none" });
  let down = 0;
  for (let i = 0; i < 6 && !(down > 0); i++) {
    await h.wheel(over, 0, 120);
    await sleep(400);
    down = await inPage(app, "Math.round(scrollY)");
  }
  assert.ok(down > 0, `${name}: a wheel over the page scrolls it`);

  const was = await middle(app);
  assert.ok(was.left > 40, `${name}: panned ${J(was)}`);
  const held = async (what) => {
    const now = await middle(app);
    // To a pixel or two of the page as it is drawn.
    assert.ok(Math.abs(now.at - was.at) <= 1 / now.room, `${name}, ${what}: the same place in the middle ${J({ was, now })}`);
    return now;
  };
  await lineFits(app, `${name}, in the panel`);
  const ways = escape ? ["Back", "Escape"] : ["Back", "Back"];
  for (const [i, way] of ways.entries()) {
    await h.press($(`${S} .dlv-expand`));
    await app.until(`document.querySelector(${J(S)})?.dataset.placement === ${J(big)}`, 10_000);
    await sleep(700);
    const at = await kept(app);
    assert.deepEqual({ ...at, reads: reads ? at.reads : [] }, { surface: true, view: true, frame: true, address: true, sandbox: "allow-scripts", loads: 0, waits: [], reads: [], placement: big }, `${name}: Expanded (${i + 1})`);
    const wide = await held(`Expanded (${i + 1})`);
    assert.ok(wide.room > was.room, `${name}: more room Expanded ${J({ was, wide })}`);
    await lineFits(app, `${name}, Expanded`);
    assert.equal(await h.zoom(), 195, `${name}: its zoom Expanded`);
    if (way === "Back") await outOf(app, `${S} .dlv-bar`, h.press);
    else await h.key("Escape", "Escape", 27);
    await app.until(`document.querySelector(${J(S)})?.dataset.placement === "panel"`, 10_000);
    await sleep(700);
    const back = await kept(app);
    assert.deepEqual({ ...back, reads: reads ? back.reads : [] }, { surface: true, view: true, frame: true, address: true, sandbox: "allow-scripts", loads: 0, waits: [], reads: [], placement: "panel" }, `${name}: ${way} (${i + 1})`);
    await held(`${way} (${i + 1})`);
    assert.equal(await h.zoom(), 195, `${name}: its zoom after ${way}`);
  }
  const end = await inPage(app, `({ mark: window.__mark ?? null, y: Math.round(scrollY) })`);
  assert.equal(end?.mark, "the same page", `${name}: the page running is the one that was`);
  assert.ok(end.y > 0, `${name}: still scrolled down (${down} then, ${end.y} now)`);
}

test("Expand and Back keep the loaded file: the same frame, nothing read, no skeleton, its zoom and place as they were", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ signal: t.signal, width: 1440, height: 900, listen: true });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LOADS });
    const w = seedHtml(app.hub);
    const go = (screen, project = w.project) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
    for (const d of DEVICES) {
      const big = d.mobile ? "mobile" : "fullpage";
      for (const [where, screen] of [["ask", { kind: "needs", ask: w.ask }], ["notice", { kind: "needs", notice: w.notice }]]) {
        await t.test(`${where}, ${d.name}`, async () => {
          await size(app, d);
          await go(screen);
          await opened(app);
          await app.run(`(document.querySelector(${J(VIEW)}).scrollIntoView({ block: "center" }), true)`);
          await sleep(500);
          await watch(app, w.deliverable);
          await expandAndBack(app, `${where}, ${d.name}`, { big });
        });
      }
    }
    const long = seedHtml(app.hub, { long: true });
    for (const d of DEVICES)
      for (const [where, screen] of [["ask", { kind: "needs", ask: long.ask }], ["notice", { kind: "needs", notice: long.notice }]])
        await t.test(`the ${where} stands where it was scrolled to, ${d.name}`, async () => {
          await size(app, d);
          await go(screen, long.project);
          await opened(app);
          const h = hands(app);
          const was = await toEnd(app, h);
          for (const way of ["Back", "Escape"]) {
            await h.press($(`${S} .dlv-expand`));
            await app.until(`${$(S)}?.dataset.placement === ${J(d.mobile ? "mobile" : "fullpage")}`, 10_000);
            await sleep(500);
            const there = await onPage(app);
            assert.ok(Math.abs(there.long - was.long) <= 1, `${way}: the page behind is as long as it was ${J({ was, there })}`);
            if (way === "Back") await outOf(app, `${S} .dlv-bar`, h.press);
            else await h.key("Escape", "Escape", 27);
            await app.until(`${$(S)}?.dataset.placement === "panel"`, 10_000);
            await sleep(500);
            stands(was, await onPage(app), way);
          }
          assert.equal(await app.run(`document.querySelectorAll(".akp-hold").length`), 0, "nothing is left of its place kept");
        });
    await t.test("an ask's file on a desktop: Notes by Expanded's own default, and put away again", async () => {
      await size(app, DEVICES[0]);
      await go({ kind: "needs", ask: w.ask });
      await opened(app);
      const h = hands(app);
      const notes = () => app.run(`!!document.querySelector(${J(`${S} .dlv-notes`)})?.getClientRects().length`);
      assert.equal(await notes(), false);
      await h.press($(`${S} .dlv-expand`));
      await app.until(`!!document.querySelector(${J(`${S} .dlv-notes`)})?.getClientRects().length`, 5_000);
      await outOf(app, `${S} .dlv-bar`, h.press);
      await app.until(`document.querySelector(${J(S)})?.dataset.placement === "panel"`, 5_000);
      await sleep(300);
      assert.equal(await notes(), false, "back in the column, Notes is not left over the file");
    });
    await t.test("Files, desktop: the reader beside the list is the one Expanded", async () => {
      await size(app, DEVICES[0]);
      await go({ kind: "files", node: w.node, path: w.filePath }, null);
      await opened(app);
      await watch(app, w.filePath);
      await expandAndBack(app, "Files", { big: "fullpage" });
      const box = await app.run(`(() => { const r = (s) => { const e = document.querySelector(s); if (!e) return null; const b = e.getBoundingClientRect(); return { w: Math.round(b.width), h: Math.round(b.height) }; }; return { list: r(".fx-list"), read: r(".fx-read") }; })()`);
      assert.ok(box.list?.w > 200 && box.read?.w > 300, `the list is back beside it ${J(box)}`);
      const h = hands(app);
      await h.press($(`${S} .dlv-expand`));
      await app.until(`document.querySelector(${J(S)})?.dataset.placement === "fullpage"`, 10_000);
      await sleep(300);
      const whole = await app.run(`(() => { const m = document.querySelector(".main.fx").getBoundingClientRect(), s = document.querySelector(${J(S)}).getBoundingClientRect(); return { dw: Math.round(document.querySelector(".main.fx").clientWidth - s.width), dh: Math.round(m.height - s.height), list: !!document.querySelector(".fx-list"), bar: !!document.querySelector(".fx .u-bar") }; })()`);
      assert.deepEqual(whole, { dw: 0, dh: 0, list: false, bar: false }, "Expanded, the pane is the file");
    });
    await t.test("Files, desktop: edits not saved yet", async (t) => {
      const n = seedNotes(app.hub, w);
      const h = hands(app);
      const text = `document.querySelector(${J(`${S} textarea.dla-ed-text`)})`;
      const button = (word) => `[...document.querySelectorAll(${J(`${S} :is(button, [role=radio])`)})].find((e) => (e.getAttribute("aria-label") ?? e.textContent.trim()) === ${J(word)} && e.getClientRects().length)`;
      /** What the file shows of an edit: the words in its editor, its notice, its save word; and what was asked. */
      const said = () => app.run(`({ text: ${text}?.value ?? null, body: ${words($(S))}, notice: document.querySelector(${J(`${S} .dla-edit-notice`)})?.innerText ?? null, failed: !!document.querySelector(${J(`${S} .dlv-save.is-error`)}), asked: window.__asked.length })`);
      const open = async () => {
        await size(app, DEVICES[0]);
        await app.run(REFUSE);
        await go({ kind: "files", node: w.node, path: n.path }, null);
        await app.until(`!!(${button("Edit")})`, 30_000);
        await h.press(button("Edit"));
        await app.until(`!!${text}`, 10_000);
        await app.run(`(() => { const e = ${text}; e.focus(); e.setSelectionRange(0, 0); return true; })()`);
        await app.send("Input.insertText", { text: "Mine: " });
        await app.until(`${text}.value.startsWith("Mine: ") && !!document.querySelector(${J(`${S} .dla-edit-notice .dlv-retry`)})`, 15_000);
      };
      const place = (p) => app.until(`document.querySelector(${J(S)})?.dataset.placement === ${J(p)}`, 10_000);

      await t.test("Expand and Back keep them, in the same editor, and ask nothing", async () => {
        await open();
        await app.run(`(window.__editor = ${text}, true)`);
        for (const way of ["Back", "Escape"]) {
          await h.press($(`${S} .dlv-expand`));
          await place("fullpage");
          await sleep(500);
          const there = await said();
          assert.ok(there.text?.startsWith("Mine: ") && there.asked === 0, `Expanded ${J(there)}`);
          if (way === "Back") await outOf(app, `${S} .dlv-bar`, h.press);
          else {
            await app.run(`(${$(`${S} .dlv-title`)}.focus(), true)`);
            await h.key("Escape", "Escape", 27);
          }
          await place("panel");
          await sleep(500);
          const back = await said();
          assert.equal(back.text, `Mine: ${NOTES_TEXT[1]}`, `${way}: every word is there`);
          assert.equal(back.asked, 0, `${way}: nothing asked`);
          assert.equal(await app.run(`${text} === window.__editor`), true, `${way}: the same editor`);
        }
      });
      await t.test("dropped on the way into Compare, nothing of them is left, there or back in the panel", async () => {
        await open();
        await h.press($(`${S} .dlv-rev-btn`));
        await app.until(`!!document.querySelector('.dlv-rev-menu [role^=menuitem]')`, 5_000);
        await sleep(300);
        await h.press(`[...document.querySelectorAll('.dlv-rev-menu [role^=menuitem]')].find((e) => e.textContent.includes("Compare"))`);
        await place("compare");
        await sleep(1200);
        const there = await said();
        assert.equal(there.asked, 1, "asked once, before Compare");
        assert.deepEqual([there.notice, there.failed], [null, false], `in Compare ${J(there)}`);
        assert.ok(!there.body.includes("Mine: "), "the edits are gone");
        // Compare's own toggle is the way back to Expanded, and from there beside the list.
        await h.press($(`${S} .dlv-compare-btn`));
        await place("fullpage");
        await outOf(app, `${S} .dlv-bar`, h.press);
        await place("panel");
        await app.until(`!!(${button("Edit")})`, 15_000);
        await sleep(800);
        const back = await said();
        assert.ok(back.body.includes("Doors at ten."), `the file is read again ${J(back)}`);
        assert.deepEqual([back.notice, back.failed, back.asked], [null, false, 1], `back in the panel ${J(back)}`);
        assert.ok(!back.body.includes("Mine: ") && !back.body.includes("weren't saved"), "nor there");
      });
    });
    await t.test("beside a thread, desktop: Expanded at its own address and Back", async () => {
      await size(app, DEVICES[0]);
      await go({ kind: "thread", id: w.thread });
      const card = `.dlc[data-deliverable=${J(w.deliverable)}]`;
      await app.until(`!!document.querySelector(${J(card)})`, 30_000);
      await sleep(800);
      await app.run(`(() => { const c = document.querySelector(${J(card)}); c.scrollIntoView({ block: "center" }); (c.querySelector(".dlc-crop") ?? c).click(); return true; })()`);
      await opened(app);
      await sleep(500);
      await watch(app, w.deliverable);
      // The thread's own card reads the file as its screen comes back, so only this surface is held to nothing.
      await expandAndBack(app, "thread", { big: "fullpage", reads: false, escape: false });
    });
    const said = app.said.filter((x) => x.level === "error").map((x) => x.text.slice(0, 300));
    assert.deepEqual(said, [], "the page said nothing wrong");
  } finally {
    await app.close();
  }
});

test("a finger pulls an Expanded file back to its ask or notice: the same file, its zoom and unsaved edits with it, nothing asked", { timeout: 600_000 }, async (t) => {
  // A finger's Chrome is another Chrome: what `pointer: coarse` says is settled as it starts.
  const app = await openApp({ signal: t.signal, width: 834, height: 1194, listen: true, chrome: ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"] });
  try {
    // The app under test keeps still, and a finger then pulls nothing (`reducedMotion`): it moves here, as it does for anyone.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `${LOADS} window.__PILL_MOTION__ = true;` });
    const w = seedHtml(app.hub);
    const n = seedNotes(app.hub, w, { ask: true });
    const long = seedHtml(app.hub, { long: true });
    const h = hands(app);
    const go = (screen) => app.run(`(__pill.go({ project: ${J(w.project)}, screen: ${J(screen)} }), true)`);
    /** Down from the bar, as a finger takes it, and let go. */
    const pull = async () => {
      const at = await h.mid($(`${S} .dlv-title`));
      const touch = (type, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: y === undefined ? [] : [{ x: at.x, y, id: 1 }] });
      await touch("touchStart", at.y);
      for (let i = 1; i <= 14; i++) await sleep(18), await touch("touchMove", at.y + i * 26);
      await sleep(90);
      await touch("touchEnd");
      await app.until(`${$(S)}?.dataset.placement === "panel" && !document.querySelector("[data-pull], .pull-room, .pull-under, .pull-cover")`, 10_000);
      await sleep(900);
    };
    /** Nothing of the pull is left on the file. */
    const clean = () => app.run(`(() => { const s = ${$(S)}, c = getComputedStyle(s); return { opacity: c.opacity, moved: [c.transform, c.translate, c.scale].filter((x) => x !== "none").length, clip: c.clipPath, shown: s.getBoundingClientRect().height > 100 }; })()`);
    const CLEAN = { opacity: "1", moved: 0, clip: "none", shown: true };
    // Before anything here is left unsaved.
    await t.test("a notice's Compare on a phone: the two revisions, and Back mounts the delivered one again", async () => {
      await size(app, DEVICES[2]);
      await go({ kind: "needs", notice: n.moved });
      const link = `document.querySelector(".akn-file .akp-cue button.lk")`;
      await app.until(`!!${link} && ${$(S)}?.dataset.placement === "panel"`, 30_000);
      await sleep(600);
      await app.run(`(window.__was = ${$(S)}, true)`);
      await h.press(link);
      await app.until(`${$(S)}?.dataset.placement === "compare" && document.querySelectorAll(${J(`${S} .dlv-cmp-head`)}).length === 2`, 15_000);
      await sleep(500);
      await outOf(app, `${S} .dlv-bar`, h.press);
      await app.until(`${$(S)}?.dataset.placement === "panel" && ${$(S)} !== window.__was`, 15_000);
      await app.until(`${words($(S))}.includes("Doors at nine.")`, 15_000).catch(async () => assert.fail(`the delivered revision is drawn again: ${J((await app.run(words($(S)))).slice(0, 600))}`));
    });
    for (const d of DEVICES.filter((x) => x.touch)) {
      const big = d.mobile ? "mobile" : "fullpage";
      for (const [where, screen] of [["ask", { kind: "needs", ask: w.ask }], ["notice", { kind: "needs", notice: w.notice }]]) {
        await t.test(`a page zoomed: ${where}, ${d.name}`, async () => {
          await size(app, d);
          await go(screen);
          await opened(app);
          await app.run(`(${$(VIEW)}.scrollIntoView({ block: "center" }), true)`);
          await sleep(500);
          await watch(app, w.deliverable);
          for (let i = 0; i < 3; i++) await h.press(tool("Zoom in"));
          await app.run(`(() => { const v = ${$(VIEW)}; v.scrollLeft = Math.round(v.clientWidth * 0.75); return true; })()`);
          await inPage(app, `(window.__mark = "the same page", true)`);
          await sleep(300);
          const was = await middle(app);
          await h.press($(`${S} .dlv-expand`));
          await app.until(`${$(S)}?.dataset.placement === ${J(big)}`, 10_000);
          await sleep(900);
          await pull();
          assert.deepEqual(await kept(app), { surface: true, view: true, frame: true, address: true, sandbox: "allow-scripts", loads: 0, waits: [], reads: [], placement: "panel" });
          assert.equal(await h.zoom(), 195);
          const now = await middle(app);
          assert.ok(Math.abs(now.at - was.at) <= 1 / now.room, `the same place in the middle ${J({ was, now })}`);
          assert.equal(await inPage(app, "window.__mark"), "the same page");
          assert.deepEqual(await clean(), CLEAN);
        });
      }
      for (const [where, screen] of [["ask", { kind: "needs", ask: long.ask }], ["notice", { kind: "needs", notice: long.notice }]])
        await t.test(`the ${where} stands where it was scrolled to, ${d.name}`, async () => {
          await size(app, d);
          await go(screen);
          await opened(app);
          const was = await toEnd(app, h);
          await h.press($(`${S} .dlv-expand`));
          await app.until(`${$(S)}?.dataset.placement === ${J(big)}`, 10_000);
          await sleep(900);
          await pull();
          stands(was, await onPage(app), "pulled back");
        });
      for (const [where, screen] of [["ask", { kind: "needs", ask: n.ask }], ["notice", { kind: "needs", notice: n.notice }]]) await t.test(`edits not saved yet: ${where}, ${d.name}`, async () => {
        await size(app, d);
        await app.run(REFUSE);
        await go(screen);
        const text = `document.querySelector(${J(`${S} textarea.dla-ed-text`)})`;
        const edit = `[...document.querySelectorAll(${J(`${S} button`)})].find((e) => e.getAttribute("aria-label") === "Edit" && e.getClientRects().length)`;
        // Edited Full screen, where there is the room to, on a phone as on an iPad.
        await app.until(`!!${$(`${S} .dlv-expand`)}`, 30_000);
        await sleep(600);
        await h.press($(`${S} .dlv-expand`));
        await app.until(`${$(S)}?.dataset.placement === ${J(big)} && !!(${edit})`, 10_000);
        await sleep(600);
        await h.press(edit);
        await app.until(`!!${text}`, 10_000);
        await app.run(`(() => { const e = ${text}; e.focus(); e.setSelectionRange(0, 0); return true; })()`);
        await app.send("Input.insertText", { text: "Mine: " });
        await app.until(`${text}.value.startsWith("Mine: ") && !!${$(`${S} .dla-edit-notice .dlv-retry`)}`, 15_000);
        await app.run(`(window.__editor = ${text}, document.activeElement.blur(), getSelection().removeAllRanges(), true)`);
        await pull();
        assert.deepEqual(await app.run(`({ text: ${text}?.value ?? null, same: ${text} === window.__editor, asked: window.__asked.length })`), { text: `Mine: ${NOTES_TEXT[1]}`, same: true, asked: 0 });
        assert.deepEqual(await clean(), CLEAN);
      });
    }
    const said = app.said.filter((x) => x.level === "error").map((x) => x.text.slice(0, 300));
    assert.deepEqual(said, [], "the page said nothing wrong");
  } finally {
    await app.close();
  }
});

test("an HTML file zooms: its capsule, the keys, a Ctrl+wheel, the shells' pinch; one scroll each way", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ signal: t.signal, width: 1440, height: 900 });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LOADS });
    const w = seedHtml(app.hub);
    const h = hands(app);
    const box = () =>
      app.run(`(() => { const v = document.querySelector(${J(VIEW)}), f = v.querySelector("iframe").getBoundingClientRect(); return { w: v.clientWidth, h: v.clientHeight, sw: v.scrollWidth, sh: v.scrollHeight, left: v.scrollLeft, fw: f.width, fh: f.height, inner: v.querySelector("iframe").clientWidth }; })()`);
    const near = (a, b, msg) => assert.ok(Math.abs(a - b) <= 1.5, `${msg}: ${a} ≈ ${b}`);
    for (const d of DEVICES) {
      await t.test(d.name, async () => {
        await size(app, d);
        await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(w.ask)} } }), true)`);
        await opened(app);
        await h.press($(`${S} .dlv-expand`));
        await app.until(`document.querySelector(${J(S)})?.dataset.placement === ${J(d.mobile ? "mobile" : "fullpage")}`, 10_000);
        await sleep(600);
        await watch(app, w.deliverable);

        // At 100%, as the view fits it: a desktop's width made smaller on a tablet, the room's own elsewhere.
        let b = await box();
        near(b.fw, b.w, "as wide as the view");
        near(b.fh, b.h, "as tall as the view");
        const plain = b.inner;

        // In: the page keeps its own width and is drawn larger, panned by the stage, never a second scroll down.
        for (let i = 0; i < 3; i++) await h.press(tool("Zoom in"));
        assert.equal(await h.zoom(), 195);
        b = await box();
        near(b.inner, plain, "laid out at the width it had");
        near(b.fw, b.w * 1.953125, "drawn at the zoom, once");
        near(b.fh, b.h, "never taller than the view");
        near(b.sw, b.w * 1.953125, "all of it within the pan");
        assert.equal(b.sh, b.h, "one scroll down the page: its own");
        near(b.left, (b.w * 0.953125) / 2, "zoomed about the page's middle");

        // The figure is the way back.
        await h.press(FIGURE);
        assert.equal(await h.zoom(), 100);
        b = await box();
        near(b.inner, plain, "as it was");
        near(b.sw, b.w, "nothing left to pan");

        // Out: more of the page, the view filled.
        await h.press(tool("Zoom out"));
        assert.equal(await h.zoom(), 80);
        b = await box();
        near(b.inner, plain / 0.8, "laid out wider");
        near(b.fw, b.w, "and drawn as wide as the view");
        near(b.fh, b.h, "and as tall");
        assert.ok(b.sw - b.w <= 1, "nothing to pan");
        for (let i = 0; i < 3; i++) if (!(await app.run(`${tool("Zoom out")}.disabled`))) await h.press(tool("Zoom out"));
        assert.equal(await h.zoom(), 50);
        assert.equal(await app.run(`${tool("Zoom out")}.disabled`), true, "no further out");
        const loads = (await kept(app)).loads;
        assert.equal(loads, 0, "no zoom loads the page again");

        // The keys, on the view.
        await app.run(`(${$(`${S} .dla-html-live`)}.focus(), true)`);
        await h.key("0", "Digit0", 48, "0");
        assert.equal(await h.zoom(), 100);
        await h.key("+", "Equal", 187, "+");
        await h.key("=", "Equal", 187, "=");
        assert.equal(await h.zoom(), 156);
        await h.key("-", "Minus", 189, "-");
        assert.equal(await h.zoom(), 125);
        await h.key("0", "Digit0", 48, "0");

        // Where the keys are on the capsule is seen in Dark and in Light, by a tone off what it stands on: no outline is.
        const tones = await app.run(`(() => {
          const root = document.documentElement, was = root.dataset.mode, c = ${CAPSULE}, out = [];
          const ctx = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
          const rgb = (v) => { ctx.clearRect(0, 0, 1, 1); ctx.fillStyle = v; ctx.fillRect(0, 0, 1, 1); return [...ctx.getImageData(0, 0, 1, 1).data]; };
          for (const mode of ["ink", "paper"]) {
            root.dataset.mode = mode;
            for (const b of c.querySelectorAll("button:not(:disabled)")) {
              b.style.transition = "none";
              b.focus();
              const on = rgb(getComputedStyle(b).backgroundColor), under = rgb(getComputedStyle(c, "::before").backgroundColor);
              out.push({ mode, name: b.getAttribute("aria-label") ?? b.className, seen: b.matches(":focus-visible"), alpha: on[3], step: Math.max(...[0, 1, 2].map((i) => Math.abs(on[i] - under[i]))) });
              b.style.removeProperty("transition");
            }
          }
          if (was === undefined) delete root.dataset.mode; else root.dataset.mode = was;
          // On the page itself, which covers the box they are on: the whole capsule says so, till they leave it.
          const next = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
          const face = () => rgb(getComputedStyle(c, "::before").backgroundColor);
          const off = face(), live = ${$(`${S} .dla-html-live`)};
          live.focus();
          return next().then(() => {
            const on = face();
            out.push({ mode: "page", name: "page", seen: live.matches(":focus-visible") && c.classList.contains("has-keys"), alpha: on[3], step: Math.max(...[0, 1, 2].map((i) => Math.abs(on[i] - off[i]))) });
            return out;
          });
        })()`);
        assert.equal(tones.length, 7, J(tones));
        for (const x of tones) assert.ok(x.seen && x.alpha === 255 && x.step >= 8, `the keys are seen on it ${J(x)}`);

        // A Ctrl+wheel on the tools zooms the page shown, never the app.
        const tools = await h.mid($(`${S} .dla-page-tools`));
        for (let i = 0; i < 4; i++) await h.wheel(tools, 0, -12, 2);
        await sleep(200);
        assert.ok((await h.zoom()) > 130, `Ctrl+wheel: ${await h.zoom()}%`);
        assert.equal(await app.run(`Math.round((visualViewport?.scale ?? 1) * 100)`), 100);
        await h.key("0", "Digit0", 48, "0");

        // The apps' shells: their event on the frame, as their scripts send it, the point under the fingers held.
        const pinch = await app.run(`(() => {
          const v = document.querySelector(${J(VIEW)}), r = v.getBoundingClientRect(), x = r.left + r.width * 0.75, y = r.top + r.height / 2;
          const el = document.elementFromPoint(x, y);
          const on = () => (v.scrollLeft + x - r.left) / v.querySelector("iframe").getBoundingClientRect().width;
          const was = on();
          const taken = [["start", 1], ["change", 1.01], ["change", 1.4], ["change", 2], ["end", 2]].map(([phase, scale]) => { const e = new CustomEvent("pill:trackpad-pinch", { bubbles: true, cancelable: true, detail: { phase, scale, clientX: x, clientY: y } }); el.dispatchEvent(e); return e.defaultPrevented; });
          return { tag: el.tagName, frame: el.className, inside: !!el.closest("[data-pinch-iframe]"), taken: taken.every(Boolean), was, now: on() };
        })()`);
        assert.equal(pinch.tag, "IFRAME");
        assert.ok(pinch.inside && pinch.taken, J(pinch));
        assert.equal(await h.zoom(), 200);
        assert.ok(Math.abs(pinch.now - pinch.was) < 0.004, `the point stays under the fingers ${J(pinch)}`);

        // Safari says one pinch twice, its own gesture and a Ctrl+wheel: the gesture alone zooms, and once it is over the
        // wheel does again.
        const twice = await app.run(`(() => {
          const el = ${$(`${S} .dla-html-live`)}, r = el.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + 20;
          const z = () => parseInt(${FIGURE}.querySelector("bdi").textContent, 10);
          const g = (type, scale) => { const e = new Event(type, { bubbles: true, cancelable: true }); Object.assign(e, { scale, clientX: x, clientY: y }); el.dispatchEvent(e); };
          const w = () => { const e = new WheelEvent("wheel", { bubbles: true, cancelable: true, ctrlKey: true, deltaY: -10, clientX: x, clientY: y }); el.dispatchEvent(e); return e.defaultPrevented; };
          const next = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
          return (async () => { g("gesturestart", 1); g("gesturechange", 0.75); await next(); const by = z(); const held = w(); await next(); const during = z(); g("gestureend", 0.75); w(); await next(); return { by, held, during, after: z() }; })();
        })()`);
        assert.ok(twice.by === 150 && twice.held && twice.during === 150 && twice.after > 150, `one pinch is one zoom ${J(twice)}`);
        await app.run(`(${$(`${S} .dla-html-live`)}.focus(), true)`);
        await h.key("0", "Digit0", 48, "0");
        for (let i = 0; i < 3; i++) await h.press(tool("Zoom in"));

        // Source has no zoom to press, and Preview comes back at the one it had.
        const part = (word) => `[...document.querySelectorAll(${J(`${S} .dla-page-tools .vsg-w [data-slot=segmented-control-item]`)})].find((e) => e.textContent.trim() === ${J(word)})`;
        await h.press(part("Source"));
        await app.until(`!${$(VIEW)}`, 5_000);
        assert.ok(await app.run(`(() => { const c = ${CAPSULE}; return !c || [...c.querySelectorAll("button")].every((b) => b.disabled); })()`), "dimmed, or gone with the page it stood on");
        await h.press(part("Preview"));
        await app.until(`!!${$(FRAME)}`, 5_000);
        assert.equal(await h.zoom(), 195);

        // A phone on its stage keeps a phone's width, larger and smaller, in the stage's middle.
        if (!d.touch) {
          await h.press($(`${S} .dla-page-seen [title="Mobile"]`));
          await app.until(`${$(FRAME)}.hasAttribute("data-narrow")`, 5_000);
          await h.press(FIGURE);
          for (const [step, times, z] of [["Zoom in", 2, 1.5625], ["Zoom out", 4, 0.64]]) {
            for (let i = 0; i < times; i++) await h.press(tool(step));
            const m = await app.run(`(() => { const v = ${$(VIEW)}.getBoundingClientRect(), f = ${$(FRAME)}, r = f.getBoundingClientRect(); return { inner: f.clientWidth, w: r.width, off: Math.abs(r.left - v.left - (v.right - r.right)), below: v.bottom - r.bottom, above: r.top - v.top }; })()`);
            near(m.inner, 390, `${step}: a phone's width`);
            near(m.w, 390 * z, `${step}: drawn at the zoom`);
            assert.ok(m.off <= 2, `${step}: in the middle ${J(m)}`);
            near(m.above, m.below, `${step}: the stage above and below it`);
          }
          await h.press($(`${S} .dla-page-seen [title="Desktop"]`));
          await h.press(FIGURE);
        }

        // Its tools: one line inside the surface, nothing past its edge; a finger's 44px where it is a finger's.
        const row = await app.run(`(() => {
          const s = ${$(S)}.getBoundingClientRect(), t = ${$(`${S} .dla-page-tools`)}, c = ${CAPSULE};
          const kids = [...t.children, c].filter((e) => e.getClientRects().length).map((e) => e.getBoundingClientRect());
          const strip = t.closest(".dlv-tool-row, .dlv-bottom, .dlv-bar-slot");
          return { over: c.classList.contains("dla-zoom-foot"), out: kids.filter((b) => b.left < s.left - 0.5 || b.right > s.right + 0.5).length, cut: strip ? strip.scrollWidth - strip.clientWidth : 0, hits: [...c.querySelectorAll("button")].map((e) => { const b = e.getBoundingClientRect(); return Math.round(Math.min(b.width, b.height)); }), coarse: matchMedia("(pointer: coarse)").matches, width: Math.round(s.width) };
        })()`);
        assert.equal(row.out, 0, `every tool inside the surface ${J(row)}`);
        assert.ok(row.cut <= 0, `no tool cut off or scrolled to ${J(row)}`);
        assert.equal(row.over, !!d.mobile, "under the page on a phone alone, Expanded");
        if (row.coarse || d.mobile) assert.ok(row.hits.every((x) => x >= 44), `44px under a finger ${J(row)}`);
        console.log(`tools, ${d.name}: ${J(row)}`);
      });
    }
  } finally {
    await app.close();
  }
});

test("the line of tools holds every tool at any width: words, then glyphs, then the zoom under the page", { timeout: 600_000 }, async (t) => {
  for (const finger of [false, true]) {
    // A finger's Chrome is another Chrome: what `pointer: coarse` says is settled as it starts.
    const app = await openApp({ signal: t.signal, width: 1440, height: 900, ...(finger ? { chrome: ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"] } : { hover: true }) });
    try {
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LOADS });
      const w = seedHtml(app.hub);
      const h = hands(app);
      await size(app, { ...DEVICES[0], touch: finger });
      assert.equal(await app.run(`matchMedia("(pointer: coarse)").matches`), finger);
      await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(w.ask)} } }), true)`);
      await opened(app);
      for (const big of [false, true]) {
        const name = `${finger ? "a finger" : "a mouse"}, ${big ? "Expanded" : "in the panel"}`;
        await t.test(name, async () => {
          if (big) {
            await h.press($(`${S} .dlv-expand`));
            await app.until(`${$(S)}?.dataset.placement === "fullpage"`, 10_000);
          }
          const words = finger ? 568 : 496;
          const docked = finger ? (big ? 504 : 452) : big ? 414 : 374;
          const seen = [];
          for (const width of [360, 375, 390, docked - 1, docked, docked + 1, words - 1, words, words + 1, 599, 600, 601, 640, 720, 834, 879]) {
            await app.run(`(() => { const s = ${$(S)}; for (const [k, v] of [["width", "${width}px"], ["min-width", "0"], ["max-width", "none"], ["justify-self", "start"], ["align-self", "stretch"], ["flex", "none"]]) s.style.setProperty(k, v, "important"); return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))); })()`);
            await sleep(60);
            seen.push({ asked: width, ...(await app.run(lineOf)) });
          }
          console.log(`line, ${name}: ${J(seen.map((x) => [x.width, x.past, x.over ? "over" : "docked", x.words ? "words" : "glyphs"]))}`);
          for (const x of seen) {
            assert.equal(x.width, x.asked, `as wide as asked ${J(x)}`);
            assert.ok(x.past <= 0, `${name}: nothing past the line ${J(x)}`);
            assert.equal(x.over, x.asked < docked, `${name}: the zoom under the page only where the line has no room ${J(x)}`);
            assert.equal(x.words, x.asked >= words, `${name}: words where they fit ${J(x)}`);
          }
          await app.run(`(${$(S)}.removeAttribute("style"), true)`);
        });
      }
      if (finger)
        await t.test("the narrowest phones, Full screen: every tool on the bottom line", async () => {
          await size(app, { width: 360, height: 780, touch: true, mobile: true });
          await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(w.ask)} } }), true)`);
          await opened(app);
          await lineFits(app, "360px, in the panel");
          await h.press($(`${S} .dlv-expand`));
          await app.until(`${$(S)}?.dataset.placement === "mobile"`, 10_000);
          await sleep(400);
          const line = await app.run(lineOf);
          assert.ok(line.strip.includes("dlv-bottom") && line.width === 360 && line.past <= 0, J(line));
        });
      if (finger)
        for (const [width, height] of [[932, 430], [844, 390], [740, 360]])
          await t.test(`a phone on its side, ${width} by ${height}: its tools in the one bar, all in view, the zoom under the page`, async () => {
            await size(app, { width, height, touch: true, mobile: true });
            await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(w.ask)} } }), true)`);
            await opened(app);
            await h.press($(`${S} .dlv-expand`));
            await app.until(`${$(S)}?.dataset.placement === "mobile" && ${$(S)}.dataset.shortWide === "true"`, 10_000);
            await sleep(400);
            const line = await app.run(lineOf);
            console.log(`line, on its side ${width}: ${J(line)}`);
            assert.ok(line.over && line.past <= 0 && line.words === width >= 800, J(line));
            await h.press(tool("Zoom in"));
            assert.equal(await h.zoom(), 125);
          });
    } finally {
      await app.close();
    }
  }
});
