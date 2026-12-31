// B33: a reply that streams is patched in place, never drawn again from
// nothing. The reply on a page of its own (test/fixtures/reply-stream),
// built with the app's own Vite and Solid, in a headless Chrome: its words
// arrive in many small pieces (a heading, bold, a list, code, a chart, a
// table and a view among them), cut two ways (one where a block's close
// arrives with the words after it, one where it arrives alone), and after
// each piece every markdown root is the same element, a renderer is made
// only for a slot that is new, nothing shows as plain text again, only the
// newest words fade in, and the blocks above the words still arriving are
// left exactly as they were.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import { load } from "./ts.mjs";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const fixture = resolve(here, "fixtures/reply-stream");

const CHART = { kind: "bar", title: "Requests", labels: ["Mon", "Tue", "Wed"], series: [{ name: "edge", values: [3, 5, 4] }] };
const TABLE = { title: "Hosts", columns: [{ key: "host", label: "Host" }, { key: "n", label: "Calls" }], rows: [{ host: "edge-1", n: 12 }, { host: "edge-2", n: 7 }] };
const VIEW = { id: "demo-view", title: "Demo", html: "<p>A view</p>", height: 120 };

/** The whole reply, as it reads once every word has arrived. */
const FULL = [
  "## What changed\n\n",
  "The **edge** now passes the caller's address, and the *gateway* trusts it. ",
  "It reads `gateway.yaml` on start.\n\n",
  "- forwarding is on\n- trust is the edge only\n- the log keeps the address\n\n",
  "```chart\n" + JSON.stringify(CHART) + "\n```\n\n",
  "After the chart, the words go on with **more bold** and a block of code:\n\n",
  "```ts\nconst trust = \"edge\";\nexport default trust;\n```\n\n",
  "```table\n" + JSON.stringify(TABLE) + "\n```\n\n",
  "```html-view\n" + JSON.stringify(VIEW) + "\n```\n\n",
  "And the last words arrive below them all, one small piece at a time, until the reply is whole.",
].join("");

/** The reply cut into the pieces it streams in: small, so most land mid-word or mid-syntax. */
function cut(size) {
  const out = [];
  for (let at = size; at < FULL.length; at += size) out.push(FULL.slice(0, at));
  out.push(FULL);
  return out;
}

const { split, slots } = await load("md/split");

/**
 * How many markdown slots the reply makes over a stream, replayed with the reply's own `split` and `slots`: each md
 * key that is there and was not a step before is a `Words` made, so a renderer made. The page must make no more.
 */
function mdMade(steps) {
  let was = new Map();
  let prev = new Set();
  let made = 0;
  for (const text of steps) {
    const { out, kept } = slots(split(text), was);
    was = kept;
    const now = new Set(out.filter((p) => p.kind === "md").map((p) => p.key));
    for (const k of now) if (!prev.has(k)) made++;
    prev = now;
  }
  return made;
}

let dist;
let server;
let port;

before(async () => {
  dist = await mkdtemp(join(tmpdir(), "pill-reply-stream-"));
  // Every markdown renderer made, recorded by its root: the real one, counted.
  const real = fileURLToPath(import.meta.resolve("@pierre/words/html"));
  const spy = join(dist, "words-html-spy.js");
  await writeFile(
    spy,
    `import * as real from ${JSON.stringify(real)};\nexport * from ${JSON.stringify(real)};\nexport function createDomRenderer(root, ...rest) { (globalThis.__made ??= []).push(root); return real.createDomRenderer(root, ...rest); }\n`,
  );
  await build({
    configFile: false,
    root: fixture,
    logLevel: "warn",
    plugins: [solid()],
    define: { __PILL_APP_VERSION__: JSON.stringify("") },
    resolve: {
      alias: [
        { find: /^@pierre\/words\/html$/, replacement: spy },
        ...SYNC_ALIAS,
      ],
    },
    optimizeDeps: { exclude: ["@ui-sdk/core"] },
    worker: { format: "es" },
    build: { outDir: join(dist, "out"), emptyOutDir: true, target: "es2022", sourcemap: false },
  });
  const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".json": "application/json" };
  server = createServer(async (req, res) => {
    const path = new URL(req.url, "http://x").pathname;
    const file = join(dist, "out", path === "/" ? "index.html" : decodeURIComponent(path));
    try {
      const body = await readFile(file);
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  port = server.address().port;
});

after(async () => {
  server?.close();
  if (dist) await rm(dist, { recursive: true, force: true });
});

/** A headless Chrome on the page, spoken to over its debugging protocol. */
/** `webkit`: no `Element.prototype.moveBefore`, as in Safari: Solid then moves a row by taking it out and putting it back. */
async function openPage({ reduced = false, webkit = false } = {}) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const browser = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1200,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    browser.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    browser.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const errors = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((res, rej) => {
      const id = ++n;
      waiting.set(id, { resolve: res, reject: rej });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  if (reduced) await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] }, sessionId);
  if (webkit) await send("Page.addScriptToEvaluateOnNewDocument", { source: "delete Element.prototype.moveBefore;" }, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Page.navigate", { url: `http://127.0.0.1:${port}/` }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => undefined);
      if (v) return v;
      if (Date.now() > end) throw new Error(`timed out: ${expression}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const close = async () => {
    ws.close();
    browser.kill();
    await new Promise((r) => browser.once("exit", r));
    // Chrome's helpers may still be writing to the profile a moment after it exits: a scratch folder, never a failure.
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }).catch(() => {});
  };
  return { run, until, errors, close };
}

/**
 * Watches the reply from the page: every element taken out of it (kept, so one only moved is told from one gone),
 * and every time a markdown root showed as plain text once it had been rendered.
 */
const WATCH = `(() => {
  const app = document.getElementById('app');
  const w = (window.__watch = { removed: [], plain: [], seen: new Set(), first: new Map(), roots: new Set() });
  new MutationObserver((list) => {
    for (const m of list) {
      if (m.type === 'childList' && m.target === app) for (const n of m.removedNodes) if (n.nodeType === 1) w.removed.push(n);
      if (m.type === 'attributes' && m.target.matches?.("[data-markdown='root']") && m.target.classList.contains('plain') && w.seen.has(m.target)) w.plain.push(m.target.textContent.slice(0, 40));
    }
  }).observe(app, { childList: true, subtree: true, attributes: true, attributeFilter: ['class'] });
  return true;
})()`;

/**
 * One piece arrived: the reply's top-level elements by slot (their kind and how many of that kind come before), the
 * slots now drawn by another element than before, the elements gone from the page, what is fading in, and how many
 * renderers each markdown root has had.
 */
const STEP = (text, streaming) => `(async () => {
  const app = document.getElementById('app');
  const w = window.__watch;
  window.__reply.set(${JSON.stringify(text)}, ${streaming});
  await new Promise((r) => requestAnimationFrame(() => r()));
  const kindOf = (k) => k.matches("[data-markdown='root']") ? 'md' : k.classList.contains('vhv') ? 'view' : k.classList.contains('vtbl') ? 'table' : (k.classList.contains('viz') || k.classList.contains('vpw') || k.classList.contains('vdn')) ? 'chart' : k.tagName + '.' + k.className;
  const kids = [...app.children];
  const count = new Map();
  const slots = kids.map((k) => { const kind = kindOf(k); const n = count.get(kind) ?? 0; count.set(kind, n + 1); return kind + n; });
  const changed = [];
  // A slot no longer on the page is forgotten: one that gives way to a block and comes back is a new slot.
  for (const s of [...w.first.keys()]) if (!slots.includes(s)) w.first.delete(s);
  slots.forEach((s, i) => { const f = w.first.get(s); if (f && f !== kids[i]) changed.push(s); w.first.set(s, kids[i]); });
  for (const k of kids) if (k.matches("[data-markdown='root']")) { w.roots.add(k); if (!k.classList.contains('plain')) w.seen.add(k); }
  const gone = w.removed.filter((n) => !n.isConnected).map((n) => kindOf(n));
  w.removed = [];
  const made = window.__made ?? [];
  // Each markdown root's words and the words fading in under it, with no white space (a fade skips it). A code
  // block's header, its line numbers and the caret are never faded (@pierre/words' passive text), so they are left out.
  const bare = (t) => t.replace(/\\s+/g, '');
  const passive = '[data-markdown="code-header"], [data-markdown="line-numbers"], [data-markdown="caret"]';
  // A root's words, and where in them (counted without white space) the first fading word is: -1 when none fades.
  const read = (root) => {
    let text = '', at = -1;
    const tw = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let n = tw.nextNode(); n; n = tw.nextNode()) {
      if (n.parentElement?.closest(passive)) continue;
      if (at < 0 && n.parentElement?.closest("[data-animated='true']") && bare(n.data)) at = text.length;
      text += bare(n.data);
    }
    return { text, at };
  };
  const roots = kids.map((k, i) => k.matches("[data-markdown='root']") && { slot: slots[i], ...read(k), fading: bare([...k.querySelectorAll("[data-animated='true']")].map((s) => s.textContent).join('')) }).filter(Boolean);
  return {
    slots,
    changed,
    gone,
    plain: kids.filter((k) => k.matches("[data-markdown='root'].plain")).length,
    roots,
    made: kids.map((k) => made.filter((r) => r === k).length),
    renderers: made.length,
    everRoots: w.roots.size,
  };
})()`;

/** Streams every piece into the reply, then ends it. */
async function stream(page, pieces) {
  // The renderer is here before the first word, as it is once the app has started.
  await page.until(`!!window.__reply`);
  await page.run(`window.__reply.set('', true)`);
  await page.until(`!!document.querySelector("#app > [data-markdown='root']:not(.plain)")`);
  await page.run(WATCH);
  const steps = [];
  for (const [n, text] of pieces.entries()) {
    const s = await page.run(STEP(text, true));
    s.n = n;
    steps.push(s);
    // A token's pace: quick enough that fades overlap, as they do in a real stream.
    await new Promise((r) => setTimeout(r, 25));
  }
  const done = await page.run(STEP(FULL, false));
  done.n = "done";
  return { steps: [...steps, done], done, plain: await page.run(`window.__watch.plain`), expected: mdMade(["", ...pieces, FULL]) };
}

/** How many blocks the app draws itself (not markdown) a step has. */
const blocks = (s) => s.slots.filter((x) => !x.startsWith("md")).length;

/** The checks both tests share: in place, piece after piece. */
function inPlace({ steps, done, plain, expected }) {
  // No markdown root went back to plain text once it had been rendered.
  assert.deepEqual(plain, [], "a rendered root flashed back to plain text");
  for (const s of steps) assert.equal(s.plain, 0, `piece ${s.n}: a root shown as plain text`);
  let had = 0;
  for (const s of steps) {
    const now = blocks(s);
    if (now === had) {
      // A piece that closed no block: every slot is drawn by the element that drew it before, and nothing is gone.
      assert.deepEqual(s.changed, [], `piece ${s.n}: drawn again: ${JSON.stringify(s.changed)} of ${JSON.stringify(s.slots)}`);
      assert.deepEqual(s.gone, [], `piece ${s.n}: taken out: ${JSON.stringify(s.gone)}`);
    } else {
      // A block closed: the markdown that showed it open gives way to it, if nothing else was before it; no block
      // already drawn is ever made again.
      assert.ok(s.gone.length <= 1 && s.gone.every((g) => g === "md"), `piece ${s.n}: taken out as a block closed: ${JSON.stringify(s.gone)}`);
      assert.ok(s.changed.every((c) => c.startsWith("md")), `piece ${s.n}: a block drawn again: ${JSON.stringify(s.changed)}`);
    }
    had = now;
  }
  // The final shape: words, the chart, words, the table, the view, and the last words.
  assert.deepEqual(done.slots, ["md0", "chart0", "md1", "table0", "view0", "md2"], JSON.stringify(done.slots));
  // Renderers made in all, against the md slots the reply's own split makes over this stream: a remount anywhere,
  // even one drawn and gone between two looks, is one renderer too many. And every root seen had its own.
  assert.equal(done.renderers, expected, `${done.renderers} renderers made for ${expected} md slots`);
  assert.equal(done.everRoots, expected, `${done.everRoots} md roots seen for ${expected} md slots`);
  done.slots.forEach((k, i) => k.startsWith("md") && assert.equal(done.made[i], 1, `${k}: ${done.made[i]} renderers made`));
}

/** Pieces after which words that were there must have stopped fading: 20 pieces of at least 25 ms, a fade 180 ms. */
const SETTLED = 20;

/**
 * Only the newest words fade in: words a root already held SETTLED pieces ago never fade again. Drawn again (as the
 * whole message was, on every token), they would fade from the start. Timing makes this easier to pass, never
 * harder: the slower the pieces come, the longer ago the settled words arrived. (Not "fading is the end of the text":
 * the line a code block is still writing is patched in place without a fade, so fading words can sit just before it.)
 */
function fadesNewest(steps) {
  const history = new Map();
  let checked = 0;
  for (const s of steps) {
    for (const r of s.roots) {
      const h = history.get(r.slot) ?? [];
      h.push(r.text);
      history.set(r.slot, h);
      const old = h.length > SETTLED ? h[h.length - 1 - SETTLED] : null;
      // Only where the words grew from what they were (a root cut short as a block closes below it is left out).
      if (old === null || !old || !r.text.startsWith(old)) continue;
      checked++;
      assert.ok(r.at < 0 || r.at >= old.length, `piece ${s.n}, ${r.slot}: words from ${SETTLED} pieces ago fade again (at ${r.at} of ${old.length} settled: ${JSON.stringify(r.fading.slice(0, 60))})`);
    }
    // A slot gone from the page starts again if it comes back.
    for (const k of [...history.keys()]) if (!s.roots.some((r) => r.slot === k)) history.delete(k);
  }
  return checked;
}

for (const size of [14, 8]) {
  test(`a reply streamed ${size} characters at a time is patched in place: no remount, no plain flash, blocks kept, only new words fade`, async (t) => {
    const pieces = cut(size);
    assert.ok(pieces.length >= 20, `${pieces.length} pieces`);
    const page = await openPage();
    try {
      const run = await stream(page, pieces);
      inPlace(run);
      const checked = fadesNewest(run.steps);
      assert.ok(checked >= 20, `${checked} settled roots checked`);
      assert.ok(run.steps.some((s) => s.roots.some((r) => r.fading.length > 0)), "the newest words fade in");
      assert.ok(run.done.roots.every((r) => r.fading === ""), "nothing fades once the reply is whole");
      // At 8 a block's close arrives alone, so the markdown that showed it open gives way to it a piece before the
      // words after it come: the case where a slot leaves and comes back is really run.
      if (size === 8) assert.ok(run.steps.some((s) => s.gone.length > 0), "no markdown gave way to a block");
      t.diagnostic(`${pieces.length} pieces; ${run.expected} md slots, ${run.done.renderers} renderers; ${run.steps.filter((s) => s.gone.length).length} piece(s) where markdown gave way to a block`);
      assert.deepEqual(page.errors, []);
    } finally {
      await page.close();
    }
  });
}

test("under reduced motion nothing fades, and the reply is still patched in place", async () => {
  const page = await openPage({ reduced: true });
  try {
    const run = await stream(page, cut(8));
    inPlace(run);
    for (const s of run.steps) for (const r of s.roots) assert.equal(r.fading, "", `piece ${s.n}: fading under reduced motion`);
    assert.deepEqual(page.errors, []);
  } finally {
    await page.close();
  }
});

test("without moveBefore (Safari), older text joining above a reply leaves its view's frame as it is", async () => {
  // A reply read further back: its older page's words join its head (`takeOlder` in sync), holding blocks of the
  // same kinds as the ones already drawn. Were a drawn row to sort before one it followed, Solid, with no moveBefore,
  // would take it out and put it back; a view's frame taken out reloads, and the view closes, taking that load for
  // its page leaving ("This view tried to open another page").
  const view = (id, title) => "```html-view\n" + JSON.stringify({ id, title, html: `<p>${title}</p>`, height: 120 }) + "\n```";
  const chart = (title) => "```chart\n" + JSON.stringify({ ...CHART, title }) + "\n```";
  const later = `Then the tests.\n\n${chart("Runs")}\n\n${view("results", "Results")}\n\nAll green, and a few more words after the view.`;
  const earlier = `First the install.\n\n${chart("Installs")}\n\n${view("setup", "Setup")}\n\n`;
  const page = await openPage({ webkit: true });
  try {
    await page.until(`!!window.__reply`);
    assert.equal(await page.run(`typeof Element.prototype.moveBefore`), "undefined", "moveBefore is gone, as in Safari");
    for (let at = 12; at < later.length; at += 12) await page.run(`window.__reply.set(${JSON.stringify(later.slice(0, at))}, true)`);
    await page.run(`window.__reply.set(${JSON.stringify(later)}, false)`);
    const FRAME = `document.querySelector("#app > figure.vhv[aria-label='Results'] iframe")`;
    await page.until(`!!${FRAME}`);
    // Its first load done, then every load after it counted: one would be the frame put back.
    await new Promise((r) => setTimeout(r, 800));
    await page.run(`(() => { const f = ${FRAME}; window.__frame = f; window.__fig = f.closest('figure'); window.__loads = 0; f.addEventListener('load', () => window.__loads++); return true; })()`);
    await page.run(`window.__reply.set(${JSON.stringify(earlier + later)}, false)`);
    await page.until(`!!document.querySelector("#app > figure.vhv[aria-label='Setup'] iframe")`);
    await new Promise((r) => setTimeout(r, 1200));
    const after = await page.run(`(() => {
      const f = ${FRAME};
      return {
        same: f === window.__frame,
        figure: window.__fig === document.querySelector("#app > figure.vhv[aria-label='Results']"),
        connected: window.__frame.isConnected,
        loads: window.__loads,
        closed: !!window.__fig.querySelector('.vgo'),
        order: [...document.getElementById('app').children].map((k) => k.getAttribute('aria-label') ?? (k.matches("[data-markdown='root']") ? 'md' : k.tagName)),
      };
    })()`);
    assert.deepEqual(
      { same: after.same, figure: after.figure, connected: after.connected, loads: after.loads, closed: after.closed },
      { same: true, figure: true, connected: true, loads: 0, closed: false },
      JSON.stringify(after),
    );
    assert.deepEqual(after.order, ["md", "Installs", "Setup", "md", "Runs", "Results", "md"], JSON.stringify(after.order));
    assert.deepEqual(page.errors, []);
  } finally {
    await page.close();
  }
});
