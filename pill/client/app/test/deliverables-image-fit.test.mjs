// `#19139` (`itm_01M9ZRSNGB18F80ET60N0HDC8C`): a picture deliverable was a blank canvas under its tools. The view was a
// grid whose implicit track took the picture's natural height (756px for a 1344×756 photo, 1024px for a 1024×1024
// PNG); the scaled stage shrank about that track's middle and landed wholly below the view's clip and the card's 152px
// crop. Checked here by behaviour, in a real headless Chrome (the adapter built by Vite as the app builds it, under the
// app's own CSS):
//
//   - the fit: a 1344×756 JPG and a 1024×1024 PNG fitted whole and centred inside a card's 152px crop (132px on a
//     phone) and a 600×400 panel; a 64×64 icon never past 1:1; an SVG fitted; a resize fits again;
//   - the stage is out of flow: the view's size is the crop's or the panel's, never the picture's;
//   - while the picture opens, an opaque wait surface stands where it will be and the stage is hidden (never an
//     unscaled flash); it goes once the picture has its size and its fit;
//   - pan, zoom and annotate (`#19158`: no Mark button; with Notes open a click pins, a drag boxes, Space-drag pans):
//     a point and a box marked on a zoomed and panned picture land exactly where clicked, and the active selection is
//     drawn back over the same pixels; pins and a point stay their own size at a small fit (`--dla-zoom`, `#19441`);
//   - a card's crop is a tool-free glimpse for every adapter (spec 11.1); outside a card the tools stay.

import { after, afterEach, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const CSS = readFileSync(resolve(SRC, "deliverables/adapters/adapters.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const J = JSON.stringify;

const [fit] = await loadMany(["deliverables/adapters/imageFit"]);

// ------------------------------------------------------------------------------------------------ pure rules

describe("the fit and the stage's transform", () => {
  const near = (a, b, msg) => assert.ok(Math.abs(a - b) < 1e-9, `${msg}: ${a} ≈ ${b}`);
  test("a 1344×756 JPG and a 1024×1024 PNG fit a card's 152px crop edge to edge, and a 600×400 panel with its margin", () => {
    near(fit.fitZoomFor({ w: 1344, h: 756 }, 592, 152, 0), 152 / 756, "JPG in a card");
    near(fit.fitZoomFor({ w: 1024, h: 1024 }, 592, 152, 0), 152 / 1024, "PNG in a card");
    near(fit.fitZoomFor({ w: 1344, h: 756 }, 382, 132, 0), 132 / 756, "JPG in a phone's card");
    near(fit.fitZoomFor({ w: 1344, h: 756 }, 600, 400), 576 / 1344, "JPG in a panel (width bound)");
    near(fit.fitZoomFor({ w: 1024, h: 1024 }, 600, 400), 376 / 1024, "PNG in a panel (height bound)");
    assert.equal(fit.FIT_PAD, 24);
  });
  test("a small icon is never drawn past 1:1; a view with no room yet gives the least zoom, never NaN", () => {
    assert.equal(fit.fitZoomFor({ w: 64, h: 64 }, 600, 400), 1);
    assert.equal(fit.fitZoomFor({ w: 64, h: 64 }, 592, 152, 0), 1);
    assert.equal(fit.fitZoomFor({ w: 1344, h: 756 }, 0, 0), fit.ZOOM_MIN);
    assert.equal(fit.fitZoomFor({ w: 1344, h: 756 }, 0, 0, 0), fit.ZOOM_MIN);
    assert.equal(fit.fitZoomFor({ w: 1, h: 1 }, 1e9, 1e9, 0), 1);
  });
  test("Step 4 P2-1: a fit below ZOOM_MIN is kept (a phone photo, a page screenshot), never floored at 0.05", () => {
    near(fit.fitZoomFor({ w: 3024, h: 4032 }, 592, 152, 0), 152 / 4032, "a portrait phone photo in a card");
    near(fit.fitZoomFor({ w: 3024, h: 4032 }, 350, 132, 0), 132 / 4032, "and in a phone's card");
    near(fit.fitZoomFor({ w: 1440, h: 9000 }, 733, 152, 0), 152 / 9000, "a full-page screenshot in a card");
    assert.ok(fit.fitZoomFor({ w: 1440, h: 9000 }, 733, 152, 0) < fit.ZOOM_MIN);
    assert.equal(fit.fitZoomFor({ w: 3024, h: 4032 }, -10, 152, 0), fit.ZOOM_MIN, "no room: the least zoom");
  });
  test("Step 4 P2-1: zooming out of a fit below ZOOM_MIN never zooms in; elsewhere ZOOM_MIN and ZOOM_MAX bound it", () => {
    const f = 152 / 9000;
    assert.equal(fit.zoomStep(f, 0.8, f), f, "out from the fit: stays at the fit, never up to 0.05");
    assert.ok(fit.zoomStep(f, 0.8, f) <= f);
    near(fit.zoomStep(f, 1.25, f), f * 1.25, "in from the fit");
    assert.ok(fit.zoomStep(f * 1.25, 0.8, f) >= f && fit.zoomStep(f * 1.25, 0.8, f) <= f * 1.25, "back out, no lower than the fit");
    assert.equal(fit.zoomStep(0.06, 0.8, 0.5), fit.ZOOM_MIN, "a fit above ZOOM_MIN: ZOOM_MIN is the floor");
    // `#19502`: an unfitted super-tall picture left at 0.02 when its view grew taller (its fit now 0.5): zooming out
    // never steps it UP to ZOOM_MIN; it stays where it is.
    assert.equal(fit.zoomStep(0.02, 0.8, 0.5), 0.02, "out from below ZOOM_MIN: never up");
    assert.ok(fit.zoomStep(0.02, 0.8, 0.5) <= 0.02);
    near(fit.zoomStep(0.02, 1.25, 0.5), 0.025, "in from below ZOOM_MIN still zooms in");
    assert.equal(fit.zoomStep(15, 1.25, 1), fit.ZOOM_MAX);
  });
  test("the stage is centred on the view, then panned in screen pixels, then scaled about its own centre", () => {
    assert.equal(fit.stageTransform({ x: 0, y: 0 }, 0.5), "translate(-50%, -50%) translate(0px, 0px) scale(0.5)");
    assert.equal(fit.stageTransform({ x: 12, y: -8 }, 2), "translate(-50%, -50%) translate(12px, -8px) scale(2)");
  });
});

describe("the picture's CSS", () => {
  test("the view is no grid and the stage is out of flow at its centre", () => {
    const view = /\.dla-viewport\{([^}]*)\}/.exec(CSS)?.[1] ?? "";
    assert.doesNotMatch(view, /display:grid|place-items/, "no grid track for the picture's size to stretch");
    assert.match(view, /position:relative/);
    assert.match(view, /overflow:clip/);
    const stage = /\.dla-stage\{([^}]*)\}/.exec(CSS)?.[1] ?? "";
    for (const d of ["position:absolute", "top:50%", "left:50%", "transform-origin:center center"]) assert.ok(stage.includes(d), d);
    assert.match(CSS, /\.dla-stage\[data-wait\]\{visibility:hidden\}/);
    assert.match(CSS, /\.dla-image\[data-placement="inline"\] \.dla-viewport\{min-height:0;height:100%\}/);
  });
  test("a card's crop hides every adapter's tools, by one rule", () => {
    assert.match(CSS, /\.dla\[data-placement="inline"\] \.dla-tools\{display:none\}/);
    assert.doesNotMatch(CSS, /:is\(\.dla-md,\.dla-html\) \.dla-tools/);
  });
});

// ------------------------------------------------------------------------------------------------ in Chrome

/** A headless Chrome on one page, spoken to over its debugging protocol; `mouse` sends real input. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1200,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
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
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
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
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 900, deviceScaleFactor: 1, mobile: false }, sessionId);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  /** A real mouse: `press` at the first point, `move` through the rest, `release` at the last. */
  const drag = async (points) => {
    const [first, ...rest] = points;
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: first.x, y: first.y }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x: first.x, y: first.y, button: "left", buttons: 1, clickCount: 1 }, sessionId);
    for (const p of rest) await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y, button: "left", buttons: 1 }, sessionId);
    const last = rest.at(-1) ?? first;
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: last.x, y: last.y, button: "left", buttons: 0, clickCount: 1 }, sessionId);
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  /** The page's own DevTools domain, for real input a test needs beyond `drag` (a finger's, a touch screen's). */
  const cdp = (method, params = {}) => send(method, params, sessionId);
  return { run, until, drag, cdp, close, said };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import ${J(resolve(SRC, "thread/thread-lineage.css"))};
import { imageAdapter } from ${J(resolve(SRC, "deliverables/adapters/ImageAdapter.tsx"))};

const revision = { id: "rev_i", deliverable: "del_i", seq: 1, state: "committed", parents: [], actor: { kind: "hub" }, created_at: 0, byte_size: 1000 };

/** A card as a thread and the Inbox draw one (its 152px crop; 132px in a phone's frame), or a panel of width by height. */
function frame(placement: "inline" | "panel", width: number, height: number, phone: boolean) {
  const el = document.createElement("div");
  el.style.cssText = "position:relative;margin:16px";
  if (phone) el.className = "phn";
  if (placement === "inline") {
    el.innerHTML = '<article class="dlc" style="width:' + width + 'px;background:var(--u-panel);border-radius:12px"><header class="dlc-head"><span class="dlc-name">picture</span></header><div class="dlc-crop"><div class="dlc-crop-in"><div class="t-host" style="height:100%"></div></div></div></article>';
  } else {
    el.innerHTML = '<div class="t-frame" style="width:' + width + 'px;height:' + height + 'px;display:flex;flex-direction:column;border:1px solid var(--u-line)"><div class="t-host" style="flex:1 1 0;min-height:0"></div></div>';
  }
  document.body.append(el);
  return { el, host: el.querySelector(".t-host") as HTMLElement };
}

function mount(o: { placement: "inline" | "panel"; url: string; name: string; type: string; width?: number; height?: number; phone?: boolean; notes?: any[] }) {
  const f = frame(o.placement, o.width ?? 600, o.height ?? 400, !!o.phone);
  const [url, setUrl] = createSignal(o.url);
  const [active, setActive] = createSignal<any>(null);
  const [notesOpen, setNotesOpen] = createSignal(false);
  const anchors: any[] = [];
  const selects: any[] = [];
  const deliverable = { id: "del_i", name: o.name, media_type: o.type, source: { kind: "artifact", attachment: "att_i" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
  const A: any = imageAdapter.Component;
  const dispose = render(
    () => (
      <A deliverable={deliverable} revision={revision} fileUrl={url()} placement={o.placement} theme="dark" dimPaper={false} readOnly={false} notes={o.notes ?? []} selectedNoteId={null} activeSelection={active()} notesOpen={notesOpen()} onSelectAnchor={(s: any) => anchors.push(s)} onNoteSelect={(id: any) => selects.push(id)} onSaveStateChange={() => {}} />
    ),
    f.host,
  );
  return { el: f.el, setUrl, setActive, setNotesOpen, anchors, selects, dispose: () => (dispose(), f.el.remove()) };
}

(window as any).__t = { mount };
(window as any).__ready = true;
`;

const HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  /** A picture drawn here, as a blob: address (rasters are drawn straight from their address). */
  window.__make = (w, h, type, transparent) => new Promise((res) => {
    const c = document.createElement("canvas");
    c.width = w; c.height = h;
    const g = c.getContext("2d");
    if (!transparent) {
      const gr = g.createLinearGradient(0, 0, w, h);
      gr.addColorStop(0, "#0f2a4a"); gr.addColorStop(1, "#d9a441");
      g.fillStyle = gr; g.fillRect(0, 0, w, h);
    }
    g.fillStyle = "#e5484d";
    g.beginPath(); g.arc(w / 2, h / 2, Math.min(w, h) / 3, 0, Math.PI * 2); g.fill();
    c.toBlob((b) => res(URL.createObjectURL(b)), type, 0.9);
  });
  window.__box = (e) => (e ? (({ top, bottom, left, right, width, height }) => ({ top, bottom, left, right, width, height }))(e.getBoundingClientRect()) : null);
  window.__shown = (e) => !!e && getComputedStyle(e).display !== "none" && getComputedStyle(e).visibility !== "hidden" && e.getBoundingClientRect().height > 0;
  window.__geo = (t) => {
    const q = (s) => t.el.querySelector(s);
    const img = q("img.dla-img");
    return {
      crop: __box(q(".dlc-crop")),
      view: __box(q(".dla-viewport")),
      img: __box(img),
      natural: img && img.naturalWidth ? { w: img.naturalWidth, h: img.naturalHeight } : null,
      stageShown: __shown(q(".dla-stage")),
      stageWait: q(".dla-stage")?.hasAttribute("data-wait") ?? null,
      wait: __shown(q(".dla-img-wait")),
      waitBox: __box(q(".dla-img-wait")),
      waitRole: q(".dla-img-wait")?.getAttribute("role") ?? null,
      waitBg: q(".dla-img-wait") ? getComputedStyle(q(".dla-img-wait")).backgroundColor : null,
      toolsShown: __shown(q(".dla-tools")),
      readout: q(".dla-readout")?.textContent ?? null,
      notice: q(".dla-notice-t")?.textContent ?? null,
    };
  };
  window.__press = (t, label) => {
    const b = [...t.el.querySelectorAll("button.dla-tool")].find((x) => x.textContent.trim() === label || x.getAttribute("aria-label") === label || x.title === label);
    if (!b) return false;
    b.click();
    return true;
  };
  true;
`;

const SVG_SIZED = `<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600" viewBox="0 0 800 600"><rect width="800" height="600" fill="#3a6ea5"/><circle cx="400" cy="300" r="200" fill="#d9a441"/></svg>`;
const SVG_VIEWBOX = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 100"><rect width="400" height="100" fill="#3a6ea5"/><circle cx="200" cy="50" r="40" fill="#d9a441"/></svg>`;

/** The entry built by Vite inside the app (so its imports resolve), served with `/hang/…` (never answered) and `/svg/…`. */
async function harness() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlimg-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlimg-out-"));
  const hung = new Set();
  let server;
  let page;
  const close = async () => {
    await page?.close();
    for (const res of hung) res.destroy();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"></head><body><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      if (path.startsWith("/hang/")) {
        hung.add(res);
        res.on("close", () => hung.delete(res));
        return;
      }
      if (path === "/svg/sized.svg") return void res.writeHead(200, { "content-type": "image/svg+xml" }).end(SVG_SIZED);
      if (path === "/svg/viewbox.svg") return void res.writeHead(200, { "content-type": "image/svg+xml" }).end(SVG_VIEWBOX);
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`);
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close, release: () => [...hung].forEach((r) => r.destroy()) };
}

/** `a` lies inside `b`, to within a pixel. */
const inside = (a, b) => a.top >= b.top - 1 && a.bottom <= b.bottom + 1 && a.left >= b.left - 1 && a.right <= b.right + 1;
const centre = (r) => ({ x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 });
const close1 = (a, b, msg, tol = 1) => assert.ok(Math.abs(a - b) <= tol, `${msg}: ${a} vs ${b}`);

/** A touch screen or not: the engine's own touch input, and every pointer a finger's to the CSS. */
async function touchScreen(page, on) {
  await page.cdp("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await page.cdp("Emulation.setEmulatedMedia", { features: on ? [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] : [] });
}

describe("#19139: the picture in a card, a panel and while it opens, in Chrome", () => {
  let page;
  let h;

  before(async () => {
    h = await harness();
    page = h.page;
    await page.run(`(async () => {
      window.__jpg = await __make(1344, 756, "image/jpeg", false);
      window.__png = await __make(1024, 1024, "image/png", true);
      window.__icon = await __make(64, 64, "image/png", true);
      window.__tall = await __make(1440, 9000, "image/png", false);
      return true;
    })()`);
  });
  after(async () => {
    await h?.close();
  });
  afterEach(async () => {
    await page.run(`(window.__m?.dispose(), window.__m = null, true)`);
    h.release();
  });

  /** Mounts, waits for the picture to be shown, and gives its geometry. */
  const shown = async (opts) => {
    await page.run(`(window.__m = __t.mount(${opts}), true)`);
    await page.until(`(() => { const g = __geo(__m); return g.natural && g.stageShown && !g.wait; })()`);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    return page.run(`__geo(__m)`);
  };

  for (const [label, url, nat, phone] of [
    ["a 1344×756 JPG", "__jpg", { w: 1344, h: 756 }, false],
    ["a 1024×1024 transparent PNG", "__png", { w: 1024, h: 1024 }, false],
    ["a 1344×756 JPG on a phone (132px crop)", "__jpg", { w: 1344, h: 756 }, true],
  ]) {
    test(`${label} in a card: fitted whole inside the crop, centred, no tools`, async () => {
      const g = await shown(`{ placement: "inline", url: ${url}, name: "pic", type: "image/png", width: ${phone ? 390 : 600}, phone: ${phone} }`);
      assert.deepEqual(g.natural, nat);
      const cropH = phone ? 132 : 152;
      close1(g.crop.height, cropH, "the crop keeps its height");
      // The view is the crop: never the picture's natural height, never the 240px floor.
      close1(g.view.height, cropH, "the view's height is the crop's");
      assert.ok(inside(g.view, g.crop), `the view inside the crop ${J(g)}`);
      assert.ok(inside(g.img, g.view), `the picture wholly inside the view ${J(g)}`);
      assert.ok(g.img.height > cropH * 0.9 || g.img.width > g.view.width * 0.9, `the picture fills the crop one way ${J(g)}`);
      close1(centre(g.img).x, centre(g.view).x, "centred across");
      close1(centre(g.img).y, centre(g.view).y, "centred down");
      assert.equal(g.toolsShown, false, "a card's crop has no tools");
    });
  }

  test("a 1344×756 JPG and a 1024×1024 PNG in a 600×400 panel: fitted with its margin, centred, the tools there", async () => {
    for (const [url, z] of [
      ["__jpg", 576 / 1344],
      ["__png", (400 - 32 - 24) / 1024],
    ]) {
      const g = await shown(`{ placement: "panel", url: ${url}, name: "pic", type: "image/png", width: 600, height: 400 }`);
      assert.equal(g.toolsShown, true, "a panel has its tools");
      assert.ok(inside(g.img, g.view), `inside ${J(g)}`);
      close1(centre(g.img).x, centre(g.view).x, "centred across");
      close1(centre(g.img).y, centre(g.view).y, "centred down");
      // The view's own height is what the tools leave (the frame's 400px less its border and the tools' row).
      const want = Math.min((g.view.width - 24) / g.natural.w, (g.view.height - 24) / g.natural.h, 1);
      close1(g.img.width, g.natural.w * want, "fitted to the view", 1.5);
      assert.ok(Math.abs(want - z) < 0.06, `about the zoom expected (${want} vs ${z})`);
      await page.run(`(window.__m.dispose(), true)`);
    }
  });

  test("Step 4 P2-1: a 1440×9000 page screenshot shows whole in a card (zoom under 5%), and zooming out keeps it so", async () => {
    let g = await shown(`{ placement: "inline", url: __tall, name: "page.png", type: "image/png", width: 600 }`);
    assert.deepEqual(g.natural, { w: 1440, h: 9000 });
    assert.ok(inside(g.img, g.view), `whole inside the crop ${J(g)}`);
    close1(g.img.height, g.view.height, "its height is the crop's");
    assert.ok(g.img.height / 9000 < 0.05, "fitted below ZOOM_MIN");
    const before = g.img.height;
    // Zoom out with the keyboard (the card has no tools): it stays fitted, never jumps up to 5%.
    await page.run(`(() => { const v = __m.el.querySelector(".dla-viewport"); for (let i = 0; i < 3; i++) v.dispatchEvent(new KeyboardEvent("keydown", { key: "-", bubbles: true })); return true; })()`);
    await page.run(`__sleep(50)`);
    g = await page.run(`__geo(__m)`);
    assert.ok(g.img.height <= before + 0.5, `never bigger after zooming out (${before} -> ${g.img.height})`);
    assert.ok(inside(g.img, g.view), `still whole ${J(g)}`);
  });

  test("a 64×64 icon is shown at 1:1, never blown up; an SVG with a size and one with only a viewBox are fitted", async () => {
    let g = await shown(`{ placement: "panel", url: __icon, name: "icon.png", type: "image/png" }`);
    close1(g.img.width, 64, "1:1 wide");
    close1(g.img.height, 64, "1:1 tall");
    assert.match(g.readout, /100%/);
    await page.run(`(window.__m.dispose(), true)`);
    g = await shown(`{ placement: "inline", url: "/svg/sized.svg", name: "drawing.svg", type: "image/svg+xml" }`);
    assert.deepEqual(g.natural, { w: 800, h: 600 });
    assert.ok(inside(g.img, g.view) && g.img.height > 140, `the SVG fills the crop ${J(g)}`);
    await page.run(`(window.__m.dispose(), true)`);
    g = await shown(`{ placement: "panel", url: "/svg/viewbox.svg", name: "wide.svg", type: "image/svg+xml" }`);
    assert.ok(g.img.width > 10 && g.img.height > 2, `an SVG with no size of its own is still drawn ${J(g)}`);
    assert.ok(inside(g.img, g.view), `and inside its view ${J(g)}`);
    close1(g.img.width / g.img.height, 4, "its viewBox's shape", 0.1);
  });

  test("a resize fits again while fitted", async () => {
    let g = await shown(`{ placement: "panel", url: __jpg, name: "pic.jpg", type: "image/jpeg", width: 600, height: 400 }`);
    const before = g.img.width;
    await page.run(`(() => { const f = __m.el.querySelector(".t-frame"); f.style.width = "900px"; f.style.height = "600px"; return true; })()`);
    await page.until(`__geo(__m).img.width > ${before + 100}`);
    g = await page.run(`__geo(__m)`);
    const want = Math.min((g.view.width - 24) / 1344, (g.view.height - 24) / 756, 1);
    close1(g.img.width, 1344 * want, "fitted to the larger view", 1.5);
    close1(centre(g.img).y, centre(g.view).y, "still centred");
  });

  test("while the picture opens: an opaque wait surface over the view, the stage hidden; then the picture, fitted", async () => {
    for (const placement of ["inline", "panel"]) {
      await page.run(`(window.__m = __t.mount({ placement: ${J(placement)}, url: "/hang/pic.jpg", name: "pic.jpg", type: "image/jpeg" }), true)`);
      await page.until(`__geo(__m).wait`);
      await page.run(`__sleep(200)`);
      let g = await page.run(`__geo(__m)`);
      assert.equal(g.wait, true);
      assert.equal(g.waitRole, "status");
      assert.equal(g.stageWait, true, "the stage waits for the size");
      assert.equal(g.stageShown, false, "and is not seen (no unscaled flash)");
      assert.ok(inside(g.waitBox, g.view), `the wait surface inside the view ${J(g)}`);
      if (placement === "inline") close1(g.waitBox.height, g.view.height, "edge to edge in a card");
      assert.doesNotMatch(g.waitBg, /rgba\(.*,\s*0\)$/, `opaque: ${g.waitBg}`);
      await page.run(`(__m.setUrl(__jpg), true)`);
      await page.until(`(() => { const g = __geo(__m); return g.natural && g.stageShown && !g.wait; })()`);
      g = await page.run(`__geo(__m)`);
      assert.equal(g.stageWait, false);
      assert.ok(inside(g.img, g.view), `fitted once shown ${J(g)}`);
      await page.run(`(window.__m.dispose(), window.__m = null, true)`);
      h.release();
    }
  });

  test("a picture that can't be drawn says so, with no wait surface left behind", async () => {
    await page.run(`(window.__m = __t.mount({ placement: "panel", url: "data:image/png;base64,AAAA", name: "bad.png", type: "image/png" }), true)`);
    await page.until(`!!__geo(__m).notice`);
    const g = await page.run(`__geo(__m)`);
    assert.equal(g.notice, "This picture can’t be shown");
    assert.equal(g.wait, false);
  });

  test("zoomed and panned: a point and a box marked land where clicked, and the selection is drawn back on them", async () => {
    let g = await shown(`{ placement: "panel", url: __jpg, name: "pic.jpg", type: "image/jpeg", width: 900, height: 600 }`);
    await page.run(`(__press(__m, "Zoom in"), __press(__m, "Zoom in"), true)`);
    await page.run(`__sleep(50)`);
    const zoomed = await page.run(`__geo(__m)`);
    close1(zoomed.img.width, g.img.width * 1.5625, "zoomed by 1.25 twice", 1.5);
    close1(centre(zoomed.img).x, centre(g.view).x, "zoomed about the centre");
    // Pan by a real drag.
    const c = centre(g.view);
    await page.drag([c, { x: c.x + 30, y: c.y + 20 }, { x: c.x + 60, y: c.y + 40 }]);
    await page.run(`__sleep(50)`);
    g = await page.run(`__geo(__m)`);
    close1(centre(g.img).x, c.x + 60, "panned across");
    close1(centre(g.img).y, c.y + 40, "panned down");
    // No Mark button any more: Notes open makes the picture annotate.
    assert.equal(await page.run(`[...__m.el.querySelectorAll(".dla-tool")].some((b) => b.textContent === "Mark")`), false, "no Mark button");
    // Reading, a drag pans and marks nothing.
    await page.drag([c, { x: c.x + 2, y: c.y + 2 }]);
    assert.equal((await page.run(`__m.anchors`)).length, 0, "reading: no anchor");
    g = await page.run(`__geo(__m)`);
    // Mark a point at a quarter across and three quarters down the picture, inside the view.
    await page.run(`(__m.setNotesOpen(true), true)`);
    await page.run(`__sleep(30)`);
    assert.equal(await page.run(`__m.el.querySelector(".dla-viewport").hasAttribute("data-annotating")`), true);
    const vis = { left: Math.max(g.img.left, g.view.left), top: Math.max(g.img.top, g.view.top), right: Math.min(g.img.right, g.view.right), bottom: Math.min(g.img.bottom, g.view.bottom) };
    const at = (fx, fy) => ({ x: g.img.left + fx * g.img.width, y: g.img.top + fy * g.img.height });
    const fx = (vis.left + (vis.right - vis.left) * 0.3 - g.img.left) / g.img.width;
    const fy = (vis.top + (vis.bottom - vis.top) * 0.7 - g.img.top) / g.img.height;
    const p = at(fx, fy);
    await page.drag([p]);
    let anchors = await page.run(`__m.anchors`);
    assert.equal(anchors.length, 1, J(anchors));
    assert.equal(anchors[0].kind, "geometry");
    close1(anchors[0].x, fx, "the point across", 0.002);
    close1(anchors[0].y, fy, "the point down", 0.002);
    assert.equal(anchors[0].w, 0);
    assert.equal(anchors[0].h, 0);
    // Drawn back: a point is a ring centred on the very pixel clicked, its own 14px at any zoom (`#19441`).
    await page.run(`(__m.setActive(__m.anchors[0]), true)`);
    await page.until(`!!__m.el.querySelector(".dla-sel")`);
    const sel = await page.run(`__box(__m.el.querySelector(".dla-sel"))`);
    close1(sel.left + sel.width / 2, p.x, "the selection across", 1.5);
    close1(sel.top + sel.height / 2, p.y, "the selection down", 1.5);
    close1(sel.width, 14, "a point's ring keeps its size on screen", 1);
    // A box dragged from one point to another.
    const fx2 = fx + ((vis.right - vis.left) * 0.2) / g.img.width;
    const fy2 = fy - ((vis.bottom - vis.top) * 0.3) / g.img.height;
    const q = at(fx2, fy2);
    await page.drag([p, { x: (p.x + q.x) / 2, y: (p.y + q.y) / 2 }, q]);
    anchors = await page.run(`__m.anchors`);
    assert.equal(anchors.length, 2, J(anchors));
    close1(anchors[1].x, Math.min(fx, fx2), "the box's left", 0.002);
    close1(anchors[1].y, Math.min(fy, fy2), "the box's top", 0.002);
    close1(anchors[1].w, Math.abs(fx2 - fx), "the box's width", 0.002);
    close1(anchors[1].h, Math.abs(fy2 - fy), "the box's height", 0.002);
    await page.run(`(__m.setActive(__m.anchors[1]), true)`);
    await page.run(`__sleep(30)`);
    const box = await page.run(`__box(__m.el.querySelector(".dla-sel"))`);
    // Its corner is the marked one; its size the marked one's (give or take its 2px border each side).
    close1(box.left, Math.min(p.x, q.x), "drawn box left", 1.5);
    close1(box.top, Math.min(p.y, q.y), "drawn box top", 1.5);
    close1(box.width, Math.abs(q.x - p.x), "drawn box width", 5);
    close1(box.height, Math.abs(q.y - p.y), "drawn box height", 5);
  });

  test("`#19441`: at a small zoom a note's numbered pin and a box's outline keep their size on screen", async () => {
    const note = { id: "dnt_1", deliverable: "del_i", revision: "rev_i", selector: { kind: "geometry", x: 0.5, y: 0.5, w: 0, h: 0 }, body: "Here", author: { kind: "member", member: "mem_1" }, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
    const boxNote = { ...note, id: "dnt_2", selector: { kind: "geometry", x: 0.1, y: 0.1, w: 0.3, h: 0.3 }, number: 2 };
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ placement: "panel", url: __jpg, name: "pic.jpg", type: "image/jpeg", width: 600, height: 400, notes: ${J([note, boxNote])} }), true)`);
    await page.until(`(() => { const g = __geo(__m); return g.natural && g.stageShown && !g.wait; })()`);
    for (let i = 0; i < 9; i++) await page.run(`(__press(__m, "Zoom out"), true)`);
    await page.run(`__sleep(50)`);
    const r = await page.run(`(() => {
      const z = Number(getComputedStyle(__m.el.querySelector(".dla-stage")).getPropertyValue("--dla-zoom"));
      const n = [...__m.el.querySelectorAll(".dla-pin-n")].map((e) => __box(e));
      const b = getComputedStyle(__m.el.querySelector('.dla-pin[data-shape="box"]')).borderTopWidth;
      return { z, n, b };
    })()`);
    assert.ok(r.z > 0 && r.z < 0.15, `zoomed well out: ${r.z}`);
    for (const n of r.n) close1(n.height, 22, "a pin's number stays 22px tall", 1.5);
    close1(parseFloat(r.b) * r.z, 2, "a box's outline is 2px on screen", 0.5);
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
  });

  test("`#19158` P2-5: with Notes open two fingers pan and pinch the picture and never mark; one finger's tap pins", async () => {
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ placement: "panel", url: __jpg, name: "pic.jpg", type: "image/jpeg", width: 600, height: 400 }), true)`);
    await page.until(`(() => { const g = __geo(__m); return g.natural && g.stageShown && !g.wait; })()`);
    await page.run(`(__m.setNotesOpen(true), true)`);
    const v = await page.run(`__box(__m.el.querySelector(".dla-viewport"))`);
    const c = { x: (v.left + v.right) / 2, y: (v.top + v.bottom) / 2 };
    const ev = (type, id, x, y, primary) => `__m.el.querySelector(".dla-viewport").dispatchEvent(new PointerEvent(${J(type)}, { bubbles: true, pointerType: "touch", pointerId: ${id}, isPrimary: ${primary}, button: 0, clientX: ${x}, clientY: ${y} }))`;
    const z0 = await page.run(`Number(getComputedStyle(__m.el.querySelector(".dla-stage")).getPropertyValue("--dla-zoom"))`);
    // Two fingers 40px apart spread to 160px and move right 30px together.
    // Each event in a tick of its own, as fingers' come.
    const seq = async (events) => {
      for (const e of events) {
        await page.run(`(${e}, true)`);
        await page.run(`__sleep(20)`);
      }
    };
    await seq([ev("pointerdown", 1, c.x - 20, c.y, true), ev("pointerdown", 2, c.x + 20, c.y, false), ev("pointermove", 1, c.x - 50, c.y, true), ev("pointermove", 2, c.x + 110, c.y, false), ev("pointerup", 2, c.x + 110, c.y, false), ev("pointerup", 1, c.x - 50, c.y, true)]);
    await page.run(`__sleep(50)`);
    const z1 = await page.run(`Number(getComputedStyle(__m.el.querySelector(".dla-stage")).getPropertyValue("--dla-zoom"))`);
    assert.ok(z1 > z0 * 3, `pinched in: ${z0} → ${z1}`);
    assert.equal((await page.run(`__m.anchors`)).length, 0, "a pinch never marks");
    // A finger the browser took over (pointercancel) marks nothing either.
    await seq([ev("pointerdown", 3, c.x, c.y, true), ev("pointercancel", 3, c.x, c.y, true)]);
    assert.equal((await page.run(`__m.anchors`)).length, 0, "a cancelled press never marks");
    // One finger's tap pins.
    await seq([ev("pointerdown", 4, c.x, c.y, true), ev("pointerup", 4, c.x, c.y, true)]);
    const anchors = await page.run(`__m.anchors`);
    assert.equal(anchors.length, 1, J(anchors));
    assert.equal(anchors[0].w, 0, "a point");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
  });

  test("#44546 N3: a finger's press on a pin's invisible reach is the picture's (a drag boxes, a tap opens the note); on its painted number, the pin's", async () => {
    const note = { id: "dnt_r", deliverable: "del_i", revision: "rev_i", selector: { kind: "geometry", x: 0.5, y: 0.5, w: 0, h: 0 }, body: "Here", author: { kind: "member", member: "mem_1" }, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ placement: "panel", url: __jpg, name: "pic.jpg", type: "image/jpeg", width: 600, height: 400, notes: ${J([note])} }), true)`);
    await page.until(`(() => { const g = __geo(__m); return g.natural && g.stageShown && !g.wait; })()`);
    await page.run(`(__m.setNotesOpen(true), true)`);
    await page.run(`__sleep(50)`);
    // The point's own spot (its pin is 0 by 0 there) and its painted number.
    const at = await page.run(`(() => { const p = __m.el.querySelector(".dla-pin").getBoundingClientRect(), n = __m.el.querySelector(".dla-pin-n").getBoundingClientRect(); return { x: p.left, y: p.top, nx: n.left + n.width / 2, ny: n.top + n.height / 2 }; })()`);
    assert.ok(Math.abs(at.nx - at.x) < 1.5 && Math.abs(at.ny - at.y) < 1.5, `the number stands on its point: ${J(at)}`);
    // Each event on what a finger's hit lands on: the pin's button (its reach, 16px right of the point: off the 22px
    // number) or the number itself, bubbling to the picture's view as a real press does.
    const ev = (on, type, id, x, y) => `__m.el.querySelector(${J(on)}).dispatchEvent(new PointerEvent(${J(type)}, { bubbles: true, cancelable: true, pointerType: "touch", pointerId: ${id}, isPrimary: true, button: 0, clientX: ${x}, clientY: ${y} }))`;
    const seq = async (events) => {
      for (const e of events) {
        await page.run(`(${e}, true)`);
        await page.run(`__sleep(20)`);
      }
    };
    const rx = at.x + 16, ry = at.y;
    // A drag from the reach boxes the picture, as from anywhere on it; it opens no note.
    await seq([ev(".dla-pin", "pointerdown", 11, rx, ry), ev(".dla-pin", "pointermove", 11, rx + 80, ry + 60), ev(".dla-pin", "pointerup", 11, rx + 80, ry + 60)]);
    let got = await page.run(`({ anchors: __m.anchors, selects: __m.selects })`);
    assert.equal(got.anchors.length, 1, `a drag from a pin's reach boxes: ${J(got)}`);
    assert.ok(got.anchors[0].w > 0 && got.anchors[0].h > 0, `a box, not a point: ${J(got.anchors[0])}`);
    assert.deepEqual(got.selects, [], "a drag opens no note");
    // A tap on the reach opens the pin's note, and marks no point beside it.
    await seq([ev(".dla-pin", "pointerdown", 12, rx, ry), ev(".dla-pin", "pointerup", 12, rx + 3, ry + 2)]);
    got = await page.run(`({ anchors: __m.anchors, selects: __m.selects })`);
    assert.equal(got.anchors.length, 1, `a tap on a reach marks nothing: ${J(got)}`);
    assert.deepEqual(got.selects, ["dnt_r"], "a tap on a reach opens its note");
    // A press on the painted number stays the pin's: no box from a drag that starts there.
    await seq([ev(".dla-pin-n", "pointerdown", 13, at.nx, at.ny), ev(".dla-pin-n", "pointermove", 13, at.nx + 80, at.ny + 60), ev(".dla-pin-n", "pointerup", 13, at.nx + 80, at.ny + 60)]);
    got = await page.run(`({ anchors: __m.anchors, selects: __m.selects })`);
    assert.equal(got.anchors.length, 1, `a press on the painted number never boxes: ${J(got)}`);
    // A second finger with one on the reach pinches, never opens the note.
    await seq([ev(".dla-pin", "pointerdown", 14, rx, ry), ev(".dla-viewport", "pointerdown", 15, rx + 40, ry), ev(".dla-pin", "pointerup", 14, rx, ry), ev(".dla-viewport", "pointerup", 15, rx + 40, ry)]);
    got = await page.run(`({ anchors: __m.anchors, selects: __m.selects })`);
    assert.equal(got.anchors.length, 1, `a pinch from a reach marks nothing: ${J(got)}`);
    assert.deepEqual(got.selects, ["dnt_r"], "a pinch from a reach opens no note");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
  });

  test("#46809 M1/M2: real input on a pin's reach under a touch screen: a finger's drag past REACH_TAP opens no note though its click comes; a mouse's press there is captured, its tap opens the note once", async (t) => {
    const note = { id: "dnt_r", deliverable: "del_i", revision: "rev_i", selector: { kind: "geometry", x: 0.5, y: 0.5, w: 0, h: 0 }, body: "Here", author: { kind: "member", member: "mem_1" }, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
    // A touch screen: the pins' reach is drawn (pointer:coarse) and a real finger's hit, slop and click are the engine's.
    await touchScreen(page, true);
    try {
      await page.until(`matchMedia("(pointer: coarse)").matches`);
      await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ placement: "panel", url: __jpg, name: "pic.jpg", type: "image/jpeg", width: 600, height: 400, notes: ${J([note])} }), true)`);
      await page.until(`(() => { const g = __geo(__m); return g.natural && g.stageShown && !g.wait; })()`);
      await page.run(`(__m.setNotesOpen(true), true)`);
      await page.run(`__sleep(50)`);
      const at = await page.run(`(() => { const p = __m.el.querySelector(".dla-pin").getBoundingClientRect(), n = __m.el.querySelector(".dla-pin-n").getBoundingClientRect(); return { x: p.left, y: p.top, n: { left: n.left, right: n.right, top: n.top, bottom: n.bottom } }; })()`);
      // Just past the painted number's right edge, level with the point (still inside the 44px reach about it).
      const rx = Math.ceil(at.n.right) + 3, ry = Math.round(at.y);
      assert.ok(rx - at.x < 22, `the reach spot lies within the 44px reach about the point: ${J({ rx, at })}`);
      // The engine's own hit there: the pin's button (its reach), never its number or the picture.
      const hit = await page.run(`(() => { const h = document.elementFromPoint(${rx}, ${ry}); return h ? h.className : null; })()`);
      assert.equal(hit, "dla-pin", `a press just past the painted number lands on the pin's reach: ${J({ hit, rx, ry, at })}`);
      await page.run(`(window.__clicks = 0, __m.el.querySelector(".dla-pin").addEventListener("click", () => window.__clicks++), true)`);
      const state = () => page.run(`({ anchors: __m.anchors.length, selects: [...__m.selects], clicks: __clicks, live: !!__m.el.querySelector(".dla-sel-live") })`);
      const finger = async (points) => {
        const [first, ...rest] = points;
        await page.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: first.x, y: first.y, id: 1 }] });
        for (const p of rest) await page.cdp("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: p.x, y: p.y, id: 1 }] });
        await page.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        await page.run(`__sleep(120)`);
      };

      // A finger dragged 12px from the reach (past REACH_TAP, inside many engines' click slop): the picture's drag.
      // Whatever click the platform sends the pin after it (one is sent here if the engine sent none), no note opens.
      await finger([{ x: rx, y: ry }, { x: rx + 4, y: ry }, { x: rx + 8, y: ry }, { x: rx + 12, y: ry }]);
      let got = await state();
      const engineClicked = got.clicks > 0;
      t.diagnostic(`a finger's 12px drag: the click was ${engineClicked ? "the engine's own" : "sent by the test"}`);
      if (!engineClicked) await page.run(`(__m.el.querySelector(".dla-pin").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 })), true)`);
      got = await state();
      assert.deepEqual(got.selects, [], `a drag from a reach opens no note, its click (${engineClicked ? "the engine's" : "sent"}) skipped: ${J(got)}`);
      // The skip is one-shot: Enter on the pin (a click of no pointer) still opens its note.
      await page.run(`(__m.el.querySelector(".dla-pin").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 0 })), true)`);
      got = await state();
      assert.deepEqual(got.selects, ["dnt_r"], `a key's click opens the note: ${J(got)}`);

      // A finger's tap on the reach opens the note once, its own click skipped (one is sent here if the engine sent none);
      // it marks nothing.
      const marked = got.anchors, clicked = got.clicks;
      await finger([{ x: rx, y: ry }]);
      got = await state();
      const tapClicked = got.clicks > clicked;
      t.diagnostic(`a finger's tap: the click was ${tapClicked ? "the engine's own" : "sent by the test"}`);
      if (!tapClicked) await page.run(`(__m.el.querySelector(".dla-pin").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 })), true)`);
      got = await state();
      assert.deepEqual(got.selects, ["dnt_r", "dnt_r"], `a tap on a reach opens its note once more, never twice: ${J(got)}`);
      assert.equal(got.anchors, marked, `a tap on a reach marks nothing: ${J(got)}`);

      // A mouse on the touch screen (a trackpad on a tablet): its press on the reach is the picture's, captured by the
      // view, so its click lands there, never on the pin; a tap opens the note exactly once.
      const n0 = got.selects.length, c0 = got.clicks;
      await page.drag([{ x: rx, y: ry }]);
      await page.run(`__sleep(80)`);
      got = await state();
      assert.equal(got.selects.length, n0 + 1, `a mouse's tap on a reach opens its note once: ${J(got)}`);
      assert.equal(got.clicks, c0, `the captured press's click is the view's, not the pin's: ${J(got)}`);
      assert.equal(got.anchors, marked, `and marks nothing: ${J(got)}`);
      // A mouse's drag from the reach boxes the picture; it opens no note.
      await page.drag([{ x: rx, y: ry }, { x: rx + 40, y: ry + 30 }, { x: rx + 80, y: ry + 60 }]);
      await page.run(`__sleep(80)`);
      got = await state();
      assert.equal(got.anchors, marked + 1, `a mouse's drag from a reach boxes: ${J(got)}`);
      assert.equal(got.selects.length, n0 + 1, `and opens no note: ${J(got)}`);
      // Nit 2: while a press on a reach may still be a tap, no live mark flashes; once it is a drag, it shows.
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: rx, y: ry });
      await page.cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: rx, y: ry, button: "left", buttons: 1, clickCount: 1 });
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: rx + 3, y: ry + 2, button: "left", buttons: 1 });
      await page.run(`__sleep(40)`);
      const heldLive = (await state()).live;
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: rx + 40, y: ry + 30, button: "left", buttons: 1 });
      await page.run(`__sleep(40)`);
      const dragLive = (await state()).live;
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: rx + 40, y: ry + 30, button: "left", buttons: 0, clickCount: 1 });
      await page.run(`__sleep(40)`);
      assert.equal(heldLive, false, "no live mark while a press on a reach is still a tap");
      assert.equal(dragLive, true, "the live box once it is a drag");
      // A mouse's press on the painted number stays the pin's: its click opens the note, and nothing is marked.
      const num = await page.run(`(() => { const n = __m.el.querySelector(".dla-pin-n").getBoundingClientRect(); return { x: n.left + n.width / 2, y: n.top + n.height / 2 }; })()`);
      const before = await state();
      await page.drag([num]);
      await page.run(`__sleep(80)`);
      got = await state();
      assert.equal(got.selects.length, before.selects.length + 1, `a press on the painted number opens its note: ${J(got)}`);
      assert.equal(got.clicks, before.clicks + 1, `through the pin's own click: ${J(got)}`);
      assert.equal(got.anchors, before.anchors, `and marks nothing: ${J(got)}`);
    } finally {
      await touchScreen(page, false);
      await page.run(`(window.__m?.dispose(), window.__m = null, true)`);
    }
  });

  test("#46809 M4: a pin's reach under a finger, and in a phone's window wherever any pointer is a finger (a touch laptop's); never under a mouse alone", async () => {
    // The CSS alone: what a pin's `::before` (its reach) is at each width under each screen's pointers.
    const reachAt = async (width) => {
      await page.cdp("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
      return page.run(`(() => {
        const el = document.createElement("div");
        el.innerHTML = '<div class="dla"><div class="dla-marks" style="position:relative;width:200px;height:200px"><button type="button" class="dla-pin" data-shape="point" style="left:100px;top:100px"><span class="dla-pin-n">1</span></button></div></div>';
        document.body.append(el);
        const c = getComputedStyle(el.querySelector(".dla-pin"), "::before").content;
        el.remove();
        return c;
      })()`);
    };
    try {
      await page.cdp("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "fine" }, { name: "any-pointer", value: "fine" }, { name: "hover", value: "hover" }, { name: "any-hover", value: "hover" }] });
      assert.equal(await reachAt(1200), "none", "a mouse alone, a wide window: no reach");
      assert.equal(await reachAt(390), "none", "a mouse alone, a phone's width: no reach");
      // A touch laptop (a mouse its primary pointer, a finger another): Chrome emulates no `any-pointer`, so the reach's
      // own media list is read as the engine parsed it (two queries, neither dropped), and its width query asked at
      // each width with the pointers a touch laptop has (`pointer` fine: the first query false; `any-pointer` coarse).
      const media = await page.run(`(() => {
        for (const sh of document.styleSheets) {
          let rules;
          try { rules = sh.cssRules; } catch { continue; }
          for (const r of rules) if (r instanceof CSSMediaRule && [...r.cssRules].some((c) => c.selectorText === ".dla-marks .dla-pin::before")) return [...r.media].map((q) => q.replace(/\\s+/g, ""));
        }
        return null;
      })()`);
      assert.deepEqual(media, ["(pointer:coarse)", "(any-pointer:coarse)and(max-width:600px)"], "the reach's media: a finger's screen, or a phone's window with any finger");
      const narrowAt = async (width) => {
        await page.cdp("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
        return page.run(`matchMedia("(max-width: 600px)").matches`);
      };
      assert.equal(await narrowAt(1200), false, "a touch laptop's wide window: its pins are a mouse's (no reach)");
      assert.equal(await narrowAt(600), true, "a touch laptop's window at a phone's 600px keeps a finger's reach");
      assert.equal(await narrowAt(390), true, "and narrower");
      await touchScreen(page, true);
      assert.equal(await reachAt(1200), '""', "a finger's screen at any width");
    } finally {
      await touchScreen(page, false);
      await page.cdp("Emulation.setDeviceMetricsOverride", { width: 1200, height: 900, deviceScaleFactor: 1, mobile: false });
    }
  });

  test("a card's crop is a tool-free glimpse for every adapter; outside a card the tools stay", async () => {
    const out = await page.run(`(() => {
      const kinds = ["dla-image", "dla-pdf", "dla-data", "dla-3d", "dla-code-a", "dla-diff", "dla-md", "dla-html", "dla-media dla-media-v", "dla-media dla-media-a"];
      const r = {};
      for (const placement of ["inline", "panel", "fullpage", "mobile"]) {
        for (const k of kinds) {
          const el = document.createElement("div");
          el.className = "dla " + k;
          el.dataset.placement = placement;
          el.innerHTML = '<div class="dla-tools" role="toolbar"><button class="dla-tool">Fit</button></div>';
          document.body.append(el);
          r[placement + " " + k] = getComputedStyle(el.querySelector(".dla-tools")).display;
          el.remove();
        }
      }
      return r;
    })()`);
    for (const [k, d] of Object.entries(out)) assert.equal(d, k.startsWith("inline ") ? "none" : "flex", k);
  });
});
