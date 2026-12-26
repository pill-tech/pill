// A PDF's page in a right-to-left app (itm_01MAFZCTH26ZFMFGH0MV4HWXKX): under `<html dir="rtl">` pdf.js drew each glyph
// to the left of its place, by its own width ("Vendor renewal" read "Vendo r renew a l"), since a canvas's default
// `direction: "inherit"` and `textAlign: "start"` follow the page it stands in. The PDF's page is a left-to-right island
// now. (Only the canvas in the page garbled: one not in it, a staged edit's or a thumbnail's, was left to right already
// in Chromium 159 and Playwright 1.62.1's WebKit and Firefox. They are held here all the same.)
//
// The source checks run with no browser. In a real headless browser, on the Deliverable Surface built by Vite, every
// canvas drawn right to left (the app right to left before the PDF opens, and turned mid-session) is the one drawn left
// to right, pixel for pixel:
//
//   - the page as read, its words plain, in a transparency group and in a soft mask (canvases pdf.js makes for itself);
//   - the page after a zoom, and after a staged edit (drawn aside, then copied in);
//   - the Thumbnails rail's and the Pages organizer's thumbnails;
//   - pdf.js's text layer stands where it does left to right, and on the words' own ink;
//   - a typed signature, Latin and Arabic, is whole, its last full stop at its own end.
//
// And what stands on and round the page: a form's value and its list run as their own words do; the bars floating over
// the page, and the rows round it, are the left-to-right ones mirrored.
//
// And the editor's own parts, in either app (itm_01MAG5W1AFYAETNZC00EQ3FCC0): a signature typed in the "Plain" face is
// set at 96px in the face and weight its button shows, never the 10px a canvas falls back to; a page's box in Pages
// stands at its paper's foot, across from its number and clear of its grip whatever the page's shape, light in Dark too;
// the page in view has its ring off the paper; and on a phone's sideways strip a page dragged, or several chosen, lands
// where its line stands, and Move earlier and Move later point the way the page goes (itm_01MAGVJSG8PKEZJY5FPDV40QJZ);
// "1 of 3" and "1 selected" are drawn in that order in either app, on a page of its own, a phone and a Side Panel.
//
//   CHROME=… node --test test/pdf-rtl-canvas-browser.test.mjs
//   PLAYWRIGHT_DIR=… BROWSER=webkit node --test test/pdf-rtl-canvas-browser.test.mjs     (WebKit: Safari, iOS, iPadOS)

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";
import { mixedPdf, rtlPdf } from "./pdf-fixtures.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const J = JSON.stringify;
const read = (p) => readFileSync(join(SRC, "deliverables", p), "utf8");

// ------------------------------------------------------------------------------------------------- no page

test("the page is a left-to-right island with no `.sel` in it; every canvas pdf.js draws on is left to right by `dir`", () => {
  const a = read("adapters/PdfAdapter.tsx");
  const thumbs = read("pdf/pdfThumbs.ts");
  assert.ok(/class="dla-pdf-page"\s*(?:\/\/[^\n]*\s*)*dir="ltr"/.test(a), "the page's own direction");
  assert.match(read("adapters/adapters.css"), /\n\.dla-pdf-page\{position:relative;direction:ltr;/);
  // r5c-polish.css's chevron test counts on it.
  assert.ok(!/class="(?:[^"]* )?(?:sel|pd-sel)[ "]|<Select\b/.test(read("pdf/PdfPageOverlay.tsx")), "no `.sel` on the page");
  assert.ok(/target\.dir = "ltr";\s*target\.width = /.test(a), "the page's canvas, and the one a staged edit is drawn on aside");
  assert.ok(/off\.dir = "ltr";\s*off\.width = /.test(thumbs), "a thumbnail's");
  // A context keeps the attributes it is first opened with: these canvases are pdf.js's to open.
  assert.ok(!/\btarget\.getContext\(/.test(a) && !/\boff\.getContext\(/.test(thumbs), "never opened before pdf.js");
  assert.match(read("pdf/PdfSignaturePad.tsx"), /canvas\.height = h;[\s\S]*ctx\.textAlign = "left";\s*ctx\.direction = nameDir\(name\);\s*ctx\.fillText\(/, "said after the canvas has its size, which puts a context back to its defaults");
});

// ------------------------------------------------------------------------------------------------- a browser

const ENTRY = `import { render } from "@solidjs/web";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
import { SCRIPT_FACES, typedSignature } from ${J(resolve(SRC, "deliverables/pdf/PdfSignaturePad.tsx"))};
import sprite from ${J(`${resolve(SRC, "design/sprite.svg")}?raw`)};
document.body.insertAdjacentHTML("afterbegin", sprite);
const AGENT = { kind: "thread", thread: "thr_a" };
const mount = (placement = "fullpage", file = "renewal") => {
  const host = document.createElement("div");
  // A thread's Side Panel stands at the window's end, 440px wide (thread/sidePanel.ts).
  host.style.cssText = placement === "panel" ? "position:fixed;inset-block:0;inset-inline-end:0;width:440px;display:grid;grid-template-columns:minmax(0,1fr)" : "position:fixed;inset:0;display:grid";
  document.body.append(host);
  const d = { id: "del_pdf", name: "Vendor renewal.pdf", media_type: "application/pdf", source: { kind: "artifact", attachment: "att_p" }, scope: "owner", revision_count: 1, head_revision: "rev_1", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_1", deliverable: "del_pdf", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "Drafted", created_at: 0, byte_size: 1000 };
  const dispose = render(
    () => <DeliverableSurface deliverable={d as any} revision={r as any} fileUrl={"/f/" + file + ".pdf"} placement={placement as any} theme="light" me={{ kind: "member", member: "mem_1" } as any} notes={[]} sendCommand={async () => ({})} adapter={pdfAdapter as any} saveSink={{ save: async () => ({ version: "rev_2" }) } as any} confirmDiscard={() => true} canCompare={false} onPlacementChange={() => {}} onClose={() => {}} notesOpen={false} authorName={() => "Agent"} />,
    host,
  );
  return () => (dispose(), host.remove());
};
(window as any).__t = { mount, typedSignature, faces: SCRIPT_FACES };
`;

/** Run in the page: what a canvas holds, read through a copy (never through pdf.js's own context). */
const HELPERS = `(() => {
  const $ = (s) => document.querySelector(s);
  const data = (src, w, h) => { const t = document.createElement("canvas"); t.width = w; t.height = h; const x = t.getContext("2d", { willReadFrequently: true }); x.drawImage(src, 0, 0); return x.getImageData(0, 0, w, h); };
  const kept = {};
  // The page's canvas copied into from one not in the page: a staged edit's redraw, drawn aside.
  window.__asides = 0;
  const copy = CanvasRenderingContext2D.prototype.drawImage;
  CanvasRenderingContext2D.prototype.drawImage = function (src, ...rest) {
    if (this.canvas.classList.contains("dla-pdf-canvas") && src instanceof HTMLCanvasElement && !src.isConnected) window.__asides++;
    return copy.call(this, src, ...rest);
  };
  window.__pic = {
    keep: (name, sel) => { const c = $(sel); kept[name] = data(c, c.width, c.height); return [c.width, c.height]; },
    /** How many pixels two kept pictures differ by (every one, when their sizes differ), and how many are ink. */
    diff: (a, b) => { const x = kept[a], y = kept[b]; if (x.width !== y.width || x.height !== y.height) return { differ: Infinity, sizes: [x.width, x.height, y.width, y.height] }; const p = new Uint32Array(x.data.buffer), q = new Uint32Array(y.data.buffer); let differ = 0, ink = 0; for (let i = 0; i < p.length; i++) { if (p[i] !== q[i]) differ++; if ((p[i] & 255) < 128) ink++; } return { differ, ink }; },
    /** Paints a corner of the canvas: gone once the page has been drawn again. */
    stain: (sel) => { const g = $(sel).getContext("2d"); g.save(); g.setTransform(1, 0, 0, 1, 0, 0); g.globalAlpha = 1; g.fillStyle = "#ff00ff"; g.fillRect(0, 0, 4, 4); g.restore(); return true; },
    stained: (sel) => { const c = $(sel); if (!c || !c.width) return true; const d = data(c, 1, 1).data; return d[0] === 255 && d[1] === 0 && d[2] === 255; },
    /** Whether the page's last words ("Figure 1. Spend by quarter", at its foot) are on it: pdf.js draws a page in order, a piece at a time. Opaque ones: a canvas not drawn on yet is clear black. */
    whole: (sel) => { const c = $(sel); if (!c || !c.width || !c.height) return false; const d = data(c, c.width, c.height); for (let y = Math.floor(0.757 * d.height); y < 0.775 * d.height; y++) for (let x = Math.floor(0.11 * d.width); x < 0.35 * d.width; x++) { const i = (y * d.width + x) * 4; if (d.data[i + 3] === 255 && d.data[i] < 235) return true; } return false; },
    /** The left and right edges of the ink between two heights of a canvas (fractions), in its CSS pixels. */
    inkAcross: (sel, from, to) => { const c = $(sel), d = data(c, c.width, c.height), k = c.getBoundingClientRect().width / c.width; let lo = Infinity, hi = -1; for (let y = Math.floor(from * d.height); y < to * d.height; y++) for (let x = 0; x < d.width; x++) if (d.data[(y * d.width + x) * 4] < 128) { lo = Math.min(lo, x); hi = Math.max(hi, x + 1); } return [lo * k, hi * k]; },
    /** The text layer's words, each where it stands on the page. */
    words: () => { const p = $(".dla-pdf-page").getBoundingClientRect(); return { page: [p.width, p.height], spans: [...document.querySelectorAll(".dla-pdf-page .textLayer span")].filter((s) => s.textContent.trim()).map((s) => { const r = document.createRange(); r.selectNodeContents(s); const b = r.getBoundingClientRect(); return { words: s.textContent, l: b.left - p.left, t: b.top - p.top, r: b.right - p.left, b: b.bottom - p.top }; }) }; },
    signature: async (name, face, as) => { const s = window.__t.typedSignature(name, face); if (!s) return null; const img = new Image(); img.src = "data:image/png;base64," + s.ink.png_base64; await img.decode(); const d = (kept[as] = data(img, img.naturalWidth, img.naturalHeight)); let lo = Infinity, hi = -1; for (let i = 3; i < d.data.length; i += 4) if (d.data[i] > 64) { const x = ((i - 3) / 4) % d.width; lo = Math.min(lo, x); hi = Math.max(hi, x + 1); } return { w: d.width, h: d.height, lo, hi }; },
    /** How tall the ink is at a kept picture's left or right end: its first mark in from that side, up to a gap. */
    endInk: (name, side) => { const d = kept[name]; let top = Infinity, foot = -1, seen = false; for (let i = 0; i < d.width; i++) { const x = side === "left" ? i : d.width - 1 - i; let any = false; for (let y = 0; y < d.height; y++) if (d.data[(y * d.width + x) * 4 + 3] > 64) { any = true; top = Math.min(top, y); foot = Math.max(foot, y); } if (any) seen = true; else if (seen) break; } return foot - top + 1; },
  };
  // The last picture a canvas gave as a PNG, and the font its words were last set in.
  const words = CanvasRenderingContext2D.prototype.fillText, png = HTMLCanvasElement.prototype.toDataURL;
  CanvasRenderingContext2D.prototype.fillText = function (...a) { if (!this.canvas.isConnected) window.__font = this.font; return words.apply(this, a); };
  HTMLCanvasElement.prototype.toDataURL = function (...a) { return (window.__png = png.apply(this, a)); };
  /** The room from \`sel\` to its row's or its box's start and end, by the app's direction. */
  window.__room = (sel, inside) => { const a = $(sel).getBoundingClientRect(), b = $(inside).getBoundingClientRect(), rtl = document.documentElement.dir === "rtl"; const l = Math.round(a.left - b.left), r = Math.round(b.right - a.right); return rtl ? { start: r, end: l } : { start: l, end: r }; };
  /** What each \`sel\` on screen shows, its characters (and a field's value) from left to right as drawn, spaces aside. */
  window.__drawn = (sel) => [...document.querySelectorAll(sel)].filter((e) => e.offsetParent !== null).map((e) => {
    const seen = [], w = document.createTreeWalker(e, NodeFilter.SHOW_ALL);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      if (n.nodeName === "INPUT") seen.push([n.getBoundingClientRect().left, n.value]);
      else if (n.nodeType === 3 && !n.parentElement.closest(".dla-vh")) for (let i = 0; i < n.data.length; i++) if (n.data[i].trim()) { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + 1); seen.push([r.getBoundingClientRect().left, n.data[i]]); }
    }
    return seen.sort((a, b) => a[0] - b[0]).map((x) => x[1]).join("");
  });
  window.__dirOf = (sel) => { const e = $(sel); return e && getComputedStyle(e).direction; };
  window.__button = (label) => [...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && (b.getAttribute("aria-label") === label || b.textContent.trim() === label));
  return true;
})()`;

const CANVAS = ".dla-pdf-canvas";
const RAIL = '.pdfe-rail-list [data-page="0"] canvas';
const PAGES = '.pdfe-organizer [data-page="0"] canvas';

async function harness() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".pdf-rtl-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-pdf-rtl-out-"));
  let server;
  let browser;
  const close = async () => {
    await browser?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    // The app's own box sizing: a 44px target with a border is 44px in all.
    const reset = readFileSync(join(SRC, "design/board9c.css"), "utf8").match(/^\*,\*::before,\*::after\{box-sizing:border-box\}$/m)?.[0];
    assert.ok(reset, "board9c.css has the app's box-sizing reset");
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="paper"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>@font-face{font-family:"Instrument Sans";src:url(/instrument.woff2) format("woff2");font-weight:400 700;font-stretch:75% 100%;font-display:block}' + reset + '</style></head><body style="margin:0"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({ configFile: false, root: srcDir, logLevel: "warn", plugins: [solid()], define: { __PILL_APP_VERSION__: '""' }, resolve: { alias: SYNC_ALIAS }, worker: { format: "es" }, build: { outDir, emptyOutDir: true, target: "es2022", minify: false } });
    // The app's own face, as its index.html declares it.
    copyFileSync(resolve(here, "../public/fonts/InstrumentSans-latin.woff2"), join(outDir, "instrument.woff2"));
    const pdfs = { "/f/renewal.pdf": Buffer.from(rtlPdf()), "/f/mixed.pdf": Buffer.from(mixedPdf()) };
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".woff2": "font/woff2" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      const pdf = pdfs[path];
      if (pdf) return void res.writeHead(200, { "content-type": "application/pdf", "content-length": pdf.length }).end(pdf);
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    browser = await launchBrowser();
  } catch (e) {
    await close();
    throw e;
  }
  return { browser, close, url: `http://127.0.0.1:${server.address().port}/` };
}

describe("a PDF in a right-to-left app", { skip: !process.env.CHROME && !process.env.PLAYWRIGHT_DIR && "CHROME is not set" }, () => {
  let h;
  let page;
  before(async () => {
    h = await harness();
    page = await h.browser.newPage({ viewport: { width: 1440, height: 900 } });
    await page.goto(h.url);
    await page.waitForFunction("!!window.__t");
    await page.evaluate(HELPERS);
  });
  after(async () => {
    await h?.close();
  });

  const turn = (dir) => page.evaluate(`(document.documentElement.dir = ${J(dir)}, true)`);
  const until = (expression) => page.waitForFunction(expression, null, { timeout: 30_000, polling: 50 });
  /** The page drawn on it to its last words, none of the stain left, and its pixels the same three times running. */
  const settled = async (sel) => {
    await until(`!!document.querySelector(${J(sel)}) && !window.__pic.stained(${J(sel)}) && window.__pic.whole(${J(sel)})`);
    for (let same = 0; same < 3; ) {
      await page.evaluate(`window.__pic.keep("was", ${J(sel)})`);
      await page.waitForTimeout(120);
      await page.evaluate(`window.__pic.keep("is", ${J(sel)})`);
      const d = await page.evaluate(`window.__pic.diff("was", "is")`);
      same = d.differ === 0 && d.ink > 0 ? same + 1 : 0;
    }
  };
  const keep = async (name, sel) => {
    await settled(sel);
    await page.evaluate(`window.__pic.keep(${J(name)}, ${J(sel)})`);
  };
  /** `step` draws `sel` again: waits until it has. */
  const redrawn = async (sel, step) => {
    await page.evaluate(`window.__pic.stain(${J(sel)})`);
    await step();
    await settled(sel);
  };
  const press = (label) => page.evaluate(`[...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && b.getAttribute("aria-label") === ${J(label)}).click()`);

  /**
   * The whole walk, its pictures kept under `as`: read, zoomed, the rail, then edited (a blank page added after the
   * first: every canvas drawn again from the new bytes, the page's aside). `turned`: the app turned to it once the page
   * is drawn, else before it opens.
   */
  const walk = async (as, dir, turned) => {
    await turn(turned ? "ltr" : dir);
    await page.evaluate("(window.__close = window.__t.mount(), true)");
    await until(pageDrawn());
    await settled(CANVAS);
    if (turned) await turn(dir);
    else await keep(`${as}:read`, CANVAS);
    await redrawn(CANVAS, () => press("Zoom in"));
    await keep(`${as}:zoomed`, CANVAS);
    const words = await page.evaluate("window.__pic.words()");
    const ink = await page.evaluate(`window.__pic.inkAcross(${J(CANVAS)}, 0.05, 0.1)`);
    await press("Thumbnails");
    await until(`!!document.querySelector(${J(RAIL)})`);
    await keep(`${as}:rail`, RAIL);
    await page.evaluate(`document.querySelector(".pdfe-toggle").click()`);
    await until(`!!document.querySelector(".pdfe-bar")`);
    await press("Pages");
    await until(`!!document.querySelector(${J(PAGES)})`);
    await keep(`${as}:pages`, PAGES);
    await page.evaluate("(window.__asides = 0, true)");
    await redrawn(CANVAS, () => press("Add a blank page after page 3"));
    await until("window.__asides > 0");
    await keep(`${as}:edited`, CANVAS);
    await until(`!!document.querySelector('.pdfe-organizer [data-page="3"]')`);
    await keep(`${as}:pages-edited`, PAGES);
    await page.evaluate("(window.__close(), sessionStorage.clear(), true)");
    return { words, ink };
  };

  test("the page read, zoomed and edited, its thumbnails and its text layer: as left to right, pixel for pixel", { timeout: 240_000 }, async () => {
    const ltr = await walk("ltr", "ltr", false);
    const failures = [];
    for (const [as, turned] of [["opened", false], ["turned", true]]) {
      const rtl = await walk(as, "rtl", turned);
      for (const what of ["read", "zoomed", "edited", "rail", "pages", "pages-edited"]) {
        if (what === "read" && turned) continue;
        const d = await page.evaluate(`window.__pic.diff(${J(`ltr:${what}`)}, ${J(`${as}:${what}`)})`);
        console.log(`${as} ${what}: ${J(d)}`);
        if (d.differ !== 0) failures.push(`${as} ${what}: ${J(d)}`);
      }
      // The text layer: the same words in the same places, all on the page.
      assert.deepEqual(rtl.words.spans.map((s) => s.words), ltr.words.spans.map((s) => s.words), as);
      rtl.words.spans.forEach((s, i) => {
        const was = ltr.words.spans[i];
        for (const k of ["l", "t", "r", "b"]) if (Math.abs(s[k] - was[k]) > 0.5) failures.push(`${as} text layer ${J(s)}, left to right ${J(was)}`);
        if (s.l < 0 || s.t < 0 || s.r > rtl.words.page[0] || s.b > rtl.words.page[1]) failures.push(`${as} off the page: ${J(s)}`);
      });
      // And over the ink it stands for: the heading's words from the heading's first pixel to its last.
      const head = rtl.words.spans.find((s) => s.words === "Vendor renewal");
      assert.ok(head, J(rtl.words.spans.map((s) => s.words)));
      console.log(`${as} heading: ink ${J(rtl.ink)}, words ${J([head.l, head.r])}`);
      if (Math.abs(head.l - rtl.ink[0]) > 5 || Math.abs(head.r - rtl.ink[1]) > 5) failures.push(`${as} the heading's words ${J([head.l, head.r])} are not on its ink ${J(rtl.ink)}`);
    }
    assert.deepEqual(failures, []);
  });

  test("a typed signature is whole, and the same in either app: Latin, with its full stop, and Arabic", async () => {
    const failures = [];
    for (const [name, face] of [["Ada Lovelace", "cursive"], ["Ada Lovelace", "sans-serif"], ["Ada Lovelace Jr.", "sans-serif"], ["محمد علي", "sans-serif"], ["د. محمد علي", "sans-serif"], ["محمد ع.", "sans-serif"]]) {
      const seen = {};
      for (const dir of ["ltr", "rtl"]) {
        await turn(dir);
        const s = (seen[dir] = await page.evaluate(`window.__pic.signature(${J(name)}, ${J(face)}, ${J(`sig:${dir}`)})`));
        assert.ok(s, `${name} makes a signature`);
        // Its ink starts at the 24px margin (a script's swash may lean a little past it) and fills the width measured.
        if (s.lo < 12 || s.hi > s.w - 12 || s.hi - s.lo < (s.w - 48) * 0.8) failures.push(`${name} (${face}) ${dir}: ${J(s)}`);
      }
      const d = await page.evaluate(`window.__pic.diff("sig:ltr", "sig:rtl")`);
      console.log(`${name} (${face}): ${J(seen)} differ ${d.differ}`);
      if (d.differ !== 0) failures.push(`${name} (${face}) differs by ${d.differ}`);
      // A name that ends with a full stop ends there: on the right in Latin, on the left in Arabic (96px words, a dot).
      if (name.endsWith(".")) {
        const ends = await page.evaluate(`[window.__pic.endInk("sig:rtl", "left"), window.__pic.endInk("sig:rtl", "right")]`);
        console.log(`${name}: ink at its left and right ends ${J(ends)}`);
        const [stop, letter] = /^[A-Z]/.test(name) ? [ends[1], ends[0]] : ends;
        if (stop > 24 || letter <= stop) failures.push(`${name}: its full stop is not at its end: ${J(ends)}`);
      }
    }
    assert.deepEqual(failures, []);
  });

  test("a word's measured width is the same in either app (the text box's wrap)", async () => {
    const width = `(() => { const g = document.createElement("canvas").getContext("2d"); g.font = "100px Helvetica, Arial, sans-serif"; return ["Vendor renewal", "Term: 24 months."].map((w) => g.measureText(w).width); })()`;
    await turn("ltr");
    const ltr = await page.evaluate(width);
    await turn("rtl");
    assert.deepEqual(await page.evaluate(width), ltr);
  });

  // ----------------------------------------------------------------------------------------------- on and round the page

  const ARABIC = "شركة ABC للتجارة";
  /** What is done on a page of the browser's: `page`, or the phone's below. */
  const on = (p) => ({
    turn: (dir) => p.evaluate(`(document.documentElement.dir = ${J(dir)}, true)`),
    until: (expression) => p.waitForFunction(expression, null, { timeout: 30_000, polling: 50 }),
    press: async (label) => {
      await p.waitForFunction(`(() => { const b = window.__button(${J(label)}); return !!b && !b.disabled; })()`, null, { timeout: 30_000 });
      await p.evaluate(`(window.__button(${J(label)}).click(), true)`);
    },
    open: async (dir, placement, file) => {
      await p.evaluate(`(document.documentElement.dir = ${J(dir)}, window.__close = window.__t.mount(${J(placement)}, ${J(file)}), true)`);
      await p.waitForFunction(`${pageDrawn()}`, null, { timeout: 30_000 });
    },
    close: () => p.evaluate("(window.__close(), sessionStorage.clear(), true)"),
    /** The form on the last page, open to fill. */
    form: async () => {
      await p.evaluate(`(document.querySelector(".pdfe-toggle").click(), true)`);
      await p.waitForFunction(`!!document.querySelector(".pdfe-bar")`, null, { timeout: 30_000 });
      await p.evaluate(`(() => { const i = document.querySelector(".dla-pageno input"); i.value = "3"; i.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
      await p.waitForFunction(`[...document.querySelectorAll(".textLayer span")].some((s) => s.textContent === "Signatures")`, null, { timeout: 30_000 });
      await on(p).press("Fill form");
      await p.waitForFunction(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 3`, null, { timeout: 30_000 });
    },
  });
  const FIELD = (name) => `.pdfe-overlay [data-field="${name}"]`;

  test("a form's value, typed in place, and its list run as their own words do, in either app", { timeout: 120_000 }, async () => {
    const { open, close, form, turn: to } = on(page);
    const typed = (name, value, event = "input") => page.evaluate(`(() => { const f = document.querySelector(${J(FIELD(name))}); f.focus(); f.value = ${J(value)}; f.dispatchEvent(new Event(${J(event)}, { bubbles: true })); f.blur(); return true; })()`);
    const failures = [];
    for (const dir of ["rtl", "ltr"]) {
      await open(dir);
      await form();
      assert.deepEqual(await page.evaluate(`["company", "terms", "country"].map((n) => document.querySelector(\`.pdfe-overlay [data-field="\${n}"]\`).tagName)`), ["INPUT", "TEXTAREA", "SELECT"], "each is typed in place");
      // Latin again after Arabic: a value that changes never keeps the first one's direction.
      for (const [value, country, want] of [[ARABIC, "الإمارات", "rtl"], ["Northwind LLC", "Estonia", "ltr"], [ARABIC, "الإمارات", "rtl"]]) {
        await typed("company", value);
        await typed("terms", `${value}.\n${value}.`);
        await typed("country", country, "change");
        await page.waitForFunction(`!document.querySelector(".pdfe-bar[data-busy]") && document.querySelector(${J(FIELD("country"))}).value === ${J(country)}`, null, { timeout: 30_000 });
        for (const n of ["company", "terms", "country"]) {
          const got = await page.waitForFunction(`window.__dirOf(${J(FIELD(n))}) === ${J(want)}`, null, { timeout: 3_000 }).then(() => want, () => "the other way");
          if (got !== want) failures.push(`${dir} app, ${n} ${J(value)}: runs ${got}`);
        }
      }
      // The app turned under them: the values keep their own direction.
      await to(dir === "rtl" ? "ltr" : "rtl");
      for (const n of ["company", "terms", "country"]) if ((await page.evaluate(`window.__dirOf(${J(FIELD(n))})`)) !== "rtl") failures.push(`${n} turned with the app`);
      await close();
    }
    assert.deepEqual(failures, []);
  });

  test("under a finger, a small field's value on the page runs as its words do; the phone's Find stands at the row's end", { timeout: 120_000 }, async () => {
    const phone = await h.browser.newPage({ viewport: { width: 390, height: 844 } });
    try {
      // A finger's screen as the editor asks for it, in every engine.
      await phone.addInitScript(() => {
        const real = window.matchMedia.bind(window);
        window.matchMedia = (q) => (q === "(pointer: coarse)" ? { matches: true, media: q, addEventListener() {}, removeEventListener() {} } : real(q));
      });
      await phone.goto(h.url);
      await phone.waitForFunction("!!window.__t");
      await phone.evaluate(HELPERS);
      const { open, close, form, until: seen } = on(phone);
      const find = {};
      for (const dir of ["ltr", "rtl"]) {
        await open(dir, "mobile");
        find[dir] = await phone.evaluate(`window.__room(".dla-tools > .dla-tools-end", ".dla-tools")`);
        await close();
      }
      console.log(`phone Find: ${J(find)}`);
      assert.ok(find.ltr.end <= 24 && Math.abs(find.rtl.end - find.ltr.end) <= 1, `Find at the row's end: ${J(find)}`);

      await open("rtl", "mobile");
      await form();
      const tap = FIELD("company");
      assert.equal(await phone.evaluate(`document.querySelector(${J(tap)}).matches("button.pdfe-field-tap")`), true, "filled in the foot's sheet");
      for (const [value, want] of [["Northwind LLC", "ltr"], [ARABIC, "rtl"], ["Northwind LLC", "ltr"]]) {
        await phone.evaluate(`(document.querySelector(${J(tap)}).click(), true)`);
        await seen(`!!document.querySelector(".pdfe-fsheet [data-fsheet-input]")`);
        await phone.evaluate(`(() => { const i = document.querySelector("[data-fsheet-input]"); i.value = ${J(value)}; i.dispatchEvent(new Event("input", { bubbles: true })); document.querySelector(".pdfe-fsheet-done").click(); return true; })()`);
        await seen(`!document.querySelector(".pdfe-fsheet") && document.querySelector(${J(tap)}).textContent === ${J(value)}`);
        assert.equal(await phone.evaluate(`window.__dirOf(${J(tap)})`), want, value);
      }
      await close();
    } finally {
      await phone.close();
    }
  });

  test("the bars over the page run as the app does, where they stood; the page itself never turns", { timeout: 120_000 }, async () => {
    const { open, close, press: tap, until: seen, turn: to } = on(page);
    const point = async (fx, fy) => {
      const b = await page.evaluate(`(() => { const r = document.querySelector(".dla-pdf-page").getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
      return [b[0] + b[2] * fx, b[1] + b[3] * fy];
    };
    /** A bar over the page: its direction, its middle on the page, and its buttons from its left. */
    const bar = (sel) => page.evaluate(`(() => { const e = document.querySelector(${J(sel)}), r = e.getBoundingClientRect(), p = document.querySelector(".dla-pdf-page").getBoundingClientRect(); return { dir: getComputedStyle(e).direction, page: window.__dirOf(".dla-pdf-page"), at: [Math.round((r.left + r.right) / 2 - p.left), Math.round(r.top - p.top), Math.round(r.width)], names: [...e.querySelectorAll("button")].map((b) => [b.getBoundingClientRect().left, b.getAttribute("aria-label")]).sort((a, b) => a[0] - b[0]).map((b) => b[1]) }; })()`);
    const check = async (sel) => {
      const got = {};
      for (const dir of ["ltr", "rtl"]) {
        await to(dir);
        got[dir] = await bar(sel);
      }
      console.log(`${sel}: ${J(got)}`);
      assert.deepEqual([got.ltr.dir, got.rtl.dir, got.ltr.page, got.rtl.page], ["ltr", "rtl", "ltr", "ltr"], sel);
      assert.deepEqual(got.rtl.names, [...got.ltr.names].reverse(), `${sel}: mirrored`);
      got.ltr.at.forEach((v, i) => assert.ok(Math.abs(v - got.rtl.at[i]) <= 1, `${sel} stands where it did: ${J(got)}`));
    };
    await open("ltr");
    await page.evaluate(`(document.querySelector(".pdfe-toggle").click(), true)`);
    await seen(`!!document.querySelector(".pdfe-bar")`);
    await tap("Draw");
    await tap("Box");
    await page.mouse.move(...(await point(0.3, 0.26)));
    await page.mouse.down();
    await page.mouse.move(...(await point(0.4, 0.29)), { steps: 4 });
    await page.mouse.move(...(await point(0.5, 0.32)), { steps: 4 });
    await page.mouse.up();
    await seen(`!!document.querySelector(".pdfe-sel-actions") && !document.querySelector(".pdfe-bar[data-busy]")`);
    await check(".pdfe-sel-actions");
    // The words bar: a choice is let go when the text layer is drawn again, so it is made until the bar stands.
    for (let i = 0; i < 40 && !(await page.evaluate(`!!document.querySelector(".pdfe-markup")`)); i++) {
      await page.evaluate(`(() => { const s = [...document.querySelectorAll(".textLayer span")].find((s) => s.textContent.startsWith("Annual fee")); if (!s) return; const r = document.createRange(); r.selectNodeContents(s); const g = getSelection(); g.removeAllRanges(); g.addRange(r); })()`);
      await page.waitForTimeout(150);
    }
    assert.ok(await page.evaluate(`!!document.querySelector(".pdfe-markup")`), "the words bar stands");
    await check(".pdfe-markup");
    await close();
  });

  test("the rows round the page: left to right, mirrored; page arrows point outwards, zoom glyphs never turn", { timeout: 120_000 }, async () => {
    const { open, close, press: tap, until: seen } = on(page);
    const glyph = (label) => page.evaluate(`getComputedStyle(window.__button(${J(label)}).querySelector(".ic")).transform`);
    const seenIn = {};
    for (const dir of ["ltr", "rtl"]) {
      const got = (seenIn[dir] = {});
      await open(dir);
      const flipped = dir === "rtl" ? "matrix(-1, 0, 0, 1, 0, 0)" : "none";
      const arrows = async (where) => {
        for (const label of ["Previous page", "Next page"]) assert.equal(await glyph(label), flipped, `${dir}, ${where}: ${label}`);
        for (const label of ["Zoom out", "Zoom in"]) assert.equal(await glyph(label), "none", `${dir}, ${where}: ${label}`);
      };
      await arrows("reading");
      await page.evaluate(`(document.querySelector(".pdfe-toggle").click(), true)`);
      await seen(`!!document.querySelector(".pdfe-bar")`);
      await arrows("editing");
      // The room before the page tools is the bar's spare room; after them, a rule and the view's own tools.
      got.pageTools = await page.evaluate(`(() => { const e = document.querySelector(".pdfe-cluster-end").getBoundingClientRect(), row = [...document.querySelector(".pdfe-cluster-end").parentElement.children].map((c) => c.getBoundingClientRect()), at = [...document.querySelector(".pdfe-cluster-end").parentElement.children].indexOf(document.querySelector(".pdfe-cluster-end")), gap = (a, b) => Math.round(Math.max(a.left - b.right, b.left - a.right)); return { before: gap(e, row[at - 1]), after: gap(e, row[at + 1]) }; })()`);
      await tap("Find");
      await seen(`!!document.querySelector(".pdfe-find input")`);
      got.find = await page.evaluate(`window.__room(".pdfe-find", ".pdfe-body")`);
      got.findIn = await page.evaluate(`window.__room(".pdfe-find > *", ".pdfe-find")`);
      await tap("Pages");
      await seen(`!!document.querySelector(".pdfe-organizer")`);
      got.findBesidePages = await page.evaluate(`window.__room(".pdfe-find", ".pdfe-body")`);
      got.title = await page.evaluate(`window.__room(".pdfe-organizer-head h2", ".pdfe-organizer-head")`);
      got.closePages = await page.evaluate(`window.__room(".pdfe-organizer-head .pdfe-tool", ".pdfe-organizer-head")`);
      await page.evaluate(`(document.querySelector('.pdfe-organizer [aria-label="Select page 1"]').click(), true)`);
      await seen(`!!document.querySelector(".pdfe-pick-bar")`);
      got.chosen = await page.evaluate(`window.__room(".pdfe-pick-bar .pdfe-count", ".pdfe-pick-bar")`);
      got.clear = await page.evaluate(`window.__room('.pdfe-pick-bar [aria-label="Clear selection"]', ".pdfe-pick-bar")`);
      await close();
    }
    const { ltr, rtl } = seenIn;
    console.log(`rows: ${J(seenIn)}`);
    for (const k of Object.keys(ltr)) for (const side of Object.keys(ltr[k])) assert.ok(Math.abs(ltr[k][side] - rtl[k][side]) <= 1, `${k} ${side}: ${J(ltr[k])} left to right, ${J(rtl[k])} right to left`);
    assert.deepEqual([rtl.title.start, rtl.closePages.end, rtl.chosen.start, rtl.clear.end], [12, 6, 12, 6]);
    assert.deepEqual([rtl.find.end, rtl.findBesidePages.end], [20, 220]);
    assert.ok(rtl.pageTools.before > 20 && rtl.pageTools.after <= 12, J(rtl.pageTools));
  });

  // ----------------------------------------------------------------------------------------------- the editor's own parts

  /** A page of the browser's as a device has it: its size, and a mouse or a finger. `finger` in what it gives back says
   *  whether the page itself reads a coarse pointer (Chromium always; another engine as its Playwright build has it). */
  const device = async ({ width, height, touch }) => {
    const p = await h.browser.newPage({ viewport: { width, height }, ...(touch ? { hasTouch: true, ...(BROWSER === "firefox" ? {} : { isMobile: width <= 600 }) } : {}) });
    const cdp = BROWSER === "chromium" ? await p.context().newCDPSession(p) : null;
    const [hover, pointer] = touch ? ["none", "coarse"] : ["hover", "fine"];
    await cdp?.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: hover }, { name: "any-hover", value: hover }, { name: "pointer", value: pointer }, { name: "any-pointer", value: pointer }] });
    await p.goto(h.url);
    await p.waitForFunction("!!window.__t");
    await p.evaluate(HELPERS);
    const finger = await p.evaluate(`matchMedia("(pointer: coarse)").matches`);
    if (cdp) assert.equal(finger, touch, "the pointer asked for");
    return { p, cdp, finger };
  };
  /** Edit, with the Pages organizer open on the file's three pages (the contract's, unless `file` says another). */
  const organizer = async (p, dir, placement, file) => {
    await on(p).open(dir, placement, file);
    await p.evaluate(`(document.querySelector(".pdfe-toggle").click(), true)`);
    await on(p).until(`!!document.querySelector(".pdfe-bar")`);
    await on(p).press("Pages");
    await on(p).until(`document.querySelectorAll(".pdfe-organizer .pdfe-thumb").length === 3 && !!document.querySelector('.pdfe-organizer .pdfe-thumb[data-page="0"] canvas').style.aspectRatio`);
    // The sheet has risen: its cards hold still.
    await on(p).until(`document.querySelector(".pdfe-organizer").getAnimations().every((a) => a.playState === "finished")`);
  };

  test("a signature in the Plain face is set at 96px, in the face and weight its button shows, in either app", { timeout: 120_000 }, async () => {
    const plain = await page.evaluate(`window.__t.faces.find((f) => f.id === "plain").css`);
    assert.match(plain, /var\(/, "the face is the app's own, by its token");
    assert.equal(await page.evaluate(`document.fonts.load('500 96px "Instrument Sans"').then((f) => f.length)`), 1, "the app's face is there to be used");
    const { open, close, press: tap, until: seen } = on(page);
    for (const dir of ["ltr", "rtl"])
      for (const name of ["Ada Lovelace", "د. محمد علي"]) {
        const at = `${name}, ${dir}`;
        await open(dir);
        // Said straight: as the same face written out, pixel for pixel.
        const said = await page.evaluate(`window.__pic.signature(${J(name)}, ${J(plain)}, "plain")`);
        await page.evaluate(`window.__pic.signature(${J(name)}, getComputedStyle(document.documentElement).getPropertyValue("--u-sans") + ", system-ui, sans-serif", "written-out")`);
        assert.equal((await page.evaluate(`window.__pic.diff("plain", "written-out")`)).differ, 0, at);
        // By hand: Edit, Sign, Type, the name, Plain, Use signature.
        await page.evaluate(`(document.querySelector(".pdfe-toggle").click(), true)`);
        await seen(`!!document.querySelector(".pdfe-bar")`);
        await tap("Sign");
        await tap("Type");
        await page.fill(".pdfe-type-field input", name);
        await page.click(".pdfe-face >> nth=1");
        await seen(`document.querySelectorAll(".pdfe-face")[1].getAttribute("aria-checked") === "true"`);
        // The button's own words, their face and weight, at 96px in the page: as wide as the picture's, less its margins.
        const shown = await page.evaluate(`(() => { const s = getComputedStyle(document.querySelectorAll(".pdfe-face")[1]), e = document.createElement("span"), wide = (font) => { e.style.font = font; return e.getBoundingClientRect().width; }; e.style.cssText = "position:absolute;white-space:pre"; e.textContent = ${J(name)}; document.body.append(e); const font = s.fontWeight + " 96px " + s.fontFamily, r = { font, w: wide(font), other: wide("500 96px sans-serif") }; e.remove(); return r; })()`);
        await page.evaluate("(window.__png = window.__font = null, true)");
        await tap("Use signature");
        await seen("!!window.__png");
        const used = await page.evaluate(`(async () => { const i = new Image(); i.src = window.__png; await i.decode(); const x = document.createElement("canvas").getContext("2d"); x.font = ${J(shown.font)}; return { w: i.naturalWidth, h: i.naturalHeight, font: window.__font, want: x.font }; })()`);
        console.log(`Plain, ${at}: ${J({ said, used, shown })}`);
        assert.equal(used.font, used.want, `${at}: the face and weight its button shows`);
        assert.ok(Math.abs(used.w - 48 - shown.w) <= 2, `${at}: ${used.w - 48}px of words, ${shown.w}px as its button shows them`);
        if (/^[A-Z]/.test(name)) assert.ok(Math.abs(shown.w - shown.other) > 4, "the app's face, not the system's");
        for (const [how, s] of [["said", said], ["used", used]]) assert.ok(s.w > (/^[A-Z]/.test(name) ? 400 : 250) && s.h > 70, `${at}, ${how}: ${J(s)} is not 96px words`);
        assert.deepEqual([used.w, used.h], [said.w, said.h], at);
        await close();
      }
    // A token nobody set: its fallback.
    await page.evaluate(`Promise.all([window.__pic.signature("Ada", "var(--nobody-set, monospace)", "fallback"), window.__pic.signature("Ada", "monospace", "mono")])`);
    assert.equal((await page.evaluate(`window.__pic.diff("fallback", "mono")`)).differ, 0);
  });

  /** Every page's card in Pages, and what is wrong with where its box, its number and its grip stand. */
  const cornersOf = async (p, tag, finger) => {
    const cards = await p.evaluate(`[...document.querySelectorAll(".pdfe-thumb")].map((t) => { const box = (s) => { const r = t.querySelector(s).getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom }; }; const s = getComputedStyle(t.querySelector(".pdfe-thumb-check input")); return { paper: box("canvas"), check: box(".pdfe-thumb-check"), input: box(".pdfe-thumb-check input"), n: box(".pdfe-thumb-n"), grip: box(".pdfe-thumb-grip"), tools: box(".pdfe-thumb-tools"), scheme: s.colorScheme, accent: s.accentColor }; })`);
    const over = (a, b) => Math.min(a.r, b.r) - Math.max(a.l, b.l) > 0.5 && Math.min(a.b, b.b) - Math.max(a.t, b.t) > 0.5;
    const sized = (a, want) => Math.abs(a.r - a.l - want) <= 0.5 && Math.abs(a.b - a.t - want) <= 0.5;
    const wrong = [];
    cards.forEach((c, i) => {
      const bad = (why) => wrong.push(`${tag} page ${i + 1}, ${why}: ${J(c)}`);
      const mid = (c.paper.l + c.paper.r) / 2;
      if (!(c.input.r < mid && c.n.l > mid)) bad("the box and the number are not at opposite corners");
      if (c.input.l < c.paper.l || c.input.t < c.paper.t || c.input.b > c.paper.b) bad("the box is off the paper");
      if (Math.abs(c.paper.b - c.input.b - 6) > 1 || Math.abs(c.input.l - c.paper.l - 6) > 1 || Math.abs(c.input.b - c.n.b) > 1) bad("the box is not 6px in from its corner, level with the number");
      // The page's title is in the paper's top quarter (a strip of paper 48px tall has no room for both).
      if (c.check.t < c.paper.t + (c.paper.b - c.paper.t) / 4 && c.paper.b - c.paper.t > 60) bad("the box's target is over the title");
      for (const k of ["n", "grip", "tools"]) if (over(c.check, c[k])) bad(`the box's target is over the ${k}`);
      if (Math.abs(c.tools.t - c.paper.b - 6) > 1) bad("the tools are not right under the paper");
      if (!sized(c.check, finger ? 44 : 28)) bad(`the box's target is not ${finger ? 44 : 28}px`);
      if (!sized(c.grip, finger ? 44 : 24)) bad(`the grip is not ${finger ? 44 : 24}px`);
      if (c.scheme !== "light" || c.accent !== "rgb(18, 19, 17)") bad("the box is not the paper's");
    });
    return { cards, wrong };
  };

  test("Pages: a page's box at its paper's foot, across from its number, clear of all else, light in Dark; the page in view ringed off its paper", { timeout: 180_000 }, async () => {
    const failures = [];
    for (const [name, size, placement] of [["desktop", { width: 1440, height: 900, touch: false }, "fullpage"], ["tablet", { width: 834, height: 1194, touch: true }, "fullpage"], ["phone", { width: 390, height: 844, touch: true }, "mobile"]]) {
      const { p, finger } = await device(size);
      try {
        for (const dir of ["ltr", "rtl"]) {
          await organizer(p, dir, placement);
          const { cards, wrong } = await cornersOf(p, `${name} ${dir}`, finger);
          console.log(`${name} ${dir} finger ${finger}: ${J(cards[0])}`);
          failures.push(...wrong);
          // The page in view (the first), its box ticked and not, in Dark and Light.
          for (const mode of ["ink", "paper"]) {
            await p.evaluate(`(document.documentElement.dataset.mode = ${J(mode)}, true)`);
            for (const chosen of [false, true]) {
              if (chosen) await p.click('.pdfe-thumb[data-page="0"] .pdfe-thumb-check input');
              await p.waitForFunction(`document.querySelector('.pdfe-thumb[data-page="0"]').hasAttribute("data-chosen") === ${chosen}`);
              const ring = await p.evaluate(`(() => { const c = document.querySelector(".pdfe-thumb[data-current] canvas"), l = document.querySelector(".pdfe-thumbs").getBoundingClientRect(), r = c.getBoundingClientRect(), tone = (v) => { const e = document.createElement("i"); e.style.color = "var(" + v + ")"; c.parentElement.append(e); const s = getComputedStyle(e).color; e.remove(); return s; }; return { is: getComputedStyle(c).boxShadow, want: tone("--u-panel") + " 0px 0px 0px 2px, " + tone("--u-text") + " 0px 0px 0px 4px", room: [r.left - l.left, l.right - r.right, r.top - l.top, l.bottom - r.bottom] }; })()`);
              if (ring.is !== ring.want || ring.room.some((v) => v < 4)) failures.push(`${name} ${dir} ${mode}, the ring: ${J(ring)}`);
              if (BROWSER !== "chromium") continue;
              // As drawn: a pixel of the box 4px in from its corner (clear of its tick and its edge).
              if (!finger) await p.hover('.pdfe-thumb[data-page="0"] .pdfe-thumb-page');
              const b = await p.evaluate(`(() => { const r = document.querySelector('.pdfe-thumb[data-page="0"] .pdfe-thumb-check input').getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; })()`);
              const shot = (await p.screenshot({ clip: b })).toString("base64");
              const lum = await p.evaluate(`(async () => { const i = new Image(); i.src = "data:image/png;base64,${shot}"; await i.decode(); const x = document.createElement("canvas").getContext("2d"); x.drawImage(i, 0, 0); const k = i.naturalWidth / 16, d = x.getImageData(Math.round(4 * k), Math.round(4 * k), 1, 1).data; return Math.round((d[0] + d[1] + d[2]) / 3); })()`);
              if (chosen ? lum > 60 : lum < 230) failures.push(`${name} ${dir} ${mode}, a box ${chosen ? "ticked" : "not ticked"} is drawn ${lum}`);
            }
            await p.click('.pdfe-thumb[data-page="0"] .pdfe-thumb-check input');
            await p.waitForFunction(`!document.querySelector(".pdfe-thumb[data-chosen]")`);
          }
          await on(p).close();
          if (placement === "fullpage") {
            // The Thumbnails rail's, where the view has room for it.
            await on(p).open(dir, placement);
            await on(p).press("Thumbnails");
            await on(p).until(`!!document.querySelector(".pdfe-rail-item[data-current] canvas")`);
            const rail = await p.evaluate(`(() => { const c = document.querySelector(".pdfe-rail-item[data-current] canvas"), l = document.querySelector(".pdfe-rail-list").getBoundingClientRect(), r = c.getBoundingClientRect(); return { is: getComputedStyle(c).boxShadow, room: [r.left - l.left, l.right - r.right, r.top - l.top] }; })()`);
            if (!/ 0px 0px 0px 2px, .* 0px 0px 0px 4px$/.test(rail.is) || rail.room.some((v) => v < 4)) failures.push(`${name} ${dir}, the rail's ring: ${J(rail)}`);
            await on(p).close();
          }
        }
      } finally {
        await p.close();
      }
    }
    assert.deepEqual(failures, []);
  });

  test("Pages of any shape: 16:9, Letter and 2.35:1 side by side, each box on its own paper and clear of its grip", { timeout: 120_000 }, async () => {
    const failures = [];
    for (const [name, size, placement] of [["desktop", { width: 1440, height: 900, touch: false }, "fullpage"], ["tablet", { width: 834, height: 1194, touch: true }, "fullpage"], ["phone", { width: 390, height: 844, touch: true }, "mobile"]]) {
      const { p, finger } = await device(size);
      try {
        for (const dir of ["ltr", "rtl"]) {
          await organizer(p, dir, placement, "mixed");
          // A page takes its own shape as it is drawn, and it is drawn as it scrolls into view.
          for (const i of [0, 1, 2]) {
            await p.evaluate(`(document.querySelector('.pdfe-thumb[data-page="${i}"]').scrollIntoView({ block: "center", inline: "center" }), true)`);
            await on(p).until(`!!document.querySelector('.pdfe-thumb[data-page="${i}"] canvas').style.aspectRatio`);
          }
          const { cards, wrong } = await cornersOf(p, `${name} ${dir}`, finger);
          const tall = cards.map((c) => Math.round(c.paper.b - c.paper.t));
          console.log(`${name} ${dir} finger ${finger}: papers ${J(tall)}px tall, the first ${J(cards[0])}`);
          assert.deepEqual(tall, [63, 145, 48], "three shapes");
          failures.push(...wrong);
          // What a tap on the middle of the drawn box lands on.
          for (const i of [0, 1, 2]) {
            const hit = await p.evaluate(`(() => { const t = document.querySelector('.pdfe-thumb[data-page="${i}"]'); t.scrollIntoView({ block: "center", inline: "center" }); const r = t.querySelector(".pdfe-thumb-check input").getBoundingClientRect(); return !!document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2)?.closest(".pdfe-thumb-check"); })()`);
            if (!hit) failures.push(`${name} ${dir} page ${i + 1}: a tap on its box lands on something else`);
          }
          await on(p).close();
        }
      } finally {
        await p.close();
      }
    }
    assert.deepEqual(failures, []);
  });

  /** Where Pages is drawn: a page of its own on a desktop and a tablet, a phone, and a desktop thread's Side Panel. */
  const SURFACES = [
    ["desktop", { width: 1440, height: 900, touch: false }, "fullpage"],
    ["tablet", { width: 834, height: 1194, touch: true }, "fullpage"],
    ["phone", { width: 390, height: 844, touch: true }, "mobile"],
    ["side panel", { width: 1440, height: 900, touch: false }, "panel"],
  ];

  test("Pages: Move earlier and Move later point the way the page goes: up and down a list, along a sideways strip, in either app", { timeout: 120_000 }, async () => {
    const failures = [];
    for (const [name, size, placement] of SURFACES) {
      const { p } = await device(size);
      try {
        for (const dir of ["ltr", "rtl"]) {
          await organizer(p, dir, placement);
          // Which way each arrow points as drawn: from its glyph's middle to where its ink is heavier (its head), turned as
          // its CSS turns it. And which way the next page is from this one.
          const { next, arrows } = await p.evaluate(`(() => {
            const way = (x, y) => (Math.abs(x) > Math.abs(y) ? (x > 0 ? "right" : "left") : y > 0 ? "down" : "up");
            const mid = (i) => { const r = document.querySelector('.pdfe-thumb[data-page="' + i + '"]').getBoundingClientRect(); return [(r.left + r.right) / 2, (r.top + r.bottom) / 2]; };
            const points = (b) => { const g = document.querySelector(b.querySelector("use").getAttribute("href") + " path"), n = g.getTotalLength(); let x = 0, y = 0; for (let k = 0; k <= 200; k++) { const q = g.getPointAtLength((n * k) / 200); x += q.x - 12; y += q.y - 12; } const t = getComputedStyle(b.querySelector("svg")).transform, m = new DOMMatrix(t === "none" ? "" : t); return way(m.a * x + m.c * y, m.b * x + m.d * y); };
            const a = mid(0), b = mid(1);
            return { next: way(b[0] - a[0], b[1] - a[1]), arrows: [0, 1, 2].map((i) => ["earlier", "later"].map((w) => points(document.querySelector('[aria-label="Move page ' + (i + 1) + ' ' + w + '"]')))) };
          })()`);
          console.log(`${name} ${dir}: the next page is ${next}, arrows ${J(arrows)}`);
          if (placement === "fullpage") assert.equal(next, "down", `${name}: a list beside the page`);
          else assert.equal(next, dir === "rtl" ? "left" : "right", `${name}: a sideways strip`);
          const back = { down: "up", right: "left", left: "right" }[next];
          for (const [i, pair] of arrows.entries()) if (pair[0] !== back || pair[1] !== next) failures.push(`${name} ${dir} page ${i + 1}: earlier points ${pair[0]}, later ${pair[1]}, and the next page is ${next}`);
          await on(p).close();
        }
      } finally {
        await p.close();
      }
    }
    assert.deepEqual(failures, []);
  });

  test("the page of its count and the count of pages chosen are drawn in their own order, in either app", { timeout: 120_000 }, async () => {
    const failures = [];
    for (const [name, size, placement] of SURFACES) {
      const { p } = await device(size);
      try {
        for (const dir of ["ltr", "rtl"]) {
          const drawn = async (what, sel, want) => {
            const got = await p.evaluate(`window.__drawn(${J(sel)})`);
            console.log(`${name} ${dir}, ${what}: ${J(got)}`);
            if (got.length !== 1 || got[0] !== want) failures.push(`${name} ${dir}, ${what}: ${J(got)}, not ${want}`);
          };
          await on(p).open(dir, placement);
          await drawn("reading", ".dla-pageno", "1of3");
          await on(p).close();
          await organizer(p, dir, placement);
          await drawn("editing", ".dla-pageno", "1of3");
          await p.click('.pdfe-thumb[data-page="0"] .pdfe-thumb-check input');
          await on(p).until(`!!document.querySelector(".pdfe-pick-bar")`);
          await drawn("a page chosen", ".pdfe-pick-bar .pdfe-count", "1selected");
          await on(p).close();
        }
      } finally {
        await p.close();
      }
    }
    assert.deepEqual(failures, []);
  });

  /** Each of `cases` dragged on a phone's Pages strip, right to left and left to right. A case is [the page dragged, the
   *  page it is let go over, how far along that page, the order it leaves, the side of that page (in the strip's own
   *  direction) its line stands on, the pages chosen first]. No order: it would not move, so no line. */
  const stripDrags = async (cases) => {
    const { p, cdp } = await device({ width: 390, height: 844, touch: true });
    const TITLES = ["Vendor renewal", "Service levels", "Signatures"];
    // A finger on the grip, where the browser's own touches can be sent; else a mouse on the page.
    const hand = cdp
      ? { from: ".pdfe-thumb-grip", down: (x, y) => cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] }), move: (x, y) => cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y }] }), up: () => cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }) }
      : { from: ".pdfe-thumb-page", down: async (x, y) => (await p.mouse.move(x, y), await p.mouse.down()), move: (x, y) => p.mouse.move(x, y), up: () => p.mouse.up() };
    const card = (i) => p.evaluate(`(() => { const r = document.querySelector('.pdfe-thumb[data-page="${i}"]').getBoundingClientRect(); return { l: r.left, r: r.right, y: r.top + 60 }; })()`);
    /** Where the line stands on screen, and on which page's card. */
    const line = () => p.evaluate(`(() => { const t = document.querySelector(".pdfe-thumb[data-drop]"); if (!t) return null; const s = getComputedStyle(t, "::before"), r = t.getBoundingClientRect(); return { page: Number(t.dataset.page), x: r.left + parseFloat(s.left) + parseFloat(s.width) / 2, w: parseFloat(s.width), h: parseFloat(s.height) }; })()`);
    const failures = [];
    try {
      for (const dir of ["rtl", "ltr"]) {
        const rtl = dir === "rtl";
        /** A point `f` of the way along a card, from where the strip starts. */
        const along = (c, f) => (rtl ? c.r - (c.r - c.l) * f : c.l + (c.r - c.l) * f);
        for (const [what, over, f, order, side, chosen = []] of cases) {
          const tag = `${dir}, page ${what + 1}${chosen.length ? ` (chosen: ${chosen.map((i) => i + 1).join(", ")})` : ""} to ${f} of page ${over + 1}`;
          await organizer(p, dir, "mobile");
          assert.equal(await p.evaluate(`getComputedStyle(document.querySelector(".pdfe-thumbs")).gridAutoFlow`), "column", "a sideways strip");
          for (const i of chosen) await p.click(`.pdfe-thumb[data-page="${i}"] .pdfe-thumb-check input`);
          await on(p).until(`document.querySelectorAll(".pdfe-thumb[data-chosen]").length === ${chosen.length}`);
          await p.evaluate(`(document.querySelector(".pdfe-thumbs").scrollLeft = ${what === 2 ? (rtl ? -9999 : 9999) : 0}, true)`);
          const grip = await p.evaluate(`(() => { const r = document.querySelector('.pdfe-thumb[data-page="${what}"] ${hand.from}').getBoundingClientRect(); return [(r.left + r.right) / 2, (r.top + r.bottom) / 2]; })()`);
          await hand.down(...grip);
          const step = async (x, y) => {
            for (let k = 1; k <= 6; k++) await hand.move(grip[0] + ((x - grip[0]) * k) / 6, grip[1] + ((y - grip[1]) * k) / 6);
          };
          let to = await card(over);
          if (to.l < 0 || to.r > 390) {
            // Off the strip's end: held at its edge, the strip scrolls that way until the page stands there.
            await step(to.l < 0 ? 14 : 376, to.y);
            await p.waitForFunction(`(() => { const l = document.querySelector(".pdfe-thumbs"), at = Math.abs(l.scrollLeft); return ${over === 0 ? "at < 1" : "at > l.scrollWidth - l.clientWidth - 1"}; })()`, null, { timeout: 10_000 }).catch(() => failures.push(`${tag}: the strip never scrolled to it`));
            to = await card(over);
          }
          await hand.move(along(to, f), to.y);
          // The line for this very place (before the page after the gap, or after the last), not one left from the way here.
          const gap = over + (f > 0.5 ? 1 : 0);
          const drop = gap < 3 ? `.pdfe-thumb[data-page="${gap}"][data-drop="before"]` : '.pdfe-thumb[data-page="2"][data-drop="after"]';
          if (order) await p.waitForFunction(`!!document.querySelector(${J(drop)})`, null, { timeout: 5_000 }).catch(() => {});
          else assert.equal(await p.evaluate(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(!!document.querySelector(".pdfe-thumbs[data-dragging]")))))`), true, `${tag}: held mid-drag`);
          assert.deepEqual(await p.evaluate(`[...document.querySelectorAll(".pdfe-thumb[data-lifted]")].map((e) => Number(e.dataset.page))`), chosen.length ? chosen : [what], `${tag}: the pages lifted`);
          const mark = await line();
          console.log(`${tag}: line ${J(mark)}, over ${J(to)}`);
          if (!order) {
            if (mark) failures.push(`${tag}: a line, though it would not move: ${J(mark)}`);
          } else if (!mark) failures.push(`${tag}: no line`);
          else {
            if (mark.page !== Math.min(gap, 2)) failures.push(`${tag}: its line is on page ${mark.page + 1}`);
            // In the 16px between the card it is over and the next one.
            const edge = side === (rtl ? "start" : "end") ? to.r + 8 : to.l - 8;
            if (Math.abs(mark.x - edge) > 1.5 || mark.w !== 2 || mark.h < 40) failures.push(`${tag}: its line is at ${J(mark)}, not ${edge}`);
          }
          await hand.up();
          await on(p).until(`!document.querySelector(".pdfe-thumbs[data-dragging]")`);
          if (order) await on(p).until(`!!window.__button("Undo") && !window.__button("Undo").disabled`).catch(() => failures.push(`${tag}: nothing moved`));
          else assert.equal(await p.evaluate(`!!window.__button("Undo") && !window.__button("Undo").disabled`), false, `${tag}: nothing to undo`);
          // The pages as they now stand, each read by its title.
          for (const [n, i] of (order ?? [0, 1, 2]).entries()) {
            await p.evaluate(`(() => { const e = document.querySelector(".dla-pageno input"); e.value = "${n + 1}"; e.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
            await p.waitForFunction(`[...document.querySelectorAll(".textLayer span")].some((s) => s.textContent === ${J(TITLES[i])})`, null, { timeout: 15_000 }).catch(async () => failures.push(`${tag}: page ${n + 1} is not ${TITLES[i]} but ${J(await p.evaluate(`document.querySelector(".textLayer span")?.textContent ?? null`))}`));
          }
          await on(p).close();
        }
      }
    } finally {
      await p.close();
    }
    assert.deepEqual(failures, []);
  };

  test("a phone's Pages strip: a page dragged lands where its line stands, in either app", { timeout: 180_000 }, () =>
    stripDrags([[0, 1, 0.75, [1, 0, 2], "end"], [2, 0, 0.25, [2, 0, 1], "start"], [0, 2, 0.75, [1, 2, 0], "end"], [0, 1, 0.25, null, null]]));

  // Side by side, taken by either end, forward and back; apart, brought together; and let go where they already stand.
  test("a phone's Pages strip: pages chosen are dragged together, in their order, in either app", { timeout: 180_000 }, () =>
    stripDrags([[0, 2, 0.75, [2, 0, 1], "end", [0, 1]], [2, 0, 0.25, [1, 2, 0], "start", [1, 2]], [2, 1, 0.25, [0, 2, 1], "start", [0, 2]], [0, 1, 0.25, null, null, [0, 1]]]));
});
