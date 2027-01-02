// [Pill PDF Engine · Phase 1] in a real headless Chrome: the Deliverable Surface built by Vite as the app builds it,
// under the app's own CSS, with the built-in PDF adapter, a host that stores what each save hands it, and the prebuilt
// `pill-pdf-wasm` loaded by its own worker. Checked by behaviour:
//
//   - reading a PDF never fetches the engine; Edit does, once;
//   - a box dragged, a stamp placed, a field filled, a signature drawn and placed, a blank page added and a redaction
//     boxed are each one step (Undo and Redo walk them) and draw at once; every edit saves itself (no Save), each save
//     on the revision the one before made (`expectHead`), the redaction never by itself; Apply redactions asks, then
//     stores ONE revision; that file, opened by the engine again, holds the marks, the value and two pages, and no
//     longer holds the redacted words;
//   - Compare of two revisions fills the stepper from the engine's diff;
//   - a crash of the PDF engine, or of Office's, leaves its stack in the page's console;
//   - with `PDF_SHOTS_DIR`, Layer 3 pictures: Desktop 1440x900 (mouse), iPad landscape 1376x1032, tablet portrait
//     834x1194 and phone 390x844 (finger: coarse, no hover) x Dark and Light, of reading, editing, the signature pad
//     and Pages.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { farPdf, rtlPdf, samplePdf } from "./pdf-fixtures.mjs";
import { PAGE_DRAWN } from "./pdf-page-drawn.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession, wordsSaid } from "./browser.mjs";
import { requestPath, sendFile } from "./static-files-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const WASM = resolve(SRC, "deliverables/pdf/wasm/pill_pdf_wasm_bg.wasm");
const GLUE = resolve(SRC, "deliverables/pdf/wasm/pill_pdf_wasm.js");

/** A finger's Chrome: `pointer: coarse` and no hover, as a tablet or a phone reports them. */
const COARSE_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

async function openChrome(url, flags = []) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), ...flags, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  const hear = wordsSaid(said, { consoleErrors: true });
  const requests = [];
  const logged = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    hear(m);
    // A worker's console reaches the page's own log, never its `Runtime.consoleAPICalled`.
    if (m.method === "Log.entryAdded") logged.push(m.params.entry.text);
    if (m.method === "Network.requestWillBeSent") requests.push(m.params.request.url);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  await send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }).catch(() => {});
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Log.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Network.enable", {}, sessionId);
  let viewport = { width: 1440, height: 900 };
  const size = async (width, height, touch = false) => {
    viewport = { width, height };
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: touch && width < 600 }, sessionId);
    await send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false }, sessionId);
  };
  await size(1440, 900);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 20_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const mouse = (type, x, y, extra = {}) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", ...extra }, sessionId);
  const drag = async (points) => {
    const [first, ...rest] = points;
    await mouse("mouseMoved", first.x, first.y, { button: "none" });
    await mouse("mousePressed", first.x, first.y, { buttons: 1, clickCount: 1 });
    for (const p of rest) await mouse("mouseMoved", p.x, p.y, { buttons: 1 });
    const last = rest.at(-1) ?? first;
    await mouse("mouseReleased", last.x, last.y, { buttons: 0, clickCount: 1 });
  };
  const click = (p) => drag([p]);
  const key = async (k, modifiers = 0) => {
    await send("Input.dispatchKeyEvent", { type: "keyDown", key: k, modifiers }, sessionId);
    await send("Input.dispatchKeyEvent", { type: "keyUp", key: k, modifiers }, sessionId);
  };
  const type = (text) => send("Input.insertText", { text }, sessionId);
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: viewport.width, height: viewport.height, scale: 1 } }, sessionId);
    writeFileSync(path, Buffer.from(g.data, "base64"));
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, drag, click, key, type, shot, size, close, said, logged, requests };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
import { PdfEngineClient } from ${J(resolve(SRC, "deliverables/pdf/pdfClient.ts"))};
import { OfficeWasmClient } from ${J(resolve(SRC, "deliverables/office/wasmClient.ts"))};
import { mayStart } from ${J(resolve(SRC, "shell/swipeBack.ts"))};
import { holdLocalRange } from ${J(resolve(SRC, "deliverables/localBytes.ts"))};
import { RelayRangeSource } from ${J(resolve(SRC, "files/relayRange.ts"))};
import sprite from ${J(`${resolve(SRC, "design/sprite.svg")}?raw`)};

const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_a" };

function mount(o: any) {
  const el = document.createElement("div");
  el.className = "t-shot";
  el.style.cssText = "position:fixed;inset:0;display:flex;justify-content:flex-end;background:var(--u-ground);color:var(--u-text)";
  if (o.thread) el.innerHTML = '<div style="flex:1;min-width:0;padding:24px;color:var(--u-text-2);font:var(--u-t-ui)">Thread · Supplier contract</div>';
  const host = document.createElement("div");
  host.style.cssText = "display:grid;min-width:0;height:100%;" + (o.width ? "width:" + o.width + "px;flex:none;border-left:1px solid var(--u-line);" : "flex:1;");
  el.append(host);
  document.body.append(el);
  const d = { id: "del_pdf", name: "Supplier contract.pdf", media_type: "application/pdf", source: { kind: "artifact", attachment: "att_p" }, scope: "owner", revision_count: 2, head_revision: "rev_2", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_2", deliverable: "del_pdf", seq: 2, state: "committed", parents: ["rev_1"], actor: AGENT, summary: "Drafted", created_at: 0, byte_size: 1000 };
  const r1 = { id: "rev_1", deliverable: "del_pdf", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "First draft", created_at: 0, byte_size: 900 };
  const log = { saved: [] as any[], mints: 0 };
  const [url, setUrl] = createSignal(o.url ?? "/f/contract.pdf");
  /** \`gate\`: every save waits to land until \`land()\`. */
  let land = () => {};
  const gate = o.gate ? new Promise<void>((r) => (land = r)) : null;
  const saveSink = {
    save: async (blob: Blob, info: any) => {
      const b = new Uint8Array(await blob.arrayBuffer());
      let s = "";
      for (let i = 0; i < b.length; i++) s += String.fromCharCode(b[i]);
      log.saved.push({ b64: btoa(s), info });
      // \`hold\`: a save that never lands (a line that dropped), so the journal keeps what was staged.
      if (o.hold) return new Promise<never>(() => {});
      const version = "rev_" + (2 + log.saved.length);
      await gate;
      // The hub's next read: the save's revision is the head now, at an address of its own.
      if (gate) setTimeout(() => (setDl({ ...dl(), head_revision: version }), setRev({ ...r, id: version, seq: 2 + log.saved.length, parents: [rev().id] }), setUrl("/f/" + version + ".pdf")), 0);
      return { version };
    },
  };
  // The records as signals: \`reread()\` is the hub reading them again (new objects, the same ids and addresses).
  const [dl, setDl] = createSignal<any>(d);
  const [rev, setRev] = createSignal<any>(r);
  const [cmp, setCmp] = createSignal<any>(o.compare ? { revision: r1, fileUrl: o.before ?? "/f/before.pdf" } : null);
  const reread = (only?: string) => {
    if (!only || only === "dl") setDl({ ...dl() });
    if (!only || only === "rev") setRev({ ...rev() });
    const c = cmp();
    if (c && (!only || only === "cmp")) setCmp({ revision: { ...c.revision }, fileUrl: c.fileUrl });
  };
  /** Compare's older side set anew: another address, another revision (\`id\`), or none (Compare left). */
  const setBefore = (next: { fileUrl?: string; id?: string } | null) => {
    const c = cmp();
    if (!next || !c) return void setCmp(next && c);
    setCmp({ revision: next.id ? { ...r1, id: next.id, seq: 0, summary: "Older still" } : { ...c.revision }, fileUrl: next.fileUrl ?? c.fileUrl });
  };
  /** \`remint\`: the host mints the file's address again, each asked for waiting till \`mint(next)\` gives it. */
  let mint = (_next: string) => {};
  const remint = () => {
    log.mints++;
    return new Promise<string>((r) => (mint = (next) => (setUrl(next), r(next))));
  };
  const dispose = render(
    () => (
      <DeliverableSurface
        remintFileUrl={o.remint ? remint : undefined}
        deliverable={dl()}
        revision={rev()}
        fileUrl={url()}
        placement={o.placement}
        theme={o.theme}
        me={ME}
        notes={[]}
        sendCommand={async () => ({})}
        adapter={pdfAdapter as any}
        saveSink={saveSink}
        confirmDiscard={() => true}
        compare={cmp()}
        canCompare={!!o.compare}
        onPlacementChange={() => {}}
        onClose={() => {}}
        notesOpen={false}
        authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      />
    ),
    host,
  );
  /** The same revision at another address: read by range over pill.link from now on. */
  const toRelay = async () => {
    const bytes = new Uint8Array(await (await fetch("/f/contract.pdf")).arrayBuffer());
    const range = new RelayRangeSource(async (from: number, n: number) => ({ bytes: bytes.slice(from, from + n), size: bytes.length }));
    setUrl(holdLocalRange(range, () => range.close()));
  };
  return { el, log, reread, setBefore, toRelay, land: () => land(), mint: (next: string) => mint(next), move: (to: string) => setUrl(to), url, dispose: () => (dispose(), el.remove()) };
}

// The app's icons, in the page as main.tsx puts them: the surface's tools and the PDF's own row are drawn, not blank.
document.body.insertAdjacentHTML("afterbegin", sprite);

(window as any).__t = { mount, mayStart, PdfEngineClient, OfficeWasmClient };
(window as any).__ready = true;
`;

const HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  window.__q = (sel) => document.querySelector(sel);
  window.__btn = (label) => [...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && (b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label));
  window.__box = (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r ? { x: r.left, y: r.top, w: r.width, h: r.height } : null; };
  window.__staged = () => { const u = window.__btn("Undo"); return u ? !u.disabled : false; };
  // The first page drawn: shown, laid out by a render, and painted with its paper and its words (\`pdf-page-drawn.mjs\`).
  window.__pageDrawn = () => (${PAGE_DRAWN})(document);
  // The page's dark pixels (any channel under 200, opaque): its words. Read through a copy at the canvas's own size,
  // never through pdf.js's own context.
  window.__ink = () => {
    const c = document.querySelector(".dla-pdf-canvas");
    if (!c || !c.width || !c.height) return 0;
    const t = document.createElement("canvas");
    t.width = c.width;
    t.height = c.height;
    const x = t.getContext("2d", { willReadFrequently: true });
    x.drawImage(c, 0, 0);
    const d = x.getImageData(0, 0, t.width, t.height).data;
    let dark = 0;
    for (let i = 0; i < d.length; i += 4) if (d[i + 3] === 255 && Math.min(d[i], d[i + 1], d[i + 2]) < 200) dark++;
    return dark;
  };
  // The first page's canvas and the view's width, as measured now: a fit that keeps refitting moves these.
  window.__fit = () => {
    const c = document.querySelector(".dla-pdf-canvas");
    const v = document.querySelector(".dla-pdf-view");
    return c && v ? [c.width, c.height, c.style.width, c.style.height, v.clientWidth].join(" ") : null;
  };
  // What the page asks of pdf.js's worker, at its port: \`holdOutline\` keeps every read of a file's bookmarks till
  // \`letOutline()\`, and \`spoil\` blanks the bytes of every document opened, so that none of them opens.
  window.__ask = { holdOutline: false, held: [], spoil: false, spoilt: 0 };
  {
    const post = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function (m, ...rest) {
      if (m?.action === "GetOutline" && window.__ask.holdOutline) return void window.__ask.held.push(() => post.call(this, m, ...rest));
      if (m?.action === "GetDocRequest" && window.__ask.spoil && m.data?.data) m.data.data.fill(0), window.__ask.spoilt++;
      return post.call(this, m, ...rest);
    };
    window.__ask.letOutline = () => { window.__ask.holdOutline = false; for (const go of window.__ask.held.splice(0)) go(); };
  }
  true;
`;

const BEFORE = samplePdf({ words: "Invoice 2026 net 30 total due" });
/** An older side with no form field: its diff against AFTER holds more than one change, for the stepper to walk. */
const OLDER = samplePdf({ words: "Invoice 2026 net 30 total due", field: false });
/** GETs of each file address the page made, and the addresses answering 404 from now on (a ticket that ran out). */
const SERVED = new Map();
const GONE = new Set();
const AFTER = samplePdf({ words: "Invoice 2026 SECRET-42 total due" });
/** One bookmark, and no mark of its own: what its rail has to show is its outline alone. */
const MARKED = samplePdf({ field: false, bookmark: "Totals" });
/** Three pages, for a page to be kept. */
const THREE = rtlPdf();
/** Read by range, its second page's words in a part of their own; `WHOLE`: the GETs of each address for all of it. */
const FAR = farPdf();
const WHOLE = new Map();
/**
 * `/f/slow.pdf`: the view's own read (by `Range`) begins and stops there, till `land` sends the rest or `fail` breaks
 * it off. Edit's whole read is answered at once, or kept too (`holdWhole`) till `whole` is called.
 */
const slow = {
  file: AFTER,
  base: null,
  holdWhole: false,
  whole: null,
  // (Settled too when the view let go of the read: its connection closes, and nothing more is sent.)
  land: () =>
    new Promise((r) => {
      if (slow.base.destroyed) return r();
      slow.base.once("close", r);
      slow.base.end(Buffer.from(slow.file.subarray(100)), r);
    }),
  fail: () => slow.base.destroy(),
  reset: () => {
    slow.base?.destroy();
    Object.assign(slow, { file: AFTER, base: null, holdWhole: false, whole: null });
  },
  answer(req, res) {
    res.writeHead(200, { "content-type": "application/pdf", "content-length": slow.file.length, "cache-control": "no-store" });
    if (req.headers.range) {
      slow.base = res;
      return void res.write(Buffer.from(slow.file.subarray(0, 100)));
    }
    const whole = () => res.end(Buffer.from(slow.file));
    if (slow.holdWhole) slow.whole = whole;
    else whole();
  },
};

async function harness(flags = []) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".pdfe-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-pdfe-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0;background:var(--u-ground)"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    server = createServer((req, res) => {
      const path = requestPath(req, res);
      if (path === null) return;
      if (path.startsWith("/f/")) SERVED.set(path, (SERVED.get(path) ?? 0) + 1);
      if (!req.headers.range) WHOLE.set(path, (WHOLE.get(path) ?? 0) + 1);
      if (GONE.has(path)) return void res.writeHead(404).end();
      if (path.startsWith("/f/far-")) {
        const m = /^bytes=(\d+)-(\d+)$/.exec(req.headers.range ?? "");
        const [from, to] = m ? [Number(m[1]), Math.min(Number(m[2]), FAR.length - 1)] : [0, FAR.length - 1];
        res.writeHead(m ? 206 : 200, { "content-type": "application/pdf", "content-length": to - from + 1, "cache-control": "no-store", ...(m ? { "content-range": `bytes ${from}-${to}/${FAR.length}` } : {}) });
        return void res.end(Buffer.from(FAR.subarray(from, to + 1)));
      }
      const file = path.startsWith("/f/marked-") ? MARKED : path === "/f/three.pdf" ? THREE : null;
      if (file) return void res.writeHead(200, { "content-type": "application/pdf", "content-length": file.length }).end(Buffer.from(file));
      if (path === "/f/slow.pdf") return void slow.answer(req, res);
      if (path === "/f/older.pdf") return void res.writeHead(200, { "content-type": "application/pdf", "content-length": OLDER.length }).end(Buffer.from(OLDER));
      if (path === "/f/contract.pdf") return void res.writeHead(200, { "content-type": "application/pdf", "content-length": AFTER.length }).end(Buffer.from(AFTER));
      if (path === "/f/before.pdf") return void res.writeHead(200, { "content-type": "application/pdf", "content-length": BEFORE.length }).end(Buffer.from(BEFORE));
      sendFile(res, outDir, path);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`, flags);
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close, url: `http://127.0.0.1:${server.address().port}/` };
}

/** The PDF engine's own files (never pdf.js's viewing worker, `pdf.worker.min-*`). */
const engineFetched = (page) => page.requests.some((u) => /pill_pdf_wasm|\/pdf\.worker-[^/]*\.js/.test(u));

/** The page's own box, and a point in it as a fraction of its size (Fit width on 1440px draws it ~1800px tall: points stay in the top third, on screen). */
async function pagePoint(page, fx, fy) {
  const b = await page.run(`window.__box(".dla-pdf-page")`);
  return { x: Math.round(b.x + b.w * fx), y: Math.round(b.y + b.h * fy) };
}

async function chooseTool(page, group, tool) {
  await page.run(`window.__btn(${J(group)}).click()`);
  if (tool) await page.until(`!!window.__btn(${J(tool)})`).then(() => page.run(`window.__btn(${J(tool)}).click()`));
}

const HAVE_ENGINE = existsSync(WASM);

describe("PDF editor in Chrome", { skip: (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "the prebuilt engine is not in the tree") }, () => {
  let h;
  before(async () => {
    h = await harness();
  });
  after(async () => {
    await h?.close();
  });

  test("reading never fetches the engine; Edit loads it, every edit is one step and saves itself; Apply redactions stores them", async () => {
    const { page } = h;
    await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "dark" }); true`);
    await page.until("window.__pageDrawn()");
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(engineFetched(page), false, "reading a PDF never fetches the PDF engine");

    await page.until(`!!document.querySelector(".pdfe-toggle")`);
    await page.run(`document.querySelector(".pdfe-toggle").click()`);
    await page.until(`!!document.querySelector(".pdfe-bar")`, 30_000);
    assert.equal(engineFetched(page), true, "Edit fetches the engine");

    // A box.
    await chooseTool(page, "Draw", "Box");
    await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.45, 0.28)]);
    await page.until(`window.__staged()`);

    // A stamp.
    await chooseTool(page, "Stamp");
    await page.run(`window.__btn("Approved").click()`);
    await page.click(await pagePoint(page, 0.7, 0.3));
    await page.until(`!window.__q(".pdfe-bar[data-busy]")`);

    // A field filled.
    await chooseTool(page, "Fill form");
    await page.until(`!!document.querySelector(".pdfe-field")`);
    await page.run(`(() => { const f = document.querySelector(".pdfe-field"); f.focus(); f.value = "Ada Lovelace"; f.dispatchEvent(new Event("input", { bubbles: true })); f.blur(); return true; })()`);
    await page.until(`!window.__q(".pdfe-bar[data-busy]")`);

    // A signature drawn on the pad and placed.
    await chooseTool(page, "Sign");
    await page.until(`!!document.querySelector(".pdfe-pad")`);
    const pad = await page.run(`window.__box(".pdfe-pad")`);
    await page.drag([
      { x: pad.x + 40, y: pad.y + 120 },
      { x: pad.x + 90, y: pad.y + 60 },
      { x: pad.x + 140, y: pad.y + 130 },
      { x: pad.x + 200, y: pad.y + 70 },
    ]);
    await page.run(`window.__btn("Use signature").click()`);
    await page.until(`!document.querySelector(".pdfe-pad")`);
    await page.drag([await pagePoint(page, 0.15, 0.32), await pagePoint(page, 0.4, 0.36)]);
    await page.until(`!window.__q(".pdfe-bar[data-busy]")`);

    // Undo and Redo walk the steps.
    await page.run(`window.__btn("Undo").click()`);
    await page.until(`(() => { const r = window.__btn("Redo"); return r && !r.disabled; })()`);
    await page.run(`window.__btn("Redo").click()`);
    await page.until(`(() => { const r = window.__btn("Redo"); return r && r.disabled; })()`);

    // A blank page from Pages.
    await page.run(`window.__btn("Pages").click()`);
    await page.until(`!!window.__btn("Add a blank page after page 1")`);
    await page.run(`window.__btn("Add a blank page after page 1").click()`);
    await page.until(`(document.querySelector(".dla-pdf .dla-readout")?.textContent ?? "").includes("of 2")`, 30_000);
    await page.run(`window.__btn("Close pages").click()`);
    await page.run(`window.__btn("Go to page 1") ? window.__btn("Go to page 1").click() : true`);

    // Every edit saved itself meanwhile (no Save anywhere), each on the revision the last one made, the editor still on.
    // Settled: no save landed over a whole autosave's wait and more.
    let autosaved = -1;
    for (let i = 0; i < 20; i++) {
      const n = await page.run(`window.__m.log.saved.length`);
      if (n === autosaved && n >= 1) break;
      autosaved = n;
      await new Promise((r) => setTimeout(r, 1500));
    }
    assert.ok(autosaved >= 1, "the edits saved themselves");
    assert.equal(await page.run(`!!window.__btn("Save")`), false, "no Save tool");
    assert.equal(await page.run(`!!window.__btn("Discard edits")`), false, "no Discard edits in the editing bar");
    assert.equal(await page.run(`document.querySelector(".pdfe-toggle").getAttribute("aria-pressed")`), "true", "a save never leaves Edit");
    assert.equal(await page.run(`(() => { const u = window.__btn("Undo"); return !!u && !u.disabled; })()`), true, "Undo stays live after a save");

    // A redaction box: red until applied, and never stored by an autosave.
    await chooseTool(page, "Redact");
    await page.drag([await pagePoint(page, 0.08, 0.08), await pagePoint(page, 0.5, 0.11), await pagePoint(page, 0.92, 0.13)]);
    await page.until(`!!document.querySelector(".pdfe-live .pdfe-redact")`);
    await new Promise((r) => setTimeout(r, 1500));
    assert.equal(await page.run(`window.__m.log.saved.length`), autosaved, "a staged redaction alone is never saved by itself");
    // Step 4 P2-3 (#43660): staged redactions are never saved by themselves, so leaving the page asks while they wait.
    await page.until(`(() => { const e = new Event("beforeunload", { cancelable: true }); dispatchEvent(e); return e.defaultPrevented; })()`, 4_000);
    // Step 4 P2-2: Apply redactions stays in reach, with its words and count, once another tool is chosen.
    await chooseTool(page, "Select");
    await page.until(`!!window.__btn("Apply redactions (1)") && window.__btn("Apply redactions (1)").querySelector(".pdfe-tool-word").getBoundingClientRect().width > 4`, 4_000);

    // Apply redactions (asked first; the host here says yes): one revision with everything, the redaction burned in.
    await page.until(`!!window.__btn("Apply redactions (1)")`);
    await page.run(`window.__btn("Apply redactions (1)").click()`);
    await page.until(`!window.__btn("Apply redactions (1)") && !document.querySelector(".pdfe-live .pdfe-redact")`, 30_000);
    const all = await page.run(`window.__m.log.saved.map((x) => x.info)`);
    assert.equal(all.length, autosaved + 1);
    all.forEach((info, i) => assert.equal(info.expectHead, `rev_${2 + i}`, `save ${i + 1} is made on the revision the one before made`));
    const saved = await page.run(`window.__m.log.saved.at(-1)`);
    assert.equal(saved.info.mediaType, "application/pdf");
    const bytes = new Uint8Array(Buffer.from(saved.b64, "base64"));

    const g = await import(pathToFileURL(GLUE).href);
    g.initSync({ module: readFileSync(WASM) });
    const i = g.inspect_pdf(bytes);
    assert.equal(i.page_count, 2);
    const kinds = i.annotations.map((a) => a.subtype);
    assert.ok(kinds.includes("Square"), JSON.stringify(kinds));
    assert.ok(kinds.filter((k) => k === "Stamp").length >= 2, `a stamp and a signature: ${JSON.stringify(kinds)}`);
    assert.equal(i.form_fields.find((f) => f.name === "name")?.value, "Ada Lovelace");
    assert.ok(!Buffer.from(bytes).toString("latin1").includes("SECRET-42"));
    assert.deepEqual(page.said.filter((s) => !/favicon|ResizeObserver/.test(s)), []);
    await page.run(`window.__m.dispose(); true`);
  });

  test("staged edits stay drawn when the same revision's address changes, and when their save lands after", async () => {
    const { page } = h;
    const readout = `(document.querySelector(".dla-pdf .dla-readout")?.textContent ?? "")`;
    const at = `({ of: ${readout}.match(/of \\d+/)?.[0] ?? null, notice: document.querySelector(".dla-notice-t")?.textContent ?? null, ink: window.__ink() > 0 })`;
    await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "light", gate: true }); true`);
    try {
      await page.until("window.__pageDrawn()");
      await page.until(`!!document.querySelector(".pdfe-toggle")`);
      await page.run(`document.querySelector(".pdfe-toggle").click()`);
      await page.until(`!!window.__btn("Add a blank page") && !window.__btn("Add a blank page").disabled`, 30_000);
      await page.run(`window.__btn("Add a blank page").click()`);
      await page.until(`${readout}.includes("of 2")`, 30_000);
      await page.run(`window.__btn("Previous page").click()`);
      await page.until(`window.__ink() > 0`);
      // The address the file is read from moves to pill.link, its save not landed yet.
      await page.run(`window.__m.toRelay().then(() => true)`);
      await page.until(`window.__m.url().startsWith("local:range-")`);
      await new Promise((r) => setTimeout(r, 1500));
      assert.deepEqual(await page.run(at), { of: "of 2", notice: null, ink: true }, "the edited document is still the one drawn");
      // The save lands, its revision taken in place: the document on screen still turns its pages.
      await page.until(`window.__m.log.saved.length === 1`);
      await page.run(`window.__m.land(); true`);
      await page.until(`window.__m.url() === "/f/rev_3.pdf"`);
      await page.run(`window.__btn("Next page").click()`);
      await page.until(`window.__ink() === 0`);
      await page.run(`window.__btn("Previous page").click()`);
      await page.until(`window.__ink() > 0`);
      assert.deepEqual(await page.run(at), { of: "of 2", notice: null, ink: true });
      assert.equal(SERVED.get("/f/rev_3.pdf") ?? 0, 0, "its own save is never read again");
    } finally {
      await page.run(`window.__m.dispose(); true`);
    }
  });

  /** The view hears a sideways swipe and a pinch, and marks a press: on the element on screen now. */
  const heard = async (page, where) => {
    assert.equal(await page.run(`document.querySelectorAll(".dla-pdf-view[data-pinch-zoom]").length`), 1, `${where}: a pinch is listened for`);
    const marked = await page.run(`(() => {
      const v = document.querySelector(".dla-pdf-view");
      v.removeAttribute("data-by-pointer");
      v.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 2 }));
      return v.hasAttribute("data-by-pointer");
    })()`);
    assert.equal(marked, true, `${where}: a press in the view marks it`);
    const pageNow = `document.querySelector(".dla-pageno input")?.value ?? null`;
    const was = Number(await page.run(pageNow));
    assert.ok(was >= 1, `${where}: the page field says the page (${was})`);
    // Never cancelled is never heard: a page swipe's every wheel is the view's own.
    assert.equal(await page.run(`!document.querySelector(".dla-pdf-view").dispatchEvent(new WheelEvent("wheel", { deltaX: 90, deltaY: 0, bubbles: true, cancelable: true }))`), true, `${where}: a sideways swipe is the view's`);
    await page.until(`${pageNow} === "${was + 1}"`);
  };

  test("a notice that clears gives the page back its swipe, its pinch and its press", async () => {
    const { page } = h;
    await page.run(`(sessionStorage.clear(), true)`);
    GONE.add("/f/gone.pdf");
    await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "light", url: "/f/three.pdf" }); true`);
    try {
      await page.until("window.__pageDrawn()", 30_000);
      await heard(page, "first opened");
      await page.run(`window.__m.move("/f/gone.pdf"); true`);
      await page.until(`!!document.querySelector(".dla-notice-t") && !document.querySelector(".dla-pdf-view")`);
      await page.run(`window.__m.move("/f/three.pdf"); true`);
      await page.until("window.__pageDrawn()", 30_000);
      await heard(page, "opened again after the notice");
      // A view whose first open failed, before there was anything to listen on.
      await page.run(`(window.__m.dispose(), window.__m = window.__t.mount({ placement: "fullpage", theme: "light", url: "/f/gone.pdf" }), true)`);
      await page.until(`!!document.querySelector(".dla-notice-t")`);
      await page.run(`window.__m.move("/f/three.pdf"); true`);
      await page.until("window.__pageDrawn()", 30_000);
      await heard(page, "opened after a first failure");
    } finally {
      GONE.delete("/f/gone.pdf");
      await page.run(`window.__m.dispose(); true`);
    }
  });

  for (const first of ["the page", "Edit"])
    test(`a ticket that ran out under the page and Edit both, ${first} finding it first: one fresh address serves both`, async () => {
      const { page } = h;
      const [old, fresh] = first === "Edit" ? ["/f/far-1.pdf", "/f/far-2.pdf"] : ["/f/far-3.pdf", "/f/far-4.pdf"];
      await page.run(`(sessionStorage.clear(), true)`);
      await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "light", remint: true, url: ${J(old)} }); true`);
      const until = async (what, ready) => {
        for (const end = Date.now() + 20_000; !ready(); await new Promise((r) => setTimeout(r, 20))) assert.ok(Date.now() < end, `in time: ${what}`);
      };
      try {
        await page.until("window.__pageDrawn()", 30_000);
        await page.until(`!!document.querySelector(".pdfe-toggle")`);
        // The ticket runs out: nothing more is read from it.
        GONE.add(old);
        const turn = async () => {
          const was = SERVED.get(old);
          await page.run(`window.__btn("Next page").click()`);
          await until("the second page's part is refused", () => SERVED.get(old) > was);
        };
        const edit = async () => {
          await page.run(`document.querySelector(".pdfe-toggle").click()`);
          await until("Edit's whole read is refused", () => WHOLE.get(old) >= 1);
        };
        for (const ask of first === "Edit" ? [edit, turn] : [turn, edit]) {
          await ask();
          await page.until(`window.__m.log.mints === 1`);
        }
        await new Promise((r) => setTimeout(r, 300));
        assert.equal(await page.run(`!!document.querySelector(".dla-lost")`), false, "the page's part waits on the address being minted, never said to be lost");
        await page.run(`window.__m.mint(${J(fresh)}); true`);
        await page.until(`!!window.__btn("Add a blank page") && !window.__btn("Add a blank page").disabled`, 30_000);
        await page.until(`window.__ink() > 0`, 30_000);
        assert.deepEqual(await page.run(`({ mints: window.__m.log.mints, lost: !!document.querySelector(".dla-lost"), notice: document.querySelector(".dla-notice-t")?.textContent ?? null, page: document.querySelector(".dla-pageno input")?.value ?? null })`), { mints: 1, lost: false, notice: null, page: "2" });
        assert.equal(WHOLE.get(fresh), 1, "the whole file read once from the fresh address");
      } finally {
        GONE.delete(old);
        await page.run(`window.__m.dispose(); true`);
      }
    });

  for (const idled of [true, false])
    test(`an address the page minted after a pause, ${idled ? "run out in the next pause: Edit mints again too, and opens" : "refused at once: Edit never mints it again"}`, async () => {
      const { page } = h;
      const [first, second, third] = idled ? ["/f/far-5.pdf", "/f/far-6.pdf", "/f/far-7.pdf"] : ["/f/far-8.pdf", "/f/far-9.pdf", null];
      /** The page's clock moved on, past the hub's two idle minutes, and the ticket run out. */
      const pause = async (old) => {
        await page.run(`(window.__ahead = (window.__ahead ?? 0) + 130_000, true)`);
        GONE.add(old);
      };
      await page.run(`(sessionStorage.clear(), window.__ahead = 0, window.__now = Date.now, Date.now = () => window.__now.call(Date) + window.__ahead, true)`);
      await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "light", remint: true, url: ${J(first)} }); true`);
      try {
        await page.until("window.__pageDrawn()", 30_000);
        await page.until(`!!document.querySelector(".pdfe-toggle")`);
        await pause(first);
        await page.run(`window.__btn("Next page").click()`);
        await page.until(`window.__m.log.mints === 1`);
        await page.run(`window.__m.mint(${J(second)}); true`);
        await page.until(`document.querySelector(".dla-pageno input")?.value === "2" && window.__pageDrawn() && window.__ink() > 0`, 30_000);
        // The page has read all it wants: the next one refused is Edit.
        for (let was = -1; was !== SERVED.get(second); await new Promise((r) => setTimeout(r, 300))) was = SERVED.get(second);
        assert.ok(SERVED.get(second) >= 1, "the page read on from the fresh address");
        assert.equal(WHOLE.get(second) ?? 0, 0, "nothing has read the file whole yet");
        if (idled) await pause(second);
        else GONE.add(second);
        await page.run(`document.querySelector(".pdfe-toggle").click()`);
        if (!idled) {
          for (const end = Date.now() + 20_000; !WHOLE.get(second); await new Promise((r) => setTimeout(r, 20))) assert.ok(Date.now() < end, "in time: Edit's whole read is refused");
          await new Promise((r) => setTimeout(r, 500));
          assert.equal(await page.run(`window.__m.log.mints`), 1, "one refused as soon as it was minted is not minted again");
          return;
        }
        await page.until(`window.__m.log.mints === 2`);
        assert.equal(WHOLE.get(second), 1, "Edit's whole read is the one refused");
        await page.run(`window.__m.mint(${J(third)}); true`);
        await page.until(`!!window.__btn("Add a blank page") && !window.__btn("Add a blank page").disabled`, 30_000);
        await page.until(`window.__ink() > 0`, 30_000);
        assert.deepEqual(await page.run(`({ mints: window.__m.log.mints, lost: !!document.querySelector(".dla-lost"), notice: document.querySelector(".dla-notice-t")?.textContent ?? null, page: document.querySelector(".dla-pageno input")?.value ?? null })`), { mints: 2, lost: false, notice: null, page: "2" });
      } finally {
        GONE.delete(first);
        GONE.delete(second);
        await page.run(`(window.__m.dispose(), Date.now = window.__now, true)`);
      }
    });

  test("a save that lands before its edit is drawn leaves the document on screen open, on its page", async () => {
    const { page } = h;
    await page.run(`(sessionStorage.clear(), true)`);
    await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "light", gate: true, url: "/f/three.pdf" }); true`);
    const pageNow = `document.querySelector(".dla-pageno input")?.value ?? null`;
    const was = SERVED.get("/f/rev_3.pdf") ?? 0;
    try {
      await page.until("window.__pageDrawn()", 30_000);
      await page.until(`!!document.querySelector(".pdfe-toggle")`);
      await page.run(`document.querySelector(".pdfe-toggle").click()`);
      await page.until(`!!window.__btn("Add a blank page") && !window.__btn("Add a blank page").disabled`, 30_000);
      // The edit's own bytes open no document: it is staged and saved, never drawn.
      await page.run(`(window.__ask.spoil = true, window.__btn("Add a blank page").click(), true)`);
      await page.until(`window.__ask.spoilt > 0 && document.body.textContent.includes("This edit couldn't be drawn")`);
      await page.until(`window.__m.log.saved.length === 1`);
      await page.until(`${pageNow} === "2"`);
      await page.run(`window.__m.land(); true`);
      await page.until(`window.__m.url() === "/f/rev_3.pdf"`);
      await new Promise((r) => setTimeout(r, 500));
      assert.equal(await page.run(pageNow), "2", "the page is kept");
      // The document on screen still gives its pages: one not drawn before.
      await page.run(`window.__btn("Next page").click()`);
      await page.until(`${pageNow} === "3"`);
      const words = `(document.querySelector(".dla-pdf .textLayer")?.textContent ?? "")`;
      await page.until(`${words}.includes("Signatures")`);
      assert.equal((SERVED.get("/f/rev_3.pdf") ?? 0) - was, 0, "its own save is never read again");
    } finally {
      await page.run(`(window.__ask.spoil = false, window.__m.dispose(), sessionStorage.clear(), true)`);
    }
  });

  describe("staged edits over a revision still opening", () => {
    const readout = `(document.querySelector(".dla-pdf .dla-readout")?.textContent ?? "")`;
    const at = `({ of: ${readout}.match(/of \\d+/)?.[0] ?? null, notice: document.querySelector(".dla-notice-t")?.textContent ?? null, ink: window.__ink() > 0 })`;
    const DRAWN = { of: "of 2", notice: null, ink: true };
    const served = async (what, ready) => {
      for (const end = Date.now() + 20_000; !ready(); ) {
        assert.ok(Date.now() < end, `in time: ${what}`);
        await new Promise((r) => setTimeout(r, 20));
      }
    };
    /** Edit turned on once the view's own read has begun: bytes Edit read first would open the view too. */
    const edit = async (page, url) => {
      await page.until(`!!document.querySelector(".pdfe-toggle")`);
      if (url === "/f/slow.pdf") await served("the view's read", () => slow.base);
      await page.run(`document.querySelector(".pdfe-toggle").click()`);
    };
    /** Edit on (its save never lands), a blank page added and drawn, and the first page shown again. */
    const addPage = async (page, url) => {
      await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "light", hold: true, url: ${J(url)} }); true`);
      await edit(page, url);
      await page.until(`!!window.__btn("Add a blank page") && !window.__btn("Add a blank page").disabled`, 30_000);
      await page.run(`window.__btn("Add a blank page").click()`);
      await page.until(`${readout}.includes("of 2")`, 30_000);
      await page.run(`window.__btn("Previous page").click()`);
      await page.until(`window.__ink() > 0`);
    };
    /** The edited document still turns its pages. */
    const turns = async (page) => {
      await page.run(`window.__btn("Next page").click()`);
      await page.until(`window.__ink() === 0`);
      await page.run(`window.__btn("Previous page").click()`);
      await page.until(`window.__ink() > 0`);
      assert.deepEqual(await page.run(at), DRAWN);
    };
    const clean = async (page) => {
      await page.run(`(window.__m.dispose(), sessionStorage.clear(), true)`);
      slow.reset();
    };

    for (const [what, end] of [
      ["opens", () => slow.land()],
      ["fails to open", () => slow.fail()],
    ])
      test(`the revision ${what} after an edit was drawn: the edit stays on screen, with no notice over it`, async () => {
        const { page } = h;
        await page.run(`(sessionStorage.clear(), true)`);
        try {
          await addPage(page, "/f/slow.pdf");
          assert.ok(slow.base && !slow.base.writableEnded, "the revision is still being read");
          await end();
          await new Promise((r) => setTimeout(r, 1500));
          assert.deepEqual(await page.run(at), DRAWN);
          await turns(page);
        } finally {
          await clean(page);
        }
      });

    test("the revision failed to open before its edit was drawn: the page takes the notice's place", async () => {
      const { page } = h;
      await page.run(`(sessionStorage.clear(), true)`);
      try {
        // An edit whose save never landed: kept in the journal, and staged again as Edit is next turned on.
        await addPage(page, "/f/contract.pdf");
        await page.until(`Object.values({ ...sessionStorage }).some((v) => v.includes("insert_blank"))`);
        await page.run(`window.__m.dispose(); true`);
        slow.holdWhole = true;
        await page.run(`window.__m = window.__t.mount({ placement: "fullpage", theme: "light", hold: true, url: "/f/slow.pdf" }); true`);
        await edit(page, "/f/slow.pdf");
        await served("Edit's read", () => slow.whole);
        slow.fail();
        await page.until(`document.querySelector(".dla-notice-t")?.textContent === "This PDF couldn’t be opened"`);
        slow.whole();
        await page.until(`${readout}.includes("of 2") && window.__ink() > 0`, 30_000);
        assert.deepEqual(await page.run(at), DRAWN);
        await turns(page);
        await heard(page, "the notice cleared by the edit drawn");
      } finally {
        await clean(page);
      }
    });

    for (const { what, url, before, after } of [
      { what: "its bookmarks still being read", url: "/f/marked-1.pdf", before: () => {}, after: (page) => page.run(`(window.__ask.letOutline(), true)`) },
      { what: "still opening", url: "/f/slow.pdf", before: () => (slow.file = MARKED), after: () => slow.land() },
    ])
      test(`the revision's address changes under an edit drawn, ${what}: its outline still comes`, async () => {
        const { page } = h;
        await page.run(`(sessionStorage.clear(), true)`);
        try {
          before();
          await page.run(`(window.__ask.holdOutline = ${url !== "/f/slow.pdf"}, true)`);
          await addPage(page, url);
          if (url !== "/f/slow.pdf") await page.until(`window.__ask.held.length === 1`);
          await page.run(`window.__m.move("/f/marked-2.pdf"); true`);
          await new Promise((r) => setTimeout(r, 500));
          await after(page);
          await new Promise((r) => setTimeout(r, 500));
          assert.deepEqual(await page.run(at), DRAWN, "the edit stays on screen");
          // The blank page taken back: the pages are the file's own again, and its outline is shown.
          await page.run(`window.__btn("Undo").click()`);
          await page.until(`${readout}.includes("of 1")`, 30_000);
          await page.until(`!!document.querySelector(".pdfe-rail-toggle")`);
          await page.run(`document.querySelector(".pdfe-rail-toggle").click()`);
          await page.until(`document.querySelector(".pdfe-outline-title")?.textContent === "Totals"`);
        } finally {
          await page.run(`(window.__ask.letOutline(), true)`);
          await clean(page);
        }
      });
  });

  test("Compare fills the stepper from the engine's diff", async () => {
    const { page } = h;
    await page.run(`window.__m = window.__t.mount({ placement: "compare", theme: "light", compare: true }); true`);
    await page.until(`(() => { const s = document.querySelector(".dlv-stepper"); return s && !/No differences/.test(s.textContent) && /Page/.test(s.textContent); })()`, 30_000);
    await page.run(`window.__m.dispose(); true`);
  });

  for (const { engine, client, method, error } of [
    { engine: "PDF", client: "PdfEngineClient", method: "inspect_pdf", error: /^PdfEngineCrashedError: The PDF editor stopped/ },
    { engine: "Office", client: "OfficeWasmClient", method: "inspect_document", error: /^WasmWorkerCrashedError: The Office engine stopped/ },
  ]) {
    test(`a crash of the ${engine} engine leaves its numbered frames in the console, and the next call works`, async () => {
      const { page } = h;
      // A document said to be 3 GB: more than the engine can ask for, so it traps making room for it.
      const said = await page.run(`(async () => {
        const c = (window.__c = new window.__t.${client}());
        return c.call(${J(method)}, [{ length: 3e9 }]).then(() => "answered", (e) => e.name + ": " + e.message);
      })()`);
      assert.match(said, error);
      const words = `The ${engine} engine stopped`;
      for (const end = Date.now() + 5_000; !page.logged.some((t) => t.includes(words)) && Date.now() < end; ) await new Promise((r) => setTimeout(r, 50));
      const logs = page.logged.filter((t) => t.includes(words));
      assert.equal(logs.length, 1, J(page.logged));
      assert.match(logs[0], /wasm-function\[\d+\]:0x[0-9a-f]+/);
      assert.match(await page.run(`window.__c.engineVersion()`), /^\d+\.\d+/);
      await page.run(`window.__c.destroy(); true`);
    });
  }

  test("a PDF opened beside a thread, and opened again, draws its words: its fit never swings on the scrollbar (#41781)", async () => {
    const { page } = h;
    // 640 wide by 900 tall: Fit width draws the page a little taller than the view, where a classic scrollbar coming in
    // narrowed the fit enough to fit again, the bar went, and each refit cancelled the draw after its white sheet.
    await page.size(1440, 900, false);
    const settled = async (name) => {
      await page.until("window.__pageDrawn()", 30_000);
      const seen = new Set();
      for (let i = 0; i < 7; i++) {
        seen.add(await page.run("window.__fit()"));
        await new Promise((r) => setTimeout(r, 50));
      }
      assert.equal(seen.size, 1, `${name}: the fit holds still over 300ms (${J([...seen])})`);
      assert.ok((await page.run("window.__ink()")) > 0, `${name}: the page's words are drawn`);
    };
    for (const d of [
      { name: "beside a thread", placement: "panel", width: 640, thread: true },
      { name: "full page, 640 wide", placement: "fullpage", width: 640, thread: false },
    ]) {
      await page.run(`(sessionStorage.clear(), true)`);
      const mount = `window.__m = window.__t.mount({ placement: ${J(d.placement)}, theme: "dark", width: ${d.width}, thread: ${d.thread} }); true`;
      await page.run(mount);
      await settled(`${d.name}, first open`);
      await page.run(`window.__m.dispose(); true`);
      await page.run(mount);
      await settled(`${d.name}, opened again`);
      await page.run(`window.__m.dispose(); true`);
    }
    // The guard itself, pinned after the live check (which proves the bug with it gone): a later change to the chrome's
    // height could move this case out of the band above and leave the live check passing with the gutter dropped.
    const css = readFileSync(resolve(SRC, "deliverables/adapters/adapters.css"), "utf8");
    assert.match(css, /\.dla-pdf-view\{[^}]*scrollbar-gutter:stable both-edges;/, "the PDF view keeps its scrollbar's room on both edges");
    assert.match(css, /\.dla-pdf\[data-placement="mobile"\] \.dla-pdf-view\{scrollbar-gutter:stable\}/, "a phone's PDF view keeps its scrollbar's room on the right alone (its page meets the Back edge)");
  });

  test("Edit keeps its place: no row for one pencil under a narrow bar, and the tool is where it was once pressed", async () => {
    const { page } = h;
    /** Which of the surface's regions holds a tool. */
    const regionOf = (find) => `(() => { const t = ${find}; return !t ? "nowhere" : t.closest(".dlv-bar") ? "bar" : t.closest(".dlv-tool-row") ? "row" : t.closest(".dlv-bottom") ? "bottom" : t.closest(".pdfe-bar") ? "editbar" : "elsewhere"; })()`;
    const toggleBox = `(() => { const r = document.querySelector(".pdfe-toggle").getBoundingClientRect(); return { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) }; })()`;
    const rowDrawn = `[...document.querySelectorAll(".dlv-tool-row")].some((r) => r.getClientRects().length > 0)`;
    const iconDrawn = `(() => { const u = document.querySelector(".pdfe-toggle svg use"); const id = (u?.getAttribute("href") ?? "").slice(1); return !!id && !!document.getElementById(id); })()`;
    /** The tray's send, where it is drawn (its words begin "Send updates" at every width), and whether it is what stands at a point. */
    const SEND = `[...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && /^Send updates/.test(b.textContent.replace(/\\s+/g, " ").trim()))`;
    const sendBox = `(() => { const b = ${SEND}; if (!b) return null; const r = b.getBoundingClientRect(); return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top) }; })()`;
    const sendAt = (x, y) => `(() => { const b = ${SEND}; const e = document.elementFromPoint(${x}, ${y}); return !!(b && e && (e === b || b.contains(e))); })()`;
    for (const d of [
      { name: "a wide surface", width: 1440, height: 900, placement: "fullpage", frame: 0, edit: "bar", tools: "bar" },
      // Under a narrow bar Undo and Redo lead the editor's own bar (Iter 1.5): no row stacks over it.
      { name: "beside a thread", width: 1440, height: 900, placement: "panel", frame: 640, edit: "bar", tools: "editbar" },
      { name: "a tablet upright", width: 834, height: 1194, placement: "fullpage", frame: 0, edit: "bar", tools: "editbar" },
      // A phone (Iter 1.5 P2-4): Edit in the top bar, read or edited; Undo and Redo lead the editor's bars at the foot.
      { name: "a phone", width: 390, height: 844, placement: "mobile", frame: 0, edit: "bar", tools: "bottom" },
    ]) {
      await page.size(d.width, d.height, false);
      // Nothing held from the surface before: staged edits are journalled (sessionStorage) and put back when Edit is
      // pressed, and what waits is said in a foot, which on a phone lifts the bottom bar and Edit with it.
      await page.run(`(sessionStorage.clear(), true)`);
      await page.run(`window.__m = window.__t.mount({ placement: ${J(d.placement)}, theme: "dark", width: ${d.frame}, thread: ${!!d.frame} }); true`);
      await page.until("window.__pageDrawn()", 30_000);
      await page.until(`!!document.querySelector(".pdfe-toggle")`);
      // The surface has measured itself: under 880px its tools take the row, and Edit keeps the bar.
      await new Promise((r) => setTimeout(r, 300));
      assert.ok((await page.run("window.__ink()")) > 0, `${d.name}: the page's words are drawn, settled`);
      assert.equal(await page.run(regionOf(`document.querySelector(".pdfe-toggle")`)), d.edit, `${d.name}: where Edit stands`);
      assert.equal(await page.run(iconDrawn), true, `${d.name}: Edit draws the sprite's glyph`);
      assert.equal(await page.run(rowDrawn), false, `${d.name}: a PDF that is only read draws no tool row`);
      // A phone's bottom bar fills from its start: Edit is its first tool, the end that never moves.
      if (d.edit === "bottom") assert.equal(await page.run(`!!document.querySelector(".dlv-bottom .dlv-tools")?.firstElementChild?.contains(document.querySelector(".pdfe-toggle"))`), true, `${d.name}: Edit is the bottom bar's first tool`);
      const rest = await page.run(toggleBox);
      await page.run(`document.querySelector(".pdfe-toggle").click()`);
      await page.until(`!!document.querySelector(".pdfe-bar")`, 30_000);
      await page.until(`document.querySelector(".pdfe-toggle").getAttribute("aria-pressed") === "true"`);
      assert.deepEqual(await page.run(toggleBox), rest, `${d.name}: pressed, Edit is where it was`);
      // An edit staged: Undo and Redo come to stand with the file's tools (no Save: it saves itself), and Edit has not
      // moved across.
      await chooseTool(page, "Draw", "Box");
      await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.45, 0.28)]);
      await page.until(`window.__staged()`);
      await page.until(`!window.__q(".pdfe-bar[data-busy]")`);
      assert.equal(await page.run(`!!window.__btn("Save")`), false, `${d.name}: no Save tool`);
      assert.equal(await page.run(regionOf(`window.__btn("Undo")`)), d.tools, `${d.name}: where Undo stands`);
      assert.equal(await page.run(rowDrawn), false, `${d.name}: editing stacks no tool row under the bar`);
      // Two bars at most over the page while editing: the view's own row steps aside, its page and zoom on the editor's;
      // a phone keeps the view row at the top, the editor's bars at its foot (Iter 1.5 P2-4).
      if (d.edit === "bar" && d.tools !== "bottom") assert.equal(await page.run(`!document.querySelector(".dla-tools") && !!document.querySelector(".pdfe-groups .pdfe-view [aria-label='Zoom in']")`), true, `${d.name}: page and zoom ride the editor's bar`);
      else assert.equal(await page.run(`!!document.querySelector(".dla-tools") && !!document.querySelector(".dlv-bottom .pdfe-bar")`), true, `${d.name}: the view row at the top, the editor's bars at the foot`);
      const staged = await page.run(toggleBox);
      assert.equal(staged.x, rest.x, `${d.name}: with Undo and Redo beside it, Edit has not moved across`);
      // What waits is said in a foot under a phone's bottom bar, which lifts the bar and Edit with it: nowhere else.
      if (d.edit === "bar") assert.equal(staged.y, rest.y, `${d.name}: nor down`);
      else {
        // The foot's Send updates stands at its end, Edit at the bar's start: never one over the other.
        const send = await page.run(sendBox);
        assert.ok(send, `${d.name}: the tray's Send updates is drawn once an edit waits`);
        assert.ok(send.left >= staged.x + staged.w, `${d.name}: Send updates is never in Edit's column (${J(send)}, Edit ${J(staged)})`);
      }
      await page.run(`window.__m.dispose(); true`);
    }

    // Review 2 #28628 note 1, as it happens: an edit left in the journal is put back as Edit is pressed, so the tray's
    // foot arrives under the bottom bar at that press. What then stands where Edit stood is never Send updates.
    await page.size(390, 844, false);
    await page.run(`(sessionStorage.clear(), true)`);
    // Its saves never land here (a line that dropped): what was staged stays in the journal.
    const open = async () => {
      await page.run(`window.__m = window.__t.mount({ placement: "mobile", theme: "dark", width: 0, thread: false, hold: true }); true`);
      await page.until("window.__pageDrawn()", 30_000);
      await page.until(`!!document.querySelector(".pdfe-toggle")`);
      await new Promise((r) => setTimeout(r, 300));
    };
    await open();
    await page.run(`document.querySelector(".pdfe-toggle").click()`);
    await page.until(`!!document.querySelector(".pdfe-bar")`, 30_000);
    await chooseTool(page, "Draw", "Box");
    await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.45, 0.28)]);
    await page.until(`window.__staged()`);
    await page.until(`!window.__q(".pdfe-bar[data-busy]")`);
    // Left before a save landed: the journal keeps the edit for the next visit.
    await page.run(`window.__m.dispose(); true`);
    await open();
    const stood = await page.run(toggleBox);
    assert.equal(await page.run(sendBox), null, "nothing waits before Edit is pressed: no tray yet");
    await page.run(`document.querySelector(".pdfe-toggle").click()`);
    await page.until(`!!document.querySelector(".pdfe-bar")`, 30_000);
    // The edits put back (Undo live). Instant auto-save (#43660): they save themselves, and the tray counts edits only
    // once a save failed, so Send updates comes only with edits the host offers back; wherever it comes, it is at the
    // foot, never in Edit's row.
    await page.until(`window.__staged()`, 30_000);
    await page.until(`document.getAnimations().every((a) => a.playState !== "running")`);
    const back = await page.run(toggleBox);
    const sent = await page.run(sendBox);
    assert.equal(back.x, stood.x, "edits put back: Edit has not moved across");
    assert.equal(back.y, stood.y, "edits put back: nor down (Edit is in the top bar, the foot arrives under the page)");
    if (sent) assert.ok(sent.top > stood.y + stood.h, `edits put back: Send updates is at the foot, never in Edit's row (${J(sent)}, Edit stood at ${J(stood)})`);
    assert.equal(await page.run(sendAt(stood.x + Math.round(stood.w / 2), stood.y + Math.round(stood.h / 2))), false, "edits put back: what stands where Edit stood is not Send updates");
    await page.run(`window.__m.dispose(); true`);
    await page.run(`(sessionStorage.clear(), true)`);
    await page.size(1440, 900, false);
  });

  test("a finger at a phone's left edge: reading, the page goes Back; editing, no drag in the view or its bars does; the edit chrome is the surface's icons", async () => {
    const { page } = h;
    // A phone's surface. The shell's own test of a touch (\`mayStart\`) is asked directly at the edge strip's points: no
    // touch need be emulated for it, and the edits are drawn by the mouse as the tests above draw them.
    await page.size(390, 844, false);
    await page.run(`(sessionStorage.clear(), true)`);
    await page.run(`window.__m = window.__t.mount({ placement: "mobile", theme: "dark" }); true`);
    try {
      // The page drawn: its box shown and laid out at its page's size (a fresh <canvas> is 300 wide before pdf.js opens
      // anything, so its width alone says nothing), and the surface measured.
      await page.until(`[...document.querySelectorAll(".dla-pdf-page")].some((p) => !p.hidden && p.getClientRects().length > 0 && p.querySelector(".dla-pdf-canvas")?.style.width)`, 30_000);
      await page.until(`!!document.querySelector(".pdfe-toggle")`);
      await new Promise((r) => setTimeout(r, 300));
      /** A touch inside the shell's edge strip (shell/swipeBack.ts \`EDGE_PX\`) on what \`sel\` draws: what is there, and whether the shell would take it as a swipe back. */
      const edge = (sel) => `(() => {
        const r = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length > 0)?.getBoundingClientRect();
        if (!r) return null;
        const x = Math.max(1, Math.ceil(r.left) + 2);
        const y = Math.round(Math.min(Math.max(r.top, 0) + Math.min(40, r.height / 2), innerHeight - 4));
        const at = document.elementFromPoint(x, y);
        return { x, on: !!at?.closest(${J(sel)}), guarded: !!at?.closest("[data-no-swipe-back]"), back: window.__t.mayStart(x, at, document) };
      })()`;
      const read = await page.run(edge(".dla-pdf-page"));
      assert.ok(read && read.x <= 28 && read.on, `the page reaches the edge strip (${J(read)})`);
      assert.equal(read.back, true, "read, a swipe from the edge over the page goes Back");
      assert.equal(read.guarded, false, "read, nothing over the page holds the edge");

      await page.run(`document.querySelector(".pdfe-toggle").click()`);
      await page.until(`!!document.querySelector(".pdfe-bar")`, 30_000);
      await page.until(`document.querySelector(".pdfe-toggle").getAttribute("aria-pressed") === "true"`);
      const onPage = await page.run(edge(".dla-pdf-page"));
      assert.ok(onPage?.on, `editing, the page is still at the edge (${J(onPage)})`);
      assert.equal(onPage.back, false, "editing, a stroke begun at the edge over the page is the editor's, never Back (Review 1 #27666 P2-1)");
      assert.equal(onPage.guarded, true, "editing, the page itself holds the edge (data-no-swipe-back), not something laid over it");
      const onBar = await page.run(edge(".pdfe-bar"));
      assert.ok(onBar?.on, `the editor's bar is drawn (${J(onBar)})`);
      assert.equal(onBar.back, false, "editing, a drag along the editor's bar is never Back");
      assert.equal(onBar.guarded, true, "editing, the editor's bar holds the edge itself (data-no-swipe-back)");

      // Editing, before any edit: Undo and Redo stand in their group at the bar's head (no Save: every edit saves
      // itself), and there is nothing to Redo.
      const before = await page.run(`(() => {
        const btn = (label) => [...document.querySelectorAll("button")].find((x) => x.offsetParent !== null && x.getAttribute("aria-label") === label);
        const save = btn("Save");
        const redo = btn("Redo");
        const group = [...document.querySelectorAll('[role="group"][aria-label="History"]')].find((g) => g.offsetParent !== null);
        return { history: !!group, save: save ? { disabled: save.disabled, primary: save.classList.contains("is-primary") } : null, redo: redo ? { disabled: redo.disabled } : null };
      })()`);
      assert.equal(before.history, true, "the History group is drawn as soon as the editor is on");
      assert.equal(before.save, null, "no Save tool");
      assert.deepEqual(before.redo, { disabled: true }, "no edit yet: nothing to Redo");

      // Undo, Redo and Edit are the surface's icon tools (Review 1 #27666 P2-2): each named, its tip its name, the
      // sprite's glyph drawn, and no word of its own on it.
      await chooseTool(page, "Draw", "Box");
      await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.45, 0.28)]);
      await page.until(`window.__staged()`);
      await page.until(`!window.__q(".pdfe-bar[data-busy]")`);
      const tools = await page.run(`(() => [["Undo", "i-undo"], ["Redo", "i-redo"], ["Edit", "i-edit"]].map(([label, icon]) => {
        const b = [...document.querySelectorAll("button")].find((x) => x.offsetParent !== null && x.getAttribute("aria-label") === label);
        if (!b) return { label, drawn: false };
        const id = (b.querySelector("svg use")?.getAttribute("href") ?? "").replace(/^#/, "");
        return { label, drawn: true, icon: id === icon && !!document.getElementById(id), iconTool: b.classList.contains("is-icon"), tip: b.title === label, words: b.innerText.trim(), keys: b.getAttribute("aria-keyshortcuts"), pressed: b.getAttribute("aria-pressed"), primary: b.classList.contains("is-primary"), disabled: b.disabled };
      }))()`);
      for (const t of tools) {
        assert.equal(t.drawn, true, `${t.label} is drawn`);
        assert.equal(t.iconTool, true, `${t.label} is an icon tool`);
        assert.equal(t.icon, true, `${t.label} draws the sprite's glyph`);
        assert.equal(t.tip, true, `${t.label}'s tip is its name`);
        assert.equal(t.words, "", `${t.label} says no word on its face`);
      }
      const by = Object.fromEntries(tools.map((t) => [t.label, t]));
      assert.equal(by.Undo.keys, "Meta+Z Control+Z");
      assert.equal(by.Undo.disabled, false, "an edit to walk back");
      assert.equal(by.Redo.keys, "Meta+Shift+Z Control+Y");
      assert.equal(await page.run(`!!window.__btn("Save")`), false, "no Save while an edit waits: it saves itself");
      assert.equal(by.Edit.pressed, "true", "Edit is pressed while editing");
    } finally {
      await page.run(`window.__m.dispose(); true`);
      await page.run(`(sessionStorage.clear(), true)`);
      await page.size(1440, 900, false);
    }
  });

  // A side's page drawn: its document open (the page box shown) and laid out at its page's size. A freshly mounted
  // <canvas> is already 300 wide before pdf.js opens anything, so its width alone says nothing. Layout and geometry
  // only, not what is painted: a wait that reads, compares or pictures pixels uses `__pageDrawn` (`pdf-page-drawn.mjs`).
  const DRAWN_CANVAS = `(c) => !c.closest(".dla-pdf-page")?.hidden && c.style.width !== ""`;
  const drawnOn = (s) => `((c) => !!c && (${DRAWN_CANVAS})(c))(document.querySelector(".dlv-canvas[data-side=${s}] .dla-pdf-canvas"))`;
  const BOTH_DRAWN = `(${drawnOn("before")} && ${drawnOn("main")})`;

  test("Compare read again: one GET per side, the stepper stays where the member left it, a later 404 changes nothing", async () => {
    const { page } = h;
    const served = () => ({ older: SERVED.get("/f/older.pdf") ?? 0, contract: SERVED.get("/f/contract.pdf") ?? 0 });
    const was = served();
    const delta = () => ({ older: served().older - was.older, contract: served().contract - was.contract });
    const stepper = `[...document.querySelectorAll(".dlv-stepper")].find((s) => s.offsetParent !== null)`;
    const words = `(${stepper})?.querySelector("[role=status]")?.textContent?.trim() ?? null`;
    await page.run(`window.__m = window.__t.mount({ placement: "compare", theme: "light", compare: true, before: "/f/older.pdf" }); true`);
    await page.until(`/^1 of \\d+$/.test(${words}) && ${BOTH_DRAWN}`, 30_000);
    const first = await page.run(words);
    const total = Number(first.split(" of ")[1]);
    assert.ok(total >= 2, `more than one change to step through: ${first}`);
    assert.deepEqual(delta(), { older: 1, contract: 1 }, "each side's bytes read once, shared by its view and the diff");

    // The member steps to the second change; the record is read again four times, fresh objects, the same addresses.
    await page.run(`(${stepper}).querySelector("[aria-label='Next change']").click(); true`);
    await page.until(`${words} === "2 of ${total}"`);
    for (let i = 0; i < 4; i++) {
      await page.run(`window.__m.reread(); true`);
      await new Promise((r) => setTimeout(r, 150));
    }
    await new Promise((r) => setTimeout(r, 600));
    // A fresh compare object keeps the older side mounted (its revision is the same): nothing opens again.
    const drawn = `({ canvases: [...document.querySelectorAll(".dla-pdf-canvas")].filter(${DRAWN_CANVAS}).length, notice: document.querySelector(".dla-notice-t")?.textContent ?? null })`;
    await page.until(`${drawn}.canvases >= 2`, 10_000).catch(() => null);
    assert.deepEqual(await page.run(drawn), { canvases: 2, notice: null }, "both sides drawn after reading again");
    assert.equal(await page.run(words), `2 of ${total}`, "the stepper keeps the member's change");
    assert.deepEqual(delta(), { older: 1, contract: 1 }, "no read again of either side");

    // The older side's ticket runs out: read again, Compare's changes stay, and nothing is fetched or minted.
    GONE.add("/f/older.pdf");
    try {
      for (let i = 0; i < 4; i++) {
        await page.run(`window.__m.reread(); true`);
        await new Promise((r) => setTimeout(r, 150));
      }
      await new Promise((r) => setTimeout(r, 600));
      await page.until(`${drawn}.canvases >= 2`, 10_000).catch(() => null);
      assert.equal(await page.run(words), `2 of ${total}`, "Compare's changes kept");
      assert.deepEqual(await page.run(drawn), { canvases: 2, notice: null }, "both sides drawn from the bytes held: no side shows a failure");
      assert.deepEqual(delta(), { older: 1, contract: 1 }, "no GET of either side after the 404");
    } finally {
      GONE.delete("/f/older.pdf");
      await page.run(`window.__m.dispose(); true`);
    }
    assert.deepEqual(page.said.filter((s) => !/favicon|ResizeObserver|404/.test(s)), []);
  });

  test("Compare read again keeps the older side's view and its document; another address updates it, another revision mounts anew", async () => {
    const { page } = h;
    // Every document pdf.js is asked to open, counted where it is asked: its worker port's GetDocRequest.
    await page.run(`(() => {
      if (!window.__getDocs) {
        window.__getDocs = 0;
        const post = Worker.prototype.postMessage;
        Worker.prototype.postMessage = function (m, ...rest) {
          if (m && m.action === "GetDocRequest") window.__getDocs++;
          return post.call(this, m, ...rest);
        };
      }
      return true;
    })()`);
    const opens = () => page.run(`window.__getDocs`);
    const side = `document.querySelector(".dlv-canvas[data-side=before]")`;
    const drawn = `[...document.querySelectorAll(".dla-pdf-canvas")].filter(${DRAWN_CANVAS}).length`;
    const was = await opens();
    await page.run(`window.__m = window.__t.mount({ placement: "compare", theme: "light", compare: true, before: "/f/older.pdf" }); true`);
    try {
      await page.until(`${BOTH_DRAWN} && window.__getDocs - ${was} >= 2`, 30_000);
      assert.equal((await opens()) - was, 2, "each side opened once (and the count sees pdf.js's opens)");
      await page.run(`(() => { const s = ${side}; window.__olderView = s.querySelector(".dla-pdf"); window.__olderCanvas = s.querySelector(".dla-pdf-canvas"); return true; })()`);
      const same = `(() => { const s = ${side}; return { view: s?.querySelector(".dla-pdf") === window.__olderView, canvas: s?.querySelector(".dla-pdf-canvas") === window.__olderCanvas }; })()`;

      // Fresh compare objects (and records), the same older revision and address: the very same view and canvas.
      const before = await opens();
      for (let i = 0; i < 4; i++) {
        await page.run(`window.__m.reread(); true`);
        await new Promise((r) => setTimeout(r, 100));
        assert.deepEqual(await page.run(same), { view: true, canvas: true }, `read again (${i + 1}): the older side is not mounted again`);
      }
      for (let i = 0; i < 3; i++) await page.run(`window.__m.reread("cmp"); true`);
      await new Promise((r) => setTimeout(r, 400));
      assert.deepEqual(await page.run(same), { view: true, canvas: true });
      assert.equal(await opens(), before, "no document opened again on either side");
      assert.equal(await page.run(drawn), 2);

      // Another address for the same revision: the mounted view opens it in place.
      await page.run(`window.__m.setBefore({ fileUrl: "/f/before.pdf" }); true`);
      // Its page box hides the moment the address changes and shows again once the new document is open.
      await page.until(`window.__getDocs >= ${before + 1} && ${BOTH_DRAWN}`, 10_000);
      assert.equal(await opens(), before + 1, "the older side alone opened its new address");
      assert.equal((await page.run(same)).view, true, "the same view, updated");

      // Another revision: the older side mounts anew, once.
      await page.run(`window.__m.setBefore({ id: "rev_0", fileUrl: "/f/older.pdf" }); true`);
      await page.until(`${side}?.querySelector(".dla-pdf") !== window.__olderView && window.__getDocs >= ${before + 2} && ${BOTH_DRAWN}`, 10_000);
      assert.equal(await opens(), before + 2, "one open for the other revision");
      assert.equal(await page.run(`${side}.querySelectorAll(".dla-pdf").length`), 1, "one view on the older side");

      // Compare left: the older side is gone.
      await page.run(`window.__m.setBefore(null); true`);
      await page.until(`!${side} && !document.querySelector(".dlv-side[data-side=before]")`, 10_000);
      await page.until(drawnOn("main"), 10_000);
    } finally {
      await page.run(`window.__m.dispose(); delete window.__olderView; delete window.__olderCanvas; true`);
    }
    assert.deepEqual(page.said.filter((s) => !/favicon|ResizeObserver|404/.test(s)), []);
  });
});

// ------------------------------------------------------------------------------------------------- Layer 3 pictures

const SHOTS = process.env.PDF_SHOTS_DIR;
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, placement: "fullpage" },
  { name: "desktop-panel", width: 1440, height: 900, coarse: false, placement: "panel", frame: 640 },
  { name: "ipad-landscape", width: 1376, height: 1032, coarse: true, placement: "fullpage" },
  { name: "tablet-portrait", width: 834, height: 1194, coarse: true, placement: "fullpage" },
  { name: "phone", width: 390, height: 844, coarse: true, placement: "mobile" },
];
const MODES = [
  { name: "dark", mode: "ink", theme: "dark" },
  { name: "light", mode: "paper", theme: "light" },
];

describe("Layer 3 pictures", { skip: (!SHOTS && "PDF_SHOTS_DIR is not set") || (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "no engine") }, () => {
  for (const coarse of [false, true]) {
    test(`${coarse ? "finger" : "mouse"} devices`, async () => {
      mkdirSync(SHOTS, { recursive: true });
      const h = await harness(coarse ? COARSE_FLAGS : []);
      const { page } = h;
      const found = [];
      try {
        for (const d of DEVICES.filter((x) => x.coarse === coarse)) {
          for (const m of MODES) {
            await page.size(d.width, d.height, d.coarse);
            // Each picture starts with nothing held: the edits of the device before are journalled (sessionStorage) and
            // would be put back on Edit, so the foot would count them with this one's ("10 edits" for the two drawn).
            await page.run(`(sessionStorage.clear(), true)`);
            await page.run(`document.documentElement.dataset.mode = ${J(m.mode)}; true`);
            await page.run(`window.__m = window.__t.mount({ placement: ${J(d.placement)}, theme: ${J(m.theme)}, width: ${d.frame ?? 0}, thread: ${!!d.frame} }); true`);
            await page.until("window.__pageDrawn()", 30_000);
            await new Promise((r) => setTimeout(r, 300));
            const base = `${d.name}-${m.name}`;
            const readInk = await page.run("window.__ink()");
            await page.shot(join(SHOTS, `${base}-1-read.png`));
            await page.until(`!!document.querySelector(".pdfe-toggle")`);
            await page.run(`document.querySelector(".pdfe-toggle").click()`);
            await page.until(`!!document.querySelector(".pdfe-bar")`, 30_000);
            await chooseTool(page, "Draw", "Box");
            await page.drag([await pagePoint(page, 0.12, 0.35), await pagePoint(page, 0.5, 0.45)]);
            await page.until(`window.__staged()`);
            await chooseTool(page, "Redact");
            await page.drag([await pagePoint(page, 0.1, 0.08), await pagePoint(page, 0.9, 0.12)]);
            await chooseTool(page, "Mark text", "Highlight");
            await page.shot(join(SHOTS, `${base}-2-edit.png`));
            // A tool row wider than the bar says so (its far edge fades); the bar's chrome never selects as text.
            const bar = await page.run(`(() => {
              const g = document.querySelector(".pdfe-groups");
              const overflows = g.scrollWidth > g.clientWidth + 1;
              return { rowOverflows: overflows, rowCue: !overflows || g.hasAttribute("data-more"), chromeSelect: getComputedStyle(document.querySelector(".pdfe-bar")).userSelect };
            })()`);
            await chooseTool(page, "Fill form");
            await page.until(`!!document.querySelector(".pdfe-field")`);
            await page.shot(join(SHOTS, `${base}-3-form.png`));
            await chooseTool(page, "Sign");
            await page.until(`!!document.querySelector(".pdfe-pad")`);
            // The sheet has risen (its entrance is 200ms) before its picture.
            await page.until(`document.getAnimations().every((a) => a.playState !== "running")`);
            await page.shot(join(SHOTS, `${base}-4-sign.png`));
            // The signature sheet stays inside the screen (a phone's sheet is the screen's full width).
            const sheet = await page.run(`(() => { const r = document.querySelector(".pdfe-dialog").getBoundingClientRect(); return { dialogLeft: r.left, dialogRight: r.right, viewport: window.innerWidth }; })()`);
            await page.run(`window.__btn("Cancel").click()`);
            await page.run(`window.__btn("Pages").click()`);
            await page.until(`!!document.querySelector(".pdfe-organizer canvas")`);
            await page.until(`document.getAnimations().every((a) => a.playState !== "running")`);
            await new Promise((r) => setTimeout(r, 400));
            await page.shot(join(SHOTS, `${base}-5-pages.png`));
            // Craft floor, measured: no horizontal overflow, finger targets 44px on coarse devices.
            found.push({
              view: base,
              readInk,
              ...bar,
              ...sheet,
              ...(await page.run(`(() => {
                const doc = document.scrollingElement;
                const over = doc.scrollWidth - doc.clientWidth;
                const coarse = matchMedia("(pointer: coarse)").matches;
                const small = coarse ? [...document.querySelectorAll(".pdfe-bar button, .pdfe-organizer button")].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== "hidden").map((b) => b.getBoundingClientRect()).filter((r) => r.width > 0 && (r.height < 43.5 || r.width < 43.5)).length : 0;
                return { coarse, overflow: Math.max(0, Math.round(over)), smallTargets: small };
              })()`)),
            });
            await page.run(`window.__m.dispose(); true`);
          }
        }
      } finally {
        writeFileSync(join(SHOTS, `manifest-${coarse ? "finger" : "mouse"}.json`), JSON.stringify(found, null, 2));
        await h.close();
      }
      for (const f of found) {
        assert.ok(f.readInk > 0, `${f.view}: the read picture's page has no words drawn (a blank white sheet)`);
        assert.equal(f.overflow, 0, `${f.view}: horizontal overflow`);
        assert.equal(f.smallTargets, 0, `${f.view}: finger targets under 44px`);
        assert.ok(f.dialogLeft >= -0.5 && f.dialogRight <= f.viewport + 0.5, `${f.view}: the signature sheet runs off screen (${f.dialogLeft}..${f.dialogRight} of ${f.viewport})`);
        assert.equal(f.rowCue, true, `${f.view}: a tool row runs past the bar with no cue`);
        assert.equal(f.chromeSelect, "none", `${f.view}: the bar's words select as text`);
      }
    });
  }
});
