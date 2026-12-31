// [PDF · Acrobat UX, Iter 2D] In a real headless Chrome, on the Deliverable Surface built by Vite as the app builds it,
// with the prebuilt `pill-pdf-wasm` for editing. Checked by behaviour:
//
//   - words chosen while editing, with Select still the tool, raise a small bar over them: Highlight, Underline and
//     Strike mark them at once (one step, Select stays the tool, the words let go), Copy copies them, four inks; with a
//     markup tool chosen the words are marked as before and the bar never shows; reading never shows it;
//   - the zoom readout is a menu (Fit width, Fit page, 50% to 200%) worked by keys and pointer, beside − and +;
//   - Find is a glyph in the editor's bar, its field floating over the page (never a third row), Escape puts it away;
//   - the Thumbnails rail: collapsed at first, opened beside the page, a thumbnail goes to its page, Escape closes it,
//     a narrow view puts it away;
//   - Pages: a page dragged by Pointer Events to another place (one step), pages chosen and kept (Extract) or deleted
//     together, never every page;
//   - a file's own note: chosen, its Edit and Delete over it; Edit and a double click open its words (Edit note
//     staged), Delete or Backspace deletes it;
//   - with `PDF_SHOTS_DIR`: Desktop 1440x900, iPad landscape 1180x820 and portrait 834x1194 (finger) and Phone 390x844
//     (finger) x Dark and Light pictures of the words bar, the zoom menu, the rail, Pages mid-drag and a note's actions.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { samplePdf } from "./pdf-fixtures.mjs";
import { reportPdf } from "./pdf-fixture.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const HAVE_ENGINE = existsSync(resolve(SRC, "deliverables/pdf/wasm/pill_pdf_wasm_bg.wasm"));

/** A one-page PDF with words and a sticky note of the file's own (a reviewer's `Text` annotation). */
function notedPdf() {
  const text = "BT /F1 18 Tf 72 640 Td (Invoice 2026 total due 4,200) Tj ET";
  const objs = [
    "<</Type/Catalog/Pages 2 0 R>>",
    "<</Type/Pages/Kids[4 0 R]/Count 1>>",
    "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R/Annots[6 0 R]>>",
    `<</Length ${text.length}>>stream\n${text}\nendstream`,
    "<</Type/Annot/Subtype/Text/Rect[380 600 404 624]/Contents(Check the total)/T(Reviewer)/Name/Comment/C[1 0.9 0.25]/P 4 0 R/F 4>>",
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/** The files the harness serves. */
const FILES = {
  "/f/contract.pdf": samplePdf({ words: "Invoice 2026 SECRET-42 total due", field: false }),
  "/f/report.pdf": new Uint8Array(reportPdf({ pages: 5, pad: 64, title: "Quarterly report" })),
  "/f/noted.pdf": notedPdf(),
};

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
  const requests = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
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
  /**
   * Two real presses on one spot, 80 ms apart by the page's own clock however long a busy machine takes to send them:
   * the overlay tells a double click by `Date.now()` (`DOUBLE_MS`, 420). The clock stands still for the two, set a
   * second on, so the first is never the second half of an earlier press; it is put back whatever happens.
   */
  const dblclick = async (p) => {
    await mouse("mouseMoved", p.x, p.y, { button: "none" });
    await run(`(() => { const real = Date.now; let now = real.call(Date) + 1000; window.__clock = { step: (ms) => { now += ms; }, restore: () => { Date.now = real; delete window.__clock; } }; Date.now = () => now; })()`);
    try {
      await mouse("mousePressed", p.x, p.y, { buttons: 1, clickCount: 1 });
      await mouse("mouseReleased", p.x, p.y, { buttons: 0, clickCount: 1 });
      await run(`window.__clock.step(80)`);
      await mouse("mousePressed", p.x, p.y, { buttons: 1, clickCount: 2 });
      await mouse("mouseReleased", p.x, p.y, { buttons: 0, clickCount: 2 });
    } finally {
      await run(`window.__clock?.restore()`);
    }
  };
  /** A press held: pressed, moved, and let go as separate steps (keys between them). */
  const press = async (p) => {
    await mouse("mouseMoved", p.x, p.y, { button: "none" });
    await mouse("mousePressed", p.x, p.y, { buttons: 1, clickCount: 1 });
  };
  const moveTo = (p) => mouse("mouseMoved", p.x, p.y, { buttons: 1 });
  const release = (p) => mouse("mouseReleased", p.x, p.y, { buttons: 0, clickCount: 1 });
  // A key as a keyboard sends it: its code too, so Enter or Space on a button presses it as a real key does.
  const CODES = { Enter: [13, "\r"], " ": [32, " "], Escape: [27], Delete: [46], Backspace: [8], ArrowDown: [40], ArrowUp: [38], ArrowLeft: [37], ArrowRight: [39], Home: [36], End: [35], Tab: [9] };
  const key = async (k, modifiers = 0) => {
    const [vk, text] = CODES[k] ?? [];
    const extra = vk ? { windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, code: k === " " ? "Space" : k } : {};
    await send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, modifiers, ...extra, ...(text ? { text } : {}) }, sessionId);
    await send("Input.dispatchKeyEvent", { type: "keyUp", key: k, modifiers, ...extra }, sessionId);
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
  return { run, until, drag, click, dblclick, press, moveTo, release, key, type, shot, size, close, said, requests };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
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
  if (o.dialog) {
    // As DeliverableOverlay stands the surface: a modal dialog around it, and an Escape on the document that honours
    // defaultPrevented (PinFrame's contract), counted when it fires.
    const box = document.createElement("div");
    box.setAttribute("role", "dialog");
    box.setAttribute("aria-modal", "true");
    box.style.cssText = "display:grid;min-width:0;height:100%;flex:1";
    box.append(host);
    el.append(box);
    (window as any).__wrapEsc = 0;
    const esc = (e: KeyboardEvent) => e.key === "Escape" && !e.defaultPrevented && ((window as any).__wrapEsc += 1);
    document.addEventListener("keydown", esc);
    el.addEventListener("pill-dispose", () => document.removeEventListener("keydown", esc));
  } else el.append(host);
  document.body.append(el);
  const d = { id: "del_pdf", name: "Supplier contract.pdf", media_type: "application/pdf", source: { kind: "artifact", attachment: "att_p" }, scope: "owner", revision_count: 2, head_revision: "rev_2", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_2", deliverable: "del_pdf", seq: 2, state: "committed", parents: ["rev_1"], actor: AGENT, summary: "Drafted", created_at: 0, byte_size: 1000 };
  const r1 = { id: "rev_1", deliverable: "del_pdf", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "First draft", created_at: 0, byte_size: 900 };
  const log = { saved: [] as any[] };
  const saveSink = {
    save: async (blob: Blob, info: any) => {
      const b = new Uint8Array(await blob.arrayBuffer());
      let s = "";
      for (let i = 0; i < b.length; i++) s += String.fromCharCode(b[i]);
      log.saved.push({ b64: btoa(s), info });
      return { version: "rev_" + (2 + log.saved.length) };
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
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={dl()}
        revision={rev()}
        fileUrl={o.fileUrl ?? "/f/contract.pdf"}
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
  return { el, log, reread, setBefore, dispose: () => (dispose(), el.dispatchEvent(new Event("pill-dispose")), el.remove()) };
}

// The app's icons, in the page as main.tsx puts them: the surface's tools and the PDF's own row are drawn, not blank.
document.body.insertAdjacentHTML("afterbegin", sprite);

(window as any).__t = { mount };
(window as any).__ready = true;
`;

const HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  window.__q = (sel) => document.querySelector(sel);
  window.__btn = (label) => [...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && (b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label));
  window.__box = (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r ? { x: r.left, y: r.top, w: r.width, h: r.height } : null; };
  window.__staged = () => { const u = window.__btn("Undo"); return u ? !u.disabled : false; };
  window.__log = [];
  for (const type of ["pointerdown", "pointerup", "pointercancel", "pointermove", "lostpointercapture", "gotpointercapture", "keydown", "focusin", "dblclick", "dragstart"]) document.addEventListener(type, (e) => { if (type === "pointermove" && !e.buttons) return; const t = e.target; window.__log.push([Math.round(performance.now()), type, e.key ?? e.pointerType ?? "", t?.className?.baseVal ?? t?.className ?? t?.tagName ?? "", e.defaultPrevented]); if (window.__log.length > 40) window.__log.shift(); }, true);
  true;
`;


async function harness(flags = []) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".pdfe-iter2-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-pdfe-iter2-out-"));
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
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      const pdf = FILES[path];
      if (pdf) return void res.writeHead(200, { "content-type": "application/pdf", "content-length": pdf.length }).end(Buffer.from(pdf));
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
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

// ------------------------------------------------------------------------------------------------- helpers

async function mount(page, o) {
  // A test that failed midway left its surface mounted: it goes first, so this one's controls are the only ones.
  await page.run(`(() => { try { window.__m?.dispose?.(); } catch {} window.__m = null; document.querySelectorAll(".t-shot").forEach((e) => e.remove()); sessionStorage.clear(); getSelection()?.removeAllRanges(); return true; })()`);
  await page.run(`window.__m = window.__t.mount(${J(o)}); true`);
  await page.until(`${pageDrawn()} && document.querySelectorAll(".textLayer span").length > 0`, 30_000);
}
/** Edit pressed on a freshly mounted PDF, the editor's bar up and the file's own marks read. */
async function openEditor(page, o) {
  await mount(page, o);
  await page.until(`!!document.querySelector(".pdfe-toggle")`);
  await page.run(`document.querySelector(".pdfe-toggle").click()`);
  await page.until(`!!document.querySelector(".pdfe-bar") && !!document.querySelector(".pdfe-overlay") && !document.querySelector(".pdfe-opening")`, 30_000);
}
const centerOf = async (page, sel) => {
  // In sight first: a list scrolled by a drag may have moved it out of view.
  await page.run(`(document.querySelector(${J(sel)})?.scrollIntoView({ block: "nearest", inline: "nearest" }), true)`);
  const b = await page.run(`window.__box(${J(sel)})`);
  assert.ok(b, `${sel} is drawn`);
  return { x: Math.round(b.x + b.w / 2), y: Math.round(b.y + b.h / 2) };
};
/** The words of the text layer's span holding `words`, chosen as a pointer or the keys choose them. */
const chooseWords = (page, words) =>
  page.run(`(() => {
    const span = [...document.querySelectorAll(".textLayer span")].find((s) => s.textContent.includes(${J(words)}));
    if (!span) return false;
    const r = document.createRange();
    r.selectNodeContents(span);
    const s = getSelection();
    s.removeAllRanges();
    s.addRange(r);
    return true;
  })()`);
/** Words chosen until the bar over them shows: a text layer drawn again (Edit's first draw) lets a choice go. */
async function pickWords(page, words) {
  for (let i = 0; i < 20; i++) {
    // The text layer drawn again for a moment holds no words: tried again, as a choice it let go is.
    if (!(await chooseWords(page, words))) {
      await new Promise((r) => setTimeout(r, 150));
      continue;
    }
    const shown = await page.until(`!!document.querySelector(".pdfe-markup")`, 1_000).catch(() => false);
    if (shown) return;
  }
  throw new Error(`no words bar over ${words}`);
}
/** What the editor holds now, said when a wait runs out. */
const DIAG = `(() => ({ active: document.activeElement?.className ?? null, tag: document.activeElement?.tagName, marks: document.querySelectorAll(".pdfe-mark").length, chosen: !!document.querySelector(".pdfe-mark[data-selected]"), staged: window.__staged(), typing: !!document.querySelector(".pdfe-typing"), notice: [...document.querySelectorAll(".pdfe-notice, .dlv-notice")].map((n) => n.textContent).join(" | "), log: window.__log.slice(-20) }))()`;
const untilSaid = (page, expr, ms) => page.until(expr, ms).catch(async (e) => { throw new Error(`${e.message}\nstate: ${JSON.stringify(await page.run(DIAG).catch(() => null))}`); });
/** A real press-and-drag across a span's words with the mouse. */
async function dragWords(page, words) {
  const b = await page.run(`(() => { const s = [...document.querySelectorAll(".textLayer span")].find((x) => x.textContent.includes(${J(words)})); const r = s.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
  const y = Math.round(b.y + b.h / 2);
  await page.drag([{ x: Math.round(b.x + 2), y }, { x: Math.round(b.x + b.w / 2), y }, { x: Math.round(b.x + b.w - 2), y }]);
}
const tool = (page) => page.run(`document.querySelector(".pdfe-overlay")?.dataset.tool ?? null`);
const undoable = (page) => page.run(`window.__staged()`);
async function undoAll(page) {
  for (let i = 0; i < 12 && (await undoable(page)); i++) {
    await page.run(`window.__btn("Undo").click()`);
    await new Promise((r) => setTimeout(r, 150));
  }
}

const RUN = (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "the prebuilt engine is not in the tree");

describe("Iter 2D PDF Acrobat UX in Chrome", { skip: RUN }, () => {
  test("words chosen in Select raise the markup bar: marked at once, Select stays, never twice, never while reading", async () => {
    const h = await harness();
    const { page } = h;
    try {
      // Reading: words chosen raise nothing of the editor's.
      await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      assert.equal(await chooseWords(page, "Net revenue"), true);
      await new Promise((r) => setTimeout(r, 300));
      assert.equal(await page.run(`!!document.querySelector(".pdfe-markup")`), false, "reading never shows the bar");

      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      assert.equal(await tool(page), "select");
      // A mouse drag across the words in Select: the bar rises once the press lets go, over the words, inside the page.
      await dragWords(page, "Net revenue");
      await page.until(`!!document.querySelector(".pdfe-markup")`);
      const placed = await page.run(`(() => {
        const bar = document.querySelector(".pdfe-markup").getBoundingClientRect();
        const pg = document.querySelector(".dla-pdf-page").getBoundingClientRect();
        const r = getSelection().getRangeAt(0).getBoundingClientRect();
        return { inside: bar.left >= pg.left - 0.5 && bar.right <= pg.right + 0.5, above: bar.bottom <= r.top + 1, labels: [...document.querySelectorAll(".pdfe-markup button")].map((b) => b.getAttribute("aria-label")) };
      })()`);
      assert.equal(placed.inside, true, "the bar stays inside the page");
      assert.equal(placed.above, true, "the bar stands over the words");
      assert.deepEqual(placed.labels, ["Highlight", "Underline", "Strike through", "Copy", "Yellow", "Green", "Blue", "Red"]);
      // Highlight: marked at once, one step, the words let go, Select still the tool.
      await page.click(await centerOf(page, `.pdfe-markup [aria-label="Highlight"]`));
      await page.until(`!!document.querySelector('.pdfe-objs [data-kind="highlight"]') && !document.querySelector(".pdfe-markup")`);
      assert.equal(await tool(page), "select", "Select stays the tool");
      assert.equal(await page.run(`getSelection().isCollapsed`), true, "the words let go");
      assert.equal(await undoable(page), true);
      // An ink chosen in the bar marks in it: underline in green, by the keys' own choice of words.
      await pickWords(page, "Cost of sales");
      await page.click(await centerOf(page, `.pdfe-markup [aria-label="Green"]`));
      await page.until(`document.querySelector('.pdfe-markup [aria-label="Green"]')?.getAttribute("aria-checked") === "true"`);
      assert.equal(await page.run(`getSelection().isCollapsed`), false, "choosing an ink keeps the words chosen");
      await page.click(await centerOf(page, `.pdfe-markup [aria-label="Underline"]`));
      await page.until(`!!document.querySelector('.pdfe-objs [data-kind="underline"]')`);
      const ink = await page.run(`getComputedStyle(document.querySelector('.pdfe-objs [data-kind="underline"] g')).stroke`);
      assert.match(ink, /rgb\(51, 158, 82\)|rgba\(51, 158, 82/, `the underline is green: ${ink}`);
      // Strike and Copy.
      await pickWords(page, "Liquidity");
      await page.click(await centerOf(page, `.pdfe-markup [aria-label="Strike through"]`));
      await page.until(`!!document.querySelector('.pdfe-objs [data-kind="strike"]')`);
      await pickWords(page, "Quarterly");
      await page.click(await centerOf(page, `.pdfe-markup [aria-label="Copy"]`));
      await page.until(`!document.querySelector(".pdfe-markup")`);
      // Escape lets the words and their bar go, and nothing else.
      await pickWords(page, "Net revenue");
      await page.run(`document.querySelector(".dla-pdf-view").focus(); true`);
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-markup") && getSelection().isCollapsed`);
      // A markup tool chosen: words are marked as the pointer lets go, and the bar never shows (nothing marked twice).
      await page.run(`window.__btn("Mark text").click()`);
      await page.until(`document.querySelector(".pdfe-overlay")?.dataset.tool === "highlight"`);
      const before = await page.run(`document.querySelectorAll('.pdfe-objs [data-kind="highlight"]').length`);
      await dragWords(page, "Liquidity");
      await page.until(`document.querySelectorAll('.pdfe-objs [data-kind="highlight"]').length === ${before + 1}`);
      await new Promise((r) => setTimeout(r, 300));
      assert.equal(await page.run(`!!document.querySelector(".pdfe-markup")`), false, "no bar with a markup tool");
      assert.equal(await page.run(`document.querySelectorAll('.pdfe-objs [data-kind="highlight"]').length`), before + 1, "marked once");
      // A press on the page's words in Select lets a chosen mark go.
      await page.run(`window.__btn("Select").click()`);
      await page.until(`document.querySelector(".pdfe-overlay")?.dataset.tool === "select"`);
      await page.click(await centerOf(page, `.pdfe-obj[data-kind="highlight"]`));
      await page.until(`!!document.querySelector(".pdfe-obj[data-selected]")`);
      const word = await page.run(`(() => { const s = [...document.querySelectorAll(".textLayer span")].find((x) => x.textContent.includes("Section")); const r = s.getBoundingClientRect(); return { x: Math.round(r.left + 4), y: Math.round(r.top + r.height / 2) }; })()`);
      await page.click(word);
      await page.until(`!document.querySelector(".pdfe-obj[data-selected]")`);
      assert.deepEqual(page.said.filter((s) => !/favicon/.test(s)), []);
    } finally {
      await h.close();
    }
  });

  test("P2-1: a choice of words that ends off the page (the view's gutter) still raises the words bar", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      // Settle Edit's first draw: a choice made before it lets go when the text layer is drawn again.
      await new Promise((r) => setTimeout(r, 600));
      const at = await page.run(`(() => {
        const s = [...document.querySelectorAll(".textLayer span")].find((x) => x.textContent.includes("Net revenue")).getBoundingClientRect();
        const pg = document.querySelector(".dla-pdf-page").getBoundingClientRect();
        const v = document.querySelector(".dla-pdf-view").getBoundingClientRect();
        return { x0: Math.round(s.left + 2), y: Math.round(s.top + s.height / 2), right: Math.round(pg.right), gutter: Math.round((pg.right + v.right) / 2) };
      })()`);
      assert.ok(at.gutter > at.right, "the view has a gutter beside the page");
      // Pressed on the words, dragged across them and past the page's edge, let go in the gutter.
      await page.press({ x: at.x0, y: at.y });
      for (const x of [at.x0 + 40, at.x0 + 200, at.right - 4, at.gutter]) await page.moveTo({ x, y: at.y });
      await page.release({ x: at.gutter, y: at.y });
      assert.equal(await page.run(`!document.querySelector(".dla-pdf-page").contains(document.elementFromPoint(${at.gutter}, ${at.y}))`), true, "let go off the page");
      await page.until(`!getSelection().isCollapsed && !!document.querySelector(".pdfe-markup")`);
      // And the next choice, by the keys alone, is read too (no press left held). Escape lets these words go: they are
      // the mouse's (`adapters/pdfWords.ts`), which a script emptying the browser's own selection leaves chosen.
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-markup")`);
      await pickWords(page, "Liquidity");
      assert.deepEqual(page.said.filter((s) => !/favicon/.test(s)), []);
    } finally {
      await h.close();
    }
  });

  test("P2-1: a press let go just off the Pages list, then a hover over it, moves no page", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      await page.run(`window.__btn("Pages").click()`);
      await page.until(`document.querySelectorAll(".pdfe-thumb").length === 5`);
      await page.until(`[0, 1, 2].every((i) => { const c = document.querySelector('.pdfe-thumb[data-page="' + i + '"] canvas'); return c && c.width > 10; })`);
      // A press on page 1 that never moves past the slop, its release heard off the list (on the page view), as a
      // release beside the list is; then the mouse hovers over the list, no button held, and lets go on a page's tools.
      const result = await page.run(`(async () => {
        const card = document.querySelector('.pdfe-thumb[data-page="0"] .pdfe-thumb-page').getBoundingClientRect();
        const two = document.querySelector('.pdfe-thumb[data-page="2"]').getBoundingClientRect();
        const off = document.querySelector(".dla-pdf-view");
        const at = { clientX: card.left + card.width / 2, clientY: card.top + card.height / 2 };
        const ev = (type, target, o) => target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: "mouse", isPrimary: true, button: type === "pointermove" ? -1 : 0, ...o }));
        ev("pointerdown", document.querySelector('.pdfe-thumb[data-page="0"] .pdfe-thumb-page'), { ...at, buttons: 1 });
        ev("pointerup", off, { clientX: at.clientX - 260, clientY: at.clientY + 2, buttons: 0 });
        await new Promise((r) => setTimeout(r, 50));
        const list = document.querySelector(".pdfe-thumbs");
        for (const k of [1, 2, 3, 4]) ev("pointermove", list, { clientX: at.clientX, clientY: at.clientY + (two.bottom - 6 - at.clientY) * k / 4, buttons: 0 });
        const mid = { dragging: list.hasAttribute("data-dragging"), drop: !!document.querySelector(".pdfe-thumb[data-drop]"), lifted: !!document.querySelector(".pdfe-thumb[data-lifted]") };
        ev("pointerup", document.querySelector('.pdfe-thumb[data-page="2"] .pdfe-thumb-tools'), { clientX: at.clientX, clientY: two.bottom - 6, buttons: 0 });
        await new Promise((r) => setTimeout(r, 400));
        return { ...mid, staged: window.__staged() };
      })()`);
      assert.deepEqual(result, { dragging: false, drop: false, lifted: false, staged: false }, "no phantom drag, nothing staged");
      assert.deepEqual(page.said.filter((s) => !/favicon/.test(s)), []);
    } finally {
      await h.close();
    }
  });

  test("the zoom menu: presets and fits by pointer and keys, beside − and +; Find rides the editor's bar, floating", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await mount(page, { placement: "fullpage", theme: "light", fileUrl: "/f/report.pdf" });
      const pick = `.dla-pdf .pdfe-zoom-pick`;
      assert.equal(await page.run(`document.querySelector(${J(pick)}).getAttribute("aria-haspopup")`), "menu");
      await page.click(await centerOf(page, pick));
      await page.until(`!!document.querySelector('.pdfe-menu[role="menu"]')`);
      const items = await page.run(`[...document.querySelectorAll(".pdfe-menu [role=menuitemradio]")].map((b) => [b.textContent.trim(), b.getAttribute("aria-checked")])`);
      assert.deepEqual(items.map((x) => x[0]), ["Fit width", "Fit page", "50%", "75%", "100%", "125%", "150%", "200%"]);
      assert.deepEqual(items.filter((x) => x[1] === "true").map((x) => x[0]), ["Fit width"], "Fit width is the zoom at first");
      assert.equal(await page.run(`document.activeElement?.textContent.trim()`), "Fit width", "the menu takes the keys at the zoom chosen");
      await page.key("ArrowDown");
      assert.equal(await page.run(`document.activeElement?.textContent.trim()`), "Fit page");
      await page.key("End");
      assert.equal(await page.run(`document.activeElement?.textContent.trim()`), "200%");
      await page.key("ArrowDown");
      assert.equal(await page.run(`document.activeElement?.textContent.trim()`), "Fit width", "the arrows wrap");
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-menu") && document.activeElement === document.querySelector(${J(pick)})`);
      // The menu's own place: inside the view, never clipped by the row.
      await page.click(await centerOf(page, pick));
      await page.until(`!!document.querySelector(".pdfe-menu")`);
      await page.click(await centerOf(page, `.pdfe-menu [role=menuitemradio]:nth-of-type(7)`));
      await page.until(`!document.querySelector(".pdfe-menu") && document.querySelector(${J(pick)}).textContent.includes("150%")`);
      assert.equal(await page.run(`window.__btn("Fit width").getAttribute("aria-pressed")`), "false");
      // − and + still step from the chosen zoom.
      await page.run(`window.__btn("Zoom in").click()`);
      await page.until(`document.querySelector(${J(pick)}).textContent.includes("188%")`);
      // Fit page: the whole page in the view.
      // The keys on the readout: ArrowDown opens the menu at its first item.
      await page.run(`document.querySelector(${J(pick)}).focus(); true`);
      await page.key("ArrowDown");
      await page.until(`document.activeElement?.textContent.trim() === "Fit width"`);
      await page.key("ArrowDown");
      await page.key("Enter");
      await page.until(`!document.querySelector(".pdfe-menu")`);
      await page.until(`(() => { const v = document.querySelector(".dla-pdf-view"); const p = document.querySelector(".dla-pdf-page").getBoundingClientRect(); return p.height <= v.clientHeight - 31 && p.height > 200; })()`);
      // A press elsewhere closes it.
      await page.click(await centerOf(page, pick));
      await page.until(`!!document.querySelector(".pdfe-menu")`);
      await page.click({ x: 700, y: 600 });
      await page.until(`!document.querySelector(".pdfe-menu")`);

      // Editing: the view's row steps aside; Find is a glyph at the bar's end, its field floating over the page.
      await page.run(`document.querySelector(".pdfe-toggle").click()`);
      await page.until(`!!document.querySelector(".pdfe-bar") && !document.querySelector(".dla-tools")`);
      const find = `.pdfe-groups .pdfe-view .pdfe-find-tool [aria-label="Find"]`;
      await page.until(`!!document.querySelector(${J(find)})`);
      assert.equal(await page.run(`!!document.querySelector(".pdfe-groups .pdfe-view .pdfe-zoom-pick")`), true, "the zoom menu rides the bar");
      await page.click(await centerOf(page, find));
      await page.until(`document.activeElement === document.querySelector(".pdfe-find input")`);
      const rows = await page.run(`document.querySelectorAll(".pdfe-bar > *").length`);
      assert.ok(rows <= 2, `the bar keeps two rows at most (${rows})`);
      assert.equal(await page.run(`!document.querySelector(".pdfe-bar").contains(document.querySelector(".pdfe-find"))`), true, "the field floats, never a row of the bar");
      await page.type("Liquidity");
      await page.key("Enter");
      await page.until(`(document.querySelector(".pdfe-find .dla-readout")?.textContent ?? "") === "5 pages"`);
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-find") && document.activeElement === document.querySelector(${J(find)})`);
      assert.deepEqual(page.said.filter((s) => !/favicon/.test(s)), []);
    } finally {
      await h.close();
    }
  });

  test("the Thumbnails rail: collapsed at first, opened beside the page, goes to a page, Escape and a narrow view close it", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      const toggle = `.pdfe-rail-toggle`;
      await page.until(`!!document.querySelector(${J(toggle)})`);
      assert.equal(await page.run(`!!document.querySelector(".pdfe-rail")`), false, "collapsed at first");
      assert.equal(await page.run(`document.querySelector(${J(toggle)}).getAttribute("aria-pressed")`), "false");
      await page.click(await centerOf(page, toggle));
      await page.until(`document.querySelectorAll(".pdfe-rail-item").length === 5`);
      await page.until(`(() => { const c = document.querySelector('.pdfe-rail-item[data-page="0"] canvas'); return c && c.width > 10; })()`);
      const box = await page.run(`(() => { const r = document.querySelector(".pdfe-rail").getBoundingClientRect(); const v = document.querySelector(".dla-pdf-view").getBoundingClientRect(); return { w: Math.round(r.width), beside: r.right <= v.left + 1 }; })()`);
      assert.equal(box.w, 136, "a slim rail");
      assert.equal(box.beside, true, "beside the page, never over it");
      assert.equal(await page.run(`document.querySelector('.pdfe-rail-item[data-page="0"]').hasAttribute("data-current")`), true);
      await page.click(await centerOf(page, `.pdfe-rail-item[data-page="2"] .pdfe-rail-page`));
      await page.until(`document.querySelector(".dla-pageno input")?.value === "3" && document.querySelector('.pdfe-rail-item[data-page="2"]').hasAttribute("data-current")`);
      await page.until(`[...document.querySelectorAll(".textLayer span")].some((s) => s.textContent.includes("Page 3 of 5"))`);
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-rail") && document.activeElement === document.querySelector(${J(toggle)})`);
      // Open in editing too, and put away when the view narrows.
      await page.click(await centerOf(page, toggle));
      await page.until(`!!document.querySelector(".pdfe-rail")`);
      await page.size(640, 900);
      await page.until(`!document.querySelector(".pdfe-rail") && !document.querySelector(${J(toggle)})`);
      await page.size(1440, 900);
      await page.until(`!!document.querySelector(${J(toggle)}) && !document.querySelector(".pdfe-rail")`);
      // A one-page PDF has no rail to offer.
      await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/contract.pdf" });
      assert.equal(await page.run(`!!document.querySelector(${J(toggle)})`), false);
      assert.deepEqual(page.said.filter((s) => !/favicon/.test(s)), []);
    } finally {
      await h.close();
    }
  });

  test("Pages: a page dragged to another place, pages chosen and kept or deleted together, never every page", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
      await page.run(`window.__btn("Pages").click()`);
      await page.until(`document.querySelectorAll(".pdfe-thumb").length === 5`);
      assert.equal(await page.run(`[...document.querySelectorAll(".pdfe-organizer [draggable]")].length`), 0, "no HTML5 drag and drop");
      // Page 1 dragged below page 3: a line where it lands, then one step.
      const from = await centerOf(page, `.pdfe-thumb[data-page="0"] .pdfe-thumb-page`);
      const to = await page.run(`(() => { const r = document.querySelector('.pdfe-thumb[data-page="2"]').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.bottom - 6) }; })()`);
      await page.press(from);
      for (let k = 1; k <= 8; k++) await page.moveTo({ x: from.x + Math.round(((to.x - from.x) * k) / 8), y: from.y + Math.round(((to.y - from.y) * k) / 8) });
      // A line where it would land (the list may scroll on near its edge), the page lifted.
      await page.until(`!!document.querySelector(".pdfe-thumb[data-drop]") && document.querySelector('.pdfe-thumb[data-page="0"]').hasAttribute("data-lifted")`);
      await page.release(to);
      await page.until(`window.__staged()`);
      await page.until(`document.querySelector(".dla-pageno input")?.value === "1" && [...document.querySelectorAll(".textLayer span")].some((s) => s.textContent.includes("Page 2 of 5"))`, 30_000);
      assert.equal(await page.run(`!!document.querySelector(".pdfe-thumb[data-drop], .pdfe-thumb[data-lifted]")`), false);
      await undoAll(page);
      await page.until(`[...document.querySelectorAll(".textLayer span")].some((s) => s.textContent.includes("Page 1 of 5"))`, 30_000);
      // A press with no move still goes to its page.
      await page.click(await centerOf(page, `.pdfe-thumb[data-page="3"] .pdfe-thumb-page`));
      await page.until(`document.querySelector(".dla-pageno input")?.value === "4"`);
      // Choose pages 2 and 4 (a box, then Cmd/Ctrl-click): Extract keeps them alone, one step.
      await page.click(await centerOf(page, `.pdfe-thumb[data-page="1"] .pdfe-thumb-check input`));
      await page.until(`(document.querySelector(".pdfe-pick-bar .pdfe-count")?.textContent ?? "") === "1 selected"`);
      await page.run(`document.querySelector('.pdfe-thumb[data-page="3"] .pdfe-thumb-page').dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true })); true`);
      await page.until(`(document.querySelector(".pdfe-pick-bar .pdfe-count")?.textContent ?? "") === "2 selected"`);
      await page.run(`window.__btn("Keep selected pages only").click()`);
      await page.until(`document.querySelectorAll(".pdfe-thumb").length === 2 && !document.querySelector(".pdfe-pick-bar")`, 30_000);
      await undoAll(page);
      await page.until(`document.querySelectorAll(".pdfe-thumb").length === 5`, 30_000);
      // Shift-click runs a choice; every page chosen can be neither kept alone nor deleted.
      await page.click(await centerOf(page, `.pdfe-thumb[data-page="0"] .pdfe-thumb-check input`));
      await page.run(`document.querySelector('.pdfe-thumb[data-page="4"] .pdfe-thumb-page').dispatchEvent(new MouseEvent("click", { bubbles: true, shiftKey: true })); true`);
      await page.until(`(document.querySelector(".pdfe-pick-bar .pdfe-count")?.textContent ?? "") === "5 selected"`);
      assert.equal(await page.run(`window.__btn("Delete selected pages").disabled && window.__btn("Keep selected pages only").disabled`), true, "a PDF keeps one page at least");
      // Two pages deleted together, one step.
      await page.run(`window.__btn("Clear selection").click()`);
      await page.click(await centerOf(page, `.pdfe-thumb[data-page="0"] .pdfe-thumb-check input`));
      await page.click(await centerOf(page, `.pdfe-thumb[data-page="1"] .pdfe-thumb-check input`));
      await page.until(`(document.querySelector(".pdfe-pick-bar .pdfe-count")?.textContent ?? "") === "2 selected"`);
      await page.run(`window.__btn("Delete selected pages").click()`);
      await page.until(`document.querySelectorAll(".pdfe-thumb").length === 3`, 30_000);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`document.querySelectorAll(".pdfe-thumb").length === 5 && !window.__staged()`, 30_000);
      assert.deepEqual(page.said.filter((s) => !/favicon/.test(s)), []);
    } finally {
      await h.close();
    }
  });

  test("a file's own note: Edit and Delete over it, a double click opens its words, Delete and Backspace delete it", async () => {
    const h = await harness();
    const { page } = h;
    try {
      await openEditor(page, { placement: "fullpage", theme: "light", fileUrl: "/f/noted.pdf" });
      await page.until(`!!document.querySelector('.pdfe-mark')`, 30_000);
      await page.click(await centerOf(page, `.pdfe-mark`));
      await page.until(`!!document.querySelector('.pdfe-mark[data-selected]') && !!document.querySelector(".pdfe-pop")`);
      const pop = await page.run(`(() => { const p = document.querySelector(".pdfe-pop"); const m = document.querySelector(".pdfe-mark").getBoundingClientRect(); const r = p.getBoundingClientRect(); return { labels: [...p.querySelectorAll("button")].map((b) => b.getAttribute("aria-label")), above: r.bottom <= m.top + 1, radius: getComputedStyle(p).borderRadius }; })()`);
      assert.deepEqual(pop.labels, ["Edit", "Delete"]);
      assert.equal(pop.above, true, "over the note");
      assert.equal(pop.radius, "18px", "a capsule round its 28px discs");
      // Edit: its words, typed again, staged as one step.
      await page.click(await centerOf(page, `.pdfe-pop [aria-label="Edit"]`));
      await page.until(`document.activeElement?.classList.contains("pdfe-typing") && document.activeElement.value === "Check the total"`);
      await page.type(" again");
      await page.run(`(document.activeElement.blur(), true)`);
      await page.until(`window.__staged()`);
      await page.until(`document.querySelector(".pdfe-mark")?.title === "Check the total again"`);
      await undoAll(page);
      // A double click opens the words straight away; Escape puts them down unchanged.
      await page.dblclick(await centerOf(page, `.pdfe-mark`));
      await page.until(`document.activeElement?.classList.contains("pdfe-typing")`);
      await page.key("Escape");
      await page.until(`!document.querySelector(".pdfe-typing")`);
      assert.equal(await undoable(page), false, "nothing staged");
      // Delete, then Backspace: the note goes, one step each.
      await page.click(await centerOf(page, `.pdfe-mark`));
      await untilSaid(page, `!!document.querySelector('.pdfe-mark[data-selected]') && !document.querySelector(".pdfe-typing")`, 3_000);
      await page.key("Delete");
      await untilSaid(page, `!document.querySelector(".pdfe-mark") && window.__staged()`);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`!!document.querySelector(".pdfe-mark") && !window.__staged()`);
      // A press soon after the last on the same note is a double click (its words open): this one comes later.
      await new Promise((r) => setTimeout(r, 600));
      await page.click(await centerOf(page, `.pdfe-mark`));
      await page.until(`!!document.querySelector('.pdfe-mark[data-selected]')`);
      await page.key("Backspace");
      await untilSaid(page, `!document.querySelector(".pdfe-mark") && window.__staged()`);
      assert.deepEqual(page.said.filter((s) => !/favicon/.test(s)), []);
    } finally {
      await h.close();
    }
  });
});

// ------------------------------------------------------------------------------------------------- Layer 3 pictures

const SHOTS = process.env.PDF_SHOTS_DIR;
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, placement: "fullpage" },
  { name: "ipad-landscape", width: 1180, height: 820, coarse: true, placement: "fullpage" },
  { name: "ipad-portrait", width: 834, height: 1194, coarse: true, placement: "fullpage" },
  { name: "phone", width: 390, height: 844, coarse: true, placement: "mobile" },
];
const MODES = [
  { name: "dark", mode: "ink", theme: "dark" },
  { name: "light", mode: "paper", theme: "light" },
];
const still = (page) => page.until(`document.getAnimations().every((a) => a.playState !== "running")`).then(() => new Promise((r) => setTimeout(r, 250)));
/** What a picture's view holds to: no sideways scroll, finger targets of 44px, every floating bar inside the page. */
const audit = (page) =>
  page.run(`(() => {
    const doc = document.scrollingElement;
    const coarse = matchMedia("(pointer: coarse)").matches;
    const shown = (b) => b.getClientRects().length && getComputedStyle(b).visibility !== "hidden";
    const small = coarse ? [...document.querySelectorAll(".pdfe-pop button, .pdfe-menu button, .pdfe-pick-bar button, .dla-pdf .pdfe-zoom-pick, .pdfe-rail-toggle")].filter(shown).map((b) => b.getBoundingClientRect()).filter((r) => r.width > 0 && (r.height < 43.5 || r.width < 43.5)).length : 0;
    const pg = document.querySelector(".dla-pdf-page")?.getBoundingClientRect();
    const out = pg ? [...document.querySelectorAll(".pdfe-pop")].map((p) => p.getBoundingClientRect()).filter((r) => r.left < pg.left - 0.5 || r.right > pg.right + 0.5).length : 0;
    return { overflow: Math.max(0, Math.round(doc.scrollWidth - doc.clientWidth)), smallTargets: small, popsOutside: out };
  })()`);

describe("Iter 2D pictures", { skip: (!SHOTS && "PDF_SHOTS_DIR is not set") || RUN }, () => {
  for (const coarse of [false, true]) {
    test(`${coarse ? "finger" : "mouse"} devices: the words bar, the zoom menu, Thumbnails, Pages mid-drag, a note's actions`, async () => {
      mkdirSync(SHOTS, { recursive: true });
      const h = await harness(coarse ? COARSE_FLAGS : []);
      const { page } = h;
      const found = [];
      try {
        for (const d of DEVICES.filter((x) => x.coarse === coarse)) {
          for (const m of MODES) {
            await page.size(d.width, d.height, d.coarse);
            await page.run(`document.documentElement.dataset.mode = ${J(m.mode)}; true`);
            const base = `iter2d-${d.name}-${m.name}`;
            const o = { placement: d.placement, theme: m.theme };
            const view = { view: base };
            // 1 · the words bar over words chosen in Select.
            await openEditor(page, { ...o, fileUrl: "/f/report.pdf" });
            await pickWords(page, "Net revenue");
            await still(page);
            await page.shot(join(SHOTS, `${base}-1-markup.png`));
            view.markup = await audit(page);
            await page.run(`getSelection().removeAllRanges(); true`);
            // 2 · the zoom menu (a phone's row folds the zoom readout away, as Iter 1.5 drew it).
            if (await page.run(`(() => { const b = document.querySelector(".dla-pdf .pdfe-zoom-pick"); return !!b && b.getClientRects().length > 0; })()`)) {
              await page.click(await centerOf(page, ".dla-pdf .pdfe-zoom-pick"));
              await page.until(`!!document.querySelector(".pdfe-menu")`);
              await still(page);
              await page.shot(join(SHOTS, `${base}-2-zoom.png`));
              view.zoom = await audit(page);
              await page.key("Escape");
            }
            // 3 · Thumbnails beside the page, read (a phone has no room for it).
            await mount(page, { ...o, fileUrl: "/f/report.pdf" });
            if (await page.run(`!!document.querySelector(".pdfe-rail-toggle")`)) {
              await page.click(await centerOf(page, ".pdfe-rail-toggle"));
              await page.until(`(() => { const c = document.querySelector('.pdfe-rail-item[data-page="1"] canvas'); return c && c.width > 10; })()`);
              await page.click(await centerOf(page, `.pdfe-rail-item[data-page="1"] .pdfe-rail-page`));
              await page.until(`document.querySelector(".dla-pageno input")?.value === "2"`);
              await still(page);
              await page.shot(join(SHOTS, `${base}-3-rail.png`));
              view.rail = await audit(page);
            }
            // 4 · Pages: two chosen, one mid-drag with its line.
            await openEditor(page, { ...o, fileUrl: "/f/report.pdf" });
            await page.run(`window.__btn("Pages").click()`);
            await page.until(`document.querySelectorAll(".pdfe-thumb").length === 5`);
            await page.until(`[0, 1, 2].every((i) => { const c = document.querySelector('.pdfe-thumb[data-page="' + i + '"] canvas'); return c && c.width > 10; })`);
            await page.run(`document.querySelector('.pdfe-thumb[data-page="3"] .pdfe-thumb-check input').click(); document.querySelector('.pdfe-thumb[data-page="4"] .pdfe-thumb-check input').click(); true`);
            await page.until(`!!document.querySelector(".pdfe-pick-bar")`);
            // From its grip: a finger's way (a mouse may press anywhere on the page).
            const from = await centerOf(page, `.pdfe-thumb[data-page="0"] .pdfe-thumb-grip`);
            const to = await page.run(`(() => { const r = document.querySelector('.pdfe-thumb[data-page="2"]').getBoundingClientRect(); const across = Math.abs(r.top - document.querySelector('.pdfe-thumb[data-page="0"]').getBoundingClientRect().top) < 4; return across ? { x: Math.round(r.right - 6), y: Math.round(r.top + r.height / 3) } : { x: Math.round(r.left + r.width / 2), y: Math.round(r.bottom - 6) }; })()`);
            await page.press(from);
            for (let k = 1; k <= 6; k++) await page.moveTo({ x: from.x + Math.round(((to.x - from.x) * k) / 6), y: from.y + Math.round(((to.y - from.y) * k) / 6) });
            await page.until(`!!document.querySelector(".pdfe-thumb[data-drop]")`).catch(async (e) => {
              const hit = await page.run(`(() => { const el = document.elementFromPoint(${from.x}, ${from.y}); const chain = []; for (let n = el; n && chain.length < 6; n = n.parentElement) chain.push((n.className?.baseVal ?? n.className) || n.tagName); return { chain, grip: window.__box(".pdfe-thumb[data-page='0'] .pdfe-thumb-grip"), from: ${J(from)}, to: ${J(to)}, log: window.__log.filter((x) => x[1] !== "pointermove" || x[2] === "mouse").slice(-24), list: { ...document.querySelector(".pdfe-thumbs").dataset }, lifted: !!document.querySelector(".pdfe-thumb[data-lifted]") }; })()`);
              throw new Error(`${e.message}\n${JSON.stringify(hit)}`);
            });
            await new Promise((r) => setTimeout(r, 250));
            await page.shot(join(SHOTS, `${base}-4-pages.png`));
            view.pages = await audit(page);
            await page.release(to);
            await page.until(`window.__staged()`);
            // 5 · a file's own note chosen: its Edit and Delete over it.
            await openEditor(page, { ...o, fileUrl: "/f/noted.pdf" });
            await page.until(`!!document.querySelector(".pdfe-mark")`, 30_000);
            await page.click(await centerOf(page, ".pdfe-mark"));
            await page.until(`!!document.querySelector(".pdfe-pop")`);
            await still(page);
            await page.shot(join(SHOTS, `${base}-5-note.png`));
            view.note = await audit(page);
            found.push(view);
            await page.run(`window.__m.dispose(); true`);
          }
        }
      } finally {
        writeFileSync(join(SHOTS, `iter2d-manifest-${coarse ? "finger" : "mouse"}.json`), JSON.stringify(found, null, 2));
        await h.close();
      }
      for (const f of found) {
        for (const k of ["markup", "zoom", "rail", "pages", "note"]) {
          const a = f[k];
          if (!a) continue;
          assert.equal(a.overflow, 0, `${f.view} ${k}: horizontal overflow`);
          assert.equal(a.smallTargets, 0, `${f.view} ${k}: finger targets under 44px`);
          assert.equal(a.popsOutside, 0, `${f.view} ${k}: a floating bar runs past the page`);
        }
      }
    });
  }
});
