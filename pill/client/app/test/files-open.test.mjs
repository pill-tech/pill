// A turn that made files, in the app against a real hub and the stand-in node, at iPad width: its reply's links open
// what they name in the Deliverable Surface (DELIVERABLES_UNIFIED_SPEC 2.5: beside the thread, or Files where the file's
// machine is known), never a popup; a path set as code is words; a page a harness's directive named is drawn
// in the app's own sandboxed view (scripts only, its policy set) with none of the directive's characters shown, and
// the thought's bold subject is its title, with no asterisk in sight.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";

const lastAgent = `[...document.querySelectorAll('.th .ag')].at(-1)`;
/** The turn that made the files: the one with the page drawn in it. */
const lampTurn = `[...document.querySelectorAll('.th .ag')].find((a) => a.querySelector('.fdv iframe'))`;
const comp = `document.querySelector('form.comp:has(button[aria-label="Attach"])')`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const typeIn = (sel, value) => `(() => { const t = ${sel}; t.value = ${JSON.stringify(value)}; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
const button = (scope, text) => `[...${scope}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${JSON.stringify(text)})`;

/** A transcription provider on this machine: anything it is sent, it writes down as these words. */
const SPOKEN = "make the shade warmer";
const provider = createServer((req, res) => {
  req.resume();
  req.on("end", () => {
    if (req.url === "/v1/audio/transcriptions") {
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ text: SPOKEN }));
    }
    res.writeHead(404);
    res.end();
  });
});
await new Promise((r) => provider.listen(0, "127.0.0.1", r));
test.after(() => provider.close());

/** A microphone and recorder for a headless page, which has neither (as in the dictation tests). */
const FAKE_MIC = `(() => {
  navigator.mediaDevices.getUserMedia = async () => ({ getTracks: () => [{ stop() {} }] });
  class FakeRecorder {
    static isTypeSupported(t) { return t === 'audio/webm;codecs=opus' || t === 'audio/webm'; }
    constructor(stream, opts) { this.stream = stream; this.mimeType = (opts && opts.mimeType) || 'audio/webm'; this.state = 'inactive'; }
    start() { this.state = 'recording'; }
    stop() {
      if (this.state === 'inactive') return;
      this.state = 'inactive';
      const bytes = new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, ...Array.from({ length: 512 }, (_, i) => i % 251)]);
      setTimeout(() => { this.ondataavailable && this.ondataavailable({ data: new Blob([bytes], { type: this.mimeType }) }); this.onstop && this.onstop(); }, 10);
    }
  }
  window.MediaRecorder = FakeRecorder;
})();`;

/** Evaluates in the newest sandboxed view's own page (a target of its own: Chrome runs it in another process). */
async function inFrame(app, expression) {
  let view;
  for (let tries = 0; tries < 100 && !view; tries++) {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    view = targetInfos.filter((t) => t.type === "iframe" && t.url.includes("/sandbox/frame")).at(-1);
    if (!view) await sleep(50);
  }
  assert.ok(view, "no view frame");
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: view.targetId, flatten: true });
  const r = await app.cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, sessionId);
  if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails).slice(0, 800));
  return r.result.value;
}

/**
 * Opens in Review, its notes going on the thread `T` (a quoted id), the file the lamp turn's link names: read with the
 * thread, as Review is given a message's picture or PDF (an SVG from a `data:` address, never a `blob:` one).
 */
const reviewOf = (T, name) => `(async () => {
  const a = [...${lampTurn}.querySelectorAll('a[href^="#pill-file:"]')].find((x) => x.textContent === ${JSON.stringify(name)});
  const path = decodeURIComponent(a.getAttribute('href').slice('#pill-file:'.length));
  const { piece } = await __pill.the().files({ what: 'file', thread: ${T}, path, offset: 0, length: 8 << 20 });
  const bytes = piece.base64 !== undefined ? Uint8Array.from(atob(piece.base64), (c) => c.charCodeAt(0)) : new TextEncoder().encode(piece.text);
  const svg = path.endsWith('.svg');
  let s = ''; for (const b of bytes) s += String.fromCharCode(b);
  await __pill.canvas.overlay({ bytes: btoa(s), mime: svg ? 'image/svg+xml' : 'application/pdf', name: path.split('/').pop(), noteSink: { kind: 'draft', thread: ${T}, subjectName: path } });
  return true;
})()`;

async function mouseDrag(app, [x1, y1], [x2, y2]) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: x1, y: y1, button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 6; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1 + ((x2 - x1) * i) / 6, y: y1 + ((y2 - y1) * i) / 6, button: "left", buttons: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x2, y: y2, button: "left", buttons: 0, clickCount: 1 });
}

/** A thread of its own that has drawn the lamp: its page, its links, its thought. */
async function lampThread(app) {
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Lamp", harness: "claude-code" }).answer`);
  assert.equal(made.ok, true, JSON.stringify(made));
  const thread = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${JSON.stringify(thread)})`);
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: "Draw me a lamp" }).answer`);
  assert.equal(sent.ok, true, JSON.stringify(sent));
  await app.until(`!!${lampTurn}`, 45_000);
  await app.until(`(() => { const r = __pill.the().row('thread', ${JSON.stringify(thread)}); return r && r.state !== 'running' && !(r.queued ?? []).length; })()`, 30_000);
  return thread;
}

test("a reply's files open in the app, and a harness's directive is drawn in the app's own view", async (t) => {
  const app = await openApp({ width: 820, height: 1180, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Lamp", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, JSON.stringify(made));
    const thread = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${JSON.stringify(thread)})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    await app.until(`!!document.querySelector('#th-title')`, 15_000);
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: "Draw me a lamp" }).answer`);
    assert.equal(sent.ok, true, JSON.stringify(sent));
    await app.until(`!!${lastAgent}?.querySelector('.fdv iframe')`, 45_000);

    // The directive: the app's own view, never its characters.
    const frame = await app.run(`(() => { const f = ${lastAgent}.querySelector('.fdv iframe'); const doc = __pillFrameDoc(f); return { sandbox: f.getAttribute('sandbox'), src: f.getAttribute('src'), csp: /http-equiv="Content-Security-Policy" content="([^"]*)"/.exec(doc)?.[1], doc: doc.includes('Wave lab') }; })()`);
    assert.equal(frame.sandbox, "allow-scripts", "scripts only: no same origin, no forms, no popups");
    assert.match(frame.src ?? "", /^\/sandbox\/frame\.html#[0-9a-f]{24}$/, "the sandbox host page, never srcdoc");
    assert.match(frame.csp ?? "", /default-src 'none'/);
    assert.equal(frame.doc, true, "the page the directive named, read from the thread's machine");
    assert.equal(await app.run(`/[\\uE000-\\uF8FF]/.test(document.querySelector('.th').innerText)`), false, "no private-use character on screen");
    assert.equal(await app.run(`document.querySelector('.th').innerText.includes('visualize')`), false);

    // The thought: its subject in bold, no asterisks.
    await app.run(`${lastAgent}.querySelector('.fold.wk')?.click()`);
    await app.until(`!!${lastAgent}.querySelector('.wl .alt b')`);
    const thought = await app.run(`[...${lastAgent}.querySelectorAll('.wl .alt')].map((a) => ({ b: a.querySelector('b')?.textContent, text: a.textContent }))`);
    assert.ok(thought.some((t) => t.b === "Drawing the lamp"), JSON.stringify(thought));
    assert.ok(thought.every((t) => !t.text.includes("**")), JSON.stringify(thought));

    // The links (DELIVERABLES_UNIFIED_SPEC 2.5): each a link its writer made, hinted "Open in Files"; one whose machine and
    // path are known is the file's own Files address, one whose machine is not yet known keeps the app's fragment.
    const links = await app.run(`[...${lastAgent}.querySelectorAll('a[href^="#pill-file:"], a[href^="#/files/"]')].map((a) => ({ text: a.textContent, href: a.getAttribute('href'), title: a.title }))`);
    assert.deepEqual(links.map((l) => l.text), ["lamp.svg", "lamp-notes.pdf", "Shot list.txt"]);
    assert.ok(links.every((l) => l.title === "Open in Files"), JSON.stringify(links));
    const link = (name) => `[...${lastAgent}.querySelectorAll('a[href^="#pill-file:"], a[href^="#/files/"]')].find((a) => a.textContent === ${JSON.stringify(name)})`;
    // Beside the thread: the Deliverable Surface in the Side Panel, never a popup over the thread.
    const beside = `document.querySelector('.dlp section.dlv[data-placement=panel]')`;
    const closeBeside = async () => {
      await app.run(`(${beside}.querySelector('.dlv-bar button[aria-label="Close"]').click(), true)`);
      await app.until(`!${beside}`);
    };

    // A picture opens beside the thread, drawn from a `data:` address (an SVG never a `blob:` one), and the screen stays.
    await app.run(`${link("lamp.svg")}.click()`);
    await app.until(`(${beside}?.querySelector('img')?.getAttribute('src') ?? '').startsWith('data:image/svg+xml')`, 15_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`${beside}?.outerHTML.slice(0, 800) ?? location.hash`)}`);
    });
    assert.equal(await app.run(`${beside}.querySelector('.dlv-title').textContent`), "lamp.svg");
    assert.equal(await app.run(`location.hash.includes('pill-file')`), false, "a file link never leaves the screen");
    assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "no popup");
    await closeBeside();

    // A PDF beside the thread too, drawn by the surface's own viewer (pdf.js, bundled, never the browser's): its first
    // page on a canvas, nothing handed to the browser as a download.
    await app.run(`${link("lamp-notes.pdf")}.click()`);
    await app.until(`${beside}?.dataset.adapter === 'builtin.pdf' && ${pageDrawn(beside)}`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`${beside}?.outerHTML.slice(0, 800) ?? location.hash`)}`);
    });
    assert.equal(await app.run(`${beside}.querySelector('.dlv-title').textContent`), "lamp-notes.pdf");
    assert.deepEqual(app.downloads, [], "nothing downloaded");
    await closeBeside();

    // A file's link outside a thread goes nowhere: never Home, never an address.
    const before = await app.run(`location.href`);
    await app.run(`(() => { const a = document.createElement('a'); a.href = '#pill-file:notes.md'; a.id = 'stray'; a.textContent = 'notes'; document.body.append(a); a.click(); a.remove(); return true; })()`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`location.href`), before);
    assert.equal(await app.run(`!!document.querySelector('#th-title')`), true, "still in the thread");

    // A path written as code is words (2.5): no link, no role, no tab stop; pressing it opens nothing.
    const code = await app.run(`[...${lastAgent}.querySelectorAll('code')].map((c) => ({ text: c.textContent, file: c.hasAttribute('data-file'), role: c.getAttribute('role'), tab: c.getAttribute('tabindex') }))`);
    assert.ok(code.length > 0 && code.every((c) => !c.file && c.role === null && c.tab === null), JSON.stringify(code));
    await app.run(`${lastAgent}.querySelector('code').click()`);
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(await app.run(`!!${beside} || !!document.querySelector('.rvx')`), false, "a name is text");
    assert.equal(await app.run(`location.href`), before);

    // A file the hub linked on a node (`pill-file://<node>/<path>`): a real link to its Files address, opened by a
    // pointer's click: Files, at the file, on that node, its words in the reader.
    const shot = links.find((l) => l.text === "Shot list.txt");
    const on = /^#\/files\/(nod_[0-9A-HJKMNP-TV-Z]{26})\/(.+)$/.exec(shot.href);
    assert.ok(on && decodeURIComponent(on[2]).endsWith("/Film/Lamp/Shot list.txt"), `the node and the path in the link: ${JSON.stringify(shot)}`);
    await app.run(`(${link("Shot list.txt")}).scrollIntoView({ block: "center" }), true`);
    await sleep(300);
    const at = await app.run(`(() => { const r = ${link("Shot list.txt")}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await mouseDrag(app, [at.x, at.y], [at.x, at.y]);
    const reader = `document.querySelector('section.dlv[data-context=files]')`;
    const words = `(() => { const s = ${reader}; if (!s) return ''; const w = (n) => (n.nodeType === 3 ? n.data : (n.shadowRoot ? w(n.shadowRoot) : "") + [...n.childNodes].map(w).join("")); return w(s); })()`;
    await app.until(`${words}.includes('The glow under it')`, 15_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`location.hash + ' ' + ${words}.slice(0, 300)`)}`);
    });
    assert.equal(await app.run(`location.hash`), shot.href, "Files, at the link's own address");
    assert.equal(await app.run(`${reader}.querySelector('.dlv-title').textContent`), "Shot list.txt");
  } finally {
    await app.close();
  }
});

test("at iPad width, the page an agent made keeps its state and sends a choice; a PDF and a picture in the Deliverable Overlay and the page take typed and picked notes, sent as one message", async (t) => {
  const app = await openApp({ width: 820, height: 1180, signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: FAKE_MIC });
    await app.run(FAKE_MIC);
    const set = await app.run(`__pill.the().send("dictation.set_transcription", { mode: "api", provider: "custom", model: "any-model", base_url: ${JSON.stringify(`http://127.0.0.1:${provider.address().port}/v1`)}, wire_format: "audio_transcriptions", language: "" }).answer`);
    assert.equal(set.ok, true, JSON.stringify(set));
    const thread = await lampThread(app);
    const T = JSON.stringify(thread);

    // The page is live: the slider moves, the page keeps where it was left, on this device, across a reload.
    await app.run(`${lampTurn}.querySelector('.fdv iframe').scrollIntoView({ block: 'center' })`);
    await sleep(400);
    await inFrame(app, `(() => { const p = document.getElementById('p'); p.value = '150'; p.dispatchEvent(new Event('input', { bubbles: true })); return document.getElementById('o').textContent; })()`);
    const kept = `Object.keys(localStorage).filter((k) => k.startsWith('pill:view:' + ${T} + ':file-wave-lab')).map((k) => localStorage.getItem(k))`;
    await app.until(`${kept}.length === 1`);
    assert.deepEqual(JSON.parse((await app.run(kept))[0]), { phase: 150 });
    await app.run(`(window.__before = true, location.reload(), true)`);
    await app.until(`!window.__before && typeof __pill !== 'undefined' && !!${lampTurn}`, 30_000);
    await app.run(`${lampTurn}.querySelector('.fdv iframe').scrollIntoView({ block: 'center' })`);
    await sleep(600);
    assert.equal(await inFrame(app, `document.getElementById('o').textContent`), "1.50", "the page was drawn where it was left");
    await app.run(FAKE_MIC);

    // Pick on the page (while it is the thread's only page): a note anchored on the element picked.
    await app.run(`[...${lampTurn}.querySelectorAll('.vpk .lk')][0].click()`);
    await app.until(`${lampTurn}.querySelector('.vpk .lk').getAttribute('aria-pressed') === 'true'`);
    await inFrame(app, `document.getElementById('use').click()`);
    await app.until(`!!${lampTurn}.querySelector('.cmb textarea')`);
    await app.run(typeIn(`${lampTurn}.querySelector('.cmb textarea')`, "Label it Phase"));
    await app.run(`${button(`${lampTurn}.querySelector('.cmb')`, "Add")}.click()`);
    await app.until(`__pill.canvas.notes(${T}).then((n) => n.length === 1)`);

    // A choice it sends is held under it until sent, then goes to the thread.
    await inFrame(app, `document.getElementById('use').click()`);
    await app.until(`!!${lampTurn}.querySelector('.vev .vec')`);
    const mine = await app.run(`document.querySelectorAll('.th .me').length`);
    await app.run(`${button(`${lampTurn}.querySelector('.vev')`, "Send")}.click()`);
    await app.until(`[...document.querySelectorAll('.th .me')].some((m) => m.querySelector('.anv'))`, 20_000);
    await app.until(`(() => { const r = __pill.the().row('thread', ${T}); return r && r.state !== 'running' && !(r.queued ?? []).length; })()`, 30_000);

    // The PDF: a note on its page, in the Deliverable Overlay (where a message's pictures and PDFs take notes for the
    // thread), opened on the same file read with the thread. Notes open, a press off the page's words pins its page.
    const field = `document.querySelector('.dlo .dlv-notes-field textarea')`;
    const notesOpen = async () => {
      if (!(await app.run(`!!${field}`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn').click()`);
      await app.until(`!!${field}`);
    };
    const addNote = async (words) => {
      await app.run(typeIn(field, words));
      await app.run(`document.querySelector('.dlo .dlv-notes-field button[type=submit]').click()`);
    };
    await app.run(reviewOf(T, "lamp-notes.pdf"));
    await app.until(`(document.querySelector('.dlo .dla-pdf .dla-readout')?.textContent ?? '').startsWith('of ') && !!document.querySelector('.dlo .dla-pdf-page:not([hidden])')`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('iframe.rvf').length`), 0, "never the legacy PDF frame");
    await notesOpen();
    await app.until(`document.querySelector('.dlo .dla-pdf-page')?.dataset.annotating !== undefined`);
    const page = await app.run(`(() => { const r = document.querySelector('.dlo .dla-pdf-canvas').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
    // Off the page's words, clear of the Notes rail beside it at iPad width: its top-left margin.
    await mouseDrag(app, [page[0] + page[2] * 0.06, page[1] + page[3] * 0.04], [page[0] + page[2] * 0.06, page[1] + page[3] * 0.04]);
    await app.until(`(document.querySelector('.dlo .dlv-target')?.textContent ?? '').includes('Page 1')`);
    await addNote("Add the bulb's wattage");
    await app.until(`__pill.canvas.notes(${T}).then((n) => n.length === 2)`);
    await app.run(`document.querySelector('.dlo .dlo-done').click()`);
    await app.until(`!document.querySelector('.dlo')`);

    // The picture: a box drawn on it, and its note typed.
    await app.run(reviewOf(T, "lamp.svg"));
    await app.until(`!!document.querySelector('.dlo .dla-img') && document.querySelector('.dlo .dla-img').complete && document.querySelector('.dlo .dla-img').naturalWidth > 0`, 15_000);
    await notesOpen();
    await app.until(`document.querySelector('.dlo .dla-viewport')?.dataset.annotating !== undefined`);
    const box = await app.run(`(() => { const r = document.querySelector('.dlo .dla-img').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
    await mouseDrag(app, [box[0] + box[2] * 0.3, box[1] + box[3] * 0.2], [box[0] + box[2] * 0.6, box[1] + box[3] * 0.5]);
    await app.until(`(document.querySelector('.dlo .dlv-target')?.dataset.anchor ?? '') === 'geometry'`);
    await addNote(SPOKEN);
    await app.until(`__pill.canvas.notes(${T}).then((n) => n.length === 3)`);
    await app.run(`document.querySelector('.dlo .dlo-done').click()`);
    await app.until(`!document.querySelector('.dlo')`);

    const notes = await app.run(`__pill.canvas.notes(${T}).then((n) => n.map((x) => ({ on: x.anchor.on, text: x.text, voice: !!x.voice })))`);
    assert.deepEqual(notes.map((n) => n.on).sort(), ["element", "image", "pdf"], JSON.stringify(notes));
    assert.deepEqual(notes.find((n) => n.on === "image"), { on: "image", text: SPOKEN, voice: false });
    assert.equal(notes.find((n) => n.on === "pdf").voice, false);

    // All of it goes with the next message: one message, the three notes in it, the spoken one marked so.
    const before = await app.run(`document.querySelectorAll('.th .me').length`);
    // (The thread draws its turns in a window: what is drawn now, not how many were sent before the notes.)
    assert.ok(before > 0 && mine > 0);
    await app.run(typeIn(`${comp}.querySelector('#msg')`, "Here are my notes"));
    await app.run(`${comp}.requestSubmit()`);
    const said = `[...document.querySelectorAll('.th .me')].filter((m) => m.textContent.includes('Here are my notes'))`;
    await app.until(`${said}.length === 1 && ${said}[0].querySelectorAll('.anl li').length === 3`, 20_000);
    assert.equal(await app.run(`${said}[0].querySelectorAll('.anl li use[href="#i-mic"]').length`), 0, "typed notes, none marked as spoken");
    assert.equal(await app.run(`document.querySelectorAll('.th .me').length`), before + 1, "one message");
    assert.deepEqual(await app.run(`__pill.canvas.notes(${T})`), [], "the notes went with it");
  } finally {
    await app.close();
  }
});

test("at iPad width, an ask's page opens on the ask's own screen, and a paragraph picked on it is a note on the page", async (t) => {
  const app = await openApp({ width: 820, height: 1180, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const TITLE = "14 shards";
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
    await app.until(`(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.gp .sa')) b.click(); return [...document.querySelectorAll('.ar')].some((r) => r.textContent.includes(${JSON.stringify(TITLE)})); })()`, 20_000);
    await app.run(`[...document.querySelectorAll('.ar')].find((r) => r.textContent.includes(${JSON.stringify(TITLE)})).click()`);
    // In Focus the row opens the ask on its own screen, filling the column; what it brings is listed under Attached.
    const page = `[...document.querySelectorAll('.main.akv .lge .ln')].find((b) => b.textContent === 'capacity-report.md')`;
    await app.until(`!!${page}`, 20_000);
    await app.run(`${page}.click()`);
    // The page read in full in the ask's own column (`PageView`), with Back to the ask.
    const pgr = `document.querySelector('.main.akv .pgv .pgr')`;
    await app.until(`(${pgr}?.querySelector('.pgc [data-markdown=h1]')?.textContent ?? '').startsWith('CI capacity')`, 15_000);
    // Nothing runs past the screen at this width.
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth + 1`), true);
    // Add notes, a paragraph clicked, its words: kept on the page, numbered on it and listed under it.
    await app.run(`${button(`${pgr}.querySelector('.pgr-a')`, "Add notes")}.click()`);
    await app.until(`${pgr}.querySelector('.rvpg')?.classList.contains('on')`);
    await app.run(`${pgr}.querySelector('.rvpg p').click()`);
    await app.until(`!!${pgr}.querySelector('.cmb textarea')`);
    await app.run(typeIn(`${pgr}.querySelector('.cmb textarea')`, "Which 11 runs?"));
    await app.run(`${button(`${pgr}.querySelector('.cmb')`, "Add note")}.click()`);
    await app.until(`[...${pgr}.querySelectorAll('.pgn li')].some((li) => li.textContent.includes('Which 11 runs?'))`, 15_000);
    await app.until(`!!${pgr}.querySelector('.rvpg .rvn.el')`);
    const pageId = await app.run(`(() => { const a = __pill.the().row('ask', document.querySelector('.main.akv').dataset.ask); return (a?.attachments ?? []).find((x) => x.kind === 'page')?.page ?? null; })()`);
    assert.ok(pageId, "the ask's page");
    // Drawn at once, before the hub has it (`addNow`): the hub's read follows.
    let read, note;
    for (const end = Date.now() + 10_000; ; await sleep(100)) {
      read = await app.run(`__pill.the().page(${JSON.stringify(pageId)})`);
      note = read.notes.find((n) => n.body === "Which 11 runs?");
      if (note || Date.now() > end) break;
    }
    assert.ok(note, JSON.stringify(read.notes));
    assert.equal(note.kind, "highlight");
    assert.equal(note.state, "open");
    const anchor = JSON.parse(note.anchor);
    assert.equal(anchor.on, "element");
    assert.equal(anchor.page, pageId);
    assert.ok(!/#/.test(anchor.selector), `no id in the selector: ${anchor.selector}`);
  } finally {
    await app.close();
  }
});
