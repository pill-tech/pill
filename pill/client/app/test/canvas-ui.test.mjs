// Slice F2 in the app, against a real hub and the stand-in node: a reply's
// charts, table, sandboxed view and command (Play runs it on the thread's
// node, the terminal too); a view's event and a picked element sent as one
// structured message; Attach's file input and references dragged in; Review's marks and
// Pick; Play reading a reply aloud and then listening; the Read aloud
// settings. In Dark at 1440 and Light at 390, with no mid-dot and nothing
// wider than the screen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openAppWithRoom as openApp, synced } from "./browser.mjs";
import { reportPdf } from "./pdf-fixture.mjs";
import { forcedColors } from "./ring.mjs";
import { outOf } from "./crumbs-up.mjs";

// A thread's own terminal is there only where the hub has no Terminal of its own (`terminal/offered.ts`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-terminal" });

const CANVAS_ASK = "Show me the canvas";
const th = `document.querySelector('.th')`;
const lastAgent = `[...document.querySelectorAll('.th .ag')].at(-1)`;
/** The thread's composer (an ask's answer in words is a \`.comp\` too). */
const comp = `document.querySelector('form.comp:has(button[aria-label="Attach"])')`;

/**
 * Evaluates `expression` in the sandboxed view's own page. Chrome runs a
 * sandboxed frame in its own process, so it is not in the page's frame tree:
 * it is a target of its own, attached to here.
 */
const frameSessions = new Map();
async function inFrame(app, expression) {
  let view;
  let seen = [];
  for (let tries = 0; tries < 100 && !view; tries++) {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    seen = targetInfos.map((t) => `${t.type} ${t.url}`);
    view = targetInfos.filter((t) => t.type === "iframe" && t.url.includes("/sandbox/frame")).at(-1);
    if (!view) await new Promise((r) => setTimeout(r, 50));
  }
  assert.ok(view, `no view frame in ${JSON.stringify(seen)}`);
  let session = frameSessions.get(view.targetId);
  if (!session) {
    ({ sessionId: session } = await app.cdp("Target.attachToTarget", { targetId: view.targetId, flatten: true }));
    frameSessions.set(view.targetId, session);
  }
  const r = await app.cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, session);
  if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails).slice(0, 800));
  return r.result.value;
}

/**
 * Evaluates `expression` in each view page, newest first, until `done` (a page expression) holds: after a theme's
 * rebuild the page it replaced can linger as a target a moment, last in the list, so the newest is not always last.
 * Returns the target that did it.
 */
async function inSomeFrame(app, expression, done) {
  const tried = [];
  for (let round = 0; round < 20; round++) {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    for (const view of targetInfos.filter((t) => t.type === "iframe" && t.url.includes("/sandbox/frame")).reverse()) {
      try {
        let session = frameSessions.get(view.targetId);
        if (!session) {
          ({ sessionId: session } = await app.cdp("Target.attachToTarget", { targetId: view.targetId, flatten: true }));
          frameSessions.set(view.targetId, session);
        }
        const r = await app.cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, session);
        const info = await app.cdp("Runtime.evaluate", { expression: `({ pill: typeof window.pill, resize: typeof window.pill?.resize, href: location.href, len: document.documentElement.outerHTML.length, h: document.documentElement.scrollHeight })`, returnByValue: true }, session).catch((e) => ({ result: { value: String(e) } }));
        if (round === 0) tried.push({ id: view.targetId.slice(0, 6), ok: !r.exceptionDetails, err: r.exceptionDetails?.exception?.description?.slice(0, 160), info: info.result?.value });
        if (r.exceptionDetails) continue;
      } catch (e) {
        if (round === 0) tried.push({ id: view.targetId.slice(0, 6), thrown: String(e).slice(0, 160) });
        continue;
      }
      for (let i = 0; i < 10; i++) {
        if (await app.run(done)) return view.targetId;
        await new Promise((r) => setTimeout(r, 100));
      }
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  const page = await app.run(`({ frames: [...document.querySelectorAll('.th .vhv iframe')].map((f) => ({ h: f.style.height, len: __pillFrameDoc(f).length })), gone: [...document.querySelectorAll('.th .vgo')].map((g) => g.textContent) })`);
  throw new Error(`not in time: ${done}\n${JSON.stringify({ tried, page })}`);
}

/** Waits for a Play's command to end well, and says how it stands when it does not. */
async function played(app, block) {
  try {
    await app.until(`${block}.querySelector('.jst')?.classList.contains('done')`, 20_000);
  } catch (e) {
    const seen = await app.run(`(() => { const b = ${block}; return { state: b?.querySelector('.jo')?.dataset.state, status: b?.querySelector('.jst')?.textContent, out: b?.querySelector('.jop')?.textContent?.slice(0, 300), why: b?.querySelector('.why')?.textContent }; })()`);
    throw new Error(`${e.message}; the block: ${JSON.stringify(seen)}; the page: ${JSON.stringify(await app.run(pageNow))}`);
  }
}

/** A real drag with the mouse, from one point to another in the page. */
async function mouseDrag(app, [x1, y1], [x2, y2]) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: x1, y: y1, button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 6; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1 + ((x2 - x1) * i) / 6, y: y1 + ((y2 - y1) * i) / 6, button: "left", buttons: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x2, y: y2, button: "left", buttons: 0, clickCount: 1 });
}

async function openThreadWithCanvas(app) {
  const project = app.world.projects[0];
  // A thread of its own: the seeded ones are busy telling their first turns.
  const made = await app.run(`__pill.the().send("thread.create", { project: ${JSON.stringify(project)}, title: "Canvas", harness: "claude-code" }).answer`);
  assert.equal(made.ok, true, JSON.stringify(made));
  const thread = made.output.row.id;
  // `row` reads only a watched row, and nothing watches a thread just made until its screen opens: watch it until it comes.
  await synced(app, thread);
  await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: ${JSON.stringify(CANVAS_ASK)} }).answer`);
  assert.equal(sent.ok, true, JSON.stringify(sent));
  try {
    await app.until(`${lastAgent}?.querySelectorAll('.viz svg').length >= 2 && !!${lastAgent}?.querySelector('.vtbl table') && !!${lastAgent}?.querySelector('.cbk')`, 45_000);
  } catch (e) {
    const seen = await app.run(`(() => { const r = __pill.the().row('thread', ${JSON.stringify(thread)}); return { state: r?.state, turn: r?.turn, queued: (r?.queued ?? []).map((m) => m.text.slice(0, 40)), agents: [...document.querySelectorAll('.th .ag')].map((a) => a.textContent.slice(0, 160)), viz: document.querySelectorAll('.th .viz').length, figures: [...document.querySelectorAll('.th .viz')].map((f) => f.innerHTML.slice(0, 200)), me: [...document.querySelectorAll('.th .me')].map((m) => m.textContent.slice(0, 60)) }; })()`).catch((x) => String(x));
    throw new Error(`${e.message}\nseen: ${JSON.stringify(seen).slice(0, 4000)}`);
  }
  await settled(app, thread);
  return { project, thread };
}

/** Waits for the thread's turn to end, so what it drew stays put. */
async function settled(app, thread) {
  const T = JSON.stringify(thread);
  await app.until(`(() => { const r = __pill.the().row('thread', ${T}); return r && r.state !== 'running' && !(r.queued ?? []).length; })()`, 30_000);
  await new Promise((r) => setTimeout(r, 300));
}

/** How the page stands, for a failure's message. */
const pageNow = `(() => ({ at: location.pathname + location.search, th: document.querySelectorAll('.th').length, ag: document.querySelectorAll('.th .ag').length, cbk: document.querySelectorAll('.th .cbk').length, last: [...document.querySelectorAll('.th .ag')].at(-1)?.textContent.slice(0, 200), dialogs: document.querySelectorAll('[role=dialog]').length }))()`;

const noOverflow = `document.scrollingElement.scrollWidth <= document.scrollingElement.clientWidth + 1 && [...document.querySelectorAll('.th .viz, .th .cbk')].every((e) => e.getBoundingClientRect().right <= innerWidth + 1)`;

/** The page's words, but for a thread's kept out of sight for coming back to (shell/keptPanes.ts). */
const ON_SCREEN = `(() => { const b = document.body.cloneNode(true); b.querySelectorAll('[data-parked]').forEach((p) => p.remove()); return b.textContent; })()`;

test("Dark at 1440: a reply's blocks, a view's event, Pick, Play, the terminal, references, Review and read aloud", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.listen();
    const { project, thread } = await openThreadWithCanvas(app);
    const T = JSON.stringify(thread);

    // ---------------------------------------------------------- charts and the table
    assert.equal(await app.run(`${lastAgent}.querySelectorAll('.viz .vzt')[0].textContent`), "Orders by day");
    assert.equal(await app.run(`${lastAgent}.querySelectorAll('.viz')[0].querySelectorAll('rect.vm').length`), 10, "a bar a day for each series");
    assert.equal(await app.run(`${lastAgent}.querySelectorAll('.viz')[0].querySelectorAll('.vlg li').length`), 2, "a legend for two series");
    assert.equal(await app.run(`${lastAgent}.querySelectorAll('.viz')[1].querySelectorAll('path.vzl').length`), 1, "the line");
    // Every bar wears its series' colour, never a text colour.
    const fills = await app.run(`[...${lastAgent}.querySelectorAll('.viz')[0].querySelectorAll('rect.vm')].map((r) => getComputedStyle(r).fill)`);
    assert.equal(new Set(fills).size, 2, JSON.stringify(fills));
    // The chart as a table, and back.
    await app.run(`${lastAgent}.querySelector('.viz .vtb').click()`);
    await app.until(`!!${lastAgent}.querySelectorAll('.viz')[0].querySelector('table')`);
    await app.run(`${lastAgent}.querySelector('.viz .vtb').click()`);
    await app.until(`!!${lastAgent}.querySelectorAll('.viz')[0].querySelector('svg') && !${lastAgent}.querySelectorAll('.viz')[0].querySelector('table')`);
    // The table sorts by a column.
    const table = `[...${lastAgent}.querySelectorAll('figure.vtbl')].at(-1)`;
    const order = () => app.run(`[...${table}.querySelectorAll('tbody tr')].map((r) => r.cells[0].textContent)`);
    await app.run(`[...${table}.querySelectorAll('th button')].find((b) => b.textContent.includes('p95')).click()`);
    await app.until(`[...${table}.querySelectorAll('th')].some((h) => h.getAttribute('aria-sort') === 'ascending')`);
    const sorted = await order();
    assert.equal(sorted.length, 3);
    assert.deepEqual(sorted, ["/health", "/cart", "/orders"], `not sorted: ${JSON.stringify(await app.run(pageNow))}`);

    // ---------------------------------------------------------- the sandboxed view
    const frame = `${lastAgent}.querySelector('.vhv iframe')`;
    assert.equal(await app.run(`${frame}.getAttribute('sandbox')`), "allow-scripts", "scripts only: no same origin, no forms, no popups");
    // Loaded from the sandbox host page by address and handed its page, never `srcdoc` (which would take the app's policy).
    assert.match(await app.run(`${frame}.getAttribute('src')`), /^\/sandbox\/frame\.html#[0-9a-f]{24}$/);
    assert.equal(await app.run(`${frame}.hasAttribute('srcdoc')`), false);
    assert.ok((await app.run(`__pillFrameDoc(${frame})`)).includes("connect-src 'none'"));
    await app.run(`${frame}.scrollIntoView({ block: 'center' })`);
    await app.until(`!!${frame}.contentWindow`);
    // The page has no reach into the app: no parent document, no cookies, no network.
    await new Promise((r) => setTimeout(r, 500));
    const reach = await inFrame(app, `(async () => { let parentDoc = "none"; try { parentDoc = typeof parent.document; } catch { parentDoc = "blocked"; } let net = "blocked"; try { await fetch("/"); net = "open"; } catch {} let cookie = "blocked"; try { cookie = String(document.cookie); } catch {} return { parentDoc, net, cookie, pill: typeof window.pill?.send }; })()`);
    assert.deepEqual(reach, { parentDoc: "blocked", net: "blocked", cookie: "blocked", pill: "function" });
    // An event the view sends is held under it until the person sends it.
    await inFrame(app, `document.getElementById('team').click()`);
    await app.until(`${lastAgent}.querySelector('.vev .vec')?.textContent === '1 choice to send'`);
    // Held, it is said in words: no event's name, no data.
    assert.ok(!(await app.run(`${lastAgent}.querySelector('.vev').textContent`)).includes("chose"), "an event's name on screen");
    const turns = await app.run(`document.querySelectorAll('.th .ag').length`);
    await app.run(`[...${lastAgent}.querySelectorAll('.vev button')].find((b) => b.textContent.trim() === 'Send').click()`);
    await app.until(`(__pill.the().row('thread', ${T})?.queued ?? []).some((m) => m.text.includes('pill-attached') && m.text.includes('chose')) || [...document.querySelectorAll('.th .me')].some((m) => m.querySelector('.anv'))`, 15_000);
    // As drawn in the thread: the choice said, never the view's id, the event's name or the block.
    await app.until(`[...document.querySelectorAll('.th .me')].some((m) => m.querySelector('.anv')?.textContent === '1 choice from a view')`, 20_000);
    assert.ok(!(await app.run(`[...document.querySelectorAll('.th .me')].map((m) => m.textContent).join(' ')`)).match(/\btiers\b|\bchose\b/), "a view's id or an event's name on screen");
    assert.ok(!(await app.run(`${th}.textContent`)).includes("pill-attached"), "the attached block is shown as text");
    // Its state is kept on this device.
    assert.equal(await app.run(`localStorage.getItem('pill:view:' + ${T} + ':tiers')`), JSON.stringify({ tier: "team" }));

    // Pick an element in the view: the comment goes on the draft with its selector, HTML and styles.
    // The reply to the event comes in first.
    await app.until(`document.querySelectorAll('.th .ag').length > ${turns}`, 30_000);
    await settled(app, thread);
    const viewTurn = `[...document.querySelectorAll('.th .ag')].find((a) => a.querySelector('.vhv'))`;
    // A page cannot make up a pick the person never asked for. The view's token is no secret from it (it is the frame's
    // channel, in its own `location.hash`): it only binds the bridge's one `hello`, the first the app hears from the
    // frame, after which the app hears nothing on its window; everything else goes over the bridge's port. Nothing the
    // page can put in place (`Object.assign`) sees the token as the bridge speaks, and with the token read off its
    // address, neither a forged pick on the window nor a second `hello` with a port of the page's own is heard.
    assert.equal(await inFrame(app, `(() => { const assign = Object.assign; let tok = null; Object.assign = (t, ...r) => { if (t && t.pill) tok = t.pill; return assign(t, ...r); }; pill.resize(320); Object.assign = assign; parent.postMessage({ pill: tok, t: "picked", selector: "body", html: "<b>forged</b>", styles: {}, quote: "forged" }, "*"); return !!tok; })()`), false, "the page found its token through something it put in place");
    assert.equal(
      await inFrame(app, `(() => { const tok = location.hash.slice(1); if (!/^[0-9a-f]{24,64}$/.test(tok)) return "no token in the address: " + tok.length; parent.postMessage({ pill: tok, t: "picked", selector: "body", html: "<b>forged</b>", styles: {}, quote: "forged" }, "*"); const line = new MessageChannel(); parent.postMessage({ pill: tok, t: "hello" }, "*", [line.port2]); line.port1.postMessage({ t: "picked", selector: "body", html: "<b>forged</b>", styles: {}, quote: "forged" }); line.port1.postMessage({ t: "send", event: "forged", data: 1 }); line.port1.postMessage({ t: "save", state: "forged" }); return "sent"; })()`),
      "sent",
      "the forge was not tried",
    );
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(await app.run(`!!${viewTurn}.querySelector('.cmb')`), false, "a pick the person never asked for was taken");
    // The second hello's port itself was never heard: not only a pick dropped while Pick is off, but its event and its
    // state too.
    assert.equal(await app.run(`!!${viewTurn}.querySelector('.vev')`), false, "an event over the forged port was held");
    assert.deepEqual(await app.run(`Object.keys(localStorage).filter((k) => k.startsWith('pill:view:') && localStorage.getItem(k) === '"forged"')`), [], "a state over the forged port was kept");
    await app.run(`[...${viewTurn}.querySelectorAll('.vpk .lk')][0].click()`);
    await app.until(`${viewTurn}.querySelector('.vpk .lk').getAttribute('aria-pressed') === 'true'`);
    await inFrame(app, `document.getElementById('solo').click()`);
    await app.until(`!!${viewTurn}.querySelector('.cmb textarea')`);
    assert.match(await app.run(`${viewTurn}.querySelector('.cmw').textContent`), /^button/);
    await app.run(`(() => { const t = ${viewTurn}.querySelector('.cmb textarea'); t.value = 'Make this the default'; t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`[...${viewTurn}.querySelectorAll('.cmb button')].find((b) => b.textContent.trim() === 'Add').click()`);
    const picked = await app.until(`__pill.canvas.notes(${T}).then((n) => n.find((x) => x.anchor.on === 'element'))`);
    assert.equal(picked.text, "Make this the default");
    assert.match(picked.anchor.selector, /solo|button/);
    assert.equal(picked.anchor.html, '<button id="solo">Solo</button>');
    assert.ok(!("onclick" in picked.anchor) && !picked.anchor.html.includes("onclick"), "a handler kept in the picked HTML");
    assert.ok(Object.keys(picked.anchor.styles).length > 0 && Object.keys(picked.anchor.styles).length <= 40);
    await app.until(`[...document.querySelectorAll('.acs .ach')].some((c) => c.textContent.includes('Solo'))`);
    const chips = await app.run(`[...document.querySelectorAll('.acs .ach')].map((c) => c.textContent).join(' | ')`);
    assert.ok(!chips.includes("view tiers") && !chips.includes("#solo") && !chips.includes(">"), `an id or a selector on a chip: ${chips}`);

    // Dark to Light and back rebuilds the view's page: the page it replaces, going, does not close it.
    const viewFrame = `${viewTurn}.querySelector('.vhv iframe')`;
    const mode = await app.run(`document.documentElement.dataset.mode ?? null`);
    const setMode = (m) => app.run(m === null ? `(delete document.documentElement.dataset.mode, true)` : `(document.documentElement.dataset.mode = ${JSON.stringify(m)}, true)`);
    await setMode("paper");
    await app.until(`__pillFrameDoc(${viewFrame}).includes('color-scheme:light')`);
    await setMode(mode);
    await app.until(`__pillFrameDoc(${viewFrame}).includes('color-scheme:dark')`);
    await new Promise((r) => setTimeout(r, 800));
    assert.equal(await app.run(`!!${viewFrame} && !${viewTurn}.querySelector('.vgo') && !!${viewTurn}.querySelector('.vpk')`), true, "a theme's rebuild closed the view");
    // The page, rebuilt, still speaks to the app, though its script puts another window in place of parent.
    // (The frame spoken to is the newest view's: whichever view it is, its height is what changes.)
    const heights = `[...document.querySelectorAll('.th .vhv iframe')].map((f) => f.style.height)`;
    const heightsBefore = await app.run(heights);
    const resized = await inSomeFrame(app, `(window.parent = window, pill.resize(333), true)`, `${heights}.includes('333px')`);
    const changed = (await app.run(heights)).findIndex((h, i) => h === "333px" && heightsBefore[i] !== "333px");
    assert.ok(changed >= 0, "the view's height did not change");
    await app.cdp("Runtime.evaluate", { expression: `(pill.resize(${parseInt(heightsBefore[changed], 10) || 320}), true)`, returnByValue: true }, frameSessions.get(resized));

    // A view that sends its frame elsewhere is closed: nothing it draws or says is shown again.
    await inFrame(app, `(setTimeout(() => { location.href = "about:blank"; }, 0), true)`);
    await app.until(`!${viewTurn}.querySelector('iframe') && ${viewTurn}.querySelector('.vgo')?.textContent.includes('closed')`, 10_000);
    assert.equal(await app.run(`${viewTurn}.querySelector('.vpk')`), null, "Comment stays on a closed view");

    // ---------------------------------------------------------- Play and the terminal
    const block = `[...document.querySelectorAll('.th .cbk')].at(-1)`;
    assert.equal(await app.run(`${block}.querySelector('.cbl').textContent`), "sh");
    await app.run(`${block}.querySelector('.cbp').click()`);
    await app.until(`${block}.querySelector('.jop')?.textContent.includes('ran npm test')`, 20_000);
    await played(app, block);
    assert.ok(await app.run(`!!${block}.querySelector('.jop .f2')`), "the colour the command printed");
    assert.ok(await app.run(`[...${block}.querySelectorAll('.jop .er')].some((s) => s.textContent.includes('stderr'))`), "stderr apart");
    // The terminal: a command typed, run in the thread's place, its output streamed in.
    // Terminal is in the head's More (U2-B, 7.2).
    await app.run(`document.querySelector('.thh [aria-label=More]').click()`);
    await app.until(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].some((m) => m.textContent.trim() === 'Terminal')`);
    await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === 'Terminal').click()`);
    await app.until(`!!document.querySelector('.term')`);
    // Its command line holds the keyboard with no ring round it (no-focus-outline.css: a native app draws none), in
    // Dark and Light, and in Windows' forced colors too.
    const tri = `document.querySelector('.term .tri')`;
    await app.run(`(${tri}.scrollIntoView({ block: 'nearest' }), ${tri}.querySelector('input').focus(), true)`);
    // Dark and Light as the CSS reads them: the page's and the app's own data-mode (the app sets its own from the theme).
    const modesWere = await app.run(`[document.documentElement.dataset.mode ?? null, ...[...document.querySelectorAll('.pd')].map((e) => e.dataset.mode ?? null)]`);
    const paint = (ms) => app.run(`(() => { const ms = ${JSON.stringify(ms)}; [document.documentElement, ...document.querySelectorAll('.pd')].forEach((e, i) => { const m = ms[Math.min(i, ms.length - 1)]; if (m === null) delete e.dataset.mode; else e.dataset.mode = m; }); return true; })()`);
    try {
      for (const m of ["ink", "paper"]) {
        await paint([m]);
        for (const forced of [false, true]) {
          await forcedColors(app, forced);
          try {
            assert.equal(await app.run(`${tri}.matches(':focus-within')`), true, `${m}: the command line holds the keyboard`);
            const ring = await app.run(`(() => { const out = {}; for (const [k, e] of [['line', ${tri}], ['field', ${tri}.querySelector('input')]]) { const s = getComputedStyle(e); out[k] = [s.outlineStyle, s.outlineWidth]; } return out; })()`);
            for (const [k, [style, width]] of Object.entries(ring)) assert.ok(style === "none" || width === "0px", `${m}${forced ? ", forced colors" : ""}: no ring on the command line's ${k}: ${JSON.stringify(ring)}`);
          } finally {
            await forcedColors(app, false);
          }
        }
      }
    } finally {
      await paint(modesWere);
    }
    await app.run(`(() => { const i = document.querySelector('.term .tri input'); i.value = 'echo hello'; i.dispatchEvent(new Event('input', { bubbles: true })); i.form.requestSubmit(); })()`);
    await app.until(`[...document.querySelectorAll('.term .trj')].some((j) => j.textContent.includes('ran echo hello'))`, 20_000);
    await app.run(`document.querySelector('.term button[aria-label="Close the terminal"]').click()`);
    await app.until(`!document.querySelector('.term')`);

    // ---------------------------------------------------------- references
    // Attach is the system file chooser itself: the composer's own file input, many files, and no window of its own.
    const attach = await app.run(`(() => { const f = ${comp}.querySelector('.tools > .atf'); const b = f?.querySelector('button[aria-label="Attach"]'); const i = f?.querySelector('input[type=file]'); return { button: !!b, title: b?.title ?? null, input: !!i, multiple: !!i?.multiple }; })()`);
    assert.deepEqual(attach, { button: true, title: "Upload files", input: true, multiple: true }, JSON.stringify(attach));
    const dialogs = await app.run(`document.querySelectorAll('[role=dialog]').length`);
    await app.run(`${comp}.querySelector('button[aria-label="Attach"]').click()`);
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(await app.run(`document.querySelectorAll('[role=dialog]').length`), dialogs, "Attach opens no window");
    assert.equal(await app.run(`!!document.querySelector('.rfw .pal.rfp, .rfw .srp.rfs, input[aria-label="Attach reference"]')`), false, "no Attach window");
    // A reference comes in by a drag: another thread dropped on the words stands there as a chip, written in place as
    // its token.
    const other = await app.run(`[...document.querySelectorAll('li.trw[data-thread-id]')].map((r) => r.dataset.threadId).find((id) => id !== ${T}) ?? null`);
    assert.ok(other, "another thread to drop in");
    const payload = JSON.stringify({ kind: "thread", id: other, title: "Another thread" });
    await app.run(`(() => { const t = ${comp}.querySelector('#msg'); const d = new DataTransfer(); d.setData('application/x-pill-ref', ${JSON.stringify(payload)}); d.setData('text/plain', 'Another thread'); const r = t.getBoundingClientRect(); for (const type of ['dragenter', 'dragover', 'drop']) t.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, clientX: r.left + 8, clientY: r.top + r.height / 2, dataTransfer: d })); return true; })()`);
    await app.until(`!!${comp}.querySelector('#msg .ich[data-token-type=ref]') && /\\[\\[pill:ref:[a-z_]+:[a-z]+_[0-9A-Z]{26}\\]\\]/.test(${comp}.querySelector('#msg').value)`);
    // A thread dragged onto a project starts a discussion there carrying it, and nothing moves.
    const dragged = await app.run(`document.querySelector('li.trw[data-thread-id]')?.dataset.threadId`);
    assert.ok(dragged, "a thread row to drag");
    const before = await app.run(`__pill.the().row('thread', ${JSON.stringify(dragged)})?.project ?? null`);
    const target = await app.run(`[...document.querySelectorAll('.rail > button')].filter((b) => !b.classList.contains('hmi') && !b.classList.contains('npr')).length`);
    assert.ok(target > 0, "a project in the rail");
    await app.run(`(() => {
      const dt = new DataTransfer();
      const row = document.querySelector('li.trw[data-thread-id=' + JSON.stringify(${JSON.stringify(dragged)}) + ']');
      row.dispatchEvent(new DragEvent('dragstart', { bubbles: true, dataTransfer: dt }));
      const to = [...document.querySelectorAll('.rail > button')].filter((b) => !b.classList.contains('hmi') && !b.classList.contains('npr'))[0];
      to.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt }));
      to.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt }));
      row.dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer: dt }));
    })()`);
    // On the new discussion it opens, the reference is a chip in the words (moved there from the draft's list).
    const carries = (draft, id) => `__pill.canvas.refs(${JSON.stringify(draft)}).then((r) => r.some((x) => x.id === ${JSON.stringify(id)}) || (document.querySelector('#msg')?.value ?? '').includes('[[pill:ref:thread:' + ${JSON.stringify(id)} + ']]'))`;
    await app.until(carries(`new:${project}`, dragged), 10_000);
    await app.until(`!!document.querySelector('#msg .ich[data-token-type=ref]') || !!document.querySelector('.acs .chr')`);
    assert.equal(await app.run(`__pill.the().row('thread', ${JSON.stringify(dragged)})?.project ?? null`), before, "a drag moved the thread");
    // Dropped on Home, a new Home thread with it.
    await app.run(`(() => {
      const dt = new DataTransfer();
      const row = document.querySelector('li.trw[data-thread-id]');
      row.dispatchEvent(new DragEvent('dragstart', { bubbles: true, dataTransfer: dt }));
      const home = document.querySelector('.rail .hmi');
      home.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt }));
      home.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt }));
    })()`);
    await app.until(`__pill.canvas.refs('new:home').then((r) => r.length >= 1 || (document.querySelector('#msg')?.value ?? '').includes('[[pill:ref:'))`);

    // ---------------------------------------------------------- Review
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${T} } })`);
    await app.until(`!!document.querySelector('#th-title')`);
    const svg = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="800" height="400"><rect width="800" height="400" fill="#ccc"/><circle cx="200" cy="200" r="80" fill="#888"/></svg>')}`;
    // A picture opens in the Deliverable Overlay, its notes on the thread's draft (`noteSinkBridge`): a box dragged on
    // it with Notes open, then a pin; the legacy Review dialog never shows a picture.
    const svgText = '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="400"><rect width="800" height="400" fill="#ccc"/><circle cx="200" cy="200" r="80" fill="#888"/></svg>';
    await app.run(`__pill.canvas.overlay({ bytes: btoa(${JSON.stringify(svgText)}), mime: "image/svg+xml", name: "home.svg", title: "home.svg", noteSink: { kind: "draft", thread: ${T}, subjectName: "shots/home.png", title: "home.png" } })`);
    await app.until(`!!document.querySelector('.dlo .dla-img') && document.querySelector('.dlo .dla-img').complete && document.querySelector('.dlo .dla-img').naturalWidth > 0`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "never the legacy Review");
    if (!(await app.run(`!!document.querySelector('.dlo .dlv-notes-field textarea')`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn').click()`);
    await app.until(`document.querySelector('.dlo .dla-viewport')?.dataset.annotating !== undefined`);
    const box = await app.run(`(() => { const r = document.querySelector('.dlo .dla-img').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
    await mouseDrag(app, [box[0] + box[2] * 0.25, box[1] + box[3] * 0.25], [box[0] + box[2] * 0.5, box[1] + box[3] * 0.75]);
    await app.until(`(document.querySelector('.dlo .dlv-target')?.dataset.anchor ?? '') === 'geometry'`);
    await app.run(`(() => { const t = document.querySelector('.dlo .dlv-notes-field textarea'); t.value = 'Too much space'; t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`document.querySelector('.dlo .dlv-notes-field button[type=submit]').click()`);
    await app.until(`(document.querySelector('.dlo .dlo-count')?.textContent ?? '').trim() === '1 note'`);
    const marked = await app.run(`__pill.canvas.notes(${T}).then((n) => n.find((x) => x.anchor.on === 'image'))`);
    assert.equal(marked.anchor.name, "shots/home.png", "on the picture's own path");
    assert.equal(marked.anchor.shape.shape, "box");
    assert.ok(Math.abs(marked.anchor.shape.x - 0.25) < 0.03 && Math.abs(marked.anchor.shape.w - 0.25) < 0.03, JSON.stringify(marked.anchor.shape));
    assert.ok(Math.abs(marked.anchor.shape.y - 0.25) < 0.03 && Math.abs(marked.anchor.shape.h - 0.5) < 0.03, JSON.stringify(marked.anchor.shape));
    // A pin: a press without a drag.
    await mouseDrag(app, [box[0] + box[2] * 0.8, box[1] + box[3] * 0.2], [box[0] + box[2] * 0.8, box[1] + box[3] * 0.2]);
    await app.until(`(document.querySelector('.dlo .dlv-target')?.dataset.anchor ?? '') === 'geometry'`);
    await app.run(`document.querySelector('.dlo .dlo-done').click()`);
    await app.until(`!document.querySelector('.dlo')`);

    // A page: Pick points at an element of it.
    await app.run(`__pill.canvas.review({ kind: "page", name: "Launch plan", page: "pag_01JD0000000000000000000000", version: 2, content: "## Plan\\n\\nShip the **cart** first.\\n\\n- one\\n- two" }, ${T})`);
    await app.until(`!!document.querySelector('.rvx .rvpg p')`);
    await app.run(`[...document.querySelectorAll('.rvx .rvh .btn')].find((b) => b.textContent.includes('Add notes')).click()`);
    await app.run(`document.querySelector('.rvx .rvpg p').click()`);
    await app.until(`!!document.querySelector('.rvx .cmb textarea')`);
    assert.match(await app.run(`document.querySelector('.rvx .cmw').textContent`), /^p, .Ship the cart first/);
    await app.run(`(() => { const t = document.querySelector('.rvx .cmb textarea'); t.value = 'Not first'; t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`[...document.querySelectorAll('.rvx .cmb button')].find((b) => b.textContent.trim() === 'Add note').click()`);
    const el = await app.until(`__pill.canvas.notes(${T}).then((n) => n.find((x) => x.anchor.on === 'element' && x.anchor.page))`);
    assert.equal(el.anchor.version, 2);
    assert.match(el.anchor.selector, /p/);
    await app.run(`[...document.querySelectorAll('.rvx .rvft .btn')].find((b) => b.textContent.trim() === 'Done').click()`);
    await app.until(`!document.querySelector('.rvx')`);

    // Everything on the draft goes as one message: the record takes it whole.
    await app.until(`document.querySelectorAll('.acs .chn').length >= 3`);
    await app.run(`(() => { const t = ${comp}.querySelector('#msg'); t.value = 'Here are my notes'; t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`${comp}.requestSubmit()`);
    await app.until(`[...document.querySelectorAll('.th .me')].some((m) => m.textContent.includes('Here are my notes') && m.querySelectorAll('.anl li').length >= 3)`, 20_000);
    assert.deepEqual(await app.run(`__pill.canvas.notes(${T})`), [], "the draft kept its comments after sending");

    // ---------------------------------------------------------- read aloud, then listen
    // A voice of the device's own and one that speaks through a service: only the first is ever used.
    await app.run(`(() => {
      window.__said = []; window.__voices = [];
      const cloud = { name: 'Cloud voice', lang: 'en-US', localService: false, voiceURI: 'cloud', default: true };
      const local = { name: 'Local voice', lang: 'en-US', localService: true, voiceURI: 'local', default: false };
      window.SpeechSynthesisUtterance = class { constructor(text) { this.text = text; } };
      speechSynthesis.getVoices = () => [cloud, local];
      speechSynthesis.speak = (u) => { __said.push(u.text); __voices.push(u.voice && u.voice.name); setTimeout(() => u.onend && u.onend(new Event('end')), 5); };
      speechSynthesis.cancel = () => {};
      speechSynthesis.dispatchEvent(new Event('voiceschanged'));
    })()`);
    const canvasTurn = `[...document.querySelectorAll('.th .ag')].find((a) => a.querySelector('.vhv'))`;
    await app.run(`${canvasTurn}.querySelector('.plb').click()`);
    await app.until(`window.__said.length > 0`);
    const said = await app.run(`window.__said.join(' ')`);
    assert.ok(said.includes("Here is how the week went"), said);
    assert.ok(!said.includes('"kind"') && !said.includes("```"), `code read aloud: ${said}`);
    assert.ok((await app.run(`window.__voices`)).every((v) => v === "Local voice"), "a voice that speaks through a service was used");
    // Read to the end with no dictation set up: it does not listen, and Settings does not open by itself.
    await new Promise((r) => setTimeout(r, 800));
    // Settings is a place (UNIFIED_SPEC 7.12): Read aloud and Dictation are Voice's, at `#/settings/voice`.
    assert.equal(await app.run(`location.hash.startsWith('#/settings')`), false, "reading to the end opened Voice's setup");
    assert.equal(await app.run(`!!document.querySelector('.pll')`), false, "it listened with no dictation set up");

    // The Read aloud settings: a pace chosen is the workspace's.
    await app.run(`__pill.openSystem("Read aloud", null, true)`);
    await app.until(`location.hash.startsWith('#/settings/voice') && document.querySelector('.us-page #us-t')?.textContent.trim() === 'Voice'`, 10_000); // Read aloud is part of Voice
    // Only the device's own voices are offered.
    const offered = await app.run(`[...document.querySelectorAll('select')].flatMap((s) => [...s.options].map((o) => o.textContent))`);
    assert.ok(offered.some((o) => o.startsWith("Local voice")) && !offered.some((o) => o.startsWith("Cloud voice")), JSON.stringify(offered));
    assert.ok(!(await app.run(`document.body.textContent`)).includes("Nothing is read until"), "the help still says what goes without saying");
    await app.run(`(() => { const s = [...document.querySelectorAll('select')].find((s) => [...s.options].some((o) => o.textContent === 'Quick')); s.value = '1.25'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await app.until(`__pill.the().send('workspace.set_read_aloud', { voice: null, rate: 1.25, listen_after: true }).answer.then((a) => a.ok && a.output.kind === 'skipped')`, 10_000);

    // ---------------------------------------------------------- no mid-dot, nothing too wide
    assert.ok(!(await app.run(ON_SCREEN)).includes("·"), "a mid-dot on screen");
    const errors = app.said.filter((s) => s.level === "error" && !/favicon|ResizeObserver/.test(s.text));
    assert.deepEqual(errors, [], JSON.stringify(errors).slice(0, 1500));
  } finally {
    await app.close();
  }
});

test("Light at 390: the blocks fit, the terminal opens from the menu, Review fills the screen", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
    await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper'`, 30_000);
    const { thread } = await openThreadWithCanvas(app);
    assert.ok(await app.run(noOverflow), "a block wider than the screen");
    // Light has its own series steps, not Dark's.
    const fill = await app.run(`getComputedStyle(${lastAgent}.querySelector('.viz rect.vm')).fill`);
    assert.equal(fill, "rgb(42, 120, 214)", fill);
    // Play works at this width too.
    const block = `[...document.querySelectorAll('.th .cbk')].at(-1)`;
    await app.run(`${block}.querySelector('.cbp').click()`);
    await played(app, block);
    assert.ok(await app.run(noOverflow), "the output wider than the screen");
    // A view whose page goes is closed on the bridge's word alone, with no second load (as on
    // Safari and Firefox, where a page that never finishes loading fires none), and nothing is
    // sent to it again: no frame, no Comment.
    const viewTurn = `[...document.querySelectorAll('.th .ag')].find((a) => a.querySelector('.vhv'))`;
    await app.run(`${viewTurn}.querySelector('.vhv iframe').scrollIntoView({ block: 'center' })`);
    await app.until(`!!${viewTurn}.querySelector('.vhv iframe')?.contentWindow`);
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(await inFrame(app, `(dispatchEvent(new Event("pagehide")), true)`), true);
    await app.until(`!${viewTurn}.querySelector('.vhv iframe') && ${viewTurn}.querySelector('.vgo')?.textContent.includes('closed')`, 10_000);
    assert.equal(await app.run(`${viewTurn}.querySelector('.vpk')`), null, "Comment on a closed view");
    // A picture opened full size covers the screen in the Deliverable Overlay, and its tools fit.
    const wide = '<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="800"><rect width="1200" height="800" fill="#ddd"/></svg>';
    await app.run(`__pill.canvas.overlay({ bytes: btoa(${JSON.stringify(wide)}), mime: "image/svg+xml", name: "wide.svg", noteSink: { kind: "draft", thread: ${JSON.stringify(thread)}, subjectName: "wide.png" } })`);
    await app.until(`!!document.querySelector('.dlo .dla-img') && document.querySelector('.dlo .dla-img').naturalWidth > 0`, 15_000);
    const fit = await app.run(`(() => { const r = document.querySelector('.dlo').getBoundingClientRect(); const v = document.querySelector('.dlo .dla-viewport').getBoundingClientRect(); return { w: Math.round(r.width), i: v.right <= innerWidth + 1, rvx: !!document.querySelector('.rvx') }; })()`);
    assert.deepEqual(fit, { w: 390, i: true, rvx: false });
    await app.run(`document.querySelector('.dlo .dlo-done').click()`);
    await app.until(`!document.querySelector('.dlo')`);
    assert.ok(!(await app.run(ON_SCREEN)).includes("·"), "a mid-dot on screen");
  } finally {
    await app.close();
  }
});

// B64: on a phone, a wide picture with a long path opened full size stays in the window, with Back and Done in reach.
// Every file opens in the Deliverable Overlay now (waves/active #25306): the legacy Review dialog shows no picture,
// clip or PDF any more, and its `<iframe>` PDF viewer is gone.
test("Phone at 390: the Deliverable Overlay stays on screen, Back and Done in reach; a picture and a PDF called by their words", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.phn')`, 30_000);
    const made = await app.run(`__pill.the().send("thread.create", { project: ${JSON.stringify(app.world.projects[0])}, title: "Wide picture", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, JSON.stringify(made));
    const thread = made.output.row.id;
    await synced(app, thread);
    const path = "/Users/someone/work/projects/a-rather-long-project-folder-name/design/screens/checkout/review-of-the-checkout-flow-1240x560.png";
    const name = path.split("/").pop();
    const svgText = '<svg xmlns="http://www.w3.org/2000/svg" width="1240" height="560"><rect width="1240" height="560" fill="#ccc"/><rect x="40" y="40" width="1160" height="480" fill="#888"/></svg>';
    const fixed = `document.querySelector('meta[name=viewport]').content.includes('user-scalable=no')`;
    /** Whether a control is wholly in the window and is what a tap at its middle reaches. */
    const reachable = (el) => `(() => { const b = ${el}; if (!b) return 'missing'; const r = b.getBoundingClientRect(); if (!(r.width > 0 && r.left >= 0 && r.top >= 0 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5)) return [r.left, r.top, r.right, r.bottom].map(Math.round).join(','); return b.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)) || 'covered'; })()`;
    const back = `document.querySelector('.dlo .dlv-bar .dlv-close')`;
    const done = `document.querySelector('.dlo .dlo-done')`;
    const open = async (extra = {}) => {
      await app.run(`__pill.canvas.overlay(${JSON.stringify({ bytes: Buffer.from(svgText).toString("base64"), mime: "image/svg+xml", name, noteSink: { kind: "draft", thread, subjectName: path, title: name }, ...extra })})`);
      await app.until(`(() => { const i = document.querySelector('.dlo .dla-img'); return !!i && i.complete && i.naturalWidth > 0 && i.getBoundingClientRect().width > 0; })()`, 15_000);
    };

    await open();
    const seen = await app.run(`(() => {
      const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom, w: r.width, h: r.height }; };
      const x = box(document.querySelector('.dlo')), v = box(document.querySelector('.dlo .dla-viewport'));
      return {
        frame: x.l >= 0 && x.t >= 0 && x.w <= innerWidth && x.h <= innerHeight && x.w >= innerWidth - 1,
        size: [Math.round(x.w), Math.round(x.h)],
        view: v.w > 0 && v.h > 0 && v.l >= 0 && v.r <= innerWidth + 0.5,
        placement: document.querySelector('.dlo .dlv')?.dataset.placement,
        title: document.querySelector('.dlo .dlv-title').textContent.trim(),
        inner: document.querySelector('.dlo .dlv').scrollWidth <= document.querySelector('.dlo .dlv').clientWidth + 1,
        zoom: document.querySelector('meta[name=viewport]').content.includes('user-scalable=yes'),
        rvx: !!document.querySelector('.rvx'),
      };
    })()`);
    assert.deepEqual(seen, { frame: true, size: [390, 844], view: true, placement: "mobile", title: name, inner: true, zoom: true, rvx: false });
    assert.equal(await app.run(reachable(back)), true, "Close out of reach");
    assert.equal(await app.run(reachable(done)), true, "Done out of reach");
    // Close lets it go, and the page can no longer be pinched; so does Escape, and so does Done.
    await outOf(app, ".dlo .dlv-bar");
    await app.until(`!document.querySelector('.dlo') && ${fixed}`);
    await open();
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.dlo') && ${fixed}`);
    await open();
    await app.run(`${done}.click()`);
    await app.until(`!document.querySelector('.dlo') && ${fixed}`);

    // Noting at this width: the Notes field and Add note in reach.
    await open();
    if (!(await app.run(`!!document.querySelector('.dlo .dlv-notes-field textarea')`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn').click()`);
    await app.until(`!!document.querySelector('.dlo .dlv-notes-field textarea')`);
    // The sheet rises from the foot (`u-up`, 320ms): measured mid-rise its field is still under the window's edge.
    await app.until(`document.getAnimations().every((a) => { const t = a.effect?.target; return a.playState !== "running" || !(t instanceof Element) || !t.matches(".dlv-notes"); })`, 5_000);
    assert.equal(await app.run(reachable(`document.querySelector('.dlo .dlv-notes-field textarea')`)), true, "the note's field out of reach");
    assert.equal(await app.run(reachable(`document.querySelector('.dlo .dlv-notes-field button[type=submit]')`)), true, "Add note out of reach");
    await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-bar .dlv-close')).click()`);
    await app.until(`!document.querySelector('.dlo')`);

    // A picture attached to a message: called by its words, its attachment address nowhere, not even a tooltip.
    await open({ name: "shot.svg", title: "Screenshot", noteSink: { kind: "draft", thread, subjectName: "pill-att://att_01M9C1AP13W42C4NRY82W5EDA5", title: "Screenshot" } });
    const att = await app.run(`(() => { const x = document.querySelector('.dlo'); return { title: x.querySelector('.dlv-title').textContent.trim(), leak: /pill-att|att_/.test(x.outerHTML.replace(/src="data:[^"]*"/g, '')) }; })()`);
    assert.deepEqual(att, { title: "Screenshot.svg", leak: false });
    await app.run(`${done}.click()`);
    await app.until(`!document.querySelector('.dlo')`);

    // A PDF called by words with a `/` in them: its whole title on screen, never cut to a file's name; drawn by the
    // PDF viewer, never an <iframe>.
    await app.run(`__pill.canvas.overlay(${JSON.stringify({ bytes: Buffer.from(reportPdf({ pages: 3, pad: 0 })).toString("base64"), mime: "application/pdf", name: "plan.pdf", title: "Q3/Q4 plan", noteSink: { kind: "draft", thread, subjectName: "plan.pdf" } })})`);
    await app.until(`(document.querySelector('.dlo .dla-pdf .dla-readout')?.textContent ?? '').includes('of 3')`, 20_000);
    const pdf = await app.run(`({ title: document.querySelector('.dlo .dlv-title').textContent.trim(), iframe: document.querySelectorAll('iframe.rvf').length })`);
    assert.deepEqual(pdf, { title: "Q3/Q4 plan.pdf", iframe: 0 });
    assert.equal(await app.run(reachable(done)), true, "Done out of reach over a PDF");
    await app.run(`${done}.click()`);
    await app.until(`!document.querySelector('.dlo')`);

    // On a wide screen it is Expanded: the whole window, the picture inside it.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`!document.querySelector('.app.phn')`);
    await open();
    const desk = await app.run(`(() => { const r = document.querySelector('.dlo').getBoundingClientRect(); const v = document.querySelector('.dlo .dla-viewport').getBoundingClientRect(); return { box: [r.left, r.top, r.width, r.height].map(Math.round), view: v.right <= r.right && v.bottom <= r.bottom && v.width > 0, placement: document.querySelector('.dlo .dlv')?.dataset.placement }; })()`);
    assert.deepEqual(desk, { box: [0, 0, 1440, 900], view: true, placement: "fullpage" });
    await app.run(`${done}.click()`);
    await app.until(`!document.querySelector('.dlo')`);
  } finally {
    await app.close();
  }
});
